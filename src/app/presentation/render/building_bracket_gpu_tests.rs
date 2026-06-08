use super::draw_plan_lowering::{OwnedPlannedObject, lower_ground_object_instances};
use super::merge_passes::draw_native_object_pass;
use crate::app::presentation::selection_brackets::building_bracket_lines;
use crate::render::batch::BatchRenderer;
use crate::render::surface_line::SurfaceLineViewport;
use crate::render::tactical_draw_plan::{BlitPolicy, ObjectDraw, SpriteEncoding, TacticalLayer};
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, encoded, seed_depth_grid};
use serde_json::Value;

fn array<const N: usize>(value: &Value) -> [i32; N] {
    std::array::from_fn(|index| value[index].as_i64().unwrap() as i32)
}
