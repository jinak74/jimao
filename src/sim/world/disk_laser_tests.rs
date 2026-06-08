use super::{
    DeferredDeleteTicket, FrameEffects, LifecycleOutput, LifecycleTestEvent, SimSoundEvent,
    Simulation, TickLane, UninitContext,
};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::retail_ini_fixture::retail_battle_rules_for_map;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::laser::{LaserBirth, LaserColor};
use crate::sim::combat::receiver_fixture::trace_area_visits;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::FacingClass;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::rng::SimRng;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::disk_laser::construct_disk_laser;
use crate::sim::world::disk_laser::disk_laser_observations;
use crate::sim::world::disk_laser::fire_disk_laser;
use crate::sim::world::disk_laser::has_disk_laser;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| int(&value[axis]))
}

fn install_rng(sim: &mut Simulation, expected: &Value) {
    *sim.main_rng = SimRng::from_native_state_hex_for_test(expected["main"].as_str().unwrap());
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(expected["scenario"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(expected["mapgen"].as_str().unwrap());
}

fn rng(sim: &Simulation) -> Value {
    json!({
        "main": sim.main_rng.native_state_hex(),
        "scenario": sim.scenario_rng.native_state_hex(),
        "mapgen": sim.mapgen_rng.native_state_hex(),
    })
}

fn position(sim: &mut Simulation, id: u64, at: &Value) {
    let [x, y, z] = xyz(at);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.position.put_world_xy([x, y]);
    entity.position.set_exact_z_leptons_for_test(Some(z));
}

struct Scene {
    sim: Simulation,
    source: u64,
    target: u64,
    different: u64,
    shots: BTreeMap<String, u64>,
    cursor: u32,
}

fn assert_laser(actual: LaserBirth, expected: &Value, context: &str) {
    let state = &expected["laser"];
    assert_eq!(
        actual.frame,
        int(&expected["frame"]),
        "{context}: birth frame"
    );
    assert_eq!(
        [actual.from.x, actual.from.y, actual.from.z],
        xyz(&state["source"]),
        "{context}: copied source"
    );
    assert_eq!(
        [actual.to.x, actual.to.y, actual.to.z],
        xyz(&state["target"]),
        "{context}: copied target"
    );
    assert_eq!(
        actual.z_adjust,
        int(&state["z_adjust"]),
        "{context}: Z adjustment"
    );
    assert_eq!(
        actual.duration,
        int(&state["duration"]),
        "{context}: duration"
    );
    assert_eq!(actual.width, int(&state["width"]), "{context}: width");
    assert_eq!(
        actual.supported,
        int(&state["supported"]) != 0,
        "{context}: support"
    );
    assert_eq!(
        actual.fade_end.bits(),
        state["fade_end_bits"].as_u64().unwrap() as u32,
        "{context}: fade endpoint"
    );
    let bytes = |key: &str| std::array::from_fn(|axis| int(&state[key][axis]) as u8);
    assert_eq!(
        actual.color,
        LaserColor::Explicit {
            inner: bytes("inner"),
            outer: bytes("outer"),
            spread: bytes("spread")
        },
        "{context}: explicit material"
    );
}

fn snapshot_copy(sim: &Simulation) -> Simulation {
    let bytes = GameSnapshot::save(sim, 0, 0, "Disk component scene", 0);
    GameSnapshot::load(&bytes).unwrap().sim
}

#[test]
fn retail_disk_attack_delivers_without_ordinary_bullet_fire() {
    let Some(retail) = retail_battle_rules_for_map("XMP03T4.MAP") else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let source = sim
        .spawn_object_with_map_overlays("DISK", "Americans", 10, 10, 64, &rules)
        .expect("stock DISK enters through the ordinary constructor");
    let target = sim

        .spawn_object_with_map_overlays("MTNK", "Russians", 16, 10, 0, &rules)
        .expect("full-health stock MTNK");
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let health = sim.substrate.entities.get(target).unwrap().health.current();
    assert_eq!(health, rules.object("MTNK").unwrap().strength);
    let command = CommandEnvelope::new(
        sim.substrate.entities.get(source).unwrap().owner(),
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: source,
            target_id: target,
        },
    );
    let mut runtime = SimRuntime {
        simulation: sim,
        resources: std::sync::Arc::new(SimResources::new(rules)),
    };
    let mut commands = vec![command];
    for frame in 0..300 {
        let output = runtime
            .advance_frame(
                &std::mem::take(&mut commands),
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("ordinary frame");
        assert!(
            output
                .fire_events
                .iter()
                .all(|event| event.attacker_id != source),
            "Disk FireAt reached the ordinary Bullet/report/muzzle tail at frame {frame}"
        );
        let remaining = runtime
            .simulation
            .substrate
            .entities
            .get(target)
            .unwrap()
            .health
            .current();
        if remaining < health {
            assert!(remaining > 0, "the first stock discharge is nonfatal");
            return;
        }
    }
    panic!("ordinary Attack never delivered the first Disk discharge");
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_disk_hit_flashes_and_plays_the_enabled_damage_anim() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for enabled in [false, true] {
        let patch = crate::rules::ini_parser::IniFile::from_str(if enabled {
            "[AudioVisual]\nDiskLaserAnimEnabled=yes\n"
        } else {
            "[AudioVisual]\nDiskLaserAnimEnabled=no\n"
        });
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &patch,
        ) else {
            return;
        };
        let mut rules = retail.rules;

        rules.bind_anim_frame_count_for_test("XGRYMED1", 10);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
        *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
        let source = sim
            .spawn_object_with_map_overlays("DISK", "Americans", 10, 10, 64, &rules)
            .unwrap();
        let target = sim
            .spawn_object_with_map_overlays("MTNK", "Russians", 16, 10, 0, &rules)
            .unwrap();
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        let health = sim.substrate.entities.get(target).unwrap().health.current();
        let warhead = sim.interner.intern("DiskWH");
        let command = CommandEnvelope::new(
            sim.substrate.entities.get(source).unwrap().owner(),
            sim.session.tick() + 1,
            Command::Attack {
                attacker_id: source,
                target_id: target,
            },
        );
        let mut runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        };
        let mut commands = vec![command];
        let mut flashed = false;
        for _ in 0..300 {
            let output = runtime
                .advance_frame(
                    &std::mem::take(&mut commands),
                    67,
                    TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .unwrap();
            flashed |= output.combat_lights.iter().any(|request| {
                matches!(request,
                    crate::sim::combat::CombatLightRequest::Impact { warhead_ref, .. }
                        if *warhead_ref == warhead)
            });
            let sim = &runtime.simulation;
            if sim.substrate.entities.get(target).unwrap().health.current() < health {
                break;
            }
        }
        let sim = &runtime.simulation;
        assert!(flashed, "the hit asks for DiskWH's flash ({enabled})");
        let explosion = sim
            .anims()
            .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "XGRYMED1");
        assert_eq!(explosion, enabled);
    }
}
