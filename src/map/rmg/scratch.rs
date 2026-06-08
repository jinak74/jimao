use super::MapGeometry;
use crate::map::playfield::SizeDiamond;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScratchCell {
    pub x: i16,
    pub y: i16,

    pub height: f64,

    pub velocity: f64,
    pub p_rough: f64,
    pub p_green: f64,
    pub p_sand: f64,

    pub region: i32,

    pub stamp: i32,

    pub water_lock: bool,

    pub visited: bool,

    pub water_region: bool,

    pub lake_allow: bool,
}

impl Default for ScratchCell {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            height: 0.0,
            velocity: 0.0,
            p_rough: 0.0,
            p_green: 0.0,
            p_sand: 0.0,
            region: 0,
            stamp: 0,
            water_lock: false,
            visited: false,
            water_region: false,
            lake_allow: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RmgScratch {
    width: usize,
    cells: Vec<ScratchCell>,

    shore_masks: Vec<i32>,
    shore_enables: Vec<bool>,
    diamond: SizeDiamond,
}

impl RmgScratch {

    pub fn from_geometry(geometry: MapGeometry) -> Self {
        Self::allocate(geometry.stride(), geometry.size_diamond())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new(width: usize, diamond_min: i32, diamond_max: i32) -> Self {
        Self::allocate(width, SizeDiamond::from_bounds(diamond_min, diamond_max))
    }

    fn allocate(width: usize, diamond: SizeDiamond) -> Self {
        let mut cells = vec![ScratchCell::default(); width * width];
        for y in 0..width {
            for x in 0..width {
                let (xi, yi) = (x as i32, y as i32);
                if diamond.contains(xi, yi) {
                    let cell = &mut cells[y * width + x];
                    cell.x = x as i16;
                    cell.y = y as i16;
                }
            }
        }
        Self {
            width,
            cells,
            shore_masks: vec![-1; 2 * width * width],
            shore_enables: vec![true; 2 * width * width],
            diamond,
        }
    }

    fn shore_slot(&self, x: i32, y: i32) -> usize {
        (x + y) as usize * self.width + x as usize
    }

    pub fn shore_mask(&self, x: i32, y: i32) -> i32 {
        self.shore_masks[self.shore_slot(x, y)]
    }

    pub fn set_shore_mask(&mut self, x: i32, y: i32, mask: i32) {
        let slot = self.shore_slot(x, y);
        self.shore_masks[slot] = mask;
    }

    pub fn shore_enable(&self, x: i32, y: i32) -> bool {
        self.shore_enables[self.shore_slot(x, y)]
    }

    pub fn set_shore_enable(&mut self, x: i32, y: i32, enable: bool) {
        let slot = self.shore_slot(x, y);
        self.shore_enables[slot] = enable;
    }

    pub fn enable_all_shores(&mut self) {
        self.shore_enables.fill(true);
    }

    pub fn width(&self) -> usize {
        self.width
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn diamond_bounds(&self) -> (i32, i32) {
        self.diamond.bounds()
    }

    pub fn index(&self, x: i32, y: i32) -> usize {
        y as usize * self.width + x as usize
    }

    pub fn get(&self, x: i32, y: i32) -> &ScratchCell {
        &self.cells[self.index(x, y)]
    }

    pub fn get_mut(&mut self, x: i32, y: i32) -> &mut ScratchCell {
        let index = self.index(x, y);
        &mut self.cells[index]
    }

    pub fn cells(&self) -> &[ScratchCell] {
        &self.cells
    }

    pub fn cells_mut(&mut self) -> &mut [ScratchCell] {
        &mut self.cells
    }

    pub fn in_diamond(&self, x: i32, y: i32) -> bool {
        self.diamond.contains(x, y)
    }

    pub fn reset_region_ids(&mut self) {
        for cell in &mut self.cells {
            cell.region = -1;
            cell.stamp = -1;
        }
    }

    pub fn clear_stamps(&mut self) {
        for cell in &mut self.cells {
            cell.stamp = 0;
        }
    }

    pub fn invalidate_shore_masks(&mut self) {
        self.shore_masks.fill(-1);
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_original_initial_state() {
        let cell = ScratchCell::default();
        assert_eq!(cell.region, 0, "water-stage convention: 0 = free");
        assert_eq!(cell.stamp, 0);
        let scratch = RmgScratch::new(16, 4, 12);
        assert_eq!(scratch.shore_mask(5, 5), -1, "mask cache starts invalid");
        assert!(scratch.shore_enable(5, 5), "shore enable defaults on");
        assert!(!cell.water_lock);
        assert!(!cell.water_region);
        assert!(!cell.visited);
        assert_eq!(cell.height, 0.0);
        assert_eq!(cell.velocity, 0.0);
    }

    #[test]
    fn only_valid_cells_carry_coordinates() {
        let scratch = RmgScratch::new(16, 4, 12);
        assert_eq!((scratch.get(3, 2).x, scratch.get(3, 2).y), (3, 2));
        assert_eq!(
            (scratch.get(0, 0).x, scratch.get(0, 0).y),
            (0, 0),
            "out-of-band records stay (0,0) — the unused-slot convention"
        );
        assert_eq!(
            (scratch.get(2, 2).x, scratch.get(2, 2).y),
            (0, 0),
            "sum == min is outside the band"
        );
    }

    #[test]
    fn diamond_bounds_are_asymmetric() {
        let scratch = RmgScratch::new(16, 4, 12);

        assert!(!scratch.in_diamond(2, 2), "x+y == min is outside");
        assert!(scratch.in_diamond(3, 2), "x+y > min is inside");
        assert!(scratch.in_diamond(6, 6), "x+y == max is inside");
        assert!(!scratch.in_diamond(7, 6), "x+y > max is outside");
    }

    #[test]
    fn diamond_excludes_cells_too_far_off_axis() {
        let scratch = RmgScratch::new(16, 4, 24);

        assert!(!scratch.in_diamond(9, 1), "x-y == 8 exceeds min 4");
        assert!(!scratch.in_diamond(1, 9), "y-x == 8 exceeds min 4");
        assert!(scratch.in_diamond(6, 5), "near the centre line is inside");
    }

    #[test]
    fn region_reset_sets_minus_one_and_keeps_water_flags() {
        let mut scratch = RmgScratch::new(8, 2, 10);
        let cell = scratch.get_mut(1, 2);
        cell.region = 5;
        cell.stamp = 9;
        cell.water_lock = true;
        cell.water_region = true;
        cell.height = 2.5;

        scratch.reset_region_ids();

        let cell = scratch.get(1, 2);
        assert_eq!(cell.region, -1);
        assert_eq!(cell.stamp, -1);
        assert!(
            cell.water_lock,
            "the water lock must survive a region reset"
        );
        assert!(cell.water_region);
        assert_eq!(cell.height, 2.5, "heights survive a region reset");
    }
}
