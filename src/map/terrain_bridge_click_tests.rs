use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct Vectors {
    source: String,
    edge_scenarios: Vec<EdgeScenario>,
    inverse_scenarios: Vec<InverseScenario>,
}

#[derive(Deserialize)]
struct EdgeScenario {
    name: String,
    cell: [u16; 2],
    base_height: u8,
    direction_zero: bool,
    structural_cells: Vec<[u16; 2]>,
    height_overrides: Vec<[u16; 3]>,
    cases: Vec<EdgeCase>,
}

#[derive(Deserialize)]
struct EdgeCase {
    world_input: [f32; 2],
    scan_y: f32,
    expected: EdgeExpected,
}

#[derive(Deserialize)]
struct EdgeExpected {
    kind: String,
    adjusted_scan_y: f32,
    cell: Option<[u16; 2]>,
}

#[derive(Deserialize)]
struct InverseScenario {
    name: String,
    base_height: u8,
    bounds: [u16; 4],
    bridge_cells: Vec<[u16; 4]>,
    height_overrides: Vec<[u16; 3]>,
    cases: Vec<InverseCase>,
}

#[derive(Deserialize)]
struct InverseCase {
    name: String,
    world_input: [f32; 2],
    viewport: [f32; 2],
    expected_cell: [u16; 2],
}

#[derive(Debug)]
struct RetailDecks<'a>(crate::map::terrain::TacticalCellFixture<'a>);

impl TacticalCellLookup for RetailDecks<'_> {
    fn cell_level(&self, rx: u16, ry: u16) -> Option<u8> {
        self.0.cell_level(rx, ry)
    }
    fn bridge_cell(&self, rx: u16, ry: u16) -> Option<TacticalBridgeCell> {
        self.0.bridge_cell(rx, ry)
    }
    fn corrected_bridge_base_level(&self, rx: u16, ry: u16) -> Option<u8> {
        self.0.bridge_cell(rx, ry).filter(|cell| cell.structural)?;
        self.0.cell_level(rx, ry)
    }
    fn max_cell_level(&self) -> i8 {
        self.0.max_cell_level()
    }
    fn min_cell_level(&self) -> i8 {
        self.0.min_cell_level()
    }
}

#[test]
fn shifted_bridge_deck_wins_over_its_approach_at_the_deck_center() {
    use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};
    let mut terrain = test_grid(24, 24, |x, y| {
        let mut cell = test_flat_cell(x, y);
        cell.level = match (x, y) {
            (10, 10) => 9,
            (11, 10) => 10,
            _ => 0,
        };
        cell
    });
    terrain.apply_runtime_bridge_mark_stamp(
        BridgeFlagStamp::new((10, 10), 0, true),
        BridgeStampFamily::Nesw,
    );
    let anchor = terrain.native_cell_identity((10, 10));
    terrain.set_authored_high_bridge_deck(anchor, 10);
    let result = screen_to_cell_tactical_inverse(
        0.0,
        180.0,
        TacticalInverseContext {
            cells: Some(&terrain),
            viewport_offset_x: 0.0,
            viewport_offset_y: 0.0,
        },
    );
    assert_eq!(result, TacticalInverseResult::Cell { rx: 10.0, ry: 10.0 });
}

#[test]
fn nonbridge_inverse_quantizes_one_pixel_before_every_decision() {

    for (point, expected, level) in [
        ([150.0, 255.0], [10, 5], 0_u8),
        ([-150.0, 255.0], [5, 10], 0),
        ([150.0, 195.0], [10, 5], 4),
        ([-150.0, 195.0], [5, 10], 4),
    ] {
        let mut heights = BTreeMap::new();
        for x in 0..=24 {
            for y in 0..=24 {
                heights.insert((x, y), level);
            }
        }
        for fraction in [0.0, 0.25, 0.75] {
            let result = screen_to_cell_tactical_inverse(
                point[0] + fraction,
                point[1] + fraction,
                TacticalInverseContext {
                    cells: Some(&crate::map::terrain::TacticalCellFixture {
                        levels: &heights,
                        bridges: None,
                    }),
                    viewport_offset_x: 0.0,
                    viewport_offset_y: 0.0,
                },
            );

            let (rx, ry) = match result {
                TacticalInverseResult::Cell { rx, ry } => {
                    assert_ne!(level, 0);
                    (rx, ry)
                }
                TacticalInverseResult::Fallback { rx, ry } => {
                    assert_eq!(level, 0);
                    (rx, ry)
                }
            };
            assert_eq!([rx.round() as u16, ry.round() as u16], expected);
        }
    }
}
