pub(crate) mod cooperative;
mod persistence;
mod saved_setups;

use std::io;
use std::path::{Path, PathBuf};

use crate::app::loading::init::MapMenuEntry;
use crate::app::scenario_catalog::ScenarioCatalog;
use crate::assets::asset_manager::AssetManager;
use crate::map::skirmish_scenarios::{
    SkirmishScenarioRecord, SkirmishScenarioSource, record_matches_mode,
};
use crate::rules::ini_parser::IniFile;
use crate::sim::rng::SimRng;
use crate::skirmish_launch::{
    LaunchCountry, RandomCountryRole, ShellRandomAssignmentState, SkirmishLaunchSession,
    SkirmishLocalSlot,
};
use crate::skirmish_modes::{SkirmishGameMode, mode_by_id};
use crate::ui::skirmish_shell::{
    SkirmishAiRowType, SkirmishModeSelection, SkirmishSavedSetup, SkirmishShellState,
    SkirmishTrackbarId, player_name_from_profile,
};
use cooperative::{
    CooperativeCountryRole, CooperativeCountryRosterEntry, CooperativeError,
    CooperativeProgressRecord, CooperativeProgressState, CooperativeRegistry,
    draw_country_for_progress,
};
pub(crate) use persistence::SetupProfile;
use persistence::{
    MultiplayerSetupSnapshot, SKIRMISH_PERSISTED_SLOT_COUNT, SkirmishGlobalDefaults,
    SkirmishPersistedSlot, read_setup_snapshot,
};

use crate::app::persistence::profile_file;
const CONCRETE_ITEM_DATA: i32 = -1;

pub(crate) const RANDOM_ITEM_DATA: i32 = -2;
const MULTIPLAYER_HANDLE_UNITS: usize = 0x14;
const MULTIPLAYER_HANDLE_LIMIT_BYTES: usize = 19;
const DEFAULT_MULTIPLAYER_HANDLE: &[u8] = b"[New Player]";
const DEFAULT_MULTIPLAYER_GAME_MODE: i32 = 1;

fn stock_handle_bytes() -> Vec<u8> {
    crate::util::device_identity::suffixed_handle(
        DEFAULT_MULTIPLAYER_HANDLE,
        crate::util::device_identity::handle_suffix().as_deref(),
        MULTIPLAYER_HANDLE_LIMIT_BYTES,
    )
}

pub(crate) fn validate_online_handle(name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        crate::ui::jol_account::valid_name(name),
        "online service returned an invalid player name"
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum HandleSource {
    #[default]
    Native,
    AuthenticatedOnline,
}

pub(crate) fn prepare_external_skirmish_countries(
    assets: &mut crate::app::process_assets::ProcessAssets,
    session: &SkirmishLaunchSession,
) {
    if !assets.reads_ares_way() {
        return;
    }
    assets.read_multiplayer_country(
        &IniFile::empty(),
        i32::from(session.local_slot().country.raw_index()),
    );
    assets.refresh_multiplayer_country_bodies();
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalMultiplayerPreferences {
    handle_bytes: Vec<u8>,

    handle_source: HandleSource,
    side: i32,
    side_ex: i32,
    color_index: i32,
    color_ex: i32,
    game_mode: i32,

    toggles: SessionToggles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SessionToggles {

    jol_taunts: bool,
    lan_taunts: bool,

    jol_scroll_text: bool,
    lan_scroll_text: bool,
}

impl Default for SessionToggles {
    fn default() -> Self {

        Self {
            jol_taunts: true,
            lan_taunts: true,
            jol_scroll_text: true,
            lan_scroll_text: true,
        }
    }
}

impl Default for LocalMultiplayerPreferences {
    fn default() -> Self {
        Self {
            handle_bytes: stock_handle_bytes(),
            handle_source: HandleSource::Native,
            side: 0,
            side_ex: 0,
            color_index: 0,
            color_ex: 0,
            game_mode: DEFAULT_MULTIPLAYER_GAME_MODE,
            toggles: SessionToggles::default(),
        }
    }
}

impl LocalMultiplayerPreferences {

    fn update_ini_bytes(&self, content: &[u8], side_name: &str) -> Vec<u8> {

        let handle = encode_multiplayer_handle(
            &self.handle_bytes[..self.handle_bytes.len().min(MULTIPLAYER_HANDLE_LIMIT_BYTES)],
        );
        let (color, color_ex) = saved_color_pick(self.color_index, self.color_ex);
        let color = color.to_string();
        let color_ex = color_ex.to_string();
        let side_ex = self.side_ex.to_string();
        let game_mode = self.game_mode.to_string();
        let updates = [
            ("Handle", handle.as_str()),
            ("Color", color.as_str()),
            ("ColorEx", color_ex.as_str()),
            ("Side", side_name),
            ("SideEx", side_ex.as_str()),
            ("GameMode", game_mode.as_str()),
        ];
        crate::util::ini_writer::set_ini_values(content, "MultiPlayer", &updates)
    }
}

pub(crate) struct CooperativeSetupView<'a> {

    pub player_countries: Option<&'a [String]>,

    pub description: Option<(i32, i32)>,

    pub difficulty: i32,
}

pub(crate) struct CooperativeParts<'a> {
    pub progress: &'a mut CooperativeProgressState,
    pub registry: &'a CooperativeRegistry,
    pub rng: &'a mut SimRng,
}

pub(crate) struct MultiplayerShellRuntime {
    snapshot: MultiplayerSetupSnapshot,
    lan_snapshot: MultiplayerSetupSnapshot,
    jol_snapshot: MultiplayerSetupSnapshot,

    local_preferences: LocalMultiplayerPreferences,

    settings_ini: Vec<u8>,

    lan_observer_mode: i32,

    lan_name_opened: Vec<u8>,

    taunt_clock: crate::app::input::taunt::TauntClock,
    scenario_start_header: crate::map::preview::ScenarioStartHeader,

    scenario_start_staging: crate::map::preview::ScenarioStartStaging,
    scenario_rng: SimRng,

    random_map_options: crate::map::rmg::RmgOptions,

    urban_areas_read: bool,
    ini_path: Option<PathBuf>,

    last_setup: Option<saved_setups::LastSetup>,

    named_setups: Vec<saved_setups::NamedSetup>,
    cooperative_registry: CooperativeRegistry,
    cooperative_progress: CooperativeProgressState,
    cooperative_country_roster: Vec<CooperativeCountryRosterEntry>,

    country_roster_ares: bool,

    cooperative_difficulty: i32,

    scenario_index: usize,
    gameplay_scenario_return_pending: bool,

    lobby_colors: crate::rules::skirmish_colors::SkirmishColorMode,
}

impl MultiplayerShellRuntime {
    pub(crate) fn set_lobby_colors(
        &mut self,
        colors: crate::rules::skirmish_colors::SkirmishColorMode,
    ) {
        self.lobby_colors = colors;
    }

    pub(crate) fn read_multiplayer_settings(
        &mut self,
        process_assets: &mut crate::app::process_assets::ProcessAssets,
    ) {
        let ini = IniFile::from_bytes(&self.settings_ini).unwrap_or_else(|_| IniFile::from_str(""));
        let side = process_assets.read_multiplayer_country(&ini, self.local_preferences.side);
        read_local_preference_fields(&ini, &mut self.local_preferences);
        self.local_preferences.side = side;
        self.refresh_multiplayer_country_catalog(process_assets);
    }

    pub(crate) fn refresh_multiplayer_country_catalog(
        &mut self,
        process_assets: &crate::app::process_assets::ProcessAssets,
    ) {

        let ares = process_assets.reads_ares_way();
        self.country_roster_ares = ares;
        self.cooperative_country_roster = if ares {
            process_assets
                .country_random_rows()
                .into_iter()
                .map(|(id, name, multiplay, random_weight, ai_random_weight)| {
                    CooperativeCountryRosterEntry::new_with_random(
                        id,
                        name,
                        multiplay,
                        random_weight,
                        ai_random_weight,
                    )
                })
                .collect()
        } else {
            process_assets
                .multiplayer_countries()
                .map(|(id, name)| CooperativeCountryRosterEntry::new(id, name))
                .collect()
        };
    }

    pub(crate) fn validate_network_countries(
        &self,
        launch: &SkirmishLaunchSession,
    ) -> Result<(), CooperativeError> {
        for country in launch
            .humans
            .iter()
            .filter(|human| !human.is_observer())
            .map(|human| human.slot.country)
            .chain(launch.opponents.iter().map(|ai| ai.country))
        {
            if usize::from(country.raw_index()) >= self.cooperative_country_roster.len() {
                return Err(CooperativeError::InvalidCountryIndex {
                    index: country.raw_index(),
                    count: self.cooperative_country_roster.len(),
                });
            }
        }
        Ok(())
    }

    pub(crate) fn clear_network_cooperative_partners(&mut self) {
        self.cooperative_progress.clear_network_partners();
    }

    fn update_local_preference_bytes(&self, existing: &[u8]) -> Vec<u8> {
        let name = cooperative::house_type_text(
            self.local_preferences.side,
            &self.cooperative_country_roster,
        );
        self.local_preferences.update_ini_bytes(existing, &name)
    }

    pub(crate) fn scroll_text(&self, mode: crate::sim::scenario_session::ScenarioGameMode) -> bool {
        use crate::sim::scenario_session::ScenarioGameMode;
        match mode {
            ScenarioGameMode::Lan => self.local_preferences.toggles.lan_scroll_text,
            ScenarioGameMode::Jol => self.local_preferences.toggles.jol_scroll_text,
            _ => true,
        }
    }

    pub(crate) fn taunts_on(
        &self,
        mode: crate::sim::scenario_session::ScenarioGameMode,
    ) -> Option<bool> {
        use crate::sim::scenario_session::ScenarioGameMode;
        match mode {
            ScenarioGameMode::Lan => Some(self.local_preferences.toggles.lan_taunts),
            ScenarioGameMode::Jol => Some(self.local_preferences.toggles.jol_taunts),
            _ => None,
        }
    }

    pub(crate) fn admit_taunt(
        &mut self,
        mode: crate::sim::scenario_session::ScenarioGameMode,
        now_ms: u64,
    ) -> bool {
        let admitted = self.taunt_clock.admits(now_ms) && self.taunts_on(mode) == Some(true);
        if admitted {
            self.taunt_clock.sent(now_ms);
        }
        admitted
    }

    pub(crate) fn set_taunts_on(
        &mut self,
        mode: crate::sim::scenario_session::ScenarioGameMode,
        on: bool,
    ) {
        use crate::sim::scenario_session::ScenarioGameMode;
        match mode {
            ScenarioGameMode::Lan => self.local_preferences.toggles.lan_taunts = on,
            ScenarioGameMode::Jol => self.local_preferences.toggles.jol_taunts = on,
            _ => {}
        }
    }

    pub(crate) fn persist_session_toggles(&mut self) {
        self.persist_preferences(|runtime, existing| {
            let toggles = runtime.local_preferences.toggles;
            let migrated = crate::util::ini_writer::remove_ini_keys(
                existing,
                "MultiPlayer",
                &["WOLTaunts", "WOLScrollText"],
            );
            crate::util::ini_writer::set_ini_values(
                &migrated,
                "MultiPlayer",
                &[
                    ("JOLTaunts", persistence::yes_no(toggles.jol_taunts)),
                    ("LANTaunts", persistence::yes_no(toggles.lan_taunts)),
                    (
                        "JOLScrollText",
                        persistence::yes_no(toggles.jol_scroll_text),
                    ),
                    (
                        "LANScrollText",
                        persistence::yes_no(toggles.lan_scroll_text),
                    ),
                ],
            )
        });
    }

    pub(crate) fn local_participant(&self) -> crate::skirmish_launch::SkirmishHumanSlot {
        let preferences = &self.local_preferences;
        crate::skirmish_launch::SkirmishHumanSlot {
            raw_slot_index: Some(0),
            name: crate::util::native_string::widen_bytes(&preferences.handle_bytes),
            slot: picked_seat(
                (preferences.side, preferences.side_ex),
                (preferences.color_index, preferences.color_ex),
            ),
            role: crate::skirmish_launch::LaunchHumanRole::from_observer(self.lan_observer()),
        }
    }

    pub(crate) fn handle_text(&self) -> String {
        crate::util::native_string::acp_decode(&self.local_preferences.handle_bytes)
    }

    fn name_box_bytes(text: &str, opened_text: &str, opened: &[u8]) -> Vec<u8> {
        let mut bytes = if text == opened_text {
            opened.to_vec()
        } else {
            crate::util::native_string::acp_encode(text)
        };
        bytes.truncate(MULTIPLAYER_HANDLE_LIMIT_BYTES);
        bytes
    }

    fn handle_bytes_for(&self, text: &str) -> Vec<u8> {
        Self::name_box_bytes(
            text,
            &player_name_from_profile(&self.handle_text()),
            &self.local_preferences.handle_bytes,
        )
    }

    fn network_snapshot(&self, profile: SetupProfile) -> &MultiplayerSetupSnapshot {
        match profile {
            SetupProfile::Lan => &self.lan_snapshot,
            SetupProfile::Jol => &self.jol_snapshot,
            SetupProfile::Skirmish => unreachable!("offline Skirmish is not a network profile"),
        }
    }

    pub(crate) fn new_network_setup(
        &mut self,
        profile: SetupProfile,
        prefer_computer_mode: bool,
        catalog: &crate::app::scenario_catalog::ScenarioCatalog,
        modes: &[SkirmishGameMode],
        mut options: crate::skirmish_launch::SkirmishLaunchOptions,
        bounds: crate::ui::skirmish_shell::SkirmishTrackbarBounds,
        observe: bool,
        room: crate::app::match_runtime::session::NetworkRoom,
    ) -> anyhow::Result<(
        SkirmishLaunchSession,
        [crate::app::match_runtime::session::NetworkVacancy;
            crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
    )> {
        use crate::app::match_runtime::session::NetworkVacancy;
        use crate::skirmish_launch::{
            AiDifficulty, LaunchStartPosition, LaunchTeam, SkirmishAiSlot, SkirmishLaunchMode,
        };
        let snapshot = self.network_snapshot(profile).clone();
        let mut mode = mode_by_id(modes, snapshot.game_mode)
            .or_else(|| modes.first())
            .ok_or_else(|| anyhow::anyhow!("network setup has no game mode"))?;

        if prefer_computer_mode && !mode.class.policy().lists_in_skirmish {
            mode = modes
                .iter()
                .find(|mode| mode.class == crate::skirmish_modes::MpModeClass::Battle)
                .or_else(|| {
                    modes
                        .iter()
                        .find(|mode| mode.class.policy().lists_in_skirmish)
                })
                .ok_or_else(|| {
                    anyhow::anyhow!("network setup has no computer-capable game mode")
                })?;
        }

        let room_only = room.tournament_or_clan();
        if room_only && mode.class.policy().permits_all_allied {
            mode = modes.first().expect("checked above");
        }

        let records = catalog.records();
        let preferred = usize::try_from(snapshot.scenario_index).unwrap_or(0);
        let valid = |mode: &SkirmishGameMode, index: usize| {

            records.get(index).is_some_and(|record| {
                !record.is_online()
                    && crate::map::skirmish_scenarios::is_valid_map(record, mode, room_only)
            })
        };
        let mut selected = valid(mode, preferred).then_some(preferred);
        if selected.is_none() && mode.class == crate::skirmish_modes::MpModeClass::Cooperative {
            let scenarios: Vec<&str> = records
                .iter()
                .map(|record| record.file_name.as_str())
                .collect();
            selected = self.cooperative_progress.default_scenario(
                &self.cooperative_registry,
                &mut self.scenario_rng,
                &scenarios,
            );
            if selected.is_none() {
                mode = modes.first().expect("checked above");
            }
        }
        let selected = selected
            .or_else(|| (0..records.len()).find(|index| valid(mode, *index)))
            .and_then(|index| records.get(index))
            .ok_or_else(|| anyhow::anyhow!("network game mode has no eligible map"))?;
        options.game_speed = crate::ui::shell::game_speed::SpeedContext::Offline.stored_speed(
            bounds.range(SkirmishTrackbarId::GameSpeed0x529).set_up(
                crate::ui::shell::game_speed::SpeedContext::Offline
                    .visual_position(snapshot.game_speed),
            ),
        );
        options.starting_credits = bounds.credits_value(bounds.set_up_credits(snapshot.credits));
        options.unit_count = bounds
            .range(SkirmishTrackbarId::UnitCount0x50c)
            .set_up(snapshot.unit_count);
        options.short_game = snapshot.short_game;
        options.super_weapons = snapshot.super_weapons_allowed;
        options.build_off_ally = snapshot.build_off_ally;
        options.mcv_redeploy = snapshot.mcv_repacks;
        options.crates = snapshot.crates_appear;
        if let Some(room) = snapshot.room {
            options.set_room_options(room);
        }
        if let Some(session) = snapshot.session {
            options.set_session_options(session);
        }
        let mut local = self.local_participant();
        local.set_observer(observe);
        local.slot.team = if mode.must_ally {
            LaunchTeam::Team(0)
        } else {
            LaunchTeam::None
        };
        let mut vacancies =
            [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT];
        // Opponents are a subset of persisted slots; reserve that upper bound.
        let mut opponents = Vec::with_capacity(snapshot.slots.len());
        for (index, persisted) in snapshot.slots.iter().enumerate() {
            let row = (index + 1) as u8;

            let difficulty = match persisted.row_type {
                4 => Some(AiDifficulty::Easy),
                5 => Some(AiDifficulty::Normal),
                6 => Some(AiDifficulty::Hard),
                _ => None,
            };

            if row >= 8 && i32::from(row) >= selected.player_capacity && difficulty.is_some() {
                vacancies[usize::from(row)] = NetworkVacancy::Closed;
                continue;
            }
            if let Some(difficulty) = difficulty.filter(|_| !observe && !self.lan_observer()) {
                opponents.push(SkirmishAiSlot {
                    raw_slot_index: row,
                    country: menu_country_from_item_data(persisted.country)
                        .unwrap_or(LaunchCountry::America),
                    country_random: persisted.country == RANDOM_ITEM_DATA,
                    color_index: if self.lobby_colors.is_lobby_priority(persisted.colour) {
                        persisted.colour as u8
                    } else {
                        0
                    },
                    color_random: !self.lobby_colors.is_lobby_priority(persisted.colour),
                    start_position: LaunchStartPosition::Auto,
                    team: if mode.allies_allowed {
                        LaunchTeam::Team(3)
                    } else {
                        LaunchTeam::None
                    },
                    difficulty,
                });
            } else if persisted.row_type == 3 {
                vacancies[usize::from(row)] = NetworkVacancy::Closed;
            }

        }
        let launch = SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode::from_game_mode(mode),
            Some(selected.file_name.clone()),
            vec![local],
            0,
            opponents,
            options,
        );
        Ok((launch, vacancies))
    }

    pub(crate) fn remember_network_setup(
        &mut self,
        profile: SetupProfile,
        launch: &SkirmishLaunchSession,
        vacancies: [Option<crate::app::match_runtime::session::NetworkVacancy>;
            crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
        row_choices: [Option<crate::skirmish_launch::SkirmishLocalSlot>;
            crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
        catalog: &crate::app::scenario_catalog::ScenarioCatalog,
    ) {
        use crate::app::match_runtime::session::NetworkVacancy;
        use crate::skirmish_launch::AiDifficulty;
        let snapshot = match profile {
            SetupProfile::Lan => &mut self.lan_snapshot,
            SetupProfile::Jol => &mut self.jol_snapshot,
            SetupProfile::Skirmish => unreachable!("offline Skirmish is not a network profile"),
        };
        snapshot.game_mode = launch.mode.id;
        snapshot.scenario_index = catalog
            .records()
            .iter()
            .position(|record| {
                launch
                    .selected_map_file
                    .as_deref()
                    .is_some_and(|file| file.eq_ignore_ascii_case(&record.file_name))
            })
            .unwrap_or(0) as i32;
        snapshot.game_speed = launch.options.game_speed;
        snapshot.credits = launch.options.starting_credits;
        snapshot.unit_count = launch.options.unit_count;
        snapshot.short_game = launch.options.short_game;
        snapshot.super_weapons_allowed = launch.options.super_weapons;
        snapshot.build_off_ally = launch.options.build_off_ally;
        snapshot.mcv_repacks = launch.options.mcv_redeploy;
        snapshot.crates_appear = launch.options.crates;
        snapshot.room = Some(launch.options.room_options());
        snapshot.session = Some(launch.options.session_options());
        for (index, slot) in snapshot.slots.iter_mut().enumerate() {
            let row = (index + 1) as u8;
            *slot = if let Some(ai) = launch.opponents.iter().find(|ai| ai.raw_slot_index == row) {
                SkirmishPersistedSlot {
                    row_type: match ai.difficulty {
                        AiDifficulty::Easy => 4,
                        AiDifficulty::Normal => 5,
                        AiDifficulty::Hard => 6,
                    },
                    country: ai.country_shell_value(),
                    colour: ai.color_shell_value(),
                }
            } else if let Some(human) = launch
                .humans
                .iter()
                .find(|human| human.raw_slot_index == Some(row))
            {

                SkirmishPersistedSlot {
                    row_type: 2,
                    country: human.slot.country_shell_value(human.is_observer()),
                    colour: human.slot.color_shell_value(),
                }
            } else {
                SkirmishPersistedSlot {
                    row_type: match vacancies[usize::from(row)] {
                        Some(NetworkVacancy::Closed) => 3,
                        Some(NetworkVacancy::OpenObserver) => 7,
                        _ => 2,
                    },
                    country: if vacancies[usize::from(row)] == Some(NetworkVacancy::OpenObserver) {
                        -3
                    } else {
                        row_choices[usize::from(row)]
                            .as_ref()
                            .map_or(RANDOM_ITEM_DATA, |choices| {
                                choices.country_shell_value(false)
                            })
                    },
                    colour: row_choices[usize::from(row)]
                        .as_ref()
                        .map_or(RANDOM_ITEM_DATA, |choices| choices.color_shell_value()),
                }
            };
        }
    }

    pub(crate) fn persist_network_setup(&mut self, profile: SetupProfile) {
        self.persist_preferences(|runtime, existing| {
            let preferences = runtime.update_local_preference_bytes(existing);
            runtime
                .network_snapshot(profile)
                .update_ini_bytes(&preferences)
        });
    }

    pub(crate) fn open_lan_name_box(&mut self) -> String {
        self.lan_name_opened = self.local_preferences.handle_bytes.clone();
        self.handle_text()
    }

    pub(crate) fn set_lan_name(&mut self, name: &str) {
        let opened = &self.lan_name_opened;
        let opened_text = crate::util::native_string::acp_decode(opened);
        self.local_preferences.handle_bytes = Self::name_box_bytes(name, &opened_text, opened);
        self.local_preferences.handle_source = HandleSource::Native;
    }

    pub(crate) fn set_handle(&mut self, name: &str) {
        self.local_preferences.handle_source = HandleSource::Native;
        self.local_preferences.handle_bytes = crate::util::native_string::acp_encode(name);
        self.local_preferences
            .handle_bytes
            .truncate(MULTIPLAYER_HANDLE_LIMIT_BYTES);
    }

    pub(crate) fn accept_online_handle(&mut self, name: &str) -> anyhow::Result<()> {
        validate_online_handle(name)?;
        self.local_preferences.handle_bytes = name.as_bytes().to_vec();
        self.local_preferences.handle_source = HandleSource::AuthenticatedOnline;
        Ok(())
    }

    pub(crate) fn release_online_handle(&mut self) {
        self.local_preferences.handle_source = HandleSource::Native;
        self.local_preferences
            .handle_bytes
            .truncate(MULTIPLAYER_HANDLE_LIMIT_BYTES);
    }

    pub(crate) fn set_side_and_color(&mut self, side: i32, color: i32) {
        let preferences = &mut self.local_preferences;
        (preferences.side, preferences.side_ex) = persona_pick(side);
        (preferences.color_index, preferences.color_ex) = persona_pick(color);
    }

    pub(crate) fn lan_observer(&self) -> bool {
        self.lan_observer_mode != 0
    }

    pub(crate) fn lan_create_observer(&self) -> bool {
        self.lan_observer_mode == 1
    }

    pub(crate) fn set_lan_observer(&mut self, observer: bool) {
        self.lan_observer_mode = i32::from(observer);
    }

    pub(crate) fn reload_observer_mode(&mut self) {
        let ini = IniFile::from_bytes(&self.settings_ini).unwrap_or_else(|_| IniFile::from_str(""));
        self.lan_observer_mode = ini
            .section_or_empty("MultiPlayer")
            .read_int("ObserverMode", 0);
    }

    pub(crate) fn persist_observer_mode(&mut self) {
        self.persist_preferences(|runtime, existing| {
            crate::util::ini_writer::set_ini_values(
                existing,
                "MultiPlayer",
                &[(
                    "ObserverMode",
                    runtime.lan_observer_mode.to_string().as_str(),
                )],
            )
        });
    }

    pub(crate) fn persist_lan_preferences(&mut self) {
        self.persist_preferences(|runtime, existing| {
            let updated = runtime.update_local_preference_bytes(existing);
            crate::util::ini_writer::set_ini_values(
                &updated,
                "MultiPlayer",
                &[(
                    "ObserverMode",
                    runtime.lan_observer_mode.to_string().as_str(),
                )],
            )
        });
    }

    pub(crate) fn persist_local_preferences(&mut self) {
        self.persist_preferences(|runtime, existing| {
            runtime.update_local_preference_bytes(existing)
        });
    }

    pub(crate) fn accept_network_local_color(&mut self, color_index: u8) {
        self.local_preferences.color_index = i32::from(color_index);
    }

    pub(crate) fn set_preferred_game_mode(&mut self, mode: i32) {
        self.local_preferences.game_mode = mode;
    }

    pub(crate) fn update_local_preferences(
        &mut self,
        player: &crate::skirmish_launch::SkirmishHumanSlot,
        mode: i32,
    ) {
        let handle_source = self.local_preferences.handle_source;
        let handle_bytes = if handle_source == HandleSource::AuthenticatedOnline {
            self.local_preferences.handle_bytes.clone()
        } else {

            let mut bytes = crate::util::native_string::narrow_widened(&player.name);
            bytes.truncate(MULTIPLAYER_HANDLE_LIMIT_BYTES);
            bytes
        };
        self.local_preferences = LocalMultiplayerPreferences {
            toggles: self.local_preferences.toggles,
            handle_bytes,
            handle_source,
            side: if player.is_observer() {
                -3
            } else if player.slot.country_random {
                0
            } else {
                menu_country_item_data(player.slot.country)
            },
            side_ex: if !player.is_observer() && player.slot.country_random {
                RANDOM_ITEM_DATA
            } else {
                CONCRETE_ITEM_DATA
            },
            color_index: i32::from(player.slot.color_index),
            color_ex: if player.slot.color_random {
                RANDOM_ITEM_DATA
            } else {
                CONCRETE_ITEM_DATA
            },
            game_mode: mode,
        };
    }

    pub(crate) fn resolve_network_assignments(
        &mut self,
        session: &SkirmishLaunchSession,
        banned: &[LaunchCountry],
    ) -> Result<SkirmishLaunchSession, CooperativeError> {
        let progress = is_cooperative_mode(session).then(|| {
            self.cooperative_progress
                .active()
                .cloned()
                .unwrap_or_default()
        });
        let registry = &self.cooperative_registry;
        let roster = &self.cooperative_country_roster;
        let ares = self.country_roster_ares;
        let mut draw_country = |role, rng: &mut SimRng| {
            draw_shell_country(registry, progress.as_ref(), roster, ares, role, rng, banned)
        };
        let mut assignments = ShellRandomAssignmentState::new(session, self.lobby_colors);
        assignments.resolve_humans(&mut self.scenario_rng, &mut draw_country)?;
        assignments.resolve_ai(&mut self.scenario_rng, &mut draw_country)?;
        let resolved = assignments.finish();
        self.validate_network_countries(&resolved)?;
        Ok(resolved)
    }

    pub(crate) fn initialize(
        seed: u32,
        process_assets: &mut crate::app::process_assets::ProcessAssets,
        ra2_dir: Option<&Path>,
        assets: Option<&AssetManager>,
        startup_rules: Option<&crate::rules::ruleset::RuleSet>,
        defaults: SkirmishGlobalDefaults,
    ) -> Self {
        let mut scenario_rng = SimRng::new(u64::from(seed));
        let cooperative_registry = assets
            .map(CooperativeRegistry::from_assets)
            .transpose()
            .unwrap_or_else(|err| {
                log::warn!("Could not load Cooperative campaign registry: {err}");
                None
            })
            .unwrap_or_default();
        let cooperative_progress =
            CooperativeProgressState::construct(&cooperative_registry, &mut scenario_rng)
                .unwrap_or_else(|err| {
                    log::warn!("Could not construct Cooperative progress state: {err}");
                    CooperativeProgressState::default()
                });
        let cooperative_country_roster = startup_rules
            .map(cooperative_country_roster_from_rules)
            .unwrap_or_default();
        let country_roster_ares = process_assets.reads_ares_way();
        let ini_path = ra2_dir.map(profile_file::path);
        let (
            snapshot,
            [lan_snapshot, jol_snapshot],
            local_preferences,
            lan_observer_mode,
            settings_ini,
        ) = load_persistence(ini_path.as_deref(), defaults);
        let setups_file = saved_setups_path(ini_path.as_deref())
            .and_then(|path| crate::util::file_system::read(path).ok())
            .unwrap_or_default();
        let last_setup = saved_setups::read_last_setup(&setups_file);
        let named_setups = saved_setups::read_named_setups(&setups_file);

        let mut runtime = Self {
            snapshot,
            lan_snapshot,
            jol_snapshot,
            local_preferences,
            settings_ini,
            lan_observer_mode,
            lan_name_opened: Vec::new(),
            taunt_clock: Default::default(),
            scenario_rng,
            random_map_options: crate::map::rmg::RmgOptions::default(),
            urban_areas_read: false,
            ini_path,
            last_setup,
            named_setups,
            cooperative_registry,
            cooperative_progress,
            cooperative_country_roster,
            country_roster_ares,
            cooperative_difficulty: 0,
            scenario_index: 0,
            scenario_start_header: crate::map::preview::ScenarioStartHeader::default(),
            scenario_start_staging: Default::default(),
            gameplay_scenario_return_pending: false,
            lobby_colors: Default::default(),
        };

        runtime.read_multiplayer_settings(process_assets);
        runtime
    }

    #[cfg(test)]
    fn snapshot(&self) -> &MultiplayerSetupSnapshot {
        &self.snapshot
    }

    pub(crate) fn open_skirmish_page(
        &self,
        state: &mut SkirmishShellState,
        catalog: &ScenarioCatalog,
        modes: &[SkirmishGameMode],
    ) {
        let maps = catalog.shell_maps();
        let records = catalog.records();
        self.hydrate_shell(state, maps, modes);

        let last = self
            .last_setup
            .as_ref()
            .and_then(|last| Some((local_map_index(records, &last.map)?, &last.setup)));
        if let Some((index, _)) = last {
            state.selected_map_idx = index;
        } else if records
            .get(state.selected_map_idx)
            .is_some_and(|record| record.is_online())
        {
            state.selected_map_idx = catalog.first_local_index().unwrap_or(records.len());
        }
        align_client_map_mode(state, records, modes);
        crate::ui::skirmish_shell::repair_teams_for_selected_mode(state, modes);
        crate::ui::skirmish_shell::initialize_rows_for_selected_map(state, maps);

        if let Some((_, setup)) = last {
            let shown = SkirmishSavedSetup::capture(state, maps).player;
            let mut setup = setup.clone();
            setup.player.country = shown.country;
            setup.player.color = shown.color;
            setup.apply(state, maps);
        }
        state.repair_country_selections();
    }

    pub(crate) fn named_setups(&self) -> impl Iterator<Item = (&str, u64)> {
        self.named_setups
            .iter()
            .map(|setup| (setup.name.as_str(), setup.saved))
    }

    pub(crate) fn has_named_setup(&self, name: &str) -> bool {
        self.named_setups
            .iter()
            .any(|setup| saved_setups::same_name(&setup.name, name))
    }

    pub(crate) fn save_named_setup(
        &mut self,
        name: &str,
        saved: u64,
        state: &SkirmishShellState,
        maps: &[MapMenuEntry],
    ) {
        let Some(map) = maps.get(state.selected_map_idx) else {
            return;
        };
        let setup = saved_setups::NamedSetup {
            name: name.trim().to_owned(),
            map: saved_setups::map_key(&map.file_name),
            mode: Some(state.selected_mode.id),
            saved,
            setup: SkirmishSavedSetup::capture(state, maps),
        };
        self.update_setups_file(|file| saved_setups::write_named_setup(file, &setup));
        self.named_setups
            .retain(|kept| !saved_setups::same_name(&kept.name, name));
        self.named_setups.push(setup);
    }

    pub(crate) fn delete_named_setup(&mut self, name: &str) {
        self.named_setups
            .retain(|kept| !saved_setups::same_name(&kept.name, name));
        self.update_setups_file(|file| saved_setups::remove_named_setup(file, name));
    }

    pub(crate) fn load_named_setup(
        &self,
        name: &str,
        state: &mut SkirmishShellState,
        catalog: &ScenarioCatalog,
        modes: &[SkirmishGameMode],
    ) -> Option<usize> {
        let named = self
            .named_setups
            .iter()
            .find(|setup| saved_setups::same_name(&setup.name, name))?;
        let maps = catalog.shell_maps();
        let index =
            local_map_index(catalog.records(), &named.map).filter(|index| *index < maps.len())?;
        if let Some(mode) = named.mode.and_then(|id| mode_by_id(modes, id)) {
            state.selected_mode = mode.id.into();
        }
        state.selected_map_idx = index;
        align_client_map_mode(state, catalog.records(), modes);
        crate::ui::skirmish_shell::repair_teams_for_selected_mode(state, modes);
        crate::ui::skirmish_shell::initialize_rows_for_selected_map(state, maps);
        named.setup.apply(state, maps);
        Some(index)
    }

    pub(crate) fn hydrate_shell(
        &self,
        state: &mut SkirmishShellState,
        maps: &[MapMenuEntry],
        modes: &[SkirmishGameMode],
    ) {

        state.selected_mode = mode_by_id(modes, self.snapshot.game_mode)
            .or_else(|| modes.first())
            .map_or(state.selected_mode, |mode| mode.id.into());
        state.selected_map_idx = usize::try_from(self.snapshot.scenario_index)
            .ok()
            .filter(|index| *index < maps.len())
            .unwrap_or(0);

        let bounds = state.trackbar_bounds;
        let speed = bounds.range(SkirmishTrackbarId::GameSpeed0x529);
        let units = bounds.range(SkirmishTrackbarId::UnitCount0x50c);
        state.game_speed = crate::ui::shell::game_speed::SpeedContext::Offline.stored_speed(
            speed.set_up(
                crate::ui::shell::game_speed::SpeedContext::Offline
                    .visual_position(self.snapshot.game_speed),
            ),
        );
        state.starting_credits = bounds.set_up_credits(self.snapshot.credits);
        state.unit_count = units.set_up(self.snapshot.unit_count);
        state.short_game = self.snapshot.short_game;
        state.super_weapons = self.snapshot.super_weapons_allowed;
        state.build_off_ally = self.snapshot.build_off_ally;
        state.mcv_redeploy = self.snapshot.mcv_repacks;
        state.crates = self.snapshot.crates_appear;
        if let Some(session) = self.snapshot.session {
            state.session = crate::skirmish_launch::SessionOptions {
                tech_level: crate::ui::skirmish_shell::game_options::admitted_tech_level(
                    session.tech_level,
                )
                .unwrap_or(state.session.tech_level),
                ..session
            };
        }

        state.player_name = player_name_from_profile(&self.handle_text());
        state.player_country =
            LaunchCountry::from_country_index(self.local_preferences.side.max(0) as u32);
        state.player_country_random = self.local_preferences.side_ex == RANDOM_ITEM_DATA;
        state.player_color_index = usize::try_from(self.local_preferences.color_index).unwrap_or(0);
        state.player_color_claimed = self.local_preferences.color_ex != RANDOM_ITEM_DATA;

        if self.local_preferences.color_index
            > i32::from(crate::rules::skirmish_colors::OBSERVER_PRIORITY)
            && !state
                .lobby_colors()
                .is_lobby_priority(self.local_preferences.color_index)
        {
            state.player_color_index = 0;
            state.player_color_claimed = false;
        }

        for (opponent, persisted) in state.opponents.iter_mut().zip(self.snapshot.slots.iter()) {
            opponent.row_type = ai_row_type_from_persisted(persisted.row_type);
            opponent.enabled = opponent.row_type.is_active();
            if let Some(difficulty) = opponent.row_type.difficulty() {
                opponent.difficulty = difficulty;
            }

            opponent.country_random = persisted.country == RANDOM_ITEM_DATA;
            if let Some(country) = menu_country_from_item_data(persisted.country) {
                opponent.country = country;
                opponent.country_random = false;
            }

            opponent.color_claimed = state.lobby_colors.is_lobby_priority(persisted.colour);
            if opponent.color_claimed {
                opponent.color_index = persisted.colour as usize;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn pack_shell_snapshot(
        &mut self,
        state: &SkirmishShellState,
        maps: &[MapMenuEntry],
        modes: &[SkirmishGameMode],
    ) {
        pack_snapshot_selection(&mut self.snapshot, state, maps, modes);
        pack_snapshot_slots(&mut self.snapshot, state);
        pack_snapshot_options(&mut self.snapshot, state);
    }

    pub(crate) fn close_shell_transaction(
        &mut self,
        state: &SkirmishShellState,
        maps: &[MapMenuEntry],
        modes: &[SkirmishGameMode],
        session: &SkirmishLaunchSession,
    ) -> Result<SkirmishLaunchSession, CooperativeError> {
        self.remember_last_setup(state, maps);
        pack_snapshot_selection(&mut self.snapshot, state, maps, modes);

        let staged_session = SkirmishLaunchSession::from_rows(
            session.mode.clone(),
            session.selected_map_file.clone(),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: session.local_player().name.clone(),
                slot: session.local_slot().clone(),
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
            }],
            0,
            Vec::new(),
            session.options.clone(),
        );

        let registry = &self.cooperative_registry;
        let roster = &self.cooperative_country_roster;
        let ares = self.country_roster_ares;
        let mut assignments = ShellRandomAssignmentState::new(&staged_session, self.lobby_colors);
        let mut draw_country = |role, rng: &mut SimRng| {
            draw_shell_country(registry, None, roster, ares, role, rng, &[])
        };

        assignments.resolve_local_country(&mut self.scenario_rng, &mut draw_country)?;
        assignments.pack_ai_assignments(&session.opponents);
        pack_snapshot_slots(&mut self.snapshot, state);
        assignments.resolve_local_color(&mut self.scenario_rng);
        assignments.resolve_ai(&mut self.scenario_rng, &mut draw_country)?;
        pack_snapshot_options(&mut self.snapshot, state);
        let resolved = assignments.finish();
        self.validate_network_countries(&resolved)?;

        let handle_bytes = self.handle_bytes_for(&state.player_name);
        self.local_preferences = LocalMultiplayerPreferences {
            toggles: self.local_preferences.toggles,
            handle_bytes,
            handle_source: HandleSource::Native,
            side: menu_country_item_data(resolved.local_slot().country),
            side_ex: if state.player_country_random {
                RANDOM_ITEM_DATA
            } else {
                CONCRETE_ITEM_DATA
            },
            color_index: i32::from(resolved.local_slot().color_index),
            color_ex: if state.player_color_claimed {
                CONCRETE_ITEM_DATA
            } else {
                RANDOM_ITEM_DATA
            },
            game_mode: self.snapshot.game_mode,
        };
        Ok(resolved)
    }

    pub(crate) fn pack_durable_state(
        &mut self,
        state: &SkirmishShellState,
        maps: &[MapMenuEntry],
        modes: &[SkirmishGameMode],
    ) {
        self.remember_last_setup(state, maps);
        pack_snapshot_selection(&mut self.snapshot, state, maps, modes);
        pack_snapshot_slots(&mut self.snapshot, state);
        pack_snapshot_options(&mut self.snapshot, state);
        self.local_preferences.handle_bytes = self.handle_bytes_for(&state.player_name);
        self.local_preferences.handle_source = HandleSource::Native;
        self.local_preferences.game_mode = self.snapshot.game_mode;
        if state.player_country_random {
            self.local_preferences.side_ex = RANDOM_ITEM_DATA;
        } else {
            self.local_preferences.side = menu_country_item_data(state.player_country);
            self.local_preferences.side_ex = CONCRETE_ITEM_DATA;
        }
        if state.player_color_claimed {
            self.local_preferences.color_index = i32::try_from(state.player_color_index)
                .unwrap_or(self.local_preferences.color_index);
            self.local_preferences.color_ex = CONCRETE_ITEM_DATA;
        } else {
            self.local_preferences.color_ex = RANDOM_ITEM_DATA;
        }
    }

    pub(crate) fn cooperative_setup_view(&self) -> CooperativeSetupView<'_> {
        CooperativeSetupView {
            player_countries: self
                .cooperative_progress
                .setup_countries(&self.cooperative_registry),
            description: self.cooperative_progress.description(),
            difficulty: self.cooperative_difficulty,
        }
    }

    pub(crate) fn cooperative_parts(&mut self) -> CooperativeParts<'_> {
        CooperativeParts {
            progress: &mut self.cooperative_progress,
            registry: &self.cooperative_registry,
            rng: &mut self.scenario_rng,
        }
    }

    pub(crate) fn cooperative_campaign_text(&self) -> Option<String> {
        self.cooperative_progress
            .active()?
            .campaign_text(&self.cooperative_registry)
    }

    pub(crate) fn cooperative_campaign_count(&self) -> u32 {
        self.cooperative_registry.campaigns.len() as u32
    }

    pub(crate) fn cooperative_registry(&self) -> &CooperativeRegistry {
        &self.cooperative_registry
    }

    pub(crate) fn cooperative_campaign_name(&self, campaign: usize) -> Option<&str> {
        self.cooperative_registry
            .campaign(campaign)
            .map(|campaign| campaign.campaign_name.as_str())
    }

    pub(crate) fn cooperative_campaign_for_scenario(&self, scenario: &str) -> Option<usize> {
        self.cooperative_registry.campaign_for_scenario(scenario)
    }

    pub(crate) fn cooperative_admit_country(&self, slot: &mut SkirmishLocalSlot) {
        if self.cooperative_progress.admits_country(
            &self.cooperative_registry,
            &self.cooperative_country_roster,
            slot.country_shell_value(false),
        ) {
            return;
        }
        match self.cooperative_default_country() {
            Some(country) => {
                slot.country = country;
                slot.country_random = false;
            }
            None => slot.country_random = true,
        }
    }

    pub(crate) fn cooperative_default_country(&self) -> Option<LaunchCountry> {
        let roster = &self.cooperative_country_roster;
        let index = (self.cooperative_progress).default_country(&self.cooperative_registry, roster);
        usize::try_from(index)
            .ok()
            .filter(|index| *index < roster.len())
            .map(|index| LaunchCountry::from_country_index(index as u32))
    }

    pub(crate) fn bind_network_cooperative_partners(
        &mut self,
        launch: &SkirmishLaunchSession,
    ) -> bool {
        let names: Vec<_> = launch
            .humans
            .iter()
            .map(|human| human.name.as_str())
            .collect();
        self.cooperative_progress.bind_network_partners(&names)
    }

    pub(crate) fn cooperative_player_countries(&self) -> Option<Vec<LaunchCountry>> {
        let countries = self.cooperative_setup_view().player_countries?;
        Some(
            cooperative::country_indices_in_authored_order(
                countries,
                &self.cooperative_country_roster,
            )
            .into_iter()
            .map(|index| LaunchCountry::from_country_index(index as u32))
            .collect(),
        )
    }

    pub(crate) fn start_staging(&self) -> crate::map::preview::ScenarioStartStaging {
        self.scenario_start_staging
    }

    pub(crate) fn stage_generated_starts(
        &mut self,
        staging: crate::map::preview::ScenarioStartStaging,
    ) {
        self.scenario_start_staging = staging;
    }

    pub(crate) fn observe_map_preview(&mut self, map: &MapMenuEntry) {
        self.scenario_start_header.apply(map.preview.start_header);
    }

    pub(crate) fn prepare_network_mode_start(
        &self,
        session: &SkirmishLaunchSession,
        map: &MapMenuEntry,
    ) -> Result<cooperative::CooperativeAiPreparation, CooperativeError> {
        if !session.mode.class.uses_cooperative_setup() {
            return Ok(Default::default());
        }

        let campaign = self.cooperative_progress.campaign();
        cooperative::prepare_ai(
            &self.cooperative_registry,
            self.cooperative_progress.active(),
            campaign,
            self.scenario_start_header,
            map.player_capacity,
            self.cooperative_difficulty,
            &session.opponents,
        )
    }

    pub(crate) fn complete_network_mode_assignments(
        &mut self,
        session: &SkirmishLaunchSession,
    ) -> Result<(), CooperativeError> {
        if !session.mode.class.uses_cooperative_setup() {
            return Ok(());
        }

        let campaign = self.cooperative_progress.campaign();
        let colors: Vec<_> = session
            .humans
            .iter()
            .map(|human| i32::from(human.slot.color_index))
            .collect();
        self.cooperative_progress
            .prepare_round_assignments(
                &self.cooperative_registry,
                campaign,
                &self.cooperative_country_roster,
                &colors,
                &mut self.scenario_rng,
            )
            .map(drop)
    }

    pub(crate) fn cooperative_difficulty(&self) -> i32 {
        self.cooperative_difficulty
    }

    pub(crate) fn scenario_index(&self) -> usize {
        self.scenario_index
    }

    pub(crate) fn set_scenario_index(&mut self, index: usize) {
        self.scenario_index = index;
    }

    pub(crate) fn set_cooperative_difficulty(&mut self, difficulty: i32) {
        self.cooperative_difficulty = difficulty;
    }

    pub(crate) fn persist_snapshot(&mut self) {
        self.persist_preferences(|runtime, existing| runtime.update_persistence_bytes(existing));
        if let Some(last) = &self.last_setup {
            self.update_setups_file(|file| saved_setups::write_last_setup(file, last));
        }
    }

    pub(crate) fn record_cooperative_win(
        &mut self,
        rows: [&cooperative::CooperativeMissionRow; 2],
        elapsed: i32,
        house: [(i32, i32); 2],
    ) -> Option<bool> {
        let record = self.cooperative_progress.active_mut()?;
        record.record_win(rows, elapsed);
        match record.coop_save(
            &self.cooperative_registry,
            &self.cooperative_country_roster,
            house,
        ) {
            cooperative::CoopSave::Failed => Some(false),
            cooperative::CoopSave::Unchanged => Some(true),
            cooperative::CoopSave::Write { section, values } => {
                self.write_coop_save(&section, &values);
                Some(true)
            }
        }
    }

    fn coop_save_path(&self) -> Option<std::path::PathBuf> {
        self.ini_path
            .as_deref()
            .and_then(Path::parent)
            .map(|dir| dir.join(cooperative::COOP_SAVE_INI))
    }

    fn remember_last_setup(&mut self, state: &SkirmishShellState, maps: &[MapMenuEntry]) {
        if let Some(map) = maps.get(state.selected_map_idx) {
            self.last_setup = Some(saved_setups::LastSetup {
                map: saved_setups::map_key(&map.file_name),
                setup: SkirmishSavedSetup::capture(state, maps),
            });
        }
    }

    fn update_setups_file(&self, update: impl FnOnce(&[u8]) -> Vec<u8>) {
        let Some(path) = saved_setups_path(self.ini_path.as_deref()) else {
            return;
        };
        let existing = crate::util::file_system::read(&path).unwrap_or_default();
        if let Err(err) = crate::util::file_system::write(&path, update(&existing)) {
            log::warn!("Could not write {}: {err}", path.display());
        }
    }

    pub(crate) fn cooperative_save(&self) -> Option<IniFile> {
        let bytes = crate::util::file_system::read(self.coop_save_path()?).ok()?;
        Some(IniFile::from_bytes(&bytes).unwrap_or_else(|_| IniFile::from_str("")))
    }

    fn write_coop_save(&self, section: &str, values: &[(String, String)]) {
        let Some(path) = self.coop_save_path() else {
            return;
        };
        let existing = crate::util::file_system::read(&path).unwrap_or_default();
        let values: Vec<(&str, &str)> = values
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        let updated = crate::util::ini_writer::replace_ini_section(&existing, section, &values);
        if let Err(err) = crate::util::file_system::write(&path, updated) {
            log::warn!("Could not write {}: {err}", path.display());
        }
    }

    pub(crate) fn cooperative_can_continue(&self) -> Option<bool> {
        Some(self.cooperative_progress.active()?.can_continue())
    }

    pub(crate) fn cooperative_campaign_end(
        &self,
        first_house_name: &[u8],
    ) -> Option<(i32, Option<([[i32; 4]; 2], i32)>)> {
        let record = self.cooperative_progress.active()?;
        (!record.can_continue()).then(|| {
            (
                record.campaign_type,
                record.campaign_end_tallies(first_house_name),
            )
        })
    }

    pub(crate) fn cooperative_next_scenario_token(&self) -> Option<&str> {
        self.cooperative_progress.active()?.next_scenario_token()
    }

    fn persist_preferences(&mut self, update: impl Fn(&Self, &[u8]) -> Vec<u8>) {

        let process_updated = update(self, &self.settings_ini);
        self.settings_ini = process_updated;
        let Some(path) = self.ini_path.as_deref() else {
            return;
        };
        let Some(directory) = path.parent() else {
            return;
        };
        if let Err(err) = profile_file::update(directory, |existing| update(self, existing)) {
            log::warn!("Could not write {}: {err}", path.display());
        }
    }

    fn update_persistence_bytes(&self, existing: &[u8]) -> Vec<u8> {
        let updated = self.update_local_preference_bytes(existing);
        self.snapshot.update_ini_bytes(&updated)
    }

    pub(crate) fn mark_gameplay_scenario_return_pending(&mut self) {
        self.gameplay_scenario_return_pending = true;
    }

    pub(crate) fn begin_fresh_scenario_load(&mut self) {
        self.scenario_start_header = crate::map::preview::ScenarioStartHeader::default();
    }

    pub(crate) fn observe_loaded_scenario_header(
        &mut self,
        ini: &crate::rules::ini_parser::IniFile,
    ) {
        self.scenario_start_header.read_ini(ini);
    }

    pub(crate) fn capture_returned_gameplay_scenario(
        &mut self,
        gameplay_rng: SimRng,
        start_header: crate::map::preview::ScenarioStartHeader,
    ) -> bool {
        if !self.gameplay_scenario_return_pending {
            return false;
        }
        self.scenario_rng = gameplay_rng;
        self.scenario_start_header = start_header;
        self.gameplay_scenario_return_pending = false;
        true
    }

    pub(crate) fn random_map_options_for_setup(&mut self) -> crate::map::rmg::RmgOptions {
        if self.random_map_options.seed == -1 {
            self.random_map_options.seed =
                self.scenario_rng.next_range_u32_inclusive(0, 0xFFFF) as i32;
        }
        self.random_map_options.normalize();
        self.random_map_options.clone()
    }

    pub(crate) fn read_generate_urban_areas_once(
        &mut self,
        settings: &crate::map::rmg::RmgSettings,
    ) {
        if !self.urban_areas_read {
            self.random_map_options.urban_areas = settings.generate_urban_areas;
            self.urban_areas_read = true;
        }
    }

    pub(crate) fn remember_random_map_options(&mut self, options: &crate::map::rmg::RmgOptions) {
        self.random_map_options = options.clone();
        self.random_map_options.normalize();
    }

    pub(crate) fn replay_random_map_preview_construction(
        &mut self,
        trace: &crate::map::rmg::RmgConstructionTrace,
    ) {
        for (expected_ordinal, event) in trace.events.iter().enumerate() {
            debug_assert_eq!(event.ordinal, expected_ordinal);
            let _ = self.scenario_rng.next_u32();
        }
    }

    #[cfg(test)]
    fn scenario_rng_state(&self) -> u64 {
        self.scenario_rng.state()
    }

    #[cfg(test)]
    pub(crate) fn scenario_rng_logical_state_for_test(
        &self,
    ) -> crate::sim::rng::SimRngLogicalState {
        self.scenario_rng.logical_state()
    }
}

fn pack_snapshot_selection(
    snapshot: &mut MultiplayerSetupSnapshot,
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
    modes: &[SkirmishGameMode],
) {
    snapshot.game_mode = state
        .selected_mode
        .resolve(modes)
        .or_else(|| modes.first())
        .map(|mode| mode.id)
        .unwrap_or(0);
    snapshot.scenario_index = if state.selected_map_idx < maps.len() {
        i32::try_from(state.selected_map_idx).unwrap_or(0)
    } else {
        0
    };
}

fn pack_snapshot_slots(snapshot: &mut MultiplayerSetupSnapshot, state: &SkirmishShellState) {
    for (index, destination) in snapshot.slots.iter_mut().enumerate() {
        let Some(opponent) = state.opponents.get(index) else {
            *destination = SkirmishPersistedSlot {
                row_type: 1,
                country: RANDOM_ITEM_DATA,
                colour: RANDOM_ITEM_DATA,
            };
            continue;
        };
        *destination = SkirmishPersistedSlot {
            row_type: persisted_row_type(opponent.row_type),
            country: if opponent.country_random {
                RANDOM_ITEM_DATA
            } else {
                menu_country_item_data(opponent.country)
            },
            colour: if opponent.color_claimed {
                i32::try_from(opponent.color_index).unwrap_or(RANDOM_ITEM_DATA)
            } else {
                RANDOM_ITEM_DATA
            },
        };
    }
}

fn pack_snapshot_options(snapshot: &mut MultiplayerSetupSnapshot, state: &SkirmishShellState) {
    snapshot.game_speed = state.game_speed;
    snapshot.credits = state.credits();
    snapshot.unit_count = state.unit_count;
    snapshot.short_game = state.short_game;
    snapshot.super_weapons_allowed = state.super_weapons;
    snapshot.build_off_ally = state.build_off_ally;
    snapshot.mcv_repacks = state.mcv_redeploy;
    snapshot.crates_appear = state.crates;
    snapshot.session = Some(state.session);
}

pub(crate) fn skirmish_global_defaults(state: &SkirmishShellState) -> SkirmishGlobalDefaults {
    SkirmishGlobalDefaults {
        game_mode: state.selected_mode.id,
        scenario_index: i32::try_from(state.selected_map_idx).unwrap_or(0),
        game_speed: state.game_speed,
        credits: state.credits(),
        unit_count: state.unit_count,
        short_game: state.short_game,
        super_weapons_allowed: state.super_weapons,
        build_off_ally: state.build_off_ally,
        mcv_repacks: state.mcv_redeploy,
        crates_appear: state.crates,
        session: state.session,
    }
}

fn draw_shell_country(
    registry: &CooperativeRegistry,
    progress: Option<&CooperativeProgressRecord>,
    roster: &[CooperativeCountryRosterEntry],
    ares: bool,
    role: RandomCountryRole,
    rng: &mut SimRng,
    banned: &[LaunchCountry],
) -> Result<LaunchCountry, CooperativeError> {
    if progress.is_some() {
        return draw_native_shell_country(registry, progress, roster, ares, role, rng);
    }

    for _ in 0..64 {
        let country = draw_native_shell_country(registry, progress, roster, ares, role, rng)?;
        if !banned.contains(&country) {
            return Ok(country);
        }
    }
    Err(CooperativeError::NoEligibleRandomCountries)
}

fn draw_native_shell_country(
    registry: &CooperativeRegistry,
    progress: Option<&CooperativeProgressRecord>,
    roster: &[CooperativeCountryRosterEntry],
    ares: bool,
    role: RandomCountryRole,
    rng: &mut SimRng,
) -> Result<LaunchCountry, CooperativeError> {
    if let Some(progress) = progress {
        let cooperative_role = match role {
            RandomCountryRole::Human => CooperativeCountryRole::Player,
            RandomCountryRole::Ai { .. } => CooperativeCountryRole::Enemy,
        };
        draw_country_for_progress(registry, progress, cooperative_role, roster, rng)
            .map(|index| LaunchCountry::from_country_index(index as u32))
    } else if ares {

        let ai = matches!(role, RandomCountryRole::Ai { .. });
        let weight = |entry: &CooperativeCountryRosterEntry| {
            if ai {
                entry.ai_random_weight
            } else {
                entry.random_weight
            }
        };
        let total: u64 = roster
            .iter()
            .filter(|entry| entry.multiplay && weight(entry) > 0)
            .map(|entry| u64::try_from(weight(entry)).unwrap_or(0))
            .sum();
        if total == 0 {
            return Err(CooperativeError::NoEligibleRandomCountries);
        }
        let draw = u64::from(
            rng.next_range_u32_inclusive(0, u32::try_from(total - 1).unwrap_or(u32::MAX)),
        );
        let mut cumulative = 0u64;
        for (index, entry) in roster.iter().enumerate() {
            if !entry.multiplay || weight(entry) <= 0 {
                continue;
            }
            cumulative += u64::try_from(weight(entry)).unwrap_or(0);
            if draw < cumulative {
                return Ok(LaunchCountry::from_country_index(index as u32));
            }
        }
        Err(CooperativeError::NoEligibleRandomCountries)
    } else {
        Ok(LaunchCountry::draw_stock(rng))
    }
}

fn load_persistence(
    path: Option<&Path>,
    defaults: SkirmishGlobalDefaults,
) -> (
    MultiplayerSetupSnapshot,
    [MultiplayerSetupSnapshot; 2],
    LocalMultiplayerPreferences,
    i32,
    Vec<u8>,
) {
    let fallback = || {
        (
            MultiplayerSetupSnapshot::from_global_defaults(defaults, SetupProfile::Skirmish),
            [SetupProfile::Lan, SetupProfile::Jol]
                .map(|profile| MultiplayerSetupSnapshot::from_global_defaults(defaults, profile)),
            LocalMultiplayerPreferences::default(),
            0,
            Vec::new(),
        )
    };
    let Some(path) = path else {
        return fallback();
    };
    match crate::util::file_system::read(path) {
        Ok(bytes) => {
            let snapshot = read_setup_snapshot(&bytes, defaults, SetupProfile::Skirmish)
                .unwrap_or_else(|err| {
                    log::warn!(
                        "Could not parse Skirmish settings from {}: {err}",
                        path.display()
                    );
                    MultiplayerSetupSnapshot::from_global_defaults(defaults, SetupProfile::Skirmish)
                });

            let observer = IniFile::from_bytes(&bytes).ok().map_or(0, |ini| {
                ini.section_or_empty("MultiPlayer")
                    .read_int("ObserverMode", 0)
            });
            let network = [SetupProfile::Lan, SetupProfile::Jol].map(|profile| {
                read_setup_snapshot(&bytes, defaults, profile).unwrap_or_else(|_| {
                    MultiplayerSetupSnapshot::from_global_defaults(defaults, profile)
                })
            });
            (
                snapshot,
                network,
                LocalMultiplayerPreferences::default(),
                observer,
                bytes,
            )
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => fallback(),
        Err(err) => {
            log::warn!(
                "Could not read Skirmish settings from {}: {err}",
                path.display()
            );
            fallback()
        }
    }
}

fn read_local_preference_fields(ini: &IniFile, preferences: &mut LocalMultiplayerPreferences) {
    let Some(section) = ini.section("MultiPlayer") else {
        return;
    };

    let default_handle: Vec<u16> = preferences
        .handle_bytes
        .iter()
        .map(|byte| u16::from(*byte))
        .collect();
    let handle_bytes: Vec<u8> = section
        .read_comma_hex_utf16("Handle", &default_handle, MULTIPLAYER_HANDLE_UNITS)
        .into_iter()
        .map(|unit| unit as u8)
        .take_while(|byte| *byte != 0)
        .take(MULTIPLAYER_HANDLE_LIMIT_BYTES)
        .collect();
    if preferences.handle_source == HandleSource::Native && !handle_bytes.is_empty() {
        preferences.handle_bytes = handle_bytes;
    }

    if preferences.handle_bytes == DEFAULT_MULTIPLAYER_HANDLE {
        preferences.handle_bytes = stock_handle_bytes();
    }

    preferences.color_index = section.read_int("Color", preferences.color_index);
    preferences.side_ex = section.read_int("SideEx", preferences.side_ex);
    preferences.color_ex = section.read_int("ColorEx", preferences.color_ex);
    (preferences.color_index, preferences.color_ex) =
        loaded_color_pick(preferences.color_index, preferences.color_ex);
    preferences.game_mode = section.read_int("GameMode", DEFAULT_MULTIPLAYER_GAME_MODE);

    let toggles = &mut preferences.toggles;
    toggles.jol_taunts = section.read_bool(
        "JOLTaunts",
        section.read_bool("WOLTaunts", toggles.jol_taunts),
    );
    toggles.lan_taunts = section.read_bool("LANTaunts", toggles.lan_taunts);
    toggles.jol_scroll_text = section.read_bool(
        "JOLScrollText",
        section.read_bool("WOLScrollText", toggles.jol_scroll_text),
    );
    toggles.lan_scroll_text = section.read_bool("LANScrollText", toggles.lan_scroll_text);
}

fn encode_multiplayer_handle(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len().saturating_mul(3));
    for byte in bytes {
        encoded.push_str(&format!("{byte:x},"));
    }
    encoded
}

fn is_cooperative_mode(session: &SkirmishLaunchSession) -> bool {
    session.mode.class == crate::skirmish_modes::MpModeClass::Cooperative
}

fn ai_row_type_from_persisted(value: i32) -> SkirmishAiRowType {
    match value {
        4 => SkirmishAiRowType::Hard,
        5 => SkirmishAiRowType::Normal,
        6 => SkirmishAiRowType::Easy,
        _ => SkirmishAiRowType::None,
    }
}

fn persisted_row_type(value: SkirmishAiRowType) -> i32 {
    match value {
        SkirmishAiRowType::None => 1,
        SkirmishAiRowType::Hard => 4,
        SkirmishAiRowType::Normal => 5,
        SkirmishAiRowType::Easy => 6,
    }
}

fn local_map_index(records: &[SkirmishScenarioRecord], map: &str) -> Option<usize> {
    records
        .iter()
        .position(|record| !record.is_online() && saved_setups::map_key(&record.file_name) == map)
}

fn align_client_map_mode(
    state: &mut SkirmishShellState,
    records: &[SkirmishScenarioRecord],
    modes: &[SkirmishGameMode],
) {
    let Some(record) = records
        .get(state.selected_map_idx)
        .filter(|record| record.source == SkirmishScenarioSource::ClientCatalog)
    else {
        return;
    };
    let supports = |mode: &SkirmishGameMode| record_matches_mode(record, mode);
    if !state.selected_mode.resolve(modes).is_some_and(supports)
        && let Some(index) = modes.iter().position(supports)
        && let Some(selection) = SkirmishModeSelection::for_skirmish_row(index, modes)
    {
        state.selected_mode = selection;
    }
}

fn saved_setups_path(ini_path: Option<&Path>) -> Option<PathBuf> {
    Some(ini_path?.parent()?.join(saved_setups::FILE_NAME))
}

fn persona_pick(value: i32) -> (i32, i32) {
    if value == RANDOM_ITEM_DATA {
        (0, RANDOM_ITEM_DATA)
    } else {
        (value, CONCRETE_ITEM_DATA)
    }
}

fn saved_color_pick(color: i32, color_ex: i32) -> (i32, i32) {
    if !is_extra_color(color) {
        (color, color_ex)
    } else if color_ex == RANDOM_ITEM_DATA {
        (0, RANDOM_ITEM_DATA)
    } else {
        (0, color)
    }
}

fn loaded_color_pick(color: i32, color_ex: i32) -> (i32, i32) {
    if is_extra_color(color_ex) {
        (color_ex, CONCRETE_ITEM_DATA)
    } else {
        (color, color_ex)
    }
}

fn is_extra_color(color: i32) -> bool {
    use crate::rules::skirmish_colors::{FIRST_EXTRA_PRIORITY, MAX_EXTRA_COLORS};
    let first = i32::from(FIRST_EXTRA_PRIORITY);
    (first..first + MAX_EXTRA_COLORS as i32).contains(&color)
}

fn picked_seat(
    (side, side_ex): (i32, i32),
    (color, color_ex): (i32, i32),
) -> crate::skirmish_launch::SkirmishLocalSlot {
    crate::skirmish_launch::SkirmishLocalSlot {
        country: LaunchCountry::from_country_index(side.max(0) as u32),
        country_random: side_ex == RANDOM_ITEM_DATA,
        color_index: u8::try_from(color).unwrap_or(0),
        color_random: color_ex == RANDOM_ITEM_DATA,
        start_position: crate::skirmish_launch::LaunchStartPosition::Auto,
        team: crate::skirmish_launch::LaunchTeam::None,
    }
}

pub(crate) fn persona_seat(country: i32, color: i32) -> crate::skirmish_launch::SkirmishLocalSlot {
    picked_seat(persona_pick(country), persona_pick(color))
}

pub(crate) fn seat_items(slot: &crate::skirmish_launch::SkirmishLocalSlot) -> (i32, i32) {
    (slot.country_shell_value(false), slot.color_shell_value())
}

fn menu_country_from_item_data(value: i32) -> Option<LaunchCountry> {
    u16::try_from(value)
        .ok()
        .map(|index| LaunchCountry::from_country_index(u32::from(index)))
}

fn menu_country_item_data(country: LaunchCountry) -> i32 {
    i32::from(country.raw_index())
}

fn cooperative_country_roster_from_rules(
    rules: &crate::rules::ruleset::RuleSet,
) -> Vec<CooperativeCountryRosterEntry> {
    rules
        .cooperative_country_candidates()
        .map(|(id, name)| {
            CooperativeCountryRosterEntry::new_with_random(
                id,
                name,
                rules.country_multiplay(id),
                rules.country_random_weight(id),
                rules.country_ai_random_weight(id),
            )
        })
        .collect()
}

#[cfg(test)]
fn controlled_ten_country_roster() -> Vec<CooperativeCountryRosterEntry> {
    [
        "Americans",
        "Alliance",
        "French",
        "Germans",
        "British",
        "Africans",
        "Arabs",
        "Confederation",
        "Russians",
        "YuriCountry",
    ]
    .into_iter()
    .map(|id| CooperativeCountryRosterEntry::new_with_random(id, None, true, 1, 1))
    .collect()
}

const _: [(); SKIRMISH_PERSISTED_SLOT_COUNT] = [(); crate::skirmish_launch::SKIRMISH_AI_SLOT_COUNT];

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use crate::map::preview::PreviewSection;
    use crate::skirmish_launch::{
        AiDifficulty, LaunchStartPosition, LaunchTeam, SkirmishAiSlot, SkirmishLaunchMode,
        SkirmishLaunchOptions, SkirmishLocalSlot,
    };

    #[test]
    fn seat_items_give_back_the_persona_picks() {
        for (country, color) in [(RANDOM_ITEM_DATA, RANDOM_ITEM_DATA), (5, 3), (0, 0)] {
            assert_eq!(seat_items(&persona_seat(country, color)), (country, color));
        }
    }

    fn map_named(file_name: &str) -> MapMenuEntry {
        MapMenuEntry {
            file_name: file_name.to_string(),
            display_name: "Test".to_string(),
            author: None,
            preview: PreviewSection::default(),
            multiplayer_start_waypoints: Vec::new(),
            player_capacity: 8,
            preview_source_bounds: None,
        }
    }

    fn map() -> MapMenuEntry {
        map_named("test.mmx")
    }

    fn mode() -> SkirmishGameMode {
        SkirmishGameMode {
            class: crate::skirmish_modes::MpModeClass::Battle,
            id: 1,
            ui_name_key: "GUI:Battle".to_string(),
            tooltip_key: "STT:ModeBattle".to_string(),
            override_file: "MPBattleMD.ini".to_string(),
            map_filter: "standard".to_string(),
            random_maps_allowed: true,
            allies_allowed: true,
            must_ally: false,
            jol_tournament_allowed: true,
            jol_clan_tournament_allowed: true,
        }
    }

    fn cooperative_mode() -> SkirmishGameMode {
        SkirmishGameMode {
            class: crate::skirmish_modes::MpModeClass::Cooperative,
            override_file: "MPCoopMD.ini".to_string(),
            ..mode()
        }
    }

    fn cooperative_registry() -> CooperativeRegistry {
        CooperativeRegistry::from_ini(&IniFile::from_str(
            "[Campaigns]\n1=Allied\n2=World\n\
             [Allied]\nNumberOfCampaignMaps=2\n\
             CampaignPlayer1=Americans\nCampaignEnemy1=Russians\n\
             CampaignPlayer2=Americans\nCampaignEnemy2=Russians\n\
             Map1=A1,A1B,A1C\nMap2=A2,A2B,A2C\n\
             [World]\nNumberOfCampaignMaps=1\n\
             CampaignPlayer1=Americans\nCampaignEnemy1=Russians\n\
             Map1=W1,W1B,W1C\n",
        ))
        .expect("Cooperative fixture")
    }

    fn read_local_multiplayer_preferences(bytes: &[u8]) -> LocalMultiplayerPreferences {
        let countries = controlled_ten_country_roster()
            .iter()
            .enumerate()
            .map(|(index, country)| format!("{index}={}\n", country.id))
            .collect::<String>();
        let mut owner =
            crate::rules::process_owner::NativeRulesProcessOwner::from_cold_start_sources(
                IniFile::from_str(&format!("[Countries]\n{countries}")),
                None,
                IniFile::empty(),
                std::sync::Arc::new(crate::rules::sound_ini::SoundRegistry::from_ini(
                    &IniFile::empty(),
                )),
                Default::default(),
            )
            .unwrap();
        let ini = IniFile::from_bytes(bytes).unwrap();
        let mut preferences = LocalMultiplayerPreferences::default();
        read_local_preference_fields(&ini, &mut preferences);
        preferences.side = owner.read_multiplayer_country(&ini, preferences.side);
        preferences
    }

    fn cooperative_runtime(seed: u32) -> MultiplayerShellRuntime {
        let cooperative_registry = cooperative_registry();
        let mut scenario_rng = SimRng::new(u64::from(seed));
        let cooperative_progress =
            CooperativeProgressState::construct(&cooperative_registry, &mut scenario_rng)
                .expect("preconstructed Cooperative records");
        MultiplayerShellRuntime {
            snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults(),
                SetupProfile::Skirmish,
            ),
            lan_snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults(),
                SetupProfile::Lan,
            ),
            jol_snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults(),
                SetupProfile::Jol,
            ),
            local_preferences: LocalMultiplayerPreferences::default(),
            settings_ini: Vec::new(),
            lan_observer_mode: 0,
            lan_name_opened: Vec::new(),
            taunt_clock: Default::default(),
            scenario_rng,
            random_map_options: crate::map::rmg::RmgOptions::default(),
            urban_areas_read: false,
            ini_path: None,
            last_setup: None,
            named_setups: Vec::new(),
            cooperative_registry,
            cooperative_progress,
            cooperative_country_roster: controlled_ten_country_roster(),
            country_roster_ares: false,
            cooperative_difficulty: 0,
            scenario_index: 0,
            scenario_start_header: crate::map::preview::ScenarioStartHeader::default(),
            scenario_start_staging: Default::default(),
            gameplay_scenario_return_pending: false,
            lobby_colors: Default::default(),
        }
    }

    fn runtime(snapshot: MultiplayerSetupSnapshot, seed: u32) -> MultiplayerShellRuntime {
        MultiplayerShellRuntime {
            snapshot,
            lan_snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults(),
                SetupProfile::Lan,
            ),
            jol_snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults(),
                SetupProfile::Jol,
            ),
            local_preferences: LocalMultiplayerPreferences::default(),
            settings_ini: Vec::new(),
            lan_observer_mode: 0,
            lan_name_opened: Vec::new(),
            taunt_clock: Default::default(),
            scenario_rng: SimRng::new(u64::from(seed)),
            random_map_options: crate::map::rmg::RmgOptions::default(),
            urban_areas_read: false,
            ini_path: None,
            last_setup: None,
            named_setups: Vec::new(),
            cooperative_registry: CooperativeRegistry::default(),
            cooperative_progress: CooperativeProgressState::default(),
            cooperative_country_roster: controlled_ten_country_roster(),
            country_roster_ares: false,
            cooperative_difficulty: 0,
            scenario_index: 0,
            scenario_start_header: crate::map::preview::ScenarioStartHeader::default(),
            scenario_start_staging: Default::default(),
            gameplay_scenario_return_pending: false,
            lobby_colors: Default::default(),
        }
    }

    fn defaults() -> SkirmishGlobalDefaults {
        skirmish_global_defaults(&SkirmishShellState::default())
    }

    fn empty_process_assets() -> crate::app::process_assets::ProcessAssets {
        crate::app::process_assets::ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        )
    }

    #[test]
    fn modern_online_setup_prefers_battle_without_rewriting_the_native_profile() {
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
        use crate::skirmish_modes::MpModeClass;
        let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("mpmodesmd.ini") else {
            return;
        };
        let modes = crate::skirmish_modes::parse_mpmodes_ini(&ini);
        assert_eq!(mode_by_id(&modes, 6).unwrap().class, MpModeClass::ManBattle);
        let concrete = |file, filter| {
            SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                file,
                &IniFile::from_str(&format!("[Basic]\nGameMode={filter}\n")),
            )
        };
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            concrete("duel.mmx", "duel"),
            concrete("standard.mmx", "standard"),
        ]);
        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        owner.jol_snapshot.game_mode = 6;
        owner.jol_snapshot.scenario_index = 0;
        let retained = owner.jol_snapshot.clone();
        let restore = |owner: &mut MultiplayerShellRuntime, prefer| {
            owner
                .new_network_setup(
                    SetupProfile::Jol,
                    prefer,
                    &catalog,
                    &modes,
                    SkirmishLaunchOptions::default(),
                    Default::default(),
                    false,
                    Default::default(),
                )
                .unwrap()
                .0
        };
        let modern = restore(&mut owner, true);
        assert_eq!(modern.mode.class, MpModeClass::Battle);
        assert_eq!(modern.selected_map_file.as_deref(), Some("standard.mmx"));
        assert_eq!(owner.jol_snapshot, retained);
        let native = restore(&mut owner, false);
        assert_eq!(native.mode.id, 6);
        assert_eq!(native.selected_map_file.as_deref(), Some("duel.mmx"));
        assert_eq!(owner.jol_snapshot, retained);
        let ffa = modes
            .iter()
            .find(|mode| mode.class == MpModeClass::FreeForAll)
            .unwrap();
        owner.jol_snapshot.game_mode = ffa.id;
        let retained = owner.jol_snapshot.clone();
        let modern = restore(&mut owner, true);
        assert_eq!(modern.mode.id, ffa.id);
        assert_eq!(modern.selected_map_file.as_deref(), Some("standard.mmx"));
        assert_eq!(owner.jol_snapshot, retained);
    }

    #[test]
    fn jol_room_restore_refuses_cooperative_and_unofficial_maps() {
        use crate::app::match_runtime::session::NetworkRoom;
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};

        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        let concrete = |file_name: &str, official: bool| {
            let mut record = SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                file_name,
                &IniFile::from_str("[Basic]\nGameMode=standard\n"),
            );
            record.official = official;
            record
        };
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            concrete("official.mmx", true),
            concrete("custom.mmx", false),
        ]);
        let modes = [
            mode(),
            SkirmishGameMode {
                id: 2,
                ..cooperative_mode()
            },
        ];
        owner.jol_snapshot.game_mode = 2;
        owner.jol_snapshot.scenario_index = 1;
        let mut restore = |room| {
            owner
                .new_network_setup(
                    SetupProfile::Jol,
                    false,
                    &catalog,
                    &modes,
                    SkirmishLaunchOptions::default(),
                    crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                    false,
                    room,
                )
                .unwrap()
                .0
        };
        let open = restore(NetworkRoom::default());
        assert_eq!(open.mode.id, 2);
        assert_eq!(open.selected_map_file.as_deref(), Some("custom.mmx"));
        let clan = restore(NetworkRoom {
            tournament: false,
            clan: true,
        });
        assert_eq!(clan.mode.id, 1);
        assert_eq!(clan.selected_map_file.as_deref(), Some("official.mmx"));
    }

    #[test]
    fn lan_setup_uses_separate_profile_native_ai_codes_and_resets_start_team() {
        use crate::app::match_runtime::session::NetworkVacancy;
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        owner.lan_snapshot = read_setup_snapshot(
            b"[LAN]\nSlot01=4,-2,1\nSlot02=3,8,7\nSlot03=7,-2,-2\n",
            defaults(),
            SetupProfile::Lan,
        )
        .unwrap();
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                "test.mmx",
                &IniFile::from_str("[Basic]\nGameMode=standard\n"),
            ),
        ]);
        let modes = [mode()];
        let (launch, vacancies) = owner
            .new_network_setup(
                SetupProfile::Lan,
                false,
                &catalog,
                &modes,
                crate::skirmish_launch::SkirmishLaunchOptions::default(),
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                false,
                Default::default(),
            )
            .unwrap();
        assert_eq!(launch.opponents.len(), 1);
        assert_eq!(launch.opponents[0].raw_slot_index, 1);
        assert_eq!(
            launch.opponents[0].difficulty,
            crate::skirmish_launch::AiDifficulty::Easy
        );
        assert!(launch.opponents[0].country_random);
        assert_eq!(
            launch.opponents[0].start_position,
            crate::skirmish_launch::LaunchStartPosition::Auto
        );
        assert_eq!(vacancies[2], NetworkVacancy::Closed);
        assert_eq!(vacancies[3], NetworkVacancy::Open);
        let offline_before = owner.snapshot.clone();
        let jol_before = owner.jol_snapshot.clone();
        owner.remember_network_setup(
            SetupProfile::Lan,
            &launch,
            std::array::from_fn(|row| Some(vacancies[row])),
            std::array::from_fn(|_| None),
            &catalog,
        );
        assert_eq!(owner.lan_snapshot.slots[0].row_type, 4);
        assert_eq!(owner.snapshot, offline_before);

        assert_eq!(owner.jol_snapshot, jol_before);
        let (jol, jol_vacancies) = owner
            .new_network_setup(
                SetupProfile::Jol,
                false,
                &catalog,
                &modes,
                crate::skirmish_launch::SkirmishLaunchOptions::default(),
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                false,
                Default::default(),
            )
            .unwrap();
        assert!(jol.opponents.is_empty());
        assert_eq!(
            jol_vacancies,
            [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT]
        );
        owner.set_lan_observer(true);
        let (observer, _) = owner
            .new_network_setup(
                SetupProfile::Lan,
                false,
                &catalog,
                &modes,
                crate::skirmish_launch::SkirmishLaunchOptions::default(),
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                true,
                Default::default(),
            )
            .unwrap();
        assert!(observer.local_player().is_observer());
        assert!(observer.opponents.is_empty());
    }

    #[test]
    fn a_reopened_room_keeps_its_bans_bridges_allying_teams_and_session() {
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                "test.mmx",
                &IniFile::from_str("[Basic]\nGameMode=standard\n"),
            ),
        ]);
        let modes = [mode()];
        let open = |owner: &mut MultiplayerShellRuntime| {
            owner
                .new_network_setup(
                    SetupProfile::Lan,
                    false,
                    &catalog,
                    &modes,
                    crate::skirmish_launch::SkirmishLaunchOptions::default(),
                    crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                    false,
                    Default::default(),
                )
                .unwrap()
        };
        let (mut launch, vacancies) = open(&mut owner);
        let room = crate::skirmish_launch::RoomOptions {
            bridges_destroyable: false,
            ally_change_allowed: false,
            bans: crate::sim::game_options::RoomBans {
                yuri: true,
                stolen_tech: true,
                ..Default::default()
            },
            teams: Some(3),
        };
        let session = crate::skirmish_launch::SessionOptions {
            tech_level: 7,
            bases: false,
            fog_of_war: true,
            multi_engineer: true,
            harvester_truce: true,
            no_harvester_auto_attack: true,
        };
        assert_ne!(launch.options.room_options(), room);
        assert_ne!(launch.options.session_options(), session);
        launch.options.set_room_options(room);
        launch.options.set_session_options(session);
        owner.remember_network_setup(
            SetupProfile::Lan,
            &launch,
            std::array::from_fn(|row| Some(vacancies[row])),
            std::array::from_fn(|_| None),
            &catalog,
        );
        let reopened = open(&mut owner).0.options;
        assert_eq!(reopened.room_options(), room);
        assert_eq!(reopened.session_options(), session);
    }

    #[test]
    fn network_profiles_retain_extended_rows_without_extending_the_ini_format() {
        use crate::app::match_runtime::session::NetworkVacancy;
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
        use crate::skirmish_launch::{
            AiDifficulty, LaunchStartPosition, LaunchTeam, SkirmishAiSlot,
        };
        let mut map_ini = "[Basic]\nGameMode=standard\nMaxPlayers=30\n[Waypoints]\n".to_owned();
        for row in 0..30 {
            map_ini.push_str(&format!("{row}={}\n", 10010 + row));
        }
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                "large.mmx",
                &IniFile::from_str(&map_ini),
            ),
        ]);
        let small_catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                "small.mmx",
                &IniFile::from_str("[Basic]\nGameMode=standard\n"),
            ),
        ]);
        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        let offline_before = owner.snapshot.clone();
        let modes = [mode()];
        for profile in [SetupProfile::Lan, SetupProfile::Jol] {
            let other = if profile == SetupProfile::Lan {
                SetupProfile::Jol
            } else {
                SetupProfile::Lan
            };
            let other_before = owner.network_snapshot(other).clone();
            let (mut launch, mut vacancies) = owner
                .new_network_setup(
                    profile,
                    false,
                    &catalog,
                    &modes,
                    Default::default(),
                    Default::default(),
                    false,
                    Default::default(),
                )
                .unwrap();
            let ai = SkirmishAiSlot {
                raw_slot_index: 1,
                country: LaunchCountry::from_country_index(8),
                country_random: false,
                color_index: 7,
                color_random: false,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::Team(3),
                difficulty: AiDifficulty::Hard,
            };
            launch.opponents = vec![
                ai.clone(),
                SkirmishAiSlot {
                    raw_slot_index: 24,
                    ..ai
                },
            ];
            launch.ai_player_count = 2;
            vacancies[2] = NetworkVacancy::Closed;
            *vacancies.get_mut(29).expect("extended profile row29") = NetworkVacancy::Closed;
            owner.remember_network_setup(
                profile,
                &launch,
                vacancies.map(Some),
                std::array::from_fn(|_| None),
                &catalog,
            );
            let retained = owner.network_snapshot(profile).clone();

            let (fallback, _) = owner
                .new_network_setup(
                    profile,
                    false,
                    &small_catalog,
                    &modes,
                    Default::default(),
                    Default::default(),
                    false,
                    Default::default(),
                )
                .unwrap();
            assert_eq!(fallback.opponents.as_slice(), &launch.opponents[..1]);
            assert_eq!(owner.network_snapshot(profile), &retained);
            let (restored, restored_vacancies) = owner
                .new_network_setup(
                    profile,
                    false,
                    &catalog,
                    &modes,
                    Default::default(),
                    Default::default(),
                    false,
                    Default::default(),
                )
                .unwrap();
            assert_eq!(restored.opponents, launch.opponents);
            assert_eq!(&restored_vacancies[..8], &vacancies[..8]);
            assert_eq!(restored_vacancies.get(29), Some(&NetworkVacancy::Closed));
            assert_eq!(owner.network_snapshot(other), &other_before);
            assert_eq!(owner.snapshot, offline_before);
            let disk_keys = retained.ini_updates();
            assert!(disk_keys.iter().any(|(key, _)| key == "Slot07"));
            assert!(
                !disk_keys
                    .iter()
                    .any(|(key, _)| key == "Slot08" || key == "Slot29")
            );
        }
    }

    #[test]
    fn authenticated_online_name_survives_setup_save_reload_and_rematch() {
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        let name = "ABCDEFGHIJKLMNOPQRSTUVWX";
        owner.accept_online_handle(name).unwrap();
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                "test.mmx",
                &IniFile::from_str("[Basic]\nGameMode=standard\n"),
            ),
        ]);
        let new_setup = |owner: &mut MultiplayerShellRuntime| {
            owner
                .new_network_setup(
                    SetupProfile::Jol,
                    false,
                    &catalog,
                    &[mode()],
                    SkirmishLaunchOptions::default(),
                    crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                    false,
                    Default::default(),
                )
                .unwrap()
                .0
        };
        let first = new_setup(&mut owner);
        assert_eq!(first.local_player().name, name);
        let mut stale = first.local_player().clone();
        stale.name = "stale local preference".into();
        owner.update_local_preferences(&stale, first.mode.id);
        owner.persist_network_setup(SetupProfile::Jol);
        owner.read_multiplayer_settings(&mut empty_process_assets());
        assert_eq!(new_setup(&mut owner).local_player().name, name);
        assert!(owner.accept_online_handle("invalid name").is_err());
        assert_eq!(owner.local_participant().name, name);
        owner.release_online_handle();
        assert_eq!(owner.local_participant().name, &name[..19]);
    }

    #[test]
    fn profile_and_seed_writers_work_with_process_asset_manager_alive() {
        use crate::app::persistence::options_profile::RetailOptionsProfile;
        use crate::map::rmg::{RmgOptions, saved_seeds};

        let directory = std::env::temp_dir().join(format!(
            "jimao-live-profile-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&directory).expect("fixture directory");
        let path = directory.join(profile_file::FILENAME);
        let initial =
            b"; keep this comment\r\n[Unrelated]\r\nKey=kept\r\n[Skirmish]\r\nCredits=10000\r\n";
        std::fs::write(&path, initial).expect("existing nonempty profile");
        let mut seed = RmgOptions::default();
        seed.description = "Earlier map".into();
        std::fs::write(directory.join("SAVE0001.SED"), seed.to_sed_bytes(false))
            .expect("existing root-level seed");
        let seed_name = saved_seeds::list_saved_seeds(&directory)
            .remove(0)
            .file_name;
        let assets = AssetManager::from_loose_root_for_test(&directory);
        let borrowed_profile = assets
            .get_ref(profile_file::FILENAME)
            .expect("profile snapshot");
        let borrowed_seed = assets.get_ref("SAVE0001.SED").expect("seed snapshot");
        let mut runtime = MultiplayerShellRuntime::initialize(
            42,
            &mut empty_process_assets(),
            Some(&directory),
            Some(&assets),
            None,
            defaults(),
        );
        let mut profile = RetailOptionsProfile::default();

        for (credits, scroll_rate) in [(22000, 3), (33000, 5)] {
            runtime.snapshot.credits = credits;
            runtime.persist_snapshot();
            profile.scroll_rate = scroll_rate;
            profile
                .commit_settings(&directory)
                .expect("Options write with manager alive");
            runtime.persist_snapshot();
            let bytes = std::fs::read(&path).expect("persisted profile");
            let ini = IniFile::from_bytes(&bytes).expect("profile INI");
            assert_eq!(
                ini.section("Skirmish").unwrap().get_for_test("Credits"),
                Some(credits.to_string().as_str())
            );
            assert_eq!(
                ini.section("Options").unwrap().get_for_test("ScrollRate"),
                Some(scroll_rate.to_string().as_str())
            );
            assert_eq!(
                ini.section("Unrelated").unwrap().get_for_test("Key"),
                Some("kept")
            );
            assert!(bytes.starts_with(b"; keep this comment"));
        }

        seed.seed = 42424;
        seed.description = "Overwritten".into();
        saved_seeds::write_browser_seed(
            &directory,
            &seed_name,
            &seed,
            false,
            saved_seeds::SeedWrite::Overwrite,
        )
        .expect("overwrite existing seed");
        let reread = saved_seeds::read_browser_seed(
            &directory,
            &seed_name,
            &RmgOptions::default(),
            "Random Map",
            false,
        )
        .expect("read current saved seed");
        assert_eq!(reread.seed, seed.seed);
        assert_eq!(reread.description, seed.description);
        assert_eq!(borrowed_profile, initial);
        assert_ne!(borrowed_seed, seed.to_sed_bytes(false));
        assert_eq!(
            assets.get_ref(profile_file::FILENAME),
            Some(borrowed_profile)
        );
        drop(assets);
        std::fs::remove_dir_all(directory).expect("remove owned fixture");
    }

    #[test]
    fn the_last_setup_comes_back_on_its_map_in_a_new_run() {
        use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
        use crate::ui::skirmish_shell::{SkirmishSetupComputer, SkirmishSetupSeat};

        let directory = std::env::temp_dir().join(format!(
            "jimao-last-setup-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&directory).expect("fixture directory");
        let open = |files: &[&str]| {
            let runtime = MultiplayerShellRuntime::initialize(
                42,
                &mut empty_process_assets(),
                Some(&directory),
                None,
                None,
                defaults(),
            );
            let records = files
                .iter()
                .enumerate()
                .map(|(index, file)| {
                    let map = MapMenuEntry {
                        player_capacity: 120,
                        ..map_named(file)
                    };
                    SkirmishScenarioRecord::from_map_menu_entry(index, &map)
                })
                .collect();
            let catalog = ScenarioCatalog::from_records(records);
            let mut shell = SkirmishShellState::default();
            runtime.open_skirmish_page(&mut shell, &catalog, &[mode()]);
            (runtime, catalog, shell)
        };

        let (mut runtime, catalog, mut shell) = open(&["a.map", "big.map"]);
        let maps = catalog.shell_maps();
        crate::ui::skirmish_shell::accept_selected_map(&mut shell, maps, 1);
        let mut page = SkirmishSavedSetup::capture(&shell, maps);
        page.player.start = LaunchStartPosition::Position(2);
        page.player.team = 1;
        page.computers[118] = SkirmishSetupComputer {
            row_type: SkirmishAiRowType::Hard,
            seat: SkirmishSetupSeat {
                start: LaunchStartPosition::Position(119),
                team: 0,
                ..page.computers[118].seat
            },
        };
        page.apply(&mut shell, maps);
        assert_eq!(SkirmishSavedSetup::capture(&shell, maps), page);
        runtime.pack_durable_state(&shell, maps, &[mode()]);
        assert_eq!(
            runtime.snapshot.slots.get(118).map(|slot| slot.row_type),
            Some(4)
        );
        runtime.persist_snapshot();

        let (_, catalog, shell) = open(&["a.map", "new.map", "big.map"]);
        assert_eq!(shell.selected_map_idx, 2);
        assert_eq!(
            SkirmishSavedSetup::capture(&shell, catalog.shell_maps()),
            page
        );
        std::fs::remove_dir_all(directory).expect("remove owned fixture");
    }

    #[test]
    fn opening_skirmish_pairs_a_client_map_with_its_native_mode() {
        let mut record = SkirmishScenarioRecord::from_map_menu_entry(0, &map_named("delta.map"));
        record.source = SkirmishScenarioSource::ClientCatalog;
        record.game_modes = vec!["FreeForAll".to_string()];
        let catalog = ScenarioCatalog::from_records(vec![record]);
        let modes = [
            mode(),
            SkirmishGameMode {
                class: crate::skirmish_modes::MpModeClass::FreeForAll,
                map_filter: "freeforall".to_string(),
                ..mode()
            },
        ];
        let runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            42,
        );
        let mut shell = SkirmishShellState::default();
        runtime.open_skirmish_page(&mut shell, &catalog, &modes);
        assert_eq!(shell.selected_mode.resolve(&modes), Some(&modes[1]));
        assert_eq!(shell.selected_map_idx, 0);
    }

    #[test]
    fn a_named_setup_loads_onto_its_map_in_a_new_run() {
        use crate::map::skirmish_scenarios::SkirmishScenarioRecord;

        let directory = std::env::temp_dir().join(format!(
            "jimao-named-setup-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&directory).expect("fixture directory");
        let open = |files: &[&str]| {
            let runtime = MultiplayerShellRuntime::initialize(
                42,
                &mut empty_process_assets(),
                Some(&directory),
                None,
                None,
                defaults(),
            );
            let records = files
                .iter()
                .enumerate()
                .map(|(index, file)| {
                    SkirmishScenarioRecord::from_map_menu_entry(index, &map_named(file))
                })
                .collect();
            let catalog = ScenarioCatalog::from_records(records);
            let mut shell = SkirmishShellState::default();
            runtime.open_skirmish_page(&mut shell, &catalog, &[mode()]);
            (runtime, catalog, shell)
        };

        let (mut runtime, catalog, mut shell) = open(&["a.map", "b.map"]);
        let maps = catalog.shell_maps();
        crate::ui::skirmish_shell::accept_selected_map(&mut shell, maps, 1);
        let mut page = SkirmishSavedSetup::capture(&shell, maps);
        page.player.start = LaunchStartPosition::Position(1);
        page.computers[0].row_type = SkirmishAiRowType::Hard;
        page.unit_count = 3;
        page.apply(&mut shell, maps);
        let page = SkirmishSavedSetup::capture(&shell, maps);
        runtime.save_named_setup("Rush [2v2]; 동", 7, &shell, maps);

        let (runtime, catalog, mut shell) = open(&["new.map", "a.map", "b.map"]);
        assert_eq!(
            runtime.named_setups().collect::<Vec<_>>(),
            [("Rush [2v2]; 동", 7)]
        );
        assert!(runtime.has_named_setup("rush [2V2]; 동"));
        let loaded = runtime.load_named_setup("rush [2V2]; 동", &mut shell, &catalog, &[mode()]);
        assert_eq!(loaded, Some(2));
        assert_eq!(shell.selected_map_idx, 2);
        assert_eq!(
            SkirmishSavedSetup::capture(&shell, catalog.shell_maps()),
            page
        );

        let (runtime, catalog, mut shell) = open(&["a.map"]);
        let before = SkirmishSavedSetup::capture(&shell, catalog.shell_maps());
        let loaded = runtime.load_named_setup("Rush [2v2]; 동", &mut shell, &catalog, &[mode()]);
        assert_eq!(loaded, None);
        assert_eq!(
            SkirmishSavedSetup::capture(&shell, catalog.shell_maps()),
            before
        );
        std::fs::remove_dir_all(directory).expect("remove owned fixture");
    }

    fn random_session() -> SkirmishLaunchSession {
        SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode::from_game_mode(&mode()),
            Some("test.mmx".to_string()),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: "Player".to_string(),
                slot: SkirmishLocalSlot {
                    country: LaunchCountry::America,
                    country_random: true,
                    color_index: 0,
                    color_random: true,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                },
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
            }],
            0,
            vec![SkirmishAiSlot {
                raw_slot_index: 1,
                country: LaunchCountry::Russia,
                country_random: true,
                color_index: 1,
                color_random: true,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::None,
                difficulty: AiDifficulty::Easy,
            }],
            SkirmishLaunchOptions::default(),
        )
    }

    #[test]
    fn saved_slider_values_reach_the_sliders_through_the_native_setup() {

        let Some(rules) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let bounds =
            crate::ui::skirmish_shell::SkirmishTrackbarBounds::from_multiplayer_dialog_settings(
                &rules,
            );
        for ((credits, units, speed), expected) in [
            ((7549, 4, 2), (7549, 7500, 4, 2)),
            ((30000, 4, 8), (30000, 30000, 4, 8)),
            ((100000, 4, 0), (100000, 100000, 4, 0)),
            ((20000, 15, 9), (10000, 10000, 0, 6)),
            ((4999, -1, -1), (10000, 10000, 0, 6)),
        ] {
            let mut snapshot =
                MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
            snapshot.credits = credits;
            snapshot.unit_count = units;
            snapshot.game_speed = speed;
            let mut runtime = runtime(snapshot, 7);
            let mut shell = SkirmishShellState {
                trackbar_bounds: bounds,
                ..Default::default()
            };
            runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);
            assert_eq!(
                (
                    shell.starting_credits,
                    shell.credits(),
                    shell.unit_count,
                    shell.game_speed
                ),
                expected,
                "saved {credits} {units} {speed}"
            );

            runtime.pack_shell_snapshot(&shell, &[map()], &[mode()]);
            assert_eq!(runtime.snapshot().credits, expected.1);
        }
    }

    #[test]
    fn hydrate_and_pack_preserve_raw_random_slot_sentinels() {
        let mut snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        snapshot.slots[0] = SkirmishPersistedSlot {
            row_type: 4,
            country: RANDOM_ITEM_DATA,
            colour: RANDOM_ITEM_DATA,
        };
        let expected_slot = snapshot.slots[0];
        let mut runtime = runtime(snapshot, 7);
        let mut shell = SkirmishShellState::default();

        runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);
        assert_eq!(shell.opponents[0].row_type, SkirmishAiRowType::Hard);
        assert!(shell.opponents[0].country_random);
        assert!(!shell.opponents[0].color_claimed);

        runtime.pack_shell_snapshot(&shell, &[map()], &[mode()]);
        assert_eq!(runtime.snapshot().slots[0], expected_slot);
    }

    #[test]
    fn scroll_text_keys_default_on_and_keep_the_held_value() {
        use crate::sim::scenario_session::ScenarioGameMode;
        let mut preferences = LocalMultiplayerPreferences::default();
        read_local_preference_fields(&IniFile::from_str("[MultiPlayer]\n"), &mut preferences);
        assert!(preferences.toggles.lan_scroll_text && preferences.toggles.jol_scroll_text);
        read_local_preference_fields(
            &IniFile::from_str("[MultiPlayer]\nLANScrollText=no\nWOLScrollText=junk\n"),
            &mut preferences,
        );
        assert!(!preferences.toggles.lan_scroll_text);
        assert!(
            preferences.toggles.jol_scroll_text,
            "an unparsed value keeps the held one"
        );
        let runtime = MultiplayerShellRuntime {
            local_preferences: preferences,
            ..MultiplayerShellRuntime::initialize(
                7,
                &mut empty_process_assets(),
                None,
                None,
                None,
                defaults(),
            )
        };
        assert!(!runtime.scroll_text(ScenarioGameMode::Lan));
        assert!(runtime.scroll_text(ScenarioGameMode::Jol));
        assert!(runtime.scroll_text(ScenarioGameMode::Skirmish));
    }

    #[test]
    fn taunts_keys_read_jol_first_and_the_game_end_write_saves_all_four() {
        use crate::sim::scenario_session::ScenarioGameMode;
        let mut preferences = LocalMultiplayerPreferences::default();
        read_local_preference_fields(
            &IniFile::from_str(
                "[MultiPlayer]
LANTaunts=no
WOLTaunts=junk
",
            ),
            &mut preferences,
        );
        assert!(!preferences.toggles.lan_taunts);
        assert!(preferences.toggles.jol_taunts, "constructor default held");
        let mut runtime = MultiplayerShellRuntime {
            local_preferences: preferences,
            ..MultiplayerShellRuntime::initialize(
                7,
                &mut empty_process_assets(),
                None,
                None,
                None,
                defaults(),
            )
        };
        assert_eq!(runtime.taunts_on(ScenarioGameMode::Lan), Some(false));
        assert_eq!(runtime.taunts_on(ScenarioGameMode::Jol), Some(true));
        assert_eq!(runtime.taunts_on(ScenarioGameMode::Skirmish), None);

        assert!(!runtime.admit_taunt(ScenarioGameMode::Lan, 1_000));
        assert!(!runtime.admit_taunt(ScenarioGameMode::Skirmish, 1_000));
        assert!(runtime.admit_taunt(ScenarioGameMode::Jol, 1_000));
        assert!(!runtime.admit_taunt(ScenarioGameMode::Jol, 6_000));
        runtime.set_taunts_on(ScenarioGameMode::Lan, true);
        assert!(runtime.admit_taunt(ScenarioGameMode::Lan, 6_001));
        runtime.set_taunts_on(ScenarioGameMode::Lan, false);
        runtime.set_taunts_on(ScenarioGameMode::Jol, false);
        runtime.set_taunts_on(ScenarioGameMode::Skirmish, true);
        assert_eq!(runtime.taunts_on(ScenarioGameMode::Lan), Some(false));
        runtime.settings_ini = b"[MultiPlayer]\nWOLTaunts=yes\nWOLScrollText=no\n".to_vec();
        runtime.persist_session_toggles();
        let written = IniFile::from_bytes(&runtime.settings_ini).expect("written ini");
        let section = written.section("MultiPlayer").expect("section");
        assert!(section.get_for_test("WOLTaunts").is_none());
        assert!(section.get_for_test("WOLScrollText").is_none());
        assert_eq!(
            ["JOLTaunts", "LANTaunts", "JOLScrollText", "LANScrollText"]
                .map(|key| section.get_for_test(key).unwrap_or_default()),
            ["no", "no", "yes", "yes"]
        );
    }

    #[test]
    fn jol_toggles_prefer_new_keys_and_fall_back_to_the_saved_values() {
        let mut preferences = LocalMultiplayerPreferences::default();
        read_local_preference_fields(
            &IniFile::from_str(
                "[MultiPlayer]\nWOLTaunts=yes\nJOLTaunts=no\nWOLScrollText=no\n",
            ),
            &mut preferences,
        );
        assert!(!preferences.toggles.jol_taunts);
        assert!(!preferences.toggles.jol_scroll_text);
    }

    #[test]
    fn repeated_settings_reads_use_retained_ini_and_canonical_country_allocation() {
        use crate::map::source::test_support::TestDirectory;
        let directory = TestDirectory::new("multiplayer-retained-country");
        directory.write(
            "rulesmd.ini",
            b"[Countries]\n0=Americans\n[Americans]\nSide=Allied\n[Sides]\nAllied=Americans\n",
        );
        directory.write("artmd.ini", b"[Fixture]\n");
        directory.write(
            profile_file::FILENAME,
            b"[MultiPlayer]\nSide=ABCDEFGHIJKLMNOPQRSTUVWXY\nColor=99\n",
        );
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let mut process = crate::app::process_assets::ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        );
        let (rules, _) = process.initialize_sources_if_needed(&assets).unwrap();
        let mut runtime = MultiplayerShellRuntime::initialize(
            7,
            &mut process,
            Some(directory.path()),
            Some(&assets),
            rules.as_ref(),
            defaults(),
        );

        assert_eq!(
            runtime.local_preferences.side, 1,
            "initialize resolves Side through the same reader"
        );
        runtime.read_multiplayer_settings(&mut process);
        assert_eq!(runtime.local_preferences.side, 2);
        assert_eq!(runtime.local_participant().slot.country.raw_index(), 2);
        runtime.read_multiplayer_settings(&mut process);
        assert_eq!(
            runtime.local_preferences.side, 3,
            "475540 rereads the original long token; constructor IDs truncate at24bytes"
        );
        directory.write(
            profile_file::FILENAME,
            b"[MultiPlayer]\nSide=Americans\nColor=0\n",
        );
        runtime.read_multiplayer_settings(&mut process);
        assert_eq!(runtime.local_preferences.side, 4);
        assert_eq!(runtime.local_preferences.color_index, 99);

        runtime.ini_path = Some(directory.path().to_owned());
        runtime.persist_local_preferences();
        let retained = IniFile::from_bytes(&runtime.settings_ini).unwrap();
        assert_eq!(
            retained
                .section_or_empty("MultiPlayer")
                .read_name("Side", 128),
            Some("ABCDEFGHIJKLMNOPQRSTUVWX")
        );
        assert_eq!(
            retained
                .section_or_empty("MultiPlayer")
                .read_int("Color", 0),
            99
        );
        runtime.read_multiplayer_settings(&mut process);
        assert_eq!(
            runtime.local_preferences.side, 1,
            "serialized canonical ID resolves the first allocated match"
        );
    }

    #[test]
    fn startup_hydration_sees_the_persisted_side_not_the_first_country() {
        use crate::map::source::test_support::TestDirectory;
        let directory = TestDirectory::new("startup-hydration-side");
        directory.write(
            "rulesmd.ini",
            b"[Countries]\n0=Americans\n1=British\n\
              [Americans]\nName=Americans\nSide=Allied\n\
              [British]\nName=British\nSide=Allied\n\
              [Sides]\nAllied=Americans,British\n",
        );
        directory.write("artmd.ini", b"[Fixture]\n");
        directory.write(
            profile_file::FILENAME,
            b"[MultiPlayer]\nSide=British\nColor=3\n",
        );
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let mut process = crate::app::process_assets::ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        );
        let (rules, _) = process.initialize_sources_if_needed(&assets).unwrap();
        let runtime = MultiplayerShellRuntime::initialize(
            7,
            &mut process,
            Some(directory.path()),
            Some(&assets),
            rules.as_ref(),
            defaults(),
        );
        let mut shell = SkirmishShellState::default();

        runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);

        assert_eq!(
            shell.player_color_index, 3,
            "the sibling [MultiPlayer] field already reaches the shell"
        );
        assert_eq!(
            shell.player_country.raw_index(),
            1,
            "a persisted Side must reach the shell without a dialog visit"
        );
    }

    #[test]
    fn persistent_raw_side_and_color_are_not_rewritten_by_typed_projection() {
        let preferences = read_local_multiplayer_preferences(
            b"[MultiPlayer]\nSide=<random>\nSideEx=-1\nColor=-19\nColorEx=42\n",
        );
        assert_eq!(preferences.side, -2);
        assert_eq!(preferences.color_index, -19);
        let bytes = preferences.update_ini_bytes(b"", "<random>");
        let ini = IniFile::from_bytes(&bytes).unwrap();
        let section = ini.section_or_empty("MultiPlayer");
        assert_eq!(section.read_int("Color", 0), -19);
        assert_eq!(section.read_int("ColorEx", 0), 42);
        let mut runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            7,
        );
        runtime.local_preferences = preferences;
        let mut observer = runtime.local_participant();
        assert_eq!(runtime.local_preferences.color_index, -19);
        observer.set_observer(true);
        runtime.update_local_preferences(&observer, 1);
        assert_eq!(runtime.local_preferences.side, -3);
        assert_eq!(runtime.local_preferences.side_ex, -1);
        let bytes = runtime.local_preferences.update_ini_bytes(b"", "<random>");
        assert_eq!(
            IniFile::from_bytes(&bytes)
                .unwrap()
                .section_or_empty("MultiPlayer")
                .read_name("Side", 128),
            Some("<random>")
        );
    }

    #[test]
    fn retail_multiplayer_preferences_decode_into_local_shell_state() {
        let preferences = read_local_multiplayer_preferences(
            b"[MultiPlayer]\n\
              Handle=5b,4e,65,77,20,50,6c,61,79,65,72,5d,\n\
              Color=2\n\
              ColorEx=-1\n\
              Side=Americans\n\
              SideEx=-1\n",
        );
        assert_eq!(
            preferences,
            LocalMultiplayerPreferences {
                toggles: SessionToggles::default(),
                handle_bytes: b"[New Player]".to_vec(),
                handle_source: HandleSource::Native,
                side: menu_country_item_data(LaunchCountry::America),
                side_ex: CONCRETE_ITEM_DATA,
                color_index: 2,
                color_ex: CONCRETE_ITEM_DATA,
                game_mode: DEFAULT_MULTIPLAYER_GAME_MODE,
            }
        );

        let mut runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            7,
        );
        runtime.local_preferences = preferences;
        let mut shell = SkirmishShellState::default();
        runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);

        assert_eq!(shell.player_name, "[New Player]");
        assert_eq!(shell.player_country, LaunchCountry::America);
        assert!(!shell.player_country_random);
        assert_eq!(shell.player_color_index, 2);
        assert!(shell.player_color_claimed);
    }

    #[test]
    fn gsi_03_10_multiplayer_preferences_hydrate_respects_exact_ex_markers() {
        let preferences = read_local_multiplayer_preferences(
            b"[MultiPlayer]\n\
              Handle=52,61,6e,64,6f,6d,\n\
              Color=7\n\
              ColorEx=-2\n\
              Side=YuriCountry\n\
              SideEx=-2\n\
              GameMode=9\n",
        );
        let mut runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            7,
        );
        runtime.local_preferences = preferences;
        let mut shell = SkirmishShellState::default();
        runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);

        assert_eq!(shell.player_country, LaunchCountry::Yuri);
        assert!(shell.player_country_random);
        assert_eq!(shell.player_color_index, 7);
        assert!(!shell.player_color_claimed);

        let concrete = read_local_multiplayer_preferences(
            b"[MultiPlayer]\nColor=7\nColorEx=-1\nSide=YuriCountry\nSideEx=-3\n",
        );
        runtime.local_preferences = concrete;
        runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);
        assert_eq!(shell.player_country, LaunchCountry::Yuri);
        assert!(
            !shell.player_country_random,
            "only exact -2 restores Random"
        );
        assert_eq!(shell.player_color_index, 7);
        assert!(shell.player_color_claimed);
    }

    #[test]
    fn gsi_03_10_multiplayer_preferences_random_close_keeps_resolved_cache_and_markers() {
        let mut active_runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            0x1234,
        );
        let shell = SkirmishShellState {
            player_name: player_name_from_profile("12345678901234567890"),
            player_country_random: true,
            player_color_claimed: false,
            ..Default::default()
        };
        let session = random_session();

        let resolved = active_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect("random close");
        assert_eq!(
            active_runtime.local_preferences.handle_bytes.as_slice(),
            b"1234567890123456789"
        );
        assert_eq!(
            LaunchCountry::from_country_index(active_runtime.local_preferences.side as u32),
            resolved.local_slot().country
        );
        assert_eq!(active_runtime.local_preferences.side_ex, RANDOM_ITEM_DATA);
        assert_eq!(
            active_runtime.local_preferences.color_index,
            i32::from(resolved.local_slot().color_index)
        );
        assert_eq!(active_runtime.local_preferences.color_ex, RANDOM_ITEM_DATA);

        let bytes = active_runtime.update_persistence_bytes(b"[Other]\nKeep=1\n");
        let reloaded = read_local_multiplayer_preferences(&bytes);
        let mut reopened = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            9,
        );
        reopened.local_preferences = reloaded;
        let mut reopened_shell = SkirmishShellState::default();
        reopened.hydrate_shell(&mut reopened_shell, &[map()], &[mode()]);
        assert!(reopened_shell.player_country_random);
        assert!(!reopened_shell.player_color_claimed);
        assert_eq!(reopened_shell.player_country, resolved.local_slot().country);
        assert_eq!(
            reopened_shell.player_color_index,
            usize::from(resolved.local_slot().color_index)
        );
    }

    #[test]
    fn gsi_03_10_multiplayer_preferences_concrete_close_round_trips_minus_one() {
        let mut active_runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            0x5678,
        );
        let shell = SkirmishShellState {
            player_country: LaunchCountry::Yuri,
            player_country_random: false,
            player_color_index: 7,
            player_color_claimed: true,
            ..Default::default()
        };
        let mut session = random_session();
        session.local_slot_mut().country = LaunchCountry::Yuri;
        session.local_slot_mut().country_random = false;
        session.local_slot_mut().color_index = 7;
        session.local_slot_mut().color_random = false;

        let resolved = active_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect("concrete close");
        assert_eq!(resolved.local_slot().country, LaunchCountry::Yuri);
        assert_eq!(resolved.local_slot().color_index, 7);
        assert_eq!(active_runtime.local_preferences.side_ex, CONCRETE_ITEM_DATA);
        assert_eq!(
            active_runtime.local_preferences.color_ex,
            CONCRETE_ITEM_DATA
        );

        let bytes = active_runtime.update_persistence_bytes(&[]);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Side=YuriCountry"));
        assert!(text.contains("SideEx=-1"));
        assert!(text.contains("Color=7"));
        assert!(text.contains("ColorEx=-1"));

        let mut reopened = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            9,
        );
        reopened.local_preferences = read_local_multiplayer_preferences(&bytes);
        let mut reopened_shell = SkirmishShellState::default();
        reopened.hydrate_shell(&mut reopened_shell, &[map()], &[mode()]);
        assert_eq!(reopened_shell.player_country, LaunchCountry::Yuri);
        assert!(!reopened_shell.player_country_random);
        assert_eq!(reopened_shell.player_color_index, 7);
        assert!(reopened_shell.player_color_claimed);
    }

    #[test]
    fn gsi_03_10_multiplayer_preferences_codec_is_ordered_and_preserving() {
        let mut runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            7,
        );
        runtime.local_preferences = LocalMultiplayerPreferences {
            toggles: SessionToggles::default(),
            handle_bytes: vec![0x4a, 0x6f, 0x73, 0xe9],
            handle_source: HandleSource::Native,
            side: menu_country_item_data(LaunchCountry::Yuri),
            side_ex: CONCRETE_ITEM_DATA,
            color_index: 7,
            color_ex: CONCRETE_ITEM_DATA,
            game_mode: 9,
        };
        let bytes = runtime.update_persistence_bytes(
            b"; keep this comment\n[Other]\nKeep=1\n[MultiPlayer]\nLegacy=yes\n",
        );
        let text = String::from_utf8_lossy(&bytes);

        assert!(text.contains("; keep this comment"));
        assert!(text.contains("[Other]"));
        assert!(text.contains("Keep=1"));
        assert!(text.contains("Legacy=yes"));
        assert!(text.contains("Handle=4a,6f,73,e9,"));
        assert!(text.contains("[Skirmish]"));

        let positions = [
            "Handle=",
            "Color=",
            "ColorEx=",
            "Side=",
            "SideEx=",
            "GameMode=",
        ]
        .map(|needle| text.find(needle).expect("persisted key"));
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn gsi_03_10_multiplayer_preferences_missing_keys_write_complete_session_defaults() {
        let preferences =
            read_local_multiplayer_preferences(b"[MultiPlayer]\nColor=7\n[Skirmish]\nGameMode=9\n");
        assert_eq!(preferences.handle_bytes, b"[New Player]");
        assert_eq!(preferences.side, 0);
        assert_eq!(preferences.side_ex, 0);
        assert_eq!(preferences.color_index, 7);
        assert_eq!(preferences.color_ex, 0);
        assert_eq!(preferences.game_mode, DEFAULT_MULTIPLAYER_GAME_MODE);

        let mut snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        snapshot.game_mode = 9;
        let mut runtime = runtime(snapshot, 0x6789);
        runtime.local_preferences = preferences;
        let mode_9 = SkirmishGameMode { id: 9, ..mode() };
        let mut shell = SkirmishShellState::default();
        runtime.hydrate_shell(&mut shell, &[map()], &[mode_9.clone(), mode()]);
        assert_eq!(
            shell.selected_mode.id, 9,
            "Skirmish OnSetup restores Session+0x18C ([Skirmish] GameMode), not Session+4"
        );

        let bytes =
            runtime.update_persistence_bytes(b"[MultiPlayer]\nColor=7\n[Skirmish]\nGameMode=9\n");
        let text = String::from_utf8_lossy(&bytes);

        assert!(text.contains("Handle=5b,4e,65,77,20,50,6c,61,79,65,72,5d,"));
        assert!(text.contains("Color=7"));
        assert!(text.contains("ColorEx=0"));
        assert!(text.contains("Side=Americans"));
        assert!(text.contains("SideEx=0"));
        assert!(text.contains("[MultiPlayer]\n"));
        assert!(text.contains("GameMode=1"));
        assert!(text.contains("[Skirmish]\nGameMode=9"));

        runtime.snapshot.game_mode = 999;
        runtime.hydrate_shell(&mut shell, &[map()], &[mode_9, mode()]);
        assert_eq!(shell.selected_mode.id, 9, "unknown mode falls to first row");
    }

    #[test]
    fn an_extra_colour_is_saved_where_an_older_game_still_starts() {
        let mut preferences = LocalMultiplayerPreferences {
            color_index: 12,
            color_ex: CONCRETE_ITEM_DATA,
            ..Default::default()
        };

        let text = String::from_utf8(preferences.update_ini_bytes(b"", "Americans")).unwrap();
        assert!(
            text.contains("Color=0") && text.contains("ColorEx=12"),
            "{text}"
        );
        let read = read_local_multiplayer_preferences(text.as_bytes());
        assert_eq!((read.color_index, read.color_ex), (12, CONCRETE_ITEM_DATA));

        preferences.color_ex = RANDOM_ITEM_DATA;
        let text = String::from_utf8(preferences.update_ini_bytes(b"", "Americans")).unwrap();
        assert!(
            text.contains("Color=0") && text.contains("ColorEx=-2"),
            "{text}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn gsi_03_10_multiplayer_preferences_non_identity_acp_byte_round_trips() {
        let mut active_runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            0x89ab,
        );
        let mut shell = SkirmishShellState::default();
        shell.player_name = player_name_from_profile("\u{20ac}");

        active_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &random_session())
            .expect("close with ACP-only handle");
        assert_eq!(active_runtime.local_preferences.handle_bytes, vec![0x80]);

        let bytes = active_runtime.update_persistence_bytes(&[]);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Handle=80,"));

        let mut reopened = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            9,
        );
        reopened.local_preferences = read_local_multiplayer_preferences(&bytes);
        assert_eq!(reopened.local_preferences.handle_bytes, vec![0x80]);

        let mut reopened_shell = SkirmishShellState::default();
        reopened.hydrate_shell(&mut reopened_shell, &[map()], &[mode()]);
        assert_eq!(reopened_shell.player_name, "\u{20ac}");
    }

    #[test]
    fn network_name_is_the_handle_bytes_and_writes_back_unchanged() {
        let mut runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            3,
        );
        for handle in [vec![0xcd, 0xe6, 0xbc, 0xd2], vec![0x80]] {
            runtime.local_preferences.handle_bytes = handle.clone();
            let local = runtime.local_participant();
            runtime.update_local_preferences(&local, 1);
            assert_eq!(runtime.local_preferences.handle_bytes, handle);
        }
    }

    #[test]
    fn name_boxes_give_back_the_handle_bytes_of_an_unchanged_name() {
        use crate::util::native_string::{acp_encode, acp_round_trip};
        let gbk = vec![0xcd, 0xe6, 0xbc, 0xd2];
        let mut runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            5,
        );

        let mut visit = |handle: Vec<u8>| {
            runtime.local_preferences.handle_bytes = handle.clone();
            let mut shell = SkirmishShellState::default();
            runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);
            runtime.pack_durable_state(&shell, &[map()], &[mode()]);
            assert_eq!(runtime.local_preferences.handle_bytes, handle);
            shell.player_name
        };
        assert_eq!(visit(acp_encode("Hélène")), acp_round_trip("Hélène"));
        visit(gbk.clone());

        let name = runtime.open_lan_name_box();
        let typed = format!("{name}x");
        runtime.set_lan_name(&typed);
        assert_eq!(runtime.local_preferences.handle_bytes, acp_encode(&typed));
        runtime.set_lan_name(&name);
        assert_eq!(runtime.local_preferences.handle_bytes, gbk);

        let mut shell = SkirmishShellState::default();
        shell.player_name = player_name_from_profile("Zoë");
        runtime.pack_durable_state(&shell, &[map()], &[mode()]);
        assert_eq!(runtime.local_preferences.handle_bytes, acp_encode("Zoë"));
    }

    #[test]
    fn gsi_03_10_multiplayer_preferences_failed_close_keeps_cached_fields() {
        let mut runtime = cooperative_runtime(0x2345);
        runtime.local_preferences = LocalMultiplayerPreferences {
            toggles: SessionToggles::default(),
            handle_bytes: b"Cached".to_vec(),
            handle_source: HandleSource::Native,
            side: menu_country_item_data(LaunchCountry::Russia),
            side_ex: CONCRETE_ITEM_DATA,
            color_index: 3,
            color_ex: CONCRETE_ITEM_DATA,
            game_mode: 1,
        };
        let cached = runtime.local_preferences.clone();

        runtime.cooperative_country_roster.clear();

        assert!(
            runtime
                .close_shell_transaction(
                    &SkirmishShellState::default(),
                    &[map()],
                    &[mode()],
                    &random_session(),
                )
                .is_err()
        );
        assert_eq!(runtime.local_preferences, cached);
    }

    #[test]
    fn malformed_multiplayer_preferences_fall_back_independently() {
        let preferences =
            read_local_multiplayer_preferences(b"[MultiPlayer]\nHandle=100,41,\nColor=99\n");
        assert_eq!(
            preferences,
            LocalMultiplayerPreferences {
                color_index: 99,
                ..LocalMultiplayerPreferences::default()
            }
        );
        let handle = |value: &str| {
            read_local_multiplayer_preferences(
                format!("[MultiPlayer]\nHandle={value}\n").as_bytes(),
            )
            .handle_bytes
        };
        assert_eq!(handle(""), DEFAULT_MULTIPLAYER_HANDLE);
        assert_eq!(handle("41,00,42,"), b"A");
        assert_eq!(handle("e9,"), [0xe9]);
        assert_eq!(handle("20ac,"), [0xac]);
        assert_eq!(
            handle(&"41,".repeat(25)),
            [b'A'; MULTIPLAYER_HANDLE_LIMIT_BYTES]
        );
    }

    #[test]
    fn resolving_launch_copy_does_not_mutate_raw_random_fields() {
        let snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        let mut runtime = runtime(snapshot, 11);
        let session = random_session();

        let resolved = session.resolve_shell_random_assignments(&mut runtime.scenario_rng);

        assert!(session.local_slot().country_random);
        assert!(session.local_slot().color_random);
        assert!(session.opponents[0].country_random);
        assert!(session.opponents[0].color_random);
        assert!(!resolved.local_slot().country_random);
        assert!(!resolved.local_slot().color_random);
        assert!(!resolved.opponents[0].country_random);
        assert!(!resolved.opponents[0].color_random);
    }

    #[test]
    fn start_and_back_use_identical_shell_resolution_transcripts() {
        let snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        let mut start_runtime = runtime(snapshot.clone(), 0x1234);
        let mut back_runtime = runtime(snapshot, 0x1234);
        let session = random_session();
        let shell = SkirmishShellState::default();

        let start_copy = start_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect("Start shell resolution");
        let back_copy = back_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect("Back shell resolution");

        assert_eq!(start_copy, back_copy);
        assert_eq!(start_runtime.snapshot(), back_runtime.snapshot());
        assert_eq!(
            start_runtime.scenario_rng_state(),
            back_runtime.scenario_rng_state()
        );
    }

    #[test]
    fn failed_start_validation_leaves_runtime_snapshot_and_rng_untouched() {
        let snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        let runtime = runtime(snapshot.clone(), 0x5678);
        let rng_before = runtime.scenario_rng_state();
        let mut shell = SkirmishShellState {
            selected_mode: mode().id.into(),
            ..Default::default()
        };
        for opponent in &mut shell.opponents {
            opponent.row_type = SkirmishAiRowType::None;
            opponent.enabled = false;
        }

        let result = crate::ui::skirmish_shell::launch_session(&shell, &[map()], &[mode()], false);

        assert_eq!(
            result,
            Err(crate::skirmish_launch::LaunchValidationError::NoEnabledOpponent)
        );
        assert_eq!(runtime.snapshot(), &snapshot);
        assert_eq!(runtime.scenario_rng_state(), rng_before);
    }

    #[test]
    fn scenario_return_and_failed_load_preserve_native_header_lifecycle() {
        let snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        let mut runtime = runtime(snapshot, 1);
        let mut returned = crate::map::preview::ScenarioStartHeader::default();
        returned.read_ini(&IniFile::from_str("[Header]\nNumCoopHumanStartSpots=2\n"));
        let replacement = SimRng::new(99);
        let expected = replacement.state();
        assert!(!runtime.capture_returned_gameplay_scenario(replacement.clone(), returned));
        assert_ne!(runtime.scenario_rng_state(), expected);
        assert_eq!(runtime.scenario_start_header.coop_human_start_spots(), 4);
        runtime.mark_gameplay_scenario_return_pending();
        assert!(runtime.capture_returned_gameplay_scenario(replacement, returned));
        assert_eq!(runtime.scenario_rng_state(), expected);
        assert_eq!(runtime.scenario_start_header.coop_human_start_spots(), 2);
        runtime.observe_loaded_scenario_header(&IniFile::from_str("[Header]\n"));
        assert_eq!(runtime.scenario_start_header.coop_human_start_spots(), 2);
        runtime.begin_fresh_scenario_load();

        assert_eq!(runtime.scenario_start_header.coop_human_start_spots(), 4);
        runtime.observe_loaded_scenario_header(&IniFile::from_str(
            "[Header]\nNumCoopHumanStartSpots=3\n",
        ));
        assert_eq!(runtime.scenario_start_header.coop_human_start_spots(), 3);
    }

    #[test]
    fn gsi_04_12_first_random_map_entry_spends_one_scenario_draw_and_reentry_spends_none() {
        let snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        let seed = 0x4321_u32;
        let mut runtime = runtime(snapshot, seed);
        let mut reference = SimRng::new(u64::from(seed));
        let expected_seed = reference.next_range_u32_inclusive(0, 0xFFFF) as i32;

        let mut first = runtime.random_map_options_for_setup();
        assert_eq!(first.seed, expected_seed);
        assert_eq!(
            runtime.scenario_rng.logical_state(),
            reference.logical_state()
        );

        first.resources = 3;
        first.num_players = 7;
        runtime.remember_random_map_options(&first);
        let before_reentry = runtime.scenario_rng.logical_state();
        let reopened = runtime.random_map_options_for_setup();

        assert_eq!(reopened.seed, expected_seed);
        assert_eq!(reopened.resources, 3);
        assert_eq!(reopened.num_players, 7);
        assert_eq!(runtime.scenario_rng.logical_state(), before_reentry);
    }

    #[test]
    fn gsi_04_12_preview_trace_spends_one_raw_scenario_word_per_constructor() {
        use crate::map::rmg::{RmgConstructionPhase, RmgConstructionTrace};

        let snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        let seed = 0x1357_u32;
        let mut runtime = runtime(snapshot, seed);
        let mut reference = SimRng::new(u64::from(seed));
        let mut trace = RmgConstructionTrace::default();
        trace.push_emitted(
            RmgConstructionPhase::BridgeRepairHut,
            "CABHUT".to_string(),
            0,
            (12, 13),
        );
        trace.push_discarded(RmgConstructionPhase::NeutralTech, "CAOILD".to_string());
        trace.push_emitted(
            RmgConstructionPhase::NeutralTech,
            "CATHOSP".to_string(),
            1,
            (20, 21),
        );

        for _ in &trace.events {
            let _ = reference.next_u32();
        }
        runtime.replay_random_map_preview_construction(&trace);

        assert_eq!(
            runtime.scenario_rng.logical_state(),
            reference.logical_state()
        );
    }

    #[test]
    fn invalid_persisted_indices_clamp_to_first_mode_and_map() {
        let mut snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        snapshot.game_mode = 999;
        snapshot.scenario_index = 999;
        let runtime = runtime(snapshot, 3);
        let mut shell = SkirmishShellState {
            player_start_position: LaunchStartPosition::Auto,
            ..Default::default()
        };

        runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);

        assert_eq!(shell.selected_mode.id, 1);
        assert_eq!(shell.selected_map_idx, 0);
    }

    #[test]
    fn opening_skirmish_replaces_unavailable_saved_countries_with_random() {
        use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Base\n1=Hidden\n2=Custom\n\
             [Base]\nMultiplay=yes\nUIName=NAME:Base\n\
             [Hidden]\nMultiplay=no\nUIName=NAME:Hidden\n\
             [Custom]\nMultiplay=yes\nUIName=NAME:Custom\n",
        ))
        .unwrap();
        let mut snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        snapshot.slots[0].country = 1;
        snapshot.slots[1].country = 2;
        let mut runtime = runtime(snapshot, 3);
        runtime.local_preferences.side = 3;
        runtime.local_preferences.side_ex = CONCRETE_ITEM_DATA;
        let catalog =
            ScenarioCatalog::from_records(vec![SkirmishScenarioRecord::from_map_menu_entry(
                0,
                &map(),
            )]);
        let mut shell = SkirmishShellState::default();
        shell.refresh_country_catalog(&rules);

        runtime.open_skirmish_page(&mut shell, &catalog, &[mode()]);

        assert!(
            shell.player_country_random,
            "a removed mod country is Random"
        );
        assert!(
            shell.opponents[0].country_random,
            "a hidden country is Random"
        );
        assert!(!shell.opponents[1].country_random);
        assert_eq!(shell.opponents[1].country.raw_index(), 2);
        assert_eq!(
            runtime.local_preferences.side, 3,
            "projection keeps the raw cache"
        );
    }

    #[test]
    fn terminal_exit_pack_keeps_page_edits_and_spends_no_random_draw() {
        let mut runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            11,
        );
        let mut shell = SkirmishShellState::default();
        shell.unit_count = 7;
        shell.super_weapons = false;
        shell.player_country = LaunchCountry::from_country_index(4);
        shell.player_country_random = false;
        shell.player_color_claimed = false;
        let cached_colour = runtime.local_preferences.color_index;
        let rng_before = runtime.scenario_rng_logical_state_for_test();

        runtime.pack_durable_state(&shell, &[map()], &[mode()]);

        assert_eq!(runtime.snapshot.unit_count, 7);
        assert!(!runtime.snapshot.super_weapons_allowed);
        assert_eq!(runtime.local_preferences.side, 4);
        assert_eq!(runtime.local_preferences.side_ex, CONCRETE_ITEM_DATA);
        assert_eq!(
            runtime.local_preferences.color_ex, RANDOM_ITEM_DATA,
            "an unclaimed colour stays Random behind its cached value"
        );
        assert_eq!(
            runtime.local_preferences.color_index, cached_colour,
            "the Random marker keeps the cached value instead of drawing one"
        );
        assert_eq!(
            runtime.scenario_rng_logical_state_for_test(),
            rng_before,
            "the exit pack must not spend a Scenario draw"
        );
    }

    #[test]
    fn rehydrating_reapplies_durable_values_and_leaves_page_state_alone() {
        let mut snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        snapshot.unit_count = 10;
        let mut runtime = runtime(snapshot, 3);
        let mut shell = SkirmishShellState::default();
        runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);
        shell.selected_mode_must_ally = !shell.selected_mode_must_ally;
        let must_ally = shell.selected_mode_must_ally;

        runtime.snapshot.unit_count = 4;
        runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);

        assert_eq!(
            shell.unit_count, 4,
            "a reopened page shows the durable record, not its own last face"
        );
        assert_eq!(
            shell.selected_mode_must_ally, must_ally,
            "a field outside the record is untouched"
        );
    }

    #[test]
    fn random_country_redraws_a_banned_country() {
        use crate::skirmish_launch::RandomCountryRole;
        let registry = CooperativeRegistry::default();
        let draw = |banned: &[LaunchCountry]| {
            let mut rng = SimRng::new(1);
            let country = draw_shell_country(
                &registry,
                None,
                &[],
                false,
                RandomCountryRole::Human,
                &mut rng,
                banned,
            )
            .unwrap();
            (country, rng)
        };
        let (native, mut native_rng) = draw(&[]);
        let (redrawn, _) = draw(&[native]);
        assert_ne!(redrawn, native);
        assert_eq!(
            redrawn,
            LaunchCountry::from_country_index(native_rng.next_range_u32_inclusive(0, 9)),
            "the redraw is the stream's next draw"
        );
    }

    #[test]
    fn ares_random_country_uses_multiplay_weights_and_ai_weights() {
        use crate::skirmish_launch::RandomCountryRole;
        let roster = vec![
            CooperativeCountryRosterEntry::new_with_random("Zero", None, true, 0, 0),
            CooperativeCountryRosterEntry::new_with_random("Human", None, true, 1, 0),
            CooperativeCountryRosterEntry::new_with_random("Ai", None, true, 0, 1),
            CooperativeCountryRosterEntry::new_with_random("NonMultiplay", None, false, 10, 10),
        ];
        let registry = CooperativeRegistry::default();
        let mut rng = SimRng::new(1);
        assert_eq!(
            draw_shell_country(
                &registry,
                None,
                &roster,
                true,
                RandomCountryRole::Human,
                &mut rng,
                &[]
            )
            .unwrap()
            .raw_index(),
            1
        );
        let mut rng = SimRng::new(1);
        assert_eq!(
            draw_shell_country(
                &registry,
                None,
                &roster,
                true,
                RandomCountryRole::Ai { index: 0 },
                &mut rng,
                &[]
            )
            .unwrap()
            .raw_index(),
            2
        );
        let none = vec![CooperativeCountryRosterEntry::new_with_random(
            "Zero", None, true, 0, 0,
        )];
        let mut rng = SimRng::new(1);
        assert!(matches!(
            draw_shell_country(
                &registry,
                None,
                &none,
                true,
                RandomCountryRole::Human,
                &mut rng,
                &[]
            ),
            Err(CooperativeError::NoEligibleRandomCountries)
        ));
    }
}
