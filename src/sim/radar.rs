use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

pub fn has_radar_for_owner(sim: &Simulation, _rules: &RuleSet, owner: &str) -> bool {
    let Some(owner_id) = sim.interner.get(owner) else {
        return false;
    };
    crate::sim::power_system::has_active_radar(sim.power_states.as_map(), owner_id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum RadarEventType {
    Combat = 0,
    Noncombat = 1,
    Dropzone = 2,
    BaseUnderAttack = 3,
    HarvesterUnderAttack = 4,
    EnemyObjectSensed = 5,
    UnitReady = 6,
    UnitLost = 7,
    UnitRepaired = 8,
    SpyInfiltration = 9,
    BuildingCaptured = 10,
    BeaconPlaced = 11,
    ConstructionComplete = 12,
    ImpactSilent = 13,
    BridgeRepaired = 14,
    StructureAbandoned = 15,
    AllyUnderAttack = 16,
}

impl TryFrom<i32> for RadarEventType {
    type Error = ();

    fn try_from(index: i32) -> Result<Self, Self::Error> {
        Ok(match index {
            0 => Self::Combat,
            1 => Self::Noncombat,
            2 => Self::Dropzone,
            3 => Self::BaseUnderAttack,
            4 => Self::HarvesterUnderAttack,
            5 => Self::EnemyObjectSensed,
            6 => Self::UnitReady,
            7 => Self::UnitLost,
            8 => Self::UnitRepaired,
            9 => Self::SpyInfiltration,
            10 => Self::BuildingCaptured,
            11 => Self::BeaconPlaced,
            12 => Self::ConstructionComplete,
            13 => Self::ImpactSilent,
            14 => Self::BridgeRepaired,
            15 => Self::StructureAbandoned,
            16 => Self::AllyUnderAttack,
            _ => return Err(()),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadarEventRequest {
    pub event_type: RadarEventType,

    pub rx: u16,
    pub ry: u16,
}

impl RadarEventRequest {
    pub const fn new(event_type: RadarEventType, rx: u16, ry: u16) -> Self {
        Self { event_type, rx, ry }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    use crate::rules::ini_parser::IniFile;

    use crate::sim::world::Simulation;

    fn make_rules_with_radar() -> RuleSet {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=GARADR\n1=GAPOWR\n\
             [GARADR]\nName=Radar\nRadar=yes\nPower=-40\nFoundation=2x2\n\
             [GAPOWR]\nName=Power Plant\nStrength=100\nPower=200\nFoundation=2x2\n",
        );
        RuleSet::from_ini(&ini).expect("radar test rules")
    }

}
