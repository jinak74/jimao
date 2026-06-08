use super::ini_parser::IniFile;
use super::native_processing::{RulesLayerKind, RulesLayerStack};
use super::process_owner::NativeRulesProcessOwner;
use super::ruleset::RuleSet;
use super::sound_ini::SoundRegistry;
use serde_json::{Value, json};
use std::sync::Arc;

fn sections_ini(sections: &Value) -> IniFile {
    let mut text = String::new();
    for (name, entries) in sections.as_object().unwrap() {
        text.push_str(&format!("[{name}]\n"));
        for (key, value) in entries.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    IniFile::from_str(&text)
}

fn catalog(corpus: &Value) -> SoundRegistry {
    SoundRegistry::from_ini(&sections_ini(
        &corpus["retail"]["sound_registry"]["selected"],
    ))
}

pub(crate) fn assert_binding(rules: &RuleSet, expected: &Value, context: &str) {
    let object = rules.object("SQD").unwrap();
    assert_eq!(
        json!(object.move_sound),
        expected["names"],
        "{context}: list"
    );
    assert_eq!(
        json!(object.walk_rate),
        expected["walk_rate"],
        "{context}: WalkRate"
    );
    assert_eq!(
        json!(object.idle_rate),
        expected["idle_rate"],
        "{context}: IdleRate"
    );
}

fn authored_rules(root: &IniFile, sounds: SoundRegistry) -> RuleSet {
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        root.clone(),
        None,
        IniFile::empty(),
        Arc::new(sounds),
        Default::default(),
    )
    .unwrap();
    owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::empty(),
        )
        .unwrap()
        .into_parts()
        .0
}
