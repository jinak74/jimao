use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::headquarters_typography::TextAlign;
use crate::app::renderer_state::RendererState;
use crate::render::batch::SpriteInstance;
use crate::render::skirmish_shell_chrome::{SkirmishShellChromeAtlas, SkirmishShellChromeEntry};
use crate::ui::shell::geom::LOWER_STRIP_H;
use crate::ui::skirmish_shell::{RectPx, SkirmishShellLayout};

use super::chrome::{
    common_shell_origin, push_entry_grown, push_lower_strip_instance, push_rect_outline,
    push_right_panel_base_instances, push_solid_rect,
};
use super::draw_order::{GenericBackgroundRole, generic_background_role};
use super::launcher_options::surface::{ACCENT, Surface, WHITE};
use super::{
    OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68, SHELL_DROPDOWN_DEPTH, SHELL_MODAL_BG_RGB,
    SHELL_PARENT_BACKGROUND_DEPTH,
};

pub(crate) fn render_saved_game_loading(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let (width, height) = (renderer.gpu.config.width as i32, renderer.gpu.config.height as i32);
    let panel_w = (width * 5 / 10).min(640);
    let panel_h = (height * 18 / 100).min(150);
    let panel = RectPx::new((width - panel_w) / 2, (height - panel_h) / 2, panel_w, panel_h);
    let font_size = (panel_h as f32 * 0.23).clamp(16.0, 28.0);
    let mut surface = Surface::new(renderer, None, font_size)
        .ok_or_else(|| anyhow::anyhow!("JIMAO save loading artwork is not available"))?;
    surface.panel(panel);
    surface.fill(RectPx::new(panel.x, panel.y, panel.w, 2), ACCENT, 0.70, 0.58);
    surface.line(&crate::i18n::tr("JIM:HeadquartersLoadingSave"), panel.outset(-10),
        font_size, WHITE, true, TextAlign::Center);
    surface.draw(renderer, encoder, destination, Scene::Briefing, "JIMAO saved game loading");
    Ok(())
}

pub(super) fn shell_content_fallback_rect(layout: &SkirmishShellLayout) -> RectPx {
    let (origin_x, origin_y) = layout.shell_origin();
    let strip_h = (LOWER_STRIP_H as f32 * layout.scale.factor()).round() as i32;
    RectPx::new(
        origin_x,
        origin_y,
        (layout.right_panel.top.x - origin_x).max(0),
        (layout.shell_height() - strip_h).max(0),
    )
}

pub(super) fn push_wide_shades(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    windows: &[RectPx],
) {
    let Some(pixel) = atlas.white_pixel else {
        return;
    };
    for &window in windows {
        out.push(crate::render::shell_paint::wide_list_shade(
            pixel,
            window,
            SHELL_PARENT_BACKGROUND_DEPTH,
        ));
    }
}

pub(super) fn push_message_box_backdrop_instances(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
) {
    push_generic_shell_background_instances(out, atlas, layout);
    push_right_panel_base_instances(out, atlas, layout, true);
    push_lower_strip_instance(out, atlas, layout);
}

pub(super) fn generic_shell_background_entry(
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
) -> Option<SkirmishShellChromeEntry> {
    match generic_background_role(layout) {
        GenericBackgroundRole::Mnscrns640 => atlas.generic_background_640_mnscrns_shell,
        GenericBackgroundRole::MnscrnlLarge => atlas.generic_background_large_mnscrnl_shell,
    }
}

pub(super) fn push_generic_shell_background_instances(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
) {
    if let Some(background) = generic_shell_background_entry(atlas, layout) {
        let (x, y) = common_shell_origin(layout);
        push_entry_grown(
            out,
            background,
            x,
            y,
            layout.scale,
            SHELL_PARENT_BACKGROUND_DEPTH,
        );
    } else {
        let fallback = shell_content_fallback_rect(layout);
        push_solid_rect(
            out,
            atlas,
            fallback,
            SHELL_MODAL_BG_RGB,
            SHELL_DROPDOWN_DEPTH - 0.00008,
        );
        push_rect_outline(
            out,
            atlas,
            fallback,
            OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68,
            SHELL_DROPDOWN_DEPTH - 0.00009,
        );
    }
}
