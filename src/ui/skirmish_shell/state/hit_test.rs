use crate::skirmish_launch::LaunchCountry;

use super::super::layout::{
    ChooseMapModalButton, RandomMapSetupControl, SkirmishCheckboxId, SkirmishTrackbarId,
};
use super::{
    ChooseMapHoverTarget, OwnerDrawButton, SkirmishAiRowType, SkirmishComboId, SkirmishComboItem,
    SkirmishCountryChoice, SkirmishHoverTarget,
};

pub(crate) fn status_help_key_for_hover_with_catalog<'a>(
    target: SkirmishHoverTarget,
    catalog: Option<&'a super::CountryMenuCatalog>,
) -> Option<&'a str> {
    if let SkirmishHoverTarget::ComboItem {
        id: SkirmishComboId::Side(_),
        item: SkirmishComboItem::Country(country),
    } = target
    {
        if let Some(key) = catalog.and_then(|catalog| catalog.status_key_for_choice(country)) {
            return Some(key);
        }
    }
    status_help_key_for_hover(target)
}

pub fn status_help_key_for_hover(target: SkirmishHoverTarget) -> Option<&'static str> {
    match target {
        SkirmishHoverTarget::StatusHelp0x695 => None,
        SkirmishHoverTarget::PlayerName0x6a0 => Some("STT:SkirmishEditPlayer"),
        SkirmishHoverTarget::MapPreview0x468 => Some("STT:SkirmishMapThumbnail"),
        SkirmishHoverTarget::OwnerDrawButton(OwnerDrawButton::StartGame0x617) => {
            Some("STT:SkirmishButtonStartGame")
        }
        SkirmishHoverTarget::OwnerDrawButton(OwnerDrawButton::ChooseMap0x5aa) => {
            Some("STT:SkirmishButtonChooseMap")
        }
        SkirmishHoverTarget::OwnerDrawButton(OwnerDrawButton::GameOptions) => {
            Some(crate::ui::skirmish_shell::game_options::GAME_OPTIONS_HELP)
        }
        SkirmishHoverTarget::OwnerDrawButton(OwnerDrawButton::Setups) => Some("JIM:SetupsHelp"),
        SkirmishHoverTarget::OwnerDrawButton(OwnerDrawButton::SwitchLayout) => {
            Some("JIM:SwitchLayoutHelp")
        }
        SkirmishHoverTarget::GameOptions(control) => control.status_help_key(),
        SkirmishHoverTarget::OwnerDrawButton(OwnerDrawButton::Back0x5c0) => {
            Some("STT:SkirmishButtonBack")
        }
        SkirmishHoverTarget::Checkbox(SkirmishCheckboxId::ShortGame0x54e) => {
            Some("STT:SkirmishCBoxShortGame")
        }
        SkirmishHoverTarget::Checkbox(SkirmishCheckboxId::McvRepacks0x693) => {
            Some("STT:SkirmishCBoxRedeploys")
        }
        SkirmishHoverTarget::Checkbox(SkirmishCheckboxId::CratesAppear0x696) => {
            Some("STT:SkirmishCBoxCrates")
        }
        SkirmishHoverTarget::Checkbox(SkirmishCheckboxId::SuperWeapons0x69a) => {
            Some("STT:SkirmishCBoxSWAllowed")
        }
        SkirmishHoverTarget::Checkbox(SkirmishCheckboxId::BuildOffAlly0x69d) => {
            Some("STT:SkirmishCBoxBuildOffAlly")
        }
        SkirmishHoverTarget::Trackbar(SkirmishTrackbarId::GameSpeed0x529) => {
            Some("STT:SkirmishSliderSpeed")
        }
        SkirmishHoverTarget::Trackbar(SkirmishTrackbarId::Credits0x511) => {
            Some("STT:SkirmishSliderCredits")
        }
        SkirmishHoverTarget::Trackbar(SkirmishTrackbarId::UnitCount0x50c) => {
            Some("STT:SkirmishSliderUnit")
        }
        SkirmishHoverTarget::FlagPicture => Some("STT:SkirmishPictureFlag"),
        SkirmishHoverTarget::GameTypeLabel0x6ec => Some("STT:SkirmishLabelGameType"),
        SkirmishHoverTarget::ScenarioLabel0x5a8 => Some("STT:SkirmishLabelScenario"),
        SkirmishHoverTarget::ComboFace(id) => status_help_key_for_combo(id),
        SkirmishHoverTarget::ComboItem {
            id: SkirmishComboId::AiType(_),
            item: SkirmishComboItem::AiType(row_type),
        } => status_help_key_for_ai_row_type(row_type),
        SkirmishHoverTarget::ComboItem {
            id: id @ SkirmishComboId::Side(_),
            item: SkirmishComboItem::Country(country),
        } => status_help_key_for_side_item(country).or_else(|| status_help_key_for_combo(id)),
        SkirmishHoverTarget::ComboItem {
            id: id @ SkirmishComboId::Color(_),
            item,
        } => status_help_key_for_color_item(item).or_else(|| status_help_key_for_combo(id)),
        SkirmishHoverTarget::ComboItem { id, .. } => status_help_key_for_combo(id),
    }
}

pub fn status_help_key_for_choose_map_hover(target: ChooseMapHoverTarget) -> Option<&'static str> {
    match target {
        ChooseMapHoverTarget::StatusHelp0x695 => None,
        ChooseMapHoverTarget::ModeList0x6eb | ChooseMapHoverTarget::ModeListRow0x6eb { .. } => {
            Some("STT:ScenarioListGameType")
        }
        ChooseMapHoverTarget::MapList0x553 => Some("STT:ScenarioListMaps"),
        ChooseMapHoverTarget::Preview0x468 => Some("STT:ScenarioMapThumbnail"),
        ChooseMapHoverTarget::Button(ChooseMapModalButton::UseMap0x6c5) => {
            Some("STT:ScenarioButtonUseMap")
        }
        ChooseMapHoverTarget::Button(ChooseMapModalButton::CreateRandomMap0x583) => {
            Some("STT:ScenarioButtonRandom")
        }
        ChooseMapHoverTarget::Button(ChooseMapModalButton::Cancel0x5c0) => {
            Some("STT:ScenarioButtonCancel")
        }

        ChooseMapHoverTarget::Button(ChooseMapModalButton::Favorite) => None,
    }
}

pub fn status_help_key_for_random_map_setup(control: RandomMapSetupControl) -> &'static str {
    use RandomMapSetupControl as C;
    match control {
        C::MapType0x405 => "JIM:RandomMapTerrainHelp",
        C::Time0x3ea => "JIM:RandomMapTimeHelp",
        C::Theater0x407 => "JIM:RandomMapClimateHelp",
        C::Size0x406 => "JIM:RandomMapSizeHelp",
        C::Resources0x408 => "JIM:RandomMapResourcesHelp",
        C::Players0x3eb => "JIM:RandomMapPlayersHelp",
        C::Randomize0x621 => "JIM:RandomMapRandomizeHelp",
        C::Generate0x620 => "JIM:RandomMapGenerateHelp",
        C::Ok0x6c5 => "JIM:RandomMapUseHelp",
        C::Load0x6c2 => "JIM:RandomMapLoadHelp",
        C::Save0x6c3 => "JIM:RandomMapSaveHelp",
        C::Delete0x6c4 => "JIM:RandomMapDeleteHelp",
        C::Cancel0x5c0 => "JIM:RandomMapCancelHelp",
        C::AdvancedToggle => "JIM:RandomMapAdvancedHelp",
        C::AdvancedScrollbar => "JIM:RandomMapScrollHelp",
        C::ExportMap => "JIM:RandomMapExportHelp",
        C::FairStartsToggle => "JIM:RandomMapFairStartsHelp",
        C::PresetCycle => "JIM:RandomMapPresetHelp",

        C::ExtrasRow(_) => "JIM:RandomMapExtrasHelp",
        C::Advanced(super::super::layout::AdvancedField::PlateauSize) => {
            "JIM:RandomMapPlateauSizeHelp"
        }
        C::Advanced(super::super::layout::AdvancedField::TechBuildings) => {
            "JIM:RandomMapTechBuildingsHelp"
        }
        C::Advanced(super::super::layout::AdvancedField::Derelicts) => {
            "JIM:RandomMapDerelictsHelp"
        }
        C::Advanced(super::super::layout::AdvancedField::Damage) => "JIM:RandomMapDamageHelp",
        C::Advanced(super::super::layout::AdvancedField::Civilians) => {
            "JIM:RandomMapCiviliansHelp"
        }
        C::Advanced(super::super::layout::AdvancedField::Animals) => "JIM:RandomMapAnimalsHelp",
        C::Advanced(super::super::layout::AdvancedField::Wild) => "JIM:RandomMapWildHelp",
        C::Advanced(_) => "JIM:RandomMapAdvancedSliderHelp",

        C::UrbanAreas5000 => "JIM:RandomMapUrbanAreasHelp",
    }
}

fn status_help_key_for_combo(id: SkirmishComboId) -> Option<&'static str> {
    match id {
        SkirmishComboId::AiType(_) => Some("STT:SkirmishComboAIPlayer"),
        SkirmishComboId::Side(_) => Some("STT:SkirmishComboCountry"),
        SkirmishComboId::Color(_) => Some("STT:SkirmishComboColor"),
        SkirmishComboId::Start(_) => Some("STT:HostComboStart"),
        SkirmishComboId::Team(_) => Some("STT:HostComboTeam"),
        SkirmishComboId::TeamMenu => Some("JIM:QuickTeamSetupHelp"),
        SkirmishComboId::SeatMenu => Some("JIM:BulkSeatActionsHelp"),
    }
}

fn status_help_key_for_ai_row_type(row_type: SkirmishAiRowType) -> Option<&'static str> {
    match row_type {
        SkirmishAiRowType::None => Some("STT:PlayerNone"),
        SkirmishAiRowType::Easy => Some("STT:PlayerDumbAI"),
        SkirmishAiRowType::Normal => Some("STT:PlayerSmartAI"),
        SkirmishAiRowType::Hard => Some("STT:PlayerGeniusAI"),
    }
}

fn status_help_key_for_side_item(country: SkirmishCountryChoice) -> Option<&'static str> {
    match country {
        SkirmishCountryChoice::Random => Some("STT:PlayerSideRandom"),
        SkirmishCountryChoice::Country(country) => match country {
            LaunchCountry::America => Some("STT:PlayerSideAmerica"),
            LaunchCountry::Korea => Some("STT:PlayerSideKorea"),
            LaunchCountry::France => Some("STT:PlayerSideFrance"),
            LaunchCountry::Germany => Some("STT:PlayerSideGermany"),
            LaunchCountry::GreatBritain => Some("STT:PlayerSideBritain"),
            LaunchCountry::Libya => Some("STT:PlayerSideLibya"),
            LaunchCountry::Iraq => Some("STT:PlayerSideIraq"),
            LaunchCountry::Cuba => Some("STT:PlayerSideCuba"),
            LaunchCountry::Russia => Some("STT:PlayerSideRussia"),
            LaunchCountry::Yuri => Some("STT:PlayerSideYuriCountry"),
            _ => None,
        },
    }
}

fn status_help_key_for_color_item(item: SkirmishComboItem) -> Option<&'static str> {
    match item {
        SkirmishComboItem::ColorSentinel(-2) => Some("STT:PlayerColorRandom"),
        SkirmishComboItem::Color(0) => Some("STT:PlayerColorGold"),
        SkirmishComboItem::Color(1) => Some("STT:PlayerColorRed"),
        SkirmishComboItem::Color(2) => Some("STT:PlayerColorBlue"),
        SkirmishComboItem::Color(3) => Some("STT:PlayerColorGreen"),
        SkirmishComboItem::Color(4) => Some("STT:PlayerColorOrange"),
        SkirmishComboItem::Color(5) => Some("STT:PlayerColorSkyBlue"),
        SkirmishComboItem::Color(6) => Some("STT:PlayerColorPurple"),
        SkirmishComboItem::Color(7) => Some("STT:PlayerColorPink"),
        SkirmishComboItem::Color(8) => Some("STT:PlayerColorObserver"),
        _ => None,
    }
}
