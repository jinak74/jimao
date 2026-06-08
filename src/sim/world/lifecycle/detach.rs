use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::lifecycle_request::LifecycleRequest;
use crate::sim::world::{FrameEffects, Simulation};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{LifecycleOutput, UninitContext};
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::infantry_stop_driver;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::team_script_vm::leave_team;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::object_placement_scope_active;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::world_commands::object_deselect;
use crate::sim::world::world_orders::house_is_human_player;

impl Simulation {

    pub(crate) fn detach_all(&mut self, stable_id: u64, all: bool, mut context: UninitContext<'_>) {
        let Some((category, owner)) = self
            .substrate
            .entities
            .get(stable_id)
            .map(|e| (e.category(), e.owner()))
        else {
            return;
        };

        if context.rules.ares() && category == EntityCategory::Structure {
            self.substrate
                .ares_prism_remove_from_network(stable_id, true);
        }
        let allied_with = |sim: &Self, contact: u64| {
            sim.substrate.entities.get(contact).is_some_and(|contact| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(&sim.house_alliances),
                    &sim.interner,
                    owner,
                    contact.owner(),
                )
            })
        };
        match category {
            EntityCategory::Structure if all => {

                crate::sim::production::detach_building_production(
                    self,
                    context.rules(),
                    stable_id,
                    context.effects(),
                );
                crate::sim::radio::broadcast_object_message(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    &self.ares_tunnels,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    &mut self.lifecycle_test_events,
                    stable_id,
                    crate::sim::radio::RadioMessage::Break,
                    context.rules(),
                );
            }
            EntityCategory::Structure => {
                let capacity = self
                    .substrate
                    .entities
                    .get(stable_id)
                    .map_or(0, |entity| entity.seldom.radio_contacts.capacity());
                for slot in 0..capacity {
                    if let Some(contact) = self
                        .substrate
                        .entities
                        .get(stable_id)
                        .and_then(|entity| entity.seldom.radio_contacts.slot(slot))
                        .filter(|&contact| !allied_with(self, contact))
                    {
                        crate::sim::radio::transmit_object_message(
                            &mut self.substrate,
                            &self.interner,
                            &self.house_alliances,
                            &self.houses,
                            &self.ares_tunnels,
                            &self.terrain_objects,
                            self.resolved_terrain.as_ref(),
                            self.session.binary_frame(),
                            &mut self.lifecycle_test_events,
                            stable_id,
                            contact,
                            crate::sim::radio::RadioMessage::Break,
                            crate::sim::radio::RadioPayload::default(),
                            context.rules(),
                        );
                    }
                }
            }
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft => {

                if all && !object_placement_scope_active(*self.object_placement_scope_depth) {
                    leave_team(
                        self.object_placement_scope_depth(),
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.session,
                        &mut self.team_script_vm,
                        &self.houses,
                        &mut self.trigger_runtime,
                        stable_id,
                        false,
                    );
                    self.apply_call_follow_ups(context.rules(), context.effects());
                }
                if let Some(contact) = self
                    .substrate
                    .entities
                    .get(stable_id)
                    .and_then(|entity| entity.seldom.radio_contacts.slot(0))
                    .filter(|&contact| all || !allied_with(self, contact))
                {
                    crate::sim::radio::transmit_object_message(
                        &mut self.substrate,
                        &self.interner,
                        &self.house_alliances,
                        &self.houses,
                        &self.ares_tunnels,
                        &self.terrain_objects,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        &mut self.lifecycle_test_events,
                        stable_id,
                        contact,
                        crate::sim::radio::RadioMessage::Break,
                        crate::sim::radio::RadioPayload::default(),
                        context.rules(),
                    );
                }
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::DestroyRadioBreakCompleted { stable_id },
        );

        let keeps_selection = !all
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| {
                    house_is_human_player(&self.session, &self.houses, entity.owner())
                        || super::techno_ai_cloak::sensor_visible_to_player(
                            &self.substrate.entities,
                            &self.session,
                            &self.fog,
                            stable_id,
                        )
                });
        if !keeps_selection {
            object_deselect(
                &mut self.substrate.entities,
                &mut self.lifecycle_outputs,
                stable_id,
            );
        }
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::DestroyDeselected { stable_id },
        );
        self.lifecycle_outputs
            .emit(LifecycleOutput::FollowReleased { stable_id });

        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::DestroyNotifyBoundary { stable_id },
        );
        if all {
            self.notify_pointer_expired(stable_id, context);
        } else {
            self.announce_detach_all(stable_id, context);
        }
    }

    pub(crate) fn building_now_dead_contacts(
        &mut self,
        building_id: u64,
        contacts: &[u64],
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        run: &mut crate::sim::combat::world_receiver::ReceiverRun<'_>,
    ) -> (
        crate::sim::combat::DeathEffects,
        Vec<crate::sim::combat::UnderAttackEvent>,
    ) {
        let mut death_effects = crate::sim::combat::DeathEffects::default();
        let mut under_attack_events = Vec::new();

        let Some((centre, helipad)) = self.substrate.entities.get(building_id).and_then(|b| {
            let object = self.object_type(b.type_ref(), rules)?;
            let centre = crate::sim::movement::ground_pose::object_get_coords(
                b,
                self.resolved_terrain.as_ref(),
            );
            Some((
                [
                    i64::from(centre.x),
                    i64::from(centre.y),
                    i64::from(centre.z),
                ],
                object.helipad,
            ))
        }) else {
            return (death_effects, under_attack_events);
        };
        for &contact in contacts {
            let Some(at) = self.substrate.entities.get(contact).map(|c| {
                crate::sim::movement::ground_pose::object_get_coords(
                    c,
                    self.resolved_terrain.as_ref(),
                )
            }) else {
                continue;
            };
            let d = [
                i64::from(at.x) - centre[0],
                i64::from(at.y) - centre[1],
                i64::from(at.z) - centre[2],
            ];

            let far = d.iter().map(|v| v * v).sum::<i64>() >= 0x100 * 0x100;
            if far && !helipad {
                #[cfg(any(test, feature = "test-support"))]
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::BuildingNowDeadRunAway {
                        building_id,
                        contact_id: contact,
                    },
                );
                crate::sim::radio::transmit(
                    self,
                    building_id,
                    contact,
                    crate::sim::radio::RadioMessage::RunAway,
                    crate::sim::radio::RadioPayload::default(),
                    rules,
                    run.effects(),
                );
                if let Some(unit) = self.substrate.entities.get_mut(contact) {

                    unit.pending_entry.clear();
                }
            } else {

                let Some(damage) = self.substrate.entities.get(contact).and_then(|entity| {
                    self.object_type(entity.type_ref(), rules)
                        .map(|object| object.strength.wrapping_mul(10))
                }) else {
                    continue;
                };
                let warhead = self.interner.intern(&rules.bridge_warheads.c4_name);
                let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                    contact,
                    damage,
                    0,
                    crate::sim::combat::RAD_NO_ATTACKER,
                    None,
                    warhead,
                    crate::sim::combat::ReceiverCallFlags {
                        ignore_defenses: true,
                        arg6: true,
                    },
                );
                let nested = crate::sim::combat::world_receiver::commit_entities(
                    self,
                    run,
                    &[event],
                    Some(false),
                    rules,
                    overlay_registry,
                    &mut under_attack_events,
                );
                death_effects.append(nested);
            }
        }
        (death_effects, under_attack_events)
    }

    pub(crate) fn stun(&mut self, stable_id: u64, context: UninitContext<'_>) {
        let Some(category) = self
            .substrate
            .entities
            .get(stable_id)
            .map(|entity| entity.category())
        else {
            return;
        };
        if category.is_foot() {
            self.foot_stun(stable_id, context);
        } else {
            self.techno_stun(stable_id, context);
        }
    }

    fn foot_stun(&mut self, stable_id: u64, mut context: UninitContext<'_>) {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };
        let category = entity.category();
        debug_assert!(category.is_foot());
        assign_null_destination(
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
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            stable_id,
            context.rules,
        );
        self.apply_call_follow_ups(context.rules, context.effects());
        if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity.clear_live_path_head();
        }
        if category == EntityCategory::Infantry {
            let answer = infantry_stop_driver(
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
                &self.ares_firestorm,
                &self.trigger_runtime,
                stable_id,
                context.rules(),
            );
            self.apply_call_follow_ups(context.rules, context.effects());
            if let Err(cause) = answer {
                log::debug!("infantry {stable_id} Stun Stop_Driver: {cause}");
            }
        } else {
            let answer = locomotor_stop_moving(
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
                &self.ares_firestorm,
                &self.trigger_runtime,
                stable_id,
                context.rules,
            );
            self.apply_call_follow_ups(context.rules, context.effects());
            if let Err(cause) = answer {
                log::debug!("{stable_id} Stun Stop_Driver: {cause}");
            }
        }
        self.techno_stun(stable_id, context);
    }

    fn techno_stun(&mut self, stable_id: u64, mut context: UninitContext<'_>) {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };
        let category = entity.category();
        let walking_infantry = category == EntityCategory::Infantry
            && entity.locomotor.as_ref().is_some_and(|locomotor| {
                locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk
            });
        if walking_infantry {
            let _ = self.assign_target_represented(
                stable_id,
                None,
                context.rules,
                &mut FrameEffects::default(),
            );
        } else {
            let target_changed = self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.attack_target.target() != None);
            if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                crate::sim::mission::concrete_effects::represented_assign_target(
                    entity,
                    None,
                    context.rules.ares_form(),
                    context.rules.npatch_fixes(),
                );
            }
            if target_changed {
                self.substrate.clear_spawn_manager_target(stable_id);
            }
        }
        assign_null_destination(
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
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            stable_id,
            context.rules,
        );
        self.apply_call_follow_ups(context.rules, context.effects());
        if !self.substrate.entities.contains(stable_id) {
            return;
        }
        crate::sim::radio::broadcast_object_message(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            stable_id,
            crate::sim::radio::RadioMessage::Break,
            context.rules(),
        );

        let foot_lifted = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category().is_foot() && entity.lift.swap_active());
        if !foot_lifted {
            crate::sim::spawn_manager::kill_all_spawns_with_context(
                self,
                stable_id,
                context.reborrow(),
            );
            crate::sim::spawn_manager::clear_all_spawn_targets(
                self,
                stable_id,
                context.rules(),
                context.effects(),
            );
            self.detach_all(stable_id, true, context);
        }

        object_deselect(
            &mut self.substrate.entities,
            &mut self.lifecycle_outputs,
            stable_id,
        );
    }

    pub(crate) fn apply_lifecycle_request(
        &mut self,
        request: LifecycleRequest,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        match request {
            LifecycleRequest::Uninit {
                stable_id,
                reason: _,
            } => {
                self.uninit_with_context(stable_id, UninitContext::new(rules).with_effects(effects))
            }
        }
    }
}

pub(super) fn run_represented_uninit_pre_hook(
    substrate: &mut ObjectSubstrate,
    lifecycle_test_events: &mut LifecycleTestEvents,
    stable_id: u64,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;

    Simulation::close_kill_record(&mut *substrate, stable_id);
    crate::sim::docking::bunker_link::break_links_on_despawn(&mut *substrate, stable_id);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        lifecycle_test_events,
        LifecycleTestEvent::UninitClassPre { stable_id },
    );
}
