use jimao_gui::{Layer, Origin, Rect, Rgba};

use crate::render::batch::SpriteInstance;
use crate::render::bit_font::{BitFont, Fit};
use crate::render::hud_paint::{HudSpace, Material, NodeDraw};
use crate::render::retained_hud::{Rest, RetainedHud};
pub(crate) use crate::render::retained_hud::{rgb, rounded};

pub(crate) struct TextHud {
    nodes: RetainedHud,

    name: Option<&'static str>,
}

impl Default for TextHud {
    fn default() -> Self {
        Self {
            nodes: RetainedHud::new(Layer::Overlay, Origin::Host, usize::MAX, 1, Rest::Remove),
            name: None,
        }
    }
}

const SPACE: HudSpace = HudSpace {
    origin: [0.0; 2],
    scale: 1.0,
};

impl TextHud {

    pub(crate) fn named(name: &'static str) -> Self {
        Self {
            name: Some(name),
            ..Self::default()
        }
    }

    pub(crate) fn begin(&mut self) {
        self.nodes.begin();
        if let Some(name) = self.name {
            self.nodes.part(Some(name));
        }
    }

    pub(crate) fn part(&mut self, name: &'static str) {
        self.nodes.part(Some(name));
    }

    pub(crate) fn fill(
        &mut self,
        rect: Rect,
        position: [f32; 2],
        size: [f32; 2],
        color: Rgba,
        depth: f32,
    ) {
        self.fill_tinted(rect, position, size, color, depth, None);
    }

    pub(crate) fn fill_tinted(
        &mut self,
        rect: Rect,
        position: [f32; 2],
        size: [f32; 2],
        color: Rgba,
        depth: f32,
        tint: Option<[f32; 3]>,
    ) {
        let draw = NodeDraw {
            position: Some(position),
            size: Some(size),
            depth,
            tint,
            ..Default::default()
        };
        self.nodes.fill(rect, color, draw);
    }

    pub(crate) fn text(
        &mut self,
        rect: Rect,
        text: &str,
        position: [f32; 2],
        color: Rgba,
        label: Option<(f32, u32)>,
    ) {
        self.text_tinted(rect, text, position, color, label.map_or(0.0, |(depth, _)| depth), label.map(|(_, count)| count), None);
    }

    pub(crate) fn text_tinted(
        &mut self,
        rect: Rect,
        text: &str,
        position: [f32; 2],
        color: Rgba,
        depth: f32,
        reveal: Option<u32>,
        tint: Option<[f32; 3]>,
    ) {
        let draw = NodeDraw {
            position: Some(position),
            depth,
            reveal,
            tint,
            ..Default::default()
        };
        self.nodes.text(rect, text, color, draw);
    }

    pub(crate) fn fitted_text(
        &mut self,
        rect: Rect,
        text: &str,
        position: [f32; 2],
        tint: [f32; 3],
        depth: f32,
        fit: Fit,
    ) {
        let draw = NodeDraw {
            fit,
            position: Some(position),
            depth,
            tint: Some(tint),
            ..Default::default()
        };
        self.nodes.text(rect, text, rounded(tint), draw);
    }

    pub(crate) fn finish(&mut self, font: &BitFont) {
        self.nodes.finish(SPACE, Some(font));
    }

    pub(crate) fn boxes(&self) -> impl Iterator<Item = &SpriteInstance> {
        self.nodes.painted().lane(Material::Solid)
    }

    pub(crate) fn glyphs(&self) -> impl Iterator<Item = &SpriteInstance> {
        self.nodes.painted().lane(Material::Glyphs)
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    #[test]
    fn a_named_overlay_is_one_part_that_hides_as_one() {
        let font = crate::render::bit_font::tests::make_test_font(&[(u16::from(b'a'), 6)], 4);
        let mut hud = TextHud::named("Timers");
        let frame = |hud: &mut TextHud| {
            hud.begin();
            hud.fill(Rect::new(0, 0, 4, 4), [0.5, 0.0], [4.0, 4.0], rgb([0; 3]), 0.0);
            hud.text(Rect::new(1, 1, 6, 8), "a", [1.5, 1.0], rgb([255; 3]), None);
            hud.finish(&font);
            (hud.boxes().count(), hud.glyphs().count())
        };
        assert_eq!(frame(&mut hud), (1, 1));
        let part = hud.nodes.find("Timers").unwrap();
        assert_eq!(frame(&mut hud), (1, 1), "a frame keeps the one part");
        hud.nodes
            .hud_mut()
            .set(part, jimao_gui::Prop::Visible, jimao_gui::Value::Bool(false))
            .unwrap();
        assert_eq!(frame(&mut hud), (0, 0));
    }
}
