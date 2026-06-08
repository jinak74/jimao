use super::super::foot_depth::floor_probe;
use super::{TacticalAdmission, geometry, projection_admitted};
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::sim::projectile::{
    ProjectileCollisionPhase, ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload,
    ProjectileSpawn, ProjectileTarget, ProjectileTrajectory, ProjectileVisualState,
    TargetExpiryPolicy, launch, projectile_gravity, projectile_shp_frame,
};
use crate::sim::world::Simulation;
use crate::util::native_x87::NativeF64Bits;
use serde_json::Value;
use std::collections::BTreeSet;

fn coord(value: &Value) -> ProjectileCoord {
    ProjectileCoord::new(
        value[0].as_i64().unwrap() as i32,
        value[1].as_i64().unwrap() as i32,
        value[2].as_i64().unwrap() as i32,
    )
}

fn bits(value: &Value) -> [u64; 3] {
    std::array::from_fn(|axis| u64::from_str_radix(value[axis].as_str().unwrap(), 16).unwrap())
}

fn native_bits(values: [NativeF64Bits; 3]) -> [u64; 3] {
    values.map(|value| value.bits())
}
