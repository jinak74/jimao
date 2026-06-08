use super::{Simulation, techno_ai};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::carryall_carry_cargo;
use crate::sim::aircraft::emit_aircraft_trailer;
use crate::sim::aircraft::remove_aircraft_off_map;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tiberium::ares_foot_tiberium_heal;
use crate::sim::cloak_disguise::update_unit_disguise;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::limpet::wrap_drone_stage;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::begin_track_end_continuation;
use crate::sim::movement::complete_pending_order;
use crate::sim::movement::foot_idle_scatter;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::locomotor_owner::try_end_piggyback;
use crate::sim::movement::path_batch::finish_batched_path_searches;
use crate::sim::movement::run_walk_boundary;
use crate::sim::movement::teleport_movement::teleport_warp_out;
use crate::sim::movement::{self, teleport_movement};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::trigger_runtime::dispatch_airborne_cell_tag_event;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;
use crate::sim::world::crash::aircraft_crash_smoke;
use crate::sim::world::follow_ups::has_world_follow_ups;
use crate::sim::world::idle_sleep::sleep_after_turn;
use crate::sim::world::lifecycle::lose_projectile_targets;
use crate::sim::world::playfield_membership::promote_balloon_playfield_membership_before_process;
#[cfg(debug_assertions)]
use crate::sim::world::quiet_units::check_quiet;
use crate::sim::world::shroud_refresh::fog_viewers;
use crate::sim::world::shroud_refresh::refresh_high_flying_sight_before_process;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::sim_object_admission::next_live_object;
use crate::sim::world::steady_ai::mark_resting_after_pass;
use crate::sim::world::techno_ai::batched_scan_objects;
use crate::sim::world::techno_ai::batched_scans;
use crate::sim::world::techno_ai::finish_batched_scans;
use crate::sim::world::techno_ai::install_scan_answers;
use crate::sim::world::techno_ai::object_ai_post_movement_promote_one;
use crate::sim::world::turn_streams::begin_turn_streams;
use crate::sim::world::turn_streams::end_turn_streams;
use crate::sim::world::turn_streams::enter_turn_stream;
use crate::sim::world::turn_streams::leave_turn_stream;
use crate::sim::world::world_spawn::entity_object_type;

pub(super) fn foot_body_counter_admitted(tube_active_at_entry: bool) -> bool {
    !tube_active_at_entry
}

fn tube_active(entity: &crate::sim::game_entity::GameEntity) -> bool {
    !entity.death.is_dying()
        && matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        )
        && entity.active_tube().is_some()
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "track_object_turn_tests.rs"]
mod track_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "forced_track_object_turn_tests.rs"]
mod forced_track_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "teleport_anim_object_turn_tests.rs"]
mod teleport_anim_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "per_cell_object_turn_tests.rs"]
mod per_cell_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "airborne_cell_tag_tests.rs"]
mod airborne_cell_tag_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "periodic_cell_object_turn_tests.rs"]
mod periodic_cell_object_turn_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "object_turn_lookup_tests.rs"]
mod object_turn_lookup_tests;

#[derive(Default)]
pub(super) struct LiveObjectPassOutcome {

    pub(super) tube_turns: std::collections::BTreeSet<u64>,
    pub destroyed_structure: bool,
    pub bridge_state_changed: bool,
    ownership_changed: bool,
}

impl LiveObjectPassOutcome {
    pub(super) fn ownership_changed(&self) -> bool {
        self.ownership_changed
    }
}

#[derive(Default)]
pub(crate) struct GroundLocomotorOutcome {
    pub(super) movement: movement::MovementTickStats,
    pub(super) bridge_state_changed: bool,
}

#[derive(Default)]
pub(super) struct ObjectTurnOutcome {
    tube_turn: bool,
    movement: movement::MovementTickStats,
    destroyed_structure: bool,
    bridge_state_changed: bool,
    ownership_changed: bool,
}

#[derive(Default)]
pub(crate) struct LocomotorProcess {

    admitted: bool,
    movement: movement::MovementTickStats,
    bridge_state_changed: bool,

    per_cell_ran: bool,

    ended: bool,
}

impl LocomotorProcess {
    pub(crate) fn bridge_state_changed(&self) -> bool {
        self.bridge_state_changed
    }
    fn from_ground(ground: GroundLocomotorOutcome) -> Self {
        Self {
            admitted: true,
            movement: ground.movement,
            bridge_state_changed: ground.bridge_state_changed,
            per_cell_ran: false,
            ended: false,
        }
    }

    fn admitted() -> Self {
        Self {
            admitted: true,
            ..Self::default()
        }
    }
}

fn frozen_for_movement(
    entities: &EntityStore,
    interner: &StringInterner,
    stable_id: u64,
    rules: &RuleSet,
) -> bool {
    rules.kratos()
        && entities
            .get(stable_id)
            .and_then(|entity| entity_object_type(interner, entity, rules))
            .is_some_and(|object| object.kratos_freeze().frozen())
}

fn scatter_idle_infantry_from_building(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    ares_firestorm: &FirestormHouses,
    stable_id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    use crate::sim::mission::MissionType;
    use crate::sim::movement::ScatterFlags;

    let Some(infantry) = entities.get(stable_id) else {
        return Ok(());
    };
    if infantry.category() != EntityCategory::Infantry
        || !infantry.lifecycle.object_alive()
        || infantry.lifecycle.in_limbo()
        || !matches!(
            infantry.mission.effective().known(),
            Some(MissionType::Guard | MissionType::AreaGuard)
        )
    {
        return Ok(());
    }
    let Some(terrain) = resolved_terrain else {
        return Ok(());
    };
    let coord = movement::ground_pose::position_world_coord(&infantry.position);
    let Some(building_id) = ground_building_in_cell(occupancy, resolved_terrain, infantry) else {
        return Ok(());
    };
    let Some(building) = entities.get(building_id) else {
        return Err("InfantryAI ground Building has a retired identity".into());
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return Err("InfantryAI ground Building has no type".into());
    };
    if object.invisible_in_game || (object.gate && building.is_open_gate()) {
        return Ok(());
    }

    if rules.ares() {
        if object.building_type_ext().is_passable {
            return Ok(());
        }
        if object.building_type_ext().firestorm_wall {
            if !ares_firestorm.is_active(building.owner()) {
                return Ok(());
            }
        } else if object.laser_fence {
            return Ok(());
        }
    }

    if !rules.ares() && (object.laser_fence || object.firestorm_wall) {
        return Ok(());
    }
    let slaves = crate::sim::slave_deposit::SlaveDepositQuery {
        entities,
        occupancy,
        terrain,
        rules,
        interner,
    };

    if slaves.master(stable_id) == Some(building_id) {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let queried = movement::ground_pose::query_object_cell(&cells, coord);
        if slaves.admits(stable_id, building_id, queried) {
            return Ok(());
        }
    }
    call_follow_ups.scatter(stable_id, None, ScatterFlags::new(true, true));
    Ok(())
}

pub(super) fn ground_building_in_cell(
    occupancy: &OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    infantry: &crate::sim::game_entity::GameEntity,
) -> Option<u64> {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::sim::movement::locomotor::MovementLayer;
    let terrain = resolved_terrain?;
    let coord = movement::ground_pose::position_world_coord(&infantry.position);
    let cell = terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16));
    let NativeCellIdentity::Real(index) = cell else {
        return None;
    };
    let c = &terrain.cells()[index];
    occupancy.first_building_on_layer(c.rx, c.ry, MovementLayer::Ground)
}

impl Simulation {

    pub(crate) fn process_active_locomotor(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) -> Result<LocomotorProcess, super::FrameAdvanceError> {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::MOVEMENT);
        let overlay_registry = ctx.overlay_registry;
        use crate::rules::locomotor_type::LocomotorKind;

        let quiet = self.quiet(stable_id);
        let admitted = self.substrate.entities.get(stable_id).and_then(|entity| {
            let sinking = entity.sinking.is_active();
            entity.locomotor.as_ref().and_then(|locomotor| {
                (!sinking && (quiet || !entity.is_falling_down()) && !entity.lifecycle.in_limbo())
                    .then(|| locomotor.active_kind())
            })
        });
        let Some(kind) = admitted else {
            return Ok(LocomotorProcess::default());
        };

        if rules.ares()
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.ares_drop_pod().is_some())
        {
            self.process_drop_pod_locomotor(stable_id, rules, overlay_registry, &mut ctx.effects);
            return Ok(LocomotorProcess::admitted());
        }

        match kind {
            LocomotorKind::Drive
            | LocomotorKind::Ship
            | LocomotorKind::Walk
            | LocomotorKind::Mech => self
                .process_ground_locomotor_one(stable_id, rules, overlay_registry, &mut ctx.effects)
                .map(LocomotorProcess::from_ground),
            LocomotorKind::Hover => {
                complete_pending_order(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    stable_id,
                    rules,
                );
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                self.process_hover_locomotor(stable_id, rules, overlay_registry, &mut ctx.effects)
                    .map(|hover| LocomotorProcess {
                        admitted: true,
                        bridge_state_changed: hover.bridge_state_changed,
                        per_cell_ran: hover.per_cell_ran,
                        ..LocomotorProcess::default()
                    })
            }
            LocomotorKind::Fly | LocomotorKind::Jumpjet => {
                self.process_air_locomotor(stable_id, rules, overlay_registry, &mut ctx.effects)
            }
            LocomotorKind::Teleport => self.process_teleport_locomotor(stable_id, rules, ctx),
            LocomotorKind::Rocket => {
                Ok(self.process_rocket_locomotor(stable_id, rules, &mut ctx.effects))
            }
            LocomotorKind::Tunnel => {
                complete_pending_order(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    stable_id,
                    rules,
                );
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                let tunnel = self.process_tunnel_locomotor(
                    stable_id,
                    rules,
                    overlay_registry,
                    &mut ctx.effects,
                );
                Ok(LocomotorProcess {
                    admitted: true,
                    bridge_state_changed: tunnel.bridge_state_changed,
                    per_cell_ran: tunnel.per_cell_ran,
                    ..LocomotorProcess::default()
                })
            }
        }
    }

    fn process_air_locomotor(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) -> Result<LocomotorProcess, super::FrameAdvanceError> {

        if frozen_for_movement(&self.substrate.entities, &self.interner, stable_id, rules) {
            return Ok(LocomotorProcess::admitted());
        }
        let mut process = LocomotorProcess::admitted();
        complete_pending_order(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let jumpjet = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| {
                entity.locomotor.as_ref().is_some_and(|locomotor| {
                    locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
                })
            });
        let air = self.tick_air_movement_with_cell_lists_one(
            stable_id,
            rules,
            overlay_registry,
            effects,
        )?;
        process.bridge_state_changed |= air.bridge_state_changed;
        if air.touched_down && jumpjet {

            process.per_cell_ran = true;
        } else if air.touched_down {
            process.bridge_state_changed |= self.per_cell_process(
                stable_id,
                movement::PerCellReason::Arrival,
                rules,
                overlay_registry,
                effects,
            )?;
            process.per_cell_ran = true;
        }
        if !air.impact {
            return Ok(process);
        }
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return Ok(process);
        };
        if entity.category() == EntityCategory::Infantry {

            self.substrate.aircraft_tracker_remove(stable_id);
            self.infantry_crash_impact(stable_id, rules, effects);
            return Ok(process);
        }

        process.bridge_state_changed |= if jumpjet {
            self.jumpjet_crash_impact(stable_id, rules, overlay_registry, effects)
        } else {
            self.fly_crash_impact(stable_id, rules, overlay_registry, effects)
        };
        process.ended = true;
        Ok(process)
    }

    fn process_teleport_locomotor(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) -> Result<LocomotorProcess, super::FrameAdvanceError> {
        let overlay_registry = ctx.overlay_registry;
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.active_chrono_warp().is_some())
        {
            let bridge_state_changed = self.process_chrono_warp(stable_id, rules, ctx)?;
            return Ok(LocomotorProcess {
                admitted: true,
                bridge_state_changed,
                per_cell_ran: true,
                ..LocomotorProcess::default()
            });
        }
        complete_pending_order(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, &mut ctx.effects);
        let sim = self;
        let mut process = LocomotorProcess::admitted();
        let teleport_armed = sim
            .substrate
            .entities
            .get(stable_id)
            .and_then(|entity| entity.teleport_state())
            .is_some_and(|state| state.phase() == teleport_movement::TeleportPhase::Relocate);

        let teleport_reached = sim.substrate.entities.get(stable_id).is_some_and(|entity| {
            teleport_movement::warp_destination_reached(entity, sim.resolved_terrain.as_ref())
        });
        let teleport_relocating = teleport_armed && !teleport_reached;
        if teleport_relocating {

            sim.stop_all_targeting_on_detach(stable_id, rules, &mut ctx.effects);

            lose_projectile_targets(
                &sim.substrate.entities,
                &sim.substrate.spotlights,
                &sim.substrate.particle_systems,
                &sim.interner,
                &sim.terrain_objects,
                *sim.object_placement_scope_depth,
                &mut sim.projectiles,
                sim.resolved_terrain.as_ref(),
                sim.smudge_grid.as_ref(),
                stable_id,
                rules,
            );

            teleport_warp_out(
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
                &mut sim.alpha_shapes,
                stable_id,
                rules,
            );

            if let Some(eater) = sim
                .substrate
                .entities
                .get(stable_id)
                .and_then(|entity| entity.parasite.eater())
            {
                sim.parasite_exit_unit(eater, rules, &mut ctx.effects);
            }

            foot_mark_remove(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &sim.interner,
                &mut sim.lifecycle_test_events,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                stable_id,
                rules,
                overlay_registry,
            );
            Self::teleport_warp_sound(
                &mut sim.interner,
                &sim.substrate,
                sim.resolved_terrain.as_ref(),
                &mut sim.sound_events,
                stable_id,
                teleport_movement::WarpSound::Out,
                rules,
            );
        }
        sim.process_teleport(stable_id, rules, ctx);
        if teleport_relocating {
            foot_mark_put(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                stable_id,
                rules,
                overlay_registry,
            );
        }

        if teleport_reached {

            assign_null_destination(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                &sim.path_grid,
                &sim.resolved_terrain,
                &sim.shared_cell_dummy,
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                stable_id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
        }
        if teleport_relocating {

            Self::teleport_warp_sound(
                &mut sim.interner,
                &sim.substrate,
                sim.resolved_terrain.as_ref(),
                &mut sim.sound_events,
                stable_id,
                teleport_movement::WarpSound::In,
                rules,
            );

            process.bridge_state_changed |= sim.per_cell_process(
                stable_id,
                movement::PerCellReason::Arrival,
                rules,
                overlay_registry,
                &mut ctx.effects,
            )?;
            process.per_cell_ran = true;

            if let Some(locomotor) = sim
                .substrate
                .entities
                .get_mut(stable_id)
                .and_then(|entity| entity.locomotor.as_mut())
            {
                locomotor.teleport_process_stop();
            }

            let cell = sim
                .substrate
                .entities
                .get(stable_id)
                .map(|entity| (entity.position.rx() as i16, entity.position.ry() as i16));
            if let Some(cell) = cell {
                let _ =
                    sim.pickup_crate_at(stable_id, cell, rules, overlay_registry, &mut ctx.effects);
            }

            assign_null_destination(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                &sim.path_grid,
                &sim.resolved_terrain,
                &sim.shared_cell_dummy,
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                stable_id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);

            teleport_warp_out(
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
                &mut sim.alpha_shapes,
                stable_id,
                rules,
            );
        }
        Ok(process)
    }

    fn process_rocket_locomotor(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        effects: &mut super::FrameEffects<'_>,
    ) -> LocomotorProcess {
        let mut process = LocomotorProcess::admitted();
        let outcome = self.process_rocket(stable_id, rules, effects);
        process.bridge_state_changed = outcome.bridge_state_changed;
        process.ended = !self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.is_object_alive());
        process
    }
}

#[derive(Clone, Copy)]
struct GroundMoverFacts {
    kind: Option<crate::rules::locomotor_type::LocomotorKind>,
    walk_piggyback: bool,
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn process_ground_locomotor_for_test(
        &mut self,
        id: u64,
        rules: Option<&RuleSet>,
        grid: Option<&crate::sim::pathfinding::PathGrid>,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<movement::MovementTickStats, super::FrameAdvanceError> {
        install_fixture_path_grid(&mut self.path_grid, grid);
        self.process_ground_locomotor_stats_for_test(id, rules, registry)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn process_ground_locomotor_stats_for_test(
        &mut self,
        stable_id: u64,
        rules: Option<&RuleSet>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<movement::MovementTickStats, super::FrameAdvanceError> {
        let mut effects = super::FrameEffects::default();
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(tube_active)
        {
            return self
                .tube_object_turn(
                    stable_id,
                    rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
                    overlay_registry,
                    &mut effects,
                )
                .map(|turn| turn.movement);
        }
        self.process_ground_locomotor_one(
            stable_id,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            overlay_registry,
            &mut effects,
        )
        .map(|outcome| outcome.movement)
    }

    pub(crate) fn process_ground_locomotor_one(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) -> Result<GroundLocomotorOutcome, super::FrameAdvanceError> {

        if frozen_for_movement(&self.substrate.entities, &self.interner, stable_id, rules) {
            return Ok(GroundLocomotorOutcome {
                movement: Default::default(),
                bridge_state_changed: false,
            });
        }

        if !self.idle_sleep.check && self.substrate.entities.is_locomotor_resting(stable_id) {
            self.idle_sleep.locomotor += 1;
            sample_ground_locomotor_slope(
                &mut self.substrate.entities,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                stable_id,
            );
            return Ok(GroundLocomotorOutcome::default());
        }
        complete_pending_order(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            stable_id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);

        let facts = self
            .substrate
            .entities
            .get(stable_id)
            .map(|entity| GroundMoverFacts {
                kind: entity.locomotor.as_ref().map(|loco| loco.active_kind()),
                walk_piggyback: entity.locomotor.as_ref().is_some_and(|loco| {
                    loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk
                        && loco.piggyback().is_some()
                }),
            });
        let guard_walk = facts.is_some_and(|facts| facts.walk_piggyback)
            && self
                .substrate
                .entities
                .get_mut_if(stable_id, |entity| {
                    entity.locomotor.as_ref().is_some_and(|loco| {
                        loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk
                            && loco.piggyback().is_some()
                    })
                })
                .and_then(|entity| entity.locomotor.as_mut())
                .is_some_and(|loco| {
                    loco.set_walk_processing(true);
                    true
                });
        let result =
            self.process_ground_movement(stable_id, facts, rules, overlay_registry, effects);
        if guard_walk
            && let Some(loco) = self
                .substrate
                .entities
                .get_mut(stable_id)
                .and_then(|e| e.locomotor.as_mut())
        {
            loco.set_walk_processing(false);
        }
        result
    }
}

fn sample_ground_locomotor_slope(
    entities: &mut EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    stable_id: u64,
) {
    let Some(entity) = entities.get(stable_id) else {
        return;
    };
    if movement::slope_transition::state_for_entity(entity).is_none() {
        return;
    }
    let Some(slope) = resolved_terrain
        .and_then(|terrain| terrain.cell(entity.position.rx(), entity.position.ry()))
        .map(|cell| cell.slope_type)
    else {
        return;
    };
    if let Some(entity) = entities.get_mut_if(stable_id, |entity| {
        movement::slope_transition::process_entry_changes(entity, slope)
    }) {
        movement::slope_transition::sample_process_entry(entity, slope, binary_frame);
    }
}

impl Simulation {
    fn process_ground_movement(
        &mut self,
        stable_id: u64,
        facts: Option<GroundMoverFacts>,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) -> Result<GroundLocomotorOutcome, super::FrameAdvanceError> {
        let sim = self;
        let mut outcome = GroundLocomotorOutcome::default();
        if facts.is_some_and(|facts| {
            facts.kind == Some(crate::rules::locomotor_type::LocomotorKind::Mech)
        }) && let Some(changed) =
            sim.process_mech_head(stable_id, rules, overlay_registry, effects)?
        {
            outcome.bridge_state_changed |= changed;
            outcome.movement.movers_total += 1;
            return Ok(outcome);
        }
        sample_ground_locomotor_slope(
            &mut sim.substrate.entities,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            stable_id,
        );
        match sim.process_track_turn(
            stable_id,
            rules,
            overlay_registry,
            effects,
            &mut outcome.bridge_state_changed,
        )? {
            movement::track_turn::TrackProcessEntry::Movement => {}
            movement::track_turn::TrackProcessEntry::Tail => {
                sim.track_process_rest_tail(stable_id, rules, effects);
                return Ok(outcome);
            }
            movement::track_turn::TrackProcessEntry::Return => return Ok(outcome),
        }

        let mut pending_movement = movement::movement_tick::begin_movement(
            &mut sim.substrate.entities,
            stable_id,
            sim.path_grid.as_deref(),
            sim.session.binary_frame(),
            sim.resolved_terrain.as_ref(),
            *sim.playfield_bounds,
            &sim.interner,
            rules,
            &sim.houses,
        );

        let frame_error = |sim: &Simulation, cause| super::FrameAdvanceError {
            tick: sim.session.tick(),
            binary_frame: sim.session.binary_frame(),
            entity_id: stable_id,
            cause,
        };
        let mut retry = false;
        let mut process_tail = true;
        loop {
            if let Some(mut request) = pending_movement.take_foot_path_request() {
                let outcome = sim
                    .run_foot_path_request(&mut request, rules, overlay_registry, effects)
                    .map_err(|cause| frame_error(sim, cause))?;
                if outcome == movement::FootPathOutcome::Resume {
                    pending_movement.reenter_mover(
                        sim.playfield_bounds(),
                        &mut sim.substrate.entities,
                        &sim.interner,
                        &sim.houses,
                        sim.path_grid.as_deref(),
                        sim.resolved_terrain.as_ref(),
                        sim.session.binary_frame(),
                        movement::movement_tick::MoverReentry::FootPath(request),
                        rules,
                    );
                }
            }
            if let Some(request) = pending_movement.take_walk_admission_request() {
                let retry = sim
                    .run_walk_admission_request(request, rules, overlay_registry, effects)
                    .map_err(|cause| frame_error(sim, cause))?;
                if let Some(request) = retry {

                    pending_movement.request_foot_path(request);
                    continue;
                }
            }

            if let Some((id, family)) = pending_movement.take_track_movement() {
                let out = sim
                    .run_track_process_movement(
                        id,
                        family,
                        movement::ProcessMovementArgs::OUTER,
                        rules,
                        effects,
                    )
                    .map_err(|cause| frame_error(sim, cause))?;

                if out {
                    process_tail = false;
                }
                if !out
                    && sim
                        .substrate
                        .entities
                        .get(id)
                        .is_some_and(|entity| entity.lifecycle.object_alive())
                {
                    pending_movement.record_native_track(
                        movement::track_process::TrackInvocation::after_process_movement(
                            id, family,
                        ),
                    );
                }
            }
            let Some(invocation) = pending_movement
                .take_native_track()

                .filter(|invocation| {
                    sim.substrate
                        .entities
                        .get(invocation.entity_id)
                        .is_some_and(|entity| entity.lifecycle.object_alive())
                })
            else {
                break;
            };
            let invocation = movement::track_process::TrackInvocation {
                retry,
                ..invocation
            };
            let pass = sim
                .run_track_process(invocation, rules, overlay_registry, effects)
                .map_err(|cause| frame_error(sim, cause))?;
            outcome.bridge_state_changed |= pass.bridge_state_changed;
            pending_movement.record_track_movement(pass.moved);

            if invocation.active_gate && pass.aborted {
                process_tail = false;
                break;
            }
            if retry || !invocation.active_gate {
                break;
            }
            let continued = begin_track_end_continuation(
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                invocation.entity_id,
                invocation.family,
                rules,
            );
            sim.apply_call_follow_ups(rules, effects);
            if !continued.map_err(|cause| frame_error(sim, cause))? {
                break;
            }
            pending_movement.reenter_mover(
                sim.playfield_bounds(),
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                movement::movement_tick::MoverReentry::AfterTrackEnd(invocation.entity_id),
                rules,
            );
            retry = true;
        }
        if let Some((id, head)) = pending_movement.take_walk_per_cell() {
            outcome.bridge_state_changed |=
                sim.run_completed_walk_step(id, head, rules, overlay_registry, effects)?;
        }
        if let Some((id, coord)) = pending_movement.take_walk_boundary() {
            run_walk_boundary(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                coord,
                rules,
                overlay_registry,
            );
            pending_movement.record_track_movement(1);
        }

        outcome
            .movement
            .merge(movement::movement_tick::finish_movement_pass(
                pending_movement,
            ));
        if process_tail {
            sim.track_process_rest_tail(stable_id, rules, effects);
        }
        Ok(outcome)
    }

    fn foot_edge_sounds(
        &mut self,
        stable_id: u64,
        quiet: bool,
        rules: &RuleSet,
        effects: &mut super::FrameEffects<'_>,
    ) {
        foot_edge_sounds(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            stable_id,
            quiet,
            rules,
            effects,
        )
    }
}

fn foot_edge_sounds(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    stable_id: u64,
    quiet: bool,
    rules: &RuleSet,
    effects: &mut super::FrameEffects<'_>,
) {

    if !quiet
        && let Some(entity) = substrate.entities.get_mut_if(
            stable_id,
            crate::sim::game_entity::GameEntity::falling_edge_pending,
        )
        && entity.observe_falling_edge()
        && let Some(voice) = interner
            .object_type(entity.type_ref(), rules)
            .and_then(|object| object.voice_falling.as_deref())
    {
        let event = super::SimSoundEvent::voc_at_location(rules.sound_name(voice), entity, terrain);
        sounds.emit(event);
    }
    crate::sim::world::Simulation::sinking_edge_sounds(
        interner,
        &mut *substrate,
        &mut *sounds,
        stable_id,
        rules,
    );
    crate::sim::world::Simulation::crash_edge_sounds(
        interner,
        &mut *substrate,
        &mut *sounds,
        session,
        houses,
        stable_id,
        rules,
    );

    if let Some(entity) = substrate.entities.get(stable_id) {
        effects.update_looping_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &substrate.entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
            stable_id,
            crate::sim::world::Simulation::movement_sound_world(entity),
        );
    }
}

impl Simulation {

    fn foot_pending_entry_and_parasite(
        &mut self,
        stable_id: u64,
        quiet: bool,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) {
        let sim = self;
        if quiet {
            return;
        }

        if sim
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| !entity.is_warping_in() && entity.pending_entry().is_some())
        {
            crate::sim::docking::building_dock::try_pending_entry(sim, rules, stable_id, effects);
            sim.apply_call_follow_ups(rules, effects);
        }

        sim.parasite_ai_for_victim(stable_id, rules, overlay_registry, effects);
    }

    pub(crate) fn answer_batched_work(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) {
        let scans = batched_scans(
            self.scan_batch.as_ref(),
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            rules,
            overlay_registry,
        );
        let objects = if scans.is_some() {
            batched_scan_objects(&self.substrate.logic)
        } else {
            0
        };
        let scanned = match self.answer_batched_path_searches(
            rules,
            (objects, |world: &Simulation, index: usize| {
                scans.as_ref()?.answer(
                    world.playfield_bounds(),
                    world.playfield_size_height(),
                    &world.substrate.logic,
                    &world.substrate.display,
                    &world.substrate.occupancy,
                    &world.substrate.raw_cell_occupation,
                    &world.substrate.entities,
                    &world.substrate.voxel_anims,
                    &world.interner,
                    &world.type_tech_levels,
                    &world.terrain_objects,
                    &world.session,
                    &world.scenario_rng,
                    &world.fog,
                    &world.house_alliances,
                    &world.active_wave_links,
                    &world.team_script_vm,
                    &world.houses,
                    world.zone_grid.as_ref(),
                    world.path_grid.as_deref(),
                    world.resolved_terrain.as_ref(),
                    world.overlay_grid.as_ref(),
                    &world.power_states,
                    &world.planning,
                    index,
                )
            }),
        ) {
            Some(scanned) => scanned,

            None => {
                let _area =
                    crate::sim::frame_profile::area(crate::sim::frame_profile::phase::TARGETING);
                let world = &*self;
                crate::sim::parallel::filter_map_indices(objects, |index| {
                    scans.as_ref()?.answer(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        &world.substrate.logic,
                        &world.substrate.display,
                        &world.substrate.occupancy,
                        &world.substrate.raw_cell_occupation,
                        &world.substrate.entities,
                        &world.substrate.voxel_anims,
                        &world.interner,
                        &world.type_tech_levels,
                        &world.terrain_objects,
                        &world.session,
                        &world.scenario_rng,
                        &world.fog,
                        &world.house_alliances,
                        &world.active_wave_links,
                        &world.team_script_vm,
                        &world.houses,
                        world.zone_grid.as_ref(),
                        world.path_grid.as_deref(),
                        world.resolved_terrain.as_ref(),
                        world.overlay_grid.as_ref(),
                        &world.power_states,
                        &world.planning,
                        index,
                    )
                })
            }
        };
        if scans.is_some() {
            install_scan_answers(&mut self.scan_batch, scanned);
        }
    }

    pub(super) fn advance_live_object_pass(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) -> Result<LiveObjectPassOutcome, super::FrameAdvanceError> {

        begin_turn_streams(
            &mut self.scenario_rng,
            *self.turn_streams,
            self.session.binary_frame(),
        );
        self.answer_batched_work(rules, overlay_registry);
        let mut object_ctx = techno_ai::ObjectAiCtx {
            effects: effects.reborrow(),
            overlay_registry,
        };

        let mut outcome = LiveObjectPassOutcome::default();

        if let Some(current) = self.session.current_house() {
            let kept = self
                .houses
                .keys()
                .copied()
                .filter(|&house| owner_is_human(&self.session, &self.houses, house))
                .chain([current])
                .collect();
            self.fog.defer_plane_writes(kept);
        }

        let clients = fog_viewers(&self.session, &self.houses, &self.reveal_viewers);
        self.reveal_viewers.begin(clients);

        self.civilian_house_memo.begin();

        self.interner.cover_types(rules);

        let mut walked = Ok(());
        let mut walk = super::sim_object_admission::LiveObjectWalk::default();
        while let Some(stable_id) =
            next_live_object(&self.substrate.logic, &self.substrate.entities, &mut walk)
        {
            #[cfg(any(test, feature = "test-support"))]
            let _draw_context = crate::sim::rng::observe_logic_object(stable_id);

            enter_turn_stream(&mut self.scenario_rng, *self.turn_streams, stable_id);
            let visited = visit_live_object(self, stable_id, rules, &mut object_ctx, &mut outcome);
            leave_turn_stream(&mut self.scenario_rng, *self.turn_streams, stable_id);
            if let Err(error) = visited {
                walked = Err(error);
                break;
            }
        }
        self.fog.settle_plane_writes();
        self.reveal_viewers.end();
        self.civilian_house_memo.end();
        finish_batched_path_searches(&mut self.path_batch);
        finish_batched_scans(&mut self.scan_batch);
        end_turn_streams(&mut self.scenario_rng, *self.turn_streams);
        walked?;
        mark_resting_after_pass(
            &self.substrate.logic,
            &self.substrate.hidden_occupation,
            &mut self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.object_custom_sounds,
            &self.houses,
            &self.idle_sleep,
            self.resolved_terrain.as_ref(),
            rules,
        );
        Ok(outcome)
    }
}

fn visit_live_object(
    sim: &mut Simulation,
    stable_id: u64,
    rules: &RuleSet,
    object_ctx: &mut techno_ai::ObjectAiCtx<'_>,
    outcome: &mut LiveObjectPassOutcome,
) -> Result<(), super::FrameAdvanceError> {
    #[cfg(feature = "debug-tools")]
    let debug_before = sim
        .substrate
        .entities
        .get(stable_id)
        .and_then(crate::sim::debug_event_log::DebugObservation::capture);

    let check = match sim.visit_sleeper(stable_id, rules, &mut object_ctx.effects) {
        super::idle_sleep::SleepVisit::Counted => return Ok(()),
        super::idle_sleep::SleepVisit::Awake => None,
        super::idle_sleep::SleepVisit::Check(check) => Some(check),
    };
    let turn = sim.advance_live_object_turn(stable_id, rules, object_ctx)?;

    if has_world_follow_ups(&sim.substrate.anims, &sim.substrate.discovery_follow_ups) {
        sim.apply_world_follow_ups(rules, &mut object_ctx.effects);
    }
    if let Some(check) = check {
        sim.finish_sleep_check(stable_id, *check);
    }

    sleep_after_turn(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.object_custom_sounds,
        &sim.team_script_vm,
        &sim.houses,
        &sim.idle_sleep,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.planning,
        &sim.trigger_runtime,
        stable_id,
        rules,
    );
    #[cfg(feature = "debug-tools")]
    if let Some(before) = debug_before
        && let Some(entity) = sim.substrate.entities.get_mut(stable_id)
    {
        before.record(entity, sim.session.binary_frame());
    }
    if turn.tube_turn {
        outcome.tube_turns.insert(stable_id);
    }
    outcome.destroyed_structure |= turn.destroyed_structure;
    outcome.bridge_state_changed |= turn.bridge_state_changed;
    outcome.ownership_changed |= turn.ownership_changed;
    Ok(())
}

impl Simulation {
    pub(super) fn advance_live_object_turn(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        object_ctx: &mut techno_ai::ObjectAiCtx<'_>,
    ) -> Result<ObjectTurnOutcome, super::FrameAdvanceError> {
        let sim = self;
        let overlay_registry = object_ctx.overlay_registry;
        let mut outcome = ObjectTurnOutcome::default();

        sim.substrate.entities.focus(stable_id);

        let (tube_active_at_entry, was_structure, entered_quiet) = sim
            .substrate
            .entities
            .get_and_quiet(stable_id)
            .map_or((false, false, false), |(entity, quiet)| {
                (
                    !quiet && tube_active(entity),
                    entity.category() == EntityCategory::Structure,
                    quiet,
                )
            });
        let quiet = |sim: &Simulation| entered_quiet && sim.quiet(stable_id);
        #[cfg(debug_assertions)]
        if entered_quiet {
            check_quiet(
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.session.binary_frame(),
                stable_id,
                rules,
            );
        }
        let _building_area = was_structure
            .then(|| crate::sim::frame_profile::area(crate::sim::frame_profile::phase::BUILDINGS));

        let mut ai = sim.steady_ai_visit(stable_id, rules, object_ctx);
        if let Some(error) = ai.frame_error.take() {
            return Err(error);
        }
        outcome.bridge_state_changed |= ai.bridge_state_changed;
        outcome.destroyed_structure |= ai.destroyed_structure;
        outcome.ownership_changed |= ai.ownership_changed();

        let Some(entity) = sim.substrate.entities.get(stable_id) else {
            outcome.destroyed_structure |= was_structure;
            return Ok(outcome);
        };
        let dying = entity.death.is_dying();
        let foot = matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        );
        if was_structure && dying {
            outcome.destroyed_structure = true;
        }
        if dying || (!tube_active_at_entry && foot && !entity.lifecycle.object_alive()) {

            return Ok(outcome);
        }

        if !quiet(sim) && entity.ai_frozen() {
            return Ok(outcome);
        }

        if !foot && entity.locomotor.is_none() {
            if entity.lifecycle.object_alive() {

                foot_edge_sounds(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &sim.fog,
                    &sim.house_alliances,
                    &mut sim.sound_events,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    &sim.super_weapons,
                    stable_id,
                    false,
                    rules,
                    &mut object_ctx.effects,
                );
                sim.foot_pending_entry_and_parasite(
                    stable_id,
                    false,
                    rules,
                    overlay_registry,
                    &mut object_ctx.effects,
                );

                let receipt = sim.commit_no_fire(rules, &mut object_ctx.effects);
                outcome.bridge_state_changed |= receipt.bridge_state_changed;
                outcome.destroyed_structure |= receipt.structure_destroyed;
            }
            return Ok(outcome);
        }

        if rules.ares()
            && !tube_active_at_entry
            && sim.substrate.entities.get(stable_id).is_some_and(|entity| {
                matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                )
            })
        {
            outcome.bridge_state_changed |= sim.ares_foot_firestorm(
                stable_id,
                rules,
                overlay_registry,
                &mut object_ctx.effects,
            );
            ares_foot_tiberium_heal(
                &mut sim.substrate.entities,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                stable_id,
                rules,
            );
            if sim
                .substrate
                .entities
                .get(stable_id)
                .is_none_or(|entity| entity.death.is_dying() || !entity.lifecycle.object_alive())
            {
                return Ok(outcome);
            }
        }

        if !tube_active_at_entry
            && !quiet(sim)
            && let Some(entity) = sim.substrate.entities.get_mut_if(stable_id, |entity| {
                matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                ) && entity.mission_leaf.foot_idle_entry_latch() != 0
            })
        {
            entity.mission_leaf.set_foot_idle_entry_latch(0);
        }

        if !tube_active_at_entry
            && let Some(receipt) = crate::sim::combat::world_receiver::apply_foot_radiation(
                sim,
                rules,
                stable_id,
                overlay_registry,
                &mut object_ctx.effects,
            )
        {
            outcome.destroyed_structure |= receipt.structure_destroyed;
            outcome.bridge_state_changed |= receipt.bridge_state_changed;
        }

        if !tube_active_at_entry
            && sim.substrate.entities.get(stable_id).is_none_or(|entity| {
                entity.death.is_dying()
                    || (matches!(
                        entity.category(),
                        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                    ) && !entity.lifecycle.object_alive())
            })
        {
            return Ok(outcome);
        }

        if !tube_active_at_entry {

            promote_balloon_playfield_membership_before_process(
                sim.playfield_bounds(),
                &mut sim.substrate.entities,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                stable_id,
                rules,
            );
            refresh_high_flying_sight_before_process(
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
                &mut sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                stable_id,
                rules,
                &mut object_ctx.effects,
            );
            dispatch_airborne_cell_tag_event(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                &sim.trigger_runtime,
                sim.session.binary_frame(),
                stable_id,
                super::UninitContext::new(rules).with_effects(&mut object_ctx.effects),
            );

            sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
        }

        let mut body_frame_before_process = if quiet(sim) {
            None
        } else {
            let Some(counter) = sim
                .substrate
                .entities
                .get(stable_id)
                .map(|entity| entity.body_frame_counter.get())
            else {
                return Ok(outcome);
            };
            Some(counter)
        };

        let process = if tube_active_at_entry {
            outcome.tube_turn = true;
            let tube =
                sim.tube_object_turn(stable_id, rules, overlay_registry, &mut object_ctx.effects)?;
            LocomotorProcess {
                movement: tube.movement,
                bridge_state_changed: tube.bridge_state_changed,
                per_cell_ran: tube.per_cell_ran,
                ..LocomotorProcess::default()
            }
        } else {
            sim.process_active_locomotor(stable_id, rules, object_ctx)?
        };
        outcome.movement.merge(process.movement);
        outcome.bridge_state_changed |= process.bridge_state_changed;

        if process.ended
            || sim
                .substrate
                .entities
                .get(stable_id)
                .is_none_or(|e| e.death.is_dying() || !e.lifecycle.object_alive())
        {
            return Ok(outcome);
        }

        if body_frame_before_process.is_none() && !quiet(sim) {
            body_frame_before_process = sim
                .substrate
                .entities
                .get(stable_id)
                .map(|entity| entity.body_frame_counter.get());
        }
        if process.admitted
            && foot_body_counter_admitted(tube_active_at_entry)
            && body_frame_before_process.is_some()
        {
            let foot_body_cadence = sim.substrate.entities.get(stable_id).and_then(|entity| {
                if !entity.category().is_foot() {
                    return None;
                }
                let object = sim.interner.object_type(entity.type_ref(), rules)?;
                let air_rate = if rules.ares() {
                    object.techno_combat().movement().air_rate()
                } else {
                    0
                };
                Some((
                    crate::sim::animation::FootBodyCadence {
                        walk_rate: object.walk_rate,
                        idle_rate: object.idle_rate,
                    },
                    object.hover_attack,
                    object.deploy_to_land,
                    air_rate,
                ))
            });
            let frame = sim.session.binary_frame();
            if let Some((cadence, hover_attack, deploy_to_land, air_rate)) = foot_body_cadence {

                let speed_rules =
                    crate::sim::movement::SpeedRules::new(rules, &sim.interner, &sim.houses);
                let due = sim.substrate.entities.get(stable_id).is_some_and(|entity| {
                    crate::sim::animation::foot_body_frame_due(
                        entity,
                        speed_rules,
                        cadence,
                        hover_attack,
                        deploy_to_land,
                        air_rate,
                        sim.resolved_terrain.as_ref(),
                        frame,
                    )
                });

                if let Some(entity) = sim.substrate.entities.get_mut_if(stable_id, |_| due) {
                    crate::sim::animation::tick_foot_body_frame_counter(entity, due);
                }
            }
        }

        if tube_active_at_entry {
            return Ok(outcome);
        }

        if let Some(body_frame_before_process) = body_frame_before_process {
            Self::tick_move_sound_after_process(
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &mut sim.substrate,
                &mut sim.sound_events,
                &sim.houses,
                stable_id,
                body_frame_before_process,
                rules,
            );
        }
        sim.foot_edge_sounds(stable_id, quiet(sim), rules, &mut object_ctx.effects);

        foot_idle_scatter(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            stable_id,
        );
        sim.apply_call_follow_ups(rules, &mut object_ctx.effects);

        try_end_piggyback(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            stable_id,
            rules,
        );

        if let Some(entity) = sim
            .substrate
            .entities
            .get_mut_if(stable_id, |entity| entity.ion_blast_lift_pixels() != 0)
        {
            entity.clear_ion_blast_lift();
        }
        sim.foot_pending_entry_and_parasite(
            stable_id,
            quiet(sim),
            rules,
            overlay_registry,
            &mut object_ctx.effects,
        );

        update_unit_disguise(
            &mut sim.substrate,
            &mut sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            stable_id,
            rules,
        )
        .map_err(|cause| super::FrameAdvanceError {
            tick: sim.session.tick(),
            binary_frame: sim.session.binary_frame(),
            entity_id: stable_id,
            cause,
        })?;

        let category = sim.substrate.entities.category_of(stable_id);
        if category == Some(EntityCategory::Aircraft)
            && sim
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| !entity.lifecycle.object_alive())
        {
            return Ok(outcome);
        }
        if sim.tick_ship_sinking(stable_id, rules, overlay_registry, &mut object_ctx.effects) {
            return Ok(outcome);
        }

        if category == Some(EntityCategory::Aircraft) {
            emit_aircraft_trailer(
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
                &mut sim.alpha_shapes,
                stable_id,
                rules,
            )
            .map_err(|cause| super::FrameAdvanceError {
                tick: sim.session.tick(),
                binary_frame: sim.session.binary_frame(),
                entity_id: stable_id,
                cause,
            })?;
        }

        let infantry = category == Some(EntityCategory::Infantry);
        if infantry {

            if rules.ares()
                && let Some(entity) = sim.substrate.entities.get_mut(stable_id)
                && entity.is_object_alive()
                && !entity.lifecycle.in_limbo()
                && let Some(obj) = sim.interner.object_type(entity.type_ref(), rules)
            {
                entity.reload_techno_ammo(obj, sim.session.binary_frame() as i32, rules.ares());
            }

            scatter_idle_infantry_from_building(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                &sim.ares_firestorm,
                stable_id,
                rules,
            )
            .map_err(|cause| super::FrameAdvanceError {
                tick: sim.session.tick(),
                binary_frame: sim.session.binary_frame(),
                entity_id: stable_id,
                cause,
            })?;
            sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
            let receipt = sim
                .infantry_action_turn(stable_id, rules, overlay_registry, &mut object_ctx.effects)
                .map_err(|cause| super::FrameAdvanceError {
                    tick: sim.session.tick(),
                    binary_frame: sim.session.binary_frame(),
                    entity_id: stable_id,
                    cause,
                })?;
            outcome.bridge_state_changed |= receipt.bridge_state_changed;
            outcome.destroyed_structure |= receipt.structure_destroyed;
            if sim
                .substrate
                .entities
                .get(stable_id)
                .is_none_or(|actor| !actor.is_ai_alive())
            {
                return Ok(outcome);
            }
        }

        if category == Some(EntityCategory::Aircraft) {
            if remove_aircraft_off_map(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.team_script_vm,
                sim.resolved_terrain.as_ref(),
                stable_id,
                rules,
            ) {
                sim.apply_call_follow_ups(rules, &mut object_ctx.effects);
                return Ok(outcome);
            }

            sim.cleanup_aircraft_dummy_cells(stable_id, rules, &mut object_ctx.effects);
        }

        crate::sim::miner::miner_system::unit_ai_clear_harvesting(&mut sim.substrate, stable_id);

        if !infantry {

            let receipt = if quiet(sim) {
                sim.commit_no_fire(rules, &mut object_ctx.effects)
            } else {
                sim.commit_fire_visit(
                    crate::sim::combat::world_fire::FireVisit::UnitTarget(stable_id),
                    rules,
                    overlay_registry,
                    &mut object_ctx.effects,
                )
            };
            outcome.bridge_state_changed |= receipt.bridge_state_changed;
            outcome.destroyed_structure |= receipt.structure_destroyed;

            sim.unit_update_visceroid(stable_id, rules, &mut object_ctx.effects);

            wrap_drone_stage(&mut sim.substrate.entities, &sim.interner, stable_id, rules);

            let now = sim.session.binary_frame() as i32;
            if let Some(entity) = sim.substrate.entities.get_mut_if(stable_id, |entity| {
                entity.category() == EntityCategory::Unit
                    && sim
                        .interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|obj| entity.reload_unit_ammo_writes(obj, now))
            }) && let Some(obj) = sim.interner.object_type(entity.type_ref(), rules)
            {
                entity
                    .reload_unit_ammo(obj, sim.session.binary_frame() as i32, rules.ares())
                    .map_err(|cause| super::FrameAdvanceError {
                        tick: sim.session.tick(),
                        binary_frame: sim.session.binary_frame(),
                        entity_id: stable_id,
                        cause,
                    })?;
            }
            object_ai_post_movement_promote_one(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                stable_id,
                rules,
            );

            sim.unit_ai_seek_repair(stable_id, rules, &mut object_ctx.effects);

            crate::sim::miner::miner_system::unit_ai_nudge_off_refinery_pad(
                sim,
                stable_id,
                rules,
                &mut object_ctx.effects,
            );
        }
        if category == Some(EntityCategory::Aircraft) {
            aircraft_crash_smoke(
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
                &mut sim.houses,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                stable_id,
                rules,
            );

            carryall_carry_cargo(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                stable_id,
                rules,
                overlay_registry,
            );
        }
        Ok(outcome)
    }
}
