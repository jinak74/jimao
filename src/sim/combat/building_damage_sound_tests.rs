use super::*;
use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::anim_class::update_building_damage_fire;
use crate::sim::components::DriveCoord;
use crate::sim::world::Simulation;
use serde_json::Value;
use std::sync::Arc;

fn recorded_sections(sections: &Value) -> IniFile {
    let mut text = String::new();
    for (section, keys) in sections.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, value) in keys.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    IniFile::from_str(&text)
}

fn coordinate(value: &Value) -> DriveCoord {
    DriveCoord {
        x: value[0].as_i64().unwrap() as i32,
        y: value[1].as_i64().unwrap() as i32,
        z: value[2].as_i64().unwrap() as i32,
    }
}

fn rng_boundary<'a>(history: &'a Value, state: &Value, stream: &str) -> &'a str {
    let key = state["rng"][stream].as_str().unwrap();
    history["audio"]["complete_rng_states"][key]["bytes"]
        .as_str()
        .unwrap()
}
