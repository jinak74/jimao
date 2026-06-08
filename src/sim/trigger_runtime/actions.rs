use super::{
    ACTION_ANNOUNCE_LOSE, ACTION_ANNOUNCE_WIN, ACTION_CENTER_CAMERA,
    ACTION_CHANGE_VISIBLE_MAP_AREA, ACTION_CLEAR_ALTERNATE_BASE, ACTION_CLEAR_GLOBAL,
    ACTION_CLEAR_LOCAL, ACTION_DAMAGE_AT_WAYPOINT, ACTION_DISABLE_TRIGGER, ACTION_ENABLE_TRIGGER,
    ACTION_END_SCENARIO, ACTION_FORCE_TRIGGER, ACTION_JUMP_CAMERA, ACTION_PLAY_SOUND,
    ACTION_PLAY_SOUND_AT_WAYPOINT, ACTION_SET_ALTERNATE_BASE, ACTION_SET_GLOBAL, ACTION_SET_LOCAL,
    ACTION_SET_SUPER_CHARGE_PERCENTAGE, DefinitionReference, RuntimeAction, TagAttachment,
    TagEventInput, ThemeRequest, TriggerActionContext, TriggerEffect, parse_visible_map_area,
};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_value::crt_atoi;
use crate::sim::anim_class::trigger_drop_zone_flare;
use crate::sim::anim_class::trigger_meteor_shower;
use crate::sim::anim_class::trigger_play_anim_at_waypoint;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::publish_global_lighting;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::particles::spawn::trigger_create_particle_system_at_waypoint;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::chrono_screen::start_chrono_screen;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::lifecycle::trigger_difficulty;
use crate::sim::vision::FogState;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::emit_trigger_sound;
use crate::sim::world::grow_shroud;
use crate::sim::world::home_camera_coordinate;
use crate::sim::world::house_by_trigger_selector;
use crate::sim::world::house_cheer;
use crate::sim::world::request_player_outcome;
use crate::sim::world::reveal_talk_bubble_actor;
use crate::sim::world::set_spotlight_behavior;
use crate::sim::world::trigger_chemical_strike;
use crate::sim::world::trigger_explosion_at_waypoint;
use crate::sim::world::trigger_nuke_strike;
use crate::sim::world::trigger_play_sound_at_random_waypoint;
use crate::sim::world::trigger_play_voxel_anim_at_waypoint;
use crate::sim::world::trigger_reveal_at_waypoint;
use crate::sim::world::trigger_waypoint_coord;
use crate::sim::world::trigger_waypoint_location;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use std::collections::BTreeSet;

pub(crate) fn talk_bubble_set_object_and_frame(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    trigger_effects: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    actor: Option<u64>,
    frame: i32,
    context: crate::sim::world::UninitContext<'_>,
) {
    let actor = actor.filter(|_| frame != 0);
    let duration = if actor.is_some() {
        context.rules().general.talk_bubble_time
    } else {
        0
    };

    trigger_effects.emit_all(vec![TriggerEffect::TalkBubble {
        actor,
        value: if actor.is_some() { frame } else { 0 },
        duration,
    }]);
    if let Some(actor) = actor {

        reveal_talk_bubble_actor(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            actor,
            context,
        );
    }
}

pub(super) fn live_action_house(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    triggers: &TriggerRuntime,
    live: usize,
    value: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<crate::sim::intern::InternedId> {
    if value == 0x2325 {
        triggers.trigger(live)?.retained_house
    } else if value == -1 {
        None
    } else {
        house_by_trigger_selector(interner, session, houses, value, rules)
    }
}

impl Simulation {

    fn trigger_change_all_house_objects(
        &mut self,
        owner: crate::sim::intern::InternedId,
        target: crate::sim::intern::InternedId,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut found = false;
        for powered_pass in [false, true] {
            let mut ordinal = 0;
            while let Some(id) = self.substrate.entities.techno_registry_at(ordinal) {
                let eligible = self.substrate.entities.get(id).is_some_and(|entity| {
                    let powered = entity.category()
                        == crate::map::entities::EntityCategory::Structure
                        && self
                            .interner
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|object| object.powered || object.powered_special);
                    entity.owner() == owner && powered == powered_pass
                });
                if eligible {
                    self.change_owner_with_rules(id, target, rules, registry, effects);
                    if powered_pass {
                        self.dispatch_building_operational(id, rules, registry, effects);
                    }
                    found = true;
                }
                ordinal += 1;
            }
        }
        found
    }
}

pub(super) fn tag_contains_live_trigger(
    triggers: &TriggerRuntime,
    attachment: TagAttachment,
    live: usize,
) -> bool {
    triggers
        .attachments
        .get(&attachment)
        .and_then(|&tag| triggers.tag(tag))
        .is_some_and(|tag| tag.triggers.contains(&live))
}

impl Simulation {

    fn trigger_create_building_at_waypoint(
        &mut self,
        owner: crate::sim::intern::InternedId,
        waypoint: i32,
        type_name: &str,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(at) = self.session.waypoint_cell(waypoint) else {
            return false;
        };
        let coord = self.resolved_terrain.as_ref().and_then(|terrain| {
            let cells = NativeCellQuery::canonical(terrain);
            crate::sim::cell_kernel::native_cell_own_coords(cells.lookup(at), &cells).map(
                |(x, y, z)| crate::sim::components::DriveCoord {
                    x: x as i32,
                    y: y as i32,
                    z: z as i32,
                },
            )
        });
        let Some(coord) = coord else {
            return false;
        };
        let Some(object) = rules.object(type_name).filter(|object| {
            object.category == crate::rules::object_type::ObjectCategory::Building
        }) else {
            return false;
        };
        let Some(created) = self.construct_object_limbo_at_height(
            object.id.as_str(),
            owner,
            0,
            0,
            0,
            0,
            rules,
            frame_effects,
        ) else {
            return false;
        };
        if self
            .place_building_with_cleared_foundation(
                created,
                coord,
                0,
                rules,
                overlay_registry,
                frame_effects,
            )
            .is_none()
        {

            self.uninit_with_context(
                created,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            );
            return false;
        }
        self.grand_opening(
            created,
            false,
            false,
            rules,
            overlay_registry,
            frame_effects,
        );

        true
    }

    pub(super) fn apply_live_trigger_action(
        &mut self,
        action: &RuntimeAction,
        context: TriggerActionContext,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if self.trigger_runtime.stop_before_action == Some(action.entry.kind) {
            std::panic::panic_any(action.entry.kind);
        }
        #[cfg(any(test, feature = "test-support"))]
        self.trigger_runtime
            .action_trace
            .push((action.entry.kind, action.value.unwrap_or(0)));

        if action.entry.kind == ACTION_FORCE_TRIGGER {
            if let Some(DefinitionReference::Trigger(target)) = action.reference {
                let mut ordinal = 0;
                while ordinal < self.trigger_runtime.trigger_order.len() {
                    let live = self.trigger_runtime.trigger_order[ordinal];
                    if self
                        .trigger_runtime
                        .trigger(live)
                        .is_some_and(|trigger| trigger.type_index == target)
                    {
                        self.spring_live_trigger(
                            live,
                            TagEventInput::default(),
                            effects,
                            rules,
                            overlay_registry,
                            frame_effects,
                        );
                    }
                    ordinal += 1;
                }
            }
            return true;
        }
        self.execute_live_trigger_action(
            action,
            context,
            effects,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    #[inline(never)]
    fn execute_live_trigger_action(
        &mut self,
        action: &RuntimeAction,
        context: TriggerActionContext,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {

        let ares = rules.ares_form();
        if ares
            && let Some(handled) = self.ares_execute_action(
                action,
                context,
                effects,
                rules,
                overlay_registry,
                frame_effects,
            )
        {
            return handled;
        }
        let reference = action.reference;
        let value = action.value;
        let sound = action.sound.as_ref();
        let action = &action.entry;
        match action.kind {
            6 => {

                let (Some(live), Some(value)) = (context.live_index, value) else {
                    return false;
                };
                let Some(owner) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                ) else {
                    return false;
                };
                crate::sim::house_strategy::all_to_hunt(
                    self,
                    rules,
                    owner,
                    overlay_registry,
                    frame_effects,
                );
            }
            74 | 75 => {

                let (Some(live), Some(value)) = (context.live_index, value) else {
                    return false;
                };
                let Some(house) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                )
                .and_then(|owner| self.houses.get_mut(&owner)) else {
                    return false;
                };
                house.set_ai_triggers_active(action.kind == 74);
            }
            9 => {

                let (Some(live), Some(value)) = (context.live_index, value) else {
                    return false;
                };
                let Some(house) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                )
                .and_then(|owner| self.houses.get_mut(&owner)) else {
                    return false;
                };
                house.strategy_emergency_mut().set_state_four();
            }
            12 => {

                if let Some(DefinitionReference::Trigger(target)) = reference {
                    for ordinal in (0..self.trigger_runtime.trigger_order.len()).rev() {
                        let live = self.trigger_runtime.trigger_order[ordinal];
                        if self
                            .trigger_runtime
                            .trigger(live)
                            .is_some_and(|trigger| trigger.type_index == target)
                        {
                            Self::mark_live_trigger_for_delete(
                                &mut self.substrate,
                                &mut self.trigger_runtime,
                                live,
                            );
                        }
                    }
                }
            }
            70 => {

                if let Some(DefinitionReference::Tag(target)) = reference {
                    let mut ordinal = 0;
                    while ordinal < self.trigger_runtime.tag_order.len() {
                        let live = self.trigger_runtime.tag_order[ordinal];
                        if self
                            .trigger_runtime
                            .tag(live)
                            .is_some_and(|tag| tag.type_index == target)
                        {
                            self.delete_live_tag(live, rules, 1, self.session.started());
                        } else {
                            ordinal += 1;
                        }
                    }
                }
            }
            38 => {

                let (Some(live), Some(source), Some(value)) =
                    (context.live_index, context.incoming_house, value)
                else {
                    return false;
                };
                let Some(target) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                ) else {
                    return false;
                };
                make_enemy(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.house_alliances,
                    &mut self.sound_events,
                    &self.projectiles,
                    &self.team_script_vm,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    source,
                    target,
                    rules,
                    frame_effects,
                    false,
                );
                make_enemy(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.house_alliances,
                    &mut self.sound_events,
                    &self.projectiles,
                    &self.team_script_vm,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    target,
                    source,
                    rules,
                    frame_effects,
                    false,
                );
            }
            23..=27 => {
                use crate::sim::scenario_session::ScenarioTimerAction;
                let seconds = value.unwrap_or(0);
                self.session.change_scenario_timer(match action.kind {
                    23 => ScenarioTimerAction::Start,
                    24 => ScenarioTimerAction::Stop,
                    25 => ScenarioTimerAction::Extend(seconds),
                    26 => ScenarioTimerAction::Shorten(seconds),
                    27 => ScenarioTimerAction::Set(seconds),
                    _ => unreachable!(),
                });
            }
            103 => self.session.set_scenario_timer_caption(action.csf_label()),
            20 => {

                let request = if (self.session.execution_topology().is_lockstep()
                    || value.is_none())
                    && action.params.first().map_or(0, |v| crt_atoi(v)) == 8
                {
                    ThemeRequest::Name(action.params.get(1).cloned().unwrap_or_default())
                } else {
                    ThemeRequest::Index(value.unwrap_or(-1))
                };
                effects.push(TriggerEffect::MusicTheme { request });
            }
            0 => {

            }
            3 | 13 => {

                let (Some(live), Some(value)) = (context.live_index, value) else {
                    return false;
                };
                let Some(owner) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                ) else {
                    return false;
                };
                if let Some(house) = self.houses.get_mut(&owner) {
                    if action.kind == 13 {
                        house.enable_scripted_autocreate();
                    } else {
                        house.enable_scripted_production();
                    }
                }
            }
            10 => {

                effects.push(TriggerEffect::FullscreenMovie {
                    index: value.unwrap_or(0),
                });
            }
            31 => grow_shroud(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.display,
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &mut self.reveal_viewers,
                &self.path_grid,
                &self.resolved_terrain,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            ),
            51 => {

                self.trigger_reshroud_map(context.incoming_house, rules);
            }
            113 => {

                let (Some(live), Some(value)) = (context.live_index, value) else {
                    return false;
                };
                let Some(owner) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                ) else {
                    return false;
                };
                house_cheer(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.super_weapons,
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    owner,
                    rules,
                    frame_effects,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
            52 => {

                let Some(live) = context.live_index else {
                    return false;
                };
                let mut matched = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.building_registry_at(ordinal) {
                    let light = self
                        .substrate
                        .entities
                        .get(id)
                        .filter(|e| {
                            e.health.current() > 0
                                && e.lifecycle.object_alive()
                                && e.lifecycle.cell_marked()
                                && !e.lifecycle.in_limbo()
                        })
                        .filter(|e| {
                            self.object_type(e.type_ref(), rules)
                                .is_some_and(|o| o.has_spotlight)
                        })
                        .and_then(|e| e.building.building_light.light());
                    if let Some(light) = light
                        && tag_contains_live_trigger(
                            &self.trigger_runtime,
                            TagAttachment::Object(id),
                            live,
                        )
                    {
                        set_spotlight_behavior(
                            &self.substrate.occupancy,
                            &self.substrate.entities,
                            &mut self.substrate.spotlights,
                            &self.interner,
                            &self.house_alliances,
                            self.resolved_terrain.as_ref(),
                            &self.shared_cell_dummy,
                            light,
                            value.unwrap_or(0),
                        );
                        matched = true;
                    }
                    ordinal += 1;
                }
                return matched;
            }
            60 => {

                let Some(live) = context.live_index else {
                    return false;
                };
                let mut matched = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.building_registry_at(ordinal) {
                    let eligible = self.substrate.entities.get(id).is_some_and(|entity| {
                        entity.category() == crate::map::entities::EntityCategory::Structure
                            && entity.lifecycle.object_alive()
                            && entity.lifecycle.cell_marked()
                            && !entity.lifecycle.in_limbo()
                    });
                    if eligible
                        && tag_contains_live_trigger(
                            &self.trigger_runtime,
                            TagAttachment::Object(id),
                            live,
                        )
                    {
                        crate::sim::production::sell_back(
                            self,
                            rules,
                            id,
                            crate::sim::production::SellOrder::Computer,
                            overlay_registry,
                            frame_effects,
                        );
                        matched = true;
                    }
                    ordinal += 1;
                }
                return matched;
            }
            61 | 62 => {

                let Some(live) = context.live_index else {
                    return false;
                };
                let online = action.kind == 62;
                let mut matched = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.building_registry_at(ordinal) {
                    let eligible = self.substrate.entities.get(id).is_some_and(|entity| {
                        entity.lifecycle.object_alive()
                            && entity.lifecycle.cell_marked()
                            && !entity.lifecycle.in_limbo()
                            && entity.building_online() != online
                    });
                    if eligible
                        && tag_contains_live_trigger(
                            &self.trigger_runtime,
                            TagAttachment::Object(id),
                            live,
                        )
                    {
                        if online {
                            self.go_building_online(id, rules, frame_effects);
                        } else {
                            self.go_building_offline(id, rules, frame_effects);
                        }
                        matched = true;
                    }
                    ordinal += 1;
                }
                return matched;
            }
            91 => {

                let Some(live) = context.live_index else {
                    return false;
                };
                let mut found = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.infantry_registry_at(ordinal) {
                    let eligible = self.substrate.entities.get(id).is_some_and(|entity| {
                        entity.lifecycle.object_alive()
                            && entity.lifecycle.cell_marked()
                            && !entity.lifecycle.in_limbo()
                            && tag_contains_live_trigger(
                                &self.trigger_runtime,
                                TagAttachment::Object(id),
                                live,
                            )
                    });
                    if eligible {
                        self.substrate
                            .entities
                            .get_mut(id)
                            .expect("the eligibility check read this entity just above")
                            .infantry
                            .as_mut()
                            .expect("Infantry constructor owns its runtime")
                            .make_psycho();
                        found = true;
                    }
                    ordinal += 1;
                }
                return found;
            }
            81..=84 => {
                use crate::map::entities::EntityCategory;
                use crate::sim::mission::{MissionId, MissionType};

                let mut ordinal = 0;
                while let Some(id) = if matches!(action.kind, 81 | 84) {
                    self.substrate.entities.techno_registry_at(ordinal)
                } else {
                    self.substrate.entities.foot_registry_at(ordinal)
                } {
                    let eligible = self.substrate.entities.get(id).is_some_and(|entity| {
                        let mission = entity.mission.effective().known();
                        entity.lifecycle.object_alive()
                            && entity.lifecycle.cell_marked()
                            && if action.kind == 81 {
                                entity.category() != EntityCategory::Structure
                                    && matches!(
                                        mission,
                                        Some(MissionType::Sleep | MissionType::Harmless)
                                    )
                                    && context.live_index.is_some_and(|live| {
                                        tag_contains_live_trigger(
                                            &self.trigger_runtime,
                                            TagAttachment::Object(id),
                                            live,
                                        )
                                    })
                            } else {
                                entity.health.current() > 0
                                    && !entity.lifecycle.in_limbo()
                                    && if action.kind == 84 {
                                        entity.object_group() == value.unwrap_or(0)
                                            && matches!(
                                                mission,
                                                Some(MissionType::Sleep | MissionType::Harmless)
                                            )
                                    } else if action.kind == 82 {
                                        mission == Some(MissionType::Sleep)
                                            && Some(entity.owner()) != context.incoming_house
                                    } else {
                                        mission == Some(MissionType::Harmless)
                                            && Some(entity.owner()) == context.incoming_house
                                    }
                            }
                    });
                    if eligible && let Some(entity) = self.substrate.entities.get_mut(id) {

                        crate::sim::mission::authority::queue_entity_mission_deferred(
                            entity,
                            MissionId::from_known(MissionType::Guard),
                        );
                    }
                    ordinal += 1;
                }

            }
            32 => {

                let Some(live) = context.live_index else {
                    return false;
                };
                let Some(c4_name) = rules
                    .warhead(&rules.bridge_warheads.c4_name)
                    .map(|warhead| warhead.id.as_str())
                else {
                    return false;
                };
                let c4 = self.interner.intern(c4_name);
                let mut matched = false;

                let mut refused: BTreeSet<u64> = BTreeSet::new();
                loop {
                    let mut visited_match = false;
                    let mut ordinal = 0;
                    while let Some(id) = self.substrate.entities.techno_registry_at(ordinal) {
                        if refused.contains(&id) {
                            ordinal += 1;
                            continue;
                        }
                        let health = self.substrate.entities.get(id).and_then(|entity| {
                            (entity.health.current() > 0
                                && entity.lifecycle.object_alive()
                                && entity.lifecycle.cell_marked()
                                && !entity.lifecycle.in_limbo())
                            .then_some(entity.health.current())
                        });
                        let Some(health) = health.filter(|_| {
                            tag_contains_live_trigger(
                                &self.trigger_runtime,
                                TagAttachment::Object(id),
                                live,
                            )
                        }) else {
                            ordinal += 1;
                            continue;
                        };
                        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                            id,
                            health,
                            0,
                            crate::sim::combat::RAD_NO_ATTACKER,
                            None,
                            c4,
                            crate::sim::combat::ReceiverCallFlags {
                                ignore_defenses: true,
                                arg6: false,
                            },
                        );
                        self.commit_direct_damage_receiver(
                            rules,
                            overlay_registry,
                            event,
                            frame_effects,
                        );

                        if ares {
                            if self.substrate.entities.get(id).is_some_and(|entity| {
                                entity.health.current() > 0 && entity.lifecycle.object_alive()
                            }) {
                                ordinal += 1;
                                continue;
                            }
                        } else if self
                            .substrate
                            .entities
                            .get(id)
                            .is_some_and(|entity| entity.health.current() >= health)
                        {
                            refused.insert(id);
                        }
                        matched = true;
                        visited_match = true;

                    }
                    if !visited_match {
                        break;
                    }
                }

                if context.input.cell != (0, 0) && self.resolved_terrain.is_some() {
                    let mut driver =
                        crate::sim::world::bridge_orchestrator::BridgeDamageDrivers::new(
                            self,
                            rules,
                            frame_effects.reborrow(),
                        );
                    for _ in 0..4 {
                        if driver.apply_damage_to_cell(context.input.cell) {
                            break;
                        }
                    }
                    if driver.collapsed() {
                        effects.push(TriggerEffect::BridgeStateChanged);
                    }

                }
                return matched;
            }
            116 => {

                return self.trigger_stop_sound_at_waypoint(
                    action.waypoint_index,
                    rules,
                    frame_effects,
                );
            }
            118 => {

                self.trigger_clear_all_smudges(rules);
            }
            125 => {
                let (Some(owner), Some(waypoint)) = (context.incoming_house, action.waypoint_index)
                else {
                    return false;
                };
                return self.trigger_create_building_at_waypoint(
                    owner,
                    waypoint as i32,
                    action.inline_type_name(),
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            111 => {

                let Some(live) = context.live_index else {
                    return false;
                };
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.techno_registry_at(ordinal) {
                    let eligible = self.substrate.entities.get(id).is_some_and(|e| {
                        e.category() == crate::map::entities::EntityCategory::Structure
                            && e.lifecycle.object_alive()
                            && e.lifecycle.cell_marked()
                            && !e.lifecycle.in_limbo()
                    });
                    if eligible
                        && tag_contains_live_trigger(
                            &self.trigger_runtime,
                            TagAttachment::Object(id),
                            live,
                        )
                    {
                        crate::sim::passenger::garrison_eject::sell_building_occupants(
                            self,
                            rules,
                            id,
                            crate::sim::passenger::garrison_eject::GarrisonEjectMode::Release,
                            frame_effects,
                        );
                        return true;
                    }
                    ordinal += 1;
                }
                return false;
            }
            126 | 130 => {

                let (Some(live), Some(value)) = (context.live_index, value) else {
                    return false;
                };
                let owner = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                );
                let Some(owner) = owner else {
                    return false;
                };
                self.restore_initial_house_technos(
                    owner,
                    action.kind == 126,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            119..=122 => {

                let (Some(live), Some(value)) = (context.live_index, value) else {
                    return false;
                };
                let owner = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                );
                let Some(owner) = owner else {
                    return false;
                };
                use crate::sim::world::HouseBlowupSubset;
                let subset = match action.kind {
                    119 => HouseBlowupSubset::All,
                    120 => HouseBlowupSubset::Buildings,
                    121 => HouseBlowupSubset::Land,
                    122 => HouseBlowupSubset::Naval,
                    _ => unreachable!(),
                };
                self.house_blowup(owner, subset, rules, overlay_registry, frame_effects);
            }
            37 => {

                let (Some(live), Some(owner), Some(value)) =
                    (context.live_index, context.incoming_house, value)
                else {
                    return false;
                };
                let Some(selected) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                ) else {
                    return false;
                };

                self.make_ally(
                    owner,
                    selected,
                    rules,
                    overlay_registry,
                    frame_effects,
                    false,
                );
                self.make_ally(
                    selected,
                    owner,
                    rules,
                    overlay_registry,
                    frame_effects,
                    false,
                );
            }
            123 | 124 => {

                let (Some(live), Some(owner), Some(value)) =
                    (context.live_index, context.incoming_house, value)
                else {
                    return false;
                };
                let Some(selected) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                ) else {
                    return false;
                };
                self.control_house_buildings(
                    owner,
                    selected,
                    action.kind == 124,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            36 => {
                let (Some(live), Some(owner), Some(value)) =
                    (context.live_index, context.incoming_house, value)
                else {
                    return false;
                };
                let Some(target) = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                ) else {
                    return false;
                };
                return self.trigger_change_all_house_objects(
                    owner,
                    target,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            14 => {

                let (Some(live_index), Some(value)) = (context.live_index, value) else {
                    return false;
                };
                let target = live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live_index,
                    value,
                    rules,
                );
                let Some(target) = target else {
                    return false;
                };
                let mut found = false;
                let mut ordinal = 0;
                while let Some(id) = self.substrate.entities.techno_registry_at(ordinal) {
                    let eligible = self.substrate.entities.get(id).is_some_and(|entity| {
                        entity.lifecycle.object_alive()
                            && entity.lifecycle.cell_marked()
                            && !entity.lifecycle.in_limbo()
                    });
                    let attached = tag_contains_live_trigger(
                        &self.trigger_runtime,
                        TagAttachment::Object(id),
                        live_index,
                    );
                    if eligible && attached {

                        self.change_owner_with_rules(
                            id,
                            target,
                            rules,
                            overlay_registry,
                            frame_effects,
                        );
                        found = true;
                    }
                    ordinal += 1;
                }
                return found;
            }
            16 => {
                return self.trigger_reveal_entire_map(
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            5 => {
                let Some(DefinitionReference::Team(team)) = reference else {
                    return false;
                };

                let type_id = self
                    .interner
                    .intern(&self.trigger_runtime.definitions.team_types[team]);
                self.destroy_teams_of_type(type_id, rules, frame_effects);
            }
            104 => {

                if let Some(DefinitionReference::Team(team)) = reference {
                    let team_id = self
                        .interner
                        .intern(&self.trigger_runtime.definitions.team_types[team]);
                    Self::flash_teams_of_type(
                        &mut self.substrate,
                        &self.team_script_vm,
                        team_id,
                        value.unwrap_or(0),
                    );
                }
            }
            4 | 7 | 80 | 107 => {
                let Some(DefinitionReference::Team(team)) = reference else {
                    return false;
                };
                let team_id = self
                    .interner
                    .intern(&self.trigger_runtime.definitions.team_types[team]);
                if action.kind == 4 {
                    return self
                        .trigger_create_team(team_id, rules, overlay_registry, frame_effects)
                        .is_some();
                }

                let waypoint = if matches!(action.kind, 80 | 107) {
                    let Some(waypoint) = action.waypoint_index else {
                        return false;
                    };
                    waypoint as i32
                } else {
                    -1
                };
                if matches!(action.kind, 80 | 107) && waypoint == -1 {
                    return false;
                }

                let (result, recent_event) = if action.kind == 107 {
                    self.spawn_chrono_team_reinforcements(
                        team_id,
                        waypoint,
                        rules,
                        overlay_registry,
                        frame_effects,
                    )
                } else {
                    self.spawn_team_reinforcements(
                        team_id,
                        waypoint,
                        rules,
                        overlay_registry,
                        frame_effects,
                    )
                };
                if let Some(cell) = recent_event {
                    effects.push(TriggerEffect::RecentEventCell { cell });
                }
                return result;
            }
            11 => {

                let label = action.csf_label();
                if !label.is_empty() {
                    effects.push(TriggerEffect::LocalizedMessage {
                        csf_label: label.to_string(),
                    });
                }
            }
            17 => {
                let Some(waypoint) = value else {
                    return false;
                };
                return trigger_reveal_at_waypoint(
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
                    &self.path_grid,
                    self.resolved_terrain.as_ref(),
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    waypoint,
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            108 => {

                let (Some(registry), Some(value), Some(waypoint)) =
                    (overlay_registry, value, action.waypoint_index)
                else {
                    return false;
                };
                let Some(cell) = self.session.waypoint_cell(waypoint as i32) else {
                    return false;
                };
                return crate::sim::crates::place_crate(
                    self,
                    rules,
                    registry,
                    cell,
                    (value != 20).then_some(value as u8),
                )
                .unwrap_or_else(|error| {
                    log::error!("Trigger crate placement failed: {error}");
                    false
                });
            }
            101 => {
                let Some(waypoint) = value else {
                    return false;
                };
                return self.trigger_conceal_at_waypoint(
                    waypoint,
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            18 => {
                let Some(waypoint) = value else {
                    return false;
                };
                return self.trigger_reveal_zone_at_waypoint(
                    waypoint,
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            ACTION_PLAY_SOUND => {

                if let Some(sound_id) = sound {
                    emit_trigger_sound(
                        &mut self.sound_events,
                        sound_id,
                        super::super::world::TriggerSoundTarget::Centered,
                    );
                    frame_effects.flush_sound(|| self.client_world(), rules);
                }
            }
            55 => {

                let Some(cell) = action
                    .waypoint_index
                    .and_then(|waypoint| self.session.waypoint_cell(waypoint as i32))
                else {
                    return false;
                };
                if let Ok(kind) = crate::sim::radar::RadarEventType::try_from(value.unwrap_or(0)) {
                    self.sound_events.emit(SimSoundEvent::RadarEvent {
                        radar: crate::sim::radar::RadarEventRequest::new(
                            kind,
                            cell.0 as u16,
                            cell.1 as u16,
                        ),
                    });
                    frame_effects.flush_sound(|| self.client_world(), rules);
                }
            }
            100 | 117 => {

                effects.push(TriggerEffect::RadarMovie {
                    index: value.unwrap_or(0),
                    pause_simulation: action.kind == 117,
                });
            }
            114 => {
                let index = value.unwrap_or(0);
                if !(0..4).contains(&index) {
                    return false;
                }
                effects.push(TriggerEffect::SelectSidebarTab { index });

            }
            115 => {

                let Some(object) = rules.native_techno_type_exact(action.inline_type_name()) else {
                    return false;
                };
                let Some(type_index) = rules.type_array_index(object.category, &object.id) else {
                    return true;
                };
                effects.push(TriggerEffect::FlashSidebarCameo {
                    category: crate::sim::production::category_for_object(object),
                    type_index,
                    duration: value.unwrap_or(0),
                    frame: self.session.binary_frame() as i32,
                });
            }
            139 => {

                let Some(owner) = context.incoming_house else {
                    return false;
                };
                self.power_states
                    .house_mut(owner)
                    .start_radar_outage(self.session.binary_frame(), value.unwrap_or(0));
            }
            128 => {

                let (Some(owner), Some(waypoint)) = (context.incoming_house, action.waypoint_index)
                else {
                    return false;
                };
                let Some(cell) = self.session.waypoint_cell(waypoint as i32) else {
                    return false;
                };
                let shifted =
                    self.chronoshift_house_to(owner, cell, rules, overlay_registry, frame_effects);
                self.apply_call_follow_ups(rules, frame_effects);
                return shifted.map_or_else(
                    |error| {
                        log::debug!("Action128: {error}");
                        false
                    },
                    |_| true,
                );
            }
            127 => {

                start_chrono_screen(
                    &mut self.session,
                    &mut self.lighting_sources,
                    &self.lightning_storm,
                    &self.psychic_dominator,
                    value.unwrap_or(0),
                    effects,
                );
            }
            131 => {

                let Some(owner) = context.incoming_house else {
                    return false;
                };
                let ids: Vec<_> = self
                    .houses
                    .get(&owner)
                    .map(|house| {
                        house
                            .base_projection()
                            .buildings()
                            .iter()
                            .rev()
                            .copied()
                            .collect()
                    })
                    .unwrap_or_default();
                for id in ids {
                    let matches = self.substrate.entities.get(id).is_some_and(|entity| {
                        self.resolve(entity.type_ref()) == action.inline_type_name()
                    });
                    if matches && let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.flashing.start(value.unwrap_or(0));
                    }
                }
            }
            21 => {
                let Some(index) = value else {
                    return false;
                };
                if self.session.execution_topology().is_lockstep()
                    && action.params.first().map_or(0, |v| crt_atoi(v)) != 7
                    && action.params.first().map_or(0, |v| crt_atoi(v)) != 8
                {
                    if let Some(reference) = sound {
                        self.sound_events.emit(SimSoundEvent::TriggerAudio {
                            reference: reference.clone(),
                            target: super::super::world::TriggerSoundTarget::Eva,
                        });
                    }
                } else {
                    self.sound_events.emit(SimSoundEvent::TriggerEva { index });
                }
                frame_effects.flush_sound(|| self.client_world(), rules);
            }
            59 => {
                let (Some(registry), Some(waypoint)) = (overlay_registry, value) else {
                    return false;
                };
                return Self::trigger_reduce_tiberium_at_waypoint(
                    &self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.substrate,
                    &mut self.resolved_terrain,
                    &mut self.overlay_grid,
                    &mut self.dirty_cells,
                    waypoint,
                    rules,
                    registry,
                );
            }
            85 => {

                self.session.set_vein_growth(value.unwrap_or(0));
            }
            110 => {
                effects.extend(Vec::from(self.session.pause_scenario(value.unwrap_or(0))));

                if let Some(mut consumed) = frame_effects.prefix_effects_consumer() {
                    effects.retain(|effect| !consumed(effect));
                }
            }
            87 => {

                let Some(value) = value else {
                    return false;
                };
                self.session.set_ice_growth(value);
            }
            97 => {

                self.session.toggle_train_crate();
            }
            86 => {
                let Some(value) = value else {
                    return false;
                };
                self.ore_growth_config.set_enabled_from_trigger(value);
            }
            88 => {
                let (Some(index), Some(waypoint)) = (value, action.waypoint_index) else {
                    return false;
                };
                return trigger_create_particle_system_at_waypoint(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.session,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    self.resolved_terrain.as_ref(),
                    self.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    index,
                    waypoint as i32,
                    rules,
                );
            }
            89 => {
                let Some(waypoint) = action.waypoint_index else {
                    return false;
                };
                return Self::trigger_mark_particle_systems_done_at_waypoint(
                    &self.session,
                    &mut self.substrate,
                    waypoint as i32,
                );
            }
            30 => {
                let (Some(owner), Some(value)) = (context.incoming_house, value) else {
                    return false;
                };
                return self.trigger_auto_base_building(
                    owner,
                    value,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            35 => {

                let Some(owner) = context.incoming_house else {
                    return true;
                };
                let Some(value) = value else { return false };
                let Some(house) = self.houses.get_mut(&owner) else {
                    return false;
                };
                house.set_preferred_super_weapon_target_kind(value);
            }
            76..=79 => {

                let Some(owner) = context.incoming_house else {
                    return true;
                };
                let Some(value) = value else { return false };
                let Some(house) = self.houses.get_mut(&owner) else {
                    return false;
                };
                match action.kind {
                    76 => house.team_creation_mut().set_trigger_ratio(value),
                    77 => house.set_aircraft_team_ratio(value),
                    78 => house.set_infantry_team_ratio(value),
                    79 => house.set_unit_team_ratio(value),
                    _ => unreachable!(),
                }
            }
            8 => {
                let Some(waypoint) = action.waypoint_index else {
                    return false;
                };
                return trigger_drop_zone_flare(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    waypoint as i32,
                );
            }
            98 => {
                return trigger_play_sound_at_random_waypoint(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    sound,
                    rules,
                    frame_effects,
                );
            }
            41 => {
                let (Some(index), Some(waypoint)) = (value, action.waypoint_index) else {
                    return false;
                };
                return trigger_play_anim_at_waypoint(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.houses,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    index,
                    waypoint as i32,
                    context.incoming_house,
                );
            }
            43 => {
                let (Some(index), Some(waypoint)) = (value, action.waypoint_index) else {
                    return false;
                };
                return trigger_play_voxel_anim_at_waypoint(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &self.resolved_terrain,
                    self.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    rules,
                    index,
                    waypoint as i32,
                );
            }
            58 => {
                let (Some(intensity), Some(waypoint)) = (value, action.waypoint_index) else {
                    return false;
                };
                return trigger_meteor_shower(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    intensity,
                    waypoint as i32,
                );
            }
            42 => {
                let (Some(index), Some(waypoint)) = (value, action.waypoint_index) else {
                    return false;
                };
                if trigger_explosion_at_waypoint(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.combat_light_requests,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.houses,
                    &self.effect_anims,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &self.lightning_storm,
                    &mut self.alpha_shapes,
                    rules,
                    index,
                    waypoint as i32,
                )
                .is_none()
                {
                    return false;
                }
                self.apply_call_follow_ups(rules, frame_effects);
            }
            94 => {
                let Some(waypoint) = action.waypoint_index else {
                    return false;
                };
                return self.trigger_ion_blast(waypoint as i32);
            }
            95 => {
                let Some(waypoint) = action.waypoint_index else {
                    return false;
                };
                let fired = trigger_nuke_strike(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    waypoint as i32,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                return fired;
            }
            96 => {
                let Some(waypoint) = action.waypoint_index else {
                    return false;
                };
                let fired = trigger_chemical_strike(
                    self.playfield_bounds(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &mut self.native_unique_ids,
                    self.resolved_terrain.as_ref(),
                    &self.shared_cell_dummy,
                    rules,
                    waypoint as i32,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                return fired;
            }
            109 => {
                let Some(waypoint) = action.waypoint_index else {
                    return false;
                };
                return crate::sim::superweapon::iron_curtain::at_waypoint(
                    self,
                    rules,
                    waypoint as i32,
                    frame_effects,
                );
            }
            46 | 47 => {
                let locked = action.kind == 46;
                if locked {

                    effects.push(TriggerEffect::CancelPlacementModes);
                }
                let was_locked = if locked {
                    self.session.lock_input()
                } else {
                    self.session.unlock_input()
                };
                effects.push(TriggerEffect::InputLockChanged { locked, was_locked });
            }
            ACTION_ENABLE_TRIGGER | ACTION_DISABLE_TRIGGER => {
                if let Some(DefinitionReference::Trigger(target)) = reference {
                    let difficulty = trigger_difficulty(&self.session, &self.trigger_runtime);
                    let mut ordinal = 0;
                    while ordinal < self.trigger_runtime.trigger_order.len() {
                        let live = self.trigger_runtime.trigger_order[ordinal];
                        if self
                            .trigger_runtime
                            .trigger(live)
                            .is_some_and(|t| t.type_index == target)
                        {
                            match action.kind {
                                ACTION_ENABLE_TRIGGER => {
                                    if self.trigger_runtime.definitions.trigger_types[target]
                                        .admits_difficulty(difficulty)
                                    {
                                        self.trigger_runtime.triggers[live]
                                            .as_mut()
                                            .expect("the scan read this live Trigger just above")
                                            .enabled = true;
                                        Self::reset_trigger_timers(
                                            &self.session,
                                            &mut self.scenario_rng,
                                            &mut self.trigger_runtime,
                                            live,
                                        );
                                    }
                                }
                                ACTION_DISABLE_TRIGGER => {
                                    self.trigger_runtime.triggers[live]
                                        .as_mut()
                                        .expect("the scan read this live Trigger just above")
                                        .enabled = false;
                                }
                                _ => unreachable!(),
                            }
                        }
                        ordinal += 1;
                    }
                }
            }
            ACTION_SET_GLOBAL | ACTION_CLEAR_GLOBAL | ACTION_SET_LOCAL | ACTION_CLEAR_LOCAL => {
                let global = matches!(action.kind, ACTION_SET_GLOBAL | ACTION_CLEAR_GLOBAL);
                if let Some(index) = value {
                    Self::set_trigger_variable(
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.trigger_runtime,
                        global,
                        index,
                        matches!(action.kind, ACTION_SET_GLOBAL | ACTION_SET_LOCAL),
                    );
                }
            }
            142..=144 => {
                let Some(value) = value else {
                    return false;
                };

                let rgb = self
                    .session
                    .lighting_mut()
                    .retint_normal_component((action.kind - 142) as usize, value);
                publish_global_lighting(
                    &self.session,
                    &mut self.lighting_sources,
                    &self.lightning_storm,
                    &self.psychic_dominator,
                    crate::sim::light_sources::PaletteUpdate::Normal(rgb),
                );
            }
            73 => {
                let Some(value) = value else {
                    return false;
                };
                let storm = crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm);
                self.session.lighting_mut().set_ambient_light(value, storm);
            }
            64..=66 => {
                let Some(waypoint) = value else {
                    return false;
                };

                let Some([x, y, z]) = trigger_waypoint_location(
                    &self.session,
                    self.resolved_terrain.as_ref(),
                    waypoint,
                ) else {
                    return false;
                };
                let warhead_ref = self.interner.intern(&rules.bridge_warheads.c4_name);
                self.combat_light_requests
                    .emit(crate::sim::combat::CombatLightRequest::Impact {
                        target_id: None,
                        damage: match action.kind {
                            64 => 50,
                            65 => 100,
                            _ => 300,
                        },
                        warhead_ref,
                        coord: crate::sim::projectile::ProjectileCoord::new(x, y, z),
                        force_create: false,
                        flags: 0,
                    });
            }
            71 | 72 => {
                let Some(bits) = value else {
                    return false;
                };
                self.session
                    .lighting_mut()
                    .set_ambient_change_input(action.kind == 72, bits);
            }
            ACTION_DAMAGE_AT_WAYPOINT => {
                let Some(waypoint) = value else {
                    return false;
                };
                let Some(changed) = crate::sim::world::bridge_orchestrator::damage_at_waypoint(
                    self,
                    rules,
                    waypoint,
                    overlay_registry,
                    frame_effects,
                ) else {
                    return false;
                };
                if changed {
                    effects.push(TriggerEffect::BridgeStateChanged);
                }
            }
            ACTION_CHANGE_VISIBLE_MAP_AREA => {

                if let Some(raw_local_size) = parse_visible_map_area(&action.params) {
                    let _ = self.change_visible_map_area(
                        raw_local_size,
                        crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                    );
                }
            }
            145 => {

                let coord = {
                    let network = self.session.execution_topology().is_lockstep();
                    let cells = self.resolved_terrain.as_ref().map(|terrain| {
                        crate::map::resolved_terrain::NativeCellQuery::for_local_input(
                            terrain, network,
                        )
                    });
                    home_camera_coordinate(
                        &self.substrate.entities,
                        &self.interner,
                        &self.production,
                        &self.session,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        rules,
                        cells.as_ref(),
                    )
                };
                effects.push(TriggerEffect::HomeCamera { coord });
            }
            ACTION_CENTER_CAMERA | ACTION_JUMP_CAMERA => {

                let Some(coord) = action.waypoint_index.and_then(|index| {
                    trigger_waypoint_coord(
                        &self.session,
                        self.resolved_terrain.as_ref(),
                        index as i32,
                    )
                }) else {
                    return false;
                };
                let velocity = if action.kind == ACTION_CENTER_CAMERA {
                    let Some(velocity) = value else { return false };
                    Some(velocity)
                } else {
                    None
                };
                effects.push(TriggerEffect::CameraAtCoord { coord, velocity });
            }
            ACTION_PLAY_SOUND_AT_WAYPOINT => {
                return self.trigger_play_sound_at_waypoint(
                    sound,
                    action.waypoint_index,
                    rules,
                    frame_effects,
                );
            }
            105 => {

                let actor = if let Some(DefinitionReference::Team(index)) = reference {
                    let name = &self.trigger_runtime.definitions.team_types[index];
                    let Some(team_type) = self.interner.get(name) else {
                        return false;
                    };
                    let Some(team) = self.team_script_vm.first_team_of_type(team_type) else {
                        return false;
                    };
                    team.members().next()
                } else {
                    None
                };

                self.publish_trigger_effects(std::mem::take(effects));
                talk_bubble_set_object_and_frame(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.trigger_effects,
                    &mut self.houses,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    actor,
                    value.unwrap_or(0),
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            106 => {

                let Some(value) = value else {
                    return false;
                };
                self.set_object_type_tech_level(action.inline_type_name(), value, rules);
            }
            33 | 34 | ACTION_SET_SUPER_CHARGE_PERCENTAGE | 132..=134 => {

                let Some(owner) = context.incoming_house else {
                    return false;
                };
                let Some(index) = value.and_then(|value| usize::try_from(value).ok()) else {
                    return false;
                };

                let Some(name) = rules.super_weapon_order.get(index) else {
                    return false;
                };
                let Some(type_id) = self.interner.get(name) else {
                    return false;
                };
                let Some(instance) = self.super_weapons.instance_mut(&owner, &type_id) else {
                    return false;
                };
                match action.kind {
                    33 | 34 => {
                        return crate::sim::superweapon::trigger_grant_super(
                            &self.interner,
                            &self.session,
                            &mut self.substrate,
                            &self.houses,
                            &mut self.super_weapons,
                            rules,
                            owner,
                            type_id,
                            action.kind == 33,
                        );
                    }
                    132 => instance.set_recharge_time(action.auxiliary_value()),
                    133 => instance.reset_recharge_time(),
                    134 => crate::sim::superweapon::reset_super(
                        &self.interner,
                        &self.session,
                        &mut self.substrate,
                        &mut self.sound_events,
                        &mut self.super_weapons,
                        rules,
                        owner,
                        name,
                    ),
                    _ => {
                        let Some(sw) = rules.super_weapon(name) else {
                            return false;
                        };
                        return instance.set_charge_percentage(
                            action.auxiliary_value(),
                            sw,
                            self.session.binary_frame(),
                        );
                    }
                }
            }
            135 | 136 | 140 | 141 => {

                let Some(owner) = context.incoming_house else {
                    return false;
                };
                let target = if matches!(action.kind, 135 | 140) {
                    let Some(cell) = action
                        .waypoint_index
                        .and_then(|index| self.session.waypoint_cell(index as i32))
                        .filter(|&cell| cell != (0, 0))
                    else {
                        return false;
                    };
                    Some((cell.0 as u16, cell.1 as u16))
                } else {
                    None
                };
                let Some(house) = self.houses.get_mut(&owner) else {
                    return false;
                };
                if let Some(cell) = target {
                    if action.kind == 135 {
                        house.set_preferred_super_weapon_target(cell);
                    } else {
                        house.alert_super_weapon_defense(cell, self.session.binary_frame() as i32);
                    }
                } else if action.kind == 136 {
                    house.clear_preferred_super_weapon_target();
                } else {
                    house.clear_super_weapon_defense();
                }
            }
            90 => {

                let Some(waypoint) = action.waypoint_index else {
                    return false;
                };
                let Some(cell) = self.session.waypoint_cell(waypoint as i32) else {
                    return false;
                };
                crate::sim::superweapon::lightning_storm::create_cloud_bolt(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.lightning_storm,
                    &mut self.alpha_shapes,
                    rules,
                    cell,
                );
            }
            44 => {

                if crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    return false;
                }
                let Some(duration) = value else {
                    return false;
                };
                crate::sim::superweapon::lightning_storm::start(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.interner,
                    &mut self.session,
                    &mut self.scenario_rng,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &mut self.houses,
                    self.resolved_terrain.as_ref(),
                    &mut self.power_states,
                    &mut self.lightning_storm,
                    &self.psychic_dominator,
                    rules,
                    duration,
                    rules.general.lightning_deferment,
                    (0, 0),
                    None,
                );
            }
            45 => {

                if !crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    return false;
                }
                crate::sim::superweapon::lightning_storm::request_end(&mut self.lightning_storm);
            }
            102 => {

                let Some(waypoint) = action.waypoint_index else {
                    return false;
                };
                if crate::sim::superweapon::lightning_storm::raging(&self.lightning_storm) {
                    return false;
                }
                let Some([x, y, _]) = trigger_waypoint_coord(
                    &self.session,
                    self.resolved_terrain.as_ref(),
                    waypoint as i32,
                ) else {
                    return false;
                };
                crate::sim::superweapon::lightning_storm::start(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.interner,
                    &mut self.session,
                    &mut self.scenario_rng,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &mut self.houses,
                    self.resolved_terrain.as_ref(),
                    &mut self.power_states,
                    &mut self.lightning_storm,
                    &self.psychic_dominator,
                    rules,
                    rules.general.lightning_storm_duration,
                    rules.general.lightning_deferment,
                    ((x / 256) as i16, (y / 256) as i16),
                    context.incoming_house,
                );
            }
            ACTION_SET_ALTERNATE_BASE => {
                let Some(house_id) = context.incoming_house else {
                    return false;
                };
                let Some(waypoint_index) = action.waypoint_index else {
                    return false;
                };
                let Some(cell) = self.session.waypoint_cell(waypoint_index as i32) else {
                    return false;
                };
                if cell == (0, 0) {
                    return false;
                }

                if let Some(house) = self.houses.get_mut(&house_id) {
                    house.set_alternate_base((cell.0 as u16, cell.1 as u16));
                }
            }
            ACTION_CLEAR_ALTERNATE_BASE => {
                let Some(house_id) = context.incoming_house else {
                    return false;
                };

                if let Some(house) = self.houses.get_mut(&house_id) {
                    house.clear_alternate_base();
                }
            }
            1 | 2 | ACTION_ANNOUNCE_WIN | ACTION_ANNOUNCE_LOSE | ACTION_END_SCENARIO => {

                use crate::sim::house_state::HouseOutcomeKind;
                use crate::sim::world::PlayerOutcomeRequest;
                let request = match action.kind {
                    1 | 2 => PlayerOutcomeRequest::Country {
                        country_index: value.unwrap_or(0),
                        win_on_match: action.kind == 1,
                    },
                    ACTION_ANNOUNCE_WIN | ACTION_ANNOUNCE_LOSE => PlayerOutcomeRequest::Flag {
                        kind: if action.kind == ACTION_ANNOUNCE_WIN {
                            HouseOutcomeKind::Victory
                        } else {
                            HouseOutcomeKind::Defeat
                        },
                        skip_timer: true,
                    },
                    ACTION_END_SCENARIO => PlayerOutcomeRequest::EndScenario,
                    _ => unreachable!("matched native outcome action"),
                };
                return request_player_outcome(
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
                    request,
                    rules,
                    frame_effects,
                );
            }

            _ => return false,
        }
        true
    }
}
