use crate::map::bridge_facts::BridgeFlags;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, BRIDGE_DECK_HEIGHT_LEVELS};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ListLayer {
    #[default]
    Ground,
    Bridge,
}

#[derive(Debug, Clone, Copy)]
pub struct CellBridgeView {

    pub level: i8,

    pub flags: BridgeFlags,
}

impl CellBridgeView {

    pub(crate) fn from_query(cells: &NativeCellQuery<'_>, cell: NativeCellIdentity) -> Self {
        Self::from_fields(cells.ground_fields(cell).0, cells.flags(cell))
    }

    pub(crate) fn from_cell_ref(cell: &crate::sim::cell_rect::CellRef<'_>) -> Self {
        Self::from_fields(cell.signed_level() as u8, cell.bridge_flags_0x1180())
    }

    fn from_fields(level: u8, raw_flags: u32) -> Self {
        CellBridgeView {
            level: level as i8,
            flags: BridgeFlags(raw_flags),
        }
    }

    #[inline]
    pub fn is_bridge_cell(&self) -> bool {
        self.flags.structural()
    }

    #[inline]
    pub fn is_anchor(&self) -> bool {
        self.flags.anchor()
    }

    #[inline]
    pub fn effective_height(&self) -> i32 {
        self.level as i32
            + if self.is_anchor() {
                BRIDGE_DECK_HEIGHT_LEVELS
            } else {
                0
            }
    }

    #[inline]
    pub fn aoe_object_layer(&self, impact_z_leptons: i32, floor_z_leptons: i32) -> ListLayer {
        if self.is_bridge_cell()
            && impact_z_leptons > floor_z_leptons.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS / 2)
        {
            ListLayer::Bridge
        } else {
            ListLayer::Ground
        }
    }

}
