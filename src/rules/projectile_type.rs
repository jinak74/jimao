use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::object_image::{ImageTheater, ObjectImageKind, ObjectImageState};
use crate::util::native_x87::NativeF64Bits;

use crate::rules::object_image::ObjectImageLoad;

pub const SHRAPNEL_COUNT_LIMIT: i32 = 256;

pub const CLUSTER_LIMIT: i32 = 256;

#[derive(Debug, Clone)]
pub struct ProjectileType {

    pub id: String,

    pub(crate) alpha_image: String,

    pub aa: bool,

    pub ag: bool,

    pub aa_only: bool,

    pub av: bool,

    pub arcing: bool,

    pub rot: i32,

    pub inaccurate: bool,

    pub airburst: bool,

    pub floater: bool,

    pub subject_to_cliffs: bool,

    pub subject_to_elevation: bool,

    pub subject_to_walls: bool,

    pub very_high: bool,

    pub shadow: bool,

    pub dropping: bool,

    pub level: bool,

    pub inviso: bool,

    pub proximity: bool,

    pub ranged: bool,

    pub rotates: bool,

    pub flak_scatter: bool,

    pub degenerates: bool,

    pub bouncy: bool,

    pub anim_palette: bool,

    pub firers_palette: bool,

    pub scalable: bool,

    pub vertical: bool,

    pub flat: bool,

    pub cluster: i32,

    pub shrapnel_count: i32,

    pub detonation_altitude: i32,

    pub acceleration: i32,

    pub course_lock_duration: i32,

    pub spawn_delay: i32,

    pub arm: i32,

    pub anim_low: i32,

    pub anim_high: i32,

    pub anim_rate: i32,

    pub elasticity: f64,

    #[cfg(feature = "phobos")]
    gravity: Option<NativeF64Bits>,

    color_scheme: i32,

    pub shrapnel_weapon: Option<String>,

    pub airburst_weapon: Option<String>,

    #[cfg(feature = "phobos")]
    pub phobos_airburst: crate::rules::phobos_airburst::PhobosAirburstType,

    pub(crate) bullet_type_ext: crate::rules::ares_bullet_type::BulletTypeExtRules,

    pub image: Option<String>,

    pub image_loads: Vec<ObjectImageLoad>,

    voxel_image_load: Option<String>,

    pub voxel: bool,

    pub theater: bool,
    pub new_theater: bool,

    pub trailer: Option<String>,

    pub use_line_trail: bool,
    pub line_trail_color: [u8; 3],
    pub line_trail_color_decrement: i32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct ProjectileArtState {

    #[serde(default)]
    color_scheme: i32,

    #[serde(default)]
    degenerates: bool,

    #[serde(default)]
    airburst: bool,
    inviso: bool,
    inverse_rotates: bool,
    flat: bool,
    anim_palette: bool,
    anim_low: u8,
    anim_high: u8,
    anim_rate: u8,
    spawn_delay: i32,
    trailer: Option<String>,
    use_line_trail: bool,
    line_trail_color: [u8; 3],
    line_trail_color_decrement: i32,
}

impl ProjectileArtState {
    pub(crate) fn new() -> Self {
        Self {
            color_scheme: 0,
            degenerates: false,
            airburst: false,
            inviso: false,
            inverse_rotates: true,
            flat: false,
            anim_palette: false,
            anim_low: 0,
            anim_high: 0,
            anim_rate: 0,
            spawn_delay: 3,
            trailer: None,
            use_line_trail: false,
            line_trail_color: [128; 3],
            line_trail_color_decrement: 16,
        }
    }

    pub(crate) fn read_pass(
        &mut self,
        image: &mut ObjectImageState,
        theater: ImageTheater,
        rules: &IniSection,
        fixed_art: &IniFile,
        color_names: &[String],
        resolve_trailer: impl FnMut(&str) -> Option<String>,
    ) {

        let section = image.read_ini(rules, fixed_art, ObjectImageKind::Ordinary, theater);

        self.read_bullet_fields(image, theater, rules, section, color_names, resolve_trailer);
    }

    fn read_bullet_fields(
        &mut self,
        image: &mut ObjectImageState,
        theater: ImageTheater,
        rules: &IniSection,
        section: Option<&IniSection>,
        color_names: &[String],
        mut resolve_trailer: impl FnMut(&str) -> Option<String>,
    ) {
        if let Some(section) = section {

            self.use_line_trail = section.read_bool("UseLineTrail", self.use_line_trail);
            self.line_trail_color =
                section.read_color_rgb("LineTrailColor", self.line_trail_color, None);
            self.line_trail_color_decrement =
                section.read_int("LineTrailColorDecrement", self.line_trail_color_decrement);
        }

        self.color_scheme = rules.read_color_scheme(
            "Color",
            self.color_scheme,
            color_names.iter().map(String::as_str),
        );

        self.degenerates = rules.read_bool("Degenerates", self.degenerates);
        self.airburst = rules.read_bool("Airburst", self.airburst);

        image.replace_image(rules, "");
        self.inviso = rules.read_bool("Inviso", self.inviso);
        if let Some(section) = section {

            if !image.image().is_empty() {
                let incoming = section.read_string("Trailer", "", 128);
                if !incoming.is_empty() {
                    self.trailer = resolve_trailer(&incoming);
                }
                self.spawn_delay = section.read_int("SpawnDelay", self.spawn_delay);
                self.inverse_rotates = !section.read_bool("Rotates", !self.inverse_rotates);
                self.flat = section.read_bool("Flat", self.flat);
            }

            self.anim_low = section.read_int("AnimLow", i32::from(self.anim_low)) as u8;
            self.anim_high = section.read_int("AnimHigh", i32::from(self.anim_high)) as u8;
            self.anim_rate = section.read_int("AnimRate", i32::from(self.anim_rate)) as u8;
            self.anim_palette = section.read_bool("AnimPalette", self.anim_palette);
        }

        if !self.inviso {
            image.load_unowned_shp(ObjectImageKind::Ordinary, theater, None);
        }

        if image.voxel() {
            image.load_voxel();
        }
    }

    pub(crate) fn apply_to(&self, image: &ObjectImageState, projectile: &mut ProjectileType) {
        projectile.image = (!image.image().is_empty()).then(|| image.image().to_string());
        projectile.image_loads = image.shp_loads().to_vec();
        projectile.voxel_image_load = image.voxel_load().map(str::to_string);
        projectile.color_scheme = self.color_scheme;
        projectile.degenerates = self.degenerates;
        projectile.airburst = self.airburst;
        projectile.inviso = self.inviso;
        projectile.voxel = image.voxel();
        projectile.theater = image.theater();
        projectile.new_theater = image.new_theater();
        projectile.rotates = self.inverse_rotates;
        projectile.flat = self.flat;
        projectile.anim_palette = self.anim_palette;
        projectile.anim_low = i32::from(self.anim_low);
        projectile.anim_high = i32::from(self.anim_high);
        projectile.anim_rate = i32::from(self.anim_rate);
        projectile.spawn_delay = self.spawn_delay;
        projectile.trailer = self.trailer.clone();
        projectile.use_line_trail = self.use_line_trail;
        projectile.line_trail_color = self.line_trail_color;
        projectile.line_trail_color_decrement = self.line_trail_color_decrement;
    }
}

#[cfg(feature = "phobos")]
pub(crate) fn read_phobos_gravity(section: &IniSection) -> Option<NativeF64Bits> {
    section
        .read_phobos_nullable_double("Gravity", None)
        .filter(|value| value.is_finite())
        .map(|value| NativeF64Bits::from_bits(value.to_bits()))
}

impl ProjectileType {

    pub const fn splits(&self) -> bool {
        #[cfg(feature = "phobos")]
        {
            self.phobos_airburst.splits
        }
        #[cfg(not(feature = "phobos"))]
        {
            self.bullet_type_ext.splits
        }
    }

    #[cfg(feature = "phobos")]
    pub fn gravity(&self) -> Option<NativeF64Bits> {
        self.gravity
    }

    #[cfg(not(feature = "phobos"))]
    pub fn gravity(&self) -> Option<NativeF64Bits> {
        None
    }

    pub const fn airburst_arm(&self) -> bool {
        self.airburst || self.splits()
    }

    pub fn color_scheme(&self) -> i32 {
        self.color_scheme
    }

    pub fn voxel_image_load(&self) -> Option<&str> {
        self.voxel_image_load.as_deref()
    }

    pub fn from_ini_section(
        id: &str,
        section: &IniSection,
        image_section: Option<&IniSection>,
    ) -> Self {
        let mut result = Self {
            id: id.to_string(),
            alpha_image: section.read_object_alpha_image(""),

            aa: section.read_bool("AA", false),
            ag: section.read_bool("AG", true),
            aa_only: crate::rules::kratos_switch::kratos_read(|| {
                section.read_bool("AAOnly", false)
            }),
            av: section.read_bool("AV", false),

            arcing: section.read_bool("Arcing", false),
            rot: section.read_int("ROT", 0),
            inaccurate: section.read_bool("Inaccurate", false),

            airburst: section.read_bool("Airburst", false),
            floater: section.read_bool("Floater", false),
            subject_to_cliffs: section.read_bool("SubjectToCliffs", false),
            subject_to_elevation: section.read_bool("SubjectToElevation", false),
            subject_to_walls: section.read_bool("SubjectToWalls", false),
            very_high: section.read_bool("VeryHigh", false),
            shadow: section.read_bool("Shadow", true),
            dropping: section.read_bool("Dropping", false),
            level: section.read_bool("Level", false),
            inviso: false,
            proximity: section.read_bool("Proximity", false),
            ranged: section.read_bool("Ranged", false),
            rotates: true,
            flak_scatter: section.read_bool("FlakScatter", false),
            degenerates: false,
            bouncy: section.read_bool("Bouncy", false),
            anim_palette: false,
            firers_palette: section.read_bool("FirersPalette", false),
            scalable: section.read_bool("Scalable", false),
            vertical: section.read_bool("Vertical", false),
            flat: false,

            cluster: section.read_int("Cluster", 1).min(CLUSTER_LIMIT),
            shrapnel_count: section
                .read_int("ShrapnelCount", 0)
                .clamp(-SHRAPNEL_COUNT_LIMIT, SHRAPNEL_COUNT_LIMIT),
            detonation_altitude: section.read_int("DetonationAltitude", 0),
            acceleration: section.read_int("Acceleration", 3),
            course_lock_duration: section.read_int("CourseLockDuration", 0),
            spawn_delay: 3,
            arm: section.read_int("Arm", 0),
            anim_low: 0,
            anim_high: 0,
            anim_rate: 0,

            elasticity: section.read_double("Elasticity", 0.75),
            #[cfg(feature = "phobos")]
            gravity: read_phobos_gravity(section),

            color_scheme: 0,

            shrapnel_weapon: None,
            airburst_weapon: None,
            #[cfg(feature = "phobos")]
            phobos_airburst: crate::rules::phobos_airburst::PhobosAirburstType::from_section(
                section,
            ),
            bullet_type_ext: if crate::rules::ares_switch::ares_way() {
                crate::rules::ares_bullet_type::BulletTypeExtRules::from_section(section)
            } else {
                Default::default()
            },
            image: None,
            image_loads: Vec::new(),
            voxel_image_load: None,
            voxel: false,
            theater: false,
            new_theater: false,
            trailer: None,
            use_line_trail: false,
            line_trail_color: [128; 3],
            line_trail_color_decrement: 16,
        };

        let mut image = ObjectImageState::new(id);
        image.read_input(section);
        image.read_art(image_section);
        image.load_for_read(ObjectImageKind::Ordinary, ImageTheater::Uninitialized, None);
        let mut art = ProjectileArtState::new();
        art.read_bullet_fields(
            &mut image,
            ImageTheater::Uninitialized,
            section,
            image_section,
            &[],
            |incoming| {
                (!incoming.eq_ignore_ascii_case("none") && !incoming.eq_ignore_ascii_case("<none>"))
                    .then(|| incoming.chars().take(24).collect())
            },
        );
        art.apply_to(&image, &mut result);
        result
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn degenerates_retains_reader_defaults_through_layers_and_save() {
        use crate::rules::native_processing::{NativeRulesRegistryState, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;
        use crate::util::save_codec;

        let first = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nDegenerates=yes\n",
        )).process().unwrap();
        let (_, trace) = first.into_ini_and_native_type_construction_trace();
        let mut registry = trace.into_registry_state_discarding_events();
        for (body, expected) in [
            ("[SHOT]\nDegenerates=invalid\n", true),
            ("[SHOT]\nName=no key\n", true),
            ("[Other]\nName=no section\n", true),
            ("[SHOT]\nDegenerates=no\n", false),
            ("[SHOT]\nDegenerates=invalid\n", false),
        ] {

            let bytes = save_codec::serialize(&registry).unwrap();
            let loaded: NativeRulesRegistryState = save_codec::deserialize(&bytes).unwrap();
            let next = RulesLayerStack::new(IniFile::from_str(body))
                .process_with_fixed_art_and_registry_state(&IniFile::empty(), loaded)
                .unwrap();
            assert_eq!(
                RuleSet::from_processed_rules(&next)
                    .unwrap()
                    .projectile("SHOT")
                    .unwrap()
                    .degenerates,
                expected,
                "{body}"
            );
            let (_, trace) = next.into_ini_and_native_type_construction_trace();
            registry = trace.into_registry_state_discarding_events();
        }
    }

    #[test]
    fn degenerates_retained_value_changes_effective_rules_hash() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let rules = |initial| {
            let first = IniFile::from_str(&format!(
                "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nDegenerates={initial}\n",
            ));
            let mut layers = RulesLayerStack::new(first);
            layers.push(
                RulesLayerKind::Scenario,
                IniFile::from_str("[SHOT]\nDegenerates=invalid\n"),
            );
            RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap()
        };
        let enabled = rules("yes");
        let disabled = rules("no");
        assert!(enabled.projectile("SHOT").unwrap().degenerates);
        assert!(!disabled.projectile("SHOT").unwrap().degenerates);
        assert_ne!(
            enabled.simulation_config_hash(),
            disabled.simulation_config_hash(),
            "equal final raw tokens do not erase retained gameplay inputs"
        );
    }

    #[test]
    fn projectile_art_binding_does_not_reread_after_retained_processing() {
        use crate::rules::{art_data::ArtRegistry, ruleset::RuleSet};
        let ini = IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nImage=OTHER\n",
        );
        let art = IniFile::from_str("[SHOT]\nVoxel=no\n[OTHER]\nVoxel=yes\nRotates=yes\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let hash = rules.simulation_config_hash();
        rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
            "[OTHER]\nVoxel=no\nRotates=no\nAnimPalette=yes\n",
        )));
        let projectile = rules.projectile("SHOT").unwrap();
        assert!(projectile.voxel);
        assert!(!projectile.rotates);
        assert!(!projectile.anim_palette);
        assert_eq!(
            hash,
            rules.simulation_config_hash(),
            "late binding cannot replace Bullet state"
        );
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn phobos_gravity_reads_nullable_double_and_clears() {
        let ini =
            IniFile::from_str("[P]\nGravity=6.5\n[Q]\nGravity=<default>\n[R]\nGravity=1e39\n");
        let gravity = |name: &str| {
            ProjectileType::from_ini_section(name, ini.section(name).unwrap(), None).gravity()
        };
        assert_eq!(
            gravity("P"),
            Some(NativeF64Bits::from_bits(6.5f64.to_bits()))
        );
        assert_eq!(gravity("Q"), None);
        assert_eq!(gravity("R"), None);
    }

    #[test]
    fn huge_fragment_counts_stop_at_their_bounds() {
        let ini = IniFile::from_str(
            "[A]\nShrapnelCount=2147483647\nCluster=2147483647\n[B]\nShrapnelCount=-2147483648\n",
        );
        let read = |name| ProjectileType::from_ini_section(name, ini.section(name).unwrap(), None);
        assert_eq!(read("A").shrapnel_count, SHRAPNEL_COUNT_LIMIT);
        assert_eq!(read("A").cluster, CLUSTER_LIMIT);
        assert_eq!(read("B").shrapnel_count, -SHRAPNEL_COUNT_LIMIT);
    }

    #[test]
    fn test_defaults() {
        let ini: IniFile = IniFile::from_str("[Empty]\nFixtureOnly=1\n");
        let section: &IniSection = ini.section("Empty").unwrap();
        let proj: ProjectileType = ProjectileType::from_ini_section("Empty", section, None);

        assert!(!proj.aa);
        assert!(proj.ag, "AG should default to true");
        assert!(!proj.arcing);
        assert_eq!(proj.rot, 0);
        assert!(!proj.inaccurate);

        assert!(!proj.airburst);
        assert!(!proj.floater);
        assert!(!proj.subject_to_cliffs);
        assert!(!proj.subject_to_elevation);
        assert!(!proj.subject_to_walls);
        assert!(!proj.very_high);
        assert!(proj.shadow);
        assert!(!proj.dropping);
        assert!(!proj.level);
        assert!(!proj.inviso);
        assert!(!proj.proximity);
        assert!(!proj.ranged);
        assert!(proj.rotates, "Rotates should default to true");
        assert!(!proj.flak_scatter);
        assert!(!proj.degenerates);
        assert!(!proj.bouncy);
        assert!(!proj.anim_palette);
        assert!(!proj.firers_palette);
        assert!(!proj.scalable);
        assert!(!proj.vertical);
        assert!(!proj.flat);

        assert_eq!(proj.cluster, 1);
        assert_eq!(proj.shrapnel_count, 0);
        assert_eq!(proj.detonation_altitude, 0);
        assert_eq!(proj.acceleration, 3);
        assert_eq!(proj.course_lock_duration, 0);
        assert_eq!(proj.spawn_delay, 3);
        assert_eq!(proj.arm, 0);
        assert_eq!(proj.anim_low, 0);
        assert_eq!(proj.anim_high, 0);
        assert_eq!(proj.anim_rate, 0);

        assert_eq!(proj.elasticity, 0.75);

        assert_eq!(proj.color_scheme(), 0);

        assert!(proj.shrapnel_weapon.is_none());
        assert!(proj.trailer.is_none());
    }

    #[test]
    fn test_rotates_inversion() {

        let ini: IniFile = IniFile::from_str(
            "[Rules]\nImage=ART\nRotates=yes\n[RotYesImage]\nRotates=yes\n[RotNoImage]\nRotates=no\n[NoKey]\nFixtureOnly=1\n",
        );
        let rules_section = ini.section("Rules").unwrap();

        let proj_yes =
            ProjectileType::from_ini_section("RotYes", rules_section, ini.section("RotYesImage"));
        assert!(!proj_yes.rotates, "art Rotates=yes should invert to false");

        let proj_no =
            ProjectileType::from_ini_section("RotNo", rules_section, ini.section("RotNoImage"));
        assert!(proj_no.rotates, "art Rotates=no should invert to true");

        let proj_rules_key_ignored = ProjectileType::from_ini_section("Rules", rules_section, None);
        assert!(
            proj_rules_key_ignored.rotates,
            "rules Rotates key is ignored; missing art key keeps default true"
        );

        let sec_none = ini.section("NoKey").unwrap();
        let proj_none = ProjectileType::from_ini_section("NoKey", sec_none, None);
        assert!(
            proj_none.rotates,
            "missing Rotates key should default to true"
        );
    }

    #[test]
    fn test_image_section_fields() {
        let ini: IniFile = IniFile::from_str(
            "[Proj]\nImage=ProjImage\nFlat=no\nSpawnDelay=99\nAnimLow=1\nAnimHigh=2\nAnimRate=3\nAnimPalette=no\nTrailer=RULES_TRAIL\n[ProjImage]\nFlat=yes\nSpawnDelay=10\nAnimLow=4\nAnimHigh=5\nAnimRate=6\nAnimPalette=yes\nTrailer=ART_TRAIL\n",
        );
        let proj_section = ini.section("Proj").unwrap();
        let image_section = ini.section("ProjImage").unwrap();
        let proj = ProjectileType::from_ini_section("Proj", proj_section, Some(image_section));

        assert!(proj.flat);
        assert_eq!(proj.spawn_delay, 10);
        assert_eq!(proj.anim_low, 4);
        assert_eq!(proj.anim_high, 5);
        assert_eq!(proj.anim_rate, 6);
        assert!(proj.anim_palette);
        assert_eq!(proj.trailer.as_deref(), Some("ART_TRAIL"));
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "projectile_line_trail_tests.rs"]
mod line_trail_tests;
