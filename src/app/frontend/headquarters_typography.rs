use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use parley::fontique::Blob;
use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontWeight, Layout,
    LayoutContext, OverflowWrap, PositionedLayoutItem, StyleProperty,
};
use swash::FontRef;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Vector;

use crate::render::atlas_growth::ShelfCursor;
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::gpu::GpuContext;
use crate::render::text_engine::fonts::FACES;
use crate::ui::shell::geom::RectPx;

const ATLAS_EDGE: u32 = 2048;
const SUBPIXELS: f32 = 4.0;
const LAYOUT_CACHE_LIMIT: usize = 2048;

#[derive(Clone, Copy)]
pub(crate) enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub(crate) struct TextStyle {
    pub(crate) pixels: f32,
    pub(crate) bold: bool,
    pub(crate) align: TextAlign,
    pub(crate) color: [f32; 3],
    pub(crate) depth: f32,
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct GlyphKey {
    face: usize,
    axes: usize,
    id: u16,
    size: u16,
    phase: u8,
}

#[derive(Clone, Copy)]
struct Glyph {
    uv_origin: [f32; 2],
    uv_size: [f32; 2],
    size: [f32; 2],
    offset: [f32; 2],
}

#[derive(Hash, PartialEq, Eq)]
struct LayoutKey {
    text: String,
    size: u16,
    bold: bool,
    width: Option<i32>,
}

struct Shaper {
    fonts: FontContext,
    context: LayoutContext<()>,
    families: Vec<String>,
    faces: Vec<FontRef<'static>>,
    face_ids: HashMap<(u64, u32), usize>,
    locale: Option<parley::Language>,
    language_revision: Option<u64>,
    layouts: HashMap<LayoutKey, Arc<Layout<()>>>,
    axes: Vec<Vec<i16>>,
    scale: ScaleContext,
    glyphs: HashMap<GlyphKey, Option<Glyph>>,
    shelf: ShelfCursor,
    full: bool,
}

pub(crate) struct HeadquartersFont {
    queue: wgpu::Queue,
    texture: wgpu::Texture,
    batch: BatchTexture,
    edge: u32,
    shaper: RefCell<Shaper>,
}

impl HeadquartersFont {
    pub(crate) fn new(gpu: &GpuContext, renderer: &BatchRenderer) -> Result<Self> {
        let mut fonts = FontContext {
            collection: parley::fontique::Collection::new(parley::fontique::CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            source_cache: Default::default(),
        };
        let mut families = Vec::with_capacity(FACES.len());
        let mut faces = Vec::with_capacity(FACES.len());
        let mut face_ids = HashMap::with_capacity(FACES.len());
        for &file in FACES {
            let blob = Blob::new(Arc::new(file));
            let registered = fonts.collection.register_fonts(blob.clone(), None);
            ensure!(
                !registered.is_empty(),
                "could not register a headquarters font"
            );
            for (family, members) in registered {
                if let Some(name) = fonts.collection.family_name(family)
                    && !families.iter().any(|known| known == name)
                {
                    families.push(name.to_owned());
                }
                for member in members {
                    let index = member.index();
                    let face = FontRef::from_index(file, index as usize)
                        .context("could not read a headquarters font outline")?;
                    face_ids.insert((blob.id(), index), faces.len());
                    faces.push(face);
                }
            }
        }
        let edge = ATLAS_EDGE.min(gpu.device.limits().max_texture_dimension_2d);
        let blank = vec![0; (edge * edge * 4) as usize];
        let (texture, batch) = renderer.create_updatable_texture(
            &gpu.device,
            &gpu.queue,
            &blank,
            edge,
            edge,
            wgpu::FilterMode::Linear,
        );
        Ok(Self {
            queue: gpu.queue.clone(),
            texture,
            batch,
            edge,
            shaper: RefCell::new(Shaper {
                fonts,
                context: LayoutContext::new(),
                families,
                faces,
                face_ids,
                locale: None,
                language_revision: None,
                layouts: HashMap::new(),
                axes: Vec::new(),
                scale: ScaleContext::new(),
                glyphs: HashMap::new(),
                shelf: ShelfCursor::new(edge, edge),
                full: false,
            }),
        })
    }

    pub(crate) fn begin_frame(&self) {
        let mut shaper = self.shaper.borrow_mut();
        let (revision, tag, _) = crate::i18n::interface_language();
        if shaper.language_revision != Some(revision) {
            shaper.language_revision = Some(revision);
            shaper.locale = parley::Language::parse(&tag).ok();
            shaper.layouts.clear();
        }
        if shaper.full {
            shaper.glyphs.clear();
            shaper.shelf = ShelfCursor::new(self.edge, self.edge);
            shaper.full = false;
        }
    }

    pub(crate) fn atlas(&self) -> &BatchTexture {
        &self.batch
    }

    pub(crate) fn width(&self, text: &str, pixels: f32, bold: bool) -> f32 {
        self.shaper
            .borrow_mut()
            .layout(text, size_key(pixels), bold, None)
            .width()
    }

    pub(crate) fn line(&self, text: &str, bounds: RectPx, style: TextStyle) -> Vec<SpriteInstance> {
        self.draw(text, bounds, style, false)
    }

    pub(crate) fn paragraph(
        &self,
        text: &str,
        bounds: RectPx,
        style: TextStyle,
    ) -> Vec<SpriteInstance> {
        self.draw(text, bounds, style, true)
    }

    fn draw(
        &self,
        text: &str,
        bounds: RectPx,
        style: TextStyle,
        wrap: bool,
    ) -> Vec<SpriteInstance> {
        if text.is_empty() || bounds.w <= 0 || bounds.h <= 0 {
            return Vec::new();
        }
        let mut shaper = self.shaper.borrow_mut();
        let (layout, center_vertically) = if wrap {
            (
                shaper.layout(text, size_key(style.pixels), style.bold, Some(bounds.w)),
                false,
            )
        } else {
            (shaper.single_line(text, bounds.w as f32, style), true)
        };
        let top = bounds.y as f32
            + if center_vertically {
                ((bounds.h as f32 - layout.height()) * 0.5).max(0.0)
            } else {
                0.0
            };
        let mut instances = Vec::new();
        for line in layout.lines() {
            let metrics = line.metrics();
            let width = (metrics.advance - metrics.hanging_advance).max(0.0);
            let remainder = (bounds.w as f32 - width).max(0.0);
            let left = bounds.x as f32
                + match style.align {
                    TextAlign::Left => 0.0,
                    TextAlign::Center => remainder / 2.0,
                    TextAlign::Right => remainder,
                };
            if top + metrics.block_min_coord >= (bounds.y + bounds.h) as f32 {
                break;
            }
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let font = run.run().font();
                let Some(&face) = shaper.face_ids.get(&(font.data.id(), font.index)) else {
                    continue;
                };
                let axes = shaper.intern_axes(
                    run.run()
                        .normalized_coords()
                        .iter()
                        .map(|coord| coord.to_bits()),
                );
                let size = size_key(run.run().font_size());
                for glyph in run.positioned_glyphs() {
                    let x = ((left + glyph.x) * SUBPIXELS).round() / SUBPIXELS;
                    let baseline = (top + glyph.y).round();
                    let phase = (x.fract() * SUBPIXELS).round() as i32;
                    let key = GlyphKey {
                        face,
                        axes,
                        id: glyph.id as u16,
                        size,
                        phase: phase.rem_euclid(SUBPIXELS as i32) as u8,
                    };
                    if let Some(mask) = self.glyph(&mut shaper, key) {
                        let instance = SpriteInstance {
                            position: [x.floor() + mask.offset[0], baseline + mask.offset[1]],
                            size: mask.size,
                            uv_origin: mask.uv_origin,
                            uv_size: mask.uv_size,
                            depth: style.depth,
                            tint: style.color,
                            alpha: 1.0,
                            ..Default::default()
                        };
                        if let Some(instance) = clip(instance, bounds) {
                            instances.push(instance);
                        }
                    }
                }
            }
        }
        instances
    }

    fn glyph(&self, shaper: &mut Shaper, key: GlyphKey) -> Option<Glyph> {
        if let Some(cached) = shaper.glyphs.get(&key) {
            return *cached;
        }
        let mut scaler = shaper
            .scale
            .builder(shaper.faces[key.face])
            .size(f32::from(key.size) / SUBPIXELS)
            .normalized_coords(shaper.axes[key.axes].iter())
            .hint(true)
            .build();
        let image = Render::new(&[Source::Outline])
            .offset(Vector::new(f32::from(key.phase) / SUBPIXELS, 0.0))
            .render(&mut scaler, key.id);
        let Some(image) =
            image.filter(|image| image.placement.width > 0 && image.placement.height > 0)
        else {
            shaper.glyphs.insert(key, None);
            return None;
        };
        let placement = image.placement;
        let [width, height] = [placement.width + 2, placement.height + 2];
        let Some([x, y]) = shaper.shelf.place(width, height) else {
            shaper.full = true;
            return None;
        };

        // 투명한 한 픽셀을 둘러 선형 필터가 이웃 글리프를 읽지 않도록 한다.
        let mut rgba = vec![255; (width * height * 4) as usize];
        for alpha in rgba.iter_mut().skip(3).step_by(4) {
            *alpha = 0;
        }
        for (row, scan) in image
            .data
            .chunks_exact(placement.width as usize)
            .enumerate()
        {
            let start = ((row + 1) * width as usize + 1) * 4 + 3;
            for (index, &alpha) in scan.iter().enumerate() {
                rgba[start + index * 4] = alpha;
            }
        }

        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let dimension = self.edge as f32;
        let size = [placement.width as f32, placement.height as f32];
        let mask = Glyph {
            uv_origin: [(x + 1) as f32 / dimension, (y + 1) as f32 / dimension],
            uv_size: size.map(|side| side / dimension),
            size,
            offset: [placement.left as f32, -placement.top as f32],
        };
        shaper.glyphs.insert(key, Some(mask));
        Some(mask)
    }
}

impl Shaper {
    fn layout(&mut self, text: &str, size: u16, bold: bool, width: Option<i32>) -> Arc<Layout<()>> {
        let key = LayoutKey {
            text: text.to_owned(),
            size,
            bold,
            width,
        };
        if let Some(layout) = self.layouts.get(&key) {
            return Arc::clone(layout);
        }

        let families: Vec<_> = self
            .families
            .iter()
            .map(|name| FontFamilyName::Named(std::borrow::Cow::Borrowed(name.as_str())))
            .collect();
        let mut builder = self
            .context
            .ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(StyleProperty::FontFamily(FontFamily::List(
            std::borrow::Cow::Borrowed(&families),
        )));
        builder.push_default(StyleProperty::FontSize(f32::from(size) / SUBPIXELS));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(if bold {
            660.0
        } else {
            450.0
        })));
        builder.push_default(StyleProperty::Locale(self.locale.clone()));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        let mut layout = builder.build(text);
        layout.break_all_lines(width.map(|pixels| pixels as f32));
        layout.align(Alignment::Left, AlignmentOptions::default());
        let layout = Arc::new(layout);
        if self.layouts.len() >= LAYOUT_CACHE_LIMIT {
            self.layouts.clear();
        }
        self.layouts.insert(key, Arc::clone(&layout));
        layout
    }

    fn single_line(&mut self, text: &str, width: f32, style: TextStyle) -> Arc<Layout<()>> {
        let text = text.split(['\n', '\r']).next().unwrap_or_default();
        let mut size = size_key(style.pixels);
        let mut layout = self.layout(text, size, style.bold, None);
        if layout.width() > width && matches!(style.align, TextAlign::Center) {
            let pixels = style.pixels * (width / layout.width()).max(0.73);
            size = size_key(pixels);
            layout = self.layout(text, size, style.bold, None);
        }
        if layout.width() <= width {
            return layout;
        }
        let ellipsis = self.layout("…", size, style.bold, None);
        if ellipsis.width() > width {
            return self.layout("", size, style.bold, None);
        }

        let mut cuts: Vec<_> = text.char_indices().map(|(index, _)| index).collect();
        cuts.push(text.len());
        let mut first = 0;
        let mut last = cuts.len() - 1;
        while first < last {
            let middle = (first + last).div_ceil(2);
            let option = format!("{}…", &text[..cuts[middle]]);
            if self.layout(&option, size, style.bold, None).width() <= width {
                first = middle;
            } else {
                last = middle - 1;
            }
        }
        self.layout(
            &format!("{}…", &text[..cuts[first]]),
            size,
            style.bold,
            None,
        )
    }

    fn intern_axes(&mut self, axes: impl Iterator<Item = i16>) -> usize {
        let axes: Vec<_> = axes.collect();
        if let Some(index) = self.axes.iter().position(|known| known == &axes) {
            return index;
        }
        self.axes.push(axes);
        self.axes.len() - 1
    }
}

fn size_key(pixels: f32) -> u16 {
    (pixels.clamp(6.0, 192.0) * SUBPIXELS).round() as u16
}

fn clip(mut image: SpriteInstance, bounds: RectPx) -> Option<SpriteInstance> {
    let starts = [bounds.x as f32, bounds.y as f32];
    let ends = [(bounds.x + bounds.w) as f32, (bounds.y + bounds.h) as f32];
    for axis in 0..2 {
        let first = image.position[axis].max(starts[axis]);
        let last = (image.position[axis] + image.size[axis]).min(ends[axis]);
        if last <= first {
            return None;
        }
        let ratio = image.uv_size[axis] / image.size[axis];
        image.uv_origin[axis] += (first - image.position[axis]) * ratio;
        image.position[axis] = first;
        image.size[axis] = last - first;
        image.uv_size[axis] = (last - first) * ratio;
    }
    Some(image)
}
