use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use crate::rules::flh::Flh;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::anim_type_runtime_keys;
use crate::rules::object_type::{BuildingHiddenOccupancyProfile, HIDDEN_OCCUPY_SLOT_COUNT};
use crate::util::lookup_hash::{LookupMap, LookupSet};
use crate::util::native_string::with_ascii_uppercase;
use crate::util::native_x87::NativeF64Bits;
use crate::util::pixel_conversion::PixelConversionBounds;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactoryDoorArt {

    pub deploying: Option<String>,

    pub roof_deploying: Option<String>,

    pub under_door: Option<String>,

    pub under_roof_door: Option<String>,
}

impl FactoryDoorArt {
    fn read(section: &IniSection) -> Self {
        let name = |key| section.read_name(key, 0x40).map(str::to_owned);
        Self {
            deploying: name("DeployingAnim"),
            roof_deploying: name("RoofDeployingAnim"),
            under_door: name("UnderDoorAnim"),
            under_roof_door: name("UnderRoofDoorAnim"),
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        [
            &self.deploying,
            &self.roof_deploying,
            &self.under_door,
            &self.under_roof_door,
        ]
        .into_iter()
        .flatten()
        .map(String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PictureDecl {

    pub file: String,

    pub size: Option<[i32; 2]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureFacts {

    pub file: String,

    pub frames: i32,

    pub size: [i32; 2],
}

const PICTURE_SIZE_MAX: i32 = 4096;

pub fn read_picture_size(section_name: &str, section: &IniSection) -> Option<[i32; 2]> {
    section.read_name("PictureSize", 0x40)?;
    let size = section
        .read_int_fields_complete::<2>("PictureSize", 0x40)
        .filter(|size| {
            size.iter()
                .all(|side| (1..=PICTURE_SIZE_MAX).contains(side))
        });
    if size.is_none() {
        log::warn!(
            "[{section_name}] PictureSize= needs two sizes from 1 to {PICTURE_SIZE_MAX}; \
             the picture's own size is used"
        );
        crate::rules::art_problems::report(
            section_name,
            "PictureSize=",
            &format!("needs two sizes from 1 to {PICTURE_SIZE_MAX}"),
            "the picture's own size is used",
        );
    }
    size
}

fn parse_picture_decl(section: &IniSection, size: Option<[i32; 2]>) -> Option<PictureDecl> {
    let file = section.read_name("Picture", 0x104)?.to_owned();
    Some(PictureDecl { file, size })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelDecl {

    pub file: String,

    pub size: i32,

    pub voxels: Option<[u8; 2]>,
}

pub const MODEL_SIZE_MAX: i32 = 6 * 256;

fn parse_model_decl(section_name: &str, section: &IniSection) -> Option<ModelDecl> {
    let file = section.read_name("Model", 0x104)?.to_owned();
    let size = section
        .read_int_value("ModelSize")
        .filter(|size| (1..=MODEL_SIZE_MAX).contains(size));
    let Some(size) = size else {
        log::warn!(
            "[{section_name}] Model={file} needs ModelSize= from 1 to {MODEL_SIZE_MAX} leptons; \
             the model is not used"
        );
        crate::rules::art_problems::report(
            section_name,
            "ModelSize=",
            &format!("must be 1 to {MODEL_SIZE_MAX} leptons with Model={file}"),
            "the VXL is used",
        );
        return None;
    };
    let voxels = section.read_name("ModelVoxels", 0x40).and_then(|_| {
        let voxels = section
            .read_int_fields_complete::<2>("ModelVoxels", 0x40)
            .and_then(|[x, y]| Some([u8::try_from(x).ok()?, u8::try_from(y).ok()?]))
            .filter(|voxels| voxels.iter().all(|&side| side > 0));
        if voxels.is_none() {
            log::warn!(
                "[{section_name}] ModelVoxels= needs two sizes from 1 to 255; \
                 the tilt follows ModelSize="
            );
            crate::rules::art_problems::report(
                section_name,
                "ModelVoxels=",
                "needs two sizes from 1 to 255",
                "the tilt follows ModelSize=",
            );
        }
        voxels
    });
    Some(ModelDecl { file, size, voxels })
}

pub const JIM_ART_KEYS: &[&str] = &[
    "Picture",
    "PictureSize",
    "CameoPicture",
    "AltCameoPicture",
    "Model",
    "ModelSize",
    "ModelVoxels",
];

pub fn jim_only_section(section: &IniSection) -> bool {
    let mut keys = section.physical_keys().peekable();
    keys.peek().is_some() && keys.all(|key| JIM_ART_KEYS.contains(&key))
}

pub fn sim_art_section<'a>(art: &'a IniFile, name: &str) -> Option<&'a IniSection> {
    art.section(name)
        .filter(|section| !jim_only_section(section))
}

pub fn art_multiplayer_digest(art: &IniFile) -> String {
    art.multiplayer_digest_without(JIM_ART_KEYS)
}

pub fn art_native_crc(art: &IniFile) -> u32 {
    art.native_crc_without(JIM_ART_KEYS)
}

#[derive(Debug, Clone)]
pub struct ArtEntry {

    pub image: Option<String>,

    pub picture: Option<PictureDecl>,

    pub(crate) picture_size: Option<[i32; 2]>,

    pub model: Option<ModelDecl>,

    pub cameo: Option<String>,

    pub alt_cameo: Option<String>,

    pub(crate) cameo_pcx: Option<String>,
    pub(crate) alt_cameo_pcx: Option<String>,

    pub(crate) cameo_picture: Option<String>,
    pub(crate) alt_cameo_picture: Option<String>,

    pub(crate) cameo_palette: Option<String>,

    pub new_theater: bool,

    pub theater: bool,
    pub scorch: bool,
    pub crater: bool,
    pub force_big_craters: bool,

    pub frame_width: u16,

    pub frame_height: u16,

    pub voxel: bool,

    pub turret_offset: i32,

    pub y_draw_offset: i32,

    pub x_draw_offset: i32,

    pub building_anims: Vec<BuildingAnimConfig>,

    pub building_anim_power: [BuildingAnimPowerFlags; 21],

    pub building_gate_stages: i32,

    pub building_body_ranges: [[i32; 3]; 4],

    pub buildup: Option<String>,

    pub foundation: Option<u8>,

    pub bib_shape: Option<String>,

    pub factory_door: FactoryDoorArt,

    pub palette: Option<String>,

    pub sequence: Option<String>,

    pub second_spawn_offset: Flh,

    pub primary_fire_pixel_offset: Option<(i32, i32)>,

    pub secondary_fire_pixel_offset: Option<(i32, i32)>,

    pub primary_fire_dual_offset: bool,

    pub is_anim_delayed_fire: bool,

    pub silo_damage: bool,

    pub delayed_fire_delay: i32,

    pub walk_frames: Option<u16>,

    pub firing_frames: Option<u16>,

    pub standing_frames: Option<u16>,

    pub shp_facings: u8,

    pub extra_light: i32,

    pub terrain_palette: bool,

    pub use_buffer: bool,

    pub disable_voxel_cache: bool,
    pub disable_shadow_cache: bool,

    pub can_be_hidden: bool,

    pub queueing_cell: [i32; 2],

    pub pads: Vec<crate::rules::object_type::DockPad>,

    pub damage_fire_offsets: Vec<DamageFireOffset>,

    pub height: i32,

    pub muzzle_flash_positions: Vec<(i32, i32)>,

    pub add_occupy: [Option<(i16, i16)>; HIDDEN_OCCUPY_SLOT_COUNT],

    pub remove_occupy: [Option<(i16, i16)>; HIDDEN_OCCUPY_SLOT_COUNT],

    pub deploy_frames: Option<u16>,

    pub undeploy_frames: Option<u16>,

    pub deployed_fire_frames: Option<u16>,

    pub z_shape_point_move: (i32, i32),

    pub normal_z_adjust: i32,

    pub building_double_thick: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DamageFireOffset {
    pub pixel_x: i32,
    pub pixel_y: i32,
    pub world_dx: i32,
    pub world_dy: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildingAnimKind {
    Active,
    Idle,
    Super,
    Special,
    Production,
}

#[derive(Debug, Clone, Hash)]
pub struct BuildingAnimVariantConfig {
    pub anim_type: String,
    pub loop_start: u16,
    pub loop_end: u16,
    pub loop_count: i32,
    pub rate: u16,
    pub start_frame: u16,
    pub ping_pong: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimTypeRuntimeConfig {

    pub art_body_read: bool,

    image: String,

    pub(crate) alpha_image: String,
    pub start: i32,
    pub loop_start: i32,
    pub loop_end: i32,
    pub end: i32,

    pub explicit_end: Option<i32>,

    pub explicit_loop_end: Option<i32>,

    pub raw_shp_frame_count: Option<i32>,

    pub middle_frame: Option<i32>,

    pub raw_shp_height: Option<i32>,
    pub loop_count: i32,
    pub rate_logic_frames: u16,
    pub normalized: bool,
    pub tiberium_chain_reaction: bool,
    pub is_tiberium: bool,
    pub hide_if_no_ore: bool,

    #[cfg(feature = "phobos")]
    pub hide_if_no_ore_threshold: i32,

    pub is_animated_tiberium: bool,
    pub tiberium_spread_radius: i32,

    pub tiberium_spawn_type: Option<String>,

    pub make_infantry: i32,

    #[cfg(feature = "phobos")]
    pub(crate) phobos_make_infantry_owner: crate::rules::ares_warhead::HouseSelector,

    pub(crate) ares_make_infantry_owner: crate::rules::ares_warhead::HouseSelector,

    pub(crate) ares_custom_palette: Option<String>,

    #[cfg(feature = "phobos")]
    pub(crate) phobos_create_unit: Option<(crate::rules::ares_warhead::HouseSelector, bool)>,
    pub bouncer: bool,
    pub spawns: Option<String>,
    pub spawn_count: i32,
    pub running_frames: i32,

    pub damage: NativeF64Bits,

    pub warhead: Option<String>,

    pub damage_radius: i32,

    pub elasticity: NativeF64Bits,

    pub min_z_vel: NativeF64Bits,

    pub max_xy_vel: NativeF64Bits,

    pub is_meteor: bool,

    pub is_veins: bool,

    pub is_flaming_guy: bool,

    pub scorch: bool,

    pub crater: bool,

    pub force_big_craters: bool,

    pub sticky: bool,

    pub psi_warning: bool,

    pub double_thick: bool,

    pub flamer: bool,

    pub spawns_particle: Option<String>,

    pub num_particles: i32,

    pub(crate) ares_spawns_particle_range: [i32; 2],

    pub(crate) ares_damage_delay: i32,

    pub(crate) ares_weapon: Option<String>,

    pub should_fog_remove: bool,

    pub should_use_cell_drawer: bool,
    pub detail_level: i32,
    pub next: Option<String>,
    pub bounce_anim: Option<String>,
    pub expire_anim: Option<String>,
    pub trailer_anim: Option<String>,
    pub trailer_seperation: i32,
    pub random_loop_delay: Option<(i32, i32)>,
    pub random_rate_logic_frames: Option<(u16, u16)>,
    pub y_draw_offset: i32,
    pub z_adjust: i32,
    pub y_sort_adjust: i32,
    pub layer: AnimLayer,
    pub flat: bool,
    pub tiled: bool,

    pub translucency: i32,

    pub translucency_detail_level: i32,
    pub translucent: bool,

    pub alt_palette: bool,

    pub use_normal_light: bool,
    pub shadow: bool,
    pub ping_pong: bool,
    pub reverse: bool,

    pub start_sound: Option<String>,
    pub stop_sound: Option<String>,

    pub bounce_sound: Option<String>,
    pub expire_sound: Option<String>,
}

impl std::hash::Hash for AnimTypeRuntimeConfig {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        let Self {
            art_body_read,
            image,
            alpha_image,
            start,
            loop_start,
            loop_end,
            end,
            explicit_end,
            explicit_loop_end,
            raw_shp_frame_count,
            middle_frame,
            raw_shp_height,
            loop_count,
            rate_logic_frames,
            normalized,
            tiberium_chain_reaction,
            is_tiberium,
            hide_if_no_ore,
            #[cfg(feature = "phobos")]
            hide_if_no_ore_threshold,
            is_animated_tiberium,
            tiberium_spread_radius,
            tiberium_spawn_type,
            make_infantry,
            #[cfg(feature = "phobos")]
            phobos_make_infantry_owner,
            ares_make_infantry_owner,
            ares_custom_palette,
            #[cfg(feature = "phobos")]
            phobos_create_unit,
            bouncer,
            spawns,
            spawn_count,
            running_frames,
            damage,
            warhead,
            damage_radius,
            elasticity,
            min_z_vel,
            max_xy_vel,
            is_meteor,
            is_veins,
            is_flaming_guy,
            scorch,
            crater,
            force_big_craters,
            sticky,
            psi_warning,
            double_thick,
            flamer,
            spawns_particle,
            num_particles,
            ares_spawns_particle_range,
            ares_damage_delay,
            ares_weapon,
            should_fog_remove,
            should_use_cell_drawer,
            detail_level,
            next,
            bounce_anim,
            expire_anim,
            trailer_anim,
            trailer_seperation,
            random_loop_delay,
            random_rate_logic_frames,
            y_draw_offset,
            z_adjust,
            y_sort_adjust,
            layer,
            flat,
            tiled,
            translucency,
            translucency_detail_level,
            translucent,
            alt_palette,
            use_normal_light,
            shadow,
            ping_pong,
            reverse,
            start_sound,
            stop_sound,
            bounce_sound,
            expire_sound,
        } = self;
        art_body_read.hash(state);
        image.hash(state);
        alpha_image.hash(state);
        start.hash(state);
        loop_start.hash(state);
        loop_end.hash(state);
        end.hash(state);
        explicit_end.hash(state);
        explicit_loop_end.hash(state);
        raw_shp_frame_count.hash(state);
        middle_frame.hash(state);
        raw_shp_height.hash(state);
        loop_count.hash(state);
        rate_logic_frames.hash(state);
        normalized.hash(state);
        tiberium_chain_reaction.hash(state);
        is_tiberium.hash(state);
        hide_if_no_ore.hash(state);
        #[cfg(feature = "phobos")]
        hide_if_no_ore_threshold.hash(state);
        is_animated_tiberium.hash(state);
        tiberium_spread_radius.hash(state);
        tiberium_spawn_type.hash(state);
        make_infantry.hash(state);
        #[cfg(feature = "phobos")]
        phobos_make_infantry_owner.hash(state);
        #[cfg(feature = "phobos")]
        phobos_create_unit.hash(state);
        bouncer.hash(state);
        spawns.hash(state);
        spawn_count.hash(state);
        running_frames.hash(state);
        damage.hash(state);
        warhead.hash(state);
        damage_radius.hash(state);
        elasticity.hash(state);
        min_z_vel.hash(state);
        max_xy_vel.hash(state);
        is_meteor.hash(state);
        is_veins.hash(state);
        is_flaming_guy.hash(state);
        scorch.hash(state);
        crater.hash(state);
        force_big_craters.hash(state);
        sticky.hash(state);
        psi_warning.hash(state);
        double_thick.hash(state);
        flamer.hash(state);
        spawns_particle.hash(state);
        num_particles.hash(state);
        should_fog_remove.hash(state);
        should_use_cell_drawer.hash(state);
        detail_level.hash(state);
        next.hash(state);
        bounce_anim.hash(state);
        expire_anim.hash(state);
        trailer_anim.hash(state);
        trailer_seperation.hash(state);
        random_loop_delay.hash(state);
        random_rate_logic_frames.hash(state);
        y_draw_offset.hash(state);
        z_adjust.hash(state);
        y_sort_adjust.hash(state);
        layer.hash(state);
        flat.hash(state);
        tiled.hash(state);
        translucency.hash(state);
        translucency_detail_level.hash(state);
        translucent.hash(state);
        alt_palette.hash(state);
        use_normal_light.hash(state);
        shadow.hash(state);
        ping_pong.hash(state);
        reverse.hash(state);
        start_sound.hash(state);
        stop_sound.hash(state);

        if bounce_sound.is_some() || expire_sound.is_some() {
            bounce_sound.hash(state);
            expire_sound.hash(state);
        }
        if *ares_make_infantry_owner != crate::rules::ares_warhead::HouseSelector::Invoker
            || ares_custom_palette.is_some()
            || *ares_spawns_particle_range != [0, 0]
            || *ares_damage_delay != 0
            || ares_weapon.is_some()
        {
            ares_make_infantry_owner.hash(state);
            ares_custom_palette.hash(state);
            ares_spawns_particle_range.hash(state);
            ares_damage_delay.hash(state);
            ares_weapon.hash(state);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnimLayer {
    Ground,
    Top,
    Other(i32),
}

impl AnimLayer {
    fn from_ini(section: &IniSection) -> Self {
        let layer = section.read_string("Layer", "Air", 0x80);
        if layer.eq_ignore_ascii_case("underground") {
            Self::Other(0)
        } else if layer.eq_ignore_ascii_case("surface") {
            Self::Other(1)
        } else if layer.eq_ignore_ascii_case("ground") {
            Self::Ground
        } else if layer.eq_ignore_ascii_case("air") {
            Self::Other(3)
        } else if layer.eq_ignore_ascii_case("top") {
            Self::Top
        } else {
            Self::Other(-1)
        }
    }
}

#[derive(Debug, Clone, Hash)]
pub struct BuildingAnimConfig {

    pub native_slot: u8,
    pub anim_type: String,

    pub damaged_variant: Option<BuildingAnimVariantConfig>,

    pub garrisoned_variant: Option<BuildingAnimVariantConfig>,
    pub kind: BuildingAnimKind,

    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub y_sort: i32,
    pub z_adjust: i32,
    pub loop_start: u16,
    pub loop_end: u16,
    pub loop_count: i32,
    pub rate: u16,
    pub start_frame: u16,
    pub ping_pong: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuildingAnimPowerFlags {
    pub powered: bool,
    pub powered_light: bool,
    pub powered_effect: bool,
    pub powered_special: bool,
}

impl Default for BuildingAnimPowerFlags {
    fn default() -> Self {
        Self {
            powered: true,
            powered_light: false,
            powered_effect: false,
            powered_special: false,
        }
    }
}

fn read_building_anim_power(section: &IniSection, records: &mut [BuildingAnimPowerFlags; 21]) {
    for &(base, suffixes, first_slot) in BUILDING_ANIM_KEYS {
        for (ordinal, suffix) in suffixes.iter().enumerate() {
            let slot = usize::from(first_slot) + ordinal;

            if !matches!(slot, 3..=6 | 10..=20) {
                continue;
            }
            let key = format!("{base}{suffix}");
            let record = &mut records[slot];
            for (suffix, field) in [
                ("Powered", &mut record.powered),
                ("PoweredLight", &mut record.powered_light),
                ("PoweredEffect", &mut record.powered_effect),
                ("PoweredSpecial", &mut record.powered_special),
            ] {
                *field = section.read_bool(&format!("{key}{suffix}"), *field);
            }
        }
    }
}

pub fn art_rate_to_logic_frames(ini_rate: i32) -> u16 {
    if ini_rate < 1 {
        return 0;
    }
    (900 / ini_rate as u32) as u16
}

pub fn read_anim_rate(section: &IniSection) -> Option<i32> {
    Some(section.read_int("Rate", -1)).filter(|&rate| rate != -1)
}

pub fn art_rate_to_delay_ms(ini_rate: i32) -> u32 {
    let delay_frames: u32 = u32::from(art_rate_to_logic_frames(ini_rate));
    if delay_frames == 0 {
        return 0;
    }
    (delay_frames * 1000 / 15).max(1)
}

pub const ANIM_DRAW_BITS_OPAQUE: u32 = 0x0;

pub const ANIM_DRAW_BITS_TRANSLUCENT_25: u32 = 0x2;

pub const ANIM_DRAW_BITS_TRANSLUCENT_50: u32 = 0x4;

pub const ANIM_DRAW_BITS_TRANSLUCENT_75: u32 = 0x6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimDrawPalette {

    Anim,

    Unit,
}

pub const fn anim_draw_palette(config: &AnimTypeRuntimeConfig) -> AnimDrawPalette {
    if config.alt_palette {
        AnimDrawPalette::Unit
    } else {
        AnimDrawPalette::Anim
    }
}

pub const ANIM_DRAW_BITS_TRANSLUCENCY_MASK: u32 = 0x6;

pub const fn anim_translucency_source_alpha(draw_bits: u32) -> f32 {
    match draw_bits & ANIM_DRAW_BITS_TRANSLUCENCY_MASK {
        ANIM_DRAW_BITS_TRANSLUCENT_25 => 0.75,
        ANIM_DRAW_BITS_TRANSLUCENT_50 => 0.5,
        ANIM_DRAW_BITS_TRANSLUCENT_75 => 0.25,
        _ => 1.0,
    }
}

fn parse_anim_runtime_config(section: &IniSection) -> AnimTypeRuntimeConfig {

    let ares_way = crate::rules::ares_switch::ares_way();

    let explicit_end = section
        .is_present("End")
        .then(|| section.read_int("End", 0));
    let explicit_loop_end = section
        .is_present("LoopEnd")
        .then(|| section.read_int("LoopEnd", 0));
    AnimTypeRuntimeConfig {
        art_body_read: true,
        image: section.read_string("Image", &section.name, 0x19),
        alpha_image: section.read_object_alpha_image(""),
        start: section.read_int("Start", 0),
        loop_start: section.read_int("LoopStart", 0),
        loop_end: explicit_loop_end.unwrap_or(0),
        end: explicit_end.unwrap_or(0),
        explicit_end,
        explicit_loop_end,
        raw_shp_frame_count: None,
        middle_frame: None,
        raw_shp_height: None,
        loop_count: section.read_int("LoopCount", 0),
        rate_logic_frames: read_anim_rate(section)
            .map_or(DEFAULT_ART_RATE_LOGIC_FRAMES, art_rate_to_logic_frames),
        normalized: section.read_bool("Normalized", false),
        tiberium_chain_reaction: section.read_bool("TiberiumChainReaction", false),
        is_tiberium: section.read_bool("IsTiberium", false),
        hide_if_no_ore: section.read_bool("HideIfNoOre", false),
        #[cfg(feature = "phobos")]
        hide_if_no_ore_threshold: crate::rules::ares_switch::not_ares_read(|| {
            section.read_ares_int("HideIfNoOre.Threshold", 0)
        }),
        is_animated_tiberium: section.read_bool("IsAnimatedTiberium", false),
        tiberium_spread_radius: section.read_int("TiberiumSpreadRadius", 0),

        tiberium_spawn_type: None,
        make_infantry: section.read_int("MakeInfantry", -1),
        #[cfg(feature = "phobos")]
        phobos_make_infantry_owner: crate::rules::ares_switch::not_ares_read(|| {
            crate::rules::ares_warhead::HouseSelector::Victim.read(section, "MakeInfantryOwner")
        }),
        ares_make_infantry_owner: if ares_way {
            crate::rules::ares_warhead::HouseSelector::Invoker.read(section, "MakeInfantryOwner")
        } else {
            crate::rules::ares_warhead::HouseSelector::Invoker
        },
        ares_custom_palette: if ares_way {
            crate::rules::ares_switch::ares_read(|| {
                section.read_name("CustomPalette", 2048).map(str::to_owned)
            })
        } else {
            None
        },

        #[cfg(feature = "phobos")]
        phobos_create_unit: crate::rules::ares_switch::not_ares_read(|| {
            section
                .read_name("CreateUnit", 0x80)
                .filter(|name| !crate::rules::ini_parser::is_native_none_type_name(name))
                .map(|_| {
                    (
                        crate::rules::ares_warhead::HouseSelector::Victim
                            .read(section, "CreateUnit.Owner"),
                        section.read_ares_bool("CreateUnit.RemapAnim", false),
                    )
                })
        }),
        bouncer: section.read_bool("Bouncer", false),
        spawns: None,
        spawn_count: section.read_int("SpawnCount", 0).min(SPAWN_COUNT_LIMIT),
        running_frames: section.read_int("RunningFrames", 0),

        damage: section.read_double_bits("Damage", ANIM_DAMAGE_DEFAULT),
        warhead: None,
        damage_radius: section.read_int("DamageRadius", 0),
        elasticity: section.read_double_bits("Elasticity", ANIM_ELASTICITY_DEFAULT),
        min_z_vel: section.read_double_bits("MinZVel", ANIM_MIN_Z_VEL_DEFAULT),
        max_xy_vel: section.read_double_bits("MaxXYVel", ANIM_MAX_XY_VEL_DEFAULT),
        is_meteor: section.read_bool("IsMeteor", false),
        is_veins: section.read_bool("IsVeins", false),
        is_flaming_guy: section.read_bool("IsFlamingGuy", false),
        scorch: section.read_bool("Scorch", false),
        crater: section.read_bool("Crater", false),
        force_big_craters: section.read_bool("ForceBigCraters", false),
        sticky: section.read_bool("Sticky", false),
        psi_warning: section.read_bool("PsiWarning", false),
        double_thick: section.read_bool("DoubleThick", false),
        flamer: section.read_bool("Flamer", false),
        spawns_particle: None,
        num_particles: section.read_int("NumParticles", 0).min(NUM_PARTICLES_LIMIT),

        ares_spawns_particle_range: if ares_way {
            [
                section.read_ares_leptons("SpawnsParticle.RangeMinimum", 0),
                section.read_ares_leptons("SpawnsParticle.RangeMaximum", 0),
            ]
        } else {
            [0, 0]
        },
        ares_damage_delay: if ares_way {
            section.read_ares_int("Damage.Delay", 0)
        } else {
            0
        },
        ares_weapon: None,

        should_fog_remove: section.read_bool("ShouldFogRemove", true),
        should_use_cell_drawer: section.read_bool("ShouldUseCellDrawer", true),
        detail_level: section.read_int("DetailLevel", 0),
        next: None,
        bounce_anim: None,
        expire_anim: None,
        trailer_anim: None,
        trailer_seperation: section.read_int("TrailerSeperation", 0),

        random_loop_delay: section.is_present("RandomLoopDelay").then(|| {
            let [low, high] = section.read_minmax("RandomLoopDelay", [0, 0]);
            (low, high)
        }),
        random_rate_logic_frames: read_random_rate(section),
        y_draw_offset: section.read_int("YDrawOffset", 0),
        z_adjust: section.read_int("ZAdjust", 0),

        y_sort_adjust: section.read_int("YSortAdjust", 0),
        layer: AnimLayer::from_ini(section),
        flat: section.read_bool("Flat", false),
        tiled: section.read_bool("Tiled", false),
        translucency: section.read_int("Translucency", 0),
        translucency_detail_level: section.read_int("TranslucencyDetailLevel", 0),
        translucent: section.read_bool("Translucent", false),
        alt_palette: section.read_bool("AltPalette", false),

        use_normal_light: section.read_bool("UseNormalLight", false),
        shadow: section.read_bool("Shadow", false),
        ping_pong: section.read_bool("PingPong", false),
        reverse: section.read_bool("Reverse", false),
        start_sound: None,
        stop_sound: None,
        bounce_sound: None,
        expire_sound: None,
    }
}

pub(crate) const SPAWN_COUNT_LIMIT: i32 = 256;

pub(crate) const NUM_PARTICLES_LIMIT: i32 = 256;

const ANIM_DAMAGE_DEFAULT: NativeF64Bits = NativeF64Bits::POSITIVE_ZERO;
const ANIM_ELASTICITY_DEFAULT: NativeF64Bits = NativeF64Bits::from_bits(0x3fe9_9999_a000_0000);
const ANIM_MIN_Z_VEL_DEFAULT: NativeF64Bits = NativeF64Bits::from_bits(0x400c_0000_0000_0000);
const ANIM_MAX_XY_VEL_DEFAULT: NativeF64Bits = NativeF64Bits::from_bits(0x402e_0000_0000_0000);

fn read_random_rate(section: &IniSection) -> Option<(u16, u16)> {
    let [low, high] = section.read_minmax("RandomRate", [-1, -1]);
    let stored = |value: i32| match value {
        -1 => 0,
        value if value > 0 => 900 / value,
        _ => 0,
    };
    let high = stored(high).max(0);
    let low = stored(low).min(high);
    (high != 0).then_some((low as u16, high as u16))
}

pub const DEFAULT_ART_RATE_LOGIC_FRAMES: u16 = 1;

pub const SHP_TURRET_FACING_FRAMES: u16 = 32;

pub const DEFAULT_ART_RATE_MS: u16 = 67;

#[derive(Debug, Clone)]
pub struct ResolvedObjectArt<'a> {

    pub base_art_id: String,

    pub image_id: String,

    #[cfg(test)]
    pub metadata_section_id: String,

    pub entry: Option<&'a ArtEntry>,
}

#[derive(Debug, Clone)]
pub struct ArtRegistry {

    entries: LookupMap<String, ArtEntry>,

    entry_names: LookupMap<String, String>,

    jim_entries: LookupMap<String, ArtEntry>,
    jim_entry_names: LookupMap<String, String>,

    can_hide_things: HashMap<String, bool>,

    occupy_heights: HashMap<String, i32>,

    anim_runtime_configs: AnimConfigs,

    anim_type_images: HashMap<String, crate::rules::object_image::ObjectImageState>,

    anim_theater_flags: HashMap<String, (bool, bool)>,

    scheduler_anim_types: BTreeSet<String>,

    anim_types_affecting_play: LookupSet<String>,

    anim_folder_files: BTreeMap<String, AnimFolderFiles>,

    smudge_folder_files: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimConfigHandle(u32);

#[derive(Debug, Clone, Default)]
struct AnimFolderFiles {

    frames: BTreeSet<String>,

    height: BTreeSet<String>,
}

pub(crate) const fn smudge_frame_is_large(width: i32, height: i32) -> bool {
    0x3C < width && 0x32 < height
}

#[derive(Debug, Clone)]
struct AnimConfigs {
    configs: Vec<AnimTypeRuntimeConfig>,

    by_key: LookupMap<String, AnimConfigHandle>,

    serial: u64,
}

fn next_anim_configs_serial() -> u64 {
    static SERIALS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    SERIALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

impl Default for AnimConfigs {
    fn default() -> Self {
        Self {
            configs: Vec::new(),
            by_key: LookupMap::default(),
            serial: next_anim_configs_serial(),
        }
    }
}

impl AnimConfigs {
    fn handle(&self, key: &str) -> Option<AnimConfigHandle> {
        self.by_key.get(key).copied()
    }

    fn get(&self, key: &str) -> Option<&AnimTypeRuntimeConfig> {
        self.handle(key).map(|handle| self.by_handle(handle))
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut AnimTypeRuntimeConfig> {
        let handle = self.handle(key)?;
        Some(&mut self.configs[handle.0 as usize])
    }

    fn by_handle(&self, handle: AnimConfigHandle) -> &AnimTypeRuntimeConfig {
        &self.configs[handle.0 as usize]
    }

    fn insert(&mut self, key: String, config: AnimTypeRuntimeConfig) {
        if let Some(slot) = self.get_mut(&key) {
            *slot = config;
        } else {
            self.add(key, config);
        }
    }

    fn get_or_insert_with(
        &mut self,
        key: String,
        make: impl FnOnce() -> AnimTypeRuntimeConfig,
    ) -> &mut AnimTypeRuntimeConfig {
        let handle = match self.handle(&key) {
            Some(handle) => handle,
            None => self.add(key, make()),
        };
        &mut self.configs[handle.0 as usize]
    }

    fn add(&mut self, key: String, config: AnimTypeRuntimeConfig) -> AnimConfigHandle {

        let handle =
            AnimConfigHandle(u32::try_from(self.configs.len()).expect("fewer than 2^32 AnimTypes"));
        self.configs.push(config);
        self.by_key.insert(key, handle);
        self.serial = next_anim_configs_serial();
        handle
    }

    fn iter(&self) -> impl Iterator<Item = (&String, &AnimTypeRuntimeConfig)> {
        self.by_key
            .iter()
            .map(|(key, &handle)| (key, self.by_handle(handle)))
    }

    #[cfg(test)]
    fn values(&self) -> impl Iterator<Item = &AnimTypeRuntimeConfig> {
        self.configs.iter()
    }
}

fn unread_anim_type_config(name: &str) -> AnimTypeRuntimeConfig {
    let mut config = parse_anim_runtime_config(&IniSection::new(name.to_owned()));
    config.art_body_read = false;
    config.image = name.to_owned();
    config
}

fn resolve_loaded_bounds(
    raw_count: i32,
    shadow: bool,
    explicit_end: Option<i32>,
    explicit_loop_end: Option<i32>,
) -> (i32, i32) {

    let header_end = header_end(raw_count, shadow);

    let loaded_end = explicit_end.unwrap_or(header_end);
    let loaded_loop_end = explicit_loop_end.unwrap_or(header_end);
    (loaded_end, loaded_loop_end)
}

const fn header_end(raw_count: i32, shadow: bool) -> i32 {
    if shadow { raw_count / 2 } else { raw_count }
}

impl AnimTypeRuntimeConfig {

    pub fn loaded_end(&self, shp_frame_count: i32) -> i32 {
        if self.raw_shp_frame_count.is_some() {
            return self.end;
        }
        self.explicit_end
            .unwrap_or(header_end(shp_frame_count, self.shadow))
    }

    pub fn custom_palette(&self) -> Option<&str> {
        self.ares_custom_palette.as_deref()
    }

    fn affects_play(&self) -> bool {
        let damage = self.damage.bits() & !(1 << 63) != 0;
        #[cfg(feature = "phobos")]
        let creates_unit = self.phobos_create_unit.is_some();
        #[cfg(not(feature = "phobos"))]
        let creates_unit = false;
        !self.art_body_read
            || damage
            || self.ares_damage_delay != 0
            || self.ares_weapon.is_some()
            || self.warhead.is_some()
            || self.spawns.is_some()
            || self.spawns_particle.is_some()
            || self.make_infantry != -1
            || creates_unit
            || self.scorch
            || self.crater
            || self.bouncer
            || self.is_meteor
            || self.is_tiberium
            || self.is_animated_tiberium
            || self.tiberium_chain_reaction
            || self.tiberium_spawn_type.is_some()
            || self.is_veins
            || self.hide_if_no_ore
            || self.flamer
            || self.sticky
            || self.psi_warning
            || self.is_flaming_guy
            || self.random_rate_logic_frames.is_some()
            || self.random_loop_delay.is_some()
    }
}

const NEW_THEATER_PREFIXES: &[&str] = &["GA", "GT", "NA", "NT", "CA", "CT"];

const NEW_THEATER_GENERIC_LETTER: char = 'G';

pub(crate) fn read_infantry_discharge_frames(section: &IniSection, frames: &mut [i32; 4]) {
    frames[0] = section.read_int("FireUp", frames[0]);
    frames[1] = section.read_int("FireProne", frames[1]);
    frames[2] = section.read_int("SecondaryFire", frames[2]);
    frames[3] = section.read_int("SecondaryProne", frames[3]);
}

#[derive(Clone, Copy)]
struct AnimShpBind {
    art_body_read: bool,
    shadow: bool,
    explicit_end: Option<i32>,
    explicit_loop_end: Option<i32>,
}

impl ArtRegistry {

    pub fn from_ini(ini: &IniFile) -> Self {
        let mut entries: LookupMap<String, ArtEntry> = LookupMap::default();
        let mut entry_names: LookupMap<String, String> = LookupMap::default();
        let mut jim_entries: LookupMap<String, ArtEntry> = LookupMap::default();
        let mut jim_entry_names: LookupMap<String, String> = LookupMap::default();
        let mut can_hide_things: HashMap<String, bool> = HashMap::new();
        let mut occupy_heights: HashMap<String, i32> = HashMap::new();
        let mut anim_runtime_configs = AnimConfigs::default();
        let mut anim_theater_flags = HashMap::new();

        for section_name in ini.section_names() {
            let section = match ini.section(section_name) {
                Some(s) => s,
                None => continue,
            };

            let image: Option<String> = section.read_name("Image", 0x40).map(str::to_owned);
            let picture_size = read_picture_size(section_name, section);
            let picture = parse_picture_decl(section, picture_size);
            let model = parse_model_decl(section_name, section);
            let cameo: Option<String> = section.read_name("Cameo", 0x100).map(str::to_owned);
            let alt_cameo: Option<String> = section.read_name("AltCameo", 0x100).map(str::to_owned);
            let cameo_pcx = section.read_ares_pcx_filename("CameoPCX");
            let alt_cameo_pcx = section.read_ares_pcx_filename("AltCameoPCX");
            let cameo_picture = section.read_name("CameoPicture", 0x104).map(str::to_owned);
            let alt_cameo_picture = section
                .read_name("AltCameoPicture", 0x104)
                .map(str::to_owned);
            let cameo_palette = crate::rules::ares_switch::ares_read(|| {
                section.read_name("CameoPalette", 2048).map(str::to_owned)
            });
            let new_theater: bool = section.read_bool("NewTheater", false);
            let theater: bool = section.read_bool("Theater", false);
            let scorch: bool = section.read_bool("Scorch", false);
            let crater: bool = section.read_bool("Crater", false);
            let force_big_craters: bool = section.read_bool("ForceBigCraters", false);
            let voxel: bool = section.read_bool("Voxel", false);
            let turret_offset: i32 = section.read_int("TurretOffset", 0);
            let y_draw_offset: i32 = section.read_int("YDrawOffset", 0);
            let x_draw_offset: i32 = section.read_int("XDrawOffset", 0);
            let building_anims: Vec<BuildingAnimConfig> = parse_building_anims(section, ini);
            let foundation = section
                .is_present("Foundation")
                .then(|| crate::rules::foundation::read_foundation(section, 0));
            let bib_shape: Option<String> = section.read_name("BibShape", 0x40).map(str::to_owned);
            let palette: Option<String> = section
                .read_name("Palette", 0x20)
                .map(str::to_ascii_lowercase);
            let sequence: Option<String> = section.read_name("Sequence", 0x20).map(str::to_owned);

            let sequence_frames = |key: &str| {
                let seq_section = ini.section(sequence.as_deref()?)?;
                if !seq_section.is_present(key) {
                    return None;
                }
                let entry = crate::rules::infantry_sequence::read_sequence(
                    seq_section,
                    key,
                    crate::rules::infantry_sequence::InfantrySequenceEntry::default(),
                );
                u16::try_from(entry.frames_per_facing).ok()
            };
            let (deploy_frames, undeploy_frames, deployed_fire_frames) = (
                sequence_frames("Deploy"),
                sequence_frames("Undeploy"),
                sequence_frames("DeployedFire"),
            );
            let second_spawn_offset = Flh::from(section.read_coord3("SecondSpawnOffset", [0; 3]));

            let present_pair = |key: &str| {
                section.is_present(key).then(|| {
                    let [x, y] = section.read_minmax(key, [0, 0]);
                    (x, y)
                })
            };
            let primary_fire_pixel_offset = present_pair("PrimaryFirePixelOffset");
            let secondary_fire_pixel_offset = present_pair("SecondaryFirePixelOffset");
            let primary_fire_dual_offset = section.read_bool("PrimaryFireDualOffset", false);

            let is_anim_delayed_fire = section.read_bool("IsAnimDelayedFire", false);
            let delayed_fire_delay = section.read_int("DelayedFireDelay", 0);

            let present_frames = |key: &str| {
                section
                    .is_present(key)
                    .then(|| section.read_int(key, 0).max(0) as u16)
            };
            let walk_frames: Option<u16> = present_frames("WalkFrames");
            let firing_frames: Option<u16> = present_frames("FiringFrames");
            let standing_frames: Option<u16> = present_frames("StandingFrames");
            let shp_facings: u8 = section.read_int("Facings", 8).clamp(1, 32) as u8;
            let anim_runtime_config = parse_anim_runtime_config(section);

            let mut anim_image = crate::rules::object_image::ObjectImageState::new(&section.name);
            anim_image.read_ini(
                section,
                ini,
                crate::rules::object_image::ObjectImageKind::Animation,
                crate::rules::object_image::ImageTheater::Uninitialized,
            );
            anim_image.read_anim_theater_flags(section);
            let (anim_theater, anim_new_theater) = (anim_image.theater(), anim_image.new_theater());
            let extra_light: i32 = section.read_int("ExtraLight", 0);
            let queueing_cell = section.read_minmax("QueueingCell", [0, 0]);

            let offsets: [Option<[i32; 3]>; 8] =
                std::array::from_fn(|i| section.read_coord3_value(&format!("DockingOffset{i}")));
            let present = offsets
                .iter()
                .rposition(Option::is_some)
                .map_or(0, |last| last + 1);
            let pads: Vec<crate::rules::object_type::DockPad> = offsets[..present]
                .iter()
                .map(|offset| {
                    let [x, y, z] = offset.unwrap_or([0, 0, 0]);
                    crate::rules::object_type::DockPad {
                        lepton_offset: (x, y, z),
                    }
                })
                .collect();

            let damage_fire_offsets: Vec<DamageFireOffset> = {
                const UNSET: [i32; 2] = [0xFFFF, 0xFFFF];
                let mut offsets = Vec::with_capacity(8);
                for i in 0..8 {
                    let [x, y] = section.read_minmax(&format!("DamageFireOffset{i}"), UNSET);
                    if [x, y] == UNSET {
                        break;
                    }

                    let (world_dx, world_dy) =
                        PixelConversionBounds::isometric_pixel_to_leptons(x, y);
                    offsets.push(DamageFireOffset {
                        pixel_x: x,
                        pixel_y: y,
                        world_dx,
                        world_dy,
                    });
                }
                offsets
            };

            let height: i32 = section.read_int("Height", 2);
            let can_hide: bool = section.read_bool("CanHideThings", true);

            let occupy_height: i32 = section.read_int("OccupyHeight", height);

            let muzzle_flash_positions: Vec<(i32, i32)> = (0..10)
                .map(
                    |i| match section.read_minmax(&format!("MuzzleFlash{i}"), [0xFFFF, 0xFFFF]) {
                        [0xFFFF, 0xFFFF] => (0, 0),
                        [x, y] => (x, y),
                    },
                )
                .collect();
            let add_occupy = parse_numbered_cell_offsets(section, "AddOccupy");
            let remove_occupy = parse_numbered_cell_offsets(section, "RemoveOccupy");
            let [z_shape_x, z_shape_y] = section.read_minmax("ZShapePointMove", [0, 0]);
            let z_shape_point_move: (i32, i32) = (z_shape_x, z_shape_y);
            let normal_z_adjust: i32 = section.read_int("NormalZAdjust", 0);

            let section_key = section_name.to_uppercase();
            let jim_only = jim_only_section(section);
            if !jim_only {
                can_hide_things.insert(section_key.clone(), can_hide);
                occupy_heights.insert(section_key.clone(), occupy_height);
                anim_runtime_configs.insert(section_name.to_ascii_uppercase(), anim_runtime_config);
                anim_theater_flags.insert(section_key.clone(), (anim_theater, anim_new_theater));
            }
            let (entries, entry_names) = if jim_only {
                (&mut jim_entries, &mut jim_entry_names)
            } else {
                (&mut entries, &mut entry_names)
            };
            entry_names.insert(section_key, section_name.to_owned());
            entries.insert(
                section_name.to_owned(),
                ArtEntry {
                    image,
                    picture,
                    picture_size,
                    model,
                    cameo,
                    alt_cameo,
                    cameo_pcx,
                    alt_cameo_pcx,
                    cameo_picture,
                    alt_cameo_picture,
                    cameo_palette,
                    new_theater,
                    theater,
                    scorch,
                    crater,
                    force_big_craters,
                    frame_width: 30,
                    frame_height: 30,
                    voxel,
                    turret_offset,
                    y_draw_offset,
                    x_draw_offset,
                    building_anims,
                    building_anim_power: {
                        let mut records = [BuildingAnimPowerFlags::default(); 21];
                        read_building_anim_power(section, &mut records);
                        records
                    },
                    building_gate_stages: section.read_int("GateStages", 9),
                    building_body_ranges: ["AnimIdle", "AnimActive", "AnimAux1", "AnimAux2"]
                        .map(|key| read_building_body_range(section, key)),
                    buildup: Some(section.read_string("Buildup", "", 16))
                        .filter(|name| !name.is_empty()),
                    foundation,
                    bib_shape,
                    factory_door: FactoryDoorArt::read(section),
                    palette,
                    sequence,
                    second_spawn_offset,
                    primary_fire_pixel_offset,
                    secondary_fire_pixel_offset,
                    primary_fire_dual_offset,
                    is_anim_delayed_fire,
                    silo_damage: section.read_bool("SiloDamage", false),
                    delayed_fire_delay,
                    walk_frames,
                    firing_frames,
                    standing_frames,
                    shp_facings,
                    extra_light,
                    terrain_palette: section.read_bool("TerrainPalette", false),
                    use_buffer: section.read_bool("UseBuffer", false),
                    disable_voxel_cache: section.read_bool("DisableVoxelCache", false),
                    disable_shadow_cache: section.read_bool("DisableShadowCache", false),
                    can_be_hidden: section.read_bool("CanBeHidden", true),
                    queueing_cell,
                    pads,
                    damage_fire_offsets,
                    height,
                    muzzle_flash_positions,
                    add_occupy,
                    remove_occupy,
                    deploy_frames,
                    undeploy_frames,
                    deployed_fire_frames,
                    z_shape_point_move,
                    normal_z_adjust,
                    building_double_thick: section.read_bool("DoubleThick", false),
                },
            );
        }

        log::info!("ArtRegistry: {} entries loaded from art.ini", entries.len());
        let mut registry = ArtRegistry {
            entries,
            entry_names,
            jim_entries,
            jim_entry_names,
            can_hide_things,
            occupy_heights,
            anim_runtime_configs,
            anim_type_images: HashMap::new(),
            anim_theater_flags,
            scheduler_anim_types: BTreeSet::new(),
            anim_types_affecting_play: LookupSet::default(),
            anim_folder_files: BTreeMap::new(),
            smudge_folder_files: BTreeSet::new(),
        };
        registry.refresh_anim_types_affecting_play();
        registry
    }

    pub fn empty() -> Self {
        ArtRegistry {
            entries: LookupMap::default(),
            entry_names: LookupMap::default(),
            jim_entries: LookupMap::default(),
            jim_entry_names: LookupMap::default(),
            can_hide_things: HashMap::new(),
            occupy_heights: HashMap::new(),
            anim_runtime_configs: AnimConfigs::default(),
            anim_type_images: HashMap::new(),
            anim_theater_flags: HashMap::new(),
            scheduler_anim_types: BTreeSet::new(),
            anim_types_affecting_play: LookupSet::default(),
            anim_folder_files: BTreeMap::new(),
            smudge_folder_files: BTreeSet::new(),
        }
    }

    pub fn get(&self, image_id: &str) -> Option<&ArtEntry> {
        folded_entry_name(&self.entry_names, image_id).and_then(|name| self.entries.get(name))
    }

    pub fn picture_size(&self, section: &str) -> Option<[i32; 2]> {

        self.declared_entry(section)?.1.picture_size
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn read_foundation(&self, section: &str, current: u8) -> u8 {
        self.entries
            .get(section)
            .and_then(|entry| entry.foundation)
            .unwrap_or(current)
    }

    pub fn anim_runtime_config(&self, image_id: &str) -> Option<&AnimTypeRuntimeConfig> {
        with_ascii_uppercase(image_id, |key| self.anim_runtime_configs.get(key))
    }

    pub(crate) fn fold_anim_frame_bounds<'a>(
        &self,
        paced: impl IntoIterator<Item = &'a str>,
        state: &mut impl std::hash::Hasher,
    ) {
        use std::hash::Hash;
        let names = self.anims_read_for_play(paced);
        names.len().hash(state);
        for name in names {
            let bounds = self.anim_runtime_configs.get(&name).map(|config| {
                (
                    config.raw_shp_frame_count,
                    config.middle_frame,
                    config.end,
                    config.loop_end,
                )
            });
            (name, bounds).hash(state);
        }
    }

    fn anims_read_for_play<'a>(
        &self,
        paced: impl IntoIterator<Item = &'a str>,
    ) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = self.anim_types_affecting_play.iter().cloned().collect();
        names.extend(
            paced
                .into_iter()
                .filter(|name| !name.is_empty())
                .map(str::to_ascii_uppercase),
        );
        names
    }

    pub(crate) fn anim_folder_files<'a>(
        &self,
        paced: impl IntoIterator<Item = &'a str>,
        measured: Option<&str>,
    ) -> BTreeSet<&str> {
        let mut files: BTreeSet<&str> = self
            .anims_read_for_play(paced)
            .iter()
            .filter_map(|name| self.anim_folder_files.get(name))
            .flat_map(|files| &files.frames)
            .map(String::as_str)
            .collect();
        files.extend(
            measured
                .and_then(|name| self.anim_folder_files.get(&name.to_ascii_uppercase()))
                .into_iter()
                .flat_map(|files| &files.height)
                .map(String::as_str),
        );
        files.extend(self.smudge_folder_files.iter().map(String::as_str));
        files
    }

    pub(crate) fn fold_smudge_frame_classes(&self, state: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.iter_entries()
            .filter(|(_, entry)| (entry.scorch || entry.crater) && !entry.force_big_craters)
            .map(|(name, entry)| {
                (
                    name,
                    smudge_frame_is_large(
                        i32::from(entry.frame_width),
                        i32::from(entry.frame_height),
                    ),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
            .hash(state);
    }

    pub(crate) fn fold_smudge_anim_dims(&self, state: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.iter_entries()
            .filter(|(_, entry)| entry.scorch || entry.crater || entry.force_big_craters)
            .map(|(name, entry)| {
                (
                    name.to_string(),
                    (
                        entry.scorch,
                        entry.crater,
                        entry.force_big_craters,
                        entry.frame_width,
                        entry.frame_height,
                    ),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
            .hash(state);
    }

    pub fn anim_config_handle(&self, image_id: &str) -> Option<AnimConfigHandle> {
        with_ascii_uppercase(image_id, |key| self.anim_runtime_configs.handle(key))
    }

    #[inline]
    pub fn anim_config(&self, handle: AnimConfigHandle) -> &AnimTypeRuntimeConfig {
        self.anim_runtime_configs.by_handle(handle)
    }

    pub fn anim_configs_serial(&self) -> u64 {
        self.anim_runtime_configs.serial
    }

    pub fn anim_presentation_only(&self, image_id: &str) -> bool {
        with_ascii_uppercase(image_id, |key| {
            !self.anim_types_affecting_play.contains(key)
        })
    }

    fn refresh_anim_types_affecting_play(&mut self) {

        let mut parents: LookupMap<String, Vec<&str>> = LookupMap::default();
        let mut pending = Vec::new();
        for (key, config) in self.anim_runtime_configs.iter() {
            if config.affects_play() {
                pending.push(key.as_str());
            }
            for child in [
                &config.next,
                &config.trailer_anim,
                &config.expire_anim,
                &config.bounce_anim,
            ]
            .into_iter()
            .flatten()
            {
                parents
                    .entry(child.to_ascii_uppercase())
                    .or_default()
                    .push(key.as_str());
            }
        }
        let mut affecting: LookupSet<String> = pending.iter().map(|&key| key.to_owned()).collect();
        while let Some(key) = pending.pop() {
            for &parent in parents.get(key).into_iter().flatten() {
                if affecting.insert(parent.to_owned()) {
                    pending.push(parent);
                }
            }
        }
        self.anim_types_affecting_play = affecting;
    }

    pub fn apply_anim_type_read_states(&mut self, states: &[(String, bool)]) {

        let configs: Vec<_> = states
            .iter()
            .map(|(name, read)| {
                if *read {
                    self.anim_runtime_config(name).cloned()
                } else {
                    Some(unread_anim_type_config(name))
                }
            })
            .collect();
        let keys = anim_type_runtime_keys(states.iter().map(|(name, _)| name.as_str()));
        for (key, config) in keys.zip(configs) {
            if let Some(config) = config {
                self.anim_runtime_configs
                    .insert(key.to_ascii_uppercase(), config);
            }
        }
        self.refresh_anim_types_affecting_play();
    }

    pub(crate) fn apply_anim_type_image_states(
        &mut self,
        states: &[(String, crate::rules::object_image::ObjectImageState)],
    ) {
        self.anim_type_images.clear();
        let keys = anim_type_runtime_keys(states.iter().map(|(name, _)| name.as_str()));
        for (key, (_, image)) in keys.zip(states) {
            let key = key.to_ascii_uppercase();
            if let Some(config) = self.anim_runtime_configs.get_mut(&key) {
                config.image = image.image().to_owned();
            }
            self.anim_type_images.insert(key, image.clone());
        }
    }

    pub(crate) fn anim_image_loads(
        &self,
        name: &str,
    ) -> Option<&[crate::rules::object_image::ObjectImageLoad]> {
        self.anim_type_images
            .get(&name.to_ascii_uppercase())
            .map(|image| image.shp_loads())
    }

    pub(crate) fn apply_anim_type_references(
        &mut self,
        states: &[(String, crate::rules::native_processing::AnimTypeReferences)],
    ) {
        let keys = anim_type_runtime_keys(states.iter().map(|(name, _)| name.as_str()));
        for (key, (_, references)) in keys.zip(states) {
            if let Some(config) = self.anim_runtime_configs.get_mut(&key.to_ascii_uppercase()) {
                references.apply_to(config);
            }
        }
        self.refresh_anim_types_affecting_play();
    }

    pub fn scheduler_anim_types(&self) -> &BTreeSet<String> {
        &self.scheduler_anim_types
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_anim_sounds_for_test(
        &mut self,
        name: &str,
        start: Option<&str>,
        stop: Option<&str>,
    ) {
        let config = self
            .anim_runtime_configs
            .get_mut(&name.to_ascii_uppercase())
            .expect("test animation section must exist");
        config.start_sound = start.map(str::to_ascii_uppercase);
        config.stop_sound = stop.map(str::to_ascii_uppercase);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bind_anim_frame_count_for_test(&mut self, name: &str, raw_count: i32) {
        let key = name.to_ascii_uppercase();
        let config = self
            .anim_runtime_configs
            .get_mut(&key)
            .expect("test animation section must exist");
        let (loaded_end, loaded_loop_end) = resolve_loaded_bounds(
            raw_count,
            config.shadow,
            config.explicit_end,
            config.explicit_loop_end,
        );
        config.raw_shp_frame_count = Some(raw_count);
        config.middle_frame = Some(raw_count / 2);
        config.end = loaded_end;
        config.loop_end = loaded_loop_end;
        self.scheduler_anim_types.insert(key);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn bind_anim_shp_height_for_test(&mut self, name: &str, raw_height: i32) {
        self.anim_runtime_configs
            .get_mut(&name.to_ascii_uppercase())
            .expect("test animation section must exist")
            .raw_shp_height = Some(raw_height);
    }

    pub fn bind_anim_class_assets(
        &mut self,
        roots: &[String],
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) -> usize {
        let mut skipped = 0;
        let mut pending: VecDeque<String> = roots
            .iter()
            .map(|root| root.to_ascii_uppercase())
            .filter(|name| !name.is_empty())
            .collect();
        let mut visited = BTreeSet::new();
        while let Some(name) = pending.pop_front() {
            if !visited.insert(name.clone()) || self.scheduler_anim_types.contains(&name) {
                continue;
            }
            let Some(config) = self.anim_runtime_configs.get(&name) else {
                skipped += 1;
                log::warn!("AnimClass animation [{name}] has no AnimType and will draw nothing");
                continue;
            };
            let bounds = AnimShpBind {
                art_body_read: config.art_body_read,
                shadow: config.shadow,
                explicit_end: config.explicit_end,
                explicit_loop_end: config.explicit_loop_end,
            };
            let links = [
                config.next.clone(),
                config.trailer_anim.clone(),
                config.bounce_anim.clone(),
                config.expire_anim.clone(),
                config.spawns.clone(),
            ];
            self.bind_one_anim_asset(&name, bounds, asset_manager, theater_ext, theater_name);
            pending.extend(links.into_iter().flatten());
            self.scheduler_anim_types.insert(name);
        }
        skipped
    }

    fn bind_one_anim_asset(
        &mut self,
        name: &str,
        bounds: AnimShpBind,
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) {
        let image_id = self.resolve_anim_image_id(name);
        let candidates = effect_shp_candidates(
            crate::rules::art_data::EffectImageKind::Animation,
            Some(self),
            name,
            &image_id,
            theater_ext,
            theater_name,
        );

        if let Some(decl) = self
            .declared_entry(name)
            .and_then(|(_, entry)| entry.picture.clone())
        {
            self.bind_one_anim_picture(
                name,
                bounds,
                &decl,
                &candidates,
                asset_manager,
                theater_name,
            );
            return;
        }
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let word = |bytes: &[u8], offset: usize| {
            bytes
                .get(offset..offset + 2)
                .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]))
        };
        let mut folder_files = AnimFolderFiles::default();
        let data = candidates.iter().find_map(|candidate| {
            let (bytes, file) = folder.read(candidate)?;
            if let Some(file) = file {
                let shipped = folder.shipped(candidate);
                if shipped.map(|shipped| word(shipped, 6)) != Some(word(bytes, 6)) {
                    folder_files.frames.insert(file.clone());
                }
                if shipped.map(|shipped| word(shipped, 4)) != Some(word(bytes, 4)) {
                    folder_files.height.insert(file);
                }
            }
            Some(bytes)
        });
        if !bounds.art_body_read && data.is_none() {

            self.anim_folder_files.remove(name);
            return;
        }
        let header_word = |data: Option<&[u8]>, offset: usize| {
            data.and_then(|data| data.get(offset..offset + 2))
                .map(|bytes| i32::from(i16::from_le_bytes([bytes[0], bytes[1]])))
                .unwrap_or(0)
        };
        let raw_count = header_word(data, 6);
        if !bounds.art_body_read {

            let bound = self.anim_runtime_configs.get_mut(name).unwrap();
            bound.raw_shp_frame_count = Some(raw_count);
            bound.raw_shp_height = Some(header_word(data, 4));
            bound.middle_frame = Some(0);
            self.note_anim_folder_files(name, folder_files);
            return;
        }

        let bounds_data = match self
            .anim_type_images
            .get(name)
            .and_then(|image| image.anim_bounds_loads())
        {
            Some(loads) => loads
                .iter()
                .flat_map(|load| load.shp_names(theater_ext, theater_name))
                .find_map(|candidate| {
                    folder.read_noting(&candidate, |bytes| word(bytes, 6), &mut folder_files.frames)
                }),
            None => data,
        };
        let bounds_count = header_word(bounds_data, 6);
        let (mut loaded_end, mut loaded_loop_end) = if bounds_data.is_some() {
            resolve_loaded_bounds(
                bounds_count,
                bounds.shadow,
                bounds.explicit_end,
                bounds.explicit_loop_end,
            )
        } else {

            (
                bounds.explicit_end.unwrap_or(0),
                bounds.explicit_loop_end.unwrap_or(0),
            )
        };
        let mut middle = bounds_count / 2;
        if let Some(loads) = self
            .anim_type_images
            .get(name)
            .and_then(|image| image.anim_theater_bounds_loads())
            && let Some(post_data) = loads
                .iter()
                .flat_map(|load| load.shp_names(theater_ext, theater_name))
                .find_map(|candidate| {
                    folder.read_noting(&candidate, |bytes| word(bytes, 6), &mut folder_files.frames)
                })
        {

            let post_count = header_word(Some(post_data), 6);
            let (post_end, _) = resolve_loaded_bounds(post_count, bounds.shadow, None, None);
            if loaded_end == 0 {
                loaded_end = post_end;
            }
            if loaded_loop_end == 0 {
                loaded_loop_end = loaded_end;
            }
            middle = post_count / 2;
        }
        let bound = self.anim_runtime_configs.get_mut(name).unwrap();
        bound.raw_shp_frame_count = Some(raw_count);
        bound.raw_shp_height = Some(header_word(data, 4));
        bound.middle_frame = Some(middle);
        bound.end = loaded_end;
        bound.loop_end = loaded_loop_end;
        self.note_anim_folder_files(name, folder_files);
    }

    fn note_anim_folder_files(&mut self, name: &str, folder_files: AnimFolderFiles) {
        if folder_files.frames.is_empty() && folder_files.height.is_empty() {
            self.anim_folder_files.remove(name);
        } else {
            self.anim_folder_files.insert(name.to_owned(), folder_files);
        }
    }

    fn bind_one_anim_picture(
        &mut self,
        name: &str,
        bounds: AnimShpBind,
        decl: &PictureDecl,
        candidates: &[String],
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_name: &str,
    ) {
        let section = self
            .declared_entry(name)
            .map_or_else(|| name.to_owned(), |(section, _)| section.clone());
        let header = self.picture_header(&section, decl, asset_manager, theater_name);
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let file = header.as_ref().map_or(&decl.file, |header| &header.file);

        fn word(bytes: &[u8], offset: usize) -> Option<i32> {
            bytes
                .get(offset..offset + 2)
                .map(|word| i32::from(i16::from_le_bytes([word[0], word[1]])))
        }
        let mut folder_files = AnimFolderFiles::default();
        folder.note_stand_in(
            file,
            header.as_ref().map(|header| header.frames),
            candidates,
            |bytes| word(bytes, 6),
            &mut folder_files.frames,
        );
        folder.note_stand_in(
            file,
            header.as_ref().map(|header| header.size[1]),
            candidates,
            |bytes| word(bytes, 4),
            &mut folder_files.height,
        );
        self.note_anim_folder_files(name, folder_files);
        let raw_count = header.as_ref().map_or(0, |header| header.frames);
        if !bounds.art_body_read {
            if header.is_none() {
                return;
            }
            let bound = self.anim_runtime_configs.get_mut(name).unwrap();
            bound.raw_shp_frame_count = Some(raw_count);
            bound.raw_shp_height = Some(header.as_ref().map_or(0, |header| header.size[1]));
            bound.middle_frame = Some(0);
            return;
        }
        let (loaded_end, loaded_loop_end) = if header.is_some() {
            resolve_loaded_bounds(
                raw_count,
                bounds.shadow,
                bounds.explicit_end,
                bounds.explicit_loop_end,
            )
        } else {
            (
                bounds.explicit_end.unwrap_or(0),
                bounds.explicit_loop_end.unwrap_or(0),
            )
        };
        let bound = self.anim_runtime_configs.get_mut(name).unwrap();
        bound.raw_shp_frame_count = Some(raw_count);
        bound.raw_shp_height = Some(header.as_ref().map_or(0, |header| header.size[1]));
        bound.middle_frame = Some(raw_count / 2);
        bound.end = loaded_end;
        bound.loop_end = loaded_loop_end;
    }

    pub fn declares_any_picture(&self) -> bool {
        self.entries
            .values()
            .chain(self.jim_entries.values())
            .any(|entry| entry.picture.is_some())
    }

    fn declared_entry(&self, image_id: &str) -> Option<(&String, &ArtEntry)> {
        folded_entry_name(&self.entry_names, image_id)
            .and_then(|name| self.entries.get_key_value(name))
            .or_else(|| {
                folded_entry_name(&self.jim_entry_names, image_id)
                    .and_then(|name| self.jim_entries.get_key_value(name))
            })
    }

    pub fn declares_picture(&self, section: &str) -> bool {
        self.declared_entry(section)
            .is_some_and(|(_, entry)| entry.picture.is_some())
    }

    pub fn resolve_declared_picture(
        &self,
        type_id: &str,
        rules_image: &str,
    ) -> Option<(&str, &PictureDecl)> {
        let image = rules_image.trim();
        let base = if image.is_empty() { type_id } else { image };
        let (section, entry) = [base, type_id]
            .into_iter()
            .find_map(|id| self.declared_entry(id))?;
        Some((section.as_str(), entry.picture.as_ref()?))
    }

    pub fn adopt_game_folder_pictures(
        &mut self,
        game_folder_art: &IniFile,
        theater_ext: &str,
        theater_name: &str,
        mut found: impl FnMut(&str) -> bool,
    ) -> Vec<String> {
        let folder = Self::from_ini(game_folder_art);
        let mut adopted = Vec::new();
        for (section, folder_entry) in folder.entries.iter().chain(folder.jim_entries.iter()) {
            let Some(picture) = &folder_entry.picture else {
                continue;
            };
            let own = folded_entry_name(&self.entry_names, section)
                .map(|name| (name.clone(), false))
                .or_else(|| {
                    folded_entry_name(&self.jim_entry_names, section)
                        .map(|name| (name.clone(), true))
                });
            let names = match &own {
                Some((name, jim)) => {
                    let entry = if *jim {
                        &self.jim_entries[name]
                    } else {
                        &self.entries[name]
                    };
                    if entry.picture.is_some() {
                        continue;
                    }
                    Self::shp_load_names(name, entry, theater_ext, theater_name)
                }
                None => Self::shp_load_names(section, folder_entry, theater_ext, theater_name),
            };
            if names.iter().any(|name| found(name))
                || folder
                    .find_picture(section, picture, theater_name, |file| {
                        found(file).then_some(())
                    })
                    .is_none()
            {
                continue;
            }
            match own {
                Some((name, jim)) => {
                    let entries = if jim {
                        &mut self.jim_entries
                    } else {
                        &mut self.entries
                    };
                    let entry = entries.get_mut(&name).expect("entry named above");
                    entry.picture = Some(picture.clone());
                    entry.picture_size = entry.picture_size.or(picture.size);
                    adopted.push(name);
                }
                None => {

                    let mut entry = folder_entry.clone();
                    entry.model = None;
                    entry.cameo_picture = None;
                    entry.alt_cameo_picture = None;
                    self.jim_entry_names
                        .insert(section.to_uppercase(), section.clone());
                    self.jim_entries.insert(section.clone(), entry);
                    adopted.push(section.clone());
                }
            }
        }
        adopted.sort_unstable();
        adopted
    }

    fn shp_load_names(
        section: &str,
        entry: &ArtEntry,
        theater_ext: &str,
        theater_name: &str,
    ) -> Vec<String> {
        crate::rules::object_image::ObjectImageLoad {
            image: entry.image.clone().unwrap_or_else(|| section.to_owned()),
            theater: entry.theater,
            new_theater: entry.new_theater,
            generic_retry: true,
        }
        .shp_names(theater_ext, theater_name)
    }

    pub fn declares_model(&self, section: &str) -> bool {
        self.declared_entry(section)
            .is_some_and(|(_, entry)| entry.model.is_some())
    }

    pub fn resolve_declared_model(&self, type_id: &str, image: &str) -> Option<(&str, &ModelDecl)> {
        let image = image.trim();
        let base = if image.is_empty() { type_id } else { image };
        let (section, entry) = [base, type_id]
            .into_iter()
            .find_map(|id| self.declared_entry(id))?;
        Some((section.as_str(), entry.model.as_ref()?))
    }

    pub fn picture_candidates(
        &self,
        section: &str,
        decl: &PictureDecl,
        theater_name: &str,
    ) -> Vec<String> {
        let entry = self.get(section);
        let (stem, extension) = decl
            .file
            .rsplit_once('.')
            .map_or((decl.file.as_str(), None), |(stem, ext)| (stem, Some(ext)));
        if entry.is_some_and(|entry| entry.theater && !entry.new_theater) {
            let theater = crate::rules::theater::theater_extension(theater_name);
            return theater
                .map(|theater| match extension {
                    Some(extension) => format!("{stem}.{theater}.{extension}"),
                    None => format!("{stem}.{theater}"),
                })
                .into_iter()
                .chain([decl.file.clone()])
                .collect();
        }
        if !entry.is_some_and(|entry| entry.new_theater) {
            return vec![decl.file.clone()];
        }
        theater_shp_names(&stem.to_ascii_uppercase(), theater_name)
            .into_iter()
            .map(|name| match extension {
                Some(extension) => format!("{name}.{extension}"),
                None => name,
            })
            .collect()
    }

    pub fn find_picture<T>(
        &self,
        section: &str,
        decl: &PictureDecl,
        theater_name: &str,
        mut lookup: impl FnMut(&str) -> Option<T>,
    ) -> Option<(String, T)> {
        self.picture_candidates(section, decl, theater_name)
            .into_iter()
            .find_map(|file| {
                let (found, value) = crate::assets::picture_file::find_picture(&file, &mut lookup)?;

                let twin = match found {
                    std::borrow::Cow::Borrowed(_) => None,
                    std::borrow::Cow::Owned(twin) => Some(twin),
                };
                Some((twin.unwrap_or(file), value))
            })
    }

    pub fn picture_header(
        &self,
        section: &str,
        decl: &PictureDecl,
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_name: &str,
    ) -> Option<PictureFacts> {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let Some((file, bytes)) = self.find_picture(section, decl, theater_name, |file| {
            asset_manager.get_ref(file)
        }) else {
            log::warn!("[{section}] {} is not found; it has no frames", decl.file);
            crate::rules::art_problems::report(
                section,
                &format!("Picture={}", decl.file),
                "the file is not found",
                "it draws nothing",
            );
            return None;
        };

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let Some((file, shared)) = self.find_picture(section, decl, theater_name, |file| {
            asset_manager.get_shared(file)
        }) else {
            log::warn!("[{section}] {} is not found; it has no frames", decl.file);
            crate::rules::art_problems::report(
                section,
                &format!("Picture={}", decl.file),
                "the file is not found",
                "it draws nothing",
            );
            return None;
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let bytes: &[u8] = &shared;
        let header = match crate::assets::picture_file::PictureHeader::read(bytes) {
            Ok(header) => header,
            Err(error) => {
                log::warn!("[{section}] {file} cannot be read ({error}); it has no frames");
                crate::rules::art_problems::report(
                    section,
                    &format!("Picture={}", decl.file),
                    &format!("{file} cannot be read ({error})"),
                    "it draws nothing",
                );
                return None;
            }
        };
        let word = |value: u32| {
            i32::try_from(value)
                .unwrap_or(i32::MAX)
                .min(i32::from(i16::MAX))
        };
        if header.frames > i16::MAX as u32 {
            log::warn!(
                "[{section}] {file} has {} frames; the first {} are used",
                header.frames,
                i16::MAX
            );
            crate::rules::art_problems::report(
                section,
                &format!("Picture={}", decl.file),
                &format!("{file} has {} frames", header.frames),
                &format!("the first {} are used", i16::MAX),
            );
        }
        Some(PictureFacts {
            file,
            frames: word(header.frames),
            size: decl
                .size
                .unwrap_or([word(header.width), word(header.height)]),
        })
    }

    pub fn bind_scheduler_anim_assets(
        &mut self,
        roots: &[String],
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) {
        let mut pending: VecDeque<String> = roots
            .iter()
            .map(|name| name.to_ascii_uppercase())
            .filter(|name| !name.is_empty())
            .collect();
        let mut resolved = BTreeSet::new();
        let mut gained_config = false;

        while let Some(name) = pending.pop_front() {
            if !resolved.insert(name.clone()) {
                continue;
            }
            let (bounds, links) = {
                let config = self.anim_runtime_configs.get_or_insert_with(name.clone(), || {
                    gained_config = true;
                    unread_anim_type_config(&name)
                });
                (
                    AnimShpBind {
                        art_body_read: config.art_body_read,
                        shadow: config.shadow,
                        explicit_end: config.explicit_end,
                        explicit_loop_end: config.explicit_loop_end,
                    },
                    [
                        config.next.clone(),
                        config.trailer_anim.clone(),
                        config.bounce_anim.clone(),
                        config.expire_anim.clone(),
                        config.spawns.clone(),
                    ],
                )
            };
            self.bind_one_anim_asset(&name, bounds, asset_manager, theater_ext, theater_name);
            pending.extend(links.into_iter().flatten());
        }

        self.scheduler_anim_types = resolved;

        if gained_config {
            self.refresh_anim_types_affecting_play();
        }
    }

    pub fn can_hide_things(&self, type_id: &str) -> bool {
        self.can_hide_things
            .get(&type_id.to_uppercase())
            .copied()
            .unwrap_or(true)
    }

    pub fn use_buffer(&self, type_id: &str) -> bool {
        self.exact_entry(type_id)
            .is_some_and(|entry| entry.use_buffer)
    }

    pub fn disable_voxel_cache(&self, type_id: &str) -> bool {
        self.exact_entry(type_id)
            .is_some_and(|entry| entry.disable_voxel_cache)
    }

    pub fn disable_shadow_cache(&self, type_id: &str) -> bool {
        self.exact_entry(type_id)
            .is_some_and(|entry| entry.disable_shadow_cache)
    }

    pub fn exact_entry(&self, type_id: &str) -> Option<&ArtEntry> {
        self.entries.get(type_id)
    }

    pub fn can_be_hidden(&self, type_id: &str) -> bool {
        self.entries
            .get(type_id)
            .is_none_or(|entry| entry.can_be_hidden)
    }

    pub fn techno_palette(&self, image: &str) -> Option<&str> {
        self.entries
            .get(image)
            .and_then(|entry| entry.palette.as_deref())
    }

    pub fn occupy_height(&self, image_id: &str) -> i32 {
        self.occupy_heights
            .get(&image_id.to_uppercase())
            .copied()
            .unwrap_or(2)
    }

    pub fn building_hidden_occupancy_profile(
        &self,
        type_id: &str,
        image_id: &str,
    ) -> BuildingHiddenOccupancyProfile {
        let image_entry = self.get(image_id);
        BuildingHiddenOccupancyProfile {
            can_hide_things: self.can_hide_things(type_id),
            occupy_height: self.occupy_height(image_id),
            add_occupy: image_entry
                .map(|entry| entry.add_occupy)
                .unwrap_or([None; HIDDEN_OCCUPY_SLOT_COUNT]),
            remove_occupy: image_entry
                .map(|entry| entry.remove_occupy)
                .unwrap_or([None; HIDDEN_OCCUPY_SLOT_COUNT]),
        }
    }

    pub fn len(&self) -> usize {
        self.entry_names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn draw_offsets(&self, type_id: &str) -> (i32, i32) {
        self.get(type_id)
            .map(|e| (e.x_draw_offset, e.y_draw_offset))
            .unwrap_or((0, 0))
    }

    pub fn resolve_object_art<'a>(
        &'a self,
        type_id: &str,
        rules_image: &str,
    ) -> ResolvedObjectArt<'a> {
        let type_upper: String = type_id.to_uppercase();
        let base_art_id: String = normalize_id(rules_image).unwrap_or_else(|| type_upper.clone());
        let image_id: String = self
            .get(&base_art_id)
            .and_then(|entry| normalize_id(entry.image.as_deref().unwrap_or_default()))
            .unwrap_or_else(|| base_art_id.clone());

        let metadata_section_id: String = if self.get(&base_art_id).is_some() {
            base_art_id.clone()
        } else if self.get(&type_upper).is_some() {
            type_upper.clone()
        } else {
            image_id.clone()
        };
        let entry: Option<&ArtEntry> = self.get(&metadata_section_id);

        ResolvedObjectArt {
            base_art_id,
            image_id,
            #[cfg(test)]
            metadata_section_id,
            entry,
        }
    }

    pub fn resolve_metadata_entry<'a>(
        &'a self,
        type_id: &str,
        rules_image: &str,
    ) -> Option<&'a ArtEntry> {

        let image = rules_image.trim();
        if !(type_id.is_ascii() && image.is_ascii()) {
            return self.resolve_object_art(type_id, rules_image).entry;
        }
        let base = if image.is_empty() { type_id } else { image };
        self.get(base).or_else(|| self.get(type_id))
    }

    pub fn resolve_effective_image_id(&self, type_id: &str, rules_image: &str) -> String {
        self.resolve_object_art(type_id, rules_image).image_id
    }

    pub fn resolve_anim_image_id(&self, anim_type: &str) -> String {
        self.anim_runtime_config(anim_type)
            .map(|config| config.image.as_str())
            .filter(|image| !image.is_empty())
            .unwrap_or(anim_type)
            .to_ascii_uppercase()
    }

    pub fn resolve_declared_cameo_id(&self, type_id: &str, rules_image: &str) -> Option<String> {
        let resolved: ResolvedObjectArt<'_> = self.resolve_object_art(type_id, rules_image);
        let type_upper: String = type_id.to_uppercase();

        for key in [resolved.base_art_id.as_str(), type_upper.as_str()] {
            if let Some(cameo) = self
                .get(key)
                .and_then(|entry| normalize_id(entry.cameo.as_deref().unwrap_or_default()))
            {
                return Some(cameo);
            }
        }

        None
    }

    pub fn resolve_declared_alt_cameo_id(
        &self,
        type_id: &str,
        rules_image: &str,
    ) -> Option<String> {
        let resolved: ResolvedObjectArt<'_> = self.resolve_object_art(type_id, rules_image);
        self.get(&resolved.base_art_id)
            .and_then(|entry| normalize_id(entry.alt_cameo.as_deref().unwrap_or_default()))
    }

    pub fn resolve_declared_cameo_pictures(
        &self,
        type_id: &str,
        rules_image: &str,
    ) -> [Option<&str>; 2] {
        let resolved = self.resolve_object_art(type_id, rules_image);
        let entry = self
            .declared_entry(&resolved.base_art_id)
            .map(|(_, entry)| entry);
        [
            entry.and_then(|entry| entry.cameo_picture.as_deref()),
            entry.and_then(|entry| entry.alt_cameo_picture.as_deref()),
        ]
    }

    pub fn resolve_declared_pcx_cameos(
        &self,
        type_id: &str,
        rules_image: &str,
    ) -> [Option<&str>; 2] {
        let resolved = self.resolve_object_art(type_id, rules_image);
        let entry = self.get(&resolved.base_art_id);
        [
            entry.and_then(|entry| entry.cameo_pcx.as_deref()),
            entry.and_then(|entry| entry.alt_cameo_pcx.as_deref()),
        ]
    }

    pub fn resolve_declared_cameo_palette(&self, type_id: &str, rules_image: &str) -> Option<&str> {
        let resolved = self.resolve_object_art(type_id, rules_image);
        self.get(&resolved.base_art_id)
            .and_then(|entry| entry.cameo_palette.as_deref())
    }

    pub fn resolve_declared_palette_id(&self, type_id: &str, rules_image: &str) -> Option<String> {
        let resolved: ResolvedObjectArt<'_> = self.resolve_object_art(type_id, rules_image);
        let type_upper: String = type_id.to_uppercase();

        for key in [type_upper.as_str(), resolved.image_id.as_str()] {
            if let Some(entry) = self.get(key)
                && let Some(ref pal) = entry.palette
            {
                return Some(pal.clone());
            }
        }

        None
    }

    fn should_use_new_theater(&self, upper_image: &str) -> bool {
        if has_hardcoded_new_theater_prefix(upper_image) {
            return true;
        }
        self.get(upper_image)
            .map(|e| e.new_theater)
            .unwrap_or(false)
    }

    pub fn iter_entries(&self) -> impl Iterator<Item = (&str, &ArtEntry)> {
        self.entry_names
            .iter()
            .map(|(key, name)| (key.as_str(), &self.entries[name]))
    }

    pub fn building_anim_roots(&self) -> Vec<String> {
        let mut roots = BTreeSet::new();
        for (_, entry) in self.iter_entries() {
            for config in &entry.building_anims {
                for name in [
                    Some(config.anim_type.as_str()),
                    config
                        .damaged_variant
                        .as_ref()
                        .map(|v| v.anim_type.as_str()),
                    config
                        .garrisoned_variant
                        .as_ref()
                        .map(|v| v.anim_type.as_str()),
                ]
                .into_iter()
                .flatten()
                .filter(|name| !name.is_empty())
                {
                    roots.insert(name.to_ascii_uppercase());
                }
            }
        }
        roots.into_iter().collect()
    }

    pub fn building_power_up_config(
        &self,
        slot: u8,
        record: &crate::rules::building_upgrade::BuildingPowerUpArt,
    ) -> BuildingAnimConfig {
        let empty = IniFile::empty();
        power_up_config(slot, record, |name| {
            parse_building_anim_variant(name.to_owned(), &empty)
        })
    }

    pub fn get_mut(&mut self, image_id: &str) -> Option<&mut ArtEntry> {
        let name = folded_entry_name(&self.entry_names, image_id)?;
        self.entries.get_mut(name)
    }

    pub fn populate_anim_frame_dims(
        &mut self,
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) -> (u32, u32) {

        let pending: Vec<(String, String, bool)> = self
            .iter_entries()
            .filter(|(_name, entry)| entry.crater || entry.scorch || entry.force_big_craters)
            .map(|(name, entry)| {
                let image_id: String = self.resolve_anim_image_id(name);

                let sized = (entry.scorch || entry.crater) && !entry.force_big_craters;
                (name.to_string(), image_id, sized)
            })
            .collect();

        let mut populated: u32 = 0;
        let mut fallback: u32 = 0;
        let mut folder_files = BTreeSet::new();
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let middle_frame_is_large = |bytes: &[u8]| {
            let shp = crate::assets::shp_file::ShpFile::from_bytes(bytes).ok()?;
            let frame = shp.frames.get(shp.frames.len() / 2)?;
            Some(smudge_frame_is_large(
                i32::from(frame.frame_width),
                i32::from(frame.frame_height),
            ))
        };
        for (name, image_id, sized) in pending {
            let candidates: Vec<String> = effect_shp_candidates(
                crate::rules::art_data::EffectImageKind::Animation,
                Some(self),
                &name,
                &image_id,
                theater_ext,
                theater_name,
            );

            if let Some(decl) = self.get(&name).and_then(|entry| entry.picture.clone()) {
                let facts = self.picture_header(&name, &decl, asset_manager, theater_name);
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                let size = facts.as_ref().and_then(|facts| {
                    crate::assets::picture_file::drawn_size(
                        asset_manager.get_ref(&facts.file)?,
                        usize::try_from(facts.frames / 2).ok()?,
                        facts.size,
                    )
                });

                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                let size = facts.as_ref().and_then(|facts| {
                    crate::assets::picture_file::drawn_size(
                        &asset_manager.get_shared(&facts.file)?,
                        usize::try_from(facts.frames / 2).ok()?,
                        facts.size,
                    )
                });
                if sized {
                    folder.note_stand_in(
                        facts.as_ref().map_or(&decl.file, |facts| &facts.file),
                        size.map(|[width, height]| smudge_frame_is_large(width, height)),
                        &candidates,
                        middle_frame_is_large,
                        &mut folder_files,
                    );
                }
                match size {
                    Some([width, height]) => {
                        let entry = self.get_mut(&name).unwrap();
                        let side = |value: i32| u16::try_from(value).unwrap_or(u16::MAX);
                        entry.frame_width = side(width);
                        entry.frame_height = side(height);
                        populated += 1;
                    }
                    None => fallback += 1,
                }
                continue;
            }
            let shp_bytes: Option<&[u8]> = candidates.iter().find_map(|c| {
                if sized {
                    folder.read_noting(c, middle_frame_is_large, &mut folder_files)
                } else {
                    asset_manager.get_ref(c)
                }
            });
            let Some(data) = shp_bytes else {
                fallback += 1;
                continue;
            };
            let Ok(shp) = crate::assets::shp_file::ShpFile::from_bytes(data) else {
                fallback += 1;
                continue;
            };
            let Some(frame) = shp.frames.get(shp.frames.len() / 2) else {
                fallback += 1;
                continue;
            };
            let fw = frame.frame_width;
            let fh = frame.frame_height;
            if let Some(entry) = self.get_mut(&name) {
                entry.frame_width = fw;
                entry.frame_height = fh;
                populated += 1;
            } else {
                fallback += 1;
            }
        }
        self.smudge_folder_files = folder_files;
        (populated, fallback)
    }
}

pub fn object_shp_candidates(
    art: Option<&ArtRegistry>,
    image_id: &str,
    theater_ext: &str,
    theater_name: &str,
) -> Vec<String> {
    let upper: String = image_id.to_uppercase();
    let mut candidates: Vec<String> = Vec::with_capacity(6);
    let use_new_theater: bool = art
        .map(|registry| registry.should_use_new_theater(&upper))
        .unwrap_or_else(|| has_hardcoded_new_theater_prefix(&upper));

    if use_new_theater {
        let subbed: String = apply_theater_letter(&upper, theater_name);
        push_shp_pair(&mut candidates, &subbed, theater_ext);

        let generic: String = apply_generic_letter(&upper);
        if generic != subbed && generic != upper {
            push_shp_pair(&mut candidates, &generic, theater_ext);
        }
    }

    push_shp_pair(&mut candidates, &upper, theater_ext);
    candidates
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EffectImageKind {
    Animation,
    Particle,
}

pub fn effect_shp_candidates(
    kind: EffectImageKind,
    art: Option<&ArtRegistry>,
    anim_type: &str,
    image_id: &str,
    theater_ext: &str,
    theater_name: &str,
) -> Vec<String> {
    if kind == EffectImageKind::Animation
        && let Some(registry) = art
    {
        if let Some(loads) = registry.anim_image_loads(anim_type) {
            return loads
                .iter()
                .flat_map(|load| load.shp_names(theater_ext, theater_name))
                .collect();
        }
        if registry
            .anim_runtime_config(anim_type)
            .is_some_and(|config| !config.art_body_read)
        {
            return Vec::new();
        }
    }

    let upper_anim: String = anim_type.to_uppercase();
    let upper_image: String = image_id.to_uppercase();
    let (uses_theater, uses_new_theater) = art
        .and_then(|registry| registry.anim_theater_flags.get(&upper_anim))
        .copied()
        .unwrap_or_default();
    let mut candidates: Vec<String> = Vec::with_capacity(6);

    if !uses_theater {
        let [substituted, generic] = theater_shp_names(&upper_image, theater_name);
        let first: String = if uses_new_theater {
            substituted
        } else {
            upper_image.clone()
        };
        push_candidate(&mut candidates, format!("{}.SHP", first));
        push_candidate(&mut candidates, format!("{}.SHP", generic));
        if uses_new_theater {
            push_candidate(
                &mut candidates,
                format!("{}.{}", first, theater_ext.to_ascii_uppercase()),
            );
        }
    }

    if uses_theater {
        push_candidate(
            &mut candidates,
            format!("{}.{}", upper_image, theater_ext.to_ascii_uppercase()),
        );
    }
    push_candidate(&mut candidates, format!("{}.SHP", upper_image));
    if !uses_theater {
        push_candidate(
            &mut candidates,
            format!("{}.{}", upper_image, theater_ext.to_ascii_uppercase()),
        );
    }

    candidates
}

pub fn voxel_asset_names(image_id: &str) -> (String, String) {
    let upper: String = image_id.to_uppercase();
    (format!("{}.VXL", upper), format!("{}.HVA", upper))
}

const BUILDING_ANIM_KEYS: &[(&str, &[&str], u8)] = &[
    ("PowerUp1Anim", &[""], 0),
    ("PowerUp2Anim", &[""], 1),
    ("PowerUp3Anim", &[""], 2),
    ("ActiveAnim", &["", "Two", "Three", "Four"], 3),
    ("PreProductionAnim", &[""], 7),
    ("ProductionAnim", &[""], 8),
    ("SpecialAnim", &["", "Two", "Three", "Four"], 10),
    ("SuperAnim", &["", "Two", "Three", "Four"], 14),
    ("IdleAnim", &[""], 18),
    ("LowPower", &[""], 19),
    ("SuperLowPower", &[""], 20),
];

fn parse_building_anims(section: &IniSection, ini: &IniFile) -> Vec<BuildingAnimConfig> {
    let mut anims: Vec<BuildingAnimConfig> = Vec::new();

    for &(base, suffixes, first_slot) in BUILDING_ANIM_KEYS {
        if first_slot < 3 {

            let mut record = crate::rules::building_upgrade::BuildingPowerUpArt::default();
            record.read_pass(section, usize::from(first_slot));
            anims.push(power_up_config(first_slot, &record, |name| {
                parse_building_anim_variant(name.to_owned(), ini)
            }));
            continue;
        }
        let kind: BuildingAnimKind = match base {
            "ActiveAnim" => BuildingAnimKind::Active,
            "IdleAnim" => BuildingAnimKind::Idle,
            "SuperAnim" => BuildingAnimKind::Super,
            "SpecialAnim" => BuildingAnimKind::Special,
            "ProductionAnim" => BuildingAnimKind::Production,
            _ => BuildingAnimKind::Special,
        };
        for (ordinal, &suffix) in suffixes.iter().enumerate() {
            let key: String = format!("{}{}", base, suffix);

            let anim_type = section.read_string(&key, "", 0x10);
            let damaged = section
                .read_name(&format!("{key}Damaged"), 0x10)
                .unwrap_or(anim_type.as_str());
            let garrisoned = section
                .read_name(&format!("{key}Garrisoned"), 0x10)
                .unwrap_or(anim_type.as_str());
            if anim_type.is_empty() && damaged.is_empty() && garrisoned.is_empty() {
                continue;
            }

            let x_key = format!("{key}X");
            let y_key = format!("{key}Y");
            let z_key = format!("{key}ZAdjust");
            let sort_key = format!("{key}YSort");
            let x: i32 = section.read_int(&x_key, 0);
            let y: i32 = section.read_int(&y_key, 0);
            let y_sort: i32 = section.read_int(&sort_key, 0);
            let z_adjust: i32 = section.read_int(&z_key, 0);

            let base_variant = parse_building_anim_variant(anim_type.clone(), ini);
            let variant = |name: &str| {
                (!name.is_empty()).then(|| parse_building_anim_variant(name.to_owned(), ini))
            };

            anims.push(BuildingAnimConfig {
                native_slot: first_slot + ordinal as u8,
                anim_type: base_variant.anim_type,
                damaged_variant: variant(damaged),
                garrisoned_variant: variant(garrisoned),
                kind,
                is_primary: suffix.is_empty(),
                x,
                y,
                y_sort,
                z_adjust,
                loop_start: base_variant.loop_start,
                loop_end: base_variant.loop_end,
                loop_count: base_variant.loop_count,
                rate: base_variant.rate,
                start_frame: base_variant.start_frame,
                ping_pong: base_variant.ping_pong,
            });
        }
    }

    anims
}

fn parse_building_anim_variant(anim_type: String, ini: &IniFile) -> BuildingAnimVariantConfig {
    let anim_section = ini.section_or_empty(&anim_type);
    BuildingAnimVariantConfig {
        loop_start: anim_section.read_int("LoopStart", 0) as u16,
        loop_end: anim_section.read_int("LoopEnd", 0) as u16,
        loop_count: anim_section.read_int("LoopCount", 0),
        rate: read_anim_rate(anim_section).map_or(DEFAULT_ART_RATE_MS, |rate| {
            art_rate_to_delay_ms(rate) as u16
        }),
        start_frame: anim_section.read_int("Start", 0) as u16,
        ping_pong: anim_section.read_bool("PingPong", false),
        anim_type,
    }
}

fn power_up_config(
    slot: u8,
    record: &crate::rules::building_upgrade::BuildingPowerUpArt,
    variant: impl Fn(&str) -> BuildingAnimVariantConfig,
) -> BuildingAnimConfig {
    let normal = variant(record.normal_name());
    let [x, y, z_adjust] = record.location();
    BuildingAnimConfig {
        native_slot: slot,
        anim_type: normal.anim_type,
        damaged_variant: record.damaged_name().map(variant),
        garrisoned_variant: None,
        kind: BuildingAnimKind::Special,
        is_primary: true,
        x,
        y,
        y_sort: record.y_sort(),
        z_adjust,
        loop_start: normal.loop_start,
        loop_end: normal.loop_end,
        loop_count: normal.loop_count,
        rate: normal.rate,
        start_frame: normal.start_frame,
        ping_pong: normal.ping_pong,
    }
}

pub fn building_turret_anim_config(
    object: &crate::rules::object_type::ObjectType,
) -> BuildingAnimConfig {
    let empty = IniFile::empty();
    let variant = |name: &str| parse_building_anim_variant(name.to_owned(), &empty);
    let named = |name: &str| (!name.is_empty()).then(|| variant(name));
    let name = object.turret_anim.as_deref().unwrap_or("");
    let normal = variant(name);
    BuildingAnimConfig {
        native_slot: 9,
        anim_type: normal.anim_type,
        damaged_variant: object.turret_anim_damaged.as_deref().and_then(named),
        garrisoned_variant: named(name),
        kind: BuildingAnimKind::Special,
        is_primary: true,
        x: object.turret_anim_x,
        y: object.turret_anim_y,
        y_sort: object.turret_anim_y_sort,
        z_adjust: object.turret_anim_z_adjust,
        loop_start: normal.loop_start,
        loop_end: normal.loop_end,
        loop_count: normal.loop_count,
        rate: normal.rate,
        start_frame: normal.start_frame,
        ping_pong: normal.ping_pong,
    }
}

pub fn shp_turret_anim_config(
    object: &crate::rules::object_type::ObjectType,
) -> Option<BuildingAnimConfig> {
    (object.category == crate::rules::object_type::ObjectCategory::Building
        && !object.turret_anim_is_voxel
        && object.turret_anim.is_some())
    .then(|| building_turret_anim_config(object))
}

fn parse_numbered_cell_offsets(
    section: &IniSection,
    prefix: &str,
) -> [Option<(i16, i16)>; HIDDEN_OCCUPY_SLOT_COUNT] {
    const NO_CELL: [i32; 2] = [0xFFFF, 0xFFFF];
    std::array::from_fn(|slot| {
        let [x, y] = section.read_minmax(&format!("{prefix}{}", slot + 1), NO_CELL);
        ([x, y] != NO_CELL).then_some((x as i16, y as i16))
    })
}

fn read_building_body_range(section: &IniSection, key: &str) -> [i32; 3] {
    section.read_int_fields(key, 64, [0, 1, 0])
}

fn apply_theater_letter(name: &str, theater_name: &str) -> String {
    if name.len() < 2 {
        return name.to_string();
    }

    let Some(letter) = crate::rules::object_image::ImageTheater::from_name(theater_name).letter()
    else {
        return name.to_string();
    };
    replace_second_scalar(name, letter)
}

pub fn theater_shp_names(upper_name: &str, theater_name: &str) -> [String; 2] {
    let first = if takes_theater_letter(upper_name) {
        apply_theater_letter(upper_name, theater_name)
    } else {
        upper_name.to_string()
    };
    [first, apply_generic_letter(upper_name)]
}

pub fn building_shp_names(name: &str, theater_name: &str) -> [String; 2] {
    theater_shp_names(&name.to_ascii_uppercase(), theater_name).map(|name| format!("{name}.SHP"))
}

pub fn building_body_shp_candidates(
    art: Option<&ArtRegistry>,
    rules_image: &str,
    image_id: &str,
    theater_ext: &str,
    theater_name: &str,
) -> Vec<String> {
    if art
        .and_then(|art| art.get(rules_image))
        .is_some_and(|entry| entry.theater)
    {
        return object_shp_candidates(art, image_id, theater_ext, theater_name);
    }
    let mut candidates = building_shp_names(image_id, theater_name).to_vec();
    candidates.dedup();
    candidates
}

fn apply_generic_letter(name: &str) -> String {
    if name.len() < 2 {
        return name.to_string();
    }
    replace_second_scalar(name, NEW_THEATER_GENERIC_LETTER)
}

fn replace_second_scalar(name: &str, letter: char) -> String {
    if name.is_ascii() && letter.is_ascii() {
        let mut owned = name.to_string();
        // SAFETY: both inputs are ASCII, so byte 1 is a scalar boundary and
        // replacing it with an ASCII byte keeps the string valid UTF-8.
        unsafe {
            if let Some(second) = owned.as_bytes_mut().get_mut(1) {
                *second = letter as u8;
            }
        }
        return owned;
    }
    let mut scalars: Vec<char> = name.chars().collect();
    if let Some(second) = scalars.get_mut(1) {
        *second = letter;
    }
    scalars.into_iter().collect()
}

fn folded_entry_name<'a>(
    names: &'a LookupMap<String, String>,
    image_id: &str,
) -> Option<&'a String> {
    if image_id.is_ascii() {
        with_ascii_uppercase(image_id, |key| names.get(key))
    } else {
        names.get(&image_id.to_uppercase())
    }
}

fn normalize_id(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_uppercase())
    }
}

fn has_hardcoded_new_theater_prefix(upper_image: &str) -> bool {
    upper_image.as_bytes().get(..2).is_some_and(|head| {
        NEW_THEATER_PREFIXES
            .iter()
            .any(|prefix| prefix.as_bytes() == head)
    })
}

fn push_shp_pair(candidates: &mut Vec<String>, base_name: &str, theater_ext: &str) {
    push_candidate(candidates, format!("{}.SHP", base_name));
    push_candidate(
        candidates,
        format!("{}.{}", base_name, theater_ext.to_ascii_uppercase()),
    );
}

fn takes_theater_letter(upper_name: &str) -> bool {
    let mut chars = upper_name.chars();
    matches!(chars.next(), Some('G' | 'N' | 'C' | 'Y')) && matches!(chars.next(), Some('A' | 'T'))
}

fn push_candidate(candidates: &mut Vec<String>, candidate: String) {
    if !candidates.contains(&candidate) {
        candidates.push(candidate);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod anim_runtime_metadata_tests {
    use super::*;
    use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};

    fn installed(art: &str) -> crate::rules::ruleset::RuleSet {
        let art = IniFile::from_str(art);
        let animations: String = art
            .section_names()
            .iter()
            .enumerate()
            .map(|(index, name)| format!("{index}={name}\n"))
            .collect();
        let mut rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&format!("[Animations]\n{animations}")),
            &art,
        )
        .unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        rules
    }

    fn installed_retail(assets: &AssetManager) -> crate::rules::ruleset::RuleSet {
        let read = |name: &str| {
            IniFile::from_bytes(assets.get_ref(name).expect("retail INI"))
                .expect("parse retail INI")
        };
        let artmd = read("ARTMD.INI");
        let mut rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &read("RULESMD.INI"),
            &artmd,
        )
        .expect("retail rules");
        rules.install_art_data(ArtRegistry::from_ini(&artmd));
        rules
    }

    #[test]
    fn normalizes_anim_spawn_metadata_refs_to_uppercase() {
        let rules = installed(
            "[DBRIS1LG]\n\
             TrailerAnim=smokey2\n\
             BounceAnim=twlt026\n\
             ExpireAnim=twlt036\n",
        );

        let config = rules
            .art()
            .anim_runtime_config("DBRIS1LG")
            .expect("DBRIS1LG runtime metadata");
        assert_eq!(config.trailer_anim.as_deref(), Some("SMOKEY2"));
        assert_eq!(config.bounce_anim.as_deref(), Some("TWLT026"));
        assert_eq!(config.expire_anim.as_deref(), Some("TWLT036"));
    }

    #[test]
    fn anim_spawn_metadata_preserves_existing_next_random_and_rate_fields() {
        let rules = installed(
            "[METSTRAL]\n\
             Rate=300\n\
             Normalized=yes\n\
             Next=smokey\n\
             RandomLoopDelay=2,5\n\
             RandomRate=300,900\n",
        );

        let config = rules
            .art()
            .anim_runtime_config("METSTRAL")
            .expect("METSTRAL runtime metadata");
        assert_eq!(config.rate_logic_frames, 3);
        assert!(config.normalized);
        assert_eq!(config.next.as_deref(), Some("SMOKEY"));
        assert_eq!(config.random_loop_delay, Some((2, 5)));
        assert_eq!(config.random_rate_logic_frames, Some((1, 1)));
        assert_eq!(config.trailer_anim, None);
        assert_eq!(config.trailer_seperation, 0);
        assert_eq!(config.bounce_anim, None);
        assert_eq!(config.expire_anim, None);
    }

    #[test]
    fn slot_9_row_comes_from_the_rules_section_not_art() {
        let art_ini = IniFile::from_str("[GUN]\nTurretAnim=ARTTUR\nActiveAnim=GUN_A\n");
        let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[BuildingTypes]\n0=GUN\n1=VOX\n\
                 [GUN]\nStrength=400\nTurretAnim=guntur\nTurretAnimX=5\nTurretAnimY=-12\n\
                 TurretAnimZAdjust=-30\nTurretAnimYSort=7\n\
                 [VOX]\nStrength=400\nTurretAnim=SAM\nTurretAnimIsVoxel=yes\n",
            ),
            &art_ini,
        )
        .unwrap();
        let gun = rules.object("GUN").unwrap();
        let row = shp_turret_anim_config(gun).expect("slot 9");
        assert_eq!((row.native_slot, row.anim_type.as_str()), (9, "GUNTUR"));
        assert_eq!(
            row.damaged_variant.as_ref().unwrap().anim_type,
            "GUNTUR",
            "an empty TurretAnimDamaged takes the normal name"
        );
        assert_eq!((row.x, row.y, row.z_adjust, row.y_sort), (5, -12, -30, 7));
        assert!(
            shp_turret_anim_config(rules.object("VOX").unwrap()).is_none(),
            "a voxel turret has no slot animation to build"
        );
        let art = ArtRegistry::from_ini(&art_ini);
        let rows = &art.get("GUN").unwrap().building_anims;
        assert!(rows.iter().any(|row| row.native_slot == 3));
        assert!(rows.iter().all(|row| row.native_slot != 9));
    }

    #[test]
    fn reversed_random_rate_conversion_collapses_to_the_second_endpoint() {
        let ini = IniFile::from_str("[DBRIS1LG]\nRandomRate=220,600\n");
        let reg = ArtRegistry::from_ini(&ini);

        assert_eq!(
            reg.anim_runtime_config("DBRIS1LG")
                .unwrap()
                .random_rate_logic_frames,
            Some((1, 1))
        );
    }

    #[test]
    fn alt_palette_selects_the_unit_palette_and_everything_else_the_anim_palette() {
        let ini = IniFile::from_str(
            "[NABNKR]\n\
             AltPalette=yes\n\
             [FBALL1]\n\
             Layer=ground\n",
        );
        let reg = ArtRegistry::from_ini(&ini);

        assert_eq!(
            anim_draw_palette(reg.anim_runtime_config("NABNKR").unwrap()),
            AnimDrawPalette::Unit
        );
        assert_eq!(
            anim_draw_palette(reg.anim_runtime_config("FBALL1").unwrap()),
            AnimDrawPalette::Anim
        );
    }

    #[test]
    fn translucency_draw_bits_invert_the_ini_percentage_into_source_weight() {

        assert_eq!(
            anim_translucency_source_alpha(ANIM_DRAW_BITS_TRANSLUCENT_25),
            0.75
        );
        assert_eq!(
            anim_translucency_source_alpha(ANIM_DRAW_BITS_TRANSLUCENT_50),
            0.5
        );
        assert_eq!(
            anim_translucency_source_alpha(ANIM_DRAW_BITS_TRANSLUCENT_75),
            0.25
        );
        assert_eq!(anim_translucency_source_alpha(ANIM_DRAW_BITS_OPAQUE), 1.0);

        assert_eq!(anim_translucency_source_alpha(0x800), 1.0);

        for carried in [0x0, 0x600, 0x2600] {
            assert_eq!(
                anim_translucency_source_alpha(carried | ANIM_DRAW_BITS_TRANSLUCENT_25),
                0.75
            );
            assert_eq!(
                anim_translucency_source_alpha(carried | ANIM_DRAW_BITS_TRANSLUCENT_50),
                0.5
            );
            assert_eq!(
                anim_translucency_source_alpha(carried | ANIM_DRAW_BITS_TRANSLUCENT_75),
                0.25
            );
            assert_eq!(anim_translucency_source_alpha(carried), 1.0);
        }
    }

    #[test]
    fn loaded_end_is_the_bound_end_or_what_binding_would_load() {
        let ini = IniFile::from_str(
            "[WAKE]\nTranslucent=yes\n\
             [SHADOWED]\nTranslucent=yes\nShadow=yes\n\
             [CAPPED]\nTranslucent=yes\nEnd=10\n",
        );
        let mut reg = ArtRegistry::from_ini(&ini);

        assert_eq!(reg.anim_runtime_config("WAKE").unwrap().loaded_end(10), 10);
        assert_eq!(
            reg.anim_runtime_config("SHADOWED").unwrap().loaded_end(20),
            10
        );
        assert_eq!(
            reg.anim_runtime_config("CAPPED").unwrap().loaded_end(100),
            10
        );

        reg.bind_anim_frame_count_for_test("SHADOWED", 30);
        assert_eq!(
            reg.anim_runtime_config("SHADOWED").unwrap().loaded_end(20),
            15
        );
    }

    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_artmd_tiberium_declarations_match_active_yr() {
        let ra2_dir = std::path::PathBuf::from(
            std::env::var_os("RA2_DIR")
                .expect("set RA2_DIR to the installed retail RA2/YR directory"),
        );
        let assets = AssetManager::new(&ra2_dir, MediaArchiveMode::STOCK_DIGITAL)
            .expect("load retail RA2/YR archive stack");
        let rules = installed_retail(&assets);
        let registry = rules.art();

        assert!(
            registry
                .anim_runtime_config("TWNK1")
                .expect("stock TWNK1 declaration")
                .hide_if_no_ore
        );

        let crystal1 = registry
            .anim_runtime_config("CRYSTAL1")
            .expect("stock CRYSTAL1 declaration");
        assert!(crystal1.is_tiberium);
        assert_eq!(crystal1.tiberium_spread_radius, 0);
        assert_eq!(crystal1.tiberium_spawn_type.as_deref(), Some("TIB2_01"));

        assert!(
            registry
                .anim_runtime_config("TWLT070T")
                .expect("stock TWLT070T declaration")
                .tiberium_chain_reaction
        );
        assert!(
            registry
                .anim_runtime_config("BIGBLUE")
                .expect("stock BIGBLUE declaration")
                .is_animated_tiberium
        );
    }

    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_artmd_anim_damage_cluster_matches_active_yr() {
        let ra2_dir = std::path::PathBuf::from(
            std::env::var_os("RA2_DIR")
                .expect("set RA2_DIR to the installed retail RA2/YR directory"),
        );
        let assets = AssetManager::new(&ra2_dir, MediaArchiveMode::STOCK_DIGITAL)
            .expect("load retail RA2/YR archive stack");
        let rules = installed_retail(&assets);
        let registry = rules.art();

        let debris = registry
            .anim_runtime_config("DBRIS1LG")
            .expect("stock DBRIS1LG declaration");
        assert_eq!(f64::from_bits(debris.damage.bits()), 20.0);
        assert_eq!(debris.warhead.as_deref(), Some("HE"));
        assert_eq!(debris.damage_radius, 80);
        assert_eq!(f64::from_bits(debris.elasticity.bits()), 0.0);
        assert_eq!(f64::from_bits(debris.min_z_vel.bits()), 25.0);
        assert_eq!(f64::from_bits(debris.max_xy_vel.bits()), 25.0);
        assert!(debris.bouncer);

        let fire3 = registry
            .anim_runtime_config("FIRE3")
            .expect("stock FIRE3 declaration");
        let fire3_damage = f64::from_bits(fire3.damage.bits());
        assert!(
            fire3_damage > 0.0 && fire3_damage < 0.01,
            "[FIRE3] Damage= is `.003`, read back as {fire3_damage}"
        );

        let twlt036 = registry
            .anim_runtime_config("TWLT036")
            .expect("stock TWLT036 declaration");
        assert_eq!(f64::from_bits(twlt036.damage.bits()), 0.0);
        assert_eq!(twlt036.elasticity.bits(), 0x3fe9_9999_a000_0000);
        assert_eq!(f64::from_bits(twlt036.min_z_vel.bits()), 3.5);
        assert_eq!(f64::from_bits(twlt036.max_xy_vel.bits()), 15.0);

        let artmd_bytes = assets.get_ref("ARTMD.INI").expect("load retail ARTMD.INI");
        let artmd = IniFile::from_bytes(artmd_bytes).expect("parse retail ARTMD.INI");
        let raw = ArtRegistry::from_ini(&artmd);
        let alt_palette = raw
            .anim_runtime_configs
            .values()
            .filter(|config| config.alt_palette)
            .count();
        let use_normal_light = raw
            .anim_runtime_configs
            .values()
            .filter(|config| config.use_normal_light)
            .count();
        assert_eq!(alt_palette, 31, "stock artmd.ini AltPalette= sections");
        assert_eq!(
            use_normal_light, 43,
            "stock artmd.ini UseNormalLight= sections"
        );
    }

    #[test]
    fn anim_double_keys_keep_their_fraction() {
        let rules = installed(
            "[DEBRIS]\n\
             Damage=20\n\
             Warhead=he\n\
             DamageRadius=80\n\
             Elasticity=0.0\n\
             MinZVel=25.0\n\
             MaxXYVel=25.0\n\
             [BURNER]\n\
             Damage=.003\n",
        );
        let reg = rules.art();

        let debris = reg.anim_runtime_config("DEBRIS").unwrap();
        assert_eq!(f64::from_bits(debris.damage.bits()), 20.0);
        assert_eq!(debris.warhead.as_deref(), Some("HE"));
        assert_eq!(debris.damage_radius, 80);
        assert_eq!(f64::from_bits(debris.elasticity.bits()), 0.0);
        assert_eq!(f64::from_bits(debris.min_z_vel.bits()), 25.0);
        assert_eq!(f64::from_bits(debris.max_xy_vel.bits()), 25.0);

        let burner = reg.anim_runtime_config("BURNER").unwrap();
        let damage = f64::from_bits(burner.damage.bits());
        assert!(
            damage > 0.0 && damage < 0.01,
            "{damage} is not `.003`-scale"
        );
    }

    #[test]
    fn huge_anim_spawn_and_particle_counts_stop_at_their_bounds() {
        let ini = IniFile::from_str("[HUGE]\nSpawnCount=2147483647\nNumParticles=2147483647\n");
        let registry = ArtRegistry::from_ini(&ini);
        let huge = registry.anim_runtime_config("HUGE").unwrap();
        assert_eq!(huge.spawn_count, SPAWN_COUNT_LIMIT);
        assert_eq!(huge.num_particles, NUM_PARTICLES_LIMIT);
    }

    #[test]
    fn anim_constructor_defaults_are_not_all_zero() {
        let ini = IniFile::from_str("[BARE]\nFixtureOnly=1\n");
        let reg = ArtRegistry::from_ini(&ini);
        let bare = reg.anim_runtime_config("BARE").unwrap();

        assert_eq!(f64::from_bits(bare.damage.bits()), 0.0);

        assert_eq!(bare.elasticity.bits(), 0x3fe9_9999_a000_0000);
        assert_eq!(f64::from_bits(bare.elasticity.bits()), f64::from(0.8_f32));
        assert_ne!(f64::from_bits(bare.elasticity.bits()), 0.8_f64);
        assert_eq!(f64::from_bits(bare.min_z_vel.bits()), 3.5);
        assert_eq!(f64::from_bits(bare.max_xy_vel.bits()), 15.0);
        assert!(bare.should_use_cell_drawer);
        assert!(bare.should_fog_remove);

        assert_eq!(bare.warhead, None);
        assert_eq!(bare.damage_radius, 0);
        assert_eq!(bare.spawns_particle, None);
        assert_eq!(bare.num_particles, 0);
        assert!(!bare.is_meteor);
        assert!(!bare.is_veins);
        assert!(!bare.is_flaming_guy);
        assert!(!bare.scorch);
        assert!(!bare.crater);
        assert!(!bare.force_big_craters);
        assert!(!bare.sticky);
        assert!(!bare.psi_warning);
        assert!(!bare.double_thick);
        assert!(!bare.flamer);
    }

    #[test]
    fn anim_bounds_preserve_omission_explicit_zero_and_negative_one() {
        let ini = IniFile::from_str(
            "[OMITTED]\n\
             FixtureOnly=1\n\
             [ZERO]\nEnd=0\nLoopEnd=0\n\
             [LAST]\nEnd=-1\nLoopEnd=-1\n",
        );
        let reg = ArtRegistry::from_ini(&ini);
        let omitted = reg.anim_runtime_config("OMITTED").unwrap();
        assert_eq!(omitted.explicit_end, None);
        assert_eq!(omitted.explicit_loop_end, None);
        let zero = reg.anim_runtime_config("ZERO").unwrap();
        assert_eq!(zero.explicit_end, Some(0));
        assert_eq!(zero.explicit_loop_end, Some(0));
        let last = reg.anim_runtime_config("LAST").unwrap();
        assert_eq!(last.explicit_end, Some(-1));
        assert_eq!(last.explicit_loop_end, Some(-1));
    }

    #[test]
    fn loaded_bounds_apply_shadow_before_explicit_native_overrides() {
        assert_eq!(resolve_loaded_bounds(64, true, None, None), (32, 32),);
        assert_eq!(resolve_loaded_bounds(64, true, Some(7), None), (7, 32),);
        assert_eq!(resolve_loaded_bounds(64, true, Some(0), Some(-1)), (0, -1),);
    }
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "art_data_tests.rs"]
mod tests;
