use serde_json::Value;

use super::*;
use crate::sim::ai_team_creation::tests::{ai_trigger, dword, flag, index};
use crate::sim::intern::StringInterner;

fn bits(value: &Value) -> NativeF64Bits {
    NativeF64Bits::from_bits(value.as_u64().unwrap())
}

fn feedback_rules(row: &Value) -> AiTriggerFeedbackRules {
    let or = |key: &str, value: f64| {
        row.get(key)
            .map_or(NativeF64Bits::from_bits(value.to_bits()), bits)
    };
    AiTriggerFeedbackRules {
        success_weight_delta: or("success_delta", 20.0),
        failure_weight_delta: or("failure_delta", -50.0),
        track_record_coefficient: or("coefficient", 1.0),
    }
}

fn state(record: &AiTriggerTrackRecord) -> (u64, i32, i32) {
    (record.weight.bits(), record.successes, record.attempts)
}

fn native_state(result: &Value) -> (u64, i32, i32) {
    (
        result["weight"].as_u64().unwrap(),
        dword(&result["successes"]),
        dword(&result["attempts"]),
    )
}

fn one_team(interner: &mut StringInterner, frame: i32) -> (TeamScriptVm, u64, Vec<InternedId>) {
    let mut vm = TeamScriptVm::default();
    let script = interner.intern("SCRIPT");
    let task_force = interner.intern("TASKFORCE");
    vm.register_script(TeamScriptDefinition {
        id: script,
        actions: Vec::new(),
        source: TeamAiDefinitionSource::FixedAimd,
    });
    vm.register_task_force(TeamTaskForceDefinition {
        id: task_force,
        group: -1,
        entries: Vec::new(),
        source: TeamAiDefinitionSource::FixedAimd,
    });
    let team_types: Vec<InternedId> = (0..3)
        .map(|slot| {
            let id = interner.intern(&format!("TEAMTYPE{slot}"));
            vm.register_team_type(TeamTypeDefinition {
                id,
                script_id: script,
                task_force_id: task_force,
                priority: 0,
                is_base_defense: false,
                suicide: false,
                aggressive: false,
                combined_movement_zone: MovementZone::Normal,
                base_zone_relation_enforced: false,
                transport_crossing_required: false,
            });
            id
        })
        .collect();
    let owner = interner.intern("OWNER");
    let team = vm
        .construct_team(
            team_types[0],
            owner,
            TeamLimitScope::PerHouse,
            frame,
            false,
            None,
        )
        .unwrap();
    (vm, team, team_types)
}


#[test]
fn an_infinite_track_record_coefficient_drops_a_failed_weight_to_its_minimum() {
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nAITriggerTrackRecordCoefficient=1e999\n",
        ))
        .unwrap();
    let feedback = AiTriggerFeedbackRules::new(&rules.general);
    let [minimum, maximum] = [10.0f64, 70.0].map(|value| NativeF64Bits::from_bits(value.to_bits()));
    let mut record = AiTriggerTrackRecord {
        weight: NativeF64Bits::from_bits(50.0f64.to_bits()),
        successes: 1,
        attempts: 2,
    };
    record.record(false, [minimum, maximum], &feedback);
    assert_eq!(state(&record), (minimum.bits(), 1, 3));
}
