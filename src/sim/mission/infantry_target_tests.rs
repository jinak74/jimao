use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use crate::sim::world::order_actor_admits;
use crate::sim::world::order_object_token_admits;
use serde_json::Value;

fn target(label: &str) -> Option<TargetKind> {
    match label {
        "null" => None,
        "new_target" => Some(TargetKind::Entity(2)),
        "old_target" => Some(TargetKind::Entity(3)),
        _ => panic!("undeclared native target {label}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetConsumer {
    ClassSetter,
    OrderedAttack,
    ResetGuard,
    OpenToppedPassenger,
    OwnerChange,
}
