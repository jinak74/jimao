use super::{InfantryPips, ObjectCategory};
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{NativeRulesRegistryState, RulesLayerStack};
use crate::rules::ruleset::RuleSet;

fn cached_ini(sections: &serde_json::Value) -> IniFile {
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

#[test]
fn ares_read_pip_keeps_the_frame_and_takes_integers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut section = IniSection::new("E1".to_owned());
    for (key, value) in [
        ("Named", "PersonBlue"),
        ("Number", "6"),
        ("Junk", "striped"),
    ] {
        section.set(key, value);
    }
    assert_eq!(section.read_pip("Missing", 7), 7);
    assert_eq!(section.read_pip("Named", 7), 11);
    assert_eq!(section.read_pip("Number", 7), 6);
    assert_eq!(section.read_pip("Junk", 7), 7);
}
