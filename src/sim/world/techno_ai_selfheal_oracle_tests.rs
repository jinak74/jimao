use super::*;
use crate::rules::ini_parser::IniFile;
use serde_json::Value;

fn int(value: &Value, key: &str) -> i32 {
    value[key].as_i64().unwrap() as i32
}
