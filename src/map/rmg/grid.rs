use super::MapGeometry;
use super::tiles::TILE_UNASSIGNED;
use crate::map::playfield::{AllocatedCellWalk, SizeDiamond};
use crate::util::direction::DIRECTION_DELTAS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridCell {

    pub tile: i32,

    pub sub_tile: u8,

    pub level: u8,

    pub slope: u8,

    pub overlay: i32,

    pub density: u8,

    pub occupied: bool,

    pub start_marker: bool,
}

impl Default for GridCell {
    fn default() -> Self {
        Self {
            tile: TILE_UNASSIGNED,
            sub_tile: 0,

            level: 4,
            slope: 0,
            overlay: -1,
            density: 0,
            occupied: false,
            start_marker: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellRef {
    Cell(i16, i16),
    Border,
}

#[derive(Debug, Clone)]
pub struct RmgGrid {
    width: usize,
    diamond: SizeDiamond,
    cells: Vec<GridCell>,

    border: GridCell,
    border_coord: (i16, i16),
}

impl RmgGrid {

    pub fn from_geometry(geometry: MapGeometry) -> Self {
        Self::allocate(geometry.stride(), geometry.size_diamond())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new(width: usize, diamond_min: i32, diamond_max: i32) -> Self {
        Self::allocate(width, SizeDiamond::from_bounds(diamond_min, diamond_max))
    }

    fn allocate(width: usize, diamond: SizeDiamond) -> Self {
        Self {
            width,
            diamond,

            cells: vec![GridCell::default(); 2 * width * width],

            border: GridCell {
                tile: super::tiles::TILE_UNASSIGNED,
                level: 0,
                ..GridCell::default()
            },
            border_coord: (0, 0),
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn whole_extent(&self) -> i32 {
        (self.width as i32).max(0x200)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn diamond_bounds(&self) -> (i32, i32) {
        self.diamond.bounds()
    }

    pub fn is_valid(&self, x: i32, y: i32) -> bool {
        self.diamond.contains(x, y) && self.in_bounds(x, y)
    }

    fn in_bounds(&self, x: i32, y: i32) -> bool {
        in_bounds(self.width, x, y)
    }

    pub fn get(&self, x: i32, y: i32) -> Option<&GridCell> {
        self.is_valid(x, y).then(|| &self.cells[self.slot(x, y)])
    }

    pub fn get_mut(&mut self, x: i32, y: i32) -> Option<&mut GridCell> {
        self.is_valid(x, y)
            .then(|| self.slot(x, y))
            .map(move |slot| &mut self.cells[slot])
    }

    pub fn cell_ref(&mut self, x: i32, y: i32) -> CellRef {
        if self.is_valid(x, y) {
            CellRef::Cell(x as i16, y as i16)
        } else {
            self.border_coord = (x as i16, y as i16);
            CellRef::Border
        }
    }

    pub fn ref_coord(&self, held: CellRef) -> (i32, i32) {
        match held {
            CellRef::Cell(x, y) => (i32::from(x), i32::from(y)),
            CellRef::Border => self.border_coord(),
        }
    }

    pub fn ref_cell(&self, held: CellRef) -> &GridCell {
        match held {
            CellRef::Cell(x, y) => &self.cells[self.held_index(x, y)],
            CellRef::Border => &self.border,
        }
    }

    pub fn ref_cell_mut(&mut self, held: CellRef) -> &mut GridCell {
        match held {
            CellRef::Cell(x, y) => {
                let index = self.held_index(x, y);
                &mut self.cells[index]
            }
            CellRef::Border => &mut self.border,
        }
    }

    fn held_index(&self, x: i16, y: i16) -> usize {
        let (x, y) = (i32::from(x), i32::from(y));
        debug_assert!(
            self.is_valid(x, y),
            "a held cell reference names a valid cell"
        );
        self.slot(x, y)
    }

    fn slot(&self, x: i32, y: i32) -> usize {
        slot(self.width, x, y)
    }

    pub fn cell_native(&mut self, x: i32, y: i32) -> &GridCell {
        let held = self.cell_ref(x, y);
        self.ref_cell(held)
    }

    pub fn cell_native_mut(&mut self, x: i32, y: i32) -> &mut GridCell {
        let held = self.cell_ref(x, y);
        self.ref_cell_mut(held)
    }

    pub fn border_coord(&self) -> (i32, i32) {
        (
            i32::from(self.border_coord.0),
            i32::from(self.border_coord.1),
        )
    }

    pub fn step(x: i32, y: i32, dir: usize) -> (i32, i32) {
        let (dx, dy) = DIRECTION_DELTAS[dir & 7];
        (x + dx, y + dy)
    }

    pub fn native_cells(&self) -> AllocatedCellWalk {
        self.diamond.allocated_cells()
    }

    pub fn cells_in_native_order(&self) -> impl Iterator<Item = ((i32, i32), &GridCell)> {
        self.native_cells()
            .filter_map(|(x, y)| Some(((x, y), self.get(x, y)?)))
    }

    pub fn cells_in_native_order_mut(
        &mut self,
    ) -> impl Iterator<Item = ((i32, i32), &mut GridCell)> {
        let walk = self.native_cells();
        let width = self.width;
        let mut unvisited: &mut [GridCell] = &mut self.cells;
        let mut first_unvisited = 0;
        walk.filter(move |&(x, y)| in_bounds(width, x, y))
            .filter_map(move |(x, y)| {

                let slot = slot(width, x, y);
                let (_, rest) = std::mem::take(&mut unvisited).split_at_mut(slot - first_unvisited);
                let (cell, rest) = rest.split_first_mut()?;
                unvisited = rest;
                first_unvisited = slot + 1;
                Some(((x, y), cell))
            })
    }
}

fn in_bounds(width: usize, x: i32, y: i32) -> bool {
    x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < width
}

fn slot(width: usize, x: i32, y: i32) -> usize {
    (x + y) as usize * width + x as usize
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn whole_extent_is_native_until_the_grid_outgrows_it() {

        assert_eq!(RmgGrid::new(481, 0, 0).whole_extent(), 0x200);
        assert_eq!(RmgGrid::new(1017, 0, 0).whole_extent(), 1017);
    }

    #[test]
    fn step_masks_the_direction_like_the_original() {
        assert_eq!(RmgGrid::step(5, 5, 2), (6, 5));
        assert_eq!(RmgGrid::step(5, 5, 8 + 2), (6, 5), "dir & 7 wraps");
    }

    #[test]
    fn scan_order_matches_the_native_state_machine() {
        let seq: Vec<(i32, i32)> = RmgGrid::new(16, 4, 8).native_cells().collect();
        assert_eq!(
            seq,
            vec![
                (1, 4),
                (2, 3),
                (3, 2),
                (4, 1),
                (2, 4),
                (3, 3),
                (4, 2),
                (2, 5),
                (3, 4),
                (4, 3),
                (5, 2),
                (3, 5),
                (4, 4),
                (5, 3),
            ]
        );
    }

    #[test]
    fn cell_iterators_follow_the_native_walk() {
        let mut grid = RmgGrid::new(16, 4, 8);
        let walk: Vec<(i32, i32)> = grid.native_cells().collect();
        let mut visited = Vec::new();
        for (coord, cell) in grid.cells_in_native_order_mut() {
            cell.tile = coord.0 * 100 + coord.1;
            visited.push(coord);
        }
        assert_eq!(visited, walk);
        assert_eq!(grid.get(3, 4).unwrap().tile, 304);
        let read: Vec<_> = grid
            .cells_in_native_order()
            .map(|(coord, cell)| (coord, cell.tile))
            .collect();
        let expected: Vec<_> = walk.iter().map(|&(x, y)| ((x, y), x * 100 + y)).collect();
        assert_eq!(read, expected);
    }

    #[test]
    fn default_cell_matches_map_prep_initial_state() {
        let cell = GridCell::default();
        assert_eq!(cell.tile, TILE_UNASSIGNED);
        assert_eq!(cell.level, 4, "generated cells initialise to level 4");
        assert_eq!(cell.overlay, -1);
        assert_eq!(cell.sub_tile, 0);
        assert!(!cell.occupied);
    }

    #[test]
    fn grid_validity_is_the_diamond_band() {
        let mut grid = RmgGrid::new(16, 4, 12);
        assert!(grid.get(3, 2).is_some(), "sum 5 is inside");
        assert!(grid.get(2, 2).is_none(), "sum == min is outside");
        assert!(grid.get(6, 6).is_some(), "sum == max is inside");
        assert!(grid.get(7, 6).is_none(), "sum > max is outside");
        assert!(grid.get(6, 1).is_none(), "x - y >= min is outside");
        grid.get_mut(3, 2).unwrap().tile = 42;
        assert_eq!(grid.get(3, 2).unwrap().tile, 42);
        assert_eq!(grid.get(2, 3).unwrap().tile, TILE_UNASSIGNED);

        let scratch = crate::map::rmg::RmgScratch::new(4, 4, 12);
        let mut grid = RmgGrid::new(4, 4, 12);
        assert!(scratch.in_diamond(5, 3));
        assert!(grid.native_cells().any(|cell| cell == (5, 3)));
        assert!(grid.get(5, 3).is_none());
        let held = grid.cell_ref(5, 3);
        assert_eq!(held, CellRef::Border);
        assert_eq!(grid.ref_coord(held), (5, 3));
    }

    #[test]
    fn out_of_band_lookups_share_the_border_cell() {
        let mut grid = RmgGrid::new(16, 4, 12);
        assert_eq!(
            grid.cell_native(0, 0).tile,
            0xFFFF,
            "native constructed border starts unassigned"
        );
        assert_eq!(grid.border_coord(), (0, 0));
        grid.cell_native_mut(15, 15).tile = 99;
        assert_eq!(grid.border_coord(), (15, 15), "lookup stamps the coord");
        assert_eq!(
            grid.cell_native(1, 0).tile,
            99,
            "every invalid coordinate aliases the same cell"
        );
        assert_eq!(grid.border_coord(), (1, 0));
        assert_eq!(
            grid.get(6, 6).unwrap().tile,
            TILE_UNASSIGNED,
            "valid cells are untouched by border writes"
        );
    }

    #[test]
    fn held_border_references_read_the_latest_stamped_coordinate() {
        let mut grid = RmgGrid::new(16, 4, 12);
        let held = grid.cell_ref(15, 15);
        assert_eq!(held, CellRef::Border);
        assert_eq!(grid.ref_coord(held), (15, 15));
        grid.cell_native(1, 0);
        assert_eq!(grid.ref_coord(held), (1, 0), "the shared slot moved");
        grid.ref_cell_mut(held).tile = 7;
        assert_eq!(grid.border_coord(), (1, 0), "a held write does not stamp");
        assert_eq!(grid.cell_native(0, 0).tile, 7, "one shared border cell");
        assert_eq!(grid.cell_ref(6, 6), CellRef::Cell(6, 6));
        assert_eq!(
            grid.border_coord(),
            (0, 0),
            "a valid lookup leaves the slot"
        );
    }

    #[test]
    fn native_cells_walk_the_band_and_stop_at_the_far_diagonal() {
        let grid = RmgGrid::new(16, 4, 8);
        let cells: Vec<(i32, i32)> = grid.native_cells().collect();
        assert_eq!(cells.first(), Some(&(1, 4)));
        assert!(cells.iter().all(|&(x, y)| grid.is_valid(x, y)));
        assert!(cells.iter().all(|&(x, y)| x + y <= 8));

        let mut sorted = cells.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), cells.len(), "no duplicates");
        let expected: usize = (0..16i32)
            .flat_map(|y| (0..16i32).map(move |x| (x, y)))
            .filter(|&(x, y)| grid.is_valid(x, y))
            .count();
        assert_eq!(cells.len(), expected, "full coverage of the band");
    }
}
