#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::collections::HashMap;

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_value::{crt_atoi, strtok};

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct EventCondition {
    pub kind: i32,

    pub value: i32,

    pub type_name: Option<String>,

    pub team_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapEvent {
    id: String,
    fields: Vec<String>,
    conditions: Vec<EventCondition>,
}

impl MapEvent {

    pub fn conditions(&self) -> &[EventCondition] {
        &self.conditions
    }
}

pub type EventMap = HashMap<String, MapEvent>;

pub fn parse_events(ini: &IniFile) -> EventMap {
    let Some(section) = ini.section("Events") else {
        return HashMap::new();
    };

    let mut events: EventMap = HashMap::with_capacity(section.entry_count());
    for key in section.keys() {

        let raw_value = section.read_string(key, "", 512);
        let id = key.to_string();
        let fields: Vec<String> = strtok(&raw_value, &[',']).map(str::to_string).collect();
        let conditions = event_conditions(&fields);
        events.insert(
            id.clone(),
            MapEvent {
                id,
                fields,
                conditions,
            },
        );
    }

    if !events.is_empty() {
        log::info!("Parsed {} events from [Events]", events.len());
    }
    events
}

fn event_conditions(fields: &[String]) -> Vec<EventCondition> {
    let number = crt_atoi;
    let mut tokens = fields.iter().map(String::as_str);
    let count = tokens.next().map(number).unwrap_or(0);
    let mut conditions = Vec::with_capacity(usize::try_from(count.max(0)).unwrap_or(0));
    for _ in 0..count {

        let (Some(kind), Some(parameter_type), Some(parameter)) =
            (tokens.next(), tokens.next(), tokens.next())
        else {
            break;
        };
        let mut condition = EventCondition {
            kind: number(kind),
            ..Default::default()
        };
        match number(parameter_type) {
            0 => condition.value = number(parameter),
            1 => condition.team_name = Some(parameter.to_string()),
            2 => {
                condition.value = number(parameter);
                if let Some(name) = tokens.next() {
                    let bytes = name.as_bytes();
                    condition.type_name =
                        Some(String::from_utf8_lossy(&bytes[..bytes.len().min(24)]).into_owned());
                }
            }
            _ => {}
        }
        conditions.push(condition);
    }
    conditions.reverse();
    conditions
}
