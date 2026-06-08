use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;
use crate::map::rmg::x87::{self, Gaussian, TruncF64};
use crate::util::native_x87::X87Chop53;

use super::blob::{CellHeap, by_key};
use super::shore::TileBlocks;
use super::zones::{LAND_ROCK, recalc_land};

const MAX_ITERATIONS: i32 = 100;

const MAX_ANCHOR_DRAWS: i32 = 200;

const REGION_MULT: i32 = 25;

const WIDTH_SCALE: f64 = 0.1;
const WIDTH_OFFSET: f64 = 0.7;
const VEG_SCALE: f64 = 0.01;

const DENSITY_SCALE: f64 = 0.1;
const DENSITY_OFFSET: f64 = 0.2;
const DENSITY_MIN: f64 = 0.05;
const DENSITY_MAX: f64 = 0.4;

const SIZE_SCALE: f64 = 10.0;
const SIZE_OFFSET: f64 = 25.0;
const SIZE_MIN: f64 = 10.0;
const SIZE_MAX: f64 = 35.0;

const TREE_INDEX_K_BITS: u64 = 0x3E39_0000_0019_0000;
const TREE_INDEX_OFFSET: f64 = 1.0;
const TREE_INDEX_MAX: i32 = 25;

#[derive(Debug, Clone, Copy)]
pub struct TreeArgs {

    pub width: i32,

    pub vegetation: i32,

    pub max_trees: i32,

    pub stride: i32,
}

pub struct TreeCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a mut RmgScratch,
    pub ids: &'a TileIds,
    pub rng: &'a mut RmgRng,

    pub gauss: &'a mut Gaussian,
    pub recalc_rock: &'a RecalcRock,
}

#[derive(Debug, Default)]
pub struct RecalcRock {
    stride: usize,
    rock: Vec<bool>,
}

impl RecalcRock {
    pub fn snapshot(grid: &RmgGrid, blocks: &dyn TileBlocks, cliff_back_impassability: u8) -> Self {
        let stride = grid.width();
        let rock = (0..stride * stride)
            .map(|index| {
                let (x, y) = ((index % stride) as i32, (index / stride) as i32);
                grid.get(x, y).is_some()
                    && recalc_land(grid, blocks, cliff_back_impassability, None, x, y) == LAND_ROCK
            })
            .collect();
        Self { stride, rock }
    }

    pub(crate) fn get(&self, x: i32, y: i32) -> bool {
        self.rock[y as usize * self.stride + x as usize]
    }
}

fn t(value: f64) -> TruncF64 {
    TruncF64::from_f64(value)
}

pub fn run(ctx: &mut TreeCtx<'_>, args: &TreeArgs) -> Vec<(String, i16, i16)> {
    let mut trees = Vec::new();

    let width_term = t(f64::from(args.width))
        .mul(t(WIDTH_SCALE))
        .add(t(WIDTH_OFFSET));
    let veg_term = t(f64::from(args.vegetation)).mul(t(VEG_SCALE));
    let mut remaining = X87Chop53::ftol_f64_low_masked(
        width_term
            .mul(veg_term)
            .mul(t(f64::from(args.max_trees)))
            .to_f64(),
    );

    let mut iterations = 0;
    while remaining > 0 && iterations < MAX_ITERATIONS {
        let anchor = draw_clear_anchor(ctx, args.stride);

        let density = density_draw(ctx.gauss, ctx.rng);
        let size = size_draw(ctx.gauss, ctx.rng);
        let placed = place_region(ctx, anchor, size, density, &mut trees);
        remaining -= placed;
        iterations += 1;
    }
    trees
}

fn draw_clear_anchor(ctx: &mut TreeCtx<'_>, stride: i32) -> (i32, i32) {
    let max = stride * stride - 1;
    let mut non_empty_draws = 0;
    loop {
        let (x, y) = loop {
            let idx = ctx.rng.uniform(0, max);
            let (cx, cy) = (idx % stride, idx / stride);
            let record = ctx.scratch.get(cx, cy);
            if (record.x, record.y) != (0, 0) {
                break (cx, cy);
            }
        };
        non_empty_draws += 1;
        if non_empty_draws > MAX_ANCHOR_DRAWS {
            return (0, 0);
        }
        let clear = ctx
            .grid
            .get(x, y)
            .is_some_and(|cell| ctx.ids.is_clear(cell.tile));
        if clear {
            return (x, y);
        }
    }
}

fn density_draw(gauss: &mut Gaussian, rng: &mut RmgRng) -> f64 {
    loop {
        let value = t(gauss.next(rng))
            .mul(t(DENSITY_SCALE))
            .add(t(DENSITY_OFFSET))
            .to_f64();
        if (DENSITY_MIN..=DENSITY_MAX).contains(&value) {
            return value;
        }
    }
}

fn size_draw(gauss: &mut Gaussian, rng: &mut RmgRng) -> i32 {
    loop {
        let value = t(gauss.next(rng))
            .mul(t(SIZE_SCALE))
            .add(t(SIZE_OFFSET))
            .to_f64();
        if (SIZE_MIN..=SIZE_MAX).contains(&value) {
            return X87Chop53::ftol_f64_low_masked(value);
        }
    }
}

fn tree_index_draw(rng: &mut RmgRng) -> i32 {
    let scale = t(f64::from_bits(TREE_INDEX_K_BITS));
    let offset = t(TREE_INDEX_OFFSET);
    loop {
        let value = X87Chop53::ftol_f64_low_masked(
            t(f64::from(rng.next_u32())).mul(scale).add(offset).to_f64(),
        );
        if value <= TREE_INDEX_MAX {
            return value;
        }
    }
}

fn place_region(
    ctx: &mut TreeCtx<'_>,
    origin: (i32, i32),
    size: i32,
    density: f64,
    out: &mut Vec<(String, i16, i16)>,
) -> i32 {
    if size <= 0 {
        return 0;
    }
    let budget = size * REGION_MULT;

    let mut heap = CellHeap::new(budget as usize);
    ctx.scratch.get_mut(origin.0, origin.1).visited = true;
    heap.push((0.0, origin), by_key);

    let mut admitted = 1i32;
    let mut current = heap.pop(by_key).map(|(_, coord)| coord);
    let mut placed = 0i32;

    while placed < size {
        let Some(cur) = current else {
            break;
        };
        if admitted >= budget {
            break;
        }

        let eligible = ctx.grid.get(cur.0, cur.1).is_some_and(|cell| {
            ctx.ids.is_clear(cell.tile)
                && !cell.occupied
                && cell.overlay == -1
                && !ctx.recalc_rock.get(cur.0, cur.1)
        });
        if eligible && ctx.rng.next_unit() < density {
            let v = tree_index_draw(ctx.rng);
            out.push((
                format!("TREE{}{}", v / 10, v % 10),
                cur.0 as i16,
                cur.1 as i16,
            ));
            if let Some(cell) = ctx.grid.get_mut(cur.0, cur.1) {
                cell.occupied = true;
            }
            placed += 1;
        }

        for dir in 0..8 {
            let (nx, ny) = RmgGrid::step(cur.0, cur.1, dir);
            if !ctx.scratch.in_diamond(nx, ny) {
                continue;
            }
            let record = ctx.scratch.get(nx, ny);
            if record.visited || record.water_lock {
                continue;
            }
            if admitted >= budget {
                continue;
            }
            let dx = origin.0 - nx;
            let dy = origin.1 - ny;
            let priority = x87::jittered_distance_key(dx * dx + dy * dy, ctx.rng.next_u32());
            ctx.scratch.get_mut(nx, ny).visited = true;
            heap.push((priority, (nx, ny)), by_key);
            admitted += 1;
        }

        current = heap.pop(by_key).map(|(_, coord)| coord);
    }
    placed
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::theater::TheaterCliffRanges;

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

    struct World {
        grid: RmgGrid,
        scratch: RmgScratch,
        stride: i32,
    }

    fn world() -> World {
        let (gen_w, gen_h) = (40, 36);
        let (map_w, map_h) = (gen_w + 4, gen_h + 12);
        let stride = map_w + map_h + 1;
        let (dmin, dmax) = (map_w, map_w + 2 * map_h);
        let mut grid = RmgGrid::new(stride as usize, dmin, dmax);
        let scratch = RmgScratch::new(stride as usize, dmin, dmax);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            grid.get_mut(x, y).unwrap().tile = 0;
        }
        World {
            grid,
            scratch,
            stride,
        }
    }

    fn args(w: &World, max_trees: i32) -> TreeArgs {
        TreeArgs {
            width: 40,
            vegetation: 100,
            max_trees,
            stride: w.stride,
        }
    }

    struct NoBlocks;

    impl TileBlocks for NoBlocks {
        fn block(&self, _tile: i32) -> Option<&crate::map::rmg::phases::shore::TileBlock> {
            None
        }
    }

    fn run_once(seed: u16, max_trees: i32) -> (Vec<(String, i16, i16)>, World) {
        let mut w = world();
        let targs = args(&w, max_trees);
        let rock = RecalcRock::snapshot(&w.grid, &NoBlocks, 2);
        let identity = ids();
        let mut rng = RmgRng::new(seed);
        let mut gauss = Gaussian::default();
        let trees = {
            let mut ctx = TreeCtx {
                grid: &mut w.grid,
                scratch: &mut w.scratch,
                ids: &identity,
                rng: &mut rng,
                gauss: &mut gauss,
                recalc_rock: &rock,
            };
            run(&mut ctx, &targs)
        };
        (trees, w)
    }

    #[test]
    fn cell_behind_a_cliff_takes_no_tree() {

        let first_tree = |cliff_back_impassability| {
            let mut w = world();
            let (x, y) = (60, 40);
            let level = w.grid.get(x, y).unwrap().level;
            w.grid.get_mut(x, y - 1).unwrap().level = level + 4;
            let rock = RecalcRock::snapshot(&w.grid, &NoBlocks, cliff_back_impassability);
            let identity = ids();
            let mut rng = RmgRng::new(7);
            let mut gauss = Gaussian::default();
            let mut ctx = TreeCtx {
                grid: &mut w.grid,
                scratch: &mut w.scratch,
                ids: &identity,
                rng: &mut rng,
                gauss: &mut gauss,
                recalc_rock: &rock,
            };
            let mut out = Vec::new();
            place_region(&mut ctx, (x, y), 1, 1.0, &mut out);
            (out[0].1, out[0].2)
        };
        assert_ne!(first_tree(2), (60, 40));
        assert_eq!(first_tree(1), (60, 40));
    }

    #[test]
    fn tree_placement_is_deterministic() {
        let snapshot = |seed| {
            let (trees, world) = run_once(seed, 600);
            let occupied: Vec<(i32, i32)> = world
                .grid
                .native_cells()
                .filter(|&(x, y)| world.grid.get(x, y).unwrap().occupied)
                .collect();
            (trees, occupied)
        };
        assert_eq!(snapshot(2024), snapshot(2024));
    }

}
