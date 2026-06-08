use super::*;
use crate::rules::ruleset::RuleSet;
use crate::rules::ruleset::SideIdx;

fn advance(processed: ProcessedRulesLayers, pass: IniFile) -> ProcessedRulesLayers {
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    RulesLayerStack::new(pass)
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap()
}

fn registry_ini(order: &serde_json::Value) -> IniFile {
    let mut sides = IniSection::new("Sides".into());
    for id in order.as_array().unwrap() {
        sides.set(id.as_str().unwrap(), "");
    }
    IniFile::from_sections_for_test([sides])
}

fn selected_pass(values: &serde_json::Value) -> IniFile {
    let mut section = IniSection::new("FourthSynthetic".into());
    for (key, value) in values.as_object().unwrap() {
        section.set(key, value.as_str().unwrap());
    }
    IniFile::from_sections_for_test([section])
}

fn assert_selected(rules: &RuleSet, id: &str, expected: &serde_json::Value) {
    let index = rules.side_index(id).unwrap();
    assert_eq!(
        rules.side_sidebar_mix_file_index(index),
        Some(expected["mix_file_index"].as_i64().unwrap() as i32),
        "{id}: MIX index"
    );
    assert_eq!(
        rules.side_sidebar_yuri_file_names(index),
        expected["yuri_file_names"].as_bool(),
        "{id}: Yuri filenames"
    );
}

#[test]
fn ares_side_sidebar_keys_are_inert_read_the_stock_way() {
    let configured = RulesLayerStack::new(IniFile::from_str(
        "[Sides]\nGDI=UnknownCountry\nNod=UnknownCountry\nThirdSide=UnknownCountry\nFourthSynthetic=UnknownCountry\n\
         [FourthSynthetic]\nSidebar.MixFileIndex=4\nSidebar.YuriFileNames=yes\n",
    ))
    .process()
    .unwrap();
    let rules = RuleSet::from_processed_rules(&advance(configured, IniFile::empty())).unwrap();
    assert_eq!(rules.allocated_sides().count(), 4);
    for (index, _) in rules.allocated_sides() {
        assert_eq!(rules.side_sidebar_mix_file_index(index), None);
        assert_eq!(rules.side_sidebar_yuri_file_names(index), None);
    }
}
