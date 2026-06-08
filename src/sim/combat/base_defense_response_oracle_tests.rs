use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;
use serde_json::Value;

fn install_supplied_base_defense_team(sim: &mut Simulation, member: u64) {
    use crate::rules::object_type::ObjectCategory;
    use crate::rules::team_ai_ini::TeamAiDefinitionSource;
    use crate::sim::team_script_vm::{
        TeamMemberTypeIdentity, TeamScriptDefinition, TeamScriptMember, TeamTaskForceDefinition,
        TeamTaskForceEntry, TeamTypeDefinition,
    };
    let entity = sim.substrate.entities.get(member).unwrap();
    let owner = entity.owner();
    let member_type = TeamMemberTypeIdentity {
        category: ObjectCategory::Vehicle,
        id: entity.type_ref(),
    };
    let name = sim.interner.intern(&format!("CORPUS_TEAM_{member}"));
    sim.team_script_vm.register_script(TeamScriptDefinition {
        id: name,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: Vec::new(),
    });
    sim.team_script_vm
        .register_task_force(TeamTaskForceDefinition {
            id: name,
            source: TeamAiDefinitionSource::FixedAimd,
            group: -1,
            entries: vec![TeamTaskForceEntry {
                member_type,
                count: 1,
            }],
        });
    sim.team_script_vm.register_team_type(TeamTypeDefinition {
        id: name,
        script_id: name,
        task_force_id: name,
        priority: 0,
        is_base_defense: true,
        suicide: false,
        aggressive: false,
        combined_movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
        base_zone_relation_enforced: false,
        transport_crossing_required: false,
    });
    sim.team_script_vm.create_team_from_type(
        owner,
        name,
        &[TeamScriptMember {
            entity_id: member,
            member_type,
        }],
        0,
    );
}

fn signed(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn coord(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| signed(&value[axis]))
}

fn responder_id(value: &Value) -> u64 {
    value
        .as_u64()
        .unwrap_or_else(|| value.as_str().unwrap().parse().unwrap())
}

fn supplied_ini(input: &Value) -> IniFile {
    let mut text = String::new();
    for (section, keys) in input.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, raw) in keys.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", raw.as_str().unwrap()));
        }
    }
    IniFile::from_str(&text)
}

fn assert_response_rules(rules: &RuleSet, native: &Value) {
    let general = &rules.general;
    assert_eq!(
        general.computer_base_defense_response,
        signed(&native["computer_base_defense_response"])
    );
    assert_eq!(
        general.threat_per_occupant,
        signed(&native["threat_per_occupant"])
    );
    assert_eq!(
        general.suspend_priority,
        signed(&native["suspend_priority"])
    );
    assert_eq!(
        format!("{:016X}", general.base_defense_delay_minutes.to_bits()),
        native["base_defense_delay_bits"].as_str().unwrap()
    );
    assert_eq!(
        format!("{:016X}", general.suspend_delay_minutes.to_bits()),
        native["suspend_delay_bits"].as_str().unwrap()
    );
}
