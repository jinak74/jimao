use super::*;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::movement::locomotor::LocomotorState;
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

pub(crate) fn apply_air_state(entity: &mut GameEntity, input: &Value) {
    let kind = match input["family"].as_str().unwrap() {
        "fly" => LocomotorKind::Fly,
        "jumpjet" => LocomotorKind::Jumpjet,
        _ => unreachable!(),
    };
    let mut loco = LocomotorState::for_test_kind(kind);
    let v = &input["destination"];
    let destination = DriveCoord {
        x: v[0].as_i64().unwrap() as i32,
        y: v[1].as_i64().unwrap() as i32,
        z: v[2].as_i64().unwrap() as i32,
    };
    let moving = input["moving"].as_bool().unwrap();
    if kind == LocomotorKind::Fly {
        let state = loco.fly_runtime_mut().unwrap();
        state.retain_destination(destination, None, || unreachable!());
        if !moving {
            state.finish_destination();
        }

        entity.flight_attitude.approach(
            60,
            100,
            SimFixed::from_num(input["pitch"].as_f64().unwrap()),
        );
    } else {
        let state = loco.jumpjet_runtime_mut().unwrap();
        *state = state
            .clone()
            .with_destination_for_test(destination)
            .with_moving_for_test(moving)
            .with_phase_for_test(input["phase"].as_i64().unwrap() as i32);
    }
    entity.locomotor = Some(loco);
}
