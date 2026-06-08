use super::{
    DefinitionReference, RuntimeAction, RuntimeDefinitions, RuntimeEvent, TagType, TriggerType,
};
use crate::map::actions::{ActionDefinitionReference, ActionEntry, DefinitionSelector};
use crate::rules::ini_parser::is_native_none_type_name;
use crate::rules::ini_value::{crt_atoi, truncate_native_bytes};
use std::collections::BTreeSet;

impl RuntimeDefinitions {

    pub(crate) fn find_team_type(
        &self,
        requested: &str,
        teams: &crate::rules::team_ai_ini::TeamAiIniRegistry,
    ) -> Option<&str> {
        self.team_types
            .iter()
            .find(|id| {
                id.eq_ignore_ascii_case(requested)
                    || teams.team_type_name(id).eq_ignore_ascii_case(requested)
            })
            .map(String::as_str)
    }

    pub(crate) fn team_type_ids(&self) -> impl Iterator<Item = &str> {
        self.team_types.iter().map(String::as_str)
    }

    pub(super) fn team_type(&mut self, name: &str) -> Option<usize> {
        if is_native_none_type_name(name) {
            return None;
        }
        if let Some(i) = self
            .team_types
            .iter()
            .position(|id| id.eq_ignore_ascii_case(name))
        {
            return Some(i);
        }
        let index = self.team_types.len();
        self.team_types
            .push(truncate_native_bytes(name, 24).to_string());
        self.team_tags.push(None);
        Some(index)
    }
    pub(super) fn trigger_type(&mut self, name: &str) -> Option<usize> {
        if is_native_none_type_name(name) {
            return None;
        }
        if let Some(i) = self
            .trigger_types
            .iter()
            .position(|typ| typ.id.eq_ignore_ascii_case(name))
        {
            return Some(i);
        }
        let index = self.trigger_types.len();
        self.trigger_types.push(TriggerType::new(
            truncate_native_bytes(name, 24).to_string(),
        ));
        Some(index)
    }
    pub(super) fn tag_type(&mut self, name: &str) -> Option<usize> {
        if is_native_none_type_name(name) {
            return None;
        }
        if let Some(i) = self
            .tag_types
            .iter()
            .position(|typ| typ.id.eq_ignore_ascii_case(name))
        {
            return Some(i);
        }
        let index = self.tag_types.len();
        let id = truncate_native_bytes(name, 24).to_string();
        self.tag_types.push(TagType {
            name: id.clone(),
            id,
            repeat: 0,
            trigger: None,
        });
        Some(index)
    }
    pub(super) fn resolve_action(
        &mut self,
        entry: ActionEntry,
        eva: Option<&crate::rules::sound_ini::EvaRegistry>,
        sounds: Option<&crate::rules::sound_ini::SoundRegistry>,
        themes: Option<&crate::rules::theme_ini::ThemeCatalog>,
    ) -> RuntimeAction {
        let reference = match entry.definition_reference() {
            Some(ActionDefinitionReference::Team(selector)) => match selector {
                DefinitionSelector::Index(i) => usize::try_from(i)
                    .ok()
                    .filter(|i| *i < self.team_types.len()),
                DefinitionSelector::Name(name) => self.team_type(name),
            }
            .map(DefinitionReference::Team),
            Some(ActionDefinitionReference::Trigger(selector)) => match selector {
                DefinitionSelector::Index(i) => usize::try_from(i)
                    .ok()
                    .filter(|i| *i < self.trigger_types.len()),
                DefinitionSelector::Name(name) => self.trigger_type(name),
            }
            .map(DefinitionReference::Trigger),
            Some(ActionDefinitionReference::Tag(selector)) => match selector {
                DefinitionSelector::Index(i) => usize::try_from(i)
                    .ok()
                    .filter(|i| *i < self.tag_types.len()),
                DefinitionSelector::Name(name) => self.tag_type(name),
            }
            .map(DefinitionReference::Tag),
            None => None,
        };
        let parameter_type = entry.params.first().map_or(0, |v| crt_atoi(v));
        let value = match parameter_type {

            6 | 7 => Some(
                entry
                    .params
                    .get(1)
                    .and_then(|name| {
                        if parameter_type == 6 {
                            eva?.index_of(name)
                        } else {
                            sounds?.index_of(name)
                        }
                    })
                    .unwrap_or(-1),
            ),

            8 => Some(entry.params.get(1).map_or(-1, |name| {
                themes.map_or(-1, |catalog| catalog.from_name(name))
            })),
            _ => entry.literal_value(),
        };

        let sound = if parameter_type == 7 || matches!(entry.kind, 19 | 98 | 99) {

            value.and_then(|index| sounds?.entry_by_index(index))
        } else {
            None
        }
        .map(|sound| crate::rules::sound_ini::SoundReference::Name(sound.id.clone()));
        RuntimeAction {
            entry,
            reference,
            value,
            sound,
        }
    }
    pub(crate) fn read_teams(teams: &crate::rules::team_ai_ini::TeamAiIniRegistry) -> Self {
        let mut definitions = Self::default();

        for (id, read) in teams.team_type_registration_sequence() {
            let Some(index) = definitions.team_type(id) else {
                continue;
            };
            let Some(team) = read else { continue };

            let tag = team.physical_read_section().read_string("Tag", "", 128);
            if !tag.is_empty() {
                let resolved = definitions.tag_type(&tag);
                definitions.team_tags[index] = resolved;
            }
        }
        definitions
    }

    pub(super) fn read_map(
        map: &crate::map::map_file::MapFile,
        teams: &crate::rules::team_ai_ini::TeamAiIniRegistry,
        eva: Option<&crate::rules::sound_ini::EvaRegistry>,
        sounds: Option<&crate::rules::sound_ini::SoundRegistry>,
        themes: Option<&crate::rules::theme_ini::ThemeCatalog>,
    ) -> Self {
        let mut definitions = Self::read_teams(teams);

        if let Some(section) = map.ini.section("Triggers") {
            for key in section.physical_keys() {
                if section.read_name(key, 24).is_none() {
                    continue;
                }
                let Some(index) = definitions.trigger_type(key) else {
                    continue;
                };
                let id = definitions.trigger_types[index].id.clone();
                let Some(record) = map.triggers.get(&id) else {
                    continue;
                };

                let linked = record
                    .linked_trigger_id()
                    .and_then(|name| definitions.trigger_type(name));
                let mut events = map
                    .events
                    .get(&id)
                    .map_or_else(Vec::new, |record| record.conditions().to_vec());

                for event in events.iter_mut().rev() {
                    if let Some(team) = event.team_name.as_deref() {
                        event.team_name =
                            definitions.find_team_type(team, teams).map(str::to_owned);
                    }
                }

                let actions = map.actions.get(&id).map(|record| {
                    record
                        .entries()
                        .iter()
                        .cloned()
                        .map(|entry| definitions.resolve_action(entry, eva, sounds, themes))
                        .collect::<Vec<_>>()
                });
                let typ = &mut definitions.trigger_types[index];
                typ.owner = record.owner().map(str::to_string);
                typ.linked = linked;
                typ.enabled = record.enabled();
                typ.difficulty = record.difficulty();
                typ.transfer_on_capture |= record.transfer_on_capture();

                let retained = std::mem::take(&mut typ.events);
                typ.events = events
                    .into_iter()
                    .map(RuntimeEvent::from)
                    .chain(retained)
                    .collect();
                if let Some(actions) = actions {
                    typ.actions = actions;
                }
            }
        }
        if let Some(section) = map.ini.section("Tags") {
            for key in section.physical_keys() {
                if section.read_name(key, 24).is_none() {
                    continue;
                }
                let Some(index) = definitions.tag_type(key) else {
                    continue;
                };
                let Some(record) = map.tags.get(&definitions.tag_types[index].id) else {
                    continue;
                };
                let trigger = record
                    .trigger()
                    .and_then(|name| definitions.trigger_type(name));
                let typ = &mut definitions.tag_types[index];
                typ.repeat = record.repeat();
                typ.name = record.name().to_string();
                typ.trigger = trigger;
            }
        }
        definitions
    }

    pub(super) fn classification(&self, tag_type: usize, ares: bool) -> u8 {

        let mut next = self.tag_types[tag_type].trigger;
        let mut visited = BTreeSet::new();
        let mut flags = 0;
        while let Some(index) = next {
            if !visited.insert(index) {
                break;
            }
            let typ = &self.trigger_types[index];
            for event in &typ.events {
                flags |= event_flags(event.condition.kind, ares);
            }
            for action in &typ.actions {
                flags |= action_flags(action.entry.kind, ares);
            }
            next = typ.linked;
        }
        flags
    }

    pub(super) fn has_action(&self, tag_type: usize, kind: i32) -> bool {

        let mut next = self.tag_types[tag_type].trigger;
        let mut visited = BTreeSet::new();
        while let Some(index) = next {
            if !visited.insert(index) {
                break;
            }
            let typ = &self.trigger_types[index];
            if typ.actions.iter().any(|a| a.entry.kind == kind) {
                return true;
            }
            next = typ.linked;
        }
        false
    }

    pub(super) fn has_event(&self, tag_type: usize, kind: i32) -> bool {

        let mut next = self.tag_types[tag_type].trigger;
        let mut visited = BTreeSet::new();
        while let Some(index) = next {
            if !visited.insert(index) {
                break;
            }
            let typ = &self.trigger_types[index];
            if typ.events.iter().any(|event| event.condition.kind == kind) {
                return true;
            }
            next = typ.linked;
        }
        false
    }
}

fn event_flags(kind: i32, ares: bool) -> u8 {

    if ares {
        match kind {
            62..=74 | 79 | 80 | 83 | 84 => return 2,
            75..=78 | 81 | 82 | 85 | 87 | 88 => return 8,
            86 => return 16,
            _ => {}
        }
    }
    event_classification(kind)
}

fn action_flags(kind: i32, ares: bool) -> u8 {

    if ares && matches!(kind, 147 | 149) {
        return 2;
    }
    action_classification(kind)
}

pub(super) fn event_classification(kind: i32) -> u8 {
    let mut flags = 0;
    if matches!(kind, 0 | 1 | 4 | 8 | 24 | 25 | 26 | 31 | 53 | 54 | 59) {
        flags |= 1;
    }
    if matches!(
        kind,
        0 | 1 | 2 | 4 | 6 | 7 | 8 | 29 | 33 | 34 | 35 | 38 | 39 | 40 | 41 | 42 | 43 | 44 | 48 | 49
    ) {
        flags |= 2;
    }
    if matches!(kind, 8 | 24) {
        flags |= 4;
    }
    if matches!(
        kind,
        3 | 5
            | 8
            | 9
            | 10
            | 11
            | 12
            | 15
            | 16
            | 17
            | 18
            | 19
            | 20
            | 21
            | 22
            | 30
            | 32
            | 52
            | 55
            | 56
            | 57
            | 58
    ) {
        flags |= 8;
    }
    if matches!(
        kind,
        8 | 13 | 14 | 23 | 27 | 28 | 36 | 37 | 45 | 46 | 47 | 50 | 51 | 60 | 61
    ) {
        flags |= 16;
    }
    flags
}
fn action_classification(kind: i32) -> u8 {
    if matches!(kind, 14 | 32 | 60 | 61 | 62 | 91 | 111) {
        2
    } else {
        0
    }
}
