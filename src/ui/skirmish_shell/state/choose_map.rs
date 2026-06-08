use crate::map::rmg::saved_seeds::SavedSeed;
use crate::map::skirmish_scenarios::{
    SkirmishScenarioRecord, SkirmishScenarioSource, filter_records_for_mode, is_valid_map,
    upsert_random_map_sentinel,
};
use crate::skirmish_modes::{SkirmishGameMode, mode_by_id};
use crate::ui::shell::modal::ShellBox;
use crate::ui::shell::static_reveal::DialogStatics;
use jimao_gui::shell::list::{ListMetrics, ShellListGeometry};

use super::super::layout::{ChooseMapModalButton, ChooseMapModalLayout, RectPx};
use super::super::online_map_folders::OnlineMapFolders;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkirmishModeSelection {
    pub id: i32,

    catalog_index: Option<usize>,
}

impl From<i32> for SkirmishModeSelection {
    fn from(id: i32) -> Self {
        Self {
            id,
            catalog_index: None,
        }
    }
}

impl SkirmishModeSelection {
    pub(crate) fn for_skirmish_row(index: usize, modes: &[SkirmishGameMode]) -> Option<Self> {
        let mode = modes.get(index)?;

        let use_index = index > 0 && modes[index - 1].id == mode.id;
        Some(Self {
            id: mode.id,
            catalog_index: use_index.then_some(index),
        })
    }

    pub fn resolve(self, modes: &[SkirmishGameMode]) -> Option<&SkirmishGameMode> {
        match self.catalog_index {
            Some(index) => modes.get(index).filter(|mode| mode.id == self.id),
            None => mode_by_id(modes, self.id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChooseMapSelection {
    pub mode: SkirmishModeSelection,
    pub record_index: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapPromptButton {
    Ok,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapPromptKind {
    EjectAi,
    RandomMapFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapPromptAnswer {

    UseMap,

    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChooseMapPrompt {
    pub selection: ChooseMapSelection,
    pub kind: ChooseMapPromptKind,
}

impl ChooseMapPrompt {

    pub fn shell_box(&self, body: String, ok: String, cancel: String) -> ShellBox {
        use crate::ui::shell::modal::control::{CANCEL, OK};
        ShellBox::new(crate::ui::shell::descriptor::DialogResourceId(0x120), body)
            .button(OK, ok)
            .button(CANCEL, cancel)
    }

    pub fn default_button(&self) -> u16 {
        use crate::ui::shell::modal::control::{CANCEL, OK};
        match self.kind {
            ChooseMapPromptKind::EjectAi => CANCEL,
            _ => OK,
        }
    }

    pub fn answer(&self, ok: bool) -> ChooseMapPromptAnswer {
        use ChooseMapPromptKind as Kind;
        match (self.kind, ok) {
            (_, false) | (Kind::RandomMapFailed, true) => ChooseMapPromptAnswer::Close,
            (Kind::EjectAi, true) => ChooseMapPromptAnswer::UseMap,
        }
    }
}

pub fn ai_rows_beyond_limit_occupied(
    opponents: &[super::SkirmishShellOpponent],
    limit: i32,
) -> bool {
    opponents
        .iter()
        .skip(limit.max(1) as usize - 1)
        .any(|opponent| opponent.row_type != super::SkirmishAiRowType::None)
}

pub const ONLINE_MAPS_ROW: i32 = i32::MIN;

pub const FAVORITES_ROW: i32 = i32::MIN + 1;

pub const RANDOM_MAPS_ROW: i32 = i32::MIN + 2;

const FIRST_ONLINE_CATEGORY: i32 = RANDOM_MAPS_ROW + 1;
const ONLINE_CATEGORIES: [(&str, &str); 8] = [
    ("missions", "JIM:OnlineMapMissions"),
    ("survival", "JIM:OnlineMapSurvival"),
    ("duels", "JIM:OnlineMapDuels"),
    ("small", "JIM:OnlineMapSmall"),
    ("large", "JIM:OnlineMapLarge"),
    ("oil", "JIM:OnlineMapOil"),
    ("megawealth", "JIM:OnlineMapMegawealth"),
    ("navalwar", "JIM:OnlineMapNavalWar"),
];

impl SkirmishModeSelection {
    fn online_category(self) -> Option<(&'static str, &'static str)> {
        let index = self.id.checked_sub(FIRST_ONLINE_CATEGORY)?;
        ONLINE_CATEGORIES.get(usize::try_from(index).ok()?).copied()
    }

    pub(crate) fn online_category_label(self) -> Option<&'static str> {
        self.online_category().map(|(_, label)| label)
    }
}

fn is_own_row(mode_id: i32) -> bool {
    matches!(mode_id, ONLINE_MAPS_ROW | FAVORITES_ROW | RANDOM_MAPS_ROW)
        || SkirmishModeSelection::from(mode_id)
            .online_category()
            .is_some()
}

pub fn favorite_key(record: &SkirmishScenarioRecord) -> Option<String> {
    match &record.source {
        SkirmishScenarioSource::Online(sha) => Some(sha.clone()),
        SkirmishScenarioSource::Synthetic => None,
        _ => (!record.file_name.is_empty()).then(|| record.file_name.to_ascii_lowercase()),
    }
}

pub const SEARCH_MAX_CHARS: usize = 32;

fn list_surface(window: RectPx) -> RectPx {
    RectPx::new(window.x, window.y, window.w + 1, window.h + 1)
}

#[derive(Debug, Clone)]
pub struct ChooseMapModalState {
    pub saved_selection: ChooseMapSelection,

    mode_rows: Vec<SkirmishModeSelection>,
    online_folders: OnlineMapFolders,

    pub selected_mode: SkirmishModeSelection,

    random_maps_allowed: bool,

    official_only: bool,
    pub filtered_record_indices: Vec<usize>,

    saved_seeds: Vec<SavedSeed>,
    filtered_seed_indices: Vec<usize>,

    random_maps_mode: Option<SkirmishModeSelection>,

    row_modes: Vec<SkirmishModeSelection>,

    pub search: String,

    pub favorites: std::collections::BTreeSet<String>,

    pub row_labels: Option<Vec<String>>,

    starrable_rows: Vec<bool>,

    reselect_name: String,
    pub highlighted_filtered_index: Option<usize>,

    pub mode_top_index: usize,
    pub map_top_index: usize,

    pub(crate) statics: DialogStatics,

    pub message_box: Option<ChooseMapPrompt>,

    pub use_selection: Option<ChooseMapSelection>,

    hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapContext {
    Skirmish,

    Network {
        observer: bool,
        tournament_room: bool,
        clan_room: bool,
    },
}
impl ChooseMapContext {

    fn permits(self, mode: &SkirmishGameMode) -> bool {
        match self {
            Self::Skirmish => mode.class.policy().lists_in_skirmish,
            Self::Network {
                observer,
                tournament_room,
                clan_room,
            } => {
                (!observer || mode.class.policy().observers_allowed)
                    && (mode.jol_tournament_allowed || !tournament_room)
                    && (mode.jol_clan_tournament_allowed || !clan_room)
            }
        }
    }

    fn official_only(self) -> bool {
        matches!(
            self,
            Self::Network {
                tournament_room: true,
                ..
            }
        )
    }
}

impl ChooseMapModalState {

    pub fn open(
        context: ChooseMapContext,
        current_mode_id: i32,
        current_record_index: Option<usize>,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) -> Self {
        let selected_mode_id = mode_by_id(modes, current_mode_id)
            .or_else(|| modes.first())
            .map_or(current_mode_id, |mode| mode.id);
        let mut state = Self {
            saved_selection: ChooseMapSelection {
                mode: current_mode_id.into(),
                record_index: current_record_index,
            },
            mode_rows: modes
                .iter()
                .enumerate()
                .filter(|(_, mode)| context.permits(mode))
                .filter_map(|(index, mode)| {
                    if context == ChooseMapContext::Skirmish {
                        SkirmishModeSelection::for_skirmish_row(index, modes)
                    } else {

                        Some(mode.id.into())
                    }
                })
                .collect(),
            selected_mode: selected_mode_id.into(),
            online_folders: OnlineMapFolders::default(),
            random_maps_allowed: false,
            official_only: context.official_only(),
            filtered_record_indices: Vec::new(),
            saved_seeds: Vec::new(),
            filtered_seed_indices: Vec::new(),
            random_maps_mode: None,
            row_modes: Vec::new(),
            search: String::new(),
            favorites: Default::default(),
            row_labels: None,
            starrable_rows: Vec::new(),
            reselect_name: String::new(),
            highlighted_filtered_index: None,
            mode_top_index: 0,
            map_top_index: 0,
            statics: DialogStatics::default(),
            message_box: None,
            use_selection: None,
            hidden: false,
        };
        state.build_map_list(modes, records);

        state.highlighted_filtered_index = current_record_index.and_then(|record| {
            state
                .filtered_record_indices
                .iter()
                .position(|idx| *idx == record)
        });
        state.scroll_map_selection_to_top(layout);
        state
    }

    pub fn mode_rows(&self) -> &[SkirmishModeSelection] {
        &self.mode_rows
    }

    pub fn add_favorites_row(&mut self, favorites: std::collections::BTreeSet<String>) {
        if !self.mode_rows.contains(&FAVORITES_ROW.into()) {
            self.mode_rows.push(FAVORITES_ROW.into());
        }
        self.favorites = favorites;
    }

    pub fn add_random_maps_row(&mut self, modes: &[SkirmishGameMode]) {
        let Some(mode) = self.random_maps_game_mode(modes) else {
            return;
        };
        self.random_maps_mode = Some(mode);
        if !self.mode_rows.contains(&RANDOM_MAPS_ROW.into()) {
            self.mode_rows.push(RANDOM_MAPS_ROW.into());
        }
    }

    pub fn set_saved_seeds(&mut self, mut seeds: Vec<SavedSeed>, layout: &ChooseMapModalLayout) {
        let selected = self
            .selected_saved_seed()
            .map(|seed| seed.file_name.clone());
        seeds.retain(SavedSeed::is_valid);
        seeds.sort_by_key(|seed| std::cmp::Reverse(seed.last_write_time));
        self.saved_seeds = seeds;
        self.filter_saved_seeds();
        self.highlighted_filtered_index = selected
            .and_then(|file| {
                self.filtered_seed_indices
                    .iter()
                    .position(|&idx| self.saved_seeds[idx].file_name == file)
            })
            .or_else(|| (!self.filtered_seed_indices.is_empty()).then_some(0));
        self.scroll_map_selection_to_top(layout);
    }

    pub fn random_maps_selected(&self) -> bool {
        self.selected_mode.id == RANDOM_MAPS_ROW
    }

    pub fn random_maps_game_mode(
        &self,
        modes: &[SkirmishGameMode],
    ) -> Option<SkirmishModeSelection> {
        std::iter::once(self.selected_mode)
            .chain(self.random_maps_mode)
            .chain(self.mode_rows.iter().copied())
            .find(|row| {
                self.mode_rows.contains(row)
                    && !is_own_row(row.id)
                    && row
                        .resolve(modes)
                        .is_some_and(|mode| mode.random_maps_allowed)
            })
    }

    pub fn selected_saved_seed(&self) -> Option<&SavedSeed> {
        self.saved_seed_at(self.highlighted_filtered_index?)
    }

    pub fn saved_seed_at(&self, row: usize) -> Option<&SavedSeed> {
        self.saved_seeds.get(*self.filtered_seed_indices.get(row)?)
    }

    fn filter_saved_seeds(&mut self) {
        let search = self.search.to_lowercase();
        self.filtered_seed_indices = self
            .saved_seeds
            .iter()
            .enumerate()
            .filter(|(_, seed)| {
                search.is_empty()
                    || seed
                        .description
                        .display_text()
                        .to_lowercase()
                        .contains(&search)
            })
            .map(|(index, _)| index)
            .collect();
    }

    fn map_row_indices(&self) -> &[usize] {
        if self.random_maps_selected() {
            &self.filtered_seed_indices
        } else {
            &self.filtered_record_indices
        }
    }

    pub fn map_row_count(&self) -> usize {
        self.map_row_indices().len()
    }

    pub fn add_online_maps_row(&mut self) {
        if self.official_only {
            return;
        }
        if !self.mode_rows.contains(&ONLINE_MAPS_ROW.into()) {
            self.mode_rows.push(ONLINE_MAPS_ROW.into());
        }
    }

    pub(crate) fn set_online_categories(&mut self, folders: OnlineMapFolders) {
        self.online_folders = folders;
    }

    fn sync_online_category_rows(&mut self, layout: &ChooseMapModalLayout) {
        let expanded = self
            .mode_rows
            .last()
            .is_some_and(|row| row.online_category().is_some());
        let show = self.online_maps_selected() && self.online_folders.has_categories();
        if expanded == show {
            return;
        }
        if show {

            let parent = self.mode_rows.len().saturating_sub(1);
            self.mode_rows.extend(
                (0..ONLINE_CATEGORIES.len())
                    .map(|i| SkirmishModeSelection::from(FIRST_ONLINE_CATEGORY + i as i32)),
            );
            self.mode_top_index = parent.min(self.mode_geometry(layout).max_top);
        } else {
            self.mode_rows.retain(|row| row.online_category().is_none());
            if self.selected_mode.online_category().is_some() {
                self.selected_mode = ONLINE_MAPS_ROW.into();
            }
            self.mode_top_index = self.mode_top_index.min(self.mode_geometry(layout).max_top);
        }
    }

    pub fn favorites_selected(&self) -> bool {
        self.selected_mode.id == FAVORITES_ROW
    }

    pub fn refresh(
        &mut self,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        self.sync_online_category_rows(layout);
        if self.row_labels.is_none() {
            self.rebuild_keeping_highlight(modes, records, layout);
        }
    }

    pub fn online_maps_selected(&self) -> bool {
        self.selected_mode.id == ONLINE_MAPS_ROW || self.selected_mode.online_category().is_some()
    }

    fn matches_search(&self, record: &SkirmishScenarioRecord) -> bool {
        self.search.is_empty()
            || record
                .display_name
                .to_lowercase()
                .contains(&self.search.to_lowercase())
    }

    pub fn is_favorite(&self, record: &SkirmishScenarioRecord) -> bool {
        favorite_key(record).is_some_and(|key| self.favorites.contains(&key))
    }

    pub fn mode_geometry(&self, layout: &ChooseMapModalLayout) -> ShellListGeometry {
        ShellListGeometry::new(
            list_surface(layout.mode_list),
            self.mode_rows.len(),
            self.mode_top_index,
            ListMetrics::scaled(layout.scale),
        )
    }

    pub fn map_geometry(&self, layout: &ChooseMapModalLayout) -> ShellListGeometry {
        ShellListGeometry::new(
            list_surface(layout.map_list),
            self.map_row_count(),
            self.map_top_index,
            ListMetrics::scaled(layout.scale),
        )
    }

    pub fn selected_record_index(&self) -> Option<usize> {
        self.highlighted_filtered_index
            .and_then(|idx| self.filtered_record_indices.get(idx).copied())
    }

    pub fn selected_mode_row(&self) -> Option<usize> {
        self.mode_rows
            .iter()
            .position(|mode| *mode == self.selected_mode)
    }

    fn build_map_list(&mut self, modes: &[SkirmishGameMode], records: &[SkirmishScenarioRecord]) {
        self.build_map_rows(modes, records);
        self.starrable_rows = self
            .filtered_record_indices
            .iter()
            .map(|index| records.get(*index).and_then(favorite_key).is_some())
            .collect();
    }

    fn build_map_rows(&mut self, modes: &[SkirmishGameMode], records: &[SkirmishScenarioRecord]) {
        self.row_labels = None;
        self.row_modes.clear();
        self.filtered_seed_indices.clear();
        if self.random_maps_selected() {
            self.filtered_record_indices.clear();
            self.filter_saved_seeds();
            self.random_maps_allowed = self.random_maps_game_mode(modes).is_some();
            return;
        }
        if is_own_row(self.selected_mode.id) {

            let favorites = self.favorites_selected();
            let category = self.selected_mode.online_category().map(|(slug, _)| slug);
            let online_listed = self.mode_rows.contains(&ONLINE_MAPS_ROW.into());
            let listed: Vec<_> = self
                .mode_rows
                .iter()
                .filter_map(|row| row.resolve(modes).map(|mode| (*row, mode)))
                .filter(|(_, mode)| mode.class != crate::skirmish_modes::MpModeClass::Cooperative)
                .collect();
            let mut rows: Vec<_> = (0..records.len())
                .filter(|index| {
                    let record = &records[*index];
                    let listed = if favorites {
                        self.is_favorite(record) && (online_listed || !record.is_online())
                    } else {
                        self.online_folders.includes(record, category)
                    };
                    listed && self.matches_search(record)
                })
                .filter_map(|index| {
                    let (row, _) = listed.iter().find(|(_, mode)| {
                        is_valid_map(&records[index], mode, self.official_only)
                    })?;
                    Some((index, *row))
                })
                .collect();
            if !favorites {
                rows.sort_by_key(|(index, _)| !self.is_favorite(&records[*index]));
            }
            (self.filtered_record_indices, self.row_modes) = rows.into_iter().unzip();
            self.random_maps_allowed = false;
            return;
        }
        let mode = self.selected_mode.resolve(modes);

        self.filtered_record_indices = mode
            .map(|mode| filter_records_for_mode(records, mode, self.official_only))
            .unwrap_or_default()
            .into_iter()
            .filter(|index| !records[*index].is_online() && self.matches_search(&records[*index]))
            .collect();
        self.random_maps_allowed = mode.is_some_and(|mode| mode.random_maps_allowed);
    }

    fn scroll_map_selection_to_top(&mut self, layout: &ChooseMapModalLayout) {
        let max_top = self.map_geometry(layout).max_top;
        self.map_top_index = self.highlighted_filtered_index.unwrap_or(0).min(max_top);
    }

    pub fn select_mode(
        &mut self,
        mode: impl Into<SkirmishModeSelection>,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) -> bool {
        let mode = mode.into();
        if (is_own_row(mode.id) && !self.mode_rows.contains(&mode))
            || (!is_own_row(mode.id) && mode.resolve(modes).is_none())
        {
            return false;
        }
        self.reselect_name = self
            .selected_record_index()
            .and_then(|record| records.get(record))
            .map(|record| record.display_name.clone())
            .unwrap_or_default();
        self.selected_mode = mode;
        self.sync_online_category_rows(layout);
        self.random_maps_mode = self.random_maps_game_mode(modes);
        self.build_map_list(modes, records);
        self.reselect(records, layout);
        true
    }

    fn reselect(&mut self, records: &[SkirmishScenarioRecord], layout: &ChooseMapModalLayout) {
        let name = &self.reselect_name;
        let matched = self.filtered_record_indices.iter().rposition(|record| {
            records
                .get(*record)
                .is_some_and(|record| &record.display_name == name)
        });
        self.highlighted_filtered_index =
            matched.or_else(|| (self.map_row_count() > 0).then_some(0));
        self.scroll_map_selection_to_top(layout);
    }

    pub fn set_search(
        &mut self,
        text: String,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        self.search = text.chars().take(SEARCH_MAX_CHARS).collect();
        if self.row_labels.is_none() {
            self.rebuild_keeping_highlight(modes, records, layout);
        }
    }

    pub fn toggle_favorite(
        &mut self,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) -> Option<(String, bool)> {
        let key = self
            .favorite_button(records)
            .and_then(|_| favorite_key(records.get(self.selected_record_index()?)?))?;
        let starred = !self.favorites.remove(&key);
        if starred {
            self.favorites.insert(key.clone());
        }
        self.rebuild_keeping_highlight(modes, records, layout);
        Some((key, starred))
    }

    pub fn favorite_button(&self, records: &[SkirmishScenarioRecord]) -> Option<bool> {
        if self.row_labels.is_some() {
            return None;
        }
        let record = records.get(self.selected_record_index()?)?;
        favorite_key(record).map(|key| self.favorites.contains(&key))
    }

    fn rebuild_keeping_highlight(
        &mut self,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        let highlighted = self
            .highlighted_filtered_index
            .and_then(|i| self.map_row_indices().get(i).copied());
        self.build_map_list(modes, records);
        self.highlighted_filtered_index = highlighted
            .and_then(|index| self.map_row_indices().iter().position(|row| *row == index))
            .or_else(|| (self.map_row_count() > 0).then_some(0));

        let geometry = self.map_geometry(layout);
        let mut top = self.map_top_index;
        if let Some(row) = self.highlighted_filtered_index {
            top = top
                .min(row)
                .max((row + 1).saturating_sub(geometry.visible_rows));
        }
        self.map_top_index = top.min(geometry.max_top);
    }

    pub fn replace_rows(
        &mut self,
        rows: Vec<(usize, String)>,
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
        clicked: bool,
    ) {
        let current = self.saved_selection.record_index;
        let (indices, labels) = rows.into_iter().unzip();
        self.filtered_record_indices = indices;
        self.row_labels = Some(labels);
        if clicked {
            self.reselect(records, layout);
        } else {
            self.highlighted_filtered_index = current.and_then(|record| {
                self.filtered_record_indices
                    .iter()
                    .position(|idx| *idx == record)
            });
            self.scroll_map_selection_to_top(layout);
        }
    }

    pub fn push_row(&mut self, record: usize, label: String) {
        self.filtered_record_indices.push(record);
        if let Some(labels) = self.row_labels.as_mut() {
            labels.push(label);
        }
    }

    pub fn pop_row(&mut self) {
        let Some(last) = self.filtered_record_indices.len().checked_sub(1) else {
            return;
        };
        if self.highlighted_filtered_index == Some(last) {
            self.highlighted_filtered_index = last.checked_sub(1);
        }
        self.filtered_record_indices.pop();
        if let Some(labels) = self.row_labels.as_mut() {
            labels.pop();
        }
    }

    pub fn click_mode_row(
        &mut self,
        row: usize,
        layout: &ChooseMapModalLayout,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        last_mode_row: &mut Option<usize>,
    ) -> bool {
        let Some(&mode) = self.mode_rows.get(row) else {
            return false;
        };
        let changes_catalog_entry = self.selected_mode != mode
            && (self.selected_mode.catalog_index.is_some() || mode.catalog_index.is_some());
        if *last_mode_row == Some(row)
            && !is_own_row(self.selected_mode.id)
            && !is_own_row(mode.id)
            && !changes_catalog_entry
        {
            self.selected_mode = mode;
            return false;
        }
        *last_mode_row = Some(row);
        self.select_mode(mode, modes, records, layout);
        true
    }

    pub fn accept_selection(&self) -> Option<ChooseMapSelection> {
        let mode = if is_own_row(self.selected_mode.id) {
            *self.row_modes.get(self.highlighted_filtered_index?)?
        } else {
            self.selected_mode
        };
        Some(ChooseMapSelection {
            mode,
            record_index: Some(self.selected_record_index()?),
        })
    }

    pub fn random_map_button_enabled(&self) -> bool {
        self.random_maps_allowed
    }

    pub fn button_enabled(&self, button: ChooseMapModalButton) -> bool {
        match button {
            ChooseMapModalButton::CreateRandomMap0x583 => self.random_map_button_enabled(),
            ChooseMapModalButton::UseMap0x6c5 if self.random_maps_selected() => {
                self.selected_saved_seed().is_some()
            }
            ChooseMapModalButton::UseMap0x6c5 => self
                .highlighted_filtered_index
                .is_some_and(|index| index < self.map_row_count()),
            ChooseMapModalButton::Favorite => {
                self.row_labels.is_none()
                    && self
                        .highlighted_filtered_index
                        .and_then(|row| self.starrable_rows.get(row))
                        .is_some_and(|starrable| *starrable)
            }
            ChooseMapModalButton::Cancel0x5c0 => true,
        }
    }

    pub const fn cancel_selection(&self) -> ChooseMapSelection {
        self.saved_selection
    }

    pub fn hide(&mut self) {
        self.hidden = true;
    }

    pub fn show(&mut self) {
        self.hidden = false;
    }

    pub const fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn close_prompt(&mut self) -> bool {
        if self.message_box.take().is_none() {
            return false;
        }
        self.show();
        true
    }

    pub fn show_random_map_failure(&mut self) {
        self.message_box = Some(ChooseMapPrompt {
            selection: ChooseMapSelection {
                mode: self.selected_mode,
                record_index: None,
            },
            kind: ChooseMapPromptKind::RandomMapFailed,
        });
    }

    pub fn create_random_map(
        &mut self,
        records: &mut Vec<SkirmishScenarioRecord>,
        modes: &[SkirmishGameMode],
        display_name: impl Into<String>,
        player_capacity: i32,
        layout: &ChooseMapModalLayout,
    ) -> Option<usize> {

        if !self.random_map_button_enabled() {
            return None;
        }

        if self.random_maps_selected() {
            self.selected_mode = self.random_maps_game_mode(modes)?;
        }
        let record_index = upsert_random_map_sentinel(records, display_name, player_capacity);
        self.build_map_list(modes, records);
        self.highlighted_filtered_index = self
            .filtered_record_indices
            .iter()
            .position(|idx| *idx == record_index)
            .or_else(|| (!self.filtered_record_indices.is_empty()).then_some(0));
        self.scroll_map_selection_to_top(layout);
        Some(record_index)
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::page::PageCue;
    use crate::ui::skirmish_shell::choose_map_page::{self, ChooserInput};
    use crate::ui::skirmish_shell::compute_choose_map_modal_layout;
    use crate::ui::skirmish_shell::page::Pointer;
    use crate::util::time::{Duration, Instant};

    thread_local! {
        static UI: std::cell::RefCell<crate::ui::shell::controller::DialogController> =
            Default::default();
    }

    #[allow(clippy::too_many_arguments)]
    fn drive(
        modal: &mut ChooseMapModalState,
        layout: &ChooseMapModalLayout,
        lists: (&[SkirmishGameMode], &[SkirmishScenarioRecord]),
        last: &mut Option<usize>,
        at: Pointer,
        (x, y): (i32, i32),
    ) -> ChooserInput {
        UI.with_borrow_mut(|ui| choose_map_page::pointer(ui, modal, layout, lists, last, at, x, y))
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ChooseMapListPress {
        Missed,
        Consumed,
        RowClicked { rebuilt: bool },
    }

    fn mouse_down(
        modal: &mut ChooseMapModalState,
        layout: &ChooseMapModalLayout,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        last: &mut Option<usize>,
        point: (i32, i32),
        _now: Instant,
    ) -> ChooseMapListPress {
        drive(
            modal,
            layout,
            (modes, records),
            last,
            Pointer::Down,
            (-1, -1),
        );
        drive(modal, layout, (modes, records), last, Pointer::Up, (-1, -1));
        let input = drive(modal, layout, (modes, records), last, Pointer::Down, point);
        let on_list = [layout.mode_list, layout.map_list]
            .iter()
            .any(|list| list_surface(*list).contains(point.0, point.1));
        if input.cues.contains(&PageCue::ListClick) {
            ChooseMapListPress::RowClicked {
                rebuilt: input.rebuilt,
            }
        } else if on_list {
            ChooseMapListPress::Consumed
        } else {
            ChooseMapListPress::Missed
        }
    }

    fn record(name: &str) -> SkirmishScenarioRecord {
        let mut record = SkirmishScenarioRecord::concrete_from_ini(
            0,
            crate::map::skirmish_scenarios::SkirmishScenarioSource::Synthetic,
            &format!("{name}.map"),
            &crate::rules::ini_parser::IniFile::from_str(""),
        );
        record.display_name = name.to_string();
        record.game_modes.clear();
        record
    }



    fn record_for(name: &str, game_modes: &[&str]) -> SkirmishScenarioRecord {
        let mut record = record(name);
        record.game_modes = game_modes.iter().map(|mode| mode.to_string()).collect();
        record
    }

    #[test]
    fn clicking_a_mode_row_uses_its_own_filter_when_ids_collide() {
        let mod_dir = std::env::temp_dir().join(format!("jim-mode-alias-{}", std::process::id()));
        std::fs::create_dir_all(&mod_dir).unwrap();
        let roster_path = mod_dir.join("MPModesMD.ini");
        let mode_rules_path = mod_dir.join("MPMWMD.ini");
        std::fs::write(
            &roster_path,
            "[Battle]\n\
             1=GUI:Battle,STT:ModeBattle,MPBattleMD.ini,standard,true\n\
             01=GUI:Megawealth,STT:ModeMegawealth,MPMWMD.ini,megawealth,false\n",
        )
        .unwrap();
        std::fs::write(
            &mode_rules_path,
            "[MultiplayerDialogSettings]\nAlliesAllowed=no\n",
        )
        .unwrap();
        let modes = {
            let assets =
                crate::assets::asset_manager::AssetManager::from_loose_root_for_test(&mod_dir);
            crate::skirmish_modes::skirmish_modes_from_assets(&assets).unwrap()
        };
        std::fs::remove_file(roster_path).unwrap();
        std::fs::remove_file(mode_rules_path).unwrap();
        std::fs::remove_dir(mod_dir).unwrap();
        assert_eq!(modes.iter().map(|mode| mode.id).collect::<Vec<_>>(), [1, 1]);
        let maps = [
            record_for("Battle Map", &["standard"]),
            record_for("Megawealth Map", &["megawealth"]),
        ];
        let layout = compute_choose_map_modal_layout(800, 600);
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            1,
            Some(0),
            &modes,
            &maps,
            &layout,
        );
        assert_eq!(modal.filtered_record_indices, [0]);
        let second_mode = modal.mode_geometry(&layout).row(1);
        let second_mode_point = (second_mode.x + 2, second_mode.y + 2);
        let mut last_mode_row = None;
        assert_eq!(
            mouse_down(
                &mut modal,
                &layout,
                &modes,
                &maps,
                &mut last_mode_row,
                second_mode_point,
                Instant::now(),
            ),
            ChooseMapListPress::RowClicked { rebuilt: true },
        );
        assert_eq!(modal.filtered_record_indices, [1], "Megawealth Map");

        let previous = modal.cancel_selection();
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            previous.mode.id,
            previous.record_index,
            &modes,
            &maps,
            &layout,
        );
        assert_eq!(
            modal.filtered_record_indices,
            [0],
            "cancel keeps Battle Map"
        );
        mouse_down(
            &mut modal,
            &layout,
            &modes,
            &maps,
            &mut last_mode_row,
            second_mode_point,
            Instant::now(),
        );
        assert_eq!(
            modal.filtered_record_indices,
            [1],
            "reopening and clicking the same row must show Megawealth Map"
        );
        assert_eq!(modal.selected_mode_row(), Some(1));
        assert!(!modal.button_enabled(ChooseMapModalButton::CreateRandomMap0x583));
        let choice = modal.accept_selection().unwrap();
        let shell = crate::ui::skirmish_shell::SkirmishShellState {
            selected_mode: choice.mode,
            selected_map_idx: choice.record_index.unwrap(),
            ..Default::default()
        };
        let launch = crate::ui::skirmish_shell::pack_launch_session_without_start_validation(
            &shell,
            &maps
                .each_ref()
                .map(SkirmishScenarioRecord::to_map_menu_entry),
            &modes,
        )
        .unwrap();
        assert_eq!(
            launch.selected_map_file.as_deref(),
            Some(maps[1].file_name.as_str())
        );
        assert_eq!(launch.mode.id, 1);
        assert_eq!(launch.mode.ui_name_key, "GUI:Megawealth");
        assert_eq!(launch.mode.override_file, "MPMWMD.ini");
        assert!(!launch.mode.allies_allowed);
    }










    #[test]
    fn only_occupied_rows_past_the_limit_eject() {
        let mut shell = crate::ui::skirmish_shell::SkirmishShellState::default();
        for opponent in shell.opponents.iter_mut() {
            opponent.row_type = crate::ui::skirmish_shell::SkirmishAiRowType::None;
        }

        shell.opponents[0].row_type = crate::ui::skirmish_shell::SkirmishAiRowType::Hard;
        assert!(!ai_rows_beyond_limit_occupied(&shell.opponents, 2));
        shell.opponents[1].row_type = crate::ui::skirmish_shell::SkirmishAiRowType::Easy;
        assert!(ai_rows_beyond_limit_occupied(&shell.opponents, 2));
        assert!(!ai_rows_beyond_limit_occupied(&shell.opponents, 3));
        assert!(!ai_rows_beyond_limit_occupied(&shell.opponents, 8));
    }



}
