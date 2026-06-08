use super::super::draw_plan_lowering::{
    ObjectPieceInstance, OwnedPlannedObject, lower_object_instances,
};
use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::render::batch::{InstanceBufferPool, SpriteInstance};
use crate::render::draw_state::{DrawState, FX_CLOAK};
use crate::render::palette_light::PaletteLight;
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::tactical_draw_plan::{BlitPolicy, ObjectDraw, SpriteEncoding, TacticalLayer};
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
use serde_json::Value;

fn native_light(row: &Value) -> PaletteLight {
    let brightness = row["brightness"].as_i64().unwrap() as i32;
    match row["profile"].as_str().unwrap() {
        "plain1" => PaletteLight::plain(1, brightness),
        "plain53" => PaletteLight::plain(53, brightness),
        "light27" => PaletteLight::new([1000; 3], 27, brightness, false),
        "scheme53" => PaletteLight::color_scheme([1000; 3], brightness),
        other => panic!("unknown native palette input {other}"),
    }
}
