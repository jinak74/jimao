use super::*;
use serde_json::Value;
use std::collections::BTreeSet;

#[test]
fn active_walk_and_hover_queries_retain_committed_xyz_after_other_coordinate_writes() {
    for family in [LocomotorKind::Walk, LocomotorKind::Hover] {
        let mut e = crate::sim::game_entity::GameEntity::test_default(1, "E1", "Americans", 5, 5);
        let mut loco = crate::sim::movement::locomotor::LocomotorState::for_test_kind(family);
        let head = DriveCoord {
            x: 6 * 256 + 128,
            y: 5 * 256 + 128,
            z: 416,
        };
        set_head(&mut loco, Some(head));
        e.locomotor = Some(loco);
        e.position.set_exact_z_leptons_for_test(Some(0));
        assert!(AtCoordQuery::from_entity(&e).unwrap().matches(head));
        assert!(
            !AtCoordQuery::from_entity(&e)
                .unwrap()
                .matches(DriveCoord { z: 0, ..head })
        );
        e.position.set_exact_z_leptons_for_test(Some(832));
        assert!(
            AtCoordQuery::from_entity(&e).unwrap().matches(head),
            "Stop/path retirement must not reconstruct Head_To"
        );
        set_head(e.locomotor.as_mut().unwrap(), None);
        assert_eq!(AtCoordQuery::from_entity(&e).unwrap().head.z, 832);
    }
}

fn set_head(loco: &mut crate::sim::movement::locomotor::LocomotorState, head: Option<DriveCoord>) {
    match loco.hover_runtime_mut() {
        Some(hover) => hover.set_head(head),
        None => loco.set_step_head(head),
    }
}

fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: value[0].as_i64().unwrap() as i32,
        y: value[1].as_i64().unwrap() as i32,
        z: value[2].as_i64().unwrap() as i32,
    }
}

fn kind(value: &Value) -> LocomotorKind {
    match value.as_str().unwrap() {
        "drive" => LocomotorKind::Drive,
        "ship" => LocomotorKind::Ship,
        "walk" => LocomotorKind::Walk,
        "hover" => LocomotorKind::Hover,
        "fly" => LocomotorKind::Fly,
        "jumpjet" => LocomotorKind::Jumpjet,
        "rocket" => LocomotorKind::Rocket,
        "teleport" => LocomotorKind::Teleport,
        other => panic!("unexpected native family {other}"),
    }
}
