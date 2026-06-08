#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum NativeCellIdentity {
    Real(usize),
    Dummy,
}

pub const CELL_ROW_STRIDE: i64 = 512;

pub const MAX_CELL_SIDE: u16 = 1024;
pub const MAX_CELL_INDEX: i64 = CELL_ROW_STRIDE * CELL_ROW_STRIDE - 1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CellGrid {
    #[default]
    Retail,
    Extended,
}

impl CellGrid {
    pub const fn for_map_size(width: i32, height: i32) -> Self {
        if width as i64 + height as i64 > CELL_ROW_STRIDE {
            Self::Extended
        } else {
            Self::Retail
        }
    }

    pub const fn for_extent(width: u16, height: u16) -> Self {
        if width > CELL_ROW_STRIDE as u16 || height > CELL_ROW_STRIDE as u16 {
            Self::Extended
        } else {
            Self::Retail
        }
    }

    pub const fn shift(self) -> u32 {
        match self {
            Self::Retail => 9,
            Self::Extended => 10,
        }
    }

    pub const fn side(self) -> u16 {
        1u16 << self.shift()
    }

    pub const fn is_extended(self) -> bool {
        matches!(self, Self::Extended)
    }

    pub fn linear_index(self, x: i32, y: i32) -> Option<i64> {
        let (x, y) = packed_cell_coord(x, y);
        let side = i64::from(self.side());
        let index = (i64::from(y) << self.shift()) + i64::from(x);
        (0..side * side).contains(&index).then_some(index)
    }

    pub fn coord_from_index(self, index: i64) -> Option<(u16, u16)> {
        let shift = self.shift();
        let side = 1i64 << shift;
        (0..side * side)
            .contains(&index)
            .then_some(((index & (side - 1)) as u16, (index >> shift) as u16))
    }

    pub fn canonical_coord(self, x: i32, y: i32) -> Option<(u16, u16)> {
        self.linear_index(x, y)
            .and_then(|index| self.coord_from_index(index))
    }
}

pub(crate) const fn packed_cell_coord(x: i32, y: i32) -> (i32, i32) {
    (x as i16 as i32, y as i16 as i32)
}

pub fn cell_linear_index(x: i32, y: i32) -> Option<i64> {
    CellGrid::Retail.linear_index(x, y)
}

pub(crate) fn canonical_cell_coord(x: i32, y: i32) -> Option<(u16, u16)> {
    CellGrid::Retail.canonical_coord(x, y)
}

pub(crate) fn square_rings_covering_rect(
    (x, y): (i32, i32),
    [left, top, width, height]: [i32; 4],
) -> i32 {
    if width <= 0 || height <= 0 {
        return 0;
    }
    let dx = (x - left).abs().max((left + width - 1 - x).abs());
    let dy = (y - top).abs().max((top + height - 1 - y).abs());
    dx.max(dy) + 1
}

pub(crate) fn square_ring_cells(center: (i32, i32), r: i32) -> impl Iterator<Item = (i32, i32)> {
    let (x, y) = center;
    let rows = (-r..=r).flat_map(move |d| [(x + d, y - r), (x + d, y + r)]);
    let columns = (1 - r..r).flat_map(move |e| [(x - r, y + e), (x + r, y + e)]);
    rows.chain(columns)
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn large_map_addressing_is_map_owned_and_preserves_retail_aliases() {
        let retail = CellGrid::for_map_size(128, 128);
        let large = CellGrid::for_map_size(500, 500);
        assert_eq!(retail.canonical_coord(512, 0), Some((0, 1)));
        assert_eq!(large.canonical_coord(512, 0), Some((512, 0)));
        assert_eq!(retail.canonical_coord(512, 0), Some((0, 1)));
        assert_eq!(CellGrid::for_extent(256, 256), retail);
        assert_eq!(CellGrid::for_extent(1000, 1000), large);
        assert_eq!(cell_linear_index(0xffff, 1), Some(511));
    }
}
