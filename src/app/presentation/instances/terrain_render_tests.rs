use super::{native_terrain_instance, terrain_draw_frame};
use crate::render::native_z::ZGradient;
use crate::render::overlay_atlas::OverlaySpriteEntry;
use crate::render::terrain_draw::TerrainPiece;

#[test]
fn terrain_draw_frame_follows_health_and_stage() {
    assert_eq!(terrain_draw_frame(None, 2), 0);
    assert_eq!(terrain_draw_frame(None, 1), 1);
    assert_eq!(terrain_draw_frame(Some(7), 1), 7);

    assert_eq!(terrain_draw_frame(Some(256), 1), 256);
}
