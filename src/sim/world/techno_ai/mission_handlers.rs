use super::{Simulation, can_acquire_target};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_entry::foot_enter_battle_bunker;
use crate::sim::building_entry::foot_enter_bio_reactor;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::deploy::own_map_cell;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::mission::authority::{LiveReadyInputProvider, rate_epilogue};
use crate::sim::mission::{MISSION_STUB_FRAMES, MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::owns_foot_approach;
use crate::sim::movement::set_infantry_null_destination;
use crate::sim::movement::walk_stop_moving;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::begin_slave_hunt;
use crate::sim::slave_manager::reset_slave_manager;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::tesla_charging::acquire_adjacent_tesla_coil;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameEffects;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::unit_repair_seek::unit_mission_repair;
use crate::sim::world::world_spawn::building_enter_idle_mode;
use crate::sim::world::world_spawn::entity_object_type;
use crate::util::direction::DIRECTION_DELTAS;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "foot_mission_oracle_tests.rs"]
pub(in crate::sim::world::techno_ai) mod foot_mission_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "deployed_guard_oracle_tests.rs"]
mod deployed_guard_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "automatic_deploy_oracle_tests.rs"]
mod automatic_deploy_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "infantry_move_oracle_tests.rs"]
mod infantry_move_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "../infantry_fire_oracle_tests.rs"]
mod infantry_fire_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "hover_attack_tests.rs"]
mod hover_attack_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "guard_sabotage_tests.rs"]
mod guard_sabotage_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "hunt_idle_tests.rs"]
mod hunt_idle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "campaign_hunt_oracle_tests.rs"]
mod campaign_hunt_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "area_guard_post_tests.rs"]
mod area_guard_post_tests;

fn foot_mission_handler_due(entities: &EntityStore, id: u64, now: u32) -> bool {
    entities.get(id).is_some_and(|entity| {
        matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        ) && entity.mission_handler_due(now)
    })
}

pub(crate) fn dispatch_foot_mission(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut super::ObjectAiCtx<'_>,
) -> Result<bool, crate::rules::overlay_types::TiberiumImageError> {
    let mut bridge_changed = false;
    let now = sim.session.binary_frame();
    if !foot_mission_handler_due(&sim.substrate.entities, id, now) {
        return Ok(bridge_changed);
    }
    let input = {
        let Some(entity) = sim.substrate.entities.get(id) else {
            return Ok(bridge_changed);
        };
        let category = entity.category();
        let mission = entity.mission.current().known();
        let depot_dock_state = crate::sim::docking::building_dock::depot_owns_enter(
            &sim.substrate.entities,
            &sim.interner,
            rules,
            id,
        );
        let refinery_dock_miner = !depot_dock_state
            && matches!(
                mission,
                Some(MissionType::Enter) | Some(MissionType::Unload)
            )
            && sim
                .substrate
                .entities
                .get(id)
                .is_some_and(crate::sim::game_entity::GameEntity::is_harvester);

        let moving = entity.navigation.nav_com().is_some()
            || crate::sim::movement::motion_query::is_moving(entity) == Some(true);
        MissionHandlerInput {
            category,
            mission,
            refinery_dock_miner,
            moving_or_queued: moving || entity.mission.queued() != MissionId::NONE,
            has_attack_target: entity.attack_target.target().is_some(),

            #[cfg(any(test, feature = "test-support"))]
            has_destination: entity.navigation.nav_com().is_some(),
            #[cfg(any(test, feature = "test-support"))]
            effective_mission: entity.mission.effective().known(),

            infantry_deployed_do_type: entity.infantry_deploy_doing(),

            infantry_deploy_fire_stance: entity.infantry_deploy_doing()
                && sim
                    .interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|obj| {
                        obj.deploy_fire
                            && !deploy_shim_desolator(obj, rules.ares())
                            && obj.undeploy_delay < 0
                    }),
        }
    };

    let bunker_unload = input.category == EntityCategory::Unit
        && input.mission == Some(MissionType::Unload)
        && crate::sim::docking::bunker_link::unit_unload_empties_bunker(
            sim,
            id,
            rules,
            &mut ctx.effects,
        );
    let mut infantry_guard_handled = false;
    let evaluation = match (input.category, input.mission) {

        (EntityCategory::Unit, Some(MissionType::Repair)) => {
            let delay = match unit_mission_repair(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &mut sim.substrate,
                &sim.interner,
                &sim.production,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                id,
                rules,
            ) {
                std::ops::ControlFlow::Break(delay) => delay,
                std::ops::ControlFlow::Continue(()) => {
                    sim.apply_call_follow_ups(rules, &mut ctx.effects);
                    crate::sim::world::unit_repair_seek::unit_mission_repair_rate(
                        &sim.substrate.entities,
                        id,
                        rules,
                    )
                }
            };
            MissionHandlerEvaluation::cadence(delay)
        }

        (EntityCategory::Unit, Some(MissionType::Harvest)) => {
            let Some(delay) = crate::sim::miner::mission_harvest(
                sim,
                rules,
                ctx.overlay_registry,
                id,
                &mut ctx.effects,
            )?
            else {
                return Ok(bridge_changed);
            };
            MissionHandlerEvaluation::cadence(delay)
        }

        (EntityCategory::Unit, Some(MissionType::Move))
            if sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.is_deployed()) =>
        {
            MissionHandlerEvaluation {
                delay: 1,
                queue: Some(MissionType::Guard),
            }
        }

        (EntityCategory::Infantry, Some(MissionType::Move))
            if input.infantry_deployed_do_type
                && sim.substrate.entities.get(id).is_some_and(|actor| {
                    owner_is_human(&sim.session, &sim.houses, actor.owner())
                }) =>
        {
            set_infantry_null_destination(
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
                &sim.trigger_runtime,
                id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            MissionHandlerEvaluation::cadence(1)
        }

        (EntityCategory::Infantry, Some(MissionType::Move))
            if input.infantry_deployed_do_type
                && sim
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|actor| {
                        sim.interner.object_type_in_category(
                            actor.type_ref(),
                            crate::rules::object_type::ObjectCategory::Infantry,
                            rules,
                        )
                    })
                    .is_some_and(|object| object.undeploy_delay < 0) =>
        {
            let _ = infantry_do_action(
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
                &sim.trigger_runtime,
                id,
                crate::sim::movement::infantry_action::DO_UNDEPLOY,
                false,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            let count = sim
                .substrate
                .entities
                .get(id)
                .and_then(|actor| {
                    sim.interner.object_type_in_category(
                        actor.type_ref(),
                        crate::rules::object_type::ObjectCategory::Infantry,
                        rules,
                    )
                })
                .and_then(|object| {
                    rules.animation_sequence_in_category(
                        crate::rules::object_type::ObjectCategory::Infantry,
                        &object.id,
                    )
                })
                .and_then(|set| set.infantry_action(31))
                .map_or(0, |record| record.frames_per_facing);
            MissionHandlerEvaluation::cadence(count)
        }
        (EntityCategory::Unit | EntityCategory::Infantry, Some(MissionType::Move)) => {

            if input.category == EntityCategory::Unit {
                let ticks = sim
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| sim.object_type(entity.type_ref(), rules))
                    .map_or(0, |object| object.deploy_time_ticks);
                if let Some(entity) = sim.substrate.entities.get_mut(id) {
                    entity.close_door(ticks, now);
                }
            }
            if input.moving_or_queued {
                MissionHandlerEvaluation::cadence(rate_epilogue(
                    rules,
                    MissionType::Move,
                    &mut sim.scenario_rng,
                ))
            } else if input.category == EntityCategory::Unit {

                sim.unit_enter_idle_mode(id, rules, false, &mut ctx.effects);
                MissionHandlerEvaluation::cadence(1)
            } else {
                sim.infantry_enter_idle_mode(id, rules, ctx.overlay_registry, &mut ctx.effects);
                MissionHandlerEvaluation::cadence(1)
            }
        }
        (EntityCategory::Unit | EntityCategory::Infantry, Some(MissionType::Patrol)) => {
            MissionHandlerEvaluation::cadence(super::foot_patrol::mission_patrol(
                sim, id, rules, ctx,
            ))
        }

        (EntityCategory::Unit, Some(MissionType::Enter)) => {
            MissionHandlerEvaluation::cadence(crate::sim::mission::enter::mission_enter(
                sim,
                rules,
                ctx.overlay_registry,
                id,
                &mut ctx.effects,
            ))
        }
        (EntityCategory::Infantry, Some(MissionType::Enter)) => {
            MissionHandlerEvaluation::cadence(crate::sim::mission::enter::mission_enter(
                sim,
                rules,
                ctx.overlay_registry,
                id,
                &mut ctx.effects,
            ))
        }

        (EntityCategory::Infantry, Some(MissionType::Attack))
            if c4_sabotage_building(&sim.substrate.entities, &sim.interner, id, rules)
                .is_some() =>
        {
            let evaluation = infantry_attack_c4(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            evaluation
        }

        (EntityCategory::Infantry, Some(MissionType::Attack | MissionType::Hunt))
            if computer_capture_building(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                id,
                rules,
            )
            .is_some() =>
        {
            let evaluation = infantry_computer_capture(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                id,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            evaluation
        }

        (EntityCategory::Infantry, Some(MissionType::Attack))
            if input.infantry_deployed_do_type
                && sim.substrate.entities.get(id).is_some_and(|actor| {
                    owner_is_human(&sim.session, &sim.houses, actor.owner())
                }) =>
        {

            let queue = infantry_deployed_attack_reacquire(sim, id, rules, input, ctx);
            let delay = rate_epilogue(rules, MissionType::Attack, &mut sim.scenario_rng);
            MissionHandlerEvaluation { delay, queue }
        }
        (EntityCategory::Unit | EntityCategory::Infantry, Some(MissionType::Attack)) => {
            hover_attack_reanchor(sim, rules, id, ctx);

            if sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.seldom.tesla_charger.is_active())
                && let Some(target) = super::target_scan::direct_greatest_threat(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.terrain_objects,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &sim.team_script_vm,
                    &sim.houses,
                    &mut sim.scan_batch,
                    sim.zone_grid.as_ref(),
                    sim.path_grid.as_deref(),
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    &sim.power_states,
                    rules,
                    ctx.overlay_registry,
                    id,
                    crate::sim::combat::ScanMission::Guard,
                )
            {
                let _ = sim.assign_target_represented(id, Some(target), rules, &mut ctx.effects);
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .seldom
                    .tesla_charger
                    .clear();
            }
            let has_attack_target = sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.attack_target.target().is_some());

            sim.approach_target(id, rules, ctx.overlay_registry, &mut ctx.effects);

            let idle_queue = if has_attack_target {
                None
            } else {

                if input.category == EntityCategory::Unit {

                    sim.unit_enter_idle_mode(id, rules, false, &mut ctx.effects);
                    None
                } else {
                    sim.infantry_enter_idle_mode(id, rules, ctx.overlay_registry, &mut ctx.effects);
                    None
                }
            };
            let cadence = rate_epilogue(rules, MissionType::Attack, &mut sim.scenario_rng);
            let delay = if foot_dispatch_in_cadence_band(
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                rules,
                id,
            ) {
                cadence / 2
            } else {
                cadence
            };
            MissionHandlerEvaluation {
                delay,
                queue: idle_queue,
            }
        }

        (
            EntityCategory::Infantry,
            Some(mission @ (MissionType::Guard | MissionType::Sticky | MissionType::AreaGuard)),
        ) if !input.infantry_deployed_do_type => {
            infantry_guard_handled = true;
            let delay = infantry_automatic_guard_delay(sim, id, rules, mission);
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            MissionHandlerEvaluation::cadence(delay)
        }

        (
            EntityCategory::Infantry,
            Some(MissionType::Guard | MissionType::Sticky | MissionType::AreaGuard),
        ) if input.infantry_deployed_do_type
            && sim
                .substrate
                .entities
                .get(id)
                .and_then(|actor| {
                    sim.interner.object_type_in_category(
                        actor.type_ref(),
                        crate::rules::object_type::ObjectCategory::Infantry,
                        rules,
                    )
                })
                .is_some_and(|object| {
                    object.undeploy_delay >= 0
                        || (object.deploy_fire && deploy_shim_desolator(object, rules.ares()))
                }) =>
        {
            infantry_guard_handled = true;
            let object = sim
                .substrate
                .entities
                .get(id)
                .and_then(|actor| {
                    sim.interner.object_type_in_category(
                        actor.type_ref(),
                        crate::rules::object_type::ObjectCategory::Infantry,
                        rules,
                    )
                })
                .expect("deployed shim type resolved");
            if object.undeploy_delay >= 0 {

                let _ = infantry_do_action(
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
                    &sim.trigger_runtime,
                    id,
                    31,
                    false,
                    rules,
                );
                sim.apply_call_follow_ups(rules, &mut ctx.effects);
                let count = rules
                    .animation_sequence_in_category(
                        crate::rules::object_type::ObjectCategory::Infantry,
                        &object.id,
                    )
                    .and_then(|set| set.infantry_action(31))
                    .map_or(0, |record| record.frames_per_facing);
                MissionHandlerEvaluation::cadence(count)
            } else {

                let Some(at) =
                    own_map_cell(&sim.substrate.entities, sim.resolved_terrain.as_ref(), id)
                else {
                    return Ok(bridge_changed);
                };
                let target = crate::sim::combat::TargetKind::Cell(at.0, at.1);
                let actor = sim.substrate.entities.get(id).expect("deployed shim actor");
                let Some(weapon) = crate::sim::combat::combat_weapon::resolve_weapon_index(
                    rules,
                    actor,
                    object,
                    1,
                    &sim.substrate.entities,
                    &sim.interner,
                ) else {
                    return Ok(bridge_changed);
                };
                let below = sim.radiation.site_at(at).is_none_or(|site| {
                    crate::sim::radiation::RadiationState::current_site_level(site)
                        < weapon.weapon.rad_level / 3
                });
                let mut fired = false;
                if below {

                    let _ =
                        sim.assign_target_represented(id, Some(target), rules, &mut ctx.effects);
                    let actor = sim.substrate.entities.get(id).expect("deployed shim actor");
                    let actual_target = actor.attack_target.target();
                    let error = crate::sim::combat::fire_error_world::FireSubject {
                        occupancy: &sim.substrate.occupancy,
                        entities: &sim.substrate.entities,
                        voxel_anims: &sim.substrate.voxel_anims,
                        interner: &sim.interner,
                        terrain_objects: &sim.terrain_objects,
                        session: &sim.session,
                        alliances: &sim.house_alliances,
                        active_wave_links: &sim.active_wave_links,
                        houses: &sim.houses,
                        terrain: sim.resolved_terrain.as_ref(),
                        overlays: sim.overlay_grid.as_ref(),
                        power_states: &sim.power_states,
                        rules,
                        fog: None,
                        firer: actor,
                        obj: object,
                        target: actual_target,
                        weapon_index: 1,
                    }
                    .fire_error(true);
                    if error == crate::sim::combat::fire_error::FireError::Ok
                        && let Some(target) = actual_target
                    {

                        bridge_changed |= sim
                            .commit_fire_visit(
                                crate::sim::combat::world_fire::FireVisit::Direct {
                                    id,
                                    target,
                                    weapon_index: 1,
                                },
                                rules,
                                ctx.overlay_registry,
                                &mut ctx.effects,
                            )
                            .bridge_state_changed;
                        fired = true;
                    }

                    let _ = sim.assign_target_represented(id, None, rules, &mut ctx.effects);
                }
                if fired {
                    let _ = infantry_do_action(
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
                        &sim.trigger_runtime,
                        id,
                        29,
                        false,
                        rules,
                    );
                    sim.apply_call_follow_ups(rules, &mut ctx.effects);
                    let count = rules
                        .animation_sequence_in_category(
                            crate::rules::object_type::ObjectCategory::Infantry,
                            &object.id,
                        )
                        .and_then(|set| set.infantry_action(29))
                        .map_or(0, |record| record.frames_per_facing);
                    MissionHandlerEvaluation::cadence(count)
                } else {

                    let rate = mission_cadence(rules, input.mission.unwrap_or(MissionType::Guard));
                    MissionHandlerEvaluation::cadence(
                        rate.wrapping_add(sim.scenario_rng.next_range_u32_inclusive(10, 20) as i32),
                    )
                }
            }
        }

        (
            EntityCategory::Infantry,
            Some(MissionType::Guard | MissionType::Sticky | MissionType::AreaGuard),
        ) if input.infantry_deployed_do_type && input.infantry_deploy_fire_stance => {
            infantry_guard_handled = true;

            let queue = infantry_deployed_attack_reacquire(sim, id, rules, input, ctx);

            let delay = rate_epilogue(
                rules,
                input.mission.unwrap_or(MissionType::Guard),
                &mut sim.scenario_rng,
            );
            MissionHandlerEvaluation { delay, queue }
        }

        (EntityCategory::Infantry, Some(MissionType::Unload)) => {
            let unload = sim.infantry_mission_unload(id, rules, &mut ctx.effects);
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            let Ok(delay) = unload else {
                return Ok(bridge_changed);
            };
            MissionHandlerEvaluation::cadence(delay)
        }

        (EntityCategory::Unit, Some(MissionType::Unload))
            if !bunker_unload
                && sim.substrate.entities.get(id).is_some_and(|entity| {
                    crate::sim::deploy::unit_fires_on_deploy(&sim.interner, entity, rules)
                }) =>
        {
            let (delay, changed) =
                sim.unit_deploy_fire_unload(id, rules, ctx.overlay_registry, &mut ctx.effects);
            bridge_changed |= changed;
            MissionHandlerEvaluation::cadence(delay)
        }

        (EntityCategory::Unit, Some(MissionType::Unload))
            if !bunker_unload
                && sim.substrate.entities.get(id).is_some_and(|entity| {
                    crate::sim::transport_unload::is_vehicle_transport_type(
                        &sim.interner,
                        entity,
                        rules,
                    )
                }) =>
        {
            MissionHandlerEvaluation::cadence(crate::sim::transport_unload::unit_mission_unload(
                sim,
                rules,
                id,
                &mut ctx.effects,
            ))
        }
        (EntityCategory::Unit, Some(MissionType::Unload))
            if sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|e| crate::sim::mcv_deploy::is_mcv(&sim.interner, e, rules)) =>
        {
            MissionHandlerEvaluation::cadence(crate::sim::mcv_deploy::mission_unload(
                sim,
                id,
                rules,
                ctx.overlay_registry,
                &mut ctx.effects,
            ))
        }
        (EntityCategory::Unit, Some(MissionType::Unload))
            if sim.substrate.entities.get(id).is_some_and(|entity| {
                crate::sim::unit_simple_deploy::is_simple_deployer(&sim.interner, entity, rules)
            }) =>
        {
            let Ok(delay) = sim.unit_simple_mission_unload(id, rules, &mut ctx.effects) else {
                return Ok(bridge_changed);
            };
            MissionHandlerEvaluation::cadence(delay)
        }

        (EntityCategory::Unit, Some(MissionType::Unload)) if input.refinery_dock_miner => {
            MissionHandlerEvaluation::cadence(crate::sim::miner::mission_unload(
                sim,
                rules,
                id,
                &mut ctx.effects,
            ))
        }

        (EntityCategory::Unit, Some(MissionType::Unload)) if bunker_unload => {
            MissionHandlerEvaluation::cadence(crate::sim::mission::MISSION_STUB_FRAMES)
        }

        (EntityCategory::Unit, Some(mission @ (MissionType::Guard | MissionType::Sticky))) => {

            let kick = sim.slave_master_mission_kick(id, mission, rules, ctx.overlay_registry);
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            if let Some(delay) = kick? {
                MissionHandlerEvaluation::cadence(delay)
            } else if harvester_guard_override_requeues_harvest(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                id,
                rules,
            ) {

                MissionHandlerEvaluation::queue(1, MissionType::Harvest)
            } else if crate::sim::mcv_deploy::guard_queues_unload(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                id,
                rules,
            ) {

                MissionHandlerEvaluation::queue(
                    rate_epilogue(rules, mission, &mut sim.scenario_rng),
                    MissionType::Unload,
                )
            } else {
                evaluate_foot_guard_cadence(sim, rules, id, mission, ctx)
            }
        }
        (EntityCategory::Infantry, Some(MissionType::Guard)) => {
            evaluate_foot_guard_cadence(sim, rules, id, MissionType::Guard, ctx)
        }

        (EntityCategory::Infantry, Some(MissionType::Harvest)) => {
            match sim.infantry_mission_harvest(id, rules, ctx.overlay_registry, &mut ctx.effects)? {
                (delay, true) => MissionHandlerEvaluation::queue(delay, MissionType::Guard),
                (delay, false) => MissionHandlerEvaluation::cadence(delay),
            }
        }

        (EntityCategory::Infantry, Some(MissionType::Sticky)) => {
            evaluate_foot_guard_cadence(sim, rules, id, MissionType::Sticky, ctx)
        }

        (EntityCategory::Unit, Some(MissionType::AreaGuard)) => {
            let kick = sim.slave_master_mission_kick(
                id,
                MissionType::AreaGuard,
                rules,
                ctx.overlay_registry,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            match kick? {
                Some(delay) => MissionHandlerEvaluation::cadence(delay),
                None => evaluate_foot_area_guard(sim, id, rules, ctx),
            }
        }
        (EntityCategory::Infantry, Some(MissionType::AreaGuard)) => {
            evaluate_foot_area_guard(sim, id, rules, ctx)
        }

        (EntityCategory::Unit, Some(MissionType::Hunt))
            if crate::sim::mcv_deploy::hunt_deploys(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                id,
                rules,
            ) =>
        {
            MissionHandlerEvaluation::cadence(crate::sim::mcv_deploy::mission_hunt_deploy(
                sim,
                id,
                rules,
                ctx.overlay_registry,
                &mut ctx.effects,
            ))
        }

        (EntityCategory::Infantry, Some(MissionType::Hunt))
            if input.infantry_deployed_do_type
                && (!input.has_attack_target
                    || attack_target_is_stale(
                        &sim.substrate.entities,
                        &sim.terrain_objects,
                        id,
                    ))
                && sim.substrate.entities.get(id).is_some_and(|actor| {

                    !owner_is_human(&sim.session, &sim.houses, actor.owner())
                }) =>
        {
            let answer = infantry_do_action(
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
                &sim.trigger_runtime,
                id,
                crate::sim::movement::infantry_action::DO_UNDEPLOY,
                false,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            if let Err(cause) = answer {
                log::debug!("infantry {id} Hunt undeploy: {cause}");
            }
            MissionHandlerEvaluation {
                delay: 1,
                queue: None,
            }
        }
        (EntityCategory::Unit | EntityCategory::Infantry, Some(MissionType::Hunt)) => {
            evaluate_foot_hunt(sim, id, rules, ctx)
        }
        (EntityCategory::Unit | EntityCategory::Infantry, Some(MissionType::Rescue)) => {
            MissionHandlerEvaluation::cadence(crate::sim::mission::rescue::mission_rescue(
                sim,
                rules,
                ctx.overlay_registry,
                id,
                &mut ctx.effects,
            ))
        }

        (EntityCategory::Unit | EntityCategory::Infantry, Some(MissionType::Eaten)) => {
            MissionHandlerEvaluation::cadence(crate::sim::mission::eaten::mission_eaten(
                sim,
                rules,
                ctx.overlay_registry,
                id,
                &mut ctx.effects,
            ))
        }

        (
            EntityCategory::Unit | EntityCategory::Infantry,
            Some(MissionType::Capture | MissionType::Sabotage),
        ) => MissionHandlerEvaluation::cadence(crate::sim::mission::capture::mission_capture(
            sim,
            rules,
            ctx.overlay_registry,
            id,
            &mut ctx.effects,
        )),

        (category, mission) => match base_mission_handler_delay(category, mission) {
            Some(delay) => MissionHandlerEvaluation::cadence(delay),
            None => return Ok(bridge_changed),
        },
    };

    #[cfg(test)]
    if infantry_guard_handled {
        crate::sim::combat::receiver_fixture::observe_fire_visit(sim, id, "guard-shim-return");
    }

    let evaluation = if infantry_guard_handled && evaluation.delay == -1 {
        match input.mission {
            Some(MissionType::AreaGuard) => evaluate_foot_area_guard(sim, id, rules, ctx),
            Some(mission @ (MissionType::Guard | MissionType::Sticky)) => {
                evaluate_foot_guard_cadence(sim, rules, id, mission, ctx)
            }
            _ => unreachable!("Infantry Guard shim belongs to Guard-family slots"),
        }
    } else {
        evaluation
    };


    if let Some(queued_mission) = evaluation.queue {
        let _ = mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            MissionId::from_known(queued_mission),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
    }
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity
            .mission
            .write_dispatch_epilogue(now as i32, evaluation.delay);
    }
    Ok(bridge_changed)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct MissionHandlerInput {
    pub(super) category: EntityCategory,

    pub(super) mission: Option<MissionType>,

    pub(super) refinery_dock_miner: bool,

    pub(super) moving_or_queued: bool,
    pub(super) has_attack_target: bool,

    #[cfg(any(test, feature = "test-support"))]
    pub(super) has_destination: bool,

    #[cfg(any(test, feature = "test-support"))]
    pub(super) effective_mission: Option<MissionType>,

    pub(super) infantry_deployed_do_type: bool,

    pub(super) infantry_deploy_fire_stance: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct MissionHandlerEvaluation {
    delay: i32,
    queue: Option<MissionType>,
}

impl MissionHandlerEvaluation {
    const fn cadence(delay: i32) -> Self {
        Self { delay, queue: None }
    }

    const fn queue(delay: i32, mission: MissionType) -> Self {
        Self {
            delay,
            queue: Some(mission),
        }
    }

    pub(super) const fn delay(&self) -> i32 {
        self.delay
    }
}

fn deploy_shim_desolator(object: &crate::rules::object_type::ObjectType, ares: bool) -> bool {
    if ares {
        object.techno_combat().roles().is_desolator()
    } else {
        object.immune_to_radiation
    }
}

fn infantry_automatic_guard_delay(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    mission: MissionType,
) -> i32 {
    let Some(actor) = sim.substrate.entities.get(id) else {
        return -1;
    };
    let Some(house) = sim.houses.get(&actor.owner()) else {
        return -1;
    };
    let Some(object) = sim.interner.object_type_in_category(
        actor.type_ref(),
        crate::rules::object_type::ObjectCategory::Infantry,
        rules,
    ) else {
        return -1;
    };

    if house.is_controlled_by_human(sim.session.rule_policy())
        || !object.deployer
        || !object.deploy_fire
        || object.undeploy_delay > -1
        || actor.navigation.nav_com().is_some()
    {
        return -1;
    }

    let deadline = (actor.mission.mission_start_frame() as i32)
        .wrapping_add(house.difficulty_value(&rules.general.ai_auto_deploy_frame_delay));
    if deadline >= sim.session.binary_frame() as i32 {
        return -1;
    }
    if let Some(archive) = actor.archive_target() {
        use crate::sim::movement::ground_pose::{object_get_coords, target_get_coords};
        use crate::util::lepton::lepton_to_cell_packed;
        let terrain = sim.resolved_terrain.as_ref();
        let here = object_get_coords(actor, terrain);
        let Some(post) = target_get_coords(
            archive,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            terrain
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                .as_ref(),
        ) else {
            return -1;
        };

        if lepton_to_cell_packed(here.x) != lepton_to_cell_packed(post.x)
            || lepton_to_cell_packed(here.y) != lepton_to_cell_packed(post.y)
        {
            return -1;
        }
    }
    if deploy_shim_desolator(object, rules.ares()) {
        return -1;
    }
    let Some(moving) = crate::sim::movement::motion_query::is_moving(actor) else {
        return -1;
    };
    if !moving {

        let _ = sim.infantry_request_deploy(id, false, rules);
        return rules
            .animation_sequence_in_category(
                crate::rules::object_type::ObjectCategory::Infantry,
                &object.id,
            )
            .and_then(|set| set.infantry_action(27))
            .map_or(0, |record| record.frames_per_facing);
    }

    let stopped = walk_stop_moving(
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
        &sim.trigger_runtime,
        id,
        rules,
    );
    if stopped.is_err() {
        return -1;
    }

    sim.substrate
        .entities
        .get_mut(id)
        .expect("Guard Stop retains its Infantry receiver")
        .mission_leaf
        .set_infantry_pending_deploy(1);
    rate_epilogue(rules, mission, &mut sim.scenario_rng)
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn foot_enter_idle_mode_queue(
    rules: &RuleSet,
    input: MissionHandlerInput,
) -> Option<MissionType> {
    foot_enter_idle_mode_selection(
        rules,
        input.category,
        input.mission,
        input.has_attack_target,
        input.has_destination,
        input.effective_mission,
        MissionType::Guard,
    )
    .queued_mission()
}

fn infantry_idle_guard_pick(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> MissionType {
    let Some(entity) = entities.get(id) else {
        return MissionType::Guard;
    };
    let house = houses.get(&entity.owner());
    let human = house.is_none_or(|house| house.is_controlled_by_human(session.rule_policy()));
    let teamed = teams.team_of(id).is_some();
    let object = entity_object_type(interner, entity, rules);

    let area_guard = if !human && !teamed {
        house.is_some_and(|house| house.current_iq() >= rules.general.iq_guard_area)
            && entity.seldom.slave.owner().is_none()
            && object.is_some_and(|object| {
                crate::sim::combat::combat_weapon::is_armed(
                    entity, object, entities, rules, interner,
                ) || object.engineer
                    || object.vehicle_thief
            })
    } else {
        !teamed
            && object.is_some_and(|object| {
                crate::sim::combat::veterancy::has_weapon_ability(
                    entity.veterancy.rank_kind(),
                    object,
                    crate::rules::object_type::Ability::GuardArea,
                ) || object.default_to_guard_area
            })
    };
    if area_guard {
        MissionType::AreaGuard
    } else {
        MissionType::Guard
    }
}

#[cfg(test)]
pub(crate) fn infantry_idle_guard_pick_for_test(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> MissionType {
    infantry_idle_guard_pick(
        entities,
        interner,
        session,
        teams,
        houses,
        id,
        rules,
    )
}

impl Simulation {

    pub(crate) fn infantry_enter_idle_mode(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let saved_base_return = self.foot_enter_idle_base(id, rules, registry, effects);
        let Some(entity) = self.substrate.entities.get(id) else {
            return saved_base_return;
        };
        if entity.seldom.mega_mission.is_attack_move() {
            return saved_base_return;
        }
        if entity.mission.effective().known() != Some(MissionType::Deliberate)
            && entity.attack_target.target().is_none()
        {
            self.handle_navigation_list(id, rules, effects);
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return saved_base_return;
        };
        let selection = foot_enter_idle_mode_selection(
            rules,
            entity.category(),
            entity.mission.current().known(),
            entity.attack_target.target().is_some(),
            entity.navigation.nav_com().is_some(),
            entity.mission.effective().known(),
            infantry_idle_guard_pick(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.team_script_vm,
                &self.houses,
                id,
                rules,
            ),
        );
        match selection {
            FootIdleSelection::KeepBaseReturn => {}
            FootIdleSelection::ReturnFalse => return false,
            FootIdleSelection::Queue(mission) => {

                let _ = self.mission_queue_exact(
                    id,
                    MissionId::from_known(mission),
                    0,
                    self.session.binary_frame(),
                    &LiveReadyInputProvider { rules },
                );
            }
        }
        saved_base_return
    }
}

pub(crate) fn enter_idle_mode(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    match sim
        .substrate
        .entities
        .get(id)
        .map(|entity| entity.category())
    {
        Some(EntityCategory::Unit) => sim.unit_enter_idle_mode(id, rules, false, effects),
        Some(EntityCategory::Infantry) => {
            sim.infantry_enter_idle_mode(id, rules, registry, effects)
        }
        Some(EntityCategory::Aircraft) => {
            crate::sim::aircraft::enter_idle_mode_for(sim, id, rules, effects)
        }
        Some(EntityCategory::Structure) => building_enter_idle_mode(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            *sim.object_placement_scope_depth,
            *sim.buildup_bypass,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            false,
            rules,
        ),
        None => false,
    }
}

pub(crate) fn techno_unlimbo_idle_mode(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    match sim
        .substrate
        .entities
        .get(id)
        .map(|entity| entity.category())
    {
        Some(EntityCategory::Aircraft) => {
            crate::sim::aircraft::enter_idle_mode_for(sim, id, rules, effects);
        }
        Some(EntityCategory::Unit) => {
            sim.unit_enter_idle_mode(id, rules, true, effects);
        }
        Some(EntityCategory::Infantry) => {
            sim.infantry_enter_idle_mode(id, rules, registry, effects);
        }
        Some(EntityCategory::Structure) => {
            building_enter_idle_mode(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                *sim.object_placement_scope_depth,
                *sim.buildup_bypass,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                true,
                rules,
            );
        }
        None => return,
    }
    sim.mission_host_promote(id, sim.session.binary_frame(), rules);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FootIdleSelection {
    KeepBaseReturn,
    ReturnFalse,
    Queue(MissionType),
}

impl FootIdleSelection {
    pub(crate) fn queued_mission(self) -> Option<MissionType> {
        match self {
            Self::Queue(mission) => Some(mission),
            _ => None,
        }
    }
}

pub(crate) fn foot_enter_idle_mode_selection(
    rules: &RuleSet,
    category: EntityCategory,
    mission: Option<MissionType>,
    has_attack_target: bool,
    has_destination: bool,
    effective_mission: Option<MissionType>,
    guard_pick: MissionType,
) -> FootIdleSelection {
    let infantry = category == EntityCategory::Infantry;
    if effective_mission == Some(MissionType::Deliberate) {
        return FootIdleSelection::KeepBaseReturn;
    }
    let selection = if infantry && has_attack_target || has_destination {
        if infantry
            && matches!(
                effective_mission,
                Some(MissionType::Capture | MissionType::Sabotage)
            )
        {
            effective_mission.expect("matched known effective mission")
        } else if infantry && has_attack_target {
            MissionType::Attack
        } else {
            MissionType::Move
        }
    } else {

        let frozen = effective_mission.is_some()
            && mission.is_some_and(|mission| {
                rules
                    .mission_control
                    .entry(mission)
                    .is_some_and(|entry| entry.zombie || entry.paralyzed)
            });
        if matches!(
            effective_mission,
            Some(MissionType::Guard | MissionType::AreaGuard)
        ) || frozen
        {
            return if infantry {
                FootIdleSelection::ReturnFalse
            } else {
                FootIdleSelection::KeepBaseReturn
            };
        }

        guard_pick
    };
    let committed_blocks = matches!(mission, Some(MissionType::Patrol | MissionType::AreaGuard))
        || category == EntityCategory::Unit
            && matches!(mission, Some(MissionType::Unload | MissionType::Eaten));
    if committed_blocks {
        FootIdleSelection::KeepBaseReturn
    } else {
        FootIdleSelection::Queue(selection)
    }
}

fn evaluate_foot_hunt(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut super::ObjectAiCtx<'_>,
) -> MissionHandlerEvaluation {
    let stupid_hunt = !hunt_scans(&sim.substrate.entities, &sim.interner, id, rules);

    let mut no_target_arm = stupid_hunt;
    if !stupid_hunt {

        let acquired = super::target_scan::scan(
            sim,
            id,
            rules,

            crate::sim::combat::ScanMission::Hunt,
            ctx,
            None,
        );
        let infantry = sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
        if acquired && infantry {
            hunt_infantry_arm(sim, id, rules, ctx);
        } else if acquired {

            sim.approach_target(id, rules, ctx.overlay_registry, &mut ctx.effects);
        }
        no_target_arm = !acquired;
    }

    if no_target_arm {
        if sim.session.game_mode_nonzero()
            || sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| owner_is_human(&sim.session, &sim.houses, entity.owner()))
        {
            let _ = sim.infantry_idle_action(id, rules, ctx.overlay_registry, &mut ctx.effects);
        } else {
            hunt_march_on_player(sim, id, rules, ctx);
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
        }
    }
    MissionHandlerEvaluation::cadence(Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Hunt,
    ))
}

fn hunt_march_on_player(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut super::ObjectAiCtx<'_>,
) {
    let Some(cell) = sim
        .session
        .current_house()
        .and_then(|owner| sim.houses.get(&owner))
        .map(|house| house.base_origin())
        .filter(|cell| *cell != (0, 0))
    else {
        return;
    };

    reset_slave_manager(&mut sim.substrate, &sim.session, id);

    let (rx, ry) = sim.resolved_terrain.as_ref().map_or(cell, |terrain| {
        let identity = terrain.native_cell_identity((cell.0 as i16, cell.1 as i16));
        let (x, y) = terrain.native_cell_coord(identity);
        (x as u16, y as u16)
    });
    let _ = sim.assign_destination_represented(
        id,
        Some(crate::sim::components::NavTargetRef::cell(rx, ry)),
        rules,
        &mut ctx.effects,
    );
    let _ = sim.mission_queue_exact(
        id,
        MissionId::from_known(MissionType::Move),
        1,
        sim.session.binary_frame(),
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
}

fn hunt_scans(entities: &EntityStore, interner: &StringInterner, id: u64, rules: &RuleSet) -> bool {
    !entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|obj| obj.stupid_hunt)
}

pub(super) fn foot_hunt_scans_ahead(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    entity.mission.current().known() == Some(MissionType::Hunt)
        && entity.attack_target.target().is_none()
        && !entity.infantry_deploy_doing()
        && foot_mission_handler_due(entities, id, session.binary_frame())
        && hunt_scans(entities, interner, id, rules)
        && !(entity.category() == EntityCategory::Unit
            && crate::sim::mcv_deploy::hunt_deploys(entities, interner, session, houses, id, rules))
}

fn hunt_infantry_arm(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut super::ObjectAiCtx<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return;
    };
    let c4 = crate::sim::combat::veterancy::holds_c4(entity.veterancy.rank_kind(), object);
    let Some(target) = entity.attack_target.target() else {
        return;
    };
    let building_target = match target {
        crate::sim::combat::TargetKind::Entity(target) => sim
            .substrate
            .entities
            .get(target)
            .is_some_and(|target| target.category() == EntityCategory::Structure),
        crate::sim::combat::TargetKind::Cell(..) => false,
    };
    let mission = if object.engineer && !c4 {
        MissionType::Capture
    } else if c4 && building_target {
        MissionType::Sabotage
    } else if object.vehicle_thief {
        MissionType::Capture
    } else if !entity.infantry_deploy_doing()
        && !owns_foot_approach(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.zone_grid.as_ref(),
            &sim.resolved_terrain,
            id,
            rules,
        )
    {
        return;
    } else {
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
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
        sim.approach_target(id, rules, ctx.overlay_registry, &mut ctx.effects);
        return;
    };
    let _ = sim.assign_destination_represented(id, Some(target.into()), rules, &mut ctx.effects);
    let now = sim.session.binary_frame();
    let _ = sim.mission_queue_exact(
        id,
        MissionId::from_known(mission),
        0,
        now,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
    if mission_ready_to_commence(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        id,
        rules,
    ) {
        let _ = sim.substrate.mission_commence_exact(id, now);
    }
}

fn infantry_attack_c4(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> MissionHandlerEvaluation {
    if let Some(building) = c4_sabotage_building(entities, interner, id, rules) {
        let _ = crate::sim::mission::authority::leave_destination_represented(
            entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            id,
            Some(crate::sim::components::NavTargetRef::object(building)),
            rules,
            false,
        );
    }
    MissionHandlerEvaluation::queue(1, MissionType::Sabotage)
}

fn c4_sabotage_building(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    if !crate::sim::combat::veterancy::holds_c4(entity.veterancy.rank_kind(), object) {
        return None;
    }
    let crate::sim::combat::TargetKind::Entity(building) = entity.attack_target.target()? else {
        return None;
    };
    let target = entities.get(building)?;
    if target.category() != EntityCategory::Structure
        || target.death.is_dying()
        || !target.is_alive()
    {
        return None;
    }
    interner
        .object_type(target.type_ref(), rules)
        .is_some_and(|kind| kind.can_c4 && !kind.invisible_in_game)
        .then_some(building)
}

fn infantry_computer_capture(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> MissionHandlerEvaluation {
    if let Some(building) = computer_capture_building(
        playfield_bounds,
        entities,
        interner,
        type_tech_levels,
        session,
        alliances,
        houses,
        terrain,
        id,
        rules,
    ) {
        let _ = crate::sim::mission::authority::leave_destination_represented(
            entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            id,
            Some(crate::sim::components::NavTargetRef::object(building)),
            rules,
            false,
        );
        call_follow_ups.push(crate::sim::world::CallFollowUp::AssignMission {
            id,
            mission: MissionType::Capture,
        });
    }
    MissionHandlerEvaluation::cadence(1)
}

fn computer_capture_building(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let entity = entities.get(id)?;

    if owner_is_human(session, houses, entity.owner())
    {
        return None;
    }
    let crate::sim::combat::TargetKind::Entity(building) = entity.attack_target.target()? else {
        return None;
    };
    let target = entities.get(building)?;
    if target.category() != EntityCategory::Structure
        || target.death.is_dying()
        || !target.is_alive()
    {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    (object.infiltrate
        || ((object.occupier || object.assaulter)
            && crate::sim::passenger::building_can_be_occupied_by(
                playfield_bounds,
                entities,
                interner,
                type_tech_levels,
                alliances,
                houses,
                terrain,
                rules,
                building,
                id,
            )))
    .then_some(building)
}

fn area_guard_post_off_building(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
) {
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::sim::combat::TargetKind;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(TargetKind::Cell(px, py)) = entity.archive_target() else {
        return;
    };
    let Some(building_owner) = occupancy
        .first_building_on_layer(
            px,
            py,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .and_then(|building| entities.get(building))
        .map(|building| building.owner())
    else {
        return;
    };
    let owner = entity.owner();
    if !crate::sim::combat::combat_weapon::is_ally_by_object(
        Some(alliances),
        interner,
        owner,
        building_owner,
    ) || owner_is_human(session, houses, owner)
        || (entity.category() == EntityCategory::Unit && entity.is_harvester())
    {
        return;
    }

    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let own_cell = ((location.x / 256) as u16, (location.y / 256) as u16);
    let zone = resolved_terrain
        .zip(zone_grid)
        .and_then(|(terrain, zones)| {
            zones.get_zone_id_native(terrain, own_cell, MovementZone::Normal, false)
        });
    let Some((x, y)) = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &*entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        session.binary_frame(),
        (i32::from(px), i32::from(py)),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Track,
                required_zone_id: zone,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    )
    .filter(|cell| *cell != (0, 0)) else {
        return;
    };
    if let Some(entity) = entities.get_mut(id) {
        entity.set_archive_target(Some(TargetKind::Cell(x, y)));
    }
}

fn scaled_area_guard_leash(range: i32) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(range),
        X87::load_f64(NativeF64Bits::from_bits(0x3ff1_9999_9999_999a)),
    ))
}

fn area_guard_scan_point(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    post: Option<crate::sim::combat::TargetKind>,
) -> Option<[i32; 3]> {
    let timer_due = entities
        .get(id)
        .is_some_and(|entity| entity.passive_scan.timer().due(session.binary_frame()));
    if !(can_acquire_target(entities, interner, session, houses, id, rules) && timer_due) {
        return None;
    }
    let coord = crate::sim::movement::ground_pose::target_get_coords(
        post?,
        entities,
        voxel_anims,
        terrain_objects,
        terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    )?;
    Some([coord.x, coord.y, coord.z])
}

pub(super) fn foot_area_guard_scan_ahead(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<[i32; 3]> {
    let entity = entities.get(id)?;
    if entity.mission.current().known() != Some(MissionType::AreaGuard)
        || entity.attack_target.target().is_some()
        || entity.infantry_deploy_doing()
        || entity.is_harvester()
        || !foot_mission_handler_due(entities, id, session.binary_frame())
    {
        return None;
    }
    area_guard_scan_point(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        id,
        rules,
        entity.archive_target(),
    )
}

const AREA_GUARD_CADENCE_JITTER_MIN: u32 = 1;

const AREA_GUARD_CADENCE_JITTER_MAX: u32 = 5;

pub(super) fn evaluate_foot_area_guard(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut super::ObjectAiCtx<'_>,
) -> MissionHandlerEvaluation {

    if sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.bunker.link().installed_in().is_some())
    {
        let now = sim.session.binary_frame();
        let _ = sim.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::Guard),
            1,
            now,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        return MissionHandlerEvaluation::cadence(1);
    }
    if let Some(head) = foot_building_entry_head(sim, rules, id, MissionType::AreaGuard, ctx) {
        return head;
    }
    sim.area_guard_navigation_head(id, rules, &mut ctx.effects);
    area_guard_post_off_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        id,
    );
    if sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.category() == EntityCategory::Unit && entity.is_harvester())
    {

        let now = sim.session.binary_frame();
        let _ = sim.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::Harvest),
            0,
            now,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        let _ = sim.substrate.mission_commence_exact(id, now);
        return MissionHandlerEvaluation::cadence(
            sim.scenario_rng.next_range_u32_inclusive(1, 10) as i32 + 1,
        );
    }

    begin_slave_hunt(&mut sim.substrate, id);
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    let needs_post = sim.substrate.entities.get(id).is_some_and(|entity| {
        entity.archive_target().is_none() && entity.mission.queued() == MissionId::NONE
    });
    if needs_post {
        let post = crate::sim::movement::ground_pose::physical_cell_target(
            &sim.substrate.entities,
            sim.resolved_terrain.as_ref(),
            id,
        );
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.set_archive_target(post);
        }
    }

    if guard_queues_sabotage(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        id,
        rules,
    ) {
        return MissionHandlerEvaluation::queue(1, MissionType::Sabotage);
    }
    let archive = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.archive_target());
    let mut leash = scaled_area_guard_leash(crate::sim::combat::threat_range::object_threat_range(
        &sim.substrate.entities,
        &sim.interner,
        id,
        rules,
    ));
    if let Some(crate::sim::combat::TargetKind::Entity(post)) = archive
        && sim.substrate.entities.get(post).is_some_and(|entity| {
            matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            )
        })
    {

        leash = rules.general.guard_mode_stray;
    }
    let may_return = sim.substrate.entities.get(id).is_some_and(|entity| {
        entity.navigation.nav_com().is_none()
            && entity.mission_leaf.foot_firing_sequence_latch() == 0
    });
    if let Some(post) = archive
        && may_return
        && object_distance_to(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            id,
            post,
        )
        .is_some_and(|distance| distance > leash)
    {

        let _ = sim.assign_target_represented(id, None, rules, &mut ctx.effects);
        let destination = post.into();
        let _ = sim.assign_destination_represented(id, Some(destination), rules, &mut ctx.effects);
    }
    let needs_target = sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.attack_target.target().is_none());

    if !needs_target && archive.is_some() {
        sim.approach_target(id, rules, ctx.overlay_registry, &mut ctx.effects);
    }
    if needs_target
        && let Some(point) = area_guard_scan_point(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            id,
            rules,
            archive,
        )
        && super::target_scan::scan(
            sim,
            id,
            rules,
            crate::sim::combat::ScanMission::AreaGuard,
            ctx,
            Some(point),
        )
    {
        return MissionHandlerEvaluation::cadence(1);
    }

    if archive.is_some() && needs_target {
        let _ = sim.infantry_idle_action(id, rules, ctx.overlay_registry, &mut ctx.effects);
    }

    acquire_adjacent_tesla_coil(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, &mut ctx.effects);

    let current = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.mission.current().known())
        .unwrap_or(MissionType::AreaGuard);
    let base = mission_cadence(rules, current);

    let base = if sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.category() == EntityCategory::Aircraft)
    {
        base.wrapping_add(base)
    } else {
        base
    };
    let jitter = sim
        .scenario_rng
        .next_range_u32_inclusive(AREA_GUARD_CADENCE_JITTER_MIN, AREA_GUARD_CADENCE_JITTER_MAX)
        as i32;
    let jittered = base.saturating_add(jitter);

    let delay = if foot_dispatch_in_cadence_band(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        rules,
        id,
    ) {
        jittered / 6
    } else {
        jittered
    };
    MissionHandlerEvaluation::cadence(delay)
}

fn foot_building_entry_head(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    mission: MissionType,
    ctx: &mut super::ObjectAiCtx<'_>,
) -> Option<MissionHandlerEvaluation> {
    let latches = sim.substrate.entities.get(id)?.seldom.building_entry;
    if latches.should_enter_absorber() {
        let _ = foot_enter_bio_reactor(
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.ares_tunnels,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    } else if latches.should_enter_occupiable() {
        let _ = foot_enter_battle_bunker(
            sim.playfield_bounds(),
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    } else if latches.should_enter_nearest_occupiable() {
        let _ = sim.foot_enter_nearest_occupiable(id, rules, &mut ctx.effects);
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    } else {
        return None;
    }
    let current = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.mission.current().known())
        .unwrap_or(mission);
    Some(MissionHandlerEvaluation::cadence(mission_cadence(
        rules, current,
    )))
}

pub(super) fn evaluate_foot_guard_cadence(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    mission: MissionType,
    ctx: &mut super::ObjectAiCtx<'_>,
) -> MissionHandlerEvaluation {
    if let Some(head) = foot_building_entry_head(sim, rules, id, mission, ctx) {
        return head;
    }

    if sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.attack_target.target().is_some())
    {
        hover_attack_reanchor(sim, rules, id, ctx);
    } else {
        let charging = acquire_adjacent_tesla_coil(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
        if !charging {

            let _ = sim.infantry_idle_action(id, rules, ctx.overlay_registry, &mut ctx.effects);
        }
    }
    let queue = guard_queues_sabotage(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        id,
        rules,
    )
    .then_some(MissionType::Sabotage);
    let rearm = sim.substrate.entities.get(id).map_or(0, |entity| {
        entity
            .seldom
            .rearm_timer
            .remaining(sim.session.binary_frame() as i32)
    });
    if rearm != 0 {
        return MissionHandlerEvaluation {
            delay: rearm,
            queue,
        };
    }

    if sim.substrate.entities.get(id).is_some_and(|entity| {
        !entity.distributed_fire_candidates().is_empty()
            && sim
                .interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|kind| kind.distributed_fire)
    }) {
        return MissionHandlerEvaluation { delay: 0, queue };
    }
    MissionHandlerEvaluation {
        delay: rate_epilogue(rules, mission, &mut sim.scenario_rng),
        queue,
    }
}

fn guard_queues_sabotage(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Infantry
        || owner_is_human(session, houses, entity.owner())
        || entity.mission.current().known() == Some(MissionType::Sabotage)
        || !interner.object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                crate::sim::combat::veterancy::holds_c4(entity.veterancy.rank_kind(), object)
            })
    {
        return false;
    }

    matches!(
        entity.attack_target.target(),
        Some(crate::sim::combat::TargetKind::Entity(target)) if entities
            .get(target)
            .is_some_and(|target| target.category() == EntityCategory::Structure
                && !target.death.is_dying()
                && target.is_alive())
    )
}

fn hover_attack_reanchor(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    ctx: &mut super::ObjectAiCtx<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    if !sim
        .interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.hover_attack)
        || crate::sim::movement::air_movement::current_fly_height(
            entity,
            sim.resolved_terrain.as_ref(),
        ) != 0
    {
        return;
    }
    let (rx, ry) = techno_nearby_location(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        id,
        Some(id),
        rules,
    )
    .unwrap_or((0, 0));
    if let Some(terrain) = sim.resolved_terrain.as_ref() {
        terrain.native_cell_identity((rx, ry));
    }
    if let Err(error) = sim.assign_destination_represented(
        id,
        Some(crate::sim::components::NavTargetRef::cell(
            rx as u16, ry as u16,
        )),
        rules,
        &mut ctx.effects,
    ) {
        log::debug!("HoverAttack {id} kept its destination: {error}");
    }
}

fn harvester_guard_override_requeues_harvest(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(miner) = entity.miner() else {
        return false;
    };
    let Some(unit_type) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !unit_type.harvester {
        return false;
    }
    if let Some(house) = houses
        .get(&entity.owner())
        .filter(|house| !house.is_controlled_by_human(session.rule_policy()))
    {


        return house
            .tracking()
            .owns_any_building(unit_type.dock.iter().filter_map(|name| interner.get(name)))
            && !house.harvester_no_ore();
    }
    if !unit_type.teleporter {
        return false;
    }
    let (rx, ry) = (
        i32::from(entity.position.rx()),
        i32::from(entity.position.ry()),
    );
    for (dx, dy) in DIRECTION_DELTAS {
        let (Ok(cx), Ok(cy)) = (u16::try_from(rx + dx), u16::try_from(ry + dy)) else {
            continue;
        };

        let own_refinery = occupancy
            .first_building_on_layer(
                cx,
                cy,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            )
            .is_some_and(|sid| {
                entities.get(sid).is_some_and(|building| {
                    building.owner() == entity.owner()
                        && interner
                            .object_type(building.type_ref(), rules)
                            .is_some_and(|obj| obj.refinery)
                })
            });
        if own_refinery {
            return true;
        }
    }

    miner.is_full() && crate::sim::movement::motion_query::is_moving(entity) == Some(true)
}

pub(super) fn base_mission_handler_delay(
    category: EntityCategory,
    mission: Option<MissionType>,
) -> Option<i32> {
    let Some(mission) = mission else {

        return Some(MISSION_STUB_FRAMES);
    };
    let shared_base_stub = matches!(
        mission,
        MissionType::Sleep
            | MissionType::QMove
            | MissionType::Return
            | MissionType::Stop
            | MissionType::Ambush
            | MissionType::Construction
            | MissionType::Selling
            | MissionType::Missile
            | MissionType::Harmless
            | MissionType::Open
            | MissionType::ParadropApproach
            | MissionType::ParadropOverfly
            | MissionType::Deliberate
            | MissionType::AttackMove
            | MissionType::SpyplaneApproach
            | MissionType::SpyplaneOverfly
    );

    let category_base_stub = category == EntityCategory::Infantry && mission == MissionType::Repair;
    (shared_base_stub || category_base_stub).then_some(MISSION_STUB_FRAMES)
}

#[inline]
fn mission_cadence(rules: &RuleSet, mission: MissionType) -> i32 {
    rules.mission_control.rate_frames(mission)
}

fn foot_dispatch_in_cadence_band(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
) -> bool {

    const CLOSE_PRIMARY_RANGE_LEPTONS: i64 = 0x201;

    let Some(attacker) = entities.get(id) else {
        return false;
    };
    if !foot_type_takes_cadence_band(interner, rules, attacker, CLOSE_PRIMARY_RANGE_LEPTONS) {
        return false;
    };
    let Some(target) = attacker.attack_target.target() else {
        return false;
    };

    let terrain = resolved_terrain;
    let Some(target) = crate::sim::movement::ground_pose::target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    ) else {
        return false;
    };
    let source = crate::sim::movement::ground_pose::object_get_coords(attacker, terrain);
    native_distance_is_in_cadence_band(source, target)
}

const CADENCE_BAND_MIN_LEPTONS: i64 = 282;

const CADENCE_BAND_MAX_LEPTONS: i64 = 768;

fn native_distance_is_in_cadence_band(
    from: crate::sim::components::DriveCoord,
    to: crate::sim::components::DriveCoord,
) -> bool {
    let dx = i64::from(from.x) - i64::from(to.x);
    let dy = i64::from(from.y) - i64::from(to.y);
    let (Ok(dx), Ok(dy)) = (i32::try_from(dx), i32::try_from(dy)) else {

        return false;
    };

    let len = crate::util::native_x87::sqrt_approx_length([dx, dy]);
    (CADENCE_BAND_MIN_LEPTONS..=CADENCE_BAND_MAX_LEPTONS).contains(&i64::from(len))
}

fn foot_type_takes_cadence_band(
    interner: &StringInterner,
    rules: &RuleSet,
    attacker: &crate::sim::game_entity::GameEntity,
    close_primary_range_leptons: i64,
) -> bool {
    let Some(object) = interner.object_type(attacker.type_ref(), rules) else {
        return false;
    };
    if attacker.category() == EntityCategory::Infantry && object.close_range {
        return true;
    }

    let Some(primary) = crate::sim::combat::combat_weapon::weapon_for_index(object, 0, 0)
        .and_then(|record| record.weapon(rules))
    else {
        return false;
    };
    i64::from(primary.range_leptons) < close_primary_range_leptons
}

fn infantry_deployed_attack_reacquire(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    input: MissionHandlerInput,
    ctx: &mut super::ObjectAiCtx<'_>,
) -> Option<MissionType> {
    let had_target = input.has_attack_target;
    let weapon_index = super::target_scan::select_weapon(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        rules,
        id,
        None,
    );
    let target = sim
        .substrate
        .entities
        .get(id)
        .and_then(|actor| actor.attack_target.target());
    if target.is_some_and(|target| {
        super::target_scan::can_fire_at(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.power_states,
            rules,
            id,
            target,
            weapon_index,
        )
    }) {
        return None;
    }

    let pick = sim.greatest_threat_represented(
        rules,
        ctx.overlay_registry,
        id,
        crate::sim::combat::ScanMission::Guard,
        None,
    );

    if had_target || pick.is_some() {
        let _ = sim.assign_target_represented(id, pick, rules, &mut ctx.effects);
    }
    if pick.is_some() {
        return None;
    }

    if input.mission == Some(MissionType::Guard)
        || sim
            .substrate
            .entities
            .get(id)
            .and_then(|actor| {
                sim.interner.object_type_in_category(
                    actor.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )
            })
            .is_some_and(|object| object.jumpjet)
    {
        return None;
    }
    sim.infantry_enter_idle_mode(id, rules, ctx.overlay_registry, &mut ctx.effects);
    None
}

fn attack_target_is_stale(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    id: u64,
) -> bool {
    let Some(attacker) = entities.get(id) else {
        return false;
    };
    let Some(crate::sim::combat::TargetKind::Entity(target_id)) = attacker.attack_target.target()
    else {
        return false;
    };

    !crate::sim::combat::target_present(
        Some(crate::sim::combat::TargetKind::Entity(target_id)),
        entities,
        terrain_objects,
    )
}

#[cfg(all(test, tests_sim_world_techno))]
mod guard_rearm_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::game_entity::GameEntity;

}

#[cfg(all(test, tests_sim_world_techno))]
mod terrain_target_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::TargetKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::terrain_object::{TerrainObjectLifecycle, TerrainObjectState};

    #[test]
    fn terrain_target_uses_object_presence_and_cadence_coordinates() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\nPrimary=GUN\n\
             [GUN]\nDamage=10\nRange=1\nROF=10\nWarhead=WH\n\
             [Warheads]\n0=WH\n[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let mut actor = GameEntity::test_default(1, "TEST", "Americans", 5, 5);
        actor.set_type_ref_for_test(sim.interner.intern("TEST"));
        actor
            .attack_target
            .set_for_test(Some(TargetKind::Entity(2)));
        sim.substrate.entities.insert(actor);
        let tree_type = sim.interner.intern("TREE01");
        sim.terrain_objects
            .objects_mut_for_test()
            .insert(2, TerrainObjectState::for_test(2, tree_type, 7, 5));

        assert!(!attack_target_is_stale(
            &sim.substrate.entities,
            &sim.terrain_objects,
            1
        ));
        assert!(foot_dispatch_in_cadence_band(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &rules,
            1
        ));
        sim.terrain_objects
            .objects_mut_for_test()
            .get_mut(&2)
            .unwrap()
            .set_health_for_test(0);
        assert!(attack_target_is_stale(
            &sim.substrate.entities,
            &sim.terrain_objects,
            1
        ));

        assert!(foot_dispatch_in_cadence_band(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &rules,
            1
        ));
        let tree = sim
            .terrain_objects
            .objects_mut_for_test()
            .get_mut(&2)
            .unwrap();
        tree.set_health_for_test(100);
        tree.set_lifecycle_for_test(TerrainObjectLifecycle::Limbo);

        assert!(!attack_target_is_stale(
            &sim.substrate.entities,
            &sim.terrain_objects,
            1
        ));
        sim.terrain_objects
            .objects_mut_for_test()
            .get_mut(&2)
            .unwrap()
            .set_lifecycle_for_test(TerrainObjectLifecycle::Destroyed);
        assert!(attack_target_is_stale(
            &sim.substrate.entities,
            &sim.terrain_objects,
            1
        ));
        sim.terrain_objects.objects_mut_for_test().remove(&2);
        assert!(attack_target_is_stale(
            &sim.substrate.entities,
            &sim.terrain_objects,
            1
        ));
        assert!(!foot_dispatch_in_cadence_band(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &rules,
            1
        ));
    }
}

#[cfg(all(test, tests_sim_world_techno))]
mod type_lookup_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::game_entity::GameEntity;

    #[test]
    fn hunt_gate_reads_the_type_without_a_name_lookup() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=SEEKER\n1=DOLT\n[SEEKER]\nStrength=100\n\
             [DOLT]\nStrength=100\nStupidHunt=yes\n",
        ))
        .unwrap();
        let mut sim = Simulation::with_seed(1);
        for (id, name) in [(1, "SEEKER"), (2, "dolt")] {
            let mut entity = GameEntity::test_default(id, name, "Americans", 5, 5);
            entity.set_type_ref_for_test(sim.interner.intern(name));
            sim.substrate.entities.insert(entity);
        }
        sim.interner.bind_types(&rules);
        let before = RuleSet::type_name_lookups();
        assert!(hunt_scans(
            &sim.substrate.entities,
            &sim.interner,
            1,
            &rules
        ));
        assert!(!hunt_scans(
            &sim.substrate.entities,
            &sim.interner,
            2,
            &rules
        ));
        assert_eq!(RuleSet::type_name_lookups(), before);
    }
}
