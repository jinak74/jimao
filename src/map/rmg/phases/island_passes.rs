use crate::map::rmg::grid::{CellRef, RmgGrid};
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;

use super::regions::{self, RegionCtx, Regions};

const LEVEL_STEP: u8 = 4;

pub(crate) fn ring_mask(
    grid: &mut RmgGrid,
    scratch: &RmgScratch,
    ids: &TileIds,
    x: i32,
    y: i32,
) -> u8 {

    let target = i32::from(grid.cell_native(x, y).level as i8) + 4;
    if !scratch.in_diamond(x, y) || !scratch.shore_enable(x, y) {
        return 0;
    }
    let mut neighbors = [(CellRef::Border, (0, 0)); 8];
    for dir in [1, 2, 3, 4, 5, 6, 7, 0] {
        let (nx, ny) = RmgGrid::step(x, y, dir);
        let (nx, ny) = (i32::from(nx as i16), i32::from(ny as i16));
        neighbors[dir] = (grid.cell_ref(nx, ny), (nx, ny));
    }
    let mut mask = 0;
    for dir in [7, 0, 1, 6, 2, 5, 4, 3] {
        let (held, (nx, ny)) = neighbors[dir];
        if !scratch.in_diamond(nx, ny) {
            continue;
        }
        let cell = grid.ref_cell(held);
        if i32::from(cell.level as i8) == target
            && !ids.cliffs.is_special_terrain_tile(cell.tile, cell.sub_tile)
        {
            mask |= 1 << ((dir + 7) % 8);
        }
    }
    mask
}

fn is_pinched(
    grid: &mut RmgGrid,
    scratch: &RmgScratch,
    ids: &TileIds,
    x: i32,
    y: i32,
    mask: u8,
) -> bool {
    const N: u8 = 0x80;
    const NE: u8 = 0x01;
    const E: u8 = 0x02;
    const SE: u8 = 0x04;
    const S: u8 = 0x08;
    const SW: u8 = 0x10;
    const W: u8 = 0x20;
    const NW: u8 = 0x40;

    let mut pinched = mask & (N | W) == (N | W) && mask & (NE | SW) == (NE | SW);

    let trench = [
        (W, (x + 1, y), E),
        (E, (x - 1, y), W),
        (S, (x, y - 1), N),
        (N, (x, y + 1), S),
    ];
    for (near, (fx, fy), far) in trench {
        if mask & near != 0
            && ring_mask(
                grid,
                scratch,
                ids,
                i32::from(fx as i16),
                i32::from(fy as i16),
            ) & far
                != 0
        {
            pinched = true;
        }
    }
    if mask & (NE | SW) == (NE | SW)
        && (mask & (E | S) != (E | S) || mask & (N | W | NW) != 0)
        && (mask & (N | W) != (N | W) || mask & (E | SE | S) != 0)
    {
        pinched = true;
    }
    if mask & (SE | NW) == (SE | NW)
        && (mask & (S | W) != (S | W) || mask & (N | NE | E) != 0)
        && (mask & (N | E) != (N | E) || mask & (S | SW | W) != 0)
    {
        pinched = true;
    }

    const PATTERNS: [(u8, u8); 8] = [
        (0x2C, 0x24),
        (0xA1, 0x21),
        (0x1A, 0x12),
        (0xC2, 0x42),
        (0x0B, 0x09),
        (0x68, 0x48),
        (0x86, 0x84),
        (0xB0, 0x90),
    ];
    pinched || PATTERNS.iter().any(|&(m, want)| mask & m == want)
}

pub(super) fn raise_pinched(
    grid: &mut RmgGrid,
    scratch: &mut RmgScratch,
    ids: &TileIds,
    x: i32,
    y: i32,
    tag: i32,
) -> bool {

    let mut frames: Vec<(CellRef, usize)> = Vec::new();
    let mut pending = Some((x, y));
    loop {
        if let Some((cx, cy)) = pending.take() {
            let held = grid.cell_ref(cx, cy);
            let mask = ring_mask(grid, scratch, ids, cx, cy);

            let pinched = is_pinched(grid, scratch, ids, cx, cy, mask);
            let forced = mask & 0x88 == 0x88 || mask & 0x22 == 0x22;
            if forced || pinched {
                let (tx, ty) = grid.ref_coord(held);
                let owner = scratch.get(tx, ty).region;
                if owner > 0 && owner != tag && tag != -1 {
                    if frames.is_empty() {
                        return false;
                    }
                } else {
                    let cell = grid.ref_cell_mut(held);
                    cell.level = cell.level.wrapping_add(LEVEL_STEP);
                    scratch.get_mut(tx, ty).region = tag;
                    frames.push((held, 0));
                }
            }
        }
        let Some((held, next_dir)) = frames.last_mut() else {
            return true;
        };
        if *next_dir == 8 {
            frames.pop();
            continue;
        }
        let (px, py) = grid.ref_coord(*held);
        let (nx, ny) = RmgGrid::step(px, py, *next_dir);
        *next_dir += 1;
        pending = Some((i32::from(nx as i16), i32::from(ny as i16)));
    }
}

pub fn run(ctx: &mut RegionCtx<'_>) -> Regions {

    let cells: Vec<(i32, i32)> = ctx.grid.native_cells().collect();
    for &(x, y) in &cells {
        let _ = raise_pinched(ctx.grid, ctx.scratch, ctx.ids, x, y, -1);
    }

    ctx.scratch.reset_region_ids();

    let mut rebuilt = Regions::default();
    regions::flood_unowned(ctx, &mut rebuilt);
    rebuilt
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::rng::RmgRng;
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

    fn harness(level: u8) -> (RmgGrid, RmgScratch) {
        let (dmin, dmax) = (34, 34 + 2 * 42);
        let stride = (34 + 42 + 1) as usize;
        let mut grid = RmgGrid::new(stride, dmin, dmax);
        let scratch = RmgScratch::new(stride, dmin, dmax);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let cell = grid.get_mut(x, y).expect("native cell");
            cell.tile = 0;
            cell.level = level;
        }
        (grid, scratch)
    }

    fn region_ctx<'a>(
        grid: &'a mut RmgGrid,
        scratch: &'a mut RmgScratch,
        ids: &'a TileIds,
        rng: &'a mut RmgRng,
    ) -> RegionCtx<'a> {
        RegionCtx {
            grid,
            scratch,
            ids,
            rng,
            map_type: 3,
            default_level: 4,
        }
    }

    #[test]
    fn a_small_blob_with_no_other_level_stays_a_region() {
        let (mut grid, mut scratch) = harness(4);
        let ids = ids();

        let mut land = 0;
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let cell = grid.get_mut(x, y).unwrap();
            if y > 3 {
                cell.tile = ids.water_base;
            } else {
                cell.tile = 300;
                land += 1;
            }
        }
        assert!((1..=0x4A).contains(&land));
        let mut rng = RmgRng::new(1);
        let mut ctx = region_ctx(&mut grid, &mut scratch, &ids, &mut rng);
        let regions = run(&mut ctx);
        assert_eq!(regions.list.len(), 2);
        assert!(!regions.list[0].active);
        assert_eq!(regions.list[0].cell_count, land);
        let mut once = RmgRng::new(1);
        once.next_u32();
        assert_eq!(ctx.rng.next_u32(), once.next_u32(), "one dissolve draw");
    }

    #[test]
    fn the_ring_mask_puts_north_in_the_high_bit() {

        let (mut grid, scratch) = harness(4);
        let ids = ids();
        grid.get_mut(40, 49).expect("native cell").level = 8;
        assert_eq!(ring_mask(&mut grid, &scratch, &ids, 40, 50), 0x80, "north");
        grid.get_mut(40, 49).expect("native cell").level = 4;
        grid.get_mut(41, 49).expect("native cell").level = 8;
        assert_eq!(
            ring_mask(&mut grid, &scratch, &ids, 40, 50),
            0x01,
            "north-east"
        );
    }

    #[test]
    fn only_an_exact_step_counts_as_higher() {

        let (mut grid, scratch) = harness(4);
        let ids = ids();
        grid.get_mut(40, 49).expect("native cell").level = 12;
        assert_eq!(ring_mask(&mut grid, &scratch, &ids, 40, 50), 0);
    }

    #[test]
    fn a_cell_between_two_high_sides_is_raised() {

        let (mut grid, mut scratch) = harness(4);
        let ids = ids();
        grid.get_mut(40, 49).expect("native cell").level = 8;
        grid.get_mut(40, 51).expect("native cell").level = 8;
        let _ = raise_pinched(&mut grid, &mut scratch, &ids, 40, 50, -1);
        assert_eq!(grid.cell_native(40, 50).level, 8, "raised one step");
        assert_eq!(scratch.get(40, 50).region, -1, "tag stamped");
    }

    #[test]
    fn an_open_cell_is_left_alone() {
        let (mut grid, mut scratch) = harness(4);
        let ids = ids();
        grid.get_mut(40, 49).expect("native cell").level = 8;
        let _ = raise_pinched(&mut grid, &mut scratch, &ids, 40, 50, -1);
        assert_eq!(grid.cell_native(40, 50).level, 4, "one high side only");
    }

    #[test]
    fn the_rebuild_partitions_flat_ground_into_one_region() {

        let (mut grid, mut scratch) = harness(4);
        let ids = ids();
        let mut rng = RmgRng::new(1);
        let before = rng.next_u32();
        let mut probe = RmgRng::new(1);
        assert_eq!(before, probe.next_u32(), "probe tracks the generator");

        let mut rng = RmgRng::new(1);
        let mut ctx = region_ctx(&mut grid, &mut scratch, &ids, &mut rng);
        let regions = run(&mut ctx);
        assert_eq!(regions.list.len(), 1, "one flat region");
        assert!(regions.list[0].cell_count > 0x4A);

        let mut fresh = RmgRng::new(1);
        assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "rebuild drew nothing");
    }

}
