use crate::sim::world::FrameEffects;
use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

use super::PRODUCTION_STEPS;
use super::factory_lifecycle;
use super::production_spawn::{
    ExitArm, dock_exit, exit_arm, mark_war_factory_spawn_contact, naval_exit_cell,
    unlimbo_held_naval_unit,
};
use super::production_tech::production_category_for_object;
use super::production_types::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::ground_pose::set_object_z;
use crate::sim::movement::queue_navigation_list;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::building_operational_state;
use crate::sim::world::control_projection;
use crate::sim::world::encode_place_mobile_record;
use crate::sim::world::entity_object_type;
use crate::sim::world::house_return_cell;
use crate::sim::world::lifecycle::unmark_entity_remove;

pub fn credits_for_owner(sim: &Simulation, owner: &str) -> i32 {
    sim.interner.get(owner).map_or(0, |id| {
        crate::sim::credit_income::available_money(&sim.houses, id)
    })
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) fn house_for_test<'a>(
    interner: &'a mut StringInterner,
    houses: &'a mut Houses,
    owner: &str,
) -> &'a mut crate::sim::house_state::HouseState {
    let key = interner.intern(owner);
    houses.get_or_register_for_test(key, || {
        crate::sim::house_state::HouseState::new(key, 0, None, true, STARTING_CREDITS, 10)
    })
}

pub fn power_balance_for_owner(sim: &Simulation, _rules: &RuleSet, owner: &str) -> (i32, i32) {

    let Some(owner_id) = sim.interner.get(owner) else {
        return (0, 0);
    };
    sim.power_states
        .get(&owner_id)
        .map(|state| state.effective_totals())
        .unwrap_or((0, 0))
}

pub fn build_options_for_owner(sim: &Simulation, rules: &RuleSet, owner: &str) -> Vec<BuildOption> {
    let options: Vec<BuildOption> =
        super::production_tech::all_build_options_for_owner(sim, rules, owner);

    let enabled_count = options.iter().filter(|o| o.enabled).count();
    if enabled_count == 0 && sim.session.tick().is_multiple_of(90) {
        let mut reason_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for opt in &options {
            let key = match &opt.reason {
                Some(BuildDisabledReason::NoFactory) => "NoFactory",
                Some(BuildDisabledReason::CannotBuild) => "CannotBuild",
                Some(BuildDisabledReason::NoReadyFactory) => "NoReadyFactory",
                Some(BuildDisabledReason::AtBuildLimit) => "AtBuildLimit",
                None => "Enabled",
            };
            *reason_counts.entry(key).or_default() += 1;
        }
        log::warn!(
            "[BUILD-DIAG] owner='{}' tick={} total_items={} reasons={:?}",
            owner,
            sim.session.tick(),
            options.len(),
            reason_counts
        );

        for e in sim.substrate.entities.values() {
            if sim.interner.resolve(e.owner()).eq_ignore_ascii_case(owner)
                && e.category() == crate::map::entities::EntityCategory::Structure
            {
                let ts = sim.interner.resolve(e.type_ref());
                log::warn!(
                    "[BUILD-DIAG]   structure '{}' building_up={} factory_type={:?}",
                    ts,
                    e.building_up(),
                    entity_object_type(&sim.interner, e, rules)
                        .and_then(|object| object.factory_type())
                );
            }
        }

        for opt in options.iter().filter(|o| !o.enabled).take(5) {
            let type_str = sim.interner.resolve(opt.type_id);
            log::warn!(
                "[BUILD-DIAG]   sample: '{}' reason={:?}",
                type_str,
                opt.reason
            );
        }
    }

    options
        .into_iter()
        .filter(BuildOption::visible_in_sidebar)
        .collect()
}

pub fn publish_production_changes(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(owner) = control_projection(&sim.session, &sim.houses).local_command_house() else {
        return;
    };
    for &visit in effects.production_factories() {
        if !sim
            .production
            .edit_factories()
            .take_changed_complete(owner, visit)
        {
            continue;
        }
        factory_lifecycle::publish_completion(
            &sim.interner,
            &mut sim.production,
            &mut sim.sound_events,
            rules,
            owner,
            visit.category,
        );

        if let Some(stable_id) = factory_lifecycle::active_entity_id(
            &sim.substrate.entities,
            &sim.production,
            owner,
            visit.category,
        ) && let Some(entity) = sim.substrate.entities.get(stable_id)
            && entity.category() == EntityCategory::Structure
            && let Some(object_type) = entity_object_type(&sim.interner, entity, rules)
        {
            sim.lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::ProductionBuildingReady {
                    owner,
                    category: production_category_for_object(object_type),
                    stable_id,
                },
            );

            continue;
        }
        let Some(record) = encode_place_mobile_record(
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            owner,
            visit.category,
            rules,
        ) else {
            continue;
        };
        let _ = sim.issue_local_command(crate::sim::command::CommandEnvelope::synchronized(
            record,
            sim.session.tick(),
        ));
        effects.clear_production_request(visit.type_id);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn publish_production_changes_for_tests(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
) {
    let previous = sim.session.current_house();
    sim.session.set_current_house_for_test(Some(owner));
    let visits = sim.production.factories().strip_visits_for_test(owner);
    publish_production_changes(
        sim,
        rules,
        &mut FrameEffects::default().with_production_strip(&visits),
    );
    sim.session.set_current_house_for_test(previous);
}

#[cfg(any(test, feature = "test-support"))]
pub fn dispatch_production_changes_for_tests(sim: &mut Simulation, rules: &RuleSet) -> bool {
    let session = &mut *sim.session;
    session.set_tick_for_test(session.tick().saturating_add(1));
    session.set_binary_frame_for_test(session.binary_frame().wrapping_add(1));
    let owners: Vec<_> = sim.houses.iter().map(|(&owner, _)| owner).collect();
    for owner in owners {
        publish_production_changes_for_tests(sim, rules, owner);
    }
    let due = sim.take_due_commands();
    sim.transfer_local_commands();
    let (_, spawned) = sim.apply_due_commands(
        &due,
        rules,
        sim.session.tick().saturating_add(1),
        &mut crate::sim::world::FrameEffects::default(),
    );
    spawned
}

pub(in crate::sim) fn exit_produced_object(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    exit_cell: (i16, i16),
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::{self, BuildingExit};
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    let Some(entity) = sim.substrate.entities.get_mut(stable_id) else {
        return BuildingExit::Failed;
    };

    entity.in_playfield.enter();
    let product_type_id = entity.type_ref();
    let product_category = entity.category();
    let Some(product_type) =
        sim.interner
            .object_type_in_category(product_type_id, product_category.into(), rules)
    else {
        return BuildingExit::Failed;
    };

    if product_type.category == crate::rules::object_type::ObjectCategory::Building {
        return ai_base_building::exit_building(
            sim,
            rules,
            producer_id,
            stable_id,
            overlay_registry,
            effects,
        );
    }
    let Some((owner_id, producer_type)) =
        sim.substrate
            .entities
            .get(producer_id)
            .and_then(|producer| {
                entity_object_type(&sim.interner, producer, rules)
                    .map(|object| (producer.owner(), object))
            })
    else {
        return BuildingExit::Failed;
    };

    let Some(kind) = UnitChoiceKind::of(product_type.category, producer_type.naval, rules.npatch())
    else {
        return BuildingExit::Failed;
    };

    if product_type.category != crate::rules::object_type::ObjectCategory::Aircraft
        && !producer_type.hospital
        && !producer_type.armory()
        && !producer_type.weapons_factory
        && sim
            .substrate
            .entities
            .get(producer_id)
            .is_some_and(|producer| producer.seldom.radio_contacts.first_free().is_none())
    {
        return BuildingExit::TryLater;
    }

    if kind == UnitChoiceKind::Aircraft || !producer_type.hospital && !producer_type.armory() {
        ai_base_building::economy_state_machine(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &sim.power_states,
            rules,
            owner_id,
            false,
        );
        if let Some(house) = sim.houses.get_mut(&owner_id) {
            house.ai_unit_choices_mut().clear(kind);

            if rules.serial_ai_queues_act() {
                let slot = crate::sim::ai_base_building::AiFactorySlot::for_product(
                    product_type.category,
                    product_type.naval,
                );
                house.ai_production_mut().set_parallel_factory(slot, None);
            } else if rules.parallel_ai_queues_act() {
                let slot = crate::sim::ai_base_building::AiFactorySlot::for_product(
                    product_type.category,
                    producer_type.naval,
                );
                house
                    .ai_production_mut()
                    .clear_parallel_factory(slot, producer_id);
            }

            if rules.npatch() {
                house
                    .ai_production_mut()
                    .release_parallel(product_type.category, producer_type.naval);
            }
        }
    }
    if kind == UnitChoiceKind::Aircraft {
        let airport_bound = product_type.airport_bound;
        return exit_aircraft(
            sim,
            rules,
            producer_id,
            stable_id,
            airport_bound,
            overlay_registry,
            effects,
        );
    }
    match exit_arm(producer_type) {
        ExitArm::Refinery => {
            if kind == UnitChoiceKind::Infantry {

                if let Err(error) = sim.scatter(
                    stable_id,
                    None,
                    crate::sim::movement::ScatterFlags::new(true, false),
                    rules,
                    overlay_registry,
                    effects,
                ) {
                    log::warn!("refinery exit Scatter for {stable_id}: {error}");
                }
            }

            BuildingExit::Failed
        }
        ExitArm::Naval => exit_naval(
            sim,
            rules,
            producer_id,
            stable_id,
            product_type.speed_type,
            overlay_registry,
            effects,
        ),
        ExitArm::Land => exit_land(
            sim,
            rules,
            producer_id,
            stable_id,
            overlay_registry,
            effects,
        ),
        arm @ (ExitArm::Infantry | ExitArm::Generic) => exit_at_dock(
            sim,
            rules,
            arm,
            producer_id,
            stable_id,
            exit_cell,
            product_type,
            overlay_registry,
            effects,
        ),
    }
}

fn exit_naval(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    speed_type: crate::rules::locomotor_type::SpeedType,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::BuildingExit;

    if sim
        .substrate
        .entities
        .get(producer_id)
        .is_some_and(|producer| producer.seldom.radio_contacts.is_empty())
    {
        let _ = sim.mission_queue_exact(
            producer_id,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Unload),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
    }
    let Some(cell) = naval_exit_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        producer_id,
        speed_type,
    ) else {
        return BuildingExit::Failed;
    };
    let Some(spawned) =
        unlimbo_held_naval_unit(sim, rules, stable_id, cell, overlay_registry, effects)
    else {
        return BuildingExit::Failed;
    };

    if rules.ares_form() {
        kick_out_ares_clones(sim, rules, producer_id, spawned, overlay_registry, effects);
    }

    let rally = sim
        .substrate
        .entities
        .get(producer_id)
        .and_then(|producer| producer.rally_cell());
    if let Some((tx, ty)) = rally {
        if let Err(cause) = sim.assign_destination_represented(
            spawned,
            Some(crate::sim::components::NavTargetRef::cell(tx, ty)),
            rules,
            effects,
        ) {
            log::warn!("Rally destination {spawned}: {cause}");
        }
        let _ = sim.mission_queue_exact(
            spawned,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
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
        spawned,
        rules,
        overlay_registry,
    );
    let coord = crate::sim::movement::target_cell_coord(
        cell.0,
        cell.1,
        sim.resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    );
    foot_set_location_marked(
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
        spawned,
        coord,
        rules,
        overlay_registry,
    );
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
        spawned,
        rules,
        overlay_registry,
    );
    BuildingExit::Placed
}

fn exit_land(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::BuildingExit;
    let Some(producer) = sim.substrate.entities.get(producer_id) else {
        return BuildingExit::Failed;
    };
    let producer_type = producer.type_ref();
    let producer_owner = producer.owner();
    let archive = producer.archive_target();

    sim.substrate
        .entities
        .get_mut(stable_id)
        .expect("held product remains live")
        .set_archive_target(archive);
    let busy = sim
        .substrate
        .entities
        .get(producer_id)
        .expect("the producer remains live")
        .mission
        .effective()
        .known()
        == Some(crate::sim::mission::MissionType::Unload);
    if busy {

        let ares_types = if rules.ares_form() {
            let producer = sim.object_type(producer_type, rules);
            let product = sim
                .substrate
                .entities
                .get(stable_id)
                .and_then(|entity| sim.object_type(entity.type_ref(), rules));
            let (Some(producer), Some(product)) = (producer, product) else {
                return BuildingExit::Failed;
            };
            Some((producer, product))
        } else {
            None
        };
        let admits_type = |candidate: &crate::sim::game_entity::GameEntity| match ares_types {
            Some((producer_object, product_object)) => sim
                .object_type(candidate.type_ref(), rules)
                .is_some_and(|object| {
                    object.factory_type() == producer_object.factory_type()
                        && object.naval == producer_object.naval
                        && super::can_build::ares_can_be_built_at(rules, product_object, object)
                }),
            None => candidate.type_ref() == producer_type,
        };
        let Some(house) = sim.houses.get(&producer_owner) else {
            return BuildingExit::Failed;
        };
        let Some(alternate_id) = house
            .base_projection()
            .buildings()
            .iter()
            .copied()
            .find(|&id| {
                sim.substrate.entities.get(id).is_some_and(|candidate| {
                    admits_type(candidate)
                        && id != producer_id
                        && candidate.mission.effective().known()
                            == Some(crate::sim::mission::MissionType::Guard)
                        && sim.production.factories().building_factory(id).is_none()
                })
            })
        else {
            return BuildingExit::TryLater;
        };

        let attached = sim
            .production
            .factories()
            .building_factory(producer_id)
            .is_some();
        if attached
            && !sim
                .production
                .edit_factories()
                .transfer_building_factory_attachment(producer_id, alternate_id)
        {
            return BuildingExit::Failed;
        }
        let result = exit_produced_object(
            sim,
            rules,
            alternate_id,
            stable_id,

            (0, 0),
            overlay_registry,
            effects,
        );
        if attached {
            assert!(
                sim.production
                    .edit_factories()
                    .transfer_building_factory_attachment(alternate_id, producer_id),
                "ExitObject must restore its lent factory attachment"
            );
        }
        return result;
    }
    let producer = sim
        .substrate
        .entities
        .get(producer_id)
        .expect("the producer remains live");
    let coord = crate::sim::movement::building_exit_coordinate(
        crate::sim::movement::ground_pose::position_world_coord(&producer.position),
        sim.interner
            .object_type_in_category(producer.type_ref(), producer.category().into(), rules)
            .expect("the producer has a type"),
        || {
            crate::sim::movement::ground_pose::object_get_coords(
                producer,
                sim.resolved_terrain.as_ref(),
            )
        },
    );
    let placed = sim.with_object_placement_scope(|sim| {
        let spawned = sim.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            coord,
            64,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            effects,
        )?;

        let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);
        unmark_entity_remove(
            sim.playfield_bounds(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.lifecycle_test_events,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &mut sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            sim.bridge_state.as_ref(),
            &mut sim.overlay_grid,
            spawned,
            context.reborrow(),
        );
        crate::sim::movement::ground_pose::foot_set_location(
            &mut sim.substrate.entities,
            spawned,
            coord,
            rules,
            &sim.interner,
        );
        sim.mark_entity_put(spawned, context);
        mark_war_factory_spawn_contact(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            producer_id,
            spawned,
            rules,
        );

        let _ = sim.mission_queue_exact(
            producer_id,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Unload),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );

        if rules.ares_form() {
            sim.without_object_placement_scope(|sim| {
                kick_out_ares_clones(sim, rules, producer_id, spawned, overlay_registry, effects);
            });
        }
        Some(spawned)
    });
    if placed.is_some() {
        BuildingExit::Placed
    } else {
        BuildingExit::Failed
    }
}

fn exit_at_dock(
    sim: &mut Simulation,
    rules: &RuleSet,
    arm: ExitArm,
    producer_id: u64,
    stable_id: u64,
    exit_cell: (i16, i16),
    product_type: &crate::rules::object_type::ObjectType,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::BuildingExit;
    if arm == ExitArm::Infantry {

        let archive = sim
            .substrate
            .entities
            .get(producer_id)
            .and_then(|producer| producer.archive_target());
        if let Some(entity) = sim.substrate.entities.get_mut(stable_id) {
            entity.set_archive_target(archive);
        }
    }
    let offered = if arm == ExitArm::Generic {
        exit_cell
    } else {
        (0, 0)
    };
    let Some(exit) = dock_exit(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        rules,
        producer_id,
        stable_id,
        offered,
    ) else {
        return BuildingExit::Failed;
    };

    if !rules.ares_form() && arm == ExitArm::Infantry {

        exit_cloning_vat_copies(
            sim,
            rules,
            producer_id,
            product_type,
            overlay_registry,
            effects,
        );
    }
    let placed = sim.with_object_placement_scope(|sim| {
        let spawned = sim.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            exit.coordinate,
            exit.facing,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            effects,
        )?;
        if arm == ExitArm::Infantry {
            infantry_exit_tail(
                sim,
                rules,
                producer_id,
                spawned,
                exit.cell,
                product_type,
                overlay_registry,
                effects,
            );
            sim.apply_call_follow_ups(rules, effects);
        } else {
            generic_exit_tail(sim, rules, producer_id, spawned, exit.cell, effects);
        }
        Some(spawned)
    });
    if placed.is_some() {
        BuildingExit::Placed
    } else {
        BuildingExit::Failed
    }
}

fn kick_out_ares_clones(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    product_id: u64,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    use crate::rules::object_type::{FactoryType, ObjectCategory};
    let Some(producer) = sim.substrate.entities.get(producer_id) else {
        return;
    };
    let owner = producer.owner();
    let Some(producer_type) = entity_object_type(&sim.interner, producer, rules) else {
        return;
    };
    let factory = producer_type.factory_type();
    let vehicle_factory = factory == Some(FactoryType::UnitType);
    if producer_type.cloning || !(vehicle_factory || factory == Some(FactoryType::InfantryType)) {
        return;
    }
    let Some(product_type) = sim
        .substrate
        .entities
        .get(product_id)
        .and_then(|product| entity_object_type(&sim.interner, product, rules))
    else {
        return;
    };
    let ext = product_type.ares_production();
    if !ext.cloneable() {
        return;
    }
    let clone_type = match ext.cloned_as() {
        Some(target) => rules.object_in_category(target.category, &target.id),
        None => Some(product_type),
    };
    let Some(clone_type) = clone_type.filter(|clone| clone.category == product_type.category)
    else {
        return;
    };

    let sources: Vec<u64> = sim
        .houses
        .get(&owner)
        .map(|house| house.base_projection().buildings())
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|&id| {
            sim.substrate
                .entities
                .get(id)
                .and_then(|building| entity_object_type(&sim.interner, building, rules))
                .is_some_and(|source| {
                    if !ext.cloned_at().is_empty() {
                        source.category == ObjectCategory::Building
                            && ext
                                .cloned_at()
                                .iter()
                                .any(|listed| listed.eq_ignore_ascii_case(&source.id))
                    } else if vehicle_factory {
                        source.naval == producer_type.naval
                            && source.ares_production().cloning_facility()
                    } else {
                        source.cloning
                    }
                })
        })
        .collect();
    for source in sources {
        let admitted = sim.substrate.entities.get(source).is_some_and(|building| {
            !building.lifecycle.in_limbo()
                && building.lifecycle.object_alive()
                && !building.is_warped_out()
        }) && building_operational_state(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            source,
            rules,
        ) == Some(true);
        if !admitted {
            continue;
        }
        let Some(clone_id) = sim.construct_resolved_object_limbo_at_height(
            clone_type, owner, 0, 0, 0, 0, rules, effects,
        ) else {
            continue;
        };
        let exit = exit_produced_object(
            sim,
            rules,
            source,
            clone_id,
            (0, 0),
            overlay_registry,
            effects,
        );
        if exit != crate::sim::ai_base_building::BuildingExit::Placed {
            let _ = sim.discard_constructed_limbo(clone_id, rules, effects);
        }
    }
}

fn exit_cloning_vat_copies(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    product_type: &crate::rules::object_type::ObjectType,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(producer) = sim.substrate.entities.get(producer_id) else {
        return;
    };
    let owner = producer.owner();
    let clones = entity_object_type(&sim.interner, producer, rules).is_some_and(|producer_type| {
        producer_type.factory_type() == Some(crate::rules::object_type::FactoryType::InfantryType)
            && !producer_type.cloning
    });
    if !clones {
        return;
    }

    let vat_ids = sim
        .houses
        .get(&owner)
        .map(|house| house.base_projection().buildings().to_vec())
        .unwrap_or_default();
    for vat_id in vat_ids {
        let Some((vat_owner, is_cloning_vat)) =
            sim.substrate.entities.get(vat_id).and_then(|vat| {
                let object = entity_object_type(&sim.interner, vat, rules)?;
                Some((vat.owner(), object.cloning))
            })
        else {
            continue;
        };
        if !is_cloning_vat {
            continue;
        }

        let Some(clone_id) = sim.construct_resolved_object_limbo_at_height(
            product_type,
            vat_owner,
            0,
            0,
            0,
            0,
            rules,
            effects,
        ) else {
            continue;
        };
        let _ = exit_produced_object(
            sim,
            rules,
            vat_id,
            clone_id,
            (0, 0),
            overlay_registry,
            effects,
        );
    }
}

fn infantry_exit_tail(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    spawned: u64,
    dock: (u16, u16),
    product_type: &crate::rules::object_type::ObjectType,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let nav = sim
        .substrate
        .entities
        .get(spawned)
        .and_then(|entity| entity.navigation.nav_com());

    if !product_type.jumpjet
        && !product_type.teleporter
        && let Some(nav) = nav
    {
        if let Some(entity) = sim.substrate.entities.get_mut(spawned) {
            entity.set_archive_target(Some(nav.into()));
        }
        let _ = sim.mission_queue_exact(
            spawned,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        if let Err(cause) = sim.assign_destination_represented(
            spawned,
            Some(crate::sim::components::NavTargetRef::cell(dock.0, dock.1)),
            rules,
            effects,
        ) {
            log::debug!("{spawned} factory exit destination: {cause}");
        }
    }
    infantry_exit_post(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        rules,
        producer_id,
        spawned,
    );

    if rules.ares_form() {
        sim.without_object_placement_scope(|sim| {
            kick_out_ares_clones(sim, rules, producer_id, spawned, overlay_registry, effects);
        });
    }

    if crate::sim::radio::transmit_object_message(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        producer_id,
        spawned,
        crate::sim::radio::RadioMessage::Hello,
        crate::sim::radio::RadioPayload::default(),
        rules,
    ) == crate::sim::radio::RadioResponse::Roger
    {
        crate::sim::radio::transmit_object_message(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            producer_id,
            spawned,
            crate::sim::radio::RadioMessage::TetherBack,
            crate::sim::radio::RadioPayload::default(),
            rules,
        );
    }
}

fn infantry_exit_post(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    producer_id: u64,
    spawned: u64,
) {
    let Some(producer) =
        ExitProducer::of(&*entities, interner, session, houses, rules, producer_id)
    else {
        return;
    };
    if !producer.computer && !producer.hospital {
        return;
    }
    if let Some(post) = exit_post(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &mut *entities,
        interner,
        terrain_objects,
        &mut *rng,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        &producer,
        spawned,
    ) {
        queue_navigation_list(
            &mut *entities,
            &mut *call_follow_ups,
            interner,
            spawned,
            post,
            rules,
        );
    }
}

struct ExitProducer {

    house: crate::sim::intern::InternedId,

    computer: bool,

    hospital: bool,

    factory: bool,
}

impl ExitProducer {
    fn of(
        entities: &EntityStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        rules: &RuleSet,
        producer_id: u64,
    ) -> Option<Self> {
        let producer = entities.get(producer_id)?;
        let house = producer.owner();
        let object = entity_object_type(interner, producer, rules);
        Some(Self {
            house,
            computer: houses
                .get(&house)
                .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy())),

            hospital: if rules.ares_form() {
                object.is_some_and(|object| object.hospital || object.armory())
            } else {
                object.is_some_and(|object| object.hospital)
            },
            factory: object.is_some_and(|object| object.has_factory()),
        })
    }
}

fn exit_post(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    producer: &ExitProducer,
    spawned: u64,
) -> Option<crate::sim::components::NavTargetRef> {
    use crate::sim::mission::{MissionId, MissionType, authority::LiveReadyInputProvider};
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        spawned,
        MissionId::from_known(MissionType::AreaGuard),
        0,
        binary_frame,
        &LiveReadyInputProvider { rules },
    );
    let post = house_return_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &*entities,
        terrain_objects,
        rng,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        producer.house,
        spawned,
    )
    .filter(|_| producer.factory)
    .map(|(x, y)| crate::sim::components::NavTargetRef::cell(x, y));
    if let Some(entity) = entities.get_mut(spawned) {
        entity.set_archive_target(post.map(Into::into));
    }
    post
}

fn generic_exit_tail(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    spawned: u64,
    dock: (u16, u16),
    effects: &mut FrameEffects<'_>,
) {
    use crate::sim::mission::{MissionId, MissionType, authority::LiveReadyInputProvider};
    let _ = sim.mission_queue_exact(
        spawned,
        MissionId::from_known(MissionType::Move),
        0,
        sim.session.binary_frame(),
        &LiveReadyInputProvider { rules },
    );
    if let Err(cause) = sim.assign_destination_represented(
        spawned,
        Some(crate::sim::components::NavTargetRef::cell(dock.0, dock.1)),
        rules,
        effects,
    ) {
        log::debug!("{spawned} factory exit destination: {cause}");
    }
    if let Some(producer) = ExitProducer::of(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        producer_id,
    ) && producer.computer
    {
        exit_post(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &mut sim.scenario_rng,
            &sim.houses,
            sim.zone_grid.as_ref(),
            sim.path_grid.as_deref(),
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            rules,
            &producer,
            spawned,
        );
    }
}

fn exit_aircraft(
    sim: &mut Simulation,
    rules: &RuleSet,
    producer_id: u64,
    stable_id: u64,
    airport_bound: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> crate::sim::ai_base_building::BuildingExit {
    use crate::sim::ai_base_building::BuildingExit;
    use crate::sim::radio::{self, RadioMessage, RadioPayload};
    let linkable = sim
        .substrate
        .entities
        .get(producer_id)
        .is_some_and(|producer| producer.seldom.radio_contacts.has_free_or(stable_id));
    if !linkable {
        return BuildingExit::Failed;
    }
    set_object_z(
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
        0,
        rules,
        overlay_registry,
    );
    let dock_coordinate = |entities: &EntityStore,
                           terrain: Option<&ResolvedTerrainGrid>,
                           interner: &StringInterner| {
        crate::sim::movement::building_dock_coordinate(
            entities,
            producer_id,
            Some(stable_id),
            terrain,
            rules,
            interner,
        )
        .expect("an aircraft factory has a dock coordinate")
    };
    let placed = sim.with_object_placement_scope(|sim| {
        let dock = dock_coordinate(
            &sim.substrate.entities,
            sim.resolved_terrain.as_ref(),
            &sim.interner,
        );
        let spawned = sim.reveal_constructed_object_at_coord_with_overlay_context(
            stable_id,
            dock,
            rules.general.pose_dir as u8,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            effects,
        )?;
        for message in [RadioMessage::Hello, RadioMessage::Tether] {
            radio::transmit(
                sim,
                producer_id,
                spawned,
                message,
                RadioPayload::default(),
                rules,
                effects,
            );
        }
        let pad = dock_coordinate(
            &sim.substrate.entities,
            sim.resolved_terrain.as_ref(),
            &sim.interner,
        );
        foot_set_location_marked(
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
            spawned,
            pad,
            rules,
            overlay_registry,
        );
        sim.substrate.set_aircraft_dock(spawned, Some(producer_id));
        let rally = sim
            .substrate
            .entities
            .get(producer_id)
            .and_then(|producer| producer.archive_target());
        if let Some(rally) = rally
            && !airport_bound
        {
            sim.assign_aircraft_destination(spawned, Some(rally.into()), rules, effects);
            let _ = sim.mission_queue_exact(
                spawned,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
                0,
                sim.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
        Some(spawned)
    });
    if placed.is_some() {
        BuildingExit::Placed
    } else {
        BuildingExit::Failed
    }
}

pub fn queue_view_for_owner(sim: &Simulation, rules: &RuleSet, owner: &str) -> Vec<QueueItemView> {
    let Some(owner_id) = sim.interner.get(owner) else {
        return Vec::new();
    };

    let mut items: Vec<(ProductionCategory, u64, InternedId, BuildQueueState, u16)> = Vec::new();
    for (_, f) in sim.production.factories().holders_insertion_ordered() {
        if f.owner() != owner_id {
            continue;
        }
        if let Some(obj) = f.object() {
            let state = f.view().cameo_state();
            items.push((
                f.category(),
                f.insertion_seq(),
                obj.type_id,
                state,
                f.progress().min(PRODUCTION_STEPS),
            ));
        }
        for e in f.queue() {
            items.push((
                f.category(),
                e.enqueue_order,
                e.type_id,
                BuildQueueState::Queued,
                0,
            ));
        }
    }
    items.sort_by_key(|&(category, stamp, ..)| (category, stamp));
    items
        .into_iter()
        .map(|(queue_category, _stamp, type_id, state, _progress)| {
            let type_str = sim.interner.resolve(type_id);
            let display_name = rules
                .object(type_str)
                .and_then(|obj| obj.name.clone())
                .unwrap_or_else(|| type_str.to_string());
            QueueItemView {
                type_id,
                display_name,
                queue_category,
                state,
                #[cfg(any(test, feature = "test-support"))]
                progress: _progress,
            }
        })
        .collect()
}

pub fn ready_buildings_for_owner(
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
    owner: &str,
) -> Vec<ReadyBuildingView> {
    let Some(owner_id) = interner.get(owner) else {
        return Vec::new();
    };
    [ProductionCategory::Building, ProductionCategory::Defense]
        .into_iter()
        .filter_map(|category| {
            let factory = production.factories().view(owner_id, category)?;
            let type_id = factory.complete_object()?.type_id;
            let type_str = interner.resolve(type_id);
            let obj = rules.object(type_str)?;
            Some(ReadyBuildingView {
                type_id,
                display_name: obj.name.clone().unwrap_or_else(|| type_str.to_string()),
                queue_category: category,
            })
        })
        .collect()
}
