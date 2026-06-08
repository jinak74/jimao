use super::{RulesLayerKind, RulesLayerStack};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use serde_json::Value;

fn named_case<'a>(native: &'a Value, name: &str) -> &'a Value {
    native["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == name)
        .unwrap()
}

fn assert_flags(layers: &RulesLayerStack, expected: &Value, label: &str) {
    let rules = RuleSet::from_rules_layers(layers).expect("production rules passes");
    let object = rules.object("FV").expect("registered FV");
    assert_eq!(
        [
            u64::from(object.can_approach_target),
            u64::from(object.can_recalc_approach_target),
        ],
        [
            expected["CanApproachTarget"].as_u64().unwrap(),
            expected["CanRecalcApproachTarget"].as_u64().unwrap(),
        ],
        "{label}"
    );
}

fn supplied_pass(step: &Value) -> IniFile {
    let mut ini = IniFile::empty();
    let section = ini.projection_section_mut("FV");
    for (key, value) in step["input"]["selected"].as_object().unwrap() {

        section.set(key, value.as_str().unwrap());
    }
    ini
}
