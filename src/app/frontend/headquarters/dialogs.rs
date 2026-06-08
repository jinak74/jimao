use jimao_gui::shell::list::ListScrollPart;
use jimao_gui::{NodeId, NodeKind, Prop, Value};

use crate::app::AppState;
use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::render::batch::SpriteInstance;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::menu_page;
use crate::ui::shell::modal::BoxParts;

const LIGHT: [f32; 3] = [0.91, 0.96, 0.92];
const TEAL: [f32; 3] = [0.47, 0.98, 0.83];
const INK: [f32; 3] = [0.04, 0.11, 0.09];

pub(super) fn sync(state: &mut AppState) -> Option<BoxParts> {
    let message = state.frontend.shell_message_box.as_ref()?;
    let parts = crate::app::frontend::shell_layout::shell_box_parts(
        &state.renderer.gpu,
        &message.shell_box,
    );
    menu_page::sync_box(
        &mut state.frontend.shell_controller,
        &message.shell_box,
        &parts,
    );
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    crate::app::shell_mod_import::sync(&state.renderer, &mut state.frontend);
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    crate::app::updater::notes::sync(&state.renderer.gpu, &mut state.frontend);
    Some(parts)
}

pub(super) fn draws<'a>(
    state: &AppState,
    art: &'a HeadquartersArt,
    parts: &BoxParts,
    window: RectPx,
) -> Vec<TexturedDraw<'a>> {
    let Some(message) = state.frontend.shell_message_box.as_ref() else {
        return Vec::new();
    };
    let model = &message.shell_box;
    let controller = &state.frontend.shell_controller;
    let gui = controller.gui();
    let root = controller.root_in(model.dialog);
    let mut shapes = vec![quad(
        RectPx::new(parts.dialog.x, parts.dialog.y, parts.dialog.w, 2),
        0.05,
        TEAL,
        0.72,
    )];
    let text_size = (parts.body.w as f32 * 0.039).clamp(13.0, 21.0);
    let mut buttons = Vec::new();
    let mut text = art.font.paragraph(
        &model.body,
        parts.body,
        TextStyle {
            pixels: text_size,
            bold: false,
            align: TextAlign::Left,
            color: LIGHT,
            depth: 0.02,
        },
    );
    if let Some(root) = root {
        draw_lists(state, art, root, parts.dialog, &mut shapes, &mut text);
    }
    let pressed = menu_page::pressed_id(controller, model.dialog);
    let hovered = menu_page::hovered_id(controller, model.dialog);
    for (index, button) in model.buttons.iter().enumerate() {
        let Some(bounds) = parts
            .rect_of(button.id)
            .filter(|bounds| bounds.w > 0 && bounds.h > 0)
        else {
            continue;
        };
        let focused = root
            .and_then(|root| gui.find_id(root, i32::from(button.id)))
            .is_some_and(|node| Some(node) == gui.focus());
        let tint = if pressed == Some(button.id) {
            [0.8; 3]
        } else if hovered == Some(button.id) || focused {
            [1.24; 3]
        } else {
            [1.0; 3]
        };
        let primary = index == 0 && button.enabled;
        let tone = if primary {
            ButtonTone::Primary
        } else {
            ButtonTone::Secondary
        };
        buttons.push((bounds, tone, tint, if button.enabled { 1.0 } else { 0.58 }));
        text.extend(art.font.line(
            &button.caption,
            inset(bounds, 5, 0),
            TextStyle {
                pixels: (bounds.h as f32 * 0.40).clamp(13.0, 19.0),
                bold: true,
                align: TextAlign::Center,
                color: if primary { INK } else { LIGHT },
                depth: 0.02,
            },
        ));
    }
    if let Some(root) = root
        && let Some(edit) = model.edit
        && let Some(node) = gui.find_id(root, i32::from(edit.id))
        && let (Ok(bounds), Some(editor)) = (gui.tree().screen_rect(node), gui.edit_state(node))
    {
        shapes.push(quad(bounds, 0.05, TEAL, 0.56));
        shapes.push(quad(inset(bounds, 1, 1), 0.04, INK, 1.0));
        let bounds = inset(bounds, 7, 0);
        let pixels = (bounds.h as f32 * 0.54).clamp(13.0, 20.0);
        let measure = |value: &str| art.font.width(value, pixels, false).ceil() as u32;
        let (composition, caret) = state.platform.ime.open_composition().unwrap_or((&[], 0));
        let (editor, _) = editor.with_composition(
            composition,
            caret,
            bounds.w.saturating_sub(2).max(0) as u32,
            measure,
        );
        let full = editor.painted_text();
        let value_width = measure(&full) as i32;
        let paint = RectPx::new(bounds.x, bounds.y, bounds.w.max(value_width), bounds.h);
        let mut glyphs = art.font.line(
            &full,
            paint,
            TextStyle {
                pixels,
                bold: false,
                align: TextAlign::Left,
                color: LIGHT,
                depth: 0.02,
            },
        );
        glyphs.retain_mut(|glyph| {
            let remain = (bounds.x + bounds.w) as f32 - glyph.position[0];
            if remain <= 0.0 {
                return false;
            }
            if remain < glyph.size[0] {
                glyph.uv_size[0] *= remain / glyph.size[0];
                glyph.size[0] = remain;
            }
            true
        });
        text.extend(glyphs);
        if editor.focused {
            let at = measure(&editor.painted_range(editor.first_visible_unit, editor.caret)) as i32;
            let cursor = bounds.x + at.min(bounds.w.saturating_sub(1));
            let half_height = (pixels / 2.0).round() as i32;
            shapes.push(quad(
                RectPx::new(
                    cursor,
                    bounds.y + bounds.h / 2 - half_height,
                    1,
                    half_height * 2,
                ),
                0.015,
                TEAL,
                1.0,
            ));
        }
    }
    vec![
        TexturedDraw {
            texture: &art.fill,
            instances: vec![quad(window, 0.09, [0.0; 3], 0.64)],
        },
        art.panel(parts.dialog, 0.99, 0.07),
        TexturedDraw {
            texture: &art.fill,
            instances: shapes,
        },
        art.buttons(buttons, 0.035),
        TexturedDraw {
            texture: art.font.atlas(),
            instances: text,
        },
    ]
}

fn draw_lists(
    state: &AppState,
    art: &HeadquartersArt,
    root: NodeId,
    clip: RectPx,
    shapes: &mut Vec<SpriteInstance>,
    text: &mut Vec<SpriteInstance>,
) {
    let gui = state.frontend.shell_controller.gui();
    let Ok(children) = gui.tree().children(root) else {
        return;
    };
    let pointer = state.match_state.input.pointer_in_window();
    for &node in children {
        if gui.tree().kind(node) != Ok(NodeKind::List)
            || matches!(gui.get(node, Prop::Visible), Ok(Some(Value::Bool(false))))
        {
            continue;
        }
        let (Some(geometry), Some(view), Ok(Some(Value::Items(items)))) = (
            gui.list_geometry(node),
            gui.list_view(node),
            gui.get(node, Prop::Items),
        ) else {
            continue;
        };

        let mut fill = |bounds: RectPx, depth, color, alpha| {
            let bounds = bounds.intersect(clip);
            if bounds.w > 0 && bounds.h > 0 {
                shapes.push(quad(bounds, depth, color, alpha));
            }
        };
        let focused = gui.focused_control() == Some(node);
        fill(
            geometry.outer,
            0.06,
            TEAL,
            if focused { 0.86 } else { 0.40 },
        );
        fill(inset(geometry.outer, 1, 1), 0.055, INK, 1.0);

        let hovered = pointer
            .filter(|_| gui.hovered() == Some(node))
            .and_then(|(x, y)| gui.list_row_at(node, x as i32, y as i32));
        let pixels = (geometry.metrics.row_h as f32 * 0.70).clamp(10.0, 18.0);
        let pad = (geometry.metrics.row_h / 3).max(2);
        for (visible, item) in items
            .iter()
            .skip(view.top)
            .take(geometry.visible_rows)
            .enumerate()
        {
            let index = view.top + visible;
            let row = geometry.row(visible);
            let selected = view.selected == Some(index);
            if selected || hovered == Some(index) {
                fill(row, 0.045, TEAL, if selected { 0.25 } else { 0.13 });
            }
            if selected {
                fill(RectPx::new(row.x, row.y, 2, row.h), 0.04, TEAL, 0.92);
            }
            text.extend(art.font.line(
                item,
                inset(row, pad, 0).intersect(clip),
                TextStyle {
                    pixels,
                    bold: selected,
                    align: TextAlign::Left,
                    color: LIGHT,
                    depth: 0.02,
                },
            ));
        }

        if let (Some(bar), Some(thumb)) = (geometry.scrollbar, geometry.thumb) {
            fill(bar, 0.05, [0.07, 0.16, 0.13], 1.0);
            fill(inset(thumb, 2, 1), 0.04, TEAL, 0.74);
            let arrow_h = geometry.metrics.arrow_h;
            for (part, label, y) in [
                (ListScrollPart::Up, "▲", bar.y),
                (ListScrollPart::Down, "▼", bar.y + bar.h - arrow_h),
            ] {
                let bounds = RectPx::new(bar.x, y, bar.w, arrow_h)
                    .intersect(bar)
                    .intersect(clip);
                if view.pressed == Some(part) {
                    fill(bounds, 0.045, TEAL, 0.28);
                }
                text.extend(art.font.line(
                    label,
                    bounds,
                    TextStyle {
                        pixels: pixels * 0.75,
                        bold: false,
                        align: TextAlign::Center,
                        color: LIGHT,
                        depth: 0.02,
                    },
                ));
            }
        }
    }
}

fn inset(rect: RectPx, x: i32, y: i32) -> RectPx {
    RectPx::new(
        rect.x + x,
        rect.y + y,
        (rect.w - x * 2).max(0),
        (rect.h - y * 2).max(0),
    )
}
