use super::*;
use crate::map::map_file::MapFile;
use crate::map::waypoints::Waypoint;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::dispatch::trigger_action_context;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
use crate::sim::world::intern_rule_type_ids;
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap().try_into().unwrap()
}

fn cell(value: &Value) -> (u16, u16) {
    (int(&value[0]) as u16, int(&value[1]) as u16)
}

fn seeded_rngs(sim: &mut Simulation, data: &Value) {
    let seeds = &data["rng_seed_states"];
    *sim.main_rng = SimRng::from_native_state_hex_for_test(seeds["main"].as_str().unwrap());
    *sim.scenario_rng = SimRng::from_native_state_hex_for_test(seeds["scenario"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(seeds["mapgen"].as_str().unwrap());
}

fn rng_hashes(sim: &Simulation) -> Value {
    let hash = |hex: String| {
        let bytes: Vec<u8> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        crate::util::sha256::sha256_hex(&bytes)
    };
    json!({"main": hash(sim.main_rng.native_state_hex()),
        "scenario": hash(sim.scenario_rng.native_state_hex()),
        "mapgen": hash(sim.mapgen_rng.native_state_hex())})
}

fn state(sim: &Simulation, owner: InternedId, id: InternedId) -> Value {
    let instance = &sim.super_weapons[&owner][&id];

    let saved = serde_json::to_value(instance).unwrap();
    let preferred = sim.houses[&owner].preferred_super_weapon_target();
    json!({"start": instance.charge_start_tick(), "duration": instance.charge_duration(),
        "granted": instance.is_active(), "ready": instance.is_ready(),
        "held": instance.is_suspended(), "custom_recharge": saved["custom_recharge_time"],
        "preferred": [preferred.0 as i16, preferred.1 as i16]})
}

#[path = "trigger_runtime_superweapon_reset_tests.rs"]
mod reset_tests;
