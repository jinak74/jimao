const EMPTY_DIRTY_RANGE: std::ops::Range<usize> = std::ops::Range {
    start: usize::MAX,
    end: 0,
};

#[derive(Debug)]
pub(super) struct SearchTable<T> {

    written: Vec<u64>,

    dirty: std::ops::Range<usize>,
    values: Vec<T>,
}

impl<T> Default for SearchTable<T> {
    fn default() -> Self {
        Self {
            written: Vec::new(),
            dirty: EMPTY_DIRTY_RANGE,
            values: Vec::new(),
        }
    }
}

impl<T: Copy> SearchTable<T> {

    pub(super) fn begin(&mut self, len: usize, blank: T) {
        if self.values.len() < len {
            self.values.resize(len, blank);
        }
        let end = self.dirty.end.min(self.written.len());
        self.written[self.dirty.start.min(end)..end].fill(0);
        self.dirty = EMPTY_DIRTY_RANGE;
        self.written.resize(len.div_ceil(64), 0);
    }

    pub(super) fn contains(&self, index: usize) -> bool {
        self.written[index / 64] >> (index % 64) & 1 != 0
    }

    pub(super) fn get(&self, index: usize) -> Option<T> {
        self.contains(index).then(|| self.values[index])
    }

    pub(super) fn set(&mut self, index: usize, value: T) {
        let word = index / 64;
        self.written[word] |= 1 << (index % 64);
        self.dirty = self.dirty.start.min(word)..self.dirty.end.max(word + 1);
        self.values[index] = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn with_all(values: Vec<T>) -> Self {
        let words = values.len().div_ceil(64);
        Self {
            written: vec![u64::MAX; words],
            dirty: 0..words,
            values,
        }
    }
}

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
mod tests {
    use super::SearchTable;

    #[test]
    fn entries_in_neighbouring_words_stay_apart() {
        let mut table = SearchTable::default();
        table.begin(200, 0u16);
        for index in [0, 63, 64, 127, 199] {
            table.set(index, index as u16 + 1);
        }
        for index in 0..200 {
            let written = [0, 63, 64, 127, 199].contains(&index);
            assert_eq!(
                table.get(index),
                written.then_some(index as u16 + 1),
                "{index}"
            );
        }

        table.begin(64, 0);
        assert!((0..64).all(|index| !table.contains(index)));
        table.begin(200, 0);
        assert!((0..200).all(|index| !table.contains(index)));
    }

    #[test]
    fn a_search_clears_what_the_last_one_wrote() {
        let mut table = SearchTable::default();
        table.begin(1000, 0u8);
        table.set(700, 1);
        table.set(130, 2);
        table.begin(1000, 0);
        assert!((0..1000).all(|index| !table.contains(index)));
        let mut whole = SearchTable::with_all(vec![5u8; 300]);
        whole.begin(300, 0);
        assert!((0..300).all(|index| !whole.contains(index)));
    }
}
