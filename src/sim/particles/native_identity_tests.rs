use super::{Particle, ParticleSystem};
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::rules::ini_parser::IniFile;
use crate::rules::particle_system_type::ParticleSystemTypeId;
use crate::rules::particle_type::ParticleTypeId;
use crate::rules::ruleset::RuleSet;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::rng::SimRng;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::Simulation;
use glam::IVec3;
use serde_json::Value;
use std::collections::BTreeMap;

fn rules_for(case: &Value) -> RuleSet {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for layer in case["type_layers"].as_array().unwrap() {
        if let Some(layer_sections) = layer["sections"].as_object() {
            for (section, entries) in layer_sections {
                for (key, value) in entries.as_object().unwrap() {
                    sections
                        .entry(section.clone())
                        .or_default()
                        .insert(key.clone(), value.as_str().unwrap().into());
                }
            }
        }
    }
    if let Some(overrides) = case["input"]["system_type_overrides"].as_object() {
        for (key, value) in overrides {
            sections
                .entry("SparkSys".into())
                .or_default()
                .insert(key.clone(), value.as_str().unwrap().into());
        }
    }
    let mut ini = "[ParticleSystems]\n0=SparkSys\n[Particles]\n0=Spark\n".to_owned();
    for (section, entries) in sections {
        ini.push_str(&format!("[{section}]\n"));
        for (key, value) in entries {
            ini.push_str(&format!("{key}={value}\n"));
        }
    }
    RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap()
}

fn assert_rng(sim: &Simulation, expected: &Value) {
    assert_eq!(
        sim.main_rng.native_state_hex(),
        expected["main"].as_str().unwrap()
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected["scenario"].as_str().unwrap()
    );
    assert_eq!(
        sim.mapgen_rng.native_state_hex(),
        expected["mapgen"].as_str().unwrap()
    );
}

fn assert_state(sim: &Simulation, id: u64, expected: &Value) {
    assert_eq!(
        sim.native_unique_ids.as_ref().unwrap().current_raw(),
        expected["native_id_cursor"].as_i64().unwrap() as u32
    );
    let system = sim.particle_systems().get(id).unwrap();
    let native = &expected["systems"][0];
    assert_eq!(
        system.native_unique_id(),
        native["native_id"].as_i64().unwrap() as i32
    );
    assert_eq!(
        serde_json::json!(system.coords.to_array()),
        native["position"]
    );
    assert_eq!(system.lifetime, native["lifetime"].as_i64().unwrap() as i32);
    assert_eq!(
        system.spark_spawn_frames,
        native["spark_spawn_frames"].as_i64().unwrap() as i32
    );
    assert_eq!(
        system.done_spawning,
        native["time_to_die"].as_bool().unwrap()
    );
    assert_eq!(system.in_logic_vector, native["logic"].as_bool().unwrap());
    assert_eq!(
        system.particles.len(),
        native["particle_count"].as_u64().unwrap() as usize
    );
    let logic_ids: Vec<_> = sim
        .live_object_order_snapshot()
        .into_iter()
        .map(|id| sim.particle_systems().get(id).unwrap().native_unique_id())
        .collect();
    assert_eq!(serde_json::json!(logic_ids), expected["logic_native_ids"]);
    for (particle, native) in system
        .particles
        .iter()
        .zip(expected["particles"].as_array().unwrap())
    {
        assert_eq!(
            particle.native_unique_id(),
            native["native_id"].as_i64().unwrap() as i32
        );
        assert_eq!(
            serde_json::json!(particle.coords.to_array()),
            native["position"]
        );
        assert_eq!(
            particle.lifetime_remaining,
            native["remaining_ec"].as_i64().unwrap() as i16
        );
        assert_eq!(
            particle.marked_for_deletion,
            native["time_to_die"].as_bool().unwrap()
        );
        assert_eq!(
            serde_json::json!([
                particle.direction[0].bits(),
                particle.direction[1].bits(),
                particle.direction[2].bits()
            ]),
            native["velocity_bits"]
        );
        assert_eq!(serde_json::json!(particle.start_rgb), native["color"]);
        assert_eq!(
            particle.color_index,
            native["color_index"].as_i64().unwrap() as i32
        );
        let color_hex: String = particle
            .color_accumulator
            .bits()
            .to_le_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(color_hex, native["color_factor_bits"].as_str().unwrap());
        assert_eq!(
            native["logic"], false,
            "children remain system-owned; only the system is in Logic"
        );
    }
}

#[test]
fn stored_system_and_child_native_ids_each_affect_authoritative_hash() {
    let mut sim = Simulation::new();
    let id = sim.substrate.allocate_stable_id();
    let mut system = ParticleSystem::test_fixture(id, ParticleSystemTypeId(0), IVec3::ZERO);
    system
        .particles
        .push(Particle::test_fixture(ParticleTypeId(0), IVec3::ZERO));
    sim.substrate.particle_systems.insert(system);
    let original = sim.state_hash();
    sim.substrate
        .particle_systems
        .get_mut(id)
        .unwrap()
        .native_unique_id = 17;
    assert_ne!(sim.state_hash(), original);
    sim.substrate
        .particle_systems
        .get_mut(id)
        .unwrap()
        .native_unique_id = 0;
    assert_eq!(sim.state_hash(), original);
    sim.substrate
        .particle_systems
        .get_mut(id)
        .unwrap()
        .particles[0]
        .native_unique_id = 17;
    assert_ne!(sim.state_hash(), original);
}
