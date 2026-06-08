use super::ini_parser::IniFile;
use super::native_processing::{RulesLayerKind, RulesLayerStack};
use super::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use super::ruleset::RuleSet;
use super::sound_ini::SoundRegistry;
use serde_json::{Value, json};
use std::sync::Arc;

fn section(name: &str, keys: &Value) -> String {
    let mut text = format!("[{name}]\n");
    for (key, value) in keys.as_object().unwrap() {
        text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
    }
    text
}

fn sounds(corpus: &Value) -> SoundRegistry {
    let mut text = String::new();
    for (name, keys) in corpus["sound_registry"]["selected"].as_object().unwrap() {
        text.push_str(&section(name, keys));
    }
    SoundRegistry::from_ini(&IniFile::from_str(&text))
}

fn project(layers: &RulesLayerStack, sounds: &SoundRegistry) -> RuleSet {
    let processed = layers.process().unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.bind_type_sound_references(processed.ini(), sounds);
    rules
}

fn assert_binding(rules: &RuleSet, expected: &Value, context: &str) {
    let object = rules.object("YAREFN").unwrap();
    for (key, value) in [
        ("voice_deploy_name", json!(object.voice_deploy())),
        ("voice_undeploy_name", json!(object.voice_undeploy())),
        ("voice_harvest_name", json!(object.voice_harvest())),
        ("resource_gatherer", json!(object.resource_gatherer)),
        ("resource_destination", json!(object.resource_destination)),
    ] {
        assert_eq!(value, expected[key], "{context}: {key}");
    }
}

pub fn control_rules(corpus: &Value, input: &Value) -> RuleSet {
    let mut text = String::from("[BuildingTypes]\n0=YAREFN\n[YAREFN]\nStrength=2000\n");
    for (field, key) in [
        ("voice_deploy", "VoiceDeploy"),
        ("voice_harvest", "VoiceHarvest"),
    ] {
        if let Some(name) = input[field].as_str() {
            text.push_str(&format!("{key}={name}\n"));
        }
    }
    for (field, key) in [
        ("resource_gatherer", "ResourceGatherer"),
        ("resource_destination", "ResourceDestination"),
    ] {
        text.push_str(&format!(
            "{key}={}\n",
            if input[field].as_bool().unwrap() {
                "yes"
            } else {
                "no"
            }
        ));
    }
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str(&text),
        None,
        IniFile::from_str(""),
        Arc::new(sounds(corpus)),
        Default::default(),
    )
    .unwrap();
    owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::from_str(""),
        )
        .unwrap()
        .into_parts()
        .0
}
