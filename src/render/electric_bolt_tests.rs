use super::*;
use crate::render::batch::BatchRenderer;
use crate::render::electric_bolt::{ElectricBoltDraw, ElectricBoltPalette};
use crate::render::laser::{LaserDraw, LaserDrawColor};
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded, seed_depth_grid};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::{MainRng, SimRng};
use serde_json::Value;

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn point<const N: usize>(value: &Value) -> [i32; N] {
    std::array::from_fn(|i| integer(&value[i]))
}

fn coord(value: &Value) -> ProjectileCoord {
    let [x, y, z] = point(value);
    ProjectileCoord::new(x, y, z)
}

fn viewport(input: &Value) -> SurfaceLineViewport {
    let mut camera: [i32; 2] = point(&input["camera"]);
    camera[1] = camera[1].wrapping_add(15);
    SurfaceLineViewport {
        camera,
        clip: input.get("clip").map_or([0, 0, 160, 120], point),
        z_origin_y: 0,
        zoom: 1.,
    }
}

fn laser(row: &Value) -> Option<LaserDraw> {
    row.get("laser")
        .filter(|laser| !laser.is_null())
        .map(|laser| LaserDraw {
            from: coord(&laser["source"]),
            to: coord(&laser["target"]),
            z_adjust: integer(&laser["z_adjust"]),
            width: integer(&laser["width"]),
            supported: laser["supported"] == 1,
            color: LaserDrawColor::House(point::<3>(&laser["inner"]).map(|value| value as u8)),
            age: integer(&laser["age"]),
            duration: integer(&laser["duration"]),
            fade_start: crate::util::native_x87::NativeF32Bits::ONE,
            fade_end: crate::util::native_x87::NativeF32Bits::from_bits(
                laser["fade_end_bits"].as_u64().unwrap() as u32,
            ),
        })
}

fn trails(row: &Value, visit: &Value) -> Vec<LineTrailSegment> {
    let Some(trail) = row.get("trail").filter(|trail| !trail.is_null()) else {
        return Vec::new();
    };
    let head = integer(&trail["head"]) as usize;
    visit["segments"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|line| line["family"] == "trail")
        .enumerate()
        .map(|(offset, line)| {

            let segment = LineTrailSegment {
                from: coord(&trail["ring"][(head + offset) & 31]["xyz"]),
                to: coord(&trail["ring"][(head + offset + 1) & 31]["xyz"]),
                color: point::<3>(&trail["rgb"]).map(|value| value as u8),
                strength: integer(&line["intensity"]),
            };
            let projected = segment.project(viewport(&row["input"]).camera);
            assert_eq!(line["entry"], "0x4beac0");
            assert_eq!(projected.from, point(&line["from_point"]));
            assert_eq!(projected.to, point(&line["to_point"]));
            assert_eq!(
                projected.z_adjust,
                [integer(&line["z_start"]), integer(&line["z_end"])]
            );
            assert_eq!(segment.color, point::<3>(&line["rgb"]).map(|v| v as u8));
            segment
        })
        .collect()
}
