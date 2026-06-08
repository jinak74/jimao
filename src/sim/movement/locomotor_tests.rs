use super::*;
use crate::rules::jumpjet_params::JumpjetParams;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

fn make_obj(locomotor: LocomotorKind, category: ObjectCategory) -> ObjectType {
    let ini = crate::rules::ini_parser::IniFile::from_str("[TEST]\n");
    let mut object = ObjectType::from_ini_section("TEST", ini.section_or_empty("TEST"), category);
    object.locomotor = locomotor;
    object.speed_type = SpeedType::Track;
    object.movement_zone = MovementZone::Normal;
    object.turret_rot = 0;
    object.jumpjet_params = JumpjetParams::default();
    object.airport_bound = false;
    object.balloon_hover = false;
    object.hover_attack = false;
    object
}

#[test]
fn test_fly_locomotor_air_layer() {
    let obj = make_obj(LocomotorKind::Fly, ObjectCategory::Aircraft);
    let state = LocomotorState::from_object_type(&obj, 0);
    assert_eq!(state.kind, LocomotorKind::Fly);
    assert_eq!(state.layer, MovementLayer::Air);
    assert_eq!(state.air_phase(0), AirMovePhase::Landed);
    assert!(!state.is_ground_mover());
    assert!(state.is_air_mover());
    assert_eq!(state.fly_target_height(), 0);
    assert_eq!(
        state.fly_runtime().unwrap().target_speed(),
        NativeF64Bits::POSITIVE_ZERO,
        "constructor4CC9E5 target speed"
    );

    let target = NativeF64Bits::from_bits(0x3fd3_3333_3333_3333);
    let current = NativeF64Bits::from_bits(0x3fb9_9999_9999_999b);
    for stashed in [false, true] {
        let mut supplied = state.clone();
        let fly = supplied.fly_runtime_mut().unwrap();
        fly.set_target_speed_bits_for_test(target);
        fly.set_current_speed_bits_for_test(current);
        if stashed {
            assert!(supplied.begin_piggyback(LocomotorKind::Teleport, 0));
        }
        let mut restored: LocomotorState =
            serde_json::from_str(&serde_json::to_string(&supplied).unwrap()).unwrap();
        assert_eq!(restored, supplied);
        if stashed {
            assert!(restored.end_piggyback().is_some());
        }
        let restored = restored.fly_runtime().unwrap();
        assert_eq!(restored.target_speed(), target);
        assert_eq!(restored.current_speed(), current);
    }
}

#[test]
fn fly_target_uses_type_flight_level_without_changing_other_locomotors() {
    let mut obj = make_obj(LocomotorKind::Fly, ObjectCategory::Aircraft);
    for (configured, expected) in [(-1, 1500), (0, 0), (-2, -2), (2200, 2200)] {
        obj.flight_level = configured;
        let mut state = LocomotorState::from_object_type(&obj, 0);
        assert_eq!(state.fly_target_height(), 0, "constructor4CC9EE");
        state.begin_fly_takeoff(obj.flight_level(1500));
        assert_eq!(
            state.fly_target_height(),
            expected,
            "admitted BeginTakeoff4CF9F8"
        );
    }
    obj.flight_level = 2200;
    obj.locomotor = LocomotorKind::Jumpjet;
    let state = LocomotorState::from_object_type(&obj, 0);
    assert_eq!(
        state.jumpjet_runtime().unwrap().params().height(),
        obj.jumpjet_params.height
    );
    assert!(state.fly_runtime().is_none());
}

#[test]
fn cmin_locomotor_initializes_primary_and_active_teleport() {
    let mut obj = make_obj(LocomotorKind::Teleport, ObjectCategory::Vehicle);
    obj.harvester = true;
    obj.teleporter = true;

    let state = LocomotorState::from_object_type(&obj, 0);

    assert_eq!(state.active_kind(), LocomotorKind::Teleport);
    assert_eq!(state.effective_kind(), LocomotorKind::Teleport);
    assert!(state.is_primary_active());
}

#[test]
fn test_override_teleport_round_trip() {
    let obj = make_obj(LocomotorKind::Drive, ObjectCategory::Vehicle);
    let mut state = LocomotorState::from_object_type(&obj, 0);
    assert!(!state.is_overridden());
    assert_eq!(state.kind, LocomotorKind::Drive);
    assert_eq!(state.layer, MovementLayer::Ground);

    state.begin_piggyback(LocomotorKind::Teleport, 0);
    assert!(state.is_overridden());
    assert_eq!(state.kind, LocomotorKind::Teleport);
    assert_eq!(state.layer, MovementLayer::Ground);

    assert!(state.end_piggyback().is_some());
    assert!(!state.is_overridden());
    assert_eq!(state.kind, LocomotorKind::Drive);
    assert_eq!(state.layer, MovementLayer::Ground);
}

#[test]
fn drive_piggyback_restores_primary_teleport_only_after_not_moving() {
    let obj = make_obj(LocomotorKind::Teleport, ObjectCategory::Vehicle);
    let mut state = LocomotorState::from_object_type(&obj, 0);

    assert!(state.begin_piggyback(LocomotorKind::Drive, 0));
    assert_eq!(state.active_kind(), LocomotorKind::Drive);
    assert_eq!(state.effective_kind(), LocomotorKind::Teleport);
    assert!(state.end_piggyback().is_some());
    assert_eq!(state.active_kind(), LocomotorKind::Teleport);
    assert_eq!(state.effective_kind(), LocomotorKind::Teleport);
    assert!(state.is_primary_active());
}

#[test]
fn retail_kirov_and_disc_reach_their_authored_hover_altitude() {
    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };

    for (id, speed, climb, crash) in [("ZEP", 5, 6.0_f32, 12.0_f32), ("DISK", 16, 8.0, 15.0)] {
        let obj = ObjectType::from_ini_section(
            id,
            ini.section(id).unwrap_or_else(|| panic!("[{id}] section")),
            ObjectCategory::Vehicle,
        );
        let state = LocomotorState::from_object_type(&obj, 0);

        assert_eq!(state.kind, LocomotorKind::Jumpjet, "[{id}]");
        let params = state.jumpjet_runtime().unwrap().params();
        assert_eq!(
            params.height(),
            750,
            "[{id}] hovers at its authored JumpjetHeight"
        );
        assert_eq!(params.speed(), speed, "[{id}]");
        assert_eq!(params.climb_bits(), climb.to_bits(), "[{id}]");
        assert_eq!(params.crash_bits(), crash.to_bits(), "[{id}]");

        assert_eq!(params.accel_bits(), 2.0f32.to_bits(), "[{id}]");
        assert_eq!(params.turn_rate(), 4, "[{id}]");
    }
}

#[test]
fn non_jumpjet_locomotors_ignore_the_types_jumpjet_block() {
    for kind in [
        LocomotorKind::Drive,
        LocomotorKind::Walk,
        LocomotorKind::Hover,
        LocomotorKind::Fly,
        LocomotorKind::Ship,
    ] {
        let mut obj = make_obj(kind, ObjectCategory::Vehicle);

        obj.jumpjet_params = JumpjetParams {
            turn_rate: 100,
            speed: SimFixed::from_num(99.0_f32),
            climb: 9.0,
            crash: 9.0,
            height: 750,
            accel: 10.0,
            wobbles: 0.5,
            deviation: 15,
            no_wobbles: true,
        };
        let state = LocomotorState::from_object_type(&obj, 0);

        assert!(state.jumpjet_runtime().is_none(), "{kind:?}");
        if kind != LocomotorKind::Fly {
            assert_eq!(state.fly_target_height(), 0, "{kind:?}");
        }
    }
}
