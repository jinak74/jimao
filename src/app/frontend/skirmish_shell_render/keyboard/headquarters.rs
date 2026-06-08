use jimao_gui::shell::list::ShellListGeometry;
use jimao_gui::{Gui, NodeId, Prop, Value};

use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, Scene, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::input::keyboard::label;
use crate::app::renderer_state::RendererState;
use crate::i18n::tr;
use crate::render::batch::SpriteInstance;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::keyboard::{
    CAPTURE_TEXT, DESCRIPTION_TEXT, KEYBOARD_PAGE, KeyboardButton, KeyboardControl, KeyboardLayout,
    KeyboardState,
};

const INK: [f32; 3] = [0.033, 0.071, 0.064];
const PANEL: [f32; 3] = [0.052, 0.09, 0.081];
const EDGES: [f32; 3] = [0.22, 0.36, 0.32];
const ACCENT: [f32; 3] = [0.46, 0.84, 0.73];
const WHITE: [f32; 3] = [0.91, 0.96, 0.94];
const MUTED: [f32; 3] = [0.66, 0.75, 0.71];
const ERROR: [f32; 3] = [1.0, 0.73, 0.63];

#[derive(Default)]
struct Layer {
    shapes: Vec<SpriteInstance>,
    labels: Vec<SpriteInstance>,
}

impl Layer {
    fn fill(&mut self, bounds: RectPx, color: [f32; 3], alpha: f32) {
        if bounds.w > 0 && bounds.h > 0 {
            self.shapes.push(quad(bounds, 0.46, color, alpha));
        }
    }

    fn frame(&mut self, bounds: RectPx, fill: [f32; 3], focus: bool) {
        self.fill(bounds, if focus { ACCENT } else { EDGES }, 1.0);
        self.fill(inset(bounds, 1), fill, 1.0);
    }

    fn arrow(&mut self, bounds: RectPx, up: bool, color: [f32; 3]) {
        let x = bounds.x + bounds.w / 2;
        let y = bounds.y + bounds.h / 2 - 2;
        for row in 0..=3 {
            let radius = if up { row } else { 3 - row };
            self.fill(
                RectPx::new(x - radius, y + row, 2 * radius + 1, 1),
                color,
                1.0,
            );
        }
    }

    fn scroll(&mut self, geometry: ShellListGeometry) {
        let Some(bar) = geometry.scrollbar else {
            return;
        };
        let height = geometry.metrics.arrow_h;
        self.fill(bar, PANEL, 1.0);
        self.fill(RectPx::new(bar.x, bar.y, 1, bar.h), EDGES, 1.0);
        self.arrow(RectPx::new(bar.x, bar.y, bar.w, height), true, MUTED);
        self.arrow(
            RectPx::new(bar.x, bar.y + bar.h - height, bar.w, height),
            false,
            MUTED,
        );
        if let Some(thumb) = geometry.thumb {
            self.fill(inset(thumb, 3), ACCENT, 0.73);
        }
    }

    fn line(&mut self, art: &HeadquartersArt, text: &str, rect: RectPx, style: TextStyle) {
        self.labels.extend(art.font.line(text, rect, style));
    }

    fn draws<'a>(self, art: &'a HeadquartersArt) -> [TexturedDraw<'a>; 2] {
        [
            TexturedDraw {
                texture: &art.fill,
                instances: self.shapes,
            },
            TexturedDraw {
                texture: art.font.atlas(),
                instances: self.labels,
            },
        ]
    }
}

fn inset(rect: RectPx, pixels: i32) -> RectPx {
    RectPx::new(
        rect.x + pixels,
        rect.y + pixels,
        (rect.w - 2 * pixels).max(0),
        (rect.h - 2 * pixels).max(0),
    )
}

fn style(pixels: f32, bounds: RectPx, color: [f32; 3], bold: bool, align: TextAlign) -> TextStyle {
    TextStyle {
        pixels: pixels.min((bounds.h as f32 * 0.86).max(1.0)),
        bold,
        align,
        color,
        depth: 0.18,
    }
}

fn node_text(gui: &Gui, root: NodeId, id: u16) -> &str {
    match gui
        .find_id(root, i32::from(id))
        .and_then(|node| gui.get(node, Prop::Text).ok().flatten())
    {
        Some(Value::Text(value)) => value,
        _ => "",
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_list(
    layer: &mut Layer,
    art: &HeadquartersArt,
    dialog: &KeyboardState,
    root: NodeId,
    input: (i32, i32),
    layout: KeyboardLayout,
    pixels: f32,
) {
    let gui = dialog.ui.gui();
    let Some(node) = gui.find_id(root, i32::from(KeyboardControl::Commands.id())) else {
        return;
    };
    let Some(geometry) = gui.list_geometry(node) else {
        return;
    };
    let list = dialog.list();
    layer.frame(layout.commands, INK, gui.focused_control() == Some(node));
    let hot = gui.list_row_at(node, input.0, input.1);
    for (slot, row) in dialog
        .rows
        .iter()
        .enumerate()
        .skip(list.top)
        .take(geometry.visible_rows)
    {
        let Some(command) = dialog.commands.get(*row) else {
            continue;
        };
        let bounds = geometry.row(slot - list.top);
        if list.selected == Some(slot) {
            layer.fill(bounds, ACCENT, 0.24);
        } else if hot == Some(slot) {
            layer.fill(bounds, ACCENT, 0.13);
        }
        let text = RectPx::new(bounds.x + 7, bounds.y, (bounds.w - 14).max(0), bounds.h);
        layer.line(
            art,
            &command.name,
            text,
            style(
                pixels,
                text,
                WHITE,
                list.selected == Some(slot),
                TextAlign::Left,
            ),
        );
    }
    layer.scroll(geometry);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    renderer: &RendererState,
    dialog: &KeyboardState,
    layout: KeyboardLayout,
    input: (i32, i32),
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    let Some(art) = renderer.headquarters_art.as_ref() else {
        return;
    };
    let Some(root) = dialog.ui.root_in(KEYBOARD_PAGE.dialog) else {
        return;
    };
    let gui = dialog.ui.gui();
    let screen = RectPx::new(
        0,
        0,
        destination.width() as i32,
        destination.height() as i32,
    );
    let pixels = (14.0 * layout.scale.factor()).clamp(13.0, 25.0);
    let mut layer = Layer::default();
    let mut popup = Layer::default();

    let heading = layout.title;
    let title = tr(KEYBOARD_PAGE.title_key);
    layer.line(
        art,
        &title,
        heading,
        style(pixels * 1.65, heading, WHITE, true, TextAlign::Left),
    );
    for (key, bounds, _) in layout.labels {
        if key != "GUI:CustomizeKeyboard" {
            layer.line(
                art,
                &label(key),
                bounds,
                style(pixels, bounds, MUTED, true, TextAlign::Left),
            );
        }
    }

    let category = KeyboardControl::Category.id();
    let category_node = gui.find_id(root, i32::from(category));
    let category_focused = category_node.is_some_and(|node| gui.focused_control() == Some(node));
    layer.frame(
        layout.category,
        INK,
        dialog.category_open() || category_focused,
    );
    let arrow = jimao_gui::shell::combobox::combo_arrow_hit_rect(layout.category, layout.scale);
    layer.arrow(arrow, dialog.category_open(), ACCENT);
    let category_text = RectPx::new(
        layout.category.x + 7,
        layout.category.y,
        (arrow.x - layout.category.x - 11).max(0),
        layout.category.h,
    );
    layer.line(
        art,
        node_text(gui, root, category),
        category_text,
        style(pixels, category_text, WHITE, false, TextAlign::Left),
    );
    if let Some(drop) = category_node.and_then(|node| gui.combo_drop_down(node)) {
        let rows = drop.popup;
        popup.frame(rows.rect, INK, true);
        for index in rows.first..rows.first + rows.visible_rows {
            let (Some(bounds), Some(name)) = (rows.row_rect(index), dialog.categories.get(index))
            else {
                continue;
            };
            if drop.hot_row == Some(index) || dialog.category == index {
                popup.fill(
                    bounds,
                    ACCENT,
                    if drop.hot_row == Some(index) {
                        0.26
                    } else {
                        0.15
                    },
                );
            }
            let text = RectPx::new(bounds.x + 7, bounds.y, (bounds.w - 14).max(0), bounds.h);
            popup.line(
                art,
                name,
                text,
                style(pixels, text, WHITE, false, TextAlign::Left),
            );
        }
        popup.scroll(rows.scroll_geometry());
    }

    paint_list(&mut layer, art, dialog, root, input, layout, pixels);
    layer.frame(layout.group, PANEL, false);
    let description = inset(layout.description, 4);
    layer.labels.extend(art.font.paragraph(
        node_text(gui, root, DESCRIPTION_TEXT),
        description,
        style(pixels, description, WHITE, false, TextAlign::Left),
    ));
    layer.frame(layout.capture, INK, dialog.capture_focused());
    for (id, bounds, color, align) in [
        (
            CAPTURE_TEXT,
            inset(layout.capture, 3),
            ACCENT,
            TextAlign::Center,
        ),
        (
            KeyboardControl::CurrentShortcut.id(),
            layout.current_shortcut,
            WHITE,
            TextAlign::Left,
        ),
        (
            KeyboardControl::CurrentOwner.id(),
            layout.current_owner,
            WHITE,
            TextAlign::Left,
        ),
        (
            KeyboardControl::Error.id(),
            layout.error,
            ERROR,
            TextAlign::Left,
        ),
    ] {
        layer.line(
            art,
            node_text(gui, root, id),
            bounds,
            style(pixels, bounds, color, false, align),
        );
    }

    let mut buttons = Vec::new();
    for (button, key) in [
        (KeyboardButton::Back, "GUI:Back"),
        (KeyboardButton::Assign, "GUI:Assign"),
        (KeyboardButton::ResetAll, "GUI:ResetAll"),
    ] {
        let id = KeyboardControl::Button(button).id();
        let Some(node) = gui.find_id(root, i32::from(id)) else {
            continue;
        };
        let bounds = layout.button(button);
        let enabled = !matches!(gui.get(node, Prop::Enabled), Ok(Some(Value::Bool(false))));
        let active = gui.hovered() == Some(node) || gui.focused_control() == Some(node);
        let pressed = crate::ui::shell::page::captured_in(gui, root) == Some(node);
        let tone = if button == KeyboardButton::Assign && enabled {
            ButtonTone::Primary
        } else {
            ButtonTone::Secondary
        };
        let tint = if pressed {
            [0.82; 3]
        } else if active {
            [1.18; 3]
        } else {
            [1.0; 3]
        };
        buttons.push((bounds, tone, tint, if enabled { 1.0 } else { 0.55 }));
        let bounds = inset(bounds, 4);
        let color = if matches!(tone, ButtonTone::Primary) {
            INK
        } else {
            WHITE
        };
        layer.line(
            art,
            &label(key),
            bounds,
            style(pixels, bounds, color, true, TextAlign::Center),
        );
    }
    if let Some(help) = crate::app::input::dialog_page::help(&dialog.ui, None) {
        layer.line(
            art,
            &label(help),
            layout.footer,
            style(pixels, layout.footer, MUTED, false, TextAlign::Left),
        );
    }

    let [controls, labels] = layer.draws(art);
    let [popup_surface, popup_text] = popup.draws(art);
    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    let draws = [
        art.backdrop(Scene::Home, screen, 1.0, 0.99),
        art.panel(screen, 0.88, 0.82),
        controls,
        art.buttons(buttons, 0.30),
        labels,
        popup_surface,
        popup_text,
    ];
    encode_sprite_pass(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (&view, &renderer.depth_view),
        "Headquarters keyboard shortcuts",
        &draws,
    );
}
