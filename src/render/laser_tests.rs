use super::*;
use crate::app::presentation::lasers::Lasers;
use crate::render::batch::BatchRenderer;
use crate::render::laser::{LaserDraw, LaserDrawColor};
use crate::render::surface_line::{SurfaceLine, SurfaceLineBlend};
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded, seed_depth_grid};
use crate::sim::combat::laser::{LaserBirth, LaserColor};
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::{MainRng, SimRng};
use crate::util::native_x87::NativeF32Bits;
use serde_json::Value;

fn integer(v: &Value) -> i32 {
    v.as_i64().unwrap() as i32
}
fn array<const N: usize>(v: &Value) -> [i32; N] {
    std::array::from_fn(|i| integer(&v[i]))
}
fn coord(v: &Value) -> ProjectileCoord {
    let [x, y, z] = array(v);
    ProjectileCoord::new(x, y, z)
}
fn draws(row: &Value) -> Vec<LaserDraw> {
    let laser = &row["laser"];
    let inner = array::<3>(&laser["inner"]).map(|v| v as u8);
    let first = LaserBirth {
        frame: integer(&laser["timer_start"]),
        from: coord(&laser["source"]),
        to: coord(&laser["target"]),
        z_adjust: integer(&laser["z_adjust"]),
        width: integer(&laser["width"]),
        supported: laser["supported"] == 1,
        color: if integer(&laser["house_color"]) != 0 {
            LaserColor::House(InternedId::default())
        } else {
            LaserColor::Explicit {
                inner,
                outer: array::<3>(&laser["outer"]).map(|v| v as u8),
                spread: array::<3>(&laser["spread"]).map(|v| v as u8),
            }
        },
        duration: integer(&laser["duration"]),
        fade_start: NativeF32Bits::ONE,
        fade_end: NativeF32Bits::from_bits(laser["fade_end_bits"].as_u64().unwrap() as u32),
    };
    let mut lasers = Lasers::default();
    lasers.create(first, |_| inner);
    if row["input"]["second_laser"] == true {

        lasers.create(
            LaserBirth {
                from: first.to,
                to: first.from,
                z_adjust: -2,
                width: 1,
                supported: false,
                color: LaserColor::House(InternedId::default()),
                duration: 15,
                ..first
            },
            |_| [200, 150, 100],
        );
    }
    let main: MainRng = if let Some(state) = row["rng_before"]["main"].as_str() {
        SimRng::from_native_state_hex_for_test(state).into()
    } else {
        assert!(matches!(first.color, LaserColor::House(_)));
        SimRng::new(31).into()
    };

    lasers.composite(&mut main.draws());
    if let Some(expected) = row["rng_after"]["main"].as_str() {
        assert_eq!(
            main.native_state_hex(),
            expected,
            "{}: Main",
            row["input"]["name"]
        );
    }
    let mut draws = lasers.draws().collect::<Vec<_>>();
    draws.last_mut().unwrap().age = integer(&laser["age"]);
    draws
}
fn high_detail(input: &Value, color: LaserDrawColor) -> bool {
    input["detail"].as_i64().unwrap_or(2) != 0
        && (!matches!(color, LaserDrawColor::House(_)) || input["fps"].as_u64().unwrap_or(60) >= 15)
}
fn viewport(input: &Value) -> SurfaceLineViewport {
    let mut camera: [i32; 2] = array(&input["camera"]);
    camera[1] += 15;
    SurfaceLineViewport {
        camera,
        clip: if input["clip"].is_array() {
            array(&input["clip"])
        } else {
            [0, 0, 160, 120]
        },
        z_origin_y: 0,
        zoom: 1.,
    }
}
