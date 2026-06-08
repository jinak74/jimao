use crate::headless_scenario::{HeadlessScenario, SIM_TICK_MS};
use crate::rules::terrain_rules::LandType;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::world::bridge_test_evidence::{
    assert_navigation_fields_equal, damage_shrapnel_wood, load_shrapnel, navigation_authority,
    navigation_snapshot, rebuilt_graphs, repair_shrapnel_wood, restored_retail, save_scene,
};
use serde_json::{Value, json};

fn points() -> impl Iterator<Item = (u16, u16)> {
    (51..=67).flat_map(|y| (111..=120).map(move |x| (x, y)))
}

fn export(scene: &HeadlessScenario, phase: &str) {
    let Some(root) = std::env::var_os("JIMAO_WOOD_EXPORT") else {
        return;
    };
    let sim = scene.sim();
    let result = json!({
        "phase":phase, "frame":sim.session.binary_frame(),
        "navigation":navigation_snapshot(sim.zone_grid.as_ref(), sim.resolved_terrain.as_ref(), sim.bridge_state.as_ref(), sim.overlay_grid.as_ref(), sim.session.binary_frame(), sim.session.tick(), phase, points()),
        "entities":sim.entities().values().filter(|e|
            (111..=120).contains(&e.position.rx()) && (51..=67).contains(&e.position.ry())
        ).map(|e| json!({"type":sim.resolve(e.type_ref()),"entity":e})).collect::<Vec<_>>(),
        "rng":{"main":sim.main_rng,"scenario":sim.scenario_rng,"mapgen":sim.mapgen_rng},
    });
    let path = std::path::PathBuf::from(root).with_extension(format!("{phase}.json"));
    serde_json::to_writer_pretty(std::fs::File::create(path).unwrap(), &result).unwrap();
}

fn assert_ground_surface(scene: &HeadlessScenario, collapsed: bool) {
    let sim = scene.sim();
    let terrain = sim.resolved_terrain.as_ref().unwrap();
    for y in 58..=60 {
        for x in 114..=116 {
            let cell = terrain.cell(x, y).unwrap();
            let expected_land = if y == 59 && collapsed {
                LandType::Water
            } else {
                LandType::Road
            };
            assert_eq!(cell.land_type, expected_land.as_index(), "{x},{y}");
            assert_eq!(cell.level, 2);
            assert_eq!(cell.bridge_facts.raw_flags, 0);
            assert!(!cell.bridge_facts.has_structural_bridge());
            assert!(
                !sim.path_grid.as_ref().unwrap().is_walkable_on_layer(
                    x,
                    y,
                    crate::sim::movement::locomotor::MovementLayer::Bridge
                ),
                "ordinary ground wood must never acquire a raised movement layer"
            );
        }
    }
    for hut in [(117, 56), (113, 62)] {
        assert_eq!(
            crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(sim, hut),
            collapsed,
        );
    }
}

#[test]
#[ignore = "requires physical Shrapnel and retail SNOW assets; ordinary firing can take several minutes"]
fn retail_wood_force_fire_collapses_then_engineer_rebuilds() {
    let mut scene = load_shrapnel();
    repair_shrapnel_wood(&mut scene);
    export(&scene, "attack_healthy");
    let runtime = &mut scene.runtime;
    let owner = runtime.simulation.session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let tank = runtime
        .simulation
        .spawn_object_with_overlay_registry(
            "MTNK",
            &owner_name,
            115,
            55,
            128,
            &runtime.resources.rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("ordinary Road firing placement");
    export(&scene, "attack_before_command");
    let command = CommandEnvelope::new(
        owner,
        scene.sim().session.tick() + 1,
        Command::ForceAttackCell {
            attacker_id: tank,
            target_rx: 115,
            target_ry: 59,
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
    let mut prior = scene
        .sim()
        .overlay_grid
        .as_ref()
        .unwrap()
        .cell(115, 59)
        .overlay_id;
    let mut shots = Vec::new();
    let mut transitions = Vec::new();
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
            shots.push(json!({"completed_logic_frame":logic_frame,"shot":format!("{shot:?}"),
                "actor":scene.sim().entities().get(tank),
                "rng":{"main":scene.sim().main_rng,"scenario":scene.sim().scenario_rng,"mapgen":scene.sim().mapgen_rng}}));
        }
        let overlay = scene
            .sim()
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(115, 59)
            .overlay_id;
        if overlay != prior {
            transitions.push(json!({"completed_logic_frame":logic_frame,"overlay":overlay}));
            eprintln!("SHRAPNEL_ATTACK transition frame{logic_frame} {prior:?}->{overlay:?}");
            prior = overlay;
            export(
                &scene,
                if overlay == Some(101) {
                    "attack_collapsed"
                } else {
                    "attack_damaged"
                },
            );
        }
        if overlay == Some(101) {
            collapsed = true;
            break;
        }
    }
    if let Some(root) = std::env::var_os("JIMAO_WOOD_EXPORT") {
        let path = std::path::PathBuf::from(root).with_extension("attack_trace.json");
        serde_json::to_writer_pretty(
            std::fs::File::create(path).unwrap(),
            &json!({"shots":shots,"transitions":transitions}),
        )
        .unwrap();
    }
    assert!(
        collapsed,
        "ordinary retail MTNK firing must reach both admitted low damage stages"
    );
    assert_eq!(transitions.len(), 2);
    assert_ground_surface(&scene, true);
    let source = scene.sim().entities().get(tank).unwrap();
    assert!(source.is_alive());
    assert!(
        source.attack_target.target().is_none(),
        "70D4A0 must detach the Cell before the bullet continuation returns"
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
                .any(|event| event.attacker_id == tank)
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
    assert!(guarding);
    export(&scene, "attack_retired");
    repair_shrapnel_wood(&mut scene);
    assert_ground_surface(&scene, false);
    export(&scene, "attack_repaired");
}
