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
