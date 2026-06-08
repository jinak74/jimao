use std::sync::Arc;

use super::NativeRulesProcessOwner;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundRegistry;
use crate::test_fixture::ini_sections;
use serde_json::{Value, json};

fn order_voice_catalog(corpus: &Value) -> Arc<SoundRegistry> {
    Arc::new(SoundRegistry::from_ini(&ini_sections(
        &corpus["readers"]["sound"]["selected"],
    )))
}

fn order_voice_name(corpus: &'static Value, index: i64) -> Option<&'static str> {
    if index == -1 {
        return None;
    }
    Some(
        corpus["readers"]["sound"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["fixture_index"] == index)
            .expect("native fixed-catalog sound identity")["name"]
            .as_str()
            .unwrap(),
    )
}

fn bound_voice_rules(
    layers: &crate::rules::native_processing::RulesLayerStack,
    sounds: &SoundRegistry,
) -> RuleSet {
    let processed = layers.process().unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.bind_type_sound_references(processed.ini(), sounds);
    rules
}

fn catalog() -> Arc<SoundRegistry> {
    Arc::new(SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=First\n1=Second\n2=Third\n[NotRegistered]\nSounds=sample\n",
    )))
}

#[test]
fn voice_select_keeps_the_full_ordered_resolved_list_across_reached_passes() {
    let ini = IniFile::from_str;
    let root = ini(
        "[InfantryTypes]\n0=KEEP\n1=REPLACE\n2=CLEAR\n3=DELIMITERS\n4=DEFAULT\n\
         [KEEP]\nVoiceSelect=First,Unknown,Second,First\n\
         [REPLACE]\nVoiceSelect=First\n\
         [CLEAR]\nVoiceSelect=First\n\
         [DELIMITERS]\nVoiceSelect=First\n\
         [DEFAULT]\nVoiceSelectWrong=First\n\
         [LATE]\nVoiceSelect=First\n",
    );
    let lang = ini("[KEEP]\nVoiceSelect=\nvoiceselect=Third\n\
         [REPLACE]\nVoiceSelect=Second\n\
         [LATE]\nVoiceSelect=Second\n");
    let mode = ini("[InfantryTypes]\n5=LATE\n\
         [KEEP]\nVoiceSelect= \n\
         [REPLACE]\nVoiceSelect=Third,sEcOnD,Third\n\
         [CLEAR]\nVoiceSelect=Unknown,NotRegistered\n\
         [DELIMITERS]\nVoiceSelect=,,,\n");
    let map = ini("[KEEP]\nvoiceselect=Third\n\
         [REPLACE]\nVoiceSelect=\n\
         [CLEAR]\nVoiceSelect=\n\
         [DELIMITERS]\nVoiceSelect=\n");
    let sounds = catalog();
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        Some(lang),
        ini(""),
        Arc::clone(&sounds),
        Default::default(),
    )
    .unwrap();
    let (rules, _, _, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(&mode)),
            &map,
        )
        .unwrap()
        .into_parts();
    assert!(Arc::ptr_eq(owner.fixed_sounds(), &sounds));
    assert_eq!(
        rules.object("KEEP").unwrap().voice_select,
        ["First", "Second", "First"]
    );
    assert_eq!(
        rules.object("REPLACE").unwrap().voice_select,
        ["Third", "Second", "Third"]
    );
    for name in ["CLEAR", "DELIMITERS", "DEFAULT", "LATE"] {
        assert!(
            rules.object(name).unwrap().voice_select.is_empty(),
            "{name}"
        );
    }
}

#[test]
fn voice_select_readstring128_and_untrimmed_tokens_precede_sound_lookup() {
    let sounds = catalog();
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str(&format!(
            "[VehicleTypes]\n0=SPACES\n1=BOUNDARY\n\
             [SPACES]\nVoiceSelect=First, Second,Second ,sEcOnD,,First\n\
             [BOUNDARY]\nVoiceSelect={},First,SecondX\n",
            "x".repeat(114),
        )),
        None,
        IniFile::from_str(""),
        sounds,
        Default::default(),
    )
    .unwrap();
    let (rules, _, _, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::from_str(""),
        )
        .unwrap()
        .into_parts();
    assert_eq!(
        rules.object("SPACES").unwrap().voice_select,
        ["First", "Second", "First"]
    );

    assert_eq!(
        rules.object("BOUNDARY").unwrap().voice_select,
        ["First", "Second"]
    );
}

fn selection_voice_catalog(native: &Value) -> Arc<SoundRegistry> {
    Arc::new(SoundRegistry::from_ini(&ini_sections(
        &native["sound_registry"]["selected"],
    )))
}

fn assert_selection_voice_bindings(
    rules: &RuleSet,
    type_id: &str,
    normal: &Value,
    enslaved: &Value,
    label: &str,
) {
    let object = rules.object(type_id).unwrap();
    for (key, actual, expected) in [
        ("VoiceSelect", &object.voice_select, normal),
        (
            "VoiceSelectEnslaved",
            &object.voice_select_enslaved,
            enslaved,
        ),
    ] {
        assert_eq!(
            json!(actual.len()),
            expected["count"],
            "{label}: {key} count"
        );
        assert_eq!(json!(actual), expected["names"], "{label}: {key} slots");
        assert_eq!(
            expected["ids"].as_array().unwrap().len(),
            actual.len(),
            "{label}: each executed native sound index retains its named slot"
        );
    }
}
