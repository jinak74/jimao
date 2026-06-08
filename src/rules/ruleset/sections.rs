use std::hash::Hash;

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

#[derive(Debug, Clone, Copy)]
pub struct ProductionRules {

    pub build_speed: NativeF64Bits,

    pub multiple_factory: NativeF32Bits,

    pub low_power_penalty_modifier: NativeF32Bits,

    pub min_low_power_production_speed: NativeF32Bits,

    pub max_low_power_production_speed: NativeF32Bits,

    pub wall_build_speed_coefficient: NativeF64Bits,
}

impl Default for ProductionRules {
    fn default() -> Self {
        Self {
            build_speed: NativeF64Bits::ONE,
            multiple_factory: NativeF32Bits::ONE,
            low_power_penalty_modifier: NativeF32Bits::ONE,
            min_low_power_production_speed: NativeF32Bits::from_bits(0.5_f32.to_bits()),
            max_low_power_production_speed: NativeF32Bits::from_bits(0x3F66_6666),
            wall_build_speed_coefficient: NativeF64Bits::HALF,
        }
    }
}

impl ProductionRules {

    pub(super) fn from_ini(ini: &IniFile) -> Self {
        let mut rules = Self::default();
        let Some(general) = ini.section("General") else {
            return rules;
        };
        rules.min_low_power_production_speed = general.read_double_to_float(
            "MinLowPowerProductionSpeed",
            rules.min_low_power_production_speed,
        );
        rules.max_low_power_production_speed = general.read_double_to_float(
            "MaxLowPowerProductionSpeed",
            rules.max_low_power_production_speed,
        );
        rules.low_power_penalty_modifier = general
            .read_double_to_float("LowPowerPenaltyModifier", rules.low_power_penalty_modifier);
        rules.multiple_factory =
            general.read_double_to_float("MultipleFactory", rules.multiple_factory);
        rules.build_speed = general.read_double_bits("BuildSpeed", rules.build_speed);
        rules.wall_build_speed_coefficient = general.read_double_bits(
            "WallBuildSpeedCoefficient",
            rules.wall_build_speed_coefficient,
        );
        rules
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParadropList {

    pub infantry: Vec<String>,

    pub counts: Vec<i32>,
}

impl ParadropList {

    pub(super) fn read_counts(general: &crate::rules::ini_parser::IniSection, key: &str) -> Self {
        let counts = if crate::rules::ares_switch::ares_way() {
            crate::rules::ares_switch::not_ares_read(|| general.read_ares_int_list(key))
        } else {
            general.read_int_list(key)
        };
        Self {
            infantry: Vec::new(),
            counts: counts.unwrap_or_default(),
        }
    }
}

const DIFFICULTY_REPAIR_DELAY_DEFAULT: f64 = 0.02;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DifficultyRules {
    pub firepower: f64,
    pub ground_speed: f64,
    pub air_speed: f64,
    pub armor: f64,
    pub rof: f64,
    pub cost: f64,
    pub build_time: f64,
    pub repair_delay: f64,
    pub build_delay: f64,

    pub destroy_walls: bool,
}

impl Default for DifficultyRules {
    fn default() -> Self {
        Self {
            firepower: 1.0,
            ground_speed: 1.0,
            air_speed: 1.0,
            armor: 1.0,
            rof: 1.0,
            cost: 1.0,
            build_time: 1.0,
            repair_delay: DIFFICULTY_REPAIR_DELAY_DEFAULT,
            build_delay: 0.03,
            destroy_walls: true,
        }
    }
}

impl DifficultyRules {

    pub(crate) fn read_pass(section: &crate::rules::ini_parser::IniSection) -> Self {
        let firepower = section.read_double("FirePower", 1.0);
        let ground_speed = section.read_double("Groundspeed", 1.0);
        let air_speed = section.read_double("Airspeed", 1.0);
        let armor = section.read_double("Armor", 1.0);
        let rof = section.read_double("ROF", 1.0);
        let cost = section.read_double("Cost", 1.0);
        let repair_delay = section.read_double("RepairDelay", DIFFICULTY_REPAIR_DELAY_DEFAULT);
        let build_delay = section.read_double("BuildDelay", 0.03);
        let build_time = section.read_double("BuildTime", 1.0);
        let destroy_walls = section.read_bool("DestroyWalls", true);
        Self {
            firepower,
            ground_speed,
            air_speed,
            armor,
            rof,
            cost,
            build_time,
            repair_delay,
            build_delay,
            destroy_walls,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GeneralBuildingTypes {
    pub gdi_gate_one: Option<String>,
    pub gdi_gate_two: Option<String>,
    pub nod_gate_one: Option<String>,
    pub nod_gate_two: Option<String>,
    pub wall_tower: Option<String>,

    pub gdi_power_plant: Option<String>,

    pub nod_regular_power: Option<String>,

    pub nod_advanced_power: Option<String>,

    pub third_power_plant: Option<String>,
}

impl GeneralBuildingTypes {

    pub fn stands_on_gdi_wall(&self, type_id: &str) -> bool {
        [&self.wall_tower, &self.gdi_gate_one, &self.gdi_gate_two]
            .into_iter()
            .any(|name| {
                name.as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(type_id))
            })
    }

    pub fn stands_on_nod_wall(&self, type_id: &str) -> bool {
        [&self.nod_gate_one, &self.nod_gate_two]
            .into_iter()
            .any(|name| {
                name.as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(type_id))
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DetailRules {
    pub min_frame_rate_normal: i32,
    pub min_frame_rate_movie: i32,
    pub buffer_zone_width: i32,
}

impl Default for DetailRules {
    fn default() -> Self {
        Self {
            min_frame_rate_normal: 15,
            min_frame_rate_movie: 20,
            buffer_zone_width: 5,
        }
    }
}

impl DetailRules {
    pub(crate) fn read_pass(self, audio_visual: &IniSection) -> Self {
        Self {
            min_frame_rate_normal: audio_visual
                .read_int("DetailMinFrameRateNormal", self.min_frame_rate_normal),
            min_frame_rate_movie: audio_visual
                .read_int("DetailMinFrameRateMovie", self.min_frame_rate_movie),
            buffer_zone_width: audio_visual
                .read_int("DetailBufferZoneWidth", self.buffer_zone_width),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PrismSupportRules {

    pub modifier: i32,

    #[serde(default)]
    pub npatch_modifier: i32,

    pub max: i32,

    pub delay: i32,

    pub duration: i32,
}

impl Default for PrismSupportRules {

    fn default() -> Self {
        Self {
            modifier: 100,
            npatch_modifier: 100,
            max: 8,
            delay: 100,
            duration: 15,
        }
    }
}

impl PrismSupportRules {

    pub(crate) fn read_pass(self, general: &crate::rules::ini_parser::IniSection) -> Self {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
        let current = f64::from(self.modifier);

        let current = if crate::rules::ares_switch::ares_way() {
            f64::from_bits(
                X87::store_f64_masked_chop(X87::div(
                    X87::load_f64(NativeF64Bits::from_bits(current.to_bits())),
                    X87::load_f64(NativeF64Bits::from_bits(100.0_f64.to_bits())),
                ))
                .bits(),
            )
        } else {
            current
        };
        let percent = general.read_double("PrismSupportModifier", current);
        let modifier = X87::ftol_i32_low_masked(X87::mul(
            X87::load_f64(NativeF64Bits::from_bits(percent.to_bits())),
            X87::load_f64(NativeF64Bits::from_bits(100.0_f64.to_bits())),
        ));

        let npatch_modifier = if general.is_present("PrismSupportModifier") {
            modifier
        } else {
            self.npatch_modifier
        };
        Self {
            modifier,
            npatch_modifier,
            max: general.read_int("PrismSupportMax", self.max),
            delay: general.read_int("PrismSupportDelay", self.delay),
            duration: general.read_int("PrismSupportDuration", self.duration),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GarrisonRules {

    pub occupy_damage_multiplier: f32,

    pub occupy_rof_multiplier: f32,

    pub occupy_weapon_range: i32,

    pub bunker_damage_multiplier: f32,

    pub bunker_rof_multiplier: f32,

    pub bunker_weapon_range_bonus: i32,

    pub open_topped_damage_multiplier: f32,

    pub open_topped_range_bonus: i32,
}

impl Default for GarrisonRules {
    fn default() -> Self {
        Self {
            occupy_damage_multiplier: 1.0,
            occupy_rof_multiplier: 1.0,
            occupy_weapon_range: 5,
            bunker_damage_multiplier: 1.0,
            bunker_rof_multiplier: 1.0,
            bunker_weapon_range_bonus: 2,
            open_topped_damage_multiplier: 1.0,
            open_topped_range_bonus: 2,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ElevationModel {

    pub increment: i32,

    pub increment_bonus: NativeF64Bits,

    pub bonus_cap: NativeF64Bits,
}

impl Default for ElevationModel {

    fn default() -> Self {
        Self {
            increment: 0,
            increment_bonus: NativeF64Bits::ONE,
            bonus_cap: NativeF64Bits::POSITIVE_ZERO,
        }
    }
}

impl ElevationModel {
    pub(super) fn from_ini(ini: &IniFile) -> Self {
        let section = ini.section_or_empty("ElevationModel");
        let d = Self::default();
        Self {
            increment: section.read_int("ElevationIncrement", d.increment),
            increment_bonus: section.read_double_bits("ElevationIncrementBonus", d.increment_bonus),
            bonus_cap: section.read_double_bits("ElevationBonusCap", d.bonus_cap),
        }
    }
}

impl GarrisonRules {
    pub(super) fn from_ini(ini: &IniFile) -> Self {

        let section = ini.section_or_empty("CombatDamage");
        let d = Self::default();
        Self {
            occupy_damage_multiplier: section
                .read_float("OccupyDamageMultiplier", d.occupy_damage_multiplier),
            occupy_rof_multiplier: section
                .read_float("OccupyROFMultiplier", d.occupy_rof_multiplier),
            occupy_weapon_range: section.read_int("OccupyWeaponRange", d.occupy_weapon_range),
            bunker_damage_multiplier: section
                .read_float("BunkerDamageMultiplier", d.bunker_damage_multiplier),
            bunker_rof_multiplier: section
                .read_float("BunkerROFMultiplier", d.bunker_rof_multiplier),
            bunker_weapon_range_bonus: section
                .read_int("BunkerWeaponRangeBonus", d.bunker_weapon_range_bonus),
            open_topped_damage_multiplier: section.read_float(
                "OpenToppedDamageMultiplier",
                d.open_topped_damage_multiplier,
            ),
            open_topped_range_bonus: section
                .read_int("OpenToppedRangeBonus", d.open_topped_range_bonus),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BridgeRules {

    pub strength: i32,

    #[cfg(test)]
    pub destroyable_by_default: bool,

    pub explosions: Vec<String>,

    #[cfg(test)]
    pub voxel_max: u8,

    pub repair_sound: Option<String>,
}

impl Default for BridgeRules {
    fn default() -> Self {
        Self {
            strength: 1000,
            #[cfg(test)]
            destroyable_by_default: true,
            explosions: Vec::new(),
            #[cfg(test)]
            voxel_max: 3,
            repair_sound: None,
        }
    }
}

impl BridgeRules {
    pub(super) fn from_ini(ini: &IniFile) -> Self {

        let strength = ini
            .section("CombatDamage")
            .map_or(1000, |section| section.read_int("BridgeStrength", 1000));

        let explosions = Vec::new();
        #[cfg(test)]
        let voxel_max = ini
            .section_or_empty("General")
            .read_int("BridgeVoxelMax", 3)
            .clamp(0, 255) as u8;
        let repair_sound = ini
            .section_or_empty("AudioVisual")
            .read_name("RepairBridgeSound", 0x80)
            .map(str::to_uppercase);
        Self {
            strength,
            #[cfg(test)]
            destroyable_by_default: true,
            explosions,
            #[cfg(test)]
            voxel_max,
            repair_sound,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RadiationRules {

    pub duration_multiple: i32,

    pub application_delay: i32,

    pub level_max: i32,

    pub level_delay: i32,

    pub light_delay: i32,

    pub level_factor: f64,

    pub light_factor: SimFixed,

    pub tint_factor: SimFixed,

    pub color: (u8, u8, u8),

    pub site_warhead: String,

    #[cfg(feature = "phobos")]
    pub use_global_rad_application_delay: bool,

    #[cfg(feature = "phobos")]
    pub application_delay_building: i32,

    #[cfg(feature = "phobos")]
    pub building_damage_max_count: i32,

    #[cfg(feature = "phobos")]
    pub site_warhead_detonate: bool,

    #[cfg(feature = "phobos")]
    pub site_warhead_detonate_full: bool,

    #[cfg(feature = "phobos")]
    pub has_owner: bool,

    #[cfg(feature = "phobos")]
    pub has_invoker: bool,

    #[cfg(feature = "phobos")]
    pub(crate) radiation_types: crate::rules::phobos_radiation::RadiationTypeCatalog,
}

impl Default for RadiationRules {
    fn default() -> Self {
        Self {
            duration_multiple: 1,
            application_delay: 16,
            level_max: 500,
            level_delay: 90,
            light_delay: 90,
            level_factor: 0.2,
            light_factor: SimFixed::from_num(0.1_f32),
            tint_factor: SimFixed::from_num(1.0_f32),

            color: (0, 0, 0),
            site_warhead: String::new(),

            #[cfg(feature = "phobos")]
            use_global_rad_application_delay: true,
            #[cfg(feature = "phobos")]
            application_delay_building: 0,
            #[cfg(feature = "phobos")]
            building_damage_max_count: -1,
            #[cfg(feature = "phobos")]
            site_warhead_detonate: false,
            #[cfg(feature = "phobos")]
            site_warhead_detonate_full: true,
            #[cfg(feature = "phobos")]
            has_owner: false,
            #[cfg(feature = "phobos")]
            has_invoker: false,
            #[cfg(feature = "phobos")]
            radiation_types: crate::rules::phobos_radiation::RadiationTypeCatalog::default(),
        }
    }
}

impl RadiationRules {
    pub(super) fn from_ini(ini: &IniFile) -> Self {
        let d = Self::default();
        let Some(section) = ini.section("Radiation") else {
            return d;
        };
        let [red, green, blue] =
            section.read_color_rgb("RadColor", [d.color.0, d.color.1, d.color.2], None);
        Self {
            duration_multiple: section.read_int("RadDurationMultiple", d.duration_multiple),

            application_delay: section
                .read_int("RadApplicationDelay", d.application_delay)
                .max(1),
            level_max: section.read_int("RadLevelMax", d.level_max),
            level_delay: section.read_int("RadLevelDelay", d.level_delay).max(1),
            light_delay: section.read_int("RadLightDelay", d.light_delay).max(1),

            level_factor: section.read_double("RadLevelFactor", d.level_factor),

            light_factor: SimFixed::saturating_from_num(
                section.read_double("RadLightFactor", d.light_factor.to_num()) as f32,
            ),
            tint_factor: SimFixed::saturating_from_num(
                section.read_double("RadTintFactor", d.tint_factor.to_num()) as f32,
            ),
            color: (red, green, blue),

            site_warhead: d.site_warhead,
            #[cfg(feature = "phobos")]
            use_global_rad_application_delay: section
                .read_bool("UseGlobalRadApplicationDelay", true),
            #[cfg(feature = "phobos")]
            application_delay_building: section.read_int("RadApplicationDelay.Building", 0),
            #[cfg(feature = "phobos")]
            building_damage_max_count: section.read_int("RadBuildingDamageMaxCount", -1),
            #[cfg(feature = "phobos")]
            site_warhead_detonate: section.read_bool("RadSiteWarhead.Detonate", false),
            #[cfg(feature = "phobos")]
            site_warhead_detonate_full: section.read_bool("RadSiteWarhead.Detonate.Full", true),
            #[cfg(feature = "phobos")]
            has_owner: section.read_bool("RadHasOwner", false),
            #[cfg(feature = "phobos")]
            has_invoker: section.read_bool("RadHasInvoker", false),
            #[cfg(feature = "phobos")]
            radiation_types: crate::rules::phobos_radiation::RadiationTypeCatalog::default(),
        }
    }
}
