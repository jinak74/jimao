use serde::{Deserialize, Serialize};

use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VoxelAnimTypeId(pub u32);

pub const DEGREES_TO_RADIANS: NativeF64Bits = NativeF64Bits::from_bits(0x3f91_df24_171e_a105);

const DEFAULT_DURATION: i32 = 30;

const DEFAULT_ELASTICITY: NativeF64Bits = NativeF64Bits::from_bits(0x3fe9_9999_a000_0000);

const DEFAULT_MIN_ANGULAR_VELOCITY: NativeF64Bits = NativeF64Bits::POSITIVE_ZERO;

const DEFAULT_MAX_ANGULAR_VELOCITY: NativeF64Bits = NativeF64Bits::from_bits(0x3fc6_56ed_1ce6_4946);
pub(crate) const DEFAULT_ANGULAR_VELOCITIES: [NativeF64Bits; 2] =
    [DEFAULT_MIN_ANGULAR_VELOCITY, DEFAULT_MAX_ANGULAR_VELOCITY];
const DEFAULT_MIN_Z_VEL: f64 = 3.5;
const DEFAULT_MAX_Z_VEL: f64 = 5.0;
const DEFAULT_MAX_XY_VEL: f64 = 15.0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoxelAnimType {
    pub name: String,

    pub(crate) alpha_image: String,

    pub image: String,

    pub normalized: bool,

    pub translucent: bool,

    pub is_tiberium: bool,

    pub is_meteor: bool,

    pub voxel_index: i32,

    pub duration: i32,

    pub elasticity: NativeF64Bits,

    pub min_angular_velocity: NativeF64Bits,

    pub max_angular_velocity: NativeF64Bits,

    pub min_z_vel: NativeF64Bits,

    pub max_z_vel: NativeF64Bits,

    pub max_xy_vel: NativeF64Bits,

    pub spawns: Option<String>,

    pub spawn_count: i32,

    pub start_sound: Option<String>,
    pub stop_sound: Option<String>,

    #[serde(default)]
    pub bounce_sound: Option<String>,
    #[serde(default)]
    pub expire_sound: Option<String>,

    pub bounce_anim: Option<String>,

    pub expire_anim: Option<String>,

    pub trailer_anim: Option<String>,

    pub damage: i32,
    pub damage_radius: i32,
    pub warhead: Option<String>,

    pub attached_system: Option<String>,

    pub share_body_data: bool,
    pub share_turret_data: bool,
    pub share_barrel_data: bool,
    pub(crate) model_slots: super::voxel_model_plan::ModelSlots,
}

impl VoxelAnimType {

    pub fn with_defaults(name: &str) -> Self {
        Self {
            name: name.to_string(),
            alpha_image: String::new(),
            image: name.to_string(),
            normalized: false,
            translucent: false,
            is_tiberium: false,
            is_meteor: false,
            voxel_index: 0,
            duration: DEFAULT_DURATION,
            elasticity: DEFAULT_ELASTICITY,
            min_angular_velocity: DEFAULT_MIN_ANGULAR_VELOCITY,
            max_angular_velocity: DEFAULT_MAX_ANGULAR_VELOCITY,
            min_z_vel: NativeF64Bits::from_bits(DEFAULT_MIN_Z_VEL.to_bits()),
            max_z_vel: NativeF64Bits::from_bits(DEFAULT_MAX_Z_VEL.to_bits()),
            max_xy_vel: NativeF64Bits::from_bits(DEFAULT_MAX_XY_VEL.to_bits()),
            spawns: None,
            spawn_count: 0,
            start_sound: None,
            stop_sound: None,
            bounce_sound: None,
            expire_sound: None,
            bounce_anim: None,
            expire_anim: None,
            trailer_anim: None,
            damage: 0,
            damage_radius: 0,
            warhead: None,
            attached_system: None,
            share_body_data: false,
            share_turret_data: false,
            share_barrel_data: false,
            model_slots: Default::default(),
        }
    }

    pub fn from_ini_section(name: &str, section: &IniSection) -> Self {
        let mut out = Self::with_defaults(name);
        out.alpha_image = section.read_object_alpha_image(&out.alpha_image);
        out.image = section.read_string("Image", &out.image, 25);
        out.normalized = section.read_bool("Normalized", out.normalized);
        out.translucent = section.read_bool("Translucent", out.translucent);
        out.is_tiberium = section.read_bool("IsTiberium", out.is_tiberium);
        out.is_meteor = section.read_bool("IsMeteor", out.is_meteor);
        out.voxel_index = section.read_int("VoxelIndex", out.voxel_index);
        out.duration = section.read_int("Duration", out.duration);

        out.elasticity = section.read_double_bits("Elasticity", out.elasticity);
        [out.min_angular_velocity, out.max_angular_velocity] = read_angular_velocities(
            section,
            [out.min_angular_velocity, out.max_angular_velocity],
        );
        out.min_z_vel = section.read_double_bits("MinZVel", out.min_z_vel);
        out.max_z_vel = section.read_double_bits("MaxZVel", out.max_z_vel);
        out.max_xy_vel = section.read_double_bits("MaxXYVel", out.max_xy_vel);

        out.spawn_count = section
            .read_int("SpawnCount", out.spawn_count)
            .min(crate::rules::art_data::SPAWN_COUNT_LIMIT);
        out.start_sound = section
            .read_type_name("StartSound", 0x80)
            .map(str::to_string);
        out.stop_sound = section
            .read_type_name("StopSound", 0x80)
            .map(str::to_string);

        out.bounce_sound = section
            .read_type_name("BounceSound", 0x80)
            .map(str::to_string);
        out.expire_sound = section
            .read_type_name("ExpireSound", 0x80)
            .map(str::to_string);
        out.damage = read_damage(section, out.damage);
        out.damage_radius = section.read_int("DamageRadius", out.damage_radius);
        out
    }

    pub fn shares_data(&self) -> bool {
        self.share_body_data || self.share_turret_data || self.share_barrel_data
    }
}

pub(crate) fn read_damage(section: &IniSection, current: i32) -> i32 {
    section.read_int("Damage", current)
}

pub(crate) fn read_angular_velocities(
    section: &IniSection,
    current: [NativeF64Bits; 2],
) -> [NativeF64Bits; 2] {
    [
        read_angular_velocity(section, "MinAngularVelocity", current[0]),
        read_angular_velocity(section, "MaxAngularVelocity", current[1]),
    ]
}

fn read_angular_velocity(section: &IniSection, key: &str, default: NativeF64Bits) -> NativeF64Bits {
    const ABSENT_SENTINEL: f64 = -1.0;
    let raw = section.read_double(key, ABSENT_SENTINEL);
    if raw == 0.0 {
        return default;
    }

    radians_from_degrees(raw).unwrap_or(default)
}

fn radians_from_degrees(degrees: f64) -> Option<NativeF64Bits> {
    let degrees = X87Chop53::load_f64(NativeF64Bits::from_bits(degrees.to_bits())).ok()?;
    X87Chop53::store_f64(X87Chop53::mul(
        degrees,
        X87Chop53::load_f64(DEGREES_TO_RADIANS).ok()?,
    ))
    .ok()
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn section(text: &str) -> IniFile {
        IniFile::from_str(text)
    }

    #[test]
    fn defaults_match_the_constructor() {
        let vat = VoxelAnimType::with_defaults("EMPTY");
        assert_eq!(vat.duration, 30);
        assert_eq!(f64::from_bits(vat.elasticity.bits()), f64::from(0.8f32));
        assert_eq!(f64::from_bits(vat.min_z_vel.bits()), 3.5);
        assert_eq!(f64::from_bits(vat.max_z_vel.bits()), 5.0);
        assert_eq!(f64::from_bits(vat.max_xy_vel.bits()), 15.0);
        assert!(!vat.is_meteor && !vat.is_tiberium);
        assert_eq!(vat.spawn_count, 0);

        assert_eq!(vat.max_angular_velocity.bits(), 0x3fc6_56ed_1ce6_4946);
    }

    #[test]
    fn a_huge_spawn_count_stops_at_the_spawn_bound() {
        let ini = section("[HUGE]\nSpawnCount=2147483647\n");
        let vat = VoxelAnimType::from_ini_section("HUGE", ini.section("HUGE").unwrap());
        assert_eq!(vat.spawn_count, crate::rules::art_data::SPAWN_COUNT_LIMIT);
    }

    #[test]
    fn stock_piece_section_parses() {

        let rules = crate::rules::ruleset::RuleSet::from_ini(&section(
            "[VoxelAnims]\n0=PIECE\n\
             [PIECE]\nName=Scrap Metal Debris\nElasticity=0\n\
             MinAngularVelocity=5.0\nMaxAngularVelocity=9.0\n\
             MinZVel=24.0\nMaxZVel=28.0\nMaxXYVel=15.0\n\
             Duration=75\nDamage=5\nExpireAnim=TWLT036\n\
             DamageRadius=100\nWarhead=TankOGas\n",
        ))
        .unwrap();
        let vat = rules.voxel_anim_type(rules.voxel_anim_type_id_by_name("PIECE").unwrap());
        assert_eq!(f64::from_bits(vat.elasticity.bits()), 0.0);
        assert_eq!(vat.duration, 75);
        assert_eq!(vat.damage, 5);
        assert_eq!(vat.damage_radius, 100);
        assert_eq!(vat.warhead.as_deref(), Some("TankOGas"));
        assert_eq!(vat.expire_anim.as_deref(), Some("TWLT036"));
        assert_eq!(f64::from_bits(vat.min_z_vel.bits()), 24.0);
        assert_eq!(
            f64::from_bits(vat.min_angular_velocity.bits()),
            5.0 * f64::from_bits(DEGREES_TO_RADIANS.bits())
        );
        assert!(vat.bounce_anim.is_none() && vat.spawns.is_none());

        assert_eq!(vat.image, "PIECE");
    }

    #[test]
    fn retail_images_name_the_model_files() {
        let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let image =
            |name: &str| VoxelAnimType::from_ini_section(name, ini.section(name).unwrap()).image;

        assert_eq!(image("TIRE"), "TIRE");
        assert_eq!(image("METEOR01"), "MTRS");
        assert_eq!(image("PEBBLE"), "MTRB");
        assert_eq!(image("CRYSTAL02"), "GASTANK");
    }

    #[test]
    fn absent_angular_velocity_takes_the_engines_sentinel_bug_not_the_default() {

        let ini = section("[NOSPIN]\nDuration=10\n");
        let vat = VoxelAnimType::from_ini_section("NOSPIN", ini.section("NOSPIN").unwrap());
        let expected = -f64::from_bits(DEGREES_TO_RADIANS.bits());
        assert_eq!(f64::from_bits(vat.min_angular_velocity.bits()), expected);
        assert_eq!(f64::from_bits(vat.max_angular_velocity.bits()), expected);

        let ini = section("[ZEROSPIN]\nMinAngularVelocity=0\nMaxAngularVelocity=0\n");
        let vat = VoxelAnimType::from_ini_section("ZEROSPIN", ini.section("ZEROSPIN").unwrap());
        assert_eq!(f64::from_bits(vat.min_angular_velocity.bits()), 0.0);
        assert_eq!(vat.max_angular_velocity, DEFAULT_MAX_ANGULAR_VELOCITY);
    }
}
