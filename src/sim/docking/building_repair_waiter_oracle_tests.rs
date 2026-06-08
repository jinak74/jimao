use super::*;
use crate::sim::docking::building_dock::try_pending_entry;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::set_unit_null_destination;
use crate::sim::world::object_entry::foot_can_enter;

fn waiter_scene(golden: &Value, case: &Value, control: &Value) -> Scene {
    scene(
        golden,
        &json!({
            "input": case["input"], "unit": "MTNK", "building": "GADEPT",
            "before": control["before"], "rng_before": control["rng_before"],
            "unit_dispatch_before": control["unit_dispatch_before"],
            "foot_before": control["foot_before"]
        }),
    )
}

fn compare_foot(scene: &Scene, expected: &Value) {
    let actor = scene.sim.substrate.entities.get(scene.tank).unwrap();
    let path = actor.navigation.path_runtime();
    let drive = actor
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|runtime| runtime.retained())
        .unwrap();
    let head = drive.head_to().unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    assert_eq!(actor.navigation.path_replay().cursor(), 0);
    let words: Vec<i32> = actor
        .navigation
        .path_replay()
        .directions()
        .iter()
        .map(|&word| if word == u8::MAX { -1 } else { i32::from(word) })
        .chain(std::iter::repeat(-1))
        .take(24)
        .collect();
    assert_eq!(
        json!({
            "movement_timer": [path.movement_timer().start_frame(), path.movement_timer().duration()],
            "blocked_timer": [path.blocked_timer().start_frame(), path.blocked_timer().duration()],
            "retries_left": path.retries_left(), "path_blocked": path.path_blocked(),
            "nav_queue_count": actor.navigation.nav_queue().len(), "path": words,
            "head": [head.x, head.y, head.z], "selector": drive.track().turn_index(),
            "valid": u8::from(drive.track_valid()), "in_playfield": actor.in_playfield(),
            "mission_only": actor.is_mission_only()
        }),
        *expected,
        "original Foot/Drive state projection"
    );
}
