use super::ObjectType;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use serde_json::{Value, json};

fn fields(object: &ObjectType) -> Value {
    json!({
        "pip_scale": object.pip_scale as i32,
        "pips_draw_for_all": object.pips_draw_for_all(),
        "passengers": object.passengers,
        "unit_absorb": object.unit_absorb,
        "infantry_absorb": object.infantry_absorb,
        "can_be_occupied": object.can_be_occupied,
        "show_occupant_pips": object.show_occupant_pips,
        "max_number_occupants": object.max_number_occupants,
        "gunner": object.gunner,
    })
}

fn assert_fields(object: &ObjectType, expected: &Value, context: &str) {
    for (key, actual) in fields(object).as_object().unwrap() {
        assert_eq!(actual, &expected[key], "{context}: {key}");
    }
}
