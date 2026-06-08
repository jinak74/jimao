use super::*;
use crate::render::batch::BatchRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
use crate::sim::projectile::ProjectileCoord;
use serde_json::Value;

fn overlapping_segments(row: &Value) -> Vec<LineTrailSegment> {
    let input = &row["input"];
    let origin: [i32; 3] = std::array::from_fn(|i| input["origin"][i].as_i64().unwrap() as i32);
    let delta: [i32; 3] = std::array::from_fn(|i| input["delta"][i].as_i64().unwrap() as i32);
    row["draw_calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| LineTrailSegment {
            from: ProjectileCoord::new(
                origin[0] + delta[0],
                origin[1] + delta[1],
                origin[2] + delta[2],
            ),
            to: ProjectileCoord::new(origin[0], origin[1], origin[2]),
            color: std::array::from_fn(|i| call["rgb"][i].as_u64().unwrap() as u8),
            strength: call["intensity"].as_i64().unwrap() as i32,
        })
        .collect()
}

fn ordered_viewport(row: &Value) -> SurfaceLineViewport {
    SurfaceLineViewport {
        camera: [
            row["camera"][0].as_i64().unwrap() as i32,
            row["camera"][1].as_i64().unwrap() as i32 + 15,
        ],
        clip: [0, 0, 64, 96],
        z_origin_y: 0,
        zoom: 1.,
    }
}

#[test]
fn surface_line_snapshot_copies_only_the_tiles_its_blends_read() {
    let mut cover = SnapshotCover::default();
    cover.reset([1920, 1080]);
    cover.add(5, 6, 6, 7);
    cover.add(1900, 1070, 1902, 1072);
    assert_eq!(cover.scissor(), [5, 6, 1897, 1066]);
    let mut rects = Vec::new();
    cover.snapshot_rects(&mut rects);
    assert_eq!(rects, [[5, 6, 27, 26], [1888, 1056, 14, 16]]);
}

#[test]
fn surface_line_snapshot_joins_tile_runs_and_skips_pixels_off_the_target() {
    let mut cover = SnapshotCover::default();
    cover.reset([100, 50]);
    cover.add(31, 0, 33, 2);
    cover.add(70, 40, 71, 41);
    cover.add(120, 10, 121, 11);
    assert_eq!(cover.scissor(), [31, 0, 69, 41]);
    let mut rects = Vec::new();
    cover.snapshot_rects(&mut rects);
    assert_eq!(rects, [[31, 0, 33, 32], [64, 32, 32, 9]]);
}
