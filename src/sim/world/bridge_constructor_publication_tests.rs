use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::cell_content::cell_overlay;
use crate::sim::world::object_entry::foot_can_enter;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use serde_json::{Value, json};

fn fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    fixture_with_rules("")
}

fn fixture_with_rules(
    extra: &str,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let mut text = String::from("[Clear]\nWheel=100%\n[Road]\nWheel=100%\n[OverlayTypes]\n");
    for id in 0..=238 {
        text.push_str(&format!("{id}=O{id}\n"));
    }
    for id in 0..=238 {
        text.push_str(&format!("[O{id}]\nNoUseTileLandType=no\n"));
        if id == 7 {
            text.push_str("Overrides=yes\n");
        }
    }
    let mut ini = IniFile::from_str(&text);
    ini.merge(&IniFile::from_str(extra));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let terrain = crate::map::resolved_terrain::bridge_constructor_terrain();
    let mut sim = Simulation::with_seed(31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        terrain,
    );
    *sim.overlay_grid = Some(OverlayGrid::new(33, 33));
    *sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(1000));
    (sim, rules, registry)
}

fn cells(sim: &Simulation) -> Value {
    let grid = sim.resolved_terrain.as_ref().unwrap();
    let overlays = sim.overlay_grid.as_ref().unwrap();
    Value::Array((12..=20).flat_map(|y| (12..=20).filter_map(move |x| {
        let cell = grid.cell(x, y).unwrap();
        let flags = cell.bridge_facts.raw_flags;
        let live = overlays.cell(x, y);
        let overlay = live.overlay_id.map_or(-1, i32::from);
        let state = live.overlay_data;
        let anchor = cell.bridge_facts.native_anchor.map(|id| grid.native_cell_coord(id));
        (flags != 0 || overlay != -1 || state != 0 || anchor.is_some()).then(||
            json!({"coord":[x,y], "flags":flags, "overlay":overlay, "state":state, "anchor":anchor}))
    })).collect())
}

fn dummy(sim: &Simulation) -> Value {
    let grid = sim.resolved_terrain.as_ref().unwrap();
    let fallback = grid.shared_cell_dummy();
    let (overlay, state) = fallback.overlay_identity_state();
    json!({"coord":grid.native_cell_coord(Cell::Dummy), "flags":fallback.raw_flags(),
        "overlay":overlay,"state":state,"anchor_is_self":fallback.native_anchor()==Some(Cell::Dummy)})
}

#[test]
fn live_bridge_constructor_restores_raised_deck_on_steep_slope() {
    let (mut sim, rules, _) = fixture();
    let coord = (16, 16);
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    let anchor = terrain.native_cell_identity((16, 16));

    terrain.set_authored_high_bridge_deck(anchor, 14);
    let cell = terrain.cell_mut_for_test(coord.0, coord.1).unwrap();

    cell.level = 10;
    cell.slope_type = 9;
    assert!(!cell.bridge_facts.has_structural_bridge());

    LivePublication {
        frame_effects: crate::sim::world::FrameEffects::default(),
        sim: &mut sim,
        rules: &rules,
        collapsed: false,
    }
    .construct_bridge_overlay((16, 16), 24, -1)
    .unwrap();

    let terrain = sim.resolved_terrain.as_ref().unwrap();
    assert_eq!(
        cell_overlay(
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            anchor
        )
        .overlay_id,
        Some(24)
    );
    assert_eq!(terrain.corrected_high_bridge_deck_level(coord), Some(14));
}

#[test]
fn live_bridge_constructor_queue_respects_terminal_admission_and_other_objects() {
    let (mut sim, rules, _registry) = fixture();

    sim.session.set_binary_frame_for_test(1);
    for (index, requested) in [(16, 16), (17, 16)].into_iter().enumerate() {
        let mut host = LivePublication {
            frame_effects: crate::sim::world::FrameEffects::default(),
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
        };
        host.construct_bridge_overlay(requested, 24, -1).unwrap();
        let id = 100 + index as u64;
        let mut object =
            crate::sim::game_entity::GameEntity::test_default(id, "E1", "Americans", 16, 16);
        object.set_type_ref_for_test(sim.interner.intern("E1"));
        object.set_owner_for_test(sim.interner.intern("Americans"));

        object.seldom.sight.set_vision_range_for_test(0);
        sim.substrate.entities.insert(object);
        sim.reveal(id);
        if index == 0 {
            sim.uninit(id);
        } else {
            sim.substrate.pending_delete.queue_object(id);
        }
    }
    let retained_cells = cells(&sim);
    let retained_dummy = dummy(&sim);
    *sim.quit_requested = true;
    sim.advance_tick(&[], None, None, None, 67);
    assert_eq!(sim.substrate.pending_delete.overlay_count(), 2);
    assert_eq!(sim.load_objects.registry_counts(), [2; 5]);
    assert!(sim.substrate.entities.get(100).is_some());
    assert!(sim.substrate.pending_delete.contains_object(&100));
    assert!(sim.substrate.pending_delete.contains_object(&101));
    *sim.quit_requested = false;
    sim.advance_tick(&[], None, None, None, 67);
    assert_eq!(sim.substrate.pending_delete.overlay_count(), 0);
    assert_eq!(sim.load_objects.registry_counts(), [0; 5]);
    assert!(sim.substrate.entities.get(100).is_none());
    assert!(sim.substrate.entities.get(101).is_some());
    assert_eq!(sim.substrate.pending_delete.object_ids(), vec![101]);
    assert_eq!(cells(&sim), retained_cells);
    assert_eq!(dummy(&sim), retained_dummy);
    assert_eq!(sim.native_unique_ids.as_ref().unwrap().current_raw(), 1002);
}

#[test]
fn sparse_native_sight_indexes_real_cells_and_keeps_diagnostics_read_only() {
    let (mut sim, _, _) = fixture();
    sim.session.set_binary_frame_for_test(1);
    *sim.fog = crate::sim::vision::FogState::new(33, 33);
    let owner = sim.interner.intern("Americans");

    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let type_ref = sim.interner.intern("E1");
    let mut object =
        crate::sim::game_entity::GameEntity::test_default(101, "E1", "Americans", 16, 16);
    object.set_type_ref_for_test(type_ref);
    object.set_owner_for_test(owner);
    sim.substrate.entities.insert(object);
    assert!(matches!(
        sim.reveal(101),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    let admission = &sim.fog.sight_admissions_for_test()[&(101, owner)];
    assert!(admission.latched && !admission.cells.is_empty());
    let cached_geometry = (admission.origin, admission.radius);
    let terrain = sim.resolved_terrain.as_ref().unwrap();
    assert!(
        admission
            .cells
            .iter()
            .all(|&(x, y)| terrain.cell(x, y).is_some()),
        "a sparse native hole selects Dummy, never a rectangular sight-count slot"
    );
    let retained_dummy = dummy(&sim);
    let query = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
    sim.fog.assert_sight_projection_consistent(Some(&query));
    assert_eq!(
        dummy(&sim),
        retained_dummy,
        "diagnostics cannot stamp the retained Dummy"
    );
    sim.advance_tick(&[], None, None, None, 67);
    let admission = &sim.fog.sight_admissions_for_test()[&(101, owner)];
    assert!(admission.latched);
    assert_eq!((admission.origin, admission.radius), cached_geometry);
}

#[test]
fn live_bridge_constructor_restamp_updates_the_state_byte_axis() {
    let (mut sim, rules, _registry) = fixture();
    let render = |sim: &Simulation| {
        crate::sim::bridge_state::cell_render_state(
            sim.overlay_grid.as_ref().unwrap().cell(16, 16),
            sim.resolved_terrain
                .as_ref()
                .unwrap()
                .cell(16, 16)
                .unwrap()
                .bridge_facts
                .raw_flags,
        )
    };
    {
        let mut host = LivePublication {
            frame_effects: crate::sim::world::FrameEffects::default(),
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
        };
        host.construct_bridge_overlay((16, 16), 25, -1).unwrap();
    }
    assert_eq!(render(&sim).map(|(_, axis)| axis), Some(Axis::EW));
    let mut host = LivePublication {
        frame_effects: crate::sim::world::FrameEffects::default(),
        sim: &mut sim,
        rules: &rules,
        collapsed: false,
    };
    host.construct_bridge_overlay((16, 16), 24, -1).unwrap();
    let selected = host.lookup((16, 16));
    assert_eq!(host.state(selected), 0);
    assert_eq!(render(&sim).map(|(_, axis)| axis), Some(Axis::NS));
    assert_eq!(
        sim.overlay_grid.as_ref().unwrap().cell(16, 16).overlay_id,
        Some(24)
    );
}
