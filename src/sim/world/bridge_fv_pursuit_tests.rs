use crate::headless_scenario::{HeadlessScenario, SIM_TICK_MS};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::NavTargetRef;
use crate::sim::world::TickLane;
use crate::sim::world::bridge_test_evidence::{
    load_anytown_concrete, load_anytown_concrete_from_path,
};
use crate::sim::world::sim_construction::resolve_type_handles;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_object_admission::set_logic_order_for_test;
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};
use std::path::Path;

type AmbientAnims = std::collections::BTreeSet<crate::sim::anim_class::AnimId>;

#[path = "bridge_fv_persistence_tests.rs"]
mod persistence;

fn cell(value: &Value) -> (u16, u16) {
    (
        value[0].as_u64().unwrap() as u16,
        value[1].as_u64().unwrap() as u16,
    )
}

fn spawn_fv(scene: &mut HeadlessScenario, xyz: [i32; 3]) -> u64 {
    let runtime = &mut scene.runtime;
    let owner = runtime.simulation.session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let id = runtime
        .simulation
        .spawn_object_with_overlay_registry(
            "FV",
            &owner_name,
            (xyz[0] / 256) as u16,
            (xyz[1] / 256) as u16,
            128,
            &runtime.resources.rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("ordinary FV bank placement");

    let actor = runtime.simulation.substrate.entities.get_mut(id).unwrap();
    actor
        .position
        .set_sub_x_for_test(SimFixed::from_num(xyz[0] % 256));
    actor
        .position
        .set_sub_y_for_test(SimFixed::from_num(xyz[1] % 256));
    actor.position.set_exact_z_leptons_for_test(Some(xyz[2]));
    id
}

fn nav(target: Option<NavTargetRef>) -> Value {
    match target {
        None => Value::Null,
        Some(NavTargetRef::Cell { rx, ry }) => json!([rx, ry]),
        other => panic!("expected Cell NavCom, got {other:?}"),
    }
}

fn coordinate(point: Option<crate::sim::components::DriveCoord>) -> Value {
    point.map_or_else(|| json!([0, 0, 0]), |p| json!([p.x, p.y, p.z]))
}

fn rng_sha(hex: String) -> String {
    let bytes: Vec<_> = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|digits| u8::from_str_radix(std::str::from_utf8(digits).unwrap(), 16).unwrap())
        .collect();
    crate::util::sha256::sha256_hex(&bytes)
}

fn mission_state(actor: &crate::sim::game_entity::GameEntity) -> Value {
    let dispatch = actor.mission.dispatch_timer();
    json!({"mission":actor.mission.current().raw(),
        "queued":actor.mission.queued().raw(),"status":actor.mission.handler_state(),
        "mission_visit_count":actor.mission.ai_counter(),
        "dispatch":[dispatch.start_frame(),dispatch.delay()],
        "rearm":[actor.seldom.rearm_timer.start_frame(),actor.seldom.rearm_timer.duration()]})
}

fn passive_scan_state(actor: &crate::sim::game_entity::GameEntity) -> Value {
    json!({"timer":[actor.passive_scan.timer().start_frame(),actor.passive_scan.timer().duration()],
        "last_frame":actor.passive_scan.last_scan_frame(),
        "acquired":actor.passive_scan.acquired()})
}

fn paid_diagnostic(
    scene: &HeadlessScenario,
    id: u64,
    ambient_anims: &std::collections::BTreeSet<crate::sim::anim_class::AnimId>,
) -> Value {
    let sim = scene.sim();
    let actor = sim.substrate.entities.get(id).unwrap();
    json!({"frame":sim.session.binary_frame(),
        "stable_id":id,
        "game_speed":sim.session.game_options().game_speed,
        "native_id":actor.native_unique_id(),
        "next_native_id":sim.native_unique_ids.as_ref().unwrap().current_raw(),
        "mission":mission_state(actor),
        "passive_scan":passive_scan_state(actor),
        "bullets":sim.projectiles.iter().filter(|(_,b)|b.source_id() == id)
            .map(|(_,b)|b).collect::<Vec<_>>(),
        "anims":sim.substrate.anims.iter().filter(|(id, _)| !ambient_anims.contains(id))
            .map(|(_, anim)|anim).collect::<Vec<_>>(),
        "anim_types":sim.substrate.anims.iter().filter(|(id, _)| !ambient_anims.contains(id))
            .map(|(_, anim)| {
                let name = sim.resolve(anim.type_id());
                json!({"name":name,"native_id":anim.native_unique_id(),
                    "config":scene.runtime.resources.rules.art().anim_runtime_config(name)
                        .map(|c|json!({"raw_shp_frame_count":c.raw_shp_frame_count,
                            "start":c.start,"end":c.end,"loop_start":c.loop_start,
                            "loop_end":c.loop_end,"loop_count":c.loop_count,
                            "rate_logic_frames":c.rate_logic_frames,"normalized":c.normalized}))})
            }).collect::<Vec<_>>(),
        "rng":{"main":sim.main_rng.native_state_hex(),
            "scenario":sim.scenario_rng.native_state_hex(),
            "mapgen":sim.mapgen_rng.native_state_hex()}})
}

fn paid_snapshot(
    scene: &HeadlessScenario,
    id: u64,
    ambient_anims: &std::collections::BTreeSet<crate::sim::anim_class::AnimId>,
) -> Value {
    let sim = scene.sim();
    let actor = sim.substrate.entities.get(id).unwrap();
    let position = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
    let dispatch = actor.mission.dispatch_timer();

    let constructor_drive = crate::sim::movement::DriveLocomotionRuntime::default();
    let drive = actor
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .unwrap_or(&constructor_drive);
    let path = actor.navigation.path_runtime();
    let track_state = json!({
        "movement_timer":[path.movement_timer().start_frame(), path.movement_timer().duration()],
        "blocked_timer":[path.blocked_timer().start_frame(), path.blocked_timer().duration()],
        "residual":drive.track().residual(),
        "target_speed_fixed_bits":drive.target_speed_fraction().to_bits(),
    });
    let cell = sim.resolved_terrain.as_ref().unwrap().cell(87, 54).unwrap();
    let live = sim.overlay_grid.as_ref().unwrap().cell(87, 54);
    let bullets: Vec<_> = sim
        .projectiles
        .iter()
        .filter(|(_, b)| b.source_id() == id)
        .map(|(_, b)| {
            let guidance = b.guidance().expect("physical FV guided missile");
            json!({"native_id":b.native_unique_id(),"alive":1,
            "position":[b.position().x,b.position().y,b.position().z],
            "velocity":[b.velocity().x.bits(),b.velocity().y.bits(),b.velocity().z.bits()],
            "arm_timer":[b.arm_timer().start_frame(),b.arm_timer().duration()],
            "course_locked":guidance.course_locked,"course_frames":guidance.course_frames,
            "closing_frames":guidance.closing_frames,
            "closing_accumulator_bits":guidance.closing_accumulator_bits})
        })
        .collect();
    let anims: Vec<_> = sim.substrate.anims.iter()
        .filter(|(id, _)| !ambient_anims.contains(id))
        .map(|(_, a)| json!({"native_id":a.native_unique_id(),
            "type_name":sim.resolve(a.type_id()),"alive":true,
            "position":[a.world_coord().x,a.world_coord().y,a.world_coord().z],
            "runtime":{"current_frame":a.runtime().current_frame,
                "frame_step":a.runtime().frame_step,"delay_remaining":a.runtime().delay_remaining,
                "rate_reload":a.runtime().rate_reload,
                "frame_timer":[a.runtime().frame_timer.start_frame(),a.runtime().frame_timer.duration()],
                "loop_remaining":a.runtime().loop_remaining,"first_ai_guard":a.runtime().first_ai_guard,
                "constructor_reverse":a.runtime().constructor_reverse,"inactive":a.runtime().inactive,
                "paused":a.runtime().paused}}))
        .collect();
    json!({
        "next_frame":sim.session.binary_frame(),
        "game_speed":sim.session.game_options().game_speed,
        "native_id":actor.native_unique_id(),
        "next_native_id":sim.native_unique_ids.as_ref().unwrap().current_raw(),
        "mission":mission_state(actor),
        "passive_scan":passive_scan_state(actor),
        "actor": {"position":[position.x,position.y,position.z],
            "health":actor.health.current(),"mission":actor.mission.current().raw(),
            "queued":actor.mission.queued().raw(),
            "dispatch":[dispatch.start_frame(),dispatch.delay()],
            "rearm":[actor.seldom.rearm_timer.start_frame(),actor.seldom.rearm_timer.duration()]},
        "nav_cell":nav(actor.navigation.nav_com()),
        "drive_destination":coordinate(actor.locomotor.as_ref().and_then(|l| l.selected_drive_runtime()).and_then(|r| r.retained()).and_then(|d| d.destination())),
        "drive_head":coordinate(actor.locomotor.as_ref().and_then(|l| l.selected_drive_runtime()).and_then(|r| r.retained()).and_then(|d| d.head_to())),
        "track_state":track_state,
        "target_present":actor.attack_target.target().is_some(),
        "live_bullet_positions":bullets.iter().map(|b|b["position"].clone()).collect::<Vec<_>>(),
        "bullets":bullets,"anims":anims,
        "anim_count":sim.substrate.anims.iter().filter(|(id, _)| !ambient_anims.contains(id)).count(),
        "target_cell":{"land":cell.land_type,"zone_type":cell.zone_type,
            "level":cell.level,"tile":cell.final_tile_index,"subtile":cell.final_sub_tile,
            "overlay":live.overlay_id.map_or(-1,i32::from),
            "state":live.overlay_data},
        "rng_sha256":{"main":rng_sha(sim.main_rng.native_state_hex()),"scenario":rng_sha(sim.scenario_rng.native_state_hex()),"mapgen":rng_sha(sim.mapgen_rng.native_state_hex())},
    })
}

fn compare_fields(actual: &Value, expected: &Value, path: &str, errors: &mut Vec<String>) {
    if let Some(object) = actual.as_object() {
        for (key, value) in object {
            compare_fields(value, &expected[key], &format!("{path}/{key}"), errors);
        }
    } else if actual != expected {
        errors.push(format!("{path}: Rust {actual}, native {expected}"));
    }
}

fn retained_behind_animations(scene: &HeadlessScenario) -> AmbientAnims {
    let Some(behind_type) = scene.runtime.resources.rules.general.behind.as_deref() else {
        return AmbientAnims::new();
    };
    let sim = scene.sim();
    sim.substrate
        .anims
        .iter()
        .filter_map(|(id, anim)| {
            let owner_retains_anim = anim
                .owner_entity()
                .and_then(|owner| sim.substrate.entities.get(owner))
                .is_some_and(|owner| owner.behind_anim() == Some(*id));
            (owner_retains_anim
                && sim
                    .resolve(anim.type_id())
                    .eq_ignore_ascii_case(behind_type)
                && !sim.substrate.pending_delete.contains_object(id))
            .then_some(*id)
        })
        .collect()
}

fn prepared_paid_scene(stage: &str, map_path: Option<&Path>) -> (HeadlessScenario, AmbientAnims) {
    use crate::sim::world::bridge_test_evidence::{
        damage_anytown_concrete, repair_anytown_concrete,
    };
    let mut scene = map_path.map_or_else(load_anytown_concrete, load_anytown_concrete_from_path);
    let mut ambient_anims: AmbientAnims = scene
        .sim()
        .substrate
        .anims
        .iter()
        .map(|(id, _)| *id)
        .collect();
    if stage != "healthy" {
        assert!(!damage_anytown_concrete(&mut scene));
    }
    if matches!(stage, "collapsed" | "repaired") {
        assert!(damage_anytown_concrete(&mut scene));
    }
    if stage == "repaired" {
        repair_anytown_concrete(&mut scene);
    }

    for _ in 0..512 {

        let behind_anims = retained_behind_animations(&scene);
        if scene
            .sim()
            .substrate
            .anims
            .iter()
            .all(|(id, _)| ambient_anims.contains(id) || behind_anims.contains(id))
            && scene.sim().substrate.pending_delete.is_empty()
        {
            break;
        }
        scene
            .runtime
            .advance_frame(
                &[],
                SIM_TICK_MS,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
    }
    let behind_anims = retained_behind_animations(&scene);
    assert!(
        scene
            .sim()
            .substrate
            .anims
            .iter()
            .all(|(id, _)| ambient_anims.contains(id) || behind_anims.contains(id)),
        "{stage} prerequisite effects drain"
    );
    assert!(
        scene.sim().substrate.pending_delete.is_empty(),
        "{stage} prerequisite deletions drain"
    );
    ambient_anims.extend(behind_anims);
    (scene, ambient_anims)
}

fn command_paid_fv(
    scene: &mut HeadlessScenario,
    xyz: [i32; 3],
    scenario_seed: u64,
    game_speed: u8,
) -> u64 {
    let sim = &mut scene.runtime.simulation;
    sim.session.set_binary_frame_for_test(0);
    sim.session.set_tick_for_test(0);

    assert!(
        sim.session
            .game_options_mut_for_test()
            .apply_in_game_speed(game_speed)
    );
    *sim.main_rng = crate::sim::rng::SimRng::new(0);
    *sim.mapgen_rng = crate::sim::rng::SimRng::new(0);
    *sim.scenario_rng = crate::sim::rng::SimRng::new(scenario_seed);
    let id = spawn_fv(scene, xyz);

    let runtime = &mut scene.runtime;
    let sim = &mut runtime.simulation;
    sim.session.set_binary_frame_for_test(1);
    let owner = sim.resolve(sim.session.current_house().unwrap()).to_owned();
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            &owner,
            &Command::ForceAttackCell {
                attacker_id: id,
                target_rx: 87,
                target_ry: 54,
            },
            &runtime.resources.rules,
            Some(runtime.resources.rules.overlay_registry()),
            &mut crate::sim::world::FrameEffects::default(),
        ))
        .is_ok()
    );
    id
}
