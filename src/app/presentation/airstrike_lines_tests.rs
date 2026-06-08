use super::*;
use crate::sim::rng::MainRng;
use serde_json::Value;

fn point<const N: usize>(v: &Value) -> [i32; N] {
    std::array::from_fn(|i| v[i].as_i64().unwrap() as i32)
}
#[cfg(not(feature = "phobos"))]
fn coord(v: &Value) -> DriveCoord {
    let [x, y, z] = point(v);
    DriveCoord { x, y, z }
}
fn viewport(v: &Value) -> SurfaceLineViewport {
    let mut camera = point(&v["camera"]);
    camera[1] += 15;
    SurfaceLineViewport {
        camera,
        clip: point(&v["clip"]),
        z_origin_y: 0,
        zoom: 1.,
    }
}
fn style() -> FlareStyle {
    FlareStyle {
        #[cfg(feature = "phobos")]
        color: [255, 0, 0],
        #[cfg(feature = "phobos")]
        z_adjust: 0,
    }
}
#[cfg(not(feature = "phobos"))]
fn draws(row: &Value) -> Vec<SurfaceDraw> {
    let input = &row["input"];
    let view = viewport(input);
    let main = MainRng::new(input["seed"].as_u64().unwrap());
    let opaque = |key: &str| {
        let Some(value) = input.get(key) else {
            return Vec::new();
        };
        let a: [i32; 2] = point(&value[0]);
        let b: [i32; 2] = point(&value[1]);
        let mut strokes: Vec<_> = crate::render::surface_line::SurfaceStroke::rect(
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                (a[0] - b[0]).abs() + 1,
                (a[1] - b[1]).abs() + 1,
            ],
            value[2].as_u64().unwrap() as u16,
            crate::render::surface_line::StoreGate::All,
            view.camera,
        )
        .into_iter()
        .collect();
        let mut calls = Vec::new();
        drain_opaque(&mut calls, &mut strokes, view.camera, [0; 2]);
        calls
            .into_iter()
            .map(|call| match call {
                TacticalLineCall::Opaque {
                    rect,
                    word,
                    a_offset: None,
                } => SurfaceDraw::OpaqueRect { rect, word },
                _ => unreachable!(),
            })
            .collect::<Vec<_>>()
    };
    let mut result = opaque("opaque_before");
    result.extend(geometry(
        coord(&input["source"]),
        coord(&input["target"]),
        main.draws().ranged(190, 270),
        style(),
        view,
    ));
    result.extend(opaque("opaque_after"));
    result
}
