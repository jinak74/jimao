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

pub fn catalog(corpus: &Value) -> SoundRegistry {
    SoundRegistry::from_ini(&sections_ini(
        &corpus["retail"]["sound_registry"]["selected"],
    ))
}

pub fn voice_overrides(case: &Value) -> IniFile {
    let mut text = String::new();
    if let Some(lists) = case["voice_lists"].as_object() {
        for (name, list) in lists {
            text.push_str(&format!(
                "[{name}]\nVoiceSpecialAttack={}\n",
                list.as_str().unwrap()
            ));
        }
    }
    IniFile::from_str(&text)
}

pub(crate) fn fixture_rules(corpus: &Value, case: &Value) -> RuleSet {
    let mut layers = physical_layers(corpus);
    layers.push(RulesLayerKind::Scenario, voice_overrides(case));
    project(&layers, &catalog(corpus))
}

fn project(layers: &RulesLayerStack, sounds: &SoundRegistry) -> RuleSet {
    let processed = layers.process().unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.bind_type_sound_references(processed.ini(), sounds);
    rules
}

fn initial_layers() -> RulesLayerStack {

    RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n",
    ))
}

fn append_physical_layer(layers: &mut RulesLayerStack, source: &Value) {
    if source["absent"].as_bool().unwrap_or(false) {
        assert_eq!(source["file"], "LANGRULE.INI");
        return;
    }
    let kind = match source["file"].as_str().unwrap() {
        "RULESMD.INI" => RulesLayerKind::RulesMd,
        "LANGRULE.INI" => RulesLayerKind::LangRule,
        "MPBattleMD.ini" => RulesLayerKind::GameMode,
        "Hills.map" => RulesLayerKind::Scenario,
        other => panic!("unexpected Area Guard source {other}"),
    };
    layers.push(kind, sections_ini(&source["sections"]));
}

fn physical_layers(corpus: &Value) -> RulesLayerStack {
    let mut layers = initial_layers();
    for source in corpus["retail"]["layers"].as_array().unwrap() {
        append_physical_layer(&mut layers, source);
    }
    layers
}

fn assert_voices(rules: &RuleSet, type_name: &str, expected: &Value, context: &str) {
    let actual = &rules.object(type_name).unwrap().voice_special_attack;
    assert_eq!(json!(actual.len()), expected["count"], "{context}");
    assert_eq!(json!(actual), expected["names"], "{context}");
}

fn reader_control_ini(section: &str, default_key: &str, row: &Value) -> IniFile {
    let key = row["key"].as_str().unwrap_or(default_key);
    let text = row["value"].as_str().map_or_else(
        || format!("[{section}]\n"),
        |value| format!("[{section}]\n{key}={value}\n"),
    );
    IniFile::from_str(&text)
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
