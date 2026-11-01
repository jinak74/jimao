use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::scratch::RmgScratch;

pub(crate) fn neighbour_ids(scratch: &RmgScratch, region: i32, region_count: i32) -> Vec<i32> {
    if region_count <= 0 {
        return Vec::new();
    }
    let mut touched = vec![false; region_count as usize];

    for (x, y) in border_cells_of(scratch, region) {
        for dir in 0..8usize {
            let (nx, ny) = RmgGrid::step(x, y, dir);
            if !scratch.in_diamond(nx, ny) {
                continue;
            }
            let owner = scratch.get(nx, ny).region;

            if owner < 0 {
                continue;
            }
            if let Some(slot) = touched.get_mut(owner as usize) {
                *slot = true;
            }
        }
    }

    (0..region_count)
        .filter(|id| touched[*id as usize] && *id != region)
        .collect()
}

pub(crate) fn border_cells_of(scratch: &RmgScratch, region: i32) -> Vec<(i32, i32)> {
    let width = scratch.width() as i32;
    let mut border = Vec::with_capacity(width.max(0) as usize);
    for y in 0..width {
        for x in 0..width {
            if !scratch.in_diamond(x, y) || scratch.get(x, y).region != region {
                continue;
            }
            for dir in 0..8usize {
                let (nx, ny) = RmgGrid::step(x, y, dir);
                if scratch.in_diamond(nx, ny) && scratch.get(nx, ny).region != region {
                    border.push((x, y));
                    break;
                }
            }
        }
    }
    border
}

pub(crate) fn region_cell_count(scratch: &RmgScratch, region: i32) -> i32 {
    let width = scratch.width() as i32;
    let mut count = 0;
    for y in 0..width {
        for x in 0..width {
            let cell = scratch.get(x, y);
            if cell.region == region && (cell.x, cell.y) != (0, 0) {
                count += 1;
            }
        }
    }
    count
}

pub(crate) struct RegionCensus {
    counts: Vec<i32>,
    neighbours: Vec<Vec<i32>>,
}

impl RegionCensus {

    pub(crate) fn build(scratch: &RmgScratch, region_count: i32) -> Option<Self> {
        if !(1..=4096).contains(&region_count) {
            return None;
        }
        let n = region_count as usize;
        let words = n.div_ceil(64);
        let width = scratch.width() as i32;
        let mut counts = vec![0i32; n];
        let mut adjacent = vec![0u64; n * words];
        for y in 0..width {
            for x in 0..width {
                let cell = scratch.get(x, y);
                let region = cell.region;
                if (0..region_count).contains(&region) && (cell.x, cell.y) != (0, 0) {
                    counts[region as usize] += 1;
                }
                if !scratch.in_diamond(x, y) || !(0..region_count).contains(&region) {
                    continue;
                }
                let mut foreign = false;
                let mut owners = [0i32; 8];
                let mut owner_count = 0usize;
                for dir in 0..8usize {
                    let (nx, ny) = RmgGrid::step(x, y, dir);
                    if !scratch.in_diamond(nx, ny) {
                        continue;
                    }
                    let owner = scratch.get(nx, ny).region;
                    if owner != region {
                        foreign = true;
                    }
                    if (0..region_count).contains(&owner)
                        && owner != region
                        && !owners[..owner_count].contains(&owner)
                    {
                        owners[owner_count] = owner;
                        owner_count += 1;
                    }
                }
                if !foreign {
                    continue;
                }
                let row = region as usize * words;
                for owner in &owners[..owner_count] {
                    let owner = *owner as usize;
                    adjacent[row + owner / 64] |= 1u64 << (owner % 64) as u32;
                }
            }
        }
        let mut neighbours = Vec::with_capacity(n);
        for region in 0..n {
            let mut bits = 0usize;
            for word_index in 0..words {
                bits += adjacent[region * words + word_index].count_ones() as usize;
            }
            let mut row = Vec::with_capacity(bits);
            for word_index in 0..words {
                let mut word = adjacent[region * words + word_index];
                while word != 0 {
                    let bit = word.trailing_zeros() as usize;
                    row.push((word_index * 64 + bit) as i32);
                    word &= word - 1;
                }
            }
            neighbours.push(row);
        }
        Some(Self { counts, neighbours })
    }

    pub(crate) fn count(&self, id: i32) -> i32 {
        usize::try_from(id)
            .ok()
            .and_then(|id| self.counts.get(id))
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn neighbours(&self, id: i32) -> &[i32] {
        usize::try_from(id)
            .ok()
            .and_then(|id| self.neighbours.get(id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn scratch() -> RmgScratch {
        let (dmin, dmax) = (34, 34 + 2 * 42);
        let mut s = RmgScratch::new((34 + 42 + 1) as usize, dmin, dmax);
        for slot in s.cells_mut() {
            slot.region = -1;
        }
        s
    }

    fn paint(scratch: &mut RmgScratch, rect: (i32, i32, i32, i32), region: i32) {
        let (rx, ry, w, h) = rect;
        for row in 0..h {
            for col in 0..w {
                let (x, y) = (rx + col, ry + row);
                if scratch.in_diamond(x, y) {
                    scratch.get_mut(x, y).region = region;
                }
            }
        }
    }

    #[test]
    fn neighbours_come_back_in_ascending_id_order() {

        let mut s = scratch();
        paint(&mut s, (40, 44, 6, 12), 5);
        paint(&mut s, (40, 42, 6, 2), 9);
        paint(&mut s, (40, 56, 6, 2), 2);
        assert_eq!(neighbour_ids(&s, 5, 12), vec![2, 9]);
    }

    #[test]
    fn region_zero_is_a_real_neighbour_but_unassigned_is_not() {

        let mut s = scratch();
        paint(&mut s, (40, 44, 6, 12), 5);
        paint(&mut s, (40, 42, 6, 2), 0);

        assert_eq!(neighbour_ids(&s, 5, 12), vec![0]);
    }

    #[test]
    fn regions_that_only_touch_diagonally_still_count() {

        let mut s = scratch();
        paint(&mut s, (44, 48, 2, 2), 5);
        paint(&mut s, (46, 50, 2, 2), 7);
        assert_eq!(neighbour_ids(&s, 5, 12), vec![7]);
    }

    #[test]
    fn the_cell_count_skips_slots_without_a_coordinate() {

        let mut s = scratch();
        paint(&mut s, (44, 48, 4, 4), 5);
        assert_eq!(region_cell_count(&s, 5), 16, "the painted block");
        s.get_mut(0, 0).region = 5;
        assert_eq!(region_cell_count(&s, 5), 16, "the origin does not add one");
        s.get_mut(1, 1).region = 5;
        assert_eq!(
            region_cell_count(&s, 5),
            16,
            "an unstamped slot does not add one"
        );
    }
}
