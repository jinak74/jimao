mod harvest_mission;
#[cfg(all(test, tests_sim_h_o))]
pub mod miner_dock;
pub(crate) mod miner_system;
pub(crate) mod ore_scan;
mod refinery_dock;
mod store;
pub(crate) use refinery_dock::UnloadImage;
pub(crate) use store::MinerStore;

#[cfg(all(test, tests_sim_h_o))]
#[path = "outbound_drive_tests.rs"]
mod outbound_drive_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "pad_nudge_tests.rs"]
mod pad_nudge_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "no_ore_park_tests.rs"]
mod no_ore_park_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "refinery_reach_tests.rs"]
mod refinery_reach_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "store_tests.rs"]
mod store_tests;

pub(crate) use self::harvest_mission::mission_harvest;
pub(crate) use self::miner_system::extract_bale;
pub(crate) use self::refinery_dock::{
    clear_unload_anim_for_destination, clear_unload_latch, drain_first_slot, mission_unload,
    pay_refinery_owner, per_cell_release_dock_contact,
};

use crate::rules::object_type::ObjectType;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ResourceType {
    Ore,
    Gem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MinerKind {

    War,

    Chrono,

    Slave,

    Inactive,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum MinerState {

    SearchOre = 0,

    Harvest = 1,

    ReturnToRefinery = 2,

    Dock = 3,

    WaitNoOre = 4,
}

impl MinerState {

    #[inline]
    pub fn cursor(self) -> u32 {
        self as u32
    }

    pub fn from_cursor(raw: u32) -> Option<Self> {
        Some(match raw {
            0 => Self::SearchOre,
            1 => Self::Harvest,
            2 => Self::ReturnToRefinery,
            3 => Self::Dock,
            4 => Self::WaitNoOre,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CargoBale {

    pub tiberium_type: crate::rules::tiberium_type::TiberiumTypeId,

    pub resource_type: ResourceType,
    pub value: u16,
}

pub(crate) fn add_amount(hold: &mut Vec<CargoBale>, bale: CargoBale, amount: u16) {
    hold.extend(std::iter::repeat_n(bale, usize::from(amount)));
}

impl CargoBale {

    fn from_reduction(
        reduction: crate::sim::tiberium::ReduceTiberiumOutcome,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<Self> {
        if reduction.removed_amount == 0 {
            return None;
        }
        Self::of_type(reduction.tiberium_type?, reduction.resource_type?, rules)
    }

    pub fn of_type(
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId,
        resource_type: ResourceType,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<Self> {
        let ty = rules.tiberium_types.get(tiberium_type)?;
        Some(Self {
            tiberium_type,
            resource_type,

            value: ty.value.clamp(0, i32::from(u16::MAX)) as u16,
        })
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MinerConfig {

    pub war_miner_capacity: u16,

    pub chrono_miner_capacity: u16,
}

impl Default for MinerConfig {
    fn default() -> Self {
        Self {

            war_miner_capacity: 40,

            chrono_miner_capacity: 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Miner {
    kind: MinerKind,

    reserved_refinery: Option<u64>,

    cargo: Vec<CargoBale>,

    capacity_bales: u16,

    #[serde(default)]
    unload_active: bool,

    #[serde(default)]
    harvesting: bool,
}

impl Miner {

    pub(crate) fn is_harvesting(&self) -> bool {
        self.harvesting
    }

    pub fn new(kind: MinerKind, config: &MinerConfig, obj_storage: u16) -> Self {
        let capacity_bales = match kind {
            MinerKind::War => {
                if obj_storage > 0 {
                    obj_storage
                } else {
                    config.war_miner_capacity
                }
            }
            MinerKind::Chrono => {
                if obj_storage > 0 {
                    obj_storage
                } else {
                    config.chrono_miner_capacity
                }
            }

            MinerKind::Slave => 0,
            MinerKind::Inactive => 0,
        };
        Self {
            kind,
            reserved_refinery: None,
            cargo: Vec::with_capacity(capacity_bales as usize),
            capacity_bales,
            unload_active: false,
            harvesting: false,
        }
    }

    pub fn kind(&self) -> MinerKind {
        self.kind
    }

    pub(crate) fn rebind_type(&mut self, kind: Option<MinerKind>, object: &ObjectType) {
        self.kind = kind.unwrap_or(MinerKind::Inactive);

        self.capacity_bales = object.storage.max(0) as u16;
    }

    pub fn reserved_refinery(&self) -> Option<u64> {
        self.reserved_refinery
    }

    pub fn cargo(&self) -> &[CargoBale] {
        &self.cargo
    }

    pub(crate) fn add_bales(&mut self, bale: CargoBale, amount: u16) {
        add_amount(&mut self.cargo, bale, amount);
    }

    pub fn capacity_bales(&self) -> u16 {
        self.capacity_bales
    }

    pub fn unload_active(&self) -> bool {
        self.unload_active
    }

    pub fn harvesting(&self) -> bool {
        self.harvesting
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_cargo_for_test(&mut self, cargo: Vec<CargoBale>) {
        self.cargo = cargo;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_unload_active_for_test(&mut self, active: bool) {
        self.unload_active = active;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_harvesting_for_test(&mut self, harvesting: bool) {
        self.harvesting = harvesting;
    }

    pub fn is_full(&self) -> bool {
        self.cargo.len() as u16 >= self.capacity_bales
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cargo_value(&self) -> u32 {
        self.cargo.iter().map(|b| b.value as u32).sum()
    }
}

pub fn miner_kind_for_object(object: &ObjectType) -> Option<MinerKind> {

    if object.enslaves.is_some() {
        return Some(MinerKind::Slave);
    }

    if !object.harvester {
        return None;
    }

    if object.teleporter {
        Some(MinerKind::Chrono)
    } else {
        Some(MinerKind::War)
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    #[test]
    fn harvest_cursor_uses_the_native_numbering_for_the_states_gamemd_holds() {

        assert_eq!(MinerState::SearchOre.cursor(), 0);
        assert_eq!(MinerState::Harvest.cursor(), 1);
        assert_eq!(MinerState::ReturnToRefinery.cursor(), 2);
        assert_eq!(MinerState::Dock.cursor(), 3);
        assert_eq!(MinerState::WaitNoOre.cursor(), 4);
    }

    #[test]
    fn miner_kind_detection_is_data_driven() {
        let mut war = ObjectType::from_ini_section(
            "MODHARV",
            crate::rules::ini_parser::IniFile::from_str("[MODHARV]\nHarvester=yes\n")
                .section("MODHARV")
                .expect("section"),
            crate::rules::object_type::ObjectCategory::Vehicle,
        );
        assert_eq!(miner_kind_for_object(&war), Some(MinerKind::War));

        war.teleporter = true;
        assert_eq!(miner_kind_for_object(&war), Some(MinerKind::Chrono));

        let non_harvester = ObjectType::from_ini_section(
            "E1",
            crate::rules::ini_parser::IniFile::from_str("[E1]\nFixtureOnly=1\n")
                .section("E1")
                .expect("section"),
            crate::rules::object_type::ObjectCategory::Infantry,
        );
        assert_eq!(miner_kind_for_object(&non_harvester), None);
    }
}
