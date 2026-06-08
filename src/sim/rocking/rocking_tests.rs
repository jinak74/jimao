use super::rocking_system::{RockingUpdateInputs, advance_state};
use super::{RockerImpulse, RockingState, apply_rocker_impulse};
use crate::sim::world::begin_ship_sinking;
use crate::sim::world::intern_rule_type_ids;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF32Bits;
use serde_json::Value;

fn word(value: &Value) -> NativeF32Bits {
    NativeF32Bits::from_bits(u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
}

fn state(bits: [u32; 4]) -> RockingState {
    RockingState {
        angle_sideways: NativeF32Bits::from_bits(bits[0]),
        angle_forwards: NativeF32Bits::from_bits(bits[1]),
        vel_sideways: NativeF32Bits::from_bits(bits[2]),
        vel_forwards: NativeF32Bits::from_bits(bits[3]),
    }
}

fn bits(value: &Value) -> [u32; 4] {
    std::array::from_fn(|i| value[i].as_u64().unwrap() as u32)
}

fn normal_inputs() -> RockingUpdateInputs {
    RockingUpdateInputs {
        direct_rocker_linked: false,
        is_foot: true,
        crush_slowdown: false,
        sinking: false,
        crashing: false,
        balloon_hover: false,
        body_facing: 0,
        fallback: NativeF32Bits::ONE,
    }
}

#[test]
fn rejected_loaded_model_gate_preserves_sparse_state_and_existing_rates() {

    let request = RockerImpulse {
        position: [2432, 2176, 0],
        origin: [2432, 2178, 0],
        body_facing: 0,
        force: NativeF32Bits::from_bits(0x3fc0_0000),
        weight: SimFixed::ONE,
        no_dampen: false,
        has_loaded_voxel: false,
    };
    let mut absent = None;
    assert!(!apply_rocker_impulse(&mut absent, request));
    assert!(absent.is_none());
    let mut present = Some(state([0, 0, 0x3ca3_d70a, 0xbca3_d70a]));
    let before = present.unwrap().native_bits();
    assert!(!apply_rocker_impulse(&mut present, request));
    assert_eq!(present.unwrap().native_bits(), before);
}
