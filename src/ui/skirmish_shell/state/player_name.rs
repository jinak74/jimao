use crate::map::scenario_menu::MapMenuEntry;
use crate::sim::game_options::GameOptions;
use crate::skirmish_launch::{
    LaunchCountry, LaunchStartPosition, SKIRMISH_MAX_SLOT_COUNT, SKIRMISH_PLAYER_SLOT_COUNT,
    SkirmishLaunchOptions,
};
use crate::skirmish_modes::{SkirmishGameMode, mode_by_id};

use super::super::SkirmishStatics;
use super::super::layout::{SKIRMISH_ROW_COUNT, shown_player_rows};
use super::trackbars::SkirmishTrackbarBounds;
use super::{
    ChooseMapModalState, RandomMapSetupModalState, SkirmishModeSelection, SkirmishShellOpponent,
    default_opponents,
};

pub const PLAYER_NAME_DEFAULT: &str = "Player";

pub const PLAYER_NAME_EDIT_LIMIT_BYTES: usize = 19;

pub fn player_name_from_profile(name: &str) -> String {
    crate::util::native_string::acp_round_trip(name)
        .chars()
        .filter(|ch| !matches!(*ch, '\r' | '\n'))
        .collect()
}

#[derive(Debug, Clone)]
pub(crate) struct CountryMenuEntry {
    country: Option<LaunchCountry>,

    flag: Option<String>,
    status_key: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct CountryMenuCatalog {
    items: Vec<super::SkirmishComboItem>,
    entries: Vec<CountryMenuEntry>,
}
impl Default for CountryMenuCatalog {
    fn default() -> Self {
        Self {
            items: vec![super::SkirmishComboItem::Country(
                super::SkirmishCountryChoice::Random,
            )],
            entries: vec![CountryMenuEntry {
                country: None,
                flag: None,
                status_key: None,
            }],
        }
    }
}
impl CountryMenuCatalog {
    pub(super) fn from_rules(rules: &crate::rules::ruleset::RuleSet) -> Self {
        use crate::rules::ruleset::CountryIdx;
        let items = super::combos::country_choices(rules);
        let entries = items
            .iter()
            .map(|item| match item {
                super::SkirmishComboItem::Country(super::SkirmishCountryChoice::Random) => {
                    CountryMenuEntry {
                        country: None,
                        flag: Some("rani.pcx".to_owned()),
                        status_key: Some("STT:PlayerSideRandom".to_owned()),
                    }
                }
                super::SkirmishComboItem::Country(super::SkirmishCountryChoice::Country(
                    country,
                )) => {
                    let id = rules.country_name(CountryIdx(country.raw_index()));
                    CountryMenuEntry {
                        country: Some(*country),
                        flag: id.and_then(|id| rules.country_flag_surface(id)),
                        status_key: id
                            .and_then(|id| rules.country_status_key(id))
                            .map(str::to_owned),
                    }
                }
                _ => CountryMenuEntry {
                    country: None,
                    flag: None,
                    status_key: None,
                },
            })
            .collect();
        Self { items, entries }
    }

    pub(crate) fn items(&self) -> &[super::SkirmishComboItem] {
        &self.items
    }

    pub(crate) fn flag_for_choice(&self, random: bool, country: LaunchCountry) -> Option<&str> {
        if random {
            return Some("rani.pcx");
        }
        self.entries
            .iter()
            .find(|entry| entry.country == Some(country))?
            .flag
            .as_deref()
    }

    pub(crate) fn status_key_for_choice(
        &self,
        choice: super::SkirmishCountryChoice,
    ) -> Option<&str> {
        match choice {
            super::SkirmishCountryChoice::Random => Some("STT:PlayerSideRandom"),
            super::SkirmishCountryChoice::Country(country) => self
                .entries
                .iter()
                .find(|entry| entry.country == Some(country))?
                .status_key
                .as_deref(),
        }
    }
}

#[derive(Debug)]
pub struct SkirmishShellState {
    pub(crate) country_catalog: CountryMenuCatalog,

    pub(crate) lobby_colors: crate::rules::skirmish_colors::SkirmishColorMode,
    pub selected_map_idx: usize,
    pub selected_mode: SkirmishModeSelection,

    pub player_name: String,
    pub player_country: LaunchCountry,
    pub player_country_random: bool,
    pub player_color_index: usize,
    pub player_color_claimed: bool,
    pub player_start_position: LaunchStartPosition,
    pub player_team: i32,
    pub starting_credits: i32,
    pub game_speed: i32,
    pub unit_count: i32,

    pub trackbar_bounds: SkirmishTrackbarBounds,

    pub launch_options_base: SkirmishLaunchOptions,
    pub short_game: bool,
    pub super_weapons: bool,
    pub build_off_ally: bool,
    pub crates: bool,
    pub mcv_redeploy: bool,

    pub session: crate::skirmish_launch::SessionOptions,

    pub opponents: Vec<SkirmishShellOpponent>,

    pub(crate) first_opponent: usize,

    pub(crate) wide: bool,

    pub(crate) panel_map: bool,
    pub selected_mode_allies_allowed: bool,
    pub selected_mode_must_ally: bool,
    pub choose_map_modal: Option<ChooseMapModalState>,

    pub random_map_setup_modal: Option<RandomMapSetupModalState>,

    pub saved_seed_browser: Option<super::SavedSeedBrowserState>,

    pub setups_browser: Option<super::SavedSeedBrowserState<String>>,

    pub menu_pick: Option<super::MenuPick>,
    pub validation_modal: Option<crate::ui::shell::modal::ShellBox>,

    pub game_options: Option<crate::ui::skirmish_shell::game_options::GameOptionsBox>,

    pub(crate) statics: SkirmishStatics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishShellDialog {
    Skirmish,
    ChooseMap,
    RandomMap,
    SeedBrowser,

    Setups,
}

impl SkirmishShellState {
    pub fn refresh_country_catalog(&mut self, rules: &crate::rules::ruleset::RuleSet) {
        self.country_catalog = CountryMenuCatalog::from_rules(rules);
        self.lobby_colors = rules.skirmish_colors();
    }

    pub(crate) fn repair_country_selections(&mut self) {
        let available = |country| {
            self.country_catalog
                .items()
                .contains(&super::SkirmishComboItem::Country(
                    super::SkirmishCountryChoice::Country(country),
                ))
        };
        self.player_country_random |= !available(self.player_country);
        for opponent in &mut self.opponents {
            opponent.country_random |= !available(opponent.country);
        }
    }

    pub fn lobby_colors(&self) -> crate::rules::skirmish_colors::SkirmishColorMode {
        self.lobby_colors
    }

    pub fn top_dialog(&self) -> Option<SkirmishShellDialog> {
        let Some(chooser) = self.choose_map_modal.as_ref() else {
            return Some(if self.setups_browser.is_some() {
                SkirmishShellDialog::Setups
            } else {
                SkirmishShellDialog::Skirmish
            });
        };
        if self.saved_seed_browser.is_some() {
            Some(SkirmishShellDialog::SeedBrowser)
        } else if self.random_map_setup_modal.is_some() {
            Some(SkirmishShellDialog::RandomMap)
        } else if chooser.is_hidden() {
            None
        } else {
            Some(SkirmishShellDialog::ChooseMap)
        }
    }
}

pub fn skirmish_session_options(
    base: &SkirmishLaunchOptions,
) -> crate::skirmish_launch::SessionOptions {
    crate::skirmish_launch::SessionOptions {
        fog_of_war: false,
        multi_engineer: false,
        harvester_truce: false,
        ..base.session_options()
    }
}

impl Default for SkirmishShellState {
    fn default() -> Self {
        let options = SkirmishLaunchOptions::default();
        Self {
            country_catalog: CountryMenuCatalog::default(),
            lobby_colors: Default::default(),
            selected_map_idx: 0,
            selected_mode: 1.into(),
            player_name: PLAYER_NAME_DEFAULT.to_owned(),
            player_country: LaunchCountry::default(),
            player_country_random: false,
            player_color_index: 0,
            player_color_claimed: true,

            player_start_position: LaunchStartPosition::Auto,
            player_team: -2,
            starting_credits: options.starting_credits,
            game_speed: options.game_speed,
            unit_count: options.unit_count,
            trackbar_bounds: SkirmishTrackbarBounds::default(),
            launch_options_base: SkirmishLaunchOptions::default(),
            short_game: options.short_game,
            super_weapons: options.super_weapons,
            build_off_ally: options.build_off_ally,
            crates: options.crates,
            mcv_redeploy: options.mcv_redeploy,
            session: skirmish_session_options(&options),
            opponents: default_opponents(LaunchCountry::Russia),
            first_opponent: 0,
            wide: false,
            panel_map: false,
            selected_mode_allies_allowed: true,
            selected_mode_must_ally: false,
            choose_map_modal: None,
            random_map_setup_modal: None,
            saved_seed_browser: None,
            setups_browser: None,
            menu_pick: None,
            validation_modal: None,
            game_options: None,
            statics: SkirmishStatics::default(),
        }
    }
}

impl SkirmishShellState {

    pub fn apply_multiplayer_dialog_values(&mut self, options: &GameOptions) {
        self.starting_credits = options.starting_credits;
        self.unit_count = options.unit_count;
        self.game_speed = options.game_speed;
        self.short_game = options.short_game;
        self.super_weapons = options.super_weapons;
        self.build_off_ally = options.build_off_ally;
        self.crates = options.crates;
        self.mcv_redeploy = options.mcv_redeploy;
        self.launch_options_base = SkirmishLaunchOptions::from_game_options(options);
        self.session = skirmish_session_options(&self.launch_options_base);
    }

    pub(crate) fn set_wide(&mut self, wide: bool, rows: usize) {
        self.wide = wide;
        self.first_opponent = self.first_opponent.min(self.last_first_opponent(rows));
    }

    pub(crate) fn is_wide(&self) -> bool {
        self.wide
    }

    pub fn shown_rows(&self, rows: usize) -> usize {
        if self.wide && !self.panel_map {
            SKIRMISH_ROW_COUNT
        } else {
            shown_player_rows(rows)
        }
    }

    fn last_first_opponent(&self, rows: usize) -> usize {
        rows.saturating_sub(self.shown_rows(rows))
    }

    pub fn row_slot(&self, row: usize, shown: usize) -> Option<usize> {
        if row == 0 {
            return Some(0);
        }
        row.checked_sub(self.first_opponent)
            .filter(|slot| (1..shown).contains(slot))
    }

    pub fn slot_row(&self, slot: usize) -> usize {
        if slot == 0 {
            0
        } else {
            self.first_opponent + slot
        }
    }

    pub fn paged_opponents(
        &self,
        shown: usize,
    ) -> impl Iterator<Item = (usize, usize, &SkirmishShellOpponent)> {
        (1..shown).filter_map(move |slot| {
            let row = self.slot_row(slot);
            self.opponents
                .get(row - 1)
                .map(|opponent| (slot, row, opponent))
        })
    }
}

pub(super) fn inactive_ai_team_default(state: &SkirmishShellState) -> i32 {
    if state.selected_mode_allies_allowed {
        3
    } else {
        -2
    }
}

pub fn player_row_visible(state: &SkirmishShellState, maps: &[MapMenuEntry], row: usize) -> bool {
    if row == 0 {
        return true;
    }
    let rows = selected_player_rows(state, maps);
    row < rows && state.row_slot(row, state.shown_rows(rows)).is_some()
}

pub fn selected_player_rows(state: &SkirmishShellState, maps: &[MapMenuEntry]) -> usize {
    maps.get(state.selected_map_idx)
        .map_or(SKIRMISH_PLAYER_SLOT_COUNT, |map| {
            admitted_player_rows(map.player_capacity)
        })
}

fn admitted_player_rows(capacity: i32) -> usize {
    capacity.clamp(0, SKIRMISH_MAX_SLOT_COUNT as i32) as usize
}

fn reset_rows_hidden_by_capacity(state: &mut SkirmishShellState, capacity: i32) {
    let capacity = admitted_player_rows(capacity);
    state.first_opponent = state
        .first_opponent
        .min(state.last_first_opponent(capacity));
    let visible_opponents = capacity.saturating_sub(1);
    let team_default = inactive_ai_team_default(state);
    for opponent in state.opponents.iter_mut().skip(visible_opponents) {
        opponent.row_type = super::SkirmishAiRowType::None;
        opponent.apply_inactive_combo_defaults(team_default);
    }
}

pub fn accept_selected_map(
    state: &mut SkirmishShellState,
    maps: &[MapMenuEntry],
    map_idx: usize,
) -> bool {
    let Some(new_map) = maps.get(map_idx) else {
        return false;
    };

    reset_rows_hidden_by_capacity(state, new_map.player_capacity);
    state.selected_map_idx = map_idx;
    true
}

pub fn initialize_rows_for_selected_map(state: &mut SkirmishShellState, maps: &[MapMenuEntry]) {
    state.first_opponent = 0;
    let capacity = maps
        .get(state.selected_map_idx)
        .map(|map| map.player_capacity)
        .unwrap_or(SKIRMISH_PLAYER_SLOT_COUNT as i32);
    reset_rows_hidden_by_capacity(state, capacity);
}

#[cfg(all(test, tests_ui))]
mod multiplayer_dialog_value_tests {
    use super::*;

    #[test]
    fn default_shell_launch_base_matches_hardcoded_defaults() {

        let shell = SkirmishShellState::default();
        assert_eq!(shell.launch_options_base, SkirmishLaunchOptions::default());
    }

    #[test]
    fn apply_multiplayer_dialog_values_seeds_widgets_and_launch_base() {
        let mut shell = SkirmishShellState::default();
        let options = GameOptions {
            starting_credits: 7400,
            unit_count: 4,
            game_speed: 4,
            short_game: false,
            super_weapons: false,
            build_off_ally: false,
            crates: false,
            mcv_redeploy: false,
            tech_level: 3,
            bases: false,
            shroud: false,
            ..GameOptions::default()
        };

        shell.apply_multiplayer_dialog_values(&options);

        assert_eq!(shell.starting_credits, 7400);
        assert_eq!(shell.unit_count, 4);

        assert_eq!(shell.game_speed, 4);
        assert!(!shell.short_game);
        assert!(!shell.super_weapons);
        assert!(!shell.build_off_ally);
        assert!(!shell.crates);
        assert!(!shell.mcv_redeploy);

        assert_eq!(shell.launch_options_base.tech_level, 3);
        assert!(!shell.launch_options_base.bases);
        assert!(!shell.launch_options_base.shroud);
    }
}

pub fn repair_teams_for_selected_mode(state: &mut SkirmishShellState, modes: &[SkirmishGameMode]) {
    let mode = state
        .selected_mode
        .resolve(modes)
        .or_else(|| mode_by_id(modes, 1))
        .or_else(|| modes.first());
    if let Some(mode) = mode {
        state.selected_mode_allies_allowed = mode.allies_allowed;
        state.selected_mode_must_ally = mode.must_ally;
    }

    let inactive_default = inactive_ai_team_default(state);

    state.player_team = if state.selected_mode_must_ally { 0 } else { -2 };
    for opponent in &mut state.opponents {

        opponent.team = inactive_default;
    }
}
