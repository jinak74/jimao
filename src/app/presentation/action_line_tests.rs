use super::*;
use crate::app::presentation::frame::PresentationFrame;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use serde_json::Value;

fn frame_of(sim: &Simulation, rules: Option<&RuleSet>) -> PresentationFrame {
    PresentationFrame::of_test(sim, rules.unwrap_or(RuleSet::empty_for_test()))
}

fn point<const N: usize>(value: &Value) -> [i32; N] {
    std::array::from_fn(|i| value[i].as_i64().unwrap() as i32)
}

fn hex_bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn viewport(input: &Value) -> TacticalViewport {
    let mut camera = point(&input["camera"]);
    camera[1] += 15;
    TacticalViewport {
        camera,
        clip: input.get("clip").map_or([0, 0, 160, 120], point),
    }
}

fn words(row: &Value) -> Vec<u16> {
    let mut result = vec![0x39E7; 160 * 120];
    for pixel in row["pixels"].as_array().unwrap() {
        let [x, y, word] = point(pixel);
        result[(y * 160 + x) as usize] = word as u16;
    }
    result
}

fn has_clip_rounding_residual(row: &Value) -> bool {

    (row["input"]["name"] == "interior_clip" && row["input"].get("wall_ms").is_some())
        || matches!(
            row["input"]["name"].as_str(),
            Some(
                "height_2_bridge_1"
                    | "slope_5_bridge_1"
                    | "slope_6_bridge_1"
                    | "slope_7_bridge_1"
                    | "slope_8_bridge_1"
            )
        )
}

fn assert_native_pixels<T: PartialEq>(
    actual: &[T],
    expected: &[T],
    size: [usize; 2],
    radius: usize,
    row: &Value,
) {
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual.len(), size[0] * size[1]);
    for (index, (a, b)) in actual.iter().zip(expected).enumerate() {
        if a == b {
            continue;
        }
        assert!(
            radius > 0 && has_clip_rounding_residual(row),
            "{}: differing pixel {index}",
            row["input"]
        );
        let x = index % size[0];
        let y = index / size[0];
        let nearby = |pixels: &[T], color: &T| {
            (y.saturating_sub(radius)..=(y + radius).min(size[1] - 1)).any(|ny| {
                (x.saturating_sub(radius)..=(x + radius).min(size[0] - 1))
                    .any(|nx| &pixels[ny * size[0] + nx] == color)
            })
        };
        assert!(
            nearby(expected, a) && nearby(actual, b),
            "{}: clip residual exceeds {radius} pixels at {index}",
            row["input"]
        );
    }
}

fn raster(strokes: &[SurfaceStroke], view: TacticalViewport) -> Vec<u16> {
    let mut result = vec![0x39E7; 160 * 120];
    for stroke in strokes {
        stroke.for_each_rect(|[x, y, width, height]| {
            let [x, y] = [x - view.camera[0], y - view.camera[1]];
            for y in y..y + height {
                for x in x..x + width {
                    assert!((0..160).contains(&x) && (0..120).contains(&y));
                    result[(y * 160 + x) as usize] = stroke.word();
                }
            }
        });
    }
    result
}
