use super::*;
use crate::assets::mix_archive::MixArchive;
use crate::map::map_file::MapFile;
use crate::map::resolved_terrain::{ResolvedTerrainCell, test_flat_cell, test_grid};
use crate::map::waypoints::Waypoint;
use crate::rules::ini_parser::IniFile;
use crate::rules::process_owner::NativeScenarioRulesPrefix;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::RAD_NO_ATTACKER;
use crate::sim::projectile::{ProjectileTarget, ProjectileTrajectory};
use crate::sim::world::intern_rule_type_ids;
use crate::util::sha256::sha256_hex;
use serde_json::Value;
use std::collections::HashMap;

fn integer(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn velocity_bits(value: &Value) -> [u64; 3] {
    std::array::from_fn(|i| u64::from_str_radix(value[i].as_str().unwrap(), 16).unwrap())
}

fn run(sim: &mut Simulation, rules: &RuleSet, entry: crate::map::actions::ActionEntry) -> bool {
    let house = sim.interner.intern("Americans");
    let action = RuntimeDefinitions::default().resolve_action(entry, None, None, None);
    sim.apply_live_trigger_action(
        &action,
        TriggerActionContext {
            live_index: None,
            incoming_house: Some(house),
            input: TagEventInput::default(),
        },
        &mut Vec::new(),
        rules,
        None,
        &mut FrameEffects::default(),
    )
}
