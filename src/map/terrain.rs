#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing
    )
)]

#[cfg(any(test, feature = "test-support"))]
use std::collections::BTreeMap;

use crate::map::resolved_terrain::ResolvedTerrainGrid;

#[cfg(all(test, tests_map))]
#[path = "terrain_bridge_click_tests.rs"]
mod bridge_click_tests;

#[cfg(all(test, tests_map))]
mod plane_inverse_tests {
}

pub const TILE_WIDTH: f32 = 60.0;

pub const TILE_HEIGHT: f32 = 30.0;

pub const HEIGHT_STEP: f32 = 15.0;

pub const TACTICAL_INVERSE_MAX_SCAN_ATTEMPTS: usize = 180;

pub const TACTICAL_BRIDGE_EDGE_THRESHOLD_PX: i32 = 15;

pub const TACTICAL_BRIDGE_EXTRA_HEIGHT_PX: f32 = 60.0;

const DIR_NORTH: u8 = 0;
const DIR_EAST: u8 = 2;
const DIR_SOUTH: u8 = 4;
const DIR_WEST: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TacticalBridgeCell {
    pub structural: bool,
    pub direction_zero: bool,
}

pub trait TacticalCellLookup: std::fmt::Debug {
    fn cell_level(&self, rx: u16, ry: u16) -> Option<u8>;
    fn bridge_cell(&self, rx: u16, ry: u16) -> Option<TacticalBridgeCell>;
    fn corrected_bridge_base_level(&self, _rx: u16, _ry: u16) -> Option<u8> {
        None
    }

    fn max_cell_level(&self) -> i8;

    fn min_cell_level(&self) -> i8;
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct TacticalCellFixture<'a> {
    pub levels: &'a BTreeMap<(u16, u16), u8>,
    pub bridges: Option<&'a BTreeMap<(u16, u16), TacticalBridgeCell>>,
}

#[cfg(any(test, feature = "test-support"))]
impl TacticalCellLookup for TacticalCellFixture<'_> {
    fn cell_level(&self, rx: u16, ry: u16) -> Option<u8> {
        self.levels.get(&(rx, ry)).copied()
    }
    fn bridge_cell(&self, rx: u16, ry: u16) -> Option<TacticalBridgeCell> {
        self.bridges?.get(&(rx, ry)).copied()
    }
    fn max_cell_level(&self) -> i8 {
        self.levels
            .values()
            .fold(0, |max, &level| max.max(level as i8))
    }
    fn min_cell_level(&self) -> i8 {
        self.levels
            .values()
            .fold(0, |min, &level| min.min(level as i8))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TacticalInverseContext<'a> {
    pub cells: Option<&'a dyn TacticalCellLookup>,
    pub viewport_offset_x: f32,
    pub viewport_offset_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TacticalInverseResult {
    Cell { rx: f32, ry: f32 },
    Fallback { rx: f32, ry: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayfieldPresentationGeometry {
    pub origin_x: f32,
    pub origin_y: f32,
    pub world_width: f32,
    pub world_height: f32,
    pub valid_cell_count: usize,
}

impl PlayfieldPresentationGeometry {

    pub fn from_grid(
        grid: &TerrainGrid,
        bounds: crate::map::playfield::PlayfieldBounds,
    ) -> Option<Self> {
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        let mut valid_cell_count = 0usize;

        for cell in &grid.cells {
            if !bounds.contains_geometry_packed(i32::from(cell.rx), i32::from(cell.ry)) {
                continue;
            }
            let (sx, sy) = iso_to_screen(cell.rx, cell.ry, 0);
            min_x = min_x.min(sx);
            min_y = min_y.min(sy);
            max_x = max_x.max(sx + TILE_WIDTH);
            max_y = max_y.max(sy + TILE_HEIGHT);
            valid_cell_count += 1;
        }

        (valid_cell_count != 0).then_some(Self {
            origin_x: min_x,
            origin_y: min_y,
            world_width: max_x - min_x,
            world_height: max_y - min_y,
            valid_cell_count,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TilePlacement {

    pub uv_origin: [f32; 2],

    pub uv_size: [f32; 2],

    pub pixel_size: [f32; 2],

    pub draw_offset: [f32; 2],
}

pub type UvLookupFn<'a> = Option<&'a dyn Fn(u16, u8, u8) -> Option<TilePlacement>>;

#[derive(Debug, Clone)]
pub struct TerrainCell {

    pub screen_x: f32,

    pub screen_y: f32,

    pub tile_id: u16,

    pub sub_tile: u8,

    pub z: u8,

    pub rx: u16,

    pub ry: u16,

    pub variant: u8,

    pub tint: [f32; 3],

    pub radar_left: [u8; 3],

    pub radar_right: [u8; 3],
}

#[derive(Debug)]
pub struct TerrainGrid {

    pub cells: Vec<TerrainCell>,

    pub world_width: f32,

    pub world_height: f32,

    pub origin_x: f32,

    pub origin_y: f32,

    pub bridge_middle_tiles: Option<crate::map::theater::BridgeMiddleTiles>,

    pub deformation_tiles: Vec<u16>,

    pub ice_tiles: Vec<u16>,
}

pub fn iso_to_screen(rx: u16, ry: u16, z: u8) -> (f32, f32) {
    let sx: f32 = (rx as f32 - ry as f32) * TILE_WIDTH / 2.0 - TILE_WIDTH / 2.0;
    let sy: f32 = (rx as f32 + ry as f32) * TILE_HEIGHT / 2.0 + TILE_HEIGHT / 2.0
        - f32::from(z as i8) * HEIGHT_STEP;
    (sx, sy)
}

pub fn screen_to_iso(screen_x: f32, screen_y: f32) -> (f32, f32) {
    let half_w: f32 = TILE_WIDTH / 2.0;
    let col: f32 = screen_x / half_w;
    let row: f32 = (screen_y - TILE_HEIGHT) / (TILE_HEIGHT / 2.0);
    let rx: f32 = (col + row) / 2.0;
    let ry: f32 = (row - col) / 2.0;
    (rx, ry)
}

pub fn screen_to_plane_leptons(world_x: f32, world_y: f32) -> glam::IVec3 {
    let x = i64::from(world_x.floor() as i32);
    let y = i64::from(world_y.floor() as i32) - i64::from(crate::util::lepton::WORLD_ROW_BIAS_PX);
    const NUMERATOR: i64 = 0x88_88ce;
    const DENOMINATOR: i64 = 1 << 21;
    glam::IVec3::new(
        ((x + 2 * y) * NUMERATOR / DENOMINATOR) as i32,
        ((-x + 2 * y) * NUMERATOR / DENOMINATOR) as i32,
        0,
    )
}

pub fn screen_to_cell_tactical_inverse(
    screen_x: f32,
    screen_y: f32,
    context: TacticalInverseContext<'_>,
) -> TacticalInverseResult {

    let input_x = (screen_x - context.viewport_offset_x).floor();
    let input_y = (screen_y - context.viewport_offset_y).floor();
    let (fallback_rx, fallback_ry) = screen_to_iso(input_x, input_y);

    let terrain_lift = context
        .cells
        .map_or(0, |cells| cells.max_cell_level().max(0) as usize)
        * HEIGHT_STEP as usize;
    let scan_attempts = TACTICAL_INVERSE_MAX_SCAN_ATTEMPTS
        .max(terrain_lift + TACTICAL_BRIDGE_EXTRA_HEIGHT_PX as usize);

    let below_zero_rows = context.cells.map_or(0, |cells| {
        usize::from(cells.min_cell_level().min(0).unsigned_abs()) * HEIGHT_STEP as usize
    });
    let scan_rows = if below_zero_rows == 0 {
        scan_attempts
    } else {
        scan_attempts + 1 + below_zero_rows
    };
    let mut scan_y = input_y + scan_attempts as f32;

    for _ in 0..scan_rows {
        let (candidate_rx, candidate_ry) = screen_to_iso(input_x, scan_y);
        let Some((cell_rx, cell_ry)) = rounded_lookup_cell(candidate_rx, candidate_ry) else {
            scan_y -= 1.0;
            continue;
        };
        let terrain_z = context
            .cells
            .and_then(|cells| cells.cell_level(cell_rx, cell_ry))
            .unwrap_or(0);
        let mut adjusted_scan_y = scan_y - f32::from(terrain_z as i8) * HEIGHT_STEP;

        if let Some(bridge_result) = apply_tactical_bridge_inverse(
            input_x,
            input_y,
            scan_y,
            cell_rx,
            cell_ry,
            terrain_z,
            context,
            &mut adjusted_scan_y,
        ) {
            return bridge_result;
        }

        if adjusted_scan_y <= input_y {
            return TacticalInverseResult::Cell {
                rx: candidate_rx,
                ry: candidate_ry,
            };
        }
        scan_y -= 1.0;
    }

    TacticalInverseResult::Fallback {
        rx: fallback_rx,
        ry: fallback_ry,
    }
}

fn rounded_lookup_cell(rx: f32, ry: f32) -> Option<(u16, u16)> {
    if !rx.is_finite() || !ry.is_finite() || rx < 0.0 || ry < 0.0 {
        return None;
    }
    Some((rx.round() as u16, ry.round() as u16))
}

fn apply_tactical_bridge_inverse(
    input_x: f32,
    input_y: f32,
    scan_y: f32,
    cell_rx: u16,
    cell_ry: u16,
    terrain_z: u8,
    context: TacticalInverseContext<'_>,
    adjusted_scan_y: &mut f32,
) -> Option<TacticalInverseResult> {
    let bridge_cells = context.cells?;
    let bridge = bridge_cells.bridge_cell(cell_rx, cell_ry)?;
    if !bridge.structural {
        return None;
    }

    let dir2 = tactical_bridge_neighbor(bridge_cells, cell_rx, cell_ry, DIR_EAST);
    let dir4 = tactical_bridge_neighbor(bridge_cells, cell_rx, cell_ry, DIR_SOUTH);
    let dir0 = bridge
        .direction_zero
        .then(|| tactical_bridge_neighbor(bridge_cells, cell_rx, cell_ry, DIR_NORTH))
        .flatten();
    let dir6 = (!bridge.direction_zero)
        .then(|| tactical_bridge_neighbor(bridge_cells, cell_rx, cell_ry, DIR_WEST))
        .flatten();

    let dir2_is_bridge = dir2.is_some_and(|b| b.structural);
    let dir4_is_bridge = dir4.is_some_and(|b| b.structural);
    let dir0_open_edge = bridge.direction_zero && !dir0.is_some_and(|b| b.structural);
    let dir6_open_edge = !bridge.direction_zero && !dir6.is_some_and(|b| b.structural);

    let dir2_height = tactical_neighbor_height(bridge_cells, cell_rx, cell_ry, DIR_EAST);
    let dir4_height = tactical_neighbor_height(bridge_cells, cell_rx, cell_ry, DIR_SOUTH);
    let terrain_z_i16 = i16::from(terrain_z as i8);
    let direct_y = if bridge.direction_zero {
        !dir4_is_bridge
    } else {
        !dir4_is_bridge && (terrain_z_i16 - i16::from(dir4_height as i8)).abs() <= 1
    };
    let direct_x = if bridge.direction_zero {
        !dir2_is_bridge && (terrain_z_i16 - i16::from(dir2_height as i8)).abs() <= 1
    } else {
        !dir2_is_bridge
    };

    let (tile_left, ground_ref_y) = iso_to_screen(cell_rx, cell_ry, terrain_z);

    let fixed_base = bridge_cells
        .corrected_bridge_base_level(cell_rx, cell_ry)
        .filter(|&base| base != terrain_z);
    if let Some(base) = fixed_base {
        let lift = f32::from(base as i8) * HEIGHT_STEP + TACTICAL_BRIDGE_EXTRA_HEIGHT_PX;
        let (rx, ry) = screen_to_iso(input_x, input_y + lift);
        if rounded_lookup_cell(rx, ry) == Some((cell_rx, cell_ry)) {
            return Some(TacticalInverseResult::Cell { rx, ry });
        }
    }

    if ground_ref_y <= input_y {
        if direct_y {
            return Some(TacticalInverseResult::Cell {
                rx: cell_rx as f32,
                ry: cell_ry.saturating_add(1) as f32,
            });
        }
        if direct_x {
            return Some(TacticalInverseResult::Cell {
                rx: cell_rx.saturating_add(1) as f32,
                ry: cell_ry as f32,
            });
        }
    }

    if fixed_base.is_some() {
        return None;
    }

    let bridge_ref_x = tile_left + TILE_WIDTH / 2.0;
    let input_x_delta = (input_x - bridge_ref_x) as i32;
    let input_y_delta = (input_y - ground_ref_y) as i32;
    let apply_extra_bridge_lift = if dir0_open_edge {
        input_y_delta - input_x_delta / 2 > TACTICAL_BRIDGE_EDGE_THRESHOLD_PX
    } else if dir6_open_edge {
        input_y_delta + input_x_delta / 2 > TACTICAL_BRIDGE_EDGE_THRESHOLD_PX
    } else {
        true
    };
    if apply_extra_bridge_lift {
        let lift = f32::from(terrain_z as i8) * HEIGHT_STEP + TACTICAL_BRIDGE_EXTRA_HEIGHT_PX;
        *adjusted_scan_y = scan_y - lift;
    }
    None
}

fn tactical_bridge_neighbor(
    bridge_cells: &dyn TacticalCellLookup,
    rx: u16,
    ry: u16,
    direction: u8,
) -> Option<TacticalBridgeCell> {
    let (nx, ny) = tactical_cardinal_neighbor(rx, ry, direction)?;
    bridge_cells.bridge_cell(nx, ny)
}

fn tactical_neighbor_height(cells: &dyn TacticalCellLookup, rx: u16, ry: u16, direction: u8) -> u8 {
    tactical_cardinal_neighbor(rx, ry, direction)
        .and_then(|(rx, ry)| cells.cell_level(rx, ry))
        .unwrap_or(0)
}

fn tactical_cardinal_neighbor(rx: u16, ry: u16, direction: u8) -> Option<(u16, u16)> {
    let (dx, dy) = match direction {
        DIR_NORTH => (0_i32, -1_i32),
        DIR_EAST => (1, 0),
        DIR_SOUTH => (0, 1),
        DIR_WEST => (-1, 0),
        _ => return None,
    };
    let nx = rx as i32 + dx;
    let ny = ry as i32 + dy;
    if nx < 0 || ny < 0 || nx > u16::MAX as i32 || ny > u16::MAX as i32 {
        return None;
    }
    Some((nx as u16, ny as u16))
}

fn painter_depth(cell: &TerrainCell) -> i32 {
    i32::from(cell.rx) + i32::from(cell.ry) + 1 - i32::from(cell.z as i8)
}

fn order_cells_by_painter_depth(cells: &mut Vec<TerrainCell>) {
    let len = cells.len();
    if len < 2 {
        return;
    }
    let mut min_key = i32::MAX;
    let mut max_key = i32::MIN;
    let mut keys = Vec::with_capacity(len);
    for cell in cells.iter() {
        let depth = painter_depth(cell);
        min_key = min_key.min(depth);
        max_key = max_key.max(depth);
        keys.push(depth);
    }
    let span = (max_key as i64 - min_key as i64 + 1) as usize;
    if span > len.saturating_mul(4).max(64) {
        cells.sort_by_key(painter_depth);
        return;
    }
    let mut cursor = vec![0usize; span];
    for &depth in &keys {
        cursor[(depth - min_key) as usize] += 1;
    }
    let mut sum = 0usize;
    for slot in &mut cursor {
        let count = *slot;
        *slot = sum;
        sum += count;
    }
    // dest_of[source] is the slot that source occupies after the stable count.
    // Following that permutation in place keeps the same order without a second
    // copy of every terrain cell.
    let mut dest_of = vec![0usize; len];
    for (index, &depth) in keys.iter().enumerate() {
        let slot = &mut cursor[(depth - min_key) as usize];
        dest_of[index] = *slot;
        *slot += 1;
    }
    for i in 0..len {
        while dest_of[i] != i {
            let j = dest_of[i];
            cells.swap(i, j);
            dest_of.swap(i, j);
        }
    }
}

pub fn build_terrain_grid_from_resolved(
    resolved: &ResolvedTerrainGrid,
    bridge_middle_tiles: Option<crate::map::theater::BridgeMiddleTiles>,
) -> TerrainGrid {
    let mut cells: Vec<TerrainCell> = Vec::with_capacity(resolved.cells().len());
    let mut min_x: f32 = f32::MAX;
    let mut min_y: f32 = f32::MAX;
    let mut max_x: f32 = f32::MIN;
    let mut max_y: f32 = f32::MIN;

    for cell in resolved.iter() {
        let (tile_id, sub_tile) = resolved.presentation_tile(cell);
        let (sx, sy) = iso_to_screen(cell.rx, cell.ry, cell.level);

        cells.push(TerrainCell {
            screen_x: sx,
            screen_y: sy,
            tile_id,
            sub_tile,
            z: cell.level,
            rx: cell.rx,
            ry: cell.ry,
            variant: cell.variant,
            tint: [1.0, 1.0, 1.0],
            radar_left: cell.radar_left,
            radar_right: cell.radar_right,
        });
        min_x = min_x.min(sx);
        min_y = min_y.min(sy);
        max_x = max_x.max(sx + TILE_WIDTH);
        max_y = max_y.max(sy + TILE_HEIGHT);
    }

    order_cells_by_painter_depth(&mut cells);

    TerrainGrid {
        cells,
        world_width: max_x - min_x,
        world_height: max_y - min_y,
        origin_x: min_x,
        origin_y: min_y,
        bridge_middle_tiles,
        deformation_tiles: resolved.deformation_atlas_tiles(),
        ice_tiles: resolved.ice_atlas_tiles(),
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    #[test]
    fn high_terrain_picking_tracks_live_level_bound() {
        let cells = (0..32)
            .flat_map(|ry| {
                (0..32).map(move |rx| {
                    let mut cell =
                        crate::map::resolved_terrain::ResolvedTerrainCell::clear_for_test(rx, ry);
                    cell.level = 12;
                    cell
                })
            })
            .collect();
        let mut terrain = ResolvedTerrainGrid::from_cells(32, 32, cells);
        let cell = terrain.native_cell_identity((16, 16));

        for level in [12, 20, 12] {
            terrain.write_native_cell_level(cell, level);
            let (x, y) = iso_to_screen(16, 16, level);
            let picked = screen_to_cell_tactical_inverse(
                x + TILE_WIDTH / 2.0,
                y + TILE_HEIGHT / 2.0,
                TacticalInverseContext {
                    cells: Some(&terrain),
                    viewport_offset_x: 0.0,
                    viewport_offset_y: 0.0,
                },
            );
            assert_eq!(picked, TacticalInverseResult::Cell { rx: 16.0, ry: 16.0 });
        }
    }

    #[test]
    fn high_terrain_picking_reaches_the_bridge_deck() {
        let levels = (0..32)
            .flat_map(|ry| (0..32).map(move |rx| ((rx, ry), 12)))
            .collect();
        let bridges = (0..32)
            .flat_map(|ry| {
                (0..32).map(move |rx| {
                    (
                        (rx, ry),
                        TacticalBridgeCell {
                            structural: true,
                            direction_zero: true,
                        },
                    )
                })
            })
            .collect();

        let (x, y) = iso_to_screen(16, 16, 16);
        let picked = screen_to_cell_tactical_inverse(
            x + TILE_WIDTH / 2.0,
            y + TILE_HEIGHT / 2.0,
            TacticalInverseContext {
                cells: Some(&TacticalCellFixture {
                    levels: &levels,
                    bridges: Some(&bridges),
                }),
                viewport_offset_x: 0.0,
                viewport_offset_y: 0.0,
            },
        );
        assert_eq!(picked, TacticalInverseResult::Cell { rx: 16.0, ry: 16.0 });
    }

    #[test]
    fn raised_bridge_picking_uses_the_deck_footprint() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{ResolvedTerrainCell, test_flat_cell, test_grid};
        let mut terrain = test_grid(24, 24, |rx, ry| ResolvedTerrainCell {
            level: if (rx, ry) == (10, 8) { 6 } else { 0 },
            ..test_flat_cell(rx, ry)
        });
        let anchor = (10, 10);
        terrain.set_authored_high_bridge_deck(terrain.native_cell_identity((10, 10)), 10);
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new(anchor, 0, true),
            BridgeStampFamily::Nesw,
        );
        let pick = |x, y| {
            let result = screen_to_cell_tactical_inverse(
                x,
                y,
                TacticalInverseContext {
                    cells: Some(&terrain),
                    viewport_offset_x: 0.0,
                    viewport_offset_y: 0.0,
                },
            );
            let (TacticalInverseResult::Cell { rx, ry }
            | TacticalInverseResult::Fallback { rx, ry }) = result;
            rounded_lookup_cell(rx, ry)
        };
        assert_eq!(
            pick(-30.0, 195.0),
            Some((10, 11)),
            "the raised deck's center"
        );
        assert_eq!(
            pick(-30.0, 241.0),
            Some((7, 8)),
            "visible ground beyond the deck"
        );
    }

    #[test]
    fn gsi_04_03b_iso_to_screen_sign_extends_raw_level() {
        let (sx, sy) = iso_to_screen(0, 0, 0xff);
        assert_eq!(sx, -30.0);
        assert_eq!(sy, 30.0, "raw level 0xFF is signed -1");
    }

    #[test]
    fn screen_to_cell_tactical_inverse_returns_initial_fallback_on_scan_cap() {
        let height_map = BTreeMap::new();
        let result = screen_to_cell_tactical_inverse(
            -500.0,
            -500.0,
            TacticalInverseContext {
                cells: Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: None,
                }),
                viewport_offset_x: 0.0,
                viewport_offset_y: 0.0,
            },
        );

        let (rx, ry) = screen_to_iso(-500.0, -500.0);
        assert_eq!(result, TacticalInverseResult::Fallback { rx, ry });
    }

    #[test]
    fn screen_to_cell_tactical_inverse_finds_ground_below_level_zero() {

        let levels: BTreeMap<_, _> = (8..=13u16)
            .flat_map(|rx| (8..=13u16).map(move |ry| ((rx, ry), -3i8 as u8)))
            .collect();
        let inverse = |y| {
            screen_to_cell_tactical_inverse(
                0.0,
                y,
                TacticalInverseContext {
                    cells: Some(&crate::map::terrain::TacticalCellFixture {
                        levels: &levels,
                        bridges: None,
                    }),
                    viewport_offset_x: 0.0,
                    viewport_offset_y: 0.0,
                },
            )
        };

        assert_eq!(
            inverse(375.0),
            TacticalInverseResult::Cell { rx: 10.0, ry: 10.0 }
        );

        assert_eq!(
            inverse(165.0),
            TacticalInverseResult::Cell { rx: 4.5, ry: 4.5 }
        );
    }

    #[test]
    fn tactical_cardinal_neighbor_rejects_direction_eight() {
        assert_eq!(tactical_cardinal_neighbor(10, 10, 8), None);
    }

    #[test]
    #[ignore = "requires RA2_DIR with retail RA2/YR assets"]
    fn gsi_02_11_xmp29u2_clear_fallback_loads_and_selects_all_retail_variants() {
        let ra2_dir = PathBuf::from(
            std::env::var("RA2_DIR").expect("set RA2_DIR to the retail RA2/YR directory"),
        );
        let mut assets = crate::assets::asset_manager::AssetManager::new(
            &ra2_dir,
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        )
        .expect("retail assets");
        let map_bytes = assets.get("XMP29U2.MAP").expect("XMP29U2.MAP asset");
        let map = crate::map::map_file::MapFile::from_bytes(&map_bytes).expect("retail map");
        let theater = crate::map::theater::load_theater(&mut assets, &map.header.theater)
            .expect("urban theater");
        let clear_tile_id = theater.rmg_tiles.clear_tile.expect("Urban ClearTile");
        assert_eq!(clear_tile_id, 0);
        assert_eq!(theater.lookup.variant_count(clear_tile_id), 7);
        assert_eq!(theater.lookup.total_file_count(clear_tile_id), 8);
        let suffixes: Vec<_> = theater
            .lookup
            .variant_filenames(clear_tile_id)
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .collect();
        assert_eq!(
            suffixes,
            (b'a'..=b'g')
                .map(|suffix| format!("clear01{}.urb", char::from(suffix)))
                .collect::<Vec<_>>()
        );
        let bounds = crate::map::playfield::PlayfieldBounds::from_map_header(&map.header);
        let mut selector_cache =
            crate::map::tile_variant_selector::TileVariantSelectorCache::default();
        let mut main_rng = crate::sim::rng::SimRng::new(0);
        let mut raw_draw = || main_rng.next_u32();
        let mut scenario_fill_ranged = |_low, _high| 0;
        let resolved = {
            let mut selector = selector_cache.begin_load(&mut raw_draw);
            let resolved =
                crate::map::resolved_terrain::ResolvedTerrainGrid::build_with_variant_selector(
                    &map,
                    Some(&theater),
                    Some(&assets),
                    None,
                    None,
                    None,
                    true,
                    0,
                    &mut scenario_fill_ranged,
                    &mut selector,
                );
            assert!(selector.generated_table());
            resolved
        };
        let grid = build_terrain_grid_from_resolved(&resolved, None);

        const XMP29U2_NO_TILE: i32 = 0xFFFF;
        let in_bounds_sentinels: Vec<_> = map
            .cells
            .iter()
            .filter(|cell| cell.tile_index == XMP29U2_NO_TILE)
            .filter(|cell| bounds.contains_geometry_packed(i32::from(cell.rx), i32::from(cell.ry)))
            .collect();
        assert_eq!(
            map.cells
                .iter()
                .filter(|cell| cell.tile_index == XMP29U2_NO_TILE)
                .count(),
            164
        );
        assert_eq!(in_bounds_sentinels.len(), 108);

        assert_eq!(grid.cells.len(), resolved.iter().count());

        let needed = HashSet::from([crate::map::theater::TileKey {
            tile_id: clear_tile_id,
            sub_tile: 0,
            variant: 0,
        }]);
        let clear_images = crate::map::theater::load_tile_images(
            &assets,
            &theater.lookup,
            &theater.iso_palette,
            &needed,
        );
        assert!(
            clear_images.contains_key(&crate::map::theater::TileKey {
                tile_id: clear_tile_id,
                sub_tile: 0,
                variant: 0,
            }),
            "ClearTile must be available to the tactical atlas"
        );
        for variant in 0..=7 {
            assert!(
                clear_images.contains_key(&crate::map::theater::TileKey {
                    tile_id: clear_tile_id,
                    sub_tile: 0,
                    variant,
                }),
                "Clear01 variant index {variant} must reach the tactical atlas"
            );
        }

        let owner_metadata = |variant: u8| {
            let filename = theater
                .lookup
                .filename_for_variant(clear_tile_id, variant)
                .expect("contiguous Clear01 owner filename");
            let bytes = assets.get_ref(filename).expect("selected Clear01 TMP");
            let tmp = crate::assets::tmp_file::TmpFile::from_bytes(bytes)
                .expect("selected Clear01 TMP parses");
            let source_sub = crate::map::theater::wrapped_subtile_index(
                0,
                tmp.template_width,
                tmp.template_height,
            )
            .expect("Clear01 sub-tile wraps");
            let tile = tmp.tiles[source_sub]
                .as_ref()
                .expect("selected Clear01 owner has sub-tile zero");
            (
                tile.radar_left,
                tile.radar_right,
                tile.ramp_type,
                tile.height,
                tile.offset_x,
                tile.offset_y,
                tile.has_damaged_data,
            )
        };
        let pristine_cellclass = owner_metadata(0);
        let expected_by_variant: HashMap<_, _> = (0u8..=7)
            .map(|variant| {
                let owner = owner_metadata(variant);
                (variant, (owner.0, owner.1, owner.4, owner.5))
            })
            .collect();

        let presented: HashMap<_, _> = grid
            .cells
            .iter()
            .map(|cell| ((cell.rx, cell.ry), cell))
            .collect();
        let mut high_suffix_sentinels = 0usize;
        for source in in_bounds_sentinels {
            let resolved_cell = resolved
                .cell(source.rx, source.ry)
                .expect("sentinel remains in resolved terrain");
            assert_eq!(source.tile_index, XMP29U2_NO_TILE);
            assert_eq!(resolved_cell.final_tile_index, source.tile_index);

            let rendered = presented
                .get(&(source.rx, source.ry))
                .expect("sentinel reaches presentation grid");
            assert_eq!(rendered.tile_id, clear_tile_id);
            assert_eq!(rendered.sub_tile, 0);
            assert_eq!(rendered.z, source.z);
            let expected = expected_by_variant
                .get(&resolved_cell.variant)
                .expect("selected Clear01 owner metadata");
            assert_eq!(resolved_cell.radar_left, expected.0);
            assert_eq!(resolved_cell.radar_right, expected.1);
            assert_eq!(resolved_cell.slope_type, pristine_cellclass.2);
            assert_eq!(resolved_cell.template_height, pristine_cellclass.3);
            assert_eq!(resolved_cell.render_offset_x, expected.2);
            assert_eq!(resolved_cell.render_offset_y, expected.3);
            assert_eq!(resolved_cell.has_damaged_data, pristine_cellclass.6);
            assert_eq!(rendered.radar_left, expected.0);
            assert_eq!(rendered.radar_right, expected.1);
            high_suffix_sentinels += usize::from(rendered.variant > 4);
        }
        assert!(
            high_suffix_sentinels > 0,
            "at least one in-playfield ClearTile fallback must select e/f/g"
        );
    }
}
