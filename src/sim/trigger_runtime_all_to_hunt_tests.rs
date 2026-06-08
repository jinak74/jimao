use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::team_script_vm::create_team;
use crate::sim::world::house_by_country_index;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::{combat::Health, game_entity::GameEntity, house_state::HouseState};
use serde_json::Value;

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap().try_into().unwrap()
}
