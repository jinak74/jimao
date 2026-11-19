use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::map::terrain::{self, TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::gpu::GpuContext;
use crate::render::interface_picture::PictureSizes;
use crate::sim::production::{BuildingPlacementCell, BuildingPlacementPreview};
use crate::sim::selection::SelectionState;

const DRAG_RECT_COLOR: [u8; 4] = [255, 255, 255, 255];

const DRAG_RECT_DEPTH: f32 = 0.001;

const DRAG_RECT_THICKNESS: f32 = 1.0;

const FORMATION_DOT_SIZE: f32 = 6.0;
const FORMATION_DOT_CORE_ALPHA: f32 = 0.75;
const FORMATION_DOT_EDGE_ALPHA: f32 = 0.35;
const FORMATION_DOT: [(f32, f32, f32, f32, f32); 5] = [
    (1.0, 0.0, 4.0, 1.0, FORMATION_DOT_EDGE_ALPHA),
    (1.0, 5.0, 4.0, 1.0, FORMATION_DOT_EDGE_ALPHA),
    (0.0, 1.0, 1.0, 4.0, FORMATION_DOT_EDGE_ALPHA),
    (5.0, 1.0, 1.0, 4.0, FORMATION_DOT_EDGE_ALPHA),
    (1.0, 1.0, 4.0, 4.0, FORMATION_DOT_CORE_ALPHA),
];

pub struct SelectionOverlay {

    drag_texture: BatchTexture,

    placement_shape: Option<CenteredShapeStrip>,

    white_texture: BatchTexture,

    diamond_outline_texture: BatchTexture,

    diamond_filled_texture: BatchTexture,

    pipbrd: Option<CenteredShapeStrip>,

    scale_pips: Option<CenteredShapeStrip>,

    bomb_clock: Option<CenteredShapeStrip>,

    talk_bubble: Option<CenteredShapeStrip>,

    repair_wrench: Option<CenteredShapeStrip>,

    power_off: Option<CenteredShapeStrip>,

    pips: Option<CenteredShapeStrip>,

    #[cfg(feature = "phobos")]
    digital_shapes: Vec<Option<CenteredShapeStrip>>,

    insignia_shapes: NamedStrips,

    ares_bomb_images: NamedStrips,
}

#[derive(Default)]
struct NamedStrips {
    strips: Vec<CenteredShapeStrip>,
    by_name: std::collections::HashMap<String, usize>,
}

impl NamedStrips {
    fn insert(&mut self, name: String, strip: CenteredShapeStrip) {
        self.by_name.insert(name, self.strips.len());
        self.strips.push(strip);
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    fn get(&self, name: &str) -> Option<&CenteredShapeStrip> {
        self.strips.get(self.index(name)?)
    }
}

pub struct CenteredShapeStrip {
    texture: BatchTexture,
    atlas_w: f32,
    atlas_h: f32,

    shape_w: u32,

    shape_h: u32,
    frames: Vec<CenteredShapeFrame>,
}

struct CenteredShapeFrame {
    x: u32,
    w: u32,
    h: u32,

    offset: (i32, i32),

    raw_offset: (i32, i32),
}

impl CenteredShapeStrip {
    pub fn texture(&self) -> &BatchTexture {
        &self.texture
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn instance(&self, frame: usize, point: (f32, f32), depth: f32) -> Option<SpriteInstance> {
        let f = self.frames.get(frame).filter(|f| f.w > 0 && f.h > 0)?;
        Some(SpriteInstance {
            position: [point.0 + f.offset.0 as f32, point.1 + f.offset.1 as f32],
            size: [f.w as f32, f.h as f32],
            uv_origin: [f.x as f32 / self.atlas_w, 0.0],
            uv_size: [f.w as f32 / self.atlas_w, f.h as f32 / self.atlas_h],
            depth,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        })
    }

    pub fn raw_instance(
        &self,
        frame: usize,
        point: (f32, f32),
        depth: f32,
    ) -> Option<SpriteInstance> {
        let f = self.frames.get(frame).filter(|f| f.w > 0 && f.h > 0)?;
        Some(SpriteInstance {
            position: [
                point.0 + f.raw_offset.0 as f32,
                point.1 + f.raw_offset.1 as f32,
            ],
            size: [f.w as f32, f.h as f32],
            uv_origin: [f.x as f32 / self.atlas_w, 0.0],
            uv_size: [f.w as f32 / self.atlas_w, f.h as f32 / self.atlas_h],
            depth,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        })
    }

    pub fn width(&self) -> u32 {
        self.shape_w
    }

    pub fn height(&self) -> u32 {
        self.shape_h
    }

    pub(crate) fn building_placement_instance(
        &self,
        draw: PlacementCellDraw,
        alpha: f32,
    ) -> Option<SpriteInstance> {
        let PlacementCellDraw { cell, frame } = draw;

        let (x, y) = terrain::iso_to_screen(cell.coord.0, cell.coord.1, cell.level as u8);
        let mut instance = self.instance(frame, (x + 30.0, y - 1.0), 0.0)?;
        instance.palette_light = crate::render::palette_light::PaletteLight::plain(53, 1000);
        instance.alpha = alpha;
        Some(instance)
    }

    pub(crate) fn from_assets_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        sizes: PictureSizes<'_>,
        shp_name: &str,
        pal_name: &str,
    ) -> Option<Self> {
        use crate::render::interface_picture::{ArtShape, find};
        use crate::render::shell_ui_style_assets::{decode_ui_shp, ui_art_candidates};
        let shp = ui_art_candidates(assets, shp_name).find_map(|asset| {
            if assets.mod_selected() {
                decode_ui_shp(asset.bytes).ok()
            } else {
                ShpFile::from_bytes(asset.bytes).ok()
            }
        });
        let picture = find(
            shp_name,
            shp.as_ref().map(ArtShape::of_shp),
            sizes,
            false,
            |name| {
                ui_art_candidates(assets, name)
                    .next()
                    .map(|asset| asset.bytes)
            },
        )
        .and_then(|found| found.game_frames());
        let strip = match picture {
            Some(frames) => Self::from_picture_on_device(device, queue, batch, &frames, None)?,
            None => {
                let palette = ui_art_candidates(assets, pal_name)
                    .find_map(|asset| Palette::from_bytes(asset.bytes).ok())?;
                Self::from_shp_on_device(device, queue, batch, shp.as_ref()?, &palette)?
            }
        };
        log::info!(
            "{shp_name} strip in {pal_name}: {}x{}, {} frames",
            strip.atlas_w,
            strip.atlas_h,
            strip.frames.len()
        );
        Some(strip)
    }

    pub(crate) fn from_shp_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        shp: &ShpFile,
        palette: &Palette,
    ) -> Option<Self> {
        let atlas_w: u32 = shp
            .frames
            .iter()
            .map(|f| u32::from(f.frame_width))
            .sum::<u32>()
            .max(1);
        let atlas_h: u32 = shp
            .frames
            .iter()
            .map(|f| u32::from(f.frame_height))
            .max()
            .unwrap_or(0)
            .max(1);
        if atlas_w.max(atlas_h) > device.limits().max_texture_dimension_2d {
            return None;
        }
        let mut rgba = vec![0u8; (atlas_w * atlas_h * 4) as usize];

        let mut indices = vec![0u8; (atlas_w * atlas_h) as usize];
        let mut frames = Vec::with_capacity(shp.frames.len());
        let mut x = 0;
        for (frame_index, frame) in shp.frames.iter().enumerate() {
            let (w, h) = (u32::from(frame.frame_width), u32::from(frame.frame_height));
            let frame_rgba = shp.frame_to_rgba(frame_index, palette).ok()?;
            let row = w as usize;
            for py in 0..h {
                let src = (py * w) as usize;
                let dst = (py * atlas_w + x) as usize;
                indices[dst..dst + row].copy_from_slice(&frame.pixels[src..src + row]);
                rgba[dst * 4..(dst + row) * 4]
                    .copy_from_slice(&frame_rgba[src * 4..(src + row) * 4]);
            }
            frames.push(CenteredShapeFrame {
                x,
                w,
                h,
                offset: (
                    i32::from(frame.frame_x) - i32::from(shp.width / 2),
                    i32::from(frame.frame_y) - i32::from(shp.height / 2),
                ),
                raw_offset: (i32::from(frame.frame_x), i32::from(frame.frame_y)),
            });
            x += w;
        }
        Some(Self {
            texture: batch.create_texture_on_device(
                device,
                queue,
                &rgba,
                atlas_w,
                atlas_h,
                Some(&indices),
            ),
            atlas_w: atlas_w as f32,
            atlas_h: atlas_h as f32,
            shape_w: u32::from(shp.width),
            shape_h: u32::from(shp.height),
            frames,
        })
    }

    pub(crate) fn from_picture_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        picture: &crate::render::picture_atlas::GamePictureFrames,
        ramp: Option<&[crate::assets::pal_file::Color; crate::render::picture_atlas::RAMP_SIZE]>,
    ) -> Option<Self> {
        use crate::render::picture_atlas::{HouseColor, PageSprite, PicturePage};
        let house = ramp.map_or(HouseColor::Own, HouseColor::Baked);

        let sprites: Vec<Option<PageSprite>> = picture.hd_page_sprites(house);

        let scale = sprites
            .iter()
            .flatten()
            .map(|sprite| sprite.scale)
            .next()
            .unwrap_or(1);
        let gap = 1 << crate::render::picture_atlas::ZOOM_OUT_LEVELS;
        let word = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        let [canvas_w, canvas_h] = picture.canvas;
        let mut frames = Vec::with_capacity(sprites.len());
        let mut placed: Vec<(&PageSprite, [u32; 2])> = Vec::with_capacity(sprites.len());
        let mut x = gap;
        for sprite in &sprites {
            let Some(sprite) = sprite else {
                frames.push(CenteredShapeFrame {
                    x,
                    w: 0,
                    h: 0,
                    offset: (0, 0),
                    raw_offset: (0, 0),
                });
                continue;
            };
            let [w, h] = sprite.size;
            placed.push((sprite, [x, 0]));
            let [left, top] = sprite.origin.map(word);
            frames.push(CenteredShapeFrame {
                x,
                w,
                h,
                offset: (left - word(canvas_w / 2), top - word(canvas_h / 2)),
                raw_offset: (left, top),
            });
            x += w + gap;
        }

        let height = sprites
            .iter()
            .flatten()
            .map(|sprite| sprite.size[1])
            .max()
            .unwrap_or(0);
        let max_side = device.limits().max_texture_dimension_2d;
        let page = PicturePage::compose(scale, [x, height + gap], max_side, &placed);
        let [atlas_w, atlas_h] = page.uv_extent();
        Some(Self {
            texture: crate::render::picture_zoom::page_texture(device, queue, batch, &page),
            atlas_w,
            atlas_h,
            shape_w: canvas_w,
            shape_h: canvas_h,
            frames,
        })
    }

    pub fn build_building_preview(
        &self,
        draws: &[PlacementCellDraw],
        alpha: f32,
    ) -> Vec<SpriteInstance> {
        draws
            .iter()
            .filter_map(|draw| self.building_placement_instance(*draw, alpha))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementCellDraw {
    pub cell: BuildingPlacementCell,
    pub frame: usize,
}

fn placement_sort_key(cell: BuildingPlacementCell) -> (i16, i16) {
    (cell.coord.0 as i16, cell.coord.1 as i16)
}

fn sorted_placement_indices(cells: &[BuildingPlacementCell]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by_key(|&index| placement_sort_key(cells[index]));
    order
}

fn admission_frame(cell: BuildingPlacementCell) -> usize {
    if cell.valid {
        0
    } else {
        usize::from(cell.slope) + 2
    }
}

pub fn placement_cell_draws(
    current: Option<&BuildingPlacementPreview>,
    pending: Option<&BuildingPlacementPreview>,
    cursor_over_battlefield: bool,
) -> Vec<PlacementCellDraw> {
    if current.is_some() && !cursor_over_battlefield {
        return Vec::new();
    }
    let pending_cells = pending.map_or(&[][..], |preview| preview.cells.as_slice());
    let pending_order = sorted_placement_indices(pending_cells);
    let mut draws = Vec::with_capacity(
        current.map_or(0, |preview| {
            preview.cells.len() + preview.wall_autofill_cells.len()
        }) + pending_cells.len(),
    );
    if let Some(current) = current {
        for &index in &sorted_placement_indices(&current.cells) {
            let cell = current.cells[index];
            let marked = pending_order
                .binary_search_by_key(&placement_sort_key(cell), |&mark| {
                    placement_sort_key(pending_cells[mark])
                })
                .is_ok();
            let frame = if marked { 1 } else { admission_frame(cell) };
            draws.push(PlacementCellDraw { cell, frame });
        }

        draws.extend(
            current
                .wall_autofill_cells
                .iter()
                .map(|&cell| PlacementCellDraw {
                    cell,
                    frame: admission_frame(cell),
                }),
        );
    }
    draws.extend(
        pending_order
            .into_iter()
            .map(|index| PlacementCellDraw {
                cell: pending_cells[index],
                frame: 1,
            }),
    );
    draws
}

impl SelectionOverlay {

    pub fn new(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: Option<&AssetManager>,
        sizes: PictureSizes<'_>,
    ) -> Self {
        Self::new_on_device(&gpu.device, &gpu.queue, batch, assets, sizes)
    }

    pub(crate) fn new_on_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: Option<&AssetManager>,
        sizes: PictureSizes<'_>,
    ) -> Self {
        let drag_texture: BatchTexture = batch.create_texture_on_device(
            device,
            queue,
            &generate_solid_color(DRAG_RECT_COLOR),
            2,
            2,
            None,
        );

        let placement_shape = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "place.shp",
                "palette.pal",
            )
        });
        let white_texture: BatchTexture = batch.create_texture_on_device(
            device,
            queue,
            &generate_solid_color([255, 255, 255, 255]),
            2,
            2,
            None,
        );
        let diamond_outline_texture: BatchTexture = batch.create_texture_on_device(
            device,
            queue,
            &generate_diamond_outline(),
            TILE_WIDTH as u32,
            TILE_HEIGHT as u32,
            None,
        );
        let diamond_filled_texture: BatchTexture = batch.create_texture_on_device(
            device,
            queue,
            &generate_diamond_cell([255, 255, 255, 255]),
            TILE_WIDTH as u32,
            TILE_HEIGHT as u32,
            None,
        );

        let pipbrd = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "pipbrd.shp",
                "palette.pal",
            )
        });

        let scale_pips = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "pips2.shp",
                "palette.pal",
            )
        });

        let talk_bubble = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "talkbubl.shp",
                "palette.pal",
            )
        });
        let bomb_clock = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "bombcurs.shp",
                "mousepal.pal",
            )
        });

        let repair_wrench = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "wrench.shp",
                "mousepal.pal",
            )
        });

        let power_off = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "poweroff.shp",
                "mousepal.pal",
            )
        });

        let pips = assets.and_then(|assets| {
            CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                sizes,
                "pips.shp",
                "palette.pal",
            )
        });

        Self {
            drag_texture,
            placement_shape,
            white_texture,
            diamond_outline_texture,
            diamond_filled_texture,
            pipbrd,
            scale_pips,
            bomb_clock,
            talk_bubble,
            repair_wrench,
            power_off,
            pips,
            #[cfg(feature = "phobos")]
            digital_shapes: Vec::new(),
            insignia_shapes: NamedStrips::default(),
            ares_bomb_images: NamedStrips::default(),
        }
    }

    pub(crate) fn load_ares_bomb_images(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let names: std::collections::BTreeSet<&str> = rules
            .weapons_iter()
            .flat_map(|weapon| {
                weapon
                    .ares_ivan_bomb
                    .image_names()
                    .iter()
                    .map(String::as_str)
            })
            .collect();
        for name in names {
            if let Some(strip) = CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                PictureSizes::Art(rules.art()),
                &name.to_ascii_lowercase(),
                "mousepal.pal",
            ) {
                self.ares_bomb_images.insert(name.to_owned(), strip);
            }
        }
    }

    pub(crate) fn bomb_image(
        &self,
        names: &[String],
    ) -> Option<(Option<usize>, &CenteredShapeStrip)> {
        let image = names
            .iter()
            .rev()
            .find_map(|name| self.ares_bomb_images.index(name));
        Some((image, self.bomb_strip(image)?))
    }

    pub(crate) fn bomb_strip(&self, image: Option<usize>) -> Option<&CenteredShapeStrip> {
        match image {
            Some(index) => self.ares_bomb_images.strips.get(index),
            None => self.bomb_clock(),
        }
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn load_digital_display_shapes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        types: &[crate::rules::digital_display::DigitalDisplayType],
        sizes: PictureSizes<'_>,
    ) {
        self.digital_shapes = types
            .iter()
            .map(|entry| {
                let shape = entry.shape.as_deref()?;
                let palette = digital_display_palette(assets, entry.palette_name());
                if palette != entry.palette_name() {
                    log::warn!(
                        "Phobos DigitalDisplay {}: cannot load {}; drawing {shape} in {palette}",
                        entry.name,
                        entry.palette_name()
                    );
                }
                let strip = CenteredShapeStrip::from_assets_on_device(
                    device, queue, batch, assets, sizes, shape, palette,
                );
                if strip.is_none() {
                    log::warn!(
                        "Phobos DigitalDisplay {}: cannot load {shape} / {palette}; using text",
                        entry.name
                    );
                }
                strip
            })
            .collect();
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn digital_shape(&self, index: usize) -> Option<&CenteredShapeStrip> {
        self.digital_shapes.get(index)?.as_ref()
    }

    pub(crate) fn load_insignia_shapes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let mut names = std::collections::BTreeSet::new();
        #[cfg(feature = "phobos")]
        for object in rules.all_objects() {
            let insignia = &object.phobos_insignia;
            for variant in std::iter::once(&insignia.base)
                .chain(insignia.weapons.iter())
                .chain(insignia.passengers.iter())
            {
                names.extend(variant.images.iter().flatten().cloned());
            }
        }
        #[cfg(feature = "phobos")]
        for entry in rules.insignia_types().entries() {
            names.extend(entry.images.iter().flatten().cloned());
        }

        #[cfg(not(feature = "phobos"))]
        for object in rules.all_objects().filter(|_| rules.ares_form()) {
            names.extend(object.ares_insignia.images.iter().flatten().cloned());
        }
        for name in names {
            let strip = CenteredShapeStrip::from_assets_on_device(
                device,
                queue,
                batch,
                assets,
                PictureSizes::Art(rules.art()),
                &name,
                "palette.pal",
            );
            if strip.is_none() {
                log::warn!("insignia: cannot load {name}");
            }
            if let Some(strip) = strip {
                self.insignia_shapes.insert(name, strip);
            }
        }
    }

    pub(crate) fn insignia_shape(&self, name: &str) -> Option<&CenteredShapeStrip> {
        self.insignia_shapes.get(name)
    }

    pub(crate) fn talk_bubble(&self) -> Option<&CenteredShapeStrip> {
        self.talk_bubble.as_ref()
    }

    pub fn bomb_clock(&self) -> Option<&CenteredShapeStrip> {
        self.bomb_clock.as_ref()
    }

    pub fn repair_wrench(&self) -> Option<&CenteredShapeStrip> {
        self.repair_wrench.as_ref()
    }

    pub fn power_off(&self) -> Option<&CenteredShapeStrip> {
        self.power_off.as_ref()
    }

    pub fn pips(&self) -> Option<&CenteredShapeStrip> {
        self.pips.as_ref()
    }

    pub fn pipbrd(&self) -> Option<&CenteredShapeStrip> {
        self.pipbrd.as_ref()
    }

    pub fn build_formation_dots(
        world_points: &[(f32, f32)],
        tint: [f32; 3],
    ) -> Vec<SpriteInstance> {
        let mut instances = Vec::with_capacity(world_points.len() * FORMATION_DOT.len());
        for &(x, y) in world_points {
            let corner = [
                x.round() - FORMATION_DOT_SIZE / 2.0,
                y.round() - FORMATION_DOT_SIZE / 2.0,
            ];
            for &(left, top, width, height, alpha) in &FORMATION_DOT {
                instances.push(SpriteInstance {
                    position: [corner[0] + left, corner[1] + top],
                    size: [width, height],
                    uv_origin: [0.0, 0.0],
                    uv_size: [1.0, 1.0],
                    tint,
                    alpha,
                    ..Default::default()
                });
            }
        }
        instances
    }

    pub fn build_drag_rect(
        &self,
        selection: &SelectionState,
        camera_x: f32,
        camera_y: f32,
    ) -> Vec<SpriteInstance> {
        let (min_x, min_y, max_x, max_y) = match selection.drag_rect() {
            Some(r) => r,
            None => return Vec::new(),
        };

        let rect_w: f32 = max_x - min_x;
        let rect_h: f32 = max_y - min_y;
        let t: f32 = DRAG_RECT_THICKNESS;

        let ox: f32 = camera_x;
        let oy: f32 = camera_y;

        vec![

            SpriteInstance {
                position: [ox + min_x, oy + min_y],
                size: [rect_w, t],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                depth: DRAG_RECT_DEPTH,
                tint: [1.0, 1.0, 1.0],
                alpha: 1.0,
                ..Default::default()
            },

            SpriteInstance {
                position: [ox + min_x, oy + max_y - t],
                size: [rect_w, t],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                depth: DRAG_RECT_DEPTH,
                tint: [1.0, 1.0, 1.0],
                alpha: 1.0,
                ..Default::default()
            },

            SpriteInstance {
                position: [ox + min_x, oy + min_y],
                size: [t, rect_h],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                depth: DRAG_RECT_DEPTH,
                tint: [1.0, 1.0, 1.0],
                alpha: 1.0,
                ..Default::default()
            },

            SpriteInstance {
                position: [ox + max_x - t, oy + min_y],
                size: [t, rect_h],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                depth: DRAG_RECT_DEPTH,
                tint: [1.0, 1.0, 1.0],
                alpha: 1.0,
                ..Default::default()
            },
        ]
    }

    pub fn drag_texture(&self) -> &BatchTexture {
        &self.drag_texture
    }

    pub fn placement_shape(&self) -> Option<&CenteredShapeStrip> {
        self.placement_shape.as_ref()
    }

    pub fn white_texture(&self) -> &BatchTexture {
        &self.white_texture
    }

    pub fn diamond_outline_texture(&self) -> &BatchTexture {
        &self.diamond_outline_texture
    }

    pub fn diamond_filled_texture(&self) -> &BatchTexture {
        &self.diamond_filled_texture
    }

    pub fn scale_pips(&self) -> Option<&CenteredShapeStrip> {
        self.scale_pips.as_ref()
    }
}

fn generate_solid_color(color: [u8; 4]) -> Vec<u8> {
    let mut rgba: Vec<u8> = Vec::with_capacity(16);
    for _ in 0..4 {
        rgba.extend_from_slice(&color);
    }
    rgba
}

fn diamond_row_span(py: u32, width: u32, cx: f32, cy: f32, limit: f32) -> std::ops::Range<u32> {
    let row_term = (py as f32 - cy).abs() / cy;
    if row_term > limit {
        return 0..0;
    }
    let half = (limit - row_term) * cx;
    let left = ((cx - half).floor() as i32 - 1).max(0) as u32;
    let right = ((cx + half).ceil() as i32 + 2).clamp(0, width as i32) as u32;
    left.min(right)..right
}

fn generate_diamond_outline() -> Vec<u8> {
    let w: u32 = TILE_WIDTH as u32;
    let h: u32 = TILE_HEIGHT as u32;
    let cx: f32 = w as f32 / 2.0;
    let cy: f32 = h as f32 / 2.0;
    let limit = 1.0 + 1.5 / cx;
    let mut rgba: Vec<u8> = vec![0u8; (w * h * 4) as usize];
    for py in 0..h {
        for px in diamond_row_span(py, w, cx, cy, limit) {
            let dist: f32 = (px as f32 - cx).abs() / cx + (py as f32 - cy).abs() / cy;

            let edge_dist: f32 = (dist - 1.0).abs() * cx;
            if edge_dist < 1.5 {
                let alpha: f32 = (1.5 - edge_dist).min(1.0);
                let idx: usize = ((py * w + px) * 4) as usize;
                rgba[idx] = 255;
                rgba[idx + 1] = 255;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = (alpha * 255.0) as u8;
            }
        }
    }
    rgba
}

fn generate_diamond_cell(color: [u8; 4]) -> Vec<u8> {
    let w: u32 = TILE_WIDTH as u32;
    let h: u32 = TILE_HEIGHT as u32;
    let cx: f32 = (w as f32) / 2.0;
    let cy: f32 = (h as f32) / 2.0;
    let mut rgba: Vec<u8> = vec![0u8; (w * h * 4) as usize];
    for py in 0..h {
        for px in diamond_row_span(py, w, cx, cy, 1.0) {
            let dist: f32 = (px as f32 - cx).abs() / cx + (py as f32 - cy).abs() / cy;
            if dist <= 1.0 {
                let edge_fade: f32 = ((1.0 - dist) * cx).min(1.0);
                let alpha: u8 = (color[3] as f32 * edge_fade) as u8;
                let idx: usize = ((py * w + px) * 4) as usize;
                rgba[idx] = color[0];
                rgba[idx + 1] = color[1];
                rgba[idx + 2] = color[2];
                rgba[idx + 3] = alpha;
            }
        }
    }
    rgba
}

#[cfg(feature = "phobos")]
fn digital_display_palette<'a>(assets: &AssetManager, name: &'a str) -> &'a str {
    use crate::render::shell_ui_style_assets::ui_art_candidates;
    if ui_art_candidates(assets, name).any(|asset| Palette::from_bytes(asset.bytes).is_ok()) {
        name
    } else {
        "palette.pal"
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[cfg(feature = "phobos")]
    #[test]
    fn a_digital_display_palette_that_does_not_load_draws_in_palette_pal() {
        let root = crate::map::source::test_support::TestDirectory::new("digital-display-palette");
        root.write("palette.pal", &[0; 768]);
        root.write("digits.pal", &[0; 768]);
        let assets = AssetManager::from_loose_root_for_test(root.path());

        assert_eq!(
            digital_display_palette(&assets, "interior.pal"),
            "palette.pal"
        );
        assert_eq!(digital_display_palette(&assets, "digits.pal"), "digits.pal");
    }

    fn grid(cells: &[(u16, u16, bool)]) -> BuildingPlacementPreview {
        BuildingPlacementPreview {
            rx: 0,
            ry: 0,
            width: 1,
            height: 1,
            valid: true,
            in_build_area: true,
            foundation_visible: true,
            reason: None,
            cells: cells
                .iter()
                .map(|&(x, y, valid)| BuildingPlacementCell {
                    coord: (x, y),
                    valid,
                    level: 0,
                    slope: 0,
                })
                .collect(),
            wall_autofill_cells: Vec::new(),
        }
    }

    fn drawn(draws: &[PlacementCellDraw]) -> Vec<((u16, u16), usize)> {
        draws
            .iter()
            .map(|draw| (draw.cell.coord, draw.frame))
            .collect()
    }

    #[test]
    fn the_pending_grid_draws_frame_one_after_the_current_grid() {

        let current = grid(&[(11, 10, true), (10, 10, false)]);
        let pending = grid(&[(12, 10, true), (11, 10, true)]);
        assert_eq!(
            drawn(&placement_cell_draws(Some(&current), Some(&pending), true)),
            vec![((10, 10), 2), ((11, 10), 1), ((11, 10), 1), ((12, 10), 1)]
        );
    }

    #[test]
    fn an_armed_building_hides_both_grids_off_the_battlefield() {

        let current = grid(&[(10, 10, true)]);
        let pending = grid(&[(12, 10, true)]);
        assert!(placement_cell_draws(Some(&current), Some(&pending), false).is_empty());
        assert_eq!(
            drawn(&placement_cell_draws(None, Some(&pending), false)),
            vec![((12, 10), 1)]
        );
    }

    #[test]
    fn formation_dots_are_placed_in_world_pixels() {
        let dots = SelectionOverlay::build_formation_dots(&[(100.4, 50.6)], [0.0, 1.0, 0.0]);

        let core = dots
            .iter()
            .find(|dot| dot.size == [4.0, 4.0])
            .expect("the dot's core");
        assert_eq!(core.position, [98.0, 49.0]);
    }
}
