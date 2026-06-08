use crate::map::playfield::PlayfieldBounds;
use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;

use super::connector::RampShape;
use super::ramp::{RAMP_STEPS, ramp_record, ramp_tile, rect_is_carveable};
use super::shore::TileBlocks;

pub struct CarveCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a mut RmgScratch,
    pub ids: &'a TileIds,
    pub blocks: &'a dyn TileBlocks,
    pub rng: &'a mut RmgRng,
    pub playfield: &'a PlayfieldBounds,

    pub ares: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct CarveRegions {
    pub region: i32,
    pub level: u8,
    pub lower_region: i32,
    pub lower_level: u8,
}

const RUN_CLEARANCE: i32 = 5;

const FLAT_RUN_DEPTH: i32 = 4;

const FLAT_RUN_SLOPE: u8 = 4;
const FLAT_RUN_TILE_OFFSET: i32 = 3;

pub(crate) fn stamp_iso_block(
    grid: &mut RmgGrid,
    scratch: &mut RmgScratch,
    blocks: &dyn TileBlocks,
    tile: i32,
    origin: (i32, i32),
    scratch_id: i32,
    level_base: Option<u8>,
) {
    let Some(block) = blocks.block(tile) else {

        return;
    };
    let block = block.clone();
    for row in 0..block.height {
        for col in 0..block.width {
            let (x, y) = (origin.0 + col, origin.1 + row);
            if !scratch.in_diamond(x, y) {
                continue;
            }
            let index = (block.width * row + col) as usize;
            let Some(sub) = block.subtiles.get(index).copied().flatten() else {
                continue;
            };
            let cell = grid.cell_native_mut(x, y);
            cell.sub_tile = index as u8;
            cell.tile = tile;
            if let Some(base) = level_base {
                cell.level = sub.height.wrapping_add(base).wrapping_sub(4);
            }
            cell.slope = sub.slope;
            scratch.get_mut(x, y).region = scratch_id;
        }
    }
}

fn fill(ctx: &mut CarveCtx<'_>, xs: (i32, i32), ys: (i32, i32), region: i32, level: u8) {
    for y in ys.0..ys.1 {
        for x in xs.0..xs.1 {
            if !ctx.scratch.in_diamond(x, y) {
                continue;
            }
            ctx.scratch.get_mut(x, y).region = region;
            ctx.grid.cell_native_mut(x, y).level = level;
        }
    }
}

pub fn carve_straight_ramp_clear_south(
    ctx: &mut CarveCtx<'_>,
    regions: CarveRegions,
    a: (i32, i32),
    b: (i32, i32),
) -> bool {
    let (min_y, max_y) = (a.1.min(b.1), a.1.max(b.1));
    let rect = (a.0 - 5, min_y - 3, (b.0 - a.0) + 9, (max_y - min_y) + 11);
    if !rect_is_carveable(
        ctx.grid,
        ctx.scratch,
        ctx.ids,
        ctx.playfield,
        rect,
        regions.region,
        regions.lower_region,
    ) {
        return false;
    }

    let dy = b.1 - a.1;
    let run = dy.abs();

    if (b.0 - a.0) - RUN_CLEARANCE < run {
        return false;
    }

    let half = ((b.0 - a.0) + 1) / 2 + 3;
    let (rx, ry, _, rh) = rect;
    let bottom = ry + rh + 2;

    fill(
        ctx,
        (rx, rx + 2 + half),
        (a.1 + 1, bottom),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (b.0 - half + 3, b.0 + 5),
        (b.1 + 1, bottom),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (rx + 4, rx + 2 + half),
        (ry + 2, a.1 + 1),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (b.0 - half + 2, b.0 + 1),
        (ry + 2, b.1 + 1),
        regions.region,
        regions.level,
    );

    let end_base = ctx.ids.slope_set_pieces;
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base,
        a,
        regions.lower_region,
        Some(regions.level),
    );
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 1,
        (b.0 - 2, b.1),
        regions.lower_region,
        Some(regions.level),
    );

    let record = ramp_record(RampShape::ClearSouth);
    let mut shift = (0i32, 0i32);

    if dy != 0 {

        let coin = super::connector::jitter(ctx.rng);
        let ascending = dy > 0;
        let y_adjust = if dy >= 0 { 0 } else { -1 };
        let mut x_slide = 0;
        if coin == 1 {
            shift = (run, dy);
        } else {
            x_slide = (b.0 - run - a.0) - RUN_CLEARANCE;
        }
        let slopes = record.slopes(dy);

        for i in 0..run {

            let lift = if ascending { i } else { -i };
            for k in 0..RAMP_STEPS as i32 {
                let x = a.0 + 3 + i + x_slide;
                let y = a.1 + k + y_adjust + lift;
                let slope = slopes[k as usize];
                let cell = ctx.grid.cell_native_mut(x, y);
                cell.level = (record.level_steps[k as usize])
                    .wrapping_add(regions.level as i8)
                    .wrapping_sub(4) as u8;
                cell.slope = slope;
                cell.sub_tile = 0;
                cell.tile = ramp_tile(ctx.ids.ramp_base, slope);
            }
        }
    }

    let flat_len = (b.0 - a.0) - run - RUN_CLEARANCE;
    for i in 0..flat_len {
        for k in 0..FLAT_RUN_DEPTH {
            let x = a.0 + 3 + i + shift.0;
            let y = a.1 + k + shift.1;
            if ctx.scratch.in_diamond(x, y) {
                ctx.scratch.get_mut(x, y).region = regions.lower_region;
            }
            let cell = ctx.grid.cell_native_mut(x, y);
            cell.slope = FLAT_RUN_SLOPE;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base + FLAT_RUN_TILE_OFFSET;
            cell.sub_tile = 0;
        }
    }

    true
}

pub fn carve_straight_ramp_clear_east(
    ctx: &mut CarveCtx<'_>,
    regions: CarveRegions,
    a: (i32, i32),
    b: (i32, i32),
) -> bool {
    let (min_x, max_x) = (a.0.min(b.0), a.0.max(b.0));
    let rect = (min_x - 3, b.1 - 4, (max_x - min_x) + 11, (a.1 - b.1) + 9);
    if !rect_is_carveable(
        ctx.grid,
        ctx.scratch,
        ctx.ids,
        ctx.playfield,
        rect,
        regions.region,
        regions.lower_region,
    ) {
        return false;
    }

    let dx = b.0 - a.0;
    let run = dx.abs();
    let length = a.1 - b.1;
    if length - RUN_CLEARANCE < run {
        return false;
    }

    let half = (length + 1) / 2;
    let (rx, ry, _, _) = rect;

    fill(
        ctx,
        (a.0 + 1, a.0 + 8),
        (a.1 - half, a.1 + 5),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (b.0 + 1, b.0 + 8),
        (ry, b.1 + half),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (rx + 2, a.0 + 1),
        (a.1 - half, a.1 + 1),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (rx + 2, b.0 + 1),
        (b.1, b.1 + half),
        regions.region,
        regions.level,
    );

    let end_base = ctx.ids.slope_set_pieces;
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 2,
        (a.0, a.1 - 2),
        regions.lower_region,
        Some(regions.level),
    );
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 3,
        b,
        regions.lower_region,
        Some(regions.level),
    );

    let record = ramp_record(RampShape::ClearEast);
    let mut shift = (0i32, 0i32);

    if dx != 0 {
        let coin = super::connector::jitter(ctx.rng);
        let eastward = dx > 0;
        let x_adjust = if dx >= 0 { 0 } else { -1 };
        let mut y_slide = 0;
        if coin == 1 {
            shift = (dx, -run);
        } else {
            y_slide = -((a.1 - run - b.1) - RUN_CLEARANCE);
        }
        let slopes = record.slopes(dx);

        for i in 0..run {

            let lift = if eastward { i } else { -i };
            for k in 0..RAMP_STEPS as i32 {
                let x = a.0 + k + x_adjust + lift;
                let y = a.1 - 3 - i + y_slide;
                let slope = slopes[k as usize];
                let cell = ctx.grid.cell_native_mut(x, y);
                cell.level = (record.level_steps[k as usize])
                    .wrapping_add(regions.level as i8)
                    .wrapping_sub(4) as u8;
                cell.slope = slope;
                cell.sub_tile = 0;
                cell.tile = ramp_tile(ctx.ids.ramp_base, slope);
            }
        }
    }

    let flat_len = length - run - RUN_CLEARANCE;
    for i in 0..flat_len {
        for k in 0..FLAT_RUN_DEPTH {
            let x = a.0 + k + shift.0;
            let y = a.1 - 3 - i + shift.1;
            if ctx.scratch.in_diamond(x, y) {
                ctx.scratch.get_mut(x, y).region = regions.lower_region;
            }
            let cell = ctx.grid.cell_native_mut(x, y);
            cell.slope = FLAT_RUN_SLOPE - 1;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base + FLAT_RUN_TILE_OFFSET - 1;
            cell.sub_tile = 0;
        }
    }

    true
}

pub fn carve_straight_ramp_clear_north(
    ctx: &mut CarveCtx<'_>,
    regions: CarveRegions,
    a: (i32, i32),
    b: (i32, i32),
) -> bool {
    let (min_y, max_y) = (a.1.min(b.1), a.1.max(b.1));
    let rect = (b.0 - 4, min_y - 7, (a.0 - b.0) + 8, (max_y - min_y) + 11);
    if !rect_is_carveable(
        ctx.grid,
        ctx.scratch,
        ctx.ids,
        ctx.playfield,
        rect,
        regions.region,
        regions.lower_region,
    ) {
        return false;
    }

    let dy = b.1 - a.1;
    let run = dy.abs();
    let length = a.0 - b.0;
    if length - RUN_CLEARANCE < run {
        return false;
    }

    let half = (length + 1) / 2 + 3;
    let (rx, ry, _, rh) = rect;
    let far = ry + rh - 2;

    fill(
        ctx,
        (rx, rx + 2 + half),
        (ry, b.1),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (a.0 - half + 2, a.0 + 5),
        (ry, a.1),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (b.0, b.0 - 2 + half),
        (b.1, far),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (a.0 - half + 2, a.0 + 1),
        (a.1, far),
        regions.region,
        regions.level,
    );

    let end_base = ctx.ids.slope_set_pieces;
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 4,
        (b.0, b.1 - 3),
        regions.lower_region,
        Some(regions.level),
    );
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 5,
        (a.0 - 2, a.1 - 3),
        regions.lower_region,
        Some(regions.level),
    );
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 6,
        (a.0 - 1, a.1 - 1),
        regions.lower_region,
        Some(regions.level),
    );

    let record = ramp_record(RampShape::ClearNorth);
    let mut shift = (0i32, 0i32);

    if dy != 0 {
        let coin = super::connector::jitter(ctx.rng);
        let descending = dy > 0;

        let y_bump = i32::from(dy < 0);
        let mut x_slide = 0;
        if coin == 1 {
            shift = (run, -dy);
        } else {
            x_slide = ((a.0 - run) - b.0) - RUN_CLEARANCE;
        }
        let slopes = record.slopes(dy);

        for i in 0..run {

            let lift = if descending { -i } else { i };
            for k in 0..RAMP_STEPS as i32 {
                let x = b.0 + 3 + i + x_slide;
                let y = b.1 - k + y_bump + lift;
                let slope = slopes[k as usize];
                let cell = ctx.grid.cell_native_mut(x, y);
                cell.level = (record.level_steps[k as usize])
                    .wrapping_add(regions.level as i8)
                    .wrapping_sub(4) as u8;
                cell.slope = slope;
                cell.sub_tile = 0;
                cell.tile = ramp_tile(ctx.ids.ramp_base, slope);
            }
        }
    }

    let flat_len = length - run - RUN_CLEARANCE;
    for i in 0..flat_len {
        for k in 0..FLAT_RUN_DEPTH {
            let x = b.0 + 3 + i + shift.0;
            let y = b.1 - k + shift.1;
            if ctx.scratch.in_diamond(x, y) {
                ctx.scratch.get_mut(x, y).region = regions.lower_region;
            }
            let cell = ctx.grid.cell_native_mut(x, y);
            cell.slope = FLAT_RUN_SLOPE - 2;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base + FLAT_RUN_TILE_OFFSET - 2;
            cell.sub_tile = 0;
        }
    }

    true
}

pub fn carve_straight_ramp_clear_west(
    ctx: &mut CarveCtx<'_>,
    regions: CarveRegions,
    a: (i32, i32),
    b: (i32, i32),
) -> bool {
    let (min_x, max_x) = (a.0.min(b.0), a.0.max(b.0));
    let rect = (min_x - 7, a.1 - 4, (max_x - min_x) + 11, (b.1 - a.1) + 9);
    if !rect_is_carveable(
        ctx.grid,
        ctx.scratch,
        ctx.ids,
        ctx.playfield,
        rect,
        regions.region,
        regions.lower_region,
    ) {
        return false;
    }

    let dx = b.0 - a.0;
    let run = dx.abs();
    let length = b.1 - a.1;
    if length - RUN_CLEARANCE < run {
        return false;
    }

    let half = (length + 1) / 2;
    let (rx, ry, rw, _) = rect;
    let far = rx + rw - 1;
    let south_start = b.1 - half + 1;

    fill(
        ctx,
        (rx, a.0),
        (ry, ry + half + 4),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (rx, b.0),
        (south_start, b.1 + 5),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (a.0, far),
        (a.1, a.1 + half + 1),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (b.0, far),
        (south_start, b.1 + 1),
        regions.region,
        regions.level,
    );

    let end_base = ctx.ids.slope_set_pieces;
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 7,
        (a.0 - 3, a.1),
        regions.lower_region,
        Some(regions.level),
    );
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 8,
        (b.0 - 3, b.1 - 2),
        regions.lower_region,
        Some(regions.level),
    );
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 9,
        (b.0 - 1, b.1 - 1),
        regions.lower_region,
        Some(regions.level),
    );

    let record = ramp_record(RampShape::ClearWest);
    let mut shift = (0i32, 0i32);

    if dx != 0 {
        let coin = super::connector::jitter(ctx.rng);
        let eastward = dx > 0;

        let x_bump = i32::from(dx > 0);
        let mut y_slide = 0;
        if coin == 1 {
            shift = (dx, run);
        } else {
            y_slide = ((b.1 - run) - a.1) - RUN_CLEARANCE;
        }
        let slopes = record.slopes(dx);

        for i in 0..run {
            let lift = if eastward { i } else { -i };
            for k in 0..RAMP_STEPS as i32 {

                let x = a.0 - k + x_bump + lift;
                let y = a.1 + 3 + i + y_slide;
                let slope = slopes[k as usize];
                let cell = ctx.grid.cell_native_mut(x, y);
                cell.level = (record.level_steps[k as usize])
                    .wrapping_add(regions.level as i8)
                    .wrapping_sub(4) as u8;
                cell.slope = slope;
                cell.sub_tile = 0;
                cell.tile = ramp_tile(ctx.ids.ramp_base, slope);
            }
        }
    }

    let flat_len = length - run - RUN_CLEARANCE;
    for i in 0..flat_len {
        for k in 0..FLAT_RUN_DEPTH {
            let x = a.0 - k + shift.0;
            let y = a.1 + 3 + i + shift.1;
            if ctx.scratch.in_diamond(x, y) {
                ctx.scratch.get_mut(x, y).region = regions.lower_region;
            }
            let cell = ctx.grid.cell_native_mut(x, y);
            cell.slope = FLAT_RUN_SLOPE - 3;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base;
            cell.sub_tile = 0;
        }
    }

    true
}

pub fn carve_corner_ramp(
    ctx: &mut CarveCtx<'_>,
    regions: CarveRegions,
    a: (i32, i32),
    b: (i32, i32),
) -> bool {
    let span_x = a.0 - b.0;
    let span_y = a.1 - b.1;

    if span_x <= 2 || span_y <= 2 {
        return false;
    }

    let rect = (b.0 - 2, b.1 - 7, span_x + 10, span_y + 10);
    if !rect_is_carveable(
        ctx.grid,
        ctx.scratch,
        ctx.ids,
        ctx.playfield,
        rect,
        regions.region,
        regions.lower_region,
    ) {
        return false;
    }

    let (rx, ry, rw, rh) = rect;

    fill(
        ctx,
        (rx, rx + rw),
        (ry, ry + 7),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (a.0 + 1, a.0 + 8),
        (ry, ry + rh),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (b.0, b.0 + 1),
        (b.1, b.1 + 2),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (a.0 - 1, a.0 + 1),
        (a.1, a.1 + 1),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (b.0 + 1, a.0),
        (b.1 + 1, a.1),
        regions.region,
        regions.level,
    );

    let end_base = ctx.ids.slope_set_pieces;
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 2,
        (a.0, a.1 - 2),
        regions.lower_region,
        Some(regions.level),
    );
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 4,
        (b.0, b.1 - 3),
        regions.lower_region,
        Some(regions.level),
    );

    for k in 0..FLAT_RUN_DEPTH {
        let cell = ctx.grid.cell_native_mut(a.0 + k, b.1 - k);
        cell.slope = 6;
        cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
        cell.tile = ctx.ids.ramp_base + 5;
        cell.sub_tile = 0;
    }
    for k in 0..FLAT_RUN_DEPTH {
        for j in 0..(span_y - 3 + k) {
            let cell = ctx.grid.cell_native_mut(a.0 + k, a.1 - j - 3);
            cell.slope = 3;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base + 2;
            cell.sub_tile = 0;
        }
    }
    for k in 0..FLAT_RUN_DEPTH {
        for j in 0..(span_x - 3 + k) {
            let cell = ctx.grid.cell_native_mut(b.0 + 3 + j, b.1 - k);
            cell.slope = 2;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base + 1;
            cell.sub_tile = 0;
        }
    }

    true
}

pub fn carve_corner_ramp_reflected(
    ctx: &mut CarveCtx<'_>,
    regions: CarveRegions,
    a: (i32, i32),
    b: (i32, i32),
) -> bool {
    let span_x = a.0 - b.0;
    let span_y = b.1 - a.1;
    if span_x <= 2 || span_y <= 2 {
        return false;
    }

    let rect = (b.0 - 7, a.1 - 7, span_x + 10, span_y + 10);
    if !rect_is_carveable(
        ctx.grid,
        ctx.scratch,
        ctx.ids,
        ctx.playfield,
        rect,
        regions.region,
        regions.lower_region,
    ) {
        return false;
    }

    let (rx, ry, rw, rh) = rect;

    fill(
        ctx,
        (rx, rx + rw),
        (ry, ry + 7),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (rx, rx + 7),
        (ry, ry + rh),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (a.0, a.0 + 1),
        (a.1, a.1 + 2),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (b.0, b.0 + 2),
        (b.1, b.1 + 1),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (b.0 + 1, a.0),
        (a.1 + 1, b.1),
        regions.region,
        regions.level,
    );

    let end_base = ctx.ids.slope_set_pieces;
    for (tile, origin) in [
        (end_base + 5, (a.0 - 2, a.1 - 3)),
        (end_base + 6, (a.0 - 1, a.1 - 1)),
        (end_base + 8, (b.0 - 3, b.1 - 2)),
        (end_base + 9, (b.0 - 1, b.1 - 1)),
    ] {
        stamp_iso_block(
            ctx.grid,
            ctx.scratch,
            ctx.blocks,
            tile,
            origin,
            regions.lower_region,
            Some(regions.level),
        );
    }

    for k in 0..FLAT_RUN_DEPTH {
        let cell = ctx.grid.cell_native_mut(b.0 - k, a.1 - k);
        cell.slope = 5;
        cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
        cell.tile = ctx.ids.ramp_base + 4;
        cell.sub_tile = 0;
    }
    for k in 0..FLAT_RUN_DEPTH {
        for j in 0..(span_x - 3 + k) {
            let cell = ctx.grid.cell_native_mut(a.0 - j - 3, a.1 - k);
            cell.slope = 2;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base + 1;
            cell.sub_tile = 0;
        }
    }
    for k in 0..FLAT_RUN_DEPTH {
        for j in 0..(span_y - 3 + k) {
            let cell = ctx.grid.cell_native_mut(b.0 - k, b.1 - j - 3);
            cell.slope = 1;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base;
            cell.sub_tile = 0;
        }
    }

    true
}

pub fn carve_corner_ramp_north_east(
    ctx: &mut CarveCtx<'_>,
    regions: CarveRegions,
    a: (i32, i32),
    b: (i32, i32),
) -> bool {
    let span_x = b.0 - a.0;
    let span_y = b.1 - a.1;
    if span_x <= 2 || span_y <= 2 {
        return false;
    }

    let rect = (a.0 - 7, a.1 - 4, span_x + 10, span_y + 10);
    if !rect_is_carveable(
        ctx.grid,
        ctx.scratch,
        ctx.ids,
        ctx.playfield,
        rect,
        regions.region,
        regions.lower_region,
    ) {
        return false;
    }

    let (rx, ry, rw, rh) = rect;

    fill(
        ctx,
        (rx, rx + 7),
        (ry, ry + rh),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (rx, rx + rw),
        (b.1 + 1, b.1 + 8),
        regions.lower_region,
        regions.lower_level,
    );
    fill(
        ctx,
        (a.0, a.0 + 2),
        (a.1, a.1 + 1),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (b.0, b.0 + 1),
        (b.1 - 1, b.1 + 1),
        regions.region,
        regions.level,
    );
    fill(
        ctx,
        (a.0 + 1, b.0),
        (a.1 + 1, b.1),
        regions.region,
        regions.level,
    );

    let end_base = ctx.ids.slope_set_pieces;
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 7,
        (a.0 - 3, a.1),
        regions.lower_region,
        Some(regions.level),
    );
    stamp_iso_block(
        ctx.grid,
        ctx.scratch,
        ctx.blocks,
        end_base + 1,
        (b.0 - 2, b.1),
        regions.lower_region,
        Some(regions.level),
    );

    for k in 0..FLAT_RUN_DEPTH {
        let cell = ctx.grid.cell_native_mut(a.0 - k, b.1 + k);
        cell.slope = 8;
        cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
        cell.tile = ctx.ids.ramp_base + 7;
        cell.sub_tile = 0;
    }
    for k in 0..FLAT_RUN_DEPTH {
        for j in 0..(span_y - 3 + k) {
            let cell = ctx.grid.cell_native_mut(a.0 - k, a.1 + 3 + j);
            cell.slope = 1;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base;
            cell.sub_tile = 0;
        }
    }
    for k in 0..FLAT_RUN_DEPTH {
        for j in 0..(span_x - 3 + k) {
            let cell = ctx.grid.cell_native_mut(b.0 - j - 3, b.1 + k);
            cell.slope = 4;
            cell.level = (regions.level as i8).wrapping_sub(k as i8).wrapping_sub(1) as u8;
            cell.tile = ctx.ids.ramp_base + 3;
            cell.sub_tile = 0;
        }
    }

    true
}

pub fn try_carve_connector_at_cell(
    ctx: &mut CarveCtx<'_>,
    regions: CarveRegions,
    cell: (i32, i32),
    leniency: f32,
) -> bool {
    use super::connector::{E, N, NE, NW, S, SE, SW, W};

    let Some(mask) =
        super::connector::ring_orientation_mask(ctx.scratch, cell, regions.region, leniency)
    else {
        return false;
    };

    if mask == 0xFF {
        return false;
    }

    let (x, y) = cell;

    if mask & (N | E) == (N | E) && mask & (S | SW | W) == 0 {
        let ay = if mask & NW != 0 { y - 4 } else { y - 5 };
        let bx = if mask & SE != 0 { x + 4 } else { x + 5 };
        if carve_corner_ramp_north_east(ctx, regions, (x - 1, ay), (bx, y + 1)) {
            return true;
        }
    }
    if mask & (S | E) == (S | E) && mask & (NE | SW) == 0 {
        let ax = if mask & NE != 0 { x + 4 } else { x + 5 };
        let by = if mask & SW != 0 { y + 4 } else { y + 5 };
        if carve_corner_ramp_reflected(ctx, regions, (ax, y - 1), (x - 1, by)) {
            return true;
        }
    }
    if mask & (S | W) == (S | W) && mask & (N | NE | E) == 0 {
        let ay = if mask & SE != 0 { y + 4 } else { y + 5 };
        let bx = if mask & NW != 0 { x - 6 } else { x - 5 };
        if carve_corner_ramp(ctx, regions, (x + 1, ay), (bx, y - 1)) {
            return true;
        }
    }
    if mask & (N | W) == (N | W) && mask & (E | SE | S) == 0 {

        let ax = if mask & SW != 0 { x - 4 } else { x - 5 };
        let by = if mask & NE != 0 { y - 4 } else { y - 5 };
        if carve_corner_ramp(ctx, regions, (ax, y + 1), (x + 1, by)) {
            return true;
        }
    }
    if mask & (SW | W | NW) == 0 && mask & (N | S) != 0 {
        let (mut ay, mut by) = if mask & N != 0 {
            (y - 3, y + 5)
        } else {
            (y - 4, y + 4)
        };
        if mask & S != 0 {
            ay -= 1;
            by -= 1;
        }
        let ax = x - 1 + super::connector::jitter(ctx.rng);
        let bx = x - 1 + super::connector::jitter(ctx.rng);
        if carve_straight_ramp_clear_west(ctx, regions, (ax, ay), (bx, by)) {
            return true;
        }
    }
    if mask & (NE | E | SE) == 0 && mask & (N | S) != 0 {
        let (mut ay, mut by) = if mask & N != 0 {
            (y + 5, y - 3)
        } else {
            (y + 4, y - 4)
        };
        if mask & S != 0 {
            ay -= 1;
            by -= 1;
        }
        let ax = x + 1 + super::connector::jitter(ctx.rng) - 1;
        let bx = x + 1 + super::connector::jitter(ctx.rng) - 1;
        if carve_straight_ramp_clear_east(ctx, regions, (ax, ay), (bx, by)) {
            return true;
        }
    }
    if mask & (NE | NW | N) == 0 && mask & (E | W) != 0 {
        let (mut ax, mut bx) = if mask & W != 0 {
            (x + 5, x - 3)
        } else {
            (x + 4, x - 4)
        };
        if mask & E != 0 {
            ax -= 1;
            bx -= 1;
        }
        let ay = y - 1 + super::connector::jitter(ctx.rng);
        let by = y - 1 + super::connector::jitter(ctx.rng);
        if carve_straight_ramp_clear_north(ctx, regions, (ax, ay), (bx, by)) {
            return true;
        }
    }
    if mask & (SE | S | SW) == 0 && mask & (E | W) != 0 {
        let (mut ax, mut bx) = if mask & W != 0 {
            (x - 3, x + 5)
        } else {
            (x - 4, x + 4)
        };
        if mask & E != 0 {
            ax -= 1;
            bx -= 1;
        }
        let ay = y + 1 + super::connector::jitter(ctx.rng) - 1;
        let by = y + 1 + super::connector::jitter(ctx.rng) - 1;
        if carve_straight_ramp_clear_south(ctx, regions, (ax, ay), (bx, by)) {
            return true;
        }
    }

    if leniency <= super::connector::FALLBACK_LENIENCY {
        return false;
    }
    if mask & S == 0
        && carve_straight_ramp_clear_south(ctx, regions, (x - 4, y + 1), (x + 4, y + 1))
    {
        return true;
    }
    if mask & E == 0 && carve_straight_ramp_clear_east(ctx, regions, (x + 1, y + 4), (x + 1, y - 4))
    {
        return true;
    }

    if mask & S == 0
        && carve_straight_ramp_clear_north(ctx, regions, (x + 4, y - 1), (x - 4, y - 1))
    {
        return true;
    }
    if mask & W == 0 && carve_straight_ramp_clear_west(ctx, regions, (x - 1, y - 4), (x - 1, y + 4))
    {
        return true;
    }
    false
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock};
    use crate::map::theater::TheaterCliffRanges;
    use std::cell::RefCell;

    const REGION: i32 = 7;
    const REGION_LEVEL: u8 = 8;
    const LOWER: i32 = 3;
    const LOWER_LEVEL: u8 = 4;
    const END_BASE: i32 = 900;

    struct RecordingBlocks {
        block: TileBlock,
        seen: RefCell<Vec<i32>>,
    }

    impl RecordingBlocks {
        fn new() -> Self {
            Self {
                block: TileBlock {
                    width: 1,
                    height: 1,
                    subtiles: vec![Some(SubTile {
                        height: 0,
                        terrain: 0,
                        slope: 0,
                    })],
                },
                seen: RefCell::new(Vec::new()),
            }
        }
    }

    impl TileBlocks for RecordingBlocks {
        fn block(&self, tile: i32) -> Option<&TileBlock> {
            self.seen.borrow_mut().push(tile);
            Some(&self.block)
        }
    }

    fn ids() -> TileIds {
        TileIds {
            clear: 0,
            ramp_base: 200,
            ramp_smooth: 220,
            slope_set_pieces: END_BASE,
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

    fn harness() -> (RmgGrid, RmgScratch) {
        let (dmin, dmax) = (34, 34 + 2 * 42);
        let stride = (34 + 42 + 1) as usize;
        let mut grid = RmgGrid::new(stride, dmin, dmax);
        let mut scratch = RmgScratch::new(stride, dmin, dmax);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let cell = grid.get_mut(x, y).expect("native cell");
            cell.tile = 0;
            cell.level = REGION_LEVEL;
            scratch.get_mut(x, y).region = REGION;
        }
        (grid, scratch)
    }

    fn regions() -> CarveRegions {
        CarveRegions {
            region: REGION,
            level: REGION_LEVEL,
            lower_region: LOWER,
            lower_level: LOWER_LEVEL,
        }
    }

    #[test]
    fn the_fill_rectangles_split_between_the_two_plateaus() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let playfield = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = CarveCtx {
            grid: &mut grid,
            scratch: &mut scratch,
            ids: &ids,
            blocks: &blocks,
            rng: &mut rng,
            playfield: &playfield,
            ares: false,
        };
        assert!(carve_straight_ramp_clear_south(
            &mut ctx,
            regions(),
            (40, 50),
            (52, 50)
        ));

        assert_eq!(ctx.scratch.get(38, 55).region, LOWER, "south id");
        assert_eq!(
            ctx.grid.cell_native(38, 55).level,
            LOWER_LEVEL,
            "south level"
        );

        assert_eq!(ctx.scratch.get(40, 49).region, REGION, "north id");
        assert_eq!(
            ctx.grid.cell_native(40, 49).level,
            REGION_LEVEL,
            "north level"
        );
    }

    #[test]
    fn the_two_end_blocks_are_consecutive_tiles_from_the_ramp_end_base() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let playfield = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = CarveCtx {
            grid: &mut grid,
            scratch: &mut scratch,
            ids: &ids,
            blocks: &blocks,
            rng: &mut rng,
            playfield: &playfield,
            ares: false,
        };
        assert!(carve_straight_ramp_clear_south(
            &mut ctx,
            regions(),
            (40, 50),
            (52, 50)
        ));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE, END_BASE + 1],
            "two stamps, consecutive, in order"
        );
        assert_ne!(END_BASE, ids.ramp_base, "the fixture keeps the bases apart");
    }

    #[test]
    fn a_level_run_takes_no_draw_and_a_sloped_one_takes_exactly_one() {

        for (b, expected_draws) in [((52, 50), 0u32), ((52, 52), 1u32)] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let playfield = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = CarveCtx {
                grid: &mut grid,
                scratch: &mut scratch,
                ids: &ids,
                blocks: &blocks,
                rng: &mut rng,
                playfield: &playfield,
                ares: false,
            };
            assert!(carve_straight_ramp_clear_south(
                &mut ctx,
                regions(),
                (40, 50),
                b
            ));
            let mut probe = RmgRng::new(1);
            for _ in 0..expected_draws {
                probe.next_u32();
            }
            assert_eq!(
                ctx.rng.next_u32(),
                probe.next_u32(),
                "b = {b:?} should take {expected_draws} draw(s)"
            );
        }
    }

    #[test]
    fn both_refusals_write_nothing_and_draw_nothing() {

        for (label, blocker, b) in [
            ("rect not carveable", true, (52, 50)),
            ("run far too short for the rise", false, (47, 58)),
            ("run exactly one past the limit", false, (46, 52)),
        ] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            if blocker {
                grid.get_mut(41, 49).expect("native cell").tile = 500;
            }
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let playfield = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = CarveCtx {
                grid: &mut grid,
                scratch: &mut scratch,
                ids: &ids,
                blocks: &blocks,
                rng: &mut rng,
                playfield: &playfield,
                ares: false,
            };
            assert!(
                !carve_straight_ramp_clear_south(&mut ctx, regions(), (40, 50), b),
                "{label}: must refuse"
            );
            let mut fresh = RmgRng::new(1);
            assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "{label}: no draw");
            assert!(blocks.seen.borrow().is_empty(), "{label}: no stamp");
            assert_eq!(
                ctx.scratch.get(38, 55).region,
                REGION,
                "{label}: no cell claimed"
            );
        }
    }

    #[test]
    fn the_stepped_edge_descends_down_a_column_not_along_a_row() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let playfield = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = CarveCtx {
            grid: &mut grid,
            scratch: &mut scratch,
            ids: &ids,
            blocks: &blocks,
            rng: &mut rng,
            playfield: &playfield,
            ares: false,
        };
        assert!(carve_straight_ramp_clear_south(
            &mut ctx,
            regions(),
            (40, 50),
            (46, 51)
        ));

        let expected = [7u8, 6, 5, 4, 4];
        for (k, want) in expected.iter().enumerate() {
            assert_eq!(
                ctx.grid.cell_native(43, 50 + k as i32).level,
                *want,
                "column cell {k}"
            );
        }

        let slopes = [12u8, 16, 16, 16, 8];
        for (k, slope) in slopes.iter().enumerate() {
            let cell = ctx.grid.cell_native(43, 50 + k as i32);
            assert_eq!(cell.slope, *slope, "slope {k}");
            assert_eq!(cell.tile, 200 + i32::from(*slope) - 1, "tile {k}");
        }
    }

    macro_rules! ctx_over {
        ($grid:ident, $scratch:ident, $ids:ident, $blocks:ident, $rng:ident, $pf:ident) => {
            CarveCtx {
                grid: &mut $grid,
                scratch: &mut $scratch,
                ids: &$ids,
                blocks: &$blocks,
                rng: &mut $rng,
                playfield: &$pf,
                ares: false,
            }
        };
    }

    #[test]
    fn the_north_south_stair_splits_ownership_the_same_way() {
        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_east(
            &mut ctx,
            regions(),
            (45, 52),
            (45, 40)
        ));

        assert_eq!(ctx.scratch.get(51, 54).region, LOWER, "south id");
        assert_eq!(
            ctx.grid.cell_native(51, 54).level,
            LOWER_LEVEL,
            "south level"
        );

        assert_eq!(ctx.scratch.get(44, 51).region, REGION, "upper id");
        assert_eq!(
            ctx.grid.cell_native(44, 51).level,
            REGION_LEVEL,
            "upper level"
        );
    }

    #[test]
    fn the_north_south_stair_uses_the_second_pair_of_end_blocks() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_east(
            &mut ctx,
            regions(),
            (45, 52),
            (45, 40)
        ));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE + 2, END_BASE + 3],
            "the second pair, in order"
        );
    }

    #[test]
    fn the_north_south_stepped_edge_runs_along_a_row_not_down_a_column() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_east(
            &mut ctx,
            regions(),
            (45, 52),
            (46, 46)
        ));
        let expected = [7u8, 6, 5, 4, 4];
        for (k, want) in expected.iter().enumerate() {
            assert_eq!(
                ctx.grid.cell_native(45 + k as i32, 49).level,
                *want,
                "row cell {k}"
            );
        }

        let slopes = [11u8, 15, 15, 15, 7];
        for (k, slope) in slopes.iter().enumerate() {
            let cell = ctx.grid.cell_native(45 + k as i32, 49);
            assert_eq!(cell.slope, *slope, "slope {k}");
            assert_eq!(cell.tile, 200 + i32::from(*slope) - 1, "tile {k}");
        }
    }

    #[test]
    fn the_north_south_stair_draws_once_and_only_when_it_leans() {
        for (b, draws) in [((45, 40), 0u32), ((47, 40), 1u32)] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            assert!(carve_straight_ramp_clear_east(
                &mut ctx,
                regions(),
                (45, 52),
                b
            ));
            let mut probe = RmgRng::new(1);
            for _ in 0..draws {
                probe.next_u32();
            }
            assert_eq!(
                ctx.rng.next_u32(),
                probe.next_u32(),
                "b = {b:?} should take {draws} draw(s)"
            );
        }
    }

    #[test]
    fn the_north_south_refusal_boundary_is_pinned_on_both_sides() {

        let cases = [((46, 46), true), ((47, 46), false)];
        for (b, should_carve) in cases {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            let carved = carve_straight_ramp_clear_east(&mut ctx, regions(), (45, 52), b);
            assert_eq!(carved, should_carve, "b = {b:?}");
            if !carved {
                let mut fresh = RmgRng::new(1);
                assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "refusal took a draw");
                assert!(blocks.seen.borrow().is_empty(), "refusal stamped");
            }
        }
    }

    #[test]
    fn the_north_south_half_span_carries_no_extra_three() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_east(
            &mut ctx,
            regions(),
            (45, 52),
            (47, 45)
        ));
        assert_eq!(ctx.scratch.get(47, 50).region, LOWER, "half-span id");
        assert_eq!(
            ctx.grid.cell_native(47, 50).level,
            LOWER_LEVEL,
            "half-span level"
        );
    }

    #[test]
    fn each_flat_run_stamps_its_own_face_of_the_stair() {

        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);

        let (mut grid, mut scratch) = harness();
        let ids1 = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let mut ctx = ctx_over!(grid, scratch, ids1, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_south(
            &mut ctx,
            regions(),
            (40, 50),
            (52, 50)
        ));
        let cell = ctx.grid.cell_native(45, 51);
        assert_eq!(cell.slope, 4, "east-west flat slope");
        assert_eq!(cell.tile, 203, "east-west flat tile");
        assert_eq!(cell.level, 6, "east-west flat level");

        let (mut grid, mut scratch) = harness();
        let ids2 = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let mut ctx = ctx_over!(grid, scratch, ids2, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_east(
            &mut ctx,
            regions(),
            (45, 52),
            (45, 40)
        ));
        let cell = ctx.grid.cell_native(46, 47);
        assert_eq!(cell.slope, 3, "north-south flat slope");
        assert_eq!(cell.tile, 202, "north-south flat tile");
        assert_eq!(cell.level, 6, "north-south flat level");
    }

    #[test]
    fn the_north_facing_stair_splits_ownership_and_takes_three_end_blocks() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_north(
            &mut ctx,
            regions(),
            (52, 50),
            (40, 50)
        ));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE + 4, END_BASE + 5, END_BASE + 6],
            "three consecutive end blocks"
        );

        assert_eq!(ctx.scratch.get(38, 45).region, LOWER, "far id");
        assert_eq!(ctx.grid.cell_native(38, 45).level, LOWER_LEVEL, "far level");
        assert_eq!(ctx.scratch.get(41, 51).region, REGION, "near id");
        assert_eq!(
            ctx.grid.cell_native(41, 51).level,
            REGION_LEVEL,
            "near level"
        );
    }

    #[test]
    fn the_north_facing_stepped_edge_climbs_northward() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_north(
            &mut ctx,
            regions(),
            (46, 50),
            (40, 51)
        ));

        let expected = [7u8, 6, 5, 4, 4];
        for (k, want) in expected.iter().enumerate() {
            assert_eq!(
                ctx.grid.cell_native(43, 51 - k as i32).level,
                *want,
                "column cell {k}"
            );
        }

        let slopes = [9u8, 13, 13, 13, 5];
        for (k, slope) in slopes.iter().enumerate() {
            let cell = ctx.grid.cell_native(43, 51 - k as i32);
            assert_eq!(cell.slope, *slope, "slope {k}");
            assert_eq!(cell.tile, 200 + i32::from(*slope) - 1, "tile {k}");
        }
    }

    #[test]
    fn the_north_facing_flat_run_lays_the_third_face() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_north(
            &mut ctx,
            regions(),
            (52, 50),
            (40, 50)
        ));
        let cell = ctx.grid.cell_native(45, 49);
        assert_eq!(cell.slope, 2, "north-facing flat slope");
        assert_eq!(cell.tile, 201, "north-facing flat tile");
        assert_eq!(cell.level, 6, "north-facing flat level");
    }

    #[test]
    fn the_north_facing_stair_draws_once_and_refuses_cheaply() {
        for (b, draws) in [((40, 50), 0u32), ((40, 52), 1u32)] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            assert!(carve_straight_ramp_clear_north(
                &mut ctx,
                regions(),
                (52, 50),
                b
            ));
            let mut probe = RmgRng::new(1);
            for _ in 0..draws {
                probe.next_u32();
            }
            assert_eq!(ctx.rng.next_u32(), probe.next_u32(), "b = {b:?}");
        }

        for (b, should_carve) in [((40, 51), true), ((40, 52), false)] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            let carved = carve_straight_ramp_clear_north(&mut ctx, regions(), (46, 50), b);
            assert_eq!(carved, should_carve, "b = {b:?}");
            if !carved {
                let mut fresh = RmgRng::new(1);
                assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "refusal drew");
                assert!(blocks.seen.borrow().is_empty(), "refusal stamped");
            }
        }
    }

    #[test]
    fn a_two_step_northward_lean_pins_both_sign_terms() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_north(
            &mut ctx,
            regions(),
            (47, 50),
            (40, 48)
        ));

        let expected = [7u8, 6, 5, 4, 4];
        for (k, want) in expected.iter().enumerate() {
            assert_eq!(
                ctx.grid.cell_native(43, 49 - k as i32).level,
                *want,
                "first column cell {k}"
            );
        }

        for (k, want) in expected.iter().enumerate() {
            assert_eq!(
                ctx.grid.cell_native(44, 50 - k as i32).level,
                *want,
                "second column cell {k}"
            );
        }

        assert_eq!(ctx.grid.cell_native(43, 49).slope, 10, "descending head");
    }

    #[test]
    fn the_north_facing_half_span_keeps_its_plus_three() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_north(
            &mut ctx,
            regions(),
            (47, 50),
            (40, 48)
        ));
        assert_eq!(ctx.scratch.get(43, 45).region, LOWER, "half-span reach");
    }

    #[test]
    fn the_west_facing_stair_takes_the_last_three_end_blocks() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_west(
            &mut ctx,
            regions(),
            (50, 44),
            (50, 56)
        ));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE + 7, END_BASE + 8, END_BASE + 9],
            "the last three"
        );

        assert_eq!(ctx.scratch.get(44, 45).region, LOWER, "north id");
        assert_eq!(
            ctx.grid.cell_native(44, 45).level,
            LOWER_LEVEL,
            "north level"
        );
        assert_eq!(ctx.scratch.get(52, 46).region, REGION, "east id");
        assert_eq!(
            ctx.grid.cell_native(52, 46).level,
            REGION_LEVEL,
            "east level"
        );
    }

    #[test]
    fn the_west_facing_flat_run_lays_the_base_tile_itself() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_west(
            &mut ctx,
            regions(),
            (50, 44),
            (50, 56)
        ));
        let cell = ctx.grid.cell_native(48, 50);
        assert_eq!(cell.slope, 1, "west-facing flat slope");
        assert_eq!(cell.tile, 200, "west-facing flat tile");
        assert_eq!(cell.level, 5, "west-facing flat level");
    }

    #[test]
    fn the_west_facing_stepped_edge_lays_its_row_westward() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_west(
            &mut ctx,
            regions(),
            (50, 44),
            (51, 50)
        ));
        let expected = [7u8, 6, 5, 4, 4];
        for (k, want) in expected.iter().enumerate() {
            assert_eq!(
                ctx.grid.cell_native(51 - k as i32, 47).level,
                *want,
                "row cell {k}"
            );
        }
        let slopes = [12u8, 16, 16, 16, 8];
        for (k, slope) in slopes.iter().enumerate() {
            let cell = ctx.grid.cell_native(51 - k as i32, 47);
            assert_eq!(cell.slope, *slope, "slope {k}");
            assert_eq!(cell.tile, 200 + i32::from(*slope) - 1, "tile {k}");
        }
    }

    #[test]
    fn a_two_step_westward_lean_pins_the_bump_and_the_lift() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_west(
            &mut ctx,
            regions(),
            (50, 44),
            (48, 51)
        ));

        let expected = [7u8, 6, 5, 4, 4];
        for (k, want) in expected.iter().enumerate() {
            assert_eq!(
                ctx.grid.cell_native(50 - k as i32, 47).level,
                *want,
                "first row cell {k}"
            );
        }

        for (k, want) in expected.iter().enumerate() {
            assert_eq!(
                ctx.grid.cell_native(49 - k as i32, 48).level,
                *want,
                "second row cell {k}"
            );
        }
        assert_eq!(ctx.grid.cell_native(50, 47).slope, 9, "descending head");
    }

    #[test]
    fn the_west_facing_stair_draws_once_and_refuses_cheaply() {
        for (b, draws) in [((50, 56), 0u32), ((52, 56), 1u32)] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            assert!(carve_straight_ramp_clear_west(
                &mut ctx,
                regions(),
                (50, 44),
                b
            ));
            let mut probe = RmgRng::new(1);
            for _ in 0..draws {
                probe.next_u32();
            }
            assert_eq!(ctx.rng.next_u32(), probe.next_u32(), "b = {b:?}");
        }

        for (b, should_carve) in [((51, 50), true), ((52, 50), false)] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            let carved = carve_straight_ramp_clear_west(&mut ctx, regions(), (50, 44), b);
            assert_eq!(carved, should_carve, "b = {b:?}");
            if !carved {
                let mut fresh = RmgRng::new(1);
                assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "refusal drew");
                assert!(blocks.seen.borrow().is_empty(), "refusal stamped");
            }
        }
    }

    #[test]
    fn the_west_facing_half_span_leaves_its_one_row_gap() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_straight_ramp_clear_west(
            &mut ctx,
            regions(),
            (50, 44),
            (50, 56)
        ));
        assert_eq!(
            ctx.scratch.get(44, 50).region,
            REGION,
            "the gap row must stay unclaimed"
        );

        assert_eq!(ctx.scratch.get(44, 49).region, LOWER, "row above");
        assert_eq!(ctx.scratch.get(44, 51).region, LOWER, "row below");
    }

    macro_rules! corner_carve {
        ($ctx:ident, $a:expr, $b:expr) => {
            carve_corner_ramp(&mut $ctx, regions(), $a, $b)
        };
    }

    #[test]
    fn a_corner_carve_takes_no_draw_at_all() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(corner_carve!(ctx, (52, 54), (44, 46)));
        let mut fresh = RmgRng::new(1);
        assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "corner drew");
    }

    #[test]
    fn a_corner_too_tight_on_either_axis_refuses_before_anything_else() {

        for (a, b, label) in [
            ((46, 54), (44, 46), "x span of two"),
            ((52, 48), (44, 46), "y span of two"),
            ((47, 49), (44, 46), "both exactly three -- carves"),
        ] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            let carved = corner_carve!(ctx, a, b);
            let expected = label.contains("carves");
            assert_eq!(carved, expected, "{label}");
            if !carved {
                assert!(blocks.seen.borrow().is_empty(), "{label}: stamped");
                let mut fresh = RmgRng::new(1);
                assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "{label}: drew");
            }
        }
    }

    #[test]
    fn the_corner_end_blocks_reuse_tiles_the_straights_also_use() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(corner_carve!(ctx, (52, 54), (44, 46)));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE + 2, END_BASE + 4],
            "two stamps, not consecutive"
        );
    }

    #[test]
    fn the_corner_fills_split_across_five_rectangles() {
        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);

        scratch.get_mut(48, 50).region = LOWER;
        grid.get_mut(48, 50).expect("native cell").level = LOWER_LEVEL;
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(corner_carve!(ctx, (52, 54), (44, 46)));

        assert_eq!(ctx.scratch.get(43, 41).region, LOWER, "lower id");
        assert_eq!(
            ctx.grid.cell_native(43, 41).level,
            LOWER_LEVEL,
            "lower level"
        );

        assert_eq!(ctx.scratch.get(48, 50).region, REGION, "interior id");
        assert_eq!(
            ctx.grid.cell_native(48, 50).level,
            REGION_LEVEL,
            "interior level"
        );
    }

    #[test]
    fn the_three_corner_tails_lay_three_different_faces() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(corner_carve!(ctx, (52, 54), (44, 46)));

        let d = ctx.grid.cell_native(53, 45);
        assert_eq!((d.slope, d.tile, d.level), (6, 205, 6), "diagonal");

        let v = ctx.grid.cell_native(52, 51);
        assert_eq!((v.slope, v.tile, v.level), (3, 202, 7), "along-Y approach");

        let h = ctx.grid.cell_native(48, 46);
        assert_eq!((h.slope, h.tile, h.level), (2, 201, 7), "along-X approach");
    }

    #[test]
    fn the_corner_approaches_grow_one_cell_per_step() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(corner_carve!(ctx, (52, 54), (44, 46)));

        assert_eq!(
            ctx.grid.cell_native(52, 45).slope,
            2,
            "depth 1 reaches one further"
        );
        assert_ne!(
            ctx.grid.cell_native(52, 46).slope,
            2,
            "depth 0 stops short of it"
        );

        assert_eq!(
            ctx.grid.cell_native(53, 46).slope,
            3,
            "along-Y depth 1 reaches one further"
        );
    }

    #[test]
    fn the_reflected_corner_takes_four_end_blocks() {
        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_corner_ramp_reflected(
            &mut ctx,
            regions(),
            (52, 46),
            (44, 54)
        ));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE + 5, END_BASE + 6, END_BASE + 8, END_BASE + 9],
            "four stamps, with a gap at +7"
        );
        let mut fresh = RmgRng::new(1);
        assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "corners never draw");
    }

    #[test]
    fn the_reflected_corner_guards_read_the_other_way_round() {

        for (a, b, expected) in [
            ((52, 46), (44, 54), true),
            ((46, 46), (44, 54), false),
            ((52, 52), (44, 54), false),
        ] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            let carved = carve_corner_ramp_reflected(&mut ctx, regions(), a, b);
            assert_eq!(carved, expected, "a = {a:?}, b = {b:?}");
            if !carved {
                assert!(blocks.seen.borrow().is_empty(), "refusal stamped");
            }
        }
    }

    #[test]
    fn the_reflected_corner_fills_five_rectangles() {
        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);

        scratch.get_mut(48, 50).region = LOWER;
        grid.get_mut(48, 50).expect("native cell").level = LOWER_LEVEL;
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_corner_ramp_reflected(
            &mut ctx,
            regions(),
            (52, 46),
            (44, 54)
        ));
        assert_eq!(ctx.scratch.get(50, 40).region, LOWER, "outer lower id");
        assert_eq!(
            ctx.grid.cell_native(50, 40).level,
            LOWER_LEVEL,
            "outer level"
        );
        assert_eq!(ctx.scratch.get(48, 50).region, REGION, "interior id");
        assert_eq!(
            ctx.grid.cell_native(48, 50).level,
            REGION_LEVEL,
            "interior level"
        );
    }

    #[test]
    fn the_reflected_corner_lays_the_faces_one_lower() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_corner_ramp_reflected(
            &mut ctx,
            regions(),
            (52, 46),
            (44, 54)
        ));
        let d = ctx.grid.cell_native(43, 45);
        assert_eq!((d.slope, d.tile, d.level), (5, 204, 6), "diagonal");
        let h = ctx.grid.cell_native(49, 46);
        assert_eq!((h.slope, h.tile, h.level), (2, 201, 7), "along-X approach");
        let v = ctx.grid.cell_native(44, 51);
        assert_eq!((v.slope, v.tile, v.level), (1, 200, 7), "along-Y approach");
    }

    #[test]
    fn the_reflected_corner_approaches_both_grow() {
        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_corner_ramp_reflected(
            &mut ctx,
            regions(),
            (52, 46),
            (44, 54)
        ));

        assert_eq!(ctx.grid.cell_native(44, 45).slope, 2, "along-X depth 1");

        assert_eq!(ctx.grid.cell_native(43, 45).slope, 5, "diagonal survives");
        assert_eq!(ctx.grid.cell_native(43, 46).slope, 1, "along-Y depth 1");
    }

    #[test]
    fn the_north_east_corner_spans_read_from_the_inner_endpoint() {

        for (a, b, expected) in [
            ((44, 46), (52, 54), true),
            ((44, 46), (46, 54), false),
            ((44, 46), (52, 48), false),
        ] {
            let (mut grid, mut scratch) = harness();
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            let carved = carve_corner_ramp_north_east(&mut ctx, regions(), a, b);
            assert_eq!(carved, expected, "a = {a:?}, b = {b:?}");
            if !carved {
                assert!(blocks.seen.borrow().is_empty(), "refusal stamped");
            }
        }
    }

    #[test]
    fn the_north_east_corner_takes_a_pair_no_one_else_uses() {
        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_corner_ramp_north_east(
            &mut ctx,
            regions(),
            (44, 46),
            (52, 54)
        ));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE + 7, END_BASE + 1],
            "descending, not ascending"
        );
        let mut fresh = RmgRng::new(1);
        assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "corners never draw");
    }

    #[test]
    fn the_north_east_corner_lays_a_third_distinct_face_set() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        scratch.get_mut(48, 50).region = LOWER;
        grid.get_mut(48, 50).expect("native cell").level = LOWER_LEVEL;
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_corner_ramp_north_east(
            &mut ctx,
            regions(),
            (44, 46),
            (52, 54)
        ));
        let d = ctx.grid.cell_native(43, 55);
        assert_eq!((d.slope, d.tile, d.level), (8, 207, 6), "diagonal");
        let v = ctx.grid.cell_native(44, 49);
        assert_eq!((v.slope, v.tile, v.level), (1, 200, 7), "along-Y approach");
        let h = ctx.grid.cell_native(49, 54);
        assert_eq!((h.slope, h.tile, h.level), (4, 203, 7), "along-X approach");

        assert_eq!(ctx.scratch.get(38, 44).region, LOWER, "outer lower");
        assert_eq!(ctx.scratch.get(48, 50).region, REGION, "interior");
        assert_eq!(
            ctx.grid.cell_native(48, 50).level,
            REGION_LEVEL,
            "interior level"
        );
    }

    #[test]
    fn the_north_east_diagonal_runs_south_west() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(carve_corner_ramp_north_east(
            &mut ctx,
            regions(),
            (44, 46),
            (52, 54)
        ));
        for k in 0..4i32 {
            let cell = ctx.grid.cell_native(44 - k, 54 + k);
            assert_eq!(cell.slope, 8, "diagonal step {k}");
        }

        assert_eq!(ctx.grid.cell_native(43, 54).slope, 1, "along-Y depth 1");

        assert_eq!(ctx.grid.cell_native(44, 55).slope, 4, "along-X depth 1");
    }

    #[test]
    fn a_refused_shape_falls_through_and_still_spends_its_draws() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);

        for slot in scratch.cells_mut() {
            slot.region = -1;
        }

        for (x, y) in [(38, 48), (38, 43)] {
            for row in 0..5 {
                for col in 0..5 {
                    scratch.get_mut(x + col, y + row).region = REGION;
                }
            }
        }

        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            grid.get_mut(x, y).expect("native cell").tile = 500;
        }

        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(
            !try_carve_connector_at_cell(&mut ctx, regions(), (40, 50), 0.0),
            "unusable ground carves nothing"
        );

        let mut probe = RmgRng::new(1);
        for _ in 0..4 {
            probe.next_u32();
        }
        assert_eq!(
            ctx.rng.next_u32(),
            probe.next_u32(),
            "both north-south shapes were tried, two draws each"
        );
    }

    fn ring_with_windows(scratch: &mut RmgScratch, cell: (i32, i32), offsets: &[(i32, i32)]) {
        for slot in scratch.cells_mut() {
            slot.region = LOWER;
        }
        for &(dx, dy) in [(0, 0)].iter().chain(offsets) {
            let (x0, y0) = (cell.0 - 2 + 5 * dx, cell.1 - 2 + 5 * dy);
            for y in y0..y0 + 5 {
                for x in x0..x0 + 5 {
                    scratch.get_mut(x, y).region = REGION;
                }
            }
        }
    }

    #[test]
    fn an_interior_cell_gets_no_ramp_and_spends_nothing() {

        let (mut grid, mut scratch) = harness();
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(!try_carve_connector_at_cell(
            &mut ctx,
            regions(),
            (40, 50),
            0.0
        ));
        assert!(blocks.seen.borrow().is_empty(), "stamped");
        let mut fresh = RmgRng::new(1);
        assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "drew");
    }

    #[test]
    fn a_corner_guard_is_tried_before_the_straights_and_draws_nothing() {

        use super::super::connector::{E, N, ring_orientation_mask};
        let cell = (45, 51);
        let (mut grid, mut scratch) = harness();
        ring_with_windows(&mut scratch, cell, &[(0, -1), (1, 0)]);
        assert_eq!(
            ring_orientation_mask(&scratch, cell, REGION, 0.0),
            Some(N | E)
        );
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(try_carve_connector_at_cell(&mut ctx, regions(), cell, 0.0));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE + 7, END_BASE + 1],
            "the north-east corner's pair"
        );
        let mut fresh = RmgRng::new(1);
        assert_eq!(ctx.rng.next_u32(), fresh.next_u32(), "the corner drew");
    }

    #[test]
    fn the_fallbacks_open_at_attempt_fifty_one() {

        use super::super::connector::{leniency, ring_orientation_mask};
        let cell = (51, 50);
        for (attempt, carves) in [(50, false), (51, true)] {
            let leniency = leniency(attempt);
            let (mut grid, mut scratch) = harness();
            ring_with_windows(&mut scratch, cell, &[]);
            assert_eq!(
                ring_orientation_mask(&scratch, cell, REGION, leniency),
                Some(0)
            );
            let ids = ids();
            let blocks = RecordingBlocks::new();
            let mut rng = RmgRng::new(1);
            let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
            let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
            assert_eq!(
                try_carve_connector_at_cell(&mut ctx, regions(), cell, leniency),
                carves,
                "attempt {attempt}"
            );
            let expected: &[i32] = if carves {
                &[END_BASE, END_BASE + 1]
            } else {
                &[]
            };
            assert_eq!(
                blocks.seen.borrow().as_slice(),
                expected,
                "attempt {attempt}"
            );
        }
    }

    #[test]
    fn the_first_and_third_fallbacks_share_the_south_guard() {

        use super::super::connector::{E, NE, S, SE, SW, leniency, ring_orientation_mask};
        let cell = (51, 50);
        let leniency = leniency(51);
        let (mut grid, mut scratch) = harness();
        ring_with_windows(
            &mut scratch,
            cell,
            &[(0, 1), (-1, 1), (1, 1), (1, 0), (1, -1)],
        );
        assert_eq!(
            ring_orientation_mask(&scratch, cell, REGION, leniency),
            Some(S | SW | SE | E | NE)
        );
        let ids = ids();
        let blocks = RecordingBlocks::new();
        let mut rng = RmgRng::new(1);
        let pf = PlayfieldBounds::from_normalized_local_size(34, 0, 0, 34, 42);
        let mut ctx = ctx_over!(grid, scratch, ids, blocks, rng, pf);
        assert!(try_carve_connector_at_cell(
            &mut ctx,
            regions(),
            cell,
            leniency
        ));
        assert_eq!(
            blocks.seen.borrow().as_slice(),
            &[END_BASE + 7, END_BASE + 8, END_BASE + 9],
            "the west-clear straight's blocks"
        );
    }
}
