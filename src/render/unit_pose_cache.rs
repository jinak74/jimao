use std::collections::{BTreeMap, HashMap};

use crate::assets::asset_manager::AssetManager;
use crate::assets::vpl_file::VplFile;
use crate::render::atlas_growth::{SPRITE_PADDING, ShelfCursor};
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::unit_atlas::{PoseTilt, UnitModel, UnitSpriteEntry, UnitSpriteKey};
use crate::render::voxel_gpu::{GpuImage, PagePass, VoxelGpu};
use crate::render::vxl_raster::{VoxelImage, VxlLighting, VxlSprite};
use crate::rules::ruleset::RuleSet;

const PAGE_SIZE: u32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivePage {

    None,

    Retained,

    Frame,
}

#[derive(Default)]
pub struct VxlPoseFrameCache {
    pages: Vec<PosePage>,

    unit_poses: HashMap<UnitSpriteKey, HashMap<(PoseTiltKey, bool), UnitSpriteEntry>>,

    vpl: Option<Option<VplFile>>,

    models: BTreeMap<smol_str::SmolStr, Option<UnitModel>>,

    image_models: BTreeMap<String, ImageModel>,

    stable_styles: HashMap<(UnitSpriteKey, bool), Option<(UnitSpriteEntry, u32)>>,

    buffered_bodies: BufferedBodies,

    pub(crate) buffered_draws: BufferedDraws,

    gpu: VoxelGpu,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct BufferedDraws {
    pub(crate) atlas: usize,
    pub(crate) gpu: usize,
    pub(crate) cpu: usize,
}

type BufferedBody = (
    crate::render::vxl_raster::BufferedVoxelRaster,
    Option<[i32; 4]>,
);

#[derive(Default)]
struct BufferedBodies {
    entries: crate::util::lookup_hash::LookupMap<UnitSpriteKey, Option<BufferedBody>>,
    bytes: usize,
}

impl BufferedBodies {

    const MAX_BYTES: usize = crate::render::vxl_raster::BufferedVoxelRaster::MAX_BYTES;
    const MAX_KEYS: usize = 256;

    fn get(
        &mut self,
        key: &UnitSpriteKey,
        prepare: impl FnOnce() -> Option<BufferedBody>,
    ) -> Option<&BufferedBody> {
        if !self.entries.contains_key(key) {
            let result = prepare().filter(|(raster, _)| {
                let [_, _, x, y, w, h] = raster.rect();

                raster.bytes() <= Self::MAX_BYTES
                    && GpuImage::can_buffer([x, y, w, h], raster.bytes() / size_of::<u32>())
            });
            let bytes = result.as_ref().map_or(0, |(raster, _)| raster.bytes());
            if self.entries.len() >= Self::MAX_KEYS || self.bytes + bytes > Self::MAX_BYTES {
                self.entries.clear();
                self.bytes = 0;
            }
            self.bytes += bytes;
            self.entries.insert(key.clone(), result);
        }
        self.entries.get(key)?.as_ref()
    }
}

struct PosePage {
    shelf: ShelfCursor,

    dirty: bool,

    retained: bool,
    texture: Option<BatchTexture>,

    hd_texture: Option<wgpu::TextureView>,

    images: Vec<PageImage>,
}

struct PageImage {
    corner: [u32; 2],
    size: [u32; 2],
    pixels: PagePixels,

    hd: Option<std::sync::Arc<crate::render::vxl_raster::VxlHd>>,
}

enum PagePixels {

    Cpu { indices: Vec<u8>, written: bool },

    Gpu {
        image: GpuImage,
        pose: Option<(UnitSpriteKey, PoseTilt)>,
    },
}

#[derive(PartialEq, Eq, Hash)]
enum PoseTiltKey {
    Fly([u32; 2]),
    FlyNormal {
        pitch: u32,
        roll: u32,
    },
    Jumpjet([u32; 2]),
    Rocket(u32),
    Ground {
        angles: [u32; 2],
        tunnel_tilt: Option<u32>,
        body_facing: u8,
        slope_blend: Option<crate::map::voxel_pose::VxlSlopeBlend>,
        turret_offset: i32,
    },

    Shadow {
        body_offset: [i32; 2],
        parts: Vec<ShadowPartKey>,
    },
}

type ShadowPartKey = (bool, usize, [u32; 2], [u32; 2], [i32; 2]);

impl From<PoseTilt> for PoseTiltKey {
    fn from(tilt: PoseTilt) -> Self {
        match tilt {
            PoseTilt::Fly(angles) => Self::Fly(angles.map(f32::to_bits)),
            PoseTilt::FlyNormal { pitch, roll } => Self::FlyNormal {
                pitch: pitch.to_bits(),
                roll: roll.to_bits(),
            },
            PoseTilt::Jumpjet(angles) => Self::Jumpjet(angles.map(f32::to_bits)),
            PoseTilt::Rocket(pitch) => Self::Rocket(pitch.to_bits()),
            PoseTilt::Ground(pose) => Self::Ground {
                angles: pose.angles.map(f32::to_bits),
                tunnel_tilt: pose.tunnel_tilt.map(f32::to_bits),
                body_facing: pose.body_facing,
                slope_blend: pose.slope_blend,
                turret_offset: pose.turret_offset,
            },
        }
    }
}

struct ImageModel {
    model: Option<UnitModel>,

    poses: BTreeMap<MatrixPoseKey, UnitSpriteEntry>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct MatrixPoseKey {
    matrix: [u32; 16],
    frame: u32,
    use_hva: bool,
    lighting: VxlLighting,
    use_buffer: bool,
}

fn load_vpl<'a>(
    vpl: &'a mut Option<Option<VplFile>>,
    asset_manager: &AssetManager,
) -> Option<&'a VplFile> {
    vpl.get_or_insert_with(|| {
        asset_manager
            .get_ref("VOXELS.VPL")
            .and_then(|data| VplFile::from_bytes(data).ok())
    })
    .as_ref()
}

fn image_model<'a>(
    image_models: &'a mut BTreeMap<String, ImageModel>,
    asset_manager: &AssetManager,
    image: &str,
) -> &'a mut ImageModel {
    image_models
        .entry(image.to_owned())
        .or_insert_with(|| ImageModel {
            model: UnitModel::load(asset_manager, image, None),
            poses: BTreeMap::new(),
        })
}

impl VxlPoseFrameCache {

    pub(crate) fn stamp_shadow_parts(
        &self,
        atlas: &crate::render::unit_atlas::UnitAtlas,
        parts: &[crate::render::unit_atlas::UnitShadowPart],
        body: &mut [u8],
    ) -> bool {
        if parts.is_empty() {
            return false;
        }
        for part in parts {
            if !part.posed {
                if !atlas.stamp_shadow_part(body, &part.entry, part.point) {
                    return false;
                }
                continue;
            }
            let [width, height] = part.entry.pixel_size.map(|v| v as u32);
            let Some(pixels) = self.entry_pixels(&part.entry) else {
                return false;
            };
            crate::render::unit_atlas::composite_mask_part(
                body, &pixels, width, height, part.point,
            );
        }
        true
    }

    fn entry_pixels(&self, entry: &UnitSpriteEntry) -> Option<Vec<u8>> {
        let page = self.pages.get(entry.page)?;
        let [x, y] = entry
            .uv_origin
            .map(|v| (v * PAGE_SIZE as f32).round() as u32);
        let [width, height] = entry.pixel_size.map(|v| v as u32);
        if x + width > PAGE_SIZE || y + height > PAGE_SIZE {
            return None;
        }
        let mut pixels = vec![0; (width * height) as usize];
        for image in &page.images {
            let [ix, iy] = image.corner;
            let [iw, ih] = image.size;
            let (left, right) = (x.max(ix), (x + width).min(ix + iw));
            let (top, bottom) = (y.max(iy), (y + height).min(iy + ih));
            if left >= right || top >= bottom {
                continue;
            }
            let rendered;
            let source = match &image.pixels {
                PagePixels::Cpu { indices, .. } => indices,
                PagePixels::Gpu {
                    image: gpu @ GpuImage::Buffered { .. },
                    ..
                } => {
                    rendered = gpu.buffered_indices()?;
                    &rendered
                }
                PagePixels::Gpu { pose, .. } => {
                    let (key, tilt) = pose.as_ref()?;
                    let vpl = self.vpl.as_ref().and_then(Option::as_ref);
                    let (sprite, _) = self
                        .models
                        .get(&key.type_id)?
                        .as_ref()?
                        .render_pose(key, vpl, *tilt, false, None)?;
                    if [sprite.width, sprite.height] != image.size {
                        return None;
                    }
                    rendered = sprite.palette_indices;
                    &rendered
                }
            };
            let span = (right - left) as usize;
            for row in top..bottom {
                let from = ((row - iy) * iw + left - ix) as usize;
                let to = ((row - y) * width + left - x) as usize;
                pixels[to..to + span].copy_from_slice(&source[from..from + span]);
            }
        }
        Some(pixels)
    }

    pub(crate) fn render_unit_shadow(
        &mut self,
        atlas: &crate::render::unit_atlas::UnitAtlas,
        key: &UnitSpriteKey,
        body_offset: [i32; 2],
        parts: &[crate::render::unit_atlas::UnitShadowPart],
    ) -> Option<UnitSpriteEntry> {
        let pose_key = PoseTiltKey::Shadow {
            body_offset,
            parts: parts
                .iter()
                .map(|p| {
                    (
                        p.posed,
                        p.entry.page,
                        p.entry.uv_origin.map(f32::to_bits),
                        p.entry.pixel_size.map(f32::to_bits),
                        p.point,
                    )
                })
                .collect(),
        };
        let pose_key = (pose_key, false);
        if let Some(entry) = self
            .unit_poses
            .get(key)
            .and_then(|poses| poses.get(&pose_key))
        {
            return Some(*entry);
        }
        let sprite = atlas.masked_shadow(key, body_offset, |body| {
            self.stamp_shadow_parts(atlas, parts, body)
        })?;
        let bounds = Some([
            sprite.offset_x as i32,
            sprite.offset_y as i32,
            sprite.width as i32,
            sprite.height as i32,
        ]);
        let entry = place_sprite(&mut self.pages, sprite, bounds, false)?;
        self.unit_poses
            .entry(key.clone())
            .or_default()
            .insert(pose_key, entry);
        Some(entry)
    }

    pub fn begin_frame(&mut self) {
        self.buffered_draws = BufferedDraws::default();
        self.unit_poses.clear();
        for image in self.image_models.values_mut() {
            image.poses.clear();
        }
        for page in self.pages.iter_mut().filter(|page| !page.retained) {
            page.images.clear();
            page.shelf = ShelfCursor::new(PAGE_SIZE, PAGE_SIZE);
            page.dirty = false;
        }
    }

    pub fn render(
        &mut self,
        asset_manager: &AssetManager,
        rules: Option<&RuleSet>,
        key: &UnitSpriteKey,
        tilt: PoseTilt,
        depth_tested: bool,
    ) -> Option<UnitSpriteEntry> {
        let pose_key = (PoseTiltKey::from(tilt), depth_tested);
        if let Some(entry) = self
            .unit_poses
            .get(key)
            .and_then(|poses| poses.get(&pose_key))
        {
            return Some(*entry);
        }
        let vpl = load_vpl(&mut self.vpl, asset_manager);
        let model = self
            .models
            .entry(key.type_id.clone())
            .or_insert_with(|| UnitModel::load(asset_manager, &key.type_id, rules))
            .as_ref()?;
        let (image, bounds) = model.pose_image(key, vpl, tilt, depth_tested)?;
        let pose = Some((key, tilt));
        let entry = place_image(&mut self.pages, &mut self.gpu, vpl, image, bounds, pose)?;
        self.unit_poses
            .entry(key.clone())
            .or_default()
            .insert(pose_key, entry);
        Some(entry)
    }

    pub fn render_styled(
        &mut self,
        asset_manager: &AssetManager,
        rules: Option<&RuleSet>,
        key: &UnitSpriteKey,
        depth_tested: bool,
    ) -> Option<(UnitSpriteEntry, u32)> {
        let style_key = (key.clone(), depth_tested);
        if let Some(image) = self.stable_styles.get(&style_key) {
            return *image;
        }
        let vpl = load_vpl(&mut self.vpl, asset_manager);
        let image = self
            .models
            .entry(key.type_id.clone())
            .or_insert_with(|| UnitModel::load(asset_manager, &key.type_id, rules))
            .as_ref()
            .and_then(|model| model.render_styled(key, vpl, None, &mut None, depth_tested, None))
            .and_then(|(sprite, bounds)| {
                let bytes = crate::render::voxel_image_cache::sprite_pool_bytes(
                    &sprite.palette_indices,
                    [sprite.width, sprite.height],
                    [sprite.offset_x, sprite.offset_y],
                    bounds,
                );
                Some((place_sprite(&mut self.pages, sprite, bounds, true)?, bytes))
            });
        self.stable_styles.insert(style_key, image);
        image
    }

    pub(crate) fn uncached_body(
        &mut self,
        assets: &AssetManager,
        rules: Option<&RuleSet>,
        key: &UnitSpriteKey,
        depth: &mut crate::render::vxl_raster::DepthMap,
        stale: bool,
    ) -> Option<UnitSpriteEntry> {
        if !crate::render::vxl_raster::hd_poses() && !crate::render::vxl_raster::hd_voxels() {
            let prepared = self.buffered_bodies.get(key, || {
                let vpl = load_vpl(&mut self.vpl, assets);
                let model = self
                    .models
                    .entry(key.type_id.clone())
                    .or_insert_with(|| UnitModel::load(assets, &key.type_id, rules))
                    .as_ref()?;
                model.buffered_body(key, vpl)
            });
            if let Some((raster, bounds)) = prepared {
                if !stale {
                    raster.apply(depth, None);
                    self.buffered_draws.atlas += 1;
                    return None;
                }
                let [ox, oy, x, y, w, h] = raster.rect();
                let mut stores = Vec::new();
                raster.apply(depth, Some(&mut stores));
                let image = GpuImage::buffered([x, y, w, h], stores);
                let entry = place_on(
                    &mut self.pages,
                    PagePixels::Gpu { image, pose: None },
                    [w as u32, h as u32],
                    [ox as f32, oy as f32],
                    *bounds,
                    false,
                    None,
                )?;
                self.buffered_draws.gpu += 1;
                return Some(entry);
            }
        }
        self.buffered_draws.cpu += 1;
        let page = if stale {
            LivePage::Frame
        } else {
            LivePage::None
        };
        self.render_live(assets, rules, key, None, depth, page)
            .map(|(entry, _)| entry)
    }

    pub fn render_live(
        &mut self,
        asset_manager: &AssetManager,
        rules: Option<&RuleSet>,
        key: &UnitSpriteKey,
        tilt: Option<PoseTilt>,
        depth: &mut crate::render::vxl_raster::DepthMap,
        page: LivePage,
    ) -> Option<(UnitSpriteEntry, u32)> {
        let vpl = load_vpl(&mut self.vpl, asset_manager);
        let model = self
            .models
            .entry(key.type_id.clone())
            .or_insert_with(|| UnitModel::load(asset_manager, &key.type_id, rules))
            .as_ref()?;
        let (sprite, bounds) = match tilt {
            Some(tilt) => model.render_pose(key, vpl, tilt, true, Some(depth))?,
            None => model.render_depth_tested(key, vpl, Some(depth))?,
        };
        let retained = match page {
            LivePage::None => return None,
            LivePage::Retained => true,
            LivePage::Frame => false,
        };
        let bytes = crate::render::voxel_image_cache::sprite_pool_bytes(
            &sprite.palette_indices,
            [sprite.width, sprite.height],
            [sprite.offset_x, sprite.offset_y],
            bounds,
        );
        Some((
            place_sprite(&mut self.pages, sprite, bounds, retained)?,
            bytes,
        ))
    }

    pub fn render_tumble(
        &mut self,
        asset_manager: &AssetManager,
        model: &crate::rules::voxel_asset_catalog::VoxelPart,
        section: i32,
        matrix: glam::Mat4,
        use_buffer: bool,
        depth: Option<&mut crate::render::vxl_raster::DepthMap>,
    ) -> Option<(UnitSpriteEntry, Option<UnitSpriteEntry>)> {
        let vpl = load_vpl(&mut self.vpl, asset_manager);
        if let Some(depth) = depth {
            let (body, shadow) =
                UnitModel::render_tumble(model, section, matrix, vpl, use_buffer, Some(depth))?;
            let shadow =
                shadow.and_then(|sprite| place_sprite(&mut self.pages, sprite, None, false));
            return Some((place_sprite(&mut self.pages, body, None, false)?, shadow));
        }
        let (body, shadow) = UnitModel::tumble_images(model, section, matrix, vpl, use_buffer)?;
        let shadow = shadow.and_then(|shadow| {
            place_image(&mut self.pages, &mut self.gpu, vpl, shadow, None, None)
        });
        let body = place_image(&mut self.pages, &mut self.gpu, vpl, body, None, None)?;
        Some((body, shadow))
    }

    pub fn render_matrix(
        &mut self,
        asset_manager: &AssetManager,
        image: &str,
        matrix: glam::Mat4,
        frame: u32,
        use_hva: bool,
        lighting: VxlLighting,
        use_buffer: bool,
        depth: Option<&mut crate::render::vxl_raster::DepthMap>,
    ) -> Option<UnitSpriteEntry> {
        let live = depth.is_some();
        let key = MatrixPoseKey {
            matrix: matrix.to_cols_array().map(f32::to_bits),
            frame,
            use_hva,
            lighting,
            use_buffer,
        };
        if let Some(entry) = self
            .image_models
            .get(image)
            .and_then(|model| model.poses.get(&key))
            .filter(|_| !live)
        {
            return Some(*entry);
        }
        let vpl = load_vpl(&mut self.vpl, asset_manager);
        let model = image_model(&mut self.image_models, asset_manager, image)
            .model
            .as_ref()?;
        let entry = match depth {
            Some(depth) => {
                let (sprite, bounds) = model.render_matrix(
                    matrix,
                    frame,
                    use_hva,
                    lighting,
                    vpl,
                    use_buffer,
                    Some(depth),
                )?;
                place_sprite(&mut self.pages, sprite, bounds, false)?
            }
            None => {
                let (picture, bounds) =
                    model.matrix_image(matrix, frame, use_hva, lighting, vpl, use_buffer)?;
                place_image(&mut self.pages, &mut self.gpu, vpl, picture, bounds, None)?
            }
        };
        if !live {
            self.image_models.get_mut(image)?.poses.insert(key, entry);
        }
        Some(entry)
    }

    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        for page in self.pages.iter_mut().filter(|page| page.dirty) {
            let texture = page.texture.get_or_insert_with(|| {
                batch.create_unit_page_texture(device, PAGE_SIZE, PAGE_SIZE)
            });
            for image in &mut page.images {
                let fresh = match &mut image.pixels {
                    PagePixels::Cpu { indices, written } if !*written => {
                        *written = true;
                        write_padded(
                            queue,
                            texture.view.texture(),
                            image.corner,
                            image.size,
                            indices,
                        );
                        true
                    }
                    PagePixels::Cpu { .. } => false,

                    PagePixels::Gpu { .. } => true,
                };
                if fresh {
                    let had_hd = page.hd_texture.is_some();
                    write_hd(device, queue, &mut page.hd_texture, image);
                    if !had_hd && let Some(hd) = &page.hd_texture {
                        batch.bind_unit_atlas_hd(device, texture, hd);
                    }
                }
            }
        }
        let passes: Vec<_> = self
            .pages
            .iter()
            .filter(|page| page.dirty && !page.retained)
            .filter_map(|page| {
                Some(PagePass {
                    target: &page.texture.as_ref()?.view,
                    images: page
                        .images
                        .iter()
                        .filter_map(|image| match &image.pixels {
                            PagePixels::Gpu { image: gpu, .. } => Some((image.corner, gpu)),
                            PagePixels::Cpu { .. } => None,
                        })
                        .collect(),
                })
            })
            .collect();
        let vpl = self.vpl.as_ref().and_then(Option::as_ref);
        self.gpu
            .encode(device, queue, encoder, [PAGE_SIZE; 2], &passes, vpl);
        for page in self.pages.iter_mut().filter(|page| page.retained) {
            page.dirty = false;
        }
    }

    pub fn page_texture(&self, page: usize) -> Option<&BatchTexture> {
        self.pages.get(page)?.texture.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn submit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
    ) {
        let mut encoder = device.create_command_encoder(&Default::default());
        self.encode(device, queue, batch, &mut encoder);
        queue.submit([encoder.finish()]);
    }

    #[cfg(test)]
    pub(crate) fn texels(&self, entry: UnitSpriteEntry) -> Vec<u8> {
        self.entry_pixels(&entry).expect("an entry on a page")
    }

    #[cfg(test)]
    pub(crate) fn from_test_textures(textures: Vec<BatchTexture>) -> Self {
        Self {
            pages: textures
                .into_iter()
                .map(|texture| PosePage {
                    texture: Some(texture),
                    ..PosePage::new(false)
                })
                .collect(),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn fill_test_page(&mut self) -> UnitSpriteEntry {
        place_sprite(
            &mut self.pages,
            VxlSprite {
                palette_indices: vec![7; (PAGE_SIZE * PAGE_SIZE) as usize],
                depth: vec![0.; (PAGE_SIZE * PAGE_SIZE) as usize],
                width: PAGE_SIZE,
                height: PAGE_SIZE,
                offset_x: 0.,
                offset_y: 0.,
                hd: None,
            },
            None,
            false,
        )
        .unwrap()
    }
}

fn write_padded(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    [x, y]: [u32; 2],
    [width, height]: [u32; 2],
    indices: &[u8],
) {
    let padded = [
        (width + SPRITE_PADDING).min(PAGE_SIZE - x),
        (height + SPRITE_PADDING).min(PAGE_SIZE - y),
    ];
    let mut texels = vec![0; (padded[0] * padded[1]) as usize];
    for (row, pixels) in indices.chunks_exact(width.max(1) as usize).enumerate() {
        let at = row * padded[0] as usize;
        texels[at..at + width as usize].copy_from_slice(pixels);
    }
    crate::render::atlas_growth::write_texels(queue, texture, [x, y], padded, 1, &texels);
}

fn write_hd(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    hd_texture: &mut Option<wgpu::TextureView>,
    image: &PageImage,
) {
    let [width, height] = image.size;
    let picture = image
        .hd
        .as_ref()
        .filter(|hd| hd.palette_indices.len() == (4 * width * height) as usize);
    if picture.is_none() && hd_texture.is_none() {
        return;
    }
    let view = hd_texture.get_or_insert_with(|| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("HD art unit pose page"),
                size: wgpu::Extent3d {
                    width: PAGE_SIZE * 2,
                    height: PAGE_SIZE * 2,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
            .create_view(&Default::default())
    });
    let [x, y] = image.corner.map(|v| v * 2);
    let padded = [
        (2 * (width + SPRITE_PADDING)).min(2 * PAGE_SIZE - x),
        (2 * (height + SPRITE_PADDING)).min(2 * PAGE_SIZE - y),
    ];
    let mut texels = vec![0; (padded[0] * padded[1]) as usize];
    if let Some(hd) = picture {
        let row_len = 2 * width as usize;
        for (row, pixels) in hd.palette_indices.chunks_exact(row_len.max(1)).enumerate() {
            let at = row * padded[0] as usize;
            texels[at..at + row_len].copy_from_slice(pixels);
        }
    }
    crate::render::atlas_growth::write_texels(queue, view.texture(), [x, y], padded, 1, &texels);
}

fn place_image(
    pages: &mut Vec<PosePage>,
    gpu: &mut VoxelGpu,
    vpl: Option<&VplFile>,
    image: VoxelImage<'_>,
    bounds: Option<[i32; 4]>,
    pose: Option<(&UnitSpriteKey, PoseTilt)>,
) -> Option<UnitSpriteEntry> {
    if !crate::render::vxl_raster::hd_poses()
        && let Some(admitted) = gpu.admit(&image, vpl)
    {
        let (size, offset) = image.frame();
        let pixels = PagePixels::Gpu {
            image: admitted,
            pose: pose.map(|(key, tilt)| (key.clone(), tilt)),
        };
        return place_on(pages, pixels, size, offset, bounds, false, None);
    }
    place_sprite(pages, image.render_cpu(vpl)?, bounds, false)
}

fn place_sprite(
    pages: &mut Vec<PosePage>,
    sprite: VxlSprite,
    native_draw_bounds: Option<[i32; 4]>,
    retained: bool,
) -> Option<UnitSpriteEntry> {
    let size = [sprite.width, sprite.height];
    let offset = [sprite.offset_x, sprite.offset_y];
    let pixels = PagePixels::Cpu {
        indices: sprite.palette_indices,
        written: false,
    };
    place_on(
        pages,
        pixels,
        size,
        offset,
        native_draw_bounds,
        retained,
        sprite.hd,
    )
}

fn place_on(
    pages: &mut Vec<PosePage>,
    pixels: PagePixels,
    [width, height]: [u32; 2],
    [offset_x, offset_y]: [f32; 2],
    native_draw_bounds: Option<[i32; 4]>,
    retained: bool,
    hd: Option<std::sync::Arc<crate::render::vxl_raster::VxlHd>>,
) -> Option<UnitSpriteEntry> {
    if width > PAGE_SIZE || height > PAGE_SIZE {
        return None;
    }

    let kind: Vec<usize> = (0..pages.len())
        .filter(|&index| pages[index].retained == retained)
        .collect();
    let mut slot = kind
        .iter()
        .rposition(|&index| retained || pages[index].dirty)
        .unwrap_or(0);
    let (page_index, [px, py]) = loop {
        let index = match kind.get(slot) {
            Some(&index) => index,
            None => {
                pages.push(PosePage::new(retained));
                pages.len() - 1
            }
        };
        if let Some(position) = pages[index].shelf.place(width, height) {
            break (index, position);
        }
        slot += 1;
    };
    let page = &mut pages[page_index];
    page.images.push(PageImage {
        corner: [px, py],
        size: [width, height],
        pixels,
        hd,
    });
    page.dirty = true;
    Some(UnitSpriteEntry {
        uv_origin: [px as f32 / PAGE_SIZE as f32, py as f32 / PAGE_SIZE as f32],
        uv_size: [
            width as f32 / PAGE_SIZE as f32,
            height as f32 / PAGE_SIZE as f32,
        ],
        pixel_size: [width as f32, height as f32],
        offset_x,
        offset_y,
        native_draw_bounds,
        page: page_index,
    })
}

impl PosePage {
    fn new(retained: bool) -> Self {
        Self {
            shelf: ShelfCursor::new(PAGE_SIZE, PAGE_SIZE),
            dirty: false,
            retained,
            texture: None,
            hd_texture: None,
            images: Vec::new(),
        }
    }

    #[cfg(test)]
    fn used_rows(&self) -> u32 {
        self.shelf.used_height().min(PAGE_SIZE)
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::render::atlas_growth::SPRITE_PADDING;

    fn ground_key(layer: crate::rules::voxel_frame_catalog::VxlLayer) -> UnitSpriteKey {
        UnitSpriteKey {
            type_id: "MTNK".into(),
            turret_index: 0,
            facing: 64,
            layer,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        }
    }

    #[test]
    fn black_hawk_uses_atlas_colour_then_paints_a_turn_against_the_live_depth() {
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut key = ground_key(crate::rules::voxel_frame_catalog::VxlLayer::Composite);
        key.type_id = "SHAD".into();
        let rules = Some(&battle.rules);
        let mut cached = VxlPoseFrameCache::default();
        let mut original = VxlPoseFrameCache::default();
        let mut depth = Box::new([0; 65536]);
        let mut expected_depth = depth.clone();

        assert!(
            cached
                .uncached_body(&assets, rules, &key, &mut depth, false)
                .is_none()
        );
        original.render_live(
            &assets,
            rules,
            &key,
            None,
            &mut expected_depth,
            LivePage::None,
        );
        assert!(depth.iter().any(|&z| z != 0));
        assert!(depth == expected_depth);
        assert_eq!(cached.buffered_draws.atlas, 1);

        key.facing = key.facing.wrapping_add(8);
        let clipped = cached
            .uncached_body(&assets, rules, &key, &mut depth, true)
            .unwrap();
        let (reference, _) = original
            .render_live(
                &assets,
                rules,
                &key,
                None,
                &mut expected_depth,
                LivePage::Frame,
            )
            .unwrap();
        assert!(depth == expected_depth);
        assert_eq!(clipped.pixel_size, reference.pixel_size);
        assert_eq!(
            (clipped.offset_x, clipped.offset_y),
            (reference.offset_x, reference.offset_y)
        );
        let pixels = cached.texels(clipped);
        assert!(pixels.iter().any(|&c| c != 0));
        assert_eq!(pixels, original.texels(reference));
        assert_eq!(cached.buffered_draws.gpu, 1);
    }

    fn ground_pose(roll: f32) -> PoseTilt {
        PoseTilt::Ground(crate::render::vxl_raster::GroundPose {
            angles: [roll, 0.],
            tunnel_tilt: None,
            body_facing: 64,
            slope_blend: None,
            turret_offset: 0,
        })
    }

    fn assert_same_entry(actual: UnitSpriteEntry, expected: UnitSpriteEntry) {
        assert_eq!(actual.page, expected.page);
        assert_eq!(actual.uv_origin, expected.uv_origin);
        assert_eq!(actual.uv_size, expected.uv_size);
        assert_eq!(actual.pixel_size, expected.pixel_size);
        assert_eq!(
            [actual.offset_x, actual.offset_y],
            [expected.offset_x, expected.offset_y]
        );
        assert_eq!(actual.native_draw_bounds, expected.native_draw_bounds);
    }

    #[test]
    fn repeated_real_ground_parts_reuse_one_frame_allocation() {
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        for layer in [
            crate::rules::voxel_frame_catalog::VxlLayer::Body,
            crate::rules::voxel_frame_catalog::VxlLayer::Turret,
            crate::rules::voxel_frame_catalog::VxlLayer::Barrel,
        ] {
            let key = ground_key(layer);
            let first = cache
                .render(&assets, Some(&battle.rules), &key, ground_pose(0.25), false)
                .unwrap();
            let page = &cache.pages[first.page];
            let allocation = page.shelf;
            let images = page.images.len();
            let repeated = cache
                .render(&assets, Some(&battle.rules), &key, ground_pose(0.25), false)
                .unwrap();
            assert_same_entry(repeated, first);
            assert_eq!(
                cache.pages[first.page].shelf, allocation,
                "equal visible MTNK parts must not allocate a second rectangle"
            );
            assert_eq!(
                cache.pages[first.page].images.len(),
                images,
                "a repeated request draws no second image"
            );
        }
    }

    #[test]
    fn real_ground_parts_keep_page_identity_through_overflow() {
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        use crate::rules::voxel_frame_catalog::VxlLayer;
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        let first = cache
            .render(
                &assets,
                Some(&battle.rules),
                &ground_key(VxlLayer::Body),
                ground_pose(0.25),
                false,
            )
            .unwrap();
        let filled = cache.fill_test_page();
        assert_ne!(
            filled.page, first.page,
            "earlier body retains its original page"
        );
        let turret = cache
            .render(
                &assets,
                Some(&battle.rules),
                &ground_key(VxlLayer::Turret),
                ground_pose(0.25),
                false,
            )
            .expect("GTNK turret must remain drawable after a full overflow page");
        let barrel = cache
            .render(
                &assets,
                Some(&battle.rules),
                &ground_key(VxlLayer::Barrel),
                ground_pose(0.25),
                false,
            )
            .expect("GTNK barrel must remain drawable after a full overflow page");
        assert_ne!(turret.page, filled.page);
        assert_ne!(barrel.page, filled.page);
        let different = cache
            .render(
                &assets,
                Some(&battle.rules),
                &ground_key(VxlLayer::Body),
                ground_pose(-0.25),
                false,
            )
            .expect("a distinct ground pose remains drawable after earlier requests");
        assert_ne!(
            (different.page, different.uv_origin),
            (first.page, first.uv_origin)
        );
        let repeated = cache
            .render(
                &assets,
                Some(&battle.rules),
                &ground_key(VxlLayer::Body),
                ground_pose(0.25),
                false,
            )
            .unwrap();
        assert_same_entry(repeated, first);
        let page_count = cache.pages.len();
        let model = cache.models["MTNK"].as_ref().unwrap() as *const UnitModel;
        cache.begin_frame();
        assert!(cache.unit_poses.is_empty());
        assert_eq!(
            cache.pages.len(),
            page_count,
            "reuse high-water page allocations"
        );
        assert!(
            cache
                .pages
                .iter()
                .all(|page| page.used_rows() == 0 && page.images.is_empty())
        );
        assert_eq!(
            cache.models["MTNK"].as_ref().unwrap() as *const UnitModel,
            model
        );
        let next = cache
            .render(
                &assets,
                Some(&battle.rules),
                &ground_key(VxlLayer::Body),
                ground_pose(-0.25),
                false,
            )
            .unwrap();
        assert_eq!(next.page, 0);
        assert_eq!(next.uv_origin, [0.; 2]);
        let after = cache
            .render(
                &assets,
                Some(&battle.rules),
                &ground_key(VxlLayer::Body),
                ground_pose(0.25),
                false,
            )
            .unwrap();
        assert_ne!(
            after.uv_origin, first.uv_origin,
            "a prior frame's positive pose cannot return stale UVs over the new negative pose"
        );
    }

    #[test]
    fn kirov_image_cache_reuses_poses_resets_frames_and_keeps_failed_attempts() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let down = crate::render::vxl_raster::projectile_voxel_matrix(
            crate::sim::projectile::ProjectileVelocity::new(0, 0, -1),
        )
        .unwrap();
        let east = crate::render::vxl_raster::projectile_voxel_matrix(
            crate::sim::projectile::ProjectileVelocity::new(1, 0, 0),
        )
        .unwrap();
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        assert_eq!(cache.fill_test_page().page, 0);
        let first = cache
            .render_matrix(
                &assets,
                "ZBOMB",
                down,
                0,
                true,
                VxlLighting::Diffuse,
                false,
                None,
            )
            .unwrap();
        assert!(
            first.page > 0,
            "direct image poses share the overflow owner"
        );
        let cursor = cache.pages[first.page].shelf;
        let repeated = cache
            .render_matrix(
                &assets,
                "ZBOMB",
                down,
                0,
                true,
                VxlLighting::Diffuse,
                false,
                None,
            )
            .unwrap();
        assert_same_entry(repeated, first);
        assert_eq!(
            cache.pages[first.page].shelf, cursor,
            "equal simultaneous bombs must not consume extra page space"
        );
        let changed = cache
            .render_matrix(
                &assets,
                "ZBOMB",
                east,
                0,
                true,
                VxlLighting::Diffuse,
                false,
                None,
            )
            .unwrap();
        assert_ne!(first.uv_origin, changed.uv_origin);
        assert_eq!(cache.image_models["ZBOMB"].poses.len(), 2);
        for missing in ["JIM_MISSING_BULLET_IMAGE", ""] {
            assert!(
                cache
                    .render_matrix(
                        &assets,
                        missing,
                        down,
                        0,
                        true,
                        VxlLighting::Diffuse,
                        false,
                        None
                    )
                    .is_none()
            );
            assert!(cache.image_models[missing].model.is_none());
        }
        let parsed_model = cache.image_models["ZBOMB"].model.as_ref().unwrap() as *const UnitModel;
        cache.begin_frame();
        assert!(
            cache
                .image_models
                .values()
                .all(|model| model.poses.is_empty())
        );
        assert_eq!(
            cache.image_models["ZBOMB"].model.as_ref().unwrap() as *const UnitModel,
            parsed_model,
            "a frame reset retains the parsed immutable asset"
        );
        assert!(cache.pages.iter().all(|page| page.images.is_empty()));
        assert_eq!(cache.pages.iter().map(PosePage::used_rows).sum::<u32>(), 0);
        let next = cache
            .render_matrix(
                &assets,
                "ZBOMB",
                east,
                0,
                true,
                VxlLighting::Diffuse,
                false,
                None,
            )
            .unwrap();
        assert_eq!(next.page, 0, "the next frame reuses the first page");
        assert_eq!(
            next.uv_origin, first.uv_origin,
            "new frame starts at the first page slot, not a prior pose's slot"
        );
        assert!(
            cache.image_models["JIM_MISSING_BULLET_IMAGE"]
                .model
                .is_none()
        );
        assert!(
            cache.image_models[""].model.is_none(),
            "an empty attempted Image differs from no attempt"
        );
        let replacement = VxlPoseFrameCache::default();
        assert!(
            replacement.image_models.is_empty(),
            "match/asset replacement drops model and failure caches"
        );
    }

    #[test]
    fn placed_sprites_pack_on_shelves_until_the_next_frame() {
        let sprite = |width: u32, height: u32| VxlSprite {
            palette_indices: vec![7; (width * height) as usize],
            depth: vec![0.0; (width * height) as usize],
            width,
            height,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        let first = place_sprite(&mut cache.pages, sprite(600, 40), None, false).unwrap();
        let second = place_sprite(&mut cache.pages, sprite(600, 30), None, false).unwrap();
        let row = |entry: UnitSpriteEntry| (entry.uv_origin[1] * PAGE_SIZE as f32) as u32;
        assert_eq!((row(first), row(second)), (0, 40 + SPRITE_PADDING));
        assert_eq!(cache.pages[0].used_rows(), 40 + SPRITE_PADDING + 30);
        assert_eq!(cache.texels(second), vec![7; 600 * 30]);
        cache.begin_frame();
        assert!(cache.pages.iter().all(|page| page.images.is_empty()));
        assert_eq!(cache.pages.iter().map(PosePage::used_rows).sum::<u32>(), 0);
    }

    #[test]
    fn retail_spy_plane_normal_bank_rasterizes_both_signs_and_keeps_crash_identity() {
        use crate::render::unit_atlas::VxlLayer;

        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let key = UnitSpriteKey {
            type_id: "SPYP".into(),
            turret_index: 0,
            facing: 64,
            layer: VxlLayer::Body,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let roll = battle
            .rules
            .object("SPYP")
            .expect("stock Spy Plane type")
            .fly_roll_angle_radians() as f32;
        let mut cache = VxlPoseFrameCache::default();
        cache.begin_frame();
        let positive = cache
            .render(
                &assets,
                Some(&battle.rules),
                &key,
                PoseTilt::FlyNormal { pitch: 0.0, roll },
                false,
            )
            .expect("stock SPYP VXL accepts a normal positive bank");
        let positive_texels = pose_texels(&cache, positive);
        let negative = cache
            .render(
                &assets,
                Some(&battle.rules),
                &key,
                PoseTilt::FlyNormal {
                    pitch: 0.0,
                    roll: -roll,
                },
                false,
            )
            .expect("stock SPYP VXL accepts a normal negative bank");
        let negative_texels = pose_texels(&cache, negative);
        assert_ne!(positive.uv_origin, negative.uv_origin);
        assert_ne!(
            positive_texels, negative_texels,
            "bank sign changes VXL pixels"
        );

        let crash = cache
            .render(
                &assets,
                Some(&battle.rules),
                &key,
                PoseTilt::Fly([roll, 0.0]),
                false,
            )
            .expect("stock SPYP VXL accepts the existing crash pose");
        assert_ne!(positive.uv_origin, crash.uv_origin);
        assert_eq!(positive_texels, pose_texels(&cache, crash));

        let pitch = 20.0_f32.to_radians();
        let pitched_normal = cache
            .render(
                &assets,
                Some(&battle.rules),
                &key,
                PoseTilt::FlyNormal { pitch, roll },
                false,
            )
            .expect("stock SPYP VXL accepts a pitched normal-flight matrix");
        let pitched_crash = cache
            .render(
                &assets,
                Some(&battle.rules),
                &key,
                PoseTilt::Fly([roll, pitch]),
                false,
            )
            .expect("stock SPYP VXL accepts the existing pitched crash matrix");
        assert_ne!(
            pose_texels(&cache, pitched_normal),
            pose_texels(&cache, pitched_crash),
            "normal yaw→pitch→roll and crash yaw→roll→pitch keep their native matrix order"
        );
    }

    fn pose_texels(cache: &VxlPoseFrameCache, entry: UnitSpriteEntry) -> Vec<u8> {
        cache.texels(entry)
    }
}
