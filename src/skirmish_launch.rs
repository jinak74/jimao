use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::rules::personal_rules::PersonalRules;
use crate::rules::skirmish_colors::SkirmishColorMode;
use crate::sim::game_options::{GameOptions, RoomBans};
use crate::sim::rng::SimRng;
use crate::skirmish_modes::SkirmishGameMode;

pub const BATTLE_MODE_ID: i32 = 1;
pub const SKIRMISH_PLAYER_SLOT_COUNT: usize = 8;
pub const SKIRMISH_AI_SLOT_COUNT: usize = SKIRMISH_PLAYER_SLOT_COUNT - 1;

pub const NETWORK_PLAYER_SLOT_COUNT: usize = 30;

pub const SKIRMISH_MAX_SLOT_COUNT: usize = 120;

pub const SKIRMISH_NEUTRAL_HOUSE_COUNT: usize = 2;

pub const SKIRMISH_RESERVED_HOUSE_COUNT: usize = 6;

pub const SKIRMISH_HOUSE_SLOT_COUNT: usize = 128;
const _: () = assert!(
    SKIRMISH_MAX_SLOT_COUNT + SKIRMISH_NEUTRAL_HOUSE_COUNT + SKIRMISH_RESERVED_HOUSE_COUNT
        == SKIRMISH_HOUSE_SLOT_COUNT
);
const _: () = assert!(SKIRMISH_HOUSE_SLOT_COUNT == i8::MAX as usize + 1);
const _: () = assert!(SKIRMISH_HOUSE_SLOT_COUNT == u128::BITS as usize);

pub const HOUSE_COLOR_COUNT: usize = crate::rules::skirmish_colors::RETAIL_COLOR_COUNT;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreFillHumanHouse {
    pub priority: i32,
    pub source_order: u8,
    pub observer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreFillAiHouseSlot {
    pub slot_index: u8,
    pub valid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum PreFillFixedHouse {
    Neutral,
    Special,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreFillHouseRoster {
    human_nodes: Vec<PreFillHumanHouse>,
    ai_slots: Vec<PreFillAiHouseSlot>,
    fixed_tail: [PreFillFixedHouse; 2],
}

impl PreFillHouseRoster {
    pub fn new(
        mut human_nodes: Vec<PreFillHumanHouse>,
        mut ai_slots: Vec<PreFillAiHouseSlot>,
    ) -> Self {

        human_nodes.sort_by_key(|node| (node.priority, node.source_order));
        ai_slots.sort_by_key(|slot| slot.slot_index);
        Self {
            human_nodes,
            ai_slots,
            fixed_tail: [PreFillFixedHouse::Neutral, PreFillFixedHouse::Special],
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_compact_skirmish(active_ai_count: usize) -> Self {
        let ai_slots = (0..SKIRMISH_PLAYER_SLOT_COUNT)
            .map(|slot_index| PreFillAiHouseSlot {
                slot_index: slot_index as u8,
                valid: slot_index > 0 && slot_index <= active_ai_count,
            })
            .collect();
        Self::new(
            vec![PreFillHumanHouse {
                priority: 0,
                source_order: 0,
                observer: false,
            }],
            ai_slots,
        )
    }

    pub fn human_nodes(&self) -> &[PreFillHumanHouse] {
        &self.human_nodes
    }

    pub fn ai_slots(&self) -> &[PreFillAiHouseSlot] {
        &self.ai_slots
    }

    pub fn fixed_tail(&self) -> &[PreFillFixedHouse; 2] {
        &self.fixed_tail
    }

    pub fn created_house_count(&self) -> usize {
        self.human_nodes.len()
            + self.ai_slots.iter().filter(|slot| slot.valid).count()
            + self.fixed_tail.len()
    }

    pub fn nonobserver_house_count(&self) -> usize {
        self.nonobserver_human_count() + self.ai_slots.iter().filter(|slot| slot.valid).count()
    }

    pub(crate) fn required_start_count(&self, declared_ai: i32) -> usize {
        (self.nonobserver_human_count() as i32)
            .wrapping_add(declared_ai)
            .max(0) as usize
    }

    pub fn nonobserver_human_count(&self) -> usize {
        self.human_nodes
            .iter()
            .filter(|node| !node.observer)
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "SkirmishLaunchModeInput")]
pub struct SkirmishLaunchMode {
    pub class: crate::skirmish_modes::MpModeClass,
    pub id: i32,
    pub ui_name_key: String,
    pub tooltip_key: String,
    pub override_file: String,
    pub map_filter: String,
    pub random_maps_allowed: bool,
    pub allies_allowed: bool,
    pub must_ally: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkirmishLaunchModeInput {
    #[serde(default)]
    class: Option<crate::skirmish_modes::MpModeClass>,
    id: i32,
    ui_name_key: String,
    tooltip_key: String,
    override_file: String,
    map_filter: String,
    random_maps_allowed: bool,
    allies_allowed: bool,
    must_ally: bool,
}

impl TryFrom<SkirmishLaunchModeInput> for SkirmishLaunchMode {
    type Error = String;
    fn try_from(input: SkirmishLaunchModeInput) -> Result<Self, Self::Error> {

        let class = input
            .class
            .or_else(|| {
                Self::stock(input.id)
                    .filter(|stock| {
                        stock
                            .override_file
                            .eq_ignore_ascii_case(&input.override_file)
                    })
                    .map(|stock| stock.class)
            })
            .ok_or_else(|| "legacy custom launch mode requires an explicit class".to_owned())?;
        Ok(Self {
            class,
            id: input.id,
            ui_name_key: input.ui_name_key,
            tooltip_key: input.tooltip_key,
            override_file: input.override_file,
            map_filter: input.map_filter,
            random_maps_allowed: input.random_maps_allowed,
            allies_allowed: input.allies_allowed,
            must_ally: input.must_ally,
        })
    }
}

impl SkirmishLaunchMode {
    pub fn from_game_mode(mode: &SkirmishGameMode) -> Self {
        Self {
            class: mode.class,
            id: mode.id,
            ui_name_key: mode.ui_name_key.clone(),
            tooltip_key: mode.tooltip_key.clone(),
            override_file: mode.override_file.clone(),
            map_filter: mode.map_filter.clone(),
            random_maps_allowed: mode.random_maps_allowed,
            allies_allowed: mode.allies_allowed,
            must_ally: mode.must_ally,
        }
    }

    pub fn stock(id: i32) -> Option<Self> {
        use crate::skirmish_modes::MpModeClass::{
            Battle, Cooperative, FreeForAll, ManBattle, Unholy,
        };
        #[rustfmt::skip]
        let (class, name, override_file, map_filter, random_maps, allies, must_ally) = match id {
            1 => (Battle, "Battle", "MPBattleMD.ini", "standard", true, true, false),
            2 => (FreeForAll, "FreeForAll", "MPFreeForAllMD.ini", "standard", true, false, false),
            3 => (Cooperative, "Cooperative", "MPCoopMD.ini", "cooperative", false, false, false),
            4 => (Unholy, "UnholyAlliance", "MPUnholyMD.ini", "standard", false, true, false),
            5 => (ManBattle, "Megawealth", "MPMWMD.ini", "megawealth", false, true, false),
            6 => (ManBattle, "Duel", "MPDuelMD.ini", "duel", false, true, false),
            7 => (ManBattle, "MeatGrind", "MPMeatMD.ini", "meatgrind", false, true, false),
            8 => (ManBattle, "NavalWar", "MPNavalMD.ini", "navalwar", false, true, false),
            9 => (Battle, "TeamGame", "MPTeamMD.ini", "teamgame", false, true, true),
            _ => return None,
        };
        Some(Self {
            class,
            id,
            ui_name_key: format!("GUI:{name}"),
            tooltip_key: format!("STT:Mode{name}"),
            override_file: override_file.to_owned(),
            map_filter: map_filter.to_owned(),
            random_maps_allowed: random_maps,
            allies_allowed: allies,
            must_ally,
        })
    }

    pub fn matching_stock(&self) -> Option<Self> {
        Self::stock(self.id).filter(|stock| {
            self.ui_name_key.eq_ignore_ascii_case(&stock.ui_name_key)
                && self.tooltip_key.eq_ignore_ascii_case(&stock.tooltip_key)
                && self
                    .override_file
                    .eq_ignore_ascii_case(&stock.override_file)
                && self.map_filter.eq_ignore_ascii_case(&stock.map_filter)
                && self.random_maps_allowed == stock.random_maps_allowed
                && self.allies_allowed == stock.allies_allowed
                && self.must_ally == stock.must_ally
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "LaunchCountryInput", into = "u16")]
pub struct LaunchCountry(crate::rules::ruleset::CountryIdx);

#[derive(Deserialize)]
#[serde(untagged)]
enum LaunchCountryInput {
    Index(u16),
    Legacy(String),
}

impl TryFrom<LaunchCountryInput> for LaunchCountry {
    type Error = String;
    fn try_from(input: LaunchCountryInput) -> Result<Self, Self::Error> {
        match input {
            LaunchCountryInput::Index(index) => Ok(Self(crate::rules::ruleset::CountryIdx(index))),
            LaunchCountryInput::Legacy(name) => {
                let names = [
                    "America",
                    "Korea",
                    "France",
                    "Germany",
                    "GreatBritain",
                    "Libya",
                    "Iraq",
                    "Cuba",
                    "Russia",
                    "Yuri",
                ];
                names
                    .iter()
                    .position(|candidate| *candidate == name)
                    .map(|index| Self::from_country_index(index as u32))
                    .ok_or_else(|| format!("unknown legacy launch country {name}"))
            }
        }
    }
}

impl Default for LaunchCountry {
    fn default() -> Self {
        Self::America
    }
}

impl From<LaunchCountry> for u16 {
    fn from(country: LaunchCountry) -> Self {
        country.raw_index()
    }
}

#[expect(
    non_upper_case_globals,
    reason = "preserve existing named launch constants and legacy profiles"
)]
impl LaunchCountry {
    pub const America: Self = Self(crate::rules::ruleset::CountryIdx(0));
    pub const Korea: Self = Self(crate::rules::ruleset::CountryIdx(1));
    pub const France: Self = Self(crate::rules::ruleset::CountryIdx(2));
    pub const Germany: Self = Self(crate::rules::ruleset::CountryIdx(3));
    pub const GreatBritain: Self = Self(crate::rules::ruleset::CountryIdx(4));
    pub const Libya: Self = Self(crate::rules::ruleset::CountryIdx(5));
    pub const Iraq: Self = Self(crate::rules::ruleset::CountryIdx(6));
    pub const Cuba: Self = Self(crate::rules::ruleset::CountryIdx(7));
    pub const Russia: Self = Self(crate::rules::ruleset::CountryIdx(8));
    pub const Yuri: Self = Self(crate::rules::ruleset::CountryIdx(9));

    pub const ALL: [Self; 10] = [
        Self::America,
        Self::Korea,
        Self::France,
        Self::Germany,
        Self::GreatBritain,
        Self::Libya,
        Self::Iraq,
        Self::Cuba,
        Self::Russia,
        Self::Yuri,
    ];

    pub const fn index(self) -> crate::rules::ruleset::CountryIdx {
        self.0
    }
    pub const fn raw_index(self) -> u16 {
        self.0.0
    }

    pub fn draw_stock(rng: &mut SimRng) -> Self {

        let last = if crate::util::ra2_launch::enabled() {
            Self::Russia
        } else {
            Self::Yuri
        };
        Self::from_country_index(rng.next_range_u32_inclusive(0, u32::from(last.raw_index())))
    }

    pub fn from_country_index(index: u32) -> Self {
        Self(crate::rules::ruleset::CountryIdx(
            u16::try_from(index).expect("Country index exceeds canonical registry identity space"),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum LaunchStartPosition {

    Auto,

    Position(u8),
}

impl LaunchStartPosition {

    pub const fn shell_value(self) -> i32 {
        match self {
            Self::Auto => -2,
            Self::Position(index) => index as i32,
        }
    }

    pub fn from_shell_value(value: i32) -> Option<Self> {
        match value {
            -2 | -1 => Some(Self::Auto),
            _ => u8::try_from(value)
                .ok()
                .filter(|&index| usize::from(index) < SKIRMISH_MAX_SLOT_COUNT)
                .map(Self::Position),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum LaunchTeam {
    None,
    Team(u8),
}

impl LaunchTeam {

    pub fn from_shell_value(value: i32) -> Option<Self> {
        match value {
            -2 | -1 => Some(Self::None),
            _ => u8::try_from(value).ok().map(Self::Team),
        }
    }

    pub const fn shell_value(self) -> i32 {
        match self {
            Self::None => -2,
            Self::Team(index) => index as i32,
        }
    }
}

const fn pick_shell_value(random: bool, index: i32) -> i32 {
    if random { -2 } else { index }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[derive(Default)]
pub enum AiDifficulty {
    #[default]
    Easy,
    Normal,
    Hard,
}

impl AiDifficulty {
    pub const fn as_i32(self) -> i32 {
        match self {
            Self::Hard => 0,
            Self::Normal => 1,
            Self::Easy => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkirmishLaunchOptions {
    pub starting_credits: i32,
    pub unit_count: i32,
    pub tech_level: i32,
    pub game_speed: i32,

    pub default_ai_difficulty: i32,
    pub short_game: bool,
    pub bases: bool,
    pub bridges_destroyable: bool,
    pub super_weapons: bool,
    pub build_off_ally: bool,
    pub crates: bool,
    pub mcv_redeploy: bool,
    pub fog_of_war: bool,
    pub shroud: bool,
    pub tiberium_grows: bool,
    pub multi_engineer: bool,
    pub harvester_truce: bool,

    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_harvester_auto_attack: bool,
    pub ally_change_allowed: bool,

    #[serde(default, skip_serializing_if = "RoomBans::is_empty")]
    pub bans: RoomBans,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teams: Option<u8>,

    #[serde(default, skip_serializing)]
    pub auto_balance: bool,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<String>,

    #[serde(default, skip_serializing_if = "HostRules::is_empty")]
    pub host_rules: HostRules,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostRules {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terrain_deformation: bool,

    #[serde(default, skip_serializing_if = "is_zero")]
    pub superweapon_limit: u8,

    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub building_production_queue: bool,

    #[serde(rename = "personal_rules", default, skip_serializing)]
    pub retired_personal_rules: Option<String>,
}

impl HostRules {
    pub fn is_empty(&self) -> bool {
        !self.terrain_deformation
            && self.superweapon_limit == 0
            && !self.building_production_queue
    }

    pub fn from_own(own: &PersonalRules) -> Self {
        Self {
            terrain_deformation: own.terrain_deformation(),
            superweapon_limit: own.superweapon_limit(),
            building_production_queue: own.building_production_queue(),
            retired_personal_rules: None,
        }
    }

    pub fn personal_rules(&self) -> Result<PersonalRules, String> {
        if self.retired_personal_rules.is_some() {
            return Err("the host shares JIMRULES.INI, which this version no longer plays".into());
        }
        let mut rules = PersonalRules::default();
        rules.set_terrain_deformation(self.terrain_deformation);
        rules.set_superweapon_limit(i32::from(self.superweapon_limit));
        rules.set_building_production_queue(self.building_production_queue);
        Ok(rules)
    }
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}


pub const ROOM_TEAMS: std::ops::RangeInclusive<u8> = 2..=15;

pub const NATIVE_TEAMS: u8 = 4;

pub const SKIRMISH_TEAMS: u8 = 15;

impl Default for SkirmishLaunchOptions {
    fn default() -> Self {
        let defaults = GameOptions::default();
        Self {
            starting_credits: defaults.starting_credits,
            unit_count: defaults.unit_count,
            tech_level: defaults.tech_level,
            game_speed: defaults.game_speed,
            default_ai_difficulty: defaults.ai_difficulty,
            short_game: defaults.short_game,
            bases: defaults.bases,
            bridges_destroyable: defaults.bridges_destroyable,
            super_weapons: defaults.super_weapons,
            build_off_ally: defaults.build_off_ally,
            crates: defaults.crates,
            mcv_redeploy: defaults.mcv_redeploy,
            fog_of_war: defaults.fog_of_war,
            shroud: defaults.shroud,
            tiberium_grows: defaults.tiberium_grows,
            multi_engineer: defaults.multi_engineer,
            harvester_truce: defaults.harvester_truce,
            no_harvester_auto_attack: defaults.no_harvester_auto_attack,
            ally_change_allowed: defaults.ally_change_allowed,
            bans: RoomBans::default(),
            teams: None,
            auto_balance: false,
            queue: Vec::new(),
            host_rules: Default::default(),
        }
    }
}

impl SkirmishLaunchOptions {

    pub fn from_game_options(options: &GameOptions) -> Self {
        Self {
            starting_credits: options.starting_credits,
            unit_count: options.unit_count,
            tech_level: options.tech_level,
            game_speed: options.game_speed,
            default_ai_difficulty: options.ai_difficulty,
            short_game: options.short_game,
            bases: options.bases,
            bridges_destroyable: options.bridges_destroyable,
            super_weapons: options.super_weapons,
            build_off_ally: options.build_off_ally,
            crates: options.crates,
            mcv_redeploy: options.mcv_redeploy,
            fog_of_war: options.fog_of_war,
            shroud: options.shroud,
            tiberium_grows: options.tiberium_grows,
            multi_engineer: options.multi_engineer,
            harvester_truce: options.harvester_truce,
            no_harvester_auto_attack: options.no_harvester_auto_attack,
            ally_change_allowed: options.ally_change_allowed,
            bans: options.bans,
            teams: None,
            auto_balance: false,
            queue: Vec::new(),
            host_rules: Default::default(),
        }
    }

    pub fn to_game_options(&self, ai_players: i32) -> GameOptions {
        GameOptions {
            short_game: self.short_game,
            bases: self.bases,
            bridges_destroyable: self.bridges_destroyable,
            super_weapons: self.super_weapons,
            build_off_ally: self.build_off_ally,
            crates: self.crates,
            mcv_redeploy: self.mcv_redeploy,
            fog_of_war: self.fog_of_war,
            shroud: self.shroud,
            tiberium_grows: self.tiberium_grows,
            multi_engineer: self.multi_engineer,
            harvester_truce: self.harvester_truce,
            no_harvester_auto_attack: self.no_harvester_auto_attack,
            ally_change_allowed: self.ally_change_allowed,
            bans: self.bans,
            starting_credits: self.starting_credits,
            unit_count: self.unit_count,
            tech_level: self.tech_level,
            game_speed: self.game_speed,
            ai_difficulty: self.default_ai_difficulty,
            ai_players,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomOptions {
    pub bridges_destroyable: bool,
    pub ally_change_allowed: bool,
    pub bans: RoomBans,
    pub teams: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionOptions {
    pub tech_level: i32,
    pub bases: bool,
    pub fog_of_war: bool,
    pub multi_engineer: bool,
    pub harvester_truce: bool,

    pub no_harvester_auto_attack: bool,
}

pub fn click_short_game(short_game: &mut bool, bases: &mut bool) {
    *short_game = !*short_game;
    if *short_game {
        *bases = true;
    }
}

pub fn click_bases(bases: &mut bool, short_game: &mut bool) {
    *bases = !*bases;
    if !*bases {
        *short_game = false;
    }
}

impl Default for SessionOptions {
    fn default() -> Self {
        SkirmishLaunchOptions::default().session_options()
    }
}

impl SkirmishLaunchOptions {
    pub fn room_options(&self) -> RoomOptions {
        RoomOptions {
            bridges_destroyable: self.bridges_destroyable,
            ally_change_allowed: self.ally_change_allowed,
            bans: self.bans,
            teams: self.teams,
        }
    }

    pub fn set_room_options(&mut self, room: RoomOptions) {
        self.bridges_destroyable = room.bridges_destroyable;
        self.ally_change_allowed = room.ally_change_allowed;
        self.bans = room.bans;
        self.teams = room.teams;
    }

    pub fn session_options(&self) -> SessionOptions {
        SessionOptions {
            tech_level: self.tech_level,
            bases: self.bases,
            fog_of_war: self.fog_of_war,
            multi_engineer: self.multi_engineer,
            harvester_truce: self.harvester_truce,
            no_harvester_auto_attack: self.no_harvester_auto_attack,
        }
    }

    pub fn set_session_options(&mut self, session: SessionOptions) {
        self.tech_level = session.tech_level;
        self.bases = session.bases;
        self.fog_of_war = session.fog_of_war;
        self.multi_engineer = session.multi_engineer;
        self.harvester_truce = session.harvester_truce;
        self.no_harvester_auto_attack = session.no_harvester_auto_attack;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkirmishLocalSlot {
    pub country: LaunchCountry,

    pub country_random: bool,
    pub color_index: u8,

    pub color_random: bool,
    pub start_position: LaunchStartPosition,
    pub team: LaunchTeam,
}

impl SkirmishLocalSlot {

    pub const fn country_shell_value(&self, observer: bool) -> i32 {
        if observer {
            -3
        } else {
            pick_shell_value(self.country_random, self.country.raw_index() as i32)
        }
    }

    pub const fn color_shell_value(&self) -> i32 {
        pick_shell_value(self.color_random, self.color_index as i32)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkirmishAiSlot {

    #[serde(default = "legacy_raw_ai_slot")]
    pub raw_slot_index: u8,
    pub country: LaunchCountry,

    pub country_random: bool,
    pub color_index: u8,

    pub color_random: bool,
    pub start_position: LaunchStartPosition,
    pub team: LaunchTeam,
    pub difficulty: AiDifficulty,
}

impl SkirmishAiSlot {

    pub const fn country_shell_value(&self) -> i32 {
        pick_shell_value(self.country_random, self.country.raw_index() as i32)
    }

    pub const fn color_shell_value(&self) -> i32 {
        pick_shell_value(self.color_random, self.color_index as i32)
    }
}

fn legacy_raw_ai_slot() -> u8 {
    u8::MAX
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum LaunchHumanRole {
    Observer,
    Player { group: i32 },
}

impl Default for LaunchHumanRole {
    fn default() -> Self {
        Self::Player { group: 0 }
    }
}
impl LaunchHumanRole {
    pub const fn from_native(value: i32) -> Self {
        if value == -1 {
            Self::Observer
        } else {
            Self::Player { group: value }
        }
    }
    pub const fn native_value(self) -> i32 {
        match self {
            Self::Observer => -1,
            Self::Player { group } => group,
        }
    }
    pub const fn from_observer(observer: bool) -> Self {
        if observer {
            Self::Observer
        } else {
            Self::Player { group: 0 }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "SkirmishHumanSlotInput")]
pub struct SkirmishHumanSlot {

    pub raw_slot_index: Option<u8>,
    pub name: String,
    pub slot: SkirmishLocalSlot,
    pub role: LaunchHumanRole,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkirmishHumanSlotInput {
    #[serde(default = "legacy_human_row")]
    raw_slot_index: Option<u8>,
    name: String,
    slot: SkirmishLocalSlot,
    #[serde(default)]
    role: Option<LaunchHumanRole>,
    #[serde(default)]
    observer: Option<bool>,
}
fn legacy_human_row() -> Option<u8> {
    Some(u8::MAX)
}

impl TryFrom<SkirmishHumanSlotInput> for SkirmishHumanSlot {
    type Error = String;
    fn try_from(input: SkirmishHumanSlotInput) -> Result<Self, Self::Error> {
        let role = match (input.role, input.observer) {
            (Some(role), None) => role,
            (None, Some(observer)) => LaunchHumanRole::from_observer(observer),
            (None, None) => LaunchHumanRole::default(),
            (Some(_), Some(_)) => {
                return Err("human role and legacy observer cannot both be supplied".into());
            }
        };
        if matches!(role, LaunchHumanRole::Player { group: -1 }) {
            return Err("native role-1 must use Observer".into());
        }
        Ok(Self {
            raw_slot_index: input.raw_slot_index,
            name: input.name,
            slot: input.slot,
            role,
        })
    }
}
impl SkirmishHumanSlot {

    pub(crate) fn house_source_order(&self, source_index: usize) -> u8 {
        self.raw_slot_index.unwrap_or(source_index as u8)
    }

    pub const fn is_observer(&self) -> bool {
        matches!(self.role, LaunchHumanRole::Observer)
    }
    pub fn set_observer(&mut self, observer: bool) {
        if observer {
            self.role = LaunchHumanRole::Observer;
        } else if self.is_observer() {
            self.role = LaunchHumanRole::default();
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "SkirmishLaunchSessionInput")]
pub struct SkirmishLaunchSession {
    pub mode: SkirmishLaunchMode,
    pub selected_map_file: Option<String>,

    pub humans: Vec<SkirmishHumanSlot>,
    pub local_player_index: usize,

    pub ai_player_count: i32,
    pub opponents: Vec<SkirmishAiSlot>,

    recorded_house_roster: Option<Box<RecordedHouseRoster>>,
    pub options: SkirmishLaunchOptions,

}

#[derive(Debug, Clone)]
struct RecordedHouseRoster {
    constructor: PreFillHouseRoster,

    rows_at_decode: PreFillHouseRoster,
}

#[derive(Serialize, PartialEq, Eq)]
#[serde(rename = "SkirmishLaunchSession")]
struct LaunchSessionView<'a> {
    mode: &'a SkirmishLaunchMode,
    selected_map_file: Option<&'a str>,
    humans: &'a [SkirmishHumanSlot],
    local_player_index: usize,
    ai_player_count: i32,
    opponents: &'a [SkirmishAiSlot],
    pre_fill_house_roster: Cow<'a, PreFillHouseRoster>,
    options: &'a SkirmishLaunchOptions,
}


pub fn computer_house_name(index: usize) -> String {
    format!("Computer{}", index + 1)
}

impl Serialize for SkirmishLaunchSession {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.view().serialize(serializer)
    }
}

impl PartialEq for SkirmishLaunchSession {
    fn eq(&self, other: &Self) -> bool {
        self.view() == other.view()
    }
}

impl Eq for SkirmishLaunchSession {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkirmishLaunchSessionInput {
    mode: SkirmishLaunchMode,
    selected_map_file: Option<String>,
    #[serde(default)]
    humans: Option<Vec<SkirmishHumanSlot>>,
    #[serde(default)]
    local_player_index: usize,
    #[serde(default)]
    player_name: Option<String>,
    #[serde(default)]
    local: Option<SkirmishLocalSlot>,
    #[serde(default)]
    ai_player_count: Option<i32>,
    opponents: Vec<SkirmishAiSlot>,
    pre_fill_house_roster: PreFillHouseRoster,
    options: SkirmishLaunchOptions,
}

impl TryFrom<SkirmishLaunchSessionInput> for SkirmishLaunchSession {
    type Error = String;

    fn try_from(input: SkirmishLaunchSessionInput) -> Result<Self, Self::Error> {
        let mut humans = match (input.humans, input.player_name, input.local) {
            (Some(humans), None, None) => humans,
            (None, Some(name), Some(slot)) if input.local_player_index == 0 => {
                vec![SkirmishHumanSlot {
                    raw_slot_index: Some(0),
                    name,
                    slot,
                    role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
                }]
            }
            _ => {
                return Err(
                    "launch requires humans or the legacy player_name/local pair, never both"
                        .into(),
                );
            }
        };
        if input.local_player_index >= humans.len() {
            return Err("launch local_player_index is outside the human roster".into());
        }
        for (index, human) in humans.iter_mut().enumerate() {
            if human.raw_slot_index == Some(u8::MAX) {
                human.raw_slot_index = Some(index as u8);
            }
        }
        let mut opponents = input.opponents;
        for (index, opponent) in opponents.iter_mut().enumerate() {
            if opponent.raw_slot_index == u8::MAX {
                opponent.raw_slot_index = (index + 1) as u8;
            }
        }
        opponents.sort_by_key(|opponent| opponent.raw_slot_index);
        if opponents
            .iter()
            .any(|opponent| opponent.raw_slot_index >= SKIRMISH_MAX_SLOT_COUNT as u8)
            || opponents
                .windows(2)
                .any(|pair| pair[0].raw_slot_index == pair[1].raw_slot_index)
        {
            return Err(
                "launch AI raw slot indices must be distinct and inside the Skirmish rows".into(),
            );
        }
        let mut session = Self::from_rows(
            input.mode,
            input.selected_map_file,
            humans,
            input.local_player_index,
            opponents,
            input.options,
        );
        if let Some(declared_ai) = input.ai_player_count {
            session.ai_player_count = declared_ai;
        }
        session.retain_recorded_house_roster(input.pre_fill_house_roster);
        Ok(session)
    }
}

pub struct ShellRandomAssignmentState {
    resolved: SkirmishLaunchSession,
    used_colors: Vec<u8>,

    colors: SkirmishColorMode,
}

impl ShellRandomAssignmentState {
    pub fn new(session: &SkirmishLaunchSession, colors: SkirmishColorMode) -> Self {
        let mut used_colors = Vec::new();
        used_colors.extend(
            session
                .humans
                .iter()
                .filter(|human| !human.is_observer() && !human.slot.color_random)
                .map(|human| human.slot.color_index),
        );
        for opponent in &session.opponents {
            if !opponent.color_random {
                used_colors.push(opponent.color_index);
            }
        }
        let mut resolved = session.clone();
        resolved
            .opponents
            .sort_by_key(|opponent| opponent.raw_slot_index);
        Self {
            resolved,
            used_colors,
            colors,
        }
    }

    pub fn resolve_local_country<E>(
        &mut self,
        rng: &mut SimRng,
        draw_country: &mut impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<(), E> {
        self.resolve_human_country(self.resolved.local_player_index, rng, draw_country)
    }

    fn resolve_human_country<E>(
        &mut self,
        index: usize,
        rng: &mut SimRng,
        draw_country: &mut impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<(), E> {
        let slot = &mut self.resolved.humans[index].slot;
        if slot.country_random {
            slot.country = draw_country(RandomCountryRole::Human, rng)?;
            slot.country_random = false;
        }
        Ok(())
    }

    pub fn pack_ai_assignments(&mut self, opponents: &[SkirmishAiSlot]) {
        debug_assert!(self.resolved.opponents.is_empty());
        self.resolved.ai_player_count = opponents.len() as i32;
        self.resolved.opponents = opponents.to_vec();
        self.resolved
            .opponents
            .sort_by_key(|opponent| opponent.raw_slot_index);
        self.used_colors.extend(
            opponents
                .iter()
                .filter(|opponent| !opponent.color_random)
                .map(|opponent| opponent.color_index),
        );
    }

    pub fn resolve_local_color(&mut self, rng: &mut SimRng) {
        self.resolve_human_color(self.resolved.local_player_index, rng);
    }

    fn resolve_human_color(&mut self, index: usize, rng: &mut SimRng) {
        let slot = &mut self.resolved.humans[index].slot;
        if slot.color_random {
            let color = draw_collision_free_color(rng, &self.used_colors, self.colors);
            slot.color_index = color;
            slot.color_random = false;
            self.used_colors.push(color);
        }
    }

    pub fn resolve_humans<E>(
        &mut self,
        rng: &mut SimRng,
        draw_country: &mut impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<(), E> {
        for index in 0..self.resolved.humans.len() {
            let human = &mut self.resolved.humans[index];
            if human.is_observer() {
                human.slot.country = LaunchCountry::America;
                human.slot.country_random = false;
                human.slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
                human.slot.color_random = false;
                continue;
            }
            self.resolve_human_country(index, rng, draw_country)?;
            self.resolve_human_color(index, rng);
        }
        Ok(())
    }

    pub fn resolve_ai<E>(
        &mut self,
        rng: &mut SimRng,
        draw_country: &mut impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<(), E> {
        for (index, opponent) in self.resolved.opponents.iter_mut().enumerate() {
            if opponent.country_random {
                opponent.country = draw_country(RandomCountryRole::Ai { index }, rng)?;
                opponent.country_random = false;
            }
            if opponent.color_random {
                let color = draw_collision_free_color(rng, &self.used_colors, self.colors);
                opponent.color_index = color;
                opponent.color_random = false;
                self.used_colors.push(color);
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> SkirmishLaunchSession {
        self.resolved.use_live_house_rows();
        self.resolved
    }
}

impl SkirmishLaunchSession {

    pub fn from_rows(
        mode: SkirmishLaunchMode,
        selected_map_file: Option<String>,
        humans: Vec<SkirmishHumanSlot>,
        local_player_index: usize,
        opponents: Vec<SkirmishAiSlot>,
        options: SkirmishLaunchOptions,
    ) -> Self {
        Self {
            mode,
            selected_map_file,
            humans,
            local_player_index,
            ai_player_count: opponents.len() as i32,
            opponents,
            recorded_house_roster: None,
            options,
        }
    }

    pub fn seats_computers(&self) -> bool {
        self.ai_player_count > 0
            || !self.opponents.is_empty()
            || self.mode.class == crate::skirmish_modes::MpModeClass::Cooperative
    }

    fn view(&self) -> LaunchSessionView<'_> {
        LaunchSessionView {
            mode: &self.mode,
            selected_map_file: self.selected_map_file.as_deref(),
            humans: &self.humans,
            local_player_index: self.local_player_index,
            ai_player_count: self.ai_player_count,
            opponents: &self.opponents,
            pre_fill_house_roster: self.pre_fill_house_roster(),
            options: &self.options,
        }
    }

    pub(crate) fn retain_recorded_house_roster(&mut self, constructor: PreFillHouseRoster) {
        let rows_at_decode = self.roster_from_rows();
        self.recorded_house_roster = (constructor != rows_at_decode).then(|| {
            Box::new(RecordedHouseRoster {
                constructor,
                rows_at_decode,
            })
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_recorded_house_roster_for_test(&mut self, roster: PreFillHouseRoster) {
        self.retain_recorded_house_roster(roster);
    }

    pub fn use_live_house_rows(&mut self) {
        self.recorded_house_roster = None;
    }

    pub fn pre_fill_house_roster(&self) -> Cow<'_, PreFillHouseRoster> {
        let current = self.roster_from_rows();
        if let Some(recorded) = &self.recorded_house_roster
            && recorded.rows_at_decode == current
        {
            return Cow::Borrowed(&recorded.constructor);
        }
        Cow::Owned(current)
    }

    pub fn all_allied(&self) -> bool {
        let playing: Vec<_> = self
            .humans_with_house_leaders()
            .filter(|(_, human, _)| human.raw_slot_index.is_some() && !human.is_observer())
            .map(|(_, human, leader)| (human.raw_slot_index, self.humans[leader].slot.team))
            .collect();
        if playing.is_empty() {
            let team = self.opponents.first().map(|ai| ai.team);
            return matches!(team, Some(LaunchTeam::Team(_)))
                && self.opponents.iter().all(|ai| Some(ai.team) == team)
                && !self.mode.class.policy().permits_all_allied;
        }
        let Some(&(_, LaunchTeam::Team(team))) = playing.iter().find(|(row, _)| *row == Some(0))
        else {
            return false;
        };
        let same_humans = playing
            .iter()
            .all(|(_, house_team)| *house_team == LaunchTeam::Team(team));
        let same_ai = self
            .opponents
            .iter()
            .all(|ai| ai.team == LaunchTeam::Team(team));
        same_humans && same_ai && !self.mode.class.policy().permits_all_allied
    }

    pub fn free_for_all_source_roles(&self) -> Vec<(usize, LaunchHumanRole)> {
        self.humans
            .iter()
            .enumerate()
            .filter(|(_, human)| !human.is_observer())
            .map(|(source, _)| {
                (
                    source,
                    LaunchHumanRole::Player {
                        group: source as i32,
                    },
                )
            })
            .collect()
    }

    pub fn humans_with_house_leaders(
        &self,
    ) -> impl Iterator<Item = (usize, &SkirmishHumanSlot, usize)> {
        let mut leaders = [None; 256];
        for (index, human) in self.humans.iter().enumerate() {
            if let Some(start) = self.shared_start(human) {
                let entry = &mut leaders[usize::from(start)];
                let rank = (human.house_source_order(index), index);
                if entry.is_none_or(|leader| rank < leader) {
                    *entry = Some(rank);
                }
            }
        }
        self.humans.iter().enumerate().map(move |(index, human)| {
            let leader = self
                .shared_start(human)
                .and_then(|start| leaders[usize::from(start)])
                .map_or(index, |(_, leader)| leader);
            (index, human, leader)
        })
    }

    fn shared_start(&self, human: &SkirmishHumanSlot) -> Option<u8> {
        if self.mode.class.policy().shared_start_positions
            && human.raw_slot_index.is_some()
            && !human.is_observer()
            && let LaunchStartPosition::Position(start) = human.slot.start_position
        {
            Some(start)
        } else {
            None
        }
    }

    pub fn shares_start(&self, human: &SkirmishHumanSlot) -> bool {
        self.shared_start(human).is_some()
    }

    pub fn shares_bases(&self) -> bool {
        self.options.teams.is_some() && self.mode.class.policy().shared_start_positions
    }

    pub fn required_start_count(&self) -> usize {
        self.pre_fill_house_roster()
            .required_start_count(self.ai_player_count)
    }

    fn roster_from_rows(&self) -> PreFillHouseRoster {
        let humans = self
            .humans_with_house_leaders()
            .filter(|(index, _, leader)| index == leader)
            .map(|(index, human, _)| PreFillHumanHouse {
                priority: i32::from(human.slot.color_index),
                source_order: human.house_source_order(index),
                observer: human.is_observer(),
            })
            .collect();
        let ai_rows = self
            .opponents
            .iter()
            .map(|ai| usize::from(ai.raw_slot_index) + 1)
            .max()
            .unwrap_or(0)
            .max(SKIRMISH_PLAYER_SLOT_COUNT);
        let mut ai: Vec<_> = (0..ai_rows)
            .map(|index| PreFillAiHouseSlot {
                slot_index: index as u8,
                valid: false,
            })
            .collect();
        for opponent in &self.opponents {
            ai[usize::from(opponent.raw_slot_index)].valid = true;
        }
        PreFillHouseRoster::new(humans, ai)
    }

    pub fn house_roster_is_consistent(&self) -> bool {
        self.recorded_house_roster
            .as_ref()
            .is_none_or(|recorded| self.roster_from_rows() != recorded.rows_at_decode)
    }

    pub fn local_player(&self) -> &SkirmishHumanSlot {
        &self.humans[self.local_player_index]
    }

    pub fn local_player_mut(&mut self) -> &mut SkirmishHumanSlot {
        &mut self.humans[self.local_player_index]
    }

    pub fn local_slot(&self) -> &SkirmishLocalSlot {
        &self.local_player().slot
    }

    pub fn local_slot_mut(&mut self) -> &mut SkirmishLocalSlot {
        &mut self.local_player_mut().slot
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resolve_shell_random_assignments(&self, rng: &mut SimRng) -> Self {
        self.resolve_shell_random_assignments_with(rng, |_, rng| LaunchCountry::draw_stock(rng))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resolve_shell_random_assignments_with(
        &self,
        rng: &mut SimRng,
        mut draw_country: impl FnMut(RandomCountryRole, &mut SimRng) -> LaunchCountry,
    ) -> Self {
        match self.try_resolve_shell_random_assignments_with(rng, |role, rng| {
            Ok::<_, std::convert::Infallible>(draw_country(role, rng))
        }) {
            Ok(resolved) => resolved,
            Err(never) => match never {},
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn try_resolve_shell_random_assignments_with<E>(
        &self,
        rng: &mut SimRng,
        mut draw_country: impl FnMut(RandomCountryRole, &mut SimRng) -> Result<LaunchCountry, E>,
    ) -> Result<Self, E> {
        let mut state = ShellRandomAssignmentState::new(self, SkirmishColorMode::VANILLA);

        state.resolve_humans(rng, &mut draw_country)?;

        state.resolve_ai(rng, &mut draw_country)?;

        Ok(state.finish())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RandomCountryRole {
    Human,
    Ai { index: usize },
}

fn draw_collision_free_color(rng: &mut SimRng, used: &[u8], colors: SkirmishColorMode) -> u8 {
    if (0..HOUSE_COLOR_COUNT as u8).all(|color| used.contains(&color)) {
        let holders = |color: u8| used.iter().filter(|&&held| held == color).count();
        let listed: Vec<u8> = colors.lobby_priorities().collect();
        let fewest = listed
            .iter()
            .map(|&color| holders(color))
            .min()
            .expect("a lobby lists YR's eight colours");
        let available: Vec<u8> = listed
            .into_iter()
            .filter(|&color| holders(color) == fewest)
            .collect();
        return available[rng.next_range_u32_inclusive(0, available.len() as u32 - 1) as usize];
    }
    loop {
        let color = rng.next_range_u32_inclusive(0, 7) as u8;
        if !used.contains(&color) {
            return color;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchValidationError {
    NoSelectedMap,
    NoSelectedMode {
        mode_id: i32,
    },
    NoEnabledOpponent,
    MapCapacityExceeded {
        capacity: i32,
        requested_players: usize,
    },
    SameExplicitTeam {
        team: u8,
    },
    InvalidColorIndex {
        slot: usize,
        color_index: usize,
    },
    InvalidStartPosition {
        slot: usize,
        position: u8,
    },
}

#[cfg(all(test, tests_scenario))]
mod tests {
    use super::*;

    #[test]
    fn a_room_shares_its_hosts_switches_and_refuses_a_retired_file() {
        use crate::rules::personal_rules::PersonalRules;
        let mut own = PersonalRules::default();
        own.set_terrain_deformation(true);
        let played = HostRules::from_own(&own).personal_rules().unwrap();
        assert_eq!(played.compatibility_crc(), own.compatibility_crc());
        let options = serde_json::to_value(SkirmishLaunchOptions::default()).unwrap();
        assert!(options.get("host_rules").is_none());
        let older: HostRules = serde_json::from_value(serde_json::json!({
            "terrain_deformation": true,
            "personal_rules": "W0UxXQpDb3N0PTc1Cg==",
        }))
        .unwrap();
        assert!(older.personal_rules().is_err());
        assert_eq!(
            serde_json::to_value(&older).unwrap(),
            serde_json::json!({"terrain_deformation": true})
        );
    }

    #[test]
    fn an_older_hosts_balance_automatically_parses_and_is_never_sent() {
        let mut older = serde_json::to_value(SkirmishLaunchOptions::default()).unwrap();
        older["teams"] = serde_json::json!(2);
        older["auto_balance"] = serde_json::json!(true);
        let read: SkirmishLaunchOptions = serde_json::from_value(older.clone()).unwrap();
        older.as_object_mut().unwrap().remove("auto_balance");
        assert_eq!(serde_json::to_value(&read).unwrap(), older);
    }

    #[test]
    fn a_room_carries_its_hosts_superweapon_limit_as_a_number() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_superweapon_limit(7);
        let shared = HostRules::from_own(&own);
        assert_eq!(
            serde_json::to_value(&shared).unwrap(),
            serde_json::json!({"superweapon_limit": 7})
        );
        assert_eq!(shared.personal_rules().unwrap().superweapon_limit(), 7);
        let past_the_end = HostRules {
            superweapon_limit: 200,
            ..HostRules::default()
        };
        let played = past_the_end.personal_rules().unwrap();
        assert_eq!(
            played.superweapon_limit(),
            crate::rules::personal_rules::SUPERWEAPON_LIMIT_MAX
        );
    }

    #[test]
    fn a_room_carries_its_hosts_building_queue() {
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_building_production_queue(true);
        let shared = HostRules::from_own(&own);
        assert_eq!(
            serde_json::to_value(&shared).unwrap(),
            serde_json::json!({"building_production_queue": true})
        );
        let played = shared.personal_rules().unwrap();
        assert!(played.building_production_queue());
        assert_eq!(played.compatibility_crc(), own.compatibility_crc());
        let older: HostRules =
            serde_json::from_value(serde_json::json!({"terrain_deformation": true})).unwrap();
        assert!(!older.personal_rules().unwrap().building_production_queue());
    }

    #[test]
    fn a_match_seats_computers_by_its_rows_its_declared_count_or_its_mode() {
        let mut session = random_test_session();
        assert!(session.seats_computers());
        session.opponents.clear();
        assert!(session.seats_computers());
        session.ai_player_count = 0;
        assert!(!session.seats_computers());
        session.mode.class = crate::skirmish_modes::MpModeClass::Cooperative;
        assert!(session.seats_computers());
    }

    #[test]
    fn declared_ai_count_survives_partial_mode_effect_independently_of_constructed_rows() {
        let mut session = random_test_session();
        session.ai_player_count = 5;
        assert_eq!(session.required_start_count(), 6);
        assert_eq!(session.pre_fill_house_roster().created_house_count(), 5);
        assert!(session.house_roster_is_consistent());
        let restored: SkirmishLaunchSession =
            serde_json::from_value(serde_json::to_value(&session).unwrap()).unwrap();
        assert_eq!(restored.ai_player_count, 5);
        assert_eq!(restored.opponents.len(), 2);
    }

    #[test]
    fn catalog_mode_class_survives_custom_filename_and_legacy_unknown_mode_is_rejected() {
        let mut mode = random_test_session().mode;
        mode.class = crate::skirmish_modes::MpModeClass::Cooperative;
        mode.id = 77;
        mode.override_file = "custom.ini".into();
        let mut value = serde_json::to_value(&mode).unwrap();
        assert_eq!(
            serde_json::from_value::<SkirmishLaunchMode>(value.clone()).unwrap(),
            mode
        );
        value.as_object_mut().unwrap().remove("class");
        assert!(serde_json::from_value::<SkirmishLaunchMode>(value).is_err());
    }

    #[test]
    fn recorded_house_roster_survives_a_viewpoint_change_and_follows_an_ai_row_edit() {
        let mut input = serde_json::to_value(crate::headless_scenario::battle_session(
            "recorded.map",
            &[(LaunchCountry::Russia, AiDifficulty::Normal)],
        ))
        .unwrap();
        let mut observer = input["humans"][0].clone();
        observer["raw_slot_index"] = 2.into();
        observer["role"] = "Observer".into();
        input["humans"].as_array_mut().unwrap().push(observer);
        let recorded = input["pre_fill_house_roster"].clone();
        let mut launch: SkirmishLaunchSession = serde_json::from_value(input).unwrap();
        launch.selected_map_file = Some("elsewhere/recorded.map".into());
        launch.local_player_index = 1;
        assert_eq!(
            serde_json::to_value(&launch).unwrap()["pre_fill_house_roster"],
            recorded
        );
        assert!(!launch.house_roster_is_consistent());

        launch.opponents[0].raw_slot_index = 8;
        let emitted = serde_json::to_value(&launch).unwrap();
        let roster = &emitted["pre_fill_house_roster"];
        assert_eq!(roster["ai_slots"][8]["valid"], true);
        assert_eq!(roster["human_nodes"].as_array().unwrap().len(), 2);
        assert_eq!(
            serde_json::from_value::<SkirmishLaunchSession>(emitted).unwrap(),
            launch
        );
    }

    #[test]
    fn country_identity_retains_allocated_indices_and_reads_legacy_names() {
        let custom = LaunchCountry::from_country_index(14);
        assert_eq!(custom.raw_index(), 14);
        assert_eq!(serde_json::to_value(custom).unwrap(), serde_json::json!(14));
        assert_eq!(serde_json::from_str::<LaunchCountry>("14").unwrap(), custom);
        assert_eq!(
            serde_json::from_str::<LaunchCountry>("\"Yuri\"").unwrap(),
            LaunchCountry::Yuri
        );
        assert!(serde_json::from_str::<LaunchCountry>("65536").is_err());
    }

    #[test]
    fn from_game_options_carries_non_widget_fields_to_the_match() {

        let parsed = GameOptions {
            tech_level: 3,
            bases: false,
            shroud: false,
            tiberium_grows: false,
            harvester_truce: true,
            multi_engineer: true,
            bridges_destroyable: false,
            ally_change_allowed: false,
            fog_of_war: true,
            ai_difficulty: 2,
            ..Default::default()
        };

        let base = SkirmishLaunchOptions::from_game_options(&parsed);
        let launched = base.to_game_options(2);

        assert_eq!(launched.tech_level, 3);
        assert!(!launched.bases);
        assert!(!launched.shroud);
        assert!(!launched.tiberium_grows);
        assert!(launched.harvester_truce);
        assert!(launched.multi_engineer);
        assert!(!launched.bridges_destroyable);
        assert!(!launched.ally_change_allowed);
        assert!(launched.fog_of_war);

        assert_eq!(launched.ai_players, 2);
        assert_eq!(launched.ai_difficulty, 2);
    }

    #[test]
    fn pre_fill_roster_orders_signed_humans_and_raw_ai_slots() {
        let roster = PreFillHouseRoster::new(
            vec![
                PreFillHumanHouse {
                    priority: 4,
                    source_order: 2,
                    observer: false,
                },
                PreFillHumanHouse {
                    priority: -1,
                    source_order: 1,
                    observer: true,
                },
                PreFillHumanHouse {
                    priority: -1,
                    source_order: 0,
                    observer: false,
                },
            ],
            vec![
                PreFillAiHouseSlot {
                    slot_index: 6,
                    valid: true,
                },
                PreFillAiHouseSlot {
                    slot_index: 1,
                    valid: false,
                },
                PreFillAiHouseSlot {
                    slot_index: 3,
                    valid: true,
                },
            ],
        );

        assert_eq!(
            roster
                .human_nodes()
                .iter()
                .map(|node| (node.priority, node.source_order))
                .collect::<Vec<_>>(),
            vec![(-1, 0), (-1, 1), (4, 2)]
        );
        assert_eq!(
            roster
                .ai_slots()
                .iter()
                .map(|slot| (slot.slot_index, slot.valid))
                .collect::<Vec<_>>(),
            vec![(1, false), (3, true), (6, true)]
        );
        assert_eq!(roster.nonobserver_human_count(), 2);
        assert_eq!(roster.nonobserver_house_count(), 4);
        assert_eq!(roster.created_house_count(), 7);
    }

    fn random_test_session() -> SkirmishLaunchSession {
        SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode {
                class: crate::skirmish_modes::MpModeClass::Battle,
                id: 1,
                ui_name_key: "GUI:Battle".to_string(),
                tooltip_key: "STT:ModeBattle".to_string(),
                override_file: "MPBattleMD.ini".to_string(),
                map_filter: "standard".to_string(),
                random_maps_allowed: true,
                allies_allowed: true,
                must_ally: false,
            },
            Some("test.mmx".to_string()),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: "Player".to_string(),
                slot: SkirmishLocalSlot {
                    country: LaunchCountry::America,
                    country_random: true,
                    color_index: 0,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                },
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
            }],
            0,
            vec![
                SkirmishAiSlot {
                    raw_slot_index: 1,
                    country: LaunchCountry::Russia,
                    country_random: true,
                    color_index: 1,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Easy,
                },
                SkirmishAiSlot {
                    raw_slot_index: 2,
                    country: LaunchCountry::Cuba,
                    country_random: false,
                    color_index: 2,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Easy,
                },
            ],
            SkirmishLaunchOptions::default(),
        )
    }

    #[test]
    fn legacy_observer_input_converts_to_role_without_a_second_observer_authority() {
        let mut value = serde_json::to_value(&random_test_session().humans[0]).unwrap();
        value.as_object_mut().unwrap().remove("role");
        value["observer"] = serde_json::json!(true);
        let observer: SkirmishHumanSlot = serde_json::from_value(value.clone()).unwrap();
        assert!(observer.is_observer());
        assert_eq!(observer.role.native_value(), -1);
        let serialized = serde_json::to_value(&observer).unwrap();
        assert!(serialized.get("observer").is_none());
        value["role"] = serde_json::json!({"Player":{"group":2}});
        assert!(serde_json::from_value::<SkirmishHumanSlot>(value.clone()).is_err());
        value.as_object_mut().unwrap().remove("observer");
        let mut player: SkirmishHumanSlot = serde_json::from_value(value).unwrap();
        player.set_observer(false);
        assert_eq!(player.role.native_value(), 2);
        player.set_observer(true);
        player.set_observer(false);
        assert_eq!(player.role.native_value(), 0);
    }

    #[test]
    fn stock_random_ai_draws_only_from_the_active_edition() {
        let mut session = random_test_session();
        session.humans[0].slot.country_random = false;
        session.opponents.truncate(1);
        let resolve_country = |ra2| {
            crate::util::ra2_launch::set_override(ra2);
            let resolved = session.resolve_shell_random_assignments(&mut SimRng::new(5));
            crate::util::ra2_launch::clear_override();
            assert_eq!(resolved.opponents.len(), 1);
            assert!(!resolved.opponents[0].country_random);
            resolved.opponents[0].country
        };

        assert_eq!(resolve_country(true), LaunchCountry::Libya);
        assert_eq!(resolve_country(false), LaunchCountry::Yuri);
    }

    #[test]
    fn shell_random_assignments_are_deterministic_for_a_seed() {
        let session = random_test_session();
        let mut rng_a = SimRng::new(0xC0FFEE);
        let mut rng_b = SimRng::new(0xC0FFEE);

        let first = session.resolve_shell_random_assignments(&mut rng_a);
        let second = session.resolve_shell_random_assignments(&mut rng_b);

        assert_eq!(first, second, "same seed must yield the same assignment");
        assert!(!first.local_slot().country_random);
        assert!(!first.opponents[0].country_random);
    }

    #[test]
    fn shell_random_assignments_only_draw_for_random_slots_in_order() {
        let session = random_test_session();

        let mut rng = SimRng::new(7);
        let resolved = session.resolve_shell_random_assignments(&mut rng);

        let mut expected_rng = SimRng::new(7);
        let expected_local =
            LaunchCountry::from_country_index(expected_rng.next_range_u32_inclusive(0, 9));
        let expected_ai0 =
            LaunchCountry::from_country_index(expected_rng.next_range_u32_inclusive(0, 9));

        assert_eq!(resolved.local_slot().country, expected_local);
        assert_eq!(resolved.opponents[0].country, expected_ai0);

        assert_eq!(resolved.opponents[1].country, LaunchCountry::Cuba);
        assert!(!resolved.opponents[1].country_random);
        assert_eq!(rng.state(), expected_rng.state());
    }

    fn thirty_random_colour_humans() -> SkirmishLaunchSession {
        let mut session = random_test_session();
        let template = session.local_player().clone();
        session.humans = (0..30)
            .map(|row| {
                let mut human = template.clone();
                human.name = format!("Player{row}");
                human.raw_slot_index = Some(row);
                human.slot.color_random = true;
                human.slot.country_random = false;
                human
            })
            .collect();
        session.opponents.clear();
        session.ai_player_count = 0;
        session
    }

    #[test]
    fn thirty_random_colours_keep_the_native_eight_then_take_each_extra_once() {
        let session = thirty_random_colour_humans();
        let colors = SkirmishColorMode::with_extra_entries(&(21..43).collect::<Vec<u8>>());
        let mut state = ShellRandomAssignmentState::new(&session, colors);
        state
            .resolve_humans(&mut SimRng::new(42), &mut |_, _| {
                Ok::<_, std::convert::Infallible>(LaunchCountry::America)
            })
            .unwrap();
        let held: Vec<u8> = state
            .finish()
            .humans
            .iter()
            .map(|human| human.slot.color_index)
            .collect();

        let native = session.resolve_shell_random_assignments(&mut SimRng::new(42));
        let native: Vec<u8> = native.humans[..8]
            .iter()
            .map(|human| human.slot.color_index)
            .collect();
        assert_eq!(held[..8], native[..]);
        let mut first_eight = native;
        first_eight.sort_unstable();
        assert_eq!(first_eight, [0, 1, 2, 3, 4, 5, 6, 7]);

        let mut extras = held[8..].to_vec();
        extras.sort_unstable();
        assert_eq!(extras, (9..=30).collect::<Vec<u8>>());
    }

    #[test]
    fn thirty_random_human_colours_terminate_with_balanced_deterministic_reuse() {
        let session = thirty_random_colour_humans();
        let a = session.resolve_shell_random_assignments(&mut SimRng::new(42));
        let b = session.resolve_shell_random_assignments(&mut SimRng::new(42));
        assert_eq!(a, b);
        let counts: [usize; 8] = std::array::from_fn(|color| {
            a.humans
                .iter()
                .filter(|human| usize::from(human.slot.color_index) == color)
                .count()
        });
        assert!(counts.iter().all(|count| (3..=4).contains(count)));
        assert!(a.humans.iter().all(|human| !human.slot.color_random));
        assert!(a.house_roster_is_consistent());
    }

    #[test]
    fn shell_random_assignments_leave_concrete_session_untouched() {
        let mut session = random_test_session();
        session.local_slot_mut().country_random = false;
        session.opponents[0].country_random = false;

        let before = SimRng::new(42).state();
        let mut rng = SimRng::new(42);
        let resolved = session.resolve_shell_random_assignments(&mut rng);

        assert_eq!(resolved, session, "no random slots means no change");
        assert_eq!(rng.state(), before, "no random slots means no draws");
    }

    #[test]
    fn shell_random_assignments_draw_country_then_color_humans_then_ai() {

        let mut session = random_test_session();
        session.local_slot_mut().color_random = true;
        session.opponents[0].color_random = true;
        assert!(!session.opponents[1].color_random);

        let mut rng = SimRng::new(7);
        let resolved = session.resolve_shell_random_assignments(&mut rng);

        let mut expected_rng = SimRng::new(7);
        let mut used: Vec<u8> = vec![session.opponents[1].color_index];
        let exp_local_country =
            LaunchCountry::from_country_index(expected_rng.next_range_u32_inclusive(0, 9));
        let exp_local_color =
            draw_collision_free_color(&mut expected_rng, &used, SkirmishColorMode::VANILLA);
        used.push(exp_local_color);
        let exp_ai0_country =
            LaunchCountry::from_country_index(expected_rng.next_range_u32_inclusive(0, 9));
        let exp_ai0_color =
            draw_collision_free_color(&mut expected_rng, &used, SkirmishColorMode::VANILLA);

        assert_eq!(resolved.local_slot().country, exp_local_country);
        assert_eq!(resolved.local_slot().color_index, exp_local_color);
        assert_eq!(resolved.opponents[0].country, exp_ai0_country);
        assert_eq!(resolved.opponents[0].color_index, exp_ai0_color);
        assert_eq!(
            resolved.opponents[1].color_index, 2,
            "concrete AI color untouched"
        );
        assert!(!resolved.local_slot().color_random && !resolved.opponents[0].color_random);

        assert_eq!(rng.state(), expected_rng.state());
    }

    #[test]
    fn shell_random_assignments_color_collision_forces_redraw() {

        let seed = 12345;
        let first_color = {
            let mut r = SimRng::new(seed);
            r.next_range_u32_inclusive(0, 7) as u8
        };

        let mut session = random_test_session();
        session.local_slot_mut().country_random = false;
        session.local_slot_mut().color_random = false;
        session.local_slot_mut().color_index = first_color;
        session.opponents.truncate(1);
        session.opponents[0].country_random = false;
        session.opponents[0].color_random = true;

        let mut rng = SimRng::new(seed);
        let resolved = session.resolve_shell_random_assignments(&mut rng);

        assert_ne!(
            resolved.opponents[0].color_index, first_color,
            "assigned color must avoid the occupied one"
        );

        let mut one_draw = SimRng::new(seed);
        one_draw.next_range_u32_inclusive(0, 7);
        assert_ne!(
            rng.state(),
            one_draw.state(),
            "a color collision must cost an extra draw"
        );
    }

    #[test]
    fn fallible_country_authority_stops_before_later_assignment_draws() {
        let mut session = random_test_session();
        session.local_slot_mut().color_random = true;
        session.opponents[0].color_random = true;
        let seed = 0x4567;
        let mut rng = SimRng::new(seed);
        let mut roles = Vec::new();

        let result = session.try_resolve_shell_random_assignments_with(
            &mut rng,
            |role, _| -> Result<LaunchCountry, &'static str> {
                roles.push(role);
                match role {
                    RandomCountryRole::Human => Ok(LaunchCountry::America),
                    RandomCountryRole::Ai { .. } => Err("invalid Cooperative country list"),
                }
            },
        );

        assert_eq!(result, Err("invalid Cooperative country list"));
        assert_eq!(
            roles,
            vec![RandomCountryRole::Human, RandomCountryRole::Ai { index: 0 }]
        );
        let mut expected_rng = SimRng::new(seed);
        let _ = draw_collision_free_color(&mut expected_rng, &[1, 2], SkirmishColorMode::VANILLA);
        assert_eq!(rng.state(), expected_rng.state());
    }

    #[test]
    fn shares_start_follows_mode_policy_shared_start_positions() {
        let mut session = random_test_session();
        session.local_slot_mut().start_position = LaunchStartPosition::Position(2);
        let battle_human = session.humans[0].clone();

        assert!(session.shares_start(&battle_human));
        session.mode.class = crate::skirmish_modes::MpModeClass::Cooperative;
        assert!(!session.shares_start(&battle_human));
    }
}
