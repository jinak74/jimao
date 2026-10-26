mod atlas;
pub(crate) mod fnt_font;
pub(crate) mod fonts;
mod pixels;

use std::collections::HashMap;
use std::sync::Arc;

use parley::fontique::Blob;
use parley::{
    Alignment, AlignmentOptions, BreakReason, FontContext, FontFamily, FontWeight, Layout,
    LayoutContext, OverflowWrap, PositionedLayoutItem, StyleProperty,
};

use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};

pub(crate) use atlas::SUBPIXEL_STEPS;
use atlas::{GlyphAtlas, GlyphKey, SIZE_STEPS};
use fonts::{BASELINE, CJK_WEIGHT, LATIN_WEIGHT, LATIN_WIDTH_PERCENT, OTHER_WEIGHT, TextClass};
use swash::scale::{Render, Source};
use swash::zeno::Vector;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fit(u8);

const FIT_STEPS: [f32; 3] = [1.0, 72.0 / LATIN_WIDTH_PERCENT, 62.5 / LATIN_WIDTH_PERCENT];

impl Fit {
    pub const NONE: Self = Self(0);

    pub const TIGHTEST: Self = Self(FIT_STEPS.len() as u8 - 1);

    pub fn tighter(self) -> Option<Self> {
        (self < Self::TIGHTEST).then_some(Self(self.0 + 1))
    }

    fn width(self) -> f32 {
        FIT_STEPS[usize::from(self.0)]
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapedGlyph {
    font: u16,
    coords: u16,
    pub(crate) id: u16,

    pub(crate) x: f32,

    pub(crate) y: f32,
    pub(crate) size: f32,
    x_scale: f32,

    pub(crate) cluster: u32,

    pub(crate) missing: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ShapedLine {
    pub(crate) start: usize,
    pub(crate) end: usize,

    pub(crate) width: f32,

    pub(crate) rtl: bool,

    pub(crate) split: bool,
    pub(crate) glyphs: Vec<ShapedGlyph>,
}

#[derive(Debug, Default)]
pub(crate) struct ShapedText {
    pub(crate) lines: Vec<ShapedLine>,
}

impl ShapedText {
    pub(crate) fn width(&self) -> f32 {
        self.lines.iter().map(|line| line.width).fold(0.0, f32::max)
    }
}

struct FontSlot {
    data: Blob<u8>,
    offset: u32,
    key: swash::CacheKey,

    original: bool,
}

pub(crate) struct TextEngine {
    fonts: FontContext,
    layout_cx: LayoutContext<()>,
    scale_cx: swash::scale::ScaleContext,
    slots: Vec<FontSlot>,

    slot_of: HashMap<(u64, u32), u16>,
    coords: Vec<Vec<i16>>,

    original_slot: Option<u16>,
    layouts: HashMap<(u32, Fit), HashMap<String, Arc<ShapedText>>>,
    cached_layouts: usize,
    atlas: GlyphAtlas,

    locale: Option<String>,

    right_to_left: bool,

    language_revision: Option<u64>,
}

const LAYOUT_CACHE_LIMIT: usize = 8192;

impl TextEngine {
    pub(crate) fn new(gpu: Option<(&wgpu::Device, &wgpu::Queue, &BatchRenderer)>) -> Self {
        let mut engine = Self {
            fonts: FontContext {
                collection: parley::fontique::Collection::new(
                    parley::fontique::CollectionOptions {
                        shared: false,
                        system_fonts: false,
                    },
                ),
                source_cache: Default::default(),
            },
            layout_cx: LayoutContext::new(),
            scale_cx: swash::scale::ScaleContext::new(),
            slots: Vec::new(),
            slot_of: HashMap::new(),
            coords: vec![Vec::new()],
            original_slot: None,
            layouts: HashMap::new(),
            cached_layouts: 0,
            atlas: GlyphAtlas::new(gpu),
            locale: None,
            right_to_left: false,
            language_revision: None,
        };
        for &face in fonts::FACES {
            engine.register(Blob::new(Arc::new(face)), false);
        }
        engine
    }

    fn register(&mut self, blob: Blob<u8>, original: bool) {
        let registered = self.fonts.collection.register_fonts(blob.clone(), None);
        for (_, faces) in registered {
            for face in faces {
                let index = face.index();
                let Some(font) = swash::FontRef::from_index(blob.as_ref(), index as usize) else {
                    continue;
                };
                let slot = self.slots.len() as u16;
                self.slots.push(FontSlot {
                    data: blob.clone(),
                    offset: font.offset,
                    key: font.key,
                    original,
                });
                self.slot_of.insert((blob.id(), index), slot);
            }
        }
    }

    pub(crate) fn set_original_font(&mut self, font: fnt_font::FntFont) {
        let first_slot = self.slots.len() as u16;
        self.register(Blob::new(Arc::new(font.face)), true);
        self.original_slot = (usize::from(first_slot) < self.slots.len()).then_some(first_slot);
        self.clear_layouts();
    }

    fn follow_interface_language(&mut self) {
        if self.language_revision == Some(crate::i18n::catalog_revision()) {
            return;
        }
        let (revision, tag, right_to_left) = crate::i18n::interface_language();
        self.language_revision = Some(revision);
        self.set_locale(Some(&tag), right_to_left);
    }

    fn set_locale(&mut self, locale: Option<&str>, right_to_left: bool) {
        let locale = locale.map(str::to_owned);
        if self.locale != locale || self.right_to_left != right_to_left {
            self.locale = locale;
            self.right_to_left = right_to_left;
            self.clear_layouts();
        }
    }

    fn clear_layouts(&mut self) {
        self.layouts.clear();
        self.cached_layouts = 0;
    }

    pub(crate) fn atlas_texture(&self) -> Option<&BatchTexture> {
        self.atlas.texture()
    }

    pub(crate) fn begin_frame(&mut self, gpu: Option<(&wgpu::Device, &BatchRenderer)>) {
        self.atlas.begin_frame(gpu);
    }

    pub(crate) fn shape(&mut self, text: &str, max_width: u32, fit: Fit) -> Arc<ShapedText> {
        self.follow_interface_language();
        if let Some(shaped) = self
            .layouts
            .get(&(max_width, fit))
            .and_then(|layouts| layouts.get(text))
        {
            return Arc::clone(shaped);
        }
        crate::render::text_audit::laid_out(text);
        let shaped = Arc::new(self.shape_uncached(text, max_width, fit));
        if self.cached_layouts >= LAYOUT_CACHE_LIMIT {
            self.clear_layouts();
        }
        self.cached_layouts += 1;
        self.layouts
            .entry((max_width, fit))
            .or_default()
            .insert(text.to_owned(), Arc::clone(&shaped));
        shaped
    }

    fn shape_uncached(&mut self, text: &str, max_width: u32, fit: Fit) -> ShapedText {
        let mut lines = Vec::new();
        for (start, end) in paragraphs(text) {
            let paragraph = &text[start..end];
            if paragraph.is_empty() {
                lines.push(ShapedLine {
                    start,
                    end,
                    ..Default::default()
                });
                continue;
            }
            if paragraph.contains('\t') {
                if max_width == 0 {
                    lines.push(self.shape_tabbed(paragraph, start, fit));
                } else {
                    let paragraph = paragraph.replace('\t', " ");
                    self.shape_paragraph(&paragraph, start, max_width, fit, &mut lines);
                }
            } else {
                self.shape_paragraph(paragraph, start, max_width, fit, &mut lines);
            }
        }
        ShapedText { lines }
    }

    fn shape_tabbed(&mut self, paragraph: &str, start: usize, fit: Fit) -> ShapedLine {
        let tab = crate::render::bit_font::TAB_WIDTH as f32;
        let mut line = ShapedLine {
            start,
            end: start + paragraph.len(),
            ..Default::default()
        };
        let mut x = 0.0;
        let mut offset = start;
        for (index, segment) in paragraph.split('\t').enumerate() {
            if index > 0 {
                x = ((x / tab).floor() + 1.0) * tab;
            }

            if segment.is_empty() {
                offset += 1;
                continue;
            }
            let mut segment_lines = Vec::new();
            self.shape_paragraph(segment, offset, 0, fit, &mut segment_lines);
            for segment_line in segment_lines {
                line.rtl |= segment_line.rtl;
                line.glyphs
                    .extend(segment_line.glyphs.into_iter().map(|mut glyph| {
                        glyph.x += x;
                        glyph
                    }));
                x += segment_line.width;
            }
            offset += segment.len() + 1;
        }
        line.width = x;
        line
    }

    fn shape_paragraph(
        &mut self,
        paragraph: &str,
        base: usize,
        max_width: u32,
        fit: Fit,
        lines: &mut Vec<ShapedLine>,
    ) {
        let locale = self
            .locale
            .as_deref()
            .and_then(|tag| parley::Language::parse(tag).ok());
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.fonts, paragraph, 1.0, false);

        if self.right_to_left && paragraph.chars().any(crate::i18n::is_right_to_left_letter) {
            builder.set_base_direction(parley::BaseDirection::Rtl);
        }
        builder.push_default(StyleProperty::FontFamily(FontFamily::named(fonts::FAMILY)));
        builder.push_default(StyleProperty::FontSize(TextClass::Latin.size()));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(LATIN_WEIGHT)));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        builder.push_default(StyleProperty::Locale(locale));

        let mut run: Option<(usize, TextClass)> = None;
        let push_run = |builder: &mut parley::RangedBuilder<'_, ()>,
                        start: usize,
                        end: usize,
                        class: TextClass| {
            let weight = match class {
                TextClass::Latin => return,
                TextClass::Cjk => CJK_WEIGHT,
                TextClass::Other(_) => OTHER_WEIGHT,
            };
            builder.push(StyleProperty::FontSize(class.size()), start..end);
            builder.push(
                StyleProperty::FontWeight(FontWeight::new(weight)),
                start..end,
            );
        };
        for (at, c) in paragraph.char_indices() {
            let class = TextClass::of(c);
            match run {
                Some((_, current)) if current == class => {}
                Some((run_start, current)) => {
                    push_run(&mut builder, run_start, at, current);
                    run = Some((at, class));
                }
                None => run = Some((at, class)),
            }
        }
        if let Some((run_start, current)) = run {
            push_run(&mut builder, run_start, paragraph.len(), current);
        }
        let mut layout: Layout<()> = builder.build(paragraph);
        let x_scale = fit.width();
        layout.break_all_lines((max_width > 0).then_some(max_width as f32 / x_scale));
        layout.align(Alignment::Left, AlignmentOptions::default());
        let rtl = layout.is_rtl();

        for line in layout.lines() {
            let metrics = line.metrics();
            let range = line.text_range();
            let trimmed_end = range.start + paragraph[range.clone()].trim_end().len();
            let mut shaped = ShapedLine {
                start: base + range.start,
                end: base + trimmed_end,
                width: (metrics.advance - metrics.hanging_advance).max(0.0) * x_scale,
                rtl,
                split: line.break_reason() == BreakReason::Emergency,
                glyphs: Vec::new(),
            };

            let left = if rtl { metrics.hanging_advance } else { 0.0 } + metrics.offset;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let font = run.font();
                let Some(&slot) = self.slot_of.get(&(font.data.id(), font.index)) else {
                    continue;
                };
                let coords = intern_coords(
                    &mut self.coords,
                    run.normalized_coords().iter().map(|coord| coord.to_bits()),
                );
                let size = run.font_size();
                let mut x = glyph_run.offset() - left;
                for cluster in run.visual_clusters() {
                    let cluster_start = (base + cluster.text_range().start) as u32;
                    for glyph in cluster.glyphs() {
                        shaped.glyphs.push(ShapedGlyph {
                            font: slot,
                            coords,
                            id: glyph.id as u16,
                            x: (x + glyph.x) * x_scale,
                            y: glyph.y,
                            size,
                            cluster: cluster_start,
                            x_scale,
                            missing: glyph.id == 0,
                        });
                        x += glyph.advance;
                    }
                }
            }
            lines.push(shaped);
        }
    }

    pub(crate) fn emit_line(
        &mut self,
        line: &ShapedLine,
        origin: [f32; 2],
        scale: f32,
        depth: f32,
        mut tint: impl FnMut(&ShapedGlyph) -> Option<[f32; 3]>,
        out: &mut Vec<SpriteInstance>,
    ) {
        for glyph in &line.glyphs {
            let Some(color) = tint(glyph) else { continue };
            let pen = [
                origin[0] + glyph.x * scale,
                origin[1] + (BASELINE + glyph.y) * scale,
            ];
            if let Some(mut instance) = self.place_glyph(
                glyph.font,
                glyph.coords,
                glyph.id,
                glyph.size * scale,
                (glyph.size, 0),
                pen,
                depth,
                color,
            ) {
                instance.position[0] = pen[0] + (instance.position[0] - pen[0]) * glyph.x_scale;
                instance.size[0] *= glyph.x_scale;
                out.push(instance);
            }
        }
    }

    fn place_glyph(
        &mut self,
        font: u16,
        coords: u16,
        id: u16,
        pixel_size: f32,
        (native_size, phase): (f32, u8),
        pen: [f32; 2],
        depth: f32,
        tint: [f32; 3],
    ) -> Option<SpriteInstance> {
        let (whole_x, subpixel) = split_subpixel(pen[0]);
        let key = GlyphKey {
            font,
            coords,
            glyph: id,
            size: (pixel_size * SIZE_STEPS).round() as u32,
            subpixel,
            native: (native_size * SIZE_STEPS).round() as u32,
            phase,
        };
        let placed = match self.atlas.get(&key) {
            Some(placed) => placed,
            None => self.rasterize(key)?,
        }?;
        Some(SpriteInstance {
            position: [
                whole_x + placed.offset[0],
                pen[1].round() + placed.offset[1],
            ],
            size: placed.size,
            uv_origin: placed.uv_origin,
            uv_size: placed.uv_size,
            depth,
            tint,
            alpha: 1.0,
            ..Default::default()
        })
    }

    fn rasterize(&mut self, key: GlyphKey) -> Option<Option<atlas::AtlasGlyph>> {
        match self.render_glyph(key) {
            Some(glyph) => self
                .atlas
                .insert(key, glyph.size, glyph.offset, &glyph.alpha),
            None => self.atlas.insert(key, [0, 0], [0, 0], &[]),
        }
    }

    fn render_glyph(&mut self, key: GlyphKey) -> Option<RasterGlyph> {
        let slot = &self.slots[usize::from(key.font)];
        let font = swash::FontRef {
            data: slot.data.as_ref(),
            offset: slot.offset,
            key: slot.key,
        };
        let raster_size = if slot.original { key.native } else { key.size };
        let mut scaler = self
            .scale_cx
            .builder(font)
            .size(raster_size as f32 / SIZE_STEPS)
            .normalized_coords(self.coords[usize::from(key.coords)].iter())
            .build();
        let subpixel = f32::from(key.subpixel) / f32::from(SUBPIXEL_STEPS);
        if slot.original {
            let phase = [key.phase & 0xF, key.phase >> 4].map(|p| f32::from(p) / PHASE_STEPS);
            let lit = pixels::of_outline(&scaler.scale_outline(key.glyph)?, phase);
            return pixels::scaled(&lit, key.size as f32 / key.native as f32, subpixel);
        }
        let image = Render::new(&[Source::Outline])
            .offset(Vector::new(subpixel, 0.0))
            .render(&mut scaler, key.glyph)?;
        let placement = image.placement;
        if placement.width == 0 || placement.height == 0 {
            return None;
        }
        Some(RasterGlyph {
            size: [placement.width, placement.height],
            offset: [placement.left, -placement.top],
            alpha: image.data,
        })
    }

    pub(crate) fn place_original_glyph(
        &mut self,
        id: u16,
        cjk: bool,
        pen: [f32; 2],
        scale: f32,
        depth: f32,
        tint: [f32; 3],
    ) -> Option<SpriteInstance> {
        let slot = self.original_slot?;
        let size = if cjk {
            fonts::CJK_SIZE
        } else {
            fonts::LATIN_SIZE
        };
        self.place_glyph(
            slot,
            0,
            id,
            size * scale,
            (size, 0),
            [pen[0], pen[1] + BASELINE * scale],
            depth,
            tint,
        )
    }
}

struct RasterGlyph {
    size: [u32; 2],
    offset: [i32; 2],
    alpha: Vec<u8>,
}

const PHASE_STEPS: f32 = 8.0;

fn split_subpixel(x: f32) -> (f32, u8) {
    let whole = x.floor();
    let step = ((x - whole) * f32::from(SUBPIXEL_STEPS)).round() as u8;
    if step == SUBPIXEL_STEPS {
        (whole + 1.0, 0)
    } else {
        (whole, step)
    }
}

fn intern_coords(table: &mut Vec<Vec<i16>>, coords: impl Iterator<Item = i16>) -> u16 {
    // Variation axes are almost always empty or a handful of values. Keep that
    // sequence on the stack so a repeated run does not allocate just to find
    // the coordinate row it already stored.
    let mut stack = [0i16; 8];
    let mut len = 0usize;
    let mut spilled = Vec::new();
    for coord in coords {
        if spilled.is_empty() && len < stack.len() {
            stack[len] = coord;
            len += 1;
        } else {
            if spilled.is_empty() {
                spilled.extend_from_slice(&stack[..len]);
            }
            spilled.push(coord);
        }
    }
    let view = if spilled.is_empty() {
        &stack[..len]
    } else {
        spilled.as_slice()
    };
    if let Some(index) = table.iter().position(|known| known.as_slice() == view) {
        return index as u16;
    }
    let stored = if spilled.is_empty() {
        stack[..len].to_vec()
    } else {
        spilled
    };
    let index = table.len() as u16;
    table.push(stored);
    index
}

fn paragraphs(text: &str) -> Vec<(usize, usize)> {
    // One span per line break, plus the final trailing span.
    let breaks = text.bytes().filter(|&b| b == b'\n' || b == b'\r').count();
    let mut out = Vec::with_capacity(breaks + 1);
    let bytes = text.as_bytes();
    let (mut start, mut at) = (0, 0);
    while at < bytes.len() {
        match bytes[at] {
            b'\r' => {
                out.push((start, at));
                at += if bytes.get(at + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = at;
            }
            b'\n' => {
                out.push((start, at));
                at += 1;
                start = at;
            }
            _ => at += 1,
        }
    }
    out.push((start, text.len()));
    out
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    fn draw(engine: &mut TextEngine, text: &str, scale: f32, w: usize, h: usize) -> Vec<u8> {
        draw_fit(engine, text, Fit::NONE, scale, w, h)
    }

    fn draw_fit(
        engine: &mut TextEngine,
        text: &str,
        fit: Fit,
        scale: f32,
        w: usize,
        h: usize,
    ) -> Vec<u8> {
        let shaped = engine.shape(text, 0, fit);
        let mut quads = Vec::new();
        for line in &shaped.lines {
            engine.emit_line(line, [2.0, 0.0], scale, 0.0, |_| Some([1.0; 3]), &mut quads);
        }
        let [atlas_w, atlas_h] = engine.atlas.size().map(|d| d as f32);
        let mut canvas = vec![0u8; w * h];
        for quad in &quads {
            let texel = [
                (quad.uv_origin[0] * atlas_w).round() as u32,
                (quad.uv_origin[1] * atlas_h).round() as u32,
            ];
            for row in 0..quad.size[1] as usize {
                for col in 0..quad.size[0] as usize {
                    let x = quad.position[0] as usize + col;
                    let y = quad.position[1] as usize + row;
                    let a = engine
                        .atlas
                        .alpha_at(texel[0] + col as u32, texel[1] + row as u32);
                    let dst = &mut canvas[y * w + x];
                    *dst = (u32::from(a) + u32::from(*dst) * (255 - u32::from(a)) / 255) as u8;
                }
            }
        }
        canvas
    }

    #[test]
    fn the_authored_fonts_shape_and_rasterize_both_interface_languages() {
        let mut engine = TextEngine::new(None);
        for text in ["JIMAO • 0.1.0  ⌘", "조선말 지휘본부"] {
            let shaped = engine.shape(text, 0, Fit::NONE);
            let glyphs = &shaped.lines[0].glyphs;
            assert!(!glyphs.is_empty());
            assert!(glyphs.iter().all(|glyph| !glyph.missing), "{text}");
            let alpha = draw(&mut engine, text, 2.0, 256, 48);
            assert!(alpha.iter().any(|&a| a > 0 && a < 255), "{text}");
        }
    }

    #[test]
    fn tightening_preserves_font_size() {
        let mut engine = TextEngine::new(None);
        let normal = engine.shape("Deploy", 0, Fit::NONE);
        let narrow = engine.shape("Deploy", 0, Fit::TIGHTEST);
        assert!((narrow.width() / normal.width() - Fit::TIGHTEST.width()).abs() < 0.001);
        assert_eq!(
            normal.lines[0].glyphs[0].size,
            narrow.lines[0].glyphs[0].size
        );
    }

    #[test]
    fn text_without_spaces_breaks_between_its_words() {
        let mut engine = TextEngine::new(None);

        let text = "띄어쓰기가없는아주긴문장입니다";
        let shaped = engine.shape(text, 5 * 15, Fit::NONE);
        assert!(shaped.lines.len() >= 3);
        for line in &shaped.lines {
            assert!(line.width <= 75.0, "{line:?}");
            assert!(text.is_char_boundary(line.start) && line.end > line.start);
        }
    }

    #[test]
    fn wrapped_lines_report_their_text_without_the_break_space() {
        let mut engine = TextEngine::new(None);
        let text = "Pause requested - waiting for the relay";
        let shaped = engine.shape(text, 120, Fit::NONE);
        assert!(shaped.lines.len() >= 2);
        for pair in shaped.lines.windows(2) {
            assert_eq!(&text[pair[0].end..pair[1].start], " ");
        }
        assert_eq!(shaped.lines.last().unwrap().end, text.len());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn empty_tab_segments_draw_nothing_and_keep_the_tab_stops() {
        let tab = crate::render::bit_font::TAB_WIDTH as f32;
        let stop = |x: f32| ((x / tab).floor() + 1.0) * tab;
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let mut engine = TextEngine::new(None);
        let plain = engine.shape("A", 0, Fit::NONE);
        let plain = &plain.lines[0];
        assert_eq!(plain.glyphs.len(), 1);

        let leading = engine.shape("\tA", 0, Fit::NONE);
        assert_eq!(leading.lines.len(), 1);
        let line = &leading.lines[0];
        assert_eq!(line.glyphs.len(), 1);
        assert!(close(line.glyphs[0].x, tab + plain.glyphs[0].x), "{line:?}");
        assert_eq!(line.glyphs[0].cluster, 1);
        assert!(close(line.width, tab + plain.width), "{line:?}");

        let trailing = engine.shape("A\t", 0, Fit::NONE);
        assert_eq!(trailing.lines.len(), 1);
        let line = &trailing.lines[0];
        assert_eq!(line.glyphs.len(), 1);
        assert!(close(line.glyphs[0].x, plain.glyphs[0].x), "{line:?}");
        assert!(close(line.width, stop(plain.width)), "{line:?}");

        let doubled = engine.shape("A\t\tA", 0, Fit::NONE);
        assert_eq!(doubled.lines.len(), 1);
        let line = &doubled.lines[0];
        assert_eq!(line.glyphs.len(), 2);
        let second = stop(stop(plain.width));
        assert!(
            close(line.glyphs[1].x, second + plain.glyphs[0].x),
            "{line:?}"
        );
        assert_eq!(line.glyphs[1].cluster, 3);
        assert!(close(line.width, second + plain.width), "{line:?}");

        let only = engine.shape("\t", 0, Fit::NONE);
        assert_eq!(only.lines.len(), 1);
        let line = &only.lines[0];
        assert!(line.glyphs.is_empty(), "{line:?}");
        assert_eq!((line.start, line.end), (0, 1));
        assert!(close(line.width, tab), "{line:?}");
    }
}
