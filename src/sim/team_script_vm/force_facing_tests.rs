use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::components::DriveCoord;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::team_script_vm::TeamScriptDefinition;
use serde_json::Value;

fn kind(name: &str) -> LocomotorKind {
    match name {
        "drive" => LocomotorKind::Drive,
        "ship" => LocomotorKind::Ship,
        "walk" => LocomotorKind::Walk,
        "fly" => LocomotorKind::Fly,
        "hover" => LocomotorKind::Hover,
        "jumpjet" => LocomotorKind::Jumpjet,
        "teleport" => LocomotorKind::Teleport,
        "rocket" => LocomotorKind::Rocket,
        _ => panic!("unknown corpus locomotor {name}"),
    }
}

#[test]
fn retail_all01_facing_scripts_reach_the_shared_turn_owner() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let map =
        crate::map::map_file::MapFile::from_bytes(assets.get_ref("ALL01UMD.MAP").unwrap()).unwrap();
    let registry = crate::rules::team_ai_ini::TeamAiIniRegistry::load_retail(
        &assets,
        &map.ini,
        RulePolicy::stock_campaign(),
    )
    .unwrap();
    let scripts: Vec<_> = registry
        .scripts
        .iter()
        .filter(|script| script.actions.iter().any(|action| action.action_id == 42))
        .collect();
    assert!(!scripts.is_empty(), "ALL01 registers facing scripts");
    for ares_way in [false, true] {
        assert!(action_is_ported(42, ares_way));
    }

    assert!(
        scripts
            .iter()
            .flat_map(|script| &script.actions)
            .filter(|action| action.action_id == 42)
            .all(|action| (0..=7).contains(&action.argument))
    );
}
