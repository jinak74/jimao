use crate::map::playfield::PlayfieldBounds;
use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;
use crate::map::rmg::x87::{TruncF64, approx_sqrt_f32};
use crate::util::native_x87::X87Chop53;

use super::area;
use super::blob::{CellHeap, by_key};
use super::regions::{Regions, RmgRegion};
use super::zones::ZoneField;

const AREA_FRACTION: f64 = 0.03;
const MIN_REGION_CELLS: f64 = 400.0;

const SCORE_BASE: i32 = 500_000;

const HALF: f64 = 0.5;

const GATHER_ITER_CAP: i32 = 300;
const GATHER_PER_QUOTA: i32 = 15;

const LAYOUT_SCALE: f64 = 0.01;
const LAYOUT_SPREAD: f64 = 12.0;
const BASE_SLOTS: f64 = 2.0;

const CROSS_REGION_BONUS: f64 = 20.0;

const MIN_DIST_INIT: f64 = 9_999_999.0;

const CLEARING_HEAP_CAP: usize = 800;
const CLEARING_POP_CAP: i32 = 400;

#[derive(Debug, Clone, Copy)]
pub struct StartsArgs {

    pub start_quota: i32,

    pub num_players: i32,

    pub tiberium_layout: i32,
    pub gen_w: i32,
    pub gen_h: i32,

    pub map_w: i32,
}

pub struct StartsCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a mut RmgScratch,
    pub ids: &'a TileIds,
    pub rng: &'a mut RmgRng,
    pub regions: &'a mut Regions,
}

#[derive(Debug, Default)]
pub struct StartsOutcome {

    pub waypoints: Vec<Option<(i16, i16)>>,

    pub region_order: Vec<usize>,

    pub unfilled_start_slots: usize,
}

pub fn run(ctx: &mut StartsCtx<'_>, args: &StartsArgs, zones: &ZoneField) -> StartsOutcome {

    let mut area = TruncF64::from_f64(f64::from(args.gen_h))
        .mul(TruncF64::from_f64(f64::from(args.gen_w)))
        .mul(TruncF64::from_f64(AREA_FRACTION));

    if args.start_quota > crate::map::rmg::NATIVE_MAX_PLAYERS {
        area = area
            .mul(TruncF64::from_f64(f64::from(
                crate::map::rmg::NATIVE_MAX_PLAYERS,
            )))
            .div(TruncF64::from_f64(f64::from(args.start_quota)));
    }
    let floor = TruncF64::from_f64(MIN_REGION_CELLS);
    let threshold =
        X87Chop53::ftol_f64_low_masked(if area.lt(floor) { floor } else { area }.to_f64());

    rebuild_regions(ctx, zones);
    let order = assign_start_quotas(ctx.regions, threshold, args.start_quota);

    let mut outcome = StartsOutcome {
        waypoints: vec![None; args.start_quota.max(0) as usize],
        region_order: order.clone(),
        unfilled_start_slots: 0,
    };
    let mut offset = 0i32;
    for &index in &order {
        place_region_starts(ctx, args, index, offset, &mut outcome);
        offset += ctx.regions.list[index].start_quota;
    }

    outcome.unfilled_start_slots = outcome
        .waypoints
        .iter()
        .filter(|slot| slot.is_none())
        .count();

    outcome
}

fn assign_start_quotas(regions: &mut Regions, threshold: i32, start_quota: i32) -> Vec<usize> {

    let pre_deletion_count = regions.list.len() as i32;
    for index in (0..regions.list.len()).rev() {
        if regions.list[index].cell_count < threshold {
            regions.list.remove(index);
        }
    }

    let mut order: Vec<(i32, usize)> = regions
        .list
        .iter()
        .enumerate()
        .map(|(index, region)| {
            let key = (SCORE_BASE.wrapping_sub(region.cell_count))
                .wrapping_mul(pre_deletion_count)
                .wrapping_add(region.id);
            (key, index)
        })
        .collect();
    order.sort_unstable();

    let total: i32 = order
        .iter()
        .map(|&(_, index)| regions.list[index].cell_count)
        .sum();
    let mut cumulative = 0i32;
    let mut assigned = 0i32;
    for (position, &(_, index)) in order.iter().enumerate() {
        cumulative += regions.list[index].cell_count;
        let quota = if position == order.len() - 1 {
            start_quota - assigned
        } else {
            X87Chop53::ftol_f64_low_masked(
                TruncF64::from_f64(f64::from(cumulative))
                    .div(TruncF64::from_f64(f64::from(total)))
                    .mul(TruncF64::from_f64(f64::from(start_quota)))
                    .add(TruncF64::from_f64(HALF))
                    .sub(TruncF64::from_f64(f64::from(assigned)))
                    .to_f64(),
            )
        };
        regions.list[index].start_quota = quota;
        assigned += quota;
    }

    order.into_iter().map(|(_, index)| index).collect()
}

fn rebuild_regions(ctx: &mut StartsCtx<'_>, zones: &ZoneField) {

    ctx.scratch.reset_region_ids();
    ctx.regions.list.clear();
    ctx.regions.id_counter = 0;

    let coords: Vec<(i32, i32)> = ctx.grid.native_cells().collect();
    for &(x, y) in &coords {
        if ctx.scratch.get(x, y).region != -1 || !zones.is_reference_ground(x, y) {
            continue;
        }
        let id = ctx.regions.id_counter;
        ctx.regions.id_counter += 1;

        let seed = ctx.grid.get(x, y);
        let mut region = RmgRegion::rebuilt(
            id,
            seed.map_or(0, |cell| cell.level),
            seed.is_some_and(|cell| ctx.ids.is_water_shore_or_waterfall(cell.tile)),
            0,
        );

        ctx.scratch.get_mut(x, y).stamp = id;
        let mut stack: Vec<(i16, i16)> = vec![(x as i16, y as i16)];
        while let Some((cx, cy)) = stack.pop() {
            let (cx32, cy32) = (i32::from(cx), i32::from(cy));
            ctx.scratch.get_mut(cx32, cy32).region = id;
            region.cell_count += 1;
            region.cells.push((cx, cy));
            for dir in 0..8 {
                let (nx, ny) = RmgGrid::step(cx32, cy32, dir);

                if !ctx.scratch.in_diamond(nx, ny) {
                    continue;
                }
                if !zones.is_reference_ground(nx, ny) {
                    continue;
                }
                if ctx.scratch.get(nx, ny).stamp != -1 {
                    continue;
                }
                ctx.scratch.get_mut(nx, ny).stamp = id;
                stack.push((nx as i16, ny as i16));
            }
        }
        ctx.regions.list.push(region);
    }
}

fn lane_draw(rng: &mut RmgRng) -> i32 {
    rng.uniform(0, 2)
}

fn gate_6x6(ctx: &StartsCtx<'_>, x: i32, y: i32) -> bool {
    area::area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, (x - 3, y - 3, 6, 6))
}

fn place_region_starts(
    ctx: &mut StartsCtx<'_>,
    args: &StartsArgs,
    region_index: usize,
    offset: i32,
    outcome: &mut StartsOutcome,
) {

    let view = PlayfieldBounds::from_normalized_local_size(
        args.map_w,
        6,
        9,
        args.gen_w - 8,
        args.gen_h - 8,
    );

    let lane = lane_draw(ctx.rng);
    let quota = ctx.regions.list[region_index].start_quota;
    let wanted = lane + quota * GATHER_PER_QUOTA;

    let mut buffer: Vec<(i16, i16)> = Vec::new();
    let mut iterations = 0;
    while (buffer.len() as i32) < wanted && iterations < GATHER_ITER_CAP {
        iterations += 1;
        let count = ctx.regions.list[region_index].cells.len() as i32;
        debug_assert!(count > 0, "regions always own at least their seed");
        let pick = ctx.rng.uniform(0, count - 1);
        let (cx, cy) = ctx.regions.list[region_index].cells[pick as usize];
        let (x, y) = (i32::from(cx), i32::from(cy));
        if !gate_6x6(ctx, x, y) {
            continue;
        }
        let cell = ctx.grid.get(x, y).expect("region cells are in-band");
        if !view.contains_height_aware_packed(x, y, cell.level as i8, cell.slope) {
            continue;
        }

        buffer.push((cx, cy));
    }

    let Some(mut selection) = select_candidates(ctx, args, region_index, &buffer) else {
        return;
    };

    for slot_index in 0..quota {
        let slot = (offset + slot_index) as usize;
        let Some(&cell) = selection.get(slot_index as usize) else {

            break;
        };
        if let Some(way) = outcome.waypoints.get_mut(slot) {
            *way = Some(cell);
        }
        if let Some(grid_cell) = ctx.grid.get_mut(i32::from(cell.0), i32::from(cell.1)) {
            grid_cell.start_marker = true;
        }
    }

    let consumed = (quota.max(0) as usize).min(selection.len());
    selection.drain(..consumed);
    ctx.regions.list[region_index].field_slots = Some(selection);
}

fn select_candidates(
    ctx: &StartsCtx<'_>,
    args: &StartsArgs,
    region_index: usize,
    buffer: &[(i16, i16)],
) -> Option<Vec<(i16, i16)>> {
    let quota = ctx.regions.list[region_index].start_quota;
    let count = buffer.len() as i32;

    let mut target = X87Chop53::ftol_f64_low_masked(
        TruncF64::from_f64(f64::from(args.tiberium_layout))
            .mul(TruncF64::from_f64(LAYOUT_SCALE))
            .mul(TruncF64::from_f64(LAYOUT_SPREAD))
            .div(TruncF64::from_f64(f64::from(args.start_quota)))
            .add(TruncF64::from_f64(BASE_SLOTS))
            .mul(TruncF64::from_f64(f64::from(quota)))
            .to_f64(),
    );
    if quota == 0 && count > 0 {
        target = count;
    }
    if count < target || target == 0 {
        target = count;
        if quota == 0 {
            return None;
        }
    }

    let stamp = |cell: (i16, i16)| ctx.scratch.get(i32::from(cell.0), i32::from(cell.1)).region;
    let dist = |a: (i16, i16), b: (i16, i16)| {
        let dx = i32::from(a.0) - i32::from(b.0);
        let dy = i32::from(a.1) - i32::from(b.1);
        let base = f64::from(approx_sqrt_f32(dy * dy + dx * dx));
        if stamp(a) != stamp(b) {
            base + CROSS_REGION_BONUS
        } else {
            base
        }
    };

    let mut selection: Vec<(i16, i16)> = Vec::new();
    if count >= 2 {

        let mut best = (-1.0f64, usize::MAX);
        for i in 0..buffer.len() - 1 {
            for j in i + 1..buffer.len() {
                let d = dist(buffer[i], buffer[j]);
                if best.0 < d {
                    best = (d, i);
                }
            }
        }
        selection.push(buffer[best.1]);
    } else if count == 1 {

        selection.push(buffer[0]);
        return Some(selection);
    }

    while (selection.len() as i32) < target {

        let mut best = (-1.0f64, usize::MAX);
        for (index, &candidate) in buffer.iter().enumerate() {
            let mut min_dist = MIN_DIST_INIT;
            for &selected in &selection {
                let d = dist(candidate, selected);
                if d < min_dist {
                    min_dist = d;
                }
            }
            if best.0 < min_dist {
                best = (min_dist, index);
            }
        }
        if best.1 == usize::MAX {
            break;
        }
        selection.push(buffer[best.1]);
    }
    Some(selection)
}

pub fn mark_start_areas(ctx: &mut StartsCtx<'_>, args: &StartsArgs, outcome: &StartsOutcome) {
    let coords: Vec<(i32, i32)> = ctx.grid.native_cells().collect();
    for player in 0..args.num_players.max(0) {
        let marker = player + 1;

        for &(x, y) in &coords {
            ctx.scratch.get_mut(x, y).stamp = 0;
        }
        let Some(Some(seed)) = outcome.waypoints.get(player as usize) else {

            continue;
        };
        let seed = (i32::from(seed.0), i32::from(seed.1));
        ctx.scratch.get_mut(seed.0, seed.1).stamp = marker;
        let mut heap = CellHeap::new(CLEARING_HEAP_CAP);
        heap.push((0.0, seed), by_key);

        let mut pops = 0;
        while pops < CLEARING_POP_CAP {
            let Some((_, (x, y))) = heap.pop(by_key) else {
                break;
            };
            pops += 1;
            ctx.scratch.get_mut(x, y).water_lock = true;
            for dir in 0..8 {
                let (nx, ny) = RmgGrid::step(x, y, dir);
                if !ctx.scratch.in_diamond(nx, ny) {
                    continue;
                }
                if ctx.scratch.get(nx, ny).stamp != 0 {
                    continue;
                }
                let clear = ctx
                    .grid
                    .get(nx, ny)
                    .is_some_and(|cell| ctx.ids.is_clear(cell.tile));
                if !clear {
                    continue;
                }
                let (dx, dy) = (nx - seed.0, ny - seed.1);
                let key = approx_sqrt_f32(dx * dx + dy * dy);

                ctx.scratch.get_mut(nx, ny).stamp = marker;
                heap.push((key, (nx, ny)), by_key);
            }
        }
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock, TileBlocks};
    use crate::map::rmg::phases::zones::{self, ZoneKind, ZoneParams};
    use crate::map::theater::TheaterCliffRanges;

    struct ClearBlocks;

    impl TileBlocks for ClearBlocks {
        fn block(&self, tile: i32) -> Option<&TileBlock> {
            static CLEAR: std::sync::OnceLock<TileBlock> = std::sync::OnceLock::new();
            static WATER: std::sync::OnceLock<TileBlock> = std::sync::OnceLock::new();
            let block = |terrain: u8| TileBlock {
                width: 1,
                height: 1,
                subtiles: vec![Some(SubTile {
                    height: 0,
                    terrain,
                    slope: 0,
                })],
            };
            Some(if (500..600).contains(&tile) {
                WATER.get_or_init(|| block(9))
            } else {
                CLEAR.get_or_init(|| block(0))
            })
        }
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

    fn args() -> StartsArgs {
        StartsArgs {
            start_quota: 4,
            num_players: 4,
            tiberium_layout: 50,
            gen_w: 40,
            gen_h: 36,
            map_w: 44,
        }
    }

    fn world(args: &StartsArgs) -> (RmgGrid, RmgScratch) {
        let (map_w, map_h) = (args.gen_w + 4, args.gen_h + 12);
        let stride = (map_w + map_h + 1) as usize;
        let (dmin, dmax) = (map_w, map_w + 2 * map_h);
        let mut grid = RmgGrid::new(stride, dmin, dmax);
        let scratch = RmgScratch::new(stride, dmin, dmax);
        let coords: Vec<(i32, i32)> = grid.native_cells().collect();
        for (x, y) in coords {
            grid.get_mut(x, y).unwrap().tile = 0;
        }
        (grid, scratch)
    }

    fn zone_field(grid: &RmgGrid, args: &StartsArgs) -> zones::ZoneField {
        let mut wheel = [false; zones::LAND_TYPES];
        wheel[3] = true;
        zones::compute(
            grid,
            &ClearBlocks,
            &ZoneParams {
                playfield: PlayfieldBounds::from_normalized_local_size(
                    args.map_w, 2, 5, args.gen_w, args.gen_h,
                ),
                wheel_impassable: wheel,
                cliff_back_impassability: 2,
                overlays: &[],
            },
            ZoneKind::Amphibious,
        )
    }

    fn run_phase(seed: u16) -> (StartsOutcome, Regions, RmgGrid, RmgScratch) {
        let args = args();
        let (mut grid, mut scratch) = world(&args);
        let identity = ids();
        let field = zone_field(&grid, &args);
        let mut rng = RmgRng::new(seed);
        let mut regions = Regions::default();
        let outcome = {
            let mut ctx = StartsCtx {
                grid: &mut grid,
                scratch: &mut scratch,
                ids: &identity,
                rng: &mut rng,
                regions: &mut regions,
            };
            let outcome = run(&mut ctx, &args, &field);
            mark_start_areas(&mut ctx, &args, &outcome);
            outcome
        };
        (outcome, regions, grid, scratch)
    }

    #[test]
    fn the_phase_is_deterministic() {
        let snapshot = |seed| {
            let (outcome, regions, _, scratch) = run_phase(seed);
            let quotas: Vec<i32> = regions.list.iter().map(|r| r.start_quota).collect();
            let slots: Vec<Option<Vec<(i16, i16)>>> =
                regions.list.iter().map(|r| r.field_slots.clone()).collect();
            let locks = scratch
                .cells()
                .iter()
                .filter(|record| record.water_lock)
                .count();
            (outcome.waypoints.clone(), quotas, slots, locks)
        };
        assert_eq!(snapshot(2024), snapshot(2024));
    }

    fn int(value: &serde_json::Value) -> i32 {
        value.as_i64().unwrap() as i32
    }

    fn pairs(value: &serde_json::Value) -> Vec<(i16, i16)> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (int(&c[0]) as i16, int(&c[1]) as i16))
            .collect()
    }

    fn native_scene(doc: &serde_json::Value, input: &serde_json::Value) -> (RmgGrid, RmgScratch) {
        let mut grid = RmgGrid::new(33, 16, 48);
        let mut scratch = RmgScratch::new(33, 16, 48);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let cell = grid.get_mut(x, y).unwrap();
            (cell.tile, cell.sub_tile, cell.level, cell.slope) = (0, 0, 0, 0);
        }
        let list = |key: &str| input.get(key).map_or(&[][..], |v| v.as_array().unwrap());
        for c in list("tiles") {
            let family = c[2].as_str().unwrap();
            grid.get_mut(int(&c[0]), int(&c[1])).unwrap().tile =
                int(&doc["scene"]["tiles"][family]);
        }
        for c in list("rough") {
            grid.get_mut(int(&c[0]), int(&c[1])).unwrap().tile =
                int(&doc["scene"]["tiles"]["rough"]);
        }
        for c in list("terrain") {
            let cell = grid.get_mut(int(&c[0]), int(&c[1])).unwrap();
            (cell.level, cell.slope) = (int(&c[2]) as u8, int(&c[3]) as u8);
        }
        for c in list("regions") {
            scratch.get_mut(int(&c[0]), int(&c[1])).region = int(&c[2]);
        }
        (grid, scratch)
    }

    fn native_ids(doc: &serde_json::Value) -> TileIds {
        let tile = |name: &str| int(&doc["scene"]["tiles"][name]);
        TileIds {
            paved_roads: tile("paved_roads"),
            paved_road_ends: tile("paved_road_ends"),
            misc_pave: tile("misc_pave"),
            pave: tile("pave"),
            ..ids()
        }
    }

    fn assert_native_rng(doc: &serde_json::Value, row: &serde_json::Value, rng: RmgRng) {
        assert_eq!(
            rng.into_continuation().into_native_parts(),
            super::super::cliff_native_tests::native_state(doc, &row["rng_after"])
                .into_native_parts(),
            "{}: exit RNG",
            row["input"]["id"]
        );
    }

    struct LandBlocks;

    impl TileBlocks for LandBlocks {
        fn block(&self, tile: i32) -> Option<&TileBlock> {
            static BLOCKS: std::sync::OnceLock<[TileBlock; 4]> = std::sync::OnceLock::new();
            let blocks = BLOCKS.get_or_init(|| {
                [0, 9, 0xA, 7].map(|terrain| TileBlock {
                    width: 1,
                    height: 1,
                    subtiles: vec![Some(SubTile {
                        height: 0,
                        terrain,
                        slope: 0,
                    })],
                })
            });
            Some(match tile {
                500 => &blocks[1],
                400 => &blocks[2],
                300 => &blocks[3],
                _ => &blocks[0],
            })
        }
    }

}
