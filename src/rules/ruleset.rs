use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;

use crate::rules::ares_prerequisites::GenericPrerequisites;
use crate::rules::combat_damage::CombatDamageDefaults;
use crate::rules::crate_rules::CrateRules;
#[cfg(test)]
use crate::rules::error::RulesError;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::mission_data::MissionControl;
#[cfg(test)]
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::native_processing::{CountryVeterancyState, ProcessedRulesLayers};
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::particle_system_type::{ParticleSystemType, ParticleSystemTypeId};
use crate::rules::particle_type::ParticleType;
use crate::rules::prerequisite::Prerequisite;
use crate::rules::projectile_type::ProjectileType;
use crate::rules::radar_event_config::RadarEventConfig;
use crate::rules::smudge_type::SmudgeTypeRegistry;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::terrain_rules::TerrainRules;
use crate::rules::tiberium_type::TiberiumTypeRegistry;
use crate::rules::voxel_anim_type::{VoxelAnimType, VoxelAnimTypeId};
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
#[cfg(test)]
use crate::util::fixed_math::SimFixed;
use crate::util::lookup_hash::LookupMap;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

mod assets;
mod config_hash;
mod country_side;
mod extensions;
mod general;
mod loading;
mod lookup;
mod sections;
mod sound_names;

pub use general::GeneralRules;
pub(crate) use general::{
    DEFAULT_AMBIENT_CHANGE_RATE, DEFAULT_AMBIENT_CHANGE_STEP, DEFAULT_MAXIMUM_CHEER_RATE,
    DEFAULT_SURVIVOR_DIVISORS, ambient_change_terms, default_fog_rate, default_shroud_rate,
    read_cliff_back_impassability,
};
#[cfg(feature = "phobos")]
pub(crate) use general::{DEFAULT_MISSING_CAMEO, default_missing_cameo};
pub use sections::{
    BridgeRules, DetailRules, DifficultyRules, ElevationModel, GarrisonRules, GeneralBuildingTypes,
    ParadropList, PrismSupportRules, ProductionRules, RadiationRules,
};
pub use sound_names::{SoundName, SoundNameId, SoundNames};

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static TYPE_NAME_LOOKUPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };

    static NAME_KEY_COPIES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "building_damage_sound_tests.rs"]
mod building_damage_sound_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "command_bar_sound_rules_tests.rs"]
mod command_bar_sound_rules_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "multiplayer_rules_tests.rs"]
mod multiplayer_rules_tests;

#[derive(Debug, Clone)]
pub struct CountryRules {

    parent_country: String,

    veteran_types: CountryVeterancyState,

    color_scheme: i32,

    multiplay: bool,

    pub multiplay_passive: bool,

    pub wall_owner: bool,

    #[cfg(feature = "phobos")]
    pub attach_effect_attach_types: Vec<String>,

    #[cfg(feature = "phobos")]
    pub attach_effect_duration_overrides: Vec<i32>,

    #[cfg(feature = "phobos")]
    pub attach_effect_delays: Vec<i32>,

    #[cfg(feature = "phobos")]
    pub attach_effect_initial_delays: Vec<i32>,

    #[cfg(feature = "phobos")]
    pub attach_effect_recreation_delays: Vec<i32>,

    #[cfg(feature = "phobos")]
    pub attach_effect_attach_on_owner_change: Option<bool>,

    pub income_mult: NativeF32Bits,

    pub armor_infantry_mult: f32,
    pub armor_units_mult: f32,
    pub armor_aircraft_mult: f32,
    pub armor_buildings_mult: f32,
    pub armor_defenses_mult: f32,

    pub cost_mults: [NativeF32Bits; 5],

    pub speed_mults: [NativeF32Bits; 3],

    pub build_time_mults: [NativeF32Bits; 5],

    pub rof: f64,

    pub firepower: f64,
    pub ground_speed: f64,
    pub air_speed: f64,
    pub armor: f64,
    pub cost: f64,
    pub build_time: f64,

    pub ui_name: Option<String>,

    pub name: Option<String>,

    pub(crate) presentation: crate::rules::ares_country_presentation::AresCountryPresentation,

    pub(crate) paradrop: crate::rules::ares_country_paradrop::AresCountryParadrop,

    pub(crate) power_plants: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HouseCostFactors {
    pub country: [NativeF32Bits; 5],
    pub factory_plant: [NativeF32Bits; 5],
}

impl HouseCostFactors {

    pub(crate) fn adjust(&self, cost: i32, slot: usize) -> i32 {
        use crate::util::native_x87::MaskedX87Chop53 as X87;
        X87::ftol_i32_low_masked(X87::mul(
            X87::mul(X87::load_i32(cost), X87::load_f32(self.factory_plant[slot])),
            X87::load_f32(self.country[slot]),
        ))
    }

    pub(crate) fn ares_factory_plant(
        &self,
        slot: usize,
        multiplier: crate::util::native_x87::NativeF64Bits,
    ) -> NativeF32Bits {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
        let one = X87::load_f64(NativeF64Bits::ONE);
        let discount = X87::sub(one, X87::load_f32(self.factory_plant[slot]));
        let factor = X87::store_f64_masked_chop(X87::sub(
            one,
            X87::mul(discount, X87::load_f64(multiplier)),
        ));
        X87::store_f32_masked_chop(X87::load_f64(factor))
    }

    pub(crate) fn ares_adjust(
        &self,
        cost: i32,
        slot: usize,
        multiplier: crate::util::native_x87::NativeF64Bits,
    ) -> i32 {
        use crate::util::native_x87::MaskedX87Chop53 as X87;
        X87::ftol_i32_low_masked(X87::mul(
            X87::mul(
                X87::load_i32(cost),
                X87::load_f32(self.ares_factory_plant(slot, multiplier)),
            ),
            X87::load_f32(self.country[slot]),
        ))
    }
}

impl Default for CountryRules {
    fn default() -> Self {

        Self {
            veteran_types: CountryVeterancyState::default(),
            color_scheme: 0,
            parent_country: String::new(),
            multiplay: false,
            multiplay_passive: false,
            wall_owner: true,
            #[cfg(feature = "phobos")]
            attach_effect_attach_types: Vec::new(),
            #[cfg(feature = "phobos")]
            attach_effect_duration_overrides: Vec::new(),
            #[cfg(feature = "phobos")]
            attach_effect_delays: Vec::new(),
            #[cfg(feature = "phobos")]
            attach_effect_initial_delays: Vec::new(),
            #[cfg(feature = "phobos")]
            attach_effect_recreation_delays: Vec::new(),
            #[cfg(feature = "phobos")]
            attach_effect_attach_on_owner_change: None,
            income_mult: NativeF32Bits::ONE,
            armor_infantry_mult: 1.0,
            armor_units_mult: 1.0,
            armor_aircraft_mult: 1.0,
            armor_buildings_mult: 1.0,
            armor_defenses_mult: 1.0,
            cost_mults: [NativeF32Bits::ONE; 5],
            speed_mults: [NativeF32Bits::ONE; 3],
            build_time_mults: [NativeF32Bits::ONE; 5],
            rof: 1.0,
            firepower: 1.0,
            ground_speed: 1.0,
            air_speed: 1.0,
            armor: 1.0,
            cost: 1.0,
            build_time: 1.0,
            ui_name: None,
            name: None,
            presentation: crate::rules::ares_country_presentation::AresCountryPresentation::default(
            ),
            paradrop: crate::rules::ares_country_paradrop::AresCountryParadrop::default(),
            power_plants: Vec::new(),
        }
    }
}

impl CountryRules {
    fn from_ini_section(section: &crate::rules::ini_parser::IniSection) -> Self {
        Self {

            veteran_types: CountryVeterancyState::default(),
            color_scheme: 0,
            parent_country: String::new(),
            multiplay: section.read_bool("Multiplay", Self::default().multiplay),
            multiplay_passive: section.read_bool("MultiplayPassive", false),
            wall_owner: section.read_bool("WallOwner", true),
            #[cfg(feature = "phobos")]
            attach_effect_attach_types: section
                .read_list("AttachEffect.AttachTypes", 0x800)
                .map(|tokens| {
                    tokens
                        .into_iter()
                        .map(|token| token.trim().to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_duration_overrides: section
                .read_int_list("AttachEffect.DurationOverrides")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_delays: section
                .read_int_list("AttachEffect.Delays")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_initial_delays: section
                .read_int_list("AttachEffect.InitialDelays")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_recreation_delays: section
                .read_int_list("AttachEffect.RecreationDelays")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_attach_on_owner_change: section.read_phobos_nullable_bool(
                "AttachEffect.AttachOnOwnerChange",
                Self::default().attach_effect_attach_on_owner_change,
            ),

            income_mult: section.read_double_to_float("IncomeMult", NativeF32Bits::ONE),
            armor_infantry_mult: section.read_float("ArmorInfantryMult", 1.0),
            armor_units_mult: section.read_float("ArmorUnitsMult", 1.0),
            armor_aircraft_mult: section.read_float("ArmorAircraftMult", 1.0),
            armor_buildings_mult: section.read_float("ArmorBuildingsMult", 1.0),
            armor_defenses_mult: section.read_float("ArmorDefensesMult", 1.0),
            cost_mults: [
                "CostInfantryMult",
                "CostUnitsMult",
                "CostAircraftMult",
                "CostBuildingsMult",
                "CostDefensesMult",
            ]
            .map(|key| section.read_double_to_float(key, NativeF32Bits::ONE)),
            speed_mults: ["SpeedInfantryMult", "SpeedUnitsMult", "SpeedAircraftMult"]
                .map(|key| section.read_double_to_float(key, NativeF32Bits::ONE)),
            build_time_mults: [
                "BuildTimeInfantryMult",
                "BuildTimeUnitsMult",
                "BuildTimeAircraftMult",
                "BuildTimeBuildingsMult",
                "BuildTimeDefensesMult",
            ]
            .map(|key| section.read_double_to_float(key, NativeF32Bits::ONE)),
            firepower: section.read_double("Firepower", 1.0),
            ground_speed: section.read_double("Groundspeed", 1.0),
            air_speed: section.read_double("Airspeed", 1.0),
            armor: section.read_double("Armor", 1.0),
            rof: section.read_double("ROF", 1.0),
            cost: section.read_double("Cost", 1.0),
            build_time: section.read_double("BuildTime", 1.0),

            ui_name: section.read_name("UIName", 0x20).map(str::to_owned),
            name: section.read_name("Name", 0x31).map(str::to_owned),
            presentation: crate::rules::ares_country_presentation::AresCountryPresentation::default(
            ),
            paradrop: crate::rules::ares_country_paradrop::AresCountryParadrop::default(),
            power_plants: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CountryIdx(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreTheme {
    Campaign { over_par: bool },
    Multiplayer { defeated: bool },
}

pub(crate) const STOCK_UNKNOWN_INSIGNIA: &str = "rani.pcx";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SideScoreArt<'a> {
    pub campaign_background: Option<&'a str>,
    pub campaign_transition: Option<&'a str>,
    pub campaign_animation: Option<&'a str>,
    pub campaign_palette: Option<&'a str>,
    pub multiplayer_background: Option<&'a str>,

    pub multiplayer_bars: Option<&'a str>,
    pub multiplayer_palette: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SideIdx(pub u8);

pub const AI_BASE_SPACING_LIMIT: i32 = 16;

const TYPE_REGISTRIES: &[(&str, ObjectCategory)] = &[
    ("InfantryTypes", ObjectCategory::Infantry),
    ("VehicleTypes", ObjectCategory::Vehicle),
    ("AircraftTypes", ObjectCategory::Aircraft),
    ("BuildingTypes", ObjectCategory::Building),
];

#[derive(Debug, Clone)]
pub struct AnimRef {

    pub name: String,
}

pub(crate) fn native_minutes_to_frames(minutes: f64) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
    X87::ftol_i32_low_masked(X87::mul(
        X87::load_f64(NativeF64Bits::from_bits(minutes.to_bits())),
        X87::load_i32(900),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SpotlightRules {
    pub movement_radius: i32,
    pub location_radius: i32,
    pub speed: crate::util::native_x87::NativeF64Bits,
    pub acceleration: crate::util::native_x87::NativeF64Bits,
    pub angle: crate::util::native_x87::NativeF64Bits,
    pub radius: i32,
}
impl Default for SpotlightRules {
    fn default() -> Self {
        use crate::util::native_x87::NativeF64Bits as D;
        Self {
            movement_radius: 2000,
            location_radius: 1000,
            speed: D::from_bits(0x3fa999999999999a),
            acceleration: D::from_bits(0x3f747ae147ae147b),
            angle: D::from_bits(0x4034000000000000),
            radius: 175,
        }
    }
}
impl SpotlightRules {
    pub(crate) fn read_pass(&mut self, section: &IniSection) {
        self.movement_radius = section.read_int("SpotlightMovementRadius", self.movement_radius);
        self.location_radius = section.read_int("SpotlightLocationRadius", self.location_radius);
        self.speed = section.read_double_bits("SpotlightSpeed", self.speed);
        self.acceleration = section.read_double_bits("SpotlightAcceleration", self.acceleration);
        self.angle = section.read_double_bits("SpotlightAngle", self.angle);
        self.radius = section.read_int("SpotlightRadius", self.radius);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AiIonCannonValues {
    pub con_yard: Vec<i32>,
    pub war_factory: Vec<i32>,
    pub power: Vec<i32>,
    pub tech_center: Vec<i32>,
    pub engineer: Vec<i32>,
    pub thief: Vec<i32>,
    pub harvester: Vec<i32>,
    pub mcv: Vec<i32>,
    pub apc: Vec<i32>,
    pub base_defense: Vec<i32>,
    pub plug: Vec<i32>,
    pub helipad: Vec<i32>,
    pub temple: Vec<i32>,
}

impl AiIonCannonValues {
    fn read(general: &IniSection) -> Self {
        let list = |key: &str| general.read_int_list(key).unwrap_or_default();
        Self {
            con_yard: list("AIIonCannonConYardValue"),
            war_factory: list("AIIonCannonWarFactoryValue"),
            power: list("AIIonCannonPowerValue"),
            tech_center: list("AIIonCannonTechCenterValue"),
            engineer: list("AIIonCannonEngineerValue"),
            thief: list("AIIonCannonThiefValue"),
            harvester: list("AIIonCannonHarvesterValue"),
            mcv: list("AIIonCannonMCVValue"),
            apc: list("AIIonCannonAPCValue"),
            base_defense: list("AIIonCannonBaseDefenseValue"),
            plug: list("AIIonCannonPlugValue"),
            helipad: list("AIIonCannonHelipadValue"),
            temple: list("AIIonCannonTempleValue"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CountryDifficultyBiases {
    pub firepower: NativeF64Bits,
    pub ground_speed: NativeF64Bits,
    pub air_speed: NativeF64Bits,
    pub armor: NativeF64Bits,
    pub rof: NativeF64Bits,
    pub cost: NativeF64Bits,
    pub build_time: NativeF64Bits,
}

impl Default for CountryDifficultyBiases {
    fn default() -> Self {
        Self {
            firepower: NativeF64Bits::ONE,
            ground_speed: NativeF64Bits::ONE,
            air_speed: NativeF64Bits::ONE,
            armor: NativeF64Bits::ONE,
            rof: NativeF64Bits::ONE,
            cost: NativeF64Bits::ONE,
            build_time: NativeF64Bits::ONE,
        }
    }
}

fn next_rule_set_serial() -> u64 {
    static SERIALS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    SERIALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub struct TypeHandle(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WeaponHandle(u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct WarheadHandle(u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ProjectileHandle(u32);

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WeaponParts {

    rules_serial: u64,
    warhead: Option<WarheadHandle>,
    projectile: Option<ProjectileHandle>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ResolvedWeapon {

    rules_serial: u64,
    handle: Option<WeaponHandle>,
}

#[derive(Clone, Debug, Default)]
pub struct TypeWeapons {

    rules_serial: u64,
    base: Box<[Option<WeaponHandle>]>,
    elite: Box<[Option<WeaponHandle>]>,

    occupy: [Option<WeaponHandle>; 2],
}

impl TypeWeapons {

    #[inline]
    pub(crate) fn slot(&self, index: usize, elite: bool) -> ResolvedWeapon {
        let slots = if elite { &self.elite } else { &self.base };
        ResolvedWeapon {
            rules_serial: self.rules_serial,
            handle: slots.get(index).copied().flatten(),
        }
    }

    #[inline]
    pub(crate) fn occupy(&self, elite: bool) -> ResolvedWeapon {
        ResolvedWeapon {
            rules_serial: self.rules_serial,
            handle: self.occupy[usize::from(elite)],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ResolvedDebris {

    rules_serial: u64,
    types: Box<[Option<VoxelAnimTypeId>]>,
}

pub(super) fn with_upper_name_key<R>(id: &str, f: impl FnOnce(&str) -> R) -> R {
    if !id.bytes().any(|byte| byte.is_ascii_lowercase()) {
        return f(id);
    }
    #[cfg(any(test, feature = "test-support"))]
    NAME_KEY_COPIES.with(|count| count.set(count.get() + 1));
    crate::util::native_string::with_ascii_uppercase(id, f)
}

#[derive(Clone, Debug)]
struct CategoryIndex<V>([LookupMap<String, V>; 4]);

impl<V> Default for CategoryIndex<V> {
    fn default() -> Self {
        Self(Default::default())
    }
}

impl<V: Copy> CategoryIndex<V> {
    fn array(&self, category: ObjectCategory) -> &LookupMap<String, V> {
        &self.0[Self::slot(category)]
    }

    fn slot(category: ObjectCategory) -> usize {
        match category {
            ObjectCategory::Infantry => 0,
            ObjectCategory::Vehicle => 1,
            ObjectCategory::Aircraft => 2,
            ObjectCategory::Building => 3,
        }
    }

    fn get(&self, category: ObjectCategory, id: &str) -> Option<V> {
        with_upper_name_key(id, |key| self.array(category).get(key).copied())
    }

    fn contains(&self, category: ObjectCategory, id: &str) -> bool {
        self.get(category, id).is_some()
    }

    fn insert(&mut self, category: ObjectCategory, id: &str, value: V) {
        self.0[Self::slot(category)].insert(id.to_ascii_uppercase(), value);
    }

    fn get_or_insert(&mut self, category: ObjectCategory, id: &str, value: V) -> V {
        *self.0[Self::slot(category)]
            .entry(id.to_ascii_uppercase())
            .or_insert(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScenarioContentInputs {
    pub effective_map: [u8; 32],
    pub terrain: [u8; 32],
    pub team_ai: [u8; 32],
    pub(crate) jol_projection: JolScenarioProjection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct JolScenarioProjection {
    pub(crate) effective_map: [u8; 32],
    pub(crate) rules_source_hash: u64,
}

#[derive(Debug)]
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub struct RuleSet {
    scenario_content_inputs: Option<ScenarioContentInputs>,

    object_list: Vec<ObjectType>,

    object_index: LookupMap<String, TypeHandle>,

    serial: u64,

    sound_names: SoundNames,

    object_category_index: CategoryIndex<TypeHandle>,

    native_techno_type_order: Vec<(ObjectCategory, String, Option<TypeHandle>)>,

    ares_techno_type_first: LookupMap<String, usize>,

    type_array_indices: CategoryIndex<i32>,

    weapons: LookupMap<String, WeaponHandle>,

    weapon_types: Vec<WeaponType>,

    weapon_array: Vec<(String, bool)>,

    warheads: LookupMap<String, WarheadHandle>,

    warhead_types: Vec<WarheadType>,

    projectiles: LookupMap<String, ProjectileHandle>,

    projectile_types: Vec<ProjectileType>,

    countries: HashMap<String, CountryRules>,

    country_ids: Vec<String>,

    country_indices: LookupMap<String, CountryIdx>,

    country_name_indices: LookupMap<String, CountryIdx>,

    side_ids: Vec<String>,

    personalities: crate::rules::personality::PersonalityCatalog,

    commander_feedback: crate::rules::personality::CommanderFeedbackRules,

    end_game_screens: crate::rules::end_game::EndGameCatalog,

    side_extensions: Vec<crate::rules::ares_side_extension::AresSideExtension>,

    side_indices: HashMap<String, SideIdx>,

    #[cfg(feature = "phobos")]
    side_gdi_positions: Vec<bool>,

    #[cfg(feature = "phobos")]
    pub sw_sidebar: crate::rules::phobos_sw_sidebar::SuperWeaponSidebarGlobals,

    #[cfg(feature = "phobos")]
    pub selection_flash: crate::rules::phobos_selection_flash::SelectionFlashGlobals,

    #[cfg(feature = "phobos")]
    fly_no_wobbles: Option<bool>,

    #[cfg(feature = "phobos")]
    pub power_plant_enhancer: crate::rules::phobos_power_plant_enhancer::PowerPlantEnhancerGlobals,

    #[cfg(feature = "phobos")]
    pub phobos_airburst: crate::rules::phobos_airburst::PhobosAirburstGlobals,

    #[cfg(feature = "phobos")]
    side_sw_sidebar_art: Vec<crate::rules::phobos_sw_sidebar::SuperWeaponSidebarSideArt>,

    country_sides: Vec<Option<SideIdx>>,

    pub color_schemes: Vec<crate::rules::color_scheme::ColorSchemeEntry>,

    pub enemy_team_palette: crate::rules::team_colors::EnemyTeamPalette,

    pub house_color_ramps: crate::rules::house_colors::HouseColorRamps,

    pub color_add: crate::rules::color_add::ColorAddTable,
    pub production: ProductionRules,

    pub general: GeneralRules,

    reveal_trigger_radius: i32,

    pub ai_base_spacing: i32,

    pub shipyard_types: Vec<String>,

    pub repair_bay_types: Vec<String>,

    build_const_types: Vec<String>,

    pub build_power_types: Vec<String>,

    pub build_refinery_types: Vec<String>,

    pub build_barracks_types: Vec<String>,

    pub build_tech_types: Vec<String>,

    pub build_weapons_types: Vec<String>,

    pub build_radar_types: Vec<String>,

    pub allied_base_defense_types: Vec<String>,
    pub soviet_base_defense_types: Vec<String>,
    pub third_base_defense_types: Vec<String>,

    pub concrete_wall_types: Vec<String>,

    pub ns_gate_types: Vec<String>,
    pub ew_gate_types: Vec<String>,

    pub harvester_unit_types: Vec<String>,

    pub ai_slave_miner_number: Vec<i32>,
    pub ai_extra_refineries: Vec<i32>,
    pub allied_base_defense_counts: Vec<i32>,
    pub soviet_base_defense_counts: Vec<i32>,
    pub third_base_defense_counts: Vec<i32>,

    pub tiberium_near_scan: i32,

    pub tiberium_far_scan: i32,

    pub ai_naval_yard_adjacency: i32,

    pub initial_veteran: bool,

    pub infantry_ids: Vec<String>,

    pub vehicle_ids: Vec<String>,

    pub aircraft_ids: Vec<String>,

    pub building_ids: Vec<String>,

    prerequisite_lists: [Vec<Prerequisite>; 6],

    ares_prerequisites: Option<GenericPrerequisites>,

    ares_armors: Option<crate::rules::ares_armor::ArmorCatalog>,
    emp_sparkles: Option<String>,

    ares: bool,

    ares_kept_off: bool,

    phobos: bool,

    kratos: bool,

    npatch: bool,

    npatch_fixes: bool,

    ra2: bool,

    reads_ares_way: bool,
    ares_global_controls: crate::rules::native_processing::AresGlobalControls,

    ares_mouse_cursors: crate::rules::ares_mouse_cursor::MouseCursors,

    ares_super_weapon_cursors: HashMap<String, crate::rules::ares_mouse_cursor::SuperWeaponCursors>,

    ares_prerequisite_alternates: HashSet<TypeHandle>,

    ares_super_weapon_metadata:
        BTreeMap<String, crate::rules::superweapon_type::AresSuperWeaponMetadata>,

    #[cfg(feature = "phobos")]
    phobos_super_weapon_metadata:
        BTreeMap<String, crate::rules::superweapon_type::PhobosSuperWeaponAvailability>,

    parallel_ai_queues: crate::rules::phobos_parallel_ai_queues::ParallelAiQueueRules,

    pub terrain_rules: TerrainRules,

    pub tiberium_types: TiberiumTypeRegistry,

    pub terrain_object_types: HashMap<String, TerrainObjectType>,

    overlay_registry: std::sync::Arc<crate::rules::overlay_types::OverlayTypeRegistry>,

    pub bridge_rules: BridgeRules,

    pub crate_rules: CrateRules,

    pub powerups: crate::rules::powerups::PowerupTable,

    pub garrison_rules: GarrisonRules,

    pub allied_wall_transparency: bool,

    pub elevation_model: ElevationModel,

    pub radiation: RadiationRules,

    radiation_site_warhead: Option<WarheadHandle>,

    #[cfg(feature = "phobos")]
    pub(crate) shield_types: crate::rules::phobos_shields::ShieldTypeCatalog,

    #[cfg(feature = "phobos")]
    pub(crate) insignia_types: crate::rules::insignia_type::InsigniaTypeCatalog,

    #[cfg(feature = "phobos")]
    pub(crate) phobos_draw_globals: crate::rules::insignia_type::PhobosDrawGlobals,

    #[cfg(feature = "phobos")]
    pub(crate) shield_globals: crate::rules::phobos_shields::ShieldGlobals,

    #[cfg(feature = "phobos")]
    pub(crate) crit_globals: crate::rules::phobos_crit::CritGlobals,

    #[cfg(feature = "phobos")]
    pub(crate) invulnerability_globals: crate::rules::invulnerability_rules::InvulnerabilityGlobals,

    #[cfg(feature = "phobos")]
    pub(crate) phobos_warhead_anim: crate::rules::phobos_warhead_anim::PhobosWarheadAnimGlobals,

    #[cfg(feature = "phobos")]
    pub(crate) digital_display_types: crate::rules::digital_display::DigitalDisplayTypeCatalog,

    #[cfg(feature = "phobos")]
    pub(crate) digital_display_globals: crate::rules::digital_display::DigitalDisplayGlobals,

    #[cfg(feature = "phobos")]
    pub(crate) attach_effect_types: crate::rules::attach_effect::AttachEffectTypeCatalog,

    #[cfg(feature = "phobos")]
    pub(crate) attach_effect_globals: crate::rules::attach_effect::AttachEffectGlobals,

    #[cfg(feature = "phobos")]
    pub(crate) placement_preview_globals:
        crate::rules::phobos_placement_preview::PlacementPreviewGlobals,

    pub(crate) skirmish_color_mode: crate::rules::skirmish_colors::SkirmishColorMode,

    pub radar_event_config: RadarEventConfig,

    pub super_weapons: HashMap<String, SuperWeaponType>,

    pub super_weapon_order: Vec<String>,

    pub combat_damage: CombatDamageDefaults,

    pub bridge_warheads: crate::rules::bridge_warheads::BridgeWarheads,

    pub mind_control: crate::rules::mind_control_rules::MindControlRules,

    pub missile_spawn: crate::rules::missile_spawn::MissileSpawnRules,

    pub c4_delay: f64,

    particle_types: Vec<ParticleType>,

    particle_system_types: Vec<ParticleSystemType>,

    particle_system_types_by_name: HashMap<String, ParticleSystemTypeId>,

    voxel_anim_types: Vec<VoxelAnimType>,

    voxel_anim_types_by_name: HashMap<String, VoxelAnimTypeId>,

    pub smudge_types: SmudgeTypeRegistry,

    art_registry: crate::rules::art_data::ArtRegistry,

    pub anim_type_names: BTreeSet<String>,

    anim_type_art_read_states: Vec<(String, bool)>,

    anim_type_images: Vec<(String, crate::rules::object_image::ObjectImageState)>,

    anim_type_references: Vec<(String, crate::rules::native_processing::AnimTypeReferences)>,

    effect_assets: crate::rules::effect_asset_catalog::EffectAssetCatalog,

    voxel_assets: crate::rules::voxel_asset_catalog::VoxelAssetCatalog,
    pub(crate) voxel_model_plan: super::voxel_model_plan::VoxelModelPlan,

    buildup_assets: crate::rules::buildup_asset_catalog::BuildupAssetCatalog,

    rubble_assets: crate::rules::building_rubble::RubbleAssetCatalog,

    terrain_assets: crate::rules::terrain_asset_catalog::TerrainAssetCatalog,

    alpha_images: crate::rules::alpha_image_assets::AlphaImageCatalog,

    animation_sequences: BTreeMap<String, crate::rules::animation_sequence::SequenceSet>,

    animation_sequence_by_handle: Vec<Option<crate::rules::animation_sequence::SequenceSet>>,

    unit_shp_read_states: BTreeMap<String, crate::rules::shp_vehicle_sequence::UnitShpReadState>,

    pub mission_control: MissionControl,

    source_ini_hash: u64,
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum SoundReferenceSource<'a> {
    Processed(&'a ProcessedRulesLayers),
    #[cfg(any(test, feature = "test-support"))]
    Fixture(&'a IniFile),
}

impl<'a> From<&'a ProcessedRulesLayers> for SoundReferenceSource<'a> {
    fn from(value: &'a ProcessedRulesLayers) -> Self {
        Self::Processed(value)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl<'a> From<&'a IniFile> for SoundReferenceSource<'a> {
    fn from(value: &'a IniFile) -> Self {
        Self::Fixture(value)
    }
}

impl<'a> SoundReferenceSource<'a> {
    fn ini(self) -> &'a IniFile {
        match self {
            Self::Processed(processed) => processed.ini(),
            #[cfg(any(test, feature = "test-support"))]
            Self::Fixture(ini) => ini,
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "map_lighting_tests.rs"]
mod map_lighting_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "name_lookup_tests.rs"]
mod name_lookup_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "global_promotion_tests.rs"]
mod global_promotion_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "ares_script_conversion_tests.rs"]
mod ares_script_conversion_tests;
