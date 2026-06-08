use crate::map::rmg::rng::RANGE_K_BITS;
use crate::map::rmg::x87::{self, TruncF64};
use crate::util::native_x87::X87Chop53;

use super::adjacency::border_cells_of;
use super::blob::{BlobCtx, CellHeap, by_key, seed_draw};
use super::shore::{self, ShoreCtx};
use super::water::WaterArgs;

pub(crate) const RIVER_GATE: i32 = 0x14;

const SEED_ATTEMPTS: i32 = 10;

const QUOTA_SCALE: f64 = 0.008;
const QUOTA_BASE: f64 = 100.0;

const MIN_CELLS: i32 = 0x4B;

const SIZE_FLOOR: f64 = 75.0;

const KEY_DIST: f32 = 0.5;
const KEY_RANDOM: f32 = 10.0;
const KEY_DECAY: f32 = 0.02;

const MIN_HEAP_CAP: i32 = 100;

const MAX_SEED_ATTEMPTS: i32 = 200;

const BAND_RINGS: i32 = 2;
const BAND_TAG: i32 = -2;

const CARDINALS: [usize; 4] = [0, 2, 4, 6];

#[derive(Debug, Default, Clone, Copy)]
pub struct WaterQuota {

    pub placed: i32,

    pub region_id: i32,
}

pub fn seed_water_carved(ctx: &mut BlobCtx<'_>, args: &WaterArgs) -> WaterQuota {
    let mut quota = WaterQuota::default();
    quota.region_id += 1;

    if args.water_percent > RIVER_GATE {
        for _ in 0..SEED_ATTEMPTS {
            if super::river::carve(ctx, args, &mut quota, None, false) {
                quota.region_id += 1;
                break;
            }
        }
    }

    for _ in 0..SEED_ATTEMPTS {
        if grow_lake(ctx, args, &mut quota, None) {
            quota.region_id += 1;
            break;
        }
    }
    quota
}

fn water_target(args: &WaterArgs) -> i32 {
    if args.water_percent == 0 {
        return 0;
    }

    X87Chop53::ftol_f64_low_masked(
        TruncF64::from_f64(f64::from(args.playable.h))
            .mul(TruncF64::from_f64(f64::from(args.playable.w)))
            .mul(TruncF64::from_f64(f64::from(args.water_percent)))
            .mul(TruncF64::from_f64(QUOTA_SCALE))
            .add(TruncF64::from_f64(QUOTA_BASE))
            .to_f64(),
    )
}

fn retag_border_band(ctx: &mut BlobCtx<'_>, region: i32, rings: i32, new_id: i32) {
    for _ in 0..rings {
        let border = border_cells_of(ctx.scratch, region);
        for &(x, y) in &border {
            ctx.scratch.get_mut(x, y).region = new_id;
            let cell = ctx.grid.get_mut(x, y).expect("native cell");
            cell.tile = 0;
            cell.sub_tile = 0;
            cell.level = ctx.rollback_level;
        }
    }
}

pub(crate) fn dilate_region_rings(ctx: &mut BlobCtx<'_>, region: i32, rings: i32) -> bool {
    let full = ctx.grid.whole_extent();
    super::meander::dilate_chained(ctx, region, rings, None, [0, 0, full, full])
}

fn growth_key(distance: f32, draw: u32, placed: i32) -> f32 {
    let random_term = TruncF64::from_f64(f64::from(draw))
        .mul(TruncF64::from_f64(f64::from_bits(RANGE_K_BITS)))
        .mul(TruncF64::from_f64(f64::from(KEY_RANDOM)));
    let dist_term =
        TruncF64::from_f64(f64::from(distance)).mul(TruncF64::from_f64(f64::from(KEY_DIST)));
    let decay_term =
        TruncF64::from_f64(f64::from(placed)).mul(TruncF64::from_f64(f64::from(KEY_DECAY)));
    x87::store_f32(random_term.add(dist_term).sub(decay_term))
}

fn prepare_and_seed(
    ctx: &mut BlobCtx<'_>,
    cells: &[(i32, i32)],
    quota: &WaterQuota,
) -> Option<(i32, i32)> {
    for &(x, y) in cells {
        ctx.scratch.get_mut(x, y).stamp = 0;
        ctx.scratch.get_mut(x, y).lake_allow = false;
    }

    retag_border_band(ctx, 0, BAND_RINGS, BAND_TAG);

    for &(x, y) in cells {
        let region = ctx.scratch.get(x, y).region;
        if region == 0 || region == quota.region_id {
            ctx.scratch.get_mut(x, y).lake_allow = true;
        } else if region == BAND_TAG {

            ctx.scratch.get_mut(x, y).region = 0;
        }
    }

    for attempt in 1..=MAX_SEED_ATTEMPTS {
        let rx = seed_draw(ctx.rng, ctx.map_w);
        let ry = seed_draw(ctx.rng, ctx.map_h);
        let seed = (rx + ry + 1, (ctx.map_w - rx) + ry);
        if attempt == MAX_SEED_ATTEMPTS {

            return None;
        }
        if !ctx.scratch.in_diamond(seed.0, seed.1) || ctx.scratch.get(seed.0, seed.1).region != 0 {
            continue;
        }
        if ctx.ids.is_clear(ctx.grid.cell_native(seed.0, seed.1).tile)
            && ctx.scratch.get(seed.0, seed.1).lake_allow
        {
            return Some(seed);
        }
    }
    None
}

fn size_draw(ctx: &mut BlobCtx<'_>, remaining: i32) -> i32 {
    let upper = if remaining > MIN_CELLS {
        remaining
    } else {
        0x4C
    };
    let upper_f = f64::from(upper);

    let mut sigma = f64::from(remaining / 6);
    let mut mean = f64::from(remaining / 3);
    if upper_f < mean - sigma || mean + sigma < SIZE_FLOOR {
        sigma = (upper_f - SIZE_FLOOR) * 0.5;
        mean = sigma + SIZE_FLOOR;
    }
    let sigma_t = TruncF64::from_f64(sigma);
    let mean_t = TruncF64::from_f64(mean);
    loop {
        let value = loop {
            let value = TruncF64::from_f64(ctx.gauss.next(ctx.rng))
                .mul(sigma_t)
                .add(mean_t)
                .to_f64();
            if value >= SIZE_FLOOR {
                break value;
            }
        };
        if value <= upper_f {
            return X87Chop53::ftol_f64_low_masked(value);
        }
    }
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

pub(crate) fn grow_lake(
    ctx: &mut BlobCtx<'_>,
    args: &WaterArgs,
    quota: &mut WaterQuota,
    given_seed: Option<(i32, i32)>,
) -> bool {
    let remaining = water_target(args) - quota.placed;
    if remaining <= MIN_CELLS {
        return false;
    }

    let cells: Vec<(i32, i32)> = ctx.grid.native_cells().collect();
    let region = quota.region_id;

    let seed = match given_seed {
        Some(seed) => {
            for &(x, y) in &cells {
                let cell = ctx.scratch.get_mut(x, y);
                cell.stamp = 0;
                cell.lake_allow = true;
            }
            seed
        }
        None => match prepare_and_seed(ctx, &cells, quota) {
            Some(seed) => seed,
            None => return false,
        },
    };

    let size = size_draw(ctx, remaining);

    let cap = (remaining * 2 + 2).max(MIN_HEAP_CAP) as usize;
    let mut heap = CellHeap::new(cap);
    ctx.scratch.get_mut(seed.0, seed.1).stamp = region;
    heap.push((0.0, seed), by_key);

    let mut alive = true;
    let mut placed = 0i32;
    let mut current = heap.pop(by_key);

    while placed < size {
        let (_, (x, y)) = match current {
            Some(entry) if alive => entry,
            _ => break,
        };
        ctx.scratch.get_mut(x, y).region = region;
        let cell = ctx.grid.get_mut(x, y).expect("native cell");
        cell.tile = ctx.ids.water_base;
        cell.sub_tile = 0;

        for dir in CARDINALS {
            let (nx, ny) = crate::map::rmg::grid::RmgGrid::step(x, y, dir);
            if !ctx.scratch.in_diamond(nx, ny) {
                continue;
            }
            let neighbour = *ctx.scratch.get(nx, ny);
            if neighbour.region == 0 && neighbour.stamp != region {
                let clear = ctx.ids.is_clear(ctx.grid.cell_native(nx, ny).tile);
                if clear && neighbour.lake_allow {
                    let dx = seed.0 - nx;
                    let dy = seed.1 - ny;
                    let distance = x87::approx_sqrt_f32(dx * dx + dy * dy);
                    let draw = ctx.rng.next_u32();
                    ctx.scratch.get_mut(nx, ny).stamp = region;
                    heap.push((growth_key(distance, draw, placed), (nx, ny)), by_key);
                    continue;
                }
            }

            if neighbour.region != 0 && neighbour.region != region {
                alive = false;
            }
        }

        placed += 1;
        current = heap.pop(by_key);
    }

    if let Some(mut entry) = heap.pop(by_key) {
        loop {
            if !alive {
                break;
            }
            let (_, (x, y)) = entry;
            let scratch = *ctx.scratch.get(x, y);
            let clear = ctx.ids.is_clear(ctx.grid.cell_native(x, y).tile);
            if scratch.region == 0 && clear && scratch.lake_allow {
                let cell = ctx.grid.cell_native_mut(x, y);
                cell.tile = ctx.ids.water_base;
                cell.sub_tile = 0;
                ctx.scratch.get_mut(x, y).region = region;
            } else {
                alive = false;
            }
            placed += 1;
            match heap.pop(by_key) {
                Some(next) => entry = next,
                None => break,
            }
        }
    }

    let is_driver_call = given_seed.is_none();
    let committed = alive
        && placed > MIN_CELLS
        && placed > size / 4
        && (!is_driver_call || {
            let mut shore_ctx = ShoreCtx {
                grid: ctx.grid,
                scratch: ctx.scratch,
                ids: ctx.ids,
                blocks: ctx.blocks,
                rng: ctx.rng,
            };
            shore::run(&mut shore_ctx, region, false)
        })
        && (!is_driver_call || dilate_region_rings(ctx, region, 1));

    if !committed {
        rollback(ctx, region);
        return false;
    }

    if is_driver_call {
        for ((x, y), cell) in ctx.grid.cells_in_native_order_mut() {
            if ctx.scratch.get(x, y).region == region && ctx.ids.is_clear(cell.tile) {
                cell.tile = ctx.ids.green;
            }
        }
    }

    quota.placed += placed;
    true
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::grid::RmgGrid;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock, TileBlocks};
    use crate::map::rmg::phases::water::PlayableRect;
    use crate::map::rmg::rng::RmgRng;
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

    fn run_carved(
        map_type: i32,
        seed: u16,
        water_percent: i32,
    ) -> (RmgGrid, RmgScratch, TileIds, RmgRng) {
        let (map_w, map_h) = (34, 42);
        let stride = (map_w + map_h + 1) as usize;
        let (dmin, dmax) = (map_w, map_w + 2 * map_h);
        let mut grid = RmgGrid::new(stride, dmin, dmax);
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
                rollback_level: 4,
            };
            seed_water_carved(&mut ctx, &args);
        }
        (grid, scratch, identity, rng)
    }

    fn water_cells(grid: &RmgGrid, identity: &TileIds) -> Vec<(i32, i32)> {
        grid.native_cells()
            .filter(|&(x, y)| grid.get(x, y).expect("native cell").tile == identity.water_base)
            .collect()
    }

    #[test]
    fn lake_generation_is_deterministic() {
        for map_type in [3, 4] {
            let (first, _, identity, _) = run_carved(map_type, 30011, 20);
            let (second, _, _, _) = run_carved(map_type, 30011, 20);
            assert_eq!(
                water_cells(&first, &identity),
                water_cells(&second, &identity),
                "map type {map_type} is not deterministic"
            );
        }
    }

}
