use serde::{Deserialize, Serialize};

use crate::rules::ini_parser::IniSection;
use crate::rules::particle_type::ParticleTypeId;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

const PARTICLE_CAP_LIMIT: i32 = 1024;

const DEFAULT_PARTICLES_PER_COORD: NativeF64Bits = NativeF64Bits::from_bits(0x3fb9_9999_9999_999a);
const DEFAULT_SPIRAL_DELTA_PER_COORD: NativeF64Bits =
    NativeF64Bits::from_bits(0x3f99_9999_9999_999a);
const DEFAULT_SPIRAL_RADIUS: NativeF64Bits = NativeF64Bits::from_bits(0x4039_0000_0000_0000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ParticleSystemTypeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[repr(i32)]
pub enum ParticleSystemBehavesLike {
    Smoke = 0,
    Gas = 1,
    Fire = 2,
    Spark = 3,
    Railgun = 4,

    #[default]
    Unknown = -1,

    Web = 5,
}

impl ParticleSystemBehavesLike {

    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::Smoke,
            Self::Gas,
            Self::Fire,
            Self::Spark,
            Self::Railgun,
            Self::Web,
        ]
        .into_iter()
        .zip(["Smoke", "Gas", "Fire", "Spark", "Railgun", "Web"])
        .find_map(|(behavior, name)| s.eq_ignore_ascii_case(name).then_some(behavior))
    }
}

#[derive(Debug, Clone)]
pub struct ParticleSystemType {

    pub name: String,

    pub image: String,

    pub(crate) alpha_image: String,

    pub behaves_like: ParticleSystemBehavesLike,

    pub holds_what: Option<ParticleTypeId>,

    pub spawns: bool,

    pub spawn_frames: i32,

    pub slowdown: NativeF32Bits,

    pub particle_cap: i32,

    pub spawn_radius: i32,

    pub spawn_cutoff: NativeF32Bits,

    pub spawn_translucency_cutoff: NativeF32Bits,

    pub lifetime: i32,

    pub spawn_direction: [NativeF32Bits; 3],

    pub particles_per_coord: NativeF64Bits,

    pub spiral_delta_per_coord: NativeF64Bits,

    pub spiral_radius: NativeF64Bits,

    pub position_perturbation_coefficient: NativeF64Bits,

    pub movement_perturbation_coefficient: NativeF64Bits,

    pub velocity_perturbation_coefficient: NativeF64Bits,

    pub spawn_spark_percentage: NativeF64Bits,

    pub spark_spawn_frames: u32,

    pub light_size: i32,

    pub one_frame_light: bool,

    pub laser: bool,

    pub laser_color: [u8; 3],
}

impl ParticleSystemType {

    #[cfg(test)]
    pub fn from_ini_section(name: &str, section: &IniSection) -> Self {
        Self::from_read_state(name, section, Self::read_behavior(section), None)
    }

    pub(super) fn read_behavior(section: &IniSection) -> ParticleSystemBehavesLike {

        section
            .read_name("BehavesLike", 0x40)
            .and_then(ParticleSystemBehavesLike::parse)
            .unwrap_or(ParticleSystemBehavesLike::Unknown)
    }

    pub(super) fn from_read_state(
        name: &str,
        section: &IniSection,
        behaves_like: ParticleSystemBehavesLike,
        holds_what: Option<ParticleTypeId>,
    ) -> Self {
        Self {
            name: name.to_string(),
            image: section.read_name("Image", 0x19).unwrap_or(name).to_owned(),
            alpha_image: section.read_object_alpha_image(""),
            behaves_like,
            holds_what,
            spawns: section.read_bool("Spawns", false),
            spawn_frames: section.read_int("SpawnFrames", 1),

            slowdown: section.read_double_to_float("Slowdown", NativeF32Bits::POSITIVE_ZERO),
            particle_cap: section.read_int("ParticleCap", 50).min(PARTICLE_CAP_LIMIT),
            spawn_radius: section.read_int("SpawnRadius", 0),
            spawn_cutoff: section.read_double_to_float("SpawnCutoff", NativeF32Bits::POSITIVE_ZERO),
            spawn_translucency_cutoff: section
                .read_double_to_float("SpawnTranslucencyCutoff", NativeF32Bits::POSITIVE_ZERO),
            lifetime: section.read_int("Lifetime", -1),

            spawn_direction: section
                .read_float_tokens("SpawnDirection", [NativeF32Bits::POSITIVE_ZERO; 3]),

            particles_per_coord: section
                .read_double_bits("ParticlesPerCoord", DEFAULT_PARTICLES_PER_COORD),
            spiral_delta_per_coord: section
                .read_double_bits("SpiralDeltaPerCoord", DEFAULT_SPIRAL_DELTA_PER_COORD),
            spiral_radius: section.read_double_bits("SpiralRadius", DEFAULT_SPIRAL_RADIUS),
            position_perturbation_coefficient: section.read_double_bits(
                "PositionPerturbationCoefficient",
                NativeF64Bits::POSITIVE_ZERO,
            ),
            movement_perturbation_coefficient: section.read_double_bits(
                "MovementPerturbationCoefficient",
                NativeF64Bits::POSITIVE_ZERO,
            ),
            velocity_perturbation_coefficient: section.read_double_bits(
                "VelocityPerturbationCoefficient",
                NativeF64Bits::POSITIVE_ZERO,
            ),

            spawn_spark_percentage: NativeF64Bits::from_bits(
                section.read_double("SpawnSparkPercentage", 0.0).to_bits(),
            ),
            spark_spawn_frames: section.read_int("SparkSpawnFrames", 0).max(0) as u32,
            light_size: section.read_int("LightSize", 0),
            one_frame_light: section.read_bool("OneFrameLight", false),
            laser: section.read_bool("Laser", false),
            laser_color: section.read_color_rgb("LaserColor", [0, 0, 0], None),
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn spawn_direction_keeps_fractions_and_particle_cap_keeps_its_sign() {
        let ini = IniFile::from_str("[Foo]\nSpawnDirection=0.5,-1.25,3\nParticleCap=-4\n");
        let pst = ParticleSystemType::from_ini_section("Foo", ini.section("Foo").unwrap());
        assert_eq!(
            pst.spawn_direction
                .map(|value| f32::from_bits(value.bits())),
            [0.5, -1.25, 3.0]
        );
        assert_eq!(pst.particle_cap, -4);
    }

    #[test]
    fn a_huge_particle_cap_stops_at_the_cap_bound() {
        let ini = IniFile::from_str("[Foo]\nParticleCap=2147483647\n");
        let pst = ParticleSystemType::from_ini_section("Foo", ini.section("Foo").unwrap());
        assert_eq!(pst.particle_cap, PARTICLE_CAP_LIMIT);
    }

    #[test]
    fn behaves_like_discriminants_match_binary() {

        assert_eq!(ParticleSystemBehavesLike::Smoke as u8, 0);
        assert_eq!(ParticleSystemBehavesLike::Gas as u8, 1);
        assert_eq!(ParticleSystemBehavesLike::Fire as u8, 2);
        assert_eq!(ParticleSystemBehavesLike::Spark as u8, 3);
        assert_eq!(ParticleSystemBehavesLike::Railgun as u8, 4);
    }

    #[test]
    fn defaults_match_binary_constructor() {
        let ini = IniFile::from_str("[Foo]\nFixtureOnly=1\n");
        let section = ini.section("Foo").unwrap();
        let pst = ParticleSystemType::from_ini_section("Foo", section);

        assert_eq!(pst.lifetime, -1);
        assert_eq!(pst.particle_cap, 50);
        assert_eq!(pst.spawn_frames, 1);
        assert_eq!(pst.particles_per_coord.bits(), 0x3fb9_9999_9999_999a);
        assert_eq!(pst.spiral_delta_per_coord.bits(), 0x3f99_9999_9999_999a);
        assert_eq!(pst.spiral_radius.bits(), 0x4039_0000_0000_0000);
        assert_eq!(pst.slowdown, NativeF32Bits::POSITIVE_ZERO);
        assert_eq!(pst.spawn_radius, 0);
        assert_eq!(pst.spawn_direction, [NativeF32Bits::POSITIVE_ZERO; 3]);
        assert!(!pst.spawns);
        assert!(!pst.laser);
        assert!(!pst.one_frame_light);
        assert_eq!(pst.laser_color, [0, 0, 0]);

        assert_eq!(pst.behaves_like, ParticleSystemBehavesLike::Unknown);
    }

    #[test]
    fn from_ini_parses_smoke_system_like_section() {
        let ini = IniFile::from_str(
            "[BigGreySSys]\n\
             BehavesLike=Smoke\n\
             HoldsWhat=GreySmoke\n\
             Spawns=yes\n\
             SpawnFrames=18\n\
             ParticleCap=15\n\
             Slowdown=0.4\n\
             Lifetime=200\n",
        );
        let section = ini.section("BigGreySSys").unwrap();
        let pst = ParticleSystemType::from_ini_section("BigGreySSys", section);

        assert_eq!(pst.name, "BigGreySSys");
        assert_eq!(pst.behaves_like, ParticleSystemBehavesLike::Smoke);

        assert_eq!(pst.holds_what, None);
        assert!(pst.spawns);
        assert_eq!(pst.spawn_frames, 18);
        assert_eq!(pst.particle_cap, 15);

        assert_eq!(pst.slowdown.bits(), 0x3ecc_cccd);
        assert_eq!(pst.lifetime, 200);
    }

    #[test]
    fn from_ini_unknown_behaves_like_is_minus_one() {
        let ini = IniFile::from_str("[Foo]\nBehavesLike=Bogus\n");
        let section = ini.section("Foo").unwrap();
        let pst = ParticleSystemType::from_ini_section("Foo", section);
        assert_eq!(pst.behaves_like, ParticleSystemBehavesLike::Unknown);
    }
}
