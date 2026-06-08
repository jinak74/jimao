use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{retail_assets, retail_rules_and_art};
use crate::rules::terrain_rules::TerrainRules;
use crate::sim::components::DriveCoord;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::rng::SimRng;
use crate::sim::team_script_vm::reinforcements_tests::reinforcement_world;
use crate::sim::world::ObjectAiCtx;
use crate::util::save_codec;
use serde_json::Value;

fn number(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn assert_member(sim: &Simulation, id: u64, native: &Value) {
    let actor = sim.entities().get(id).unwrap();
    let coord = position_world_coord(&actor.position);
    assert_eq!(
        [coord.x, coord.y, coord.z],
        [
            number(&native["xyz"][0]),
            number(&native["xyz"][1]),
            number(&native["xyz"][2])
        ]
    );
    assert_eq!(actor.ammo().unwrap().current(), number(&native["ammo"]));
    assert_eq!(
        actor.is_warping_in(),
        native["being_warped"].as_bool().unwrap()
    );
    assert_eq!(actor.chrono_warp_delay(), number(&native["delay"]));
    assert_eq!(actor.mission.current().raw(), number(&native["mission"]));
    assert_eq!(actor.mission.queued().raw(), number(&native["queued"]));
    if native.get("target_id").is_some() {
        let expected = native["target_id"].as_i64().unwrap_or(0);
        let target = actor
            .attack_target
            .target()
            .and_then(|target| match target {
                crate::sim::combat::TargetKind::Entity(id) => {
                    sim.entities().get(id).map(|actor| actor.native_unique_id())
                }
                _ => None,
            });
        assert_eq!(target.unwrap_or(0), expected as i32);
    }
    assert_eq!(
        actor.lifecycle.in_limbo(),
        native["limbo"].as_bool().unwrap()
    );
    if let Some(warp) = actor.chrono_warp() {
        assert_eq!(i32::from(warp.state()), number(&native["locomotor_state"]));
        assert_eq!(i32::from(warp.pending_state()), number(&native["pending"]));
        assert_eq!(
            [
                warp.destination().x,
                warp.destination().y,
                warp.destination().z
            ],
            [
                number(&native["warp_destination"][0]),
                number(&native["warp_destination"][1]),
                number(&native["warp_destination"][2])
            ]
        );
        assert_eq!(
            [warp.timer().start_frame(), warp.timer().duration()],
            [
                number(&native["locomotor_timer"][0]),
                number(&native["locomotor_timer"][1])
            ]
        );
    } else {

        assert_eq!(number(&native["locomotor_state"]), 0);
        assert_eq!(number(&native["pending"]), 0);
        assert!(!native["being_warped"].as_bool().unwrap());
    }
    let loco = actor.locomotor.as_ref().unwrap();
    assert_eq!(
        loco.active_kind(),
        crate::rules::locomotor_type::LocomotorKind::Teleport
    );
    assert_eq!(
        loco.piggyback().is_some(),
        native["locomotor_piggyback"].as_bool().unwrap()
    );
    let marked = loco
        .teleport_runtime()
        .unwrap()
        .resolved_destination()
        .unwrap();
    assert_eq!(
        [marked.x, marked.y, marked.z],
        [
            number(&native["locomotor_marked"][0]),
            number(&native["locomotor_marked"][1]),
            number(&native["locomotor_marked"][2])
        ]
    );
    assert_eq!(
        loco.teleport_runtime().unwrap().is_moving(),
        native["locomotor_moving"].as_bool().unwrap()
    );
}
