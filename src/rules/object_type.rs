use glam::IVec3;

use crate::rules::ini_parser::IniSection;
pub use crate::rules::ini_parser::ini_value::TechnoTypeCategory;
use crate::rules::jumpjet_params::JumpjetParams;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
#[cfg(test)]
use crate::rules::sound_ini::SoundRegistry;
use crate::rules::terrain_rules::LandType;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

mod queries;
mod reader;

use crate::rules::threat_coefficients;

pub(crate) fn read_object_theater_flags(
    image_art: &IniSection,
    current: (bool, bool),
) -> (bool, bool) {
    (
        image_art.read_bool("Theater", current.0),
        image_art.read_bool("NewTheater", current.1),
    )
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ObjectCategory {
    Infantry,
    Vehicle,
    Aircraft,
    Building,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum VhpScan {
    #[default]
    None = 0,
    Normal = 1,
    Strong = 2,
}

impl VhpScan {

    fn read_ini(section: &IniSection) -> Self {
        section.read_string_with("VHPScan", 0x80, Self::None, |current, value| {
            let Some(token) = crate::rules::ini_value::strtok(value, &[',']).next() else {

                return current;
            };
            if token.eq_ignore_ascii_case("None") {
                Self::None
            } else if token.eq_ignore_ascii_case("Normal") {
                Self::Normal
            } else if token.eq_ignore_ascii_case("Strong") {
                Self::Strong
            } else {
                current
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetZoneScanType {

    #[default]
    Same,

    Any,

    InRange,
}

impl TargetZoneScanType {

    fn read_ini(section: &IniSection) -> Self {
        section.read_string_with("TargetZoneScanType", 2048, Self::Same, |current, value| {
            if value.eq_ignore_ascii_case("same") {
                Self::Same
            } else if value.eq_ignore_ascii_case("any") {
                Self::Any
            } else if value.eq_ignore_ascii_case("inrange") {
                Self::InRange
            } else {
                log::warn!(
                    "[{}] TargetZoneScanType={value}: expected same, any or inrange",
                    section.name
                );
                current
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildCategory {
    Tech,
    Resource,
    Power,
    Infrastructure,
    Combat,
}

impl BuildCategory {
    fn from_ini(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tech" => Some(Self::Tech),
            "resource" | "resoure" => Some(Self::Resource),
            "power" => Some(Self::Power),
            "infrastructure" => Some(Self::Infrastructure),
            "combat" => Some(Self::Combat),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum PipScale {
    #[default]
    None = 0,
    Ammo = 1,
    Tiberium = 2,
    Passengers = 3,
    Power = 4,
    MindControl = 5,
}

impl PipScale {
    fn from_ini(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "ammo" => Self::Ammo,
            "tiberium" => Self::Tiberium,
            "passengers" => Self::Passengers,
            "power" => Self::Power,
            "mindcontrol" => Self::MindControl,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct InfantryPips {
    pip: u32,
    occupy_pip: u32,
}

impl Default for InfantryPips {
    fn default() -> Self {
        Self {
            pip: 1,
            occupy_pip: 7,
        }
    }
}

impl InfantryPips {
    pub(crate) fn apply_pass(&mut self, section: &IniSection) {
        self.pip = section.read_pip("Pip", self.pip);
        self.occupy_pip = section.read_pip("OccupyPip", self.occupy_pip);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct InfantryArt {
    crawls: bool,
    discharge_frames: [i32; 4],
}

impl Default for InfantryArt {
    fn default() -> Self {
        Self {
            crawls: true,
            discharge_frames: [0; 4],
        }
    }
}

impl InfantryArt {

    pub(crate) fn read_pass(&mut self, section: &IniSection) {
        self.crawls = section.read_bool("Crawls", self.crawls);
        crate::rules::art_data::read_infantry_discharge_frames(section, &mut self.discharge_frames);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct InfantryInfiltration {
    infiltrate: bool,
    c4: bool,
    engineer: bool,
    agent: bool,
    #[serde(default)]
    thief: Option<bool>,
    #[serde(default)]
    vehicle_thief: Option<bool>,
}

impl InfantryInfiltration {
    pub(crate) fn apply_pass(&mut self, section: &IniSection) {

        self.infiltrate = section.read_bool("Infiltrate", self.infiltrate);
        self.c4 = section.read_bool("C4", self.c4);
        self.engineer = section.read_bool("Engineer", self.engineer);
        self.agent = section.read_bool("Agent", self.agent);

        self.thief = Some(section.read_bool("Thief", self.thief.unwrap_or(false)));
        self.vehicle_thief =
            Some(section.read_bool("VehicleThief", self.vehicle_thief.unwrap_or(false)));
        self.infiltrate |= self.c4 || self.engineer || self.agent;
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "infantry_infiltration_tests.rs"]
mod infiltration_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FactoryType {

    BuildingType,

    InfantryType,

    UnitType,

    AircraftType,
}

impl FactoryType {

    pub(crate) const fn for_production_rtti(value: i32) -> Option<Self> {
        match value {
            6 | 7 => Some(Self::BuildingType),
            15 | 16 => Some(Self::InfantryType),
            1 | 40 => Some(Self::UnitType),
            2 | 3 => Some(Self::AircraftType),
            _ => None,
        }
    }

    const fn from_rtti(value: i32) -> Option<Self> {
        match value {
            7 => Some(Self::BuildingType),
            16 => Some(Self::InfantryType),
            40 => Some(Self::UnitType),
            3 => Some(Self::AircraftType),
            _ => None,
        }
    }

    pub const fn for_category(category: ObjectCategory) -> Self {
        match category {
            ObjectCategory::Infantry => Self::InfantryType,
            ObjectCategory::Vehicle => Self::UnitType,
            ObjectCategory::Aircraft => Self::AircraftType,
            ObjectCategory::Building => Self::BuildingType,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DockPad {
    pub lepton_offset: (i32, i32, i32),
}

pub const HIDDEN_OCCUPY_SLOT_COUNT: usize = 8;

pub const WEAPON_SLOT_COUNT: usize = 18;

pub const WEAPON_COUNT_LIMIT: i32 = 1024;

pub const DOCK_CONTACT_LIMIT: i32 = 256;

pub const DEBRIS_LIMIT: i32 = 256;

pub const SPAWNS_NUMBER_LIMIT: i32 = 128;

pub const SLAVES_NUMBER_LIMIT: i32 = 128;

pub const WEAPON_SLOT_PRIMARY: usize = 0;

pub const WEAPON_SLOT_SECONDARY: usize = 1;

pub(crate) const DEFAULT_TECH_LEVEL: i32 = 255;

pub(crate) const DEFAULT_LEPTON_MIND_CONTROL_OFFSET: i32 = 70;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BuildingHiddenOccupancyProfile {
    pub can_hide_things: bool,
    pub occupy_height: i32,
    pub add_occupy: [Option<(i16, i16)>; HIDDEN_OCCUPY_SLOT_COUNT],
    pub remove_occupy: [Option<(i16, i16)>; HIDDEN_OCCUPY_SLOT_COUNT],
}

impl Default for BuildingHiddenOccupancyProfile {
    fn default() -> Self {
        Self {
            can_hide_things: true,
            occupy_height: 2,
            add_occupy: [None; HIDDEN_OCCUPY_SLOT_COUNT],
            remove_occupy: [None; HIDDEN_OCCUPY_SLOT_COUNT],
        }
    }
}

#[cfg(feature = "phobos")]
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PhobosOreGathering {

    pub anims: Vec<String>,

    pub tiberiums: Vec<i32>,

    pub frames_per_dir: Vec<i32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HouseMasks {
    owner: u32,
    required: u32,
    forbidden: u32,
}

impl HouseMasks {
    pub(crate) fn derive(object: &ObjectType, rules: &crate::rules::ruleset::RuleSet) -> Self {
        Self {
            owner: rules.house_type_mask(&object.owner),
            required: if object.required_houses.is_empty()
                && !object.required_houses_explicitly_empty
            {
                u32::MAX
            } else {
                rules.house_type_mask(&object.required_houses)
            },
            forbidden: rules.house_type_mask(&object.forbidden_houses),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BarrelVoxelOffsets {

    pub pitch_pivot: [i32; 3],

    pub rotate_pivot: [i32; 3],

    pub building_pivot: [i32; 3],
}

#[derive(Debug, Clone)]
pub struct ObjectType {

    pub id: String,

    pub(crate) alpha_image: String,

    pub category: ObjectCategory,

    pub techno_category: TechnoTypeCategory,

    target_coord_offset: [i32; 3],

    half_damage_smoke_location1: [i32; 3],
    half_damage_smoke_location2: [i32; 3],

    pub name: Option<String>,

    pub ui_name: Option<String>,

    pub cost: i32,

    pub soylent: i32,

    pub points: i32,

    pub factory_plant: bool,

    pub cost_bonuses: [crate::util::native_x87::NativeF32Bits; 5],

    pub explosion_anims: Vec<String>,

    pub destroy_anims: Vec<String>,

    pub trainable: bool,

    pub burst_delays: [i32; 4],

    pub dead_bodies: Vec<String>,

    pub not_human: bool,

    pub strength: i32,

    pub dont_score: bool,

    nominal: bool,

    pub special_threat_value: f64,

    pub threat_posed: i32,

    pub leadership_rating: i32,

    threat_coefficients: super::threat_coefficients::ThreatCoefficients,

    pub threat_avoidance_coefficient: crate::util::native_x87::NativeF64Bits,

    pub armor: String,
    armor_id: crate::rules::armor::ArmorId,

    #[cfg(feature = "phobos")]
    shield_type: Option<String>,

    #[cfg(feature = "phobos")]
    digital_display_types: Vec<String>,

    #[cfg(feature = "phobos")]
    attach_effect_attach_types: Vec<String>,

    #[cfg(feature = "phobos")]
    attach_effect_duration_overrides: Vec<i32>,

    #[cfg(feature = "phobos")]
    attach_effect_delays: Vec<i32>,

    #[cfg(feature = "phobos")]
    attach_effect_initial_delays: Vec<i32>,

    #[cfg(feature = "phobos")]
    attach_effect_recreation_delays: Vec<i32>,

    #[cfg(feature = "phobos")]
    digital_display_disable: bool,

    #[cfg(feature = "phobos")]
    digital_display_health_fake_at_disguise: Option<bool>,

    #[cfg(feature = "phobos")]
    open_topped_use_transport_range_modifiers: Option<bool>,

    #[cfg(feature = "phobos")]
    placement_preview: bool,

    #[cfg(feature = "phobos")]
    placement_preview_shape: Option<String>,

    #[cfg(feature = "phobos")]
    placement_preview_shape_frame: Option<i32>,

    #[cfg(feature = "phobos")]
    placement_preview_offset: [i32; 3],

    #[cfg(feature = "phobos")]
    placement_preview_remap: bool,

    #[cfg(feature = "phobos")]
    placement_preview_palette: Option<String>,

    #[cfg(feature = "phobos")]
    placement_preview_translucency: Option<crate::rules::phobos_placement_preview::Translucency>,

    pub speed: i32,

    pub walk_rate: i32,

    pub idle_rate: i32,

    pub weight: SimFixed,

    pub accel_factor: NativeF64Bits,

    pub decel_factor: NativeF64Bits,

    pub accelerates: bool,

    pub passive: bool,

    pub is_train: bool,

    pub slowdown_distance: i32,

    pub(crate) flight_level: i32,

    pub(crate) is_dropship: bool,

    #[cfg(feature = "phobos")]
    pub(crate) fly_no_wobbles: Option<bool>,

    #[cfg(feature = "phobos")]
    pub(crate) laser_target_color: Option<i32>,

    #[cfg(feature = "phobos")]
    pub(crate) airstrike_line_color: Option<[u8; 3]>,

    voxel_shadow_index: i32,

    pitch_speed: NativeF64Bits,

    roll_angle: NativeF64Bits,

    pub(crate) pitch_angle: SimFixed,

    pub(crate) aux_sound1: Option<String>,
    pub(crate) aux_sound2: Option<String>,

    pub sight: i32,

    pub tech_level: i32,

    pub build_time_multiplier: crate::util::native_x87::NativeF32Bits,

    pub owner: Vec<String>,

    pub double_owned: bool,

    pub required_houses: Vec<String>,

    required_houses_explicitly_empty: bool,

    pub forbidden_houses: Vec<String>,

    house_masks: HouseMasks,

    pub ai_base_planning_side: i32,

    pub ai_build_this: bool,

    pub allowed_to_start_in_multiplayer: bool,

    pub prerequisite: Vec<crate::rules::prerequisite::Prerequisite>,

    pub prerequisite_override: Vec<crate::rules::prerequisite::Prerequisite>,

    pub build_limit: i32,

    pub aibuild_limit: i32,

    pub forbid_parallel_ai_queues: bool,

    pub target_zone_scan_type: TargetZoneScanType,

    pub ai_planning_count: i32,

    pub requires_stolen_allied_tech: bool,

    pub requires_stolen_soviet_tech: bool,

    pub requires_stolen_third_tech: bool,

    pub image: String,

    shp_image_loads: Vec<crate::rules::object_image::ObjectImageLoad>,

    voxel_image_load: Option<String>,
    pub(crate) voxel_model_slots: super::voxel_model_plan::ModelSlots,

    pub power: i32,

    pub extra_power: crate::rules::building_extra_power::BuildingExtraPower,

    pub foundation: crate::rules::foundation::Foundation,

    pub pixel_selection_bracket_delta: i32,

    #[cfg(feature = "phobos")]
    pub phobos_insignia: crate::rules::insignia_type::PhobosInsignia,

    pub ares_insignia: crate::rules::insignia_type::AresInsignia,

    #[cfg(feature = "phobos")]
    pub phobos_passengers_by_size: bool,

    #[cfg(feature = "phobos")]
    pub phobos_invulnerability: crate::rules::invulnerability_rules::PhobosInvulnerability,

    pub lepton_mind_control_offset: i32,

    pub build_cat: Option<BuildCategory>,

    pub adjacent: i32,

    pub protect_with_wall: bool,

    pub wants_extra_space: bool,

    pub base_normal: bool,

    pub eligibile_for_ally_building: bool,

    pub crewed: bool,

    pub voice_select: Vec<String>,

    pub voice_select_enslaved: Vec<String>,

    pub voice_select_deactivated: Vec<String>,

    voice_move: Vec<String>,

    voice_attack: Vec<String>,

    voice_attack_overrides: [Option<String>; 4],

    voice_harvest: Option<String>,

    voice_deploy: Option<String>,

    voice_undeploy: Option<String>,

    voice_enter: Option<String>,

    voice_capture: Option<String>,

    ares_voice_repair: Option<String>,

    pub prevent_attack_move: bool,

    pub voice_die: Vec<String>,

    pub die_sounds: Vec<String>,

    create_sound: Option<String>,

    secret_lab: crate::rules::secret_lab::SecretLabRules,

    damage_sound: Option<String>,

    promotion_sounds: [Option<Option<String>>; 2],
    vehicle_thief_sounds: [Option<String>; 2],

    pub move_sound: Vec<String>,

    pub crashing_sound: Option<String>,

    pub voice_crashing: Option<String>,

    pub sinking_sound: Option<String>,
    pub voice_sinking: Option<String>,

    pub voice_falling: Option<String>,

    pub voice_comment: Vec<String>,

    pub turret_rotate_sound: Option<String>,

    pub activate_sound: Option<String>,
    pub deactivate_sound: Option<String>,

    pub ambient_sound: Option<String>,

    pub impact_water_sound: Option<String>,
    pub impact_land_sound: Option<String>,

    pub voice_feedback: Vec<String>,

    pub voice_special_attack: Vec<String>,

    pub crush_sound: Option<String>,

    pub deploy_sound: Option<String>,

    pub buildup_sound: Option<String>,

    pub working_sound: Option<String>,

    pub not_working_sound: Option<String>,

    pub undeploy_sound: Option<String>,

    pub enter_water_sound: Option<String>,
    pub leave_water_sound: Option<String>,

    pub packup_sound: Option<String>,

    pub enter_transport_sound: Option<String>,

    pub leave_transport_sound: Option<String>,

    pub chrono_in_sound: Option<String>,

    pub chrono_out_sound: Option<String>,

    pub has_turret: bool,

    pub turret_spins: bool,

    pub turret_rot: i32,

    pub recoil: crate::rules::recoil::RecoilConfig,

    pub airstrike: crate::rules::airstrike::AirstrikeSettings,

    pub radial_fire_segments: i32,

    pub turret_anim: Option<String>,

    pub turret_anim_damaged: Option<String>,

    pub turret_anim_is_voxel: bool,

    pub turret_anim_x: i32,

    pub turret_anim_y: i32,

    pub turret_anim_y_sort: i32,

    pub turret_anim_z_adjust: i32,

    pub barrel_anim_is_voxel: bool,

    pub barrel_voxel: BarrelVoxelOffsets,

    pub guard_range: Option<SimFixed>,

    pub air_range_bonus: Option<SimFixed>,

    pub opportunity_fire: bool,

    pub can_retaliate: bool,

    no_manual_fire: bool,

    pub(crate) ares_immune_to_abduction: bool,

    pub(crate) ignores_firestorm: bool,

    pub(crate) ares_passengers_by_size: bool,

    saboteur: bool,

    infiltration: crate::rules::ares_infiltration::InfiltrationTypeRules,

    building_type_ext: crate::rules::ares_building_type::BuildingTypeExtRules,

    veterancy: crate::rules::ares_veterancy::VeterancyTypeRules,

    promotion_eva: [Option<String>; 2],

    lost_eva: Option<String>,

    academy: crate::rules::ares_veterancy::AcademyTypeRules,

    production: crate::rules::ares_production::ProductionTypeRules,

    ares_cursors: crate::rules::ares_mouse_cursor::TechnoCursors,

    keep_alive: Option<bool>,

    convert_script: Option<crate::rules::superweapon_type::DeliveryType>,
    convert_water: Option<crate::rules::superweapon_type::DeliveryType>,
    convert_land: Option<crate::rules::superweapon_type::DeliveryType>,

    water_image: Option<String>,
    turret_rot_override: Option<i32>,
    spotlight: crate::rules::ares_spotlight::SpotlightTypeRules,
    driver: crate::rules::ares_driver::DriverTypeRules,

    selection_group: String,
    bounty: crate::rules::ares_bounty::BountyTypeRules,
    crew: crate::rules::ares_crew::CrewTypeRules,

    techno_combat: crate::rules::ares_techno_type::AresTechnoTypeRules,

    cloak_power: crate::rules::ares_cloak_power::CloakPowerTypeRules,

    cloak_sounds: [Option<Option<String>>; 2],

    factory_owners: crate::rules::native_processing::AresFactoryOwners,
    explicit_factory: crate::rules::native_processing::AresExplicitFactory,

    pub can_approach_target: bool,

    pub can_recalc_approach_target: bool,

    pub can_passive_acquire: bool,

    pub spray_attack: bool,

    pub distributed_fire: bool,

    pub vhp_scan: VhpScan,

    pub explodes: bool,

    pub veteran_abilities: AbilityFlags,

    pub elite_abilities: AbilityFlags,

    #[cfg(feature = "phobos")]
    pub(crate) immune_to_crit: bool,

    #[cfg(feature = "phobos")]
    pub(crate) veteran_crit_chance: Option<f64>,

    #[cfg(feature = "phobos")]
    pub(crate) phobos_abilities: crate::rules::phobos_crit::PhobosAbilityFlags,

    pub self_healing: bool,

    pub death_weapon: Option<String>,

    pub death_weapon_damage_modifier: f32,

    pub super_weapon: Option<String>,

    pub super_weapon2: Option<String>,

    pub super_weapon_per_building: bool,

    additional_super_weapons: Vec<String>,

    #[cfg(feature = "phobos")]
    ore_gathering: PhobosOreGathering,

    pub nuke_silo: bool,

    pub charged_anim_time: f32,

    pub spy_sat: bool,

    pub gap_generator: bool,

    pub radar: bool,

    pub radar_invisible: bool,

    pub radar_visible: bool,

    pub insignificant: bool,

    pub to_protect: bool,

    pub harvester: bool,

    pub crate_goodie: bool,

    carries_crate: bool,

    pub spawned: bool,

    pub refinery: bool,

    pub weeder: bool,

    pub dock_unload: bool,

    pub bib: bool,

    pub gate: bool,

    pub deploy_time_ticks: u32,

    pub gate_close_delay_ticks: u32,

    pub storage: i32,

    pub free_unit: Option<String>,

    pub dock: Vec<String>,

    pub queueing_cell: [i32; 2],

    pub pads: Vec<DockPad>,

    pub hidden_occupancy: BuildingHiddenOccupancyProfile,

    pub base_reservation_spacing: Option<i32>,

    pub unloading_class: Option<String>,

    pub deploying_anim: Option<String>,

    pub ammo: i32,

    pub initial_ammo: i32,

    pub reload: i32,

    pub empty_reload: i32,

    pub reload_increment: i32,

    pub damage_reduces_readiness: bool,
    pub readiness_reduction_multiplier: f32,

    pub manual_reload: bool,

    pub spawns: Option<String>,

    pub spawns_number: i32,

    pub spawn_regen_rate: u32,

    pub spawn_reload_rate: u32,

    pub missile_spawn: bool,

    no_spawn_alt_model: Option<String>,

    pub enslaves: Option<String>,

    pub slaves_number: i32,

    pub slave_regen_rate: i32,

    pub slave_reload_rate: i32,

    pub slaved: bool,

    pub fearless: bool,

    pub fraidycat: bool,

    pub civilian: bool,

    pub crawls: bool,

    #[cfg(feature = "phobos")]
    pub(crate) prone_speed: Option<f64>,

    pub fire_up_frame: i32,

    pub fire_prone_frame: i32,

    pub secondary_fire_frame: i32,

    pub secondary_prone_frame: i32,

    pub harvest_rate: i32,

    pub resource_gatherer: bool,

    pub resource_destination: bool,

    pub ore_purifier: bool,

    pub locomotor: LocomotorKind,

    pub speed_type: SpeedType,

    pub movement_zone: MovementZone,

    pub movement_restricted_to: Option<LandType>,

    pub considered_aircraft: bool,

    pub zfudge_cliff: i32,
    pub zfudge_column: i32,
    pub zfudge_tunnel: i32,
    pub zfudge_bridge: i32,

    pub too_big_to_fit_under_bridge: bool,

    pub crashable: bool,

    aircraft_crashable: Option<bool>,

    curtain_modifiers: [NativeF64Bits; 2],

    pub tilt_crash_jumpjet: bool,

    pub teleporter: bool,

    pub move_to_shroud: bool,

    pub hover_attack: bool,

    pub balloon_hover: bool,

    pub target_laser: bool,

    pub is_simple_deployer: bool,

    pub is_limpet_mine: bool,

    pub is_limpet_drone: bool,

    pub(crate) small_visceroid: bool,
    pub(crate) large_visceroid: bool,

    pub(crate) tiberium_heal: bool,

    pub deploy_to_land: bool,

    pub airport_bound: bool,

    pub fighter: bool,

    pub fly_by: bool,

    pub fly_back: bool,

    pub landable: bool,

    pub(crate) carryall: bool,

    aircraft_trailer: crate::rules::aircraft_trailer::AircraftTrailer,

    pub jumpjet: bool,

    pub jumpjet_params: JumpjetParams,

    pub deploys_into: Option<String>,

    pub undeploys_into: Option<String>,

    pub powers_unit: Option<String>,

    pub powered_unit: bool,

    pub deploy_facing: u8,

    pub construction_yard: bool,

    pub(super) build_const_eligible: bool,

    pub base_plan_type_index: i32,

    pub is_base_defense: bool,

    pub hover_pad: bool,
    pub is_temple: bool,
    pub is_plug: bool,

    pub anti_air_value: i32,
    pub anti_armor_value: i32,
    pub anti_infantry_value: i32,

    pub crushable: bool,

    pub deployed_crushable: bool,

    pub crusher: bool,

    pub tilts_when_crushes: bool,

    pub omni_crusher: bool,

    pub omni_crush_resistant: bool,

    pub immune_to_radiation: bool,

    pub damage_self: bool,

    pub immune: bool,

    pub type_immune: bool,
    emp: Option<crate::rules::ares_emp::EmpTypeRules>,
    promotion_abilities: Option<crate::rules::ares_abilities::PromotionAbilities>,
    self_attach_effect: Option<crate::rules::ares_warhead::AttachEffectRules>,
    cloak_allowed: bool,

    pub immune_to_psionics: bool,

    pub warpable: bool,

    pub bombable: bool,

    pub bomb_sight: i32,

    pub mind_control_ring_offset: i32,

    pub mind_cleared_sound: Option<String>,

    #[cfg(feature = "phobos")]
    pub mind_control_range_limit: i32,

    #[cfg(feature = "phobos")]
    pub mind_control_ignore_size: Option<bool>,

    #[cfg(feature = "phobos")]
    pub mind_control_size: i32,

    #[cfg(feature = "phobos")]
    pub mind_control_link_visible_to_house: Option<crate::rules::phobos_shields::AffectedHouse>,

    #[cfg(feature = "phobos")]
    pub multi_mind_control_release_victim: Option<bool>,

    pub immune_to_psionic_weapons: bool,

    pub immune_to_poison: bool,

    factory_rtti: i32,

    pub weapons_factory: bool,

    armory: bool,

    gdi_barracks: bool,

    nod_barracks: bool,

    yuri_barracks: bool,

    pub cloning: bool,

    pub exit_coord: Option<(i32, i32, i32)>,

    pub engineer: bool,

    pub ivan: bool,

    pub infiltrate: bool,

    pub agent: bool,

    pub thief: bool,

    pub deployer: bool,

    pub capturable: bool,

    pub spyable: bool,

    pub needs_engineer: bool,

    pub capture_eva_event: Option<String>,

    pub repairable: bool,

    pub can_be_occupied: bool,

    pub leave_rubble: bool,

    pub crate_beneath: bool,
    pub crate_beneath_is_money: bool,

    pub can_occupy_fire: bool,

    pub(crate) ra2_occupy_fire: bool,

    pub show_occupant_pips: bool,

    pub bridge_repair_hut: bool,

    pub laser_fence: bool,

    pub laser_fence_post: bool,

    pub firestorm_wall: bool,

    pub passengers: i32,

    pub size_limit: f64,

    pub size: f64,

    pub open_topped: bool,

    pub gunner: bool,

    pub ifv_mode: i32,

    pub gunner_turrets: crate::rules::gunner_turrets::GunnerTurrets,

    pub open_transport_weapon: i32,

    pub deploy_fire: bool,

    pub undeploy_delay: i32,

    pub fire_angle: i32,

    pub deploy_fire_weapon: i32,

    #[cfg(feature = "phobos")]
    pub(crate) infantry_auto_deploy: Option<bool>,

    pub max_number_occupants: u32,

    pub occupier: bool,

    pub assaulter: bool,

    pub vehicle_thief: bool,

    pub occupy_weapon: Option<String>,

    pub elite_occupy_weapon: Option<String>,

    infantry_pips: InfantryPips,

    infantry_sequence_bank: Option<crate::rules::infantry_sequence::InfantrySequenceBank>,

    sequence_sounds: Vec<crate::rules::infantry_sequence::SequenceSound>,

    pub pip_scale: PipScale,

    pips_draw_for_all: bool,

    pip_wrap: i32,

    pub infantry_absorb: bool,

    pub unit_absorb: bool,

    pub grinding: bool,

    pub hospital: bool,

    pub bunkerable: bool,

    pub weapon_list: Vec<Option<String>>,

    pub elite_weapon_list: Vec<Option<String>>,

    resolved_weapons: crate::rules::ruleset::TypeWeapons,

    resolved_debris: crate::rules::ruleset::ResolvedDebris,

    weapon_offsets: crate::rules::weapon_offsets::WeaponOffsets,

    kratos_freeze: crate::rules::kratos_freeze::FreezeRules,

    pub weapon_count: i32,

    pub naval_targeting: i32,

    pub land_targeting: i32,

    pub underwater: bool,

    pub organic: bool,

    pub parasiteable: bool,

    pub suppression_threshold: i32,

    pub reselect_if_limboed: bool,
    pub rejoin_team_if_limboed: bool,

    pub unnatural: bool,

    pub natural: bool,
    pub pushy: bool,
    pub berserk_friendly: bool,
    pub mobile_fire: bool,
    pub hunter_seeker: bool,

    designator_range: Option<i32>,
    inhibitor_range: Option<i32>,

    hunter_seeker_ignore: bool,

    chronoshift: crate::rules::superweapon_influence::ChronoshiftRules,
    pub non_vehicle: bool,
    pub jumpjet_turn: bool,
    pub emp_pulse_cannon: bool,

    pub has_stupid_guard_mode: bool,

    pub tick_tank: bool,

    pub is_gattling: bool,

    pub artillary: bool,

    pub gattling_stages: crate::rules::gattling_type::GattlingStages,

    pub turret_count: i32,

    pub has_turret_tooltips: bool,

    pub drainable: bool,

    pub produce_cash_startup: i32,

    pub produce_cash_amount: i32,

    pub produce_cash_delay: i32,

    pub overpowerable: bool,

    attack_friendlies: bool,

    pub attack_cursor_on_friendlies: bool,

    pub sabotage_cursor: bool,

    pub c4: bool,

    pub can_c4: bool,

    #[cfg(feature = "phobos")]
    pub allow_airstrike: Option<bool>,

    pub eligible_for_delay_kill: bool,

    pub invisible: bool,

    pub legal_target: bool,

    pub invisible_in_game: bool,

    pub place_anywhere: bool,

    pub to_tile: Option<String>,

    pub unit_repair: bool,

    pub bunker: bool,

    pub unit_reload: bool,

    pub helipad: bool,

    pub number_of_docks: i32,

    pub toggle_power: bool,

    pub infantry_gain_self_heal: i32,

    pub units_gain_self_heal: i32,

    pub powered: bool,

    pub powered_special: bool,

    pub can_disguise: bool,

    pub perma_disguise: bool,

    pub disguise_when_still: bool,

    pub wall: bool,

    pub to_overlay: Option<String>,

    pub unsellable: bool,

    pub click_repairable: bool,

    pub selectable: bool,

    pub is_selectable_combatant: bool,

    pub can_be_hidden: bool,

    silo_damage: bool,

    custom_palette: Option<String>,

    pub reveal_to_all: bool,

    pub water_bound: bool,

    pub naval: bool,

    pub number_impassable_rows: i32,

    building_light: crate::rules::building_light::BuildingLightRules,

    building_upgrade: crate::rules::building_upgrade::BuildingUpgradeRules,

    pub has_spotlight: bool,

    pub natural_particle_system: Option<String>,

    pub natural_particle_location: IVec3,

    pub refinery_smoke_particle_system: Option<String>,

    pub damage_particle_systems: Vec<String>,

    pub max_debris: i32,

    pub min_debris: i32,

    pub debris_types: Vec<String>,

    pub debris_maximums: Vec<i32>,

    pub debris_anims: Vec<String>,

    pub close_range: bool,

    pub stupid_hunt: bool,

    pub default_to_guard_area: bool,

    pub cyborg: bool,

    pub is_web_immune: bool,

    pub damage_sparks: bool,

    pub use_own_name: bool,

    pub destroy_particle_systems: Vec<String>,

    pub damage_smoke_offset: IVec3,

    pub dam_smk_off_scrn_rel: bool,

    pub destroy_smoke_offset: IVec3,

    pub refinery_smoke_offsets: [IVec3; 4],

    pub refinery_smoke_frames: i32,

    has_radial_indicator: bool,

    concentric_radial_indicator: bool,

    pub gap_radius_in_cells: i32,

    pub super_gap_radius_in_cells: i32,

    pub psychic_detection_radius: i32,

    pub sensor_array: bool,

    pub sensors: bool,

    pub sensors_sight: u8,

    pub detect_disguise: bool,

    pub detect_disguise_range: u8,

    pub no_shadow: bool,

    pub cloakable: bool,

    pub cloaking_speed: i32,

    pub cloak_stop: bool,

    pub cloak_radius_in_cells: i8,

    pub cloak_generator: bool,

    #[cfg(feature = "phobos")]
    power_plant_enhancer_power_plants: Vec<String>,

    #[cfg(feature = "phobos")]
    power_plant_enhancer_range: i32,

    #[cfg(feature = "phobos")]
    power_plant_enhancer_amount: i32,

    #[cfg(feature = "phobos")]
    power_plant_enhancer_factor: f32,

    #[cfg(feature = "phobos")]
    power_plant_enhancer_max_count: i32,

    #[cfg(feature = "phobos")]
    power_plant_damage_factor: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum Ability {
    Faster = 0,
    Stronger = 1,
    Firepower = 2,
    Scatter = 3,
    Rof = 4,
    Sight = 5,
    Cloak = 6,
    TiberiumProof = 7,
    VeinProof = 8,
    SelfHeal = 9,
    Explodes = 10,
    RadarInvisible = 11,
    Sensors = 12,
    Fearless = 13,
    C4 = 14,
    TiberiumHeal = 15,
    GuardArea = 16,
    Crusher = 17,
}

impl Ability {

    pub const NAMES: [&'static str; 18] = [
        "FASTER",
        "STRONGER",
        "FIREPOWER",
        "SCATTER",
        "ROF",
        "SIGHT",
        "CLOAK",
        "TIBERIUM_PROOF",
        "VEIN_PROOF",
        "SELF_HEAL",
        "EXPLODES",
        "RADAR_INVISIBLE",
        "SENSORS",
        "FEARLESS",
        "C4",
        "TIBERIUM_HEAL",
        "GUARD_AREA",
        "CRUSHER",
    ];

    pub fn from_ini_token(token: &str) -> Option<Self> {
        let index = Self::NAMES
            .iter()
            .position(|name| name.eq_ignore_ascii_case(token))?;
        Some(Self::from_index(index))
    }

    fn from_index(index: usize) -> Self {
        const ALL: [Ability; 18] = [
            Ability::Faster,
            Ability::Stronger,
            Ability::Firepower,
            Ability::Scatter,
            Ability::Rof,
            Ability::Sight,
            Ability::Cloak,
            Ability::TiberiumProof,
            Ability::VeinProof,
            Ability::SelfHeal,
            Ability::Explodes,
            Ability::RadarInvisible,
            Ability::Sensors,
            Ability::Fearless,
            Ability::C4,
            Ability::TiberiumHeal,
            Ability::GuardArea,
            Ability::Crusher,
        ];
        ALL[index]
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct AbilityFlags([bool; 18]);

impl AbilityFlags {

    pub fn parse_present(list: &[&str]) -> Self {
        let mut flags = [false; 18];
        for token in list {
            if let Some(ability) = Ability::from_ini_token(token) {
                flags[ability as usize] = true;
            }
        }
        Self(flags)
    }

    pub fn parse(list: Option<Vec<&str>>, prior: Self) -> Self {
        match list {
            Some(list) => Self::parse_present(&list),
            None => prior,
        }
    }

    pub fn has(self, ability: Ability) -> bool {
        self.0[ability as usize]
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_abilities(abilities: &[Ability]) -> Self {
        let mut flags = [false; 18];
        for ability in abilities {
            flags[*ability as usize] = true;
        }
        Self(flags)
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "infantry_speed_type_tests.rs"]
mod infantry_speed_type_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "vehicle_speed_type_tests.rs"]
mod vehicle_speed_type_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "infantry_pip_tests.rs"]
mod infantry_pip_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "ammo_pip_tests.rs"]
mod ammo_pip_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "absorber_pip_tests.rs"]
mod absorber_pip_tests;

#[cfg(all(test, tests_rules_o_z))]
#[path = "building_pip_tests.rs"]
mod building_pip_tests;

#[cfg(all(test, tests_rules_o_z))]
mod tests;

#[cfg(all(test, tests_rules_o_z))]
mod simple_deploy_reader_tests {
    use crate::rules::{
        ini_parser::IniFile,
        native_processing::{RulesLayerKind, RulesLayerStack},
        ruleset::RuleSet,
    };
}
