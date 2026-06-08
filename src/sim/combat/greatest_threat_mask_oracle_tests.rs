use super::*;
use crate::sim::house_state::HouseState;
use serde_json::Value;

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn double(row: &Value, key: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(row[key].as_str().unwrap(), 16).unwrap())
}
