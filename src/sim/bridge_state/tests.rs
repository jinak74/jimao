use super::*;
use crate::map::resolved_terrain::{
    BridgeDirection, BridgeLayer, ResolvedTerrainCell, ResolvedTerrainGrid,
};
use crate::map::tube_facts::{TubeFact, TubeId};
use crate::rules::terrain_rules::LandType;
use crate::sim::overlay_grid::{OverlayCell, OverlayGrid};

include!("record_native_tests.rs");
include!("gap_restamp_tests.rs");

#[test]
fn playfield_retail_high_bridge_walks_make_native_records_monotone() {
    assert!(
        HIGH_BRIDGE_WALK_DIRECTION
            .iter()
            .copied()
            .filter(|direction| *direction >= 0)
            .all(|direction| matches!(direction, 2 | 4))
    );
}

fn make_bridge_terrain() -> ResolvedTerrainGrid {
    const BRIDGE_SET_START: u16 = 100;
    const EAST_WALK_SLOT: i32 = 6;
    let mut cells = Vec::with_capacity(5);
    for rx in 0..5u16 {
        let on_bridge = (1..=3).contains(&rx);
        let is_record_tile = rx == 0 || rx == 3;
        cells.push(ResolvedTerrainCell {
            final_tile_index: if is_record_tile {
                i32::from(BRIDGE_SET_START) + EAST_WALK_SLOT
            } else {
                0
            },
            final_sub_tile: if is_record_tile { 4 } else { 0 },
            ground_walk_blocked: on_bridge,
            zone_type: if on_bridge { 6 } else { 0 },
            has_bridge_deck: on_bridge,
            bridge_walkable: on_bridge,
            bridge_transition: rx == 1 || rx == 3,
            bridge_deck_level: if on_bridge { 4 } else { 0 },
            bridge_facts: crate::map::bridge_facts::BridgeCellFacts {
                raw_flags: if on_bridge {
                    crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                } else {
                    0
                },
                ..Default::default()
            },
            ..crate::map::resolved_terrain::test_flat_cell(rx, 0)
        });
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(5, 1, cells);
    terrain.test_set_high_bridge_set_starts(Some(BRIDGE_SET_START), None);
    terrain
}

fn make_low_bridge_terrain() -> ResolvedTerrainGrid {
    let mut tubes = Vec::new();
    let cells = make_bridge_terrain()
        .iter()
        .cloned()
        .map(|mut cell| {
            if (1..=3).contains(&cell.rx) {
                cell.bridge_deck_level = cell.level;
                cell.bridge_layer = Some(BridgeLayer {
                    deck_level: cell.level,
                    direction: BridgeDirection::Low,
                });
                cell.land_type = LandType::Tunnel.as_index();
                let tube_id = TubeId(tubes.len() as u16);
                tubes.push(TubeFact::auto_low_bridge((cell.rx, cell.ry), 2));
                cell.tube_index = Some(tube_id);
            }
            cell
        })
        .collect();
    ResolvedTerrainGrid::from_cells_with_tubes(5, 1, cells, tubes)
}

fn make_bridge_with_bridgeheads_terrain() -> ResolvedTerrainGrid {
    let mut cells = Vec::new();
    for rx in 0..5u16 {
        let is_body = rx == 2;
        let is_head = rx == 1 || rx == 3;
        cells.push(ResolvedTerrainCell {
            ground_walk_blocked: is_body,
            has_bridge_deck: is_body,
            bridge_walkable: is_body || is_head,
            bridge_transition: is_head,
            bridge_deck_level: if is_body || is_head { 4 } else { 0 },
            ..crate::map::resolved_terrain::test_flat_cell(rx, 0)
        });
    }
    ResolvedTerrainGrid::from_cells(5, 1, cells)
}

fn high_record_fixture(
    width: u16,
    height: u16,
    bridge_set_start: Option<u16>,
    wood_bridge_set_start: Option<u16>,
    mut configure: impl FnMut(&mut ResolvedTerrainCell),
) -> ResolvedTerrainGrid {
    let mut template = make_bridge_terrain().cell(4, 0).unwrap().clone();
    template.final_tile_index = 0;
    template.final_sub_tile = 0;
    template.has_bridge_deck = false;
    template.bridge_walkable = false;
    template.bridge_transition = false;
    template.bridge_deck_level = 0;
    template.bridge_facts = Default::default();

    let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
    for ry in 0..height {
        for rx in 0..width {
            let mut cell = template.clone();
            cell.rx = rx;
            cell.ry = ry;
            configure(&mut cell);
            cells.push(cell);
        }
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
    terrain.test_set_high_bridge_set_starts(bridge_set_start, wood_bridge_set_start);
    terrain
}

#[test]
fn bridgeheads_stay_bridge_walkable_when_a_legacy_body_is_destroyed() {
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::pathfinding::PathGrid;

    let mut terrain = make_bridge_with_bridgeheads_terrain();

    let mut overlays = OverlayGrid::new(terrain.width(), terrain.height());
    overlays.cell_mut_for_test(2, 0).overlay_id = Some(0x18);
    let path = PathGrid::from_resolved_terrain_with_bridges(&terrain, Some(&overlays));
    for rx in [1u16, 2, 3] {
        assert!(path.is_walkable_on_layer(rx, 0, MovementLayer::Bridge));
    }

    terrain
        .cell_mut_for_test(2, 0)
        .unwrap()
        .bridge_facts
        .raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_DESTROYED_OR_RAMP;
    overlays.cell_mut_for_test(2, 0).overlay_data = 0;
    let path = PathGrid::from_resolved_terrain_with_bridges(&terrain, Some(&overlays));
    assert!(path.is_walkable_on_layer(1, 0, MovementLayer::Bridge));
    assert!(path.is_walkable_on_layer(3, 0, MovementLayer::Bridge));
    assert!(!path.is_walkable_on_layer(2, 0, MovementLayer::Bridge));
}

fn render_overlay(overlay: Option<u8>, state_byte: u8) -> OverlayCell {
    OverlayCell {
        overlay_id: overlay,
        overlay_data: state_byte,
        ..Default::default()
    }
}

#[test]
fn repaired_overlay_renders_even_with_a_destroyed_state_byte() {

    assert_eq!(
        cell_render_state(
            &render_overlay(Some(0xCD), 0),
            BRIDGE_FLAG_DESTROYED_OR_RAMP
        ),
        Some((DamageState::Healthy { variant: 0 }, Axis::NS))
    );
}

#[test]
fn destroyed_stamp_hides_a_state_byte_identity() {

    assert_eq!(
        cell_render_state(
            &render_overlay(Some(0x18), 0),
            BRIDGE_FLAG_DESTROYED_OR_RAMP
        ),
        None
    );

    assert_eq!(
        cell_render_state(&render_overlay(Some(0x18), 0), 0),
        Some((DamageState::Healthy { variant: 0 }, Axis::NS))
    );
    assert_eq!(
        cell_render_state(&render_overlay(Some(0x18), 0), BRIDGE_FLAG_STRUCTURAL),
        Some((DamageState::Healthy { variant: 0 }, Axis::NS))
    );

    assert_eq!(
        cell_render_state(&render_overlay(Some(0x19), 15), BRIDGE_FLAG_STRUCTURAL),
        Some((DamageState::Damaged, Axis::EW))
    );

    assert_eq!(
        cell_render_state(&render_overlay(None, 0), BRIDGE_FLAG_STRUCTURAL),
        None
    );
    assert_eq!(cell_render_state(&render_overlay(Some(0xE7), 0), 0), None);
    assert_eq!(cell_render_state(&render_overlay(Some(0x64), 0), 0), None);
    assert_eq!(
        cell_render_state(&render_overlay(Some(0x18), 18), BRIDGE_FLAG_STRUCTURAL),
        None
    );
}

#[test]
fn gsi_04_12_topology_concrete_and_wood_membership_build_records() {
    let terrain = high_record_fixture(4, 2, Some(100), Some(200), |cell| {
        let base = if cell.ry == 0 { 100 } else { 200 };
        if cell.rx == 0 || cell.rx == 2 {
            cell.final_tile_index = base + 6;
            cell.final_sub_tile = 4;
        }
        if cell.rx == 1 {
            cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        }
    });

    let state = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 300);
    let records = state.endpoint_records();
    assert_eq!(records.len(), 2);
    assert_eq!(
        (records[0].endpoint_a, records[0].endpoint_b),
        ((0, 0), (2, 0))
    );
    assert_eq!(
        (records[1].endpoint_a, records[1].endpoint_b),
        ((0, 1), (2, 1))
    );
    assert!(records.iter().all(|record| record.active));
}

#[test]
fn gsi_04_12_topology_uses_final_subtile_and_requires_active_set_base() {
    let exact = high_record_fixture(4, 1, Some(100), None, |cell| {
        cell.source_sub_tile = 1;
        cell.template_height = 9;
        if cell.rx == 0 || cell.rx == 2 {
            cell.final_tile_index = 106;
            cell.final_sub_tile = 4;
        }
    });
    assert_eq!(
        BridgeRuntimeState::from_resolved_terrain(&exact, true, 300)
            .endpoint_records()
            .len(),
        1
    );

    let wrong_subtile = high_record_fixture(4, 1, Some(100), None, |cell| {
        if cell.rx == 0 || cell.rx == 2 {
            cell.final_tile_index = 106;
            cell.final_sub_tile = if cell.rx == 0 { 3 } else { 4 };
        }
    });
    assert!(
        BridgeRuntimeState::from_resolved_terrain(&wrong_subtile, true, 300)
            .endpoint_records()
            .is_empty()
    );

    let no_base = high_record_fixture(4, 1, None, None, |cell| {
        if cell.rx == 0 || cell.rx == 2 {
            cell.final_tile_index = 106;
            cell.final_sub_tile = 4;
        }
    });
    assert!(
        BridgeRuntimeState::from_resolved_terrain(&no_base, true, 300)
            .endpoint_records()
            .is_empty()
    );
}

#[test]
fn gsi_04_12_topology_structural_gap_preserves_intact_plain_gap_clears_it() {
    let make = |structural: bool| {
        high_record_fixture(4, 1, Some(100), None, |cell| {
            if cell.rx == 0 || cell.rx == 2 {
                cell.final_tile_index = 106;
                cell.final_sub_tile = 4;
            }
            if structural && cell.rx == 1 {
                cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            }
        })
    };

    let intact = BridgeRuntimeState::from_resolved_terrain(&make(true), true, 300);
    assert!(intact.endpoint_records()[0].active);

    let broken = BridgeRuntimeState::from_resolved_terrain(&make(false), true, 300);
    assert!(!broken.endpoint_records()[0].active);

    let mixed_gap = high_record_fixture(5, 1, Some(100), None, |cell| {
        if cell.rx == 0 || cell.rx == 3 {
            cell.final_tile_index = 106;
            cell.final_sub_tile = 4;
        }
        if cell.rx == 2 {
            cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        }
    });
    let mixed = BridgeRuntimeState::from_resolved_terrain(&mixed_gap, true, 300);
    assert!(!mixed.endpoint_records()[0].active);
}

#[test]
fn gsi_04_12_topology_native_diagonal_scan_order_keeps_each_start() {
    let terrain = high_record_fixture(4, 4, Some(100), None, |cell| match (cell.rx, cell.ry) {
        (0, 2) => {
            cell.final_tile_index = 106;
            cell.final_sub_tile = 4;
        }
        (2, 0) | (2, 2) => {
            cell.final_tile_index = 111;
            cell.final_sub_tile = 2;
        }
        _ => {}
    });

    let state = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 300);
    let endpoints: Vec<_> = state
        .endpoint_records()
        .iter()
        .map(|record| (record.endpoint_a, record.endpoint_b))
        .collect();
    assert_eq!(endpoints, vec![((0, 2), (2, 2)), ((2, 0), (2, 2))]);
}

#[test]
fn automatic_shells_do_not_invent_bridge_records() {
    let state = BridgeRuntimeState::from_resolved_terrain(&make_low_bridge_terrain(), true, 300);
    let records = state.endpoint_records();
    assert!(
        records.is_empty(),
        "same-cell Tube exits fail native strict ordinal order"
    );
}

#[test]
fn invalidate_bridge_zones_deactivates_records_near_query() {

    let terrain = make_bridge_terrain();
    let mut state = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 50);
    assert!(state.endpoint_records()[0].active);

    assert!(state.invalidate_bridge_zones(&terrain, (2, 0)));
    assert!(!state.endpoint_records()[0].active);
    assert_eq!(
        state.endpoint_records()[0].bridge_kind,
        BridgeRecordKind::High
    );
    assert!(
        !state.invalidate_bridge_zones(&terrain, (2, 0)),
        "an already inactive record requests no rebuild"
    );
}

#[test]
fn invalidate_bridge_zones_ignores_records_outside_radius() {
    let terrain = make_bridge_terrain();
    let mut state = BridgeRuntimeState::from_resolved_terrain(&terrain, true, 50);
    assert!(!state.invalidate_bridge_zones(&terrain, (2, 4)));
    assert!(state.endpoint_records()[0].active);
}

#[test]
fn bridge_runtime_state_snapshot_round_trip() {
    let state = BridgeRuntimeState::from_resolved_terrain(&make_bridge_terrain(), true, 1500);
    let json = serde_json::to_string(&state).expect("serialize");
    let restored: BridgeRuntimeState = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(restored.endpoint_records(), state.endpoint_records());
    assert_eq!(restored.bridge_strength(), state.bridge_strength());
    assert_eq!(restored.is_destroyable(), state.is_destroyable());
    assert_eq!(
        restored.native_zone_source_size(),
        state.native_zone_source_size()
    );
}

#[test]
fn damage_state_from_byte_ew_range() {
    assert_eq!(
        DamageState::from_state_byte(9),
        Some(DamageState::Healthy { variant: 0 })
    );
    assert_eq!(
        DamageState::from_state_byte(14),
        Some(DamageState::Healthy { variant: 5 })
    );
    assert_eq!(
        DamageState::from_state_byte(0xF),
        Some(DamageState::Damaged)
    );
    assert_eq!(
        DamageState::from_state_byte(0x10),
        Some(DamageState::PartialCollapseB)
    );
    assert_eq!(
        DamageState::from_state_byte(0x11),
        Some(DamageState::PartialCollapseA)
    );
}

fn hut_terrain() -> ResolvedTerrainGrid {
    let mut grid = crate::map::resolved_terrain::test_grid(
        16,
        16,
        crate::map::resolved_terrain::test_flat_cell,
    );
    grid.test_set_high_bridge_set_starts(Some(100), Some(200));
    grid
}

fn seed_overlay_row(overlays: &mut OverlayGrid, y: u16, xs: std::ops::Range<u16>, overlay: u8) {
    for x in xs {
        overlays.cell_mut_for_test(x, y).overlay_id = Some(overlay);
    }
}

fn hut_overlays() -> OverlayGrid {
    OverlayGrid::new(16, 16)
}

#[test]
fn hut_span_scan_finds_a_collapsed_low_anchor() {
    let mut state = hut_overlays();
    seed_overlay_row(&mut state, 6, 0..10, 0x4A);
    seed_overlay_row(&mut state, 6, 8..9, 0x64);

    assert!(
        crate::sim::world::bridge_orchestrator::hut_span_can_repair(&hut_terrain(), &state, (6, 6)),
        "0x64 is the low-side collapsed anchor"
    );
    let mut intact = hut_overlays();
    seed_overlay_row(&mut intact, 6, 0..10, 0x4A);
    assert!(
        !crate::sim::world::bridge_orchestrator::hut_span_can_repair(
            &hut_terrain(),
            &intact,
            (6, 6)
        ),
        "an intact low span offers nothing to repair"
    );
}

#[test]
fn hut_span_scan_stops_at_the_band_edge() {
    let mut state = hut_overlays();
    seed_overlay_row(&mut state, 6, 4..9, 0xCD);
    seed_overlay_row(&mut state, 6, 9..10, 0x00);
    seed_overlay_row(&mut state, 6, 10..13, 0xE7);

    assert!(
        !crate::sim::world::bridge_orchestrator::hut_span_can_repair(
            &hut_terrain(),
            &state,
            (6, 6)
        ),
        "an out-of-band cell ends the walk before the anchor"
    );
}

#[test]
fn hut_span_scan_walks_only_the_last_y_major_seed() {
    let mut state = hut_overlays();
    seed_overlay_row(&mut state, 4, 4..9, 0xCD);
    seed_overlay_row(&mut state, 4, 9..12, 0xCD);
    seed_overlay_row(&mut state, 4, 12..13, 0xE7);
    seed_overlay_row(&mut state, 8, 4..9, 0xCD);

    assert!(
        !crate::sim::world::bridge_orchestrator::hut_span_can_repair(
            &hut_terrain(),
            &state,
            (6, 6)
        ),
        "scanning every cell and accepting any hit is more permissive than the binary"
    );

    let mut reachable = hut_overlays();
    seed_overlay_row(&mut reachable, 4, 4..9, 0xCD);
    seed_overlay_row(&mut reachable, 8, 4..12, 0xCD);
    seed_overlay_row(&mut reachable, 8, 12..13, 0xE7);
    assert!(
        crate::sim::world::bridge_orchestrator::hut_span_can_repair(
            &hut_terrain(),
            &reachable,
            (6, 6)
        ),
        "the surviving seed's own span is walked"
    );
}

#[test]
fn hut_span_scan_walks_ew_class_overlays_along_y() {
    let mut column = hut_overlays();
    for y in 4..14u16 {
        seed_overlay_row(&mut column, y, 6..7, 0xD6);
    }
    seed_overlay_row(&mut column, 13, 6..7, 0xE8);
    assert!(
        crate::sim::world::bridge_orchestrator::hut_span_can_repair(
            &hut_terrain(),
            &column,
            (6, 6)
        ),
        "an EW-class overlay is walked along Y"
    );

    let mut row = hut_overlays();
    seed_overlay_row(&mut row, 6, 4..14, 0xD6);
    seed_overlay_row(&mut row, 6, 14..15, 0xE8);
    assert!(
        !crate::sim::world::bridge_orchestrator::hut_span_can_repair(&hut_terrain(), &row, (6, 6)),
        "walking Y off a single row finds nothing, which is what proves the axis"
    );
}

#[test]
fn hut_span_scan_order_is_y_major_not_x_major() {
    let mut state = hut_overlays();

    seed_overlay_row(&mut state, 6, 8..11, 0xCD);
    seed_overlay_row(&mut state, 6, 11..12, 0xE7);

    seed_overlay_row(&mut state, 8, 6..7, 0xCD);

    assert!(
        !crate::sim::world::bridge_orchestrator::hut_span_can_repair(
            &hut_terrain(),
            &state,
            (6, 6)
        ),
        "Y-major keeps (6, 8), which dead-ends; an X-major scan would keep          (8, 6) and wrongly answer true"
    );
}
