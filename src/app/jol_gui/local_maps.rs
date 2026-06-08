use std::collections::HashSet;

use crate::map::skirmish_scenarios::{SkirmishScenarioKind, SkirmishScenarioRecord};

pub(super) const MIN_SEATS: u8 = 2;
pub(super) const MAX_SEATS: u8 = 8;

pub(super) struct LocalMap {
    pub(super) file: String,
    pub(super) title: String,
    pub(super) max_seats: u8,
    search: String,
}

#[derive(Default)]
pub(super) struct LocalMaps {
    entries: Vec<LocalMap>,
    matching: Vec<usize>,
    cursor: usize,
    query: String,
}

impl LocalMaps {
    pub(super) fn from_catalog(records: &[SkirmishScenarioRecord]) -> Self {
        let mut seen = HashSet::new();
        let entries = records
            .iter()
            .filter_map(|record| {
                let max_seats = record
                    .max_players
                    .unwrap_or(MAX_SEATS)
                    .min(record.player_capacity.clamp(0, i32::from(MAX_SEATS)) as u8);
                if record.is_online()
                    || record.kind != SkirmishScenarioKind::ConcreteMap
                    || record.min_players.is_some_and(|min| min > MIN_SEATS)
                    || max_seats < MIN_SEATS
                {
                    return None;
                }
                let file = record.file_name.replace('\\', "/");
                jimao_jol_protocol::Settings::validate_map(&file).ok()?;
                if !seen.insert(file.to_ascii_lowercase()) {
                    return None;
                }
                let title = if record.display_name.is_empty() {
                    file.clone()
                } else {
                    record.display_name.clone()
                };
                let search = format!("{title}\n{file}").to_lowercase();
                Some(LocalMap {
                    file,
                    title,
                    max_seats,
                    search,
                })
            })
            .collect();
        Self {
            entries,
            ..Self::default()
        }
    }

    pub(super) fn find(&self, file: &str) -> Option<&LocalMap> {
        let file = file.replace('\\', "/");
        self.entries
            .iter()
            .find(|entry| entry.file.eq_ignore_ascii_case(&file))
    }

    pub(super) fn default_map(&self, preferred: Option<&str>, slots: u8) -> Option<&LocalMap> {
        let preferred = preferred.and_then(|file| self.find(file));
        preferred
            .filter(|entry| entry.max_seats >= slots)
            .or_else(|| self.entries.iter().find(|entry| entry.max_seats >= slots))
    }

    pub(super) fn begin(&mut self, current: &str) {
        self.query.clear();
        self.matching = (0..self.entries.len()).collect();
        self.cursor = self
            .entries
            .iter()
            .position(|entry| entry.file.eq_ignore_ascii_case(current))
            .unwrap_or(0);
    }

    pub(super) fn search(&mut self, query: String) -> bool {
        if self.query == query {
            return false;
        }
        let preferred = self.matching.get(self.cursor).copied();
        let query_lower = query.trim().to_lowercase();
        self.matching = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.search.contains(&query_lower))
            .map(|(index, _)| index)
            .collect();
        self.cursor = self
            .matching
            .iter()
            .position(|index| Some(*index) == preferred)
            .unwrap_or(0);
        self.query = query;
        true
    }

    pub(super) fn position(&self) -> (usize, usize) {
        (self.cursor + 1, self.matching.len())
    }

    pub(super) fn selected(&self) -> Option<&LocalMap> {
        self.matching
            .get(self.cursor)
            .map(|&index| &self.entries[index])
    }

    pub(super) fn next(&mut self) {
        if !self.matching.is_empty() {
            self.cursor = (self.cursor + 1) % self.matching.len();
        }
    }

    pub(super) fn query(&self) -> &str {
        &self.query
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
