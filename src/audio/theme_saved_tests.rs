use super::*;
use serde_json::Value;

fn slots(value: &Value) -> ThemeSlots {
    ThemeSlots {
        active: value[0].as_i64().unwrap() as i32,
        retained: value[1].as_i64().unwrap() as i32,
        pending: value[2].as_i64().unwrap() as i32,
    }
}
