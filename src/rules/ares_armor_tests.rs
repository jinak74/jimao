use crate::rules::armor::{ArmorId, armor_index};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

use super::*;
use crate::rules::native_processing::ProcessedRulesLayers;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::util::save_codec;
use serde_json::Value;

fn assert_versus(actual: Versus, expected: &Value) {
    assert_eq!(
        actual.multiplier.bits(),
        u64::from_str_radix(expected["multiplier_bits"].as_str().unwrap(), 16).unwrap()
    );
    assert_eq!(actual.force_fire, expected["force_fire"].as_bool().unwrap());
    assert_eq!(actual.retaliate, expected["retaliate"].as_bool().unwrap());
    assert_eq!(
        actual.passive_acquire,
        expected["passive_acquire"].as_bool().unwrap()
    );
}

fn native_pass(control: &Value) -> IniFile {
    let mut ini = IniFile::empty();
    for event in control["events"].as_array().unwrap() {
        if event["service"] != "supplied_ReadString" && event["service"] != "supplied_ReadBool" {
            continue;
        }
        let Some(value) = event["value"].as_str() else {
            continue;
        };
        let name = event["section"].as_str().unwrap();
        let mut section = ini
            .section(name)
            .cloned()
            .unwrap_or_else(|| IniSection::new(name.into()));
        section.set(event["key"].as_str().unwrap(), value);
        ini.replace_first_section(section);
    }
    ini
}

fn compare_wh(processed: &ProcessedRulesLayers, expected: &Value) {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_processed_rules(processed).unwrap();
    let catalog = processed.ares_armors().unwrap();
    let state = rules.warhead("TestWH").unwrap();
    for (name, expected) in expected.as_object().unwrap() {
        let armor = catalog.find(name).unwrap();
        let actual = state.ares_verses_hash_state().unwrap().entries[armor.index()];
        assert_versus(actual, expected);
        assert_eq!(state.interaction(armor).multiplier(), actual.multiplier);
    }
}

fn continue_process(processed: ProcessedRulesLayers, pass: IniFile) -> ProcessedRulesLayers {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    RulesLayerStack::new(pass)
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap()
}

#[test]
fn armor_domain_preserves_case_insensitive_native_lookup_without_implicit_trim() {
    assert_eq!(armor_index("NoNe"), ArmorId::NONE);
    assert_eq!(armor_index("WOOD"), ArmorId::WOOD);
    assert_eq!(armor_index("unknown"), ArmorId::NONE);
    assert_eq!(armor_index(" heavy "), ArmorId::NONE);
}

#[test]
fn unknown_armor_is_bound_once_until_the_object_explicitly_rereads_it() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=TARGET\n[TerrainTypes]\n0=TREE\n\
         [TARGET]\nArmor=future\n[TREE]\nArmor=future\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[ArmorTypes]\nfuture=steel\n[TARGET]\nStrength=100\n[TREE]\nStrength=100\n",
        ),
    );
    let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(rules.object("TARGET").unwrap().armor_id(), ArmorId::NONE);
    assert_eq!(
        rules
            .terrain_object_type_case_insensitive("TREE")
            .unwrap()
            .armor_id(),
        ArmorId::NONE
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TARGET]\nArmor=FUTURE\n[TREE]\nArmor=FUTURE\n"),
    );
    let processed = layers.process().unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let armor = processed.ares_armors().unwrap().find("future").unwrap();
    assert_eq!(rules.object("TARGET").unwrap().armor_id(), armor);
    assert_eq!(
        rules
            .terrain_object_type_case_insensitive("TREE")
            .unwrap()
            .armor_id(),
        armor
    );
}

#[test]
fn retained_binding_changes_hash_even_when_current_source_and_catalog_match() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut unknown_first = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=TARGET\n[TARGET]\nArmor=future\n",
    ));
    unknown_first.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[ArmorTypes]\nfuture=steel\n[TARGET]\nStrength=100\n"),
    );
    let unknown = continue_process(unknown_first.process().unwrap(), IniFile::empty());
    let mut known_first = RulesLayerStack::new(IniFile::from_str(
        "[ArmorTypes]\nfuture=steel\n[VehicleTypes]\n0=TARGET\n[TARGET]\nArmor=future\n",
    ));
    known_first.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TARGET]\nStrength=100\n"),
    );
    let known = continue_process(known_first.process().unwrap(), IniFile::empty());
    let unknown = RuleSet::from_processed_rules(&unknown).unwrap();
    let known = RuleSet::from_processed_rules(&known).unwrap();
    assert_eq!(unknown.source_ini_hash(), known.source_ini_hash());
    assert_ne!(
        unknown.object("TARGET").unwrap().armor_id(),
        known.object("TARGET").unwrap().armor_id()
    );
    assert_ne!(
        unknown.simulation_config_hash(),
        known.simulation_config_hash()
    );
}

#[test]
fn raw11_stays_independent_and_ares_disables_the_infantry_mask() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Warheads]\n0=TestWH\n[TestWH]\nVerses=50%,50%,50%,50%,0%,50%,0%,50%,50%,50%,50%\n",
    ))
    .unwrap();
    let warhead = rules.warhead("TestWH").unwrap();
    assert_eq!(
        warhead.verses_f64.map(f64::to_bits),
        [1.0_f64.to_bits(); 11]
    );
    assert!(!warhead.uses_medium_wood_target_mask());
    assert!(!warhead.interaction(armor_index("medium")).can_fire());
    assert!(!warhead.interaction(ArmorId::WOOD).can_fire());
}

#[test]
fn stock_way_ignores_custom_catalog_and_preserves_native_numeric_gates() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[ArmorTypes]\npaper=steel\n[VehicleTypes]\n0=TARGET\n[TARGET]\nArmor=paper\n\
         [Warheads]\n0=TestWH\n[TestWH]\nVersus.none=0%\n\
         Verses=1%,2%,0%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    assert_eq!(rules.object("TARGET").unwrap().armor_id(), ArmorId::NONE);
    let wh = rules.warhead("TestWH").unwrap();
    assert!(wh.interaction(ArmorId::NONE).can_retaliate());
    assert!(!wh.interaction(ArmorId::NONE).can_passively_acquire());
    assert!(wh.interaction(armor_index("flak")).can_passively_acquire());
    assert!(!wh.interaction(armor_index("plate")).can_fire());
}

#[test]
fn retail_layered_object_binding_retains_live_armor_and_terrain_constructor_default() {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=TARGET\n[TerrainTypes]\n0=TREE\n[TARGET]\n[TREE]\n",
    ));
    for (patch, vehicle, terrain) in [
        (None, ArmorId::NONE, ArmorId::WOOD),
        (
            Some("Armor=heavy"),
            armor_index("heavy"),
            armor_index("heavy"),
        ),
        (
            Some("Strength=100"),
            armor_index("heavy"),
            armor_index("heavy"),
        ),
        (Some("Armor="), armor_index("heavy"), armor_index("heavy")),
        (Some("Armor=unknown"), ArmorId::NONE, ArmorId::NONE),
        (Some("Strength=200"), ArmorId::NONE, ArmorId::NONE),
    ] {
        if let Some(patch) = patch {
            layers.push(
                RulesLayerKind::Scenario,
                IniFile::from_str(&format!("[TARGET]\n{patch}\n[TREE]\n{patch}\n")),
            );
        }
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        assert_eq!(
            rules.object("TARGET").unwrap().armor_id(),
            vehicle,
            "{patch:?}"
        );
        assert_eq!(
            rules
                .terrain_object_type_case_insensitive("TREE")
                .unwrap()
                .armor_id(),
            terrain,
            "{patch:?}"
        );
    }
}
