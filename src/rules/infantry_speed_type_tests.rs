use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use serde_json::Value;

fn supplied_cache(sections: &Value) -> IniFile {
    let mut ini = IniFile::empty();
    for (name, entries) in sections.as_object().unwrap() {
        for (key, value) in entries.as_object().unwrap() {

            ini.projection_section_mut(name)
                .set(key, value.as_str().unwrap());
        }
    }
    ini
}
