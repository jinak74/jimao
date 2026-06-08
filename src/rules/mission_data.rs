use crate::rules::ini_parser::IniFile;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MISSION_COUNT: usize = 32;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(u16)]
pub enum MissionType {

    #[default]
    None = 0xFF,
    Sleep = 0,
    Attack = 1,
    Move = 2,

    QMove = 3,
    Retreat = 4,
    Guard = 5,
    Sticky = 6,
    Enter = 7,
    Capture = 8,

    Eaten = 9,
    Harvest = 10,
    AreaGuard = 11,
    Return = 12,
    Stop = 13,

    Ambush = 14,
    Hunt = 15,
    Unload = 16,
    Sabotage = 17,
    Construction = 18,
    Selling = 19,
    Repair = 20,

    Rescue = 21,
    Missile = 22,
    Harmless = 23,
    Open = 24,
    Patrol = 25,
    ParadropApproach = 26,
    ParadropOverfly = 27,

    Deliberate = 28,

    AttackMove = 29,
    SpyplaneApproach = 30,
    SpyplaneOverfly = 31,
}

impl MissionType {

    #[inline]
    pub fn id(self) -> u8 {
        self as u8
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn dispatch_id(self) -> u8 {
        self as u8
    }

    pub fn from_id(id: u8) -> Option<Self> {
        Some(match id {
            0 => Self::Sleep,
            1 => Self::Attack,
            2 => Self::Move,
            3 => Self::QMove,
            4 => Self::Retreat,
            5 => Self::Guard,
            6 => Self::Sticky,
            7 => Self::Enter,
            8 => Self::Capture,
            9 => Self::Eaten,
            10 => Self::Harvest,
            11 => Self::AreaGuard,
            12 => Self::Return,
            13 => Self::Stop,
            14 => Self::Ambush,
            15 => Self::Hunt,
            16 => Self::Unload,
            17 => Self::Sabotage,
            18 => Self::Construction,
            19 => Self::Selling,
            20 => Self::Repair,
            21 => Self::Rescue,
            22 => Self::Missile,
            23 => Self::Harmless,
            24 => Self::Open,
            25 => Self::Patrol,
            26 => Self::ParadropApproach,
            27 => Self::ParadropOverfly,
            28 => Self::Deliberate,
            29 => Self::AttackMove,
            30 => Self::SpyplaneApproach,
            31 => Self::SpyplaneOverfly,
            _ => return None,
        })
    }

    pub fn ini_section(self) -> &'static str {
        match self {
            Self::Sleep => "Sleep",
            Self::Attack => "Attack",
            Self::Move => "Move",
            Self::QMove => "QMove",
            Self::Retreat => "Retreat",
            Self::Guard => "Guard",
            Self::Sticky => "Sticky",
            Self::Enter => "Enter",
            Self::Capture => "Capture",
            Self::Eaten => "Eaten",
            Self::Harvest => "Harvest",
            Self::AreaGuard => "Area Guard",
            Self::Return => "Return",
            Self::Stop => "Stop",
            Self::Ambush => "Ambush",
            Self::Hunt => "Hunt",
            Self::Unload => "Unload",
            Self::Sabotage => "Sabotage",
            Self::Construction => "Construction",
            Self::Selling => "Selling",
            Self::Repair => "Repair",
            Self::Rescue => "Rescue",
            Self::Missile => "Missile",
            Self::Harmless => "Harmless",
            Self::Open => "Open",
            Self::Patrol => "Patrol",
            Self::ParadropApproach => "Paradrop Approach",
            Self::ParadropOverfly => "Paradrop Overfly",
            Self::Deliberate => "Wait",
            Self::AttackMove => "Attack Move",
            Self::SpyplaneApproach => "Spyplane Approach",
            Self::SpyplaneOverfly => "Spyplane Overfly",
            Self::None => "None",
        }
    }

    pub fn all() -> impl Iterator<Item = MissionType> {
        (0u8..MISSION_COUNT as u8).filter_map(MissionType::from_id)
    }

    pub fn from_map_name(name: &str) -> Option<MissionType> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        MissionType::all().find(|mission| mission.ini_section().eq_ignore_ascii_case(name))
    }
}

const FRAMES_PER_MINUTE: f64 = 900.0;

const CONSTRUCTED_RATE_MINUTES: f64 = 0.016;

#[inline]
fn rate_to_frames(minutes: f64) -> i32 {

    use crate::util::native_x87::{MaskedX87Chop53, NativeF64Bits};
    MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(
        (minutes * FRAMES_PER_MINUTE).to_bits(),
    )))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MissionControlEntry {

    pub rate_frames: i32,

    pub aa_rate_frames: i32,

    pub no_threat: bool,

    pub zombie: bool,

    pub recruitable: bool,

    pub paralyzed: bool,

    pub retaliate: bool,

    pub scatter: bool,
}

impl Default for MissionControlEntry {

    fn default() -> Self {
        Self {
            rate_frames: rate_to_frames(CONSTRUCTED_RATE_MINUTES),
            aa_rate_frames: rate_to_frames(CONSTRUCTED_RATE_MINUTES),
            no_threat: false,
            zombie: false,
            recruitable: true,
            paralyzed: false,
            retaliate: true,
            scatter: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissionControl {
    entries: BTreeMap<MissionType, MissionControlEntry>,
}

impl MissionControl {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_native_rate_frames_for_test(&mut self, mission: MissionType, frames: i32) {
        self.entries.get_mut(&mission).unwrap().rate_frames = frames;
    }

    pub fn from_ini(ini: &IniFile) -> Self {
        let mut entries = BTreeMap::new();
        for mission in MissionType::all() {
            let mut entry = MissionControlEntry::default();
            if let Some(section) = ini.section(mission.ini_section()) {
                entry.no_threat = section.read_bool("NoThreat", entry.no_threat);
                entry.zombie = section.read_bool("Zombie", entry.zombie);
                entry.recruitable = section.read_bool("Recruitable", entry.recruitable);
                entry.paralyzed = section.read_bool("Paralyzed", entry.paralyzed);
                entry.retaliate = section.read_bool("Retaliate", entry.retaliate);
                entry.scatter = section.read_bool("Scatter", entry.scatter);

                entry.rate_frames =
                    rate_to_frames(section.read_double("Rate", CONSTRUCTED_RATE_MINUTES));

                entry.aa_rate_frames = match section.read_double("AARate", 0.0) {
                    0.0 => entry.rate_frames,
                    aa => rate_to_frames(aa),
                };
            } else {
                entry.aa_rate_frames = entry.rate_frames;
            }
            entries.insert(mission, entry);
        }
        Self { entries }
    }

    #[inline]
    pub fn entry(&self, mission: MissionType) -> Option<&MissionControlEntry> {
        self.entries.get(&mission)
    }

    #[inline]
    pub fn rate_frames(&self, mission: MissionType) -> i32 {
        self.entries.get(&mission).map_or(0, |e| e.rate_frames)
    }

    #[inline]
    pub fn aa_rate_frames(&self, mission: MissionType) -> i32 {
        self.entries.get(&mission).map_or(0, |e| e.aa_rate_frames)
    }

    #[cfg(test)]
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod mission_type_tests {
    use super::*;

    #[test]
    fn spaced_section_names_keep_their_space() {
        assert_eq!(MissionType::AreaGuard.ini_section(), "Area Guard");
        assert_eq!(
            MissionType::ParadropApproach.ini_section(),
            "Paradrop Approach"
        );
        assert_eq!(
            MissionType::ParadropOverfly.ini_section(),
            "Paradrop Overfly"
        );
        assert_eq!(MissionType::AttackMove.ini_section(), "Attack Move");
        assert_eq!(
            MissionType::SpyplaneApproach.ini_section(),
            "Spyplane Approach"
        );
        assert_eq!(
            MissionType::SpyplaneOverfly.ini_section(),
            "Spyplane Overfly"
        );
    }

    #[test]
    fn map_name_round_trips_every_mission() {
        for mission in MissionType::all() {
            assert_eq!(
                MissionType::from_map_name(mission.ini_section()),
                Some(mission),
                "{mission:?} did not round-trip through its map name"
            );
            assert_eq!(
                MissionType::from_map_name(&mission.ini_section().to_ascii_lowercase()),
                Some(mission),
                "{mission:?} map name is not case-insensitive"
            );
        }
    }

    #[test]
    fn map_name_resolves_the_spaced_and_renamed_entries() {
        assert_eq!(
            MissionType::from_map_name("Area Guard"),
            Some(MissionType::AreaGuard)
        );
        assert_eq!(
            MissionType::from_map_name("attack move"),
            Some(MissionType::AttackMove)
        );
        assert_eq!(
            MissionType::from_map_name("Wait"),
            Some(MissionType::Deliberate)
        );

        assert_eq!(MissionType::from_map_name("AreaGuard"), None);
        assert_eq!(MissionType::from_map_name("Deliberate"), None);
    }

    #[test]
    fn unknown_map_name_is_the_idle_sentinel() {
        assert_eq!(MissionType::from_map_name("Wibble"), None);
        assert_eq!(MissionType::from_map_name(""), None);
        assert_eq!(MissionType::from_map_name("   "), None);

        assert_eq!(MissionType::from_map_name("None"), None);
        assert_eq!(
            MissionType::from_map_name("Sleep"),
            Some(MissionType::Sleep)
        );
    }

    #[test]
    fn section_names_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for mission in MissionType::all() {
            assert!(
                seen.insert(mission.ini_section()),
                "duplicate section name for {mission:?}"
            );
        }
        assert_eq!(seen.len(), MISSION_COUNT);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod mission_control_tests {
    use super::*;

    fn ini(text: &str) -> IniFile {
        IniFile::from_str(text)
    }

    #[test]
    fn rate_to_frames_uses_900_per_minute() {
        assert_eq!(rate_to_frames(1.0), 900);
        assert_eq!(rate_to_frames(0.016), 14);

        assert_eq!(rate_to_frames(0.030), 27);
        assert_eq!(rate_to_frames(0.040), 36);

        assert_eq!(rate_to_frames(0.0206), 18);
    }

    #[test]
    fn aarate_absent_copies_rate_present_overrides() {
        let mc =
            MissionControl::from_ini(&ini("[Move]\nRate=.016\n[Guard]\nRate=.030\nAARate=.016\n"));
        let mv = mc.entry(MissionType::Move).unwrap();
        assert_eq!(mv.rate_frames, 14);
        assert_eq!(mv.aa_rate_frames, 14);
        let gd = mc.entry(MissionType::Guard).unwrap();
        assert_eq!(gd.rate_frames, 26);
        assert_eq!(gd.aa_rate_frames, 14);
    }

    #[test]
    fn stock_rates_go_through_the_f32_widening() {
        for (section, mission, widened, exact_f64) in [
            ("Guard", MissionType::Guard, 26i32, 27i32),
            ("Area Guard", MissionType::AreaGuard, 35, 36),
            ("Repair", MissionType::Repair, 71, 72),
        ] {
            let raw = match mission {
                MissionType::Guard => ".030",
                MissionType::AreaGuard => ".040",
                _ => ".08",
            };
            let mc = MissionControl::from_ini(&ini(&format!("[{section}]\nRate={raw}\n")));
            assert_eq!(
                mc.rate_frames(mission),
                widened,
                "[{section}] Rate={raw} must widen through f32"
            );
            assert_eq!(
                rate_to_frames(raw.parse::<f64>().unwrap()),
                exact_f64,
                "and an f64 parse would have given one frame more"
            );
        }

        for (raw, frames) in [(".016", 14i32), (".032", 28), (".1", 90), ("1", 900)] {
            let mc = MissionControl::from_ini(&ini(&format!("[Move]\nRate={raw}\n")));
            assert_eq!(mc.rate_frames(MissionType::Move), frames);
        }
    }

    #[test]
    fn explicit_zero_aarate_copies_rate() {
        let mc = MissionControl::from_ini(&ini("[Guard]\nRate=.030\nAARate=0\n"));
        let gd = mc.entry(MissionType::Guard).unwrap();
        assert_eq!(gd.aa_rate_frames, gd.rate_frames);
        assert_eq!(gd.aa_rate_frames, 26);
    }

    #[test]
    fn no_carry_forward_between_missions() {

        let mc = MissionControl::from_ini(&ini("[Guard]\nRate=.030\nAARate=.016\n"));
        let stop = mc.entry(MissionType::Stop).unwrap();
        assert_eq!(stop.rate_frames, 14);
        assert_eq!(stop.aa_rate_frames, 14);
        assert!(stop.recruitable);
        assert!(stop.retaliate);
        assert!(stop.scatter);
    }

    #[test]
    fn constructed_rate_is_fourteen_frames_not_zero() {

        assert_eq!(rate_to_frames(CONSTRUCTED_RATE_MINUTES), 14);

        let absent_section = MissionControl::from_ini(&ini("[Guard]\nRate=.030\nAARate=.016\n"));
        for mission in [
            MissionType::ParadropApproach,
            MissionType::ParadropOverfly,
            MissionType::Deliberate,
            MissionType::AttackMove,
            MissionType::SpyplaneApproach,
            MissionType::SpyplaneOverfly,
        ] {
            let entry = absent_section.entry(mission).unwrap();
            assert_eq!(entry.rate_frames, 14, "{mission:?} Rate");
            assert_eq!(entry.aa_rate_frames, 14, "{mission:?} AARate");
        }

        let rate_less = MissionControl::from_ini(&ini("[Selling]\nNoThreat=yes\nRetaliate=no\n"));
        let selling = rate_less.entry(MissionType::Selling).unwrap();
        assert_eq!(selling.rate_frames, 14);
        assert_eq!(selling.aa_rate_frames, 14);
        assert!(selling.no_threat);
        assert!(!selling.retaliate);
    }

    #[test]
    fn guard_and_area_guard_keep_distinct_rate_and_aa_rate() {

        let mc = MissionControl::from_ini(&ini(
            "[Guard]\nRate=.030\nAARate=.016\n[Area Guard]\nRate=.040\nAARate=.032\n",
        ));
        assert_eq!(mc.rate_frames(MissionType::Guard), 26);
        assert_eq!(mc.aa_rate_frames(MissionType::Guard), 14);

        assert_eq!(mc.rate_frames(MissionType::AreaGuard), 35);
        assert_eq!(mc.aa_rate_frames(MissionType::AreaGuard), 28);
    }

    #[test]
    fn table_is_fully_populated_even_with_empty_ini() {
        let mc = MissionControl::from_ini(&ini(""));
        assert_eq!(mc.len(), MissionType::all().count());
        for m in MissionType::all() {
            assert!(mc.entry(m).is_some(), "missing entry for {m:?}");
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod acceptance_tests {
    use super::*;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn rules_hash_and_enum_wire_values_survive_vocabulary_move() {

        const MISSION_WIRE: &[(MissionType, u16, u32, &str)] = &[
            (MissionType::None, 0x00FF, 0, "\"None\""),
            (MissionType::Sleep, 0, 1, "\"Sleep\""),
            (MissionType::Attack, 1, 2, "\"Attack\""),
            (MissionType::Move, 2, 3, "\"Move\""),
            (MissionType::QMove, 3, 4, "\"QMove\""),
            (MissionType::Retreat, 4, 5, "\"Retreat\""),
            (MissionType::Guard, 5, 6, "\"Guard\""),
            (MissionType::Sticky, 6, 7, "\"Sticky\""),
            (MissionType::Enter, 7, 8, "\"Enter\""),
            (MissionType::Capture, 8, 9, "\"Capture\""),
            (MissionType::Eaten, 9, 10, "\"Eaten\""),
            (MissionType::Harvest, 10, 11, "\"Harvest\""),
            (MissionType::AreaGuard, 11, 12, "\"AreaGuard\""),
            (MissionType::Return, 12, 13, "\"Return\""),
            (MissionType::Stop, 13, 14, "\"Stop\""),
            (MissionType::Ambush, 14, 15, "\"Ambush\""),
            (MissionType::Hunt, 15, 16, "\"Hunt\""),
            (MissionType::Unload, 16, 17, "\"Unload\""),
            (MissionType::Sabotage, 17, 18, "\"Sabotage\""),
            (MissionType::Construction, 18, 19, "\"Construction\""),
            (MissionType::Selling, 19, 20, "\"Selling\""),
            (MissionType::Repair, 20, 21, "\"Repair\""),
            (MissionType::Rescue, 21, 22, "\"Rescue\""),
            (MissionType::Missile, 22, 23, "\"Missile\""),
            (MissionType::Harmless, 23, 24, "\"Harmless\""),
            (MissionType::Open, 24, 25, "\"Open\""),
            (MissionType::Patrol, 25, 26, "\"Patrol\""),
            (
                MissionType::ParadropApproach,
                26,
                27,
                "\"ParadropApproach\"",
            ),
            (MissionType::ParadropOverfly, 27, 28, "\"ParadropOverfly\""),
            (MissionType::Deliberate, 28, 29, "\"Deliberate\""),
            (MissionType::AttackMove, 29, 30, "\"AttackMove\""),
            (
                MissionType::SpyplaneApproach,
                30,
                31,
                "\"SpyplaneApproach\"",
            ),
            (MissionType::SpyplaneOverfly, 31, 32, "\"SpyplaneOverfly\""),
        ];

        for &(mission, native_discriminant, serde_variant_index, json) in MISSION_WIRE {
            assert_eq!(
                mission as u16, native_discriminant,
                "{mission:?} discriminant"
            );
            assert_eq!(
                crate::util::save_codec::serialize(&mission).expect("serialize mission selector"),
                serde_variant_index.to_le_bytes(),
                "{mission:?} bincode declaration index"
            );
            assert_eq!(
                serde_json::to_string(&mission).expect("serialize mission selector as JSON"),
                json,
                "{mission:?} JSON variant name"
            );
        }

        let entry = MissionControlEntry {
            rate_frames: 0x0102_0304,
            aa_rate_frames: 0x1112_1314,
            no_threat: true,
            zombie: false,
            recruitable: true,
            paralyzed: false,
            retaliate: true,
            scatter: false,
        };
        assert_eq!(
            crate::util::save_codec::serialize(&entry).expect("serialize mission control entry"),
            [
                0x04, 0x03, 0x02, 0x01, 0x14, 0x13, 0x12, 0x11, 1, 0, 1, 0, 1, 0,
            ]
        );
        assert_eq!(
            serde_json::to_string(&entry).expect("serialize mission control entry as JSON"),
            "{\"rate_frames\":16909060,\"aa_rate_frames\":286397204,\"no_threat\":true,\"zombie\":false,\"recruitable\":true,\"paralyzed\":false,\"retaliate\":true,\"scatter\":false}"
        );

        const RULES_SOURCE: &str = "[Guard]\nRate=.030\nAARate=.016\nRetaliate=yes\n\
                                    [Area Guard]\nRate=.040\nAARate=.032\nScatter=no\n";
        const EXPECTED_INI_HASH: u64 = 0xA71C_F806_E272_F777;
        const EXPECTED_ONE_LAYER_HASH: u64 = 0x8089_23E6_6E4A_EF5B;
        let ini = IniFile::from_str(RULES_SOURCE);
        assert_eq!(ini.content_hash(), EXPECTED_INI_HASH);
        let rules = RuleSet::from_ini(&ini).expect("fixed mission rules source parses");
        assert_eq!(rules.source_ini_hash(), EXPECTED_ONE_LAYER_HASH);
    }
}
