use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;

use super::carve::stamp_iso_block;
use super::shore::TileBlocks;

pub(in crate::map::rmg) const CLIFF_SET_TILES: i32 = 40;

pub(in crate::map::rmg) fn run(
    grid: &mut RmgGrid,
    scratch: &mut RmgScratch,
    blocks: &dyn TileBlocks,
    rng: &mut RmgRng,
    cliff_base: i32,
) {
    for (x, y) in grid.native_cells() {
        let tile = grid.cell_native(x, y).tile;

        if tile < cliff_base || tile >= cliff_base.wrapping_add(CLIFF_SET_TILES) {
            continue;
        }

        let neighbors = [4, 2].map(|direction| {
            let (nx, ny) = RmgGrid::step(x, y, direction);
            grid.cell_ref(i32::from(nx as i16), i32::from(ny as i16))
        });

        for neighbor in neighbors {

            let current = *grid.cell_native(x, y);
            let next = *grid.ref_cell(neighbor);
            if current.tile != next.tile || current.sub_tile <= next.sub_tile {
                continue;
            }

            let replacement = select_variant(current.tile, cliff_base, rng);
            let old_tile = grid.cell_native(x, y).tile;
            if replacement == old_tile {
                continue;
            }

            let Some(width) = blocks
                .block(old_tile)
                .map(|block| block.width)
                .filter(|&width| width > 0)
            else {
                continue;
            };
            let sub_tile = i32::from(grid.ref_cell(neighbor).sub_tile);
            let (nx, ny) = grid.ref_coord(neighbor);
            let origin = (
                i32::from((nx as i16).wrapping_sub((sub_tile % width) as i16)),
                i32::from((ny as i16).wrapping_sub((sub_tile / width) as i16)),
            );
            let region = scratch.get(origin.0, origin.1).region;

            stamp_iso_block(grid, scratch, blocks, replacement, origin, region, None);
        }
    }
}

fn select_variant(tile: i32, cliff_base: i32, rng: &mut RmgRng) -> i32 {
    let offset = tile.wrapping_sub(cliff_base);

    let selected = match offset {
        4 | 8 | 11 | 14 | 22 | 34 => offset.wrapping_add(rng.uniform(1, 2)),
        5 | 9 | 12 | 15 | 23 | 35 => offset.wrapping_sub(1).wrapping_add(2 * rng.uniform(0, 1)),
        6 | 10 | 13 | 16 | 24 | 36 => offset.wrapping_sub(2).wrapping_add(rng.uniform(0, 1)),
        28 => 29,
        29 => 28,
        _ => return tile,
    };
    cliff_base.wrapping_add(selected)
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::shore::TileBlock;


    #[test]
    fn a_cliff_without_its_template_block_keeps_its_tile() {
        struct NoBlocks;
        impl TileBlocks for NoBlocks {
            fn block(&self, _tile: i32) -> Option<&TileBlock> {
                None
            }
        }
        const CLIFF_BASE: i32 = 100;

        let tile = CLIFF_BASE + 28;
        let mut grid = RmgGrid::new(16, 4, 8);
        let mut scratch = RmgScratch::new(16, 4, 8);
        for ((x, y), sub_tile) in [((3, 3), 1), ((4, 3), 0)] {
            let cell = grid.get_mut(x, y).unwrap();
            cell.tile = tile;
            cell.sub_tile = sub_tile;
        }
        run(
            &mut grid,
            &mut scratch,
            &NoBlocks,
            &mut RmgRng::new(1),
            CLIFF_BASE,
        );
        assert_eq!(grid.get(3, 3).unwrap().tile, tile);
        assert_eq!(grid.get(4, 3).unwrap().tile, tile);
    }
}
