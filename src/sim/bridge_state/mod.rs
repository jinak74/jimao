pub(crate) mod damage_dispatch;
pub(crate) mod gap_restamp;
pub(crate) mod occupants;
pub mod ordinary;
pub(crate) mod ordinary_damage;
pub(crate) mod ordinary_repair;
pub(crate) mod publication;
pub mod ramp_repair;
mod record_scan;
pub(crate) mod repair_query;
pub(crate) mod rim;
mod zone_activation;

use crate::map::bridge_facts::{BRIDGE_FLAG_DESTROYED_OR_RAMP, BRIDGE_FLAG_STRUCTURAL};
use crate::map::resolved_terrain::ResolvedTerrainGrid;

const HIGH_BRIDGE_START_SUBTILE: [i32; 16] = [7, 7, -1, 7, 7, -1, 4, 4, 4, 4, 4, 2, 2, 2, 2, 2];
const HIGH_BRIDGE_WALK_DIRECTION: [i32; 16] = [2, 2, -1, 4, 4, -1, 2, 2, 2, 2, 2, 4, 4, 4, 4, 4];
const HIGH_BRIDGE_END_SUBTILE: [i32; 16] = [-1, -1, 4, -1, -1, 2, 4, 4, 4, 4, 4, 2, 2, 2, 2, 2];

pub use crate::map::bridge_facts::Axis;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageState {

    Healthy { variant: u8 },

    Damaged,

    PartialCollapseA,

    PartialCollapseB,
}

impl DamageState {

    pub fn from_state_byte(byte: u8) -> Option<Self> {
        match byte {
            0..=5 => Some(DamageState::Healthy { variant: byte }),
            6 => Some(DamageState::Damaged),
            7 => Some(DamageState::PartialCollapseA),
            8 => Some(DamageState::PartialCollapseB),
            9..=14 => Some(DamageState::Healthy { variant: byte - 9 }),
            0xF => Some(DamageState::Damaged),
            0x10 => Some(DamageState::PartialCollapseB),
            0x11 => Some(DamageState::PartialCollapseA),
            _ => None,
        }
    }
}

pub fn cell_render_state(
    overlay: &crate::sim::overlay_grid::OverlayCell,
    raw_flags: u32,
) -> Option<(DamageState, Axis)> {
    let state = overlay.overlay_data;
    let overlay = overlay.overlay_id?;

    let axis = [ramp_repair::Family::Low, ramp_repair::Family::High]
        .into_iter()
        .find_map(|family| ordinary::axis(i32::from(overlay), family))
        .unwrap_or(if state <= 8 { Axis::NS } else { Axis::EW });
    let render = match overlay {
        0x4A..=0x4D => DamageState::Healthy {
            variant: overlay - 0x4A,
        },
        0x4E..=0x52 => DamageState::Damaged,
        0x53..=0x56 => DamageState::Healthy {
            variant: overlay - 0x53,
        },
        0x57..=0x5B => DamageState::Damaged,
        0x64 | 0x65 => return None,
        0xCD..=0xD0 => DamageState::Healthy {
            variant: overlay - 0xCD,
        },
        0xD1..=0xD5 => DamageState::Damaged,
        0xD6..=0xD9 => DamageState::Healthy {
            variant: overlay - 0xD6,
        },
        0xDA..=0xDE => DamageState::Damaged,
        0xE7 | 0xE8 | 0xFF => return None,
        _ => {
            if state == 0
                && raw_flags & (BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DESTROYED_OR_RAMP)
                    == BRIDGE_FLAG_DESTROYED_OR_RAMP
            {
                return None;
            }
            DamageState::from_state_byte(state)?
        }
    };
    Some((render, axis))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    DamageA,
    DamageB,
    CollapseA,
    CollapseB,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BridgeDamageEvent {
    pub rx: u16,
    pub ry: u16,
    pub damage: i32,

    pub warhead_ref: crate::sim::intern::InternedId,

    pub is_ion_cannon: bool,

    pub impact_z_leptons: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchPath {

    HighStateMachine,

    LowStateMachine,

    LowDirect,

    HighDirect,
}

impl DispatchPath {

    pub fn is_state_machine(self) -> bool {
        matches!(
            self,
            DispatchPath::HighStateMachine | DispatchPath::LowStateMachine
        )
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub enum BridgeRecordKind {
    #[default]
    High,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BridgeEndpointRecord {

    pub endpoint_a: (u16, u16),

    pub endpoint_b: (u16, u16),

    pub active: bool,

    #[serde(default)]
    pub bridge_kind: BridgeRecordKind,
}

impl BridgeEndpointRecord {
    pub fn is_high(&self) -> bool {
        self.bridge_kind == BridgeRecordKind::High
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct BridgeRuntimeState {

    bridge_strength: i32,
    endpoint_records: Vec<BridgeEndpointRecord>,

    #[serde(default)]
    native_zone_source_size: Option<(i32, i32)>,

    bridge_destroyable_flag: bool,
}

impl BridgeRuntimeState {

    pub fn from_resolved_terrain_with_map_size(
        terrain: &ResolvedTerrainGrid,
        destroyable: bool,
        bridge_strength: i32,
        size: (i32, i32),
    ) -> Self {
        Self::build_from_terrain(terrain, destroyable, bridge_strength, Some(size))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_resolved_terrain(
        terrain: &ResolvedTerrainGrid,
        destroyable: bool,
        bridge_strength: i32,
    ) -> Self {
        Self::build_from_terrain(terrain, destroyable, bridge_strength, None)
    }

    fn build_from_terrain(
        terrain: &ResolvedTerrainGrid,
        destroyable: bool,
        bridge_strength: i32,
        size: Option<(i32, i32)>,
    ) -> Self {
        Self {
            bridge_strength,
            endpoint_records: record_scan::compute_bridge_endpoints(terrain, size),
            native_zone_source_size: size,
            bridge_destroyable_flag: destroyable,
        }
    }

    pub fn bridge_strength(&self) -> i32 {
        self.bridge_strength
    }

    pub fn is_destroyable(&self) -> bool {
        self.bridge_destroyable_flag
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_set_endpoint_records(&mut self, records: Vec<BridgeEndpointRecord>) {
        self.endpoint_records = records;
    }

    pub fn endpoint_records(&self) -> &[BridgeEndpointRecord] {
        &self.endpoint_records
    }

    pub(crate) fn native_zone_source_size(&self) -> Option<(i32, i32)> {
        self.native_zone_source_size
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests;
