use jimao_gui::shell::list::ShellListGeometry;
use jimao_gui::{Gui, NodeId, Prop, Value};

use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, Scene, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::frontend::state::FrontendState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::i18n::tr;
use crate::render::batch::SpriteInstance;
use crate::ui::mods_shell::{self, ModsLayout, PAGE};
use crate::ui::movies_credits_shell::find_family_list;
use crate::ui::shell::geom::RectPx;

const PANEL: [f32; 3] = [0.048, 0.083, 0.073];
const INK: [f32; 3] = [0.033, 0.064, 0.057];
const WHITE: [f32; 3] = [0.92, 0.96, 0.94];
const MUTED: [f32; 3] = [0.66, 0.75, 0.71];
const ACCENT: [f32; 3] = [0.47, 0.86, 0.75];
const EDGE: [f32; 3] = [0.24, 0.39, 0.34];

#[derive(Default)]
struct Layer {
    fills: Vec<SpriteInstance>,
    labels: Vec<SpriteInstance>,
}

impl Layer {
    fn fill(&mut self, rect: RectPx, rgb: [f32; 3], alpha: f32) {
        if rect.w > 0 && rect.h > 0 {
            self.fills.push(quad(rect, 0.40, rgb, alpha));
        }
    }

    fn frame(&mut self, rect: RectPx) {
        self.fill(rect, EDGE, 0.88);
        self.fill(inset(rect, 1, 1), PANEL, 0.98);
    }

    fn scroll(&mut self, geometry: ShellListGeometry) {
        let Some(bar) = geometry.scrollbar else {
            return;
        };
        self.fill(bar, INK, 0.97);
        self.fill(RectPx::new(bar.x, bar.y, 1, bar.h), EDGE, 0.9);
        let center = bar.x + bar.w / 2;
        let half_arrow = geometry.metrics.arrow_h / 2;
        for (y, up) in [
            (bar.y + half_arrow, true),
            (bar.y + bar.h - half_arrow, false),
        ] {
            for row in 0..=3 {
                let radius = if up { row } else { 3 - row };
                self.fill(
                    RectPx::new(center - radius, y - 2 + row, 2 * radius + 1, 1),
                    MUTED,
                    1.0,
                );
            }
        }
        if let Some(thumb) = geometry.thumb {
            self.fill(inset(thumb, 3, 2), ACCENT, 0.76);
        }
    }

    fn line(&mut self, art: &HeadquartersArt, text: &str, bounds: RectPx, spec: TextStyle) {
        self.labels.extend(art.font.line(text, bounds, spec));
    }

    fn paragraph(&mut self, art: &HeadquartersArt, text: &str, bounds: RectPx, spec: TextStyle) {
        self.labels.extend(art.font.paragraph(text, bounds, spec));
    }
}

fn inset(rect: RectPx, x: i32, y: i32) -> RectPx {
    RectPx::new(
        rect.x + x,
        rect.y + y,
        (rect.w - 2 * x).max(0),
        (rect.h - 2 * y).max(0),
    )
}

fn style(px: f32, color: [f32; 3], bold: bool, align: TextAlign) -> TextStyle {
    TextStyle {
        pixels: px,
        bold,
        align,
        color,
        depth: 0.14,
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

fn paint_list(
    layer: &mut Layer,
    art: &HeadquartersArt,
    frontend: &FrontendState,
    layout: &ModsLayout,
    cursor: (i32, i32),
    pixels: f32,
) {
    layer.frame(layout.list);
    let controller = &frontend.shell_controller;
    let gui = controller.gui();
    let (Some(rows), Some(node)) = (
        frontend.mods.page.as_ref(),
        find_family_list(controller, PAGE.dialog),
    ) else {
        return;
    };
    let (Some(geometry), Some(view)) = (gui.list_geometry(node), gui.list_view(node)) else {
        return;
    };
    let hover = gui.list_row_at(node, cursor.0, cursor.1);
    for (index, item) in rows
        .iter()
        .enumerate()
        .skip(view.top)
        .take(geometry.visible_rows)
    {
        let row = geometry.row(index - view.top);
        let selected = view.selected == Some(index);
        if selected || hover == Some(index) {
            layer.fill(row, ACCENT, if selected { 0.27 } else { 0.13 });
        }
        let name = inset(row, 7, 0);
        let text_px = pixels.min(row.h as f32 * 0.83);
        if frontend.mods.in_use(item) {
            let status = tr("JIM:ModInUse");
            let status_width =
                (art.font.width(&status, text_px, false).ceil() as i32 + 6).min(name.w / 2);
            let label = RectPx::new(name.x, name.y, (name.w - status_width - 7).max(0), name.h);
            let status_rect =
                RectPx::new(name.x + name.w - status_width, name.y, status_width, name.h);
            layer.line(
                art,
                &item.title(),
                label,
                style(text_px, WHITE, selected, TextAlign::Left),
            );
            layer.line(
                art,
                &status,
                status_rect,
                style(text_px, ACCENT, false, TextAlign::Right),
            );
        } else {
            layer.line(
                art,
                &item.title(),
                name,
                style(text_px, WHITE, selected, TextAlign::Left),
            );
        }
    }
    layer.scroll(geometry);
}

pub(super) fn render(
    _platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    layout: &ModsLayout,
    cursor: (i32, i32),
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    let Some(art) = renderer.headquarters_art.as_ref() else {
        return;
    };
    let controller = &frontend.shell_controller;
    let Some(root) = controller.root_in(PAGE.dialog) else {
        return;
    };
    let gui = controller.gui();
    let viewport = RectPx::new(
        0,
        0,
        destination.width() as i32,
        destination.height() as i32,
    );
    let panel_x = layout.page.right_panel.top.x;
    let rail = RectPx::new(panel_x, 0, (viewport.w - panel_x).max(0), viewport.h);
    let pixels = (14.0 * layout.page.scale.factor()).clamp(12.0, 25.0);
    let mut layer = Layer::default();
    let mut buttons = Vec::new();
    layer.fill(RectPx::new(panel_x, 0, 1, viewport.h), EDGE, 0.75);
    let title = inset(layout.page.title, 3, 0);
    layer.line(
        art,
        &tr(PAGE.title_key),
        title,
        style(
            (pixels * 1.7).min(title.h as f32 * 0.88),
            WHITE,
            true,
            TextAlign::Center,
        ),
    );
    let prompt = inset(layout.prompt, 1, 0);
    layer.line(
        art,
        &tr(mods_shell::PROMPT_KEY),
        prompt,
        style(pixels, MUTED, false, TextAlign::Left),
    );
    paint_list(&mut layer, art, frontend, layout, cursor, pixels);
    if let Some(hint) = layout.rect_of(mods_shell::HINT_TEXT) {
        layer.paragraph(
            art,
            node_text(gui, root, mods_shell::HINT_TEXT),
            hint,
            style(pixels, MUTED, false, TextAlign::Left),
        );
    }
    layer.frame(layout.details);
    for (index, id) in mods_shell::DETAIL_TEXTS.into_iter().enumerate() {
        let Some(bounds) = layout.rect_of(id) else {
            continue;
        };
        let text = node_text(gui, root, id);
        let tint = match index {
            0 => WHITE,
            1 => ACCENT,
            _ => MUTED,
        };
        let spec = style(pixels, tint, index == 0, TextAlign::Left);
        if index >= 3 {
            layer.paragraph(art, text, bounds, spec);
        } else {
            layer.line(art, text, bounds, spec);
        }
    }

    for button in PAGE.stacked.iter().chain(std::iter::once(&PAGE.back)) {
        let (Some(bounds), Some(node)) = (
            layout.rect_of(button.id),
            gui.find_id(root, i32::from(button.id)),
        ) else {
            continue;
        };
        let enabled = !matches!(gui.get(node, Prop::Enabled), Ok(Some(Value::Bool(false))));
        let selected = gui.hovered() == Some(node) || gui.focused_control() == Some(node);
        let pressed = crate::ui::shell::page::captured_in(gui, root) == Some(node);
        let tone = if button.id == mods_shell::USE && enabled {
            ButtonTone::Primary
        } else {
            ButtonTone::Secondary
        };
        let tint = if pressed {
            [0.82; 3]
        } else if selected {
            [1.17; 3]
        } else {
            [1.0; 3]
        };
        buttons.push((bounds, tone, tint, if enabled { 1.0 } else { 0.52 }));
        let label = if button.id == mods_shell::BACK {
            tr("JIM:HqBack")
        } else {
            tr(button.csf_key)
        };
        let color = if matches!(tone, ButtonTone::Primary) {
            INK
        } else {
            WHITE
        };
        let bounds = inset(bounds, 5, 2);
        layer.line(
            art,
            &label,
            bounds,
            style(pixels, color, true, TextAlign::Center),
        );
    }
    if let Some(key) = super::mods_status_key(controller) {
        let footer = inset(layout.page.status_help, 4, 0);
        layer.line(
            art,
            &tr(key),
            footer,
            style(pixels, MUTED, false, TextAlign::Center),
        );
    }

    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    let draws = vec![
        art.backdrop(Scene::Home, viewport, 1.0, 0.99),
        art.panel(viewport, 0.67, 0.85),
        art.panel(rail, 0.85, 0.68),
        TexturedDraw {
            texture: &art.fill,
            instances: layer.fills,
        },
        art.buttons(buttons, 0.28),
        TexturedDraw {
            texture: art.font.atlas(),
            instances: layer.labels,
        },
    ];
    #[cfg(target_os = "android")]
    let draws: Vec<_> = draws
        .into_iter()
        .chain(name_dialog(
            _platform, renderer, frontend, art, root, viewport, pixels,
        ))
        .collect();
    encode_sprite_pass(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (&view, &renderer.depth_view),
        "Headquarters mods",
        &draws,
    );
}

#[cfg(target_os = "android")]
fn name_dialog<'a>(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    art: &'a HeadquartersArt,
    root: NodeId,
    viewport: RectPx,
    pixels: f32,
) -> Vec<TexturedDraw<'a>> {
    let Some(mode) = &frontend.mods.name_dialog else {
        return Vec::new();
    };
    let gui = frontend.shell_controller.gui();
    let template = crate::ui::shell::modal::ShellBox::message(
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    );
    let layout = crate::app::frontend::shell_layout::shell_box_parts(&renderer.gpu, &template);
    let mut layer = Layer::default();
    layer.fill(viewport, [0.01, 0.02, 0.02], 0.73);
    layer.frame(layout.dialog);
    let hint = match mode {
        crate::app::mods::NameDialog::New => tr("JIM:ModNewNameHint"),
        crate::app::mods::NameDialog::Rename(_) => tr("JIM:ModRenameHint"),
    };
    let line_height = (pixels * 1.5).ceil() as i32;
    let prompt = RectPx::new(layout.body.x, layout.body.y, layout.body.w, line_height);
    layer.line(
        art,
        &hint,
        prompt,
        style(pixels, WHITE, true, TextAlign::Left),
    );

    let field = RectPx::new(
        prompt.x,
        prompt.y + line_height + 8,
        prompt.w,
        line_height + 8,
    );
    let text = inset(field, 7, 2);
    if let Some(node) = gui.find_id(root, i32::from(mods_shell::NAME_EDIT))
        && let Some(mut edit) = gui.edit_state(node)
    {
        let measure = |value: &str| art.font.width(value, pixels, false).ceil() as u32;
        let composition = platform.ime.open_composition().filter(|_| edit.focused);
        if let Some((units, cursor)) = composition {
            edit = edit
                .with_composition(units, cursor, text.w.max(0) as u32, measure)
                .0;
        }
        layer.fill(field, if edit.focused { ACCENT } else { EDGE }, 0.9);
        layer.fill(inset(field, 1, 1), INK, 1.0);
        layer.line(
            art,
            &edit.painted_text(),
            text,
            style(pixels, WHITE, false, TextAlign::Left),
        );
        if edit.focused
            && (composition.is_some() || frontend.shell_controller.caret_visible(node))
            && text.w > 0
        {
            let prefix = edit.painted_range(edit.first_visible_unit, edit.caret);
            let x = text.x + (measure(&prefix) as i32).min(text.w - 1);
            layer.fill(
                RectPx::new(x, text.y + 3, 1, (text.h - 6).max(0)),
                ACCENT,
                1.0,
            );
        }
    }
    let mut buttons = Vec::new();
    for (id, label, tone, color) in [
        (mods_shell::NAME_OK, tr("TXT_OK"), ButtonTone::Primary, INK),
        (
            mods_shell::NAME_CLOSE,
            tr("JIM:Close"),
            ButtonTone::Secondary,
            WHITE,
        ),
    ] {
        if let Some(bounds) = gui
            .find_id(root, i32::from(id))
            .and_then(|node| gui.tree().screen_rect(node).ok())
        {
            buttons.push((bounds, tone, [1.0; 3], 1.0));
            layer.line(
                art,
                &label,
                bounds,
                style(pixels, color, true, TextAlign::Center),
            );
        }
    }
    vec![
        TexturedDraw {
            texture: &art.fill,
            instances: layer.fills,
        },
        art.buttons(buttons, 0.28),
        TexturedDraw {
            texture: art.font.atlas(),
            instances: layer.labels,
        },
    ]
}
