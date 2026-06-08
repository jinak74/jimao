use super::super::draw_plan_lowering::{
    NativeDisplayOrder, ObjectPieceInstance, PlannedObjects, lower_object_instances,
};
use super::*;
use crate::app::presentation::instances::{ShpInputs, build_shp_instances_from_inputs};
use crate::app::presentation::lighting::{
    body_extra_light, body_palette_light, shp_colour_word, techno_effect_light,
};
use crate::assets::{asset_manager::AssetManager, pal_file::Palette, shp_file::ShpFile};
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseColorMap;
use crate::map::lighting::CellLightGrid;
use crate::render::batch::{InstanceBufferPool, SpriteInstance};
use crate::render::native_z::{ZGradient, pack_z_gradient, stored_z};
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::sprite_atlas::{ShpPaletteContext, ShpSpriteKey, build_sprite_atlas};
use crate::render::tactical_draw_plan::SpriteEncoding;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
use crate::rules::{art_data::ArtRegistry, house_colors::HouseColorIndex, ini_parser::IniFile};
use crate::sim::animation;
use crate::sim::combat::Health;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::FacingClass;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::{Simulation, display_layers::DisplayLayer};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashSet;

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn decode(value: &Value) -> Vec<u8> {
    let hex = value.as_str().unwrap();
    assert_eq!(hex.len() % 2, 0);
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

fn physical_rules(assets: &AssetManager, shared: &Value) -> crate::rules::ruleset::RuleSet {
    let original = IniFile::from_bytes(assets.get_ref("RULESMD.INI").unwrap()).unwrap();
    let art = IniFile::from_bytes(assets.get_ref("ARTMD.INI").unwrap()).unwrap();
    for (source, sections) in [
        (&original, &shared["rule_sections"]),
        (&art, &shared["art_sections"]),
    ] {
        for (name, keys) in sections.as_object().unwrap() {
            let section = source.section(name).unwrap();
            for (key, value) in keys.as_object().unwrap() {
                assert_eq!(section.get_for_test(key), value.as_str(), "{name}.{key}");
            }
        }
    }

    let mut text = String::from("[InfantryTypes]\n0=E1\n");
    for name in ["Colors", "ColorAdd", "AudioVisual", "E1"] {
        text.push_str(&format!("[{name}]\n"));
        let section = original.section(name).unwrap();
        for key in section.keys() {
            if name == "Colors" || shared["rule_sections"][name].get(key).is_some() {
                text.push_str(&format!("{key}={}\n", section.get_for_test(key).unwrap()));
            }
        }
    }
    let mut rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let kind = rules.object("E1").unwrap();
    assert_eq!(kind.image, shared["native_type"]["image"].as_str().unwrap());
    assert_eq!(kind.strength, int(&shared["native_type"]["strength"]));
    assert_eq!(
        rules.general.extra_infantry_light,
        int(&shared["native_rules"]["extra_infantry_light"])
    );
    assert_eq!(
        rules.general.berserk_color,
        int(&shared["native_rules"]["berserk_color"])
    );
    rules
}

#[derive(Clone, Copy)]
enum BodyReplay {
    Caller,
    Viewport,
    Production,
    DepthBoundary,
    ClassLight { native: bool },
}

struct ClassLightDraw {
    pixels: Vec<u8>,

    coverage: Vec<bool>,
    draw_without_light: Vec<u8>,
    z: Vec<u8>,
    a: Vec<u32>,
    intensity: i32,
}
