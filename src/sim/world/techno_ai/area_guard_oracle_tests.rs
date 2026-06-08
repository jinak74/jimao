use super::*;
use crate::sim::command::{
    Command, CommandRecord, MegaMissionOrder, MegaMissionRecord, MegaMissionTarget,
};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::command_schedule::pending_command_snapshot;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::command_schedule::take_frame_commands_for_test;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;

fn streams(row: &Value, state: &Value) -> Value {
    let mut value = json!({});
    for name in ["main", "scenario", "mapgen"] {
        let reference = state["rng"][name].as_str().unwrap();
        let bytes = row["complete_rng_states"][reference]["bytes"]
            .as_str()
            .unwrap();
        value[name] = serde_json::to_value(SimRng::from_native_state_hex_for_test(bytes)).unwrap();
    }
    value
}

fn pointer(value: &Value) -> Value {
    Value::String(format!("0x{:x}", value.as_u64().unwrap()))
}
