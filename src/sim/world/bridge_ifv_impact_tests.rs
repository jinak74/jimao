use super::*;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::retail_ini_fixture::retail_rules_and_art;
use crate::sim::combat::world_receiver::{ReceiverRun, commit_projectiles};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::projectile::{
    ProjectileCollisionPolicy, ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason,
    ProjectilePayload, ProjectileSpawn, ProjectileTarget, ProjectileTrajectory, ProjectileVelocity,
    ProjectileVisualState, TargetExpiryPolicy,
};
use crate::sim::world::sim_construction::resolve_rule_animation_lists;
use crate::sim::world::sim_object_admission::admit_projectile;

fn coord(value: &Value) -> ProjectileCoord {
    ProjectileCoord::new(
        value[0].as_i64().unwrap() as i32,
        value[1].as_i64().unwrap() as i32,
        value[2].as_i64().unwrap() as i32,
    )
}

fn assert_cells(world: &Simulation, rows: &Value, label: &str) {
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 225);
    for row in rows {
        let xy = serde_json::from_value(row["coord"].clone()).unwrap();
        assert_eq!(snapshot(world, xy), *row, "{label} at {xy:?}");
    }
}
