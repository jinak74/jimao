use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::{RANGE_K_BITS, RmgRng};
use crate::map::rmg::x87::{TruncF64, approx_sqrt};
use crate::util::native_x87::X87Chop53;

use super::blob::{self, BlobCtx, BlobParams};
use super::lake;
use super::shore::{self, ShoreCtx};

const MODE1_MIN: f64 = 0.45;
const MODE1_MAX: f64 = 0.5;
const MODE1_CAP: f64 = 0.03;
const MODE2_MIN: f64 = 0.15;
const MODE2_MAX: f64 = 0.2;
const MODE2_CAP: f64 = 0.06;

const MODE0_SPAN: f64 = 0.05;
const MODE0_BASE: f64 = 0.45;

const PERCENT: f64 = 0.01;

#[derive(Debug, Clone, Copy)]
pub struct PlayableRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

fn diamond_center(map_w: i32, rect: &[i32; 4]) -> (i32, i32) {
    let (x0, y0, w, h) = (rect[0], rect[1], rect[2], rect[3]);
    (w / 2 + h / 2 + x0 + 1 + y0, h / 2 - w / 2 - x0 + map_w + y0)
}

fn draw_below(rng: &mut RmgRng, threshold: f64) -> bool {
    let value = TruncF64::from_f64(f64::from(rng.next_u32()))
        .mul(TruncF64::from_f64(f64::from_bits(RANGE_K_BITS)));
    value.lt(TruncF64::from_f64(threshold))
}

pub struct WaterArgs {
    pub map_type: i32,
    pub water_percent: i32,
    pub num_players: i32,

    pub bridge_enabled: bool,
    pub playable: PlayableRect,
}

const CARVED_WATER_MAP_TYPES: [i32; 2] = [3, 4];

pub fn run(ctx: &mut BlobCtx<'_>, args: &WaterArgs) {

    for (_, cell) in ctx.grid.cells_in_native_order_mut() {
        cell.tile = ctx.ids.clear;
    }

    if CARVED_WATER_MAP_TYPES.contains(&args.map_type) {

        if args.water_percent != 0 {
            lake::seed_water_carved(ctx, args);
        }
        return;
    }

    for (_, cell) in ctx.grid.cells_in_native_order_mut() {
        cell.tile = ctx.ids.water_base;
    }

    match args.map_type {
        0 => archipelago(ctx, args),
        1 => continental(ctx, args),
        _ => islands_in_sea(ctx, args),
    }

    for (x, y) in ctx.grid.native_cells() {
        if ctx.grid.cell_native(x, y).tile != ctx.ids.water_base {
            continue;
        }
        let mut all_clear = true;
        for dir in [0usize, 2, 4, 6] {
            let (nx, ny) = RmgGrid::step(x, y, dir);
            let tile = ctx.grid.cell_native(nx, ny).tile;
            if !ctx.ids.is_clear(tile) {
                all_clear = false;
            }
        }
        if all_clear {
            ctx.grid.cell_native_mut(x, y).tile = 0;
        }
    }

    {
        let mut shore_ctx = ShoreCtx {
            grid: ctx.grid,
            scratch: ctx.scratch,
            ids: ctx.ids,
            blocks: ctx.blocks,
            rng: ctx.rng,
        };
        let _ = shore::run(&mut shore_ctx, 0, false);
    }
    ctx.scratch.reset_region_ids();

    for (x, y) in ctx.grid.native_cells() {
        if !ctx.ids.is_shore_piece(ctx.grid.cell_native(x, y).tile) {
            continue;
        }
        for dir in [0usize, 2, 4, 6] {
            let (nx, ny) = RmgGrid::step(x, y, dir);
            if ctx.ids.is_clear(ctx.grid.cell_native(nx, ny).tile) {
                ctx.grid.cell_native_mut(nx, ny).tile = ctx.ids.green;
            }
        }
    }
}

fn archipelago(ctx: &mut BlobCtx<'_>, args: &WaterArgs) {
    let mut blob_counter = 1;
    let m = (args.num_players / 2).max(2);

    let extra = loop {
        let value = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(ctx.rng.next_u32()))
                .mul(TruncF64::from_f64(f64::from(m)))
                .mul(TruncF64::from_f64(f64::from_bits(RANGE_K_BITS)))
                .add(TruncF64::from_f64(1.0))
                .to_f64(),
        );
        if value <= m {
            break value;
        }
    };
    let islands = args.num_players + extra;

    let rect4 = [
        args.playable.x,
        args.playable.y,
        args.playable.w,
        args.playable.h,
    ];
    let mut entries = partition_grid(ctx.rng, islands, &rect4);
    ctx.scratch.clear_stamps();

    while !entries.is_empty() {
        let entry = entries.remove(0);

        let area2 = entry[2] * entry[3] * 2;
        let size = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(ctx.rng.next_u32()))
                .mul(TruncF64::from_f64(f64::from_bits(RANGE_K_BITS)))
                .mul(TruncF64::from_f64(MODE0_SPAN))
                .add(TruncF64::from_f64(MODE0_BASE))
                .mul(TruncF64::from_f64(f64::from(area2)))
                .to_f64(),
        );
        let center = diamond_center(ctx.map_w, &entry);
        for _ in 0..10 {
            let params = BlobParams {
                max_cells: size,
                rect: entry,
                seed: center,
                target: center,
                drift_scale: 0.25,
                directed: false,
            };
            if blob::carve(ctx, &mut blob_counter, &params) != 0 {
                break;
            }
            blob_counter += 1;
        }
    }
}

fn continental(ctx: &mut BlobCtx<'_>, args: &WaterArgs) {
    let mut blob_counter = 1;
    let area = (ctx.map_h + 4) * ctx.map_w * 2;
    let area_f = TruncF64::from_f64(f64::from(area));

    let target = land_target(args.water_percent, MODE1_MAX, MODE1_MIN);
    let cap = X87Chop53::ftol_f64_low_masked(
        area_f
            .mul(TruncF64::from_f64(MODE1_CAP))
            .mul(target)
            .to_f64(),
    );

    let c = ctx.map_h / 2 + ctx.map_w / 2;
    let center = (c + 1, c);
    ctx.scratch.clear_stamps();

    let rect = [
        args.playable.x + 1,
        args.playable.y + 1,
        args.playable.w - 2,
        args.playable.h - 2,
    ];
    let mut seed = center;
    let mut placed = 0i32;
    let mut calls = 0;
    loop {
        let fraction = TruncF64::from_f64(f64::from(placed)).div(area_f);
        if !fraction.lt(target) || !TruncF64::from_f64(0.0).lt(target) || calls >= 100 {
            break;
        }
        let want =
            X87Chop53::ftol_f64_low_masked(target.sub(fraction).mul(area_f).to_f64()).min(cap);
        let params = BlobParams {
            max_cells: want,
            rect,
            seed,
            target: center,
            drift_scale: 0.75,
            directed: true,
        };
        placed += blob::carve(ctx, &mut blob_counter, &params);
        calls += 1;

        seed = nearest_unstamped_iterator_order(ctx, center);
    }
}

fn islands_in_sea(ctx: &mut BlobCtx<'_>, args: &WaterArgs) {
    let mut blob_counter = 1;
    let area = (ctx.map_h + 4) * ctx.map_w * 2;
    let area_f = TruncF64::from_f64(f64::from(area));

    let target = land_target(args.water_percent, MODE2_MAX, MODE2_MIN);
    let cap = X87Chop53::ftol_f64_low_masked(
        area_f
            .mul(TruncF64::from_f64(MODE2_CAP))
            .mul(target)
            .to_f64(),
    );

    ctx.scratch.clear_stamps();

    let p = &args.playable;
    let (rect1, rect2) = if draw_below(ctx.rng, 0.5) {
        (
            [p.x, p.y, p.w / 2 - 1, p.h],
            [p.x + p.w / 2 + 1, p.y, p.w / 2 - 1, p.h],
        )
    } else {
        (
            [p.x, p.y, p.w, p.h / 2 - 1],
            [p.x, p.y + p.h / 2 + 1, p.w, p.h / 2 - 1],
        )
    };

    let mut calls = 0;
    for rect in [rect1, rect2] {
        let center = diamond_center(ctx.map_w, &rect);
        let (wx, wy) = aspect_weights(rect[2], rect[3]);
        let one = TruncF64::from_f64(1.0);
        let half = TruncF64::from_f64(0.5);
        let half_w = TruncF64::from_f64(f64::from(rect[2])).mul(half);
        let half_h = TruncF64::from_f64(f64::from(rect[3])).mul(half);
        let coeff_a = one.div(half_w.mul(half_w));
        let coeff_b = one.div(half_h.mul(half_h));

        let mut seed = center;
        let mut placed = 0i32;
        loop {
            let fraction = TruncF64::from_f64(f64::from(placed)).div(area_f);
            if !fraction.lt(target) || calls >= 100 {
                break;
            }
            let want =
                X87Chop53::ftol_f64_low_masked(target.sub(fraction).mul(area_f).to_f64()).min(cap);
            let params = BlobParams {
                max_cells: want,
                rect,
                seed,
                target: center,
                drift_scale: 0.75,
                directed: true,
            };
            placed += blob::carve(ctx, &mut blob_counter, &params);
            calls += 1;

            seed = nearest_unstamped_linear(ctx, &rect, center, wx, wy, coeff_a, coeff_b);
        }
    }
}

fn land_target(water_percent: i32, max: f64, min: f64) -> TruncF64 {
    let t = TruncF64::from_f64(1.0)
        .sub(TruncF64::from_f64(f64::from(water_percent)).mul(TruncF64::from_f64(PERCENT)));
    TruncF64::from_f64(max)
        .sub(TruncF64::from_f64(min))
        .mul(t)
        .add(TruncF64::from_f64(min))
}

fn nearest_unstamped_iterator_order(ctx: &mut BlobCtx<'_>, center: (i32, i32)) -> (i32, i32) {
    let mut best = 50_000;
    let mut found = (0, 0);
    for (x, y) in ctx.grid.native_cells().collect::<Vec<_>>() {
        if ctx.scratch.get(x, y).stamp != 0 {
            continue;
        }
        let metric = (y - center.1).abs() + (x - center.0).abs();
        if metric < best {
            best = metric;
            found = (x, y);
        }
    }
    found
}

fn nearest_unstamped_linear(
    ctx: &mut BlobCtx<'_>,
    rect: &[i32; 4],
    center: (i32, i32),
    wx: TruncF64,
    wy: TruncF64,
    coeff_a: TruncF64,
    coeff_b: TruncF64,
) -> (i32, i32) {
    let map_w = ctx.map_w;
    let (rx, ry, w, h) = (rect[0], rect[1], rect[2], rect[3]);
    let sum_lo = map_w + 2 * ry + 1;
    let sum_hi = map_w + 2 * ry + 2 * h + 3;
    let diff_lo = 2 * rx - map_w + 1;
    let diff_hi = 2 * rx - map_w + 2 * w + 3;

    let mut best = 50_000;
    let mut found = (0, 0);
    for index in 0..ctx.scratch.width() * ctx.scratch.width() {
        let record = ctx.scratch.cells()[index];
        let (x, y) = (i32::from(record.x), i32::from(record.y));
        if record.stamp != 0 {
            continue;
        }
        if x + y < sum_lo || x + y > sum_hi || x - y < diff_lo || x - y > diff_hi {
            continue;
        }
        if !blob::ellipse_pass(map_w, (x, y), rect, coeff_a, coeff_b) {
            continue;
        }
        let metric = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from((y - center.1).abs()))
                .mul(wy)
                .add(TruncF64::from_f64(f64::from((x - center.0).abs())).mul(wx))
                .to_f64(),
        );
        if metric < best {
            best = metric;
            found = (x, y);
        }
    }
    found
}

fn aspect_weights(w: i32, h: i32) -> (TruncF64, TruncF64) {
    let one = TruncF64::from_f64(1.0);
    let scale = TruncF64::from_f64(1.2);
    let ratio = |a: i32, b: i32| {
        TruncF64::from_f64(f64::from(a))
            .div(TruncF64::from_f64(f64::from(b)))
            .mul(scale)
    };
    if w < h {
        (ratio(h, w), one)
    } else {
        (one, ratio(w, h))
    }
}

pub fn partition_grid(rng: &mut RmgRng, n: i32, rect: &[i32; 4]) -> Vec<[i32; 4]> {
    let s = X87Chop53::ftol_f64_low_masked(approx_sqrt(TruncF64::from_f64(f64::from(n))).to_f64());
    let slots_per_strip = if s * s == n { s } else { s + 1 };
    let strips = if n <= slots_per_strip * s {
        s
    } else {
        slots_per_strip
    };
    let leftover = strips * slots_per_strip - n;

    let mut cw = rect[2] / slots_per_strip;
    let mut ch = rect[3] / slots_per_strip;

    let columns = draw_below(rng, 0.5);
    let (step, advance) = if columns {
        cw = rect[2] / strips;
        ((0, ch), (cw, 0))
    } else {
        ch = rect[3] / strips;
        ((cw, 0), (0, ch))
    };

    let mut counts = vec![slots_per_strip; strips as usize];
    let mut indices: Vec<i32> = (0..strips).collect();
    for _ in 0..leftover {
        let scale = TruncF64::from_f64(f64::from_bits(RANGE_K_BITS));
        let index = loop {
            let value = X87Chop53::ftol_f64_low_masked(
                TruncF64::from_f64(f64::from(rng.next_u32()))
                    .mul(TruncF64::from_f64(indices.len() as f64))
                    .mul(scale)
                    .to_f64(),
            );
            if value < indices.len() as i32 {
                break value as usize;
            }
        };
        counts[indices[index] as usize] = s;
        indices.remove(index);
    }

    let mut out = Vec::with_capacity(usize::try_from(n.max(0)).unwrap_or(0));
    let (mut sx, mut sy) = (rect[0], rect[1]);
    for (i, &count) in counts.iter().enumerate() {
        let (mut x, mut y) = (sx, sy);
        if count < slots_per_strip {

            if columns {
                y += ch / 2;
            } else {
                x += cw / 2;
            }
        }
        for _ in 0..count {
            out.push([x + 2, y + 2, cw - 4, ch - 4]);
            x += step.0;
            y += step.1;
        }
        sx += advance.0;
        sy += advance.1;

        if columns {
            sy = rect[1];
        } else {
            sx = rect[0];
        }
        let _ = i;
    }
    out
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock, TileBlocks};
    use crate::map::rmg::scratch::RmgScratch;
    use crate::map::rmg::tiles::TileIds;
    use crate::map::rmg::x87::Gaussian;
    use crate::map::theater::TheaterCliffRanges;

    struct OneByOne(TileBlock);

    impl TileBlocks for OneByOne {
        fn block(&self, _tile: i32) -> Option<&TileBlock> {
            Some(&self.0)
        }
    }

    fn blocks() -> OneByOne {
        OneByOne(TileBlock {
            width: 1,
            height: 1,
            subtiles: vec![Some(SubTile {
                height: 0,
                terrain: 0,
                slope: 0,
            })],
        })
    }

    fn ids() -> TileIds {
        TileIds {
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
        }
    }

    fn world(map_w: i32, map_h: i32) -> (RmgGrid, RmgScratch) {
        let stride = (map_w + map_h + 1) as usize;
        let (dmin, dmax) = (map_w, map_w + 2 * map_h);
        (
            RmgGrid::new(stride, dmin, dmax),
            RmgScratch::new(stride, dmin, dmax),
        )
    }

    fn run_water(map_type: i32, seed: u16) -> (RmgGrid, TileIds) {
        run_water_with(map_type, seed, 50)
    }

    fn run_water_with(map_type: i32, seed: u16, water_percent: i32) -> (RmgGrid, TileIds) {
        let (map_w, map_h) = (34, 42);
        let (mut grid, mut scratch) = world(map_w, map_h);
        let identity = ids();
        let block_table = blocks();
        let mut rng = RmgRng::new(seed);
        let mut gauss = Gaussian::default();
        let trig = crate::util::retail_trig::TrigTable::embedded();
        let mut ctx = BlobCtx {
            grid: &mut grid,
            scratch: &mut scratch,
            ids: &identity,
            blocks: &block_table,
            rng: &mut rng,
            gauss: &mut gauss,
            trig: Some(trig),
            map_w,
            map_h,
            rollback_level: 4,
        };
        let args = WaterArgs {
            map_type,
            water_percent,
            num_players: 4,
            bridge_enabled: false,
            playable: PlayableRect {
                x: 2,
                y: 5,
                w: 30,
                h: 30,
            },
        };
        run(&mut ctx, &args);
        (grid, identity)
    }

    fn census(grid: &RmgGrid, identity: &TileIds) -> (usize, usize, usize, usize) {
        let mut land = 0;
        let mut water = 0;
        let mut green = 0;
        let mut shore = 0;
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let tile = grid.get(x, y).unwrap().tile;
            if tile == identity.water_base
                || (tile > identity.water_base && tile < identity.water_base + 0x0E)
            {
                water += 1;
            } else if identity.is_shore_piece(tile) {
                shore += 1;
            } else if tile == identity.green {
                green += 1;
            } else if identity.is_clear(tile) {
                land += 1;
            }
        }
        (land, water, green, shore)
    }

    #[test]
    fn square_sea_half_weights_y() {
        let (wx, wy) = aspect_weights(10, 10);
        assert_eq!((wx.to_f64(), wy.to_f64()), (1.0, 1.2));
        let (wx, wy) = aspect_weights(10, 11);
        assert!(wx.to_f64() > 1.2 && wy.to_f64() == 1.0);
    }
    #[test]
    #[ignore = "slow; CI runs it"]
    fn shorelines_are_grassed() {
        let (grid, identity) = run_water(1, 77);
        let (_, _, green, shore) = census(&grid, &identity);
        assert!(
            shore > 0,
            "the final tiling pass leaves shore pieces in place"
        );
        assert!(green > 0, "shore-adjacent clear cells turned green");
    }

    #[test]
    fn water_stage_is_deterministic() {
        let tiles = |seed| {
            let (grid, _) = run_water(0, seed);
            grid.native_cells()
                .collect::<Vec<_>>()
                .iter()
                .map(|&(x, y)| grid.get(x, y).unwrap().tile)
                .collect::<Vec<i32>>()
        };
        assert_eq!(tiles(42), tiles(42));
    }

    #[test]
    fn partition_grid_shapes() {

        let mut rng = RmgRng::new(9);
        let rects = partition_grid(&mut rng, 5, &[2, 5, 30, 30]);
        assert_eq!(rects.len(), 5, "exactly n islands emitted");
        for rect in &rects {
            assert!(rect[2] > 0 && rect[3] > 0, "inset rects stay positive");
        }

        let mut rng = RmgRng::new(9);
        let rects = partition_grid(&mut rng, 4, &[2, 5, 30, 30]);
        assert_eq!(rects.len(), 4);
    }

    #[test]
    fn carved_water_types_never_flood_the_map() {
        for map_type in CARVED_WATER_MAP_TYPES {
            for water_percent in [0, 50, 100] {
                let (grid, identity) = run_water_with(map_type, 4242, water_percent);
                let total = grid.native_cells().count();
                let flooded = grid
                    .native_cells()
                    .filter(|&(x, y)| {
                        grid.get(x, y).expect("native cell").tile == identity.water_base
                    })
                    .count();
                if water_percent == 0 {
                    assert_eq!(
                        flooded, 0,
                        "map type {map_type} with no water must have none at all"
                    );
                } else {
                    assert!(
                        flooded * 2 < total,
                        "map type {map_type} at water {water_percent}: {flooded} of \
                         {total} cells are water — land and sea look inverted, which \
                         is what routing these types through the sea-shaping prefill \
                         produced"
                    );
                }
            }
        }
    }

    #[test]
    fn carved_water_types_leave_a_zero_water_map_all_clear() {
        for map_type in CARVED_WATER_MAP_TYPES {
            let (grid, identity) = run_water_with(map_type, 4242, 0);
            let not_clear_tile = grid
                .native_cells()
                .filter(|&(x, y)| grid.get(x, y).expect("native cell").tile != identity.clear)
                .count();
            assert_eq!(
                not_clear_tile, 0,
                "map type {map_type} with no water must be the clear tile everywhere, \
                 not the unassigned sentinel"
            );
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn sea_shaped_types_are_still_flooded_and_carved() {
        for map_type in [0, 1, 2] {
            let (grid, identity) = run_water_with(map_type, 4242, 50);
            let mut water = 0usize;
            let mut land = 0usize;
            for (x, y) in grid.native_cells() {
                if grid.get(x, y).expect("native cell").tile == identity.water_base {
                    water += 1;
                } else {
                    land += 1;
                }
            }
            assert!(water > 0, "map type {map_type} must still have sea");
            assert!(land > 0, "map type {map_type} must still have land");
        }
    }

    fn water_stage_rng_after(map_type: i32, seed: u16, water_percent: i32) -> RmgRng {
        let (map_w, map_h) = (34, 42);
        let (mut grid, mut scratch) = world(map_w, map_h);
        let identity = ids();
        let block_table = blocks();
        let mut rng = RmgRng::new(seed);
        let mut gauss = Gaussian::default();
        let trig = crate::util::retail_trig::TrigTable::embedded();
        let mut ctx = BlobCtx {
            grid: &mut grid,
            scratch: &mut scratch,
            ids: &identity,
            blocks: &block_table,
            rng: &mut rng,
            gauss: &mut gauss,
            trig: Some(trig),
            map_w,
            map_h,
            rollback_level: 4,
        };
        let args = WaterArgs {
            map_type,
            water_percent,
            num_players: 4,
            bridge_enabled: false,
            playable: PlayableRect {
                x: 2,
                y: 5,
                w: 30,
                h: 30,
            },
        };
        run(&mut ctx, &args);
        rng
    }

    #[test]
    fn carved_water_types_consume_no_draws_at_zero_water() {
        for map_type in CARVED_WATER_MAP_TYPES {
            let mut used = water_stage_rng_after(map_type, 4242, 0);
            let mut fresh = RmgRng::new(4242);

            for index in 0..8 {
                assert_eq!(
                    used.next_u32(),
                    fresh.next_u32(),
                    "map type {map_type}: the stage moved the generator at draw \
                     {index} with no water to place. The carved types must not \
                     enter the sea-shaping seeder, whose shore pass alone draws \
                     once per cell across two full sweeps, and must not enter \
                     their own seeder either at a zero amount.",
                );
            }
        }
    }

    #[test]
    fn carved_water_types_draw_once_the_seeder_runs() {
        for map_type in CARVED_WATER_MAP_TYPES {
            for water_percent in [1, 20, 50] {
                let mut used = water_stage_rng_after(map_type, 4242, water_percent);
                let mut fresh = RmgRng::new(4242);
                assert_ne!(
                    used.next_u32(),
                    fresh.next_u32(),
                    "map type {map_type}, water {water_percent}: the carved \
                     seeder must draw",
                );
            }
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn sea_shaped_types_still_consume_draws() {
        for map_type in [0, 1, 2] {
            let mut used = water_stage_rng_after(map_type, 4242, 50);
            let mut fresh = RmgRng::new(4242);
            assert_ne!(
                used.next_u32(),
                fresh.next_u32(),
                "map type {map_type} must still consume draws",
            );
        }
    }
}
