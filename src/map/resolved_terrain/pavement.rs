use super::*;
use crate::map::bridge_pavement::DAMAGED_PAVEMENT;

impl ResolvedTerrainGrid {
    pub fn pavement_damaged_at(&self, rx: u16, ry: u16) -> bool {
        self.cell(rx, ry)
            .is_some_and(|cell| cell.bridge_facts.raw_flags & DAMAGED_PAVEMENT != 0)
    }

    pub fn write_pavement_flags(&mut self, cell: NativeCellIdentity, flags: u32) {

        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].bridge_facts.raw_flags = flags,
            NativeCellIdentity::Dummy => self.shared_cell_dummy.write_raw_flags(flags),
        }
    }

    pub(crate) fn pavement_gate(&self, cell: NativeCellIdentity) -> bool {
        let NativeCellIdentity::Real(index) = cell else {
            return false;
        };
        let cell = &self.cells[index];
        if self.tile_registry_len.is_none() {

            return cell.has_damaged_data;
        }
        self.native_tmp_has_damaged_data(cell.final_tile_index, cell.final_sub_tile)
            .unwrap_or_else(|| {
                log::error!(
                    "pavement update lacks resident pristine tile {}",
                    cell.final_tile_index
                );
                false
            })
    }
}
