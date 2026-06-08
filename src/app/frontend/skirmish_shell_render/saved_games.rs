use super::in_game_shell::current_in_game_shell_layout;
use super::launcher_options::surface::{ACCENT, MUTED, Surface, WHITE};
use super::shell_box::skirmish_parts;
use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::headquarters_typography::TextAlign;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::saved_games::saved_game_layout;
use crate::ui::skirmish_shell::saved_seed_browser::{ACTION, BACK, CONVERT, EDIT, LIST};
use crate::ui::skirmish_shell::SavedSeedBrowserState;

fn draw_saved_game_list<I>(
    paint: &mut Surface<'_>,
    browser: &SavedSeedBrowserState<I>,
    bounds: RectPx,
) {
    let gui = browser.ui.gui();
    let Some(node) = browser.node(LIST) else {
        return;
    };
    let (Some(geometry), Some(view)) = (gui.list_geometry(node), gui.list_view(node)) else {
        return;
    };

    paint.panel(bounds);
    let size = paint.font_size;
    let file_time = crate::util::native_file_time::format_file_time_parts;
    for (index, entry) in browser
        .entries
        .iter()
        .enumerate()
        .skip(view.top)
        .take(geometry.visible_rows)
    {
        let row = geometry.row(index - view.top);
        let selected = view.selected == Some(index);
        if selected || index.is_multiple_of(2) {
            paint.fill(
                row,
                [0.10, 0.24, 0.20],
                if selected { 0.95 } else { 0.30 },
                0.55,
            );
        }
        let (date, time) = file_time(entry.last_write_time).unwrap_or_default();
        let date_width = (row.w / 4).max(0);
        let time_width = (row.w / 7).max(0);
        let label_width = row.w - date_width - time_width;
        paint.line(
            &entry.description.display_text(),
            RectPx::new(row.x + 7, row.y, label_width - 12, row.h),
            size,
            WHITE,
            selected,
            TextAlign::Left,
        );
        paint.line(
            &date,
            RectPx::new(row.x + label_width, row.y, date_width - 4, row.h),
            size * 0.85,
            MUTED,
            false,
            TextAlign::Right,
        );
        paint.line(
            &time,
            RectPx::new(
                row.x + label_width + date_width,
                row.y,
                time_width - 6,
                row.h,
            ),
            size * 0.85,
            MUTED,
            false,
            TextAlign::Right,
        );
    }

    if let Some(bar) = geometry.scrollbar {
        paint.fill(bar, [0.028, 0.050, 0.043], 1.0, 0.52);
        let arrow_height = geometry.metrics.arrow_h.min(bar.h / 2);
        for (text, y) in [("↑", bar.y), ("↓", bar.y + bar.h - arrow_height)] {
            paint.line(
                text,
                RectPx::new(bar.x, y, bar.w, arrow_height),
                size * 0.8,
                MUTED,
                true,
                TextAlign::Center,
            );
        }
        if let Some(thumb) = geometry.thumb {
            paint.fill(thumb.outset(-2), ACCENT, 0.7, 0.49);
        }
    }
}

pub(crate) fn render_saved_game_shell(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let presentation = &match_state.match_presentation;
    let Some(browser) = presentation.saved_game_browser.as_ref() else {
        return Ok(());
    };
    let placement = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        &frontend.screen,
        &presentation.sidebar_layout_spec,
    );
    let shell =
        current_in_game_shell_layout(platform, renderer, frontend, match_state, persistence)
            .ok_or_else(|| anyhow::anyhow!("Saved-game geometry is not available"))?;
    let layout =
        shell.place(|w, h, shell, size| saved_game_layout(browser.mode, w, h, shell, size));
    let (w, h) = placement.layout_size();
    let size = (h as f32 / 42.0).clamp(12.0, 19.0);
    let mut paint = Surface::new(renderer, Some(placement), size)
        .ok_or_else(|| anyhow::anyhow!("JIMAO saved-game artwork is not available"))?;
    let gui = browser.ui.gui();

    if let Some(prompt) = browser.prompt.as_ref() {
        let model = prompt.shell_box();
        let parts = skirmish_parts(&model, (layout.screen.w, layout.screen.h));
        paint.panel(parts.dialog.outset(10));
        paint.help(&model.body, parts.body);
        for (index, button) in model.buttons.iter().enumerate() {
            if let Some(bounds) = parts.rect_of(button.id) {
                let node = browser.node(button.id);
                let hot =
                    node.is_some() && (gui.hovered() == node || gui.focused_control() == node);
                paint.button(
                    &button.caption,
                    bounds,
                    button.enabled,
                    index == 0,
                    hot,
                    browser.pressed(button.id),
                );
            }
        }
    } else {
        let caption = |(key, fallback): (&str, &str)| process_assets.csf_label(key, fallback);
        paint.panel(RectPx::new(18, 18, w as i32 - 36, h as i32 - 36));
        paint.heading(
            &caption(browser.game_title_label()),
            RectPx::new(36, 26, w as i32 - 72, 42),
        );
        paint.fill(RectPx::new(36, 76, w as i32 - 72, 1), ACCENT, 0.55, 0.58);
        paint.line(
            &caption(browser.mode.prompt_label()),
            layout.prompt,
            size,
            MUTED,
            false,
            TextAlign::Left,
        );
        draw_saved_game_list(&mut paint, browser, layout.list);

        if let Some(node) = browser.node(EDIT)
            && let Ok(bounds) = gui.tree().screen_rect(node)
            && bounds.w > 0
            && bounds.h > 0
            && let Some(art) = renderer.headquarters_art.as_ref()
        {
            let editor = browser.edit();
            let text_bounds = bounds.outset(-3);
            let pixel_scale = placement.scale();
            let measure = |value: &str| {
                (art.font.width(value, size * pixel_scale, false) / pixel_scale).ceil() as u32
            };
            let (composition, caret) = platform.ime.open_composition().unwrap_or((&[], 0));
            let (editor, _) =
                editor.with_composition(composition, caret, text_bounds.w.max(0) as u32, measure);
            paint.panel(bounds);
            paint.line(
                &editor.painted_text(),
                text_bounds,
                size,
                WHITE,
                false,
                TextAlign::Left,
            );
            if editor.focused && browser.caret_visible() {
                let prefix = editor.painted_range(editor.first_visible_unit, editor.caret);
                let x =
                    text_bounds.x + (measure(&prefix) as i32).min(text_bounds.w.saturating_sub(1));
                paint.fill(
                    RectPx::new(x, text_bounds.y + 1, 1, text_bounds.h - 2),
                    ACCENT,
                    1.0,
                    0.30,
                );
            }
        }

        for (id, label, enabled) in [
            (
                ACTION,
                browser.mode.action_label(),
                browser.action_enabled(),
            ),
            (
                CONVERT,
                ("JIM:ConvertSave", "Convert"),
                browser.convert_enabled(),
            ),
            (BACK, ("GUI:Back", "Back"), true),
        ] {
            if let Some(node) = browser.node(id) {
                paint.control(
                    gui,
                    node,
                    layout.scale,
                    &caption(label),
                    id == ACTION,
                    Some(enabled),
                );
            }
        }
        if let Some(help) = browser.hovered_help() {
            paint.help(&process_assets.csf_text(help), layout.blank);
        }
    }
    paint.draw(
        renderer,
        encoder,
        destination,
        Scene::Frontline,
        "JIMAO saved-game browser",
    );
    Ok(())
}
