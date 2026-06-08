use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::disable_returned_tech_building;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseOutcomeKind;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::temporal::temporal_release_chain_no_idle;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::client_world;
use crate::sim::world::follow_ups::has_world_follow_ups;
use crate::sim::world::shroud_refresh::reveal_entire_map;
use crate::sim::world::shroud_refresh::update_initial_house_sight;
use crate::sim::world::sim_frame_upkeep::update_house_anger_and_activation;
use crate::sim::world::sim_house_ownership::house_by_country_index;
use crate::sim::world::world_orders::control_projection;
use crate::sim::world::{SimSoundEvent, Simulation, UninitContext};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HouseBlowupSubset {
    All,
    Buildings,
    Land,
    Naval,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum PlayerOutcomeRequest {
    Country {
        country_index: i32,
        win_on_match: bool,
    },
    Flag {
        kind: HouseOutcomeKind,
        skip_timer: bool,
    },
    EndScenario,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct HouseOutcomeCursor {
    pub(super) index: usize,
    pub(super) kind: crate::sim::house_state::HouseOutcomeKind,
    pub(super) generated: Vec<crate::sim::command::CommandEnvelope>,
}

#[derive(Debug, Default)]
pub(crate) struct CivilianSideHouse {
    remembering: bool,

    answer: Option<((u64, usize), Option<InternedId>)>,

    #[cfg(any(test, feature = "test-support"))]
    walks: u32,
}

impl Clone for CivilianSideHouse {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl CivilianSideHouse {

    pub(crate) fn begin(&mut self) {
        debug_assert!(!self.remembering, "one pass remembers at a time");
        self.remembering = true;
        self.answer = None;
    }

    pub(crate) fn end(&mut self) {
        self.remembering = false;
        self.answer = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn walks(&self) -> u32 {
        self.walks
    }
}

impl Simulation {

    pub fn flag_house_to_die(&mut self, owner: InternedId) -> bool {
        flag_house_to_die(&mut self.houses, self.session.binary_frame(), owner)
    }
}

pub fn flag_house_to_die(houses: &mut Houses, binary_frame: u32, owner: InternedId) -> bool {
    houses
        .get_mut(&owner)
        .is_some_and(|house| house.flag_to_die(binary_frame as i32))
}

pub(crate) fn other_undefeated_humans(houses: &Houses, owner: InternedId) -> usize {
    houses
        .iter()
        .filter(|(id, house)| **id != owner && house.is_human() && !house.is_defeated())
        .count()
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn check_defeat(
        &mut self,
        rules: Option<&RuleSet>,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        let generated = self
            .house_rung(
                rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
                registry,
                true,
                &mut crate::sim::world::FrameEffects::default(),
                None,
            )
            .expect("headless House wait completes immediately");
        crate::sim::world::command_schedule::queue_commands(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            *self.replaying_recorded_commands,
            generated,
        );
    }

    pub(in crate::sim) fn recheck_house_tech_tree(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Vec<crate::sim::command::CommandEnvelope> {
        let mut generated = Vec::new();

        if self
            .houses
            .get_mut(&owner)
            .is_some_and(|house| house.take_tech_recheck())
        {
            if control_projection(&self.session, &self.houses).local_command_house() == Some(owner)
            {
                for type_id in
                    crate::sim::production::construction_options_for_owner(self, rules, owner)
                {
                    self.lifecycle_outputs
                        .emit(super::LifecycleOutput::SidebarConstructionOption { owner, type_id });
                }
                self.lifecycle_outputs
                    .emit(super::LifecycleOutput::SidebarRecalculated { owner });

                generated.extend(crate::sim::production::recalculate_strips(
                    &self.substrate.entities,
                    &self.interner,
                    &self.type_tech_levels,
                    &self.production,
                    &self.session,
                    &self.debug_tools,
                    &self.houses,
                    &self.trigger_runtime,
                    rules,
                    owner,
                ));
            }
            crate::sim::superweapon::update_owned_supers(self, rules, owner, effects);
            crate::sim::superweapon::grant_provided_supers(
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.houses,
                &self.power_states,
                &mut self.super_weapons,
                rules,
                owner,
            );
        }
        generated
    }

    pub(super) fn house_rung(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        defeat_pass: bool,
        frame_effects: &mut FrameEffects<'_>,
        cursor: Option<HouseOutcomeCursor>,
    ) -> Result<Vec<crate::sim::command::CommandEnvelope>, HouseOutcomeCursor> {
        let (mut index, mut generated, mut resumed_kind) = match cursor {
            Some(cursor) => (cursor.index, cursor.generated, Some(cursor.kind)),
            None => (0, Vec::new(), None),
        };
        let outcome_policy = self.session.rule_policy();

        let defeat_gate = defeat_pass
            && outcome_policy.uses_elimination_results()
            && (self.session.binary_frame() as i32) > 0;

        while index < self.houses.order().len() {
            let owner = self.houses.order()[index];
            let kind = if let Some(kind) = resumed_kind.take() {
                Some(kind)
            } else {

                if rules.ares() {
                    self.ares_update_toggle_power(owner, rules, frame_effects);
                }
                self.assess_house_derived_state(owner, rules, frame_effects);
                update_house_anger_and_activation(
                    &self.session,
                    &mut self.house_ai_activation_order_test_trace,
                    &mut self.houses,
                    owner,
                    rules,
                );
                self.houses.get(&owner).and_then(|house| {
                    house.pending_outcome(self.session.binary_frame() as i32, outcome_policy)
                })
            };

            if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
                self.apply_world_follow_ups(rules, frame_effects);
            }
            if let Some(kind) = kind {

                if handles_house_outcome_locally(&self.session, owner) {
                    if let Some(consumed) = frame_effects.prefix_effects_consumer() {
                        self.trigger_effects.consume(consumed);
                    }
                    frame_effects.flush_sound(|| self.client_world(), rules);
                    if !frame_effects.outcome_wait_complete(owner, kind) {
                        return Err(HouseOutcomeCursor {
                            index,
                            kind,
                            generated,
                        });
                    }
                }
                self.houses.get_mut(&owner).unwrap().complete_outcome(kind);
                admit_house_outcome(
                    &self.interner,
                    &mut self.session,
                    &self.house_alliances,
                    &self.houses,
                    owner,
                    kind,
                );
            }

            let to_die = self
                .houses
                .get_mut(&owner)
                .is_some_and(|house| house.take_due_to_die(self.session.binary_frame() as i32));
            if to_die {
                self.house_blowup(
                    owner,
                    HouseBlowupSubset::All,
                    rules,
                    registry,
                    frame_effects,
                );
            }
            if let Some(power) = self.power_states.get_mut(&owner) {
                power.clamp_negative_totals();
            }
            crate::sim::ai_team_creation::update_team_creation(self, rules, owner, frame_effects);

            if rules.ares() {
                self.ares_degrade_buildings(owner, rules, registry, frame_effects);
            }
            crate::sim::house_eva::update_house_eva(self, rules, owner);
            crate::sim::superweapon::tick_house_superweapon_instances(
                self,
                rules,
                owner,
                frame_effects,
            );

            if defeat_gate
                && house_holds_nothing(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.houses,
                    owner,
                    rules,
                )
            {
                self.house_blowup(
                    owner,
                    HouseBlowupSubset::All,
                    rules,
                    registry,
                    frame_effects,
                );
                generated.extend(self.mplayer_defeated(
                    owner,
                    UninitContext::new(rules).with_effects(frame_effects),
                ));
            }
            self.raise_house_tags(owner, rules, registry, frame_effects);
            crate::sim::house_strategy::update_strategy(
                self,
                rules,
                owner,
                registry,
                frame_effects,
            );
            crate::sim::ai_base_building::update_production_choices(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate,
                &self.interner,
                &self.type_tech_levels,
                &self.production,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.team_script_vm,
                &mut self.houses,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.power_states,
                &self.trigger_runtime,
                rules,
                owner,
                registry,
            );
            generated.extend(self.recheck_house_tech_tree(owner, rules, frame_effects));
            if let Some(house) = self.houses.get_mut(&owner) {
                house.release_repair_latch(self.session.binary_frame());
            }
            update_initial_house_sight(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &self.reveal_viewers,
                &self.path_grid,
                &self.resolved_terrain,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                owner,
                UninitContext::new(rules).with_effects(frame_effects),
            );

            if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
                self.apply_world_follow_ups(rules, frame_effects);
            }
            index += 1;
        }
        Ok(generated)
    }
}

fn admit_house_outcome(
    interner: &StringInterner,
    session: &mut ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    owner: InternedId,
    kind: crate::sim::house_state::HouseOutcomeKind,
) {
    use crate::sim::house_state::HouseOutcomeKind;
    let viewed_house = session.current_house();
    if session.watcher() {

        let decision = session
            .rule_policy()
            .uses_elimination_results()
            .then(|| multiplayer_decision(interner, &*session, alliances, houses))
            .flatten();
        let routed = match decision {
            Some(decision) if kind == HouseOutcomeKind::Victory || viewed_house == Some(owner) => {
                decision.into_iter().find_map(|(house, won)| {
                    (Some(house) == viewed_house).then_some(if won {
                        HouseOutcomeKind::Victory
                    } else {
                        HouseOutcomeKind::Defeat
                    })
                })
            }
            None if viewed_house == Some(owner) => Some(kind),
            Some(_) | None => None,
        };
        if let Some(outcome) = routed {
            session.admit_outcome(outcome);
        }
        return;
    }
    if !handles_house_outcome_locally(&*session, owner) {
        return;
    }
    let house = &houses[&owner];
    let local = if outcomes_follow_player_control(&*session) {
        house.is_human() || house.player_control()
    } else {
        viewed_house == Some(owner)
    };
    let routed = if local {
        kind
    } else {
        match kind {
            HouseOutcomeKind::Victory => HouseOutcomeKind::Defeat,
            HouseOutcomeKind::Defeat => HouseOutcomeKind::Victory,
        }
    };
    session.admit_outcome(routed);
}

fn outcomes_follow_player_control(session: &ScenarioSession) -> bool {
    !session.rule_policy().uses_elimination_results() && !session.execution_topology().is_lockstep()
}

fn handles_house_outcome_locally(session: &ScenarioSession, owner: InternedId) -> bool {
    !session.watcher()
        && (!session.execution_topology().is_lockstep() || session.current_house() == Some(owner))
}

fn outcome_viewpoints(session: &ScenarioSession, houses: &Houses) -> Vec<InternedId> {
    if session.execution_topology().is_lockstep() {
        houses
            .order()
            .iter()
            .copied()
            .filter(|owner| houses[owner].is_human())
            .collect()
    } else {
        session
            .current_house()
            .filter(|owner| houses.contains_key(owner))
            .into_iter()
            .collect()
    }
}

fn house_holds_nothing(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if house.is_defeated() || house.multiplay_passive() {
        return false;
    }

    let base_units = rules
        .general
        .base_unit_types
        .iter()
        .map(|name| interner.get(name));
    let build_refinery_2 = rules
        .build_refinery_types
        .get(2)
        .and_then(|name| interner.get(name));
    !house.tracking().game_alive(
        rules.ares_form(),
        session.game_options().short_game,
        base_units,
        build_refinery_2,
        |category| {

            (0..entities.foot_registry_len()).any(|index| {
                entities
                    .foot_registry_at(index)
                    .and_then(|id| entities.get(id))
                    .is_some_and(|entity| {
                        entity.category() == category
                            && entity.owner() == owner
                            && (!entity.in_limbo() || entity.parasite.class().is_some())
                    })
            })
        },
    )
}

impl Simulation {

    fn mplayer_defeated(
        &mut self,
        owner: InternedId,
        mut context: UninitContext<'_>,
    ) -> Option<crate::sim::command::CommandEnvelope> {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.mark_defeated();
        }

        let rules = context.rules();
        if self.session.rule_policy().permits_paranoid_reactions()
            && rules.general.paranoid
            && self.houses.get(&owner).is_some_and(|house| {
                house.current_iq() == rules.general.max_iq_levels && !house.is_human()
            })
        {
            self.computer_paranoid(rules, context.registry(), context.effects());
        }

        let match_decided = multiplayer_decision(
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
        )
        .is_some();
        self.lifecycle_outputs
            .emit(super::LifecycleOutput::MultiplayerHouseDefeated {
                owner,
                match_decided,
            });
        let planning_commit = if self.session.current_house() == Some(owner) {

            let rules = context.rules();
            context.effects().flush_sound(|| self.client_world(), rules);
            let commit = context
                .effects()
                .leave_local_planning(self.client_world(), rules);
            commit
        } else {
            None
        };

        let represented_view = if self.session.execution_topology().is_lockstep() {
            self.houses
                .get(&owner)
                .is_some_and(|house| house.is_human())
        } else {
            self.session.current_house() == Some(owner)
        };
        if represented_view {
            reveal_entire_map(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.houses,
                self.resolved_terrain.as_ref(),
                &mut self.native_allocated_cell_cursor,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                Some(owner),
                context.reborrow(),
            );
            self.power_states
                .house_mut(owner)
                .set_tactical_map_available();

            if self.session.current_house() == Some(owner) {
                context
                    .effects()
                    .set_tactical_radar_available(self.client_world(), rules, true);
            }
        } else if let Some(house) = self.houses.get_mut(&owner) {
            house.mark_map_clear();
        }
        if !self.session.is_observer_house(owner) {
            self.sound_events
                .emit(SimSoundEvent::PlayerDefeated { house: owner });
        }
        complete_multiplayer_after_defeat(
            &self.substrate.entities,
            &self.interner,
            &mut self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            context.rules(),
            context.effects(),
        );
        planning_commit
    }
}

fn complete_multiplayer_after_defeat(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(decision) = multiplayer_decision(interner, &*session, alliances, &*houses) else {
        return;
    };
    for (owner, won) in decision {
        if won {
            flag_house_to_win(
                entities,
                interner,
                session,
                fog,
                alliances,
                trigger_effects,
                sounds,
                houses,
                terrain,
                super_weapons,
                owner,
                rules,
                false,
                effects,
            );
        } else {
            flag_house_to_lose(
                entities,
                interner,
                session,
                fog,
                alliances,
                trigger_effects,
                sounds,
                houses,
                terrain,
                super_weapons,
                owner,
                rules,
                false,
                effects,
            );
        }
    }
}

impl Simulation {

    pub fn network_match_winners(&self) -> Option<Vec<InternedId>> {
        network_match_winners(
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
        )
    }
}

pub fn network_match_winners(
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
) -> Option<Vec<InternedId>> {
    if !session.execution_topology().is_lockstep() {
        return None;
    }
    let decision = multiplayer_decision(interner, session, alliances, houses)?;
    Some(
        decision
            .into_iter()
            .filter_map(|(owner, won)| won.then_some(owner))
            .collect(),
    )
}

pub(crate) fn network_ai_alone(session: &ScenarioSession, houses: &Houses) -> bool {
    session.execution_topology().is_lockstep()
        && !houses.order().iter().any(|owner| {
            !session.is_observer_house(*owner)
                && houses.get(owner).is_some_and(|house| house.is_human())
        })
}

fn multiplayer_decision(
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
) -> Option<Vec<(InternedId, bool)>> {
    let alive: Vec<_> = houses
        .order()
        .iter()
        .copied()
        .filter(|owner| {
            houses
                .get(owner)
                .is_some_and(|house| !house.is_defeated() && !house.multiplay_passive())
        })
        .collect();

    let living_humans = houses
        .order()
        .iter()
        .filter(|owner| houses.get(owner).is_some_and(|house| !house.is_defeated()))
        .filter(|owner| houses[owner].is_controlled_by_human(session.rule_policy()))
        .count();
    let all_allied = alive.iter().all(|left| {
        alive.iter().all(|right| {
            left == right
                || (alliances.is_allied(interner, *left, *right)
                    && alliances.is_allied(interner, *right, *left))
        })
    });

    if !all_allied && alive.len() != 1 && (living_humans != 0 || network_ai_alone(session, houses))
    {
        return None;
    }

    let cooperative_shared_win = session.execution_topology().is_lockstep()
        && session.rule_policy().shared_allied_victory()
        && (all_allied || alive.len() == 1)
        && houses
            .values()
            .any(|house| !house.is_defeated() && house.is_human());
    Some(
        outcome_viewpoints(session, houses)
            .into_iter()
            .map(|owner| {
                let won = !houses[&owner].is_defeated() || cooperative_shared_win;
                (owner, won)
            })
            .collect(),
    )
}

fn outcome_savour_frames(session: &ScenarioSession, rules: &RuleSet) -> i32 {
    let duration =
        crate::rules::ruleset::native_minutes_to_frames(rules.general.savour_delay_minutes);

    let Some(ahead) = session.network_max_ahead_frames() else {
        return duration;
    };
    let frame = session.binary_frame() as i32;
    let remaining = crate::sim::timer::CdTimer::started(frame, duration).remaining(frame);
    let remaining = if remaining <= ahead {
        crate::sim::timer::CdTimer::started(frame, ahead).remaining(frame)
    } else {
        remaining
    };
    (frame.wrapping_add(remaining).wrapping_add(9) / 10)
        .wrapping_mul(10)
        .wrapping_sub(frame)
}

pub(crate) fn flag_house_to_win(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    owner: InternedId,
    rules: &RuleSet,
    skip_timer: bool,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let savour = outcome_savour_frames(&*session, rules);
    let accepted = houses.get_mut(&owner).is_some_and(|house| {
        house.accept_win_result(session.binary_frame() as i32, savour, skip_timer)
    });
    if accepted {
        publish_accepted_house_outcome(
            entities,
            interner,
            session,
            fog,
            alliances,
            trigger_effects,
            sounds,
            &*houses,
            terrain,
            super_weapons,
            owner,
            crate::sim::house_state::HouseOutcomeKind::Victory,
            rules,
            effects,
        );
    }

    houses.get(&owner).is_some_and(|house| house.has_won())
}

pub(crate) fn flag_house_to_lose(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    owner: InternedId,
    rules: &RuleSet,
    skip_timer: bool,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let savour = outcome_savour_frames(&*session, rules);
    let accepted = houses.get_mut(&owner).is_some_and(|house| {
        house.accept_lose_result(session.binary_frame() as i32, savour, skip_timer)
    });
    if accepted {
        publish_accepted_house_outcome(
            entities,
            interner,
            session,
            fog,
            alliances,
            trigger_effects,
            sounds,
            &*houses,
            terrain,
            super_weapons,
            owner,
            crate::sim::house_state::HouseOutcomeKind::Defeat,
            rules,
            effects,
        );
    }
    houses.get(&owner).is_some_and(|house| house.has_lost())
}

fn publish_accepted_house_outcome(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    owner: InternedId,
    kind: crate::sim::house_state::HouseOutcomeKind,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let follow_player_control = outcomes_follow_player_control(&*session);
    let announce = if follow_player_control {
        houses
            .get(&owner)
            .is_some_and(|house| house.is_human() || house.player_control())
    } else {
        session.current_house() == Some(owner)
    };
    if !announce {
        return;
    }
    if follow_player_control {
        let was_locked = session.lock_input();
        trigger_effects.emit_all(vec![
            crate::sim::trigger_runtime::TriggerEffect::InputLockChanged {
                locked: true,
                was_locked,
            },
        ]);
    }

    if (kind == crate::sim::house_state::HouseOutcomeKind::Defeat
        && session.is_observer_house(owner))
        || session.watcher_observes()
    {
        return;
    }
    sounds.emit(SimSoundEvent::MatchOutcome { owner, kind });

    effects.flush_sound(
        || {
            client_world(
                &*session,
                interner,
                houses,
                alliances,
                fog,
                terrain,
                entities,
                &*sounds,
                super_weapons,
            )
        },
        rules,
    );
}

pub(crate) fn request_player_outcome(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    request: PlayerOutcomeRequest,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let mut handled = false;
    for owner in outcome_viewpoints(&*session, &*houses) {
        let (kind, skip_timer) = match request {
            PlayerOutcomeRequest::Country {
                country_index,
                win_on_match,
            } => {
                let native_country = houses[&owner]
                    .country()
                    .and_then(|country| rules.country_index(interner.resolve(country)))
                    .map(|index| i32::from(index.0));
                let Some(native_country) = native_country else {
                    continue;
                };
                let kind = if (native_country == country_index) == win_on_match {
                    HouseOutcomeKind::Victory
                } else {
                    HouseOutcomeKind::Defeat
                };
                (kind, false)
            }
            PlayerOutcomeRequest::Flag { kind, skip_timer } => (kind, skip_timer),
            PlayerOutcomeRequest::EndScenario => {

                if houses[&owner].has_won() || houses[&owner].has_lost() {
                    houses
                        .get_mut(&owner)
                        .unwrap()
                        .resume_result_timer(session.binary_frame() as i32);
                    handled = true;
                    continue;
                }
                (HouseOutcomeKind::Victory, false)
            }
        };
        match kind {
            HouseOutcomeKind::Victory => {
                flag_house_to_win(
                    entities,
                    interner,
                    session,
                    fog,
                    alliances,
                    trigger_effects,
                    sounds,
                    houses,
                    terrain,
                    super_weapons,
                    owner,
                    rules,
                    skip_timer,
                    effects,
                );
            }
            HouseOutcomeKind::Defeat => {
                flag_house_to_lose(
                    entities,
                    interner,
                    session,
                    fog,
                    alliances,
                    trigger_effects,
                    sounds,
                    houses,
                    terrain,
                    super_weapons,
                    owner,
                    rules,
                    skip_timer,
                    effects,
                );
            }
        }
        handled = true;
    }

    handled
}

impl Simulation {

    #[cfg(feature = "dev-overlays")]
    pub fn dev_trigger_current_house_outcome(
        &mut self,
        rules: &RuleSet,
        kind: crate::sim::house_state::HouseOutcomeKind,
    ) -> bool {
        dev_trigger_current_house_outcome(
            &self.substrate.entities,
            &self.interner,
            &mut self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            rules,
            kind,
        )
    }
}

#[cfg(feature = "dev-overlays")]
pub fn dev_trigger_current_house_outcome(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    kind: crate::sim::house_state::HouseOutcomeKind,
) -> bool {
    request_player_outcome(
        entities,
        interner,
        session,
        fog,
        alliances,
        trigger_effects,
        sounds,
        houses,
        terrain,
        super_weapons,
        PlayerOutcomeRequest::Flag {
            kind,
            skip_timer: true,
        },
        rules,
        &mut FrameEffects::empty(),
    )
}

impl Simulation {

    pub fn local_player_defeated(&self) -> bool {
        local_player_defeated(&self.session, &self.houses)
    }
}

pub fn local_player_defeated(session: &ScenarioSession, houses: &Houses) -> bool {
    session
        .current_house()
        .and_then(|house| houses.get(&house))
        .is_some_and(|house| house.is_defeated())
}

impl Simulation {

    pub(crate) fn house_blowup(
        &mut self,
        house: InternedId,
        subset: HouseBlowupSubset,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let c4 = self.interner.intern(&rules.bridge_warheads.c4_name);

        let mut ordinal = 0;
        let mut last = None;
        while ordinal < self.substrate.entities.techno_registry_len() {
            let id = self.substrate.entities.techno_registry_at(ordinal).unwrap();
            if !blown_up_with(
                &mut self.substrate.entities,
                &mut self.substrate.capture_managers,
                &self.interner,
                &self.houses,
                id,
                house,
                subset,
                rules,
            ) || last == Some(id)
            {
                ordinal += 1;
                continue;
            }

            if rules.ares()
                && subset == HouseBlowupSubset::All
                && self.ares_return_structure(id, house, rules, registry, frame_effects)
            {
                ordinal += 1;
                continue;
            }

            let Some(health) = self.substrate.entities.get(id).map(|e| e.health.current()) else {
                ordinal += 1;
                continue;
            };

            if let Some(head) = self
                .substrate
                .entities
                .get(id)
                .and_then(|entity| entity.temporal.chain_head())
            {
                temporal_release_chain_no_idle(&mut self.substrate, head, rules, frame_effects);
                self.apply_call_follow_ups(rules, frame_effects);
            }
            let event = EntityDamageEvent::direct_receiver(
                id,
                health,
                0,
                RAD_NO_ATTACKER,
                None,
                c4,
                ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: true,
                },
            );
            #[cfg(any(test, feature = "test-support"))]
            BLOWUP_TRACE.with(|trace| trace.borrow_mut().push(event));
            self.commit_direct_damage_receiver(rules, registry, event, frame_effects);
            last = Some(id);
        }
    }

    fn ares_return_structure(
        &mut self,
        id: u64,
        house: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self.session.rule_policy().uses_elimination_results() {
            return false;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if entity.category() != crate::map::entities::EntityCategory::Structure {
            return false;
        }
        let first_owner = entity.initial_owner();
        if !self
            .houses
            .get(&first_owner)
            .is_some_and(|owner| owner.multiplay_passive())
        {
            return false;
        }
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return false;
        };
        let occupants = entity.passenger_role().occupants().count();
        let needs_engineer = object.needs_engineer;
        if !(first_owner != house || occupants > 0)
            || !object
                .building_type_ext()
                .returnable(rules.ares_building_globals().return_structures)
        {
            return false;
        }
        if occupants > 0 {
            crate::sim::passenger::garrison_eject::kill_building_occupants(
                self,
                id,
                None,
                UninitContext::new(rules).with_effects(frame_effects),
            );
        }
        if self.substrate.entities.get(id).map(|entity| entity.owner()) != Some(house)
            || first_owner == house
        {
            return false;
        }
        self.change_owner_with_rules(id, first_owner, rules, registry, frame_effects);
        if self.substrate.entities.get(id).map(|entity| entity.owner()) != Some(first_owner) {
            return false;
        }
        self.reset_orders_to_guard(id, rules, frame_effects);
        self.apply_call_follow_ups(rules, frame_effects);
        if needs_engineer {
            disable_returned_tech_building(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                id,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        true
    }
}

fn blown_up_with(
    entities: &mut EntityStore,
    capture_managers: &mut crate::sim::capture_manager::CaptureManagerStore,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    house: InternedId,
    subset: HouseBlowupSubset,
    rules: &RuleSet,
) -> bool {
    if techno_original_owner(&*entities, id) != Some(house) {
        return false;
    }
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if subset != HouseBlowupSubset::All {

        if entity.lifecycle.in_limbo() {
            return false;
        }
        let building = entity.category() == crate::map::entities::EntityCategory::Structure;
        return match subset {
            HouseBlowupSubset::Buildings => building,
            HouseBlowupSubset::Land | HouseBlowupSubset::Naval => {
                !building
                    && interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|t| t.naval == (subset == HouseBlowupSubset::Naval))
            }
            HouseBlowupSubset::All => unreachable!(),
        };
    }
    let owner = entity.owner();
    let Some(controller) = entity.seldom.mind_control.controller() else {

        return true;
    };

    if owner == house {
        return true;
    }
    !set_original_owner_to_civilian(
        entities,
        capture_managers,
        interner,
        houses,
        controller,
        id,
        rules,
    )
}

pub(crate) fn techno_original_owner(entities: &EntityStore, id: u64) -> Option<InternedId> {
    let entity = entities.get(id)?;
    if let Some(controller) = entity.seldom.mind_control.controller() {
        entities
            .get(controller)?
            .capture_manager()?
            .original_owner(id)
    } else if entity.seldom.mind_control.house_controller().is_some() {
        entity.seldom.mind_control.house_original_owner()
    } else {
        Some(entity.owner())
    }
}

pub(crate) fn house_type_is_civilian(
    interner: &StringInterner,
    houses: &Houses,
    house: InternedId,
    rules: &RuleSet,
) -> bool {
    houses.get(&house).is_some_and(|state| {
        rules.country_side_index(interner.resolve(state.house_type_id()))
            == rules.side_index("Civilian")
    })
}

pub(crate) fn civilian_side_house(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
) -> Option<InternedId> {
    houses
        .order()
        .iter()
        .copied()
        .find(|&owner| house_type_is_civilian(interner, houses, owner, rules))
}

impl Simulation {

    pub(crate) fn civilian_side_house_in_pass(&mut self, rules: &RuleSet) -> Option<InternedId> {
        civilian_side_house_in_pass(
            &self.interner,
            &self.houses,
            &mut self.civilian_house_memo,
            rules,
        )
    }
}

pub(crate) fn civilian_side_house_in_pass(
    interner: &StringInterner,
    houses: &Houses,
    civilian_house_memo: &mut crate::sim::world::house_defeat::CivilianSideHouse,
    rules: &RuleSet,
) -> Option<InternedId> {
    let key = (rules.serial(), houses.len());
    let memo = &*civilian_house_memo;
    if let Some((_, house)) = memo.answer.filter(|&(walked, _)| walked == key) {
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || house == civilian_side_house(interner, houses, rules),
            "the remembered Civilian-side house is current"
        );
        return house;
    }
    let house = civilian_side_house(interner, houses, rules);
    let memo = &mut *civilian_house_memo;
    #[cfg(any(test, feature = "test-support"))]
    {
        memo.walks += 1;
    }
    if memo.remembering {
        memo.answer = Some((key, house));
    }
    house
}

pub(crate) fn house_kind(
    interner: &StringInterner,
    houses: &Houses,
    selector: crate::rules::ares_warhead::HouseSelector,
    fallback: Option<InternedId>,
    invoker: Option<InternedId>,
    killer: Option<InternedId>,
    victim: Option<InternedId>,
    rules: &RuleSet,
    random_house: Option<InternedId>,
) -> Option<InternedId> {
    use crate::rules::ares_warhead::HouseSelector;
    match selector {
        HouseSelector::Default => fallback,
        HouseSelector::Random => random_house.or(fallback),
        HouseSelector::Invoker => invoker.or(fallback),
        HouseSelector::Killer => killer.or(fallback),
        HouseSelector::Victim => victim.or(fallback),
        HouseSelector::Civilian => civilian_side_house(interner, houses, rules),
        HouseSelector::Special | HouseSelector::Neutral => {
            let name = if selector == HouseSelector::Special {
                "Special"
            } else {
                "Neutral"
            };
            house_by_country_index(interner, houses, rules.country_index(name)?, rules)
        }
    }
}

fn set_original_owner_to_civilian(
    entities: &mut EntityStore,
    capture_managers: &mut crate::sim::capture_manager::CaptureManagerStore,
    interner: &StringInterner,
    houses: &Houses,
    controller: u64,
    victim: u64,
    rules: &RuleSet,
) -> bool {
    let Some(civilian) = civilian_side_house(interner, houses, rules) else {
        return false;
    };
    if capture_managers.get(controller).is_none()
        && let Some(entity) = entities.get(controller)
    {
        capture_managers.import_cache(entity, controller);
    }
    capture_managers.update(entities, controller, |manager| {
        manager.set_original_owner(victim, civilian);
    });
    true
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static BLOWUP_TRACE: std::cell::RefCell<Vec<EntityDamageEvent>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(any(test, feature = "test-support"))]
fn take_blowup_trace() -> Vec<EntityDamageEvent> {
    BLOWUP_TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "house_defeat_tests.rs"]
mod tests;
