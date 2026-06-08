use crate::map::rmg::extras::Extra;
use crate::map::rmg::options::ShareVersion;

use super::random_map_setup::RandomMapSetupModalState;

pub const EXTRAS_ROWS: usize = 7;

const ENTRIES_PER_PAGE: usize = EXTRAS_ROWS - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtrasAction {

    CopyCode,

    PasteCode,

    PreviousMap,

    SavePreset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtrasOutcome {

    Tool(ExtrasAction),

    Regenerate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtrasRow {
    Action(ExtrasAction),
    Choice(Extra),

    Pager,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtrasValue {

    Label(&'static str, &'static str),

    Number(u8),

    Page(usize, usize),
}

const ENTRIES: [ExtrasRow; 16] = [
    ExtrasRow::Action(ExtrasAction::CopyCode),
    ExtrasRow::Action(ExtrasAction::PasteCode),
    ExtrasRow::Action(ExtrasAction::PreviousMap),
    ExtrasRow::Action(ExtrasAction::SavePreset),
    ExtrasRow::Choice(Extra::OreVariant),
    ExtrasRow::Choice(Extra::TownVariant),
    ExtrasRow::Choice(Extra::BaseRoom),
    ExtrasRow::Choice(Extra::SeaAccess),
    ExtrasRow::Choice(Extra::FairTech),
    ExtrasRow::Choice(Extra::CentreGems),
    ExtrasRow::Choice(Extra::Roads),
    ExtrasRow::Choice(Extra::Mood),
    ExtrasRow::Choice(Extra::Ruins),
    ExtrasRow::Choice(Extra::Countryside),
    ExtrasRow::Choice(Extra::Landmark),
    ExtrasRow::Choice(Extra::Fences),
];

pub fn extras_page_count() -> usize {
    if ENTRIES.len() <= EXTRAS_ROWS {
        1
    } else {
        ENTRIES.len().div_ceil(ENTRIES_PER_PAGE)
    }
}

impl ExtrasRow {

    pub const fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Action(ExtrasAction::CopyCode) => ("JIM:RandomMapExtraCopyCode", "Share Code"),
            Self::Action(ExtrasAction::PasteCode) => ("JIM:RandomMapExtraPasteCode", "Use a Code"),
            Self::Action(ExtrasAction::PreviousMap) => {
                ("JIM:RandomMapExtraPrevious", "Previous Map")
            }
            Self::Action(ExtrasAction::SavePreset) => ("JIM:RandomMapExtraMyPreset", "My Preset"),
            Self::Choice(Extra::OreVariant) => ("JIM:RandomMapExtraOre", "Ore Fields"),
            Self::Choice(Extra::TownVariant) => ("JIM:RandomMapExtraTowns", "Towns"),
            Self::Choice(Extra::Mood) => ("JIM:RandomMapExtraMood", "Mood"),
            Self::Choice(Extra::Ruins) => ("JIM:RandomMapExtraRuins", "War Damage"),
            Self::Choice(Extra::Countryside) => ("JIM:RandomMapExtraFarms", "Countryside"),
            Self::Choice(Extra::Landmark) => ("JIM:RandomMapExtraLandmark", "Landmark"),
            Self::Choice(Extra::Fences) => ("JIM:RandomMapExtraFences", "Town Fences"),
            Self::Choice(Extra::CentreGems) => ("JIM:RandomMapExtraGems", "Centre Gems"),
            Self::Choice(Extra::FairTech) => ("JIM:RandomMapExtraTech", "Fair Derricks"),
            Self::Choice(Extra::Roads) => ("JIM:RandomMapExtraRoads", "Roads"),
            Self::Choice(Extra::BaseRoom) => ("JIM:RandomMapExtraRoom", "Base Room"),
            Self::Choice(Extra::SeaAccess) => ("JIM:RandomMapExtraSea", "Sea Access"),
            Self::Pager => ("JIM:RandomMapExtraPage", "More"),
        }
    }

    pub const fn help(self) -> &'static str {
        match self {
            Self::Action(ExtrasAction::CopyCode) => "JIM:RandomMapExtraCopyCodeHelp",
            Self::Action(ExtrasAction::PasteCode) => "JIM:RandomMapExtraPasteCodeHelp",
            Self::Action(ExtrasAction::PreviousMap) => "JIM:RandomMapExtraPreviousHelp",
            Self::Action(ExtrasAction::SavePreset) => "JIM:RandomMapExtraMyPresetHelp",
            Self::Choice(Extra::OreVariant) => "JIM:RandomMapExtraOreHelp",
            Self::Choice(Extra::TownVariant) => "JIM:RandomMapExtraTownsHelp",
            Self::Choice(Extra::Mood) => "JIM:RandomMapExtraMoodHelp",
            Self::Choice(Extra::Ruins) => "JIM:RandomMapExtraRuinsHelp",
            Self::Choice(Extra::Countryside) => "JIM:RandomMapExtraFarmsHelp",
            Self::Choice(Extra::Landmark) => "JIM:RandomMapExtraLandmarkHelp",
            Self::Choice(Extra::Fences) => "JIM:RandomMapExtraFencesHelp",
            Self::Choice(Extra::CentreGems) => "JIM:RandomMapExtraGemsHelp",
            Self::Choice(Extra::FairTech) => "JIM:RandomMapExtraTechHelp",
            Self::Choice(Extra::Roads) => "JIM:RandomMapExtraRoadsHelp",
            Self::Choice(Extra::BaseRoom) => "JIM:RandomMapExtraRoomHelp",
            Self::Choice(Extra::SeaAccess) => "JIM:RandomMapExtraSeaHelp",
            Self::Pager => "JIM:RandomMapExtraPageHelp",
        }
    }
}

fn choice_value(extra: Extra, value: u8) -> ExtrasValue {
    const OFF: ExtrasValue = ExtrasValue::Label("JIM:RandomMapExtraOff", "Off");
    const ORIGINAL: ExtrasValue = ExtrasValue::Label("JIM:RandomMapExtraOriginal", "Original");
    match (extra, value) {
        (Extra::OreVariant | Extra::TownVariant | Extra::Mood, 0) => ORIGINAL,
        (Extra::OreVariant | Extra::TownVariant, variant) => ExtrasValue::Number(variant),
        (Extra::Mood, 1) => ExtrasValue::Label("JIM:RandomMapExtraMoodGolden", "Golden Hour"),
        (Extra::Mood, 2) => ExtrasValue::Label("JIM:RandomMapExtraMoodDusk", "Red Dusk"),
        (Extra::Mood, 3) => ExtrasValue::Label("JIM:RandomMapExtraMoodMoon", "Moonlight"),
        (Extra::Mood, 4) => ExtrasValue::Label("JIM:RandomMapExtraMoodOvercast", "Overcast"),
        (Extra::Mood, _) => ExtrasValue::Label("JIM:RandomMapExtraMoodToxic", "Toxic Haze"),
        (_, 0) => OFF,
        (Extra::Ruins, 1) | (Extra::Countryside, 1) => {
            ExtrasValue::Label("JIM:RandomMapExtraSome", "Some")
        }
        (Extra::Ruins, _) => ExtrasValue::Label("JIM:RandomMapExtraHeavy", "Heavy"),
        (Extra::Countryside, _) => ExtrasValue::Label("JIM:RandomMapExtraMany", "Many"),
        (Extra::CentreGems, 1) => ExtrasValue::Label("JIM:RandomMapExtraSmall", "Small"),
        (Extra::CentreGems, _) => ExtrasValue::Label("JIM:RandomMapExtraLarge", "Large"),
        (
            Extra::Landmark
            | Extra::Fences
            | Extra::FairTech
            | Extra::Roads
            | Extra::BaseRoom
            | Extra::SeaAccess,
            _,
        ) => ExtrasValue::Label("JIM:RandomMapExtraOn", "On"),
    }
}

impl RandomMapSetupModalState {

    pub fn extras_rows(&self) -> Vec<ExtrasRow> {
        let Some(page) = self.extras_page else {
            return Vec::new();
        };
        if extras_page_count() == 1 {
            return ENTRIES.to_vec();
        }
        let mut rows: Vec<ExtrasRow> = ENTRIES
            .iter()
            .copied()
            .skip(page * ENTRIES_PER_PAGE)
            .take(ENTRIES_PER_PAGE)
            .collect();

        rows.resize(ENTRIES_PER_PAGE, ExtrasRow::Pager);
        rows.push(ExtrasRow::Pager);
        rows
    }

    pub fn extras_row(&self, row: usize) -> Option<ExtrasRow> {
        let rows = self.extras_rows();
        let entry = *rows.get(row)?;
        let filler = entry == ExtrasRow::Pager && row + 1 != rows.len();
        (!filler).then_some(entry)
    }

    pub fn extras_value(&self, row: ExtrasRow) -> ExtrasValue {
        match row {
            ExtrasRow::Action(ExtrasAction::CopyCode) => {
                ExtrasValue::Label("JIM:RandomMapExtraCopy", "Copy")
            }
            ExtrasRow::Action(ExtrasAction::PasteCode) => {
                ExtrasValue::Label("JIM:RandomMapExtraPaste", "Paste")
            }
            ExtrasRow::Action(ExtrasAction::PreviousMap) => {
                ExtrasValue::Label("JIM:RandomMapExtraBack", "Back")
            }
            ExtrasRow::Action(ExtrasAction::SavePreset) => {
                ExtrasValue::Label("JIM:RandomMapExtraSave", "Save")
            }
            ExtrasRow::Choice(extra) => choice_value(extra, self.options.extras.get(extra)),
            ExtrasRow::Pager => {
                ExtrasValue::Page(self.extras_page.unwrap_or(0) + 1, extras_page_count())
            }
        }
    }

    pub fn release_extras_row(&mut self, row: usize) -> Option<ExtrasOutcome> {
        match self.extras_row(row)? {

            ExtrasRow::Action(ExtrasAction::PreviousMap) => {
                self.step_back().then_some(ExtrasOutcome::Regenerate)
            }
            ExtrasRow::Action(action) => Some(ExtrasOutcome::Tool(action)),
            ExtrasRow::Choice(extra) => {
                self.options.extras.cycle(extra);
                self.note_option_edit();
                Some(ExtrasOutcome::Regenerate)
            }
            ExtrasRow::Pager => {
                self.extras_page = self
                    .extras_page
                    .map(|page| (page + 1) % extras_page_count());
                None
            }
        }
    }

    pub fn adopt_share_code(&mut self, code: &str) -> Option<ShareVersion> {
        let (options, made_by) = self.options.from_share_code(code, self.ares)?;
        self.options = options;
        self.pin_advanced_values();
        self.note_option_edit();
        Some(made_by)
    }
}
