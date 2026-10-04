pub const LEVEL: i32 = 15;

const RAMP: [[i32; 4]; 19] = [
    [0, 0, 0, 0],
    [0, 15, 15, 0],
    [0, 0, 15, 15],
    [15, 0, 0, 15],
    [15, 15, 0, 0],
    [0, 0, 15, 0],
    [0, 0, 0, 15],
    [15, 0, 0, 0],
    [0, 15, 0, 0],
    [0, 15, 15, 15],
    [15, 0, 15, 15],
    [15, 15, 0, 15],
    [15, 15, 15, 0],
    [0, 15, 30, 15],
    [15, 0, 15, 30],
    [30, 15, 0, 15],
    [15, 30, 15, 0],
    [0, 15, 0, 15],
    [15, 0, 15, 0],
];

pub trait CornerCells {

    fn in_diamond(&self, x: i32, y: i32) -> bool;

    fn level_slope(&self, x: i32, y: i32) -> (i32, u8);

    fn editable(&self, x: i32, y: i32) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinalCell {
    pub x: i32,
    pub y: i32,
    pub level: i32,
    pub slope_tile: Option<(u8, i32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinalTiles {
    pub clear: i32,
    pub ramp_base: i32,
}

#[derive(Clone, Copy, Default)]
struct Corner {
    height: i32,
    locked: bool,
    visited: bool,
}

#[derive(Clone)]
pub struct CornerGrid {

    origin: (i32, i32),

    stride: i32,

    heights: (i32, i32),
    corners: Vec<Corner>,
}

type Undo = Vec<(usize, Corner)>;

impl CornerGrid {
    fn in_grid(&self, gx: i32, gy: i32) -> bool {
        gx >= 0 && gy >= 0 && gx < self.stride && gy < self.stride
    }

    fn idx(&self, gx: i32, gy: i32) -> usize {
        (gy * self.stride + gx) as usize
    }

    fn cell_corners(&self, mx: i32, my: i32) -> [usize; 4] {
        let (gx, gy) = (mx - self.origin.0, my - self.origin.1);
        let nw = self.idx(gx, gy);
        let s = self.stride as usize;
        [nw, nw + 1, nw + s + 1, nw + s]
    }

    pub fn build(
        cells: &impl CornerCells,
        origin: (i32, i32),
        stride: i32,
        heights: (i32, i32),
    ) -> Self {
        let mut cg = CornerGrid {
            origin,
            stride,
            heights,
            corners: vec![Corner::default(); (stride * stride) as usize],
        };
        for gy in 0..stride {
            for gx in 0..stride {
                let (mx, my) = (gx + origin.0, gy + origin.1);

                let samples = [(mx, my), (mx, my - 1), (mx - 1, my - 1), (mx - 1, my)];
                let inside = samples.map(|(cx, cy)| cells.in_diamond(cx, cy));
                let owner = samples
                    .into_iter()
                    .zip(inside)
                    .find(|&(_, inside)| inside)
                    .map(|(coord, _)| coord);

                let index = cg.idx(gx, gy);
                let mut locked = owner.is_none();
                if let Some((ox, oy)) = owner {
                    let (level, slope) = cells.level_slope(ox, oy);
                    let slope = usize::from(slope).min(RAMP.len() - 1);
                    cg.corners[index].height = RAMP[slope][0] + level * LEVEL;
                }

                for (&(cx, cy), inside) in samples.iter().zip(inside) {
                    if inside && !cells.editable(cx, cy) {
                        locked = true;
                    }
                }
                cg.corners[index].locked = locked;
            }
        }
        cg
    }

    pub fn current_level(&self, cells: &impl CornerCells, mx: i32, my: i32) -> i32 {
        let corners = self.cell_corners(mx, my);
        let min = corners
            .iter()
            .map(|&c| self.corners[c].height)
            .min()
            .unwrap_or(0);
        if cells.editable(mx, my) {
            min / LEVEL
        } else if cells.in_diamond(mx, my) {
            cells.level_slope(mx, my).0
        } else {
            0
        }
    }

    pub fn cell_heights(&self, mx: i32, my: i32) -> [i32; 4] {
        self.cell_corners(mx, my).map(|c| self.corners[c].height)
    }

    pub fn pick_mask(&self, mx: i32, my: i32, direction: i32) -> u32 {
        let corners = self.cell_corners(mx, my);
        let heights: [i32; 4] = std::array::from_fn(|i| self.corners[corners[i]].height);
        let locked: [bool; 4] = std::array::from_fn(|i| self.corners[corners[i]].locked);
        let min = *heights.iter().min().unwrap();
        let max = *heights.iter().max().unwrap();
        let mut mask = 0u32;
        for i in 0..4 {
            if locked[i] {
                continue;
            }
            let set = if max == min {
                true
            } else if direction > 0 {
                heights[i] < max
            } else {
                heights[i] > min
            };
            if set {
                mask |= 1 << i;
            }
        }
        mask
    }

    pub fn apply(&mut self, direction: i32, mx: i32, my: i32, mask: u32) -> bool {
        self.adjust(direction, mx, my, mask, false)
    }

    pub fn apply_or_discard(&mut self, direction: i32, mx: i32, my: i32, mask: u32) -> bool {
        self.adjust(direction, mx, my, mask, true)
    }

    fn adjust(&mut self, direction: i32, mx: i32, my: i32, mask: u32, discard: bool) -> bool {

        let m = (mask >> 1 & 4) | ((mask & 4) << 1) | (mask & 3);
        let (gx, gy) = (mx - self.origin.0, my - self.origin.1);
        let block = [(gx, gy), (gx + 1, gy), (gx, gy + 1), (gx + 1, gy + 1)];

        let mut undo: Undo = Vec::new();
        for (i, &(cgx, cgy)) in block.iter().enumerate() {
            if m & (1 << i) == 0 {
                continue;
            }
            let index = self.idx(cgx, cgy);
            if self.corners[index].locked {
                self.rollback(&undo, discard);
                return false;
            }
            undo.push((index, self.corners[index]));
            let new = self.corners[index].height + direction * LEVEL;
            if (self.heights.0..=self.heights.1).contains(&new) {
                self.corners[index].height = new;
            }
            self.corners[index].visited = true;
            if !self.propagate(direction, cgx, cgy, &mut undo) {
                self.rollback(&undo, discard);
                return false;
            }
        }
        true
    }

    fn propagate(&mut self, direction: i32, cgx: i32, cgy: i32, undo: &mut Undo) -> bool {
        let center = self.corners[self.idx(cgx, cgy)].height;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (nx, ny) = (cgx + dx, cgy + dy);
                if !self.in_grid(nx, ny) {
                    return false;
                }
                let nindex = self.idx(nx, ny);
                let diff = (self.corners[nindex].height - center).abs();
                if self.corners[nindex].locked {
                    if diff > LEVEL {
                        return false;
                    }
                    continue;
                }
                if diff <= LEVEL {
                    continue;
                }
                if direction == 1 && self.corners[nindex].height < center {
                    undo.push((nindex, self.corners[nindex]));
                    self.corners[nindex].height = center - LEVEL;
                    self.corners[nindex].visited = true;
                } else if direction != 1 && self.corners[nindex].height > center {
                    undo.push((nindex, self.corners[nindex]));
                    self.corners[nindex].height = center + LEVEL;
                    self.corners[nindex].visited = true;
                }
                if !self.propagate(direction, nx, ny, undo) {
                    return false;
                }
            }
        }
        true
    }

    fn rollback(&mut self, undo: &Undo, discard: bool) {
        for &(index, old) in undo.iter().rev() {
            if discard {
                self.corners[index] = old;
            } else {
                self.corners[index].height = old.height;
            }
        }
    }

    pub fn finalize(
        &self,
        cells: &impl CornerCells,
        domain: impl IntoIterator<Item = (i32, i32)>,
        tiles: FinalTiles,
    ) -> Vec<FinalCell> {
        let domain: Vec<_> = domain.into_iter().collect();
        let mut finals = Vec::with_capacity(domain.len());
        for (mx, my) in domain {
            let corners = self.cell_corners(mx, my);
            if !corners.iter().any(|&c| self.corners[c].visited) {
                continue;
            }
            let heights: [i32; 4] = std::array::from_fn(|i| self.corners[corners[i]].height);
            let min = *heights.iter().min().unwrap();
            let max = *heights.iter().max().unwrap();
            if max - min >= 16 {
                continue;
            }
            if !cells.editable(mx, my) {
                continue;
            }
            let deltas: [i32; 4] = std::array::from_fn(|i| heights[i] - min);
            let slope_tile = RAMP
                .iter()
                .position(|pattern| *pattern == deltas)
                .map(|slope| {
                    let tile = if slope == 0 {
                        tiles.clear
                    } else {
                        tiles.ramp_base + slope as i32 - 1
                    };
                    (slope as u8, tile)
                });
            finals.push(FinalCell {
                x: mx,
                y: my,
                level: min / LEVEL,
                slope_tile,
            });
        }
        finals
    }
}

#[cfg(test)]
impl CornerGrid {

    pub(crate) fn cell_corner_states(&self, mx: i32, my: i32) -> [(i32, bool); 4] {
        self.cell_corners(mx, my)
            .map(|c| (self.corners[c].height, self.corners[c].locked))
    }

    pub(crate) fn heights(&self) -> Vec<i32> {
        self.corners.iter().map(|c| c.height).collect()
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    const TILES: FinalTiles = FinalTiles {
        clear: 0,
        ramp_base: 600,
    };

    #[test]
    fn ramp_table_matches_the_verified_bytes() {
        assert_eq!(RAMP[0], [0, 0, 0, 0]);
        assert_eq!(RAMP[1], [0, 15, 15, 0]);
        assert_eq!(RAMP[13], [0, 15, 30, 15]);
        assert_eq!(RAMP[18], [15, 0, 15, 0]);
        assert_eq!(RAMP.len(), 19);
    }

    struct Field {
        size: i32,
        level: i32,
        locked: Option<(i32, i32)>,
    }

    impl CornerCells for Field {
        fn in_diamond(&self, x: i32, y: i32) -> bool {
            (0..self.size).contains(&x) && (0..self.size).contains(&y)
        }

        fn level_slope(&self, _x: i32, _y: i32) -> (i32, u8) {
            (self.level, 0)
        }

        fn editable(&self, x: i32, y: i32) -> bool {
            self.in_diamond(x, y) && self.locked != Some((x, y))
        }
    }

    #[test]
    fn lowering_level_zero_ground_needs_a_height_range_below_zero() {
        let field = Field {
            size: 9,
            level: 0,
            locked: None,
        };
        let lower = |heights: (i32, i32)| {
            let mut cg = CornerGrid::build(&field, (0, 0), 10, heights);
            let mask = cg.pick_mask(4, 4, -1);
            assert!(cg.apply(-1, 4, 4, mask));
            let domain = (0..9).flat_map(|y| (0..9).map(move |x| (x, y)));
            cg.finalize(&field, domain, TILES)
        };

        let flat = lower((0, 12 * LEVEL));
        assert_eq!(flat.len(), 9);
        assert!(
            flat.iter()
                .all(|f| (f.level, f.slope_tile) == (0, Some((0, TILES.clear))))
        );

        let pit = lower((-4 * LEVEL, 12 * LEVEL));
        let at = |x: i32, y: i32| pit.iter().find(|f| (f.x, f.y) == (x, y)).copied();
        assert_eq!(pit.len(), 9);
        assert_eq!(
            at(4, 4).map(|f| (f.level, f.slope_tile)),
            Some((-1, Some((0, TILES.clear))))
        );

        assert_eq!(
            at(4, 3).map(|f| (f.level, f.slope_tile)),
            Some((-1, Some((4, TILES.ramp_base + 3))))
        );

        assert_eq!(
            at(5, 3).map(|f| (f.level, f.slope_tile)),
            Some((-1, Some((12, TILES.ramp_base + 11))))
        );
    }

    #[test]
    fn a_failed_firestorm_adjustment_leaves_no_cell_to_rewrite() {

        let field = Field {
            size: 9,
            level: 2,
            locked: Some((5, 3)),
        };
        let rewritten = |discard: bool| {
            let mut cg = CornerGrid::build(&field, (0, 0), 10, (0, 12 * LEVEL));
            let moved = if discard {
                cg.apply_or_discard(-1, 4, 4, 0xF)
            } else {
                cg.apply(-1, 4, 4, 0xF)
            };
            assert!(!moved);
            let domain = (0..9).flat_map(|y| (0..9).map(move |x| (x, y)));
            cg.finalize(&field, domain, TILES).len()
        };

        assert_eq!(rewritten(false), 4);
        assert_eq!(rewritten(true), 0);
    }
}
