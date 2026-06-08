use super::*;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::util::save_codec;

use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::world::house_return_cell;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use crate::util::fixed_math::SimFixed;

fn fixture(family: TrackFamily, budget: i32) -> (Simulation, TrackInvocation, i32) {
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
    entity.set_category_for_test(EntityCategory::Unit);
    entity.locomotor = Some(super::super::locomotor::LocomotorState::for_test_kind(
        if family == TrackFamily::Drive {
            crate::rules::locomotor_type::LocomotorKind::Drive
        } else {
            crate::rules::locomotor_type::LocomotorKind::Ship
        },
    ));
    entity.lifecycle.set_object_alive_for_test(true);
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(true);
    let head = DriveCoord {
        x: 10 * 256 + 128,
        y: 9 * 256 + 128,
        z: 0,
    };
    let track = TrackProgress::for_test(0, 0, false, 0);
    match family {
        TrackFamily::Drive => {
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_drive_state_for_test(Some(
                        DriveLocomotionRuntime::default()
                            .with_head_to_for_test(Some(head))
                            .with_track_for_test(track)
                            .with_track_valid_for_test(true)
                    ))
            )
        }
        TrackFamily::Ship => {
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_ship_state_for_test(Some(
                        ShipLocomotionRuntime::default()
                            .with_head_to_for_test(Some(head))
                            .with_track_for_test(track)
                            .with_track_valid_for_test(true)
                    ))
            )
        }
    }
    *sim.interner = crate::sim::intern::test_interner();
    sim.substrate.entities.insert(entity);
    *sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
    (
        sim,
        TrackInvocation {
            entity_id: 1,
            family,
            active_gate: false,
            retry: false,
        },
        budget,
    )
}

fn valid(entity: &GameEntity, family: TrackFamily) -> bool {
    match family {
        TrackFamily::Drive => entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track_valid(),
        TrackFamily::Ship => entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track_valid(),
    }
}

#[test]
fn terminal_horizontal_gate_uses_installed_owner_and_retires_with_class() {
    use crate::sim::components::NavTargetRef;
    let (mut sim, _, _) = fixture(TrackFamily::Drive, 0);
    let e = sim.substrate.entities.get_mut(1).unwrap();
    e.navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(20, 20)));
    assert!(
        e.locomotor
            .as_mut()
            .unwrap()
            .store_track_destination(TrackFamily::Drive, Some(DriveCoord::cell(20, 20, 0)))
    );
    assert!(
        e.locomotor
            .as_mut()
            .unwrap()
            .store_track_head(TrackFamily::Drive, None)
    );
    assert!(
        !track_reached_destination(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            1,
            TrackFamily::Drive,
            crate::rules::ruleset::RuleSet::empty_for_test()
        )
        .unwrap()
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(10, 10)));
    assert!(
        track_reached_destination(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            1,
            TrackFamily::Drive,
            crate::rules::ruleset::RuleSet::empty_for_test()
        )
        .unwrap()
    );

    sim.substrate.entities.get_mut(1).unwrap().locomotor = None;
    assert!(
        !track_reached_destination(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            1,
            TrackFamily::Drive,
            crate::rules::ruleset::RuleSet::empty_for_test()
        )
        .unwrap()
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(20, 20)));
    assert!(
        !track_reached_destination(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            1,
            TrackFamily::Drive,
            crate::rules::ruleset::RuleSet::empty_for_test()
        )
        .unwrap()
    );
}

#[test]
fn building_navigation_reaches_drive_and_ship_terminal_callbacks() {
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile};
    use crate::sim::components::NavTargetRef;
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        for contacted in [false, true] {
            let (mut sim, invocation, budget) = fixture(family, 8);
            let mut rules = RuleSet::from_ini(&IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n[BuildingTypes]\n0=PAD\n[PAD]\nHelipad=yes\nNumberOfDocks=3\n",
            )).unwrap();
            rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
                "[PAD]\nFoundation=3x3\nDockingOffset0=-256,0,0\nDockingOffset1=0,0,0\nDockingOffset2=256,0,0\n",
            )));
            let mut building = GameEntity::test_default_of_category(
                2,
                "PAD",
                "Americans",
                8,
                8,
                EntityCategory::Structure,
            );
            building
                .seldom
                .type_facts
                .set_foundation_for_test("3x3".into());
            building.seldom.radio_contacts.set_capacity(3);
            for id in [100, 101, if contacted { 1 } else { 102 }] {
                building.seldom.radio_contacts.insert(id);
            }
            building.seldom.radio_contacts.remove(101);
            sim.substrate.entities.insert(building);
            *sim.interner = crate::sim::intern::test_interner();
            let mover = sim.substrate.entities.get_mut(1).unwrap();
            let destination = head(mover, family);
            mover
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::Object { id: 2 }));
            match family {
                TrackFamily::Drive => {
                    assert!(mover.locomotor.as_mut().unwrap().store_track_destination(
                        crate::sim::movement::track_process::TrackFamily::Drive,
                        Some(destination)
                    ))
                }
                TrackFamily::Ship => {
                    assert!(mover.locomotor.as_mut().unwrap().store_track_destination(
                        crate::sim::movement::track_process::TrackFamily::Ship,
                        Some(destination)
                    ))
                }
            }
            let loco = mover.locomotor.as_mut().unwrap();
            let mut state = loco.track_progress(family).unwrap();
            state.set_cursor(super::super::drive_track::raw_track_points(1).len() as i32);
            assert!(loco.store_track_progress(family, state));
            let mut callbacks = 0;
            sim.run_track_points_observed(
                invocation,
                budget,
                Some(&rules),
                None,
                &mut |world, _, event| {
                    if event == TrackWorldEvent::PerCell {
                        callbacks += 1;

                        world
                            .substrate
                            .entities
                            .get_mut(2)
                            .unwrap()
                            .seldom
                            .radio_contacts
                            .clear_all();
                    }
                },
            );
            assert_eq!(callbacks, 1);
            let mover = sim.substrate.entities.get(1).unwrap();
            assert_eq!(
                mover.navigation.nav_com().is_none(),
                contacted,
                "{family:?}"
            );
            assert_eq!(
                match family {
                    TrackFamily::Drive => mover
                        .locomotor
                        .as_ref()
                        .and_then(|l| l.selected_drive_runtime())
                        .and_then(|r| r.retained())
                        .unwrap()
                        .destination()
                        .is_none(),
                    TrackFamily::Ship => mover
                        .locomotor
                        .as_ref()
                        .and_then(|l| l.selected_ship_runtime())
                        .and_then(|r| r.retained())
                        .unwrap()
                        .destination()
                        .is_none(),
                },
                contacted,
                "{family:?}"
            );
        }
    }
}

#[test]
fn terminal_queries_retained_target_after_clearing_own_head_before_per_cell() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::movement::locomotor::LocomotorState;
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, invocation, budget) = fixture(family, 8);
        let mover = sim.substrate.entities.get_mut(1).unwrap();
        let destination = head(mover, family);
        mover
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Object { id: 2 }));
        match family {
            TrackFamily::Drive => {
                assert!(mover.locomotor.as_mut().unwrap().store_track_destination(
                    crate::sim::movement::track_process::TrackFamily::Drive,
                    Some(destination)
                ))
            }
            TrackFamily::Ship => {
                assert!(mover.locomotor.as_mut().unwrap().store_track_destination(
                    crate::sim::movement::track_process::TrackFamily::Ship,
                    Some(destination)
                ))
            }
        }
        let loco = mover.locomotor.as_mut().unwrap();
        let mut state = loco.track_progress(family).unwrap();
        state.set_cursor(super::super::drive_track::raw_track_points(1).len() as i32);
        assert!(loco.store_track_progress(family, state));
        let mut target = GameEntity::test_default(2, "E1", "Americans", 20, 20);
        target.set_category_for_test(EntityCategory::Infantry);
        target.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        target
            .locomotor
            .as_mut()
            .unwrap()
            .set_step_head(Some(destination));
        sim.substrate.entities.insert(target);
        let mut per_cell = 0;
        sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
            if event == TrackWorldEvent::MarkPut {

                set_head(
                    sim.substrate.entities.get_mut(id).unwrap(),
                    family,
                    Some(DriveCoord {
                        z: 1000,
                        ..destination
                    }),
                );
            }
            if event == TrackWorldEvent::PerCell {
                per_cell += 1;
                assert_eq!(
                    head(sim.substrate.entities.get(id).unwrap(), family),
                    DriveCoord { x: 0, y: 0, z: 0 }
                );

                sim.substrate
                    .entities
                    .get_mut(2)
                    .unwrap()
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .set_step_head(Some(DriveCoord::cell(25, 25, 0)));
            }
        });
        assert_eq!(per_cell, 1);
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().navigation.nav_com(),
            None
        );
    }
}

#[test]
fn production_host_keeps_budget_and_live_cursor_across_world_coordinate_effect() {
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, invocation, budget) = fixture(family, 22);
        let mut callbacks = 0;
        let moved =
            sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
                if event == TrackWorldEvent::SetCoords {
                    callbacks += 1;
                    if callbacks == 1 {
                        let loco = sim
                            .substrate
                            .entities
                            .get_mut(id)
                            .unwrap()
                            .locomotor
                            .as_mut()
                            .unwrap();
                        let mut state = loco.track_progress(family).unwrap();
                        state.set_cursor(2);
                        assert!(loco.store_track_progress(family, state));
                    }
                }
            });
        let state = progress(sim.substrate.entities.get(1).unwrap(), family).unwrap();
        assert_eq!(moved, 3);
        assert_eq!(
            state.cursor(),
            5,
            "finish the same paid point with the live cursor"
        );
        assert_eq!(state.residual(), 1);
        assert!(callbacks >= 3);
    }
}

#[test]
fn production_host_lifecycle_exit_does_not_store_call_local_residual() {
    let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 22);
    {
        let mut progress = sim
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .track_progress(crate::sim::movement::track_process::TrackFamily::Drive)
            .unwrap();
        progress.set_residual(4);
        assert!(
            sim.substrate
                .entities
                .get_mut(1)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_progress(
                    crate::sim::movement::track_process::TrackFamily::Drive,
                    progress
                )
        );
    };
    sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
        if event == TrackWorldEvent::SetCoords {
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .lifecycle
                .set_object_alive_for_test(false);
        }
    });
    let state = progress(sim.substrate.entities.get(1).unwrap(), TrackFamily::Drive).unwrap();
    assert_eq!(state.residual(), 4);
    assert_eq!(state.cursor(), 0);
}

#[test]
fn crossing_mark_state_and_open_topped_cargo_are_visible_before_paid_continuation() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 8);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nOpenTopped=yes\n",
    ))
    .unwrap();
    *sim.interner = crate::sim::intern::test_interner();
    let mut cargo = PassengerCargo::new(2, 1.0);
    cargo.board_forced_chain(&[(2, 1.0)]);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::transport(cargo));
    let passenger = GameEntity::test_default(2, "E1", "Americans", 4, 4);
    sim.substrate.entities.insert(passenger);

    assert!(
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_head(
                crate::sim::movement::track_process::TrackFamily::Drive,
                Some(DriveCoord::cell(10, 7, 0))
            )
    );
    let mut events = Vec::new();
    sim.run_track_points_observed(
        invocation,
        budget,
        Some(&rules),
        None,
        &mut |sim, id, event| {
            if matches!(
                event,
                TrackWorldEvent::MarkRemove | TrackWorldEvent::SetCoords | TrackWorldEvent::MarkPut
            ) {
                let entity = sim.substrate.entities.get(id).unwrap();
                events.push((event, entity.lifecycle.cell_marked()));
                if event == TrackWorldEvent::SetCoords {
                    assert_eq!(
                        position_world_coord(&sim.substrate.entities.get(2).unwrap().position),
                        position_world_coord(&entity.position)
                    );
                }
            }
        },
    );
    assert_eq!(
        &events[..3],
        &[
            (TrackWorldEvent::MarkRemove, false),
            (TrackWorldEvent::SetCoords, false),
            (TrackWorldEvent::MarkPut, true)
        ]
    );
    assert_eq!(
        progress(sim.substrate.entities.get(1).unwrap(), TrackFamily::Drive)
            .unwrap()
            .cursor(),
        1
    );
}

#[test]
fn nonterminal_limbo_and_falling_do_not_add_an_early_survival_gate() {
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, invocation, budget) = fixture(family, 15);
        sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
            if event == TrackWorldEvent::SetCoords {
                let entity = sim.substrate.entities.get_mut(id).unwrap();
                entity.lifecycle.set_in_limbo_for_test(true);
                entity.set_falling_down_for_test(true);
            }
        });
        let state = progress(sim.substrate.entities.get(1).unwrap(), family).unwrap();
        assert_eq!(
            state.cursor(),
            2,
            "4B1A77 tests alive only before common cursor increment"
        );
        assert_eq!(state.residual(), 1);
    }
}

#[test]
fn terminal_per_cell_limbo_keeps_retained_residual_and_navcom() {
    use crate::sim::components::NavTargetRef;
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, invocation, budget) = fixture(family, 22);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        let target = head(entity, family);
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(10, 9)));
        match family {
            TrackFamily::Drive => {
                assert!(entity.locomotor.as_mut().unwrap().store_track_destination(
                    crate::sim::movement::track_process::TrackFamily::Drive,
                    Some(target)
                ))
            }
            TrackFamily::Ship => {
                assert!(entity.locomotor.as_mut().unwrap().store_track_destination(
                    crate::sim::movement::track_process::TrackFamily::Ship,
                    Some(target)
                ))
            }
        }
        let loco = entity.locomotor.as_mut().unwrap();
        let mut state = loco.track_progress(family).unwrap();
        state.set_cursor(super::super::drive_track::raw_track_points(1).len() as i32);
        state.set_residual(4);
        assert!(loco.store_track_progress(family, state));
        let mut calls = 0;
        sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
            if event == TrackWorldEvent::PerCell {
                calls += 1;
                let entity = sim.substrate.entities.get_mut(id).unwrap();
                assert!(entity.navigation.nav_com().is_some());
                assert_eq!(head(entity, family), DriveCoord { x: 0, y: 0, z: 0 });
                assert!(!valid(entity, family));
                entity.lifecycle.set_in_limbo_for_test(true);
            }
        });
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(calls, 1);
        assert_eq!(progress(entity, family).unwrap().residual(), 4);
        assert!(
            entity.navigation.nav_com().is_some(),
            "limbo returns before saved-reached FootStop"
        );
    }
}

#[test]
fn terminal_saved_reached_clears_callback_navcom_and_only_live_queue_head() {
    use crate::sim::components::{FootPathQueue, NavTargetRef};
    let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 8);
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(10, 9)));
    let drive = entity.locomotor.as_mut().unwrap();
    assert!(drive.store_track_destination(
        crate::sim::movement::track_process::TrackFamily::Drive,
        drive.track_head(crate::sim::movement::track_process::TrackFamily::Drive)
    ));
    {
        let mut progress = drive
            .track_progress(crate::sim::movement::track_process::TrackFamily::Drive)
            .unwrap();
        progress.set_cursor(super::super::drive_track::raw_track_points(1).len() as i32);
        assert!(drive.store_track_progress(
            crate::sim::movement::track_process::TrackFamily::Drive,
            progress
        ));
    };
    sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
        if event == TrackWorldEvent::PerCell {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            assert_eq!(entity.navigation.nav_com(), Some(NavTargetRef::cell(10, 9)));
            assert!(
                entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap()
                    .destination()
                    .is_none()
            );
            entity
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(25, 25)));
            entity
                .navigation
                .set_path_replay_for_test(FootPathQueue::for_test(vec![1, 2, 3], 1, Some((7, 8))));
        }
    });
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(entity.navigation.nav_com().is_none());
    assert_eq!(
        entity.navigation.path_replay().directions(),
        vec![1, 255, 3]
    );
    assert_eq!(entity.navigation.path_replay().cursor(), 1);
    assert_eq!(
        entity.navigation.path_replay().reference_cell(),
        Some((7, 8))
    );
}

#[test]
fn accepted_chain_preserves_call_budget_and_reloads_callback_queue_once() {
    use super::super::drive_track;
    use crate::sim::components::FootPathQueue;
    for (family, retire_in_callback) in [
        (TrackFamily::Drive, false),
        (TrackFamily::Ship, false),
        (TrackFamily::Drive, true),
        (TrackFamily::Ship, true),
    ] {
        let (mut sim, invocation, budget) = fixture(family, 22);

        let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            32,
            32,
            (0..32)
                .flat_map(|y| {
                    (0..32).map(move |x| {
                        let mut cell =
                            crate::map::resolved_terrain::ResolvedTerrainCell::clear_for_test(x, y);
                        cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
                        cell.speed_costs.float = Some(crate::util::native_x87::NativeF32Bits::ONE);
                        if family == TrackFamily::Ship {
                            cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
                            cell.ground_walk_blocked = true;
                            cell.land_type =
                                crate::rules::terrain_rules::LandType::Water.as_index();
                        }
                        cell
                    })
                })
                .collect(),
        );
        *sim.path_grid = Some(std::sync::Arc::new(
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain),
        ));
        *sim.resolved_terrain = Some(terrain);

        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nPassive=yes\n",
        ))
        .unwrap();
        *sim.interner = crate::sim::intern::test_interner();
        let selected = drive_track::select_drive_track(32, 64, false).unwrap();
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        if family == TrackFamily::Ship {
            let loco = entity.locomotor.as_mut().unwrap();
            loco.set_movement_zone_for_test(crate::rules::locomotor_type::MovementZone::Water);
            loco.set_speed_type_for_test(crate::rules::locomotor_type::SpeedType::Float);
        }
        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_progress(family, TrackProgress::for_test(1, 37, false, 0))
        );
        entity
            .navigation
            .set_path_replay_for_test(FootPathQueue::for_test(vec![2, 3], 0, Some((10, 10))));
        let saved_fraction = entity.foot_speed.applied_fraction();
        let mut callbacks = 0;
        sim.run_track_points_observed(
            invocation,
            budget,
            Some(&rules),
            None,
            &mut |sim, id, event| {
                if event == TrackWorldEvent::PerCell {
                    callbacks += 1;
                    let entity = sim.substrate.entities.get_mut(id).unwrap();
                    let loco = entity.locomotor.as_mut().unwrap();
                    let mut state = loco.track_progress(family).unwrap();
                    assert_eq!(state.turn_index(), selected.turn_track_index as i32);
                    assert_eq!(state.cursor(), i32::from(selected.entry_index) - 1);
                    state.set_cursor(state.cursor() + 1);
                    assert!(loco.store_track_progress(family, state));
                    assert_eq!(head(entity, family), DriveCoord { x: 0, y: 0, z: 0 });
                    assert!(valid(entity, family));
                    set_head(entity, family, Some(DriveCoord::cell(1, 1, 0)));
                    entity
                        .navigation
                        .set_path_replay_for_test(FootPathQueue::for_test(
                            vec![7, 3, 4],
                            0,
                            Some((6, 7)),
                        ));
                    entity
                        .foot_speed
                        .set_speed_fraction(SimFixed::from_num(0.25));
                    if retire_in_callback {
                        entity.lifecycle.set_in_limbo_for_test(true);
                    }
                }
            },
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(callbacks, 1);
        if retire_in_callback {

            assert!(!valid(entity, family));
            assert_eq!(head(entity, family), DriveCoord::cell(1, 1, 0));
            assert_eq!(entity.navigation.path_replay().cursor(), 0);
            assert_eq!(
                entity.navigation.path_replay().remaining_directions(),
                &[7, 3, 4]
            );
            assert_eq!(
                entity.foot_speed.applied_fraction(),
                SimFixed::from_num(0.25)
            );
            continue;
        }
        assert_eq!(head(entity, family), DriveCoord::cell(11, 9, 0));
        assert!(valid(entity, family));
        assert!(progress(entity, family).unwrap().cursor() > i32::from(selected.entry_index));
        assert_eq!(progress(entity, family).unwrap().residual(), 1);
        assert_eq!(entity.navigation.path_replay().cursor(), 1);
        assert_eq!(
            entity.navigation.path_replay().remaining_directions(),
            &[3, 4]
        );
        assert_eq!(entity.foot_speed.applied_fraction(), saved_fraction);
    }
}

#[test]
fn apply_one_marks_handoff_and_full_head_without_foot_enable() {
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, _, _) = fixture(family, 0);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.set_foot_occupation_enabled(false);
        assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_progress(family, TrackProgress::for_test(1, 0, false, 0))
        );
        crate::sim::world::Simulation::track_apply_occupation(
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            1,
            family,
            true,
            crate::rules::ruleset::RuleSet::empty_for_test().ares_form(),
        );

        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(10, 9) & 0x20,
            0x20
        );
        let query = super::super::at_coord::AtCoordQuery::from_state(
            if family == TrackFamily::Drive {
                crate::rules::locomotor_type::LocomotorKind::Drive
            } else {
                crate::rules::locomotor_type::LocomotorKind::Ship
            },
            position_world_coord(&sim.substrate.entities.get(1).unwrap().position),
            Some(head(sim.substrate.entities.get(1).unwrap(), family)),
            super::super::at_coord::AtCoordTrack {
                turn_index: 1,
                cursor: 0,
                reversed: false,
            },
        )
        .unwrap();
        let handoff = query.cells().0.unwrap();
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_bits(handoff.0 as u16, handoff.1 as u16)
                & 0x20,
            0x20
        );
        assert!(
            !sim.substrate
                .entities
                .get(1)
                .unwrap()
                .foot_occupation_enabled()
        );
    }
}

#[test]
fn drive_stops_on_the_deck_over_a_depressed_side_lane() {
    use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};

    let (mut sim, _, _) = fixture(TrackFamily::Drive, 0);
    let mut terrain = test_grid(32, 32, |x, y| {
        let mut cell = test_flat_cell(x, y);
        cell.level = match (x, y) {
            (10, 8) => 5,
            (10, 9) => 0,
            (10, 10) => 9,
            _ => 4,
        };
        cell
    });
    terrain.apply_runtime_bridge_mark_stamp(
        BridgeFlagStamp::new((10, 8), 0, true),
        BridgeStampFamily::Nesw,
    );

    let anchor = terrain.native_cell_identity((10, 8));
    terrain.write_native_cell_level(anchor, 4);
    let target = terrain.native_cell_identity((10, 9));
    let approach = terrain.native_cell_identity((10, 10));
    terrain.write_native_cell_level(approach, 4);
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(&terrain);
    assert!(
        !crate::sim::movement::infantry_entry::adjust_height_and_list(
            &cells,
            target,
            0,
            Some(approach),
            &mut 4,
            &mut false,
        ),
        "the old ground + 4 height cannot enter the nine-level deck"
    );
    terrain.write_native_cell_level(approach, 9);
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(&terrain);
    let (mut height, mut on_bridge) = (9, false);
    assert!(
        crate::sim::movement::infantry_entry::adjust_height_and_list(
            &cells,
            target,
            0,
            None,
            &mut height,
            &mut on_bridge,
        )
    );
    assert!(on_bridge);
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_on_bridge(true);
    sim.track_place(
        1,
        DriveCoord::cell(10, 9, 0),
        (10, 10),
        true,
        None,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut |_, _, _| {},
        &mut crate::sim::world::FrameEffects::default(),
    );
    let tank = sim.substrate.entities.get(1).unwrap();
    assert!(tank.on_bridge());
    assert_eq!(position_world_coord(&tank.position).z, 936);
    assert_eq!(
        sim.resolved_terrain
            .as_ref()
            .unwrap()
            .cell(10, 9)
            .unwrap()
            .level,
        0
    );
}

#[test]
fn a_terminal_point_over_a_dip_stores_the_decks_level() {
    use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};

    let (mut sim, _, _) = fixture(TrackFamily::Drive, 0);

    let mut terrain = test_grid(32, 32, |x, y| {
        let mut cell = test_flat_cell(x, y);
        cell.level = if (x, y) == (10, 9) { 0 } else { 5 };
        cell
    });
    terrain.apply_runtime_bridge_mark_stamp(
        BridgeFlagStamp::new((10, 8), 0, true),
        BridgeStampFamily::Nesw,
    );
    assert_eq!(terrain.corrected_high_bridge_deck_level((10, 9)), Some(9));
    *sim.path_grid = Some(std::sync::Arc::new(
        crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain),
    ));
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_on_bridge(true);
    sim.track_place(
        1,
        DriveCoord::cell(10, 9, 0),
        (10, 10),
        true,
        None,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut |_, _, _| {},
        &mut crate::sim::world::FrameEffects::default(),
    );
    let tank = sim.substrate.entities.get(1).unwrap();
    assert!(tank.on_bridge());
    assert_eq!(tank.position.z(), 9);
}

#[test]
fn bridge_placement_retains_selected_cell_but_reads_fresh_world_attributes() {
    let (mut sim, _, _) = fixture(TrackFamily::Drive, 0);
    if sim.path_grid.is_none() {
        *sim.path_grid = Some(std::sync::Arc::new(crate::sim::pathfinding::PathGrid::new(
            32, 32,
        )));
    }
    sim.track_place(
        1,
        DriveCoord::cell(10, 9, 0),
        (10, 10),
        false,
        None,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut |sim, id, event| {
            if event == TrackWorldEvent::SetCoords {

                let mut grid = crate::sim::pathfinding::PathGrid::new(32, 32);
                grid.set_cell_for_test(10, 10, 4, false, false);
                grid.set_cell_for_test(10, 9, 0, true, false);
                *sim.path_grid = Some(std::sync::Arc::new(grid));
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .position
                    .set_rx_for_test(20);
            }
        },
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(sim.substrate.entities.get(1).unwrap().on_bridge());
}

#[test]
fn ordinary_foot_limbo_releases_live_head_and_handoff_for_both_families() {
    use crate::sim::lifecycle_request::{LifecycleRequest, UninitReason};
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, _, _) = fixture(family, 0);
        let loco = sim
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        let mut state = loco.track_progress(family).unwrap();
        state.set_turn_index(1);
        assert!(loco.store_track_progress(family, state));
        crate::sim::world::Simulation::track_apply_occupation(
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            1,
            family,
            true,
            crate::rules::ruleset::RuleSet::empty_for_test().ares_form(),
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        let (handoff, head) = super::super::at_coord::AtCoordQuery::from_state(
            if family == TrackFamily::Drive {
                crate::rules::locomotor_type::LocomotorKind::Drive
            } else {
                crate::rules::locomotor_type::LocomotorKind::Ship
            },
            position_world_coord(&entity.position),
            Some(head(entity, family)),
            super::super::at_coord::AtCoordTrack {
                turn_index: 1,
                cursor: 0,
                reversed: false,
            },
        )
        .unwrap()
        .cells();
        let head = (head.0 as u16, head.1 as u16);
        let handoff = handoff.map(|cell| (cell.0 as u16, cell.1 as u16)).unwrap();
        assert_ne!(head, (10, 10));
        assert_ne!(head, handoff);
        for cell in [head, handoff] {
            assert_eq!(
                sim.substrate
                    .raw_cell_occupation
                    .ground_bits(cell.0, cell.1)
                    & 0x20,
                0x20
            );
        }
        sim.apply_lifecycle_request(
            LifecycleRequest::Uninit {
                stable_id: 1,
                reason: UninitReason::Crush,
            },
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_bits(head.0, head.1)
                & 0x20,
            0
        );
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_bits(handoff.0, handoff.1)
                & 0x20,
            0
        );
    }
}

#[test]
fn repeated_foot_limbo_does_not_clear_a_new_raw_head_claim() {
    use crate::sim::lifecycle_request::{LifecycleRequest, UninitReason};
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        let (mut sim, _, _) = fixture(family, 0);
        let loco = sim
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        let mut state = loco.track_progress(family).unwrap();
        state.set_turn_index(1);
        assert!(loco.store_track_progress(family, state));
        let supplied = head(sim.substrate.entities.get(1).unwrap(), family);
        crate::sim::world::Simulation::track_apply_occupation(
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            1,
            family,
            true,
            crate::rules::ruleset::RuleSet::empty_for_test().ares_form(),
        );
        sim.techno_limbo(1);
        assert!(sim.substrate.entities.get(1).unwrap().lifecycle.in_limbo());
        let at = cell(supplied);
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(at.0, at.1) & 0x20,
            0
        );

        crate::sim::world::Simulation::track_raw_mark_at(
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            1,
            supplied,
            true,
            crate::rules::ruleset::RuleSet::empty_for_test().ares_form(),
        );
        sim.apply_lifecycle_request(
            LifecycleRequest::Uninit {
                stable_id: 1,
                reason: UninitReason::Crush,
            },
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(at.0, at.1) & 0x20,
            0x20
        );
    }
}

#[test]
fn terminal_retires_the_head_before_callback_and_keeps_a_new_order() {
    use crate::sim::components::NavTargetRef;
    for retarget in [false, true] {
        let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 15);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        {
            let mut progress = entity
                .locomotor
                .as_mut()
                .unwrap()
                .track_progress(crate::sim::movement::track_process::TrackFamily::Drive)
                .unwrap();
            progress.set_cursor(super::super::drive_track::raw_track_points(1).len() as i32);
            assert!(entity.locomotor.as_mut().unwrap().store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Drive,
                progress
            ));
        };

        sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
            if event == TrackWorldEvent::PerCell {
                let entity = sim.substrate.entities.get_mut(id).unwrap();
                assert!(crate::sim::movement::track_head::committed_track_head(entity).is_none());
                if retarget {
                    entity
                        .navigation
                        .set_nav_com_for_test(Some(NavTargetRef::cell(12, 9)));

                    entity.navigation.set_path_replay_for_test(
                        crate::sim::movement::fixture_path_replay(&[(10, 9), (11, 9), (12, 9)]),
                    );
                }
            }
        });
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(entity.navigation.nav_com().is_some(), retarget);
        assert_eq!(
            entity
                .navigation
                .path_replay()
                .remaining_directions()
                .is_empty(),
            !retarget
        );
        assert!(!entity.navigation.pending_destination_setter());
    }
}

#[test]
fn per_cell_promotes_queued_mission_before_tail_without_dispatching_handler() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::miner::{Miner, MinerConfig, MinerKind};
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=500\nSpeed=6\n",
    ))
    .unwrap();
    for unload_active in [false, true] {
        let (mut sim, _, _) = fixture(TrackFamily::Drive, 8);
        sim.session.set_binary_frame_for_test(57);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        assert!(entity.locomotor.as_mut().unwrap().store_track_head(
            crate::sim::movement::track_process::TrackFamily::Drive,
            None
        ));
        let mut miner = Miner::new(MinerKind::War, &MinerConfig::default(), 0);
        miner.set_unload_active_for_test(unload_active);
        entity.install_miner(Box::new(miner));
        entity.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Move),
            suspended: MissionId::NONE,
            queued: MissionId::from_known(MissionType::Unload),
            movement_bypass_latch: 0,
            handler_state: 4,
            mission_start_frame: 3,
            ai_counter: 11,
            dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
        });
        sim.unit_per_cell_process(
            1,
            super::super::PerCellReason::Arrival,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let mission = sim.substrate.entities.get(1).unwrap().mission.clone();
        if unload_active {
            assert_eq!(mission.current().known(), Some(MissionType::Move));
            assert_eq!(mission.queued().known(), Some(MissionType::Unload));
            assert_eq!(mission.handler_state(), 4);
            assert_eq!(mission.ai_counter(), 11);
        } else {
            assert_eq!(mission.current().known(), Some(MissionType::Unload));
            assert_eq!(mission.queued(), MissionId::NONE);
            assert_eq!(mission.handler_state(), 0);
            assert_eq!(mission.ai_counter(), 0);
            assert_eq!(mission.mission_start_frame(), 57);
        }
    }
}

fn factory_per_cell_fixture(
    tethered: bool,
    producer_on_bridge: bool,
    unit_reader_lines: &str,
) -> (Simulation, RuleSet) {
    per_cell_partner_fixture(
        tethered,
        producer_on_bridge,
        unit_reader_lines,
        "GAWEAP",
        "WeaponsFactory=yes",
    )
}

fn per_cell_partner_fixture(
    tethered: bool,
    producer_on_bridge: bool,
    unit_reader_lines: &str,
    partner: &str,
    partner_lines: &str,
) -> (Simulation, RuleSet) {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
    use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse, transmit};

    let (mut sim, _, _) = fixture(TrackFamily::Drive, 0);
    sim.session.set_binary_frame_for_test(57);
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n{unit_reader_lines}\n\
         [BuildingTypes]\n0={partner}\n[{partner}]\n{partner_lines}\n",
    )))
    .unwrap();
    let type_ref = sim.intern("MTNK");
    let owner = sim.intern("Americans");
    let guard = MissionTestFixture {
        current: MissionId::from_known(MissionType::Guard),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 4,
        mission_start_frame: 3,
        ai_counter: 11,
        dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
    };
    sim.substrate.entities.change_owner(1, owner);
    let unit = sim.substrate.entities.get_mut(1).unwrap();
    unit.set_type_ref_for_test(type_ref);
    unit.mission.apply_test_fixture(guard);
    assert!(unit.locomotor.as_mut().unwrap().store_track_head(
        crate::sim::movement::track_process::TrackFamily::Drive,
        None
    ));
    assert!(unit.locomotor.as_mut().unwrap().store_track_valid(
        crate::sim::movement::track_process::TrackFamily::Drive,
        false
    ));
    sim.houses
        .insert_for_test(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let mut producer = GameEntity::test_default_of_category(
        2,
        partner,
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    producer.set_type_ref_for_test(sim.intern(partner));
    producer.set_owner_for_test(owner);
    producer
        .seldom
        .type_facts
        .set_foundation_for_test("1x1".into());
    producer.set_on_bridge(producer_on_bridge);
    producer.lifecycle.set_object_alive_for_test(true);
    producer.lifecycle.set_in_limbo_for_test(false);
    producer.lifecycle.set_cell_marked_for_test(true);
    producer.mission.apply_test_fixture(guard);
    sim.substrate.entities.insert(producer);
    *sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::Hello,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        RadioResponse::Roger
    );
    if tethered {
        assert_eq!(
            transmit(
                &mut sim,
                1,
                2,
                RadioMessage::Tether,
                RadioPayload::default(),
                &rules,
                &mut crate::sim::world::FrameEffects::default()
            ),
            RadioResponse::Roger
        );
    }
    crate::sim::radio::take_transmit_log();

    (sim, rules)
}

#[test]
fn per_cell_factory_clearance_precedes_ready_and_preserves_foot_stop_scope() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    let (mut sim, rules) = factory_per_cell_fixture(true, false, "");
    let unit = sim.substrate.entities.get_mut(1).unwrap();
    unit.navigation
        .set_nav_com_aux_for_test(Some(NavTargetRef::cell(11, 10)));
    unit.navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::cell(12, 10)));
    unit.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Guard),
        suspended: MissionId::NONE,
        queued: MissionId::from_known(MissionType::Unload),
        movement_bypass_latch: 0,
        handler_state: 4,
        mission_start_frame: 3,
        ai_counter: 11,
        dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
    });
    let position = unit.position;
    let drive = serde_json::to_value(
        unit.locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .cloned(),
    )
    .unwrap();
    let path_runtime = unit.navigation.path_runtime().clone();
    let producer_mission = sim.substrate.entities.get(2).unwrap().mission.clone();
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert_eq!(
        sim.substrate
            .occupancy
            .first_building_on_layer(10, 10, MovementLayer::Ground),
        Some(2)
    );
    sim.per_cell_process(
        1,
        super::super::PerCellReason::Arrival,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    let sends: Vec<_> = crate::sim::radio::take_transmit_log()
        .into_iter()
        .map(|send| (send.sender_sid, send.msg, send.target_sid, send.reply))
        .collect();
    assert_eq!(
        sends,
        vec![
            (1, 8, 2, Some(23)),
            (2, 25, 1, Some(1)),
            (1, 25, 2, Some(1)),
            (2, 25, 1, Some(0)),
            (2, 3, 1, Some(1)),
        ]
    );
    for id in [1, 2] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.radio_contacts.slot(0), None);
        assert_eq!(entity.seldom.tether.partner(), None);
    }
    let unit = sim.substrate.entities.get(1).unwrap();
    assert_eq!(unit.mission.current().known(), Some(MissionType::Unload));
    assert_eq!(unit.mission.queued(), MissionId::NONE);
    assert_eq!(unit.mission.handler_state(), 0);
    assert_eq!(unit.mission.ai_counter(), 0);
    assert_eq!(
        serde_json::to_value(unit.position).unwrap(),
        serde_json::to_value(position).unwrap()
    );
    assert_eq!(
        serde_json::to_value(
            unit.locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .cloned()
        )
        .unwrap(),
        drive
    );
    assert_eq!(*unit.navigation.path_runtime(), path_runtime);
    assert_eq!(unit.navigation.nav_com(), None);
    assert_eq!(unit.navigation.nav_com_aux(), None);
    assert_eq!(
        unit.navigation.suspended_nav_com(),
        Some(NavTargetRef::cell(12, 10))
    );
    assert_eq!(
        sim.substrate.entities.get(2).unwrap().mission,
        producer_mission
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

#[test]
fn per_cell_factory_clearance_keeps_reason_mission_rtti_and_ground_building_gates() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};
    use crate::sim::movement::PerCellReason;

    let cases = [
        (
            "turn",
            PerCellReason::TurnComplete,
            true,
            false,
            5,
            -1,
            None,
            false,
        ),
        (
            "untethered",
            PerCellReason::Arrival,
            false,
            false,
            5,
            -1,
            None,
            false,
        ),
        (
            "effective_unload",
            PerCellReason::Arrival,
            true,
            false,
            -1,
            16,
            None,
            false,
        ),
        (
            "enter_null",
            PerCellReason::Arrival,
            true,
            false,
            -1,
            7,
            None,
            false,
        ),
        (
            "enter_cell",
            PerCellReason::Arrival,
            true,
            false,
            7,
            -1,
            Some(NavTargetRef::cell(10, 10)),
            false,
        ),
        (
            "enter_contact",
            PerCellReason::Arrival,
            true,
            true,
            7,
            -1,
            Some(NavTargetRef::object(2)),
            false,
        ),
        (
            "current_cell",
            PerCellReason::Arrival,
            true,
            false,
            5,
            -1,
            Some(NavTargetRef::cell(10, 10)),
            true,
        ),
        (
            "ground_building",
            PerCellReason::Arrival,
            true,
            false,
            5,
            -1,
            Some(NavTargetRef::cell(11, 10)),
            false,
        ),
        (
            "deck_building",
            PerCellReason::Arrival,
            true,
            true,
            5,
            -1,
            Some(NavTargetRef::cell(11, 10)),
            true,
        ),
        (
            "current_over_queued_enter",
            PerCellReason::Arrival,
            true,
            false,
            5,
            7,
            None,
            true,
        ),
    ];
    for (name, reason, tethered, deck, current, queued, nav_com, sends_clearance) in cases {
        let (mut sim, rules) = factory_per_cell_fixture(tethered, deck, "");
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        unit.navigation.set_nav_com_for_test(nav_com);
        unit.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(current),
            suspended: MissionId::NONE,
            queued: MissionId::from_raw(queued),
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        sim.per_cell_process(
            1,
            reason,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let sends = crate::sim::radio::take_transmit_log();

        let object_dock = name == "enter_contact";
        assert_eq!(
            sends.first().map(|send| send.msg),
            if object_dock {
                Some(21)
            } else {
                sends_clearance.then_some(8)
            },
            "{name}"
        );
        if object_dock {
            assert!(sends.iter().all(|send| send.msg != 8));
            assert!(
                !sim.substrate
                    .entities
                    .get(1)
                    .unwrap()
                    .locomotor
                    .as_ref()
                    .unwrap()
                    .is_powered()
            );
        }
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .radio_contacts
                .slot(0),
            (!sends_clearance).then_some(2),
            "{name}"
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(2)
                .unwrap()
                .seldom
                .radio_contacts
                .slot(0),
            (!sends_clearance).then_some(1),
            "{name}"
        );
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng,
            "{name}"
        );
    }

    for category in [
        EntityCategory::Unit,
        EntityCategory::Aircraft,
        EntityCategory::Structure,
        EntityCategory::Infantry,
    ] {
        let (mut sim, rules) = factory_per_cell_fixture(true, true, "");
        let target = GameEntity::test_default_of_category(3, "MTNK", "Americans", 12, 10, category);
        sim.substrate.entities.insert(target);
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        unit.navigation
            .set_nav_com_for_test(Some(NavTargetRef::Object { id: 3 }));
        unit.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(7),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        sim.per_cell_process(
            1,
            PerCellReason::Arrival,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let sends = crate::sim::radio::take_transmit_log();
        assert_eq!(sends.first().map(|send| send.msg), Some(8), "{category:?}");
    }
}

#[test]
fn per_cell_factory_clearance_starts_a_slave_miners_hunt() {
    use crate::sim::combat::TargetKind;
    use crate::sim::slave_manager::{ManagerState, SlaveManager};

    let (mut sim, rules) = factory_per_cell_fixture(true, false, "");
    let slave_type = sim.intern("SLAV");
    let unit = sim.substrate.entities.get_mut(1).unwrap();
    unit.set_archive_target(Some(TargetKind::Cell(12, 10)));
    unit.install_slave_manager(Box::new(SlaveManager::new(slave_type, [None; 0], 0, 0, 0)));
    sim.per_cell_process(
        1,
        super::super::PerCellReason::Arrival,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        crate::sim::radio::take_transmit_log()
            .first()
            .map(|send| send.msg),
        Some(8)
    );
    let unit = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        unit.slave_manager().unwrap().state(),
        ManagerState::Scanning
    );
    assert_eq!(unit.navigation.nav_com(), None, "no archive destination");
}

fn computer_product_at_factory_exit() -> (Simulation, RuleSet) {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    let (mut sim, rules) = factory_per_cell_fixture(true, false, "");
    let owner = sim.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 0, 10);
    house.set_base_center_for_test(Some((20, 20)));
    sim.houses.insert_for_test(house);
    let producer = sim.substrate.entities.get_mut(2).unwrap();
    producer
        .seldom
        .type_facts
        .set_foundation_for_test("5x3".into());
    producer.position.put_location(DriveCoord::cell(6, 9, 0));
    *sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
    let unit = sim.substrate.entities.get_mut(1).unwrap();
    unit.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Move),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 4,
        mission_start_frame: 3,
        ai_counter: 11,
        dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
    });
    unit.set_archive_target(Some(crate::sim::combat::TargetKind::Cell(12, 10)));
    (sim, rules)
}

#[test]
fn per_cell_factory_clearance_sends_a_computer_unit_to_its_post() {
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::{MissionId, MissionType};

    let world = || {
        let (mut sim, rules) = computer_product_at_factory_exit();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        (sim, rules)
    };
    let (mut twin, _) = world();
    let owner = twin.substrate.entities.get(1).unwrap().owner();
    let post = house_return_cell(
        twin.playfield_bounds(),
        twin.playfield_size_height(),
        &twin.substrate.occupancy,
        &twin.substrate.raw_cell_occupation,
        &twin.substrate.entities,
        &twin.terrain_objects,
        &mut twin.scenario_rng,
        &twin.houses,
        twin.zone_grid.as_ref(),
        twin.path_grid.as_deref(),
        twin.resolved_terrain.as_ref(),
        twin.overlay_grid.as_ref(),
        twin.session.binary_frame(),
        owner,
        1,
    )
    .expect("a post near the base");
    let (mut sim, rules) = world();
    sim.per_cell_process(
        1,
        super::super::PerCellReason::Arrival,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        crate::sim::radio::take_transmit_log()
            .first()
            .map(|send| (send.msg, send.reply)),
        Some((8, Some(23)))
    );
    let unit = sim.substrate.entities.get(1).unwrap();
    assert_eq!(unit.mission.current().known(), Some(MissionType::AreaGuard));
    assert_eq!(unit.mission.queued(), MissionId::NONE);
    assert_eq!(unit.mission.mission_start_frame(), 57);
    assert_eq!(unit.mission.handler_state(), 0);
    assert_eq!(
        unit.navigation.nav_com(),
        Some(NavTargetRef::cell(post.0, post.1))
    );
    assert_eq!(
        unit.archive_target(),
        Some(TargetKind::Cell(post.0, post.1))
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng_state(&twin.scenario_rng, &twin.main_rng, &twin.mapgen_rng),
        "House500200's draws only"
    );
}

#[test]
fn per_cell_factory_clearance_without_a_post_clears_the_archive() {
    use crate::sim::components::NavTargetRef;

    let (mut sim, rules) = computer_product_at_factory_exit();
    let mission = sim.substrate.entities.get(1).unwrap().mission.clone();
    sim.per_cell_process(
        1,
        super::super::PerCellReason::Arrival,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        crate::sim::radio::take_transmit_log()
            .first()
            .map(|send| send.msg),
        Some(8)
    );
    let unit = sim.substrate.entities.get(1).unwrap();
    assert_eq!(unit.archive_target(), None);
    assert_ne!(
        unit.navigation.nav_com(),
        Some(NavTargetRef::cell(12, 10)),
        "no archive destination"
    );
    assert_eq!(unit.mission, mission);
}

#[test]
fn per_cell_factory_clearance_reads_unit_archive_through_the_shared_setter() {
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;

    let (mut sim, rules) = factory_per_cell_fixture(true, false, "");
    let unit = sim.substrate.entities.get_mut(1).unwrap();
    unit.set_archive_target(Some(TargetKind::Cell(12, 10)));
    let mission = unit.mission.clone();
    let position = unit.position;
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    sim.per_cell_process(
        1,
        super::super::PerCellReason::Arrival,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_eq!(
        crate::sim::radio::take_transmit_log()
            .first()
            .map(|send| send.msg),
        Some(8)
    );
    let unit = sim.substrate.entities.get(1).unwrap();
    assert_eq!(unit.navigation.nav_com(), Some(NavTargetRef::cell(12, 10)));
    assert_eq!(
        unit.locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination(),
        Some(DriveCoord::cell(12, 10, 0))
    );
    assert_eq!(unit.archive_target(), Some(TargetKind::Cell(12, 10)));
    assert_eq!(
        unit.mission, mission,
        "this native arm does not queue or enter idle"
    );
    assert_eq!(
        serde_json::to_value(unit.position).unwrap(),
        serde_json::to_value(position).unwrap(),
        "SetDestination does not execute a movement turn"
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

#[test]
fn per_cell_factory_harvester_queue_uses_live_readiness_and_preserves_miner_state() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::miner::{Miner, MinerConfig, MinerKind};
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    for (key, reader_line) in [("Harvester", "Harvester=yes"), ("Weeder", "Weeder=true")] {
        for middle_row_underneath in [false, true] {
            let (mut sim, rules) = factory_per_cell_fixture(true, false, reader_line);
            let object = rules.object("MTNK").unwrap();
            assert_eq!(
                (object.harvester, object.weeder),
                (key == "Harvester", key == "Weeder")
            );
            if middle_row_underneath {
                let producer = sim.substrate.entities.get_mut(2).unwrap();
                producer
                    .seldom
                    .type_facts
                    .set_foundation_for_test("1x2".into());
                producer.position.put_location(DriveCoord::cell(10, 9, 0));
                *sim.substrate.occupancy =
                    crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
            }
            let unit = sim.substrate.entities.get_mut(1).unwrap();
            unit.install_miner(Box::new(Miner::new(
                MinerKind::War,
                &MinerConfig::default(),
                0,
            )));
            unit.navigation
                .set_nav_com_aux_for_test(Some(NavTargetRef::cell(13, 10)));
            unit.mission.apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Guard),
                suspended: MissionId::NONE,
                queued: MissionId::from_known(MissionType::Move),
                movement_bypass_latch: 0,
                handler_state: 4,
                mission_start_frame: 3,
                ai_counter: 11,
                dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
            });
            let miner = serde_json::to_value(unit.miner()).unwrap();
            let lifecycle = unit.lifecycle;
            let position = unit.position;
            let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
            sim.per_cell_process(
                1,
                super::super::PerCellReason::Arrival,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
            let sends = crate::sim::radio::take_transmit_log();
            assert_eq!(
                sends.first().map(|send| (send.msg, send.reply)),
                Some((8, Some(23)))
            );
            let unit = sim.substrate.entities.get(1).unwrap();
            if middle_row_underneath {
                assert_eq!(unit.mission.current().known(), Some(MissionType::Guard));
                assert_eq!(unit.mission.queued().known(), Some(MissionType::Harvest));
                assert_eq!(unit.mission.handler_state(), 4);
            } else {
                assert_eq!(unit.mission.current().known(), Some(MissionType::Harvest));
                assert_eq!(unit.mission.queued(), MissionId::NONE);
                assert_eq!(unit.mission.handler_state(), 0);
                assert_eq!(unit.mission.mission_start_frame(), 57);
            }
            assert_eq!(serde_json::to_value(unit.miner()).unwrap(), miner);
            assert_eq!(unit.lifecycle, lifecycle);
            assert_eq!(
                serde_json::to_value(unit.position).unwrap(),
                serde_json::to_value(position).unwrap()
            );
            assert_eq!(unit.navigation.nav_com(), None);
            assert_eq!(
                unit.navigation.nav_com_aux(),
                Some(NavTargetRef::cell(13, 10))
            );
            for id in [1, 2] {
                let entity = sim.substrate.entities.get(id).unwrap();
                assert_eq!(entity.seldom.radio_contacts.slot(0), None);
                assert_eq!(entity.seldom.tether.partner(), None);
            }
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng,
                "{key}, middle_row={middle_row_underneath}"
            );
        }
    }
}

#[test]
fn idle_receiver_cancels_burst_through_the_shared_target_setter() {
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    for family in [TrackFamily::Drive, TrackFamily::Ship] {
        for has_destination in [false, true] {
            let (mut sim, _, _) = fixture(family, 0);
            let entity = sim.substrate.entities.get_mut(1).unwrap();
            entity
                .attack_target
                .set_for_test(Some(TargetKind::Cell(12, 10)));
            entity
                .passive_scan
                .set_passively_acquired_target_for_test(true);
            entity.seldom.weapon_burst.complete_shot(2);
            entity
                .navigation
                .set_nav_com_for_test(has_destination.then(|| NavTargetRef::cell(12, 10)));
            let rules = crate::rules::ruleset::RuleSet::empty_for_test();
            sim.unit_enter_idle_mode(
                1,
                rules,
                false,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let entity = sim.substrate.entities.get(1).unwrap();

            assert_eq!(
                entity.seldom.weapon_burst.index(),
                i32::from(has_destination || rules.ares_form())
            );
            assert_eq!(entity.passive_scan.acquired(), has_destination);
            assert_eq!(
                entity.attack_target.target(),
                has_destination.then_some(TargetKind::Cell(12, 10)),
            );
            assert_eq!(
                entity.mission.queued(),
                MissionId::from_known(if has_destination {
                    MissionType::Move
                } else {
                    MissionType::Guard
                }),
            );
        }
    }
}

fn idle_base_fixture(category: EntityCategory) -> Simulation {
    let mut sim = Simulation::with_seed(0x6B3);
    let type_id = match category {
        EntityCategory::Unit => "MTNK",
        EntityCategory::Infantry => "E1",
        EntityCategory::Aircraft => "ORCA",
        _ => panic!("the idle base fixture supplies only Foot categories"),
    };
    let mut actor = GameEntity::test_default_of_category(1, type_id, "Americans", 10, 10, category);
    *sim.interner = crate::sim::intern::test_interner();

    actor.locomotor = None;
    actor.lifecycle.set_object_alive_for_test(true);
    actor.lifecycle.set_in_limbo_for_test(false);
    actor.lifecycle.set_cell_marked_for_test(false);
    sim.substrate.entities.insert(actor);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 2);
    sim
}

#[test]
fn inherited_foot_idle_latch_roundtrips_and_hashes_for_every_foot_category() {
    use crate::sim::snapshot::GameSnapshot;
    for category in [
        EntityCategory::Unit,
        EntityCategory::Infantry,
        EntityCategory::Aircraft,
    ] {
        let mut sim = idle_base_fixture(category);

        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let clear_hash = sim.state_hash();
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .mission_leaf
                .foot_idle_entry_latch(),
            0
        );
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .mission_leaf
            .set_foot_idle_entry_latch(1);
        let entered_hash = sim.state_hash();
        assert_ne!(
            entered_hash, clear_hash,
            "inherited6B3 category {category:?}"
        );
        let bytes = GameSnapshot::save(&sim, 0, 0, "foot-idle-entry-latch", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        let actor = restored.substrate.entities.get(1).unwrap();
        assert_eq!(actor.category(), category);
        assert_eq!(actor.mission_leaf.foot_idle_entry_latch(), 1);
        assert_eq!(restored.state_hash(), entered_hash);
        let rng = rng_state(
            &restored.scenario_rng,
            &restored.main_rng,
            &restored.mapgen_rng,
        );
        assert!(!restored.foot_enter_idle_base(
            1,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert_eq!(
            rng_state(
                &restored.scenario_rng,
                &restored.main_rng,
                &restored.mapgen_rng
            ),
            rng
        );
        assert_eq!(restored.state_hash(), entered_hash);
        restored
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .mission_leaf
            .set_foot_idle_entry_latch(0);
        assert_eq!(
            restored.state_hash(),
            clear_hash,
            "only inherited6B3 changed"
        );
    }
}

#[test]
fn per_cell_factory_clearance_scatters_a_harvester_off_the_factory() {
    use crate::sim::components::NavTargetRef;

    for case in ["idle", "listed", "nav_queue"] {
        let (mut sim, rules) = factory_per_cell_fixture(true, false, "Harvester=yes");
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let producer = sim.substrate.entities.get_mut(2).unwrap();
        producer
            .seldom
            .type_facts
            .set_foundation_for_test("5x3".into());
        producer.position.put_location(DriveCoord::cell(6, 9, 0));
        *sim.substrate.occupancy =
            crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
        let order = NavTargetRef::cell(14, 14);
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        unit.navigation.set_nav_com_for_test(None);
        if case == "listed" {
            unit.navigation.set_nav_list_for_test(vec![order], false);
        }
        if case == "nav_queue" {
            unit.navigation.push_nav_queue_for_test(order);
        }
        sim.per_cell_process(
            1,
            super::super::PerCellReason::Arrival,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        assert_eq!(
            crate::sim::radio::take_transmit_log()
                .first()
                .map(|send| (send.msg, send.reply)),
            Some((8, Some(23))),
            "{case}"
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            unit.navigation.nav_com().is_some(),
            case == "idle",
            "{case}"
        );
        assert_eq!(
            unit.navigation.nav_list().len(),
            usize::from(case == "listed")
        );
        assert_eq!(
            unit.navigation.nav_queue().len(),
            usize::from(case == "nav_queue")
        );
    }
}

#[test]
fn per_cell_refinery_clearance_returns_a_tethered_harvester_to_its_ore() {
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::MissionType;

    for archive in [Some(TargetKind::Cell(14, 14)), None] {
        let (mut sim, rules) =
            per_cell_partner_fixture(true, false, "Harvester=yes", "GAREFN", "Refinery=yes");
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let refinery = sim.substrate.entities.get_mut(2).unwrap();
        refinery.position.put_location(DriveCoord::cell(12, 12, 0));
        *sim.substrate.occupancy =
            crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        unit.navigation.set_nav_com_for_test(None);
        unit.set_archive_target(archive);
        sim.per_cell_process(
            1,
            super::super::PerCellReason::Arrival,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        assert_eq!(
            crate::sim::radio::take_transmit_log()
                .first()
                .map(|send| (send.msg, send.reply)),
            Some((8, Some(1)))
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.seldom.tether.partner(), None);
        assert_eq!(unit.archive_target(), None);
        if archive.is_some() {
            assert_eq!(unit.mission.current().known(), Some(MissionType::Harvest));
            assert_eq!(unit.navigation.nav_com(), Some(NavTargetRef::cell(14, 14)));
        } else {
            assert_eq!(unit.mission.current().known(), Some(MissionType::Guard));
            assert!(unit.navigation.nav_com().is_some(), "the arm scatters it");
        }
    }
}

#[test]
fn per_cell_end_handles_a_unit_its_own_cell_refuses() {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
    use crate::sim::radio::{RadioMessage, RadioPayload, transmit};

    for (contact, mission) in [
        (true, MissionType::Guard),
        (false, MissionType::Guard),
        (false, MissionType::Enter),
    ] {
        let (mut sim, rules) = per_cell_partner_fixture(
            false,
            false,
            "",
            "GAPOWR",
            "NumberImpassableRows=0\n[CombatDamage]\nC4Warhead=Super\n[Warheads]\n\
             0=Super\n[Super]\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%",
        );
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        if !contact {
            transmit(
                &mut sim,
                1,
                2,
                RadioMessage::Break,
                RadioPayload::default(),
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            );
            crate::sim::radio::take_transmit_log();
        }
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        let strength = unit.health.current();
        unit.navigation.set_nav_com_for_test(None);
        unit.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(mission),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 4,
            mission_start_frame: 3,
            ai_counter: 11,
            dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
        });
        sim.per_cell_process(
            1,
            super::super::PerCellReason::Arrival,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();

        let blown_up = !contact && mission == MissionType::Guard;
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            unit.health.current(),
            if blown_up { 0 } else { strength },
            "{contact} {mission:?}"
        );
        assert_eq!(
            sim.combat_light_requests.as_slice().len(),
            usize::from(blown_up),
            "{contact} {mission:?}: Flash at 0x0073AF8B"
        );
        assert_eq!(
            unit.navigation.nav_com().is_some(),
            !contact && mission == MissionType::Enter,
            "{contact} {mission:?}: Scatter at 0x0073AFCE"
        );
    }
}

fn retail_unit_on_move(
    type_name: &str,
    human: bool,
    iq: i32,
) -> Option<(Simulation, RuleSet, u64)> {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, human, 0, 10);
    house.set_current_iq_for_test(iq);
    sim.houses.register(house);
    let id = sim
        .spawn_object(type_name, "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission
        .apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Move),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
    Some((sim, rules, id))
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn the_unit_guard_pick_follows_house_iq_team_and_type() {
    use crate::sim::mission::MissionType;

    let Some((_, rules, _)) = retail_unit_on_move("MTNK", true, 0) else {
        return;
    };
    assert!(rules.object("DRON").unwrap().default_to_guard_area);
    assert!(!rules.object("MTNK").unwrap().default_to_guard_area);
    let low = rules.general.iq_guard_area - 1;
    let skirmish = rules.general.max_iq_levels;
    let (guard, area_guard) = (Some(MissionType::Guard), Some(MissionType::AreaGuard));
    for (type_name, human, iq, link, expected) in [
        ("MTNK", true, 0, "", guard),
        ("MTNK", true, skirmish, "", area_guard),
        ("MTNK", false, low, "", guard),
        ("MTNK", false, skirmish, "", area_guard),
        ("MTNK", false, skirmish, "team", guard),
        ("MTNK", false, skirmish, "slave", guard),
        ("MTNK", false, skirmish, "slave_manager", guard),
        ("MTNK", false, skirmish, "bunker", guard),
        ("DRON", true, 0, "", area_guard),
        ("DRON", true, 0, "team", guard),
    ] {
        let (mut sim, rules, id) = retail_unit_on_move(type_name, human, iq).unwrap();
        let slave_type = sim.intern("SLAV");
        let unit = sim.substrate.entities.get(id).unwrap();
        let object = rules.object(type_name).unwrap();
        assert!(crate::sim::combat::combat_weapon::is_armed(
            unit,
            object,
            &sim.substrate.entities,
            &rules,
            &sim.interner
        ));
        let unit = sim.substrate.entities.get_mut(id).unwrap();
        match link {
            "slave" => {
                *unit.seldom.slave =
                    crate::sim::slave_manager::SlaveLink::for_test(Some(id + 1), vec![]);
            }
            "slave_manager" => {
                unit.install_slave_manager(Box::new(crate::sim::slave_manager::SlaveManager::new(
                    slave_type,
                    [],
                    0,
                    0,
                    0,
                )));
            }
            "bunker" => unit.bunker.set_bunker_link_for_test(
                crate::sim::docking::bunker_link::BunkerLink::Installed(id + 1),
            ),
            "team" => {
                crate::sim::team_script_vm::join_team_for_test(
                    &sim.substrate.entities,
                    &mut sim.interner,
                    &mut sim.team_script_vm,
                    &[id],
                    false,
                    false,
                );
            }
            _ => {}
        }
        sim.unit_enter_idle_mode(
            id,
            &rules,
            false,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .mission
                .queued()
                .known(),
            expected,
            "{type_name}: human {human}, IQ {iq}, link {link:?}"
        );
    }
}

#[test]
fn a_unit_at_rest_on_a_cell_centre_breaks_its_radio_link() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    for case in ["centre", "off_centre", "raised", "nav_com", "guard"] {
        let Some((mut sim, rules, id)) = retail_unit_on_move("MTNK", true, 0) else {
            return;
        };
        let factory = sim
            .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
            .unwrap();
        let unit = sim.substrate.entities.get_mut(id).unwrap();
        unit.seldom.radio_contacts.insert(factory);
        if case == "off_centre" || case == "raised" {
            unit.position.put_location(DriveCoord {
                x: 10 * 256 + if case == "raised" { 128 } else { 129 },
                y: 10 * 256 + 128,
                z: if case == "raised" { 104 } else { 0 },
            });
        }
        if case == "guard" {
            unit.mission.apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Guard),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        }
        if case == "nav_com" {
            unit.navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(14, 14)));
        }
        crate::sim::radio::take_transmit_log();
        sim.unit_enter_idle_mode(
            id,
            &rules,
            false,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let over_out = crate::sim::radio::take_transmit_log()
            .iter()
            .any(|send| send.sender_sid == id && send.target_sid == factory && send.msg == 3);
        assert_eq!(over_out, case == "centre", "{case}");
    }
}

#[test]
fn a_mission_only_transport_with_passengers_selects_unload() {
    use crate::sim::mission::MissionType;

    for case in ["loaded", "empty", "commanded", "teamed"] {
        let Some((mut sim, rules, id)) = retail_unit_on_move("SAPC", true, 0) else {
            return;
        };
        let passenger = sim
            .spawn_object("E1", "Americans", 12, 12, 0, &rules)
            .unwrap();
        let unit = sim.substrate.entities.get(id).unwrap();
        assert!(!crate::sim::combat::combat_weapon::is_armed(
            unit,
            rules.object("SAPC").unwrap(),
            &sim.substrate.entities,
            &rules,
            &sim.interner,
        ));
        let unit = sim.substrate.entities.get_mut(id).unwrap();
        if case != "commanded" {
            unit.seldom.mission_only.mark();
        }
        if case != "empty" {
            unit.passenger_role_mut_for_test()
                .cargo_mut()
                .unwrap()
                .board_forced_chain(&[(passenger, 1.0)]);
        }
        if case == "teamed" {
            crate::sim::team_script_vm::join_team_for_test(
                &sim.substrate.entities,
                &mut sim.interner,
                &mut sim.team_script_vm,
                &[id],
                false,
                false,
            );
        }
        sim.unit_enter_idle_mode(
            id,
            &rules,
            false,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let expected = if case == "loaded" {
            MissionType::Unload
        } else {
            MissionType::Guard
        };
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .mission
                .queued()
                .known(),
            Some(expected),
            "{case}"
        );
    }
}

#[test]
fn a_unit_entering_a_bunker_ahead_of_it_queues_nothing() {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    for on_bunker in [false, true] {
        let Some((mut sim, rules, id)) = retail_unit_on_move("MTNK", true, 0) else {
            return;
        };
        assert!(rules.object("NATBNK").unwrap().bunker);
        let bunker = sim
            .spawn_object("NATBNK", "Americans", 14, 9, 0, &rules)
            .unwrap();
        assert_eq!(
            sim.substrate
                .occupancy
                .first_building_on_layer(14, 9, MovementLayer::Ground),
            Some(bunker)
        );
        let unit = sim.substrate.entities.get_mut(id).unwrap();
        if on_bunker {
            unit.position.put_location(DriveCoord::cell(14, 9, 0));
        }
        unit.seldom.radio_contacts.insert(bunker);
        unit.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Enter),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        sim.unit_enter_idle_mode(
            id,
            &rules,
            false,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .mission
                .queued()
                .known(),
            on_bunker.then_some(MissionType::Guard),
            "on the bunker {on_bunker}"
        );
    }
}

#[test]
fn paid_drive_crossing_sets_wall_tilt_after_mark_put_before_per_cell() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::util::native_x87::NativeF32Bits;

    for (straight, crusher, tilts, wall, overlay, remove_at_mark, expected) in [
        (true, true, true, true, true, false, true),
        (false, true, true, true, true, false, false),
        (true, false, true, true, true, false, false),
        (true, true, false, true, true, false, false),
        (true, true, true, false, true, false, false),
        (true, true, true, true, false, false, false),
        (true, true, true, true, true, true, false),
    ] {
        let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 8);
        let ini = IniFile::from_str(&format!(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nCrusher={}\nTiltsWhenCrushes={}\n\
             [OverlayTypes]\n0=FENCE\n[FENCE]\nWall={}\nCrushable=yes\nStrength=100\n",
            if crusher { "yes" } else { "no" },
            if tilts { "yes" } else { "no" },
            if wall { "yes" } else { "no" },
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_flat_ground_grid(33),
        );
        let mut grid = OverlayGrid::new(33, 33);

        if overlay {
            for y in 0..33 {
                for x in 0..33 {
                    grid.place_overlay(x, y, 0, 0);
                }
            }
        }
        *sim.overlay_grid = Some(grid);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        let loco = entity.locomotor.as_mut().unwrap();
        assert!(loco.store_drive_straight(straight));

        assert!(loco.store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(10, 7, 0)),));
        let mut rocking = crate::sim::rocking::RockingState::default();
        rocking.set_angle_sideways(SimFixed::lit("0.125"));
        rocking.set_angle_forwards_for_test(SimFixed::lit("0.25"));
        rocking.set_vel_sideways_for_test(SimFixed::lit("0.125"));
        rocking.set_vel_forwards_native(NativeF32Bits::from_bits(0x3e80_0000));
        let before = rocking.native_bits();
        entity.rocking = Some(rocking);
        let mut marked = false;
        let mut per_cell = 0;
        let moved = sim.run_track_points_observed(
            invocation,
            budget,
            Some(&rules),
            Some(&registry),
            &mut |sim, id, event| {
                if event == TrackWorldEvent::MarkPut {
                    marked = true;
                    assert_eq!(
                        sim.substrate
                            .entities
                            .get(id)
                            .unwrap()
                            .rocking
                            .as_ref()
                            .unwrap()
                            .native_bits(),
                        before,
                        "pre-entry tilt runs only after Mark(DOWN) returns"
                    );
                    if remove_at_mark {
                        let entity = sim.substrate.entities.get(id).unwrap();
                        sim.overlay_grid
                            .as_mut()
                            .unwrap()
                            .clear_overlay(entity.position.rx(), entity.position.ry());
                    }
                }
                per_cell += usize::from(event == TrackWorldEvent::PerCell);
            },
        );
        assert_eq!(moved, 1);
        assert!(marked);
        assert_eq!(per_cell, 0, "physical crossing is not terminal PerCell");
        let actual = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .rocking
            .as_ref()
            .unwrap()
            .native_bits();
        assert_eq!(&actual[..3], &before[..3]);
        assert_eq!(actual[3], if expected { 0xbd4c_cccd } else { before[3] });
    }
}

fn drive_crush_fixture(
    input: &serde_json::Value,
) -> (Simulation, TrackInvocation, RuleSet, OverlayTypeRegistry) {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::util::fixed_math::SIM_ONE;
    use crate::util::native_x87::NativeF32Bits;

    let (mut sim, invocation, _) = fixture(TrackFamily::Drive, 8);
    let yes = |key: &str| {
        if input[key].as_bool().unwrap() {
            "yes"
        } else {
            "no"
        }
    };
    let zone = match input["zone"].as_i64().unwrap() {
        0 => "Normal",
        11 => "WaterBeach",
        12 => "CrusherAll",
        zone => panic!("unexpected native zone {zone}"),
    };
    let ini = IniFile::from_str(&format!(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n\
         Crusher={}\nMovementZone={zone}\nAccelerates={}\nTiltsWhenCrushes={}\n\
         [OverlayTypes]\n0=FENCE\n[FENCE]\nWall={}\nCrushable={}\nStrength=100\n",
        yes("crusher"),
        yes("accelerates"),
        yes("tilts"),
        yes("wall"),
        yes("crushable"),
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let registry = OverlayTypeRegistry::from_ini(&ini, None);
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        33,
    ));
    let mut overlays = OverlayGrid::new(33, 33);
    if input["overlay"].as_bool().unwrap() {
        for y in 0..33 {
            for x in 0..33 {
                overlays.place_overlay(x, y, 0, 0);
            }
        }
    }
    *sim.overlay_grid = Some(overlays);
    let actor = sim.substrate.entities.get_mut(1).unwrap();
    actor.health = crate::sim::combat::Health::new(300);
    actor
        .mover_facts
        .set_drive_accelerates_for_test(input["accelerates"].as_bool().unwrap());
    actor.foot_speed.set_speed_fraction(SIM_ONE);
    actor
        .foot_speed
        .set_crush_slowdown_for_test(input["initial_flag"].as_bool().unwrap());
    let mut rocking = crate::sim::rocking::RockingState::default();
    rocking.set_angles_native_for_test([0.0, f32::from_bits(0x3e99_999a)]);
    rocking.set_vel_forwards_native(NativeF32Bits::from_bits(0x3d23_d70a));
    actor.rocking = Some(rocking);
    let loco = actor.locomotor.as_mut().unwrap();
    loco.store_drive_straight(input["straight"].as_bool().unwrap());
    loco.store_track_target_fraction(TrackFamily::Drive, SIM_ONE);
    loco.store_track_destination(TrackFamily::Drive, Some(DriveCoord::cell(20, 10, 0)));
    loco.store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(10, 7, 0)));
    (sim, invocation, rules, registry)
}

fn assert_crush_history_state(actor: &GameEntity, expected: &serde_json::Value) {
    let word =
        |field: &serde_json::Value| u32::from_str_radix(field.as_str().unwrap(), 16).unwrap();
    let fraction = |key: &str| {
        f64::from_bits(u64::from_str_radix(expected[key].as_str().unwrap(), 16).unwrap())
    };
    assert_eq!(
        actor.foot_speed.crush_slowdown(),
        expected["crush_flag"] == 1
    );
    assert_eq!(
        actor.rocking.unwrap().native_bits(),
        [
            word(&expected["rocking_bits"][0]),
            word(&expected["rocking_bits"][1]),
            word(&expected["rocking_bits"][2]),
            word(&expected["rocking_bits"][3]),
        ]
    );

    assert!(
        (actor.foot_speed.applied_fraction().to_num::<f64>() - fraction("applied_bits")).abs()
            < 0.0001
    );
    assert!(
        (actor
            .locomotor
            .as_ref()
            .unwrap()
            .track_target_fraction(TrackFamily::Drive)
            .unwrap()
            .to_num::<f64>()
            - fraction("target_bits"))
        .abs()
            < 0.0001
    );
}

#[test]
fn crush_slowdown_is_foot_owned_saved_and_hashed() {
    use crate::sim::snapshot::GameSnapshot;
    let mut sim = Simulation::new();
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    *sim.interner = crate::sim::intern::test_interner();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(1, "BFRT", "Americans", 10, 10));
    let clear = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .foot_speed
        .set_crush_slowdown_for_test(true);
    assert_ne!(sim.state_hash(), clear);
    let actor = sim.substrate.entities.get_mut(1).unwrap();
    actor.locomotor = Some(super::super::locomotor::LocomotorState::for_test_kind(
        crate::rules::locomotor_type::LocomotorKind::Ship,
    ));
    assert!(
        actor.foot_speed.crush_slowdown(),
        "a locomotor replacement does not own Foot+6B5"
    );
    let hash = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "crush-slowdown", 0);
    let restored = GameSnapshot::load(&bytes).unwrap().sim;
    assert_eq!(restored.state_hash(), hash);
    assert!(
        restored
            .substrate
            .entities
            .get(1)
            .unwrap()
            .foot_speed
            .crush_slowdown()
    );
}

#[test]
fn a_unit_marked_at_deck_height_off_a_bridge_leaves_its_cell_passable() {
    use crate::sim::command::{Command, CommandEnvelope};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut sim = Simulation::with_seed(0x744216);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let cell = (10, 10);
    let first = sim
        .spawn_object_at_height("MTNK", "Americans", cell.0, cell.1, 0, 4, &rules)
        .expect("MTNK spawns");
    let ground = |sim: &Simulation| {
        sim.substrate
            .raw_cell_occupation
            .ground_bits(cell.0, cell.1)
    };
    assert_eq!(ground(&sim) & 0x20, 0x20, "the put marks the ground");
    let order = |sim: &mut Simulation, entity_id: u64, target: (u16, u16)| {
        let at = sim.session.tick() + 1;
        let command = Command::Move {
            entity_id,
            target_rx: target.0,
            target_ry: target.1,
        };
        sim.queue_command(CommandEnvelope::new(owner, at, command));
    };
    let step = |sim: &mut Simulation, frames: usize| {
        for _ in 0..frames {
            let commands = sim.take_due_commands();
            sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        }
    };
    let at = |sim: &Simulation, id: u64| {
        let entity = sim.substrate.entities.get(id).unwrap();
        (entity.position.rx() as u16, entity.position.ry() as u16)
    };
    order(&mut sim, first, (16, 10));
    step(&mut sim, 200);
    assert_ne!(at(&sim, first), cell, "the first Grizzly drives off");
    let second = sim
        .spawn_object_at_height("MTNK", "Americans", 10, 14, 0, 0, &rules)
        .expect("MTNK spawns");
    order(&mut sim, second, cell);
    step(&mut sim, 200);

    assert_eq!(
        at(&sim, second) == cell,
        rules.ares_form(),
        "the second Grizzly reaches the Cell; its ground bits {:#x}",
        ground(&sim)
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_train_smashes_what_it_cannot_crush_in_the_cell_it_enters() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &crate::rules::ini_parser::IniFile::from_str("[MTNK]\nIsTrain=yes\n"),
    ) else {
        return;
    };
    let rules = retail.rules;
    let run = |follower: bool, entered: Option<(u16, u16)>| {
        let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 8);
        let train = sim.substrate.entities.get_mut(1).unwrap();
        train.set_is_unit_follower(follower);
        assert!(
            train
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(10, 7, 0)))
        );
        let before = train.health.current();
        if let Some((x, y)) = entered {
            let mut ally = GameEntity::test_default(2, "HTNK", "Americans", x, y);
            ally.set_category_for_test(EntityCategory::Unit);
            let mut enemy = GameEntity::test_default(3, "E1", "Russians", x, y);
            enemy.set_category_for_test(EntityCategory::Infantry);
            enemy.seldom.crushable_facts.set_crushable_for_test(true);
            for mut entity in [ally, enemy] {
                entity.lifecycle.set_object_alive_for_test(true);
                entity.lifecycle.set_in_limbo_for_test(false);
                entity.lifecycle.set_cell_marked_for_test(true);
                sim.substrate.entities.insert(entity);
            }
            *sim.substrate.occupancy =
                crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
        }
        *sim.interner = crate::sim::intern::test_interner();
        sim.interner.bind_types(&rules);
        let mut crossed = None;
        sim.run_track_points_observed(invocation, budget, Some(&rules), None, &mut |sim, id, e| {
            if e == TrackWorldEvent::SetCoords && crossed.is_none() {
                let p = &sim.substrate.entities.get(id).unwrap().position;
                crossed = Some((p.rx(), p.ry()));
            }
        });
        let alive = |id| {
            sim.substrate
                .entities
                .get(id)
                .is_some_and(|e: &GameEntity| e.lifecycle.object_alive() && e.health.current() > 0)
        };
        let lost = before - sim.substrate.entities.get(1).unwrap().health.current();
        (crossed.unwrap(), alive(2), alive(3), lost)
    };
    let (entered, ..) = run(false, None);
    assert_ne!(entered, (10, 10));
    assert_eq!(run(false, Some(entered)), (entered, false, true, 20));
    assert_eq!(run(true, Some(entered)), (entered, true, true, 0));
}

#[test]
fn accelerating_drive_hands_its_applied_speed_to_linked_units() {
    let rules = RuleSet::empty_for_test();
    for accelerates in [false, true] {
        let (mut sim, invocation, _) = fixture(TrackFamily::Drive, 0);
        let head = sim.substrate.entities.get_mut(1).unwrap();
        head.set_unit_follower(Some(2));
        head.mover_facts.set_drive_accelerates_for_test(accelerates);
        let fraction = SimFixed::lit("0.375");
        head.foot_speed.set_speed_fraction(fraction);
        head.locomotor
            .as_mut()
            .unwrap()
            .store_track_target_fraction(TrackFamily::Drive, fraction);
        let mut car = GameEntity::test_default(2, "MTNK", "Americans", 10, 11);
        car.set_is_unit_follower(true);
        sim.substrate.entities.insert(car);
        sim.run_track_process(invocation, rules, None, &mut FrameEffects::default())
            .unwrap();
        let car = sim.substrate.entities.get(2).unwrap();
        assert_eq!(
            car.foot_speed.applied_fraction(),
            if accelerates {
                fraction
            } else {
                SimFixed::ZERO
            }
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn train_stop_reaches_the_linked_car_only_with_a_committed_head() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &crate::rules::ini_parser::IniFile::from_str("[MTNK]\nIsTrain=yes\n"),
    ) else {
        return;
    };
    let dest = DriveCoord::cell(10, 7, 0);
    let car_head = DriveCoord::cell(10, 10, 0);
    for committed in [false, true] {
        let (mut sim, _, _) = fixture(TrackFamily::Drive, 0);
        sim.interner.bind_types(&retail.rules);
        let head = sim.substrate.entities.get_mut(1).unwrap();
        head.set_unit_follower(Some(2));
        head.locomotor
            .as_mut()
            .unwrap()
            .store_track_head(TrackFamily::Drive, committed.then_some(dest));
        let mut car = GameEntity::test_default(2, "MTNK", "Americans", 10, 11);
        car.set_is_unit_follower(true);
        let loco = super::super::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        );
        let loco = car.locomotor.insert(loco);
        loco.ensure_installed_track_state();
        loco.store_track_head(TrackFamily::Drive, Some(car_head));
        loco.store_track_destination(TrackFamily::Drive, Some(dest));
        sim.substrate.entities.insert(car);
        locomotor_stop_moving(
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
            1,
            &retail.rules,
        )
        .unwrap();
        let loco = sim
            .substrate
            .entities
            .get(2)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap();
        assert_eq!(
            loco.track_destination(TrackFamily::Drive),
            (!committed).then_some(dest)
        );
        assert_eq!(loco.track_head(TrackFamily::Drive), Some(car_head));
    }
}

#[test]
fn track_waypoint_returns_the_infantry_guard_result() {
    let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[InfantryTypes]\n0=GUARD\n[GUARD]\nStrength=100\nSpeed=4\nSpeedType=Foot\nMovementZone=Infantry\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    );
    let house = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    let id = sim
        .spawn_object("GUARD", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    actor.mission.set_current_for_test(
        crate::sim::mission::MissionId::from_known(MissionType::Guard),
        0,
    );
    actor.mission_leaf.set_foot_idle_entry_latch(0);
    actor.mission_leaf.set_infantry_doing_verified(27).unwrap();
    actor
        .navigation
        .push_nav_queue_for_test(crate::sim::components::NavTargetRef::cell(17, 15));
    let result =
        sim.stop_or_take_next_waypoint(id, &rules, &mut crate::sim::world::FrameEffects::default());
    let actor = sim.entities().get(id).unwrap();
    assert!(actor.navigation.nav_queue().is_empty());
    assert_eq!(actor.navigation.nav_com(), None);
    assert!(!result);
}

#[test]
fn drive_arrival_commences_the_infantrys_queued_mission() {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};

    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n0=MTNK\n[MTNK]\nStrength=100\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    )).unwrap();
    let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 15);
    let actor = sim.substrate.entities.get_mut(1).unwrap();
    actor.set_category_for_test(EntityCategory::Infantry);
    actor.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Sticky),
        queued: MissionId::from_known(MissionType::Attack),
        suspended: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    let loco = actor.locomotor.as_mut().unwrap();
    let mut track = loco.track_progress(TrackFamily::Drive).unwrap();
    track.set_cursor(super::super::drive_track::raw_track_points(1).len() as i32);
    assert!(loco.store_track_progress(TrackFamily::Drive, track));
    assert!(!mission_ready_to_commence(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        1,
        &rules
    ));

    sim.run_track_points_observed(
        invocation,
        budget,
        Some(&rules),
        None,
        &mut |sim, id, event| {
            if event == TrackWorldEvent::PerCell {
                assert_eq!(
                    sim.entities().get(id).unwrap().mission.current().known(),
                    Some(MissionType::Attack)
                );
            }
        },
    );
    assert_eq!(
        sim.entities().get(1).unwrap().mission.current().known(),
        Some(MissionType::Attack)
    );
}

#[test]
fn terminal_idle_checks_a_move_that_is_still_queued() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::miner::{Miner, MinerConfig, MinerKind};
    use crate::sim::mission::{MissionDispatchTimer, MissionId, state::MissionTestFixture};

    let (mut sim, invocation, budget) = fixture(TrackFamily::Drive, 15);
    let actor = sim.substrate.entities.get_mut(1).unwrap();
    let mut miner = Miner::new(MinerKind::War, &MinerConfig::default(), 0);
    miner.set_unload_active_for_test(true);
    actor.install_miner(Box::new(miner));
    actor.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::NONE,
        queued: MissionId::from_known(MissionType::Move),
        suspended: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    let note = actor.note_names();
    actor
        .navigation
        .publish_nav_com(Some(NavTargetRef::cell(10, 9)), note);
    let loco = actor.locomotor.as_mut().unwrap();
    loco.store_track_destination(TrackFamily::Drive, Some(DriveCoord::cell(10, 9, 0)));
    let mut track = loco.track_progress(TrackFamily::Drive).unwrap();
    track.set_cursor(super::super::drive_track::raw_track_points(1).len() as i32);
    loco.store_track_progress(TrackFamily::Drive, track);

    let mut entered_idle = false;
    sim.run_track_points_observed(invocation, budget, None, None, &mut |sim, id, event| {
        if event == TrackWorldEvent::PerCell {
            let mission = &sim.entities().get(id).unwrap().mission;
            assert_eq!(mission.current(), MissionId::NONE);
            assert_eq!(mission.effective().known(), Some(MissionType::Move));
        }
        entered_idle |= event == TrackWorldEvent::Arrival;
    });
    assert!(entered_idle);
}
