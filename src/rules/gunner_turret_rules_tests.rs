use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{NativeRulesRegistryState, RulesLayerStack};
use crate::rules::object_type::ObjectType;
use crate::rules::process_owner::NativeRulesProcessOwner;
use crate::rules::ruleset::RuleSet;
use serde_json::Value;

fn cached_ini(sections: &Value) -> IniFile {
    let mut ini = IniFile::empty();
    for (name, keys) in sections.as_object().unwrap() {
        let mut section = IniSection::new(name.clone());
        for (key, value) in keys.as_object().unwrap() {
            section.set(key, value.as_str().unwrap());
        }
        ini.replace_first_section(section);
    }
    ini
}

fn assert_config(config: &GunnerTurrets, native: &Value, context: &str) {
    assert_eq!(
        config.is_charge_turret(),
        native["is_charge_turret"].as_bool().unwrap(),
        "charge flag: {context}"
    );
    let table = (0..WEAPON_SLOT_COUNT)
        .map(|weapon| config.turret_for_weapon(weapon as i32))
        .collect::<Vec<_>>();
    let expected = native["turrets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect::<Vec<_>>();
    assert_eq!(table, expected, "mapping table: {context}");
}

fn assert_object(object: &ObjectType, native: &Value, context: &str) {
    assert_config(&object.gunner_turrets, native, context);
    assert_eq!(
        object.ifv_mode,
        native["ifv_mode"].as_i64().unwrap() as i32,
        "signed IFVMode: {context}"
    );
}
