use crate::map::entities::EntityCategory;
use crate::map::playfield::PlayfieldBounds;
use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::{RANGE_K_BITS, RmgRng};
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::{TILE_UNASSIGNED, TileIds};
use crate::map::rmg::x87::{self, Gaussian, TruncF64};
use crate::map::rmg::{RmgConstructionPhase, RmgConstructionTrace};
use crate::util::native_x87::X87Chop53;

use super::area::{area_admits_paving, corners_in_diamond};
use super::blob::{CellHeap, by_key};
use super::carve::stamp_iso_block;
use super::shore::TileBlocks;
use super::trees::RecalcRock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrbanStructure {
    pub name: String,

    pub footprint: Option<Vec<(i16, i16)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrbanFoot {
    pub name: String,
    pub known: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UrbanCatalog {
    pub structures: Vec<UrbanStructure>,
    pub infantry: Vec<UrbanFoot>,
    pub vehicles: Vec<UrbanFoot>,

    pub props: Vec<UrbanStructure>,
    pub trees: Vec<String>,

    pub farms: Vec<UrbanStructure>,
    pub landmarks: Vec<UrbanStructure>,

    pub derelicts: Vec<UrbanStructure>,

    pub civilians: SpawnFoots,
    pub animals: SpawnFoots,
    pub wild: SpawnFoots,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnFoots {
    pub infantry: Vec<String>,
    pub vehicles: Vec<String>,
    pub water_infantry: Vec<String>,
    pub water_vehicles: Vec<String>,
}

impl SpawnFoots {
    pub fn is_empty(&self) -> bool {
        self.infantry.is_empty()
            && self.vehicles.is_empty()
            && self.water_infantry.is_empty()
            && self.water_vehicles.is_empty()
    }

    pub fn len(&self) -> usize {
        self.infantry.len()
            + self.vehicles.len()
            + self.water_infantry.len()
            + self.water_vehicles.len()
    }

    pub fn water_len(&self) -> usize {
        self.water_infantry.len() + self.water_vehicles.len()
    }
}

pub struct UrbanInputs<'a> {
    pub catalog: &'a UrbanCatalog,

    pub main_draw: &'a dyn Fn() -> u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrbanObject {
    pub name: String,
    pub category: EntityCategory,
    pub cell: (i16, i16),

    pub facing: u8,

    pub derelict: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct UrbanArgs {

    pub urban_presence: i32,

    pub map_w: i32,
    pub map_h: i32,

    pub stride: i32,

    pub jim_fill: Option<i32>,

    pub civilian_amount: i32,
}

pub struct UrbanCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a mut RmgScratch,
    pub ids: &'a TileIds,
    pub blocks: &'a dyn TileBlocks,
    pub rng: &'a mut RmgRng,
    pub gauss: &'a mut Gaussian,
    pub playfield: &'a PlayfieldBounds,

    pub recalc_rock: &'a RecalcRock,
    pub inputs: &'a UrbanInputs<'a>,
}

pub struct UrbanOutput<'a> {
    pub objects: &'a mut Vec<UrbanObject>,
    pub trace: &'a mut RmgConstructionTrace,

    pub entity_base: usize,

    pub trees: &'a mut Vec<(String, i16, i16)>,
}

const NORTH: usize = 0;
const EAST: usize = 2;
const SOUTH: usize = 4;

const MAX_SEED_PICKS: i32 = 200;

const MAX_SEED_SCANS: i32 = 20;

const MAX_ATTEMPTS: i32 = 10;

const MAX_PLACEMENTS: i32 = 60;

const REUSABLE_STRUCTURES: usize = 18;

const FILL_MIN_AREA: i32 = 300;
const FILL_MAX_AREA: i32 = 1700;
const FILL_COVER_PERCENT: i64 = 120;
const FILL_ATTEMPTS_PER_DISTRICT: i32 = 3;
const FILL_COMPACTNESS: f64 = 2.2;

const FILL_STRUCTURE_BUDGET: i64 = 2400;
const FILL_STRUCTURES_PER_DISTRICT: i64 = 30;

const BUILDINGS_PER_PROP: i32 = 4;
const TREES_PER_BUILDING: i32 = 1;
const KERB_TRIES: i32 = 20;

const PLAZAS: [(i32, i32); 5] = [(6, 4), (4, 6), (4, 4), (4, 2), (2, 4)];

fn t(value: f64) -> TruncF64 {
    TruncF64::from_f64(value)
}

fn ftol(value: TruncF64) -> i32 {
    X87Chop53::ftol_f64_low_masked(value.to_f64())
}

fn step(cell: (i32, i32), dir: usize) -> (i32, i32) {
    RmgGrid::step(cell.0, cell.1, dir)
}

pub fn run(ctx: &mut UrbanCtx<'_>, args: &UrbanArgs, out: &mut UrbanOutput<'_>) {
    let presence = f64::from(args.urban_presence);
    let (target, max_attempts, share) = match args.jim_fill {
        Some(fill) => fill_plan(ctx, args, fill),

        None => (
            ftol(t(presence).add(t(0.32)).mul(t(3.0))),
            MAX_ATTEMPTS,
            FULL_SHARE,
        ),
    };
    let mut successes = 0;
    let mut attempts = 0;
    while successes < target {
        let (seed, scans) = pick_seed(ctx, args.stride, args.jim_fill.is_some());

        let draw = t(f64::from(ctx.rng.next_u32())).mul(t(f64::from_bits(RANGE_K_BITS)));
        if draw.lt(t(1.0).sub(t(presence))) {
            return;
        }

        if scans != MAX_SEED_SCANS {
            let size = area_size(ctx, args);
            let compact = if args.jim_fill.is_some() {
                FILL_COMPACTNESS
            } else {
                1.6
            };
            if let Some(cells) = grow_area(ctx, seed, size, compact) {
                place_paved_roads(ctx, &cells);
                let buildings = place_structures(ctx, &cells, out, share);

                if args.civilian_amount > 0 {
                    place_foots(ctx, &cells, out);
                }
                place_plazas(ctx, &cells);
                if args.jim_fill.is_some() {
                    decorate_streets(ctx, &cells, out, buildings);
                }
                successes += 1;
            }
        }
        attempts += 1;
        if attempts >= max_attempts {
            return;
        }
    }
}

fn fill_plan(ctx: &mut UrbanCtx<'_>, args: &UrbanArgs, fill: i32) -> (i32, i32, i32) {
    let mut open = 0i64;
    for (x, y) in ctx.grid.native_cells() {
        let cell = *ctx.grid.cell_native(x, y);
        if ctx.ids.is_clear(cell.tile) && cell.overlay == -1 && !ctx.scratch.get(x, y).water_lock {
            open += 1;
        }
    }
    let district =
        i64::from((args.map_w * args.map_h * 2 / 30).clamp(FILL_MIN_AREA, FILL_MAX_AREA));
    let full = (open * FILL_COVER_PERCENT / 100 / district).max(1);
    let target = 1 + (i64::from(fill.clamp(1, 100)) - 1) * (full - 1) / 99;

    let expected = target * FILL_STRUCTURES_PER_DISTRICT * district / i64::from(FILL_MAX_AREA)
        * i64::from(BUILDINGS_PER_PROP + 1)
        / i64::from(BUILDINGS_PER_PROP);
    let share = if expected > FILL_STRUCTURE_BUDGET {
        (FILL_STRUCTURE_BUDGET * i64::from(FULL_SHARE) / expected) as i32
    } else {
        FULL_SHARE
    };
    let target = target as i32;
    (
        target,
        target * FILL_ATTEMPTS_PER_DISTRICT + MAX_ATTEMPTS,
        share,
    )
}

const FULL_SHARE: i32 = 1000;

fn pick_seed(ctx: &mut UrbanCtx<'_>, stride: i32, fill: bool) -> ((i32, i32), i32) {
    let mut scans = 0;
    let mut picks = 0;
    loop {
        let index = ctx.rng.uniform(0, stride * stride - 1) as usize;
        let record = ctx.scratch.cells()[index];
        if (record.x, record.y) == (0, 0) {
            continue;
        }
        picks += 1;
        let seed = if picks > MAX_SEED_PICKS {
            (0, 0)
        } else {
            let cell = (i32::from(record.x), i32::from(record.y));
            if !ctx.ids.is_clear(ctx.grid.cell_native(cell.0, cell.1).tile)
                || (fill && ctx.scratch.get(cell.0, cell.1).water_lock)
            {
                continue;
            }
            cell
        };
        scans += 1;
        if scans < MAX_SEED_SCANS
            && ctx.scratch.get(seed.0, seed.1).water_lock
            && special_terrain_near(ctx, seed)
        {
            picks = 0;
            continue;
        }
        return (seed, scans);
    }
}

fn special_terrain_near(ctx: &mut UrbanCtx<'_>, (sx, sy): (i32, i32)) -> bool {
    for x in sx - 7..sx + 7 {
        for y in sy - 7..sy + 7 {
            let cell = *ctx.grid.cell_native(x, y);
            if ctx
                .ids
                .cliffs
                .is_special_terrain_tile(cell.tile, cell.sub_tile)
            {
                return true;
            }
        }
    }
    false
}

fn area_size(ctx: &mut UrbanCtx<'_>, args: &UrbanArgs) -> i32 {
    let mut mean = f64::from(args.map_w * args.map_h * 2 / 30);
    let mut sigma = 300.0;
    if 2000.0 < mean - 300.0 || mean + 300.0 < 100.0 {
        mean = 1050.0;
        sigma = 950.0;
    }
    loop {
        let value = t(ctx.gauss.next(ctx.rng)).mul(t(sigma)).add(t(mean));
        if value.lt(t(100.0)) || t(2000.0).lt(value) {
            continue;
        }
        return ftol(value);
    }
}

fn bounds(cells: &[(i32, i32)]) -> (i32, i32, i32, i32) {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (999, 999, 0, 0);
    for &(x, y) in cells.iter().rev() {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)
}

fn grow_area(
    ctx: &mut UrbanCtx<'_>,
    seed: (i32, i32),
    size: i32,
    compact: f64,
) -> Option<Vec<(i32, i32)>> {
    let mut heap = CellHeap::new(size.max(0) as usize * 10);
    for (x, y) in ctx.grid.native_cells() {
        ctx.scratch.get_mut(x, y).stamp = 0;
    }
    ctx.scratch.get_mut(seed.0, seed.1).stamp = 1;
    heap.push((0.0, seed), by_key);
    let mut node = heap.pop(by_key);
    let mut cells = Vec::new();
    let mut steps = 0;
    if size > 0 {
        while let Some((_, cell)) = node {
            ctx.grid.cell_native_mut(cell.0, cell.1).tile = ctx.ids.pave;
            cells.push(cell);
            for dir in 0..8 {
                let next = step(cell, dir);
                if !ctx.scratch.in_diamond(next.0, next.1) {
                    continue;
                }
                let ground = *ctx.grid.cell_native(next.0, next.1);
                if !ctx.ids.is_clear(ground.tile) || ground.overlay != -1 {
                    continue;
                }
                let record = ctx.scratch.get(next.0, next.1);
                if record.stamp == 1 || record.water_lock {
                    continue;
                }
                let distance = (seed.1 - next.1).abs().max((seed.0 - next.0).abs());

                let key = x87::store_f32(
                    t(f64::from(ctx.rng.next_u32()))
                        .mul(t(3.0))
                        .mul(t(f64::from_bits(RANGE_K_BITS)))
                        .add(t(f64::from(distance))),
                );
                ctx.scratch.get_mut(next.0, next.1).stamp = 1;
                heap.push((key, next), by_key);
            }
            steps += 1;
            node = heap.pop(by_key);
            if steps >= size {
                break;
            }
        }
    }

    let (_, _, w, h) = bounds(&cells);
    let count = cells.len() as i32;
    if steps > 100 && t(f64::from(w * h)).lt(t(f64::from(count)).mul(t(compact))) {
        prune_edges(ctx, &mut cells);
        for &(x, y) in &cells {
            ctx.scratch.get_mut(x, y).water_lock = true;
        }
        decorate(ctx, &cells);
        return Some(cells);
    }
    for &(x, y) in cells.iter().rev() {
        ctx.grid.cell_native_mut(x, y).tile = TILE_UNASSIGNED;
    }
    None
}

fn prune_edges(ctx: &mut UrbanCtx<'_>, cells: &mut Vec<(i32, i32)>) {
    let mut index = cells.len();
    while index > 0 {
        index -= 1;
        let cell = cells[index];
        for dir in 0..8 {
            let next = step(cell, dir);
            if ctx.scratch.in_diamond(next.0, next.1)
                && ctx.grid.cell_native(next.0, next.1).tile != ctx.ids.pave
                && index < cells.len()
            {
                cells.remove(index);
            }
        }
    }
}

fn decorate(ctx: &mut UrbanCtx<'_>, cells: &[(i32, i32)]) {
    let count = cells.len() as i32;
    for _ in 0..count / 3 {
        let origin = cells[ctx.rng.uniform(0, count - 1) as usize];
        let kind = ctx.rng.uniform(0, 6);
        let mut fits = true;
        if kind >= 4 {
            for dx in 0..2 {
                for dy in 0..2 {
                    let (x, y) = (origin.0 + dx, origin.1 + dy);
                    if !ctx.scratch.get(x, y).water_lock
                        || ctx.grid.cell_native(x, y).tile != ctx.ids.pave
                    {
                        fits = false;
                    }
                }
            }
        }
        if fits {
            let tile = ctx.ids.misc_pave + kind;
            stamp(ctx, tile, origin);
        }
    }
}

fn stamp(ctx: &mut UrbanCtx<'_>, tile: i32, origin: (i32, i32)) {
    stamp_iso_block(ctx.grid, ctx.scratch, ctx.blocks, tile, origin, -1, None);
}

fn paved_clear(ctx: &UrbanCtx<'_>, rect: (i32, i32, i32, i32), roads: bool, ends: bool) -> bool {
    area_admits_paving(ctx.grid, ctx.scratch, ctx.ids, rect, roads, ends)
}

fn is_median(ids: &TileIds, tile: i32) -> bool {
    tile >= ids.medians && tile < ids.medians.wrapping_add(14)
}

fn road_ahead(ctx: &mut UrbanCtx<'_>, rect: (i32, i32, i32, i32)) -> bool {
    if !corners_in_diamond(ctx.scratch, rect) {
        return false;
    }
    let (x, y, _, _) = rect;
    let ids = ctx.ids;
    for cy in y..y + 3 {
        for cx in x..x + 3 {
            let tile = ctx.grid.cell_native(cx, cy).tile;
            let road = ids.paved_roads <= tile && tile <= ids.paved_roads + 1;
            if !road && !is_median(ids, tile) {
                return false;
            }
        }
    }
    for cx in x..x + 3 {
        let tile = ctx.grid.cell_native(cx, y + 3).tile;
        if !ids.is_pave(tile) && !ids.is_clear(tile) && !ids.is_misc_pave(tile) {
            return false;
        }
    }
    true
}

fn road_probe(cell: (i32, i32), dir: usize) -> (i32, i32, i32, i32) {
    if dir == EAST {
        (cell.0, cell.1 - 3, 1, 9)
    } else {
        (cell.0 - 3, cell.1, 9, 1)
    }
}

fn road_start(
    ctx: &mut UrbanCtx<'_>,
    from: (i32, i32),
    rect: (i32, i32, i32, i32),
    dir: usize,
) -> (i32, i32) {
    let (rx, ry, rw, rh) = rect;
    let crossing = dir == SOUTH;
    let mut cell = from;
    loop {
        if cell.0 >= rx + rw || cell.1 >= ry + rh {
            return (0, 0);
        }
        if ctx.grid.cell_native(cell.0, cell.1).tile == ctx.ids.pave {
            break;
        }
        cell = step(cell, dir);
    }
    while cell.0 < rx + rw && cell.1 < ry + rh {
        if paved_clear(ctx, road_probe(cell, dir), crossing, crossing) {
            let span = (cell.1 - from.1).max(cell.0 - from.0);
            if span > 0 {
                let mut back = ctx.rng.uniform(0, span);
                while back > 0 {
                    let previous = step(cell, (dir + 4) & 7);
                    if !paved_clear(ctx, road_probe(previous, dir), false, false) {
                        break;
                    }
                    back -= 1;
                    cell = previous;
                }
            }
            return cell;
        }
        cell = step(cell, dir);
    }
    (0, 0)
}

fn road_end(
    ctx: &mut UrbanCtx<'_>,
    from: (i32, i32),
    rect: (i32, i32, i32, i32),
    dir: usize,
) -> (i32, i32) {
    let (rx, ry, rw, rh) = rect;
    let crossing = dir == SOUTH;
    let mut cell = from;
    while cell.0 < rx + rw + 1 && cell.1 < ry + rh + 1 {
        if !paved_clear(ctx, road_probe(cell, dir), crossing, crossing) {
            break;
        }
        cell = step(cell, dir);
    }
    let back = (dir + 4) & 7;
    cell = step(cell, back);
    if (cell.0 - from.0).max(cell.1 - from.1) > 6 {
        for _ in 0..ctx.rng.uniform(0, 3) {
            cell = step(cell, back);
        }
    }
    cell
}

fn place_paved_roads(ctx: &mut UrbanCtx<'_>, cells: &[(i32, i32)]) {
    let rect = bounds(cells);
    let (x, y, w, h) = rect;
    let (roads, ends) = (ctx.ids.paved_roads, ctx.ids.paved_road_ends);

    if h > 5 {
        let mut cursor = (x, y + 2);
        let mut remaining = h - 2;
        while remaining > 3 {
            let start = road_start(ctx, cursor, rect, EAST);
            let end = road_end(ctx, start, rect, EAST);
            if end == (0, 0) || cursor == (0, 0) || end.0 - cursor.0 < 6 {
                cursor.1 += 2;
                remaining -= 2;
                continue;
            }

            stamp(ctx, ends + 2, start);
            for i in 0..end.0 - start.0 - 1 {
                stamp(ctx, roads, (start.0 + i + 1, start.1));
            }

            stamp(ctx, ends, end);
            remaining -= 10;
            cursor.1 += 10;
        }
    }

    if w > 8 {
        let mut cursor = (x + 5, y);

        let mut remaining = h - 5;
        while remaining > 3 {
            let start = road_start(ctx, cursor, rect, SOUTH);
            let end = road_end(ctx, start, rect, SOUTH);
            if end == (0, 0) || cursor == (0, 0) || end.1 - cursor.1 < 6 {
                cursor.0 += 2;
                remaining -= 2;
                continue;
            }
            place_north_south_road(ctx, start, end);
            remaining -= 10;
            cursor.0 += 10;
        }
    }
}

fn place_north_south_road(ctx: &mut UrbanCtx<'_>, start: (i32, i32), end: (i32, i32)) {
    let ids = ctx.ids;
    let (roads, ends, medians) = (ids.paved_roads, ids.paved_road_ends, ids.medians);
    let mut cell = start;
    let mut started = false;

    let mut median = false;
    let mut median_cap = false;
    if cell.1 < end.1 {
        loop {
            if !started {
                if end.1 - cell.1 < 2 {
                    return;
                }

                if road_ahead(ctx, (cell.0, cell.1 - 3, 3, 4)) {
                    stamp(ctx, roads + 5, (cell.0, cell.1 - 3));
                    stamp(ctx, roads + 1, cell);
                    started = true;
                } else if paved_clear(ctx, (cell.0, cell.1, 3, 2), false, false) {
                    stamp(ctx, ends + 1, cell);
                    started = true;
                }
            } else if paved_clear(ctx, (cell.0, cell.1, 3, 1), false, false) {
                stamp(ctx, roads + 1, cell);
                if median {
                    if median_cap {
                        stamp(ctx, medians + 5, (cell.0 + 1, cell.1));
                        median_cap = false;
                    } else {
                        stamp(ctx, medians + 4, (cell.0 + 1, cell.1));
                    }
                }
            } else {
                if median {
                    stamp(ctx, medians + 3, (cell.0 + 1, cell.1 - 1));
                    median = false;
                }
                if !road_ahead(ctx, (cell.0, cell.1, 3, 4)) {
                    stamp(ctx, ends + 3, (cell.0, cell.1 - 1));

                    let mut median_cell = (cell.0 + 1, cell.1 - 2);
                    while is_median(ids, ctx.grid.cell_native(median_cell.0, median_cell.1).tile) {
                        let ground = ctx.grid.cell_native_mut(median_cell.0, median_cell.1);
                        ground.tile = roads + 1;
                        ground.sub_tile = 1;
                        median_cell = step(median_cell, NORTH);
                    }
                    started = false;
                } else {
                    if end.1 - cell.1 < 4 {
                        stamp(ctx, roads + 7, cell);
                        return;
                    }
                    if paved_clear(ctx, (cell.0, cell.1 + 3, 3, 2), false, false)
                        && end.1 - cell.1 > 5
                    {
                        median = true;
                        median_cap = true;
                    }
                    stamp(ctx, roads + 3, cell);
                    if paved_clear(ctx, (cell.0 - 1, cell.1, 1, 3), true, false) {
                        stamp(ctx, medians + 0xC, (cell.0 - 1, cell.1));
                    }
                    if paved_clear(ctx, (cell.0 + 3, cell.1, 1, 3), true, false) {
                        stamp(ctx, medians + 0xC, (cell.0 + 3, cell.1));
                    }
                    cell.1 += 2;
                }
            }
            cell.1 += 1;
            if cell.1 >= end.1 {
                break;
            }
        }
        if median {
            stamp(ctx, medians + 3, (cell.0 + 1, cell.1 - 1));
        }
    }

    stamp(ctx, ends + 3, cell);
}

fn foundation_fits(ctx: &mut UrbanCtx<'_>, anchor: (i32, i32), footprint: &[(i16, i16)]) -> bool {
    footprint.iter().all(|&(dx, dy)| {
        let (x, y) = (anchor.0 + i32::from(dx), anchor.1 + i32::from(dy));
        let cell = *ctx.grid.cell_native(x, y);
        (ctx.ids.is_pave(cell.tile) || ctx.ids.is_misc_pave(cell.tile))
            && !cell.occupied
            && !(ctx.grid.is_valid(x, y) && ctx.recalc_rock.get(x, y))
            && ctx
                .playfield
                .contains_height_aware_packed(x, y, cell.level as i8, cell.slope)
    })
}

fn place_structures(
    ctx: &mut UrbanCtx<'_>,
    cells: &[(i32, i32)],
    out: &mut UrbanOutput<'_>,
    share: i32,
) -> i32 {
    let count = cells.len() as i32;
    let mut target = (ctx.rng.uniform(count / 20, count / 10) as u32 >> 1) as i32;
    if share < FULL_SHARE && target > 0 {
        target = (target * share / FULL_SHARE).max(1);
    }
    let catalog = ctx.inputs.catalog;
    if catalog.structures.is_empty() {
        return 0;
    }
    let mut names: Vec<&UrbanStructure> = catalog.structures.iter().collect();
    let mut placed = 0;
    let mut picks = 0;
    if target == 0 {
        return 0;
    }
    loop {
        if target * 2 <= picks || names.len() < 2 {
            return placed;
        }
        let pick = ctx.rng.uniform(0, names.len() as i32 - 1) as usize;
        let entry = names[pick];
        if let Some(footprint) = &entry.footprint {
            let event = out
                .trace
                .push_discarded(RmgConstructionPhase::UrbanAreas, entry.name.clone());
            for _ in 0..MAX_PLACEMENTS {
                let anchor = cells[ctx.rng.uniform(0, count - 1) as usize];
                if !foundation_fits(ctx, anchor, footprint) {
                    continue;
                }
                for &(dx, dy) in footprint {
                    let (x, y) = (anchor.0 + i32::from(dx), anchor.1 + i32::from(dy));
                    ctx.grid.cell_native_mut(x, y).occupied = true;
                }
                record(
                    out,
                    event,
                    entry.name.clone(),
                    EntityCategory::Structure,
                    anchor,
                    0,
                );
                placed += 1;
                if pick >= REUSABLE_STRUCTURES && pick < names.len() {
                    names.remove(pick);
                }
                break;
            }
        }
        picks += 1;
        if placed >= target {
            return placed;
        }
    }
}

fn decorate_streets(
    ctx: &mut UrbanCtx<'_>,
    cells: &[(i32, i32)],
    out: &mut UrbanOutput<'_>,
    buildings: i32,
) {
    let kerb: Vec<(i32, i32)> = cells
        .iter()
        .copied()
        .filter(|&cell| {
            (0..8).step_by(2).any(|dir| {
                let (x, y) = step(cell, dir);
                ctx.scratch.in_diamond(x, y)
                    && ctx.ids.is_paved_road(ctx.grid.cell_native(x, y).tile)
            })
        })
        .collect();
    if kerb.is_empty() {
        return;
    }
    let catalog = ctx.inputs.catalog;
    let single = [(0i16, 0i16)];

    let free_kerb = |ctx: &mut UrbanCtx<'_>| {
        (0..KERB_TRIES).find_map(|_| {
            let cell = kerb[ctx.rng.uniform(0, kerb.len() as i32 - 1) as usize];
            foundation_fits(ctx, cell, &single).then_some(cell)
        })
    };
    if !catalog.props.is_empty() {
        for _ in 0..buildings / BUILDINGS_PER_PROP {
            let prop = &catalog.props[ctx.rng.uniform(0, catalog.props.len() as i32 - 1) as usize];
            let event = out
                .trace
                .push_discarded(RmgConstructionPhase::UrbanAreas, prop.name.clone());
            if let Some(cell) = free_kerb(ctx) {
                ctx.grid.cell_native_mut(cell.0, cell.1).occupied = true;
                record(
                    out,
                    event,
                    prop.name.clone(),
                    EntityCategory::Structure,
                    cell,
                    0,
                );
            }
        }
    }
    if !catalog.trees.is_empty() {
        for _ in 0..buildings * TREES_PER_BUILDING {
            let tree = &catalog.trees[ctx.rng.uniform(0, catalog.trees.len() as i32 - 1) as usize];
            if let Some(cell) = free_kerb(ctx) {
                ctx.grid.cell_native_mut(cell.0, cell.1).occupied = true;
                out.trees.push((tree.clone(), cell.0 as i16, cell.1 as i16));
            }
        }
    }
}

fn place_foots(ctx: &mut UrbanCtx<'_>, cells: &[(i32, i32)], out: &mut UrbanOutput<'_>) {
    let quota = ctx.rng.uniform(1, 5);
    let catalog = ctx.inputs.catalog;
    let count = cells.len() as i32;

    if count == 0 {
        return;
    }
    let mut placed = 0;
    for _ in 0..quota * 2 {
        let length = catalog.infantry.len() + catalog.vehicles.len();
        if length == 0 {
            return;
        }
        let index = ((ctx.inputs.main_draw)() % length as u32) as usize;
        let (foot, category) = match catalog.infantry.get(index) {
            Some(foot) => (foot, EntityCategory::Infantry),
            None => (
                &catalog.vehicles[index - catalog.infantry.len()],
                EntityCategory::Unit,
            ),
        };
        let event = foot.known.then(|| {
            out.trace
                .push_discarded(RmgConstructionPhase::UrbanAreas, foot.name.clone())
        });
        for _ in 0..MAX_PLACEMENTS {
            let cell = cells[ctx.rng.uniform(0, count - 1) as usize];
            let ground = *ctx.grid.cell_native(cell.0, cell.1);
            if !ctx.playfield.contains_height_aware_packed(
                cell.0,
                cell.1,
                ground.level as i8,
                ground.slope,
            ) || ground.occupied
            {
                continue;
            }
            let facing = (ctx.rng.uniform(0, 7) << 5) as u8;
            if let Some(event) = event {
                ctx.grid.cell_native_mut(cell.0, cell.1).occupied = true;
                record(out, event, foot.name.clone(), category, cell, facing);
                placed += 1;
            }
            break;
        }
        if placed >= quota {
            return;
        }
    }
}

fn record(
    out: &mut UrbanOutput<'_>,
    event: usize,
    name: String,
    category: EntityCategory,
    cell: (i32, i32),
    facing: u8,
) {
    out.trace.mark_emitted(
        event,
        out.entity_base + out.objects.len(),
        (cell.0 as u16, cell.1 as u16),
    );
    out.objects.push(UrbanObject {
        name,
        category,
        cell: (cell.0 as i16, cell.1 as i16),
        facing,
        derelict: false,
    });
}

fn plaza_fits(ctx: &mut UrbanCtx<'_>, rect: (i32, i32, i32, i32)) -> bool {
    if !corners_in_diamond(ctx.scratch, rect) {
        return false;
    }
    let (rx, ry, w, h) = rect;
    let misc = ctx.ids.misc_pave;
    for y in ry..ry + h {
        for x in rx..rx + w {
            let cell = *ctx.grid.cell_native(x, y);
            let misc_pave = misc <= cell.tile && cell.tile <= misc + 7;
            if (!ctx.ids.is_pave(cell.tile) && !misc_pave) || cell.occupied {
                return false;
            }
        }
    }
    true
}

fn place_plazas(ctx: &mut UrbanCtx<'_>, cells: &[(i32, i32)]) {
    let count = cells.len() as i32;
    let quota = count / 50;
    let mut placed = 0;
    for _ in 0..quota * 10 {
        if placed >= quota {
            return;
        }
        let origin = cells[ctx.rng.uniform(0, count - 1) as usize];
        let mut size = None;
        for (w, h) in PLAZAS {
            if plaza_fits(ctx, (origin.0, origin.1, w, h)) {
                size = Some((w, h));
                break;
            }
        }
        let Some((w, h)) = size else {
            continue;
        };
        let tile = ctx.ids.misc_pave + 8 + ctx.rng.uniform(0, 5);
        for iy in 0..h / 2 {
            for ix in 0..w / 2 {
                stamp(ctx, tile, (origin.0 + 2 * ix, origin.1 + 2 * iy));
            }
        }
        placed += 1;
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock};
    use crate::map::theater::TheaterCliffRanges;
    use std::cell::Cell;

    const PAVE: i32 = 300;
    const MISC_PAVE: i32 = 320;
    const ROADS: i32 = 340;
    const ROAD_ENDS: i32 = 360;
    const MEDIANS: i32 = 380;

    fn ids() -> TileIds {
        TileIds {
            clear: 0,
            ramp_base: -1,
            ramp_smooth: -1,
            slope_set_pieces: -1,
            rough: -1,
            sand: -1,
            green: -1,
            rough_lat: -1,
            sand_lat: -1,
            green_lat: -1,
            pave_lat: -1,
            pave: PAVE,
            water_base: -1,
            shore: -1,
            water_bridge: -1,
            misc_pave: MISC_PAVE,
            paved_roads: ROADS,
            paved_road_ends: ROAD_ENDS,
            medians: MEDIANS,
            cliffs: TheaterCliffRanges::default(),
        }
    }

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
            subtiles: vec![Some(SubTile::default())],
        })
    }

    struct World {
        grid: RmgGrid,
        scratch: RmgScratch,
        args: UrbanArgs,
        playfield: PlayfieldBounds,
    }

    fn world() -> World {
        let (gen_w, gen_h) = (70, 70);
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
            args: UrbanArgs {
                urban_presence: 50,
                map_w,
                map_h,
                stride,
                jim_fill: None,
                civilian_amount: 50,
            },
            playfield: PlayfieldBounds::from_normalized_local_size(map_w, 2, 5, gen_w, gen_h),
        }
    }

    fn catalog() -> UrbanCatalog {
        let foot = |name: &str, known| UrbanFoot {
            name: name.into(),
            known,
        };
        UrbanCatalog {
            structures: vec![
                UrbanStructure {
                    name: "CAHUT".into(),
                    footprint: Some(vec![(0, 0), (1, 0), (0, 1), (1, 1)]),
                },
                UrbanStructure {
                    name: "CANOTYPE".into(),
                    footprint: None,
                },
                UrbanStructure {
                    name: "CABOX".into(),
                    footprint: Some(vec![(0, 0)]),
                },
            ],
            infantry: vec![foot("CIV1", true), foot("CIVBAD", false)],
            vehicles: vec![foot("TRUCKA", true)],
            ..Default::default()
        }
    }

    struct Run {
        objects: Vec<UrbanObject>,
        trace: RmgConstructionTrace,
        main_draws: u32,
        tiles: Vec<i32>,
        next_mapgen: u32,
    }

    fn run_once(seed: u16) -> Run {
        run_once_with_civilians(seed, 50)
    }

    fn run_once_with_civilians(seed: u16, civilian_amount: i32) -> Run {
        let mut w = world();
        w.args.civilian_amount = civilian_amount;
        let identity = ids();
        let blocks = blocks();
        let rock = RecalcRock::snapshot(&w.grid, &blocks, 2);
        let catalog = catalog();
        let main_draws = Cell::new(0u32);
        let main_draw = || {
            main_draws.set(main_draws.get() + 1);
            main_draws.get().wrapping_mul(0x9E37_79B9)
        };
        let inputs = UrbanInputs {
            catalog: &catalog,
            main_draw: &main_draw,
        };
        let mut rng = RmgRng::new(seed);
        let mut gauss = Gaussian::default();
        let mut objects = Vec::new();
        let mut trace = RmgConstructionTrace::default();
        {
            let mut ctx = UrbanCtx {
                grid: &mut w.grid,
                scratch: &mut w.scratch,
                ids: &identity,
                blocks: &blocks,
                rng: &mut rng,
                gauss: &mut gauss,
                playfield: &w.playfield,
                recalc_rock: &rock,
                inputs: &inputs,
            };
            let mut out = UrbanOutput {
                objects: &mut objects,
                trace: &mut trace,
                entity_base: 7,
                trees: &mut Vec::new(),
            };
            run(&mut ctx, &w.args, &mut out);
        }
        let tiles = w
            .grid
            .native_cells()
            .map(|(x, y)| w.grid.get(x, y).unwrap().tile)
            .collect();
        Run {
            objects,
            trace,
            main_draws: main_draws.get(),
            tiles,
            next_mapgen: rng.next_u32(),
        }
    }

    #[test]
    fn urban_pass_builds_a_district_with_ares_default_road_ends() {
        let first = run_once(4242);
        let repeat = run_once(4242);
        assert_eq!(first.objects, repeat.objects);
        assert_eq!(first.tiles, repeat.tiles);
        assert_eq!(first.next_mapgen, repeat.next_mapgen);

        let count = |tile: i32| first.tiles.iter().filter(|&&t| t == tile).count();
        assert!(count(PAVE) > 100, "an area was paved");
        assert!(count(ROADS) > 0, "an east-west road was laid");
        assert!(count(ROAD_ENDS) + count(ROAD_ENDS + 2) > 0);
        for stock_coin_piece in [ROADS + 9, ROADS + 0xA, ROADS + 0xC, ROADS + 0xD] {
            assert_eq!(count(stock_coin_piece), 0, "tile {stock_coin_piece}");
        }

        assert!(!first.objects.is_empty());
        let structures = first
            .objects
            .iter()
            .filter(|object| object.category == EntityCategory::Structure)
            .count();
        assert!(structures > 0 && structures < first.objects.len());
        assert!(
            first
                .objects
                .iter()
                .all(|object| !matches!(object.name.as_str(), "CANOTYPE" | "CIVBAD"))
        );
        assert!(
            first
                .trace
                .events
                .iter()
                .all(|event| !matches!(event.techno_type.as_str(), "CANOTYPE" | "CIVBAD"))
        );
        let feet = first.objects.len() - structures;
        assert!(first.main_draws as usize >= feet && first.main_draws > 0);
        let mut emitted = 0;
        for event in &first.trace.events {
            assert_eq!(event.phase, RmgConstructionPhase::UrbanAreas);
            if let crate::map::rmg::RmgConstructionOutcome::Emitted { entity_index, cell } =
                event.outcome
            {
                let object = &first.objects[entity_index - 7];
                assert_eq!(object.name, event.techno_type);
                assert_eq!((object.cell.0 as u16, object.cell.1 as u16), cell);
                emitted += 1;
            }
        }
        assert_eq!(emitted, first.objects.len());
    }

    #[test]
    fn zero_civilians_drop_district_foots_while_keeping_the_district() {
        let with = run_once_with_civilians(4242, 50);
        let without = run_once_with_civilians(4242, 0);
        let repeat = run_once_with_civilians(4242, 0);
        assert_eq!(without.objects, repeat.objects, "civilians off is deterministic");
        assert_eq!(without.tiles, repeat.tiles);
        assert_eq!(without.next_mapgen, repeat.next_mapgen);

        let is_foot = |object: &UrbanObject| {
            matches!(object.category, EntityCategory::Infantry | EntityCategory::Unit)
        };
        assert!(with.objects.iter().any(is_foot), "civilians on: feet stand");
        assert!(
            without.objects.iter().all(|object| !is_foot(object)),
            "civilians off: no foot may stand"
        );

        let structures = without
            .objects
            .iter()
            .filter(|object| object.category == EntityCategory::Structure)
            .count();
        assert!(structures > 0, "buildings still stand with civilians off");
        let count = |tile: i32| without.tiles.iter().filter(|&&t| t == tile).count();
        assert!(count(PAVE) > 100, "the district is still paved");
        assert!(count(ROADS) > 0, "the roads are still laid");
        assert!(count(MISC_PAVE) > 0, "the plazas are still laid");
    }

    fn with_ctx<R>(w: &mut World, check: impl FnOnce(&mut UrbanCtx<'_>) -> R) -> R {
        let identity = ids();
        let blocks = blocks();
        let rock = RecalcRock::snapshot(&w.grid, &blocks, 2);
        let catalog = UrbanCatalog::default();
        let main_draw = || 0;
        let inputs = UrbanInputs {
            catalog: &catalog,
            main_draw: &main_draw,
        };
        let mut rng = RmgRng::new(7);
        let mut gauss = Gaussian::default();
        let mut ctx = UrbanCtx {
            grid: &mut w.grid,
            scratch: &mut w.scratch,
            ids: &identity,
            blocks: &blocks,
            rng: &mut rng,
            gauss: &mut gauss,
            playfield: &w.playfield,
            recalc_rock: &rock,
            inputs: &inputs,
        };
        check(&mut ctx)
    }

    #[test]
    fn a_small_area_is_rolled_back_to_unassigned_tiles() {
        let mut w = world();
        with_ctx(&mut w, |ctx| {
            assert_eq!(grow_area(ctx, (80, 80), 100, 1.6), None);
        });
        assert_eq!(w.grid.get(80, 80).unwrap().tile, TILE_UNASSIGNED);
        assert!(
            w.grid
                .native_cells()
                .all(|(x, y)| w.grid.get(x, y).unwrap().tile != PAVE)
        );
    }

    #[test]
    fn a_plaza_fits_over_misc_pave_up_to_plus_seven() {
        let fits = |tile: i32| {
            let mut w = world();
            for (x, y) in [(80, 80), (81, 80), (80, 81), (81, 81)] {
                w.grid.get_mut(x, y).unwrap().tile = tile;
            }
            with_ctx(&mut w, |ctx| plaza_fits(ctx, (80, 80, 2, 2)))
        };
        assert!(fits(PAVE));
        assert!(fits(MISC_PAVE + 7));
        assert!(!fits(MISC_PAVE + 8));
    }
}
