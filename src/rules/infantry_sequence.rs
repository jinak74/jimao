use std::collections::HashMap;

use crate::rules::animation_sequence::{
    FacingSlots, LoopMode, SequenceDef, SequenceKind, SequenceSet,
};
use crate::rules::ini_parser::{IniFile, IniSection};

#[derive(Debug, Clone, Copy)]
pub(crate) struct InfantryActionRecord {
    pub(crate) interruptible: bool,
    pub(crate) frame_delay: u8,
}

const INFANTRY_ACTIONS: [InfantryActionRecord; 42] = [
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 0,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 0,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 6,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 2,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: false,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 4,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 6,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 3,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
    InfantryActionRecord {
        interruptible: true,
        frame_delay: 1,
    },
];

pub const DO_STRUGGLE: i32 = 42;

const STRUGGLE_ACTION: InfantryActionRecord = InfantryActionRecord {
    interruptible: false,
    frame_delay: 3,
};

pub(crate) fn action_record(action: i32) -> Option<&'static InfantryActionRecord> {
    if action == DO_STRUGGLE {
        return Some(&STRUGGLE_ACTION);
    }
    usize::try_from(action)
        .ok()
        .and_then(|index| INFANTRY_ACTIONS.get(index))
}

const NORMALIZED_ACTIONS: [u8; 6] = [0x09, 0x0A, 0x12, 0x13, 0x17, 0x20];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FacingHint {
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    NW,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Default,
)]
pub struct InfantrySequenceEntry {

    pub start_frame: i32,

    pub frames_per_facing: i32,

    pub facings: i32,

    pub facing_hint: Option<FacingHint>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct InfantrySequenceBank {
    records: Vec<InfantrySequenceEntry>,
    sounds: Vec<Vec<SequenceSoundIndex>>,

    struggle: InfantrySequenceEntry,
}

impl std::hash::Hash for InfantrySequenceBank {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.records.hash(state);
        self.sounds.hash(state);
        if self.struggle != InfantrySequenceEntry::default() {
            self.struggle.hash(state);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct SequenceSoundIndex {
    frame: i32,
    index: i32,
}

impl Default for InfantrySequenceBank {
    fn default() -> Self {
        Self {
            records: vec![InfantrySequenceEntry::default(); 42],
            sounds: vec![Vec::new(); 42],
            struggle: InfantrySequenceEntry::default(),
        }
    }
}

impl InfantrySequenceBank {
    pub(crate) fn read_pass(
        &mut self,
        art: &IniFile,
        image: &str,
        sounds: &crate::rules::sound_ini::SoundRegistry,
    ) {
        let name = art
            .section_or_empty(image)
            .read_string("Sequence", "", 0x20);
        if name.is_empty() {
            return;
        }
        let section = art.section_or_empty(&name);
        for (action, key) in NATIVE_SEQUENCE_NAMES.iter().enumerate() {
            self.records[action] = read_sequence(section, key, self.records[action]);

            let value = section.read_string(&format!("{key}Sounds"), "", 0x20);
            let mut tokens = crate::rules::ini_value::strtok(&value, &[' ', ',', '\t']);
            while let Some(frame) = tokens.next() {
                let Some(name) = tokens.next() else { break };
                let frame = crate::rules::ini_value::crt_atoi(frame);
                if let Some(index) = sounds.index_of(name)
                    && self.sounds[action].len() < 2
                {
                    self.sounds[action].push(SequenceSoundIndex { frame, index });
                }
            }
        }

        self.struggle = read_sequence(section, "Struggle", self.struggle);
    }

    pub(crate) fn sequence_set(&self) -> SequenceSet {
        let records: std::borrow::Cow<'_, [InfantrySequenceEntry]> =
            if self.struggle == InfantrySequenceEntry::default() {
                self.records.as_slice().into()
            } else {

                let mut records = self.records.clone();
                records.push(self.struggle);
                records.into()
            };
        if records
            .iter()
            .all(|record| *record == InfantrySequenceEntry::default())
        {

            return crate::rules::animation_sequence::default_infantry_sequences();
        }
        build_sequence_set_from_records(&records)
    }

    pub(crate) fn bound_sounds(
        &self,
        catalog: &crate::rules::sound_ini::SoundRegistry,
    ) -> Vec<SequenceSound> {
        self.sounds
            .iter()
            .enumerate()
            .flat_map(|(action, slots)| {
                slots.iter().filter_map(move |slot| {
                    Some(SequenceSound {
                        action: action as u8,
                        frame: slot.frame,
                        sound_id: catalog.entry_by_index(slot.index)?.id.clone(),
                    })
                })
            })
            .collect()
    }

    pub(crate) fn valid_saved_state(&self) -> bool {
        self.records.len() == 42
            && self.sounds.len() == 42
            && self
                .sounds
                .iter()
                .all(|slots| slots.len() <= 2 && slots.iter().all(|slot| slot.index >= 0))
    }
}

pub(crate) const NATIVE_SEQUENCE_NAMES: [&str; 42] = [
    "Ready",
    "Guard",
    "Prone",
    "Walk",
    "FireUp",
    "Down",
    "Crawl",
    "Up",
    "FireProne",
    "Idle1",
    "Idle2",
    "Die1",
    "Die2",
    "Die3",
    "Die4",
    "Die5",
    "Tread",
    "Swim",
    "WetIdle1",
    "WetIdle2",
    "WetDie1",
    "WetDie2",
    "WetAttack",
    "Hover",
    "Fly",
    "Tumble",
    "FireFly",
    "Deploy",
    "Deployed",
    "DeployedFire",
    "DeployedIdle",
    "Undeploy",
    "Cheer",
    "Paradrop",
    "AirDeathStart",
    "AirDeathFalling",
    "AirDeathFinish",
    "Panic",
    "Shovel",
    "Carry",
    "SecondaryFire",
    "SecondaryProne",
];

#[derive(Debug, Clone)]
pub struct InfantrySequenceDef {

    pub entries: HashMap<String, InfantrySequenceEntry>,
}

pub type InfantrySequenceRegistry = HashMap<String, InfantrySequenceDef>;

#[cfg(any(test, feature = "test-support"))]
pub fn parse_sequence_value(value: &str) -> Option<InfantrySequenceEntry> {
    let mut section = IniSection::new(String::new());
    section.set("K", value);
    section.read_name("K", 0x20)?;
    Some(read_sequence(
        &section,
        "K",
        InfantrySequenceEntry::default(),
    ))
}

pub(crate) fn read_sequence(
    section: &IniSection,
    key: &str,
    record: InfantrySequenceEntry,
) -> InfantrySequenceEntry {
    section.read_string_with(key, 0x20, record, |mut record, value| {
        let mut bytes = value.as_bytes();
        let slots = [
            &mut record.start_frame,
            &mut record.frames_per_facing,
            &mut record.facings,
        ];
        let scanned = slots.into_iter().all(|slot| {
            let Some(value) = crate::rules::ini_value::scan_decimal_i32(&mut bytes) else {
                return false;
            };
            *slot = value;
            let comma = bytes.first() == Some(&b',');
            if comma {
                bytes = &bytes[1..];
            }
            comma
        });
        if !scanned {
            return record;
        }
        let token = bytes
            .split(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 11 | 12))
            .find(|token| !token.is_empty())
            .unwrap_or_default();
        if let Ok(token) = std::str::from_utf8(token)
            && let Some(hint) = parse_facing_hint(token)
        {
            record.facing_hint = Some(hint);
        }
        record
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SequenceSound {
    pub action: u8,
    pub frame: i32,
    pub sound_id: String,
}

fn parse_facing_hint(s: &str) -> Option<FacingHint> {
    match s {
        "N" => Some(FacingHint::N),
        "NE" => Some(FacingHint::NE),
        "E" => Some(FacingHint::E),
        "SE" => Some(FacingHint::SE),
        "S" => Some(FacingHint::S),
        "SW" => Some(FacingHint::SW),
        "W" => Some(FacingHint::W),
        "NW" => Some(FacingHint::NW),
        _ => None,
    }
}

pub(crate) fn completion_facing(hint: Option<FacingHint>) -> Option<u8> {
    match hint {
        Some(FacingHint::N) => Some(0),
        Some(FacingHint::NE) => Some(32),
        Some(FacingHint::E) => Some(64),
        Some(FacingHint::SE) => Some(96),
        Some(FacingHint::S) => Some(128),
        Some(FacingHint::SW) => Some(160),
        Some(FacingHint::W) => Some(192),
        Some(FacingHint::NW) => Some(224),
        None => None,
    }
}

pub fn parse_infantry_sequence_registry(ini: &IniFile) -> InfantrySequenceRegistry {
    let mut registry: InfantrySequenceRegistry = HashMap::new();

    for section_name in ini.section_names() {
        let section = match ini.section(section_name) {
            Some(s) => s,
            None => continue,
        };

        let mut entries: HashMap<String, InfantrySequenceEntry> = HashMap::new();

        for key in NATIVE_SEQUENCE_NAMES {
            if !section.is_present(key) {
                continue;
            }
            let entry = read_sequence(section, key, InfantrySequenceEntry::default());
            entries.insert(key.to_ascii_uppercase(), entry);
        }

        if !entries.is_empty() {
            registry.insert(section_name.to_uppercase(), InfantrySequenceDef { entries });
        }
    }

    log::info!(
        "InfantrySequenceRegistry: {} sequence definitions loaded from art.ini",
        registry.len()
    );
    registry
}

pub fn sequence_kind_from_ini_key(key: &str) -> Option<SequenceKind> {
    if key.is_ascii() && key.len() <= 64 {
        let mut buffer = [0u8; 64];
        let len = key.len();
        buffer[..len].copy_from_slice(key.as_bytes());
        buffer[..len].make_ascii_uppercase();
        let upper = std::str::from_utf8(&buffer[..len]).unwrap_or("");
        return sequence_kind_from_upper(upper);
    }
    sequence_kind_from_upper(&key.to_uppercase())
}

fn sequence_kind_from_upper(key: &str) -> Option<SequenceKind> {
    match key {
        "READY" | "GUARD" => Some(SequenceKind::Stand),
        "WALK" => Some(SequenceKind::Walk),
        "PRONE" => Some(SequenceKind::Prone),
        "CRAWL" => Some(SequenceKind::Crawl),
        "FIREUP" => Some(SequenceKind::Attack),
        "FIREPRONE" => Some(SequenceKind::FireProne),
        "DOWN" => Some(SequenceKind::Down),
        "UP" => Some(SequenceKind::Up),
        "IDLE1" => Some(SequenceKind::Idle1),
        "IDLE2" => Some(SequenceKind::Idle2),
        "DIE1" => Some(SequenceKind::Die1),
        "DIE2" => Some(SequenceKind::Die2),
        "DIE3" => Some(SequenceKind::Die3),
        "DIE4" => Some(SequenceKind::Die4),
        "DIE5" => Some(SequenceKind::Die5),
        "CHEER" => Some(SequenceKind::Cheer),
        "PARADROP" => Some(SequenceKind::Paradrop),
        "PANIC" => Some(SequenceKind::Panic),
        "DEPLOY" => Some(SequenceKind::Deploy),
        "UNDEPLOY" => Some(SequenceKind::Undeploy),
        "DEPLOYED" => Some(SequenceKind::Deployed),
        "DEPLOYEDFIRE" => Some(SequenceKind::DeployedFire),
        "DEPLOYEDIDLE" => Some(SequenceKind::DeployedIdle),
        "SECONDARYFIRE" => Some(SequenceKind::SecondaryFire),
        "SECONDARYPRONE" => Some(SequenceKind::SecondaryProne),
        "SWIM" => Some(SequenceKind::Swim),
        "FLY" => Some(SequenceKind::Fly),
        "FIREFLY" => Some(SequenceKind::FireFly),
        "HOVER" => Some(SequenceKind::Hover),
        "TREAD" => Some(SequenceKind::Tread),
        "WETATTACK" => Some(SequenceKind::WetAttack),
        "WETIDLE1" => Some(SequenceKind::WetIdle1),
        "WETIDLE2" => Some(SequenceKind::WetIdle2),
        "SHOVEL" => Some(SequenceKind::Shovel),
        "AIRDEATHSTART" => Some(SequenceKind::AirDeathStart),
        "AIRDEATHFALLING" => Some(SequenceKind::AirDeathFalling),
        "AIRDEATHFINISH" => Some(SequenceKind::AirDeathFinish),
        _ => None,
    }
}

pub(crate) fn action_id(kind: SequenceKind) -> u8 {
    match kind {
        SequenceKind::Stand => 0,
        SequenceKind::Prone => 2,
        SequenceKind::Walk => 3,
        SequenceKind::Attack => 4,
        SequenceKind::Down => 5,
        SequenceKind::Crawl => 6,
        SequenceKind::Up => 7,
        SequenceKind::FireProne => 8,
        SequenceKind::Idle1 => 9,
        SequenceKind::Idle2 => 10,
        SequenceKind::Die1 => 11,
        SequenceKind::Die2 => 12,
        SequenceKind::Die3 => 13,
        SequenceKind::Die4 => 14,
        SequenceKind::Die5 => 15,
        SequenceKind::Tread => 16,
        SequenceKind::Swim => 17,
        SequenceKind::WetIdle1 => 18,
        SequenceKind::WetIdle2 => 19,
        SequenceKind::WetAttack => 22,
        SequenceKind::Hover => 23,
        SequenceKind::Fly => 24,
        SequenceKind::FireFly => 26,
        SequenceKind::Deploy => 27,
        SequenceKind::Deployed => 28,
        SequenceKind::DeployedFire => 29,
        SequenceKind::DeployedIdle => 30,
        SequenceKind::Undeploy => 31,
        SequenceKind::Cheer => 32,
        SequenceKind::Paradrop => 33,
        SequenceKind::Panic => 37,
        SequenceKind::Shovel => 38,
        SequenceKind::AirDeathStart => 34,
        SequenceKind::AirDeathFalling => 35,
        SequenceKind::AirDeathFinish => 36,
        SequenceKind::SecondaryFire => 40,
        SequenceKind::SecondaryProne => 41,
    }
}

pub(crate) fn action_kind(action: i32) -> Option<SequenceKind> {
    Some(match action {
        0 => SequenceKind::Stand,
        2 => SequenceKind::Prone,
        3 => SequenceKind::Walk,
        4 => SequenceKind::Attack,
        5 => SequenceKind::Down,
        6 => SequenceKind::Crawl,
        7 => SequenceKind::Up,
        8 => SequenceKind::FireProne,
        9 => SequenceKind::Idle1,
        10 => SequenceKind::Idle2,
        11 => SequenceKind::Die1,
        12 => SequenceKind::Die2,
        13 => SequenceKind::Die3,
        14 => SequenceKind::Die4,
        15 => SequenceKind::Die5,
        16 => SequenceKind::Tread,
        17 => SequenceKind::Swim,
        18 => SequenceKind::WetIdle1,
        19 => SequenceKind::WetIdle2,
        22 => SequenceKind::WetAttack,
        23 => SequenceKind::Hover,
        24 => SequenceKind::Fly,
        26 => SequenceKind::FireFly,
        27 => SequenceKind::Deploy,
        28 => SequenceKind::Deployed,
        29 => SequenceKind::DeployedFire,
        30 => SequenceKind::DeployedIdle,
        31 => SequenceKind::Undeploy,
        32 => SequenceKind::Cheer,
        33 => SequenceKind::Paradrop,
        37 => SequenceKind::Panic,
        34 => SequenceKind::AirDeathStart,
        35 => SequenceKind::AirDeathFalling,
        36 => SequenceKind::AirDeathFinish,
        38 => SequenceKind::Shovel,
        40 => SequenceKind::SecondaryFire,
        41 => SequenceKind::SecondaryProne,
        _ => return None,
    })
}

fn action_timing(kind: SequenceKind) -> (u16, bool) {
    let id = action_id(kind);
    (
        u16::from(INFANTRY_ACTIONS[id as usize].frame_delay),
        NORMALIZED_ACTIONS.contains(&id),
    )
}

fn default_loop_mode(kind: SequenceKind) -> LoopMode {
    match kind {
        SequenceKind::Stand
        | SequenceKind::Walk
        | SequenceKind::Crawl
        | SequenceKind::Prone
        | SequenceKind::Deployed
        | SequenceKind::Panic
        | SequenceKind::Swim
        | SequenceKind::Fly
        | SequenceKind::Hover
        | SequenceKind::Tread
        | SequenceKind::Shovel => LoopMode::Loop,
        SequenceKind::Die1
        | SequenceKind::Die2
        | SequenceKind::Die3
        | SequenceKind::Die4
        | SequenceKind::Die5
        | SequenceKind::Paradrop => LoopMode::HoldLast,
        SequenceKind::Attack
        | SequenceKind::FireProne
        | SequenceKind::SecondaryFire
        | SequenceKind::SecondaryProne => LoopMode::TransitionTo(SequenceKind::Stand),
        SequenceKind::DeployedFire => LoopMode::TransitionTo(SequenceKind::Deployed),
        SequenceKind::FireFly => LoopMode::TransitionTo(SequenceKind::Fly),
        SequenceKind::WetAttack => LoopMode::TransitionTo(SequenceKind::Swim),
        SequenceKind::Idle1 | SequenceKind::Idle2 | SequenceKind::Cheer => {
            LoopMode::TransitionTo(SequenceKind::Stand)
        }
        SequenceKind::DeployedIdle => LoopMode::TransitionTo(SequenceKind::Deployed),
        SequenceKind::WetIdle1 | SequenceKind::WetIdle2 => {
            LoopMode::TransitionTo(SequenceKind::Swim)
        }
        SequenceKind::Down => LoopMode::TransitionTo(SequenceKind::Prone),
        SequenceKind::Up | SequenceKind::Undeploy => LoopMode::TransitionTo(SequenceKind::Stand),
        SequenceKind::Deploy => LoopMode::TransitionTo(SequenceKind::Deployed),

        SequenceKind::AirDeathStart
        | SequenceKind::AirDeathFalling
        | SequenceKind::AirDeathFinish => LoopMode::HoldLast,
    }
}

const INFANTRY_FACINGS: u8 = 8;

pub fn build_sequence_set(def: &InfantrySequenceDef) -> SequenceSet {
    let records: Vec<_> = NATIVE_SEQUENCE_NAMES
        .iter()
        .map(|name| {
            crate::util::native_string::with_ascii_uppercase(name, |key| {
                def.entries.get(key).copied().unwrap_or_default()
            })
        })
        .collect();
    build_sequence_set_from_records(&records)
}

fn build_sequence_set_from_records(records: &[InfantrySequenceEntry]) -> SequenceSet {
    let mut set: SequenceSet = SequenceSet::new();

    set.set_infantry_actions(records.to_vec());
    for (key, entry) in NATIVE_SEQUENCE_NAMES.iter().zip(records) {

        if *key == "Guard" {
            continue;
        }
        let kind: SequenceKind = match sequence_kind_from_ini_key(key) {
            Some(k) => k,
            None => continue,
        };

        if set.get(&kind).is_some() {
            continue;
        }

        let (Ok(start_frame), Ok(frame_count), Ok(stride)) = (
            u16::try_from(entry.start_frame),
            u16::try_from(entry.frames_per_facing),
            u16::try_from(entry.facings),
        ) else {
            continue;
        };
        let (facings, facing_multiplier): (u8, u16) = if entry.facings == 0 {
            (1, 0)
        } else {
            (INFANTRY_FACINGS, stride)
        };

        let (frame_delay, normalized) = action_timing(kind);
        set.insert(
            kind,
            SequenceDef {
                start_frame,
                frame_count,
                facings,
                facing_multiplier,
                frame_delay,
                normalized,
                completion_facing: completion_facing(entry.facing_hint),
                loop_mode: default_loop_mode(kind),
                facing_slots: FacingSlots::InfantryTable,
            },
        );
    }

    set
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "infantry_sequence_tests.rs"]
mod tests;

pub(crate) fn scatter_allowed_by_doing(doing: i32) -> Option<bool> {
    if doing == -1 || doing == 31 {
        return Some(true);
    }
    action_record(doing).map(|record| record.interruptible)
}
