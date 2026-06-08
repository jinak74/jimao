use crate::app::presentation::render::draw_plan_lowering::{
    NativeDisplayOrder, ObjectBodyDraw, OwnedPlannedObject, lower_object_instances,
};
use crate::app::presentation::render::merge_passes::draw_native_object_pass;
use crate::render::batch::BatchRenderer;
use crate::render::native_surface_format::{DirectDrawPixelFormat, RGB555, RGB565};
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::surface_line::{SurfaceDraw, SurfaceLineViewport};
use crate::render::tactical_draw_plan::SpriteEncoding;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, encoded, seed_depth_grid};
use crate::render::wave_geometry::{
    WaveClipPath, WaveDraw, WavePixel, WavePolygon, WaveRasterError, polygon_spans, wave_tables,
};
use crate::sim::world::display_layers::{DisplayLayer, DisplayLayers};
use crate::util::sha256::sha256_hex;
use serde_json::Value;

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap().try_into().unwrap()
}

fn array<const N: usize>(value: &Value) -> [i32; N] {
    std::array::from_fn(|i| integer(&value[i]))
}

fn words(value: &Value) -> Vec<u16> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| integer(v).try_into().unwrap())
        .collect()
}

fn hex(value: &Value) -> Vec<u8> {
    let text = value.as_str().unwrap();
    assert_eq!(text.len() % 2, 0);
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn word_hash(words: &[u16]) -> String {
    sha256_hex(
        &words
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    )
}

fn draw(value: &Value) -> WaveDraw {
    WaveDraw {
        polygon: if value["wave_type"] == 0 {
            WavePolygon::Sonic(std::array::from_fn(|i| array(&value["polygon"][i])))
        } else {
            WavePolygon::Magnetic(std::array::from_fn(|i| array(&value["polygon"][i])))
        },
        source_point: array(&value["source_point"]),
        source_z: integer(&value["source_z"]),
        phase: integer(&value["phase"]),
        direction: integer(&value["direction"]).try_into().unwrap(),
        clip_path: match value["clip_path"].as_str().unwrap() {
            "fast" => WaveClipPath::Fast,
            "fallback" => WaveClipPath::Fallback,
            other => panic!("unknown native clip branch {other}"),
        },
        blend: crate::render::wave_geometry::WaveBlend::Native,
        ares: false,
    }
}

fn format(input: &Value) -> DirectDrawPixelFormat {
    match input["format"].as_str().unwrap() {
        "rgb565" => RGB565,
        "rgb555" => RGB555,
        other => panic!("unknown native surface format {other}"),
    }
}

fn expected_words(row: &Value) -> Vec<u16> {
    let input = &row["input"];
    let size = array::<2>(&input["size"]);
    let mut expected = words(&input["background_words"]);
    assert_eq!(expected.len(), (size[0] * size[1]) as usize);
    for changed in row["after"]["pixels"].as_array().unwrap() {
        let [x, y, word] = array::<3>(changed);
        expected[(y * size[0] + x) as usize] = word.try_into().unwrap();
    }
    assert_eq!(
        word_hash(&expected),
        row["after"]["pixel_sha256"].as_str().unwrap(),
        "{} lossless native whole-plane expansion",
        input["name"]
    );
    expected
}
