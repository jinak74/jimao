use super::*;
use crate::rules::object_type::ObjectCategory;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::events::has_occurred;
use crate::sim::trigger_runtime::events::register_live_trigger_event;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn categories() -> [(ObjectCategory, &'static str); 4] {
    [
        (ObjectCategory::Building, "building"),
        (ObjectCategory::Infantry, "infantry"),
        (ObjectCategory::Vehicle, "vehicle"),
        (ObjectCategory::Aircraft, "aircraft"),
    ]
}

fn supply_rng(sim: &mut Simulation, states: &Value) {
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(states["scenario"].as_str().unwrap());
    *sim.main_rng = SimRng::from_native_state_hex_for_test(states["main"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(states["mapgen"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, states: &Value) {
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        states["scenario"].as_str().unwrap()
    );
    assert_eq!(
        sim.main_rng.native_state_hex(),
        states["main"].as_str().unwrap()
    );
    assert_eq!(
        sim.mapgen_rng.native_state_hex(),
        states["mapgen"].as_str().unwrap()
    );
}
