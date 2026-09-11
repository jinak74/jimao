use std::collections::HashMap;

use super::formation_line::Cell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slot {
    formation: u32,
    offset: Cell,
}

#[derive(Debug, Default)]
pub(crate) struct FormationLocks {
    next_formation: u32,
    slots: HashMap<u64, Slot>,
}

impl FormationLocks {

    pub(crate) fn clear(&mut self) {
        self.slots.clear();
    }

    pub(crate) fn retain(&mut self, mut alive: impl FnMut(u64) -> bool) {
        self.slots.retain(|&id, _| alive(id));
    }

    pub(crate) fn is_one_formation(&self, ids: &[u64]) -> bool {
        let mut formations = ids
            .iter()
            .map(|id| self.slots.get(id).map(|slot| slot.formation));
        match formations.next() {
            Some(Some(first)) => formations.all(|formation| formation == Some(first)),
            _ => false,
        }
    }

    pub(crate) fn lock(&mut self, units: &[(u64, Cell)]) {
        let Some(centre) = centre(units.iter().map(|&(_, cell)| cell)) else {
            return;
        };
        let formation = self.next_formation;
        self.next_formation = self.next_formation.wrapping_add(1);
        for &(id, cell) in units {
            self.slots.insert(
                id,
                Slot {
                    formation,
                    offset: (cell.0 - centre.0, cell.1 - centre.1),
                },
            );
        }
    }

    pub(crate) fn unlock(&mut self, ids: &[u64]) {
        for id in ids {
            self.slots.remove(id);
        }
    }

    pub(crate) fn move_cells(
        &self,
        units: &[(u64, Cell)],
        click: Cell,
    ) -> Option<HashMap<u64, Cell>> {
        if units.len() < 2 {
            return None;
        }
        let mut members: HashMap<u32, Vec<(Slot, Cell)>> = HashMap::with_capacity(units.len());
        for &(id, cell) in units {
            let slot = *self.slots.get(&id)?;
            members
                .entry(slot.formation)
                .or_default()
                .push((slot, cell));
        }
        let middle = centre(units.iter().map(|&(_, cell)| cell))?;

        let anchors: HashMap<u32, (Cell, Cell)> = members
            .iter()
            .filter_map(|(&formation, members)| {
                let stands = centre(members.iter().map(|&(_, cell)| cell))?;
                let places = centre(members.iter().map(|&(slot, _)| slot.offset))?;
                Some((formation, (stands, places)))
            })
            .collect();
        units
            .iter()
            .map(|&(id, _)| {
                let slot = self.slots.get(&id)?;
                let &(stands, places) = anchors.get(&slot.formation)?;
                Some((
                    id,
                    (
                        click.0 + (stands.0 - middle.0) + (slot.offset.0 - places.0),
                        click.1 + (stands.1 - middle.1) + (slot.offset.1 - places.1),
                    ),
                ))
            })
            .collect()
    }
}

fn centre(cells: impl Iterator<Item = Cell>) -> Option<Cell> {
    let (mut x, mut y, mut count) = (0i64, 0i64, 0i64);
    for cell in cells {
        x += i64::from(cell.0);
        y += i64::from(cell.1);
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let mean = |sum: i64| (sum * 2 + count).div_euclid(count * 2);
    Some((i32::try_from(mean(x)).ok()?, i32::try_from(mean(y)).ok()?))
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    #[test]
    fn a_locked_group_keeps_its_shape_around_the_click_until_unlocked() {
        let mut locks = FormationLocks::default();
        locks.lock(&[(1, (10, 10)), (2, (12, 10)), (3, (11, 13))]);
        assert!(locks.is_one_formation(&[1, 2, 3]));

        let standing = [(1, (40, 2)), (2, (3, 3)), (3, (7, 60))];
        let cells = locks.move_cells(&standing, (30, 30)).unwrap();
        assert_eq!(cells[&1], (29, 29));
        assert_eq!(cells[&2], (31, 29));
        assert_eq!(cells[&3], (30, 32));

        let mixed = [(1, (40, 2)), (2, (3, 3)), (9, (5, 5))];
        assert_eq!(locks.move_cells(&mixed, (30, 30)), None);
        locks.unlock(&[1, 2, 3]);
        assert!(!locks.is_one_formation(&[1, 2, 3]));
        assert_eq!(locks.move_cells(&standing, (30, 30)), None);
    }

    #[test]
    fn two_locked_groups_ordered_together_arrive_as_they_stand() {
        let mut locks = FormationLocks::default();
        let first = [(1, (10, 10)), (2, (10, 12))];
        let second = [(3, (20, 10)), (4, (20, 12))];
        locks.lock(&first);
        locks.lock(&second);
        assert!(!locks.is_one_formation(&[1, 2, 3, 4]));
        let all = [first, second].concat();
        let cells = locks.move_cells(&all, (50, 50)).unwrap();
        assert_eq!(
            [cells[&1], cells[&2], cells[&3], cells[&4]],
            [(45, 49), (45, 51), (55, 49), (55, 51)]
        );
    }
}
