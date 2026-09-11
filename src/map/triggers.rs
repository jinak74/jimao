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
struct TriggerDifficulty {
    easy: bool,
    medium: bool,
    hard: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapTrigger {
    id: String,
    fields: Vec<String>,
    owner: Option<String>,
    linked_trigger_id: Option<String>,
    name: Option<String>,
    enabled: bool,
    difficulty: TriggerDifficulty,
}

impl MapTrigger {

    pub fn owner(&self) -> Option<&str> {
        self.owner.as_deref()
    }

    pub fn linked_trigger_id(&self) -> Option<&str> {
        self.linked_trigger_id.as_deref()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn difficulty(&self) -> [bool; 3] {
        [
            self.difficulty.easy,
            self.difficulty.medium,
            self.difficulty.hard,
        ]
    }

    pub fn transfer_on_capture(&self) -> bool {
        self.fields.get(7).is_some_and(|value| crt_atoi(value) != 0)
    }
}

pub type TriggerMap = HashMap<String, MapTrigger>;

pub fn parse_triggers(ini: &IniFile) -> TriggerMap {
    let Some(section) = ini.section("Triggers") else {
        return HashMap::new();
    };

    let mut triggers: TriggerMap = HashMap::with_capacity(section.entry_count());
    for key in section.keys() {

        let value = section.read_string(key, "", 512);
        if !value.is_empty() {
            triggers.insert(key.to_string(), parse_record(key.to_string(), &value));
        }
    }

    if !triggers.is_empty() {
        log::info!("Parsed {} triggers from [Triggers]", triggers.len());
    }
    triggers
}

fn parse_record(id: String, value: &str) -> MapTrigger {

    let tokens: Vec<&str> = strtok(value, &[',']).collect();

    let mut flags = tokens.iter().skip(3).map(|token| crt_atoi(token));

    let enabled = flags.next().is_some_and(|value| value == 0);
    let difficulty = TriggerDifficulty {
        easy: flags.next().is_some_and(|value| value != 0),
        medium: flags.next().is_some_and(|value| value != 0),
        hard: flags.next().is_some_and(|value| value != 0),
    };
    MapTrigger {
        id,
        owner: parse_owner(&tokens),
        linked_trigger_id: parse_linked_trigger(&tokens),
        name: parse_name(&tokens),
        enabled,
        difficulty,
        fields: tokens.iter().map(|token| token.to_string()).collect(),
    }
}

fn parse_owner(fields: &[&str]) -> Option<String> {
    fields.first().map(|owner| owner.to_string())
}

fn parse_linked_trigger(fields: &[&str]) -> Option<String> {
    let value = fields.get(1)?;
    if value.eq_ignore_ascii_case("<none>") || value.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(value.to_string())
    }
}

fn parse_name(fields: &[&str]) -> Option<String> {
    fields
        .get(2)
        .map(|name| truncate_native_bytes(name, 0x30).to_string())
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn test_parse_triggers() {
        let ini = IniFile::from_str(
            "[Triggers]\nTR_A=Neutral,TR_NEXT,Alpha Trigger,1,1,0,1,0\nTR_B=House,<none>,Beta Trigger\n",
        );
        let triggers = parse_triggers(&ini);
        assert_eq!(triggers.len(), 2);
        assert_eq!(
            triggers.get("TR_A"),
            Some(&MapTrigger {
                id: "TR_A".to_string(),
                owner: Some("Neutral".to_string()),
                linked_trigger_id: Some("TR_NEXT".to_string()),
                name: Some("Alpha Trigger".to_string()),
                enabled: false,
                difficulty: TriggerDifficulty {
                    easy: true,
                    medium: false,
                    hard: true,
                },
                fields: vec![
                    "Neutral".to_string(),
                    "TR_NEXT".to_string(),
                    "Alpha Trigger".to_string(),
                    "1".to_string(),
                    "1".to_string(),
                    "0".to_string(),
                    "1".to_string(),
                    "0".to_string()
                ],
            })
        );
        assert_eq!(
            triggers
                .get("TR_B")
                .map(|trigger| trigger.fields.as_slice()),
            Some(
                &[
                    "House".to_string(),
                    "<none>".to_string(),
                    "Beta Trigger".to_string(),
                ][..]
            )
        );
        assert_eq!(
            triggers
                .get("TR_B")
                .map(|trigger| trigger.linked_trigger_id.as_deref()),
            Some(None)
        );
    }

    #[test]
    fn reference_tokens_keep_their_spaces_and_none_spellings_unlink() {
        let name = "N".repeat(60);
        let trigger = parse_record(
            "T".to_string(),
            &format!(" Neutral,none,{name} ,0,1,1,1,02"),
        );
        assert_eq!(trigger.owner.as_deref(), Some(" Neutral"));
        assert_eq!(trigger.linked_trigger_id, None);
        assert_eq!(trigger.name.as_deref(), Some(&name[..0x30]));
        assert_eq!(trigger.fields[7], "02");
        let linked = parse_record("T".to_string(), "Neutral, next,x");
        assert_eq!(linked.linked_trigger_id(), Some(" next"));
    }

}
