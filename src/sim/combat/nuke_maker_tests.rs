use super::nuke_maker;
use crate::map::resolved_terrain::{ResolvedTerrainCell, test_flat_cell, test_grid};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::house_state::HouseState;
use crate::sim::projectile::{
    ProjectileDetonation, ProjectileDetonationReason, ProjectileTarget, ProjectileTrajectory,
};
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn rules(altitude: i32, damage: i32, speed: i32) -> RuleSet {
    let text = format!(
        "[InfantryTypes]\n[VehicleTypes]\n0=CARRIER\n[AircraftTypes]\n[BuildingTypes]\n\
         [CARRIER]\nStrength=100\nSpeed=4\nPrimary=NukeCarrier\nSecondary=NukePayload\n\
         [NukeCarrier]\nProjectile=GiantNukeUp\nSpeed=100\nWarhead=NukeMaker\n\
         [NukePayload]\nDamage={damage}\nProjectile=GiantNukeDown\nWarhead=NUKE\n\
         [GiantNukeUp]\nArm=2\nAcceleration=1\nVertical=yes\nDetonationAltitude={altitude}\n\
         [GiantNukeDown]\nArm=2\nAcceleration=1\nVertical=yes\nDetonationAltitude=30000\n\
         [Warheads]\n0=NukeMaker\n1=NUKE\n[NukeMaker]\nNukeMaker=yes\n[NUKE]\nCellSpread=1\n"
    );
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
    rules.set_weapon_speed_for_test("NukePayload", speed);
    rules
}
