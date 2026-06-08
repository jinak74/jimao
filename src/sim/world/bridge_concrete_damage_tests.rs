use super::*;
use crate::headless_scenario::HeadlessScenario;
use crate::headless_scenario::SIM_TICK_MS;
use crate::rules::terrain_rules::LandType;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::DriveCoord;
use crate::sim::world::bridge_test_evidence::{
    assert_navigation_fields_equal, damage_anytown_concrete, load_anytown_concrete as loaded,
    navigation_authority, rebuilt_graphs, repair_anytown_concrete, restored_retail, save_scene,
};
use serde_json::{Value, json};

fn export(scene: &HeadlessScenario, phase: &str) {
    let Some(root) = std::env::var_os("JIMAO_ANYTOWN_EXPORT") else {
        return;
    };
    let sim = scene.sim();
    let result = json!({
        "phase": phase, "frame": sim.session.binary_frame(),
        "navigation": crate::sim::world::bridge_test_evidence::navigation_snapshot(
            sim.zone_grid.as_ref(), sim.resolved_terrain.as_ref(), sim.bridge_state.as_ref(), sim.overlay_grid.as_ref(), sim.session.binary_frame(), sim.session.tick(), phase, (49..=59).flat_map(|y| (84..=90).map(move |x| (x,y))),
        ),
        "entities": sim.entities().values().filter(|e|
            (84..=90).contains(&e.position.rx()) && (49..=59).contains(&e.position.ry())
        ).map(|e| json!({"type":sim.resolve(e.type_ref()),"entity":e})).collect::<Vec<_>>(),
        "rng": {"main":sim.main_rng,"scenario":sim.scenario_rng,"mapgen":sim.mapgen_rng},
    });
    let path = std::path::PathBuf::from(root).with_extension(format!("{phase}.json"));
    serde_json::to_writer_pretty(std::fs::File::create(path).unwrap(), &result).unwrap();
}


#[test]
#[ignore = "requires unmodified physical Anytown and retail TEMPERATE assets"]
fn retail_concrete_damage_repair_and_restore_publish_navigation() {
    let mut scene = loaded();
    let pristine = scene.sim().resolved_terrain.as_ref().unwrap().clone();
    let mut saved = Vec::new();
    export(&scene, "loaded");
    for (phase, collapsed) in [("damaged", false), ("collapsed", true)] {
        assert_eq!(damage_anytown_concrete(&mut scene), collapsed);
        export(&scene, phase);
        saved.push((
            phase,
            save_scene(&scene, phase),
            navigation_authority(
                scene.sim(),
                (49..=59).flat_map(|y| (84..=90).map(move |x| (x, y))),
            ),
        ));
        for hut in [(85, 58), (89, 51)] {
            assert_eq!(
                crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(scene.sim(), hut),
                collapsed
            );
        }
    }
    repair_anytown_concrete(&mut scene);
    export(&scene, "repaired");
    saved.push((
        "repaired",
        save_scene(&scene, "repaired"),
        navigation_authority(
            scene.sim(),
            (49..=59).flat_map(|y| (84..=90).map(move |x| (x, y))),
        ),
    ));
    for (phase, bytes, expected_navigation) in saved {
        let first = restored_retail(&scene, &pristine, &bytes);
        let mut second = restored_retail(&scene, &pristine, &bytes);
        assert_navigation_fields_equal(
            &navigation_authority(
                &first,
                (49..=59).flat_map(|y| (84..=90).map(move |x| (x, y))),
            ),
            &expected_navigation,
            phase,
        );
        let first_graphs = rebuilt_graphs(&first);
        assert!(
            first_graphs == rebuilt_graphs(&second),
            "{phase} independently rebuilt graphs"
        );
        scene.runtime.simulation = first;
        export(&scene, &format!("restored_{phase}"));

        for frame in 0..40 {
            for _ in 0..2 {
                scene
                    .runtime
                    .advance_frame_for_tooling(&[], SIM_TICK_MS)
                    .unwrap();
                std::mem::swap(&mut scene.runtime.simulation, &mut second);
            }
            assert_eq!(
                scene.sim().state_hash(),
                second.state_hash(),
                "{phase} restored frame{frame}"
            );
        }
        assert!(
            rebuilt_graphs(scene.sim()) == rebuilt_graphs(&second),
            "{phase} restored graph futures"
        );
    }
}

#[test]
#[ignore = "requires unmodified physical Anytown and retail TEMPERATE assets"]
fn retail_concrete_collapse_rechecks_an_incoming_drive_head() {
    let mut scene = loaded();
    let runtime = &mut scene.runtime;
    let sim = &mut runtime.simulation;
    let rules = &runtime.resources.rules;
    let owner = sim.session.current_house().unwrap();
    let owner_name = sim.resolve(owner).to_owned();
    let tank = sim
        .spawn_object_with_overlay_registry(
            "MTNK",
            &owner_name,
            87,
            53,
            0,
            rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("native fixture Road resident");
    let entity = sim.substrate.entities.get_mut(tank).unwrap();
    assert_eq!(entity.health.current(), 300);

    {
        let loco = entity.locomotor.as_mut().unwrap();
        assert!(loco.ensure_installed_track_state());
        assert!(loco.store_track_head(
            crate::sim::movement::track_process::TrackFamily::Drive,
            Some(DriveCoord {
                x: 87 * 256 + 128,
                y: 54 * 256 + 128,
                z: 416,
            })
        ));
    };
    let event = BridgeDamageEvent {
        rx: 87,
        ry: 54,
        damage: 1501,
        warhead_ref: sim.intern("AP"),
        impact_z_leptons: 416,
        is_ion_cannon: false,
    };
    assert!(
        !crate::sim::world::bridge_orchestrator::apply_bridge_damage_events_with_overlay_registry(
            sim,
            rules,
            &[event],
            &mut crate::sim::world::FrameEffects::default(),
        )
    );
    assert_eq!(
        sim.substrate.entities.get(tank).unwrap().health.current(),
        300
    );
    assert_eq!(
        sim.overlay_grid.as_ref().unwrap().cell(87, 54).overlay_id,
        Some(220)
    );
    assert!(
        crate::sim::world::bridge_orchestrator::apply_bridge_damage_events_with_overlay_registry(
            sim,
            rules,
            &[event],
            &mut crate::sim::world::FrameEffects::default(),
        )
    );
    assert_eq!(
        sim.resolved_terrain
            .as_ref()
            .unwrap()
            .cell(87, 54)
            .unwrap()
            .land_type,
        LandType::Water.as_index()
    );
    assert_eq!(
        sim.resolved_terrain
            .as_ref()
            .unwrap()
            .cell(87, 53)
            .unwrap()
            .land_type,
        LandType::Road.as_index()
    );

    assert!(
        !sim.substrate
            .entities
            .get(tank)
            .is_some_and(|e| e.is_alive()),
        "the incoming tank must receive copied-Health C4 before damage returns"
    );
}

fn force_fire_scene() -> (HeadlessScenario, u64, String) {
    let mut scene = loaded();
    let runtime = &mut scene.runtime;
    let owner = runtime.simulation.session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let tank = runtime
        .simulation
        .spawn_object_with_overlay_registry(
            "MTNK",
            &owner_name,
            87,
            50,
            128,
            &runtime.resources.rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("ordinary bank placement");
    export(&scene, "attack_before_command");
    let command = CommandEnvelope::new(
        owner,
        scene.sim().session.tick() + 1,
        Command::ForceAttackCell {
            attacker_id: tank,
            target_rx: 87,
            target_ry: 54,
        },
    );

    scene
        .runtime
        .advance_frame(
            std::slice::from_ref(&command),
            SIM_TICK_MS,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    export(&scene, "attack_command_applied");
    (scene, tank, owner_name)
}

#[test]
#[ignore = "requires unmodified physical Anytown and retail TEMPERATE assets"]
fn retail_force_fire_emits_native_muzzle_from_real_command() {
    let (mut scene, tank, _) = force_fire_scene();
    let (output, draws) = crate::sim::rng::trace_draws(|| {
        scene
            .runtime
            .advance_frame(
                &[],
                SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap()
    });
    if let Some(root) = std::env::var_os("JIMAO_ANYTOWN_EXPORT") {
        let path = std::path::PathBuf::from(root).with_extension("attack_first_tick_draws.json");
        serde_json::to_writer_pretty(std::fs::File::create(path).unwrap(), &draws).unwrap();
    }
    let shot = output
        .fire_events
        .iter()
        .find(|event| event.attacker_id == tank)
        .expect("the first native Logic visit begins firing at frame1");

    assert_eq!(
        (shot.fire_coord.x, shot.fire_coord.y, shot.fire_coord.z),
        (22400, 13077, 516)
    );
    assert_eq!(scene.sim().session.binary_frame(), 2);
    assert_eq!(
        scene
            .sim()
            .entities()
            .get(tank)
            .unwrap()
            .mission
            .ai_counter(),
        1
    );
    export(&scene, "attack_first_tick");
    let mut following = Vec::new();
    for _ in 0..10 {
        let frame = scene.sim().session.binary_frame();
        let before = json!({"main":scene.sim().main_rng,"scenario":scene.sim().scenario_rng,"mapgen":scene.sim().mapgen_rng});
        let (_, draws) = crate::sim::rng::trace_draws(|| {
            scene
                .runtime
                .advance_frame_for_tooling(&[], SIM_TICK_MS)
                .unwrap()
        });
        following.push(json!({"completed_logic_frame":frame,"rng_before":before,
            "draws":draws,"rng_after":{"main":scene.sim().main_rng,"scenario":scene.sim().scenario_rng,"mapgen":scene.sim().mapgen_rng}}));
    }
    if let Some(root) = std::env::var_os("JIMAO_ANYTOWN_EXPORT") {
        let path = std::path::PathBuf::from(root).with_extension("attack_first_impact_draws.json");
        serde_json::to_writer_pretty(std::fs::File::create(path).unwrap(), &following).unwrap();
    }
    export(&scene, "attack_first_impact");
}

#[test]
#[ignore = "requires unmodified physical Anytown and retail TEMPERATE assets"]
fn retail_force_fire_collapses_concrete_then_engineer_rebuilds_it() {
    let (mut scene, tank, _) = force_fire_scene();
    let mut shots = Vec::new();
    let mut transitions = Vec::new();
    let mut prior = Some(216);
    let mut collapsed = false;

    for _ in 0..18_000 {
        let logic_frame = scene.sim().session.binary_frame();
        let output = scene
            .runtime
            .advance_frame(
                &[],
                SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        for shot in output
            .fire_events
            .iter()
            .filter(|shot| shot.attacker_id == tank)
        {
            shots.push(json!({"completed_logic_frame": logic_frame,
                "shot": format!("{shot:?}"),
                "actor": scene.sim().entities().get(tank),
                "rng": {"main":scene.sim().main_rng,"scenario":scene.sim().scenario_rng,"mapgen":scene.sim().mapgen_rng},
            }));
        }
        let overlay = scene
            .sim()
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(87, 54)
            .overlay_id;
        if overlay != prior {
            transitions.push(json!({"completed_logic_frame":logic_frame,"overlay":overlay}));
            eprintln!(
                "ANYTOWN_ATTACK transition frame{} {prior:?}->{overlay:?}",
                logic_frame
            );
            prior = overlay;
            export(
                &scene,
                if overlay == Some(232) {
                    "attack_collapsed"
                } else {
                    "attack_damaged"
                },
            );
        }
        if overlay == Some(232) {
            collapsed = true;
            break;
        }
    }
    if let Some(root) = std::env::var_os("JIMAO_ANYTOWN_EXPORT") {
        let path = std::path::PathBuf::from(root).with_extension("attack_trace.json");
        serde_json::to_writer_pretty(
            std::fs::File::create(path).unwrap(),
            &json!({"shots":shots,"transitions":transitions}),
        )
        .unwrap();
    }
    assert!(
        collapsed,
        "ordinary force fire must reach the concrete damage controller"
    );
    let source = scene.sim().entities().get(tank).unwrap();
    assert!(source.is_alive());
    assert!(
        source.attack_target.target().is_none(),
        "native70D4A0 detaches the collapsed Cell target immediately"
    );
    let mut guarding = false;
    for _ in 0..32 {
        let output = scene
            .runtime
            .advance_frame(
                &[],
                SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        assert!(
            !output
                .fire_events
                .iter()
                .any(|event| event.attacker_id == tank),
            "a detached source must not keep firing at the broken bridge"
        );
        if scene
            .sim()
            .entities()
            .get(tank)
            .unwrap()
            .mission
            .current()
            .known()
            == Some(crate::sim::mission::MissionType::Guard)
        {
            guarding = true;
            break;
        }
    }
    assert!(
        guarding,
        "native Attack null-target return reaches the next Unit Ready/Commence"
    );
    export(&scene, "attack_retired");
    repair_anytown_concrete(&mut scene);
    export(&scene, "attack_repaired");
}
