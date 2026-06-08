use super::*;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::pathfinding::PathGrid;
use crate::util::fixed_math::SimFixed;

fn coord(value: &serde_json::Value) -> DriveCoord {
    DriveCoord {
        x: value[0].as_i64().unwrap() as i32,
        y: value[1].as_i64().unwrap() as i32,
        z: value[2].as_i64().unwrap() as i32,
    }
}

#[test]
fn destination_change_preserves_the_committed_head() {
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let head = DriveCoord {
        x: 2389,
        y: 2201,
        z: 731,
    };
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_head_to_for_test(Some(head))
            ))
    );
    crate::sim::movement::navcom::set_destination_internal_cell(&mut entity, (13, 8), None, 0);
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to(),
        Some(head)
    );
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination(),
        Some(DriveCoord::cell(13, 8, 0))
    );
    crate::sim::movement::navcom::refresh_drive_destination_coord(
        &mut entity,
        DriveCoord {
            x: 3109,
            y: 2201,
            z: -347,
        },
        None,
        0,
    );
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to(),
        Some(head)
    );
}

#[test]
fn chained_queue_consumption_preserves_the_native_replay_reference() {
    let mut queue =
        crate::sim::components::FootPathQueue::for_test(vec![2, 3, 4], 2, Some((10, 9)));
    queue.consume(1);
    assert_eq!(queue.cursor(), 3);
    assert_eq!(queue.reference_cell(), Some((10, 9)));
}

#[test]
fn committed_head_requires_active_family_head_and_selector_independently_of_drive_valid() {
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
    let head = DriveCoord {
        x: 2389,
        y: 2201,
        z: 731,
    };
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()
                    .with_head_to_for_test(Some(head))
                    .with_track_for_test({
                        let mut value = crate::sim::components::TrackProgress::default();
                        value.set_turn_index(18);
                        value
                    })
                    .with_track_valid_for_test(false)
            ))
    );
    assert_eq!(committed_track_head(&entity), Some(head));
    assert!(entity.locomotor.as_mut().unwrap().store_track_head(
        crate::sim::movement::track_process::TrackFamily::Drive,
        None
    ));
    assert_eq!(committed_track_head(&entity), None);
    assert!(entity.locomotor.as_mut().unwrap().store_track_head(
        crate::sim::movement::track_process::TrackFamily::Drive,
        Some(head)
    ));
    {
        let mut progress = entity
            .locomotor
            .as_mut()
            .unwrap()
            .track_progress(crate::sim::movement::track_process::TrackFamily::Drive)
            .unwrap();
        progress.set_turn_index(-1);
        assert!(entity.locomotor.as_mut().unwrap().store_track_progress(
            crate::sim::movement::track_process::TrackFamily::Drive,
            progress
        ));
    };
    assert_eq!(committed_track_head(&entity), None);
    {
        let mut progress = entity
            .locomotor
            .as_mut()
            .unwrap()
            .track_progress(crate::sim::movement::track_process::TrackFamily::Drive)
            .unwrap();
        progress.set_turn_index(18);
        assert!(entity.locomotor.as_mut().unwrap().store_track_progress(
            crate::sim::movement::track_process::TrackFamily::Drive,
            progress
        ));
    };
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
    assert_eq!(
        committed_track_head(&entity),
        None,
        "inactive Drive cannot supply a Ship head"
    );
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_ship_state_for_test(Some(
                ShipLocomotionRuntime::default()
                    .with_head_to_for_test(Some(head))
                    .with_track_for_test({
                        let mut value = crate::sim::components::TrackProgress::default();
                        value.set_turn_index(18);
                        value
                    })
            ))
    );
    assert_eq!(committed_track_head(&entity), Some(head));
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
    assert_eq!(committed_track_head(&entity), None);
}

#[test]
fn production_process_admission_uses_valid_selector_independently_of_head() {
    use crate::sim::components::TrackProgress;
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for valid in [false, true] {
            for selector in [-1, 0] {
                for nonnull_head in [false, true] {
                    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 8, 8);
                    entity.lifecycle.set_in_limbo_for_test(false);
                    entity.lifecycle.set_cell_marked_for_test(true);
                    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
                    entity.mover_facts.set_drive_accelerates_for_test(false);
                    entity.foot_speed.set_speed_fraction(SimFixed::lit("0.25"));
                    let track = {
                        let mut value = TrackProgress::default();
                        value.set_turn_index(selector);
                        value.set_cursor(0);
                        value
                    };
                    let head_to = nonnull_head.then_some(DriveCoord::cell(8, 7, 0));
                    if kind == LocomotorKind::Drive {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .install_drive_state_for_test(Some(
                                    DriveLocomotionRuntime::default()
                                        .with_track_for_test(track)
                                        .with_head_to_for_test(head_to)
                                        .with_track_valid_for_test(valid)
                                        .with_target_speed_fraction_for_test(SimFixed::lit("0.75"))
                                ))
                        );
                    } else {
                        assert!(
                            entity
                                .locomotor
                                .as_mut()
                                .unwrap()
                                .install_ship_state_for_test(Some(
                                    ShipLocomotionRuntime::default()
                                        .with_track_for_test(track)
                                        .with_head_to_for_test(head_to)
                                        .with_track_valid_for_test(valid)
                                        .with_target_speed_fraction_for_test(SimFixed::lit("0.75"))
                                ))
                        );
                    }
                    let mut sim = crate::sim::world::Simulation::new();
                    *sim.interner = crate::sim::intern::test_interner();
                    sim.substrate.entities.insert(entity);
                    let grid = PathGrid::new(20, 20);

                    let rules = crate::rules::ruleset::RuleSet::from_ini(
                        &crate::rules::ini_parser::IniFile::from_str(
                            "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=0\n",
                        ),
                    )
                    .unwrap();
                    sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
                        .unwrap();
                    let entity = sim.substrate.entities.get(1).unwrap();
                    assert_eq!(
                        entity.foot_speed.applied_fraction(),

                        SimFixed::lit(if !nonnull_head {
                            "0"
                        } else if valid && selector != -1 {
                            "0.75"
                        } else {
                            "0.25"
                        }),
                        "{kind:?} valid={valid} selector={selector} head={nonnull_head}"
                    );
                }
            }
        }
    }
}
