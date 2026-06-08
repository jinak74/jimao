use super::{HouseDifficulty, NormalizedSkirmishSlot, populate_launch_houses};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::snapshot::{GameSnapshot, SnapshotRestoreError};
use crate::sim::world::Simulation;
use crate::sim::world::install_session_admission;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;
use crate::skirmish_launch::{LaunchCountry, LaunchStartPosition, LaunchTeam};
use serde_json::Value;

fn generated_houses(rules: &RuleSet, native: &Value) -> Simulation {
    let mut sim = Simulation::with_seed(31);
    let slots: Vec<_> = native["houses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|house| {
            let slot = house["slot"].as_u64().unwrap() as usize;
            NormalizedSkirmishSlot {
                owner_name: if slot == 0 {
                    "Computer".to_owned()
                } else {
                    format!("Computer{slot}")
                },
                country: LaunchCountry::from_country_index(u32::from(
                    rules
                        .country_index("Russians")
                        .expect("fixture declares Russians")
                        .0,
                )),
                color_index: slot as u8,
                start_position: LaunchStartPosition::Position(slot as u8),
                team: LaunchTeam::None,
                is_human: house["generated_kind"] == "human",
                observer: false,
                controllers: Vec::new(),
                handle: None,
                difficulty: HouseDifficulty::Normal,
                commander: None,
            }
        })
        .collect();
    populate_launch_houses(&mut sim, &slots, rules);
    sim
}
