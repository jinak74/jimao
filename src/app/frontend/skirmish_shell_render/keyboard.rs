#[cfg(test)]
use super::controls::{frame_segments, group_box_geometry, push_group_or_plain_frame};
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
#[cfg(test)]
use crate::ui::shell::geom::RectPx;

mod headquarters;

pub(crate) fn render_keyboard_shell(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    _process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        renderer.headquarters_art.is_some(),
        "JIMAO keyboard artwork is not available"
    );
    let layout =
        crate::app::input::keyboard::sync(platform, renderer, frontend, match_state, persistence)
            .ok_or_else(|| anyhow::anyhow!("Keyboard settings geometry is not available"))?;
    let dialog = frontend
        .keyboard_dialog
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Keyboard settings are closed"))?;
    headquarters::render(
        renderer,
        dialog,
        layout,
        match_state.input.cursor_px(),
        encoder,
        destination,
    );
    frontend.status_screen_drawn = true;
    Ok(())
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    #[test]
    fn native_group_caption_gap_and_bevel_polarity_are_preserved() {

        let segments = frame_segments(RectPx::new(95, 167, 207, 146), Some(66), false);
        assert_eq!(
            segments[0],
            (RectPx::new(95, 167, 9, 1), [0x80, 0x7a, 0x68])
        );
        assert_eq!(
            segments[1],
            (RectPx::new(173, 167, 129, 1), [0x80, 0x7a, 0x68])
        );
        assert_eq!(
            segments[7],
            (RectPx::new(96, 168, 8, 1), [0xc5, 0xbe, 0xa7])
        );
        assert!(segments.contains(&(RectPx::new(301, 167, 1, 1), [0xa2, 0x9c, 0x87])));
    }

    #[test]
    fn stretched_group_caption_and_frame_keep_native_geometry() {
        use crate::render::skirmish_shell_chrome::SkirmishShellChromeEntry;

        let scale = crate::ui::shell::geom::shell_scale(1600, 1200);
        let group = scale.scale_rect(RectPx::new(95, 159, 207, 154));
        let (frame, caption) = group_box_geometry(group, 17, scale);
        assert_eq!(caption, RectPx::new(210, 318, 394, 34));
        assert_eq!(frame, RectPx::new(190, 334, 414, 292));
        let white = SkirmishShellChromeEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [1.0; 2],
        };
        let mut sprites = Vec::new();
        push_group_or_plain_frame(&mut sprites, Some(white), frame, Some(66), false, scale);
        assert_eq!(sprites.len(), 14);
        assert_eq!(sprites[0].position, [190.0, 334.0]);
        assert_eq!(sprites[0].size, [18.0, 2.0]);
        assert_eq!(sprites[1].position, [346.0, 334.0]);
        assert_eq!(sprites[1].size, [258.0, 2.0]);
        assert_eq!(sprites[7].position, [192.0, 336.0]);
        assert_eq!(sprites[7].size, [16.0, 2.0]);
    }

    #[test]
    fn hotkey_frame_includes_native_extra_pixel_before_border_expansion() {

        let segments = frame_segments(RectPx::new(94, 396, 191, 28), None, true);
        assert_eq!(
            segments[0],
            (RectPx::new(94, 396, 190, 1), [0xc5, 0xbe, 0xa7])
        );
        assert!(segments.contains(&(RectPx::new(284, 396, 1, 1), [0xa2, 0x9c, 0x87])));
        assert!(segments.contains(&(RectPx::new(94, 423, 1, 1), [0xa2, 0x9c, 0x87])));
    }
}
