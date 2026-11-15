use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use crate::assets::fnt_file::{FntFile, FntGlyph};
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::shell_text_reveal::{PathAReveal, encoded_unit_rgb};
pub use crate::render::text_engine::Fit;
use crate::render::text_engine::{ShapedText, TextEngine};

pub const CHAR_SPACING: u32 = 1;

pub const TAB_WIDTH: u32 = 64;

pub const TAB_ORIGIN: u32 = 0;

pub const CELL_HEIGHT: u32 = 17;

pub const BITMAP_ROWS: u32 = 16;

pub const MISSING_GLYPH_CODEPOINT: u16 = 0x58;

pub const DARKEN_ALPHA: u8 = 175;

const DEFAULT_SPACE_WIDTH: u32 = 4;

const TAB_UNIT: u16 = b'\t' as u16;
const CR_UNIT: u16 = b'\r' as u16;
const LF_UNIT: u16 = b'\n' as u16;
const SPACE_UNIT: u16 = b' ' as u16;

const DEFAULT_BASELINE_ROW: u32 = 13;

#[derive(Clone, Copy, Debug)]
pub struct GlyphEntry {
    pub uv_origin: [f32; 2],
    pub uv_size: [f32; 2],
    pub pixel_width: f32,
    pub(crate) glyph_id: u16,

    pub(crate) cjk: bool,
}

impl GlyphEntry {
    fn new(codepoint: u16, pixel_width: u32, glyph_id: u16) -> Self {
        Self {
            uv_origin: [0.0; 2],
            uv_size: [0.0; 2],
            pixel_width: pixel_width as f32,
            glyph_id,
            cjk: crate::i18n::is_cjk_sized(u32::from(codepoint)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LineSpan {
    pub start_byte: usize,
    pub end_byte: usize,
    pub width: u32,

    pub rtl: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WrapLayout {
    pub width: u32,
    pub height: u32,
    pub lines: Vec<LineSpan>,

    pub split_word: bool,
}

impl WrapLayout {

    pub fn line_texts<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.lines
            .iter()
            .map(move |line| &text[line.start_byte..line.end_byte])
    }
}

pub(crate) struct BitFontCaptureObservation<'a> {
    pub(crate) source_identity: Option<&'a crate::assets::fnt_file::FntSourceIdentity>,
    pub(crate) atlas_dimensions: Option<[u32; 2]>,
    pub(crate) glyph_count: usize,
    pub(crate) cell_height: u32,
    pub(crate) bitmap_rows: u32,
    pub(crate) missing_glyph_present: bool,
    pub(crate) darken_texture_present: bool,
}

struct GlyphMap {
    latin: [GlyphEntry; 256],
    present: [u64; 4],
    extra: HashMap<u16, GlyphEntry>,
    count: usize,
}

impl GlyphMap {
    const EMPTY: GlyphEntry = GlyphEntry {
        uv_origin: [0.0, 0.0],
        uv_size: [0.0, 0.0],
        pixel_width: 0.0,
        glyph_id: 0,
        cjk: false,
    };

    fn new() -> Self {
        Self {
            latin: [Self::EMPTY; 256],
            present: [0; 4],
            extra: HashMap::new(),
            count: 0,
        }
    }

    fn insert(&mut self, cp: u16, entry: GlyphEntry) {
        if cp < 256 {
            let word = usize::from(cp) / 64;
            let bit = 1u64 << u32::from(cp % 64);
            if self.present[word] & bit == 0 {
                self.count += 1;
            }
            self.present[word] |= bit;
            self.latin[usize::from(cp)] = entry;
            return;
        }
        if self.extra.insert(cp, entry).is_none() {
            self.count += 1;
        }
    }

    fn get(&self, cp: &u16) -> Option<&GlyphEntry> {
        if *cp < 256 {
            let word = usize::from(*cp) / 64;
            let bit = 1u64 << u32::from(*cp % 64);
            return (self.present[word] & bit != 0).then_some(&self.latin[usize::from(*cp)]);
        }
        self.extra.get(cp)
    }

    fn contains_key(&self, cp: &u16) -> bool {
        self.get(cp).is_some()
    }

    fn len(&self) -> usize {
        self.count
    }

    fn is_empty(&self) -> bool {
        self.count == 0
    }
}

pub struct BitFont {
    source_identity: Option<crate::assets::fnt_file::FntSourceIdentity>,

    pub(crate) atlas_texture: Option<BatchTexture>,

    glyphs: GlyphMap,
    pub(crate) missing_glyph: Option<GlyphEntry>,
    pub(crate) cell_height: u32,
    pub(crate) bitmap_rows: u32,
    pub(crate) space_width: u32,
    pub(crate) char_spacing: u32,
    pub(crate) tab_width: u32,
    pub(crate) tab_origin: u32,
    pub(crate) darken_texture: Option<BatchTexture>,

    engine: RefCell<TextEngine>,

    cells_only: bool,

    fit: Cell<Fit>,

    raster: Cell<TextRaster>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextRaster {
    pub scale: f32,
    pub origin: [f32; 2],
    pub camera: [f32; 2],
}

impl TextRaster {

    pub const NATIVE: Self = Self {
        scale: 1.0,
        origin: [0.0; 2],
        camera: [0.0; 2],
    };

    pub fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            self.origin[0] + (x - self.camera[0]) * self.scale,
            self.origin[1] + (y - self.camera[1]) * self.scale,
        ]
    }

    pub fn quad(self, instance: SpriteInstance) -> SpriteInstance {
        SpriteInstance {
            position: self.point(instance.position),
            size: instance.size.map(|length| length * self.scale),
            ..instance
        }
    }
}

pub(crate) fn text_label_reveal(count: u32, base_rgb: [u8; 3]) -> PathAReveal {
    PathAReveal {
        count: if count == 0 { 0 } else { count + 1 },
        range: crate::ui::messages::TEXT_LABEL_HIGHLIGHT_UNITS,
        base_rgb,
        highlight_rgb: [255; 3],
    }
}

fn single_line(text: &str) -> (Cow<'_, str>, Option<Vec<u32>>) {
    if !text.contains(['\r', '\n']) {
        return (Cow::Borrowed(text), None);
    }
    let mut kept = String::with_capacity(text.len());
    let mut offsets = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if c == '\r' || c == '\n' {
            continue;
        }
        kept.push(c);
        offsets.extend((0..c.len_utf8() as u32).map(|i| at as u32 + i));
    }
    (Cow::Owned(kept), Some(offsets))
}

impl BitFont {
    pub(crate) fn capture_observation(&self) -> BitFontCaptureObservation<'_> {
        BitFontCaptureObservation {
            source_identity: self.source_identity.as_ref(),
            atlas_dimensions: self
                .atlas_texture
                .as_ref()
                .map(|atlas| [atlas.width, atlas.height]),
            glyph_count: self.glyphs.len(),
            cell_height: self.cell_height,
            bitmap_rows: self.bitmap_rows,
            missing_glyph_present: self.missing_glyph.is_some(),
            darken_texture_present: self.darken_texture.is_some(),
        }
    }

    pub fn atlas(&self) -> &BatchTexture {
        self.atlas_texture
            .as_ref()
            .expect("BitFont atlas not populated (test-only ctor)")
    }

    pub fn darken_texture(&self) -> Option<&BatchTexture> {
        self.darken_texture.as_ref()
    }
    pub fn glyph_height(&self) -> f32 {
        self.bitmap_rows as f32
    }
    pub fn cell_height(&self) -> f32 {
        self.cell_height as f32
    }

    pub fn fitted<R>(&self, fit: Fit, draw: impl FnOnce(&BitFont) -> R) -> R {
        let outer = self.fit.replace(fit);
        let result = draw(self);
        self.fit.set(outer);
        result
    }

    pub fn set_raster(&self, raster: TextRaster) -> TextRaster {
        self.raster.replace(raster)
    }

    pub fn raster(&self) -> TextRaster {
        self.raster.get()
    }

    pub fn fit_box(&self, text: &str, max_width: u32, max_height: u32) -> Fit {
        if max_width == 0 || text.is_empty() {
            return self.fit.get();
        }
        let rows = match max_height {
            0 => usize::MAX,
            height => {
                (height.saturating_sub(self.bitmap_rows) / self.cell_height.max(1) + 1) as usize
            }
        }
        .max(text.split('\n').count());
        self.first_fit(|font| {
            let layout = font.wrap_layout(text, max_width);
            layout.lines.len() <= rows && !layout.split_word && layout.width <= max_width
        })
        .unwrap_or_else(|tightest| {
            crate::render::text_audit::cut_off(text, max_width);
            tightest
        })
    }

    pub fn fit_line(&self, text: &str, max_width: u32) -> Fit {
        self.first_fit(|font| font.text_width(text) <= max_width)
            .unwrap_or_else(|tightest| {
                crate::render::text_audit::cut_off(text, max_width);
                tightest
            })
    }

    pub(crate) fn first_fit(&self, fits: impl Fn(&BitFont) -> bool) -> Result<Fit, Fit> {
        let mut fit = self.fit.get();
        if self.cells_only {
            return Ok(fit);
        }
        while !self.fitted(fit, &fits) {
            let Some(tighter) = fit.tighter() else {
                return Err(fit);
            };
            fit = tighter;
        }
        Ok(fit)
    }

    pub(crate) fn is_built_from(&self, fnt: &FntFile) -> bool {
        self.source_identity.is_some() && self.source_identity.as_ref() == fnt.source_identity()
    }

    pub fn begin_frame(&mut self, device: &wgpu::Device, batch: &BatchRenderer) {
        let engine = self.engine.get_mut();
        engine.begin_frame(Some((device, batch)));
        if let Some(texture) = engine.atlas_texture() {
            self.atlas_texture = Some(texture.clone());
        }
    }

    fn native(&self, text: &str) -> bool {
        if self.cells_only {
            return true;
        }
        self.fit.get() == Fit::NONE
            && !self.glyphs.is_empty()
            && text.chars().all(|c| match c {
                '\t' | '\r' | '\n' | ' ' => true,

                _ if crate::i18n::is_right_to_left_letter(c) => false,
                _ => u16::try_from(c as u32).is_ok_and(|cp| self.glyphs.contains_key(&cp)),
            })
    }

    fn shape(&self, text: &str, max_width: u32) -> Arc<ShapedText> {
        self.engine
            .borrow_mut()
            .shape(text, max_width, self.fit.get())
    }

    pub(crate) fn compute_text_rect(
        &self,
        text: &str,
        [mut x, y]: [i32; 2],
        flags: u32,
        [margin_x, margin_y]: [i32; 2],
    ) -> [i32; 4] {
        let width = self.text_width(text) as i32;
        if flags & 0x100 != 0 {
            x = x.wrapping_sub(width / 2);
        } else if flags & 0x200 != 0 {
            x = x.wrapping_sub(width);
        }
        [
            x.wrapping_sub(margin_x),
            y.wrapping_sub(margin_y),
            width.wrapping_add(margin_x.wrapping_mul(2)),
            (self.cell_height as i32).wrapping_add(margin_y.wrapping_mul(2)),
        ]
    }

    pub fn build_text(
        &self,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        depth: f32,
        tint: [f32; 3],
        camera_offset: [f32; 2],
    ) -> Vec<SpriteInstance> {
        self.emit_text(text, [x, y], scale, depth, camera_offset, false, |_| {
            Some(tint)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_authored_line(
        &self,
        out: &mut Vec<SpriteInstance>,
        text: &str,
        [x, y, width, height]: [f32; 4],
        preferred_scale: f32,
        depth: f32,
        tint: [f32; 3],
        camera: [f32; 2],
        centered: bool,
    ) {
        if width <= 0.0 || height <= 0.0 || text.is_empty() {
            return;
        }
        let (text, _) = single_line(text);
        let shaped = self.engine.borrow_mut().shape(&text, 0, Fit::NONE);
        let Some(line) = shaped.lines.first() else {
            return;
        };
        let scale = preferred_scale.min(width / line.width.max(1.0)).min(height / CELL_HEIGHT as f32);
        let origin_x = if centered { x + (width - line.width * scale) * 0.5 } else { x };
        let origin_y = y + (height - CELL_HEIGHT as f32 * scale) * 0.5;
        let (pen, scale) = self.rastered([origin_x, origin_y], scale, camera);
        self.engine.borrow_mut().emit_line(line, pen, scale, depth, |_| Some(tint), out);
    }

    fn emit_text(
        &self,
        text: &str,
        pen: [f32; 2],
        scale: f32,
        depth: f32,
        camera_offset: [f32; 2],
        per_unit: bool,
        tint_of: impl Fn(usize) -> Option<[f32; 3]>,
    ) -> Vec<SpriteInstance> {
        let glyph_tint = |unit: usize, missing: bool| {
            let tint = tint_of(unit)?;
            Some(if missing {
                Self::missing_color_xor(tint)
            } else {
                tint
            })
        };
        let ([x, y], scale) = self.rastered(pen, scale, camera_offset);
        let mut instances = Vec::with_capacity(text.len());
        if self.native(text) {
            self.native_glyph_pens(text, x, scale, |unit, glyph, pen_x, missing| {
                let Some(tint) = glyph_tint(unit, missing) else {
                    return false;
                };
                instances.extend(self.native_instance(glyph, [pen_x, y], scale, depth, tint));
                true
            });
            return instances;
        }

        let (line, offsets) = single_line(text);

        // Allocate the exact map once; avoid Vec::new()+resize growth traffic.
        let mut unit_at = if per_unit {
            let mut unit_at = vec![0u32; text.len() + 1];
            let mut unit = 0u32;
            for (at, c) in text.char_indices() {
                for slot in &mut unit_at[at..at + c.len_utf8()] {
                    *slot = unit;
                }
                unit += c.len_utf16() as u32;
            }
            unit_at
        } else {
            Vec::new()
        };
        let shaped = self.shape(&line, 0);
        let mut engine = self.engine.borrow_mut();
        for shaped_line in &shaped.lines {
            engine.emit_line(
                shaped_line,
                [x, y],
                scale,
                depth,
                |glyph| {
                    let unit = if per_unit {
                        let byte = offsets.as_ref().map_or(glyph.cluster, |map| {
                            map.get(glyph.cluster as usize)
                                .copied()
                                .unwrap_or(glyph.cluster)
                        });
                        unit_at[byte as usize] as usize
                    } else {
                        0
                    };
                    glyph_tint(unit, glyph.missing)
                },
                &mut instances,
            );
        }
        instances
    }

    fn rastered(&self, [x, y]: [f32; 2], scale: f32, camera_offset: [f32; 2]) -> ([f32; 2], f32) {
        let raster = self.raster.get();
        (
            raster.point([x + camera_offset[0], y + camera_offset[1]]),
            scale * raster.scale,
        )
    }

    fn native_glyph_pens(
        &self,
        text: &str,
        x: f32,
        scale: f32,
        mut visit: impl FnMut(usize, GlyphEntry, f32, bool) -> bool,
    ) {
        let mut cursor_x = x;
        let spacing = self.char_spacing as f32 * scale;
        let mut emitted = 0u32;
        for (unit, code_unit) in text.encode_utf16().enumerate() {
            match code_unit {

                CR_UNIT | LF_UNIT => continue,
                TAB_UNIT => {
                    let cell_x = ((cursor_x - x) / scale) as u32;
                    cursor_x = x + (self.next_tab_stop(cell_x) as f32) * scale;
                    continue;
                }
                SPACE_UNIT => {
                    if emitted > 0 {
                        cursor_x += spacing;
                    }
                    cursor_x += self.space_width as f32 * scale;
                    emitted += 1;
                    continue;
                }
                _ => {}
            }
            let (entry, missing) = match self.glyphs.get(&code_unit) {
                Some(glyph) => (Some(*glyph), false),
                None => (self.missing_glyph, true),
            };
            let Some(entry) = entry else { continue };
            if emitted > 0 {
                cursor_x += spacing;
            }
            if !visit(unit, entry, cursor_x, missing) {
                return;
            }
            cursor_x += entry.pixel_width * scale;
            emitted += 1;
        }
    }

    fn next_tab_stop(&self, x: u32) -> u32 {
        let advanced = x + self.tab_width;
        advanced - ((advanced.saturating_sub(self.tab_origin)) % self.tab_width)
    }

    fn native_instance(
        &self,
        glyph: GlyphEntry,
        pen: [f32; 2],
        scale: f32,
        depth: f32,
        tint: [f32; 3],
    ) -> Option<SpriteInstance> {
        if self.cells_only {
            return Some(SpriteInstance {
                position: pen,
                size: [glyph.pixel_width * scale, self.bitmap_rows as f32 * scale],
                uv_origin: glyph.uv_origin,
                uv_size: glyph.uv_size,
                depth,
                tint,
                alpha: 1.0,
                ..Default::default()
            });
        }
        self.engine.borrow_mut().place_original_glyph(
            glyph.glyph_id,
            glyph.cjk,
            pen,
            scale,
            depth,
            tint,
        )
    }

    pub fn build_text_label(
        &self,
        text: &str,
        x: f32,
        y: f32,
        depth: f32,
        camera_offset: [f32; 2],
        base_rgb: [u8; 3],
        count: u32,
    ) -> Vec<SpriteInstance> {

        if (count as i32) < 0 {
            return Vec::new();
        }
        self.build_text_path_a(
            text,
            x,
            y,
            1.0,
            depth,
            camera_offset,
            0,
            text_label_reveal(count, base_rgb),
        )
        .0
    }

    pub fn build_text_path_a(
        &self,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        depth: f32,
        camera_offset: [f32; 2],
        already_consumed: u32,
        reveal: PathAReveal,
    ) -> (Vec<SpriteInstance>, u32) {

        let mut unit_rgb: Vec<[u8; 3]> = Vec::with_capacity(text.len());
        let mut consumed = already_consumed;
        for _ in text.encode_utf16() {
            let Some(unit_position) = consumed.checked_add(1) else {
                break;
            };
            let Some(encoded_rgb) = encoded_unit_rgb(unit_position, reveal) else {
                break;
            };
            consumed = unit_position;
            unit_rgb.push(encoded_rgb);
        }

        let instances = self.emit_text(text, [x, y], scale, depth, camera_offset, true, |unit| {
            unit_rgb
                .get(unit)
                .map(|rgb| rgb.map(|c| f32::from(c) / 255.0))
        });
        (instances, consumed)
    }

    pub fn wrap_layout(&self, text: &str, max_width: u32) -> WrapLayout {
        if text.is_empty() {
            return WrapLayout::default();
        }
        if self.native(text) {
            return self.wrap_layout_native(text, max_width);
        }
        let shaped = self.shape(text, max_width);
        let lines: Vec<LineSpan> = shaped
            .lines
            .iter()
            .map(|line| LineSpan {
                start_byte: line.start,
                end_byte: line.end,
                width: line.width.ceil() as u32,
                rtl: line.rtl,
            })
            .collect();
        WrapLayout {
            width: lines.iter().map(|line| line.width).max().unwrap_or(0),
            height: self.cell_height * lines.len() as u32,
            lines,
            split_word: shaped.lines.iter().any(|line| line.split),
        }
    }

    fn wrap_layout_native(&self, text: &str, max_width: u32) -> WrapLayout {
        let mut lines: Vec<LineSpan> = Vec::new();
        let mut line_start_byte: usize = 0;
        let mut line_x: u32 = 0;
        let mut chars_on_line: u32 = 0;
        let mut max_line_width: u32 = 0;

        let mut last_space: Option<(usize, u32)> = None;
        let mut prev_char: Option<char> = None;
        let mut y_lines: u32 = 1;
        let mut split_word = false;

        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut i = 0;
        while i < chars.len() {
            let (byte_off, ch) = chars[i];
            let next_byte_off = chars.get(i + 1).map(|c| c.0).unwrap_or(text.len());

            match ch {
                '\t' => {
                    line_x = self.next_tab_stop(line_x);
                    prev_char = Some('\t');
                    i += 1;
                    continue;
                }
                '\r' | '\n' => {
                    if ch == '\n' && prev_char == Some('\r') {
                        prev_char = Some('\n');
                        i += 1;
                        continue;
                    }
                    lines.push(LineSpan {
                        start_byte: line_start_byte,
                        end_byte: byte_off,
                        width: line_x,
                        rtl: false,
                    });
                    max_line_width = max_line_width.max(line_x);
                    line_start_byte = next_byte_off;
                    line_x = 0;
                    chars_on_line = 0;
                    last_space = None;
                    y_lines += 1;
                    prev_char = Some(ch);
                    i += 1;
                    continue;
                }
                ' ' => {
                    last_space = Some((i, line_x));
                }
                _ => {}
            }

            let glyph_w = self.glyph_advance(ch as u32);
            let Some(glyph_w) = glyph_w else {
                prev_char = Some(ch);
                i += 1;
                continue;
            };

            let next_x = line_x + self.char_spacing + glyph_w;

            if max_width == 0 || next_x <= max_width {
                line_x = next_x;
                chars_on_line += 1;
                prev_char = Some(ch);
                i += 1;
            } else if chars_on_line == 0 {
                line_x = next_x;
                chars_on_line = 1;
                prev_char = Some(ch);
                i += 1;
            } else if let Some((space_index, space_x)) = last_space {
                lines.push(LineSpan {
                    start_byte: line_start_byte,
                    end_byte: chars[space_index].0,
                    width: space_x,
                    rtl: false,
                });
                max_line_width = max_line_width.max(space_x);

                i = space_index + 1;
                line_start_byte = chars.get(i).map(|c| c.0).unwrap_or(text.len());
                line_x = 0;
                chars_on_line = 0;
                last_space = None;
                prev_char = Some(' ');
                y_lines += 1;
            } else {

                let deferred_byte = chars[i - 1].0;

                split_word |= !crate::i18n::is_cjk_sized(chars[i - 1].1 as u32);
                lines.push(LineSpan {
                    start_byte: line_start_byte,
                    end_byte: deferred_byte,
                    width: line_x,
                    rtl: false,
                });
                max_line_width = max_line_width.max(line_x);
                line_start_byte = deferred_byte;
                line_x = 0;
                chars_on_line = 0;
                y_lines += 1;

            }
        }
        lines.push(LineSpan {
            start_byte: line_start_byte,
            end_byte: text.len(),
            width: line_x,
            rtl: false,
        });
        max_line_width = max_line_width.max(line_x);

        WrapLayout {
            width: max_line_width,
            height: self.cell_height * y_lines,
            lines,
            split_word,
        }
    }

    fn glyph_advance(&self, unit: u32) -> Option<u32> {
        if unit == u32::from(SPACE_UNIT) {
            return Some(self.space_width);
        }
        u16::try_from(unit)
            .ok()
            .and_then(|unit| self.glyphs.get(&unit))
            .or(self.missing_glyph.as_ref())
            .map(|g| g.pixel_width as u32)
    }

    fn note_unit(&self, unit: u16, x: &mut u32, count: &mut u32) {
        match unit {
            TAB_UNIT => *x = self.next_tab_stop(*x),
            CR_UNIT | LF_UNIT => {}
            _ => {
                if let Some(w) = self.glyph_advance(u32::from(unit)) {
                    *x += w;
                    *count += 1;
                }
            }
        }
    }

    fn native_width(&self, units: impl IntoIterator<Item = u16>) -> u32 {
        let (mut x, mut count) = (0, 0);
        for unit in units {
            self.note_unit(unit, &mut x, &mut count);
        }
        x + count * self.char_spacing
    }

    pub fn text_width(&self, text: &str) -> u32 {
        if !self.native(text) {
            return self.shape(&single_line(text).0, 0).width().ceil() as u32;
        }
        self.native_width(text.encode_utf16())
    }

    pub fn truncate_to_width<'a>(&self, text: &'a str, fit_width: u32) -> Cow<'a, str> {
        if self.native(text) {
            let utf16: Vec<u16> = text.encode_utf16().collect();
            let measured = utf16.iter().position(|&unit| unit == 0).unwrap_or(utf16.len());
            let mut widths = Vec::with_capacity(measured + 1);
            widths.push(0);
            let (mut x, mut count) = (0, 0);
            for &unit in &utf16[..measured] {
                self.note_unit(unit, &mut x, &mut count);
                widths.push(x + count * self.char_spacing);
            }
            if widths[measured] <= fit_width {
                return Cow::Borrowed(text);
            }
            let mut keep = measured;
            while widths[keep] > fit_width {
                keep -= 1;
            }
            return Cow::Owned(String::from_utf16_lossy(&utf16[..keep]));
        }
        if self.text_width(text) <= fit_width {
            return Cow::Borrowed(text);
        }

        let ends: Vec<usize> = text
            .char_indices()
            .map(|(start, c)| start + c.len_utf8())
            .collect();
        let (mut kept, mut over) = (0, ends.len());
        while kept < over {
            let mid = (kept + over).div_ceil(2);
            if self.text_width(&text[..ends[mid - 1]]) <= fit_width {
                kept = mid;
            } else {
                over = mid - 1;
            }
        }
        Cow::Owned(text[..kept.checked_sub(1).map_or(0, |last| ends[last])].to_owned())
    }

    pub fn truncate_with_ellipsis(&self, text: &str, width: u32, ellipsis: &str) -> String {
        let cut = width.saturating_sub(self.text_width(ellipsis));
        format!("{}{ellipsis}", self.truncate_to_width(text, cut))
    }

    pub fn missing_color_xor(rgb: [f32; 3]) -> [f32; 3] {
        fn xor_565(c: f32, bits: u32, mask: u8) -> f32 {
            let max_val = (1u32 << bits) - 1;

            let byte = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            let quantized = byte >> (8 - bits);
            let flipped = (quantized ^ mask) & (max_val as u8);
            (flipped as f32) / (max_val as f32)
        }
        [
            xor_565(rgb[0], 5, 0x0A),
            xor_565(rgb[1], 6, 0x2A),
            xor_565(rgb[2], 5, 0x15),
        ]
    }

    pub fn without_fnt(device: &wgpu::Device, queue: &wgpu::Queue, batch: &BatchRenderer) -> Self {
        let engine = TextEngine::new(Some((device, queue, batch)));
        Self {
            source_identity: None,
            atlas_texture: engine.atlas_texture().cloned(),
            glyphs: GlyphMap::new(),
            missing_glyph: None,
            cell_height: CELL_HEIGHT,
            bitmap_rows: BITMAP_ROWS,
            space_width: DEFAULT_SPACE_WIDTH,
            char_spacing: CHAR_SPACING,
            tab_width: TAB_WIDTH,
            tab_origin: TAB_ORIGIN,
            darken_texture: None,
            engine: RefCell::new(engine),
            cells_only: false,
            fit: Cell::new(Fit::NONE),
            raster: Cell::new(TextRaster::NATIVE),
        }
    }

    fn missing_glyph_stand_in(src: &FntGlyph) -> FntGlyph {
        let width = src.width.max(1) as usize;
        let rows = src.rgba.len() / (width * 4);
        let mut rgba = vec![0u8; width * rows * 4];
        for row in 0..rows {
            for x in 0..width {
                let i = (row * width + x) * 4;
                let set = src.rgba.get(i + 3).copied().unwrap_or(0) != 0;
                if !set {
                    rgba[i] = 255;
                    rgba[i + 1] = 255;
                    rgba[i + 2] = 255;
                    rgba[i + 3] = 255;
                }
            }
        }
        FntGlyph {
            slot: src.slot,
            width: src.width,
            rgba,
        }
    }

    fn missing_glyph_record(fnt: &FntFile) -> Option<FntGlyph> {
        fnt.glyph(MISSING_GLYPH_CODEPOINT)
            .map(Self::missing_glyph_stand_in)
    }

    pub fn from_fnt(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        fnt: &FntFile,
    ) -> Self {
        Self::with_fnt(fnt, Some((device, queue, batch)))
    }

    fn with_fnt(fnt: &FntFile, gpu: Option<(&wgpu::Device, &wgpu::Queue, &BatchRenderer)>) -> Self {
        let missing = Self::missing_glyph_record(fnt);
        let baseline_row = fnt
            .glyph(u16::from(b'H'))
            .and_then(|glyph| {
                let width = glyph.width as usize;
                (0..fnt.bitmap_rows as usize)
                    .rev()
                    .find(|row| {
                        (0..width).any(|x| {
                            glyph
                                .rgba
                                .get((row * width + x) * 4 + 3)
                                .is_some_and(|&a| a != 0)
                        })
                    })
                    .map(|row| row as u32 + 1)
            })
            .unwrap_or(DEFAULT_BASELINE_ROW);
        let outline = crate::render::text_engine::fnt_font::FntFont::build(
            fnt,
            baseline_row,
            missing.as_ref(),
        );
        let mut engine = TextEngine::new(gpu);
        let glyph_ids = outline.glyph_ids.clone();
        engine.set_original_font(outline);

        let mut glyphs = GlyphMap::new();
        for (cp, glyph) in fnt.drawn_codepoints() {
            if let Some(&id) = glyph_ids.get(&cp) {
                glyphs.insert(cp, GlyphEntry::new(cp, glyph.width, id));
            }
        }
        let missing_glyph =
            missing.map(|glyph| GlyphEntry::new(MISSING_GLYPH_CODEPOINT, glyph.width, 0));
        let space_width = fnt
            .glyph(0x20)
            .map(|g| g.width)
            .unwrap_or(DEFAULT_SPACE_WIDTH);
        let darken_texture = gpu.map(|(device, queue, batch)| {
            batch.create_texture_on_device(device, queue, &[0u8, 0, 0, DARKEN_ALPHA], 1, 1, None)
        });

        log::info!(
            "BitFont: GAME.FNT draws {} code points (+missing={}), baseline row {}, space_width={}",
            glyphs.len(),
            missing_glyph.is_some(),
            baseline_row,
            space_width
        );

        Self {
            source_identity: fnt.source_identity().cloned(),
            atlas_texture: engine.atlas_texture().cloned(),
            glyphs,
            missing_glyph,
            cell_height: fnt.cell_height,
            bitmap_rows: fnt.bitmap_rows,
            space_width,
            char_spacing: CHAR_SPACING,
            tab_width: TAB_WIDTH,
            tab_origin: TAB_ORIGIN,
            darken_texture,
            engine: RefCell::new(engine),
            cells_only: false,
            fit: Cell::new(Fit::NONE),
            raster: Cell::new(TextRaster::NATIVE),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_vector_test_font() -> BitFont {
        BitFont {
            source_identity: None,
            atlas_texture: None,
            glyphs: GlyphMap::new(),
            missing_glyph: None,
            cell_height: CELL_HEIGHT,
            bitmap_rows: BITMAP_ROWS,
            space_width: DEFAULT_SPACE_WIDTH,
            char_spacing: CHAR_SPACING,
            tab_width: TAB_WIDTH,
            tab_origin: TAB_ORIGIN,
            darken_texture: None,
            engine: RefCell::new(TextEngine::new(None)),
            cells_only: false,
            fit: Cell::new(Fit::NONE),
            raster: Cell::new(TextRaster::NATIVE),
        }
    }

    pub(crate) fn make_original_test_font(fnt: &FntFile) -> BitFont {
        BitFont::with_fnt(fnt, None)
    }

    pub(crate) fn make_test_font(glyph_widths: &[(u16, u32)], space_width: u32) -> BitFont {
        let mut glyphs = GlyphMap::new();
        for (cp, w) in glyph_widths {
            glyphs.insert(
                *cp,
                GlyphEntry {
                    uv_origin: [0.0, 0.0],
                    uv_size: [1.0, 1.0],
                    pixel_width: *w as f32,
                    glyph_id: 0,
                    cjk: false,
                },
            );
        }
        BitFont {
            source_identity: None,
            atlas_texture: None,
            glyphs,
            missing_glyph: Some(GlyphEntry {
                uv_origin: [0.0, 0.0],
                uv_size: [0.0, 0.0],
                pixel_width: 5.0,
                glyph_id: 0,
                cjk: false,
            }),
            cell_height: CELL_HEIGHT,
            bitmap_rows: BITMAP_ROWS,
            space_width,
            char_spacing: CHAR_SPACING,
            tab_width: TAB_WIDTH,
            tab_origin: TAB_ORIGIN,
            darken_texture: None,
            engine: RefCell::new(TextEngine::new(None)),
            cells_only: true,
            fit: Cell::new(Fit::NONE),
            raster: Cell::new(TextRaster::NATIVE),
        }
    }

    #[test]
    fn text_width_uses_fnt_space_width() {
        let font = make_test_font(&[(b'a' as u16, 6), (b'b' as u16, 6)], 4);

        assert_eq!(font.text_width("a b"), 19);
    }

    #[test]
    fn text_width_with_tab() {
        let font = make_test_font(&[(b'a' as u16, 6), (b'b' as u16, 6)], 4);

        assert_eq!(font.text_width("a\tb"), 72);
    }

    #[test]
    fn the_missing_glyph_stand_in_complements_the_mask() {
        let src = FntGlyph {
            slot: 1,
            width: 3,
            rgba: vec![
                255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0,
            ],
        };
        let stand_in = BitFont::missing_glyph_stand_in(&src);
        assert_eq!(
            stand_in.width, 3,
            "the width byte is copied, not recomputed"
        );
        let alpha: Vec<u8> = (0..6).map(|pixel| stand_in.rgba[pixel * 4 + 3]).collect();
        assert_eq!(
            alpha,
            vec![0, 0, 255, 255, 255, 255],
            "lit pixels clear and clear pixels fill, as `not row_byte` does"
        );
    }

    fn two_record_fnt() -> FntFile {
        const HEADER_BYTES: usize = 4 + 6 * 4;
        const TABLE_BYTES: usize = 65536 * 2;
        const STRIDE: usize = 3;
        let mut data = vec![0u8; HEADER_BYTES + TABLE_BYTES + STRIDE * 2];
        data[..4].copy_from_slice(&0x546E_6F66u32.to_le_bytes());
        for (i, field) in [20u32, 1, 2, 3, 2, STRIDE as u32].iter().enumerate() {
            data[4 + i * 4..8 + i * 4].copy_from_slice(&field.to_le_bytes());
        }
        for (codepoint, index) in [(0x58u16, 1u16), (0xB0, 2)] {

            let off = HEADER_BYTES + codepoint as usize * 2;
            data[off..off + 2].copy_from_slice(&index.to_le_bytes());
        }
        let glyphs = HEADER_BYTES + TABLE_BYTES;
        data[glyphs] = 7;
        data[glyphs + STRIDE] = 4;
        data[glyphs + STRIDE + 1] = 0xFF;
        data[glyphs + STRIDE + 2] = 0xFF;
        FntFile::from_bytes(&data).expect("synthetic FNT parses")
    }

    #[test]
    fn a_font_is_built_from_its_own_fnt_bytes_only() {
        let fnt = two_record_fnt();
        let font = make_original_test_font(&fnt);
        assert!(font.is_built_from(&two_record_fnt()));
        assert!(!font.is_built_from(&FntFile::solid_for_test(7)));
        assert!(!make_vector_test_font().is_built_from(&fnt));
    }

    #[test]
    fn the_missing_glyph_record_uses_the_table_byte_offset() {
        let record = BitFont::missing_glyph_record(&two_record_fnt())
            .expect("the fixture carries the stand-in");
        assert_eq!(
            record.width, 7,
            "the stand-in is the record at byte offset 0xB0 (codepoint 0x58, 'X'), not 0xB0 ('deg')"
        );
        assert!(
            record.rgba.chunks(4).all(|pixel| pixel[3] == 255),
            "'X' is clear where it is set in 'deg', so the cell fills"
        );
    }

    #[test]
    fn text_width_with_missing_glyph() {
        let font = make_test_font(&[(b'a' as u16, 6)], 4);

        assert_eq!(font.text_width("aX"), 13);
    }

    #[test]
    fn wrap_layout_breaks_at_last_space() {
        let font = make_test_font(&[(b'a' as u16, 6), (b'b' as u16, 6), (b'c' as u16, 6)], 4);
        let layout = font.wrap_layout("ab c", 20);
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.height, CELL_HEIGHT * 2);
    }

    #[test]
    fn wrap_layout_single_char_overflow_accepted() {
        let font = make_test_font(&[(b'a' as u16, 20)], 4);
        let layout = font.wrap_layout("a", 10);
        assert_eq!(layout.lines.len(), 1);

        assert_eq!(layout.lines[0].width, 21);
    }

    #[test]
    fn wrap_layout_crlf_one_newline() {
        let font = make_test_font(&[(b'a' as u16, 6), (b'b' as u16, 6)], 4);
        let layout = font.wrap_layout("a\r\nb", 1000);
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.height, CELL_HEIGHT * 2);
    }

    #[test]
    fn path_a_tint_is_the_encoded_colorref() {

        let font = make_test_font(&[(b'a' as u16, 6)], 4);
        let reveal = PathAReveal {
            count: 9,
            range: 8,
            base_rgb: [255, 255, 0],
            highlight_rgb: [255, 255, 255],
        };
        let (instances, _) = font.build_text_path_a("a", 0.0, 0.0, 1.0, 0.5, [0.0; 2], 0, reveal);
        assert_eq!(
            instances[0].tint,
            [248.0 / 255.0, 252.0 / 255.0, 30.0 / 255.0]
        );
    }

    #[test]
    fn path_a_heading_reveal_colours_each_glyph_by_its_unit() {

        let font = make_test_font(
            &[
                (b'M' as u16, 9),
                (b'o' as u16, 6),
                (b'd' as u16, 6),
                (b's' as u16, 5),
            ],
            4,
        );
        let tints = |instances: Vec<SpriteInstance>| {
            instances.iter().map(|glyph| glyph.tint).collect::<Vec<_>>()
        };
        for text in ["Mods", " Mods", "M o\td\r\ns"] {
            for count in 0..=text.encode_utf16().count() as u32 + 10 {
                let reveal = PathAReveal {
                    count,
                    range: 8,
                    base_rgb: [255, 255, 0],
                    highlight_rgb: [255, 255, 255],
                };
                let mut old = Vec::new();
                let drawn = text
                    .encode_utf16()
                    .enumerate()
                    .filter(|&(_, unit)| ![TAB_UNIT, CR_UNIT, LF_UNIT, SPACE_UNIT].contains(&unit));
                for (unit, _) in drawn {
                    let Some(rgb) = encoded_unit_rgb(unit as u32 + 1, reveal) else {
                        break;
                    };
                    old.push(rgb.map(|c| f32::from(c) / 255.0));
                }
                let (instances, consumed) =
                    font.build_text_path_a(text, 0.0, 0.0, 1.0, 0.5, [0.0; 2], 0, reveal);
                assert_eq!(tints(instances), old, "{text:?} at count {count}");
                let units = text.encode_utf16().count() as u32;
                let shown = if count == 0 {
                    units
                } else {
                    units.min(count - 1)
                };
                assert_eq!(consumed, shown, "{text:?} at count {count}");
            }
        }
    }

    #[test]
    fn missing_color_xor_starts_from_the_surface_unit() {

        let xored = BitFont::missing_color_xor([248.0 / 255.0, 252.0 / 255.0, 0.0]);
        assert_eq!(xored, [21.0 / 31.0, 21.0 / 63.0, 21.0 / 31.0]);
    }
}
