#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SoundReference {
    Name(String),
    Index(i32),
}

impl SoundReference {
    pub fn sound<'a>(&'a self, registry: &'a SoundRegistry) -> Option<&'a str> {
        match self {
            Self::Name(name) => registry.get(name),
            Self::Index(index) => registry.entry_by_index(*index),
        }
        .map(|entry| entry.id.as_str())
    }

    pub fn eva_index(&self, registry: &EvaRegistry) -> Option<i32> {
        match self {
            Self::Name(name) => registry.index_of(name),
            Self::Index(index) => registry.entry_by_index(*index).map(|_| *index),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn name(&self) -> Option<&str> {
        match self {
            Self::Name(name) => Some(name),
            Self::Index(_) => None,
        }
    }
}

impl From<String> for SoundReference {
    fn from(name: String) -> Self {
        Self::Name(name)
    }
}

use std::collections::HashMap;

use crate::assets::audio_bag::AudioIndex;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ini_value::truncate_native_bytes;
use crate::rules::ini_value::{crt_atoi, strtok};

pub mod control {
    pub const LOOP: u32 = 0x01;
    pub const RANDOM: u32 = 0x02;
    pub const ALL: u32 = 0x04;
    pub const PREDELAY: u32 = 0x08;
    pub const INTERRUPT: u32 = 0x10;
    pub const ATTACK: u32 = 0x20;
    pub const DECAY: u32 = 0x40;
    pub const AMBIENT: u32 = 0x80;
}

pub mod sound_type {
    pub const NORMAL: u32 = 0x0;
    pub const VIOLENT: u32 = 0x01;
    pub const MOVEMENT: u32 = 0x02;
    pub const QUIET: u32 = 0x04;
    pub const LOUD: u32 = 0x08;
    pub const GLOBAL: u32 = 0x10;
    pub const SCREEN: u32 = 0x20;
    pub const LOCAL: u32 = 0x40;
    pub const PLAYER: u32 = 0x80;
    pub const NOISE_SHY: u32 = 0x100;
    pub const GUN_SHY: u32 = 0x200;
    pub const UNSHROUD: u32 = 0x400;
    pub const SHROUD: u32 = 0x800;
    pub const AMBIENT: u32 = 0x1000;
}

const CONTROL_TABLE: [(&str, u32); 8] = [
    ("ALL", control::ALL),
    ("LOOP", control::LOOP),
    ("RANDOM", control::RANDOM),
    ("PREDELAY", control::PREDELAY),
    ("INTERRUPT", control::INTERRUPT),
    ("ATTACK", control::ATTACK),
    ("DECAY", control::DECAY),
    ("AMBIENT", control::AMBIENT),
];

const TYPE_TABLE: [(&str, u32); 14] = [
    ("AMBIENT", sound_type::AMBIENT),
    ("VIOLENT", sound_type::VIOLENT),
    ("MOVEMENT", sound_type::MOVEMENT),
    ("QUIET", sound_type::QUIET),
    ("LOUD", sound_type::LOUD),
    ("GLOBAL", sound_type::GLOBAL),
    ("SCREEN", sound_type::SCREEN),
    ("LOCAL", sound_type::LOCAL),
    ("PLAYER", sound_type::PLAYER),
    ("NORMAL", sound_type::NORMAL),
    ("GUN_SHY", sound_type::GUN_SHY),
    ("NOISE_SHY", sound_type::NOISE_SHY),
    ("UNSHROUD", sound_type::UNSHROUD),
    ("SHROUD", sound_type::SHROUD),
];

pub const VOLUME_SCALE: i32 = 0x4000;

pub const MAX_SAMPLES: usize = 0x20;

const MAX_ID_BYTES: usize = 0x1f;

const TEXT_CAPACITY: usize = 0x800;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundDefaults {
    pub volume: f32,
    pub min_volume: f32,
    pub priority: u8,
    pub control: u32,
    pub type_flags: u32,
    pub limit: i32,
    pub range: i32,
}

impl Default for SoundDefaults {
    fn default() -> Self {
        Self {
            volume: 80.0,
            min_volume: 20.0,
            priority: SOUND_PRIORITY_DEFAULT,
            control: 0,
            type_flags: sound_type::SCREEN,
            limit: 5,
            range: 10,
        }
    }
}

impl SoundDefaults {
    fn read(section: Option<&IniSection>) -> Self {
        let mut defaults = Self::default();
        let Some(section) = section else {
            return defaults;
        };

        defaults.volume = section.read_float("Volume", defaults.volume);
        defaults.min_volume = section.read_float("MinVolume", defaults.min_volume);
        defaults.priority = section
            .read_name("Priority", TEXT_CAPACITY)
            .map_or(defaults.priority, parse_sound_priority);
        if let Some(control) = parse_control_list(section.read_name("Control", TEXT_CAPACITY)) {
            defaults.control = control;
        }
        if let Some(type_flags) = parse_type_list(section.read_name("Type", TEXT_CAPACITY)) {
            defaults.type_flags = type_flags;
        }
        defaults.limit = section.read_int("Limit", defaults.limit);
        defaults.range = section.read_int("Range", defaults.range);
        defaults
    }

    pub fn min_volume_fraction(&self) -> f32 {
        min_volume_fraction(f64::from(self.min_volume))
    }
}

#[derive(Debug, Clone)]
pub struct SoundEntry {
    pub id: String,

    pub sounds: Vec<String>,

    pub samples_resolved: bool,

    pub volume: u8,

    pub volume_linear: i32,

    pub priority: u8,

    pub range: i32,

    pub min_volume: f32,

    pub control: u32,

    pub type_flags: u32,

    pub limit: i32,

    pub loop_count: i32,

    pub delay_ms: (i32, i32),

    pub fshift: (i32, i32),

    pub vshift: i32,

    pub attack: i32,

    pub decay: i32,

    list_index: usize,
}

impl PartialEq for SoundEntry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.sounds == other.sounds
            && self.samples_resolved == other.samples_resolved
            && self.volume == other.volume
            && self.volume_linear == other.volume_linear
            && self.priority == other.priority
            && self.range == other.range
            && self.min_volume == other.min_volume
            && self.control == other.control
            && self.type_flags == other.type_flags
            && self.limit == other.limit
            && self.loop_count == other.loop_count
            && self.delay_ms == other.delay_ms
            && self.fshift == other.fshift
            && self.vshift == other.vshift
            && self.attack == other.attack
            && self.decay == other.decay
    }
}

impl SoundEntry {
    fn unread(name: &str, list_index: usize) -> Self {
        Self {
            id: name.to_string(),
            sounds: Vec::new(),
            samples_resolved: true,

            volume: 100,
            volume_linear: VOLUME_SCALE,
            priority: SOUND_PRIORITY_DEFAULT,
            range: 10,
            min_volume: 0.2,
            control: 0,
            type_flags: sound_type::SCREEN,
            limit: 3,
            loop_count: 0,
            delay_ms: (0, 0),
            fshift: (0, 0),
            vshift: 0,
            attack: 0,
            decay: 0,
            list_index,
        }
    }

    pub fn body_range(&self) -> std::ops::Range<usize> {
        let count = self.sounds.len() as i32;
        let start = self.attack.clamp(0, count);
        let end = count.wrapping_sub(self.decay).clamp(start, count);
        start as usize..end as usize
    }
}

#[derive(Debug, Clone, Default)]
pub struct SoundRegistry {
    entries: HashMap<String, SoundEntry>,

    native_order: Vec<String>,
    defaults: SoundDefaults,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct GlobalSoundReferences {
    gui_build: Option<String>,
    gui_tab: Option<String>,
    bomb_ticking: Option<String>,
    bomb_attach: Option<String>,
    psychic_reveal: Option<String>,
    mind_control: Option<String>,
    mind_cleared: Option<String>,
    mastermind_overload: Option<String>,

    building_slam: Option<String>,
}

impl GlobalSoundReferences {
    pub(crate) fn ui_sounds(&self) -> [Option<&str>; 3] {
        [
            self.gui_build.as_deref(),
            self.gui_tab.as_deref(),
            self.building_slam.as_deref(),
        ]
    }

    pub(crate) fn bomb_ticking(&self) -> Option<&str> {
        self.bomb_ticking.as_deref()
    }

    pub(crate) fn bomb_attach(&self) -> Option<&str> {
        self.bomb_attach.as_deref()
    }

    pub(crate) fn psychic_reveal(&self) -> Option<&str> {
        self.psychic_reveal.as_deref()
    }

    pub(crate) fn mind_control(&self) -> Option<&str> {
        self.mind_control.as_deref()
    }

    pub(crate) fn mind_cleared(&self) -> Option<&str> {
        self.mind_cleared.as_deref()
    }

    pub(crate) fn mastermind_overload(&self) -> Option<&str> {
        self.mastermind_overload.as_deref()
    }

    pub(crate) fn read_pass(&mut self, pass: &IniFile, sounds: &SoundRegistry) {
        let Some(section) = pass.section("AudioVisual") else {
            return;
        };

        self.gui_build =
            sounds.read_rules_reference(section, "GUIBuildSound", self.gui_build.take());
        self.gui_tab = sounds.read_rules_reference(section, "GUITabSound", self.gui_tab.take());

        self.bomb_ticking =
            sounds.read_rules_reference(section, "BombTickingSound", self.bomb_ticking.take());
        self.bomb_attach =
            sounds.read_rules_reference(section, "BombAttachSound", self.bomb_attach.take());

        self.mind_control =
            sounds.read_rules_reference(section, "YuriMindControlSound", self.mind_control.take());
        self.psychic_reveal = sounds.read_rules_reference(
            section,
            "PsychicRevealActivateSound",
            self.psychic_reveal.take(),
        );

        self.mastermind_overload = sounds.read_rules_reference(
            section,
            "MasterMindOverloadDeathSound",
            self.mastermind_overload.take(),
        );
        self.mind_cleared =
            sounds.read_rules_reference(section, "MindClearedSound", self.mind_cleared.take());

        self.building_slam =
            sounds.read_rules_reference(section, "BuildingSlam", self.building_slam.take());
    }
}

impl SoundRegistry {
    pub fn from_ini(ini: &IniFile) -> Self {
        Self::from_ini_admitting(ini, None)
    }

    pub fn from_ini_admitting(ini: &IniFile, index: Option<&AudioIndex>) -> Self {
        let defaults = SoundDefaults::read(ini.section("Defaults"));

        let Some(list) = ini.section("SoundList") else {
            log::info!("SoundRegistry: no [SoundList] section, 0 sound definitions");
            return Self {
                entries: HashMap::new(),
                native_order: Vec::new(),
                defaults,
            };
        };
        let listed = list.entry_count();
        let mut entries: HashMap<String, SoundEntry> = HashMap::with_capacity(listed);
        let mut native_order = Vec::with_capacity(listed);

        for value in list
            .keys()
            .filter_map(|key| list.read_name(key, MAX_ID_BYTES + 1))
        {
            let key = value.to_ascii_uppercase();

            let previous: Option<SoundEntry> = entries.remove(&key);
            let list_index = if let Some(previous) = &previous {
                previous.list_index
            } else {
                let list_index = native_order.len();
                native_order.push(key.clone());
                list_index
            };
            let name = previous
                .as_ref()
                .map_or_else(|| value.to_string(), |entry| entry.id.clone());
            let entry: SoundEntry = read_entry(ini, &name, &defaults, index, previous, list_index);
            entries.insert(key, entry);
        }

        log::info!("SoundRegistry: loaded {} sound definitions", entries.len());
        Self {
            entries,
            native_order,
            defaults,
        }
    }

    pub fn sample_names(&self) -> impl Iterator<Item = &str> {
        self.entries
            .values()
            .flat_map(|entry| entry.sounds.iter().map(String::as_str))
    }

    pub fn get(&self, sound_id: &str) -> Option<&SoundEntry> {
        crate::util::native_string::with_ascii_uppercase(sound_id, |key| self.entries.get(key))
    }

    pub fn index_of(&self, sound_id: &str) -> Option<i32> {
        self.get(sound_id)
            .and_then(|entry| i32::try_from(entry.list_index).ok())
    }

    pub fn entry_by_index(&self, index: i32) -> Option<&SoundEntry> {
        let key = self.native_order.get(usize::try_from(index).ok()?)?;
        self.entries.get(key)
    }

    pub(crate) fn read_rules_reference(
        &self,
        section: &IniSection,
        key: &str,
        current: Option<String>,
    ) -> Option<String> {
        section.read_string_with(key, 0x80, current, |current, name| {
            self.get(name).map(|entry| entry.id.clone()).or(current)
        })
    }

    pub(crate) fn read_ares_reference(
        &self,
        section: &IniSection,
        key: &str,
    ) -> Option<Option<String>> {
        let _ares = crate::rules::ares_switch::ares_reads();
        section.read_string_with(key, 2048, None, |current, name| {
            if let Some(entry) = self.get(name) {
                Some(Some(entry.id.clone()))
            } else if crate::rules::ini_parser::is_native_none_type_name(name) {
                Some(None)
            } else {
                current
            }
        })
    }

    pub(crate) fn read_rules_sound_list(&self, section: &IniSection, key: &str) -> Vec<String> {
        section
            .read_sound_list(key)
            .unwrap_or_default()
            .into_iter()
            .filter(|name| !name.eq_ignore_ascii_case("<none>"))
            .filter_map(|name| self.get(name).map(|entry| entry.id.clone()))
            .collect()
    }

    pub fn defaults(&self) -> &SoundDefaults {
        &self.defaults
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn read_entry(
    ini: &IniFile,
    name: &str,
    defaults: &SoundDefaults,
    index: Option<&AudioIndex>,
    previous: Option<SoundEntry>,
    list_index: usize,
) -> SoundEntry {
    let Some(section) = ini.section(name) else {
        return previous.unwrap_or_else(|| SoundEntry::unread(name, list_index));
    };

    let (mut sounds, mut samples_resolved) = previous.map_or((Vec::new(), true), |entry| {
        (entry.sounds, entry.samples_resolved)
    });
    for token in strtok(
        section.read_name("Sounds", TEXT_CAPACITY).unwrap_or(""),
        TOKEN_DELIMITERS,
    ) {
        add_sample(&mut sounds, &mut samples_resolved, token, index);
    }

    let volume_raw = section.read_double("Volume", f64::from(defaults.volume));
    let volume_linear = volume_linear(volume_raw);
    let volume: u8 = volume_raw.clamp(0.0, 100.0).round() as u8;
    let vshift = section.read_int("VShift", 0).clamp(0, 100);
    let min_volume =
        min_volume_fraction(section.read_double("MinVolume", f64::from(defaults.min_volume)));
    let priority: u8 = section
        .read_name("Priority", TEXT_CAPACITY)
        .map_or(SOUND_PRIORITY_DEFAULT, parse_sound_priority);
    let attack_raw = section.read_int("Attack", 0);
    let decay_raw = section.read_int("Decay", 0);
    let control =
        parse_control_list(section.read_name("Control", TEXT_CAPACITY)).unwrap_or(defaults.control);

    let attack = normalise_envelope_count(attack_raw, control & control::ATTACK != 0);
    let decay = normalise_envelope_count(decay_raw, control & control::DECAY != 0);
    let type_flags =
        parse_type_list(section.read_name("Type", TEXT_CAPACITY)).unwrap_or(defaults.type_flags);
    let limit = section.read_int("Limit", defaults.limit);
    let loop_count = section.read_int("Loop", 0);
    let range: i32 = section.read_int("Range", defaults.range);
    let delay_ms = parse_int_pair(section.read_name("Delay", TEXT_CAPACITY));
    let fshift = parse_int_pair(section.read_name("FShift", TEXT_CAPACITY));

    SoundEntry {
        id: name.to_string(),
        sounds,
        samples_resolved,
        volume,
        volume_linear,
        priority,
        range,
        min_volume,
        control,
        type_flags,
        limit,
        loop_count,
        delay_ms,
        fshift,
        vshift,
        attack,
        decay,
        list_index,
    }
}

fn add_sample(
    sounds: &mut Vec<String>,
    samples_resolved: &mut bool,
    token: &str,
    index: Option<&AudioIndex>,
) {
    if sounds.len() == MAX_SAMPLES {
        return;
    }
    let name = token.trim_start_matches(['$', '#']);
    let index = index.filter(|_| !crate::rules::ares_switch::ares_way());
    match index {
        Some(index) if index.find_sample_index(name).is_none() => *samples_resolved = false,
        _ if !name.is_empty() => sounds.push(name.to_string()),
        _ => {}
    }
}

const ONE_PERCENT_F32_AS_F64: f64 = 0.01f32 as f64;

fn volume_linear(volume: f64) -> i32 {
    let product = volume * ONE_PERCENT_F32_AS_F64;
    let clamped = if product > 1.0 {
        f64::from(1.0f32)
    } else if product <= 0.0 {
        f64::from(0.0f32)
    } else {
        product
    };
    (clamped * f64::from(VOLUME_SCALE)).trunc() as i32
}

fn min_volume_fraction(min_volume: f64) -> f32 {
    let product = min_volume * ONE_PERCENT_F32_AS_F64;
    let narrowed = product as f32;
    if product > 1.0 {
        1.0
    } else if narrowed <= 0.0 {
        0.0
    } else {
        narrowed
    }
}

fn normalise_envelope_count(raw: i32, flagged: bool) -> i32 {
    match (flagged, raw) {
        (false, _) => 0,
        (true, 0) => 1,
        (true, n) => n,
    }
}

const TOKEN_DELIMITERS: &[char] = &[' ', '\t', '\n'];

fn parse_control_list(raw: Option<&str>) -> Option<u32> {
    let mut tokens = strtok(raw?, TOKEN_DELIMITERS).peekable();
    tokens.peek()?;
    Some(tokens.fold(0, |flags, token| flags | parse_control_token(token)))
}

fn parse_type_list(raw: Option<&str>) -> Option<u32> {
    let mut tokens = strtok(raw?, TOKEN_DELIMITERS).peekable();
    tokens.peek()?;
    let mut flags = sound_type::SCREEN;
    for token in tokens {
        apply_type_token(&mut flags, token);
    }
    Some(flags)
}

fn parse_control_token(token: &str) -> u32 {
    CONTROL_TABLE
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(token))
        .map_or(0, |&(_, value)| value)
}

fn apply_type_token(flags: &mut u32, token: &str) {
    let value = TYPE_TABLE
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(token))
        .map_or(0, |&(_, value)| value);
    if value & (sound_type::SCREEN | sound_type::LOCAL) != 0 {
        *flags &= !(sound_type::SCREEN | sound_type::LOCAL);
    } else if value & (sound_type::UNSHROUD | sound_type::SHROUD) != 0 {
        *flags &= !(sound_type::UNSHROUD | sound_type::SHROUD);
    }
    *flags |= value;
}

fn parse_int_pair(raw: Option<&str>) -> (i32, i32) {
    let Some(raw) = raw else {
        return (0, 0);
    };
    let mut tokens = strtok(raw, TOKEN_DELIMITERS);
    let Some(first) = tokens.next() else {
        return (0, 0);
    };
    let min = crt_atoi(first);
    let max = tokens.next().map_or(min, crt_atoi);
    (min, max)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EvaType {
    #[default]
    Standard,
    Queue,
    Interrupt,
    QueuedInterrupt,
}

impl EvaType {
    fn parse(token: &str) -> Option<Self> {
        let token = token.trim();
        if token.eq_ignore_ascii_case("QUEUE") {
            Some(Self::Queue)
        } else if token.eq_ignore_ascii_case("STANDARD") {
            Some(Self::Standard)
        } else if token.eq_ignore_ascii_case("INTERRUPT") {
            Some(Self::Interrupt)
        } else if token.eq_ignore_ascii_case("QUEUED_INTERRUPT") {
            Some(Self::QueuedInterrupt)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum EvaPriority {
    Low = 0,
    #[default]
    Normal = 1,
    Important = 2,
    Critical = 3,
}

impl EvaPriority {
    fn parse(token: &str) -> Option<Self> {
        let token = token.trim();
        if token.eq_ignore_ascii_case("LOW") {
            Some(Self::Low)
        } else if token.eq_ignore_ascii_case("NORMAL") {
            Some(Self::Normal)
        } else if token.eq_ignore_ascii_case("IMPORTANT") {
            Some(Self::Important)
        } else if token.eq_ignore_ascii_case("CRITICAL") {
            Some(Self::Critical)
        } else {
            None
        }
    }

    pub fn list_index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EvaSide {
    #[default]
    Allied,
    Russian,
    Yuri,
}

const EVA_STOCK_TAGS: [&str; 3] = ["Allied", "Russian", "Yuri"];

impl EvaSide {
    pub fn from_voice_index(voice: i32) -> Self {
        match voice {
            0 => Self::Allied,
            1 => Self::Russian,
            _ => Self::Yuri,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvaEntry {
    pub name: String,

    pub allied: Option<String>,

    pub russian: Option<String>,

    pub yuri: Option<String>,

    extra_columns: Option<Vec<Option<String>>>,

    pub eva_type: EvaType,

    pub priority: EvaPriority,

    pub volume: f32,
}

impl EvaEntry {
    fn from_section(name: &str, section: Option<&IniSection>) -> Self {
        let mut entry = Self {
            name: name.to_string(),
            allied: None,
            russian: None,
            yuri: None,
            extra_columns: None,
            eva_type: EvaType::Standard,
            priority: EvaPriority::Normal,
            volume: 1.0,
        };

        let Some(section) = section else {
            return entry;
        };

        entry.volume = section.read_float("Volume", entry.volume);

        if let Some(eva_type) = section.read_name("Type", 0x1F4).and_then(EvaType::parse) {
            entry.eva_type = eva_type;
        }
        if let Some(priority) = section
            .read_name("Priority", 0x1F4)
            .and_then(EvaPriority::parse)
        {
            entry.priority = priority;
        }

        let column = |key: &str| -> Option<String> {
            section
                .read_name(key, 0x1F4)
                .map(|value| value.chars().take(8).collect())
        };
        entry.allied = column("Allied");
        entry.russian = column("Russian");
        entry.yuri = column("Yuri");
        entry
    }

    pub fn column(&self, side: EvaSide) -> Option<&str> {
        match side {
            EvaSide::Allied => self.allied.as_deref(),
            EvaSide::Russian => self.russian.as_deref(),
            EvaSide::Yuri => self.yuri.as_deref(),
        }
    }

    pub fn column_by_voice(&self, voice: i32) -> Option<&str> {
        let Some(extra_columns) = &self.extra_columns else {
            return self.column(EvaSide::from_voice_index(voice));
        };
        match voice {
            0 => self.allied.as_deref(),
            1 => self.russian.as_deref(),
            2 => self.yuri.as_deref(),
            _ => extra_columns
                .get(usize::try_from(voice.checked_sub(3)?).ok()?)?
                .as_deref(),
        }
    }

    fn read_extra_columns(&mut self, section: Option<&IniSection>, tags: &[String]) {
        self.extra_columns = Some(
            tags.iter()
                .map(|tag| {
                    section
                        .and_then(|section| section.read_name(tag, 16))
                        .map(|value| truncate_native_bytes(value, 8).to_string())
                })
                .collect(),
        );
    }
}

#[derive(Debug, Clone, Default)]
pub struct EvaRegistry {
    entries: Vec<EvaEntry>,

    names: HashMap<String, usize>,

    extra_tags: Vec<String>,
}

impl EvaRegistry {
    pub fn from_ini(ini: &IniFile) -> Self {
        let mut entries = Vec::new();
        let mut names = HashMap::new();
        let ares_way = crate::rules::ares_switch::ares_way();

        let mut extra_tags: Vec<String> = Vec::new();
        if ares_way && let Some(list) = ini.section("EVATypes") {
            for name in list.keys().filter_map(|key| list.read_name(key, 200)) {
                if EVA_STOCK_TAGS
                    .iter()
                    .any(|stock| stock.eq_ignore_ascii_case(name))
                    || extra_tags.iter().any(|tag| tag.eq_ignore_ascii_case(name))
                {
                    continue;
                }
                extra_tags.push(name.to_string());
            }
        }
        if let Some(list) = ini.section("DialogList") {
            let capacity = if ares_way { 40 } else { 200 };
            for key in list.keys() {
                let Some(name) = list.read_name(key, capacity) else {
                    continue;
                };
                let id = name.to_ascii_uppercase();
                use std::collections::hash_map::Entry;
                // Skip duplicate EVA names with one map probe.
                let Entry::Vacant(slot) = names.entry(id) else {
                    continue;
                };
                slot.insert(entries.len());
                let mut entry = EvaEntry::from_section(name, ini.section(name));
                if ares_way {
                    entry.read_extra_columns(ini.section(name), &extra_tags);
                }
                entries.push(entry);
            }
        }
        log::info!(
            "EvaRegistry: loaded {} EVA event definitions",
            entries.len()
        );
        Self {
            entries,
            names,
            extra_tags,
        }
    }

    pub fn voice_count(&self) -> i32 {
        i32::try_from(self.extra_tags.len())
            .expect("an INI cannot list 2^31 EVA voices")
            .saturating_add(3)
    }

    pub fn voice_index_for_tag(&self, tag: &str) -> Option<i32> {
        if let Some(index) = EVA_STOCK_TAGS
            .iter()
            .position(|stock| stock.eq_ignore_ascii_case(tag))
        {
            return Some(index as i32);
        }

        self.extra_tags
            .iter()
            .position(|name| name.eq_ignore_ascii_case(tag))
            .map(|index| {
                i32::try_from(index)
                    .expect("an INI cannot list 2^31 EVA voices")
                    .checked_add(3)
                    .expect("an INI cannot list 2^31 EVA voices")
            })
    }

    pub fn entry(&self, event_name: &str) -> Option<&EvaEntry> {
        self.entry_by_index(self.index_of(event_name)?)
    }

    pub fn index_of(&self, event_name: &str) -> Option<i32> {
        self.names
            .get(&event_name.to_ascii_uppercase())
            .map(|&index| i32::try_from(index).expect("an INI cannot list 2^31 EVA events"))
    }

    pub fn entry_by_index(&self, index: i32) -> Option<&EvaEntry> {
        self.entries.get(usize::try_from(index).ok()?)
    }

    pub(crate) fn read_rules_reference(
        &self,
        section: Option<&IniSection>,
        key: &str,
        default_event: &str,
    ) -> Option<String> {
        let _ares = crate::rules::ares_switch::ares_reads();
        let default = self.entry(default_event).map(|entry| entry.name.clone());
        let Some(section) = section else {
            return default;
        };
        section.read_string_with(key, 2048, default, |current, name| {
            if let Some(entry) = self.entry(name) {
                Some(entry.name.clone())
            } else if crate::rules::ini_parser::is_native_none_type_name(name) {
                None
            } else {
                current
            }
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn get(&self, event_name: &str, side: EvaSide) -> Option<&str> {
        self.entry(event_name)?.column(side)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

const SOUND_PRIORITY_TABLE: [(&str, u8); 5] = [
    ("LOWEST", 0),
    ("LOW", 1),
    ("NORMAL", 2),
    ("HIGH", 3),
    ("CRITICAL", 4),
];

const SOUND_PRIORITY_DEFAULT: u8 = 2;

fn parse_sound_priority(raw: &str) -> u8 {
    let token = raw.trim();
    SOUND_PRIORITY_TABLE
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(token))
        .map_or(SOUND_PRIORITY_DEFAULT, |&(_, value)| value)
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "sound_ini_ares_eva_tests.rs"]
mod ares_eva_tests;

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    const STOCK_DEFAULTS: &str = "[Defaults]\nMinVolume=50\nRange=10\nVolume=80\nLimit=5\nType= NORMAL SCREEN UNSHROUD\nPriority=NORMAL \n";

    fn with_sound_list(body: &str) -> IniFile {
        let mut list = String::from("[SoundList]\n");
        let mut index = 0;
        for name in body
            .lines()
            .filter_map(|line| line.strip_prefix('['))
            .filter_map(|line| line.split(']').next())
        {
            if ["Defaults", "SoundList", "General"]
                .iter()
                .any(|meta| meta.eq_ignore_ascii_case(name))
            {
                continue;
            }
            index += 1;
            list.push_str(&format!("{index}={name}\n"));
        }
        IniFile::from_str(&format!("{list}{body}"))
    }

    fn registry(body: &str) -> SoundRegistry {
        SoundRegistry::from_ini(&with_sound_list(&format!("{STOCK_DEFAULTS}{body}")))
    }

    #[test]
    fn priority_tokens_match_the_native_parse_table() {
        assert_eq!(parse_sound_priority("LOWEST"), 0);
        assert_eq!(parse_sound_priority("low"), 1);
        assert_eq!(parse_sound_priority("Normal"), 2);
        assert_eq!(parse_sound_priority("HIGH"), 3);
        assert_eq!(parse_sound_priority(" critical "), 4);

        assert_eq!(SOUND_PRIORITY_DEFAULT, 2);
        assert_eq!(parse_sound_priority("5"), 2);
        assert_eq!(parse_sound_priority(""), 2);
        assert_eq!(parse_sound_priority("URGENT"), 2);
    }

    #[test]
    fn sounds_split_on_native_whitespace_only() {
        let ini: IniFile =
            with_sound_list("[E1Voice]\nSounds=e1sel01 e1sel02\te1sel03\nVolume=100\n");
        let reg: SoundRegistry = SoundRegistry::from_ini(&ini);
        let entry: &SoundEntry = reg.get("E1Voice").expect("should find entry");
        assert_eq!(entry.sounds, vec!["e1sel01", "e1sel02", "e1sel03"]);
        let comma = SoundRegistry::from_ini(&with_sound_list("[X]\nSounds=a.wav,b.wav\n"));
        assert_eq!(comma.get("X").unwrap().sounds, vec!["a.wav,b.wav"]);
    }

    #[test]
    fn only_soundlist_names_register_however_complete_the_section() {
        let ini: IniFile = IniFile::from_str(
            "[SoundList]\n1=Real\n[General]\nSounds=nothing.wav\n[Real]\nSounds=real.wav\n[GuardianGiUnDeploy]\nSounds=vgrdund\nVolume=70\n",
        );
        let reg: SoundRegistry = SoundRegistry::from_ini(&ini);
        assert!(reg.get("General").is_none());
        assert!(reg.get("GuardianGiUnDeploy").is_none());
        assert_eq!(reg.len(), 1);
        assert_eq!(reg.get("Real").unwrap().sounds, vec!["real.wav"]);
    }

    #[test]
    fn static_defaults_match_the_binary_initialisers() {
        let ini: IniFile = with_sound_list("[MinimalSound]\nSounds=min.wav\n");
        let reg: SoundRegistry = SoundRegistry::from_ini(&ini);
        let entry: &SoundEntry = reg.get("MinimalSound").unwrap();
        assert_eq!(entry.volume, 80);
        assert_eq!(entry.volume_linear, 13107);
        assert!((entry.min_volume - 0.2).abs() < 1e-6);

        assert_eq!(entry.priority, 2);
        assert_eq!(entry.type_flags, sound_type::SCREEN);
        assert_eq!(entry.control, 0);
        assert_eq!(entry.limit, 5);
        assert_eq!(entry.loop_count, 0);
        assert_eq!(entry.range, 10);
        assert_eq!(entry.delay_ms, (0, 0));
        assert_eq!(entry.fshift, (0, 0));
        assert_eq!(entry.vshift, 0);
        assert_eq!((entry.attack, entry.decay), (0, 0));
    }

    #[test]
    fn stock_defaults_flow_into_a_bare_entry() {
        let reg = registry("[Bare]\nSounds=bare\n");
        let entry = reg.get("Bare").unwrap();
        assert_eq!(entry.type_flags, sound_type::SCREEN | sound_type::UNSHROUD);
        assert_eq!(entry.min_volume, 0.5);
        assert_eq!(entry.volume_linear, 13107);
        assert_eq!(entry.limit, 5);
        assert_eq!(entry.range, 10);
        assert_eq!(reg.defaults().min_volume_fraction(), 0.5);
        assert_eq!(reg.defaults().control, 0);
    }

    #[test]
    fn type_flags_follow_the_native_table_and_exclusive_pairs() {
        let reg = registry(
            "[G]\nSounds=g\nType=global\n[L]\nSounds=l\nType= Local\n[GS]\nSounds=gs\nType=global shroud\n[LS]\nSounds=ls\nType= local shroud\n[D]\nSounds=d\nType= NORMAL SCREEN UNSHROUD\n[U]\nSounds=u\nType=bogus\n[E]\nSounds=e\nType=\n",
        );
        use sound_type::*;
        assert_eq!(reg.get("G").unwrap().type_flags, SCREEN | GLOBAL);
        assert_eq!(reg.get("L").unwrap().type_flags, LOCAL);
        assert_eq!(reg.get("GS").unwrap().type_flags, SCREEN | GLOBAL | SHROUD);
        assert_eq!(reg.get("LS").unwrap().type_flags, LOCAL | SHROUD);
        assert_eq!(reg.get("D").unwrap().type_flags, SCREEN | UNSHROUD);
        assert_eq!(reg.get("U").unwrap().type_flags, SCREEN);

        assert_eq!(reg.get("E").unwrap().type_flags, SCREEN | UNSHROUD);
        let mut flags = SCREEN | UNSHROUD;
        apply_type_token(&mut flags, "shroud");
        apply_type_token(&mut flags, "LOCAL");
        apply_type_token(&mut flags, "screen");
        assert_eq!(flags, SCREEN | SHROUD);
    }

    #[test]
    fn control_flags_and_envelope_counts_match_the_native_setters() {
        let reg = registry(
            "[R]\nSounds=r\nControl=random\n[RI]\nSounds=ri\nControl= random interrupt \n[RP]\nSounds=rp\nControl=random predelay\n[Amb]\nSounds=a\nControl= random loop all ambient\n[Env]\nSounds=a1 a2 a3 b1 b2 d1 d2 d3\nControl= loop random all decay attack\nAttack=3\nDecay=3\n[EnvNoCount]\nSounds=a b c\nControl= random attack decay\n[NoFlag]\nSounds=a b c\nControl=random\nAttack=2\nDecay=1\n[Empty]\nSounds=x\nControl=\n[Bogus]\nSounds=x\nControl=Random bogus\n",
        );
        use control::*;
        assert_eq!(reg.get("R").unwrap().control, RANDOM);
        assert_eq!(reg.get("RI").unwrap().control, RANDOM | INTERRUPT);
        assert_eq!(reg.get("RP").unwrap().control, RANDOM | PREDELAY);
        assert_eq!(
            reg.get("Amb").unwrap().control,
            RANDOM | LOOP | ALL | AMBIENT
        );
        let env = reg.get("Env").unwrap();
        assert_eq!(env.control, LOOP | RANDOM | ALL | DECAY | ATTACK);
        assert_eq!((env.attack, env.decay), (3, 3));
        assert_eq!(env.body_range(), 3..5);
        let env_no_count = reg.get("EnvNoCount").unwrap();
        assert_eq!((env_no_count.attack, env_no_count.decay), (1, 1));
        let no_flag = reg.get("NoFlag").unwrap();
        assert_eq!((no_flag.attack, no_flag.decay), (0, 0));
        assert_eq!(no_flag.body_range(), 0..3);
        assert_eq!(reg.get("Empty").unwrap().control, 0);
        assert_eq!(reg.get("Bogus").unwrap().control, RANDOM);
        assert_eq!(parse_control_token("INTERRUPT"), 0x10);
        assert_eq!(parse_control_token("predelay"), 0x08);
    }

    #[test]
    fn a_minimum_decay_wraps_to_an_empty_body() {
        let reg = registry("[Min]\nSounds=a b c\nControl=decay\nDecay=-2147483648\n");
        let min = reg.get("Min").expect("listed id registers");
        assert_eq!(min.decay, i32::MIN);
        assert_eq!(min.body_range(), 0..0);
    }

    #[test]
    fn delay_fshift_vshift_follow_native_pairs_and_clamps() {
        let reg = registry(
            "[A]\nSounds=a\nDelay=0 400\nFShift= -10 10\nVShift=20\n[B]\nSounds=b\nDelay= 400\nFshift=-5 5\nVshift=15\n[C]\nSounds=c\nVShift=140\nFShift=\nDelay= 5000 8000 9000\n[D]\nSounds=d\nVShift=-3\n",
        );
        let a = reg.get("A").unwrap();
        assert_eq!(a.delay_ms, (0, 400));
        assert_eq!(a.fshift, (-10, 10));
        assert_eq!(a.vshift, 20);
        let b = reg.get("B").unwrap();
        assert_eq!(b.delay_ms, (400, 400));
        assert_eq!(b.fshift, (0, 0));
        assert_eq!(b.vshift, 0);
        let c = reg.get("C").unwrap();
        assert_eq!(c.vshift, 100);
        assert_eq!(c.fshift, (0, 0));
        assert_eq!(c.delay_ms, (5000, 8000));
        assert_eq!(reg.get("D").unwrap().vshift, 0);
        assert_eq!(crt_atoi(" -12x"), -12);
        assert_eq!(crt_atoi("abc"), 0);
    }

    #[test]
    fn volume_and_min_volume_follow_read_double_and_the_clamps() {
        let reg = registry(
            "[Full]\nSounds=f\nVolume=100\n[Over]\nSounds=o\nVolume=250\nMinVolume=130\n[Neg]\nSounds=n\nVolume=-5\nMinVolume=-1\n[Pct]\nSounds=p\nVolume=5000%\n[Half]\nSounds=h\nVolume=50.5\nMinVolume=25\n[Lower]\nSounds=l\nvolume=60\n",
        );

        assert_eq!(reg.get("Full").unwrap().volume_linear, VOLUME_SCALE - 1);
        let over = reg.get("Over").unwrap();

        assert_eq!(over.volume_linear, VOLUME_SCALE);
        assert_eq!(over.min_volume, 1.0);
        let neg = reg.get("Neg").unwrap();
        assert_eq!(neg.volume_linear, 0);
        assert_eq!(neg.min_volume, 0.0);

        assert_eq!(reg.get("Pct").unwrap().volume_linear, 8191);
        let half = reg.get("Half").unwrap();
        assert_eq!(half.volume_linear, volume_linear(50.5));
        assert_eq!(half.volume_linear, 8273);
        assert_eq!(half.min_volume, 0.25);

        assert_eq!(reg.get("Lower").unwrap().volume, 80);

        let exponent = registry("[Exp]\nSounds=e\nVolume=1e2\n");
        assert_eq!(exponent.get("Exp").unwrap().volume_linear, VOLUME_SCALE - 1);
    }

    #[test]
    fn quarter_volumes_truncate_one_below_the_round_linear_step() {
        assert_eq!(volume_linear(25.0), 4095);
        assert_eq!(volume_linear(50.0), 8191);
        assert_eq!(volume_linear(75.0), 12287);
        assert_eq!(volume_linear(100.0), 16383);

        assert_eq!(volume_linear(80.0), 13107);
        assert_eq!(volume_linear(85.0), 13926);
        assert_eq!(volume_linear(90.0), 14745);
    }

    #[test]
    fn empty_sample_list_registers_a_zero_sample_entry_and_range_keeps_the_native_int() {
        let reg = registry("[Silent]\nSounds=$\nRange=100000\n[Named]\nSounds=x\nRange=-4\n");
        let silent = reg
            .get("Silent")
            .expect("a sigil-only Sounds= still registers");
        assert!(silent.sounds.is_empty());
        assert_eq!(silent.range, 100_000);
        assert_eq!(reg.get("Named").unwrap().range, -4);
    }

    #[test]
    fn stock_sections_without_a_usable_sample_list_still_register_silently() {
        let reg = registry(concat!(
            "[Dummy]\nPriority=lowest\nVolume=0\n",
            "[DolphinFear]\nVolume=100\nControl=random\n",
            "[OspreyCollision]\nVolume=100\n",
            "[SquidFear]\nVolume=100\n",
            "[SubFear]\nVolume=100\n",
            "[RobotTankPowerDown]\nVolume=100\n",
            "[CampfireLoop]\nSounds= ;gcamlo1a gcamlo1b gcamlo1c\nControl=loop\n",
            "[PropagandaTruck]\nSounds= ;GEF Removed because they won't be in AudioMD ;$aprotr1\nControl=loop\n",
        ));
        for id in [
            "Dummy",
            "CampfireLoop",
            "PropagandaTruck",
            "DolphinFear",
            "OspreyCollision",
            "SquidFear",
            "SubFear",
            "RobotTankPowerDown",
        ] {
            let entry = reg
                .get(id)
                .unwrap_or_else(|| panic!("{id} is a [SoundList] name and must register"));
            assert!(
                entry.sounds.is_empty(),
                "{id} must carry no samples, got {:?}",
                entry.sounds
            );
        }
        assert_eq!(reg.len(), 8);
    }

    #[test]
    fn listed_name_without_a_section_keeps_the_constructor_state() {
        let ini = IniFile::from_str(&format!(
            "{STOCK_DEFAULTS}[SoundList]\n1============= Mission Disk sounds ============\n2=Ghost\n"
        ));
        let reg = SoundRegistry::from_ini(&ini);
        let ghost = reg.get("Ghost").expect("a listed id registers regardless");
        assert!(ghost.sounds.is_empty());
        assert_eq!(ghost.priority, 2);
        assert_eq!(ghost.limit, 3);
        assert_eq!(ghost.range, 10);
        assert_eq!(ghost.min_volume, 0.2);
        assert_eq!(ghost.type_flags, sound_type::SCREEN);

        assert_eq!(ghost.volume_linear, VOLUME_SCALE);

        assert_eq!(reg.defaults().limit, 5);
    }

    #[test]
    fn a_list_value_is_cut_to_the_native_thirty_one_bytes() {
        let long = format!("{}Tail", "A".repeat(MAX_ID_BYTES));
        let cut = "A".repeat(MAX_ID_BYTES);
        let ini = IniFile::from_str(&format!(
            "[SoundList]\n1={long}\n[{long}]\nSounds=$never\n[{cut}]\nSounds=$cut\n"
        ));
        let reg = SoundRegistry::from_ini(&ini);
        assert_eq!(reg.len(), 1);
        assert!(
            reg.get(&long).is_none(),
            "the full-length id must not exist"
        );
        assert_eq!(reg.get(&cut).expect("the cut id registers").sounds, ["cut"]);

        let padded = format!("{} Tail", "B".repeat(MAX_ID_BYTES - 1));
        let ini = IniFile::from_str(&format!("[SoundList]\n1={padded}\n"));
        let reg = SoundRegistry::from_ini(&ini);
        assert_eq!(reg.len(), 1);
        assert!(reg.get(&"B".repeat(MAX_ID_BYTES - 1)).is_some());

        let ini = IniFile::from_str(&format!("[SoundList]\n1=KirovVoiceDie\n2={cut}\n"));
        let reg = SoundRegistry::from_ini(&ini);
        assert!(reg.get("KirovVoiceDie").is_some());
        assert!(reg.get(&cut).is_some());
    }

    #[test]
    fn a_twice_listed_id_reads_its_section_twice_and_appends_samples() {
        let ini = IniFile::from_str(
            "[SoundList]\n1=KirovVoiceDie\n2=KirovVoiceDie\n[KirovVoiceDie]\nSounds= $vkirdia $vkirdib $vkirdic $vkirdid\nControl= random\nPriority=low\nVolume=70\n",
        );
        let reg = SoundRegistry::from_ini(&ini);
        assert_eq!(reg.len(), 1);
        let entry = reg.get("KirovVoiceDie").unwrap();
        assert_eq!(
            entry.sounds,
            vec![
                "vkirdia", "vkirdib", "vkirdic", "vkirdid", "vkirdia", "vkirdib", "vkirdic",
                "vkirdid"
            ]
        );

        assert_eq!(entry.priority, 1);
        assert_eq!(entry.control, control::RANDOM);
    }

    #[test]
    fn sample_list_is_capped_at_the_native_slot_count() {
        let list = (0..40)
            .map(|i| format!("s{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let reg = SoundRegistry::from_ini(&with_sound_list(&format!("[Many]\nSounds={list}\n")));
        assert_eq!(reg.get("Many").unwrap().sounds.len(), MAX_SAMPLES);
    }

    #[test]
    fn test_strip_hash_prefix() {
        let ini: IniFile = with_sound_list("[HashTest]\nSounds= #sound1 #$sound2\n");
        let reg: SoundRegistry = SoundRegistry::from_ini(&ini);
        let entry: &SoundEntry = reg.get("HashTest").expect("should find entry");
        assert_eq!(entry.sounds, vec!["sound1", "sound2"]);
    }

    #[test]
    fn eva_registry_carries_type_priority_and_columns_from_dialog_list() {
        let ini = IniFile::from_str(
            "[DialogList]\n0=EVA_UnitLost\n1=EVA_LowPower\n2=EVA_Plain\n3=EVA_Missing\n\
             4=EVA_UnitLost\n\
             [EVA_UnitLost]\nText=Unit lost.\nRussian=csof064\nAllied=ceva064\nYuri=cyur064\n\
             Priority= IMPORTANT\n\
             [EVA_LowPower]\nRussian=csof053\nAllied=ceva053\nYuri=cyur053\nType=queue\n\
             Priority=Important\nVolume=0.5\n\
             [EVA_Plain]\nAllied=ceva001\nType=bogus\nPriority=\n\
             [EVA_NotListed]\nAllied=ceva999\n",
        );
        let reg = EvaRegistry::from_ini(&ini);
        assert_eq!(reg.len(), 4, "duplicate DialogList values register once");

        let lost = reg.entry("eva_unitlost").unwrap();
        assert_eq!(lost.eva_type, EvaType::Standard);
        assert_eq!(lost.priority, EvaPriority::Important);
        assert_eq!(lost.column(EvaSide::Allied), Some("ceva064"));
        assert_eq!(lost.column(EvaSide::Russian), Some("csof064"));
        assert_eq!(lost.column(EvaSide::Yuri), Some("cyur064"));
        assert!((lost.volume - 1.0).abs() < f32::EPSILON);

        let power = reg.entry("EVA_LowPower").unwrap();
        assert_eq!(power.eva_type, EvaType::Queue, "stricmp: case-insensitive");
        assert_eq!(power.priority, EvaPriority::Important);
        assert!((power.volume - 0.5).abs() < f32::EPSILON);

        let plain = reg.entry("EVA_Plain").unwrap();
        assert_eq!(plain.eva_type, EvaType::Standard);
        assert_eq!(plain.priority, EvaPriority::Normal);
        assert_eq!(plain.column(EvaSide::Russian), None);

        let missing = reg.entry("EVA_Missing").unwrap();
        assert_eq!(missing.column(EvaSide::Allied), None);

        assert!(reg.entry("EVA_NotListed").is_none());
        assert_eq!(reg.get("EVA_UnitLost", EvaSide::Russian), Some("csof064"));
        for (index, name) in ["EVA_UnitLost", "EVA_LowPower", "EVA_Plain", "EVA_Missing"]
            .into_iter()
            .enumerate()
        {
            assert_eq!(reg.index_of(name), Some(index as i32));
            assert_eq!(reg.entry_by_index(index as i32).unwrap().name, name);
        }
        assert!(reg.entry_by_index(-1).is_none());
        assert!(reg.entry_by_index(reg.len() as i32).is_none());
    }

    #[test]
    fn eva_registry_preserves_physical_dialog_order_and_one_name_index() {
        let ini = IniFile::from_str(
            "[DialogList]\n9=FIRST\n2=SECOND\n3=first\n0=THIRD\n\
             [FIRST]\nRussian=one\n[SECOND]\nRussian=two\n[THIRD]\nRussian=three\n",
        );
        let registry = EvaRegistry::from_ini(&ini);
        assert_eq!(registry.len(), 3);
        for (index, entry) in registry.entries.iter().enumerate() {
            assert_eq!(registry.index_of(&entry.name), Some(index as i32));
            assert_eq!(registry.entry(&entry.name), Some(entry));
        }
        assert_eq!(registry.entry_by_index(0).unwrap().name, "FIRST");
        assert_eq!(registry.entry_by_index(1).unwrap().name, "SECOND");
        assert_eq!(registry.entry_by_index(2).unwrap().name, "THIRD");
        assert_eq!(registry.index_of("second"), Some(1));
        assert!(registry.index_of(" SECOND").is_none());
        assert!(registry.index_of("SECOND ").is_none());
    }

    #[test]
    fn eva_side_column_follows_the_native_side_index_select() {
        assert_eq!(EvaSide::from_voice_index(-1), EvaSide::Yuri);
        assert_eq!(EvaSide::from_voice_index(0), EvaSide::Allied);
        assert_eq!(EvaSide::from_voice_index(1), EvaSide::Russian);
        assert_eq!(EvaSide::from_voice_index(2), EvaSide::Yuri);
        assert_eq!(EvaSide::from_voice_index(7), EvaSide::Yuri);
    }

    #[test]
    fn waypoint_cue_literal_sound_ordinals_follow_first_registration_with_duplicates() {
        let registry = SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n42=First\n0=Second\n99=FIRST\n3=Third\n[First]\nSounds=a\n[Second]\nSounds=b\n[Third]\nSounds=c\n",
        ));
        for (index, name) in [(0, "First"), (1, "Second"), (2, "Third")] {
            assert_eq!(registry.entry_by_index(index).unwrap().id, name);
            assert!(std::ptr::eq(
                registry.entry_by_index(index).unwrap(),
                registry.get(name).unwrap()
            ));
        }
        assert_eq!(registry.entry_by_index(0).unwrap().sounds, ["a", "a"]);
        assert!(registry.entry_by_index(-1).is_none());
        assert!(registry.entry_by_index(3).is_none());
    }
}
