use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::rng::SimRng;
use serde_json::{Value, json};

fn number(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn category(value: &Value) -> ObjectCategory {
    match value.as_str().unwrap() {
        "Vehicle" => ObjectCategory::Vehicle,
        "Infantry" => ObjectCategory::Infantry,
        "Aircraft" => ObjectCategory::Aircraft,
        "Building" => ObjectCategory::Building,
        other => panic!("unrecognized original fixture category {other}"),
    }
}

fn registry(category: ObjectCategory) -> &'static str {
    match category {
        ObjectCategory::Vehicle => "VehicleTypes",
        ObjectCategory::Infantry => "InfantryTypes",
        ObjectCategory::Aircraft => "AircraftTypes",
        ObjectCategory::Building => "BuildingTypes",
    }
}

fn rules_for_types(types: &[Value]) -> RuleSet {
    let mut layers = RulesLayerStack::new(IniFile::empty());

    for ty in types {
        let id = ty["id"].as_str().unwrap();
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(&format!(
                "[{}]\n0={id}\n[{id}]\nTechLevel={}\n",
                registry(category(&ty["category"])),
                number(&ty["tech_level"])
            )),
        );
    }
    RuleSet::from_rules_layers(&layers).unwrap()
}

fn rng_hash(hex: &str) -> String {
    let bytes: Vec<_> = hex
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    crate::util::sha256::sha256_hex(&bytes)
}

fn rng_hashes(sim: &Simulation) -> Value {
    json!({
        "scenario": rng_hash(&sim.scenario_rng.native_state_hex()),
        "main": rng_hash(&sim.main_rng.native_state_hex()),
        "mapgen": rng_hash(&sim.mapgen_rng.native_state_hex()),
    })
}

fn apply(sim: &mut Simulation, rules: &RuleSet, raw: &str) -> bool {
    let entry = crate::map::actions::parse_actions(&IniFile::from_str(&format!(
        "[Actions]\nTEST=1,{raw}\n"
    )))
    .remove("TEST")
    .unwrap()
    .entries()[0]
        .clone();
    let action = RuntimeDefinitions::default().resolve_action(entry, None, None, None);
    sim.apply_live_trigger_action(
        &action,
        TriggerActionContext {
            live_index: None,
            incoming_house: None,
            input: TagEventInput::default(),
        },
        &mut Vec::new(),
        rules,
        None,
        &mut FrameEffects::default(),
    )
}

#[test]
fn type_tech_level_snapshot_rejects_an_unresolved_constructor_identity() {
    let rules = rules_for_types(&[]);
    let mut sim = Simulation::with_seed(0);
    let object = crate::rules::object_type::ObjectType::from_ini_section(
        "MissingNativeType",
        &crate::rules::ini_parser::IniSection::new("MissingNativeType".to_string()),
        ObjectCategory::Vehicle,
    );
    sim.supply_object_tech_level_for_test(&object, 1);
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "TechLevel", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    assert!(matches!(
        restored.validate_type_tech_levels(&rules),
        Err(crate::sim::snapshot::SnapshotRestoreError::InvalidTypeTechLevels { .. })
    ));
}

#[path = "trigger_runtime_type_tech_level_production_tests.rs"]
mod production_tests;
