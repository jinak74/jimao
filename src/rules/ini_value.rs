#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use super::{IniSection, is_native_none_type_name};
use crate::rules::locomotor_type::SpeedType;
use crate::util::native_x87::{MaskedX87Chop53, NativeF32Bits, NativeF64Bits};

const STRTRIM_MAX: u8 = 0x20;

const COMMA: &[char] = &[','];

const ACTION_NAMES: [&str; 73] = [
    "None",
    "Move",
    "NoMove",
    "Enter",
    "Self",
    "Attack",
    "Harvest",
    "Select",
    "ToggleSelect",
    "Capture",
    "Eaten",
    "Repair",
    "Sell",
    "SellUnit",
    "NoSell",
    "NoRepair",
    "Sabotage",
    "Tote",
    "DontUse2",
    "DontUse3",
    "Nuke",
    "DontUse4",
    "DontUse5",
    "DontUse6",
    "DontUse7",
    "DontUse8",
    "GuardArea",
    "Heal",
    "Damage",
    "GRepair",
    "NoDeploy",
    "NoEnter",
    "NoGRepair",
    "TogglePower",
    "NoTogglePower",
    "EnterTunnel",
    "NoEnterTunnel",
    "IronCurtain",
    "LightningStorm",
    "ChronoSphere",
    "ChronoWarp",
    "ParaDrop",
    "PlaceWaypoint",
    "TibSunBug",
    "EnterWaypointMode",
    "FollowWaypoint",
    "SelectWaypoint",
    "LoopWaypointPath",
    "DragWaypoint",
    "AttackWaypoint",
    "EnterWaypoint",
    "PatrolWaypoint",
    "AreaAttack",
    "IvanBomb",
    "NoIvanBomb",
    "Detonate",
    "DetonateAll",
    "DisarmBomb",
    "SelectNode",
    "AttackSupport",
    "PlaceBeacon",
    "SelectBeacon",
    "AttackMoveNav",
    "AttackMoveTar",
    "Demolish",
    "AmerParaDrop",
    "PsychicDominator",
    "SpyPlane",
    "GeneticConverter",
    "ForceShield",
    "NoForceShield",
    "Airstrike",
    "PsychicReveal",
];

const ABSTRACT_TYPES: &[(&str, i32)] = &[
    ("<none>", 0),
    ("Unit", 1),
    ("Aircraft", 2),
    ("AircraftType", 3),
    ("Anim", 4),
    ("AnimType", 5),
    ("Building", 6),
    ("BuildingType", 7),
    ("Bullet", 8),
    ("BulletType", 9),
    ("Campaign", 10),
    ("Cell", 11),
    ("Factory", 12),
    ("House", 13),
    ("HouseType", 14),
    ("Infantry", 15),
    ("InfantryType", 16),
    ("Isotile", 17),
    ("IsotileType", 18),
    ("Light", 19),
    ("Overlay", 20),
    ("OverlayType", 21),
    ("Particle", 22),
    ("ParticleType", 23),
    ("ParticleSystem", 24),
    ("ParticleSystemType", 25),
    ("Script", 26),
    ("ScriptType", 27),
    ("Side", 28),
    ("Smudge", 29),
    ("SmudgeType", 30),
    ("Special", 31),
    ("SuperWeaponType", 32),
    ("TaskForce", 33),
    ("Team", 34),
    ("TeamType", 35),
    ("Terrain", 36),
    ("TerrainType", 37),
    ("Trigger", 38),
    ("TriggerType", 39),
    ("UnitType", 40),
    ("VoxelAnim", 41),
    ("VoxelAnimType", 42),
    ("Wave", 43),
    ("Tag", 44),
    ("TagType", 45),
    ("Tiberium", 46),
    ("Action", 47),
    ("Event", 48),
    ("WeaponType", 49),
    ("WarheadType", 50),
    ("Waypoint", 51),
    ("Abstract", 52),
    ("Tube", 53),
    ("LightSource", 54),
    ("EMPulse", 55),
    ("TacticalMap", 56),
    ("SuperWeapon", 57),
    ("AITrigger", 58),
    ("AITriggerType", 59),
    ("Neuron", 60),
    ("FoggedObject", 61),
    ("AlphaShape", 62),
    ("VeinholeMonster", 63),
    ("NavyType", 64),
    ("SpawnManager", 65),
    ("CaptureManager", 66),
    ("Parasite", 67),
    ("Bomb", 68),
    ("Temporal", 70),
    ("RadSite", 69),
    ("Airstrike", 71),
    ("SlaveManager", 72),
    ("DiskLaser", 73),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum TechnoTypeCategory {
    #[default]
    Unknown = -1,
    Soldier = 0,
    Civilian = 1,
    VipAgent = 2,
    ReconVehicle = 3,
    ArmoredFightingVehicle = 4,
    InfantryFightingVehicle = 5,
    LongRangeFireSupport = 6,
    MiscSupportVehicle = 7,
    TransportVehicle = 8,
    AirCombatSupport = 9,
    AirTransport = 10,
}

const TECHNO_TYPE_CATEGORY_NAMES: [(&str, &str, TechnoTypeCategory); 11] = [
    ("Soldier", "Soldier", TechnoTypeCategory::Soldier),
    ("Civilian", "Civilian", TechnoTypeCategory::Civilian),
    ("VIP/Agent", "VIP", TechnoTypeCategory::VipAgent),
    ("Recon Vehicle", "Recon", TechnoTypeCategory::ReconVehicle),
    (
        "Armored Fighting Vehicle",
        "AFV",
        TechnoTypeCategory::ArmoredFightingVehicle,
    ),
    (
        "Infantry Fighting Vehicle",
        "IFV",
        TechnoTypeCategory::InfantryFightingVehicle,
    ),
    (
        "Indirect Fire Support",
        "LRFS",
        TechnoTypeCategory::LongRangeFireSupport,
    ),
    (
        "Misc. Support Vehicle",
        "Support",
        TechnoTypeCategory::MiscSupportVehicle,
    ),
    (
        "Transport Vehicle",
        "Transport",
        TechnoTypeCategory::TransportVehicle,
    ),
    (
        "Air Combat Support",
        "AirPower",
        TechnoTypeCategory::AirCombatSupport,
    ),
    ("Air Transport", "AirLift", TechnoTypeCategory::AirTransport),
];

impl IniSection {

    pub(crate) fn read_action_name(&self, key: &str) -> Option<&'static str> {
        self.read_action_name_with(key, None)
    }

    pub(crate) fn read_action_name_with(
        &self,
        key: &str,
        extra: Option<&'static str>,
    ) -> Option<&'static str> {
        self.fold_rules_values(key, None, |_, raw| {
            let name = strtrim_ascii(truncate_native_bytes(raw, 0x1f));
            Some(
                ACTION_NAMES
                    .iter()
                    .copied()
                    .chain(extra)
                    .find(|candidate| candidate.eq_ignore_ascii_case(name))
                    .unwrap_or(ACTION_NAMES[0]),
            )
        })
    }

    pub fn read_techno_type_category(&self, current: TechnoTypeCategory) -> TechnoTypeCategory {
        self.read_string_with("Category", 0x20, current, |_, value| {
            TECHNO_TYPE_CATEGORY_NAMES
                .iter()
                .find_map(|(display_name, token, category)| {
                    (value.eq_ignore_ascii_case(display_name) || value.eq_ignore_ascii_case(token))
                        .then_some(*category)
                })
                .unwrap_or(TechnoTypeCategory::Unknown)
        })
    }

    pub(crate) fn read_pip(&self, key: &str, current: u32) -> u32 {
        const PIPS: [(&str, u32); 11] = [
            ("green", 1),
            ("yellow", 2),
            ("white", 3),
            ("red", 4),
            ("blue", 5),
            ("persongreen", 7),
            ("personyellow", 8),
            ("personwhite", 9),
            ("personred", 10),
            ("personblue", 11),
            ("personpurple", 12),
        ];
        if crate::rules::ares_switch::ares_way() {

            return self.read_string_with(key, 2048, current, |current, value| {
                PIPS.iter()
                    .find_map(|&(name, frame)| name.eq_ignore_ascii_case(value).then_some(frame))
                    .or_else(|| parse_ares_int(value).and_then(|frame| u32::try_from(frame).ok()))
                    .unwrap_or(current)
            });
        }

        let default = match current {
            11 => "Ammo",
            12 => "Tiberium",
            _ => {
                PIPS.get(current as usize)
                    .expect("ReadPip current must be a constructor or returned frame")
                    .0
            }
        };
        let name = self.read_string(key, default, 0x20);
        PIPS.iter()
            .find_map(|&(candidate, frame)| candidate.eq_ignore_ascii_case(&name).then_some(frame))
            .unwrap_or(1)
    }

    pub(crate) fn read_factory(&self, key: &str, current: i32) -> i32 {
        self.fold_rules_values(key, current, |_, raw| {
            let name = strtrim_ascii(truncate_native_bytes(raw, 0x1f));
            ABSTRACT_TYPES
                .iter()
                .find_map(|&(candidate, value)| {
                    candidate.eq_ignore_ascii_case(name).then_some(value)
                })
                .unwrap_or(0)
        })
    }

    pub(crate) fn read_color_scheme<'a>(
        &self,
        key: &str,
        current: i32,
        mut schemes: impl Iterator<Item = &'a str> + Clone,
    ) -> i32 {
        let default_name = usize::try_from(current)
            .ok()
            .and_then(|index| schemes.clone().nth(index / 2))
            .unwrap_or("");
        let name = self.read_string(key, default_name, 0x20);
        schemes
            .position(|scheme| scheme.eq_ignore_ascii_case(&name))
            .map_or(current, |index| {
                (index as i32).wrapping_mul(2).wrapping_add(1)
            })
    }

    pub(crate) fn read_ares_color_scheme_index(
        &self,
        key: &str,
        current: i32,
        find: impl Fn(&str) -> Option<i32>,
    ) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_ares_found_index(key, current, find)
    }

    pub(crate) fn read_ares_mouse_cursor(
        &self,
        key: &str,
        current: i32,
        find: impl Fn(&str) -> Option<i32>,
    ) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_ares_found_index(key, current, find)
    }

    fn read_ares_found_index(
        &self,
        key: &str,
        current: i32,
        find: impl Fn(&str) -> Option<i32>,
    ) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        let Some(name) = self.read_name(key, 2048) else {
            return current;
        };
        find(name).unwrap_or(
            if crate::rules::ini_parser::is_native_none_type_name(name) {
                -1
            } else {
                current
            },
        )
    }

    pub fn read_edge(&self, key: &str, default: i32) -> i32 {
        self.read_string_with(key, 128, default, |_, value| {
            ["North", "East", "South", "West", "Air"]
                .iter()
                .position(|name| name.eq_ignore_ascii_case(value))
                .map_or(-1, |index| index as i32)
        })
    }

    pub fn read_movie(
        &self,
        key: &str,
        default: i32,
        movies: &crate::rules::movies::MovieRegistry,
    ) -> i32 {
        let name = self.read_string(key, "", 128);
        let index = movies.find_index(&name);
        if index == -1 { default } else { index }
    }

    fn fold_rules_values<T>(
        &self,
        key: &str,
        default: T,
        mut apply: impl FnMut(T, &str) -> T,
    ) -> T {
        if let Some(values) = self.projected_values(key) {
            values
                .iter()
                .fold(default, |current, raw| apply(current, raw))
        } else {
            match self.value(key) {
                Some(raw) => apply(default, raw),
                None => default,
            }
        }
    }

    pub fn read_int(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, parse_read_int)
    }

    pub fn read_int_value(&self, key: &str) -> Option<i32> {
        self.fold_rules_values(key, None, |current, raw| {
            parse_read_int_value(raw).or(current)
        })
    }

    pub fn read_ares_int(&self, key: &str, default: i32) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |current, value| {
            parse_ares_int(value).unwrap_or(current)
        })
    }

    pub fn read_ares_nullable_int(&self, key: &str, current: Option<i32>) -> Option<i32> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            parse_ares_int(value).or(previous)
        })
    }

    pub fn read_ares_partial_int_pair(&self, key: &str, current: PartialIntPair) -> PartialIntPair {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            let mut fields = [previous.low, previous.high];
            let values = scan_partial_int_fields(value, &mut fields);
            if values == 0 {
                return previous;
            }
            PartialIntPair {
                low: fields[0],
                high: fields[1],
                values,
            }
        })
    }

    pub(crate) fn read_ares_coord3(&self, key: &str, current: [i32; 3]) -> [i32; 3] {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            parse_ares_coord3(value).unwrap_or(previous)
        })
    }

    pub(crate) fn read_kratos_coord3(&self, key: &str, default: [i32; 3]) -> [i32; 3] {
        self.read_string_with(key, 2048, default, |previous, value| {
            let mut coords = [0; 3];
            if scan_ares_fields(value, &mut coords) > 0 {
                coords
            } else {
                previous
            }
        })
    }

    pub(crate) fn read_ares_nullable_coord3(
        &self,
        key: &str,
        current: Option<[i32; 3]>,
    ) -> Option<[i32; 3]> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            parse_ares_coord3(value).or(previous)
        })
    }

    pub(crate) fn read_ares_csf_label(&self, key: &str, current: &str) -> String {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current.to_owned(), |_, name| {
            truncate_native_bytes(name, 31).to_owned()
        })
    }

    pub(crate) fn read_ares_nullable_color(
        &self,
        key: &str,
        current: Option<[u8; 3]>,
    ) -> Option<[u8; 3]> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            parse_ares_color(value).or(previous)
        })
    }

    pub fn read_ares_int_list(&self, key: &str) -> Option<Vec<i32>> {
        let _ares = crate::rules::ares_switch::ares_reads();
        Some(
            self.read_list(key, 2048)?
                .iter()
                .filter_map(|token| parse_ares_int(token))
                .collect(),
        )
    }

    pub fn read_ares_double_bits(&self, key: &str, default: NativeF64Bits) -> NativeF64Bits {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |current, value| {
            parse_ares_double_bits(value).unwrap_or(current)
        })
    }

    pub fn read_ares_leptons(&self, key: &str, current: i32) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |current, value| {
            parse_ares_double_bits(value).map_or(current, |cells| {
                crate::util::native_x87::X87Chop53::ftol_f64_low_masked(
                    f64::from_bits(cells.bits()) * 256.0,
                )
            })
        })
    }

    pub fn read_ares_nullable_leptons(&self, key: &str, current: Option<i32>) -> Option<i32> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |current, value| {
            parse_ares_double_bits(value)
                .map(|cells| {
                    crate::util::native_x87::X87Chop53::ftol_f64_low_masked(
                        f64::from_bits(cells.bits()) * 256.0,
                    )
                })
                .or(current)
        })
    }

    pub fn read_ares_float_bits(&self, key: &str, default: NativeF32Bits) -> NativeF32Bits {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |current, value| {
            parse_ares_double_bits(value).map_or(current, |number| {
                MaskedX87Chop53::store_f32_masked_chop(MaskedX87Chop53::load_f64(number))
            })
        })
    }

    pub fn read_ares_nullable_double_bits(
        &self,
        key: &str,
        current: Option<NativeF64Bits>,
    ) -> Option<NativeF64Bits> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |current, value| {
            parse_ares_double_bits(value).or(current)
        })
    }

    pub fn read_ares_emp_threshold(&self, key: &str, default: i32) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |_, value| {
            if value.eq_ignore_ascii_case("inair") {
                -1
            } else {
                parse_ares_int(value).unwrap_or_else(|| i32::from(parse_read_bool(false, value)))
            }
        })
    }

    pub fn read_campaign_score_time(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, |_, raw| parse_campaign_score_time(raw))
    }

    pub fn read_bool(&self, key: &str, default: bool) -> bool {
        self.fold_rules_values(key, default, parse_read_bool)
    }

    pub fn read_ares_bool(&self, key: &str, default: bool) -> bool {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, parse_read_bool)
    }

    pub fn read_ares_nullable_bool(&self, key: &str, default: Option<bool>) -> Option<bool> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |current, raw| {
            read_bool_decision(raw).or(current)
        })
    }

    pub(crate) fn read_phobos_nullable_with<T>(
        &self,
        key: &str,
        current: Option<T>,
        mut parse: impl FnMut(&str) -> Option<T>,
    ) -> Option<T> {
        self.read_string_with(key, 2048, current, |current, raw| {
            if raw.eq_ignore_ascii_case("<default>") || is_native_none_type_name(raw) {
                None
            } else {
                parse(raw).or(current)
            }
        })
    }

    pub fn read_phobos_int_pair(&self, key: &str, current: [i32; 2]) -> [i32; 2] {
        self.read_string_with(key, 2048, current, |current, raw| {
            let mut fields = current;
            scan_partial_int_fields(raw, &mut fields);
            fields
        })
    }

    pub fn read_phobos_nullable_int_pair(
        &self,
        key: &str,
        current: Option<[i32; 2]>,
    ) -> Option<[i32; 2]> {
        self.read_string_with(key, 2048, current, |current, raw| {
            if raw.eq_ignore_ascii_case("<default>") || is_native_none_type_name(raw) {
                return None;
            }
            let mut fields = current.unwrap_or_default();
            let values = scan_partial_int_fields(raw, &mut fields);
            (values == 2 || current.is_some()).then_some(fields)
        })
    }

    pub fn read_phobos_nullable_int(&self, key: &str, current: Option<i32>) -> Option<i32> {
        self.read_phobos_nullable_with(key, current, parse_ares_int)
    }

    pub fn read_phobos_int(&self, key: &str, current: i32) -> i32 {
        self.read_string_with(key, 2048, current, |current, raw| {
            let mut value = [current];
            scan_ares_fields(raw, &mut value);
            value[0]
        })
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn read_phobos_color(&self, key: &str, current: [u8; 3]) -> [u8; 3] {
        self.read_string_with(key, 2048, current, |current, raw| {
            parse_phobos_color(raw).unwrap_or(current)
        })
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn read_phobos_nullable_color(
        &self,
        key: &str,
        current: Option<[u8; 3]>,
    ) -> Option<[u8; 3]> {
        self.read_phobos_nullable_with(key, current, parse_phobos_color)
    }

    pub fn read_phobos_nullable_bool(&self, key: &str, current: Option<bool>) -> Option<bool> {
        self.read_phobos_nullable_with(key, current, read_bool_decision)
    }

    pub fn read_phobos_nullable_double(&self, key: &str, current: Option<f64>) -> Option<f64> {
        self.read_phobos_nullable_with(key, current, parse_phobos_double)
    }

    pub fn read_phobos_double(&self, key: &str, current: f64) -> f64 {
        self.read_string_with(key, 2048, current, |current, raw| {
            parse_phobos_double(raw).unwrap_or(current)
        })
    }

    pub fn read_phobos_leptons(&self, key: &str, current: i32) -> i32 {
        self.read_string_with(key, 2048, current, |current, raw| {
            parse_phobos_double(raw).map_or(current, |cells| {
                crate::util::native_x87::X87Chop53::ftol_f64_low_masked(
                    cells * f64::from(crate::util::lepton::LEPTONS_PER_CELL_I32),
                )
            })
        })
    }

    pub fn read_bool_value(&self, key: &str) -> Option<bool> {
        self.fold_rules_values(key, None, |current, raw| {
            read_bool_decision(raw).or(current)
        })
    }

    pub fn read_double(&self, key: &str, default: f64) -> f64 {
        self.fold_rules_values(key, default, |_current, raw| parse_read_double(raw))
    }

    pub fn read_double_with<T>(
        &self,
        key: &str,
        current: T,
        mut apply: impl FnMut(T, f64) -> T,
    ) -> T {
        self.fold_rules_values(key, current, |current, raw| {
            apply(current, parse_read_double(raw))
        })
    }

    pub(crate) fn read_talk_bubble_time(&self, current: i32) -> i32 {
        let default = MaskedX87Chop53::mul(
            MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(
                f64::from(current as u32).to_bits(),
            )),
            MaskedX87Chop53::load_f32(NativeF32Bits::from_bits(0x3c88_8889)),
        );
        let seconds = self.read_double(
            "TalkBubbleTime",
            f64::from_bits(MaskedX87Chop53::store_f64_masked_chop(default).bits()),
        );
        MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::mul(
            MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(seconds.to_bits())),
            MaskedX87Chop53::load_i32(60),
        ))
    }

    pub fn read_double_bits(&self, key: &str, current: NativeF64Bits) -> NativeF64Bits {
        NativeF64Bits::from_bits(
            self.read_double(key, f64::from_bits(current.bits()))
                .to_bits(),
        )
    }

    pub fn read_double_to_float(&self, key: &str, current: NativeF32Bits) -> NativeF32Bits {
        MaskedX87Chop53::store_f32_masked_chop(MaskedX87Chop53::load_f64(self.read_double_bits(
            key,
            NativeF64Bits::from_bits(f64::from(f32::from_bits(current.bits())).to_bits()),
        )))
    }

    pub fn read_float(&self, key: &str, current: f32) -> f32 {
        f32::from_bits(
            self.read_double_to_float(key, NativeF32Bits::from_bits(current.to_bits()))
                .bits(),
        )
    }

    pub fn read_string(&self, key: &str, default: &str, capacity: usize) -> String {
        let Some(payload) = capacity.checked_sub(1) else {
            return String::new();
        };
        strtrim_ascii(truncate_native_bytes(
            self.value(key).unwrap_or(default),
            payload,
        ))
        .to_string()
    }

    pub fn read_name(&self, key: &str, capacity: usize) -> Option<&str> {
        let payload = capacity.checked_sub(1)?;
        let copy = |raw: &str| !strtrim_ascii(truncate_native_bytes(raw, payload)).is_empty();
        let raw = match self.projected_values(key) {
            Some(values) => values
                .iter()
                .rev()
                .map(String::as_str)
                .find(|raw| copy(raw))?,
            None => self.value(key).filter(|raw| copy(raw))?,
        };
        Some(strtrim_ascii(truncate_native_bytes(raw, payload)))
    }

    pub(crate) fn read_object_alpha_image(&self, current: &str) -> String {
        self.read_string_with("AlphaImage", 0x19, current.to_owned(), |_, value| {
            value.to_owned()
        })
    }

    pub(crate) fn read_ares_pcx_filename(&self, key: &str) -> Option<String> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_name(key, 0x800)
            .map(|name| truncate_native_bytes(name, 0x1f).to_ascii_lowercase())
    }

    pub fn read_type_name(&self, key: &str, capacity: usize) -> Option<&str> {
        self.read_name(key, capacity)
            .filter(|name| !is_native_none_type_name(name))
    }

    pub fn read_list(&self, key: &str, capacity: usize) -> Option<Vec<&str>> {
        self.read_name(key, capacity)
            .map(|value| strtok(value, COMMA).collect())
    }

    pub(crate) fn read_houses_list(
        &self,
        key: &str,
        default: u32,
        mut find_house: impl FnMut(&str) -> Option<usize>,
    ) -> u32 {
        let capacity = if crate::rules::ares_switch::ares_way() {
            0x800
        } else {
            0x80
        };
        let Some(tokens) = self.read_list(key, capacity) else {
            return default;
        };
        tokens.into_iter().fold(0, |mask, token| {
            mask | 1u32.wrapping_shl(find_house(token).map_or(u32::MAX, |index| index as u32))
        })
    }

    pub fn read_sound_list(&self, key: &str) -> Option<Vec<&str>> {
        self.read_list(key, 0x80)
    }

    pub fn read_trimmed_list(&self, key: &str, capacity: usize) -> Option<Vec<&str>> {
        self.read_list(key, capacity).map(|tokens| {
            tokens
                .into_iter()
                .map(|token| token.trim_matches(' '))
                .collect()
        })
    }

    pub fn read_string_with<T>(
        &self,
        key: &str,
        capacity: usize,
        current: T,
        mut apply: impl FnMut(T, &str) -> T,
    ) -> T {
        let Some(payload) = capacity.checked_sub(1) else {
            return current;
        };
        self.fold_rules_values(key, current, |current, raw| {
            match strtrim_ascii(truncate_native_bytes(raw, payload)) {
                "" => current,
                value => apply(current, value),
            }
        })
    }

    pub fn read_int_fields<const N: usize>(
        &self,
        key: &str,
        capacity: usize,
        current: [i32; N],
    ) -> [i32; N] {
        self.read_int_fields_present(key, capacity, current)
            .unwrap_or(current)
    }

    pub fn read_int_fields_present<const N: usize>(
        &self,
        key: &str,
        capacity: usize,
        current: [i32; N],
    ) -> Option<[i32; N]> {
        self.read_string_with(key, capacity, None, |retained, value| {
            let mut out = retained.unwrap_or(current);
            scan_int_fields(value, &mut out);
            Some(out)
        })
    }

    pub fn read_int_fields_complete<const N: usize>(
        &self,
        key: &str,
        capacity: usize,
    ) -> Option<[i32; N]> {
        let mut out = [0; N];
        let value = self.read_name(key, capacity)?;
        (scan_int_fields(value, &mut out) == N).then_some(out)
    }

    pub fn read_int_list(&self, key: &str) -> Option<Vec<i32>> {
        self.read_list(key, 0x200)
            .map(|tokens| tokens.into_iter().map(crt_atoi).collect())
    }

    pub fn read_float_tokens(&self, key: &str, default: [NativeF32Bits; 3]) -> [NativeF32Bits; 3] {
        let Some(tokens) = self.read_list(key, 0x200) else {
            return default;
        };
        std::array::from_fn(|index| {
            let value = tokens
                .get(index)
                .map_or(0.0, |token| parse_leading_f64(token));
            MaskedX87Chop53::store_f32_masked_chop(MaskedX87Chop53::load_f64(
                NativeF64Bits::from_bits(value.to_bits()),
            ))
        })
    }

    pub fn read_color_list(&self, key: &str) -> Option<Vec<[u8; 3]>> {
        let tokens = self.read_list(key, 0x200)?;
        let mut tokens = tokens.into_iter();
        let mut colors = Vec::new();
        while let Some(red) = tokens.next() {
            let (Some(green), Some(blue)) = (tokens.next(), tokens.next()) else {
                break;
            };
            let red = red
                .char_indices()
                .nth(1)
                .map_or("", |(start, _)| &red[start..]);
            let blue = blue
                .char_indices()
                .last()
                .map_or("", |(end, _)| &blue[..end]);
            colors.push([red, green, blue].map(|component| crt_atoi(component) as u8));
        }
        Some(colors)
    }

    pub fn read_coord_tokens(&self, key: &str, default: [i32; 3]) -> [i32; 3] {
        let Some(tokens) = self.read_list(key, 0x200) else {
            return default;
        };
        std::array::from_fn(|index| tokens.get(index).map_or(0, |token| crt_atoi(token)))
    }

    pub fn read_speed_type(&self, key: &str, default: SpeedType) -> SpeedType {
        self.fold_rules_values(key, default, |current, raw| {
            let value = strtrim_ascii(truncate_native_bytes(raw, 127));
            if value.is_empty() {
                current
            } else {
                SpeedType::from_ini(value)
            }
        })
    }

    pub fn read_coord3(&self, key: &str, default: [i32; 3]) -> [i32; 3] {
        self.read_coord3_value(key).unwrap_or(default)
    }

    pub fn read_coord3_value(&self, key: &str) -> Option<[i32; 3]> {
        self.read_int_fields_complete(key, 64)
    }

    pub fn read_minmax(&self, key: &str, default: [i32; 2]) -> [i32; 2] {
        self.fold_rules_values(key, default, |current, raw| {
            let mut out = [0; 2];
            let complete = scan_int_fields(strtrim_ascii(truncate_native_bytes(raw, 63)), &mut out)
                == out.len();
            if complete { out } else { current }
        })
    }

    pub fn read_coord3_fold(&self, key: &str, default: [i32; 3]) -> [i32; 3] {
        self.fold_rules_values(key, default, |current, raw| {
            let mut out = [0; 3];
            let complete = scan_int_fields(strtrim_ascii(truncate_native_bytes(raw, 63)), &mut out)
                == out.len();
            if complete { out } else { current }
        })
    }

    pub fn read_rect(&self, key: &str, default: [i32; 4]) -> [i32; 4] {
        let Some(value) = self.read_name(key, 64) else {
            return [0; 4];
        };
        let mut out = default;
        scan_int_fields(value, &mut out);
        out
    }

    pub fn read_color_rgb(
        &self,
        key: &str,
        default: [u8; 3],
        mut scan_locals: Option<&mut [i32; 3]>,
    ) -> [u8; 3] {
        self.fold_rules_values(key, default, |current, raw| {
            Self::read_color_rgb_raw(raw, current, scan_locals.as_deref_mut())
        })
    }

    pub(crate) fn read_color_rgb_value(raw: &str, default: [u8; 3]) -> [u8; 3] {
        Self::read_color_rgb_raw(raw, default, None)
    }

    fn read_color_rgb_raw(
        raw: &str,
        current: [u8; 3],
        mut scan_locals: Option<&mut [i32; 3]>,
    ) -> [u8; 3] {
        let value = strtrim_ascii(truncate_native_bytes(raw, 63));
        if value.is_empty() {
            return current;
        }
        let retained = scan_locals.is_some();
        let mut fresh = [0; 3];
        let out = scan_locals.as_deref_mut().unwrap_or(&mut fresh);
        let assigned = scan_int_fields(value, out);
        if retained || assigned == out.len() {
            out.map(|component| component as u8)
        } else {
            current
        }
    }

    pub fn read_speed(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, |current, raw| {
            let parsed = parse_read_int(-1, raw);
            if parsed == -1 {
                current
            } else {
                let capped = parsed.clamp(0, 100);
                let scaled = (capped << 8) / 100;
                scaled.min(255)
            }
        })
    }

    pub fn read_techno_speed(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, |current, raw| {
            let parsed = parse_read_int(-1, raw);
            if parsed == -1 {
                current
            } else {
                parsed.clamp(0, 100)
            }
        })
    }

    pub fn read_range(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, |current, raw| {
            let parsed = parse_read_double(raw);
            if parsed == -1.0 {
                current
            } else {
                crate::util::native_x87::X87Chop53::ftol_f64_low_masked(parsed * 256.0)
            }
        })
    }

    pub fn read_packed_text(&self) -> String {
        self.physical_keys()
            .filter_map(|key| self.get(key))
            .map(|value| strtrim_ascii(truncate_native_bytes(value, 0x7F)))
            .collect()
    }

    pub fn read_comma_hex_utf16(&self, key: &str, default: &[u16], max_units: usize) -> Vec<u16> {
        let name: Vec<u8> = self.name.chars().map(|character| character as u8).collect();
        read_comma_hex_utf16(
            self.value(key),
            default,
            max_units,
            crate::assets::mix_hash::crc_engine(&name),
        )
    }
}

fn parse_read_int(default: i32, raw: &str) -> i32 {
    parse_read_int_value(raw).unwrap_or(default)
}

fn parse_campaign_score_time(raw: &str) -> i32 {
    let bytes = raw.as_bytes();
    let mut cursor = 0;
    let mut parts = [0i32; 3];
    for index in 0..3 {
        let Some((value, next)) = scan_decimal_i32_width(bytes, cursor, 2) else {
            break;
        };
        parts[index] = value;
        cursor = next;
        if index != 2 {
            if bytes.get(cursor) != Some(&b':') {
                break;
            }
            cursor += 1;
        }
    }
    parts[0]
        .wrapping_mul(3_600)
        .wrapping_add(parts[1].wrapping_mul(60))
        .wrapping_add(parts[2])
        .wrapping_mul(60)
}

fn scan_decimal_i32_width(bytes: &[u8], mut cursor: usize, width: usize) -> Option<(i32, usize)> {
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }
    let start = cursor;
    if bytes
        .get(cursor)
        .is_some_and(|byte| matches!(byte, b'+' | b'-'))
    {
        cursor += 1;
    }
    let digit_start = cursor;
    while cursor < bytes.len() && cursor - start < width && bytes[cursor].is_ascii_digit() {
        cursor += 1;
    }
    if cursor == digit_start {
        return None;
    }
    let token = std::str::from_utf8(&bytes[start..cursor]).ok()?;
    Some((token.parse().ok()?, cursor))
}

const COMMA_HEX_ENCODED_BYTES: usize = 0x4fff;

fn read_comma_hex_utf16(
    raw: Option<&str>,
    default: &[u16],
    max_units: usize,
    section_crc: u32,
) -> Vec<u16> {
    let raw = raw.unwrap_or_default();
    let raw = &raw[..raw.find('\0').unwrap_or(raw.len())];

    let value = strtrim_ascii(truncate_native_bytes(raw, COMMA_HEX_ENCODED_BYTES));
    if value.is_empty() {
        return default
            .iter()
            .copied()
            .take(max_units)
            .take_while(|u| *u != 0)
            .collect();
    }
    let mut scratch = section_crc;
    let mut units = Vec::new();

    for token in strtok(value, COMMA).take(max_units) {
        if let Some(value) = scan_hex_u32(token.as_bytes()) {
            scratch = value;
        }
        units.push(scratch as u16);
    }

    units.truncate(units.iter().position(|u| *u == 0).unwrap_or(units.len()));
    units
}

pub fn scan_hex_u32(token: &[u8]) -> Option<u32> {
    let start = token.iter().position(|b| !is_crt_space(*b))?;
    let mut bytes = &token[start..];
    let negative = bytes.first() == Some(&b'-');
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        bytes = &bytes[1..];
    }

    if bytes.starts_with(b"0x") || bytes.starts_with(b"0X") {
        bytes = &bytes[2..];
    }
    let mut any = false;
    let mut value = 0u32;
    for byte in bytes {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => break,
        };
        any = true;
        value = value.wrapping_mul(16).wrapping_add(u32::from(digit));
    }
    any.then_some(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

pub fn encode_comma_hex_utf16(units: &[u16]) -> String {
    let mut out = String::with_capacity(units.len() * 5);
    for unit in units.iter().take_while(|unit| **unit != 0) {
        out.push_str(&format!("{unit:x}"));
        out.push(',');
    }
    out
}

pub(crate) fn parse_read_int_value(raw: &str) -> Option<i32> {
    let hex = if let Some(rest) = raw.strip_prefix('$') {
        rest
    } else if raw
        .as_bytes()
        .last()
        .is_some_and(|b| b.eq_ignore_ascii_case(&b'h'))
    {
        raw
    } else {
        return Some(crt_atoi(raw));
    };
    scan_hex_u32(hex.as_bytes()).map(|value| value as i32)
}

pub(crate) fn parse_read_bool(default: bool, raw: &str) -> bool {
    read_bool_decision(raw).unwrap_or(default)
}

pub(crate) fn read_bool_decision(raw: &str) -> Option<bool> {
    match raw.bytes().next().map(|byte| byte.to_ascii_uppercase()) {
        Some(b'1') | Some(b'T') | Some(b'Y') => Some(true),
        Some(b'0') | Some(b'F') | Some(b'N') => Some(false),
        _ => None,
    }
}

pub(crate) const PERCENT_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3f84_7ae1_47ae_147b);

pub(crate) fn parse_read_double(raw: &str) -> f64 {
    let value = strtrim_ascii(raw);
    let widened = f64::from(parse_leading_f32(value));
    if !value.as_bytes().contains(&b'%') {
        return widened;
    }

    scale_percent(widened)
}

pub(crate) fn scale_percent(value: f64) -> f64 {
    let scaled = MaskedX87Chop53::mul(
        MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(value.to_bits())),
        MaskedX87Chop53::load_f64(PERCENT_SCALE),
    );
    f64::from_bits(MaskedX87Chop53::store_f64_masked_chop(scaled).bits())
}

pub(crate) fn truncate_native_bytes(value: &str, max_bytes: usize) -> &str {
    value
        .char_indices()
        .nth(max_bytes)
        .map_or(value, |(end, _)| &value[..end])
}

pub(crate) fn strtrim_ascii(s: &str) -> &str {
    let leading = s.bytes().take_while(|&b| b <= STRTRIM_MAX).count();
    let text = &s[leading..];
    let trimmed = text.trim_end_matches(|c: char| u32::from(c) <= u32::from(STRTRIM_MAX));
    if leading == 0 {
        return trimmed;
    }
    let chars = text.chars().count();
    let kept = trimmed.chars().count();
    let end = match leading.cmp(&chars) {
        std::cmp::Ordering::Less => kept.max(leading),

        std::cmp::Ordering::Equal => chars,

        std::cmp::Ordering::Greater => kept,
    };
    truncate_native_bytes(text, end)
}

pub fn strtok<'a>(value: &'a str, delimiters: &'a [char]) -> impl Iterator<Item = &'a str> {
    value.split(delimiters).filter(|token| !token.is_empty())
}

fn is_crt_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b' ')
}

pub fn crt_atoi(s: &str) -> i32 {
    let bytes = s.as_bytes();
    let mut index = bytes
        .iter()
        .position(|byte| !is_crt_space(*byte))
        .unwrap_or(bytes.len());
    let negative = bytes.get(index) == Some(&b'-');
    if matches!(bytes.get(index), Some(b'-' | b'+')) {
        index += 1;
    }
    let mut total = 0_i32;
    while let Some(digit) = bytes.get(index).filter(|byte| byte.is_ascii_digit()) {
        total = total.wrapping_mul(10).wrapping_add(i32::from(digit - b'0'));
        index += 1;
    }
    if negative {
        total.wrapping_neg()
    } else {
        total
    }
}

pub(crate) fn scan_decimal_i32(bytes: &mut &[u8]) -> Option<i32> {
    while bytes.first().is_some_and(|b| is_crt_space(*b)) {
        *bytes = &bytes[1..];
    }
    let negative = bytes.first() == Some(&b'-');
    if negative || bytes.first() == Some(&b'+') {
        *bytes = &bytes[1..];
    }
    if !bytes.first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let mut value = 0_u32;
    while let Some(&digit) = bytes.first().filter(|digit| digit.is_ascii_digit()) {
        value = value.wrapping_mul(10).wrapping_add(u32::from(digit - b'0'));
        *bytes = &bytes[1..];
    }
    Some(if negative {
        value.wrapping_neg()
    } else {
        value
    } as i32)
}

fn scan_int_fields(value: &str, out: &mut [i32]) -> usize {
    let mut bytes = value.as_bytes();
    let last = out.len().saturating_sub(1);
    for (index, slot) in out.iter_mut().enumerate() {
        let Some(scanned) = scan_decimal_i32(&mut bytes) else {
            return index;
        };
        *slot = scanned;
        if index < last {
            let Some(rest) = bytes.strip_prefix(b",") else {
                return index + 1;
            };
            bytes = rest;
        }
    }
    out.len()
}

pub(crate) fn parse_leading_f32(s: &str) -> f32 {
    leading_float_token(s)
        .and_then(|token| token.parse::<f32>().ok())
        .unwrap_or(0.0)
}

pub(crate) fn parse_leading_f64(s: &str) -> f64 {
    try_parse_leading_f64(s, FloatScanRounding::Nearest).unwrap_or(0.0)
}

#[derive(Clone, Copy)]
enum FloatScanRounding {

    Nearest,
    AresChop,
}

fn try_parse_leading_f64(s: &str, rounding: FloatScanRounding) -> Option<f64> {
    let s = s.trim_start_matches(['\t', '\n', '\x0b', '\x0c', '\r', ' ']);
    let token = leading_float_token(s)?;
    let nearest = token.parse::<f64>().ok()?;
    Some(match rounding {
        FloatScanRounding::Nearest => nearest,
        FloatScanRounding::AresChop => chop_decimal_f64(token, nearest),
    })
}

fn chop_decimal_f64(token: &str, nearest: f64) -> f64 {
    use num_bigint::BigUint;
    if !nearest.is_finite() || nearest == 0.0 {

        return nearest;
    }
    let unsigned = token.trim_start_matches(['+', '-']);
    let (mantissa, exponent) =
        unsigned
            .split_once(['e', 'E'])
            .map_or((unsigned, 0), |(mantissa, exponent)| {

                (
                    mantissa,
                    scan_decimal_i32(&mut exponent.as_bytes()).expect("valid float exponent"),
                )
            });
    let fractional_digits = mantissa.find('.').map_or(0, |dot| mantissa.len() - dot - 1);
    let digits: Vec<u8> = mantissa.bytes().filter(|byte| *byte != b'.').collect();
    let mut decimal = BigUint::parse_bytes(&digits, 10).expect("validated float mantissa");
    let decimal_exponent = exponent - fractional_digits as i32;
    let ten = BigUint::from(10u8);
    let denominator = if decimal_exponent < 0 {
        ten.pow(decimal_exponent.unsigned_abs())
    } else {
        decimal *= ten.pow(decimal_exponent as u32);
        BigUint::from(1u8)
    };
    let bits = nearest.to_bits();
    let exponent_bits = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1u64 << 52) - 1);
    let (significand, binary_exponent) = if exponent_bits == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), exponent_bits - 1023 - 52)
    };
    let mut binary = BigUint::from(significand) * denominator;
    if binary_exponent >= 0 {
        binary <<= binary_exponent as usize;
    } else {
        decimal <<= binary_exponent.unsigned_abs() as usize;
    }
    if binary > decimal {

        f64::from_bits(bits - 1)
    } else {
        nearest
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PartialIntPair {
    pub low: i32,
    pub high: i32,
    pub values: u8,
}

impl PartialIntPair {

    pub const fn single(value: i32) -> Self {
        Self {
            low: value,
            high: 0,
            values: 1,
        }
    }

    pub const fn is_single(&self) -> bool {
        self.values < 2 || self.low >= self.high
    }
}

fn parse_phobos_double(raw: &str) -> Option<f64> {
    let parsed = try_parse_leading_f64(raw, FloatScanRounding::Nearest)?;

    let token = leading_float_token(raw)?;
    let mantissa = token.split(['e', 'E']).next().unwrap_or(token);
    if !parsed.is_finite()
        || (parsed != 0.0 && parsed.abs() < f64::MIN_POSITIVE)
        || (parsed == 0.0 && mantissa.bytes().any(|byte| matches!(byte, b'1'..=b'9')))
    {
        return None;
    }
    let mut value = parsed as f32;
    if raw.contains('%') {
        value *= 0.01_f32;
    }
    Some(f64::from(value))
}

fn parse_ares_double_bits(value: &str) -> Option<NativeF64Bits> {
    let number = try_parse_leading_f64(value, FloatScanRounding::AresChop)?;
    Some(NativeF64Bits::from_bits(if value.contains('%') {
        scale_percent(number).to_bits()
    } else {
        number.to_bits()
    }))
}

pub(crate) fn parse_ares_int(value: &str) -> Option<i32> {
    if let Some(decimal) = value.strip_prefix('$') {
        scan_decimal_i32(&mut decimal.as_bytes())
    } else if value
        .as_bytes()
        .last()
        .is_some_and(|last| last.eq_ignore_ascii_case(&b'h'))
    {
        scan_hex_u32(value.as_bytes()).map(|value| value as i32)
    } else {
        scan_decimal_i32(&mut value.as_bytes())
    }
}

#[cfg(feature = "phobos")]
fn parse_phobos_color(value: &str) -> Option<[u8; 3]> {
    let mut channels = [0i32; 3];
    (scan_int_fields(value, &mut channels) == 3
        && channels.iter().all(|channel| (0..=255).contains(channel)))
    .then(|| channels.map(|channel| channel as u8))
}

fn scan_ares_fields(value: &str, out: &mut [i32]) -> u8 {
    let limit = value
        .split(',')
        .take(out.len())
        .position(|token| {
            token
                .as_bytes()
                .iter()
                .skip_while(|byte| is_crt_space(**byte))
                .count()
                >= 128
        })
        .unwrap_or(out.len());
    scan_partial_int_fields(value, &mut out[..limit])
}

fn parse_ares_coord3(value: &str) -> Option<[i32; 3]> {
    let mut fields = [0; 3];
    (scan_ares_fields(value, &mut fields) == 3).then_some(fields)
}

fn parse_ares_color(value: &str) -> Option<[u8; 3]> {
    let mut fields = [0; 3];
    if scan_ares_fields(value, &mut fields) != 3 {
        return None;
    }
    let channel = |field: i32| u8::try_from(field as u16).ok();
    Some([
        channel(fields[0])?,
        channel(fields[1])?,
        channel(fields[2])?,
    ])
}

fn scan_partial_int_fields(value: &str, out: &mut [i32]) -> u8 {
    let mut rest = value.as_bytes();
    for (index, slot) in out.iter_mut().enumerate() {
        while rest.first().is_some_and(|byte| is_crt_space(*byte)) {
            rest = &rest[1..];
        }
        let token_end = rest
            .iter()
            .position(|byte| *byte == b',')
            .unwrap_or(rest.len());
        if token_end == 0 {
            return index as u8;
        }
        let mut token = &rest[..token_end];
        while token.last().is_some_and(|byte| is_crt_space(*byte)) {
            token = &token[..token.len() - 1];
        }
        let parsed = std::str::from_utf8(token).ok().and_then(parse_ares_int);
        let Some(parsed) = parsed else {
            return index as u8;
        };
        *slot = parsed;
        rest = rest[token_end..]
            .strip_prefix(b",")
            .unwrap_or(&rest[token_end..]);
    }
    out.len() as u8
}

fn leading_float_token(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    let mut end = usize::from(b.first().is_some_and(|c| matches!(c, b'-' | b'+')));
    let mut mantissa_digits = 0usize;

    while end < b.len() && b[end].is_ascii_digit() {
        mantissa_digits += 1;
        end += 1;
    }
    if b.get(end) == Some(&b'.') {
        end += 1;
        while end < b.len() && b[end].is_ascii_digit() {
            mantissa_digits += 1;
            end += 1;
        }
    }
    if mantissa_digits == 0 {
        return None;
    }

    if b.get(end).is_some_and(|c| matches!(c, b'e' | b'E')) {
        let exponent_mark = end;
        end += 1;
        if b.get(end).is_some_and(|c| matches!(c, b'-' | b'+')) {
            end += 1;
        }
        let exponent_start = end;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
        }
        if end == exponent_start {
            end = exponent_mark;
        }
    }

    Some(&s[..end])
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::{crt_atoi, parse_leading_f32, strtok, truncate_native_bytes};
    use crate::rules::ini_parser::{IniFile, IniSection};
    use crate::util::native_x87::NativeF32Bits;

    #[test]
    fn phobos_integer_reader_converts_the_first_comma_piece() {
        for (value, expected) in [("Ah ,0".to_owned(), 10), (format!("{:0>128},1", 7), -1)] {
            let ini = IniFile::from_str(&format!("[AI]\nKey={value}\n"));
            let ai = ini.section("AI").expect("section");
            assert_eq!(ai.read_phobos_int("Key", -1), expected, "{value:?}");
        }
    }

    #[test]
    fn ares_integer_reader_retains_failed_values_and_uses_ares_dollar_decimal() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

        for (value, expected) in [
            ("", -500),
            ("garbage", -500),
            ("$bad", -500),
            ("0", 0),
            ("$100", 100),
            ("100h", 256),
            ("-700tail", -700),
            ("$-100", -100),
            ("$10h", 10),
            ("0x10", 0),
            ("-2147483648", i32::MIN),
        ] {
            let mut layers = RulesLayerStack::new(IniFile::from_str(
                "[SuperWeaponTypes]\n0=Paid\n[Paid]\nType=PsychicReveal\nMoney.Amount=-500\n",
            ));
            layers.push(
                RulesLayerKind::Scenario,
                IniFile::from_str(&format!("[Paid]\nMoney.Amount={value}\n")),
            );
            let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
            let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap();
            assert_eq!(
                rules.super_weapon("Paid").unwrap().money_amount,
                expected,
                "{value}"
            );
        }
    }

    fn sec(body: &str) -> IniFile {
        IniFile::from_str(body)
    }

    #[test]
    fn action_reader_keeps_physical_defaults_but_resets_unknown_names() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let mut layers = RulesLayerStack::new(sec(
            "[SuperWeaponTypes]\n0=Strike\n[Strike]\nType=PsychicReveal\nAction=nUkE\n",
        ));
        let action = |layers: &RulesLayerStack| {
            let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
            RuleSet::from_processed_rules(&processed)
                .unwrap()
                .super_weapon("Strike")
                .unwrap()
                .action
                .clone()
        };
        assert_eq!(action(&layers).as_deref(), Some("Nuke"));
        layers.push(
            RulesLayerKind::GameMode,
            sec("[Strike]\nAction= ; physically omitted\nRechargeTime=2\n"),
        );
        assert_eq!(action(&layers).as_deref(), Some("Nuke"));
        layers.push(
            RulesLayerKind::Scenario,
            sec("[Strike]\nAction=NotAnAction\n"),
        );
        assert_eq!(action(&layers).as_deref(), Some("None"));

        let ini = sec("[S]\nNumeric=20\nQuoted=\"Nuke\"\nList=Nuke,Attack\n");
        let section = ini.section("S").unwrap();
        assert_eq!(section.read_action_name("Numeric"), Some("None"));
        assert_eq!(section.read_action_name("Quoted"), Some("None"));
        assert_eq!(section.read_action_name("List"), Some("None"));
        assert_eq!(section.read_action_name("Missing"), None);
        let mut cache = IniSection::new("S".to_owned());
        cache.set("Action", &format!("Nuke{}Attack", " ".repeat(27)));
        assert_eq!(cache.read_action_name("Action"), Some("Nuke"));
        cache.set("Action", "");
        assert_eq!(cache.read_action_name("Action"), Some("None"));
    }

    #[test]
    fn read_edge_maps_air_to_the_fifth_table_name() {
        let mut section = IniSection::new("Control".to_string());
        section.set("Edge", "air");
        assert_eq!(section.read_edge("Edge", -1), 4);
    }

    #[test]
    fn read_int_value_preserves_deferred_default_and_successful_prior_pass() {
        let mut section = IniSection::new("Header".to_owned());
        assert_eq!(section.read_int_value("NumCoopHumanStartSpots"), None);
        section.set("NumCoopHumanStartSpots", "$invalid");
        assert_eq!(section.read_int_value("NumCoopHumanStartSpots"), None);
        section.set("NumCoopHumanStartSpots", "garbage");
        assert_eq!(section.read_int_value("NumCoopHumanStartSpots"), Some(0));
        let mut patch = IniSection::new("Header".to_owned());
        patch.set("NumCoopHumanStartSpots", "2");
        section.overlay_rules_pass(&patch);
        patch.set("NumCoopHumanStartSpots", "$invalid");
        section.overlay_rules_pass(&patch);
        assert_eq!(section.read_int_value("NumCoopHumanStartSpots"), Some(2));
        assert_eq!(section.read_int("NumCoopHumanStartSpots", 4), 2);
    }

    #[test]
    fn test_read_int_hex() {
        let ini = sec("[S]\nA=$1A\nB=1Ah\nC=0FFH\nD=$0\nE=$FF\nF=$0xFF\nG=0xFFh\nH=$-1\n");
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_int("A", -9), 26);
        assert_eq!(s.read_int("B", -9), 26);
        assert_eq!(s.read_int("C", -9), 255);
        assert_eq!(s.read_int("D", -9), 0);
        assert_eq!(s.read_int("E", -9), 255);
        assert_eq!(s.read_int("F", -9), 255);
        assert_eq!(s.read_int("G", -9), 255);
        assert_eq!(s.read_int("H", -9), -1);
    }

    #[test]
    fn campaign_read_time_matches_native_sscanf_and_clock_ticks() {
        let ini = sec(
            "[S]\nFull=01:02:03\nPartial=12:3\nBad=not a time\nLong=123:45:67\nNegative=-1:02:03\n",
        );
        let section = ini.section("S").unwrap();
        assert_eq!(section.read_campaign_score_time("Missing", 0xE10), 0xE10);
        assert_eq!(section.read_campaign_score_time("Full", 0), 223_380);
        assert_eq!(section.read_campaign_score_time("Partial", 99), 2_602_800);
        assert_eq!(section.read_campaign_score_time("Bad", 99), 0);
        assert_eq!(section.read_campaign_score_time("Long", 0), 2_592_000);
        assert_eq!(section.read_campaign_score_time("Negative", 0), -208_620);
    }

    #[test]
    fn read_string_cuts_widened_bytes_not_utf8_bytes() {
        let ini = IniFile::from_bytes(b"[S]\nA=\xe9t\xe9s\n").unwrap();
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_string("A", "", 4), "\u{e9}t\u{e9}");
        assert_eq!(truncate_native_bytes("\u{e9}\u{e9}", 1), "\u{e9}");
    }

    #[test]
    fn read_list_is_readstring_then_strtok() {
        let ini = sec("[S]\nL=,A, B ,,C,\nCommas=,,,\nLong=AB,CD,EF\n");
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_list("L", 0x80), Some(vec!["A", " B ", "C"]));
        assert_eq!(s.read_list("Commas", 0x80), Some(vec![]));
        assert_eq!(s.read_list("Long", 5), Some(vec!["AB", "C"]));
        assert_eq!(s.read_list("MISSING", 0x80), None);
        assert_eq!(
            strtok(" a\tb\n\nc ", &[' ', '\t', '\n']).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
    }

    #[test]
    fn read_int_list_atois_each_strtok_token() {
        let ini = sec("[S]\nV=8, 8,\t6x,,-2\n");
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_int_list("V"), Some(vec![8, 8, 6, -2]));
        assert_eq!(s.read_int_list("MISSING"), None);

        let ini = sec("[S]\nWrap=1,,  -2junk,,+3,abc,4294967297,-2147483649\n");
        let s = ini.section("S").unwrap();
        assert_eq!(
            s.read_int_list("Wrap"),
            Some(vec![1, -2, 3, 0, 1, i32::MAX])
        );

        let ini = sec(&format!("[S]\nBig=1,{},7\n", "0".repeat(509)));
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_int_list("Big"), Some(vec![1, 0]));
    }

    #[test]
    fn read_color_list_groups_three_tokens() {
        let ini =
            sec("[S]\nStock=(0,128,255),(255,255,255)\nShort=(1,2,3),(4,5\nWrap=(300,-1,256)\n");
        let s = ini.section("S").unwrap();
        assert_eq!(
            s.read_color_list("Stock"),
            Some(vec![[0, 128, 255], [255, 255, 255]])
        );
        assert_eq!(s.read_color_list("Short"), Some(vec![[1, 2, 3]]));
        assert_eq!(s.read_color_list("Wrap"), Some(vec![[44, 255, 0]]));
        assert_eq!(s.read_color_list("MISSING"), None);
    }

    #[test]
    fn read_float_tokens_atofs_three_tokens() {
        let ini = sec("[S]\nV=0.5, -1,2e1\nShort=3\nChop=0.1\n");
        let s = ini.section("S").unwrap();
        let read = |key| s.read_float_tokens(key, [NativeF32Bits::from_bits(9.0f32.to_bits()); 3]);
        let floats = |values: [f32; 3]| values.map(|v| NativeF32Bits::from_bits(v.to_bits()));
        assert_eq!(read("V"), floats([0.5, -1.0, 20.0]));
        assert_eq!(read("Short"), floats([3.0, 0.0, 0.0]));
        assert_eq!(read("MISSING"), floats([9.0; 3]));

        assert_eq!(read("Chop")[0].bits(), 0x3DCC_CCCC);
    }

    #[test]
    fn read_coord_tokens_reads_three_atoi_tokens() {
        let ini = sec("[S]\nA=100, 100, 275\nB=-92 ,208 ,312\nShort=5,6\n");
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_coord_tokens("A", [1, 2, 3]), [100, 100, 275]);
        assert_eq!(s.read_coord_tokens("B", [1, 2, 3]), [-92, 208, 312]);
        assert_eq!(s.read_coord_tokens("Short", [1, 2, 3]), [5, 6, 0]);
        assert_eq!(s.read_coord_tokens("MISSING", [1, 2, 3]), [1, 2, 3]);
    }

    #[test]
    fn test_crt_atoi_and_leading_f32_helpers() {
        assert_eq!(crt_atoi("5cells"), 5);
        assert_eq!(crt_atoi("-50"), -50);
        assert_eq!(crt_atoi("+9"), 9);
        assert_eq!(crt_atoi(""), 0);
        assert_eq!(crt_atoi(" \t\x0b\x0c\r\n7"), 7);
        assert_eq!(crt_atoi("\x01 7"), 0, "only C isspace bytes are skipped");
        assert_eq!(crt_atoi("- 7"), 0);
        assert_eq!(crt_atoi("4294967297"), 1, "the total wraps in 32 bits");
        assert!((parse_leading_f32("12.5%") - 12.5).abs() < 1e-6);
        assert!((parse_leading_f32(".9") - 0.9).abs() < 1e-6);
        assert!((parse_leading_f32("1.25e2junk") - 125.0).abs() < 1e-6);
        assert!((parse_leading_f32("-2.5E-1%") + 0.25).abs() < 1e-6);
        assert!((parse_leading_f32("1e") - 1.0).abs() < 1e-6);
    }

    #[test]
    fn read_minmax_scans_two_decimal_fields() {
        let ini = sec("[S]\nP=3,5\nQ=3, 5junk\nSpace=3 ,5\nOne=3\n");
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_minmax("P", [0, 0]), [3, 5]);
        assert_eq!(s.read_minmax("Q", [0, 0]), [3, 5]);
        assert_eq!(s.read_minmax("Space", [9, 9]), [9, 9]);
        assert_eq!(s.read_minmax("One", [9, 9]), [9, 9]);
        assert_eq!(s.read_minmax("MISSING", [9, 9]), [9, 9]);
    }

    #[test]
    fn read_rect_overlays_the_scanned_prefix() {
        let ini = sec("[S]\nR=1,2,3,4\nShort=2,3,40\nBad=2,invalid,40,41\nSpace=2 ,3,40,41\n");
        let s = ini.section("S").unwrap();
        let default = [1, 1, 50, 50];
        assert_eq!(s.read_rect("R", default), [1, 2, 3, 4]);
        assert_eq!(s.read_rect("Short", default), [2, 3, 40, 50]);
        assert_eq!(s.read_rect("Bad", default), [2, 1, 50, 50]);
        assert_eq!(s.read_rect("Space", default), [2, 1, 50, 50]);
        assert_eq!(s.read_rect("MISSING", default), [0, 0, 0, 0]);
    }

    #[test]
    fn read_coord3_scans_like_the_native_coordinate_read() {
        let ini = IniFile::from_str(
            "[S]\nFull=45,-190,90;gun port\nPad= 80, 0, 120 \nSpaced=80 ,0,120\n\
             Pair=100,-25\nJunk=abc,1,2\nPlus=+7,-0,3x\nBlank=\n",
        );
        let section = ini.section("S").unwrap();
        let default = [1, 2, 3];
        assert_eq!(section.read_coord3("Full", default), [45, -190, 90]);

        assert_eq!(section.read_coord3("Pad", default), [80, 0, 120]);
        assert_eq!(section.read_coord3("Plus", default), [7, 0, 3]);

        assert_eq!(section.read_coord3("Spaced", default), default);
        assert_eq!(section.read_coord3("Pair", default), default);
        assert_eq!(section.read_coord3("Junk", default), default);
        assert_eq!(section.read_coord3_value("Junk"), None);
        assert_eq!(section.read_coord3("Blank", default), default);
        assert_eq!(section.read_coord3("Absent", default), default);
    }

    #[test]
    fn test_read_color_rgb() {
        let ini = sec("[S]\nC=12,34,56\nWide=300,-1,256\nShort=1,2\n");
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_color_rgb("C", [0, 0, 0], None), [12, 34, 56]);
        assert_eq!(s.read_color_rgb("Wide", [0, 0, 0], None), [44, 255, 0]);
        assert_eq!(s.read_color_rgb("Short", [7, 8, 9], None), [7, 8, 9]);
        assert_eq!(s.read_color_rgb("MISSING", [1, 2, 3], None), [1, 2, 3]);
    }

    #[test]
    fn test_read_speed_clamp() {
        let ini = sec("[S]\nA=100\nB=50\nC=7\nD=0\nE=-2\n");
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_speed("A", -1), 255);
        assert_eq!(s.read_speed("B", -1), 128);
        assert_eq!(s.read_speed("C", -1), 17);
        assert_eq!(s.read_speed("D", -1), 0);
        assert_eq!(s.read_speed("E", 42), 0);
        assert_eq!(s.read_speed("MISSING", 42), 42);
    }

    #[test]
    fn test_read_range_truncates() {
        let ini = sec("[S]\nA=5.9\nB=5\nC=0.4\n");
        let s = ini.section("S").unwrap();

        assert_eq!(s.read_range("A", -1), 1510);
        assert_eq!(s.read_range("B", -1), 1280, "5 cells");
        assert_eq!(s.read_range("C", -1), 102, "0.4 cells is 102.4 leptons");
        assert_eq!(s.read_range("MISSING", 7), 7);
    }

    #[test]
    fn read_range_keeps_the_native_low_dword() {
        let ini = sec("[S]\nA=2147483647\nB=1e999\n");
        let s = ini.section("S").unwrap();
        assert_eq!(s.read_range("A", -1), 0);
        assert_eq!(s.read_range("B", -1), 0);
    }

    #[test]
    fn read_comma_hex_utf16_seeds_with_the_section_crc() {
        let name_crc = |name: &str| crate::assets::mix_hash::crc_engine(name.as_bytes());
        assert_eq!(name_crc("Network"), 0x70CA_A741);
        assert_eq!(name_crc("RandomMap"), 0x1597_B573);
        let ini = sec("[Network]\nNetID=zz,41,,42\n");
        let s = ini.section("Network").unwrap();
        assert_eq!(
            s.read_comma_hex_utf16("NetID", &[], 8),
            [0xA741, 0x41, 0x42]
        );
        assert_eq!(s.read_comma_hex_utf16("MISSING", &[1, 2, 0, 3], 8), [1, 2]);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod pcx_cameo_tests {
}
