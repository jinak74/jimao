use super::*;
use serde_json::Value;

pub(super) fn projected(call: &Value) -> ProjectedLine {
    ProjectedLine {
        from: std::array::from_fn(|i| call["from_point"][i].as_i64().unwrap() as i32),
        to: std::array::from_fn(|i| call["to_point"][i].as_i64().unwrap() as i32),
        z_adjust: [
            call["z_adjust"].as_i64().unwrap() as i32,
            call["z_adjust_end"].as_i64().unwrap() as i32,
        ],
        strength: call["intensity"].as_i64().unwrap() as i32,
    }
}
