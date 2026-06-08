use jimao_gui::shell::combobox::combo_face_rect;
use jimao_gui::shell::list::ShellListGeometry;
use jimao_gui::shell::trackbar::THUMB_W;
use jimao_gui::{Gui, NodeId, NodeKind, Prop, Value};

use crate::app::frontend::headquarters_art::{ButtonTone, HeadquartersArt, Scene, quad};
use crate::app::frontend::headquarters_typography::{TextAlign, TextStyle};
use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
use crate::app::renderer_state::RendererState;
use crate::render::batch::SpriteInstance;
use crate::ui::shell::geom::{RectPx, ShellScale};
use crate::ui::sidebar::SidebarFrame;

pub(in crate::app::frontend::skirmish_shell_render) const WHITE: [f32; 3] = [0.91, 0.96, 0.93];
pub(in crate::app::frontend::skirmish_shell_render) const MUTED: [f32; 3] = [0.66, 0.76, 0.71];
pub(in crate::app::frontend::skirmish_shell_render) const ACCENT: [f32; 3] = [0.53, 0.86, 0.75];
pub(in crate::app::frontend::skirmish_shell_render) const PANEL: [f32; 3] = [0.038, 0.075, 0.068];
const DARK: [f32; 3] = [0.028, 0.050, 0.043];
const EDGE: [f32; 3] = [0.22, 0.34, 0.30];
const FACE: [f32; 3] = [0.084, 0.17, 0.135];

pub(in crate::app::frontend::skirmish_shell_render) struct Surface<'a> {
    art: &'a HeadquartersArt,
    screen: RectPx,
    placement: Option<SidebarFrame>,
    pub(in crate::app::frontend::skirmish_shell_render) font_size: f32,
    shapes: Vec<SpriteInstance>,
    buttons: Vec<(RectPx, ButtonTone, [f32; 3], f32)>,
    labels: Vec<SpriteInstance>,
    popup_shapes: Vec<SpriteInstance>,
    popup_labels: Vec<SpriteInstance>,
}

impl<'a> Surface<'a> {
    pub(in crate::app::frontend::skirmish_shell_render) fn new(
        renderer: &'a RendererState,
        placement: Option<SidebarFrame>,
        font_size: f32,
    ) -> Option<Self> {
        let config = &renderer.gpu.config;
        Some(Self {
            art: renderer.headquarters_art.as_ref()?,
            screen: RectPx::new(0, 0, config.width as i32, config.height as i32),
            placement,
            font_size,
            shapes: Vec::new(),
            buttons: Vec::new(),
            labels: Vec::new(),
            popup_shapes: Vec::new(),
            popup_labels: Vec::new(),
        })
    }

    fn place(&self, rect: RectPx) -> RectPx {
        let Some(frame) = self.placement else {
            return rect;
        };
        let (x, y) = frame.layout_origin();
        let scale = frame.scale();
        let left = (x + rect.x as f32 * scale).round() as i32;
        let top = (y + rect.y as f32 * scale).round() as i32;
        let right = (x + (rect.x + rect.w) as f32 * scale).round() as i32;
        let bottom = (y + (rect.y + rect.h) as f32 * scale).round() as i32;
        RectPx::new(left, top, right - left, bottom - top)
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn panel(&mut self, rect: RectPx) {
        self.fill(rect, EDGE, 0.76, 0.66);
        self.fill(rect.outset(-1), PANEL, 0.95, 0.65);
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn fill(&mut self, rect: RectPx, color: [f32; 3], alpha: f32, depth: f32) {
        if rect.w > 0 && rect.h > 0 {
            self.shapes.push(quad(self.place(rect), depth, color, alpha));
        }
    }

    fn style(&self, rect: RectPx, size: f32, color: [f32; 3], bold: bool, align: TextAlign, depth: f32) -> TextStyle {
        let scale = self.placement.map_or(1.0, SidebarFrame::scale);
        TextStyle {
            pixels: (size * scale).min(rect.h as f32 * 0.88).max(1.0),
            color,
            bold,
            align,
            depth,
        }
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn line(&mut self, text: &str, bounds: RectPx, size: f32, color: [f32; 3], bold: bool, align: TextAlign) {
        if bounds.w > 0 && bounds.h > 0 {
            let rect = self.place(bounds);
            let style = self.style(rect, size, color, bold, align, 0.32);
            self.labels.extend(self.art.font.line(text, rect, style));
        }
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn heading(&mut self, text: &str, bounds: RectPx) {
        self.line(text, bounds, self.font_size * 1.9, WHITE, true, TextAlign::Left);
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn help(&mut self, text: &str, bounds: RectPx) {
        if bounds.w > 0 && bounds.h > 0 && !text.is_empty() {
            let rect = self.place(bounds);
            let style = self.style(rect, self.font_size, MUTED, false, TextAlign::Left, 0.32);
            self.labels.extend(self.art.font.paragraph(text, rect, style));
        }
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn button(&mut self, text: &str, rect: RectPx, enabled: bool, selected: bool, hot: bool, pressed: bool) {
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let selected = selected && enabled;
        let tint = match (enabled, pressed, hot) {
            (false, _, _) => [0.60, 0.68, 0.63],
            (true, true, _) => [0.77, 0.9, 0.84],
            (true, false, true) => [1.18, 1.28, 1.21],
            _ => [1.0; 3],
        };
        let tone = if selected { ButtonTone::Primary } else { ButtonTone::Secondary };
        self.buttons.push((self.place(rect), tone, tint, if enabled { 1.0 } else { 0.58 }));
        let color = if selected { DARK } else if enabled { WHITE } else { MUTED };
        self.line(text, rect.outset(-4), self.font_size, color, true, TextAlign::Center);
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn control(&mut self, gui: &Gui, node: NodeId, scale: ShellScale, text: &str, selected: bool, enabled_override: Option<bool>) {
        let Ok(rect) = gui.tree().screen_rect(node) else { return; };
        if rect.w <= 0 || rect.h <= 0 { return; }
        let enabled = enabled_override.unwrap_or_else(|| boolean(gui, node, Prop::Enabled, true));
        let hot = gui.hovered() == Some(node) || gui.focused_control() == Some(node);
        let color = if enabled { WHITE } else { MUTED };
        match gui.tree().kind(node) {
            Ok(NodeKind::Button) => self.button(text, rect, enabled, selected, hot, gui.shows_pressed(node)),
            Ok(NodeKind::Checkbox) => {
                let checked = boolean(gui, node, Prop::Checked, false);
                let edge = rect.h.min((18.0 * scale.factor()).round() as i32).max(1);
                let mark = RectPx::new(rect.x + 4, rect.y + (rect.h - edge) / 2, edge, edge);
                self.fill(rect, FACE, if hot && enabled { 0.90 } else { 0.51 }, 0.57);
                self.fill(mark, if checked { ACCENT } else { EDGE }, 0.93, 0.48);
                self.fill(mark.outset(if checked { -4 } else { -1 }), DARK, 1.0, 0.47);
                if checked {
                    self.fill(mark.outset(-6), ACCENT, if enabled { 1.0 } else { 0.45 }, 0.46);
                }
                let left = edge + 10;
                let text_rect = RectPx::new(rect.x + left, rect.y, (rect.w - left - 4).max(0), rect.h);
                self.line(text, text_rect, self.font_size, color, false, TextAlign::Left);
            }
            Ok(NodeKind::Trackbar) => {
                let Some(range) = gui.trackbar_range(node) else { return; };
                let value = integer(gui, node, Prop::Pos, range.min);
                let thumb = (THUMB_W as f32 * scale.factor()).round().max(3.0) as i32;
                let center = rect.y + rect.h / 2;
                let position = |value| rect.x + range.thumb_left_in(value, rect, scale) + thumb / 2;
                let (start, end, current) = (position(range.min), position(range.max), position(value));
                self.fill(RectPx::new(start, center - 2, end - start + 1, 4), EDGE, 1.0, 0.50);
                self.fill(RectPx::new(start, center - 2, current - start + 1, 4), ACCENT, 0.82, 0.48);
                let height = ((if hot { 17.0 } else { 14.0 }) * scale.factor()).round().max(4.0) as i32;
                self.fill(RectPx::new(current - thumb / 2, center - height / 2, thumb, height),
                    if enabled { ACCENT } else { MUTED }, 1.0, 0.46);
                if boolean(gui, node, Prop::ShowValue, false) {
                    let reserve = (range.reserve as f32 * scale.factor()).round() as i32;
                    let plaque = RectPx::new(rect.x + rect.w - reserve, rect.y, reserve, rect.h);
                    self.line(&range.stepped(value).to_string(), plaque, self.font_size, color, true, TextAlign::Center);
                }
            }
            Ok(NodeKind::Combo) => {
                let face = combo_face_rect(rect, scale);
                let arrow = jimao_gui::shell::combobox::combo_arrow_hit_rect(rect, scale);
                self.fill(face, if hot { ACCENT } else { EDGE }, 0.9, 0.57);
                self.fill(face.outset(-1), DARK, 1.0, 0.56);
                self.arrow(arrow, true, false);
                let bounds = RectPx::new(face.x + 7, face.y, arrow.x - face.x - 9, face.h);
                self.line(text, bounds, self.font_size, color, false, TextAlign::Left);
            }
            Ok(NodeKind::List) => self.list(gui, node),
            _ => {}
        }
    }

    fn arrow(&mut self, rect: RectPx, down: bool, popup: bool) {
        let center = rect.x + rect.w / 2;
        let top = rect.y + rect.h / 2 - 2;
        for i in 0..3 {
            let radius = if down { 3 - i } else { i + 1 };
            let strip = RectPx::new(center - radius, top + i, radius * 2 + 1, 1);
            if popup {
                self.fill_popup(strip, MUTED, 1.0, 0.17);
            } else {
                self.fill(strip, MUTED, 1.0, 0.46);
            }
        }
    }

    fn list(&mut self, gui: &Gui, node: NodeId) {
        let (Some(geometry), Some(Value::Items(items))) =
            (gui.list_geometry(node), property(gui, node, Prop::Items))
        else { return; };
        let Ok(bounds) = gui.tree().screen_rect(node) else { return; };
        self.fill(bounds, DARK, 1.0, 0.59);
        let top = integer(gui, node, Prop::Top, 0).max(0) as usize;
        let selected = usize::try_from(integer(gui, node, Prop::Selected, -1)).ok();
        for (index, item) in items.iter().enumerate().skip(top).take(geometry.visible_rows) {
            let rect = geometry.row(index - top);
            let chosen = selected == Some(index);
            if chosen || index.is_multiple_of(2) {
                self.fill(rect, FACE, if chosen { 1.0 } else { 0.33 }, 0.53);
            }
            self.line(item, rect.outset(-3), self.font_size, WHITE, chosen, TextAlign::Left);
        }
        self.scroll(geometry, false);
    }

    fn scroll(&mut self, geometry: ShellListGeometry, popup: bool) {
        let Some(bar) = geometry.scrollbar else { return; };
        if popup {
            self.fill_popup(bar, PANEL, 1.0, 0.20);
        } else {
            self.fill(bar, PANEL, 1.0, 0.47);
        }
        let edge = geometry.metrics.arrow_h.min(bar.h / 2);
        self.arrow(RectPx::new(bar.x, bar.y, bar.w, edge), false, popup);
        self.arrow(RectPx::new(bar.x, bar.y + bar.h - edge, bar.w, edge), true, popup);
        if let Some(thumb) = geometry.thumb {
            if popup {
                self.fill_popup(thumb.outset(-2), EDGE, 1.0, 0.18);
            } else {
                self.fill(thumb.outset(-2), EDGE, 1.0, 0.45);
            }
        }
    }

    fn fill_popup(&mut self, rect: RectPx, color: [f32; 3], alpha: f32, depth: f32) {
        if rect.w > 0 && rect.h > 0 {
            self.popup_shapes.push(quad(self.place(rect), depth, color, alpha));
        }
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn popup(&mut self, gui: &Gui) {
        let Some(node) = gui.popup() else { return; };
        let (Some(drop), Some(Value::Items(items))) =
            (gui.combo_drop_down(node), property(gui, node, Prop::Items))
        else { return; };
        let popup = drop.popup;
        self.fill_popup(popup.rect, EDGE, 1.0, 0.23);
        self.fill_popup(popup.rect.outset(-1), DARK, 1.0, 0.22);
        let selected = usize::try_from(integer(gui, node, Prop::Selected, -1)).ok();
        for (index, item) in items.iter().enumerate().skip(popup.first).take(popup.visible_rows) {
            let Some(row) = popup.row_rect(index) else { continue; };
            let chosen = selected == Some(index);
            if chosen || drop.hot_row == Some(index) {
                self.fill_popup(row, FACE, 1.0, 0.20);
            }
            let rect = self.place(row.outset(-3));
            let style = self.style(rect, self.font_size, WHITE, chosen, TextAlign::Left, 0.15);
            self.popup_labels.extend(self.art.font.line(item, rect, style));
        }
        self.scroll(popup.scroll_geometry(), true);
    }

    pub(in crate::app::frontend::skirmish_shell_render) fn draw(
        self,
        renderer: &RendererState,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        scene: Scene,
        label: &str,
    ) {
        let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
        let textures = [
            self.art.backdrop(scene, self.screen, 1.0, 0.99),
            self.art.panel(self.screen, 0.65, 0.91),
            TexturedDraw { texture: &self.art.fill, instances: self.shapes },
            self.art.buttons(self.buttons, 0.44),
            TexturedDraw { texture: self.art.font.atlas(), instances: self.labels },
            TexturedDraw { texture: &self.art.fill, instances: self.popup_shapes },
            TexturedDraw { texture: self.art.font.atlas(), instances: self.popup_labels },
        ];
        encode_sprite_pass(&renderer.gpu, &renderer.batch_renderer, encoder, (&view, &renderer.depth_view), label, &textures);
    }
}

pub(in crate::app::frontend::skirmish_shell_render) fn property(gui: &Gui, node: NodeId, key: Prop) -> Option<&Value> {
    gui.get(node, key).ok().flatten()
}

pub(in crate::app::frontend::skirmish_shell_render) fn text(gui: &Gui, node: NodeId) -> &str {
    match property(gui, node, Prop::Text) {
        Some(Value::Text(value)) => value,
        _ => "",
    }
}

pub(in crate::app::frontend::skirmish_shell_render) fn boolean(gui: &Gui, node: NodeId, key: Prop, default: bool) -> bool {
    match property(gui, node, key) {
        Some(Value::Bool(value)) => *value,
        _ => default,
    }
}

pub(in crate::app::frontend::skirmish_shell_render) fn integer(gui: &Gui, node: NodeId, key: Prop, default: i32) -> i32 {
    match property(gui, node, key) {
        Some(Value::Int(value)) => *value,
        _ => default,
    }
}
