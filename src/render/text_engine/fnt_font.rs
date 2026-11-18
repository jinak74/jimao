use crate::assets::fnt_file::{FntFile, FntGlyph};
use crate::i18n::is_cjk_sized;

use super::fonts::{CJK_SIZE, LATIN_SIZE};

const UNITS_PER_EM: u16 = 5040;
const FAMILY_NAME: &str = "JIM GAME.FNT";

fn units_per_pixel(codepoint: u32) -> i32 {
    let size = if is_cjk_sized(codepoint) {
        CJK_SIZE
    } else {
        LATIN_SIZE
    };
    (f32::from(UNITS_PER_EM) / size).round() as i32
}

pub(crate) struct FntFont {
    pub(crate) face: Vec<u8>,

    pub(crate) glyph_ids: std::collections::HashMap<u16, u16>,
}

impl FntFont {
    pub(crate) fn build(fnt: &FntFile, baseline_row: u32, missing: Option<&FntGlyph>) -> Self {
        let mut codepoints: Vec<(u16, &FntGlyph)> = fnt
            .drawn_codepoints()
            .filter(|&(cp, _)| cp >= 0x20)
            .collect();
        codepoints.sort_unstable_by_key(|&(cp, _)| cp);

        let rows = fnt.bitmap_rows;

        let mut scratch = MergeScratch::default();
        let stand_in_px = units_per_pixel(0x58);
        let stand_in =
            missing.map(|glyph| PixelGlyph::merge(glyph, rows, stand_in_px, &mut scratch));
        let pixels: Vec<PixelGlyph> = codepoints
            .iter()
            .map(|&(cp, glyph)| {
                PixelGlyph::merge(glyph, rows, units_per_pixel(u32::from(cp)), &mut scratch)
            })
            .collect();
        let outlines = |width: f32| {
            let mut glyphs: Vec<GlyphOutline> = Vec::with_capacity(pixels.len() + 1);
            glyphs.push(match &stand_in {
                Some(glyph) => glyph.outline(baseline_row, width),
                None => GlyphOutline::empty((5.0 * stand_in_px as f32 * width).round() as i32),
            });
            glyphs.extend(
                pixels
                    .iter()
                    .map(|glyph| glyph.outline(baseline_row, width)),
            );
            glyphs
        };

        let mut groups: Vec<[u32; 3]> = Vec::new();
        for (index, &(cp, _)) in codepoints.iter().enumerate() {
            let gid = index as u32 + 1;
            match groups.last_mut() {
                Some(group)
                    if group[1] + 1 == u32::from(cp)
                        && group[2] + (group[1] - group[0]) + 1 == gid =>
                {
                    group[1] = u32::from(cp);
                }
                _ => groups.push([u32::from(cp), u32::from(cp), gid]),
            }
        }

        let latin_px = units_per_pixel(0x41);
        let ascent = baseline_row as i32 * latin_px;
        let descent = (rows as i32 - baseline_row as i32) * latin_px;
        let line_gap = (fnt.cell_height as i32 - rows as i32).max(0) * latin_px;
        let face = Writer::new(
            &outlines(1.0),
            &groups,
            ascent,
            descent,
            line_gap,
            FAMILY_NAME,
        )
        .finish();
        let glyph_ids = codepoints
            .iter()
            .enumerate()
            .map(|(index, &(cp, _))| (cp, index as u16 + 1))
            .collect();
        Self { face, glyph_ids }
    }
}

struct PixelGlyph {
    px: i32,

    width: usize,

    rects: Vec<[usize; 4]>,
}

#[derive(Default)]
struct MergeScratch {
    open: Vec<(usize, usize, usize)>,

    next_open: Vec<(usize, usize, usize)>,

    runs: Vec<(usize, usize)>,

    consumed: Vec<bool>,
}

impl PixelGlyph {
    fn merge(glyph: &FntGlyph, rows: u32, px: i32, scratch: &mut MergeScratch) -> Self {
        let width = glyph.width as usize;
        let lit = |x: usize, y: usize| {
            glyph
                .rgba
                .get((y * width + x) * 4 + 3)
                .is_some_and(|&alpha| alpha != 0)
        };
        let MergeScratch {
            open,
            next_open,
            runs,
            consumed,
        } = scratch;
        open.clear();
        let mut rects = Vec::new();
        for y in 0..=rows as usize {
            runs.clear();
            if y < rows as usize {
                let mut x = 0;
                while x < width {
                    if lit(x, y) {
                        let start = x;
                        while x < width && lit(x, y) {
                            x += 1;
                        }
                        runs.push((start, x));
                    } else {
                        x += 1;
                    }
                }
            }
            next_open.clear();
            consumed.clear();
            consumed.resize(runs.len(), false);
            for &(x0, x1, top) in open.iter() {
                let mut at = runs.partition_point(|run| *run < (x0, x1));
                while consumed.get(at) == Some(&true) && runs.get(at) == Some(&(x0, x1)) {
                    at += 1;
                }
                if runs.get(at) == Some(&(x0, x1)) {
                    consumed[at] = true;
                    next_open.push((x0, x1, top));
                } else {
                    rects.push([x0, x1, top, y]);
                }
            }
            for (at, &(x0, x1)) in runs.iter().enumerate() {
                if !consumed[at] {
                    next_open.push((x0, x1, y));
                }
            }
            std::mem::swap(open, next_open);
        }
        Self { px, width, rects }
    }

    fn outline(&self, baseline_row: u32, narrow: f32) -> GlyphOutline {
        let px = self.px;
        let column = |x: usize| (x as f32 * px as f32 * narrow).round() as i32;
        let row = |y: usize| (baseline_row as i32 - y as i32) * px;
        let rects = self
            .rects
            .iter()
            .map(|&[x0, x1, top, bottom]| [column(x0), row(bottom), column(x1), row(top)])
            .collect();
        GlyphOutline::empty(column(self.width + 1)).with_rects(rects)
    }
}

struct GlyphOutline {
    advance: u16,

    rects: Vec<[i32; 4]>,
}

impl GlyphOutline {
    fn empty(advance: i32) -> Self {
        Self {
            advance: advance.clamp(0, i32::from(u16::MAX)) as u16,
            rects: Vec::new(),
        }
    }

    fn with_rects(mut self, rects: Vec<[i32; 4]>) -> Self {
        self.rects = rects;
        self
    }

    fn bounds(&self) -> [i32; 4] {
        self.rects
            .iter()
            .fold([i32::MAX, i32::MAX, i32::MIN, i32::MIN], |b, r| {
                [
                    b[0].min(r[0]),
                    b[1].min(r[1]),
                    b[2].max(r[2]),
                    b[3].max(r[3]),
                ]
            })
    }

    fn encode(&self, out: &mut Vec<u8>, xs: &mut Vec<u8>, ys: &mut Vec<u8>) {
        if self.rects.is_empty() {
            return;
        }
        let [x_min, y_min, x_max, y_max] = self.bounds();
        push_i16(out, self.rects.len() as i32);
        for v in [x_min, y_min, x_max, y_max] {
            push_i16(out, v);
        }
        for i in 0..self.rects.len() {
            push_u16(out, (i * 4 + 3) as u32);
        }
        push_u16(out, 0);
        const ON_CURVE: u8 = 0x01;
        const X_SAME: u8 = 0x10;
        const Y_SAME: u8 = 0x20;
        let points = self
            .rects
            .iter()
            .flat_map(|&[x0, y0, x1, y1]| [[x0, y1], [x1, y1], [x1, y0], [x0, y0]]);
        let mut previous = [0, 0];
        xs.clear();
        ys.clear();

        for point in points {
            let (dx, dy) = (point[0] - previous[0], point[1] - previous[1]);
            let mut flag = ON_CURVE;
            if dx == 0 {
                flag |= X_SAME;
            } else {
                push_i16(xs, dx);
            }
            if dy == 0 {
                flag |= Y_SAME;
            } else {
                push_i16(ys, dy);
            }
            out.push(flag);
            previous = point;
        }
        out.extend_from_slice(xs);
        out.extend_from_slice(ys);
    }
}

fn push_u16(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&(v as u16).to_be_bytes());
}
fn push_i16(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&(v as i16).to_be_bytes());
}
fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

struct Writer {
    tables: Vec<([u8; 4], Vec<u8>)>,
}

impl Writer {
    fn new(
        glyphs: &[GlyphOutline],
        groups: &[[u32; 3]],
        ascent: i32,
        descent: i32,
        line_gap: i32,
        family: &str,
    ) -> Self {
        let mut glyf = Vec::new();
        let mut loca = Vec::with_capacity((glyphs.len() + 1) * 4);
        let (mut max_points, mut max_contours) = (0u32, 0u32);
        let mut bbox = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        let mut hmtx = Vec::with_capacity(glyphs.len() * 4);
        let mut advance_max = 0u16;
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for glyph in glyphs {
            push_u32(&mut loca, glyf.len() as u32);
            glyph.encode(&mut glyf, &mut xs, &mut ys);
            while glyf.len() % 4 != 0 {
                glyf.push(0);
            }
            let lsb = if glyph.rects.is_empty() {
                0
            } else {
                let b = glyph.bounds();
                bbox = [
                    bbox[0].min(b[0]),
                    bbox[1].min(b[1]),
                    bbox[2].max(b[2]),
                    bbox[3].max(b[3]),
                ];
                b[0]
            };
            max_points = max_points.max(glyph.rects.len() as u32 * 4);
            max_contours = max_contours.max(glyph.rects.len() as u32);
            advance_max = advance_max.max(glyph.advance);
            push_u16(&mut hmtx, u32::from(glyph.advance));
            push_i16(&mut hmtx, lsb);
        }
        push_u32(&mut loca, glyf.len() as u32);
        if bbox[0] > bbox[2] {
            bbox = [0, 0, 0, 0];
        }
        let num_glyphs = glyphs.len() as u32;

        let mut head = Vec::with_capacity(54);
        push_u32(&mut head, 0x0001_0000);
        push_u32(&mut head, 0x0001_0000);
        push_u32(&mut head, 0);
        push_u32(&mut head, 0x5F0F_3CF5);
        push_u16(&mut head, 0x000B);
        push_u16(&mut head, u32::from(UNITS_PER_EM));
        head.extend_from_slice(&[0; 16]);
        for v in bbox {
            push_i16(&mut head, v);
        }
        push_u16(&mut head, 0);
        push_u16(&mut head, 8);
        push_i16(&mut head, 2);
        push_i16(&mut head, 1);
        push_i16(&mut head, 0);

        let mut hhea = Vec::with_capacity(36);
        push_u32(&mut hhea, 0x0001_0000);
        push_i16(&mut hhea, ascent);
        push_i16(&mut hhea, -descent);
        push_i16(&mut hhea, line_gap);
        push_u16(&mut hhea, u32::from(advance_max));
        push_i16(&mut hhea, bbox[0].min(0));
        push_i16(&mut hhea, 0);
        push_i16(&mut hhea, bbox[2]);
        push_i16(&mut hhea, 1);
        push_i16(&mut hhea, 0);
        push_i16(&mut hhea, 0);
        hhea.extend_from_slice(&[0; 8]);
        push_i16(&mut hhea, 0);
        push_u16(&mut hhea, num_glyphs);

        let mut maxp = Vec::with_capacity(32);
        push_u32(&mut maxp, 0x0001_0000);
        push_u16(&mut maxp, num_glyphs);
        push_u16(&mut maxp, max_points);
        push_u16(&mut maxp, max_contours);
        push_u16(&mut maxp, 0);
        push_u16(&mut maxp, 0);
        push_u16(&mut maxp, 2);
        maxp.extend_from_slice(&[0; 18]);

        let latin_px = units_per_pixel(0x41);
        let mut os2 = Vec::with_capacity(96);
        push_u16(&mut os2, 4);
        push_i16(&mut os2, 6 * latin_px);
        push_u16(&mut os2, 400);
        push_u16(&mut os2, 5);
        push_u16(&mut os2, 0);
        os2.extend_from_slice(&[0; 20]);
        push_i16(&mut os2, 0);
        os2.extend_from_slice(&[0; 10]);
        os2.extend_from_slice(&[0; 16]);
        os2.extend_from_slice(b"JIM ");
        push_u16(&mut os2, 0x00C0);
        let first = groups.first().map_or(0x20, |g| g[0]).min(0xFFFF);
        let last = groups.last().map_or(0x20, |g| g[1]).min(0xFFFF);
        push_u16(&mut os2, first);
        push_u16(&mut os2, last);
        push_i16(&mut os2, ascent);
        push_i16(&mut os2, -descent);
        push_i16(&mut os2, line_gap);
        push_u16(&mut os2, ascent as u32);
        push_u16(&mut os2, descent as u32);
        os2.extend_from_slice(&[0; 8]);
        push_i16(&mut os2, 7 * latin_px);
        push_i16(&mut os2, 9 * latin_px);
        push_u16(&mut os2, 0);
        push_u16(&mut os2, 0x20);
        push_u16(&mut os2, 0);

        let mut cmap = Vec::new();
        push_u16(&mut cmap, 0);
        push_u16(&mut cmap, 1);
        push_u16(&mut cmap, 3);
        push_u16(&mut cmap, 10);
        push_u32(&mut cmap, 12);
        push_u16(&mut cmap, 12);
        push_u16(&mut cmap, 0);
        push_u32(&mut cmap, 16 + groups.len() as u32 * 12);
        push_u32(&mut cmap, 0);
        push_u32(&mut cmap, groups.len() as u32);
        for group in groups {
            for v in group {
                push_u32(&mut cmap, *v);
            }
        }

        let mut post = Vec::with_capacity(32);
        push_u32(&mut post, 0x0003_0000);
        post.extend_from_slice(&[0; 28]);

        let postscript = family
            .replacen(FAMILY_NAME, "JIM-GAMEFNT", 1)
            .replace(' ', "-");
        let names = [
            (1, family),
            (2, "Regular"),
            (4, family),
            (6, postscript.as_str()),
        ];
        let mut name = Vec::new();
        push_u16(&mut name, 0);
        push_u16(&mut name, names.len() as u32);
        push_u16(&mut name, 6 + names.len() as u32 * 12);
        let mut strings = Vec::with_capacity(names.len());
        for (id, text) in names {
            let encoded: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            for v in [3, 1, 0x0409, id, encoded.len() as u32, strings.len() as u32] {
                push_u16(&mut name, v);
            }
            strings.extend_from_slice(&encoded);
        }
        name.extend_from_slice(&strings);

        Self {
            tables: vec![
                (*b"OS/2", os2),
                (*b"cmap", cmap),
                (*b"glyf", glyf),
                (*b"head", head),
                (*b"hhea", hhea),
                (*b"hmtx", hmtx),
                (*b"loca", loca),
                (*b"maxp", maxp),
                (*b"name", name),
                (*b"post", post),
            ],
        }
    }

    fn finish(self) -> Vec<u8> {
        let count = self.tables.len() as u32;
        let entry_selector = 31 - count.leading_zeros();
        let search_range = (1u32 << entry_selector) * 16;
        let tables_len: usize = self
            .tables
            .iter()
            .map(|(_, data)| data.len().next_multiple_of(4))
            .sum();
        let mut out = Vec::with_capacity(12 + self.tables.len() * 16 + tables_len);
        push_u32(&mut out, 0x0001_0000);
        push_u16(&mut out, count);
        push_u16(&mut out, search_range);
        push_u16(&mut out, entry_selector);
        push_u16(&mut out, count * 16 - search_range);
        let mut offset = 12 + count * 16;
        for (tag, data) in &self.tables {
            out.extend_from_slice(tag);
            push_u32(&mut out, checksum(data));
            push_u32(&mut out, offset);
            push_u32(&mut out, data.len() as u32);
            offset += data.len().next_multiple_of(4) as u32;
        }
        for (_, data) in &self.tables {
            out.extend_from_slice(data);
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
        out
    }
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}
