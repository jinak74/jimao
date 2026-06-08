use super::*;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::Simulation;
use serde_json::Value;

fn expected_coord(row: &Value, key: &str) -> ProjectileCoord {
    let values = row[key].as_array().unwrap();
    ProjectileCoord::new(
        values[0].as_i64().unwrap() as i32,
        values[1].as_i64().unwrap() as i32,
        values[2].as_i64().unwrap() as i32,
    )
}
