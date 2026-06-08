use crate::map::preview::{PreviewSection, PreviewSourceBounds};
use crate::map::scenario_menu::MapMenuEntry;
use crate::map::waypoints::Waypoint;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::skirmish_modes::SkirmishGameMode;

pub const RANDMAP_SED: &str = "RandMap.Sed";

pub const RANDMAP_PREVIEW: &str = "RandMap.img";

pub const RANDOM_MAP_MIN_PLAYERS: u8 = 2;
pub const RANDOM_MAP_MAX_PLAYERS: u8 = crate::map::rmg::MAX_PLAYERS as u8;

#[cfg(test)]
pub const RANDOM_MAP_GENERATED_START_QUOTA: u8 = 4;

pub const MAP_GAME_MODE_CAPACITY: usize = 0x100;
pub const PKT_GAME_MODE_CAPACITY: usize = 0x3FF;

pub const PKT_DEFAULT_MIN_PLAYERS: u8 = 2;
pub const PKT_DEFAULT_MAX_PLAYERS: u8 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkirmishScenarioSource {
    MissionsMdPkt,
    LoosePkt(String),
    LooseYro(String),
    LooseMap(String),

    ArchiveMap,

    ClientCatalog,

    Bundled,

    Online(String),
    Synthetic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishScenarioKind {
    ConcreteMap,
    RandomMapSentinel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishScenarioRecord {
    pub source_ordinal: usize,
    pub source: SkirmishScenarioSource,
    pub file_name: String,
    pub display_name: String,

    pub title_label: Option<String>,
    pub author: Option<String>,
    pub preview: PreviewSection,
    pub multiplayer_start_waypoints: Vec<Waypoint>,
    pub player_capacity: i32,
    pub preview_source_bounds: Option<PreviewSourceBounds>,
    pub game_modes: Vec<String>,
    pub min_players: Option<u8>,
    pub max_players: Option<u8>,
    pub official: bool,
    pub kind: SkirmishScenarioKind,
}

impl SkirmishScenarioRecord {

    pub fn is_online(&self) -> bool {
        matches!(self.source, SkirmishScenarioSource::Online(_))
    }

    pub fn concrete_from_ini(
        source_ordinal: usize,
        source: SkirmishScenarioSource,
        file_name: &str,
        ini: &IniFile,
    ) -> Self {
        let entry = crate::map::scenario_menu::read_map_menu_entry_from_ini(ini, file_name);

        let basic = ini.section_or_empty("Basic");
        Self {
            source_ordinal,
            source,
            file_name: entry.file_name,
            display_name: entry.display_name,
            title_label: None,
            author: entry.author,
            preview: entry.preview,
            multiplayer_start_waypoints: entry.multiplayer_start_waypoints,
            player_capacity: entry.player_capacity,
            preview_source_bounds: entry.preview_source_bounds,
            game_modes: read_game_modes(basic, MAP_GAME_MODE_CAPACITY),
            min_players: valid_player_count(basic.read_int("MinPlayers", -1)),
            max_players: valid_player_count(basic.read_int("MaxPlayers", -1)),
            official: basic.read_bool("Official", false),
            kind: SkirmishScenarioKind::ConcreteMap,
        }
    }

    pub fn pkt_from_ini(
        source_ordinal: usize,
        source: SkirmishScenarioSource,
        file_name: &str,
        ini: &IniFile,
        entry: PktEntryFields,
    ) -> Self {
        let mut record = Self::concrete_from_ini(source_ordinal, source, file_name, ini);
        record.display_name = entry.display_name;
        record.game_modes = entry.game_modes;
        record.min_players = Some(entry.min_players.unwrap_or(PKT_DEFAULT_MIN_PLAYERS));
        record.max_players = Some(entry.max_players.unwrap_or(PKT_DEFAULT_MAX_PLAYERS));

        record.official = true;
        record
    }

    pub fn random_map_sentinel(
        source_ordinal: usize,
        display_name: impl Into<String>,
        player_capacity: i32,
    ) -> Self {
        Self {
            source_ordinal,
            source: SkirmishScenarioSource::Synthetic,
            file_name: RANDMAP_SED.to_string(),
            display_name: display_name.into(),
            title_label: None,
            author: None,
            preview: PreviewSection::default(),
            multiplayer_start_waypoints: Vec::new(),
            player_capacity,
            preview_source_bounds: None,
            game_modes: Vec::new(),
            min_players: Some(RANDOM_MAP_MIN_PLAYERS),
            max_players: Some(RANDOM_MAP_MAX_PLAYERS),
            official: true,
            kind: SkirmishScenarioKind::RandomMapSentinel,
        }
    }

    pub fn from_map_menu_entry(source_ordinal: usize, entry: &MapMenuEntry) -> Self {
        Self {
            source_ordinal,
            source: source_for_file_name(&entry.file_name),
            file_name: entry.file_name.clone(),
            display_name: entry.display_name.clone(),
            title_label: None,
            author: entry.author.clone(),
            preview: entry.preview.clone(),
            multiplayer_start_waypoints: entry.multiplayer_start_waypoints.clone(),
            player_capacity: entry.player_capacity,
            preview_source_bounds: entry.preview_source_bounds.clone(),
            game_modes: Vec::new(),
            min_players: None,
            max_players: None,
            official: false,
            kind: SkirmishScenarioKind::ConcreteMap,
        }
    }

    pub fn to_map_menu_entry(&self) -> MapMenuEntry {
        MapMenuEntry {
            file_name: self.file_name.clone(),
            display_name: self.display_name.clone(),
            author: self.author.clone(),
            preview: self.preview.clone(),
            multiplayer_start_waypoints: self.multiplayer_start_waypoints.clone(),
            player_capacity: self.player_capacity,
            preview_source_bounds: self.preview_source_bounds.clone(),
        }
    }
}

fn source_for_file_name(file_name: &str) -> SkirmishScenarioSource {
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("yro") => SkirmishScenarioSource::LooseYro(file_name.to_string()),
        Some("map" | "yrm" | "mpr") => SkirmishScenarioSource::LooseMap(file_name.to_string()),
        Some("pkt") => SkirmishScenarioSource::LoosePkt(file_name.to_string()),
        _ => SkirmishScenarioSource::Synthetic,
    }
}

fn valid_player_count(value: i32) -> Option<u8> {
    (0..=u8::MAX as i32).contains(&value).then_some(value as u8)
}

pub fn read_game_modes(section: &IniSection, capacity: usize) -> Vec<String> {
    section
        .read_trimmed_list("GameMode", capacity)
        .unwrap_or_default()
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PktEntryFields {
    pub display_name: String,
    pub game_modes: Vec<String>,
    pub min_players: Option<u8>,
    pub max_players: Option<u8>,
}

pub fn filter_records_for_mode(
    records: &[SkirmishScenarioRecord],
    mode: &SkirmishGameMode,
    official_only: bool,
) -> Vec<usize> {
    records
        .iter()
        .enumerate()
        .filter_map(|(idx, record)| is_valid_map(record, mode, official_only).then_some(idx))
        .collect()
}

pub fn is_valid_map(
    record: &SkirmishScenarioRecord,
    mode: &SkirmishGameMode,
    official_only: bool,
) -> bool {
    (record.official || !official_only) && record_matches_mode(record, mode)
}

pub fn record_matches_mode(record: &SkirmishScenarioRecord, mode: &SkirmishGameMode) -> bool {
    match record.kind {
        SkirmishScenarioKind::RandomMapSentinel => mode.random_maps_allowed,
        SkirmishScenarioKind::ConcreteMap if record.game_modes.is_empty() => {
            mode.map_filter == "standard"
        }
        SkirmishScenarioKind::ConcreteMap
            if record.source == SkirmishScenarioSource::ClientCatalog =>
        {
            record
                .game_modes
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&mode.map_filter))
        }
        SkirmishScenarioKind::ConcreteMap => record
            .game_modes
            .iter()
            .any(|game_mode| game_mode == &mode.map_filter),
    }
}

pub fn upsert_random_map_sentinel(
    records: &mut Vec<SkirmishScenarioRecord>,
    display_name: impl Into<String>,
    player_capacity: i32,
) -> usize {
    if let Some(idx) = records
        .iter()
        .position(|record| record.kind == SkirmishScenarioKind::RandomMapSentinel)
    {
        records[idx].display_name = display_name.into();
        records[idx].file_name = RANDMAP_SED.to_string();
        records[idx].source = SkirmishScenarioSource::Synthetic;
        records[idx].multiplayer_start_waypoints.clear();
        records[idx].player_capacity = player_capacity;
        records[idx].preview_source_bounds = None;
        records[idx].game_modes.clear();
        records[idx].min_players = Some(RANDOM_MAP_MIN_PLAYERS);
        records[idx].max_players = Some(RANDOM_MAP_MAX_PLAYERS);
        records[idx].official = true;
        return idx;
    }

    let idx = records.len();
    records.push(SkirmishScenarioRecord::random_map_sentinel(
        idx,
        display_name,
        player_capacity,
    ));
    idx
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;


    fn record(source_ordinal: usize, name: &str, game_modes: &str) -> SkirmishScenarioRecord {

        let ini = IniFile::from_str(&format!(
            "[Basic]\nName={name}\nGameMode={game_modes}\nMinPlayers=2\nMaxPlayers=8\nOfficial=yes\n\
             [Waypoints]\n0=100011\n1=110012\n"
        ));
        SkirmishScenarioRecord::concrete_from_ini(
            source_ordinal,
            SkirmishScenarioSource::LooseMap(format!("{name}.yrm")),
            &format!("{name}.yrm"),
            &ini,
        )
    }

    #[test]
    fn scenario_record_parses_game_modes() {
        let rec = record(0, "Duel Map", "duel, meatgrind");
        assert_eq!(rec.game_modes, vec!["duel", "meatgrind"]);
        assert_eq!(rec.min_players, Some(2));
        assert_eq!(rec.max_players, Some(8));
        assert!(rec.official);
    }

    #[test]
    fn scenario_record_projects_to_map_menu_entry() {
        let rec = record(3, "Projected", "standard");
        let entry = rec.to_map_menu_entry();
        assert_eq!(entry.file_name, "Projected.yrm");
        assert_eq!(entry.display_name, "Projected");
        assert_eq!(entry.multiplayer_start_waypoints.len(), 2);
        assert_eq!(entry.player_capacity, 2);
    }

    #[test]
    fn pkt_record_uses_pkt_display_name_and_defaults() {

        let ini = IniFile::from_str("[Basic]\nName=Basic Name\n");
        let rec = SkirmishScenarioRecord::pkt_from_ini(
            7,
            SkirmishScenarioSource::MissionsMdPkt,
            "Official.MAP",
            &ini,
            PktEntryFields {
                display_name: "PKT Display".to_string(),
                ..PktEntryFields::default()
            },
        );

        assert_eq!(rec.source_ordinal, 7);
        assert_eq!(rec.display_name, "PKT Display");
        assert_eq!(rec.file_name, "Official.MAP");
        assert_eq!(rec.min_players, Some(PKT_DEFAULT_MIN_PLAYERS));
        assert_eq!(rec.max_players, Some(PKT_DEFAULT_MAX_PLAYERS));
        assert!(rec.official);
    }




    #[test]
    fn choose_map_filter_ignores_ui_label_and_category() {
        let battle = SkirmishGameMode {
            class: crate::skirmish_modes::MpModeClass::Battle,
            id: 42,
            ui_name_key: "GUI:TeamGame".to_string(),
            tooltip_key: String::new(),
            override_file: String::new(),
            map_filter: "standard".to_string(),
            random_maps_allowed: false,
            allies_allowed: true,
            must_ally: false,
            jol_tournament_allowed: true,
            jol_clan_tournament_allowed: true,
        };
        let records = vec![record(0, "Standard", "standard")];
        assert_eq!(filter_records_for_mode(&records, &battle, false), vec![0]);
    }


    #[test]
    fn random_map_sentinel_spans_the_full_player_range() {

        assert_eq!(RANDOM_MAP_MIN_PLAYERS, 2);
        assert_eq!(RANDOM_MAP_MAX_PLAYERS, 120, "NumPlayers clamps to 2..120");
        assert_ne!(
            RANDOM_MAP_MAX_PLAYERS, RANDOM_MAP_GENERATED_START_QUOTA,
            "capacity must not be re-aliased to the start quota"
        );

        let rec = SkirmishScenarioRecord::random_map_sentinel(
            0,
            "Random Map",
            i32::from(RANDOM_MAP_GENERATED_START_QUOTA),
        );
        assert_eq!(rec.max_players, Some(120));
    }

    #[test]
    fn skirmish_random_map_command_adds_or_updates_single_sentinel_record() {
        let mut records = vec![record(0, "Concrete", "standard")];
        let first = upsert_random_map_sentinel(
            &mut records,
            "Random Map",
            i32::from(RANDOM_MAP_GENERATED_START_QUOTA),
        );
        let second = upsert_random_map_sentinel(
            &mut records,
            "Updated Random Map",
            i32::from(RANDOM_MAP_GENERATED_START_QUOTA),
        );
        assert_eq!(first, 1);
        assert_eq!(second, 1);
        assert_eq!(records.len(), 2);
        assert_eq!(records[1].file_name, RANDMAP_SED);
        assert_eq!(records[1].display_name, "Updated Random Map");
        assert_eq!(records[1].min_players, Some(RANDOM_MAP_MIN_PLAYERS));
        assert_eq!(records[1].max_players, Some(RANDOM_MAP_MAX_PLAYERS));
        assert_eq!(
            records[1].player_capacity,
            i32::from(RANDOM_MAP_GENERATED_START_QUOTA)
        );
        assert!(records[1].official);
        assert!(records[1].multiplayer_start_waypoints.is_empty());
    }

    #[test]
    fn sentinel_capacity_follows_the_configured_player_count() {

        let mut records = Vec::new();
        upsert_random_map_sentinel(&mut records, "Random Map", 6);
        assert_eq!(records[0].player_capacity, 6);
        assert_eq!(records[0].to_map_menu_entry().player_capacity, 6);

        upsert_random_map_sentinel(&mut records, "Random Map", 3);
        assert_eq!(records.len(), 1, "still one row");
        assert_eq!(records[0].player_capacity, 3, "a re-accept updates it");
    }

    #[test]
    fn random_map_upsert_repairs_stale_sentinel_metadata() {
        let mut stale = SkirmishScenarioRecord::random_map_sentinel(
            0,
            "Old Random Map",
            i32::from(RANDOM_MAP_GENERATED_START_QUOTA),
        );
        stale.file_name = "Wrong.yrm".to_string();
        stale.source = SkirmishScenarioSource::LooseMap("Wrong.yrm".to_string());
        stale.multiplayer_start_waypoints = vec![Waypoint {
            index: 0,
            rx: 11,
            ry: 100,
        }];
        stale.min_players = None;
        stale.max_players = None;
        stale.official = false;

        let mut records = vec![stale];
        let idx = upsert_random_map_sentinel(
            &mut records,
            "Random Map",
            i32::from(RANDOM_MAP_GENERATED_START_QUOTA),
        );

        assert_eq!(idx, 0);
        assert_eq!(records[0].file_name, RANDMAP_SED);
        assert_eq!(records[0].source, SkirmishScenarioSource::Synthetic);
        assert_eq!(records[0].min_players, Some(RANDOM_MAP_MIN_PLAYERS));
        assert_eq!(records[0].max_players, Some(RANDOM_MAP_MAX_PLAYERS));
        assert!(records[0].official);
        assert!(
            records[0].multiplayer_start_waypoints.is_empty(),
            "upsert must not preserve fabricated starts on the sentinel"
        );
    }
}
