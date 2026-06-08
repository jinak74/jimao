use crate::map::playfield::PlayfieldBounds;
use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::{RANGE_K_BITS, RmgRng};
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;
use crate::map::rmg::x87::TruncF64;
use crate::map::rmg::{RmgConstructionPhase, RmgConstructionTrace};

use super::regions::Regions;
use super::shore::TileBlocks;
use super::zones::{LAND_ROCK, recalc_land};

const MAX_ATTEMPTS: i32 = 100;

const MAX_ANCHOR_DRAWS: i32 = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TechType {
    pub name: String,
    pub footprint: Vec<(i16, i16)>,
}

#[derive(Debug, Clone, Copy)]
pub struct TechArgs {
    pub map_type: i32,

    pub playfield: PlayfieldBounds,

    pub stride: i32,

    pub cliff_back_impassability: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TechPlacement {
    pub name: String,
    pub x: i16,
    pub y: i16,
}

pub struct TechCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a mut RmgScratch,
    pub ids: &'a TileIds,

    pub blocks: &'a dyn TileBlocks,
    pub rng: &'a mut RmgRng,
    pub regions: &'a Regions,
    pub types: &'a [TechType],
}

pub(crate) fn run_traced(
    ctx: &mut TechCtx<'_>,
    args: &TechArgs,
    trace: &mut RmgConstructionTrace,
    entity_index_base: usize,
) -> Vec<TechPlacement> {

    let mut placements = Vec::new();

    if args.map_type == 0 || ctx.types.is_empty() {
        return placements;
    }

    if args.map_type == 2 {
        let passes = ctx.rng.uniform(0, 2);
        for _ in 0..passes {

            for index in 0..ctx.regions.list.len() {
                if ctx.regions.list[index].start_quota <= 0 {
                    continue;
                }
                place_from_region(ctx, args, index, &mut placements, trace, entity_index_base);
            }
        }
    } else {
        let count = ctx.rng.uniform(0, 4);
        for _ in 0..count {
            place_whole_map(ctx, args, &mut placements, trace, entity_index_base);
        }
    }
    placements
}

pub fn run_start_flips_traced(
    ctx: &mut TechCtx<'_>,
    args: &TechArgs,
    region_order: &[usize],
    trace: &mut RmgConstructionTrace,
    entity_index_base: usize,
) -> Vec<TechPlacement> {
    let mut placements = Vec::new();
    if args.map_type != 0 {
        return placements;
    }
    for &index in region_order {
        if ctx.regions.list[index].start_quota != 0 {
            continue;
        }
        let draw = TruncF64::from_f64(f64::from(ctx.rng.next_u32()))
            .mul(TruncF64::from_f64(f64::from_bits(RANGE_K_BITS)));

        if draw.to_f64() < 0.5 && !ctx.types.is_empty() {
            place_from_region(ctx, args, index, &mut placements, trace, entity_index_base);
        }
    }
    placements
}

fn draw_type(ctx: &mut TechCtx<'_>) -> usize {
    ctx.rng.uniform(0, ctx.types.len() as i32 - 1) as usize
}

fn place_from_region(
    ctx: &mut TechCtx<'_>,
    args: &TechArgs,
    region_index: usize,
    out: &mut Vec<TechPlacement>,
    trace: &mut RmgConstructionTrace,
    entity_index_base: usize,
) {
    let type_index = draw_type(ctx);
    let event = trace.push_discarded(
        RmgConstructionPhase::NeutralTech,
        ctx.types[type_index].name.clone(),
    );
    let cell_count = ctx.regions.list[region_index].cells.len() as i32;
    debug_assert!(cell_count > 0, "surviving regions own cells");

    for _ in 0..MAX_ATTEMPTS {
        let pick = ctx.rng.uniform(0, cell_count - 1) as usize;
        let (cx, cy) = ctx.regions.list[region_index].cells[pick];
        let anchor = (i32::from(cx), i32::from(cy));
        if try_place(ctx, args, type_index, anchor, out) {
            let placement = out.last().expect("successful placement was appended");
            trace.mark_emitted(
                event,
                entity_index_base + out.len() - 1,
                (placement.x as u16, placement.y as u16),
            );
            return;
        }
    }
}

fn place_whole_map(
    ctx: &mut TechCtx<'_>,
    args: &TechArgs,
    out: &mut Vec<TechPlacement>,
    trace: &mut RmgConstructionTrace,
    entity_index_base: usize,
) {
    let type_index = draw_type(ctx);
    let event = trace.push_discarded(
        RmgConstructionPhase::NeutralTech,
        ctx.types[type_index].name.clone(),
    );
    for _ in 0..MAX_ATTEMPTS {
        let anchor = draw_clear_anchor(ctx, args.stride);
        if try_place(ctx, args, type_index, anchor, out) {
            let placement = out.last().expect("successful placement was appended");
            trace.mark_emitted(
                event,
                entity_index_base + out.len() - 1,
                (placement.x as u16, placement.y as u16),
            );
            return;
        }
    }
}

fn draw_clear_anchor(ctx: &mut TechCtx<'_>, stride: i32) -> (i32, i32) {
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

fn try_place(
    ctx: &mut TechCtx<'_>,
    args: &TechArgs,
    type_index: usize,
    anchor: (i32, i32),
    out: &mut Vec<TechPlacement>,
) -> bool {
    let anchor_level = match ctx.grid.get(anchor.0, anchor.1) {
        Some(cell) => cell.level,

        None => return false,
    };

    let footprint = ctx.types[type_index].footprint.clone();
    for &(dx, dy) in &footprint {
        let (fx, fy) = (anchor.0 + i32::from(dx), anchor.1 + i32::from(dy));
        if !foundation_cell_ok(ctx, args, fx, fy, anchor_level) {
            return false;
        }
    }

    for &(dx, dy) in &footprint {
        let (fx, fy) = (anchor.0 + i32::from(dx), anchor.1 + i32::from(dy));
        if let Some(cell) = ctx.grid.get_mut(fx, fy) {
            cell.occupied = true;
        }
    }
    out.push(TechPlacement {
        name: ctx.types[type_index].name.clone(),
        x: anchor.0 as i16,
        y: anchor.1 as i16,
    });
    true
}

fn foundation_cell_ok(
    ctx: &TechCtx<'_>,
    args: &TechArgs,
    x: i32,
    y: i32,
    anchor_level: u8,
) -> bool {
    let Some(cell) = ctx.grid.get(x, y) else {
        return false;
    };
    if cell.occupied {
        return false;
    }
    if !ctx.ids.is_clear(cell.tile) {
        return false;
    }
    if cell.level != anchor_level {
        return false;
    }
    if recalc_land(
        ctx.grid,
        ctx.blocks,
        args.cliff_back_impassability,
        None,
        x,
        y,
    ) == LAND_ROCK
    {
        return false;
    }
    if !args
        .playfield
        .contains_height_aware_packed(x, y, cell.level as i8, cell.slope)
    {
        return false;
    }

    if ctx.scratch.get(x, y).water_lock {
        return false;
    }
    true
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

    struct ClearBlocks;

    impl TileBlocks for ClearBlocks {
        fn block(&self, _tile: i32) -> Option<&crate::map::rmg::phases::shore::TileBlock> {
            None
        }
    }

    fn types() -> Vec<TechType> {

        vec![
            TechType {
                name: "CATHOSP".into(),
                footprint: vec![(0, 0), (1, 0), (0, 1), (1, 1)],
            },
            TechType {
                name: "CAPOWR".into(),
                footprint: vec![(0, 0)],
            },
        ]
    }

    struct World {
        grid: RmgGrid,
        scratch: RmgScratch,
        args: TechArgs,
    }

    fn world(map_type: i32) -> World {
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
            args: TechArgs {
                map_type,
                playfield: PlayfieldBounds::from_normalized_local_size(map_w, 2, 5, gen_w, gen_h),
                stride,
                cliff_back_impassability: 2,
            },
        }
    }

    #[test]
    fn tech_placement_is_deterministic() {
        let snapshot = |seed| {
            let mut w = world(1);
            let identity = ids();
            let type_list = types();
            let regions = Regions::default();
            let mut rng = RmgRng::new(seed);
            let mut ctx = TechCtx {
                grid: &mut w.grid,
                scratch: &mut w.scratch,
                ids: &identity,
                blocks: &ClearBlocks,
                rng: &mut rng,
                regions: &regions,
                types: &type_list,
            };
            let mut ignored_trace = RmgConstructionTrace::default();
            let placements = run_traced(&mut ctx, &w.args, &mut ignored_trace, 0);
            (placements, rng.next_u32())
        };
        assert_eq!(snapshot(2024), snapshot(2024));
    }

    #[test]
    fn foundation_cell_behind_a_cliff_is_rejected() {
        let mut w = world(1);
        let (x, y) = (60, 40);
        let level = w.grid.get(x, y).unwrap().level;
        w.grid.get_mut(x, y - 1).unwrap().level = level + 4;
        let identity = ids();
        let regions = Regions::default();
        let mut rng = RmgRng::new(1);
        let ctx = TechCtx {
            grid: &mut w.grid,
            scratch: &mut w.scratch,
            ids: &identity,
            blocks: &ClearBlocks,
            rng: &mut rng,
            regions: &regions,
            types: &[],
        };

        assert!(!foundation_cell_ok(&ctx, &w.args, x, y, level));
        assert!(foundation_cell_ok(&ctx, &w.args, x + 1, y, level));
        let off = TechArgs {
            cliff_back_impassability: 1,
            ..w.args
        };
        assert!(foundation_cell_ok(&ctx, &off, x, y, level));
    }

    fn int(value: &serde_json::Value) -> i32 {
        value.as_i64().unwrap() as i32
    }

    fn cells(value: &serde_json::Value) -> Vec<(i16, i16)> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (int(&c[0]) as i16, int(&c[1]) as i16))
            .collect()
    }

    struct DeclaredRock(crate::map::rmg::phases::shore::TileBlock);

    impl TileBlocks for DeclaredRock {
        fn block(&self, tile: i32) -> Option<&crate::map::rmg::phases::shore::TileBlock> {
            (tile == 0).then_some(&self.0)
        }
    }

    fn native_scene(
        doc: &serde_json::Value,
        input: &serde_json::Value,
    ) -> (RmgGrid, RmgScratch, Vec<TechType>, Regions, TechArgs) {
        use crate::map::rmg::phases::regions::RmgRegion;
        let rough = int(&doc["scene"]["rough"]);
        let mut grid = RmgGrid::new(33, 16, 48);
        let mut scratch = RmgScratch::new(33, 16, 48);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let cell = grid.get_mut(x, y).unwrap();
            (cell.tile, cell.sub_tile, cell.level, cell.slope) = (0, 0, 0, 0);
        }
        for (x, y) in cells(&input["rough"]) {
            grid.get_mut(x.into(), y.into()).unwrap().tile = rough;
        }
        for (x, y) in cells(&input["occupied"]) {
            grid.get_mut(x.into(), y.into()).unwrap().occupied = true;
        }
        for (x, y) in cells(&input["rock"]) {
            grid.get_mut(x.into(), y.into()).unwrap().sub_tile = 1;
        }
        for (x, y) in cells(&input["locked"]) {
            scratch.get_mut(x.into(), y.into()).water_lock = true;
        }
        for c in input["terrain"].as_array().unwrap() {
            let cell = grid.get_mut(int(&c[0]), int(&c[1])).unwrap();
            (cell.level, cell.slope) = (int(&c[2]) as u8, int(&c[3]) as u8);
        }
        let types: Vec<TechType> = input["types"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, footprint)| TechType {
                name: index.to_string(),
                footprint: cells(footprint),
            })
            .collect();
        let mut regions = Regions::default();
        for (id, region) in input["regions"].as_array().unwrap().iter().enumerate() {
            let list = cells(&region[1]);
            regions.list.push(RmgRegion {
                id: id as i32,
                level: 0,
                active: false,
                cell_count: list.len() as i32,
                cells: list,
                start_quota: int(&region[0]),
                field_slots: None,
            });
        }
        let args = TechArgs {
            map_type: int(&input["map_type"]),
            playfield: PlayfieldBounds::from_normalized_local_size(
                16,
                2,
                5,
                int(&input["gen"][0]),
                int(&input["gen"][1]),
            ),
            stride: 33,
            cliff_back_impassability: 2,
        };
        (grid, scratch, types, regions, args)
    }

    fn declared_rock() -> DeclaredRock {
        use crate::map::rmg::phases::shore::{SubTile, TileBlock};
        DeclaredRock(TileBlock {
            width: 1,
            height: 2,
            subtiles: vec![
                Some(SubTile::default()),
                Some(SubTile {
                    terrain: 7,
                    ..SubTile::default()
                }),
            ],
        })
    }

    fn traced_buildings(trace: &RmgConstructionTrace) -> Vec<[i32; 3]> {
        use crate::map::construction_trace::RmgConstructionOutcome;
        trace
            .events
            .iter()
            .map(|event| {
                let kind = event.techno_type.parse().unwrap();
                match event.outcome {
                    RmgConstructionOutcome::Emitted { cell, .. } => {
                        [kind, i32::from(cell.0), i32::from(cell.1)]
                    }
                    RmgConstructionOutcome::Discarded => [kind, -1, -1],
                }
            })
            .collect()
    }

    fn assert_native_row(
        doc: &serde_json::Value,
        row: &serde_json::Value,
        trace: &RmgConstructionTrace,
        rng: RmgRng,
    ) {
        let context = row["input"]["id"].as_str().unwrap();
        let native: Vec<[i32; 3]> = row["buildings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| std::array::from_fn(|i| int(&b[i])))
            .collect();
        assert_eq!(traced_buildings(trace), native, "{context}: buildings");
        assert_eq!(
            rng.into_continuation().into_native_parts(),
            super::super::cliff_native_tests::native_state(doc, &row["rng_after"])
                .into_native_parts(),
            "{context}: exit RNG"
        );
    }

}
