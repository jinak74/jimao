use super::*;
use crate::rules::{
    ini_parser::IniFile,
    native_processing::{NativeRulesRegistryState, RulesLayerStack},
    ruleset::RuleSet,
};
use serde_json::Value;

fn ini(sections: &Value) -> IniFile {
    let mut result = IniFile::empty();
    for (name, keys) in sections.as_object().unwrap() {
        let mut section = IniSection::new(name.clone());
        for (key, value) in keys.as_object().unwrap() {
            section.set(key, value.as_str().unwrap());
        }
        result.replace_first_section(section);
    }
    result
}

fn assert_config(config: RecoilConfig, expected: &Value) {
    assert_eq!(config.enabled(), expected["enabled"].as_bool().unwrap());
    for (control, name) in config.controls().into_iter().zip(["turret", "barrel"]) {
        let expected: Vec<_> = expected[name]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        assert_eq!(control.parameters().as_slice(), expected);
    }
}

#[test]
fn recoil_retained_configuration_participates_in_restore_fingerprint() {
    let mut rules = Vec::new();
    for earlier in [
        "[BuildingTypes]\n0=GTGCAN\n[GTGCAN]\nTurretRecoil=yes\nBarrelTravel=8\n",
        "[BuildingTypes]\n0=GTGCAN\n",
    ] {
        let processed = RulesLayerStack::new(IniFile::from_str(earlier))
            .process()
            .unwrap();
        let (_, trace) = processed.into_ini_and_native_type_construction_trace();
        let processed = RulesLayerStack::new(IniFile::empty())
            .process_with_fixed_art_and_registry_state(
                &IniFile::empty(),
                trace.into_registry_state_discarding_events(),
            )
            .unwrap();
        rules.push(RuleSet::from_processed_rules(&processed).unwrap());
    }
    assert_eq!(rules[0].source_ini_hash(), rules[1].source_ini_hash());
    assert_ne!(
        rules[0].simulation_config_hash(),
        rules[1].simulation_config_hash()
    );
}
