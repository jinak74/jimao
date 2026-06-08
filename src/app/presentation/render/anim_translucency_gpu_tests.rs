use super::draw_plan_lowering::{
    NativeDisplayOrder, ObjectTexture, PlannedObjects, lower_object_instances,
};
use super::merge_passes::{ObjectDrawPhase, draw_native_object_pass};
use crate::app::presentation::detail::DetailState;
use crate::app::presentation::instances::{DisplayEffectInputs, build_display_effect_instances};
use crate::assets::{pal_file::Palette, shp_file::ShpFile};
use crate::map::lighting::CellLightGrid;
use crate::render::batch::{BatchRenderer, DepthAxis, InstanceBufferPool};
use crate::render::native_z::{ZGradient, pack_z_gradient, stored_z};
use crate::render::palette_light::PaletteLight;
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::sprite_atlas::{ShpPaletteContext, ShpSpriteKey, build_sprite_atlas};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
use crate::rules::house_colors::HouseColorIndex;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::world::{FrameEffects, Simulation};
use serde_json::{Value, json};
use std::cell::RefCell;

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn color_words(row: &Value, count: usize) -> Vec<u16> {
    let mut words = Vec::with_capacity(count);
    for run in row["color_words_rle"].as_array().unwrap() {
        let length = usize::try_from(run[0].as_u64().unwrap()).unwrap();
        let word = u16::try_from(run[1].as_u64().unwrap()).unwrap();
        assert!(length > 0 && words.len() + length <= count);
        words.resize(words.len() + length, word);
    }
    assert_eq!(words.len(), count, "complete original row-major plane");
    words
}
