use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::phases::adjacency::border_cells_of;
use crate::map::rmg::phases::blob::{CellHeap, by_key};
use crate::map::rmg::rng::{RANGE_K_BITS, RmgRng};
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;
use crate::map::rmg::x87::{self, Gaussian, TruncF64, approx_sqrt};
use crate::util::direction_tables::native_atan_from_table;
use crate::util::native_x87::X87Chop53;

const SMALL_BLOB_POPS: i32 = 0x4A;

const LARGE_REGION_CELLS: i32 = 8000;

#[derive(Debug, Clone)]
pub struct RmgRegion {
    pub id: i32,

    pub level: u8,

    pub active: bool,
    pub cell_count: i32,

    pub cells: Vec<(i16, i16)>,

    pub start_quota: i32,

    pub field_slots: Option<Vec<(i16, i16)>>,
}

#[derive(Debug, Default)]
pub struct Regions {
    pub list: Vec<RmgRegion>,
    pub id_counter: i32,
}

impl RmgRegion {

    pub fn rebuilt(id: i32, level: u8, active: bool, cell_count: i32) -> Self {
        Self {
            id,
            level,
            active,
            cell_count,
            cells: Vec::new(),
            start_quota: 0,
            field_slots: None,
        }
    }
}

pub struct RegionCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a mut RmgScratch,
    pub ids: &'a TileIds,
    pub rng: &'a mut RmgRng,
    pub map_type: i32,

    pub default_level: u8,
}

fn water_ish(ids: &TileIds, tile: i32) -> bool {
    ids.is_water_shore_or_waterfall(tile)
}

fn region_class(ids: &TileIds, tile: i32) -> bool {
    water_ish(ids, tile) || ids.is_green_lat(tile)
}

pub fn run(ctx: &mut RegionCtx<'_>) -> Regions {
    let mut regions = Regions::default();
    ctx.scratch.reset_region_ids();
    partition(ctx, &mut regions);

    let mode34 = matches!(ctx.map_type, 3 | 4);
    let seeded = regions.list.len();
    for index in 0..seeded {
        if !regions.list[index].active {
            continue;
        }
        let passes =
            4 + i32::from(regions.list[index].cell_count > LARGE_REGION_CELLS) + i32::from(!mode34);
        let (id, level) = (regions.list[index].id, regions.list[index].level);
        let _ = expand(ctx, id, level, passes);
        water_propagate(ctx, id);
    }

    flood_unowned(ctx, &mut regions);

    regions
}

fn partition(ctx: &mut RegionCtx<'_>, regions: &mut Regions) {
    let width = ctx.scratch.width();
    for index in 0..width * width {
        let record = ctx.scratch.cells()[index];
        let coord = (i32::from(record.x), i32::from(record.y));
        if record.region != -1 || coord == (0, 0) {
            continue;
        }
        let tile = ctx.grid.cell_native(coord.0, coord.1).tile;
        if region_class(ctx.ids, tile) {
            flood_fill(ctx, regions, coord);
        }
    }
}

pub(crate) fn flood_unowned(ctx: &mut RegionCtx<'_>, regions: &mut Regions) {
    let width = ctx.scratch.width();
    for index in 0..width * width {
        let record = ctx.scratch.cells()[index];
        let coord = (i32::from(record.x), i32::from(record.y));
        if record.region != -1 || coord == (0, 0) {
            continue;
        }
        flood_fill(ctx, regions, coord);
    }
}

fn flood_fill(ctx: &mut RegionCtx<'_>, regions: &mut Regions, seed: (i32, i32)) {
    let id = regions.id_counter;
    let seed_tile = ctx.grid.cell_native(seed.0, seed.1).tile;
    let seed_class = region_class(ctx.ids, seed_tile);
    let seed_level = ctx.grid.cell_native(seed.0, seed.1).level;

    let mut stack: Vec<(i32, i32)> = vec![seed];
    let mut pops = 0i32;
    while let Some(coord) = stack.pop() {
        pops += 1;
        {
            let record = ctx.scratch.get_mut(coord.0, coord.1);
            record.stamp = id;
            record.region = id;
        }
        for dir in 0..8 {
            let (nx, ny) = RmgGrid::step(coord.0, coord.1, dir);
            if !ctx.scratch.in_diamond(nx, ny) {
                continue;
            }
            if ctx.scratch.get(nx, ny).region != -1 || ctx.scratch.get(nx, ny).stamp == id {
                continue;
            }

            ctx.scratch.get_mut(nx, ny).stamp = id;
            let neighbor = *ctx.grid.cell_native(nx, ny);
            if neighbor.level != seed_level {
                continue;
            }
            if region_class(ctx.ids, neighbor.tile) == seed_class {
                stack.push((nx, ny));
            }
        }
    }

    if pops <= SMALL_BLOB_POPS && !seed_class {
        if id == 0 {
            if dissolve_first_region(ctx) {
                return;
            }
        } else {
            let mut cand = (seed.0 - 1, seed.1);
            if !ctx.scratch.in_diamond(cand.0, cand.1) {
                cand = (seed.0, seed.1 - 1);
            }
            if ctx.scratch.in_diamond(cand.0, cand.1) {
                let adopt_id = ctx.scratch.get(cand.0, cand.1).region;
                let adopt_level = ctx.grid.cell_native(cand.0, cand.1).level;
                rewrite_blob(ctx, id, adopt_id, adopt_level);
                return;
            }
        }
    }

    regions.id_counter += 1;
    let mut region = RmgRegion {
        id,
        level: seed_level,
        active: seed_class,
        cell_count: 0,
        cells: Vec::new(),
        start_quota: 0,
        field_slots: None,
    };
    let width = ctx.scratch.width();
    for index in 0..width * width {
        let record = ctx.scratch.cells()[index];
        if record.region == id && (record.x, record.y) != (0, 0) {
            region.cell_count += 1;
        }
    }
    regions.list.push(region);
}

fn dissolve_first_region(ctx: &mut RegionCtx<'_>) -> bool {
    let border = border_cells_of(ctx.scratch, 0);

    if border.is_empty() {
        return false;
    }
    let pick = border[ctx.rng.uniform(0, border.len() as i32 - 1) as usize];
    let pick_level = ctx.grid.cell_native(pick.0, pick.1).level;

    for dir in 0..8 {
        let (nx, ny) = RmgGrid::step(pick.0, pick.1, dir);
        if !ctx.scratch.in_diamond(nx, ny) {
            continue;
        }
        let neighbor = *ctx.grid.cell_native(nx, ny);
        if neighbor.level != pick_level && !water_ish(ctx.ids, neighbor.tile) {
            rewrite_blob(ctx, 0, -1, neighbor.level);
            return true;
        }
    }
    false
}

fn rewrite_blob(ctx: &mut RegionCtx<'_>, blob_id: i32, adopt_id: i32, adopt_level: u8) {
    let level = if adopt_level != 0xFF {
        adopt_level
    } else {
        ctx.default_level
    };
    for ((x, y), cell) in ctx.grid.cells_in_native_order_mut() {
        let record = ctx.scratch.get_mut(x, y);
        if record.region != blob_id {
            continue;
        }
        record.region = adopt_id;
        record.water_region = false;
        cell.tile = 0;
        cell.sub_tile = 0;
        cell.level = level;
    }
}

fn expand(ctx: &mut RegionCtx<'_>, id: i32, level: u8, passes: i32) -> bool {
    let mut frontier = boundary(ctx, id);
    for _ in 0..passes {
        let mut next: Vec<(i32, i32)> = Vec::new();
        for &(x, y) in &frontier {
            for dir in 0..8 {
                let (nx, ny) = RmgGrid::step(x, y, dir);
                if !ctx.scratch.in_diamond(nx, ny) {
                    continue;
                }
                let neighbor = *ctx.grid.cell_native(nx, ny);
                if neighbor.level != level {
                    continue;
                }
                let owner = ctx.scratch.get(nx, ny).region;
                if owner == id {
                    continue;
                }
                if owner != -1 {
                    return false;
                }
                if !(ctx.ids.is_clear(neighbor.tile) || ctx.ids.is_green_lat(neighbor.tile)) {
                    return false;
                }
                ctx.scratch.get_mut(nx, ny).region = id;
                ctx.grid.cell_native_mut(nx, ny).level = level;
                next.push((nx, ny));
            }
        }
        frontier = next;
    }
    true
}

fn boundary(ctx: &mut RegionCtx<'_>, id: i32) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let walk = ctx.grid.native_cells();
    for (x, y) in walk {
        if ctx.scratch.get(x, y).region != id {
            continue;
        }
        let is_border = (0..8).any(|dir| {
            let (nx, ny) = RmgGrid::step(x, y, dir);
            ctx.scratch.in_diamond(nx, ny) && ctx.scratch.get(nx, ny).region != id
        });
        if is_border {
            out.push((x, y));
        }
    }
    out
}

fn water_propagate(ctx: &mut RegionCtx<'_>, id: i32) {
    let mut stack = boundary(ctx, id);
    while let Some((x, y)) = stack.pop() {
        for dir in 0..8 {
            let (nx, ny) = RmgGrid::step(x, y, dir);
            if !ctx.scratch.in_diamond(nx, ny) {
                continue;
            }
            let record = ctx.scratch.get(nx, ny);
            if record.water_region && record.region == -1 {
                ctx.scratch.get_mut(nx, ny).region = id;
                stack.push((nx, ny));
            }
        }
    }
}

const SPLIT_CANDIDATE: i32 = -2;
const SPLIT_GROWN: i32 = -3;

const SPLIT_MERGE_MAX_CELLS: i32 = 100;

const SPLIT_HEADING_SCALE_BITS: u64 = 0x3E19_21FB_545D_4F13;

pub fn split_oversized(
    ctx: &mut RegionCtx<'_>,
    gauss: &mut Gaussian,
    regions: &mut Regions,
    region_size: i32,
    gen_w: i32,
    gen_h: i32,
) {
    debug_assert!(
        regions
            .list
            .iter()
            .enumerate()
            .all(|(pos, r)| r.id == pos as i32),
        "the rebuild indexes regions by id; ids must equal list positions"
    );

    for region in &mut regions.list {
        region.cells.clear();
        region.cell_count = 0;
    }
    let width = ctx.scratch.width();
    for index in (0..width * width).rev() {
        let record = ctx.scratch.cells()[index];
        let (x, y) = (i32::from(record.x), i32::from(record.y));

        if ctx.scratch.in_diamond(x, y) && (0..regions.list.len() as i32).contains(&record.region) {
            let region = &mut regions.list[record.region as usize];
            region.cell_count += 1;
            region.cells.push((record.x, record.y));
        }
    }

    let scaled = TruncF64::from_f64(f64::from(region_size))
        .mul(TruncF64::from_f64(0.005))
        .add(TruncF64::from_f64(0.05))
        .mul(TruncF64::from_f64(f64::from(gen_h)))
        .mul(TruncF64::from_f64(f64::from(gen_w)));
    let threshold = X87Chop53::ftol_f64_low_masked(scaled.add(scaled).to_f64());

    let mut finalised: Vec<bool> = Vec::new();
    'restart: loop {
        for index in 0..regions.list.len() {
            let region = &regions.list[index];
            let id = region.id as usize;
            if region.active || finalised.get(id).copied().unwrap_or(false) {
                continue;
            }
            if region.cell_count > threshold {
                split_region(ctx, gauss, regions, index);
                continue 'restart;
            }
            if finalised.len() <= id {
                finalised.resize(id + 1, false);
            }
            finalised[id] = true;
        }
        break;
    }
}

fn split_region(
    ctx: &mut RegionCtx<'_>,
    gauss: &mut Gaussian,
    regions: &mut Regions,
    index: usize,
) {
    let own_id = regions.list[index].id;
    let own_cells = std::mem::take(&mut regions.list[index].cells);
    let area = regions.list[index].cell_count;

    for record in ctx.scratch.cells_mut() {
        record.stamp = -1;
    }
    for &(x, y) in &own_cells {
        ctx.scratch.get_mut(i32::from(x), i32::from(y)).region = SPLIT_CANDIDATE;
    }

    let max_steps = ctx.rng.uniform(area / 8, area / 3);
    let pick = ctx.rng.uniform(0, own_cells.len() as i32 - 1) as usize;
    let seed = (i32::from(own_cells[pick].0), i32::from(own_cells[pick].1));

    let mut heap = CellHeap::new(2 * area.max(0) as usize + 10);
    ctx.scratch.get_mut(seed.0, seed.1).stamp = SPLIT_GROWN;
    heap.push((0.0, seed), by_key);
    let mut node = heap.pop(by_key);

    let mut heading = TruncF64::from_f64(f64::from(ctx.rng.next_u32()))
        .mul(TruncF64::from_f64(f64::from_bits(SPLIT_HEADING_SCALE_BITS)));
    let quarter_turn_half = TruncF64::from_f64(std::f64::consts::FRAC_PI_8);
    let mut steps = 0;
    while let Some((_, cell)) = node {
        if steps >= max_steps {
            break;
        }
        ctx.scratch.get_mut(cell.0, cell.1).region = SPLIT_GROWN;
        for dir in [0usize, 2, 4, 6] {
            let (nx, ny) = RmgGrid::step(cell.0, cell.1, dir);
            if !ctx.scratch.in_diamond(nx, ny) {
                continue;
            }
            let record = ctx.scratch.get(nx, ny);
            if record.region != SPLIT_CANDIDATE || record.stamp == SPLIT_GROWN {
                continue;
            }

            if !ctx.ids.is_clear(ctx.grid.cell_native(nx, ny).tile) {
                continue;
            }
            let key = split_frontier_cost(ctx.rng, seed, (nx, ny), heading);
            ctx.scratch.get_mut(nx, ny).stamp = SPLIT_GROWN;
            heap.push((key, (nx, ny)), by_key);
        }
        steps += 1;

        heading = TruncF64::from_f64(gauss.next(ctx.rng))
            .mul(quarter_turn_half)
            .add(heading);
        if heap.is_empty() {
            break;
        }
        node = heap.pop(by_key);
    }

    for record in ctx.scratch.cells_mut() {
        record.stamp = -1;
    }
    while let Some((_, cell)) = heap.pop(by_key) {
        ctx.scratch.get_mut(cell.0, cell.1).region = SPLIT_GROWN;
    }

    let mut pieces: Vec<i32> = Vec::new();
    for &(x, y) in own_cells.iter().rev() {
        let start = (i32::from(x), i32::from(y));
        let marker = ctx.scratch.get(start.0, start.1).region;
        if marker >= -1 {
            continue;
        }
        let id = regions.id_counter;
        regions.id_counter += 1;
        let seed_cell = *ctx.grid.cell_native(start.0, start.1);
        let mut piece =
            RmgRegion::rebuilt(id, seed_cell.level, water_ish(ctx.ids, seed_cell.tile), 1);
        piece.cells.push((x, y));
        ctx.scratch.get_mut(start.0, start.1).region = id;
        let mut stack = vec![start];
        while let Some((cx, cy)) = stack.pop() {
            for dir in 0..8 {
                let (nx, ny) = RmgGrid::step(cx, cy, dir);
                if ctx.scratch.in_diamond(nx, ny) && ctx.scratch.get(nx, ny).region == marker {
                    piece.cells.push((nx as i16, ny as i16));
                    piece.cell_count += 1;
                    ctx.scratch.get_mut(nx, ny).region = id;
                    stack.push((nx, ny));
                }
            }
        }
        regions.list.push(piece);
        pieces.push(id);
    }

    let mut merged: Vec<i32> = Vec::new();
    for &piece_id in pieces.iter().rev() {
        if merged.contains(&piece_id) {
            continue;
        }
        let piece_pos = position_of(regions, piece_id).expect("split piece is listed");

        let mut adjacent = vec![false; regions.id_counter.max(0) as usize];
        for &(x, y) in &regions.list[piece_pos].cells {
            for dir in 0..8 {
                let (nx, ny) = RmgGrid::step(i32::from(x), i32::from(y), dir);
                if !ctx.scratch.in_diamond(nx, ny) {
                    continue;
                }
                let owner = ctx.scratch.get(nx, ny).region;
                if owner >= 0 && owner != piece_id {
                    adjacent[owner as usize] = true;
                }
            }
        }

        let mut best: Option<(i32, i32)> = None;
        let mut best_count = -1;
        let (mut low, mut high) = (-1i32, -1i32);
        for (neighbour_id, _) in adjacent.iter().enumerate().filter(|(_, on)| **on) {
            let Some(pos) = position_of(regions, neighbour_id as i32) else {
                continue;
            };
            let neighbour = &regions.list[pos];
            if merged.contains(&neighbour.id) {
                continue;
            }
            let level = i32::from(neighbour.level as i8);
            if best_count < neighbour.cell_count && !neighbour.active {
                best = Some((neighbour.id, level));
                best_count = neighbour.cell_count;
            }
            if low == -1 {
                (low, high) = (level, level);
            } else {
                high = high.max(level);
                low = low.min(level);
            }
        }
        let mut candidates: Vec<i32> = Vec::new();
        if high == low {
            if low > 3 {
                candidates.push(low - 4);
            }
            if high < 8 {
                candidates.push(high + 4);
            }
        } else if high - low == 4 {
            candidates.extend([high, low]);
        } else if high - low == 8 {
            candidates.push((high + low) / 2);
        }

        if matches!(ctx.map_type, 3 | 4) {
            candidates.retain(|&level| level != 0);
        }

        let old_level = i32::from(regions.list[piece_pos].level as i8);
        if regions.list[piece_pos].cell_count <= SPLIT_MERGE_MAX_CELLS {
            let Some((best_id, best_level)) = best else {
                continue;
            };
            regions.list[piece_pos].level = best_level as u8;
            shift_region_level(ctx, piece_id, best_level - old_level);
            let cells = regions.list[piece_pos].cells.clone();
            let best_pos = position_of(regions, best_id).expect("neighbour is listed");
            for &(x, y) in cells.iter().rev() {
                regions.list[best_pos].cells.push((x, y));
                regions.list[best_pos].cell_count += 1;
                ctx.scratch.get_mut(i32::from(x), i32::from(y)).region = best_id;
            }
            merged.push(piece_id);
        } else if candidates.is_empty() {

            ctx.rng.next_u32();
        } else {

            let level = candidates[ctx.rng.uniform(0, candidates.len() as i32 - 1) as usize];
            regions.list[piece_pos].level = level as u8;
            shift_region_level(ctx, piece_id, level - old_level);
        }
    }

    regions
        .list
        .retain(|region| region.id != own_id && !merged.contains(&region.id));
}

fn position_of(regions: &Regions, id: i32) -> Option<usize> {
    regions.list.iter().position(|region| region.id == id)
}

fn shift_region_level(ctx: &mut RegionCtx<'_>, id: i32, delta: i32) {
    for ((x, y), cell) in ctx.grid.cells_in_native_order_mut() {
        if ctx.scratch.get(x, y).region == id {
            cell.level = cell.level.wrapping_add(delta as u8);
        }
    }
}

fn split_frontier_cost(
    rng: &mut RmgRng,
    seed: (i32, i32),
    cell: (i32, i32),
    heading: TruncF64,
) -> f32 {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};
    let tf = TruncF64::from_f64;
    let dx = cell.0 - seed.0;
    let dy = cell.1 - seed.1;
    let distance = approx_sqrt(tf(f64::from(dy * dy + dx * dx)));
    let angle = if dx == 0 {
        tf(FRAC_PI_2)
    } else {
        let ratio = tf(f64::from(dy)).div(tf(f64::from(dx))).neg();
        let angle = TruncF64::from(native_atan_from_table(ratio.into()));
        if dx < 0 { angle.add(tf(PI)) } else { angle }
    };
    let mut off = angle.sub(heading).abs();
    while !off.lt(tf(TAU)) {
        off = off.sub(tf(TAU));
    }
    if tf(PI).lt(off) {
        off = tf(TAU).sub(off);
    }
    let noise = tf(f64::from(rng.next_u32()))
        .mul(tf(f64::from_bits(RANGE_K_BITS)))
        .mul(tf(2.5));
    let cost = noise.add(tf(1.5).mul(off)).add(tf(0.15).mul(distance));
    x87::store_f32(cost)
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

    fn world() -> (RmgGrid, RmgScratch) {
        let (map_w, map_h) = (20, 16);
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

    fn ctx<'a>(
        grid: &'a mut RmgGrid,
        scratch: &'a mut RmgScratch,
        identity: &'a TileIds,
        rng: &'a mut RmgRng,
    ) -> RegionCtx<'a> {
        RegionCtx {
            grid,
            scratch,
            ids: identity,
            rng,
            map_type: 1,
            default_level: 4,
        }
    }

    fn native_state_hex(rng: RmgRng) -> String {
        let (locked, words, a, b) = rng.into_continuation().into_native_parts();
        let mut bytes = vec![locked, 0, 0, 0];
        bytes.extend_from_slice(&(a as u32).to_le_bytes());
        bytes.extend_from_slice(&(b as u32).to_le_bytes());
        for word in words {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn oracle_diamond() -> Vec<(i32, i32)> {
        let scratch = RmgScratch::new(33, 16, 48);
        (0..33)
            .flat_map(|y| (0..33).map(move |x| (x, y)))
            .filter(|&(x, y)| scratch.in_diamond(x, y))
            .collect()
    }

    fn hex_bytes(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn partition_is_deterministic() {
        let outcome = |seed| {
            let (mut grid, mut scratch) = world();
            let identity = ids();

            for &(x, y) in &[(14, 9), (15, 9), (16, 10)] {
                if grid.is_valid(x, y) {
                    grid.get_mut(x, y).unwrap().tile = 500;
                }
            }
            let mut rng = RmgRng::new(seed);
            let mut context = ctx(&mut grid, &mut scratch, &identity, &mut rng);
            let regions = run(&mut context);
            let map: Vec<i32> = grid
                .native_cells()
                .collect::<Vec<_>>()
                .iter()
                .map(|&(x, y)| scratch.get(x, y).region)
                .collect();
            (regions.list.len(), map)
        };
        assert_eq!(outcome(42), outcome(42));
    }

}
