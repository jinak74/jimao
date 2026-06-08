use super::{
    AresSideState, CountryVeterancyState, NativeTypeConstructionEvent, NativeTypeConstructorFamily,
    abstract_type_stored_id, default_curtain_modifiers,
};
use crate::rules::aircraft_trailer::AircraftTrailer;
use crate::rules::ares_armor::AresWarheadVerses;
use crate::rules::armor::ArmorId;
use crate::rules::gunner_turrets::GunnerTurrets;
use crate::rules::ini_parser::IniSection;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_image::ObjectImageState;
use crate::rules::object_type::InfantryArt;
use crate::rules::object_type::InfantryInfiltration;
use crate::rules::object_type::InfantryPips;
use crate::rules::object_type::ObjectCategory;
use crate::rules::object_type::WEAPON_SLOT_COUNT;
use crate::rules::prerequisite::Prerequisite;
use crate::rules::projectile_type::ProjectileArtState;
use crate::rules::sound_ini::SoundRegistry;
use crate::rules::superweapon_targeting::AresSuperWeaponTargetingState;
use crate::rules::superweapon_type::AresSuperWeaponAvailability;
use crate::rules::superweapon_type::AresSuperWeaponCharge;
use crate::rules::superweapon_type::AresSuperWeaponPresentation;
#[cfg(feature = "phobos")]
use crate::rules::superweapon_type::PhobosSuperWeaponAvailability;
use crate::rules::superweapon_type::SuperWeaponBuildingRequirements;
use crate::rules::superweapon_type::UnitDeliveryRules;
use crate::util::native_x87::NativeF64Bits;
use std::collections::HashMap;
use std::hash::Hash;
use std::hash::Hasher;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UrbanTypeKind {
    Building,
    Infantry,
    Vehicle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) enum RulesTypeFamily {
    Country,
    Side,
    Overlay,
    SuperWeapon,
    Warhead,
    Smudge,
    Terrain,
    Building,
    Vehicle,
    Aircraft,
    Infantry,
    Animation,
    VoxelAnimation,
    Particle,
    ParticleSystem,
    Weapon,
    Projectile,
}

pub(super) const EXPLICIT_RULE_TYPE_FAMILIES: &[(&str, RulesTypeFamily)] = &[
    ("Countries", RulesTypeFamily::Country),
    ("Sides", RulesTypeFamily::Side),
    ("OverlayTypes", RulesTypeFamily::Overlay),
    ("SuperWeaponTypes", RulesTypeFamily::SuperWeapon),
    ("Warheads", RulesTypeFamily::Warhead),
    ("SmudgeTypes", RulesTypeFamily::Smudge),
    ("TerrainTypes", RulesTypeFamily::Terrain),
    ("BuildingTypes", RulesTypeFamily::Building),
    ("VehicleTypes", RulesTypeFamily::Vehicle),
    ("AircraftTypes", RulesTypeFamily::Aircraft),
    ("InfantryTypes", RulesTypeFamily::Infantry),
    ("Animations", RulesTypeFamily::Animation),
    ("VoxelAnims", RulesTypeFamily::VoxelAnimation),
    ("Particles", RulesTypeFamily::Particle),
    ("ParticleSystems", RulesTypeFamily::ParticleSystem),
];

pub(super) const PROJECTED_RULE_TYPE_FAMILIES: &[(&str, RulesTypeFamily)] = &[
    ("Countries", RulesTypeFamily::Country),
    ("OverlayTypes", RulesTypeFamily::Overlay),
    ("SuperWeaponTypes", RulesTypeFamily::SuperWeapon),
    ("Warheads", RulesTypeFamily::Warhead),
    ("SmudgeTypes", RulesTypeFamily::Smudge),
    ("TerrainTypes", RulesTypeFamily::Terrain),
    ("BuildingTypes", RulesTypeFamily::Building),
    ("VehicleTypes", RulesTypeFamily::Vehicle),
    ("AircraftTypes", RulesTypeFamily::Aircraft),
    ("InfantryTypes", RulesTypeFamily::Infantry),
    ("Animations", RulesTypeFamily::Animation),
    ("VoxelAnims", RulesTypeFamily::VoxelAnimation),
    ("Particles", RulesTypeFamily::Particle),
    ("ParticleSystems", RulesTypeFamily::ParticleSystem),
];

impl RulesTypeFamily {
    pub(super) fn from_object_category(category: ObjectCategory) -> Self {
        match category {
            ObjectCategory::Building => Self::Building,
            ObjectCategory::Aircraft => Self::Aircraft,
            ObjectCategory::Vehicle => Self::Vehicle,
            ObjectCategory::Infantry => Self::Infantry,
        }
    }

    pub(super) fn object_category(self) -> Option<ObjectCategory> {
        match self {
            Self::Building => Some(ObjectCategory::Building),
            Self::Aircraft => Some(ObjectCategory::Aircraft),
            Self::Vehicle => Some(ObjectCategory::Vehicle),
            Self::Infantry => Some(ObjectCategory::Infantry),
            _ => None,
        }
    }

    pub(super) fn native_constructor_family(self) -> Option<NativeTypeConstructorFamily> {
        Some(match self {
            Self::Country => NativeTypeConstructorFamily::HouseType,
            Self::Side => NativeTypeConstructorFamily::Side,
            Self::Overlay => NativeTypeConstructorFamily::OverlayType,
            Self::SuperWeapon => NativeTypeConstructorFamily::SuperWeaponType,
            Self::Warhead => NativeTypeConstructorFamily::WarheadType,
            Self::Smudge => NativeTypeConstructorFamily::SmudgeType,
            Self::Terrain => NativeTypeConstructorFamily::TerrainType,
            Self::Building => NativeTypeConstructorFamily::BuildingType,
            Self::Vehicle => NativeTypeConstructorFamily::UnitType,
            Self::Aircraft => NativeTypeConstructorFamily::AircraftType,
            Self::Infantry => NativeTypeConstructorFamily::InfantryType,
            Self::Animation => NativeTypeConstructorFamily::AnimType,
            Self::VoxelAnimation => NativeTypeConstructorFamily::VoxelAnimType,
            Self::Particle => return None,
            Self::ParticleSystem => NativeTypeConstructorFamily::ParticleSystemType,
            Self::Weapon => NativeTypeConstructorFamily::WeaponType,
            Self::Projectile => NativeTypeConstructorFamily::BulletType,
        })
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct SelectAnimRulesState {
    pub(super) lightning_warhead: String,
    pub(super) weather_con_bolt_explosion: String,
    pub(super) weapon_nullify_anim: String,
    pub(super) splash_list: Vec<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct WarheadAnimReadState {
    pub(super) conventional: bool,
    pub(super) em_effect: bool,

    pub(super) sparky: bool,
    pub(super) anim_list: Vec<String>,

    pub(super) debris_types: Vec<String>,

    pub(super) web: Option<crate::rules::warhead_type::WarheadWeb>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresFactoryOwners {
    pub(super) phase: i32,

    pub(super) built_at: Vec<i32>,
    pub(super) allowed: Vec<crate::rules::ruleset::CountryIdx>,
    pub(super) forbidden: Vec<crate::rules::ruleset::CountryIdx>,
    permanent: bool,
    has_all_plans: bool,
}

impl AresFactoryOwners {
    pub(crate) fn built_at(&self) -> &[i32] {
        &self.built_at
    }

    pub(crate) fn allowed(&self) -> &[crate::rules::ruleset::CountryIdx] {
        &self.allowed
    }

    pub(crate) fn forbidden(&self) -> &[crate::rules::ruleset::CountryIdx] {
        &self.forbidden
    }

    pub(crate) fn permanent(&self) -> bool {
        self.permanent
    }

    pub(crate) fn has_all_plans(&self) -> bool {
        self.has_all_plans
    }

    pub(super) fn read_pass(
        &mut self,
        section: &IniSection,
        find_country: impl Fn(&str) -> Option<crate::rules::ruleset::CountryIdx>,
        read_built_at: impl FnOnce() -> Option<Vec<i32>>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();

        if !(0..=2).contains(&self.phase) {
            return;
        }
        if self.phase == 0 {
            self.phase = 1;
        }

        if let Some(built_at) = read_built_at() {
            self.built_at = built_at;
        }

        for (key, target) in [
            ("FactoryOwners", &mut self.allowed),
            ("FactoryOwners.Forbidden", &mut self.forbidden),
        ] {
            if let Some(tokens) = section.read_list(key, 2048) {
                *target = tokens.into_iter().filter_map(&find_country).collect();
            }
        }
        self.permanent = section.read_ares_bool("FactoryOwners.HaveAllPlans", self.permanent);
        self.permanent = section.read_ares_bool("FactoryOwners.Permanent", self.permanent);
        self.has_all_plans =
            section.read_ares_bool("FactoryOwners.HasAllPlans", self.has_all_plans);
        self.phase = 2;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresExplicitFactory {
    pub(super) phase: i32,
    pub(super) explicit_only: bool,
}

impl AresExplicitFactory {
    pub(crate) fn explicit_only(&self) -> bool {
        self.explicit_only
    }

    pub(super) fn read_pass(&mut self, section: &IniSection, aircraft_repair: bool) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if !(0..=2).contains(&self.phase) {
            return;
        }
        if self.phase == 0 {
            self.phase = 1;
        }

        if !aircraft_repair {
            self.explicit_only = section.read_ares_bool("Factory.ExplicitOnly", self.explicit_only);
        }
        self.phase = 2;
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct ProcessedType {

    pub(super) threat_coefficients: super::threat_coefficients::ThreatCoefficients,
    pub(super) native_stored_id: String,
    pub(super) body: IniSection,

    pub(super) object_image: ObjectImageState,

    pub(super) object_crush_sound: Option<String>,

    pub(super) aircraft_trailer: AircraftTrailer,

    pub(super) overlay_damage_levels: i32,

    pub(super) overlay_explodes: bool,

    pub(super) overlay_cell_anim: Option<String>,

    #[serde(default)]
    pub(super) voxel_shadow_index: i32,

    pub(super) tech_level: i32,

    pub(super) country_color_scheme: i32,

    pub(super) tiberium_color_scheme: i32,
    pub(super) tiberium_debris: Vec<String>,

    pub(super) tiberium_image: crate::rules::tiberium_type::TiberiumImageState,

    #[serde(default)]
    pub(super) tiberium_ext: crate::rules::ares_tiberium::TiberiumExtRules,

    pub(super) country_side_index: i32,

    pub(super) country_parent: String,
    pub(super) country_veterancy: CountryVeterancyState,
    pub(super) factory_owners: Option<AresFactoryOwners>,
    pub(super) explicit_factory: Option<AresExplicitFactory>,

    pub(super) side_country_members: Vec<i32>,

    pub(super) ares_side: Option<AresSideState>,

    pub(super) anim_art_read: bool,

    pub(super) projectile_art: ProjectileArtState,

    #[serde(default)]
    pub(super) terrain_type_read_state:
        Option<crate::rules::terrain_object_type::TerrainTypeReadState>,

    pub(super) building_foundation: crate::rules::foundation::Foundation,

    pub(super) building_target_coord_offset: [i32; 3],

    #[serde(default)]
    pub(super) building_half_damage_smoke_location1: [i32; 3],
    #[serde(default)]
    pub(super) building_half_damage_smoke_location2: [i32; 3],

    pub(super) building_has_spotlight: bool,

    #[serde(default)]
    pub(super) building_extra_power: crate::rules::building_extra_power::BuildingExtraPower,
    pub(super) building_light: crate::rules::building_light::BuildingLightRules,

    pub(super) building_upgrade: crate::rules::building_upgrade::BuildingUpgradeRules,
    pub(super) secret_lab: crate::rules::secret_lab::SecretLabRules,

    pub(super) unit_shp: crate::rules::shp_vehicle_sequence::UnitShpReadState,

    pub(super) unit_speed_type: SpeedType,

    pub(super) gunner_turrets: GunnerTurrets,

    pub(super) is_gattling: bool,
    pub(super) gattling_stages: crate::rules::gattling_type::GattlingStages,

    #[serde(default)]
    pub(super) infantry_pips: InfantryPips,

    #[serde(default)]
    pub(super) infantry_civilian: bool,

    #[serde(default)]
    pub(super) infantry_damage_sparks: bool,
    #[serde(default)]
    pub(super) infantry_infiltration: InfantryInfiltration,

    #[serde(default)]
    pub(super) infantry_art: InfantryArt,

    pub(super) infantry_sequence_bank:
        Option<crate::rules::infantry_sequence::InfantrySequenceBank>,
    pub(super) recoil: crate::rules::recoil::RecoilConfig,
    pub(super) airstrike: crate::rules::airstrike::AirstrikeSettings,

    #[serde(default)]
    pub(super) radial_fire_segments: i32,

    pub(super) lepton_mind_control_offset: i32,

    pub(super) prerequisite: Vec<Prerequisite>,
    pub(super) prerequisite_override: Vec<Prerequisite>,
    pub(super) weapon_slots: WeaponSlots,
    pub(super) techno_references: TechnoTypeReferences,
    pub(super) weapon: WeaponReadState,
    pub(super) warhead_anim: WarheadAnimReadState,

    #[serde(default)]
    pub(super) warhead_particle: Option<String>,

    pub(super) warhead_verses: [NativeF64Bits; 11],

    pub(super) ares_verses: Option<AresWarheadVerses>,
    pub(super) ares_warhead: Option<crate::rules::ares_warhead::AresWarheadRules>,
    pub(super) emp_type: Option<crate::rules::ares_emp::EmpTypeRules>,
    #[serde(default)]
    pub(super) promotion_abilities: Option<crate::rules::ares_abilities::PromotionAbilities>,
    pub(super) self_attach_effect: Option<crate::rules::ares_warhead::AttachEffectRules>,
    #[serde(default)]
    pub(super) super_weapon_techno: crate::rules::superweapon_influence::TechnoSuperWeaponRules,

    pub(super) cloak_allowed: bool,
    #[serde(default)]
    pub(super) cloak_power: crate::rules::ares_cloak_power::CloakPowerTypeRules,

    #[serde(default)]
    pub(super) turret_rot_override: Option<i32>,
    #[serde(default)]
    pub(super) spotlight: crate::rules::ares_spotlight::SpotlightTypeRules,
    #[serde(default)]
    pub(super) driver: crate::rules::ares_driver::DriverTypeRules,

    #[serde(default)]
    pub(super) selection_group: String,
    #[serde(default)]
    pub(super) bounty: crate::rules::ares_bounty::BountyTypeRules,
    #[serde(default)]
    pub(super) crew: crate::rules::ares_crew::CrewTypeRules,

    #[serde(default)]
    pub(super) infiltration: crate::rules::ares_infiltration::InfiltrationTypeRules,

    #[serde(default)]
    pub(super) building_type_ext: crate::rules::ares_building_type::BuildingTypeExtRules,

    #[serde(default)]
    pub(super) ares_warhead_loaded: bool,

    #[serde(default)]
    pub(super) veterancy: crate::rules::ares_veterancy::VeterancyTypeRules,

    #[serde(default)]
    pub(super) academy: crate::rules::ares_veterancy::AcademyTypeRules,

    #[serde(default)]
    pub(super) production: crate::rules::ares_production::ProductionTypeRules,

    #[serde(default)]
    pub(super) aircraft_crashable: Option<bool>,

    #[serde(default)]
    pub(super) techno_combat: crate::rules::ares_techno_type::AresTechnoTypeRules,

    #[serde(default)]
    pub(super) ares_cursors: crate::rules::ares_mouse_cursor::TechnoCursors,

    #[serde(default)]
    pub(super) ares_super_weapon_cursors: crate::rules::ares_mouse_cursor::SuperWeaponCursors,

    #[serde(default = "default_curtain_modifiers")]
    pub(super) curtain_modifiers: [NativeF64Bits; 2],

    pub(super) armor_id: ArmorId,

    pub(super) holds_what: Option<usize>,

    #[serde(default)]
    pub(super) particle_read: crate::rules::particle_type::ParticleReadState,
    #[serde(default)]
    pub(super) particle_next: Option<usize>,

    #[serde(default)]
    pub(super) particle_system_behavior:
        crate::rules::particle_system_type::ParticleSystemBehavesLike,

    pub(super) super_weapon_weapon: Option<String>,

    pub(super) super_weapon_aux_building: Option<String>,
    #[serde(default)]
    pub(super) super_weapon_building_requirements: Option<SuperWeaponBuildingRequirements>,
    pub(super) super_weapon_availability: AresSuperWeaponAvailability,
    #[serde(default)]
    pub(super) super_weapon_influence: crate::rules::superweapon_influence::SuperWeaponInfluence,
    pub(super) super_weapon_presentation: AresSuperWeaponPresentation,
    pub(super) super_weapon_targeting: AresSuperWeaponTargetingState,
    #[serde(default)]
    pub(super) super_weapon_charge: AresSuperWeaponCharge,

    #[serde(default)]
    pub(super) super_weapon_launch: crate::rules::superweapon_type::AresSuperWeaponLaunch,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(super) super_weapon_phobos_availability: PhobosSuperWeaponAvailability,
    pub(super) additional_super_weapons: Vec<String>,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(super) ore_gathering: crate::rules::object_type::PhobosOreGathering,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(super) phobos_insignia: crate::rules::insignia_type::PhobosInsignia,

    #[serde(default)]
    pub(super) ares_insignia: crate::rules::insignia_type::AresInsignia,

    pub(super) generic_super_weapon_warhead: Option<String>,
    pub(super) unit_delivery: Option<UnitDeliveryRules>,
    #[serde(default)]
    pub(super) hunter_seeker: Option<crate::rules::hunter_seeker::HunterSeekerSettings>,

    pub(super) particle_warhead: Option<String>,
    pub(super) voxel_anim_references: VoxelAnimTypeReferences,

    pub(super) voxel_anim_damage: i32,

    pub(super) voxel_anim_angular_velocities: [NativeF64Bits; 2],
    pub(super) voxel_anim_read: bool,
    pub(super) voxel_anim_share_flags: [bool; 3],
    pub(super) anim_references: AnimTypeReferences,

    pub(super) shrapnel_weapon: Option<String>,

    #[serde(default)]
    pub(super) airburst_weapon: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct TechnoTypeReferences {

    #[serde(default)]
    pub(super) palette_binding: Option<String>,

    pub(super) death_weapon: Option<String>,

    pub(super) debris_types: Vec<String>,
    pub(super) debris_anims: Vec<String>,

    pub(super) dock: Vec<String>,

    pub(super) deploys_into: Option<String>,

    pub(super) undeploys_into: Option<String>,
    pub(super) powers_unit: Option<String>,

    pub(super) explosion: Vec<String>,
    pub(super) destroy_anim: Vec<String>,

    pub(super) natural_particle_system: Option<String>,
    pub(super) refinery_smoke_particle_system: Option<String>,
    pub(super) damage_particle_systems: Vec<String>,
    pub(super) destroy_particle_systems: Vec<String>,

    pub(super) unloading_class: Option<String>,

    #[serde(default)]
    pub(super) water_image: Option<String>,
    pub(super) deploying_anim: Option<String>,

    pub(super) enslaves: Option<String>,
    pub(super) spawns: Option<String>,

    pub(super) occupy_weapon: Option<String>,
    pub(super) elite_occupy_weapon: Option<String>,

    pub(super) dead_bodies: Vec<String>,

    pub(super) free_unit: Option<String>,
    pub(super) to_overlay: Option<String>,

    #[serde(default)]
    pub(super) convert_script: Option<crate::rules::superweapon_type::DeliveryType>,

    #[serde(default)]
    pub(super) convert_water: Option<crate::rules::superweapon_type::DeliveryType>,
    #[serde(default)]
    pub(super) convert_land: Option<crate::rules::superweapon_type::DeliveryType>,
}

impl TechnoTypeReferences {
    pub(super) fn new() -> Self {
        Self {
            palette_binding: None,
            death_weapon: None,
            debris_types: Vec::new(),
            debris_anims: Vec::new(),
            dock: Vec::new(),
            deploys_into: None,
            undeploys_into: None,
            powers_unit: None,
            explosion: Vec::new(),
            destroy_anim: Vec::new(),
            natural_particle_system: None,
            refinery_smoke_particle_system: None,
            damage_particle_systems: Vec::new(),
            destroy_particle_systems: Vec::new(),
            unloading_class: None,
            water_image: None,
            deploying_anim: None,
            enslaves: None,
            spawns: None,
            occupy_weapon: None,
            elite_occupy_weapon: None,
            dead_bodies: Vec::new(),
            free_unit: None,
            to_overlay: None,
            convert_script: None,
            convert_water: None,
            convert_land: None,
        }
    }

    pub(crate) fn apply_to(&self, object: &mut crate::rules::object_type::ObjectType) {
        object.project_custom_palette(self.palette_binding.as_deref());
        object.death_weapon.clone_from(&self.death_weapon);
        object.debris_types.clone_from(&self.debris_types);
        object.debris_anims.clone_from(&self.debris_anims);
        object.dock.clone_from(&self.dock);
        object.deploys_into.clone_from(&self.deploys_into);
        object.undeploys_into.clone_from(&self.undeploys_into);
        object.powers_unit.clone_from(&self.powers_unit);
        object.explosion_anims.clone_from(&self.explosion);
        object.destroy_anims.clone_from(&self.destroy_anim);
        object
            .natural_particle_system
            .clone_from(&self.natural_particle_system);
        object
            .refinery_smoke_particle_system
            .clone_from(&self.refinery_smoke_particle_system);
        object
            .damage_particle_systems
            .clone_from(&self.damage_particle_systems);
        object
            .destroy_particle_systems
            .clone_from(&self.destroy_particle_systems);
        object.unloading_class.clone_from(&self.unloading_class);
        object.bind_water_image(self.water_image.as_deref());
        object.deploying_anim.clone_from(&self.deploying_anim);
        object.enslaves.clone_from(&self.enslaves);
        object.spawns.clone_from(&self.spawns);
        object.occupy_weapon.clone_from(&self.occupy_weapon);
        object
            .elite_occupy_weapon
            .clone_from(&self.elite_occupy_weapon);
        object.dead_bodies.clone_from(&self.dead_bodies);
        object.free_unit.clone_from(&self.free_unit);
        object.to_overlay.clone_from(&self.to_overlay);

        object.bind_script_conversion(self.convert_script.as_ref());
        object.bind_surface_conversions(self.convert_water.as_ref(), self.convert_land.as_ref());
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AnimTypeReferences {
    pub(super) next: Option<String>,
    pub(super) spawns: Option<String>,
    pub(super) tiberium_spawn_type: Option<String>,
    pub(super) bounce_anim: Option<String>,
    pub(super) expire_anim: Option<String>,
    pub(super) trailer_anim: Option<String>,
    pub(super) warhead: Option<String>,
    pub(super) spawns_particle: Option<String>,

    #[serde(default)]
    pub(super) weapon: Option<String>,

    pub(super) start_sound: Option<String>,

    pub(super) stop_sound: Option<String>,

    #[serde(default)]
    pub(super) bounce_sound: Option<String>,
    #[serde(default)]
    pub(super) expire_sound: Option<String>,
}

impl Hash for AnimTypeReferences {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.next.hash(state);
        self.spawns.hash(state);
        self.tiberium_spawn_type.hash(state);
        self.bounce_anim.hash(state);
        self.expire_anim.hash(state);
        self.trailer_anim.hash(state);
        self.warhead.hash(state);
        self.spawns_particle.hash(state);
        self.start_sound.hash(state);
        self.stop_sound.hash(state);
        if self.weapon.is_some() {
            self.weapon.hash(state);
        }
        if self.bounce_sound.is_some() || self.expire_sound.is_some() {
            self.bounce_sound.hash(state);
            self.expire_sound.hash(state);
        }
    }
}

impl AnimTypeReferences {

    pub(crate) fn apply_to(&self, config: &mut crate::rules::art_data::AnimTypeRuntimeConfig) {
        let upper = |name: &Option<String>| name.as_deref().map(str::to_ascii_uppercase);
        config.next = upper(&self.next);
        config.spawns = upper(&self.spawns);
        config.tiberium_spawn_type = upper(&self.tiberium_spawn_type);
        config.bounce_anim = upper(&self.bounce_anim);
        config.expire_anim = upper(&self.expire_anim);
        config.trailer_anim = upper(&self.trailer_anim);
        config.warhead = upper(&self.warhead);
        config.spawns_particle = upper(&self.spawns_particle);

        config.ares_weapon = self.weapon.clone();
        config.start_sound = upper(&self.start_sound);
        config.stop_sound = upper(&self.stop_sound);
        config.bounce_sound = upper(&self.bounce_sound);
        config.expire_sound = upper(&self.expire_sound);
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct VoxelAnimTypeReferences {
    pub(super) spawns: Option<String>,
    pub(super) bounce_anim: Option<String>,
    pub(super) expire_anim: Option<String>,
    pub(super) trailer_anim: Option<String>,
    pub(super) warhead: Option<String>,
    pub(super) attached_system: Option<String>,
}

impl VoxelAnimTypeReferences {
    pub(crate) fn apply_to(&self, voxel_anim: &mut crate::rules::voxel_anim_type::VoxelAnimType) {
        voxel_anim.spawns.clone_from(&self.spawns);
        voxel_anim.bounce_anim.clone_from(&self.bounce_anim);
        voxel_anim.expire_anim.clone_from(&self.expire_anim);
        voxel_anim.trailer_anim.clone_from(&self.trailer_anim);
        voxel_anim.warhead.clone_from(&self.warhead);
        voxel_anim.attached_system.clone_from(&self.attached_system);
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct WeaponSlots {
    pub(super) turret_count: i32,
    pub(super) weapon_count: i32,
    pub(super) clear_all_weapons: bool,

    pub(super) base: [Option<String>; WEAPON_SLOT_COUNT],
    pub(super) elite: [Option<String>; WEAPON_SLOT_COUNT],

    #[serde(default)]
    pub(super) extra_base: Vec<Option<String>>,
    #[serde(default)]
    pub(super) extra_elite: Vec<Option<String>>,
    #[serde(default)]
    pub(super) offsets: crate::rules::weapon_offsets::WeaponOffsets,
}

impl WeaponSlots {
    pub(crate) fn offsets(&self) -> &crate::rules::weapon_offsets::WeaponOffsets {
        &self.offsets
    }

    pub(crate) fn turret_count(&self) -> i32 {
        self.turret_count
    }

    pub(crate) fn weapon_count(&self) -> i32 {
        self.weapon_count
    }

    pub(crate) fn base(&self) -> Vec<Option<String>> {
        self.base.iter().chain(&self.extra_base).cloned().collect()
    }

    pub(super) fn has_extension_slots(&self) -> bool {
        !self.extra_base.is_empty() || !self.extra_elite.is_empty()
    }

    pub(crate) fn elite(&self) -> Vec<Option<String>> {
        self.elite
            .iter()
            .chain(&self.extra_elite)
            .cloned()
            .collect()
    }

    pub(super) fn unused_prism_slot(&self, elite: bool) -> Option<usize> {
        let slots = if elite { &self.elite } else { &self.base };
        (2..WEAPON_SLOT_COUNT).find(|&slot| slots[slot].is_none())
    }

    pub(super) fn install_prism_support_weapon(
        &mut self,
        slot: usize,
        elite: bool,
        weapon: String,
    ) {
        let slots = if elite {
            &mut self.elite
        } else {
            &mut self.base
        };
        if let Some(entry) = slots.get_mut(slot) {
            *entry = Some(weapon);
            self.offsets.copy_support_flh(slot, elite);
        }
    }
}

pub(crate) struct WeaponState<'a> {
    pub(crate) id: &'a str,
    pub(crate) damage: i32,
    pub(crate) speed: i32,
    pub(crate) range_leptons: i32,
    pub(crate) projectile: Option<&'a str>,
    pub(crate) warhead: Option<&'a str>,
    pub(crate) anim: &'a [String],
    pub(crate) assault_anim: Option<&'a str>,
    pub(crate) occupant_anim: Option<&'a str>,
    pub(crate) open_topped_anim: Option<&'a str>,
    pub(crate) attached_particle_system: Option<&'a str>,
    pub(crate) ares_bolt_particle_system: &'a Option<Option<String>>,
    pub(crate) ares_ivan_bomb_warhead: &'a Option<Option<String>>,
    pub(crate) ares_abductor_anim: Option<&'a str>,
    pub(crate) ares_cursors: crate::rules::ares_mouse_cursor::WeaponCursors,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct WeaponReadState {
    pub(super) speed: i32,

    pub(super) range_leptons: i32,
    pub(super) projectile: Option<usize>,

    pub(super) damage: i32,
    pub(super) warhead: Option<usize>,

    pub(super) anim: Vec<String>,

    pub(super) assault_anim: Option<String>,

    pub(super) occupant_anim: Option<String>,
    pub(super) open_topped_anim: Option<String>,

    pub(super) attached_particle_system: Option<String>,

    #[serde(default)]
    pub(super) ares_bolt_particle_system: Option<Option<String>>,

    #[serde(default)]
    pub(super) ares_ivan_bomb_warhead: Option<Option<String>>,

    #[serde(default)]
    pub(super) ares_abductor_anim: Option<String>,

    #[serde(default)]
    pub(super) ares_cursors: crate::rules::ares_mouse_cursor::WeaponCursors,
}

impl ProcessedType {
    pub(super) fn read_object_sound(&mut self, section: &IniSection, sounds: &SoundRegistry) {

        self.object_crush_sound =
            sounds.read_rules_reference(section, "CrushSound", self.object_crush_sound.take());
    }

    pub(super) fn terrain_projection(
        &self,
    ) -> Option<crate::rules::terrain_object_type::TerrainObjectType> {
        let mut terrain = crate::rules::terrain_object_type::TerrainObjectType::from_retained(
            &self.native_stored_id,
            &self.body,
            self.terrain_type_read_state.as_ref()?,
            &self.object_image,
        );
        terrain.bind_armor(self.armor_id);
        Some(terrain)
    }

    pub(super) fn new(native_stored_id: String) -> Self {
        Self {
            threat_coefficients: Default::default(),
            body: IniSection::new(native_stored_id.clone()),
            object_image: ObjectImageState::new(&native_stored_id),
            object_crush_sound: None,
            aircraft_trailer: AircraftTrailer::default(),
            overlay_damage_levels: 1,
            overlay_explodes: false,
            overlay_cell_anim: None,
            voxel_shadow_index: 0,
            tech_level: crate::rules::object_type::DEFAULT_TECH_LEVEL,
            projectile_art: ProjectileArtState::new(),
            techno_references: TechnoTypeReferences::new(),
            native_stored_id,
            country_color_scheme: 0,
            tiberium_color_scheme: 0,
            tiberium_debris: Vec::new(),
            tiberium_image: Default::default(),
            tiberium_ext: Default::default(),
            country_side_index: -1,
            country_parent: String::new(),
            country_veterancy: CountryVeterancyState::default(),
            factory_owners: None,
            explicit_factory: None,
            side_country_members: Vec::new(),
            ares_side: None,
            anim_art_read: false,
            terrain_type_read_state: None,
            building_foundation: crate::rules::foundation::Foundation::default(),
            building_target_coord_offset: [0; 3],
            building_half_damage_smoke_location1: [0; 3],
            building_half_damage_smoke_location2: [0; 3],
            building_has_spotlight: false,
            building_extra_power: Default::default(),
            building_light: Default::default(),
            building_upgrade: Default::default(),
            secret_lab: Default::default(),
            unit_shp: Default::default(),
            unit_speed_type: SpeedType::Invalid,
            gunner_turrets: GunnerTurrets::default(),
            is_gattling: false,
            gattling_stages: Default::default(),
            infantry_pips: InfantryPips::default(),
            infantry_civilian: false,
            infantry_damage_sparks: false,
            infantry_infiltration: InfantryInfiltration::default(),
            infantry_art: InfantryArt::default(),
            infantry_sequence_bank: None,
            recoil: crate::rules::recoil::RecoilConfig::default(),
            airstrike: crate::rules::airstrike::AirstrikeSettings::default(),
            radial_fire_segments: 0,
            lepton_mind_control_offset:
                crate::rules::object_type::DEFAULT_LEPTON_MIND_CONTROL_OFFSET,
            prerequisite: Vec::new(),
            prerequisite_override: Vec::new(),
            weapon_slots: WeaponSlots::default(),
            weapon: WeaponReadState::default(),
            warhead_anim: WarheadAnimReadState::default(),
            warhead_particle: None,
            warhead_verses: [NativeF64Bits::ONE; 11],
            ares_verses: None,
            ares_warhead: None,
            emp_type: None,
            promotion_abilities: None,
            self_attach_effect: None,
            super_weapon_techno: Default::default(),
            cloak_allowed: true,
            cloak_power: Default::default(),
            turret_rot_override: None,
            spotlight: Default::default(),
            driver: Default::default(),
            selection_group: String::new(),
            bounty: Default::default(),
            crew: Default::default(),
            infiltration: Default::default(),
            building_type_ext: Default::default(),
            ares_warhead_loaded: false,
            veterancy: Default::default(),
            academy: Default::default(),
            production: Default::default(),
            aircraft_crashable: None,
            techno_combat: Default::default(),
            ares_cursors: Default::default(),
            ares_super_weapon_cursors: Default::default(),
            curtain_modifiers: default_curtain_modifiers(),
            armor_id: ArmorId::NONE,
            holds_what: None,
            particle_read: Default::default(),
            particle_next: None,
            particle_system_behavior: Default::default(),
            super_weapon_weapon: None,
            super_weapon_aux_building: None,
            unit_delivery: None,
            hunter_seeker: None,
            super_weapon_building_requirements: None,
            super_weapon_availability: AresSuperWeaponAvailability::default(),
            super_weapon_influence: Default::default(),
            super_weapon_presentation: AresSuperWeaponPresentation::default(),
            super_weapon_targeting: AresSuperWeaponTargetingState::default(),
            super_weapon_charge: AresSuperWeaponCharge::default(),
            super_weapon_launch: Default::default(),
            #[cfg(feature = "phobos")]
            super_weapon_phobos_availability: PhobosSuperWeaponAvailability::default(),
            additional_super_weapons: Vec::new(),
            #[cfg(feature = "phobos")]
            ore_gathering: crate::rules::object_type::PhobosOreGathering::default(),
            #[cfg(feature = "phobos")]
            phobos_insignia: Default::default(),
            ares_insignia: Default::default(),
            generic_super_weapon_warhead: None,
            particle_warhead: None,
            voxel_anim_references: VoxelAnimTypeReferences::default(),
            voxel_anim_damage: 0,
            voxel_anim_angular_velocities:
                crate::rules::voxel_anim_type::DEFAULT_ANGULAR_VELOCITIES,
            voxel_anim_read: false,
            voxel_anim_share_flags: [false; 3],
            anim_references: AnimTypeReferences::default(),
            shrapnel_weapon: None,
            airburst_weapon: None,
        }
    }
}

pub(super) fn find_existing_type(
    families: &HashMap<RulesTypeFamily, Vec<ProcessedType>>,
    family: RulesTypeFamily,
    incoming: &str,
) -> Option<usize> {
    families
        .get(&family)?
        .iter()
        .position(|member| member.native_stored_id.eq_ignore_ascii_case(incoming))
}

pub(super) fn read_member(
    families: &mut HashMap<RulesTypeFamily, Vec<ProcessedType>>,
    family: RulesTypeFamily,
    index: usize,
) -> &mut ProcessedType {
    &mut families
        .get_mut(&family)
        .expect("a pass's member index comes from its family's list")[index]
}

pub(super) fn find_or_construct_type(
    families: &mut HashMap<RulesTypeFamily, Vec<ProcessedType>>,
    techno_type_order: &mut Vec<(RulesTypeFamily, usize)>,
    events: &mut Vec<NativeTypeConstructionEvent>,
    family: RulesTypeFamily,
    incoming: &str,
) -> usize {
    if let Some(index) = find_existing_type(families, family, incoming) {
        return index;
    }
    let members = families.entry(family).or_default();

    let native_stored_id = abstract_type_stored_id(incoming);
    let index = members.len();
    members.push(ProcessedType::new(native_stored_id.clone()));
    if family == RulesTypeFamily::Infantry {
        members[index].infantry_sequence_bank = Some(Default::default());
    }

    let ares_way = crate::rules::ares_switch::ares_way();
    if ares_way && family == RulesTypeFamily::Side {
        members[index].ares_side = Some(AresSideState::default());
    }
    if ares_way && family == RulesTypeFamily::Country {
        let ares = &mut members[index].country_veterancy.ares;
        ares.loading =
            crate::rules::country_loading::AresCountryLoading::for_country_id(&native_stored_id);
        ares.presentation =
            crate::rules::ares_country_presentation::AresCountryPresentation::for_country_id(
                &native_stored_id,
            );
    }
    if ares_way && family == RulesTypeFamily::Building {
        members[index].explicit_factory = Some(AresExplicitFactory::default());
    }
    if family == RulesTypeFamily::Terrain {
        members[index].armor_id = ArmorId::WOOD;
        members[index].terrain_type_read_state =
            Some(crate::rules::terrain_object_type::TerrainTypeReadState::new());
    }
    if ares_way && family == RulesTypeFamily::Warhead {
        members[index].ares_verses = Some(AresWarheadVerses::default());
        members[index].ares_warhead = Some(Default::default());
    }
    if family.object_category().is_some() {
        if ares_way {
            members[index].emp_type = Some(Default::default());
            members[index].promotion_abilities = Some(Default::default());
            members[index].self_attach_effect = Some(Default::default());
            members[index].factory_owners = Some(AresFactoryOwners::default());
        }

        techno_type_order.push((family, index));
    }
    if let Some(family) = family.native_constructor_family() {
        events.push(NativeTypeConstructionEvent {
            family,
            native_stored_id,
        });
    }
    index
}
