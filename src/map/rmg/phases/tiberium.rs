use crate::map::playfield::PlayfieldBounds;
use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;
use crate::map::rmg::x87::{self, Gaussian, TruncF64, approx_sqrt_f32};
use crate::util::native_x87::X87Chop53;

use super::regions::Regions;
use crate::util::native_heap::NativeHeap;

pub(crate) const ORE_BASE: i32 = 102;
pub(crate) const GEM_BASE: i32 = 27;

pub(crate) const DENSITY_LEVELS: i32 = 12;

const PERCENT: f64 = 0.01;

const GAUSS_SCALE: f64 = 50.0;
const JITTER_LOW: f64 = -100.0;
const JITTER_HIGH: f64 = 100.0;

const MULT_FLOOR: f64 = 0.5;

const ANCHOR_MIN_INIT: i32 = 500_000;

const GEM_SIZE_SCALE: f64 = 15.0;
const GEM_SIZE_BASE: i32 = 500;

const SCORE_MIN_INIT: f64 = 9_999_999.0;

const HEAP_CAP_MULT: i32 = 10;
const MAX_SEEDS: i32 = 10;

const K3_BITS: u64 = 0x3E08_0000_0018_0000;

const K12_BITS: u64 = 0x3E28_0000_0018_0000;

#[derive(Debug, Clone, Copy)]
pub struct TiberiumArgs {
    pub map_type: i32,

    pub resources: i32,

    pub tib_option: i32,

    pub min_tib: i32,
    pub max_tib: i32,

    pub playfield: PlayfieldBounds,
}

pub struct TiberiumCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a mut RmgScratch,
    pub ids: &'a TileIds,
    pub rng: &'a mut RmgRng,

    pub gauss: &'a mut Gaussian,
    pub regions: &'a Regions,

    pub waypoints: &'a [Option<(i16, i16)>],
}

#[derive(Debug, Default)]
pub struct TiberiumOutcome {

    pub trees: Vec<(String, i16, i16)>,
}

fn pass1_gem_flag(map_type: i32, resources: i32) -> bool {
    match map_type {
        0 => resources == 3,
        1 | 3 | 4 => resources != 3,
        2 => true,
        _ => false,
    }
}

pub fn run(ctx: &mut TiberiumCtx<'_>, args: &TiberiumArgs) -> TiberiumOutcome {
    let mut outcome = TiberiumOutcome::default();
    let bvar12 = pass1_gem_flag(args.map_type, args.resources);
    let gem2 = args.resources == 3 && matches!(args.map_type, 1 | 3 | 4);
    let span = args.max_tib - args.min_tib;

    let mut global_start_base = 0i32;
    for index in 0..ctx.regions.list.len() {

        if ctx.regions.list[index].field_slots.is_none() {
            continue;
        }
        let quota = ctx.regions.list[index].start_quota;

        let nearest_slot = if bvar12 {
            gem_anchor(ctx, index, global_start_base, quota)
        } else {
            -1
        };

        let field_count = ctx.regions.list[index].field_slots.as_ref().unwrap().len() as i32;

        let lerp = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(args.tib_option))
                .mul(TruncF64::from_f64(PERCENT))
                .mul(TruncF64::from_f64(f64::from(span)))
                .add(TruncF64::from_f64(f64::from(args.min_tib)))
                .to_f64(),
        );
        let mult = if (f64::from(quota)) < MULT_FLOOR {
            MULT_FLOOR
        } else {
            f64::from(quota)
        };
        let region_total = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(lerp))
                .mul(TruncF64::from_f64(mult))
                .to_f64(),
        );
        if field_count == 0 || region_total == 0 {
            continue;
        }
        let per_field_base = region_total / field_count;

        for i in 0..field_count {
            let j = loop {
                let value = TruncF64::from_f64(ctx.gauss.next(ctx.rng))
                    .mul(TruncF64::from_f64(GAUSS_SCALE))
                    .to_f64();
                if (JITTER_LOW..=JITTER_HIGH).contains(&value) {
                    break value;
                }
            };
            let size = jittered_field_size(per_field_base, j);
            if size >= 0 {
                let origin = ctx.regions.list[index].field_slots.as_ref().unwrap()[i as usize];
                let is_gem = i == nearest_slot;
                place_field(
                    ctx,
                    args,
                    (i32::from(origin.0), i32::from(origin.1)),
                    size,
                    global_start_base + i + 1,
                    is_gem,
                    &mut outcome,
                );
            }
        }

        let mut scores: Vec<f64> = Vec::with_capacity(quota.max(0) as usize);
        for s in 0..quota {
            let start = waypoint(ctx, global_start_base + s);
            let mut sum = TruncF64::zero();
            for &slot in ctx.regions.list[index].field_slots.as_ref().unwrap() {
                let dx = i32::from(start.0) - i32::from(slot.0);
                let dy = i32::from(start.1) - i32::from(slot.1);
                sum = TruncF64::from_f64(f64::from(approx_sqrt_f32(dx * dx + dy * dy))).add(sum);
            }
            scores.push(mean_distance(sum, field_count));
        }
        let min_score = scores.iter().copied().fold(SCORE_MIN_INIT, f64::min);
        for s in 0..quota {
            let size = X87Chop53::ftol_f64_low_masked(
                TruncF64::from_f64(scores[s as usize])
                    .sub(TruncF64::from_f64(min_score))
                    .mul(TruncF64::from_f64(GEM_SIZE_SCALE))
                    .to_f64(),
            ) + GEM_SIZE_BASE;
            let start = waypoint(ctx, global_start_base + s);
            place_field(
                ctx,
                args,
                (i32::from(start.0), i32::from(start.1)),
                size,
                global_start_base + s + 1,
                gem2,
                &mut outcome,
            );
        }

        global_start_base += quota;
    }
    outcome
}

fn jittered_field_size(per_field_base: i32, jitter: f64) -> i32 {
    X87Chop53::ftol_f64_low_masked(
        TruncF64::from_f64(f64::from(per_field_base))
            .add(TruncF64::from_f64(jitter))
            .to_f64(),
    )
}

fn mean_distance(sum: TruncF64, count: i32) -> f64 {
    sum.div(TruncF64::from_f64(f64::from(count))).to_f64()
}

fn waypoint(ctx: &TiberiumCtx<'_>, slot: i32) -> (i16, i16) {
    ctx.waypoints
        .get(slot.max(0) as usize)
        .copied()
        .flatten()
        .unwrap_or((0, 0))
}

fn gem_anchor(
    ctx: &mut TiberiumCtx<'_>,
    region_index: usize,
    global_start_base: i32,
    quota: i32,
) -> i32 {
    let reference = if quota >= 1 {
        let mut sum = (0i32, 0i32);
        for i in 0..quota {
            let way = waypoint(ctx, global_start_base + i);
            sum.0 += i32::from(way.0);
            sum.1 += i32::from(way.1);
        }
        (sum.0 / quota, sum.1 / quota)
    } else {
        let cells = &ctx.regions.list[region_index].cells;
        let idx = ctx.rng.uniform(0, cells.len() as i32 - 1) as usize;
        let cell = cells[idx];
        (i32::from(cell.0), i32::from(cell.1))
    };

    let mut min = ANCHOR_MIN_INIT;
    let mut nearest = -1i32;
    for (i, slot) in ctx.regions.list[region_index]
        .field_slots
        .as_ref()
        .unwrap()
        .iter()
        .enumerate()
    {
        let dx = reference.0 - i32::from(slot.0);
        let dy = reference.1 - i32::from(slot.1);
        let dist = approx_sqrt_f32(dx * dx + dy * dy);
        if f64::from(dist) < f64::from(min) {
            min = X87Chop53::ftol_f64_low_masked(f64::from(dist));
            nearest = i as i32;
        }
    }
    nearest
}

fn tibtre_draw(rng: &mut RmgRng) -> i32 {
    let scale = TruncF64::from_f64(f64::from_bits(K3_BITS));
    let one = TruncF64::from_f64(1.0);
    loop {
        let value = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(rng.next_u32()))
                .mul(scale)
                .add(one)
                .to_f64(),
        );
        if value <= 3 {
            return value;
        }
    }
}

fn density_draw(rng: &mut RmgRng) -> i32 {
    let scale = TruncF64::from_f64(f64::from_bits(K12_BITS));
    loop {
        let value = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(rng.next_u32()))
                .mul(scale)
                .to_f64(),
        );
        if value <= 11 {
            return value;
        }
    }
}

fn is_tiberium_overlay(overlay: i32) -> bool {
    (GEM_BASE..GEM_BASE + DENSITY_LEVELS).contains(&overlay)
        || (ORE_BASE..ORE_BASE + DENSITY_LEVELS).contains(&overlay)
}

fn place_field(
    ctx: &mut TiberiumCtx<'_>,
    args: &TiberiumArgs,
    origin: (i32, i32),
    target_size: i32,
    field_id: i32,
    is_gem: bool,
    out: &mut TiberiumOutcome,
) {
    if target_size <= 0 {
        return;
    }
    let base_overlay = if is_gem { GEM_BASE } else { ORE_BASE };
    let cap = (target_size * HEAP_CAP_MULT) as usize;

    let mut anchor = origin;
    let mut placed = 0i32;
    let mut seed_count = 0i32;
    let mut heap = NativeHeap::<(f32, usize)>::new(cap);
    let by_priority = |a: &(f32, usize), b: &(f32, usize)| a.0 < b.0;
    let mut pool: Vec<(i32, i32)> = Vec::with_capacity(cap);
    let mut next_node = 0usize;
    let mut current: Option<usize> = None;
    let mut first_written = false;

    while placed < target_size {
        if seed_count >= MAX_SEEDS {
            break;
        }
        if current.is_none() {

            ctx.scratch.clear_stamps();
            heap.clear();
            write_node(&mut pool, 0, origin);
            next_node = 1;
            ctx.scratch.get_mut(origin.0, origin.1).stamp = field_id;
            heap.push((0.0, 0), by_priority);
            current = heap.pop(by_priority).map(|(_, node)| node);
            seed_count += 1;
            anchor = origin;
            first_written = false;
            if current.is_none() {
                break;
            }
        }
        let node = current.unwrap();
        let cur = pool[node];

        let blocked = ctx.scratch.get(cur.0, cur.1).water_lock;
        if !blocked {
            if !first_written {
                anchor = cur;
                first_written = true;

                heap.clear();
                next_node = 0;
                if !is_gem {
                    let variant = tibtre_draw(ctx.rng);
                    out.trees
                        .push((format!("TIBTRE0{variant}"), cur.0 as i16, cur.1 as i16));

                    if let Some(cell) = ctx.grid.get_mut(cur.0, cur.1) {
                        (cell.overlay, cell.density) =
                            crate::map::tiberium_cell::terrain_unlimbo_overlay_fields(
                                cell.overlay,
                                cell.density,
                                is_tiberium_overlay,
                            );
                        cell.occupied = true;
                    }
                }
            }
            let mut counted = true;
            if let Some(cell) = ctx.grid.get_mut(cur.0, cur.1) {
                if cell.overlay == -1 {
                    let d = density_draw(ctx.rng);
                    cell.overlay = d + base_overlay;
                } else if i32::from(cell.density) < 11 {
                    cell.density += 1;
                } else {

                    counted = false;
                }
            }
            if counted {
                placed += 1;
            }
        }

        for dir in 0..8 {
            let from = pool[node];
            let (nx, ny) = RmgGrid::step(from.0, from.1, dir);
            let Some(cell) = ctx.grid.get(nx, ny) else {
                continue;
            };
            if !args
                .playfield
                .contains_height_aware_packed(nx, ny, cell.level as i8, cell.slope)
            {
                continue;
            }
            if !ctx.ids.is_clear(cell.tile) {
                continue;
            }
            let overlay = cell.overlay;
            let density = i32::from(cell.density);
            let claimed = ctx.scratch.get(nx, ny).stamp == field_id;
            let admit =
                (overlay == -1 && !claimed) || (density < 11 && is_tiberium_overlay(overlay));
            if !admit {
                continue;
            }
            let dx = anchor.0 - nx;
            let dy = anchor.1 - ny;
            let priority = x87::jittered_distance_key(dx * dx + dy * dy, ctx.rng.next_u32());
            write_node(&mut pool, next_node, (nx, ny));
            ctx.scratch.get_mut(nx, ny).stamp = field_id;
            heap.push((priority, next_node), by_priority);
            next_node += 1;
        }

        current = heap.pop(by_priority).map(|(_, node)| node);
    }
}

fn write_node(pool: &mut Vec<(i32, i32)>, index: usize, coord: (i32, i32)) {
    if index == pool.len() {
        pool.push(coord);
    } else {
        pool[index] = coord;
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::regions::RmgRegion;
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

    fn args(map_type: i32, resources: i32) -> (TiberiumArgs, i32) {
        let (gen_w, gen_h) = (40, 36);
        let (map_w, map_h) = (gen_w + 4, gen_h + 12);
        let stride = map_w + map_h + 1;
        (
            TiberiumArgs {
                map_type,
                resources,
                tib_option: 50,
                min_tib: 900,
                max_tib: 1050,
                playfield: PlayfieldBounds::from_normalized_local_size(map_w, 2, 5, gen_w, gen_h),
            },
            stride,
        )
    }

    struct World {
        grid: RmgGrid,
        scratch: RmgScratch,
    }

    fn world(stride: i32) -> World {
        let (dmin, dmax) = (44, 44 + 2 * 48);
        let mut grid = RmgGrid::new(stride as usize, dmin, dmax);
        let scratch = RmgScratch::new(stride as usize, dmin, dmax);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            grid.get_mut(x, y).unwrap().tile = 0;
        }
        World { grid, scratch }
    }

    fn regions_with_field(grid: &RmgGrid, field_slots: Vec<(i16, i16)>, quota: i32) -> Regions {
        let cells: Vec<(i16, i16)> = grid
            .native_cells()
            .filter(|&(x, y)| (25..40).contains(&x) && (25..40).contains(&y))
            .map(|(x, y)| (x as i16, y as i16))
            .collect();
        let mut regions = Regions::default();
        regions.list.push(RmgRegion {
            id: 0,
            level: 4,
            active: false,
            cell_count: cells.len() as i32,
            cells,
            start_quota: quota,
            field_slots: Some(field_slots),
        });
        regions.id_counter = 1;
        regions
    }

    #[test]
    fn the_first_expansion_steps_from_the_overwritten_node() {
        let (targs, stride) = args(1, 0);
        let mut w = world(stride);
        let identity = ids();
        let regions = Regions::default();
        let mut rng = RmgRng::new(7);
        let mut gauss = Gaussian::default();
        let origin = (32, 32);
        let mut out = TiberiumOutcome::default();
        let mut ctx = TiberiumCtx {
            grid: &mut w.grid,
            scratch: &mut w.scratch,
            ids: &identity,
            rng: &mut rng,
            gauss: &mut gauss,
            regions: &regions,
            waypoints: &[],
        };
        place_field(&mut ctx, &targs, origin, 1, 5, true, &mut out);
        let first = RmgGrid::step(origin.0, origin.1, 0);
        let (x, y) = RmgGrid::step(first.0, first.1, 1);
        assert_eq!((x - origin.0).abs().max((y - origin.1).abs()), 2);
        assert_eq!(w.scratch.get(x, y).stamp, 5);
    }

    fn int(value: &serde_json::Value) -> i32 {
        value.as_i64().unwrap() as i32
    }

    fn pair(value: &serde_json::Value) -> (i16, i16) {
        (int(&value[0]) as i16, int(&value[1]) as i16)
    }

    fn native_scene(input: &serde_json::Value, cliff: i32) -> (RmgGrid, RmgScratch) {
        let mut grid = RmgGrid::new(33, 16, 48);
        let mut scratch = RmgScratch::new(33, 16, 48);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let cell = grid.get_mut(x, y).unwrap();
            (cell.tile, cell.sub_tile, cell.level) = (0, 0, 0);
        }
        let list = |key: &str| input.get(key).map_or(&[][..], |v| v.as_array().unwrap());
        for c in list("rough") {
            grid.get_mut(int(&c[0]), int(&c[1])).unwrap().tile = cliff;
        }
        for c in list("locked") {
            scratch.get_mut(int(&c[0]), int(&c[1])).water_lock = true;
        }
        for c in list("ore") {
            let cell = grid.get_mut(int(&c[0]), int(&c[1])).unwrap();
            (cell.overlay, cell.density) = (int(&c[2]), int(&c[3]) as u8);
        }
        (grid, scratch)
    }

    fn native_fields(grid: &RmgGrid, scratch: &RmgScratch) -> Vec<[i32; 5]> {
        let mut out = Vec::with_capacity(33);
        for y in 0..33 {
            for x in 0..33 {
                if scratch.in_diamond(x, y) {
                    let cell = grid.get(x, y).unwrap();
                    let stamp = scratch.get(x, y).stamp;
                    out.push([x, y, cell.overlay, i32::from(cell.density), stamp]);
                }
            }
        }
        out
    }

    fn assert_native_row(
        doc: &serde_json::Value,
        row: &serde_json::Value,
        prior: Vec<[i32; 5]>,
        world: (&RmgGrid, &RmgScratch),
        out: &TiberiumOutcome,
        rng: RmgRng,
    ) {
        let context = row["input"]["id"].as_str().unwrap();
        let trees: Vec<(String, i16, i16)> = row["trees"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let name = t[0].as_str().unwrap().to_owned();
                (name, int(&t[1]) as i16, int(&t[2]) as i16)
            })
            .collect();
        assert_eq!(out.trees, trees, "{context}: trees");
        let cells: Vec<[i32; 5]> = native_fields(world.0, world.1)
            .into_iter()
            .zip(prior)
            .filter(|(now, before)| now != before)
            .map(|(now, _)| now)
            .collect();
        let native: Vec<[i32; 5]> = row["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| std::array::from_fn(|i| int(&c[i])))
            .collect();
        assert_eq!(cells, native, "{context}: cells");
        assert_eq!(
            rng.into_continuation().into_native_parts(),
            super::super::cliff_native_tests::native_state(doc, &row["rng_after"])
                .into_native_parts(),
            "{context}: exit RNG"
        );
    }

    fn native_args(input: &serde_json::Value) -> TiberiumArgs {
        let field = |key: &str| input.get(key).map_or(0, int);
        let rect = input
            .get("rect")
            .map_or([0, 0, 16, 16], |r| std::array::from_fn(|i| int(&r[i])));
        TiberiumArgs {
            map_type: field("map_type"),
            resources: field("resources"),
            tib_option: field("tib_option"),
            min_tib: field("min_tib"),
            max_tib: field("max_tib"),
            playfield: PlayfieldBounds::from_normalized_local_size(
                16, rect[0], rect[1], rect[2], rect[3],
            ),
        }
    }

    #[test]
    fn field_size_arithmetic_chops() {
        assert_eq!(jittered_field_size(3000, -1e-13), 2999);
        let mean = mean_distance(TruncF64::from_f64(1.0), 5);
        assert_eq!(mean.to_bits(), 0.2f64.to_bits() - 1);
    }

    #[test]
    fn pass1_gem_flag_decision_table() {

        assert!(pass1_gem_flag(0, 3));
        assert!(!pass1_gem_flag(0, 1));
        assert!(!pass1_gem_flag(1, 3));
        assert!(pass1_gem_flag(1, 0));
        assert!(!pass1_gem_flag(3, 3));
        assert!(!pass1_gem_flag(4, 3));
        assert!(pass1_gem_flag(2, 0));
        assert!(pass1_gem_flag(2, 3));
    }

    fn run_once(seed: u16, map_type: i32, resources: i32) -> (TiberiumOutcome, World, usize) {
        let (targs, stride) = args(map_type, resources);
        let mut w = world(stride);
        let identity = ids();
        let field_slots = vec![(30, 30), (34, 32), (31, 36)];
        let regions = regions_with_field(&w.grid, field_slots, 2);
        let waypoints = vec![Some((29i16, 29i16)), Some((35, 35))];
        let mut rng = RmgRng::new(seed);
        let mut gauss = Gaussian::default();
        let outcome = {
            let mut ctx = TiberiumCtx {
                grid: &mut w.grid,
                scratch: &mut w.scratch,
                ids: &identity,
                rng: &mut rng,
                gauss: &mut gauss,
                regions: &regions,
                waypoints: &waypoints,
            };
            run(&mut ctx, &targs)
        };
        let ore_cells = w
            .grid
            .native_cells()
            .filter(|&(x, y)| w.grid.get(x, y).unwrap().overlay != -1)
            .count();
        (outcome, w, ore_cells)
    }

    #[test]
    fn a_field_of_ore_is_laid_down() {
        let (outcome, world, ore_cells) = run_once(1234, 1, 0);
        assert!(ore_cells > 0, "ore overlays were written");

        for (x, y) in world.grid.native_cells().collect::<Vec<_>>() {
            let overlay = world.grid.get(x, y).unwrap().overlay;
            if overlay != -1 {
                assert!(is_tiberium_overlay(overlay), "({x},{y}) overlay {overlay}");
            }
        }

        assert!(!outcome.trees.is_empty());
        for (name, _, _) in &outcome.trees {
            assert!(
                ["TIBTRE01", "TIBTRE02", "TIBTRE03"].contains(&name.as_str()),
                "tree name {name} is a valid TIBTRE variant"
            );
        }
    }

    #[test]
    fn ore_seed_constructor_replaces_prior_resource_before_the_painter_draw() {

        let place_seed = |prior_overlay, prior_density| {
            let (targs, stride) = args(1, 0);
            let mut w = world(stride);
            let source = w.grid.get_mut(32, 32).unwrap();
            source.overlay = prior_overlay;
            source.density = prior_density;
            let identity = ids();
            let mut rng = RmgRng::new(9);
            let mut gauss = Gaussian::default();
            let mut out = TiberiumOutcome::default();
            place_field(
                &mut TiberiumCtx {
                    grid: &mut w.grid,
                    scratch: &mut w.scratch,
                    ids: &identity,
                    rng: &mut rng,
                    gauss: &mut gauss,
                    regions: &Regions::default(),
                    waypoints: &[],
                },
                &targs,
                (32, 32),
                1,
                1,
                false,
                &mut out,
            );
            (out.trees, *w.grid.get(32, 32).unwrap(), rng.next_u32())
        };
        let empty = place_seed(-1, 0);
        let overlap = place_seed(ORE_BASE + 3, 9);
        assert_eq!(
            overlap, empty,
            "constructor clears before the resource draw"
        );
        assert!(overlap.1.occupied, "the constructed drill retains its cell");
    }

    #[test]
    fn gems_place_no_tibtre_trees() {

        let (outcome, world, _) = run_once(77, 1, 3);

        let has_gem = world.grid.native_cells().any(|(x, y)| {
            (GEM_BASE..GEM_BASE + DENSITY_LEVELS).contains(&world.grid.get(x, y).unwrap().overlay)
        });
        assert!(has_gem, "gem overlays laid by the gem second pass");

        assert!(
            outcome
                .trees
                .iter()
                .all(|(name, _, _)| name.starts_with("TIBTRE")),
        );
    }

    #[test]
    fn protected_cells_take_no_resource_but_still_conduct() {
        let (targs, stride) = args(1, 0);
        let mut w = world(stride);
        let identity = ids();
        let field_slots = vec![(32, 32)];
        let regions = regions_with_field(&w.grid, field_slots, 1);
        let waypoints = vec![Some((32i16, 32i16))];

        for (x, y) in w.grid.native_cells().collect::<Vec<_>>() {
            if (x - 32).abs() <= 1 && (y - 32).abs() <= 1 && (x, y) != (32, 32) {
                w.scratch.get_mut(x, y).water_lock = true;
            }
        }
        let mut rng = RmgRng::new(5);
        let mut gauss = Gaussian::default();
        {
            let mut ctx = TiberiumCtx {
                grid: &mut w.grid,
                scratch: &mut w.scratch,
                ids: &identity,
                rng: &mut rng,
                gauss: &mut gauss,
                regions: &regions,
                waypoints: &waypoints,
            };
            run(&mut ctx, &targs);
        }

        for (x, y) in w.grid.native_cells().collect::<Vec<_>>() {
            if (x - 32).abs() <= 1 && (y - 32).abs() <= 1 && (x, y) != (32, 32) {
                assert_eq!(
                    w.grid.get(x, y).unwrap().overlay,
                    -1,
                    "protected ({x},{y}) stays bare"
                );
            }
        }
    }

    #[test]
    fn placement_is_deterministic() {
        let snapshot = |seed| {
            let (outcome, world, _) = run_once(seed, 1, 3);
            let overlays: Vec<(i32, u8)> = world
                .grid
                .native_cells()
                .collect::<Vec<_>>()
                .iter()
                .map(|&(x, y)| {
                    let cell = world.grid.get(x, y).unwrap();
                    (cell.overlay, cell.density)
                })
                .collect();
            (outcome.trees, overlays)
        };
        assert_eq!(snapshot(4242), snapshot(4242));
    }

    #[test]
    fn no_field_list_region_is_skipped() {
        let (targs, stride) = args(1, 0);
        let mut w = world(stride);
        let identity = ids();

        let mut regions = Regions::default();
        regions.list.push(RmgRegion {
            id: 0,
            level: 4,
            active: false,
            cell_count: 1,
            cells: vec![(30, 30)],
            start_quota: 1,
            field_slots: None,
        });
        let waypoints = vec![Some((30i16, 30i16))];
        let mut rng = RmgRng::new(9);
        let mut gauss = Gaussian::default();
        let outcome = {
            let mut ctx = TiberiumCtx {
                grid: &mut w.grid,
                scratch: &mut w.scratch,
                ids: &identity,
                rng: &mut rng,
                gauss: &mut gauss,
                regions: &regions,
                waypoints: &waypoints,
            };
            run(&mut ctx, &targs)
        };
        assert!(outcome.trees.is_empty());
        let mut fresh = RmgRng::new(9);
        assert_eq!(rng.next_u32(), fresh.next_u32(), "no draws consumed");
    }
}
