use std::collections::{BTreeMap, BTreeSet};

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::util::native_string::with_ascii_uppercase;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonalityCatalog {
    definitions: Vec<PersonalityDef>,
}

impl PersonalityCatalog {

    pub const STANDARD: &'static str = "Standard";

    pub fn is_empty(&self) -> bool {
        !self
            .definitions
            .iter()
            .any(|definition| !definition.reserved)
    }

    pub fn len(&self) -> usize {
        self.definitions
            .iter()
            .filter(|definition| !definition.reserved)
            .count()
    }

    pub fn get(&self, index: u16) -> Option<&PersonalityDef> {
        self.definitions.get(usize::from(index))
    }

    pub fn candidates_for(&self, country: &str) -> Vec<u16> {
        self.definitions
            .iter()
            .enumerate()
            .filter(|(_index, definition)| !definition.reserved && definition.admits(country))
            .filter_map(|(index, _definition)| u16::try_from(index).ok())
            .collect()
    }

    pub fn index_of_name(&self, name: &str) -> Option<u16> {
        let index = self
            .definitions
            .iter()
            .position(|definition| definition.name.eq_ignore_ascii_case(name))?;
        u16::try_from(index).ok()
    }

    pub fn standard(&self) -> Option<u16> {
        self.index_of_name(Self::STANDARD)
    }

    pub fn draw_for(&self, country: &str, key: u64) -> Option<u16> {
        let candidates = self.candidates_for(country);
        if candidates.is_empty() {
            return None;
        }
        let pick = (fnv1a64(key) % candidates.len() as u64) as usize;
        Some(candidates[pick])
    }

    fn push(&mut self, definition: PersonalityDef) {
        debug_assert!(
            u16::try_from(self.definitions.len()).is_ok(),
            "[AIPersonalities] exceeds u16 identity space"
        );
        self.definitions.push(definition);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalityDef {

    pub name: String,

    pub countries: Option<BTreeSet<String>>,

    pub display_name: Option<String>,

    pub display_desc: Option<String>,

    pub trigger_ratio: i32,

    pub team_delay_percent: u16,

    pub reserved: bool,

    pub deny: BTreeSet<String>,

    pub trigger_weight_percent: BTreeMap<String, u16>,

    pub feedback: Vec<FeedbackEntry>,
}

impl Default for PersonalityDef {
    fn default() -> Self {
        Self {
            name: String::new(),
            countries: None,
            display_name: None,
            display_desc: None,
            trigger_ratio: NATIVE_TRIGGER_RATIO,
            team_delay_percent: NEUTRAL_WEIGHT_PERCENT,
            reserved: false,
            deny: BTreeSet::new(),
            trigger_weight_percent: BTreeMap::new(),
            feedback: Vec::new(),
        }
    }
}

impl PersonalityDef {

    pub fn admits(&self, country: &str) -> bool {
        self.countries.as_ref().is_none_or(|countries| {
            with_ascii_uppercase(country, |key| countries.contains(key))
        })
    }

    pub fn weight_percent(&self, trigger_id: &str) -> Option<u16> {
        with_ascii_uppercase(trigger_id, |key| self.trigger_weight_percent.get(key).copied())
    }

    pub fn denies(&self, trigger_id: &str) -> bool {
        !self.deny.is_empty() && with_ascii_uppercase(trigger_id, |key| self.deny.contains(key))
    }

    pub fn effective_weight(
        &self,
        trigger_id: &str,
        native: i32,
        priority_weight: i32,
    ) -> Option<i32> {
        if self.denies(trigger_id) {
            return None;
        }
        if native == priority_weight {
            return Some(native);
        }
        Some(
            self.weight_percent(trigger_id)
                .map_or(native, |percent| scale_weight(native, percent)),
        )
    }

    pub fn feedback_for(&self, event: FeedbackEvent) -> impl Iterator<Item = &FeedbackEntry> {
        self.feedback
            .iter()
            .filter(move |entry| entry.event == event)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedbackEntry {
    pub event: FeedbackEvent,

    pub video: Option<String>,
    pub audience: FeedbackAudience,

    pub timeout_seconds: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackEvent {

    StartGame,

    InTrouble,

    FirstSeen,

    DefeatedLocalPlayer,

    DefeatedByLocalPlayer,

    Lost,
}

impl FeedbackEvent {
    fn parse(token: &str) -> Option<Self> {
        with_ascii_uppercase(token, |token| match token {
            "STARTGAME" => Some(Self::StartGame),
            "INTROUBLE" => Some(Self::InTrouble),
            "FIRSTSEEN" => Some(Self::FirstSeen),
            "DEFEATEDLOCALPLAYER" => Some(Self::DefeatedLocalPlayer),
            "DEFEATEDBYLOCALPLAYER" => Some(Self::DefeatedByLocalPlayer),
            "LOST" => Some(Self::Lost),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackAudience(u8);

impl FeedbackAudience {
    pub const ALLIES: Self = Self(1);
    pub const ENEMIES: Self = Self(2);
    pub const NEUTRAL: Self = Self(4);
    pub const ALL: Self = Self(7);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl Default for FeedbackAudience {
    fn default() -> Self {
        Self::ALL
    }
}

pub const NEUTRAL_WEIGHT_PERCENT: u16 = 100;

pub const NATIVE_TRIGGER_RATIO: i32 = 100;

pub fn scale_weight(native: i32, percent: u16) -> i32 {
    if percent == NEUTRAL_WEIGHT_PERCENT {
        return native;
    }
    let scaled = i64::from(native) * i64::from(percent) / i64::from(NEUTRAL_WEIGHT_PERCENT);
    i32::try_from(scaled).unwrap_or(if scaled < 0 { i32::MIN } else { i32::MAX })
}

pub fn scale_team_delay(delay: i32, percent: u16) -> i32 {
    if percent == NEUTRAL_WEIGHT_PERCENT {
        return delay;
    }
    let scaled = i64::from(delay) * i64::from(percent) / i64::from(NEUTRAL_WEIGHT_PERCENT);
    i32::try_from(scaled).unwrap_or(i32::MAX).max(1)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommanderFeedbackRules {

    pub enabled: bool,

    pub personalities: bool,

    pub trouble_buildings_lost: i32,

    pub trouble_quiet_seconds: u32,

    pub assign: BTreeMap<String, String>,
}

impl CommanderFeedbackRules {

    pub fn assigned(&self, house: &str) -> Option<&str> {
        with_ascii_uppercase(house, |key| self.assign.get(key).map(String::as_str))
    }
}

impl Default for CommanderFeedbackRules {
    fn default() -> Self {
        Self {
            enabled: true,
            personalities: true,
            trouble_buildings_lost: 1,
            trouble_quiet_seconds: 180,
            assign: BTreeMap::new(),
        }
    }
}

pub(crate) fn parse_commander_feedback(ini: &IniFile) -> CommanderFeedbackRules {
    let section = ini.section_or_empty("CommanderFeedback");
    let buildings = section.read_int("TroubleBuildingsLost", 1);
    let quiet = section.read_int("TroubleQuiet", 180);
    let mut assign = BTreeMap::new();
    const ASSIGN_PREFIX: &str = "Assign.";
    for key in section.keys() {
        let Some(house) = key
            .get(..ASSIGN_PREFIX.len())
            .filter(|prefix| prefix.eq_ignore_ascii_case(ASSIGN_PREFIX))
            .map(|_prefix| &key[ASSIGN_PREFIX.len()..])
        else {
            continue;
        };
        let Some(personality) = section.read_name(key, 256) else {
            continue;
        };
        if house.is_empty() || personality.is_empty() {
            continue;
        }
        assign.insert(house.to_ascii_uppercase(), personality.to_owned());
    }
    CommanderFeedbackRules {
        enabled: section.read_bool("Enabled", true),
        personalities: section.read_bool("Personalities", true),
        trouble_buildings_lost: buildings.max(1),
        trouble_quiet_seconds: u32::try_from(quiet.max(0)).unwrap_or(u32::MAX),
        assign,
    }
}

pub(crate) fn parse_personalities(ini: &IniFile, ids: &[String]) -> PersonalityCatalog {
    let mut catalog = PersonalityCatalog::default();
    for id in ids {
        let Some(section) = ini.section(id) else {
            log::warn!("[AIPersonalities] names {id}, but that section is missing");
            continue;
        };
        catalog.push(parse_personality_def(id, section));
    }

    if catalog
        .index_of_name(PersonalityCatalog::STANDARD)
        .is_none()
    {
        catalog.push(PersonalityDef {
            name: PersonalityCatalog::STANDARD.to_owned(),
            reserved: true,
            ..PersonalityDef::default()
        });
    }
    if !catalog.is_empty() {

        let tilted = catalog
            .definitions
            .iter()
            .filter(|definition| {
                !definition.reserved
                    && (!definition.deny.is_empty()
                        || !definition.trigger_weight_percent.is_empty()
                        || definition.trigger_ratio != NATIVE_TRIGGER_RATIO
                        || definition.team_delay_percent != NEUTRAL_WEIGHT_PERCENT)
            })
            .count();
        let bound = catalog
            .definitions
            .iter()
            .filter(|definition| !definition.reserved && definition.countries.is_some())
            .count();
        log::info!(
            "AIPersonalities: {} loaded ({bound} with Country=, {} any country), \
             {tilted} with strategy entries",
            catalog.len(),
            catalog.len().saturating_sub(bound),
        );
    }
    catalog
}

fn parse_personality_def(id: &str, section: &IniSection) -> PersonalityDef {

    let countries = section.read_name("Country", 1024).and_then(|list| {
        let mut keys = BTreeSet::new();
        for token in list.split([',', ' ']).filter(|token| !token.is_empty()) {
            if token == "*" || token.eq_ignore_ascii_case("all") {
                return None;
            }
            keys.insert(token.to_ascii_uppercase());
        }
        (!keys.is_empty()).then_some(keys)
    });

    if section.read_name("Side", 64).is_some() {
        log::warn!(
            "[{id}] Side= is not supported; it is ignored. Write Country= with the \
             [Countries] keys this personality may be offered to"
        );
    }

    let mut deny = BTreeSet::new();
    if let Some(list) = section.read_name("TriggerDeny", 1024) {
        for token in list.split([',', ' ']).filter(|token| !token.is_empty()) {
            deny.insert(token.to_ascii_uppercase());
        }
    }

    const WEIGHT_PREFIX: &str = "TriggerWeight.";
    let mut trigger_weight_percent = BTreeMap::new();
    for key in section.keys() {
        let Some(trigger_id) = key
            .get(..WEIGHT_PREFIX.len())
            .filter(|prefix| prefix.eq_ignore_ascii_case(WEIGHT_PREFIX))
            .map(|_prefix| &key[WEIGHT_PREFIX.len()..])
        else {
            continue;
        };
        if trigger_id.is_empty() {
            continue;
        }
        let percent = section.read_int(key, i32::from(NEUTRAL_WEIGHT_PERCENT));
        let percent = u16::try_from(percent).unwrap_or_else(|_| {
            log::warn!("[{id}] TriggerWeight.{trigger_id}={percent} is out of range; ignored");
            NEUTRAL_WEIGHT_PERCENT
        });
        trigger_weight_percent.insert(trigger_id.to_ascii_uppercase(), percent);
    }

    let trigger_ratio = section.read_int("TriggerRatio", NATIVE_TRIGGER_RATIO);
    let trigger_ratio = if (0..=NATIVE_TRIGGER_RATIO).contains(&trigger_ratio) {
        trigger_ratio
    } else {
        log::warn!(
            "[{id}] TriggerRatio={trigger_ratio} is outside 0..=100; using {NATIVE_TRIGGER_RATIO}"
        );
        NATIVE_TRIGGER_RATIO
    };

    let team_delay_percent = section.read_int("TeamDelayPercent", 100);
    let team_delay_percent = if (1..=1000).contains(&team_delay_percent) {
        u16::try_from(team_delay_percent).unwrap_or(NEUTRAL_WEIGHT_PERCENT)
    } else {
        log::warn!("[{id}] TeamDelayPercent={team_delay_percent} is outside 1..=1000; using 100");
        NEUTRAL_WEIGHT_PERCENT
    };

    PersonalityDef {
        name: id.to_owned(),
        countries,
        display_name: section.read_name("DisplayName", 256).map(str::to_owned),
        display_desc: section.read_name("DisplayDesc", 1024).map(str::to_owned),
        trigger_ratio,
        team_delay_percent,
        reserved: false,
        deny,
        trigger_weight_percent,
        feedback: parse_feedback_entries(id, section),
    }
}

pub fn personality_for_house(
    catalog: &PersonalityCatalog,
    country: &str,
    requested: Option<&str>,
    seed: usize,
) -> Option<u16> {
    let Some(requested) = requested else {
        return None;
    };
    if ["none", "off", "silent"]
        .iter()
        .any(|token| requested.eq_ignore_ascii_case(token))
    {
        return None;
    }
    match catalog.index_of_name(requested) {
        Some(index) => {
            if catalog.get(index).is_some_and(|definition| definition.admits(country)) {
                return Some(index);
            }

            let candidates = catalog.candidates_for(country);
            let Some(&substitute) = candidates.get(seed % candidates.len().max(1)) else {
                log::warn!(
                    "Commander={requested} does not serve {country}, and no \
                     [AIPersonalities] entry does; the house gets none"
                );
                return None;
            };
            log::warn!(
                "Commander={requested} does not list {country} in Country=; \
                 {} takes the slot instead so the commander speaks its own side",
                catalog
                    .get(substitute)
                    .map_or("another commander", |definition| definition.name.as_str())
            );
            Some(substitute)
        }
        None => {
            log::warn!(
                "Commander={requested} names no [AIPersonalities] entry; the house gets none"
            );
            None
        }
    }
}

fn parse_feedback_entries(id: &str, section: &IniSection) -> Vec<FeedbackEntry> {
    type Slot = (
        Option<FeedbackEvent>,
        Option<String>,
        Option<String>,
        Option<u32>,
    );
    let mut groups: BTreeMap<usize, Slot> = BTreeMap::new();
    for key in section.keys() {
        let Some(rest) = key
            .strip_prefix("Entry")
            .or_else(|| key.strip_prefix("entry"))
        else {
            continue;
        };
        let Some((index, field)) = rest.split_once('.') else {
            continue;
        };
        let Ok(index) = index.parse::<usize>() else {
            continue;
        };
        let slot = groups.entry(index).or_default();
        match field.to_ascii_lowercase().as_str() {
            "key" => {
                let token = section.read_string(key, "", 64);
                match FeedbackEvent::parse(&token) {
                    Some(event) => slot.0 = Some(event),
                    None if !token.is_empty() => {
                        log::warn!(
                            "[{id}] Entry{index}.Key={token} is not a skirmish feedback event"
                        )
                    }
                    None => {}
                }
            }
            "video" => slot.1 = section.read_name(key, 64).map(str::to_owned),
            "to" => slot.2 = section.read_name(key, 256).map(str::to_owned),
            "timeout" => {
                let seconds = section.read_int(key, -1);
                slot.3 = u32::try_from(seconds).ok();
            }
            _ => {}
        }
    }
    groups
        .into_iter()
        .filter_map(|(_index, (event, video, audience, timeout))| {
            let event = event?;
            Some(FeedbackEntry {
                event,
                video,
                audience: audience.as_deref().map(parse_audience).unwrap_or_default(),
                timeout_seconds: timeout,
            })
        })
        .collect()
}

fn parse_audience(list: &str) -> FeedbackAudience {
    let mut audience = FeedbackAudience(0);
    for token in list.split([',', ' ']).filter(|token| !token.is_empty()) {
        let bit = with_ascii_uppercase(token, |folded| match folded {
            "ALLIES" => Some(FeedbackAudience::ALLIES),
            "ENEMIES" => Some(FeedbackAudience::ENEMIES),
            "NEUTRAL" => Some(FeedbackAudience::NEUTRAL),
            _ => {
                log::warn!("Entry.To={token} is not ALLIES, ENEMIES or NEUTRAL");
                None
            }
        });
        let Some(bit) = bit else {
            continue;
        };
        audience = FeedbackAudience(audience.0 | bit.0);
    }
    if audience.0 == 0 {

        FeedbackAudience::default()
    } else {
        audience
    }
}

fn fnv1a64(value: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in value.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "personality_tests.rs"]
mod personality_tests;
