use crate::map::playfield::PlayfieldBounds;
use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;

use super::connector::RampShape;

pub const RAMP_STEPS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RampRecord {
    pub level_steps: [i8; RAMP_STEPS],
    pub slope_descending: [u8; RAMP_STEPS],
    pub slope_ascending: [u8; RAMP_STEPS],
}

impl RampRecord {

    pub fn slopes(&self, delta: i32) -> &[u8; RAMP_STEPS] {
        if delta > 0 {
            &self.slope_ascending
        } else {
            &self.slope_descending
        }
    }
}

const LEVEL_STAIR: [i8; RAMP_STEPS] = [3, 2, 1, 0, 0];

const RAMP_RECORDS: [RampRecord; 4] = [

    RampRecord {
        level_steps: LEVEL_STAIR,
        slope_descending: [11, 15, 15, 15, 7],
        slope_ascending: [12, 16, 16, 16, 8],
    },

    RampRecord {
        level_steps: LEVEL_STAIR,
        slope_descending: [10, 14, 14, 14, 6],
        slope_ascending: [11, 15, 15, 15, 7],
    },

    RampRecord {
        level_steps: LEVEL_STAIR,
        slope_descending: [10, 14, 14, 14, 6],
        slope_ascending: [9, 13, 13, 13, 5],
    },

    RampRecord {
        level_steps: LEVEL_STAIR,
        slope_descending: [9, 13, 13, 13, 5],
        slope_ascending: [12, 16, 16, 16, 8],
    },
];

pub fn ramp_record(shape: RampShape) -> &'static RampRecord {
    let index = match shape {
        RampShape::ClearSouth => 0,
        RampShape::ClearEast => 1,
        RampShape::ClearNorth => 2,
        RampShape::ClearWest => 3,
    };
    &RAMP_RECORDS[index]
}

pub fn ramp_tile(ramp_base: i32, slope: u8) -> i32 {
    ramp_base + i32::from(slope) - 1
}

pub fn rect_is_carveable(
    grid: &mut RmgGrid,
    scratch: &RmgScratch,
    ids: &TileIds,
    playfield: &PlayfieldBounds,
    rect: (i32, i32, i32, i32),
    region: i32,
    lower_region: i32,
) -> bool {
    let (rx, ry, w, h) = rect;
    let corners = [
        (rx, ry),
        (rx + w - 1, ry),
        (rx, ry + h - 1),
        (rx + w - 1, ry + h - 1),
    ];

    for &(x, y) in &corners {
        let Ok(cx) = u16::try_from(x) else {
            return false;
        };
        let Ok(cy) = u16::try_from(y) else {
            return false;
        };
        let Some(cell) = grid.get(x, y) else {
            return false;
        };
        if !playfield.contains_height_aware_packed(
            i32::from(cx),
            i32::from(cy),
            cell.level as i8,
            cell.slope,
        ) {
            return false;
        }
    }

    for row in 0..h {
        for col in 0..w {
            let (x, y) = (rx + col, ry + row);
            let owner = scratch.get(x, y).region;
            if owner != region && owner != lower_region {
                return false;
            }
            if !ids.is_clear(grid.cell_native(x, y).tile) {
                return false;
            }
        }
    }
    true
}
