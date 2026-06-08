use crate::map::rmg::rng::{RANGE_K_BITS, RmgRng};
use crate::map::rmg::x87::{Gaussian, TruncF64};
use crate::util::native_x87::X87Chop53;

use super::blob::{BlobCtx, seed_draw};
use super::bridge;
use super::lake::{self, WaterQuota};
use super::meander;
use super::shore::{self, ShoreCtx};
use super::water::WaterArgs;

const EDGES: i32 = 4;
const EDGE_BASE_HEADING: f64 = 5.497_787_143_782_138;
const QUARTER_TURN: f64 = std::f64::consts::FRAC_PI_2;
const EIGHTH_TURN: f64 = std::f64::consts::FRAC_PI_4;

const START_SIGMA: f64 = 0.523_598_775_598_298_8;

const WOBBLE_SIGMA: f64 = 0.314_159_265_358_979_3;

const WIDTH_SIGMA: f64 = 0.5;

const WIDTH_SCALE: f64 = 0.07;
const WIDTH_MIN: f64 = 1.0;

const WATERFALL_STEP_BASE: f64 = 35.0;
const WATERFALL_STEP_SPAN_SCALED: f64 = 2.118_758_857_743_525_6e-8;
const WATERFALL_STEP_MAX: i32 = 125;

const BRANCH_CHANCE: f64 = 0.01;
const STOP_CHANCE: f64 = 0.005;

const CANYON_CHANCE: f64 = 0.7;

const CANYON_BASE_LEVEL: u8 = 4;

const CANYON_LEVEL_STEP: u8 = 4;

const CANYON_STEP_DENSITY: f32 = 0.01;

const CANYON_DILATE_RINGS: i32 = 6;

const MIN_STEPS: i32 = 0x28;

const WOBBLE_AFTER: i32 = 5;

const PLAIN_DILATE_RINGS: i32 = 2;

const HALF: f64 = 0.5;

fn unit_draw(rng: &mut RmgRng) -> TruncF64 {
    TruncF64::from_f64(f64::from(rng.next_u32()))
        .mul(TruncF64::from_f64(f64::from_bits(RANGE_K_BITS)))
}

fn draw_below(rng: &mut RmgRng, threshold: f64) -> bool {
    unit_draw(rng).lt(TruncF64::from_f64(threshold))
}

fn bounded_gaussian(
    gauss: &mut Gaussian,
    rng: &mut RmgRng,
    mean: f64,
    sigma: f64,
    lo: f64,
    hi: f64,
) -> f64 {
    let (mut mean, mut sigma) = (mean, sigma);
    if hi < mean - sigma || mean + sigma < lo {
        sigma = (hi - lo) * HALF;
        mean = sigma + lo;
    }
    let sigma_t = TruncF64::from_f64(sigma);
    let mean_t = TruncF64::from_f64(mean);
    loop {
        let value = TruncF64::from_f64(gauss.next(rng))
            .mul(sigma_t)
            .add(mean_t)
            .to_f64();
        if value >= lo && value <= hi {
            return value;
        }
    }
}

struct Launch {
    cell: (i32, i32),
    heading: f64,
}

fn launch(ctx: &mut BlobCtx<'_>, gauss_first: bool) -> Launch {
    let _ = gauss_first;
    let edge = loop {
        let value = X87Chop53::ftol_f64_low_masked(
            unit_draw(ctx.rng)
                .mul(TruncF64::from_f64(f64::from(EDGES)))
                .to_f64(),
        );
        if value < EDGES {
            break value;
        }
    };
    let rx = seed_draw(ctx.rng, ctx.map_w);
    let ry = seed_draw(ctx.rng, ctx.map_h);
    let (w, h) = (ctx.map_w, ctx.map_h);
    let cell = match edge {
        0 => (rx + 1, w - rx),
        1 => (w + h - 1 - ry, h - ry),
        2 => (w + h - 1 - rx, h + rx),
        _ => (ry + 1, w + ry),
    };
    let mean = EDGE_BASE_HEADING - f64::from(edge) * QUARTER_TURN;
    let heading = bounded_gaussian(
        ctx.gauss,
        ctx.rng,
        mean,
        START_SIGMA,
        mean - EIGHTH_TURN,
        mean + EIGHTH_TURN,
    );
    Launch { cell, heading }
}

struct Walk {
    region: i32,
    alive: bool,
    steps: i32,

    rolled_to_a_stop: bool,
}

struct Section {
    first: (i32, i32),
    last: (i32, i32),
    after: (f64, f64),

    column_straight: bool,

    row_straight: bool,
}

fn carve_section(
    ctx: &mut BlobCtx<'_>,
    walk: &mut Walk,
    fx: f64,
    fy: f64,
    span: i32,
    sin: f64,
    cos: f64,
) -> Section {
    let step_back = f64::from(span - 1) * HALF;
    let mut x = fx - step_back * sin;
    let mut y = fy - step_back * cos;
    let mut section = Section {
        first: (
            X87Chop53::ftol_f64_low_masked(x),
            X87Chop53::ftol_f64_low_masked(y),
        ),
        last: (0, 0),
        after: (x, y),
        column_straight: true,
        row_straight: true,
    };

    for _ in 0..span {
        let (cx, cy) = (
            X87Chop53::ftol_f64_low_masked(x),
            X87Chop53::ftol_f64_low_masked(y),
        );
        section.last = (cx, cy);
        if ctx.scratch.in_diamond(cx, cy) {
            let owner = ctx.scratch.get(cx, cy).region;
            if owner == walk.region {

                let cell = ctx.grid.cell_native_mut(cx, cy);
                cell.tile = ctx.ids.water_base;
                cell.sub_tile = 0;
            } else if owner == 0 {
                if ctx.ids.is_clear(ctx.grid.cell_native(cx, cy).tile) {
                    ctx.scratch.get_mut(cx, cy).region = walk.region;
                    let cell = ctx.grid.cell_native_mut(cx, cy);
                    cell.tile = ctx.ids.water_base;
                    cell.sub_tile = 0;
                } else {

                    walk.alive = false;
                }
            } else {
                walk.alive = false;
            }
        }

        if X87Chop53::ftol_f64_low_masked(x + sin) != cx {
            section.column_straight = false;
        }
        if X87Chop53::ftol_f64_low_masked(y + cos) != cy {
            section.row_straight = false;
        }

        x += sin;
        y += cos;
    }

    section.after = (x, y);
    section
}

fn rollback(ctx: &mut BlobCtx<'_>, region: i32) {
    for ((x, y), cell) in ctx.grid.cells_in_native_order_mut() {
        if ctx.scratch.get(x, y).region != region {
            continue;
        }
        let scratch = ctx.scratch.get_mut(x, y);
        scratch.region = 0;
        scratch.water_region = false;
        cell.tile = 0;
        cell.sub_tile = 0;
        cell.level = ctx.rollback_level;
    }
}

pub fn carve(
    ctx: &mut BlobCtx<'_>,
    args: &WaterArgs,
    quota: &mut WaterQuota,
    start: Option<(i32, i32, f64)>,
    is_branch: bool,
) -> bool {

    let Some(trig) = ctx.trig else {
        return false;
    };
    let mut region = quota.region_id;

    let mut no_more_branches = is_branch;
    let mut waterfall_successes = 0i32;

    let (origin, mut heading) = match start {
        Some((x, y, h)) => ((x, y), h),
        None => {
            let l = launch(ctx, true);
            (l.cell, l.heading)
        }
    };
    if !ctx.scratch.in_diamond(origin.0, origin.1) {

        return false;
    }
    let heading0 = heading;

    let width_max = X87Chop53::ftol_f64_low_masked(
        TruncF64::from_f64(f64::from(args.water_percent))
            .mul(TruncF64::from_f64(WIDTH_SCALE))
            .to_f64()
            .max(WIDTH_MIN),
    );
    let width = loop {
        let value = X87Chop53::ftol_f64_low_masked(
            unit_draw(ctx.rng)
                .mul(TruncF64::from_f64(f64::from(width_max)))
                .add(TruncF64::from_f64(WIDTH_MIN))
                .to_f64(),
        );
        if value <= width_max {
            break value;
        }
    };
    let half_width = width / 2;
    let mut width_walk = f64::from(width);

    let waterfall_min_step = loop {
        let value = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(ctx.rng.next_u32()))
                .mul(TruncF64::from_f64(WATERFALL_STEP_SPAN_SCALED))
                .add(TruncF64::from_f64(WATERFALL_STEP_BASE))
                .to_f64(),
        );
        if value <= WATERFALL_STEP_MAX {
            break value;
        }
    };

    let mut fx = f64::from(origin.0) + HALF;
    let mut fy = f64::from(origin.1) + HALF;
    let (clamp_lo, clamp_hi) = (heading0 - QUARTER_TURN, heading0 + QUARTER_TURN);

    let mut walk = Walk {
        region,
        alive: true,
        steps: 0,
        rolled_to_a_stop: false,
    };

    loop {
        let (sx, sy) = (
            X87Chop53::ftol_f64_low_masked(fx),
            X87Chop53::ftol_f64_low_masked(fy),
        );
        if !ctx.scratch.in_diamond(sx, sy) || !walk.alive {
            break;
        }

        let stored = TruncF64::from_f64(heading);
        let sin = TruncF64::from(trig.sin_from_table(stored)).to_f64();
        let cos = TruncF64::from(trig.cos_from_table(stored)).to_f64();

        let span = X87Chop53::ftol_f64_low_masked(width_walk + HALF);
        let section = carve_section(ctx, &mut walk, fx, fy, span, sin, cos);

        let (mut column_straight, mut row_straight) =
            (section.column_straight, section.row_straight);
        if cos.abs() <= sin.abs() {
            column_straight = false;
        } else {
            row_straight = false;
        }

        if !no_more_branches && (column_straight || row_straight) && waterfall_successes < 1 {
            let drift = X87Chop53::ftol_f64_low_masked(heading - heading0).abs();
            if f64::from(drift) < EIGHTH_TURN
                && args.bridge_enabled
                && walk.steps > waterfall_min_step
            {
                let dir = if column_straight {
                    if cos <= 0.0 { 6 } else { 2 }
                } else if sin <= 0.0 {
                    4
                } else {
                    0
                };
                let attempt = bridge::BridgeArgs {
                    region,
                    heading_dir: dir,
                    first: section.first,
                    last: section.last,
                    pool_dims: (args.playable.w, args.playable.h),
                };
                if bridge::build(ctx, &attempt) {

                    waterfall_successes += 1;
                    quota.region_id += 1;
                    region = quota.region_id;
                    walk.region = region;
                    let (jx, jy) = bridge::jump(dir);
                    fx += f64::from(jx);
                    fy += f64::from(jy);
                }
            }
        }

        fx += cos;
        fy -= sin;

        let branch = draw_below(ctx.rng, BRANCH_CHANCE);
        if branch && walk.alive && !no_more_branches && waterfall_successes == 0 {
            no_more_branches = true;
            let mean = heading + QUARTER_TURN;
            let angle = bounded_gaussian(
                ctx.gauss,
                ctx.rng,
                mean,
                START_SIGMA,
                heading + START_SIGMA,
                heading + 5.0 * START_SIGMA,
            );

            let bx = X87Chop53::ftol_f64_low_masked(section.after.0);
            let by = X87Chop53::ftol_f64_low_masked(section.after.1);

            walk.alive = carve(ctx, args, quota, Some((bx, by, angle)), true);
        }

        if walk.steps > WOBBLE_AFTER {
            heading += bounded_gaussian(
                ctx.gauss,
                ctx.rng,
                0.0,
                WOBBLE_SIGMA,
                clamp_lo - heading,
                clamp_hi - heading,
            );
        }
        if half_width > 0 {
            width_walk += bounded_gaussian(
                ctx.gauss,
                ctx.rng,
                0.0,
                WIDTH_SIGMA,
                f64::from(width - half_width) - width_walk,
                f64::from(width + half_width) - width_walk,
            );
        }

        walk.steps += 1;
        if draw_below(ctx.rng, STOP_CHANCE) {
            walk.rolled_to_a_stop = true;
            break;
        }
    }

    if walk.steps < MIN_STEPS {
        walk.alive = false;
    }

    if walk.rolled_to_a_stop && walk.alive {
        let end = (
            X87Chop53::ftol_f64_low_masked(fx),
            X87Chop53::ftol_f64_low_masked(fy),
        );
        if ctx.scratch.in_diamond(end.0, end.1) {
            walk.alive = lake::grow_lake(ctx, args, quota, Some(end));
        }
    }

    if !is_branch && walk.alive {
        let ok = {
            let mut shore_ctx = ShoreCtx {
                grid: ctx.grid,
                scratch: ctx.scratch,
                ids: ctx.ids,
                blocks: ctx.blocks,
                rng: ctx.rng,
            };
            shore::run(&mut shore_ctx, region, false)
        };
        if ok {

            walk.alive = lake::dilate_region_rings(ctx, region, 1);
            for ((x, y), cell) in ctx.grid.cells_in_native_order_mut() {
                if ctx.scratch.get(x, y).region == region && ctx.ids.is_clear(cell.tile) {
                    cell.tile = ctx.ids.green;
                }
            }
        } else {
            walk.alive = false;
        }
    }

    let mut cut_a_canyon = false;
    if !is_branch
        && walk.alive
        && waterfall_successes == 0
        && ctx.rollback_level == CANYON_BASE_LEVEL
    {

        cut_a_canyon = draw_below(ctx.rng, CANYON_CHANCE);
    }

    if !is_branch && walk.alive {
        let whole = ctx.grid.whole_extent();
        if cut_a_canyon {
            let arm = meander::MeanderArgs {
                tag: region,
                step_density: CANYON_STEP_DENSITY,
                rect: [0, 0, whole, whole],
                reference: origin,
                claim_frontier: true,
                pool_dims: (args.playable.w, args.playable.h),
            };

            walk.alive = meander::grow_meander_arm(ctx, &arm);
            if walk.alive {
                walk.alive = meander::dilate_chained(
                    ctx,
                    region,
                    CANYON_DILATE_RINGS,
                    None,
                    [0, 0, whole, whole],
                );
            }
            if walk.alive {

                for ((x, y), cell) in ctx.grid.cells_in_native_order_mut() {
                    if ctx.scratch.get(x, y).region != region {
                        cell.level = cell.level.wrapping_add(CANYON_LEVEL_STEP);
                    }
                }
                ctx.rollback_level += CANYON_LEVEL_STEP;
            }
        } else if waterfall_successes > 0 {

            let base = ctx.rollback_level;
            walk.alive = meander::dilate_chained(
                ctx,
                region,
                PLAIN_DILATE_RINGS,
                Some(base),
                [0, 0, whole, whole],
            );
        } else {
            walk.alive = lake::dilate_region_rings(ctx, region, PLAIN_DILATE_RINGS);
        }
    }

    if !walk.alive {
        rollback(ctx, region);
        if waterfall_successes > 0 {

            rollback(ctx, region - 1);
        }
        return false;
    }
    quota.placed += walk.steps;
    true
}

#[cfg(any(test, feature = "test-support"))]
pub fn carries_a_river(water_percent: i32) -> bool {
    water_percent > super::lake::RIVER_GATE
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::grid::RmgGrid as Grid;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock, TileBlocks};
    use crate::map::rmg::phases::water::PlayableRect;
    use crate::map::rmg::scratch::RmgScratch;
    use crate::map::rmg::tiles::TileIds;
    use crate::map::rmg::x87::Gaussian;
    use crate::map::theater::TheaterCliffRanges;

    const RIVERED_WATER: i32 = 60;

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

    fn run_with_waterfall_attempt(map_type: i32, seed: u16) -> (i32, Grid, TileIds) {

        let (map_w, map_h) = (64, 72);
        let stride = (map_w + map_h + 1) as usize;
        let (dmin, dmax) = (map_w, map_w + 2 * map_h);
        let mut grid = Grid::new(stride, dmin, dmax);
        let mut scratch = RmgScratch::new(stride, dmin, dmax);
        let mut identity = ids();

        identity.cliffs = TheaterCliffRanges {
            waterfall_north: Some(600),
            waterfall_east: Some(610),
            waterfall_south: Some(620),
            waterfall_west: Some(630),
            ..TheaterCliffRanges::default()
        };
        let blocks = blocks();
        let mut rng = RmgRng::new(seed);
        let mut gauss = Gaussian::default();

        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            grid.get_mut(x, y).expect("native cell").tile = identity.clear;
        }

        let args = WaterArgs {
            map_type: 3,
            water_percent: RIVERED_WATER,
            num_players: 4,
            bridge_enabled: true,
            playable: PlayableRect {
                x: 2,
                y: 5,
                w: 60,
                h: 60,
            },
        };
        let _ = map_type;
        let quota;
        {
            let trig = crate::util::retail_trig::TrigTable::embedded();
            let mut ctx = BlobCtx {
                grid: &mut grid,
                scratch: &mut scratch,
                ids: &identity,
                blocks: &blocks,
                rng: &mut rng,
                gauss: &mut gauss,
                trig: Some(trig),
                map_w,
                map_h,
                rollback_level: CANYON_BASE_LEVEL,
            };
            quota = lake::seed_water_carved(&mut ctx, &args);
        }
        (quota.region_id, grid, identity)
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn waterfall_attempts_advance_the_region_and_stamp_varied_water() {

        let mut attempted = 0;
        let mut survived = 0;
        for seed in (0u16..96).map(|i| i * 683 + 11) {
            let (final_region, grid, identity) = run_with_waterfall_attempt(3, seed);
            let varied = grid
                .native_cells()
                .filter(|&(x, y)| {
                    let tile = grid.get(x, y).expect("native cell").tile;
                    tile > identity.water_base && tile <= identity.water_base + 5
                })
                .count();

            if final_region > 3 {
                attempted += 1;
                if varied > 0 {
                    survived += 1;
                }
            }
        }
        assert!(
            attempted > 0,
            "no waterfall terrain placed across any seed — the gate never opens"
        );

        assert_eq!(
            survived, 0,
            "a waterfall crossing survived — flip this test to assert survival and \
             update the module docs"
        );
    }

    fn run_carved_levels(map_type: i32, seed: u16) -> (u8, Grid, TileIds) {
        let (map_w, map_h) = (34, 42);
        let stride = (map_w + map_h + 1) as usize;
        let (dmin, dmax) = (map_w, map_w + 2 * map_h);
        let mut grid = Grid::new(stride, dmin, dmax);
        let mut scratch = RmgScratch::new(stride, dmin, dmax);
        let identity = ids();
        let blocks = blocks();
        let mut rng = RmgRng::new(seed);
        let mut gauss = Gaussian::default();

        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            grid.get_mut(x, y).expect("native cell").tile = identity.clear;
        }

        let args = WaterArgs {
            map_type,
            water_percent: RIVERED_WATER,
            num_players: 4,
            bridge_enabled: false,
            playable: PlayableRect {
                x: 2,
                y: 5,
                w: 30,
                h: 30,
            },
        };
        let base;
        {
            let trig = crate::util::retail_trig::TrigTable::embedded();
            let mut ctx = BlobCtx {
                grid: &mut grid,
                scratch: &mut scratch,
                ids: &identity,
                blocks: &blocks,
                rng: &mut rng,
                gauss: &mut gauss,
                trig: Some(trig),
                map_w,
                map_h,
                rollback_level: CANYON_BASE_LEVEL,
            };
            lake::seed_water_carved(&mut ctx, &args);
            base = ctx.rollback_level;
        }
        (base, grid, identity)
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn some_rivers_cut_a_canyon_and_raise_the_base() {

        let mut raised = 0;
        let mut seeds = 0;
        for seed in [11u16, 42, 777, 1234, 4242, 9001, 31337, 60000] {
            for map_type in [3, 4] {
                seeds += 1;
                let (base, _, _) = run_carved_levels(map_type, seed);
                assert!(
                    base == CANYON_BASE_LEVEL || base == CANYON_BASE_LEVEL + CANYON_LEVEL_STEP,
                    "base level moved somewhere unexpected: {base}"
                );
                if base > CANYON_BASE_LEVEL {
                    raised += 1;
                }
            }
        }
        assert!(
            raised > 0,
            "no canyon fired across {seeds} runs — the arm never succeeds"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_canyon_raises_the_terrain_outside_the_river() {

        let mut checked = 0;
        for seed in [11u16, 42, 777, 1234, 4242, 9001, 31337, 60000] {
            for map_type in [3, 4] {
                let (base, grid, identity) = run_carved_levels(map_type, seed);
                if base == CANYON_BASE_LEVEL {
                    continue;
                }
                checked += 1;
                let raised = grid
                    .native_cells()
                    .filter(|&(x, y)| {
                        let cell = grid.get(x, y).expect("native cell");
                        cell.tile != identity.water_base
                            && cell.level >= CANYON_BASE_LEVEL + CANYON_LEVEL_STEP
                    })
                    .count();
                let low = grid
                    .native_cells()
                    .filter(|&(x, y)| {
                        grid.get(x, y).expect("native cell").level
                            < CANYON_BASE_LEVEL + CANYON_LEVEL_STEP
                    })
                    .count();
                assert!(
                    raised > 0,
                    "seed {seed} type {map_type}: canyon fired but nothing was raised"
                );
                assert!(
                    low > 0,
                    "seed {seed} type {map_type}: the valley itself was raised too"
                );
            }
        }
        assert!(
            checked > 0,
            "no canyon fired across any seed — nothing was checked"
        );
    }

    #[test]
    fn a_canyon_run_still_produces_water() {

        for seed in [11u16, 42, 4242] {
            let (_, grid, identity) = run_carved_levels(3, seed);
            let water = grid
                .native_cells()
                .filter(|&(x, y)| grid.get(x, y).expect("native cell").tile == identity.water_base)
                .count();
            assert!(water > 0, "seed {seed} produced no water at all");
        }
    }

    #[test]
    fn the_gate_matches_the_documented_threshold() {
        assert!(!carries_a_river(20));
        assert!(carries_a_river(21));
    }

}
