use crate::map::cell_index::packed_cell_coord;
use crate::map::map_file::MapHeader;
use crate::map::resolved_terrain::NativeAllocatedCellCursor;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlayfieldBounds {

    pub base: i32,

    pub off_fc: i32,

    pub off_100: i32,

    pub off_104: i32,

    pub off_108: i32,
}

impl PlayfieldBounds {

    pub fn from_map_header(header: &MapHeader) -> Self {
        Self::from_raw_local_size(
            header.width as i32,
            header.height as i32,
            [
                header.local_left as i32,
                header.local_top as i32,
                header.local_width as i32,
                header.local_height as i32,
            ],
        )
    }

    pub(crate) fn from_raw_local_size(
        size_width: i32,
        size_height: i32,
        raw_local_size: [i32; 4],
    ) -> Self {
        let [clipped_left, clipped_top, clipped_width, clipped_height] =
            crate::util::rect::clip_rect([0, 0, size_width, size_height], raw_local_size);

        let left = clipped_left.max(2);
        let top = clipped_top.max(2);
        let width_cap = size_width.wrapping_sub(left).wrapping_sub(2);
        let height_cap = size_height.wrapping_sub(top).wrapping_sub(6);

        Self {
            base: size_width,
            off_fc: left,
            off_100: top,
            off_104: clipped_width.min(width_cap),
            off_108: clipped_height.min(height_cap),
        }
    }

    pub const fn from_normalized_local_size(
        map_width: i32,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
    ) -> Self {
        Self {
            base: map_width,
            off_fc: left,
            off_100: top,
            off_104: width,
            off_108: height,
        }
    }

    pub const fn contains_geometry_packed(self, x: i32, y: i32) -> bool {
        let (x, y) = packed_cell_coord(x, y);
        self.contains_with_height(x, y, 0)
    }

    pub const fn contains_height_aware_packed(self, x: i32, y: i32, level: i8, slope: u8) -> bool {
        let (x, y) = packed_cell_coord(x, y);
        let height = self.slope_adjusted_height(x.wrapping_add(y), level, slope);
        self.contains_with_height(x, y, height)
    }

    pub(crate) const fn slope_adjusted_height(self, sum: i32, level: i8, slope: u8) -> i32 {
        let mut height = level as i32;
        let slope_threshold = self
            .base
            .wrapping_add(4)
            .wrapping_add(self.off_100.wrapping_mul(2))
            .wrapping_add(height);
        if slope != 0 && sum < slope_threshold {
            height = height.wrapping_add(1);
        }
        height
    }

    const fn contains_with_height(self, x: i32, y: i32, height: i32) -> bool {
        let sum = x.wrapping_add(y);
        let difference = x.wrapping_sub(y);
        let low = self
            .base
            .wrapping_add(self.off_100.wrapping_mul(2))
            .wrapping_add(height);
        let high = self
            .base
            .wrapping_add(2)
            .wrapping_add(self.off_108.wrapping_add(self.off_100).wrapping_mul(2))
            .wrapping_add(height);
        let right = self
            .off_104
            .wrapping_add(self.off_fc)
            .wrapping_mul(2)
            .wrapping_sub(self.base);
        let left = self.base.wrapping_sub(self.off_fc.wrapping_mul(2));

        low < sum && sum <= high && difference < right && difference.wrapping_neg() < left
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SizeDiamond {
    near: i32,
    far: i32,
}

impl SizeDiamond {
    pub(super) const fn from_size(width: i32, height: i32) -> Self {
        Self {
            near: width,
            far: width.wrapping_add(height.wrapping_mul(2)),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) const fn from_bounds(near: i32, far: i32) -> Self {
        Self { near, far }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) const fn bounds(self) -> (i32, i32) {
        (self.near, self.far)
    }

    pub(super) const fn contains(self, x: i32, y: i32) -> bool {
        let sum = x + y;
        self.near < sum && x - y < self.near && y - x < self.near && sum <= self.far
    }

    pub(super) fn allocated_cells(self) -> AllocatedCellWalk {
        AllocatedCellWalk {
            cursor: NativeAllocatedCellCursor::reset(self.near),
            diamond: self,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AllocatedCellWalk {
    cursor: NativeAllocatedCellCursor,
    diamond: SizeDiamond,
}

impl Iterator for AllocatedCellWalk {
    type Item = (i32, i32);

    fn next(&mut self) -> Option<(i32, i32)> {
        let (x, y) = self.cursor.take_coord(self.diamond.near);
        self.diamond.contains(x, y).then_some((x, y))
    }
}

pub const fn size_diamond_contains(width: i32, height: i32, cell: (i16, i16)) -> bool {
    SizeDiamond::from_size(width, height).contains(cell.0 as i32, cell.1 as i32)
}

pub(crate) const fn cell_to_local_packed(bounds: PlayfieldBounds, cell: (i16, i16)) -> (i16, i16) {
    let x = cell.0 as i32;
    let y = cell.1 as i32;
    let half = x.wrapping_sub(y).wrapping_add(bounds.base & 1) >> 1;
    let local_x = (half as i16)
        .wrapping_add((bounds.base / 2) as i16)
        .wrapping_sub(bounds.off_fc as i16);
    let local_y = cell
        .1
        .wrapping_sub(bounds.base as i16)
        .wrapping_add(cell.0)
        .wrapping_sub(bounds.off_100 as i16);
    (local_x, local_y)
}

pub(crate) const fn local_to_packed_cell(
    bounds: PlayfieldBounds,
    local_u: i32,
    local_v: i32,
) -> (i32, i32) {
    let q = local_u.wrapping_add(bounds.off_fc);
    let r = local_v.wrapping_add(bounds.off_100);
    let rx = q.wrapping_add(r.wrapping_add(1) >> 1);
    let ry = bounds.base.wrapping_add(r >> 1).wrapping_sub(q);
    (rx as i16 as i32, ry as i16 as i32)
}

pub(crate) const fn playfield_edge_cell(
    bounds: PlayfieldBounds,
    cell: (i16, i16),
    inset: bool,
) -> (i16, i16) {
    let x = cell.0 as i32;
    let y = cell.1 as i32;
    let mut local_x = (x.wrapping_sub(y).wrapping_add(bounds.base & 1) >> 1)
        .wrapping_add(bounds.base / 2)
        .wrapping_sub(bounds.off_fc);
    let mut local_y = y
        .wrapping_sub(bounds.base)
        .wrapping_add(x)
        .wrapping_sub(bounds.off_100);
    let half_x = bounds.off_104 / 2;
    let half_y = bounds.off_108 / 2;
    let inset = inset as i32;
    if local_x.wrapping_sub(half_x).wrapping_abs() < local_y.wrapping_sub(half_y).wrapping_abs() {
        local_x = if local_x < half_x {
            inset
        } else {
            bounds.off_104.wrapping_sub(inset)
        };
    } else {
        local_y = if local_y < half_y {
            inset
        } else {
            bounds.off_108.wrapping_sub(inset)
        };
    }
    let (x, y) = local_to_packed_cell(bounds, local_x, local_y);
    (x as i16, y as i16)
}

pub(crate) const fn rect_playfield_corners(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> [(i32, i32); 4] {
    let (near_x, near_y) = packed_cell_coord(x, y);
    let far_x = x.wrapping_add(width).wrapping_sub(1) as i16 as i32;
    let far_y = y.wrapping_add(height).wrapping_sub(1) as i16 as i32;
    [
        (near_x, near_y),
        (far_x, near_y),
        (near_x, far_y),
        (far_x, far_y),
    ]
}

pub(crate) const fn lepton_to_packed_cell_component(value: i32) -> i32 {
    (value / 256) as i16 as i32
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn header(size: (i32, i32), local: [i32; 4]) -> MapHeader {
        MapHeader {
            theater: "TEMPERATE".to_string(),
            fill: "Clear".to_string(),
            level: 0,
            width: size.0 as u32,
            height: size.1 as u32,
            local_left: local[0] as u32,
            local_top: local[1] as u32,
            local_width: local[2] as u32,
            local_height: local[3] as u32,
        }
    }

    #[test]
    fn playfield_bounds_from_map_header_matches_native_clipping_and_margins() {
        assert_eq!(
            PlayfieldBounds::from_map_header(&header((80, 80), [-5, -6, 100, 100])),
            PlayfieldBounds {
                base: 80,
                off_fc: 2,
                off_100: 2,
                off_104: 76,
                off_108: 72,
            }
        );
        assert_eq!(
            PlayfieldBounds::from_map_header(&header((0, 0), [0; 4])),
            PlayfieldBounds {
                base: 0,
                off_fc: 2,
                off_100: 2,
                off_104: -4,
                off_108: -8,
            }
        );
    }

    #[test]
    fn playfield_predicate_wraps_i32_like_gamemd() {
        let bounds = PlayfieldBounds {
            base: i32::MIN,
            off_fc: i32::MIN + 1,
            off_100: i32::MIN,
            off_104: i16::MIN.into(),
            off_108: i16::MIN.into(),
        };

        assert!(bounds.contains_geometry_packed(i16::MIN.into(), i16::MIN.into()));
        assert!(!bounds.contains_height_aware_packed(i16::MIN.into(), i16::MIN.into(), -128, 1,));
    }

    #[test]
    fn playfield_bounds_are_asymmetric_exactly_where_the_test_is() {

        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));

        assert!(
            !field.contains_geometry_packed(15, 15),
            "sum 30 is excluded at the low end"
        );
        assert!(
            field.contains_geometry_packed(16, 15),
            "sum 31 is the first admitted"
        );
        assert!(
            field.contains_geometry_packed(24, 24),
            "sum 48 is admitted -- inclusive"
        );
        assert!(
            !field.contains_geometry_packed(25, 24),
            "sum 49 is past the inclusive top"
        );

        let on_sum = |diff: i32| {

            let x = (40 + diff) / 2;
            let y = 40 - x;
            (x, y)
        };
        let (x, y) = on_sum(-16);
        assert!(
            !field.contains_geometry_packed(x, y),
            "diff -16 is excluded, strict"
        );
        let (x, y) = on_sum(-14);
        assert!(field.contains_geometry_packed(x, y), "diff -14 is inside");
        let (x, y) = on_sum(2);
        assert!(field.contains_geometry_packed(x, y), "diff 2 is inside");
        let (x, y) = on_sum(4);
        assert!(
            !field.contains_geometry_packed(x, y),
            "diff 4 is excluded, strict"
        );
    }

    #[test]
    fn raising_a_cell_shifts_the_band_rather_than_widening_it() {

        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));

        assert!(
            field.contains_height_aware_packed(16, 15, 0, 0),
            "sum 31, flat"
        );
        assert!(
            !field.contains_height_aware_packed(16, 15, 1, 0),
            "sum 31 lost when raised"
        );
        assert!(
            !field.contains_height_aware_packed(25, 24, 0, 0),
            "sum 49, flat"
        );
        assert!(
            field.contains_height_aware_packed(25, 24, 1, 0),
            "sum 49 gained when raised"
        );
    }

    #[test]
    fn a_flat_cell_at_level_zero_matches_the_plain_test() {

        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));
        for x in 0..30 {
            for y in 0..30 {
                assert_eq!(
                    field.contains_geometry_packed(x, y),
                    field.contains_height_aware_packed(x, y, 0, 0),
                    "({x},{y})"
                );
            }
        }
    }

    #[test]
    fn a_sloped_cell_near_the_near_edge_counts_one_step_higher() {

        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));

        assert!(
            field.contains_height_aware_packed(16, 15, 0, 0),
            "flat, admitted"
        );
        assert!(
            !field.contains_height_aware_packed(16, 15, 0, 1),
            "sloped, bumped out"
        );

        assert_eq!(
            field.contains_height_aware_packed(20, 20, 0, 0),
            field.contains_height_aware_packed(20, 20, 0, 1),
            "slope is irrelevant away from the near edge"
        );

        assert!(
            !field.contains_height_aware_packed(25, 24, 0, 1),
            "a sloped cell past the far bound is not rescued by the bump"
        );
    }

    #[test]
    fn elevation_never_moves_the_diff_bounds() {

        let field = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));

        let (x, y) = (22, 18);
        assert_eq!(x - y, 4, "the fixture really is on diff 4");
        for level in 0..6i8 {
            assert!(
                !field.contains_height_aware_packed(x, y, level, 0),
                "still out at level {level}"
            );
        }
    }

    #[test]
    fn normalized_predicate_ignores_full_map_height_after_bounds_are_stable() {

        let short = PlayfieldBounds::from_map_header(&header((20, 20), [2, 5, 10, 8]));
        let mut tall_header = header((20, 20), [2, 5, 10, 8]);
        tall_header.height = 500;
        assert_eq!(PlayfieldBounds::from_map_header(&tall_header), short);
    }
}
