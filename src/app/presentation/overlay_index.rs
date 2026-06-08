use std::collections::BTreeSet;

use crate::map::overlay::OverlayEntry;
use crate::render::cell_window::CellWindow;

#[derive(Default)]
pub(crate) struct OverlayRenderIndex {
    entries: Vec<OverlayEntry>,

    by_cell: BTreeSet<(u16, u16, usize)>,
}

impl OverlayRenderIndex {

    pub(crate) fn replace_from_source(&mut self, entries: Vec<OverlayEntry>) {
        self.entries = entries;
        self.rebuild_by_cell();
    }

    pub(crate) fn upsert_occupied(&mut self, candidates: Vec<OverlayEntry>) -> usize {
        let mut synced = 0;
        for candidate in candidates {

            let slot = self
                .by_cell
                .range((candidate.ry, candidate.rx, 0)..=(candidate.ry, candidate.rx, usize::MAX))
                .next_back()
                .map(|&(_, _, slot)| slot);
            if let Some(index) = slot {
                let entry = &mut self.entries[index];
                if entry.overlay_id != candidate.overlay_id || entry.frame != candidate.frame {
                    entry.overlay_id = candidate.overlay_id;
                    entry.frame = candidate.frame;
                    synced += 1;
                }
            } else {
                self.by_cell
                    .insert((candidate.ry, candidate.rx, self.entries.len()));
                self.entries.push(candidate);
                synced += 1;
            }
        }
        synced
    }

    pub(crate) fn remove_cells(&mut self, cells: &[(u16, u16)]) -> usize {
        if cells.is_empty() {
            return 0;
        }
        let removed: std::collections::HashSet<(u16, u16)> = cells.iter().copied().collect();
        let before = self.entries.len();
        self.entries
            .retain(|entry| !removed.contains(&(entry.rx, entry.ry)));
        let dropped = before - self.entries.len();
        if dropped != 0 {
            self.rebuild_by_cell();
        }
        dropped
    }

    fn rebuild_by_cell(&mut self) {
        self.by_cell = cell_slots(&self.entries);
    }

    pub(crate) fn entries_in(&self, window: CellWindow) -> impl Iterator<Item = &OverlayEntry> {
        debug_assert!(
            self.by_cell == cell_slots(&self.entries),
            "the overlay cell index disagrees with its entries"
        );
        let mut slots: Vec<usize> = match window {
            CellWindow::Whole => (0..self.entries.len()).collect(),
            CellWindow::Bands { .. } => window
                .rows()
                .into_iter()
                .flat_map(|(first, last)| first..=last)
                .filter_map(|ry| window.row(ry).map(|row| (ry, row)))
                .flat_map(|(ry, (first, last))| {
                    self.by_cell
                        .range((ry, first, 0)..=(ry, last, usize::MAX))
                        .map(|&(_, _, slot)| slot)
                })
                .collect(),
        };
        slots.sort_unstable();
        slots.into_iter().map(|slot| &self.entries[slot])
    }

    pub(crate) fn iter(&self) -> std::slice::Iter<'_, OverlayEntry> {
        self.entries.iter()
    }

    pub(crate) fn as_slice(&self) -> &[OverlayEntry] {
        &self.entries
    }
}

fn cell_slots(entries: &[OverlayEntry]) -> BTreeSet<(u16, u16, usize)> {
    entries
        .iter()
        .enumerate()
        .map(|(slot, entry)| (entry.ry, entry.rx, slot))
        .collect()
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    fn entry(rx: u16, ry: u16, id: u8, frame: u8) -> OverlayEntry {
        OverlayEntry {
            rx,
            ry,
            overlay_id: id,
            frame,
        }
    }

    #[test]
    fn overlay_render_index_preserves_source_dynamic_tombstone_and_restore_order() {
        let mut index = OverlayRenderIndex::default();

        index.replace_from_source(vec![entry(5, 5, 10, 0), entry(3, 3, 11, 0)]);
        let coords: Vec<_> = index.iter().map(|e| (e.rx, e.ry)).collect();
        assert_eq!(coords, vec![(5, 5), (3, 3)]);

        assert_eq!(
            index.upsert_occupied(vec![entry(9, 9, 20, 1), entry(1, 1, 21, 2)]),
            2
        );
        let coords: Vec<_> = index.iter().map(|e| (e.rx, e.ry)).collect();
        assert_eq!(coords, vec![(5, 5), (3, 3), (9, 9), (1, 1)]);

        assert_eq!(index.upsert_occupied(vec![entry(3, 3, 12, 4)]), 1);
        let third = &index.as_slice()[1];
        assert_eq!(
            (third.rx, third.ry, third.overlay_id, third.frame),
            (3, 3, 12, 4)
        );
        assert_eq!(index.as_slice().len(), 4);

        assert_eq!(index.upsert_occupied(vec![entry(9, 9, 30, 0)]), 1);
        assert_eq!(index.as_slice()[2].overlay_id, 30);

        let restored = vec![entry(5, 5, 10, 0), entry(7, 7, 40, 0), entry(2, 2, 41, 0)];
        index.upsert_occupied(restored);
        let coords: Vec<_> = index.iter().map(|e| (e.rx, e.ry)).collect();
        assert_eq!(coords, vec![(5, 5), (3, 3), (9, 9), (1, 1), (7, 7), (2, 2)]);
    }

    #[test]
    fn window_query_keeps_index_order_after_removal() {
        let mut index = OverlayRenderIndex::default();
        index.replace_from_source(vec![
            entry(6, 2, 1, 0),
            entry(2, 6, 1, 0),
            entry(4, 4, 1, 0),
            entry(40, 40, 1, 0),
        ]);
        assert_eq!(index.upsert_occupied(vec![entry(3, 3, 1, 0)]), 1);
        assert_eq!(index.remove_cells(&[(2, 6)]), 1);
        assert_eq!(index.upsert_occupied(vec![entry(4, 4, 2, 0)]), 1);
        let window = CellWindow::Bands {
            diff: (-5, 5),
            sum: (0, 12),
        };
        let found: Vec<_> = index
            .entries_in(window)
            .map(|e| (e.rx, e.ry, e.overlay_id))
            .collect();
        assert_eq!(found, [(6, 2, 1), (4, 4, 2), (3, 3, 1)]);
    }
}
