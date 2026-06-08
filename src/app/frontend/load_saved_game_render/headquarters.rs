use std::path::PathBuf;

use jimao_gui::shell::list::{ListMetrics, ShellListGeometry};

use super::EDIT_FONT_PIXELS;
use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, Scene, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::i18n::tr;
use crate::render::batch::SpriteInstance;
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};
use crate::ui::skirmish_shell::saved_seed_browser::{ACTION, BACK, BROWSER_DIALOG, CONVERT};
use crate::ui::skirmish_shell::{SavedSeedBrowserState, SavedSeedLayout, SavedSeedMode};

const WHITE: [f32; 3] = [0.93, 0.97, 0.94];
const MUTED: [f32; 3] = [0.66, 0.75, 0.72];
const TEAL: [f32; 3] = [0.42, 0.83, 0.72];
const INK: [f32; 3] = [0.04, 0.13, 0.11];
const TEXT: f32 = 0.42;

type Button = (RectPx, ButtonTone, [f32; 3], f32);

#[derive(Default)]
struct Page {
    fills: Vec<SpriteInstance>,
    text: Vec<SpriteInstance>,
    buttons: Vec<Button>,
    prompt_buttons: Vec<Button>,
}

fn style(pixels: f32, color: [f32; 3], align: TextAlign, bold: bool, depth: f32) -> TextStyle {
    TextStyle {
        pixels,
        bold,
        align,
        color,
        depth,
    }
}

fn row_fields(row: RectPx, pad: i32, time: i32) -> (RectPx, RectPx) {
    let content = RectPx::new(row.x + pad, row.y, (row.w - 2 * pad).max(0), row.h);
    let date_w = time.min(content.w);
    let name_w = content.w - date_w;
    (
        RectPx::new(content.x, content.y, (name_w - pad).max(0), content.h),
        RectPx::new(content.x + name_w, content.y, date_w, content.h),
    )
}

fn paint_list(
    page: &mut Page,
    art: &HeadquartersArt,
    layout: &SavedSeedLayout,
    browser: &SavedSeedBrowserState<PathBuf>,
    pointer: (i32, i32),
) {
    let scale = layout.scale.factor();
    let pad = (10.0 * scale).round().max(2.0) as i32;
    let geometry = ShellListGeometry::new(
        layout.list,
        browser.entries.len(),
        browser.top(),
        ListMetrics::scaled(layout.scale),
    );
    let content = geometry.content;
    let row_h = geometry.metrics.row_h;
    let header = RectPx::new(content.x, content.y - row_h, content.w, row_h);
    let time_w = content.w * 39 / 100;
    let (name, time) = row_fields(header, pad, time_w);
    page.fills
        .push(quad(header.outset(1), 0.66, [0.08, 0.18, 0.16], 1.0));
    page.fills.push(quad(
        RectPx::new(header.x, header.y, header.w, 1),
        0.60,
        TEAL,
        0.8,
    ));
    page.text.extend(art.font.line(
        &tr("JIM:HqSaveColumn"),
        name,
        style(13.0 * scale, WHITE, TextAlign::Left, true, TEXT),
    ));
    page.text.extend(art.font.line(
        &tr("JIM:HqSaveModified"),
        time,
        style(13.0 * scale, WHITE, TextAlign::Right, true, TEXT),
    ));

    if browser.entries.is_empty() {
        page.text.extend(art.font.line(
            &tr("JIM:HqSaveListEmpty"),
            content.outset(-pad),
            style(15.0 * scale, MUTED, TextAlign::Center, false, TEXT),
        ));
    }

    let top = browser.top().min(geometry.max_top);
    let selected = browser.selected();
    let hovered = browser
        .prompt
        .is_none()
        .then(|| geometry.row_at(browser.entries.len(), top, pointer.0, pointer.1))
        .flatten();
    for (visible, entry) in browser
        .entries
        .iter()
        .skip(top)
        .take(geometry.visible_rows)
        .enumerate()
    {
        let index = top + visible;
        let row = geometry.row(visible);
        let current = selected == Some(index);
        let hot = hovered == Some(index);
        if current || hot {
            let (tint, alpha) = if current {
                ([0.12, 0.31, 0.26], 1.0)
            } else {
                ([0.12, 0.24, 0.21], 0.8)
            };
            page.fills.push(quad(row, 0.62, tint, alpha));
        }
        if current {
            page.fills.push(quad(
                RectPx::new(row.x, row.y, (2.0 * scale).round().max(1.0) as i32, row.h),
                0.58,
                TEAL,
                1.0,
            ));
        }
        let (name, time) = row_fields(row, pad, time_w);
        let (date, clock) =
            crate::util::native_file_time::format_file_time_parts(entry.last_write_time)
                .unwrap_or_default();
        let modified = format!("{date} {clock}");
        let name_color = if entry.loadable || current {
            WHITE
        } else {
            MUTED
        };
        page.text.extend(art.font.line(
            &entry.description.display_text(),
            name,
            style(14.0 * scale, name_color, TextAlign::Left, current, TEXT),
        ));
        page.text.extend(art.font.line(
            modified.trim(),
            time,
            style(13.0 * scale, MUTED, TextAlign::Right, false, TEXT),
        ));
    }

    if let (Some(bar), Some(thumb)) = (geometry.scrollbar, geometry.thumb) {
        page.fills.push(quad(bar, 0.62, [0.12, 0.19, 0.17], 1.0));
        page.fills.push(quad(thumb.outset(-1), 0.54, TEAL, 0.72));
        let h = geometry.metrics.arrow_h;
        let arrows = [("▲", bar.y), ("▼", bar.y + bar.h - h)];
        for (text, y) in arrows {
            page.text.extend(art.font.line(
                text,
                RectPx::new(bar.x, y, bar.w, h),
                style(9.0 * scale, WHITE, TextAlign::Center, false, TEXT),
            ));
        }
    }
}

fn paint_name_edit(
    page: &mut Page,
    art: &HeadquartersArt,
    layout: &SavedSeedLayout,
    browser: &SavedSeedBrowserState<PathBuf>,
    platform: &PlatformState,
) {
    let Some(bounds) = layout.name_edit else {
        return;
    };
    let scale = layout.scale.factor();
    let pixels = EDIT_FONT_PIXELS * scale;
    let mut edit = browser.edit();
    let area = bounds.outset(-((4.0 * scale).round().max(1.0) as i32));
    let measure = |text: &str| art.font.width(text, pixels, false).ceil() as u32;
    let composition = edit
        .focused
        .then(|| platform.ime.open_composition())
        .flatten();
    let mut composing_units = None;
    if let Some((units, cursor)) = composition {
        let (view, range) = edit.with_composition(units, cursor, area.w.max(0) as u32, measure);
        edit = view;
        composing_units = Some(range);
    }
    let border = if edit.focused { TEAL } else { MUTED };
    page.fills.push(quad(bounds, 0.65, border, 0.8));
    page.fills
        .push(quad(bounds.outset(-1), 0.60, [0.05, 0.13, 0.11], 1.0));
    page.text.extend(art.font.line(
        &edit.painted_text(),
        area,
        style(pixels, WHITE, TextAlign::Left, false, TEXT),
    ));
    let unit_x = |unit| {
        let prefix = edit.painted_range(edit.first_visible_unit, unit);
        area.x + (measure(&prefix) as i32).min(area.w.max(0))
    };
    if let Some(range) = composing_units {
        let start = unit_x(range.start);
        let end = unit_x(range.end);
        page.fills.push(quad(
            RectPx::new(start, area.y + area.h - 1, end - start, 1),
            0.44,
            TEAL,
            1.0,
        ));
    }
    if edit.focused && (composition.is_some() || browser.caret_visible()) && area.w > 0 {
        let x = unit_x(edit.caret).min(area.x + area.w - 1);
        page.fills.push(quad(
            RectPx::new(x, area.y + 1, 1, (area.h - 2).max(0)),
            0.38,
            TEAL,
            1.0,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    platform: &PlatformState,
    renderer: &RendererState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    art: &HeadquartersArt,
    layout: &SavedSeedLayout,
    browser: &SavedSeedBrowserState<PathBuf>,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    let scale = layout.scale.factor();
    let screen = RectPx::new(
        0,
        0,
        destination.width() as i32,
        destination.height() as i32,
    );
    let buttons_x = layout.action.x - (18.0 * scale).round() as i32;
    let rail = RectPx::new(buttons_x, 0, (screen.w - buttons_x).max(0), screen.h);
    let list = layout.list;
    let heading = RectPx::new(
        list.x,
        (list.y - (76.0 * scale).round() as i32).max(0),
        list.w,
        (45.0 * scale).round() as i32,
    );
    let title = if browser.is_naming_conversion() {
        tr("JIM:SaveConvertedGame")
    } else {
        tr("JIM:HqSaves")
    };
    let mut page = Page::default();
    page.text.extend(art.font.line(
        &title,
        heading,
        style(29.0 * scale, WHITE, TextAlign::Left, true, TEXT),
    ));
    paint_list(
        &mut page,
        art,
        layout,
        browser,
        match_state.input.cursor_px(),
    );
    paint_name_edit(&mut page, art, layout, browser, platform);

    let (key, fallback) = browser.mode.action_label();
    let action = if browser.mode == SavedSeedMode::Delete {
        process_assets.csf_label(key, fallback)
    } else {
        tr(key)
    };
    let controls = [
        (
            ACTION,
            Some(layout.action),
            action,
            browser.action_enabled(),
            true,
        ),
        (
            CONVERT,
            layout.convert,
            tr("JIM:ConvertSave"),
            browser.convert_enabled(),
            false,
        ),
        (BACK, Some(layout.back), tr("GUI:Back"), true, false),
    ];
    for (id, bounds, label, enabled, primary) in controls {
        let Some(bounds) = bounds else { continue };
        let hot = browser.prompt.is_none()
            && (browser.ui.hovered_node_in(BROWSER_DIALOG) == browser.node(id)
                || browser.ui.focused_control(BROWSER_DIALOG) == Some(id));
        let tone = if primary && enabled {
            ButtonTone::Primary
        } else {
            ButtonTone::Secondary
        };
        let tint = if !enabled {
            [0.65, 0.72, 0.69]
        } else if browser.pressed(id) {
            [0.81; 3]
        } else if hot {
            [1.18; 3]
        } else {
            [1.0; 3]
        };
        page.buttons
            .push((bounds, tone, tint, if enabled { 1.0 } else { 0.55 }));
        let color = if !enabled {
            MUTED
        } else if primary {
            INK
        } else {
            WHITE
        };
        page.text.extend(art.font.line(
            &label,
            bounds.outset(-3),
            style(16.0 * scale, color, TextAlign::Center, true, TEXT),
        ));
    }

    if let Some(prompt) = &browser.prompt {
        let shell_box = prompt.shell_box();
        let parts = shell_box.parts(screen.w, screen.h, RETAIL_SCALE);
        page.fills.push(quad(screen, 0.30, [0.0; 3], 0.58));
        page.fills
            .push(quad(parts.dialog, 0.21, [0.05, 0.12, 0.10], 1.0));
        page.text.extend(art.font.paragraph(
            &shell_box.body,
            parts.body.outset(-8),
            style(
                16.0 * parts.scale.factor(),
                WHITE,
                TextAlign::Center,
                false,
                0.12,
            ),
        ));
        for (index, button) in shell_box.buttons.iter().enumerate() {
            let Some(bounds) = parts.rect_of(button.id) else {
                continue;
            };
            let tone = if index == 0 {
                ButtonTone::Primary
            } else {
                ButtonTone::Secondary
            };
            let color = if index == 0 { INK } else { WHITE };
            let tint = if browser.pressed(button.id) {
                [0.8; 3]
            } else {
                [1.0; 3]
            };
            page.prompt_buttons.push((bounds, tone, tint, 1.0));
            page.text.extend(art.font.line(
                &button.caption,
                bounds.outset(-3),
                style(
                    15.0 * parts.scale.factor(),
                    color,
                    TextAlign::Center,
                    true,
                    0.12,
                ),
            ));
        }
    }

    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    let draws = [
        art.backdrop(Scene::Campaign, screen, 1.0, 0.99),
        art.panel(screen, 0.4, 0.94),
        art.panel(rail, 0.88, 0.76),
        art.panel(list, 0.94, 0.73),
        TexturedDraw {
            texture: &art.fill,
            instances: page.fills,
        },
        art.buttons(page.buttons, 0.50),
        art.buttons(page.prompt_buttons, 0.15),
        TexturedDraw {
            texture: art.font.atlas(),
            instances: page.text,
        },
    ];
    encode_sprite_pass(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (&view, &renderer.depth_view),
        "Headquarters saved games",
        &draws,
    );
}
