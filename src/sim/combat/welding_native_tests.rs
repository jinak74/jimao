use super::*;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::ParticleSystem;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::rng::SimRng;
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;
use glam::IVec3;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}
fn xyz(value: &Value) -> IVec3 {
    IVec3::new(int(&value[0]), int(&value[1]), int(&value[2]))
}

type Roles = BTreeMap<String, u64>;

fn target(roles: &Roles, value: &Value) -> Option<TargetKind> {
    value.as_str().map(|role| {
        if role == "cell" {
            TargetKind::Cell(44, 48)
        } else {
            TargetKind::Entity(roles[role])
        }
    })
}

fn target_role(roles: &Roles, target: Option<TargetKind>) -> Value {
    match target {
        None => Value::Null,
        Some(TargetKind::Cell(44, 48)) => json!("cell"),
        Some(TargetKind::Entity(id)) => {
            json!(roles.iter().find(|(_, value)| **value == id).unwrap().0)
        }
        other => panic!("undeclared component target {other:?}"),
    }
}

fn system_state(system: &ParticleSystem, roles: &Roles) -> Value {
    json!({
        "native_id":system.native_unique_id(), "position":system.coords().to_array(),
        "offset":system.offset().to_array(), "target_coords":system.target_coords().to_array(),
        "owner":system.owner_entity().map(|id|roles.iter().find(|(_,value)|**value==id).unwrap().0),
        "retained_target":target_role(roles,system.target_ref()),
        "owner_house_present":system.owner_house().is_some(), "lifetime":system.lifetime(),
        "spark_spawn_frames":system.spark_spawn_frames(), "stage":system.facing(),
        "spawn_timer_f32_bits":system.spawn_timer().bits(), "done":system.done_spawning(),

        "direction_used":false, "particle_count":system.particles().len(),
        "particle_native_ids":system.particles().iter().map(|p|p.native_unique_id()).collect::<Vec<_>>(),
        "alive":system.alive(), "logic":system.in_logic_vector(),
    })
}

fn rng(sim: &Simulation) -> [String; 3] {
    [
        sim.main_rng.native_state_hex(),
        sim.scenario_rng.native_state_hex(),
        sim.mapgen_rng.native_state_hex(),
    ]
}

#[cfg(not(feature = "phobos"))]
fn restore_rng(sim: &mut Simulation, state: &Value) {
    *sim.main_rng = SimRng::from_native_state_hex_for_test(state["main"].as_str().unwrap());
    *sim.scenario_rng = SimRng::from_native_state_hex_for_test(state["scenario"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(state["mapgen"].as_str().unwrap());
}

fn word_hex(bits: u64) -> String {
    bits.to_le_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn native_id(sim: &Simulation, id: u64) -> i32 {
    if let Some(system) = sim.particle_systems().get(id) {
        return system.native_unique_id();
    }
    if let Some(entity) = sim.entities().get(id) {
        return entity.native_unique_id();
    }
    if let Some((particle, _)) = sim.particle_systems().detached_particle(id) {
        return particle.native_unique_id();
    }
    sim.particle_systems()
        .iter()
        .flat_map(|(_, system)| system.particles())
        .find(|particle| particle.stable_id() == id)
        .unwrap()
        .native_unique_id()
}

fn assert_logical_state(sim: &Simulation, roles: &Roles, id: u64, expected: &Value) {
    assert_eq!(
        json!(sim.particle_systems().get(id).is_some()),
        expected["present_in_system_registry"]
    );
    let logic = sim.live_object_order_snapshot();
    assert_eq!(json!(logic.contains(&id)), expected["present_in_logic"]);
    let pending = sim.substrate.pending_delete.object_ids();
    assert_eq!(json!(pending.contains(&id)), expected["pending_system"]);
    for (field, actual) in [
        (
            "system_registry_native_ids",
            sim.particle_systems()
                .iter()
                .map(|(_, system)| system.native_unique_id())
                .collect::<Vec<_>>(),
        ),
        (
            "logic_native_ids",
            logic.iter().map(|&id| native_id(sim, id)).collect(),
        ),
        (
            "pending_native_ids",
            pending.iter().map(|&id| native_id(sim, id)).collect(),
        ),
    ] {
        assert_eq!(json!(actual), expected[field], "{field}");
    }
    assert_eq!(
        sim.entities()
            .get(roles["owner"])
            .unwrap()
            .seldom
            .spark_particle_system
            .system()
            .map(|_| "system"),
        expected["link"]["spark_link"].as_str(),
        "link clears in the original phase"
    );
    assert_eq!(
        sim.native_unique_ids.as_ref().unwrap().current_raw(),
        int(&expected["native_id_cursor"]) as u32
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected["scenario_rng_hex"].as_str().unwrap()
    );
}
