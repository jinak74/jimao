use super::*;
use serde_json::{Value, json};

pub(crate) fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}
pub(crate) fn point<const N: usize>(value: &Value) -> [i32; N] {
    std::array::from_fn(|i| integer(&value[i]))
}

pub(crate) fn draws(row: &Value) -> Vec<RadialIndicatorDraw> {
    let camera: [i32; 2] = point(&row["input"]["camera"]);
    let clip: [i32; 4] = point(&row["input"]["clip"]);
    row["radials"]
        .as_array()
        .unwrap()
        .iter()
        .map(|radial| {
            let truncate_radius = radial["truncate_radius"].as_bool().unwrap();
            let coord: [i32; 3] = point(&radial["coord"]);
            let (x, y) =
                crate::util::lepton::absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
            RadialIndicatorDraw {
                center: [
                    x as i32 - camera[0] + clip[0],
                    y as i32 - camera[1] - 15 + clip[1],
                ],
                radius: f32::from_bits(
                    u32::from_str_radix(radial["radius_f32_bits"].as_str().unwrap(), 16).unwrap(),
                ),
                truncate_radius,
                pixel_radius: radial["pixel_radius"].as_bool().unwrap(),
                rgb: point::<3>(&radial["rgb"]).map(|v| v as u8),
                fade: radial["adjust_color"].as_bool().unwrap(),
                rays: radial["draw_line"].as_bool().unwrap(),
                frame: integer(&row["input"]["frame"]),
            }
        })
        .collect()
}

#[test]
fn invalid_and_oversized_radials_emit_no_surface_work() {
    for radius in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        1e38,
        4294967296.0,
    ] {
        for pixel_radius in [false, true] {
            let draw = RadialIndicatorDraw {
                center: [100, 100],
                radius,
                truncate_radius: true,
                pixel_radius,
                rgb: [255; 3],
                fade: false,
                rays: false,
                frame: 0,
            };
            draw.draws([0, 0, 200, 200], |_| {
                panic!("unsupported radius emitted work")
            });
        }
    }
    let oversized = RadialIndicatorDraw {
        center: [100, 100],
        radius: 1000.0,
        truncate_radius: false,
        pixel_radius: false,
        rgb: [255; 3],
        fade: false,
        rays: false,
        frame: 0,
    };
    assert!(radius_pixels(oversized.radius, false).is_some());
    oversized.draws([0, 0, 200, 200], |_| {
        panic!("oversized radial emitted work")
    });
    crate::render::surface_line::ellipse(
        [100, 100],
        [MAX_ELLIPSE_RADIUS_PIXELS + 1, 512],
        [0, 0, 200, 200],
        |_| panic!("oversized ellipse bypassed the shared work budget"),
    );
}
