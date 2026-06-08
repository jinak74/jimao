use super::*;
use crate::map::entities::EntityCategory;
use crate::map::tube_facts::{TubeFact, TubeId};
use crate::sim::components::NavTargetRef;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

fn coord(v: &Value) -> DriveCoord {
    DriveCoord {
        x: v[0].as_i64().unwrap() as i32,
        y: v[1].as_i64().unwrap() as i32,
        z: v[2].as_i64().unwrap() as i32,
    }
}

fn entity(id: u64, kind: LocomotorKind, current: DriveCoord, head: DriveCoord) -> GameEntity {
    let mut e = GameEntity::test_default(id, "E1", "Americans", 0, 0);
    e.set_category_for_test(if kind == LocomotorKind::Walk {
        EntityCategory::Infantry
    } else {
        EntityCategory::Unit
    });
    e.position
        .set_rx_for_test((current.x / 256).clamp(0, i32::from(u16::MAX)) as u16);
    e.position
        .set_ry_for_test((current.y / 256).clamp(0, i32::from(u16::MAX)) as u16);
    e.position.set_sub_x_for_test(SimFixed::from_num(
        current.x - i32::from(e.position.rx()) * 256,
    ));
    e.position.set_sub_y_for_test(SimFixed::from_num(
        current.y - i32::from(e.position.ry()) * 256,
    ));
    e.position.set_exact_z_leptons_for_test(Some(current.z));
    e.locomotor = Some(LocomotorState::for_test_kind(kind));
    match kind {
        LocomotorKind::Drive => {
            assert!(
                e.locomotor
                    .as_mut()
                    .unwrap()
                    .install_drive_state_for_test(Some(
                        DriveLocomotionRuntime::default().with_head_to_for_test(Some(head))
                    ))
            )
        }
        LocomotorKind::Ship => {
            assert!(
                e.locomotor
                    .as_mut()
                    .unwrap()
                    .install_ship_state_for_test(Some(
                        ShipLocomotionRuntime::default().with_head_to_for_test(Some(head))
                    ))
            )
        }
        LocomotorKind::Walk => e.locomotor.as_mut().unwrap().set_step_head(Some(head)),
        LocomotorKind::Hover => e
            .locomotor
            .as_mut()
            .and_then(|loco| loco.hover_runtime_mut())
            .unwrap()
            .set_head(Some(head)),
        _ => {}
    }
    e
}

#[test]
fn hover_reads_its_location_z_and_at_coord_ignores_tube_exit() {
    let raw = DriveCoord::cell(5, 5, 37);
    let mut e = entity(1, LocomotorKind::Hover, raw, NULL_COORD);
    assert_eq!(navigation_coordinate(&e, None).unwrap().z, 37);

    e.position.set_exact_z_leptons_for_test(None);
    e.position.set_z_for_test(1);
    assert_eq!(navigation_coordinate(&e, None).unwrap().z, 104);
    e.low_bridge_tube_state = Some(LowBridgeTubeMovementState::for_test(
        TubeId(0),
        0,
        NULL_COORD,
    ));
    let terrain = ResolvedTerrainGrid::from_cells_with_tubes(
        1,
        1,
        vec![],
        vec![TubeFact::explicit((0, 0), (9, 10), 0, vec![0])],
    );
    assert_eq!(
        navigation_coordinate(&e, Some(&terrain)).unwrap(),
        DriveCoord::cell(9, 10, 0)
    );
    let at = crate::sim::movement::at_coord::AtCoordQuery::from_entity(&e).unwrap();
    assert_eq!(at.head_z(), 104);
    assert!(at.matches(DriveCoord { z: 104, ..raw }));
}

#[test]
fn raw_copy_classes_have_foot_coordinates_but_no_at_coord_match() {
    for kind in [
        LocomotorKind::Fly,
        LocomotorKind::Rocket,
        LocomotorKind::Teleport,
    ] {
        let current = DriveCoord::cell(8, 6, 917);
        let e = entity(1, kind, current, NULL_COORD);
        assert_eq!(navigation_coordinate(&e, None).unwrap(), current);
        assert!(crate::sim::movement::at_coord::AtCoordQuery::from_entity(&e).is_none());
    }
}

#[test]
fn production_drive_reaim_reads_retained_target_head() {
    let mut sim = Simulation::new();
    *sim.interner = crate::sim::intern::test_interner();
    let mut mover = entity(
        1,
        LocomotorKind::Drive,
        DriveCoord::cell(3, 4, 0),
        NULL_COORD,
    );
    mover
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::Object { id: 2 }));
    assert!(mover.locomotor.as_mut().unwrap().store_track_destination(
        crate::sim::movement::track_process::TrackFamily::Drive,
        Some(DriveCoord::cell(7, 4, 0))
    ));
    let target_head = DriveCoord::cell(8, 4, 416);
    sim.substrate.entities.insert(mover);
    sim.substrate.entities.insert(entity(
        2,
        LocomotorKind::Walk,
        DriveCoord::cell(7, 4, 0),
        target_head,
    ));
    let destination = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination()
    };

    assert_eq!(destination(&sim), Some(DriveCoord::cell(7, 4, 0)));
    assert!(
        sim.begin_track_end_continuation(
            1,
            crate::sim::movement::track_process::TrackFamily::Drive,
            crate::rules::ruleset::RuleSet::empty_for_test()
        )
        .unwrap()
    );
    assert_eq!(destination(&sim), Some(target_head));
}

#[test]
fn missing_foot_receiver_is_an_error_and_tube_does_not_hide_missing_descriptor() {
    let mut e = entity(1, LocomotorKind::Drive, NULL_COORD, NULL_COORD);
    e.locomotor = None;
    assert!(navigation_coordinate(&e, None).is_err());
    e.low_bridge_tube_state = Some(LowBridgeTubeMovementState::for_test(
        TubeId(0),
        0,
        NULL_COORD,
    ));
    e.locomotor = None;
    assert!(
        navigation_coordinate(&e, None)
            .unwrap_err()
            .contains("TubeClass")
    );
}

#[test]
fn flight_queries_follow_live_altitude_producers_and_keep_jumpjet_exact_z() {
    let mut sim = Simulation::new();
    let base = DriveCoord::cell(8, 6, 104);

    let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        16,
        16,
        (0..16)
            .flat_map(|ry| {
                (0..16).map(move |rx| {
                    crate::sim::world::common_raw_test_terrain_cell(rx, ry, 1, false)
                })
            })
            .collect(),
    );
    assert_eq!(
        super::super::ground_pose::ground_surface_z_at(
            [base.x, base.y],
            false,
            Some(&terrain),
            None,
        ),
        Some(104)
    );
    let mut fly = entity(1, LocomotorKind::Fly, base, NULL_COORD);
    fly.lifecycle.set_object_alive_for_test(true);
    fly.lifecycle.set_in_limbo_for_test(false);
    let loco = fly.locomotor.as_mut().unwrap();

    loco.set_fly_target_height(1000);

    loco.fly_runtime_mut()
        .unwrap()
        .retain_destination(DriveCoord::cell(12, 6, 0), None, || 0);
    sim.substrate.entities.insert(fly);
    *sim.interner = crate::sim::intern::test_interner();
    *sim.resolved_terrain = Some(terrain);
    sim.tick_air_movement_with_cell_lists_one(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let e = sim.substrate.entities.get(1).unwrap();
    let height =
        crate::sim::movement::air_movement::current_fly_height(e, sim.resolved_terrain.as_ref());
    assert!(height > 0);
    assert_eq!(
        foot_navigation_coordinate(&sim.substrate.entities, sim.resolved_terrain.as_ref(), 1)
            .unwrap()
            .z,
        104 + height
    );
    let jumpjet = entity(
        3,
        LocomotorKind::Jumpjet,
        DriveCoord { z: 604, ..base },
        NULL_COORD,
    );
    assert_eq!(navigation_coordinate(&jumpjet, None).unwrap().z, 604);
}
