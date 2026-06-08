use crate::map::rmg::x87::TruncF64;
use crate::util::native_x87::X87Chop53;

use super::blob::BlobCtx;
use super::meander;
use super::shore::{self, BlockPlacement, ShoreCtx, place_block};

const VARIANT_SCALE_BITS: u64 = 0x3E18_0000_0018_0000;
const VARIANT_MAX: u32 = 5;

const SUB_TILE_SCALE_BITS: u64 = 0x3E10_0000_0010_0000;
const SUB_TILE_MAX: u32 = 3;

const PLATEAU_STEP_DENSITY: f32 = 0.003;

const PLATEAU_DILATE_RINGS: i32 = 2;

pub(crate) const JUMP_CELLS: i32 = 12;

pub(crate) struct BridgeArgs {

    pub region: i32,

    pub heading_dir: usize,

    pub first: (i32, i32),
    pub last: (i32, i32),

    pub pool_dims: (i32, i32),
}

struct Layout {

    clearance: [i32; 4],

    fill_near: [i32; 4],

    fill_far: [i32; 4],

    clamp: [i32; 4],

    seed: (i32, i32),
}

fn layout(args: &BridgeArgs, full: i32) -> Layout {
    let (fx, fy) = args.first;
    let (lx, ly) = args.last;
    match args.heading_dir {
        0 => {
            let (ax, ay) = (fx, fy);
            let span = lx - ax;
            Layout {
                clearance: [ax - 2, ay - 12, span + 5, 12],
                fill_near: [ax, ay - 4, span + 1, 4],
                fill_far: [ax, ay - 12, span + 1, 8],
                clamp: [0, ay - 4, full, full - (ay - 4)],
                seed: (ax, ay - 4),
            }
        }
        2 => {
            let (ax, ay) = (fx, fy);
            let span = ly - ay;
            Layout {
                clearance: [ax + 1, ay - 2, 12, span + 5],
                fill_near: [ax + 1, ay, 4, span + 1],
                fill_far: [ax + 5, ay, 8, span + 1],
                clamp: [0, 0, ax + 4, full],
                seed: (ax + 5, ay),
            }
        }
        4 => {
            let (ax, ay) = (lx, ly);
            let span = fx - ax;
            Layout {
                clearance: [ax - 2, ay + 1, span + 5, 12],
                fill_near: [ax, ay + 1, span + 1, 4],
                fill_far: [ax, ay + 5, span + 1, 8],
                clamp: [0, 0, full, ay + 4],
                seed: (ax, ay + 1),
            }
        }
        _ => {
            let (ax, ay) = (lx, ly);
            let span = fy - ay;
            Layout {
                clearance: [ax - 12, ay - 2, 12, span + 5],
                fill_near: [ax - 4, ay, 4, span + 1],
                fill_far: [ax - 12, ay, 8, span + 1],
                clamp: [ax - 4, 0, full - (ax - 4), full],
                seed: (ax - 4, ay),
            }
        }
    }
}

fn scaled_draw(ctx: &mut BlobCtx<'_>, scale_bits: u64, max: u32) -> u32 {
    let scale = TruncF64::from_f64(f64::from_bits(scale_bits));
    loop {
        let value = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(ctx.rng.next_u32()))
                .mul(scale)
                .to_f64(),
        ) as u32;
        if value <= max {
            return value;
        }
    }
}

fn fill_water(ctx: &mut BlobCtx<'_>, rect: [i32; 4], region: i32) {
    for y in rect[1]..rect[1] + rect[3] {
        for x in rect[0]..rect[0] + rect[2] {
            if !ctx.scratch.in_diamond(x, y) {

                continue;
            }
            let variant = scaled_draw(ctx, VARIANT_SCALE_BITS, VARIANT_MAX);
            let sub = scaled_draw(ctx, SUB_TILE_SCALE_BITS, SUB_TILE_MAX);
            let cell = ctx.grid.cell_native_mut(x, y);
            cell.tile = ctx.ids.water_base + variant as i32;
            cell.sub_tile = sub as u8;
            ctx.scratch.get_mut(x, y).region = region;
        }
    }
}

pub(crate) fn build(ctx: &mut BlobCtx<'_>, args: &BridgeArgs) -> bool {
    let layout = layout(args, ctx.grid.whole_extent());

    let [cx, cy, cw, ch] = layout.clearance;
    for y in cy..cy + ch {
        for x in cx..cx + cw {
            if !ctx.scratch.in_diamond(x, y) {
                continue;
            }
            if ctx.scratch.get(x, y).region != 0 {
                return false;
            }
            if !ctx.ids.is_clear(ctx.grid.cell_native(x, y).tile) {
                return false;
            }
        }
    }

    fill_water(ctx, layout.fill_near, args.region);

    let arm = meander::MeanderArgs {
        tag: args.region,
        step_density: PLATEAU_STEP_DENSITY,
        rect: layout.clamp,
        reference: layout.seed,
        claim_frontier: false,
        pool_dims: args.pool_dims,
    };
    if !meander::grow_meander_arm(ctx, &arm) {
        return false;
    }

    let shore_ok = {
        let mut shore_ctx = ShoreCtx {
            grid: ctx.grid,
            scratch: ctx.scratch,
            ids: ctx.ids,
            blocks: ctx.blocks,
            rng: ctx.rng,
        };
        shore::run(&mut shore_ctx, args.region, false)
    };
    if !shore_ok {
        return false;
    }

    if !meander::dilate_chained(ctx, args.region, PLATEAU_DILATE_RINGS, None, layout.clamp) {
        return false;
    }

    for ((x, y), cell) in ctx.grid.cells_in_native_order_mut() {
        if ctx.scratch.get(x, y).region == args.region {
            cell.level = cell.level.wrapping_add(4);
        }
    }

    fill_water(ctx, layout.fill_far, args.region);

    stamp_waterfall_pieces(ctx, args, &layout);
    true
}

const SENTINEL: i32 = crate::map::rmg::tiles::TILE_UNASSIGNED;

const LEVEL_STEP: u8 = 4;

fn waterfall_piece(tile: i32, origin: (i32, i32), level: u8, region: i32) -> BlockPlacement {
    BlockPlacement {
        tile,
        origin,
        level,
        window: (0, 0x10000),
        region,
        keep: false,
    }
}

fn flank(ctx: &mut BlobCtx<'_>, x: i32, y: i32, region: i32) {
    if !ctx.scratch.in_diamond(x, y) {
        return;
    }
    let cell = ctx.grid.cell_native_mut(x, y);
    cell.tile = SENTINEL;
    cell.level = cell.level.wrapping_add(LEVEL_STEP);
    cell.sub_tile = 0;
    ctx.scratch.get_mut(x, y).region = region;
}

fn stamp_waterfall_pieces(ctx: &mut BlobCtx<'_>, args: &BridgeArgs, _layout: &Layout) {
    let base = ctx.ids.cliffs.waterfall_bases()[args.heading_dir / 2];
    if base < 0 {

        return;
    }
    let region = args.region;
    let (fx, fy) = args.first;
    let (lx, ly) = args.last;

    let middle = |remaining: i32| {
        if remaining & 1 == 0 {
            (base + 2, 2)
        } else {
            (base + 1, 1)
        }
    };

    match args.heading_dir {
        0 => {
            let (ax, ay) = (fx, fy);
            let span = lx - ax;
            let level = ctx.grid.cell_native(ax - 2, ay - 8).level;
            for (tile, origin) in [
                (base, (ax - 2, ay - 6)),
                (base + 3, (ax + span + 1, ay - 6)),
            ] {
                let piece = waterfall_piece(tile, origin, level, region);
                let _ = place_block(ctx.grid, ctx.scratch, ctx.ids, ctx.blocks, piece);
            }
            ctx.grid.cell_native_mut(ax - 1, ay - 6).tile = SENTINEL;
            ctx.grid.cell_native_mut(ax + span + 1, ay - 6).tile = SENTINEL;
            for i in 1..=(span + 3) {
                let cell = ctx.grid.cell_native_mut(ax - 2 + i, ay - 6);
                cell.level = cell.level.wrapping_sub(LEVEL_STEP);
            }
            flank(ctx, ax - 3, ay - 5, region);
            flank(ctx, ax + span + 3, ay - 5, region);
            let (mut i, mut remaining) = (0, span + 1);
            while i < span + 1 {
                let (tile, width) = middle(remaining);
                let piece = waterfall_piece(tile, (ax + i, ay - 5), level, region);
                let _ = place_block(ctx.grid, ctx.scratch, ctx.ids, ctx.blocks, piece);
                i += width;
                remaining -= width;
            }
        }
        2 => {
            let (ax, ay) = (fx, fy);
            let span = ly - ay;
            let south = ay + span + 1;
            let level = ctx.grid.cell_native(ax + 7, south).level;
            for (tile, origin) in [(base, (ax + 5, south)), (base + 3, (ax + 5, ay - 2))] {
                let piece = waterfall_piece(tile, origin, level, region);
                let _ = place_block(ctx.grid, ctx.scratch, ctx.ids, ctx.blocks, piece);
            }
            flank(ctx, ax + 5, south + 2, region);
            flank(ctx, ax + 5, ay - 3, region);
            let (mut i, mut remaining) = (0, span + 1);
            while i < span + 1 {
                let (tile, width) = middle(remaining);
                let piece = waterfall_piece(tile, (ax + 5, south - (i + width)), level, region);
                let _ = place_block(ctx.grid, ctx.scratch, ctx.ids, ctx.blocks, piece);
                i += width;
                remaining -= width;
            }
        }
        4 => {
            let (ax, ay) = (lx, ly);
            let span = fx - ax;
            let row = ay + 5;
            let level = ctx.grid.cell_native(ax - 2, ay + 7).level;
            for (tile, origin) in [(base, (ax - 2, row)), (base + 3, (ax + span + 1, row))] {
                let piece = waterfall_piece(tile, origin, level, region);
                let _ = place_block(ctx.grid, ctx.scratch, ctx.ids, ctx.blocks, piece);
            }
            flank(ctx, ax - 3, row, region);
            flank(ctx, ax + span + 3, row, region);
            let (mut i, mut remaining) = (0, span + 1);
            while i < span + 1 {
                let (tile, width) = middle(remaining);
                let piece = waterfall_piece(tile, (ax + i, row), level, region);
                let _ = place_block(ctx.grid, ctx.scratch, ctx.ids, ctx.blocks, piece);
                i += width;
                remaining -= width;
            }
        }
        _ => {
            let (ax, ay) = (lx, ly);
            let span = fy - ay;
            let south = ay + span + 1;
            let col = ax - 6;
            let level = ctx.grid.cell_native(ax - 8, south).level;
            for (tile, origin) in [(base, (col, south)), (base + 3, (col, ay - 2))] {
                let piece = waterfall_piece(tile, origin, level, region);
                let _ = place_block(ctx.grid, ctx.scratch, ctx.ids, ctx.blocks, piece);
            }
            ctx.grid.cell_native_mut(col, south - 1).tile = SENTINEL;

            ctx.grid.cell_native_mut(col, south + 10).tile = SENTINEL;
            for i in 0..=(span + 2) {
                let cell = ctx.grid.cell_native_mut(col, south - i);
                cell.level = cell.level.wrapping_sub(LEVEL_STEP);
            }
            flank(ctx, col + 1, south + 2, region);
            flank(ctx, col + 1, ay - 3, region);
            let (mut i, mut remaining) = (0, span + 1);
            while i < span + 1 {
                let (tile, width) = middle(remaining);
                let piece = waterfall_piece(tile, (col + 1, south - (i + width)), level, region);
                let _ = place_block(ctx.grid, ctx.scratch, ctx.ids, ctx.blocks, piece);
                i += width;
                remaining -= width;
            }
        }
    }
}

pub(crate) fn jump(heading_dir: usize) -> (i32, i32) {
    match heading_dir {
        0 => (0, -JUMP_CELLS),
        2 => (JUMP_CELLS, 0),
        4 => (0, JUMP_CELLS),
        _ => (-JUMP_CELLS, 0),
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::map::rmg::grid::RmgGrid;
    use crate::map::rmg::options::RmgOptions;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock, TileBlocks};
    use crate::map::rmg::rng::RmgRng;
    use crate::map::rmg::scratch::RmgScratch;
    use crate::map::rmg::tiles::{TILE_UNASSIGNED, TileIds};
    use crate::map::rmg::x87::Gaussian;
    use crate::map::rmg::{RmgConstructionTrace, emit};
    use crate::map::theater::TheaterCliffRanges;

    struct OneByOne(TileBlock);
    impl TileBlocks for OneByOne {
        fn block(&self, _tile: i32) -> Option<&TileBlock> {
            Some(&self.0)
        }
    }

    fn harness() -> (RmgGrid, RmgScratch, TileIds, OneByOne) {
        let (dmin, dmax) = (34, 34 + 2 * 42);
        let stride = (34 + 42 + 1) as usize;
        let mut grid = RmgGrid::new(stride, dmin, dmax);
        let scratch = RmgScratch::new(stride, dmin, dmax);
        let mut ids = TileIds {
            clear: 0,
            ramp_base: -1,
            ramp_smooth: -1,
            slope_set_pieces: -1,
            rough: -1,
            sand: -1,
            green: 100,
            rough_lat: -1,
            sand_lat: -1,
            green_lat: 110,
            pave_lat: -1,
            pave: -1,
            water_base: 500,
            shore: 400,
            water_bridge: -1,
            misc_pave: -1,
            paved_roads: -1,
            paved_road_ends: -1,
            medians: -1,
            cliffs: TheaterCliffRanges::default(),
        };
        ids.cliffs = TheaterCliffRanges {
            waterfall_north: Some(600),
            waterfall_east: Some(610),
            waterfall_south: Some(620),
            waterfall_west: Some(630),
            ..TheaterCliffRanges::default()
        };
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            grid.get_mut(x, y).expect("native cell").tile = ids.clear;
        }
        let blocks = OneByOne(TileBlock {
            width: 1,
            height: 1,
            subtiles: vec![Some(SubTile {
                height: 0,
                terrain: 0,
                slope: 0,
            })],
        });
        (grid, scratch, ids, blocks)
    }

    #[test]
    fn north_waterfall_stamps_ends_middles_and_sentinels() {

        let (mut grid, mut scratch, ids, blocks) = harness();
        let mut rng = RmgRng::new(1);
        let mut gauss = Gaussian::default();
        let topology_before: Vec<_> = grid
            .native_cells()
            .map(|(x, y)| {
                let cell = grid.get(x, y).unwrap();
                ((x, y), cell.overlay, cell.density, cell.occupied)
            })
            .collect();
        let mut ctx = BlobCtx {
            grid: &mut grid,
            scratch: &mut scratch,
            ids: &ids,
            blocks: &blocks,
            rng: &mut rng,
            gauss: &mut gauss,
            trig: None,
            map_w: 34,
            map_h: 42,
            rollback_level: 4,
        };
        let args = BridgeArgs {
            region: 5,
            heading_dir: 0,
            first: (40, 50),
            last: (43, 50),
            pool_dims: (30, 30),
        };
        let layout = layout(&args, 0x200);
        stamp_waterfall_pieces(&mut ctx, &args, &layout);

        assert_eq!(ctx.grid.cell_native(38, 44).tile, 600, "end piece A");

        assert_eq!(
            ctx.grid.cell_native(44, 44).tile,
            TILE_UNASSIGNED,
            "end B anchor"
        );
        assert_eq!(
            ctx.grid.cell_native(39, 44).tile,
            TILE_UNASSIGNED,
            "sentinel"
        );

        assert_eq!(ctx.grid.cell_native(40, 44).level, 0, "channel row lowered");

        assert_eq!(ctx.grid.cell_native(37, 45).tile, TILE_UNASSIGNED);
        assert_eq!(ctx.grid.cell_native(37, 45).level, 8);
        assert_eq!(ctx.scratch.get(37, 45).region, 5);

        assert_eq!(ctx.grid.cell_native(40, 45).tile, 602, "first middle");
        assert_eq!(ctx.grid.cell_native(42, 45).tile, 602, "second middle");
        let topology_after: Vec<_> = ctx
            .grid
            .native_cells()
            .map(|(x, y)| {
                let cell = ctx.grid.get(x, y).unwrap();
                ((x, y), cell.overlay, cell.density, cell.occupied)
            })
            .collect();
        assert_eq!(
            topology_after, topology_before,
            "waterfall terrain cannot create low overlays or occupiers"
        );
    }

    #[test]
    fn direct_waterfall_build_changes_terrain_without_creating_bridge_topology() {

        let run = || {
            let (mut grid, mut scratch, ids, mut blocks) = harness();
            blocks.0.subtiles[0]
                .as_mut()
                .expect("one-by-one subtile")
                .slope = 1;
            let cells_before: Vec<_> = grid
                .native_cells()
                .map(|coord @ (x, y)| (coord, *grid.get(x, y).expect("native cell")))
                .collect();
            let topology_before: Vec<_> = cells_before
                .iter()
                .map(|(coord, cell)| {
                    (
                        *coord,
                        cell.overlay,
                        cell.density,
                        cell.occupied,
                        cell.start_marker,
                    )
                })
                .collect();
            let scratch_before = scratch.cells().to_vec();
            let structures: Vec<(String, i16, i16)> = Vec::new();
            let construction_trace = RmgConstructionTrace::default();
            let construction_trace_before = construction_trace.clone();
            let mut rng = RmgRng::new(0);
            let mut gauss = Gaussian::default();
            {
                let mut ctx = BlobCtx {
                    grid: &mut grid,
                    scratch: &mut scratch,
                    ids: &ids,
                    blocks: &blocks,
                    rng: &mut rng,
                    gauss: &mut gauss,
                    trig: None,
                    map_w: 34,
                    map_h: 42,
                    rollback_level: 4,
                };
                let args = BridgeArgs {
                    region: 5,
                    heading_dir: 0,
                    first: (40, 50),
                    last: (43, 50),
                    pool_dims: (34, 42),
                };
                assert!(build(&mut ctx, &args), "seed 0 is the fixed success oracle");
            }

            let cells_after: Vec<_> = grid
                .native_cells()
                .map(|coord @ (x, y)| (coord, *grid.get(x, y).expect("native cell")))
                .collect();
            assert!(
                cells_before
                    .iter()
                    .zip(&cells_after)
                    .any(|((_, before), (_, after))| before.tile != after.tile),
                "successful waterfall construction changes tiles"
            );
            assert!(
                cells_before
                    .iter()
                    .zip(&cells_after)
                    .any(|((_, before), (_, after))| before.sub_tile != after.sub_tile),
                "successful waterfall construction changes sub-tiles"
            );
            assert!(
                cells_before
                    .iter()
                    .zip(&cells_after)
                    .all(|((_, before), (_, after))| before.slope == after.slope),
                "0x0059E740 and its 0x0057B440 stamps never write Cell+11C slope"
            );
            assert!(
                cells_before
                    .iter()
                    .zip(&cells_after)
                    .any(|((_, before), (_, after))| before.level != after.level),
                "successful waterfall construction changes terrain levels"
            );
            assert_ne!(
                scratch.cells(),
                scratch_before.as_slice(),
                "scratch state changes"
            );
            assert!(
                cells_after
                    .iter()
                    .any(|(_, cell)| (600..=603).contains(&cell.tile)),
                "north waterfall tile set appears"
            );

            let topology_after: Vec<_> = cells_after
                .iter()
                .map(|(coord, cell)| {
                    (
                        *coord,
                        cell.overlay,
                        cell.density,
                        cell.occupied,
                        cell.start_marker,
                    )
                })
                .collect();
            assert_eq!(
                topology_after, topology_before,
                "waterfall terrain cannot write overlay/data, occupancy, or start markers"
            );
            assert_eq!(construction_trace, construction_trace_before);
            assert!(
                structures.is_empty(),
                "waterfall terrain constructs no buildings"
            );

            let mut map = emit::empty_map_file(&RmgOptions::default(), 34, 42);
            emit::populate(&mut map, &grid, &[], &structures, &[]);
            assert!(map.overlays.is_empty(), "no emitted OverlayPack entries");
            assert!(
                !map.overlay_data_pack()
                    .expect("new RMG map retains raw overlay data")
                    .is_present(),
                "no emitted OverlayDataPack"
            );
            assert!(map.entities.is_empty(), "no emitted structures");

            let resolved = ResolvedTerrainGrid::build_generated_materialized_for_test(&map);
            assert!(
                resolved.tube_facts().is_empty(),
                "no synthesized low-deck tubes"
            );
            assert!(
                resolved
                    .iter()
                    .all(|cell| cell.bridge_flags() == 0 && !cell.has_bridge_deck),
                "generated materialization has no modeled raw bridge flags or deck"
            );

            let projection: Vec<_> = map
                .cells
                .iter()
                .map(|cell| (cell.rx, cell.ry, cell.tile_index, cell.sub_tile, cell.z))
                .collect();
            (
                cells_after,
                scratch.cells().to_vec(),
                projection,
                rng.into_continuation().into_native_parts(),
            )
        };

        let first = run();
        let second = run();
        assert_eq!(
            first, second,
            "fixed input repeats output and MapGen continuation"
        );
    }

    #[test]
    fn the_scale_constants_are_the_pre_divided_doubles() {

        assert_eq!(
            f64::from_bits(VARIANT_SCALE_BITS),
            6.0 / 4294967295.0_f64,
            "variant scale"
        );
        assert_eq!(
            f64::from_bits(SUB_TILE_SCALE_BITS),
            4.0 / 4294967295.0_f64,
            "sub-tile scale"
        );
    }

    #[test]
    fn north_layout_matches_the_case_table() {
        let args = BridgeArgs {
            region: 3,
            heading_dir: 0,
            first: (40, 50),
            last: (42, 50),
            pool_dims: (30, 30),
        };
        let l = layout(&args, 0x200);
        assert_eq!(l.clearance, [38, 38, 7, 12]);
        assert_eq!(l.fill_near, [40, 46, 3, 4]);
        assert_eq!(l.fill_far, [40, 38, 3, 8]);
        assert_eq!(l.clamp, [0, 46, 0x200, 0x200 - 46]);
        assert_eq!(l.seed, (40, 46));
    }

    #[test]
    fn west_layout_anchors_on_the_last_cell() {
        let args = BridgeArgs {
            region: 3,
            heading_dir: 6,
            first: (60, 44),
            last: (60, 41),
            pool_dims: (30, 30),
        };
        let l = layout(&args, 0x200);
        assert_eq!(l.clearance, [48, 39, 12, 8]);
        assert_eq!(l.fill_near, [56, 41, 4, 4]);
        assert_eq!(l.fill_far, [48, 41, 8, 4]);
        assert_eq!(l.clamp, [56, 0, 0x200 - 56, 0x200]);
        assert_eq!(l.seed, (56, 41));
    }
}
