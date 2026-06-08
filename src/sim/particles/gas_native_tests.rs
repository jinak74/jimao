use super::*;
use crate::map::bridge_facts::{BRIDGE_FLAG_STRUCTURAL, BridgeCellFacts};
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::rules::ruleset::RuleSet;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::gas::spawn_gas_particle;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::rng::SimRng;
use crate::sim::world::UninitContext;
use serde_json::Value;

fn coords(value: &Value) -> IVec3 {
    IVec3::from_array(serde_json::from_value(value.clone()).unwrap())
}
fn bits(value: &Value) -> NativeF32Bits {
    NativeF32Bits::from_bits(u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
}
fn assert_particle(p: &Particle, expected: &Value, name: &str) {
    assert_eq!(
        p.native_unique_id(),
        expected["native_id"].as_i64().unwrap() as i32,
        "{name}: ID"
    );
    assert_eq!(p.coords, coords(&expected["coords"]), "{name}: coordinate");
    assert_eq!(
        p.motion.map(NativeF32Bits::bits),
        expected["direction_bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| bits(x).bits())
            .collect::<Vec<_>>()
            .as_slice(),
        "{name}: motion words"
    );
    assert_eq!(
        p.velocity,
        bits(&expected["velocity_bits"]),
        "{name}: velocity"
    );
    assert_eq!(
        [p.drift_x, p.drift_y, p.drift_z],
        serde_json::from_value::<[i32; 3]>(expected["drift"].clone()).unwrap(),
        "{name}: drift"
    );
    assert_eq!(
        p.lifetime_remaining as u16,
        expected["remaining_ec"].as_u64().unwrap() as u16,
        "{name}: EC"
    );
    assert_eq!(
        p.damage_counter,
        expected["damage_counter"].as_i64().unwrap() as i16,
        "{name}: DC"
    );
    assert_eq!(
        p.animation_state,
        expected["state"].as_u64().unwrap() as u8,
        "{name}: animation"
    );
    assert_eq!(
        p.translucency,
        expected["translucency"].as_u64().unwrap() as u8,
        "{name}: translucency"
    );
    assert_eq!(
        p.marked_for_deletion,
        expected["marked"].as_bool().unwrap(),
        "{name}: terminal"
    );
}
fn assert_system(sim: &Simulation, id: u64, expected: &Value, name: &str) {
    let sys = sim.particle_systems().get(id).unwrap();
    assert_eq!(
        sys.native_unique_id(),
        expected["native_id"].as_i64().unwrap() as i32,
        "{name}"
    );
    assert_eq!(
        sys.lifetime,
        expected["lifetime"].as_i64().unwrap() as i32,
        "{name}"
    );
    assert_eq!(sys.coords, coords(&expected["coords"]), "{name}");
    assert_eq!(
        sys.done_spawning,
        expected["done"].as_bool().unwrap(),
        "{name}"
    );
    assert_eq!(sys.alive(), expected["alive"].as_bool().unwrap(), "{name}");
    assert_eq!(
        sys.in_limbo(),
        expected["limbo"].as_bool().unwrap(),
        "{name}"
    );
    let particles = expected["particles"].as_array().unwrap();
    assert_eq!(sys.particles.len(), particles.len(), "{name}: children");
    for (particle, expected) in sys.particles.iter().zip(particles) {
        assert_eq!(
            sim_type(sim, particle),
            expected["type"].as_str().unwrap(),
            "{name}"
        );
        assert_particle(particle, expected, name);
    }
}
fn sim_type(_sim: &Simulation, p: &Particle) -> &'static str {
    match p.type_id.0 {
        0 => "VirusCloud1",
        1 => "VirusCloudD1",
        _ => panic!("unexpected fixture type"),
    }
}
