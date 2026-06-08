use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::rng::SimRng;
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;
use crate::sim::world::{LifecycleOutput, Simulation};
use glam::IVec3;
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn xyz(value: &Value) -> IVec3 {
    IVec3::new(int(&value[0]), int(&value[1]), int(&value[2]))
}

fn particle_state(particle: &super::Particle) -> Value {
    json!({
        "native_id": particle.native_unique_id(),
        "location": particle.coords().to_array(),
        "direction_bits": particle.direction().map(|axis| axis.bits()),
        "speed_bits": particle.velocity().bits(),
        "position_bits": particle.float_position().map(|axis| axis.bits()),
        "color": particle.start_rgb(),
        "color_index": particle.color_index(),
        "color_accumulator_bits": particle.color_accumulator().bits(),
        "remaining": particle.lifetime_remaining(),
    })
}
