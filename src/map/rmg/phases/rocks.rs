use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;

use crate::map::rmg::grid::RmgGrid;

const SROCK_BASE: i32 = 168;

const TROCK_BASE: i32 = 173;

const ROCK_VARIANT_MAX: i32 = 4;

const AREA_DIVISOR: i32 = 200;

const ATTEMPTS_MULT: i32 = 5;

const LAT_SPAN: i32 = 0x10;

#[derive(Debug, Clone, Copy)]
pub struct RockArgs {

    pub map_w: i32,

    pub map_h: i32,

    pub stride: i32,
}

pub struct RockCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a RmgScratch,
    pub ids: &'a TileIds,
    pub rng: &'a mut RmgRng,
}

pub fn run(ctx: &mut RockCtx<'_>, args: &RockArgs) -> i32 {

    let area2 = (args.map_h + 4) * args.map_w * 2;
    let target = ctx.rng.uniform(0, area2 / AREA_DIVISOR);
    let attempts_cap = target * ATTEMPTS_MULT;
    if attempts_cap <= 0 {
        return 0;
    }

    let max_slot = args.stride * args.stride - 1;
    let mut placed = 0i32;
    let mut attempts = 0i32;
    loop {
        if placed >= target {
            return placed;
        }
        let (x, y) = draw_nonborder_slot(ctx.rng, ctx.scratch, args.stride, max_slot);

        let cell = ctx
            .grid
            .get_mut(x, y)
            .expect("picked slot is an in-band cell");
        if cell.overlay == -1 {

            cell.density = 0;
            if is_sand_lat_transition(ctx.ids, cell.tile) {
                cell.overlay = ctx.rng.uniform(0, ROCK_VARIANT_MAX) + SROCK_BASE;
            } else if ctx.ids.is_clear(cell.tile) || ctx.ids.is_green_lat(cell.tile) {
                cell.overlay = ctx.rng.uniform(0, ROCK_VARIANT_MAX) + TROCK_BASE;
            }

            placed += 1;
        }

        attempts += 1;
        if attempts >= attempts_cap {
            return placed;
        }
    }
}

fn draw_nonborder_slot(
    rng: &mut RmgRng,
    scratch: &RmgScratch,
    stride: i32,
    max_slot: i32,
) -> (i32, i32) {
    loop {
        let idx = rng.uniform(0, max_slot);
        let (cx, cy) = (idx % stride, idx / stride);
        let record = scratch.get(cx, cy);
        if (record.x, record.y) != (0, 0) {
            return (cx, cy);
        }
    }
}

fn is_sand_lat_transition(ids: &TileIds, tile: i32) -> bool {
    tile >= ids.sand_lat && tile < ids.sand_lat + LAT_SPAN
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
            sand: 800,
            green: 100,
            rough_lat: -1,
            sand_lat: 810,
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
        args: RockArgs,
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
            args: RockArgs {
                map_w,
                map_h,
                stride,
            },
        }
    }

    fn run_once(seed: u16) -> (i32, World) {
        run_with(seed, ids(), 0)
    }

    fn run_with(seed: u16, identity: TileIds, density: u8) -> (i32, World) {
        let mut w = world();
        for (x, y) in w.grid.native_cells().collect::<Vec<_>>() {
            w.grid.get_mut(x, y).unwrap().density = density;
        }
        let mut rng = RmgRng::new(seed);
        let placed = {
            let mut ctx = RockCtx {
                grid: &mut w.grid,
                scratch: &w.scratch,
                ids: &identity,
                rng: &mut rng,
            };
            run(&mut ctx, &w.args)
        };
        (placed, w)
    }

    #[test]
    fn rock_placement_is_deterministic() {
        let snapshot = |seed| {
            let (_placed, world) = run_once(seed);
            world
                .grid
                .native_cells()
                .map(|(x, y)| world.grid.get(x, y).unwrap().overlay)
                .collect::<Vec<_>>()
        };
        assert_eq!(snapshot(2024), snapshot(2024));
    }

    #[test]
    fn a_rocked_cell_loses_its_density() {
        let (placed, world) = run_with(2024, ids(), 5);
        assert!(placed > 0);
        for (x, y) in world.grid.native_cells() {
            let cell = world.grid.get(x, y).unwrap();
            if cell.overlay != -1 {
                assert_eq!(cell.density, 0);
            }
        }
    }

    #[test]
    fn an_absent_sand_lat_base_still_matches_low_tiles() {
        let mut identity = ids();
        identity.sand_lat = -1;
        let (placed, world) = run_with(2024, identity, 0);
        assert!(placed > 0);
        let overlays: Vec<i32> = world
            .grid
            .native_cells()
            .map(|(x, y)| world.grid.get(x, y).unwrap().overlay)
            .filter(|&overlay| overlay != -1)
            .collect();
        assert!(!overlays.is_empty());
        assert!(
            overlays
                .iter()
                .all(|o| (SROCK_BASE..SROCK_BASE + 5).contains(o))
        );
    }
}
