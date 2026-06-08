use std::collections::BTreeSet;

#[derive(Debug, Default, Clone)]
pub struct DirtyCells {
    radar: Vec<(u16, u16)>,
    radar_generation: u64,

    radar_index: BTreeSet<(u16, u16)>,
    #[cfg(any(test, feature = "test-support"))]
    tactical: Vec<(u16, u16)>,
}

impl DirtyCells {

    pub fn radar(&self) -> &[(u16, u16)] {
        &self.radar
    }

    pub fn radar_generation(&self) -> u64 {
        self.radar_generation
    }

    pub(crate) fn mark_radar(&mut self, cells: impl IntoIterator<Item = (u16, u16)>) {
        let mut changed = false;
        for cell in cells {
            if self.radar_index.insert(cell) {
                self.radar.push(cell);
                changed = true;
            }
        }
        if changed {
            self.radar_generation = self.radar_generation.wrapping_add(1);
        }
    }

    pub(crate) fn take_radar(&mut self) -> Vec<(u16, u16)> {
        self.radar_index.clear();
        std::mem::take(&mut self.radar)
    }

    pub(crate) fn mark_tactical(&mut self, cell: (u16, u16)) {
        #[cfg(any(test, feature = "test-support"))]
        self.tactical.push(cell);
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = cell;
    }

    pub(crate) fn mark_tactical_once(&mut self, cell: (u16, u16)) {
        #[cfg(any(test, feature = "test-support"))]
        if !self.tactical.contains(&cell) {
            self.tactical.push(cell);
        }
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = cell;
    }

    pub(crate) fn mark_cell(&mut self, cell: (u16, u16)) {
        self.mark_tactical(cell);
        self.mark_radar([cell]);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tactical_for_test(&self) -> &[(u16, u16)] {
        &self.tactical
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_radar_for_test(&mut self) {
        self.radar.clear();
        self.radar_index.clear();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_tactical_for_test(&mut self) {
        self.tactical.clear();
    }
}
