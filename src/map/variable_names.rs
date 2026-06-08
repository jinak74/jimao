#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing
    )
)]

use std::collections::HashMap;

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_value::{crt_atoi, strtok};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalVariable {
    pub index: u32,
    pub name: String,

    pub initially_set: Option<bool>,
}

pub type LocalVariableMap = HashMap<u32, LocalVariable>;

pub fn parse_local_variables(ini: &IniFile) -> LocalVariableMap {
    let Some(section) = ini.section("VariableNames") else {
        return HashMap::new();
    };

    let mut locals = LocalVariableMap::new();
    for key in section.keys().take(100) {
        let Ok(index) = u32::try_from(crt_atoi(key)) else {
            continue;
        };
        let mut tokens = strtok(section.read_name(key, 0x80).unwrap_or(""), &[',']);
        let name = tokens.next().unwrap_or("").to_string();
        let initially_set = tokens.next().map(|value| crt_atoi(value) != 0);

        let variable = locals.entry(index).or_insert(LocalVariable {
            index,
            name: String::new(),
            initially_set: None,
        });
        variable.name = name;
        if initially_set.is_some() {
            variable.initially_set = initially_set;
        }
    }

    if !locals.is_empty() {
        log::info!(
            "Parsed {} local variables from [VariableNames]",
            locals.len()
        );
    }
    locals
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn test_parse_local_variables() {
        let ini = IniFile::from_str("[VariableNames]\n0=BridgeFixed,1\n7=SpyEntered,0\n");
        let vars = parse_local_variables(&ini);
        assert_eq!(vars.len(), 2);
        assert_eq!(
            vars.get(&0),
            Some(&LocalVariable {
                index: 0,
                name: "BridgeFixed".to_string(),
                initially_set: Some(true),
            })
        );
        assert_eq!(
            vars.get(&7),
            Some(&LocalVariable {
                index: 7,
                name: "SpyEntered".to_string(),
                initially_set: Some(false),
            })
        );
    }

    #[test]
    fn non_numeric_entry_names_write_slot_zero() {
        let ini = IniFile::from_str("[VariableNames]\n0=BridgeFixed,1\njunk=Replaced,2\n");
        let vars = parse_local_variables(&ini);
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[&0].name, "Replaced");
        assert_eq!(vars[&0].initially_set, Some(true));
    }
}
