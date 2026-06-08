use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;

pub fn corners_in_diamond(scratch: &RmgScratch, rect: (i32, i32, i32, i32)) -> bool {
    let (rx, ry, w, h) = rect;
    [
        (rx, ry),
        (rx + w - 1, ry),
        (rx, ry + h - 1),
        (rx + w - 1, ry + h - 1),
    ]
    .iter()
    .all(|&(x, y)| scratch.in_diamond(x, y))
}

pub fn tile_is_placeable(ids: &TileIds, tile: i32) -> bool {
    tile_is_admitted(ids, tile, false, false)
}

fn tile_is_admitted(ids: &TileIds, tile: i32, roads: bool, road_ends: bool) -> bool {
    if ids.is_paved_road(tile) {
        return roads;
    }
    if ids.is_paved_road_end(tile) {
        return road_ends;
    }
    ids.is_clear(tile) || ids.is_misc_pave(tile) || ids.is_pave(tile)
}

pub fn area_is_paved_clear(
    grid: &RmgGrid,
    scratch: &RmgScratch,
    ids: &TileIds,
    rect: (i32, i32, i32, i32),
) -> bool {
    area_admits_paving(grid, scratch, ids, rect, false, false)
}

pub fn area_admits_paving(
    grid: &RmgGrid,
    scratch: &RmgScratch,
    ids: &TileIds,
    rect: (i32, i32, i32, i32),
    roads: bool,
    road_ends: bool,
) -> bool {
    let (rx, ry, w, h) = rect;

    if !corners_in_diamond(scratch, rect) {
        return false;
    }

    for y in ry..(ry + h) {
        for x in rx..(rx + w) {

            let Some(cell) = grid.get(x, y) else {
                return false;
            };
            if !tile_is_admitted(ids, cell.tile, roads, road_ends) {
                return false;
            }
        }
    }
    true
}
