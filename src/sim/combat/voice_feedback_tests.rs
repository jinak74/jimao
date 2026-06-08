use super::*;
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::components::DriveCoord;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

fn boundary<'a>(row: &'a Value, phase: &str, stream: &str) -> &'a str {
    let key = row[phase]["rng"][stream].as_str().unwrap();
    row["complete_rng_states"][key]["bytes"].as_str().unwrap()
}
