use super::*;
use crate::rules::ares_side_extension::AresSideExtension;
use crate::util::save_codec;
use serde_json::Value;

fn integer(row: &Value, field: &str) -> i32 {
    i32::try_from(row[field].as_i64().unwrap()).unwrap()
}

fn read(state: &mut AresSideState, id: &str, pass: &IniFile, eva: &EvaRegistry) {
    state.read_pass(id, 0, pass, eva, &SideRegisteredTypes::default(), |_| None);
}
