use crate::headless_scenario::{HeadlessScenario, SIM_TICK_MS};
use crate::rules::terrain_rules::LandType;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::light_sources::rebuild_lighting_sources_after_load;
use crate::sim::movement::path_batch::batch_path_searches;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::world::Simulation;
use crate::sim::world::command_schedule::queue_commands;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_frame_upkeep::hash_state_every;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::sim::world::sim_state_access::reconstruct_cellclass_dummy_for_map_resize;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use serde_json::{Value, json};

pub(super) fn navigation_snapshot(
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    tick: u64,
    name: &str,
    points: impl IntoIterator<Item = (u16, u16)>,
) -> Value {
    let zones = zone_grid.unwrap();
    let mut copied = zones.clone();
    let base = copied.base_topology_mut_for_test();
    let terrain = resolved_terrain.unwrap();
    let bridges = bridge_state.unwrap();
    let hierarchy = zones
        .hierarchy_for(crate::rules::locomotor_type::MovementZone::Normal)
        .unwrap();
    let side = usize::from(zones.width()) + 1;
    let graphs: Vec<_> = (0..3)
        .map(|level| {
            let graph = hierarchy.level(level).unwrap();
            let records: Vec<_> =
                (0..graph.record_slot_count())
                    .map(|index| {
                        graph.record(index as crate::sim::pathfinding::zone_map::ZoneId).map_or(Value::Null, |record| {
                let edges: Vec<_> = graph.edges(index as crate::sim::pathfinding::zone_map::ZoneId).iter()
                    .map(|edge| [u32::from(edge.neighbor), u32::from(edge.flag)]).collect();
                json!({"parent":record.parent,"zone_type":record.zone_type,"edges":edges})
            })
                    })
                    .collect();
            let padding: Vec<_> = (0..side * side)
                .filter(|index| {
                    index % side >= usize::from(zones.width())
                        || index / side >= usize::from(zones.height())
                })
                .map(|index| graph.native_padding_zone(index))
                .collect();
            json!({"ids":graph.cell_zone_ids(),"padding_ids":padding,"records":records})
        })
        .collect();
    let records: Vec<_> = zones
        .bridge_records()
        .iter()
        .map(|r| {
            json!({
                "a": r.endpoint_a, "b": r.endpoint_b, "active": r.active,
                "kind": if r.is_high() { 0 } else { 1 },
            })
        })
        .collect();
    let mut points: std::collections::BTreeSet<_> = points.into_iter().collect();
    for r in zones.bridge_records() {
        points.extend([r.endpoint_a, r.endpoint_b]);
    }
    let cells: Vec<_> = points.into_iter().filter_map(|(x,y)| {
        let c = terrain.cell(x,y)?;
        let index = usize::from(y) * usize::from(zones.width()) + usize::from(x);
        let cluster = *base.zone_ids().get(index)?;
        Some(json!({
            "coord": [x,y], "level": c.level, "slope": c.slope_type,
            "zone_type": c.zone_type, "land": c.land_type,
            "tile": c.final_tile_index, "subtile": c.final_sub_tile,
            "bridge_flags": c.bridge_facts.raw_flags,
            "overlay": overlays.unwrap().cell(x, y).overlay_id,
            "cached_class": base.movement_classes()[index], "cached_height": base.levels()[index],
            "base_id": cluster, "raw_row7": base.raw_zone_ids_by_row()[7].get(cluster as usize),
        }))
    }).collect();
    json!({
        "name": name,
        "origin": {"boundary":name,"tick":tick,"binary_frame":binary_frame},
        "width": zones.width(), "height": zones.height(),
        "native_size": base.native_bridge_source_size(),
        "classes": base.movement_classes(), "levels": base.levels(), "records": records,
        "graphs": graphs,
        "live_cell_levels": terrain.cells().iter().map(|cell| cell.level).collect::<Vec<_>>(),
        "live_cell_slopes": terrain.cells().iter().map(|cell| cell.slope_type).collect::<Vec<_>>(),
        "live_cell_allocated": terrain.cells().iter().map(|cell| {
            terrain.native_fixed_cell_index(cell.rx as i16, cell.ry as i16).is_some()
        }).collect::<Vec<_>>(),
        "records_match_bridge_authority": zones.bridge_records() == bridges.endpoint_records(),
        "bridge_authority_records": bridges.endpoint_records(),
        "rust": {"base_ids":base.zone_ids(),"raw_rows":base.raw_zone_ids_by_row(),
            "zone_count":base.raw_zone_ids_by_row()[0].len().saturating_sub(1)},
        "cells": cells,
        "dummy": format!("{:?}", terrain.shared_cell_dummy().snapshot()),
    })
}

pub(super) fn restored_retail(
    scenario: &crate::headless_scenario::HeadlessScenario,
    pristine: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    bytes: &[u8],
) -> Simulation {
    use crate::sim::snapshot::GameSnapshot;
    let live = scenario.sim();
    let resources = &scenario.runtime.resources;
    let mut restored = GameSnapshot::load_validated(
        bytes,
        scenario.map.ini.content_hash(),
        resources.rules.simulation_config_hash(),
        &live.session.map_name(),
    )
    .unwrap()
    .sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(live),
    );
    restored.bind_shared_cell_dummy(crate::map::resolved_terrain::SharedCellDummy::fresh());
    reconstruct_cellclass_dummy_for_map_resize(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.substrate.base_reservations,
        restored.resolved_terrain.as_ref(),
        &restored.shared_cell_dummy,
        &mut restored.trigger_runtime,
    );
    restored.restore_after_snapshot_load().unwrap();
    rebuild_caches_after_load(
        &mut restored.interner,
        &restored.terrain_objects,
        &mut restored.resolved_terrain,
        &restored.shared_cell_dummy,
        &mut restored.bridge_explosions,
        &mut restored.metallic_debris,
        &mut restored.terrain_speed_config,
        pristine.clone(),
        *live.terrain_speed_config,
        &resources.rules,
    );
    restored
        .restore_map_authority_after_snapshot_load(
            &resources.rules,
            resources.rules.overlay_registry(),
            None,
        )
        .unwrap();
    resolve_type_handles(
        &mut restored.interner,
        &mut restored.rule_handles,
        &resources.rules,
    );
    rebuild_lighting_sources_after_load(
        &restored.substrate.entities,
        &restored.interner,
        &restored.session,
        &mut restored.lighting_sources,
        &resources.rules,
    );
    restored
}

pub(super) fn save_scene(
    scene: &crate::headless_scenario::HeadlessScenario,
    name: &str,
) -> Vec<u8> {
    crate::sim::snapshot::GameSnapshot::save_validated(
        scene.sim(),
        scene.map.ini.content_hash(),
        scene.runtime.resources.rules.simulation_config_hash(),
        name,
        0,
    )
}

pub(super) fn load_anytown_concrete() -> HeadlessScenario {
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let map = std::env::var("JIMAO_ANYTOWN_MAP").unwrap_or_else(|_| "XMP03T4.MAP".to_owned());
    crate::headless_scenario::load(&retail, &map, 0).unwrap()
}

pub(super) fn load_anytown_concrete_from_path(path: &std::path::Path) -> HeadlessScenario {
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let map = path.to_string_lossy();
    crate::headless_scenario::load(&retail, &map, 0).unwrap()
}

pub(super) fn retail_anytown_map_bytes() -> Vec<u8> {
    use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};

    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let assets = AssetManager::new(&retail, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let loaded =
        crate::map::source::load_map_by_name_or_path_with_assets(&retail, "XMP03T4.MAP", &assets)
            .unwrap();
    let (length, digest) = loaded
        .source
        .physical_identity()
        .expect("retail Anytown has physical map bytes");
    crate::map::source::prepare_transfer_map_source(&loaded.source, &assets)
        .unwrap()
        .read(digest, length)
        .unwrap()
}

pub(super) fn load_shrapnel() -> HeadlessScenario {
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let map = std::env::var("JIMAO_SHRAPNEL_MAP").unwrap_or_else(|_| "XShrapnel.MAP".to_owned());
    crate::headless_scenario::load(&retail, &map, 0x0B21_D6E5).unwrap()
}

pub(super) fn damage_anytown_concrete(scene: &mut HeadlessScenario) -> bool {
    damage_bridge(scene, (87, 54), 416, 1501, "AP")
}

pub(super) fn damage_shrapnel_wood(scene: &mut HeadlessScenario) -> bool {
    damage_bridge(scene, (115, 59), 208, 1501, "AP")
}

fn damage_bridge(
    scene: &mut HeadlessScenario,
    point: (u16, u16),
    z: i32,
    damage: i32,
    warhead: &str,
) -> bool {
    let runtime = &mut scene.runtime;
    let event = crate::sim::bridge_state::BridgeDamageEvent {
        rx: point.0,
        ry: point.1,
        damage,
        warhead_ref: runtime.simulation.intern(warhead),
        impact_z_leptons: z,
        is_ion_cannon: false,
    };
    super::bridge_orchestrator::apply_bridge_damage_events_with_overlay_registry(
        &mut runtime.simulation,
        &runtime.resources.rules,
        &[event],
        &mut crate::sim::world::FrameEffects::default(),
    )
}

#[derive(Debug, Clone, Copy)]
pub enum RetailHighBridgeScene {
    HillsWood,
    PacificConcrete,
    C3MiddleConcrete,
}

pub fn visit_retail_high_bridge_stages(
    kind: RetailHighBridgeScene,
    mut visit: impl FnMut(&str, &HeadlessScenario),
) {
    let (map, target, expected_anchor, impact_z, overlay, hut, start) = match kind {
        RetailHighBridgeScene::HillsWood => (
            "Hills.mmx",
            (64, 69),
            (65, 69),
            1040,
            238,
            (68, 74),
            (66, 76),
        ),
        RetailHighBridgeScene::PacificConcrete => (
            "Pacific.mmx",
            (81, 95),
            (81, 95),
            624,
            24,
            (72, 93),
            (70, 95),
        ),
        RetailHighBridgeScene::C3MiddleConcrete => (
            "C3Y03MD.MAP",
            (91, 50),
            (91, 51),
            416,
            24,
            (81, 54),
            (80, 54),
        ),
    };
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let mut scene = crate::headless_scenario::load(&retail, map, 0x0B21_D6E5).unwrap();
    let facts = |scene: &HeadlessScenario, point: (u16, u16)| {
        scene
            .sim()
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(point.0, point.1)
            .unwrap()
            .bridge_facts
    };
    let live = |scene: &HeadlessScenario, point: (u16, u16)| {
        *scene
            .sim()
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(point.0, point.1)
    };
    let loaded_target = facts(&scene, target);
    assert!(loaded_target.has_structural_bridge());
    let anchor = loaded_target.anchor.expect("loaded bridge anchor").anchor;
    assert_eq!(
        anchor, expected_anchor,
        "{kind:?}: physical anchor relation"
    );
    let loaded_anchor = (facts(&scene, anchor), live(&scene, anchor));
    assert_eq!(loaded_anchor.1.overlay_id, Some(overlay), "{kind:?}");
    assert!(matches!(loaded_anchor.1.overlay_data, 0..=5 | 9..=14));
    visit("loaded", &scene);

    let damage = scene.runtime.resources.rules.bridge_rules.strength + 1;
    let mut saw_damage = false;
    let mut published_collapse = false;
    for _ in 0..8 {
        published_collapse |= damage_bridge(&mut scene, target, impact_z, damage, "HE");
        if !facts(&scene, target).has_structural_bridge() {
            break;
        }
        let damaged_anchor = (facts(&scene, anchor), live(&scene, anchor));
        if !saw_damage && matches!(damaged_anchor.1.overlay_data, 6 | 15) {
            assert_ne!(
                damaged_anchor, loaded_anchor,
                "receiver must publish damage"
            );
            visit("damaged", &scene);
            saw_damage = true;
        }
    }
    assert!(
        saw_damage,
        "{kind:?}: no published damaged state before collapse"
    );
    assert!(
        published_collapse,
        "{kind:?}: receiver must publish collapse"
    );
    assert!(!facts(&scene, target).has_structural_bridge());
    if matches!(kind, RetailHighBridgeScene::C3MiddleConcrete) {

        visit("half-collapsed", &scene);
        let other = (93, 50);
        for _ in 0..8 {
            if !facts(&scene, other).has_structural_bridge() {
                break;
            }
            damage_bridge(&mut scene, other, impact_z, damage, "HE");
        }
        assert!(!facts(&scene, other).has_structural_bridge());
    }
    visit("collapsed", &scene);

    repair_ordinary_bridge(&mut scene, hut, start, &mut ordinary_repair_orders);
    assert!(facts(&scene, target).has_structural_bridge());
    assert_eq!(live(&scene, anchor).overlay_id, Some(overlay), "{kind:?}");
    visit("repaired", &scene);
}

pub fn visit_anytown_concrete_stages(mut visit: impl FnMut(&str, &HeadlessScenario)) {
    visit_anytown_concrete_stages_with_repair_orders(
        |phase, scene| visit(phase, scene),
        ordinary_repair_orders,
    );
}

pub fn visit_anytown_concrete_stages_with_repair_orders(
    mut visit: impl FnMut(&str, &mut HeadlessScenario),
    mut producer: impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    let mut scene = load_anytown_concrete();
    visit("loaded", &mut scene);
    assert!(!damage_anytown_concrete(&mut scene));
    visit("damaged", &mut scene);
    assert!(damage_anytown_concrete(&mut scene));
    visit("collapsed", &mut scene);
    repair_anytown_concrete_with_orders(&mut scene, &mut producer);
    visit("repaired", &mut scene);
}

pub(super) fn repair_anytown_concrete(scene: &mut HeadlessScenario) {
    repair_anytown_concrete_with_orders(scene, &mut ordinary_repair_orders);
}

fn repair_anytown_concrete_with_orders(
    scene: &mut HeadlessScenario,
    producer: &mut impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    repair_ordinary_bridge(scene, (89, 51), (89, 50), producer);
    assert_repaired_ground_row(scene, 86..=88, 54, 214..=217);
}

pub(super) fn repair_shrapnel_wood(scene: &mut HeadlessScenario) {
    repair_shrapnel_wood_with_orders(scene, &mut ordinary_repair_orders);
}

fn repair_shrapnel_wood_with_orders(
    scene: &mut HeadlessScenario,
    producer: &mut impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    repair_ordinary_bridge(scene, (117, 56), (117, 55), producer);
    assert_repaired_ground_row(scene, 114..=116, 59, 83..=86);
}

pub fn visit_shrapnel_wood_stages(mut visit: impl FnMut(&str, &HeadlessScenario)) {
    visit_shrapnel_wood_stages_with_repair_orders(
        |phase, scene| visit(phase, scene),
        ordinary_repair_orders,
    );
}

pub fn visit_shrapnel_wood_stages_with_repair_orders(
    mut visit: impl FnMut(&str, &mut HeadlessScenario),
    mut producer: impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    let mut scene = load_shrapnel();
    visit("loaded", &mut scene);
    repair_shrapnel_wood_with_orders(&mut scene, &mut producer);
    visit("healthy", &mut scene);
    assert!(!damage_shrapnel_wood(&mut scene));
    visit("damaged", &mut scene);
    assert!(damage_shrapnel_wood(&mut scene));
    visit("collapsed", &mut scene);
    repair_shrapnel_wood_with_orders(&mut scene, &mut producer);
    visit("repaired", &mut scene);
}

fn ordinary_repair_orders(
    sim: &Simulation,
    _rules: &crate::rules::ruleset::RuleSet,
    engineer: u64,
    hut: u64,
) -> Vec<CommandEnvelope> {
    vec![CommandEnvelope::new(
        sim.entities().get(engineer).unwrap().owner(),
        sim.session.tick() + 1,
        Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: hut,
        },
    )]
}

fn repair_ordinary_bridge(
    scene: &mut HeadlessScenario,
    hut_coord: (u16, u16),
    start: (u16, u16),
    producer: &mut impl FnMut(
        &Simulation,
        &crate::rules::ruleset::RuleSet,
        u64,
        u64,
    ) -> Vec<CommandEnvelope>,
) {
    let owner = scene.sim().session.current_house().unwrap();
    let owner_name = scene.sim().resolve(owner).to_owned();
    assert!(crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(scene.sim(), hut_coord));
    let runtime = &mut scene.runtime;
    let hut = runtime
        .simulation
        .entities()
        .values()
        .find_map(|e| {
            (runtime.simulation.resolve(e.type_ref()) == "CABHUT"
                && (e.position.rx(), e.position.ry()) == hut_coord)
                .then_some(e.stable_id())
        })
        .unwrap();

    let engineer = runtime
        .simulation
        .spawn_object_with_overlay_registry(
            "ENGINEER",
            &owner_name,
            start.0,
            start.1,
            0,
            &runtime.resources.rules,
            runtime.resources.rules.overlay_registry(),
        )
        .expect("ordinary Engineer bank placement");
    let orders = producer(&runtime.simulation, &runtime.resources.rules, engineer, hut);
    assert!(
        !orders.is_empty(),
        "collapsed bridge input must produce a repair order"
    );
    queue_commands(
        &runtime.simulation.session,
        &mut runtime.simulation.pending_commands,
        &runtime.simulation.local_commands,
        &runtime.simulation.dispatch_reserved_slots,
        &mut runtime.simulation.frame_command_admissions,
        *runtime.simulation.replaying_recorded_commands,
        orders,
    );
    let mut consumed = false;
    let mut published = false;
    for _ in 0..1200 {
        let due = take_due_commands(
            &scene.runtime.simulation.session,
            &mut scene.runtime.simulation.pending_commands,
        );
        let output = scene
            .runtime
            .advance_frame(
                &due,
                SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        published |= output.tick.bridge_state_changed;
        if scene
            .sim()
            .entities()
            .get(engineer)
            .is_none_or(|e| !e.lifecycle.object_alive())
        {
            consumed = true;
            eprintln!(
                "BRIDGE_ENGINEER hut{hut_coord:?} consumed frame{}",
                scene.sim().session.binary_frame() - 1
            );
            break;
        }
    }
    assert!(
        consumed,
        "ordinary Engineer must enter the hut and be consumed"
    );
    assert!(
        published,
        "ordinary repair must publish the bridge mutation to the frame output"
    );
    assert!(!crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(scene.sim(), hut_coord));
}

fn assert_repaired_ground_row(
    scene: &HeadlessScenario,
    width: std::ops::RangeInclusive<u16>,
    y: u16,
    overlays: std::ops::RangeInclusive<u8>,
) {
    for x in width {
        let c = scene
            .sim()
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(x, y)
            .unwrap();
        assert!(
            scene
                .sim()
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(x, y)
                .overlay_id
                .is_some_and(|id| overlays.contains(&id))
        );
        assert_eq!(c.land_type, LandType::Road.as_index());
        assert!(!c.bridge_facts.has_structural_bridge());
    }
}

pub(super) fn assert_navigation_fields_equal(actual: &Value, expected: &Value, phase: &str) {
    let mismatched: Vec<_> = expected
        .as_object()
        .unwrap()
        .keys()
        .filter(|key| actual[*key] != expected[*key])
        .collect();
    assert!(
        mismatched.is_empty(),
        "{phase} retained navigation fields differ: {mismatched:?}"
    );
}

pub(super) fn rebuilt_graphs(sim: &Simulation) -> Value {
    crate::sim::world::bridge_test_evidence::navigation_snapshot(
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.bridge_state.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        sim.session.tick(),
        "restored",
        [],
    )["graphs"]
        .take()
}

pub(super) fn navigation_authority(
    sim: &Simulation,
    points: impl IntoIterator<Item = (u16, u16)>,
) -> Value {
    let mut result = crate::sim::world::bridge_test_evidence::navigation_snapshot(
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.bridge_state.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        sim.session.tick(),
        "saved",
        points,
    );

    result.as_object_mut().unwrap().remove("dummy");
    result.as_object_mut().unwrap().remove("origin");

    result.as_object_mut().unwrap().remove("graphs");
    result
}
