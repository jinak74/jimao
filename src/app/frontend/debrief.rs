use crate::app::renderer_state::RendererState;
use crate::render::batch::SpriteInstance;
use crate::render::gpu::GpuContext;
use crate::ui::shell::geom::RectPx;

use super::headquarters_art::{ButtonTone, HeadquartersArt, Scene, quad};
use super::headquarters_typography::{TextAlign, TextStyle};
use super::shell_pass::{TexturedDraw, encode_sprite_pass};

pub(crate) const TEXT: [f32; 3] = [0.92, 0.97, 0.94];
pub(crate) const MUTED: [f32; 3] = [0.66, 0.77, 0.72];
pub(crate) const ACCENT: [f32; 3] = [0.49, 0.98, 0.82];
const PANEL: [f32; 3] = [0.045, 0.082, 0.071];
const INK: [f32; 3] = [0.045, 0.10, 0.075];

#[derive(Clone, Copy)]
struct Canvas {
    window: RectPx,
    origin: [f32; 2],
    scale: f32,
}

impl Canvas {
    fn new(gpu: &GpuContext) -> Self {
        let (width, height) = (gpu.config.width as f32, gpu.config.height as f32);
        let scale = (width / 960.0).min(height / 640.0);
        Self {
            window: RectPx::new(0, 0, width as i32, height as i32),
            origin: [
                (width - 960.0 * scale) / 2.0,
                (height - 640.0 * scale) / 2.0,
            ],
            scale,
        }
    }

    fn rect(self, x: i32, y: i32, w: i32, h: i32) -> RectPx {
        let left = (self.origin[0] + x as f32 * self.scale).round() as i32;
        let top = (self.origin[1] + y as f32 * self.scale).round() as i32;
        let right = (self.origin[0] + (x + w) as f32 * self.scale).round() as i32;
        let bottom = (self.origin[1] + (y + h) as f32 * self.scale).round() as i32;
        RectPx::new(left, top, (right - left).max(1), (bottom - top).max(1))
    }
}

pub(crate) fn rect(gpu: &GpuContext, x: i32, y: i32, w: i32, h: i32) -> RectPx {
    Canvas::new(gpu).rect(x, y, w, h)
}

pub(crate) struct Debrief<'a> {
    art: &'a HeadquartersArt,
    canvas: Canvas,
    shapes: Vec<SpriteInstance>,
    buttons: Vec<(RectPx, ButtonTone, [f32; 3], f32)>,
    labels: Vec<SpriteInstance>,
}

impl<'a> Debrief<'a> {
    pub(crate) fn new(gpu: &GpuContext, art: &'a HeadquartersArt, title: &str) -> Self {
        art.font.begin_frame();
        let mut page = Self {
            art,
            canvas: Canvas::new(gpu),
            shapes: Vec::new(),
            buttons: Vec::new(),
            labels: Vec::new(),
        };
        page.text(
            "JIMAO",
            page.at(70, 28, 820, 31),
            21.0,
            true,
            TextAlign::Left,
            ACCENT,
        );
        page.text(
            title,
            page.at(70, 65, 820, 58),
            42.0,
            true,
            TextAlign::Left,
            TEXT,
        );
        page.rule(page.at(70, 132, 64, 2), 0.92);
        page
    }

    pub(crate) fn at(&self, x: i32, y: i32, w: i32, h: i32) -> RectPx {
        self.canvas.rect(x, y, w, h)
    }

    pub(crate) fn text(
        &mut self,
        text: &str,
        bounds: RectPx,
        pixels: f32,
        bold: bool,
        align: TextAlign,
        color: [f32; 3],
    ) {
        self.labels.extend(self.art.font.line(
            text,
            bounds,
            TextStyle {
                pixels: (pixels * self.canvas.scale).max(8.0),
                bold,
                align,
                color,
                depth: 0.10,
            },
        ));
    }

    pub(crate) fn paragraph(&mut self, text: &str, bounds: RectPx, pixels: f32, color: [f32; 3]) {
        self.labels.extend(self.art.font.paragraph(
            text,
            bounds,
            TextStyle {
                pixels: (pixels * self.canvas.scale).max(8.0),
                bold: false,
                align: TextAlign::Left,
                color,
                depth: 0.10,
            },
        ));
    }

    pub(crate) fn panel(&mut self, bounds: RectPx, alpha: f32) {
        self.shapes.push(quad(bounds, 0.67, PANEL, alpha));
    }

    pub(crate) fn rule(&mut self, bounds: RectPx, alpha: f32) {
        self.shapes.push(quad(bounds, 0.42, ACCENT, alpha));
    }

    pub(crate) fn marker(&mut self, bounds: RectPx, color: [f32; 3]) {
        self.shapes.push(quad(bounds, 0.42, color, 1.0));
    }

    pub(crate) fn button(
        &mut self,
        bounds: RectPx,
        caption: &str,
        primary: bool,
        pressed: bool,
        highlighted: bool,
        enabled: bool,
    ) {
        let tint = if !enabled {
            [0.67; 3]
        } else if pressed {
            [0.80; 3]
        } else if highlighted {
            [1.25; 3]
        } else {
            [1.0; 3]
        };
        let tone = if primary {
            ButtonTone::Primary
        } else {
            ButtonTone::Secondary
        };
        self.buttons
            .push((bounds, tone, tint, if enabled { 1.0 } else { 0.58 }));
        let color = if primary && enabled {
            INK
        } else if enabled {
            TEXT
        } else {
            MUTED
        };
        let margin = (12.0 * self.canvas.scale).round() as i32;
        let label = RectPx::new(
            bounds.x + margin,
            bounds.y,
            (bounds.w - margin * 2).max(1),
            bounds.h,
        );
        self.text(caption, label, 18.0, true, TextAlign::Center, color);
    }

    pub(crate) fn encode(
        self,
        renderer: &RendererState,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
    ) {
        let view = destination.create_view(&Default::default());
        let draws = [
            self.art
                .backdrop(Scene::Debrief, self.canvas.window, 1.0, 0.99),
            TexturedDraw {
                texture: &self.art.fill,
                instances: self.shapes,
            },
            self.art.buttons(self.buttons, 0.34),
            TexturedDraw {
                texture: self.art.font.atlas(),
                instances: self.labels,
            },
        ];
        encode_sprite_pass(
            &renderer.gpu,
            &renderer.batch_renderer,
            encoder,
            (&view, &renderer.depth_view),
            "JIMAO debrief",
            &draws,
        );
    }
}
