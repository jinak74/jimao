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
use crate::rules::ini_value::{crt_atoi, strtok, truncate_native_bytes};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapTag {
    repeat: i32,
    name: String,
    trigger: Option<String>,
}

impl MapTag {

    pub fn repeat(&self) -> i32 {
        self.repeat
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn trigger(&self) -> Option<&str> {
        self.trigger.as_deref()
    }
}

pub type TagMap = HashMap<String, MapTag>;

pub fn parse_tags(ini: &IniFile) -> TagMap {
    let Some(section) = ini.section("Tags") else {
        return HashMap::new();
    };

    let mut tags: TagMap = HashMap::with_capacity(section.entry_count());
    for key in section.keys() {
        let Some(raw_value) = section.read_name(key, 0x80) else {
            continue;
        };

        let mut tokens = strtok(raw_value, &[',']).skip(1);
        let name = tokens
            .next()
            .map_or("", |name| truncate_native_bytes(name, 0x30));
        let tag = MapTag {
            repeat: crt_atoi(raw_value),
            name: name.to_string(),
            trigger: tokens.next().map(str::to_string),
        };
        tags.insert(key.to_string(), tag);
    }

    if !tags.is_empty() {
        log::info!("Parsed {} tags from [Tags]", tags.len());
    }
    tags
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn test_parse_tags() {
        let ini = IniFile::from_str("[Tags]\nTRIG_A=0,SomeName,Trig\nObj_01=2,Name\n");
        let tags = parse_tags(&ini);
        assert_eq!(tags.len(), 2);
        assert_eq!(
            tags.get("TRIG_A"),
            Some(&MapTag {
                repeat: 0,
                name: "SomeName".to_string(),
                trigger: Some("Trig".to_string()),
            })
        );
        let tag = &tags["Obj_01"];
        assert_eq!((tag.repeat(), tag.name(), tag.trigger()), (2, "Name", None));
        assert!(!tags.contains_key("OBJ_01"));
    }

    #[test]
    fn repeat_reads_the_whole_copy_and_the_name_is_cut_to_48_bytes() {
        let name = "N".repeat(60);
        let ini = IniFile::from_str(&format!("[Tags]\nT=,2,{name},X\n"));
        let tag = &parse_tags(&ini)["T"];
        assert_eq!(tag.repeat(), 0);
        assert_eq!(tag.name(), &name[..0x30]);
        assert_eq!(tag.trigger(), Some("X"));
    }
}
