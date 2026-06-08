#[cfg(all(test, tests_sim_superweapon))]
#[path = "fire_tests.rs"]
mod tests;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::{SuperWeaponKind, SuperWeaponType};
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::superweapon::two_stage::next_paid_super_weapon_selection;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::{SimSoundEvent, Simulation};

impl Simulation {

    pub(crate) fn place_super_weapon(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        sw_type_id: InternedId,
        cell: (u16, u16),
        overlays: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if rules.ares_form()
            && rules.super_weapon_uses_ai_targeting(self.interner.resolve(sw_type_id))
        {
            let launched = super::ai_fire::fire_extension_automatic(
                self, rules, owner, sw_type_id, overlays, effects, true,
            );
            if !launched {

                self.sound_events
                    .emit(SimSoundEvent::AresSuperWeaponRefused {
                        owner,
                        sw_type: sw_type_id,
                    });
            }
            return launched;
        }
        self.fire_super_weapon(rules, owner, sw_type_id, cell, overlays, effects, false)
    }

    pub(crate) fn fire_super_weapon(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        sw_type_id: InternedId,
        cell: (u16, u16),
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        automatic: bool,
    ) -> bool {
        self.fire_super_weapon_selected(
            rules,
            owner,
            sw_type_id,
            cell,
            overlay_registry,
            frame_effects,
            if automatic {
                super::SuperWeaponTargetSource::Automatic
            } else {
                super::SuperWeaponTargetSource::Manual
            },
            None,
        )
    }

    pub(crate) fn fire_super_weapon_selected(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        sw_type_id: InternedId,
        cell: (u16, u16),
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        target_source: super::SuperWeaponTargetSource,
        selection: Option<super::PaidSuperWeaponSelection>,
    ) -> bool {

        let ares = rules.ares_form();
        let automatic = target_source != super::SuperWeaponTargetSource::Manual;
        #[cfg(any(test, feature = "test-support"))]
        super::ai_fire::observe(super::ai_fire::AiFireEvent::Fire(sw_type_id, cell));
        let Some(sw) = rules.super_weapon(self.interner.resolve(sw_type_id)) else {
            return false;
        };
        if super_instance(&mut self.super_weapons, owner, sw_type_id).is_none() {
            return false;
        }

        if !ares && (selection.is_some() || sw.kind.is_extension()) {
            return false;
        }

        let requested_source = selection.filter(|_| ares && sw.pre_click && !sw.post_click);
        if let Some(request) = requested_source {
            let Some(next) = next_paid_super_weapon_selection(
                &self.interner,
                &self.super_weapons,
                rules,
                owner,
                sw_type_id,
            ) else {
                return false;
            };
            if request.source != next.source
                || request.destination != next.destination
                || request.sequence < next.sequence
            {
                return false;
            }
            super_instance(&mut self.super_weapons, owner, sw_type_id)
                .expect("retained source")
                .paid_sequence = request.sequence;
        }

        if (ares || cfg!(feature = "phobos"))
            && !super::super_weapon_available(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.super_weapons,
                rules,
                owner,
                &sw.id,
            )
        {
            return false;
        }
        if ares
            && target_source != super::SuperWeaponTargetSource::SelectedAutomatic
            && super::targeting::check(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.power_states,
                &self.super_weapons,
                rules,
                owner,
                sw,
                cell,
                automatic,
            )
            .is_err()
        {
            return false;
        }
        if ares
            && sw.kind == SuperWeaponKind::UnitDelivery
            && !super::unit_delivery::admits(
                self.playfield_bounds(),
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                rules,
                owner,
                sw,
                cell,
            )
        {
            return false;
        }

        let post_click_source = |sim: &Self| {
            if ares && sw.kind.has_ares_handler() {
                super::ares_post_click_source(&sim.houses, rules, owner)
            } else {
                super::pre_dependent(rules, sw)
            }
        };
        let paired = sw
            .post_click
            .then(|| post_click_source(self))
            .flatten()
            .and_then(|(name, pre)| Some((self.interner.get(name)?, pre)));

        if rules.npatch_fixes()
            && let Some((pre_type, _)) = paired
            && super_instance(&mut self.super_weapons, owner, pre_type)
                .is_some_and(|pre| pre.is_suspended())
        {
            return false;
        }

        let paid_source = if ares {
            super::two_stage::destination_for_source(&self.interner, rules, sw_type_id, sw)
        } else {
            None
        };
        let paid_final = paired.filter(|_| ares && super::paid_pair_source(rules, sw).is_some());
        if ares
            && paid_source.is_none()
            && paid_final.is_none()
            && !super::money::configuration_supported(sw)
        {
            return false;
        }

        if let Some((source, source_sw)) = paid_final {
            let Some(ticket) = selection else {
                return false;
            };
            if ticket.source != source
                || ticket.destination != sw_type_id
                || self.paid_super_weapon_selection(owner) != Some(ticket)
                || !source_sw.pre_click
                || source_sw.post_click
            {
                return false;
            }
            if !super::two_stage::source_available(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.power_states,
                &self.super_weapons,
                rules,
                owner,
                source,
                source_sw,
            ) {
                Self::cancel_paid_super_weapon_selection(
                    &mut self.substrate,
                    &mut self.sound_events,
                    &mut self.super_weapons,
                    rules,
                    owner,
                    ticket,
                );
                return false;
            }
        } else if selection.is_some() && paid_source.is_none() {
            return false;
        }
        let source_ticket = if paid_source.is_some() {
            if !super::two_stage::source_available(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.power_states,
                &self.super_weapons,
                rules,
                owner,
                sw_type_id,
                sw,
            ) {
                return false;
            }
            let ticket = requested_source.or_else(|| {
                next_paid_super_weapon_selection(
                    &self.interner,
                    &self.super_weapons,
                    rules,
                    owner,
                    sw_type_id,
                )
            });
            let Some(ticket) = ticket else {
                return false;
            };
            Some(ticket)
        } else {
            None
        };

        let payment = paid_final.unwrap_or((sw_type_id, sw));
        let guarded =
            ares && (paid_source.is_some() || paid_final.is_some() || sw.money_amount != 0);

        if guarded
            && (!(if paid_source.is_some() || paid_final.is_some() {
                super::targeting::on_map(
                    self.playfield_bounds(),
                    self.resolved_terrain.as_ref(),
                    cell,
                )
            } else {
                super::money::valid_target(
                    self.playfield_bounds(),
                    self.resolved_terrain.as_ref(),
                    sw,
                    cell,
                )
            }) || !click_fire_admission(
                &mut self.sound_events,
                &mut self.super_weapons,
                &self.lightning_storm,
                &self.psychic_dominator,
                owner,
                sw_type_id,
                sw,
                ares,
            ) || !super::money::admit(
                &mut self.sound_events,
                &self.houses,
                owner,
                payment.0,
                payment.1,
            ))
        {
            return false;
        }
        if paid_source.is_some() {
            Self::retire_paid_selections(
                &mut self.substrate,
                &mut self.sound_events,
                &mut self.super_weapons,
                rules,
                owner,
            );
        }
        if let Some((pre_type, _)) = paired {
            let Some(pre) = super_instance(&mut self.super_weapons, owner, pre_type) else {
                return false;
            };
            let cell = pre.chrono_cell();
            super_instance(&mut self.super_weapons, owner, sw_type_id)
                .expect("retained fired Super")
                .chrono_cell = cell;
        }
        let click_payment = (ares && paid_source.is_none()).then_some(payment);
        let selecting_paid_source = paid_source.is_some();
        let called_launch = click_fire(
            self,
            rules,
            owner,
            sw_type_id,
            sw,
            cell,
            overlay_registry,
            frame_effects,
            click_payment,
            selecting_paid_source,
        );
        if !called_launch && guarded {
            return false;
        }
        if let Some(ticket) = source_ticket {
            let instance = super_instance(&mut self.super_weapons, owner, sw_type_id)
                .expect("retained source");
            instance.paid_sequence = ticket.sequence;
            instance.paid_selection = Some(ticket);
        }
        if let Some((pre_type, pre_sw)) = paired {
            if paid_final.is_some() {
                let frame = self.session.binary_frame();
                let source = super_instance(&mut self.super_weapons, owner, pre_type)
                    .expect("retained paired source");
                source.paid_selection = None;
                source.finish_click_fire(pre_sw, frame);
            }

            super_instance(&mut self.super_weapons, owner, pre_type)
                .expect("retained paired Super")
                .is_ready = false;
            Self::release_super_anim(
                &mut self.substrate,
                &mut self.super_weapons,
                owner,
                pre_type,
            );
            let frame = self.session.binary_frame();
            super_instance(&mut self.super_weapons, owner, pre_type)
                .expect("retained paired Super")
                .stop_preclick(pre_sw, frame);
        }
        if ares && called_launch && paid_source.is_none() && paid_final.is_none() {
            Self::retire_paid_selections(
                &mut self.substrate,
                &mut self.sound_events,
                &mut self.super_weapons,
                rules,
                owner,
            );
        }

        let houses: Vec<InternedId> = self.houses.order().iter().rev().copied().collect();

        let houses = if ares
            && self
                .super_weapons
                .get(&owner)
                .and_then(|supers| supers.get(&sw_type_id))
                .is_some_and(|instance| instance.is_ready())
        {
            Vec::new()
        } else {
            houses
        };
        for house in houses {
            alert_super_weapon_defense(
                &self.session,
                &mut self.scenario_rng,
                &self.substrate,
                &mut self.houses,
                &self.resolved_terrain,
                rules,
                house,
                sw,
                cell,
            );
        }
        called_launch
    }
}

fn click_fire(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    payment: Option<(InternedId, &SuperWeaponType)>,
    selecting_paid_source: bool,
) -> bool {
    let ares = rules.ares_form();
    if sw.use_charge_drain {

        let Some(house) = sim.houses.get(&owner) else {
            return false;
        };
        let human = house.is_controlled_by_human(sim.session.rule_policy());

        let toggles = ares || human;
        let was_draining = ares
            && super_instance(&mut sim.super_weapons, owner, sw_type_id)
                .is_some_and(|instance| instance.charge_drain_state() == 2);
        let called_launch = if toggles {
            let frame = sim.session.binary_frame();
            let ratio = super::charge_to_drain_ratio(rules, sw);
            let Some(instance) = super_instance(&mut sim.super_weapons, owner, sw_type_id) else {
                return false;
            };
            instance.click_charge_drain(sw, frame, ratio, rules.ares_form())
        } else {

            let _ = human;
            true
        };

        if was_draining && !called_launch {
            super::deactivate_ares_handler(sim, rules, owner, sw_type_id, sw, human, frame_effects);
        }
        if called_launch {
            let launched_by = launch(
                sim,
                rules,
                owner,
                sw_type_id,
                sw,
                cell,
                overlay_registry,
                frame_effects,
            );


            if launched_by == Some(LaunchRoute::Ares) {
                super::ares_presentation::on_launch(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.houses,
                    &mut sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    &mut sim.overlay_grid,
                    &mut sim.smudge_grid,
                    &mut sim.dirty_cells,
                    &sim.super_weapons,
                    &mut sim.alpha_shapes,
                    rules,
                    owner,
                    sw_type_id,
                    cell,
                );
                super::raise_ares_activation_events(
                    &mut sim.substrate.call_follow_ups,
                    owner,
                    sw_type_id,
                    cell,
                );
                sim.apply_call_follow_ups(rules, frame_effects);
            }
        }
        return called_launch;
    }

    let needs_native_admission = !ares || sw.money_amount == 0;
    if needs_native_admission
        && !click_fire_admission(
            &mut sim.sound_events,
            &mut sim.super_weapons,
            &sim.lightning_storm,
            &sim.psychic_dominator,
            owner,
            sw_type_id,
            sw,
            ares,
        )
    {
        return false;
    }
    if ares
        && sw.kind == SuperWeaponKind::GenericWarhead
        && !super::generic_warhead::can_launch(sim.resolved_terrain.as_ref(), rules, sw, cell)
    {
        return false;
    }

    let extension_effect = ares && sw.kind.has_ares_handler();
    if let Some((money_type, money_sw)) = payment
        && !extension_effect
        && money_sw.money_amount != 0
        && !super::money::transact(
            &mut sim.sound_events,
            &mut sim.houses,
            owner,
            money_type,
            money_sw,
        )
    {
        return false;
    }
    let launched_by = launch(
        sim,
        rules,
        owner,
        sw_type_id,
        sw,
        cell,
        overlay_registry,
        frame_effects,
    );


    if launched_by == Some(LaunchRoute::Ares) {

        if let Some((money_type, money_sw)) = payment
            && money_sw.money_amount != 0
            && !sw
                .kind
                .ares_flags()
                .has(crate::rules::superweapon_type::AresSuperWeaponFlags::NO_MONEY)
        {
            super::money::transact(
                &mut sim.sound_events,
                &mut sim.houses,
                owner,
                money_type,
                money_sw,
            );
        }

        super::ares_presentation::on_launch(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.super_weapons,
            &mut sim.alpha_shapes,
            rules,
            owner,
            sw_type_id,
            cell,
        );

        super::raise_ares_activation_events(
            &mut sim.substrate.call_follow_ups,
            owner,
            sw_type_id,
            cell,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }

    let one_time = super_instance(&mut sim.super_weapons, owner, sw_type_id)
        .is_some_and(|instance| instance.one_time);

    if !one_time && !sw.manual_control && !sw.pre_click && !sw.post_click {
        Simulation::release_super_anim(
            &mut sim.substrate,
            &mut sim.super_weapons,
            owner,
            sw_type_id,
        );
    }
    let frame = sim.session.binary_frame();
    if let Some(instance) = sim.super_weapons.instance_mut(&owner, &sw_type_id) {
        if selecting_paid_source {

            instance.is_ready = false;
            return true;
        }
        instance.finish_click_fire(sw, frame);
    }
    true
}

fn click_fire_admission(
    sounds: &mut FrameChannel<SimSoundEvent>,
    super_weapons: &mut SuperWeapons,
    lightning_storm: &crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    ares: bool,
) -> bool {
    if sw.use_charge_drain {
        return false;
    }
    let Some(instance) = super_instance(&mut *super_weapons, owner, sw_type_id) else {
        return false;
    };
    if !instance.click_fire_admits() && !sw.post_click {
        return false;
    }

    if ares && sw.kind == SuperWeaponKind::LightningStorm {
        return !super::lightning_storm::ares_abort_fire(
            sounds,
            lightning_storm,
            owner,
            sw_type_id,
        );
    }
    if sw.kind == SuperWeaponKind::LightningStorm
        && super::lightning_storm::has_deferment(lightning_storm)
    {
        sounds.emit(SimSoundEvent::LightningStormRefused { owner });
        return false;
    }

    if ares && sw.kind == SuperWeaponKind::PsychicDominator {
        return !super::psychic_dominator::ares_abort_fire(
            &mut *sounds,
            psychic_dominator,
            owner,
            sw_type_id,
        );
    }
    if sw.kind == SuperWeaponKind::PsychicDominator
        && super::psychic_dominator::active(psychic_dominator)
    {
        sounds.emit(SimSoundEvent::PsychicDominatorRefused { owner });
        return false;
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LaunchRoute {
    Engine,
    Ares,
}

fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    (rx, ry): (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<LaunchRoute> {
    use super::paradrop::ParaDropKind;
    let ares = rules.ares_form();
    let launch_kind = if ares {
        sw.kind.ares_handler_kind()
    } else {
        sw.kind
    };

    let redirect_refused = if ares && launch_kind.is_ares_redirect() {
        let activated = match launch_kind {
            SuperWeaponKind::ChronoSphere => {
                super::chronosphere::ares_launch_source(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.houses,
                    &mut sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    &mut sim.overlay_grid,
                    &mut sim.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.super_weapons,
                    &mut sim.alpha_shapes,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                );
                true
            }
            SuperWeaponKind::ChronoWarp => super::chronosphere::ares_launch_warp(
                sim,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
                overlay_registry,
                frame_effects,
            ),
            SuperWeaponKind::MultiMissile => {
                super::nuke::ares_launch(sim, rules, owner, sw_type_id, sw, (rx, ry))
            }
            SuperWeaponKind::PsychicReveal => {
                super::psychic_reveal::ares_launch(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.discovery_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &sim.house_alliances,
                    &mut sim.houses,
                    &sim.reveal_viewers,
                    sim.resolved_terrain.as_ref(),
                    &mut sim.native_allocated_cell_cursor,
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.super_weapons,
                    &sim.trigger_runtime,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                );
                true
            }
            SuperWeaponKind::PsychicDominator => {
                super::psychic_dominator::ares_launch(
                    &sim.session,
                    &mut sim.lighting_sources,
                    &sim.super_weapons,
                    &sim.lightning_storm,
                    &mut sim.psychic_dominator,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                );
                true
            }
            SuperWeaponKind::SpyPlane => {
                super::spy_plane::ares_launch(
                    sim,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                    frame_effects,
                );
                true
            }
            SuperWeaponKind::LightningStorm => super::lightning_storm::ares_launch(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.interner,
                &mut sim.session,
                &mut sim.scenario_rng,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.power_states,
                &sim.super_weapons,
                &mut sim.lightning_storm,
                &sim.psychic_dominator,
                rules,
                owner,
                sw_type_id,
                sw,
                (rx, ry),
            ),
            SuperWeaponKind::ParaDrop | SuperWeaponKind::AmerParaDrop => {
                super::paradrop::ares_launch(
                    sim,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                    frame_effects,
                )
            }
            SuperWeaponKind::GeneticConverter => {
                super::genetic_converter::ares_launch(
                    sim,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                    overlay_registry,
                    frame_effects,
                );
                true
            }
            _ => false,
        };
        if activated {
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        true
    } else {
        false
    };

    let native_kind = launch_kind.native_index();
    if (0..12).contains(&native_kind)
        && native_kind != 4
        && !super::is_charged(&sim.super_weapons, owner, sw_type_id)
    {
        return None;
    }
    match launch_kind {

        SuperWeaponKind::NoEffect => {}

        SuperWeaponKind::GenericWarhead
        | SuperWeaponKind::UnitDelivery
        | SuperWeaponKind::HunterSeeker
        | SuperWeaponKind::Protect
        | SuperWeaponKind::Battery
        | SuperWeaponKind::SonarPulse
        | SuperWeaponKind::EMPulse
        | SuperWeaponKind::Firestorm
        | SuperWeaponKind::DropPod
            if !ares => {}
        SuperWeaponKind::HunterSeeker => {
            let activated = super::hunter_seeker::launch(
                sim,
                rules,
                owner,
                sw_type_id,
                sw,
                overlay_registry,
                frame_effects,
            );
            if activated {
                super::finish_ares_launch(
                    &sim.interner,
                    &mut sim.sound_events,
                    &mut sim.houses,
                    sim.resolved_terrain.as_ref(),
                    &mut sim.super_weapons,
                    sim.session.binary_frame(),
                    rules,
                    owner,
                    sw_type_id,
                    (rx, ry),
                );
            }
            return activated.then_some(LaunchRoute::Ares);
        }

        SuperWeaponKind::DropPod => {
            let activated = super::drop_pod::launch(
                sim,
                rules,
                owner,
                sw,
                (rx, ry),
                overlay_registry,
                frame_effects,
            );
            if activated {
                super::finish_ares_launch(
                    &sim.interner,
                    &mut sim.sound_events,
                    &mut sim.houses,
                    sim.resolved_terrain.as_ref(),
                    &mut sim.super_weapons,
                    sim.session.binary_frame(),
                    rules,
                    owner,
                    sw_type_id,
                    (rx, ry),
                );
            }
            return activated.then_some(LaunchRoute::Ares);
        }
        SuperWeaponKind::UnitDelivery => {
            let activated = super::unit_delivery::launch(
                sim,
                rules,
                owner,
                sw_type_id,
                sw,
                (rx, ry),
                overlay_registry,
                frame_effects,
            );
            if activated {
                super::finish_ares_launch(
                    &sim.interner,
                    &mut sim.sound_events,
                    &mut sim.houses,
                    sim.resolved_terrain.as_ref(),
                    &mut sim.super_weapons,
                    sim.session.binary_frame(),
                    rules,
                    owner,
                    sw_type_id,
                    (rx, ry),
                );
            }
            return activated.then_some(LaunchRoute::Ares);
        }
        SuperWeaponKind::MultiMissile => {

            return super::nuke::launch(sim, rules, owner, sw_type_id, sw, (rx, ry))
                .then_some(LaunchRoute::Engine);
        }
        SuperWeaponKind::LightningStorm => {
            super::lightning_storm::launch(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.interner,
                &mut sim.session,
                &mut sim.scenario_rng,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.power_states,
                &sim.super_weapons,
                &mut sim.lightning_storm,
                &sim.psychic_dominator,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
        }
        SuperWeaponKind::IronCurtain => {
            super::iron_curtain::launch(sim, rules, owner, rx, ry, sw_type_id, frame_effects);
        }
        SuperWeaponKind::ForceShield => {
            super::force_shield::launch(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.houses,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &mut sim.super_weapons,
                &mut sim.alpha_shapes,
                rules,
                owner,
                rx,
                ry,
                sw_type_id,
                frame_effects,
            );
        }
        SuperWeaponKind::GeneticConverter => {
            super::genetic_converter::launch(
                sim,
                rules,
                owner,
                rx,
                ry,
                sw_type_id,
                overlay_registry,
                frame_effects,
            );
        }
        SuperWeaponKind::PsychicReveal => {
            super::psychic_reveal::launch(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.houses,
                &sim.reveal_viewers,
                sim.resolved_terrain.as_ref(),
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.super_weapons,
                &sim.trigger_runtime,
                rules,
                owner,
                rx,
                ry,
                sw_type_id,
            );
        }
        SuperWeaponKind::ParaDrop => {
            super::paradrop::launch(
                sim,
                rules,
                owner,
                rx,
                ry,
                ParaDropKind::Generic,
                sw_type_id,
                frame_effects,
            );
        }
        SuperWeaponKind::AmerParaDrop => {
            super::paradrop::launch(
                sim,
                rules,
                owner,
                rx,
                ry,
                ParaDropKind::American,
                sw_type_id,
                frame_effects,
            );
        }
        SuperWeaponKind::ChronoSphere => {
            super::chronosphere::launch_source(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.super_weapons,
                &mut sim.alpha_shapes,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
        }
        SuperWeaponKind::ChronoWarp => {
            super::chronosphere::launch_warp(
                sim,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
                overlay_registry,
                frame_effects,
            );
        }
        SuperWeaponKind::PsychicDominator => {
            super::psychic_dominator::launch(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &mut sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &sim.super_weapons,
                &sim.lightning_storm,
                &mut sim.psychic_dominator,
                &mut sim.alpha_shapes,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
        }
        SuperWeaponKind::SpyPlane => {
            super::spy_plane::launch(sim, rules, owner, sw_type_id, (rx, ry), frame_effects);
        }

        SuperWeaponKind::IonCannon => {
            super::ion_cannon::launch(
                &mut sim.sound_events,
                sim.resolved_terrain.as_ref(),
                &sim.super_weapons,
                &mut sim.ion_blasts,
                owner,
                sw_type_id,
                (rx, ry),
            );
        }
        SuperWeaponKind::GenericWarhead => {
            let activated = super::generic_warhead::launch(
                sim,
                rules,
                owner,
                sw,
                (rx, ry),
                overlay_registry,
                frame_effects,
            );
            if activated {
                super::finish_ares_launch(
                    &sim.interner,
                    &mut sim.sound_events,
                    &mut sim.houses,
                    sim.resolved_terrain.as_ref(),
                    &mut sim.super_weapons,
                    sim.session.binary_frame(),
                    rules,
                    owner,
                    sw_type_id,
                    (rx, ry),
                );
            }
            return activated.then_some(LaunchRoute::Ares);
        }
        SuperWeaponKind::Protect => {
            super::protect::launch(sim, rules, owner, sw_type_id, sw, (rx, ry), frame_effects);
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::SonarPulse => {
            super::sonar_pulse::launch(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.sound_events,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                rules,
                owner,
                sw,
                (rx, ry),
            );
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::Battery => {
            super::battery::activate(&mut sim.power_states, rules, owner, sw);
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::Firestorm => {

            let is_player = sim
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_controlled_by_human(sim.session.rule_policy()));
            super::firewall::activate(
                sim,
                rules,
                owner,
                is_player,
                overlay_registry,
                frame_effects,
            );
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::EMPulse => {
            super::emp_pulse::launch(
                sim,
                rules,
                owner,
                sw_type_id,
                sw,
                (rx, ry),
                overlay_registry,
                frame_effects,
            );
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
    }
    (!redirect_refused).then_some(LaunchRoute::Engine)
}

fn super_instance(
    super_weapons: &mut SuperWeapons,
    owner: InternedId,
    sw_type: InternedId,
) -> Option<&mut super::SuperWeaponInstance> {
    super_weapons.instance_mut(&owner, &sw_type)
}

fn alert_super_weapon_defense(
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    houses: &mut Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    rules: &RuleSet,
    house_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) {
    let Some(house) = houses.get(&house_id) else {
        return;
    };
    if house.multiplay_passive() || house.is_human() || !sw.ai_defend_against {
        return;
    }
    let base = house.base_origin();
    let probability = house.difficulty_value(&rules.general.ai_super_defense_probability);
    let first_yard = house.build_const_order().first().copied();
    let terrain = resolved_terrain.as_ref();
    let cell_coords = |(x, y): (u16, u16)| {
        let coord = crate::sim::projectile::cell_ground_coord(terrain, x, y);
        [coord.x, coord.y, coord.z]
    };
    let base_coords = if base == (0, 0) {
        [0, 0, 0]
    } else {
        cell_coords(base)
    };
    let distance = crate::util::native_x87::distance_3d_leptons(base_coords, cell_coords(cell));
    if distance > rules.general.ai_super_defense_distance {
        return;
    }
    if scenario_rng.next_range_i32_inclusive(0, 99) > probability {
        return;
    }
    let defended = first_yard
        .and_then(|yard| substrate.entities.get(yard))
        .map(|yard| {
            let coords = crate::sim::movement::ground_pose::object_get_coords(
                yard,
                resolved_terrain.as_ref(),
            );
            ((coords.x / 256) as u16, (coords.y / 256) as u16)
        })
        .unwrap_or(base);
    let frame = session.binary_frame() as i32;
    if let Some(house) = houses.get_mut(&house_id) {
        house.alert_super_weapon_defense(defended, frame);
    }
}
