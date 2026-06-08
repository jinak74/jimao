use super::*;
use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
use serde_json::Value;

fn int(v: &Value) -> i32 {
    v.as_i64().unwrap() as i32
}
