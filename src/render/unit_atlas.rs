use crate::util::lookup_hash::LookupMap;
use crate::util::time::Instant;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[path = "unit_shadow_cache.rs"]
mod shadow_cache;
pub(crate) use shadow_cache::{UnitShadowPart, composite_mask_part};

use crate::assets::asset_manager::AssetManager;
use crate::assets::hva_file::HvaFile;
use crate::assets::vpl_file::VplFile;
use crate::assets::vxl_file::VxlFile;
use crate::map::voxel_pose::VxlSlopeBlend;
use crate::render::atlas_growth::{self, GrowthShelf, ShelfCursor};
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::vxl_raster::{self, VxlRenderParams, VxlSprite};
use crate::rules::ruleset::RuleSet;

const PAGE_SIZE: u32 = 4096;

const UNIT_FACING_STEP: u8 = 8;

const UNIT_FACING_BUCKETS: u16 = crate::render::vxl_raster::VOXEL_FACING_STEPS as u16;

pub(crate) const LEGACY_SHADOW_FRAME: u32 = u32::MAX;

pub(crate) const GROUNDED_SHADOW_FRAME_FLAG: u32 = 0x8000_0000;

const TURRET_FACING_STEP: u8 = 8;

const TURRET_FACING_BUCKETS: u16 = crate::render::vxl_raster::VOXEL_FACING_STEPS as u16;

pub use crate::rules::voxel_frame_catalog::VxlLayer;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoseTilt {

    Fly([f32; 2]),

    FlyNormal { pitch: f32, roll: f32 },

    Jumpjet([f32; 2]),

    Rocket(f32),

    Ground(vxl_raster::GroundPose),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnitSpriteKey {

    pub type_id: smol_str::SmolStr,

    pub turret_index: i32,

    pub facing: u8,

    pub layer: VxlLayer,

    pub frame: u32,

    pub slope_type: u8,

    pub barrel_pitch: i8,
}

impl UnitSpriteKey {
    fn raster_params(
        &self,
        slope_blend: Option<VxlSlopeBlend>,
        use_buffer: bool,
    ) -> VxlRenderParams {
        VxlRenderParams {
            frame: if self.layer == VxlLayer::Shadow {
                0
            } else {
                self.frame
            },
            facing: self.facing,
            slope_type: self.slope_type,
            slope_blend,
            use_buffer,
            ..VxlRenderParams::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitSpriteEntry {

    pub uv_origin: [f32; 2],

    pub uv_size: [f32; 2],

    pub pixel_size: [f32; 2],

    pub offset_x: f32,

    pub offset_y: f32,

    pub native_draw_bounds: Option<[i32; 4]>,

    pub page: usize,
}

impl UnitSpriteEntry {

    pub fn native_size(&self) -> [i32; 2] {
        self.native_draw_bounds.map_or(
            self.pixel_size.map(|size| size as i32),
            |[_, _, width, height]| [width, height],
        )
    }
}

pub struct UnitAtlasPage {

    pub texture: BatchTexture,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct UnitAtlasStatistics {
    pub resident_sprite_count: usize,

    pub last_build_rasterized_sprite_count: u32,
    pub pages: Vec<UnitAtlasPageStatistics>,
    pub total_texel_payload_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct UnitAtlasPageStatistics {
    pub extent: [u32; 3],
    pub format: &'static str,
    pub dimension: &'static str,
    pub mip_level_count: u32,
    pub sample_count: u32,
    pub texel_payload_bytes: u64,
}

pub struct UnitAtlas {

    pub pages: Vec<UnitAtlasPage>,

    pub frame_counts: BTreeMap<(smol_str::SmolStr, VxlLayer, i32), u32>,

    resident: RefCell<Resident>,

    shadow_masks: RefCell<HashMap<UnitSpriteKey, (u32, Vec<u8>)>>,

    covered: UnitAtlasDemand,

    models: HashMap<smol_str::SmolStr, UnitModel>,

    vpl: Option<VplFile>,

    max_texture_dim: u32,

    hd_pages: Vec<Option<wgpu::TextureView>>,
}

#[derive(Default)]
struct Resident {

    entries: LookupMap<UnitSpriteKey, UnitSpriteEntry>,

    rendered_cache: Vec<CachedUnitSprite>,

    rendered_index: RenderedIndex,

    pool_bytes: LookupMap<UnitSpriteKey, u32>,

    undrawn: HashSet<UnitSpriteKey>,

    poses: HashMap<smol_str::SmolStr, Option<PoseParts>>,

    shelf: Option<GrowthShelf>,

    page_sizes: Vec<[u32; 2]>,

    uploads: Vec<PendingTexels>,

    hd_uploads: Vec<PendingTexels>,

    rendered: u32,
}

struct PendingTexels {
    page: usize,
    origin: [u32; 2],
    size: [u32; 2],
    texels: StagedTexels,
}

enum StagedTexels {

    Placed(usize),

    Written(Vec<u8>),
}

impl StagedTexels {

    fn bytes<'a>(&'a self, rendered_cache: &'a [CachedUnitSprite]) -> &'a [u8] {
        match self {
            Self::Placed(index) => &rendered_cache[*index].pixels,
            Self::Written(texels) => texels,
        }
    }
}

#[derive(Debug, Default)]
pub struct UnitAtlasDemand {
    ground: BTreeSet<String>,
    air: BTreeSet<String>,
    turrets: BTreeSet<String>,
}

#[derive(Clone, Copy)]
enum VoxelModel<'a> {
    Ground(&'a str),
    Air(&'a str),
    Turret(&'a str),

    Declared,
}

fn voxel_models<'a>(
    objects: impl Iterator<Item = &'a crate::sim::game_entity::GameEntity> + 'a,
    rules: Option<&'a RuleSet>,
    interner: Option<&'a crate::sim::intern::StringInterner>,
) -> impl Iterator<Item = VoxelModel<'a>> + 'a {
    use crate::map::entities::EntityCategory;
    let mut asked = crate::util::lookup_hash::LookupSet::default();
    objects.filter_map(move |entity| {
        let voxel = entity.is_voxel();
        let category = entity.category();
        if !voxel && category != EntityCategory::Structure {
            return None;
        }
        let aircraft = category == EntityCategory::Aircraft;
        if !asked.insert((entity.type_ref(), voxel, aircraft)) {
            return None;
        }
        let type_str = interner.map_or("", |i| i.resolve(entity.type_ref()));

        if rules.is_some_and(|rules| rules.draws_declared_model(type_str)) {
            return voxel.then_some(VoxelModel::Declared);
        }
        if voxel {
            return Some(if aircraft {
                VoxelModel::Air(type_str)
            } else {
                VoxelModel::Ground(type_str)
            });
        }
        let obj = rules?.object(type_str)?;
        (obj.turret_anim_is_voxel && obj.turret_anim.is_some())
            .then_some(VoxelModel::Turret(type_str))
    })
}

pub fn atlas_covers_world(
    atlas: Option<&UnitAtlas>,
    entities: &crate::sim::entity_store::EntityStore,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    atlas_covers_objects(atlas, entities.values(), rules, interner)
}

pub(crate) fn atlas_covers_objects<'a>(
    atlas: Option<&UnitAtlas>,
    objects: impl Iterator<Item = &'a crate::sim::game_entity::GameEntity> + 'a,
    rules: Option<&'a RuleSet>,
    interner: Option<&'a crate::sim::intern::StringInterner>,
) -> bool {
    let mut models = voxel_models(objects, rules, interner);
    match atlas {
        Some(atlas) => models.all(|model| atlas.covered.contains(model)),
        None => models.next().is_none(),
    }
}

impl UnitAtlasDemand {

    pub fn of_world(
        entities: &crate::sim::entity_store::EntityStore,
        rules: Option<&RuleSet>,
        interner: Option<&crate::sim::intern::StringInterner>,
    ) -> Self {
        let mut demand = Self::default();
        for model in voxel_models(entities.values(), rules, interner) {
            if !demand.contains(model) {
                let (set, type_id) = match model {
                    VoxelModel::Ground(type_id) => (&mut demand.ground, type_id),
                    VoxelModel::Air(type_id) => (&mut demand.air, type_id),
                    VoxelModel::Turret(type_id) => (&mut demand.turrets, type_id),
                    VoxelModel::Declared => continue,
                };
                set.insert(type_id.to_string());
            }
        }
        demand
    }

    fn contains(&self, model: VoxelModel<'_>) -> bool {
        match model {
            VoxelModel::Ground(type_id) => self.ground.contains(type_id),
            VoxelModel::Air(type_id) => self.air.contains(type_id),
            VoxelModel::Turret(type_id) => self.turrets.contains(type_id),
            VoxelModel::Declared => true,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.ground.is_empty() && self.air.is_empty() && self.turrets.is_empty()
    }

    fn len(&self) -> usize {
        self.ground.len() + self.air.len() + self.turrets.len()
    }

    fn without(&self, covered: &Self) -> Self {
        let missing = |mine: &BTreeSet<String>, theirs: &BTreeSet<String>| {
            mine.difference(theirs).cloned().collect()
        };
        Self {
            ground: missing(&self.ground, &covered.ground),
            air: missing(&self.air, &covered.air),
            turrets: missing(&self.turrets, &covered.turrets),
        }
    }

    fn extend(&mut self, other: Self) {
        self.ground.extend(other.ground);
        self.air.extend(other.air);
        self.turrets.extend(other.turrets);
    }
}

impl UnitAtlas {

    pub(crate) fn raster_style(&self, key: &UnitSpriteKey) -> Option<bool> {
        self.models.get(&key.type_id).map(|model| model.use_buffer)
    }

    pub(crate) fn pool_bytes(&self, key: &UnitSpriteKey) -> Option<u32> {
        self.get(key)?;
        self.resident.borrow().pool_bytes.get(key).copied()
    }

    pub fn get(&self, key: &UnitSpriteKey) -> Option<UnitSpriteEntry> {
        let resident = self.resident.borrow().entries.get(key).copied();
        if resident.is_some() {
            return resident;
        }
        self.draw_first_use(key)
    }

    fn draw_first_use(&self, key: &UnitSpriteKey) -> Option<UnitSpriteEntry> {
        let drawn = if key.layer == VxlLayer::Shadow && key.frame == LEGACY_SHADOW_FRAME {
            UnitSpriteKey {
                frame: 0,
                ..key.clone()
            }
        } else {
            key.clone()
        };
        let mut resident = self.resident.borrow_mut();
        if !resident.undrawn.remove(&drawn) {
            return None;
        }
        let model = self.models.get(&drawn.type_id)?;
        let pose = resident.poses.entry(drawn.type_id.clone()).or_default();
        let Some(RenderedKey {
            sprite,
            legacy_shadow,
        }) = render_unit_key(model, &drawn, self.vpl.as_ref(), pose)
        else {
            log::debug!("VXL {} produced no sprite for {drawn:?}", drawn.type_id);
            return None;
        };
        for sprite in legacy_shadow.into_iter().chain([sprite]) {
            resident.place(sprite, self.max_texture_dim);
        }
        resident.entries.get(key).copied()
    }

    pub(crate) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
    ) {
        let resident = self.resident.get_mut();
        for &[width, height] in resident
            .page_sizes
            .get(self.pages.len()..)
            .unwrap_or_default()
        {
            let texture = batch.create_blank_unit_atlas_texture(device, width, height);
            self.pages.push(UnitAtlasPage { texture });
        }
        for pending in resident.uploads.drain(..) {
            let Some(page) = self.pages.get(pending.page) else {
                continue;
            };
            atlas_growth::write_texels(
                queue,
                page.texture.view.texture(),
                pending.origin,
                pending.size,
                1,
                pending.texels.bytes(&resident.rendered_cache),
            );
        }
        for texels in resident.hd_uploads.drain(..) {

            let StagedTexels::Written(hd_texels) = &texels.texels else {
                continue;
            };
            let Some(&[width, height]) = resident.page_sizes.get(texels.page) else {
                continue;
            };
            let [width, height] = [width * 2, height * 2];
            if width > self.max_texture_dim || height > self.max_texture_dim {
                continue;
            }
            if self.hd_pages.len() <= texels.page {
                self.hd_pages.resize_with(texels.page + 1, || None);
            }
            let slot = &mut self.hd_pages[texels.page];
            if slot.is_none() {

                if hd_texels.iter().all(|&texel| texel == 0) {
                    continue;
                }
                let Some(page) = self.pages.get_mut(texels.page) else {
                    continue;
                };
                let view = device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("HD unit atlas page"),
                        size: wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::R8Uint,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    })
                    .create_view(&Default::default());
                batch.bind_unit_atlas_hd(device, &mut page.texture, &view);
                *slot = Some(view);
            }
            let Some(view) = slot.as_ref() else {
                continue;
            };
            atlas_growth::write_texels(
                queue,
                view.texture(),
                texels.origin,
                texels.size,
                1,
                hd_texels,
            );
        }
    }

    pub fn sprite_count(&self) -> usize {
        self.resident.borrow().entries.len()
    }

    pub(crate) fn statistics(&self) -> anyhow::Result<UnitAtlasStatistics> {
        let mut pages = Vec::with_capacity(self.pages.len());
        let mut total_texel_payload_bytes = 0_u64;
        for page in &self.pages {

            let texture = page.texture.view.texture();
            let extent = texture.size();
            anyhow::ensure!(
                texture.format() == wgpu::TextureFormat::R8Uint
                    && texture.dimension() == wgpu::TextureDimension::D2
                    && texture.mip_level_count() == 1
                    && texture.sample_count() == 1
                    && extent.depth_or_array_layers == 1
                    && extent.width > 0
                    && extent.height > 0,
                "UnitAtlas payload accounting requires a single-layer/mip/sample D2 R8Uint texture: {:?}, {:?}, {:?}, mips={}, samples={}",
                extent,
                texture.format(),
                texture.dimension(),
                texture.mip_level_count(),
                texture.sample_count(),
            );
            let texel_payload_bytes = u64::from(extent.width) * u64::from(extent.height);
            total_texel_payload_bytes = total_texel_payload_bytes
                .checked_add(texel_payload_bytes)
                .ok_or_else(|| anyhow::anyhow!("UnitAtlas texture payload total overflow"))?;
            pages.push(UnitAtlasPageStatistics {
                extent: [extent.width, extent.height, extent.depth_or_array_layers],
                format: "R8Uint",
                dimension: "D2",
                mip_level_count: texture.mip_level_count(),
                sample_count: texture.sample_count(),
                texel_payload_bytes,
            });
        }
        let resident = self.resident.borrow();
        Ok(UnitAtlasStatistics {
            resident_sprite_count: resident.entries.len(),
            last_build_rasterized_sprite_count: resident.rendered,
            pages,
            total_texel_payload_bytes,
        })
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn page(&self, page: usize) -> Option<&UnitAtlasPage> {
        self.pages.get(page)
    }

    pub fn page_texture(&self, page: usize) -> Option<&BatchTexture> {
        self.page(page).map(|atlas_page| &atlas_page.texture)
    }

    fn new(max_texture_dim: u32) -> Self {
        Self {
            pages: Vec::new(),
            frame_counts: BTreeMap::new(),
            resident: RefCell::default(),
            shadow_masks: RefCell::default(),
            covered: UnitAtlasDemand::default(),
            models: HashMap::new(),
            vpl: None,
            max_texture_dim,
            hd_pages: Vec::new(),
        }
    }
}

#[derive(Default)]
struct RenderedIndex {
    by_key: HashMap<UnitSpriteKey, usize>,
    by_place: HashMap<SpritePlace, usize>,
}

type SpritePlace = (usize, [u32; 2], [u32; 2]);

fn sprite_place(entry: &UnitSpriteEntry) -> SpritePlace {
    (
        entry.page,
        entry.uv_origin.map(f32::to_bits),
        entry.uv_size.map(f32::to_bits),
    )
}

impl Resident {

    fn place(&mut self, mut sprite: CachedUnitSprite, max_dim: u32) {
        self.rendered = self.rendered.saturating_add(1);
        let [width, height] = [sprite.width, sprite.height];
        if sprite.pixels.len() != width as usize * height as usize {
            log::warn!(
                "{} VXL sprite has {} pixels for {width}x{height}",
                sprite.key.type_id,
                sprite.pixels.len(),
            );
            return;
        }
        let spot = self
            .shelf
            .as_mut()
            .and_then(|open| Some((open.page, open.shelf.place(width, height)?)));
        let (page, origin) = match spot {
            Some(spot) => spot,
            None => {
                let size = [width, height].map(|side| PAGE_SIZE.max(side).min(max_dim));
                let mut shelf = ShelfCursor::new(size[0], size[1]);
                let Some(origin) = shelf.place(width, height) else {
                    log::warn!(
                        "{} VXL sprite ({width}x{height}) exceeds the texture limit {max_dim}",
                        sprite.key.type_id,
                    );
                    return;
                };
                let page = self.page_sizes.len();
                log::info!("Unit atlas page {page} ({}x{})", size[0], size[1]);
                self.page_sizes.push(size);
                self.shelf = Some(GrowthShelf { page, shelf });
                (page, origin)
            }
        };
        let entry = unit_entry(&sprite, origin, page, self.page_sizes[page]);
        self.uploads.push(PendingTexels {
            page,
            origin,
            size: [width, height],
            texels: StagedTexels::Placed(self.rendered_cache.len()),
        });
        if let Some(hd) = sprite.hd.take()
            && hd.palette_indices.len() == 4 * sprite.pixels.len()
        {
            self.hd_uploads.push(PendingTexels {
                page,
                origin: origin.map(|v| v * 2),
                size: [width * 2, height * 2],
                texels: StagedTexels::Written(hd.palette_indices.clone()),
            });
        }
        if let Some(old) = self.entries.insert(sprite.key.clone(), entry) {
            self.rendered_index.by_place.remove(&sprite_place(&old));
        }
        self.pool_bytes
            .insert(sprite.key.clone(), sprite.pool_bytes);
        self.rendered_cache.push(sprite);
        self.index_rendered(self.rendered_cache.len() - 1);
    }

    fn restage(&mut self, entry: &UnitSpriteEntry, texels: Vec<u8>) {
        let Some(&[page_width, page_height]) = self.page_sizes.get(entry.page) else {
            return;
        };

        let origin = [
            (entry.uv_origin[0] * page_width as f32).round() as u32,
            (entry.uv_origin[1] * page_height as f32).round() as u32,
        ];
        let size = entry.pixel_size.map(|side| side as u32);
        self.hd_uploads.push(PendingTexels {
            page: entry.page,
            origin: origin.map(|v| v * 2),
            size: size.map(|v| v * 2),
            texels: StagedTexels::Written(vec![0; (size[0] * size[1] * 4) as usize]),
        });
        self.uploads.push(PendingTexels {
            page: entry.page,
            origin: [
                (entry.uv_origin[0] * page_width as f32).round() as u32,
                (entry.uv_origin[1] * page_height as f32).round() as u32,
            ],
            size: entry.pixel_size.map(|side| side as u32),
            texels: StagedTexels::Written(texels),
        });
    }

    fn index_rendered(&mut self, index: usize) {
        let key = &self.rendered_cache[index].key;
        let first = *self
            .rendered_index
            .by_key
            .entry(key.clone())
            .or_insert(index);
        if let Some(entry) = self.entries.get(key) {
            self.rendered_index
                .by_place
                .entry(sprite_place(entry))
                .or_insert(first);
        }
    }

    fn rendered_by_key(&self, key: &UnitSpriteKey) -> Option<&CachedUnitSprite> {
        let index = *self.rendered_index.by_key.get(key)?;
        Some(&self.rendered_cache[index])
    }

    fn rendered_by_place(&self, part: &UnitSpriteEntry) -> Option<&CachedUnitSprite> {
        let index = *self.rendered_index.by_place.get(&sprite_place(part))?;
        Some(&self.rendered_cache[index])
    }
}

fn unit_entry(
    sprite: &CachedUnitSprite,
    origin: [u32; 2],
    page: usize,
    page_size: [u32; 2],
) -> UnitSpriteEntry {
    let [page_width, page_height] = page_size.map(|v| v as f32);
    UnitSpriteEntry {
        uv_origin: [
            origin[0] as f32 / page_width,
            origin[1] as f32 / page_height,
        ],
        uv_size: [
            sprite.width as f32 / page_width,
            sprite.height as f32 / page_height,
        ],
        pixel_size: [sprite.width as f32, sprite.height as f32],
        offset_x: sprite.offset_x,
        offset_y: sprite.offset_y,
        native_draw_bounds: sprite.native_draw_bounds,
        page,
    }
}

struct RenderedKey {
    sprite: CachedUnitSprite,
    legacy_shadow: Option<CachedUnitSprite>,
}

fn render_unit_key(
    model: &UnitModel,
    key: &UnitSpriteKey,
    vpl: Option<&VplFile>,
    pose: &mut Option<PoseParts>,
) -> Option<RenderedKey> {
    let (sprite, native_draw_bounds) = model.render(key, vpl, None, pose)?;

    let legacy_shadow = (key.layer == VxlLayer::Shadow
        && key.frame == 0
        && native_draw_bounds.is_some()
        && model.shadow.is_some_and(|shadow| shadow.ground))
    .then(|| {
        let mut fallback_key = key.clone();
        fallback_key.frame = LEGACY_SHADOW_FRAME;
        let (fallback, _) = model.render(&fallback_key, vpl, None, pose)?;
        Some(CachedUnitSprite::from_rendered(RenderedSprite {
            key: fallback_key,
            sprite: fallback,
            native_draw_bounds: None,
        }))
    })
    .flatten();
    let mut cached = CachedUnitSprite::from_rendered(RenderedSprite {
        key: key.clone(),
        sprite,
        native_draw_bounds,
    });
    if key.layer == VxlLayer::Shadow
        && native_draw_bounds.is_some()
        && let Some(shadow) = model.shadow
        && let Some(body) = &model.body
    {
        cached.shadow_center = vxl_raster::shadow::center(
            body.vxl(),
            body.hva(),
            &VxlRenderParams {
                facing: key.facing,
                slope_type: key.slope_type,
                ..Default::default()
            },
            shadow.index,
            shadow.considered_aircraft,
        );
    }
    Some(RenderedKey {
        sprite: cached,
        legacy_shadow,
    })
}

struct RenderedSprite {
    key: UnitSpriteKey,
    sprite: VxlSprite,
    native_draw_bounds: Option<[i32; 4]>,
}

struct CachedUnitSprite {
    key: UnitSpriteKey,

    pixels: Vec<u8>,
    width: u32,
    height: u32,
    offset_x: f32,
    offset_y: f32,
    native_draw_bounds: Option<[i32; 4]>,

    shadow_center: Option<[f32; 2]>,

    pool_bytes: u32,

    hd: Option<std::sync::Arc<vxl_raster::VxlHd>>,
}

impl CachedUnitSprite {
    fn from_rendered(rs: RenderedSprite) -> Self {
        let pool_bytes = crate::render::voxel_image_cache::sprite_pool_bytes(
            &rs.sprite.palette_indices,
            [rs.sprite.width, rs.sprite.height],
            [rs.sprite.offset_x, rs.sprite.offset_y],
            rs.native_draw_bounds,
        );
        Self {
            key: rs.key,
            pixels: rs.sprite.palette_indices,
            width: rs.sprite.width,
            height: rs.sprite.height,
            offset_x: rs.sprite.offset_x,
            offset_y: rs.sprite.offset_y,
            native_draw_bounds: rs.native_draw_bounds,
            shadow_center: None,
            pool_bytes,
            hd: rs.sprite.hd,
        }
    }
}

#[cfg(test)]
use crate::rules::voxel_frame_catalog::voxel_image_id;
use crate::rules::voxel_frame_catalog::{building_voxel_names, voxel_gun_basename};
pub(crate) use crate::rules::voxel_frame_catalog::{
    detect_hva_frame_count, seed_layers_for, unit_atlas_variants,
};

fn visit_unit_layer_keys(
    type_id: &str,
    layer: VxlLayer,
    turret_index: i32,
    num_frames: u32,
    is_ground_vehicle: bool,
    barrel_pitches: &[i8],
    mut visit: impl FnMut(UnitSpriteKey),
) {
    let (step, buckets) = facing_config_for_layer(layer);
    let slope_range = if is_ground_vehicle { 0..=16 } else { 0..=0 };
    let pitches: &[i8] = if layer == VxlLayer::Barrel {
        barrel_pitches
    } else {
        &[0]
    };
    for bucket in 0..buckets {
        let facing = (bucket * u16::from(step)) as u8;
        for frame in 0..num_frames {
            for slope_type in slope_range.clone() {
                for &barrel_pitch in pitches {
                    visit(UnitSpriteKey {
                        type_id: type_id.into(),
                        turret_index,
                        facing,
                        layer,
                        frame,
                        slope_type,
                        barrel_pitch,
                    });
                }
            }
        }
    }
}

fn insert_unit_layer_keys(
    needed: &mut HashSet<UnitSpriteKey>,
    type_id: &str,
    layer: VxlLayer,
    turret_index: i32,
    num_frames: u32,
    is_ground_vehicle: bool,
    barrel_pitches: &[i8],
) {
    visit_unit_layer_keys(
        type_id,
        layer,
        turret_index,
        num_frames,
        is_ground_vehicle,
        barrel_pitches,
        |key| {
            needed.insert(key);
        },
    );
}

pub(crate) fn unit_barrel_pitches(fire_angle: i32) -> Vec<i8> {
    use crate::sim::game_entity::{BARREL_LEVEL, unlimbo_barrel_target};
    let arc = i32::from(unlimbo_barrel_target(fire_angle).wrapping_sub(BARREL_LEVEL) as i16);
    let mut pitches = Vec::new();

    for turned in (0..=arc.abs()).step_by(0x100) {
        let heading = BARREL_LEVEL.wrapping_add((turned * arc.signum()) as u16);
        let pitch = vxl_raster::voxel_facing_step_u16(heading) as i8 - 8;
        if !pitches.contains(&pitch) {
            pitches.push(pitch);
        }
    }
    pitches
}

fn seed_unit_variant_keys(
    needed: &mut HashSet<UnitSpriteKey>,
    frame_counts: &mut BTreeMap<(smol_str::SmolStr, VxlLayer, i32), u32>,
    variant: &str,
    is_ground_vehicle: bool,
    asset_manager: &AssetManager,
    rules: Option<&RuleSet>,
) {
    let layers = seed_layers_for(asset_manager, variant, rules);
    let building_has_turret =
        building_voxel_names(variant, rules).is_some() && layers.contains(&(VxlLayer::Turret, 0));
    let barrel_pitches = rules
        .and_then(|rules| rules.object(variant))
        .map_or_else(|| vec![0], |object| unit_barrel_pitches(object.fire_angle));
    let shadow = rules.and_then(|rules| ShadowModel::for_type(rules, variant));
    let mut shadow_frames = 1;
    for (layer, turret_index) in layers {
        let frame_key = (variant.into(), layer, turret_index);
        let num_frames = *frame_counts.entry(frame_key).or_insert_with(|| {
            detect_hva_frame_count(asset_manager, variant, layer, turret_index, rules)
        });
        if matches!(layer, VxlLayer::Body | VxlLayer::Composite) {
            shadow_frames = num_frames;
        }
        insert_unit_layer_keys(
            needed,
            variant,
            layer,
            turret_index,

            if building_has_turret && layer == VxlLayer::Barrel {
                1
            } else {
                num_frames
            },
            is_ground_vehicle,
            &barrel_pitches,
        );
    }

    if is_ground_vehicle || shadow.is_some_and(|shadow| shadow.aircraft || shadow.jumpjet) {
        let mut shadows = Vec::new();
        visit_unit_layer_keys(
            variant,
            VxlLayer::Shadow,
            0,
            if shadow.is_some_and(|s| s.aircraft) {
                shadow_frames
            } else {
                1
            },
            true,
            &[0],
            |key| shadows.push(key),
        );

        let grounded: Vec<_> = shadows
            .iter()
            .filter(|key| {
                shadow.is_some_and(|shadow| {
                    !shadow.aircraft && (shadow.jumpjet || key.slope_type == 0)
                })
            })
            .map(|key| UnitSpriteKey {
                frame: GROUNDED_SHADOW_FRAME_FLAG,
                ..key.clone()
            })
            .collect();
        needed.extend(shadows);
        needed.extend(grounded);
    }
}

type UnitFrameCounts = BTreeMap<(smol_str::SmolStr, VxlLayer, i32), u32>;

fn needed_unit_keys(
    demand: &UnitAtlasDemand,
    asset_manager: &AssetManager,
    rules: Option<&RuleSet>,
) -> (HashSet<UnitSpriteKey>, UnitFrameCounts) {
    let mut needed: HashSet<UnitSpriteKey> = HashSet::new();
    let mut frame_counts: UnitFrameCounts = BTreeMap::new();
    for (types, is_ground_vehicle) in [(&demand.ground, true), (&demand.air, false)] {
        for type_str in types {
            for variant in unit_atlas_variants(type_str, rules) {
                seed_unit_variant_keys(
                    &mut needed,
                    &mut frame_counts,
                    &variant,
                    is_ground_vehicle,
                    asset_manager,
                    rules,
                );
            }
        }
    }

    for building_id in &demand.turrets {
        seed_unit_variant_keys(
            &mut needed,
            &mut frame_counts,
            building_id,
            false,
            asset_manager,
            rules,
        );
    }

    (needed, frame_counts)
}

pub(crate) fn admit_world_models(
    atlas: &mut Option<UnitAtlas>,
    entities: &crate::sim::entity_store::EntityStore,
    asset_manager: &AssetManager,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    max_texture_dim: u32,
) {
    if atlas_covers_world(atlas.as_ref(), entities, rules, interner) {
        return;
    }
    let demand = UnitAtlasDemand::of_world(entities, rules, interner);

    if atlas
        .as_ref()
        .is_some_and(|atlas| demand.without(&atlas.covered).is_empty())
    {
        return;
    }
    let started = Instant::now();
    let atlas = atlas.get_or_insert_with(|| UnitAtlas {
        vpl: load_vpl(asset_manager),
        ..UnitAtlas::new(max_texture_dim)
    });

    let missing = demand.without(&atlas.covered);
    let (needed, frame_counts) = needed_unit_keys(&missing, asset_manager, rules);
    let mut keys: Vec<UnitSpriteKey> = needed.into_iter().collect();
    keys.sort_by(|left, right| left.type_id.cmp(&right.type_id));
    let resident = atlas.resident.get_mut();
    let mut admitted = 0;
    while !keys.is_empty() {
        let type_id = keys[0].type_id.clone();
        let end = keys
            .iter()
            .position(|key| key.type_id != type_id)
            .unwrap_or(keys.len());
        let rest = keys.split_off(end);
        let group = std::mem::replace(&mut keys, rest);
        if !atlas.models.contains_key(&type_id) {
            let Some(model) = UnitModel::load(asset_manager, &type_id, rules) else {
                log::warn!(
                    "No voxel model for {type_id}: its {} pictures stay undrawn",
                    group.len()
                );
                continue;
            };
            atlas.models.insert(type_id, model);
        }

        for key in group {
            if !resident.entries.contains_key(&key) && resident.undrawn.insert(key) {
                admitted += 1;
            }
        }
    }
    log::info!(
        "Unit atlas: {} new voxel models admitted in {:.1} ms; {admitted} pictures drawn on first use",
        missing.len(),
        started.elapsed().as_secs_f64() * 1000.0,
    );
    atlas.frame_counts.extend(frame_counts);
    atlas.covered.extend(missing);
}

fn load_vpl(asset_manager: &AssetManager) -> Option<VplFile> {
    let data = asset_manager.get_ref("VOXELS.VPL")?;
    match VplFile::from_bytes(data) {
        Ok(vpl) => {
            log::info!("Loaded VOXELS.VPL ({} lighting sections)", vpl.num_sections);
            Some(vpl)
        }
        Err(err) => {
            log::warn!("Failed to parse VOXELS.VPL: {err} — using fallback N·L shading");
            None
        }
    }
}

use crate::rules::voxel_asset_catalog::VoxelPart;

fn render_part(part: &VoxelPart, params: &VxlRenderParams, vpl: Option<&VplFile>) -> VxlSprite {
    vxl_raster::render_vxl(part.vxl(), part.hva(), params, vpl)
}

fn render_part_on(
    part: &VoxelPart,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    depth: Option<&mut vxl_raster::DepthMap>,
) -> VxlSprite {
    vxl_raster::render_vxl_on(part.vxl(), part.hva(), params, vpl, depth)
}

fn part_layer(part: &VoxelPart) -> (&VxlFile, Option<&HvaFile>) {
    (part.vxl(), part.hva())
}

fn part_native_draw_bounds(
    part: Option<&VoxelPart>,
    params: &VxlRenderParams,
) -> Result<Option<[i32; 4]>, ()> {
    let Some(part) = part else {
        return Ok(None);
    };
    vxl_raster::native_vxl_draw_bounds(part.vxl(), part.hva(), params)
        .map(Some)
        .ok_or(())
}

pub(crate) struct UnitModel {
    type_id: String,

    body: Option<VoxelPart>,

    guns: Vec<GunParts>,
    shadow: Option<ShadowModel>,

    use_buffer: bool,
}

pub(crate) fn voxel_shadow_viewer(rules: &RuleSet, type_id: &str) -> Option<bool> {
    ShadowModel::for_type(rules, type_id).map(|shadow| shadow.considered_aircraft)
}

#[derive(Clone, Copy)]
struct ShadowModel {
    index: i32,
    considered_aircraft: bool,
    aircraft: bool,

    jumpjet: bool,

    ground: bool,
}

impl ShadowModel {
    fn for_type(rules: &RuleSet, type_id: &str) -> Option<Self> {
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::rules::object_type::ObjectCategory;
        let object = rules.object(type_id)?;
        let aircraft = object.category == ObjectCategory::Aircraft
            && matches!(object.locomotor, LocomotorKind::Fly | LocomotorKind::Rocket);
        let vehicle = object.category == ObjectCategory::Vehicle;
        let own_jumpjet = vehicle && object.locomotor == LocomotorKind::Jumpjet;

        let lifted = vehicle
            && !own_jumpjet
            && (object.locomotor == LocomotorKind::Hover
                || rules.warheads_iter().any(|warhead| {
                    warhead.is_locomotor && warhead.locomotor == LocomotorKind::Jumpjet
                }));
        (aircraft
            || own_jumpjet
            || lifted
            || (object.locomotor == LocomotorKind::Drive && !object.considered_aircraft))
            .then_some(Self {
                index: object.voxel_shadow_index(),
                considered_aircraft: object.considered_aircraft,
                aircraft,
                jumpjet: own_jumpjet || lifted,
                ground: vehicle && !own_jumpjet,
            })
    }
}

#[derive(Default)]
struct GunParts {
    turret: Option<VoxelPart>,
    barrel: Option<VoxelPart>,
}

pub(crate) struct PoseParts {
    pose: (u32, u8, u8, Option<VxlSlopeBlend>),
    body: Option<VxlSprite>,
    guns: BTreeMap<i32, RenderedGunParts>,
}

struct RenderedGunParts {
    turret: Option<VxlSprite>,
    barrel: Option<VxlSprite>,
}

impl UnitModel {
    pub(crate) fn load(
        asset_manager: &AssetManager,
        type_id: &str,
        rules: Option<&RuleSet>,
    ) -> Option<Self> {

        let use_buffer = rules.is_some_and(|rules| {
            rules.object(type_id).is_some() && rules.art().use_buffer(type_id)
        });

        let model =
            crate::rules::voxel_asset_catalog::load_voxel_model(asset_manager, type_id, rules)?;
        let body = model.main().cloned();
        let building = rules
            .and_then(|rules| rules.object(type_id))
            .is_some_and(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Building
            });
        if !building && body.is_none()
            || building && model.auxiliary().is_none() && model.barrel().is_none()
        {
            return None;
        }
        let count = crate::rules::voxel_frame_catalog::indexed_turret_count(type_id, rules);
        let guns = if count > 0 {

            (0..model.indexed_count())
                .map(|index| {
                    let (turret, barrel) = model.indexed_parts(index);
                    GunParts {
                        turret: turret.cloned(),
                        barrel: barrel.cloned(),
                    }
                })
                .collect()
        } else if building
            || crate::rules::voxel_frame_catalog::draws_turret_parts(type_id, rules, 0)
        {
            vec![GunParts {
                turret: model.auxiliary().cloned(),
                barrel: model.barrel().cloned(),
            }]
        } else {
            Vec::new()
        };
        Some(Self {
            type_id: type_id.into(),
            body,
            guns,
            shadow: rules.and_then(|rules| ShadowModel::for_type(rules, type_id)),
            use_buffer,
        })
    }

    fn gun_parts(&self, index: i32) -> (Option<&VoxelPart>, Option<&VoxelPart>) {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.guns.get(index))
            .map_or((None, None), |parts| {
                (parts.turret.as_ref(), parts.barrel.as_ref())
            })
    }

    pub(crate) fn render(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        slope_blend: Option<VxlSlopeBlend>,
        pose: &mut Option<PoseParts>,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        self.render_styled(key, vpl, slope_blend, pose, self.use_buffer, None)
    }

    pub(crate) fn render_depth_tested(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        depth: Option<&mut vxl_raster::DepthMap>,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        self.render_styled(key, vpl, None, &mut None, true, depth)
    }

    pub(super) fn buffered_body(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
    ) -> Option<(vxl_raster::BufferedVoxelRaster, Option<[i32; 4]>)> {
        let body = self.body.as_ref()?;
        let (turret, barrel) = self.gun_parts(key.turret_index);
        if key.layer != VxlLayer::Composite || turret.is_some() || barrel.is_some() {
            return None;
        }
        let params = key.raster_params(None, true);
        let raster =
            vxl_raster::BufferedVoxelRaster::prepare(body.vxl(), body.hva(), &params, vpl)?;
        let bounds = self.native_draw_bounds(&params, key.layer, key.turret_index);
        Some((raster, bounds))
    }

    pub(crate) fn render_styled(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        slope_blend: Option<VxlSlopeBlend>,
        pose: &mut Option<PoseParts>,
        use_buffer: bool,
        depth: Option<&mut vxl_raster::DepthMap>,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        let (turret, barrel) = self.gun_parts(key.turret_index);
        if (key.layer == VxlLayer::Turret && turret.is_none())
            || (key.layer == VxlLayer::Barrel && barrel.is_none())
        {
            return None;
        }
        let params = key.raster_params(slope_blend, use_buffer);

        if key.layer == VxlLayer::Shadow
            && key.frame != LEGACY_SHADOW_FRAME
            && let Some(shadow) = self.shadow
            && (shadow.aircraft
                || shadow.jumpjet
                || (params.slope_type == 0 && key.frame == GROUNDED_SHADOW_FRAME_FLAG))
            && let Some(body) = &self.body
        {
            let sprite = vxl_raster::shadow::render(
                body.vxl(),
                body.hva(),
                &params,
                shadow.index,
                shadow.considered_aircraft,
            );
            if (shadow.aircraft || (shadow.jumpjet && !shadow.ground)) && sprite.is_none() {
                return None;
            }
            if let Some(sprite) = sprite {
                let bounds = [
                    sprite.offset_x as i32,
                    sprite.offset_y as i32,
                    sprite.width as i32,
                    sprite.height as i32,
                ];
                return Some((sprite, Some(bounds)));
            }
        }

        let part_params = VxlRenderParams {
            barrel_pitch: key.barrel_pitch,
            ..params.clone()
        };
        let native_draw_bounds = self.native_draw_bounds(&part_params, key.layer, key.turret_index);

        let sprite: VxlSprite = match key.layer {
            VxlLayer::Composite => composite_parts(
                &[self.body.as_ref(), turret, barrel]
                    .into_iter()
                    .flatten()
                    .map(part_layer)
                    .collect::<Vec<_>>(),
                &params,
                vpl,
                depth,
            ),
            VxlLayer::Shadow => {
                let body = self.body.as_ref()?;
                vxl_raster::render_legacy_vxl_shadow(body.vxl(), body.hva(), &params)
            }
            VxlLayer::Body | VxlLayer::Turret | VxlLayer::Barrel => {
                let key_pose = (params.frame, params.facing, params.slope_type, slope_blend);
                if pose.as_ref().is_none_or(|parts| parts.pose != key_pose) {
                    *pose = Some(PoseParts {
                        pose: key_pose,
                        body: self
                            .body
                            .as_ref()
                            .map(|body| render_part(body, &params, vpl)),
                        guns: BTreeMap::new(),
                    });
                }
                let parts = pose.as_mut().expect("the pose was just rendered");
                let guns = parts
                    .guns
                    .entry(key.turret_index)
                    .or_insert_with(|| RenderedGunParts {
                        turret: turret.map(|part| render_part(part, &params, vpl)),
                        barrel: barrel.map(|part| render_part(part, &params, vpl)),
                    });
                let barrel_part = barrel;
                let pitched_barrel = barrel
                    .filter(|_| key.barrel_pitch != 0)
                    .map(|part| render_part(part, &part_params, vpl));
                let barrel = pitched_barrel.as_ref().or(guns.barrel.as_ref());
                let all_layers: Vec<&VxlSprite> = [parts.body.as_ref()]
                    .into_iter()
                    .chain([guns.turret.as_ref(), barrel])
                    .flatten()
                    .collect();

                let requested: &VxlSprite = match key.layer {
                    VxlLayer::Body => parts.body.as_ref()?,
                    VxlLayer::Turret => guns.turret.as_ref()?,
                    VxlLayer::Barrel => barrel?,
                    _ => unreachable!(),
                };
                let live = match depth {
                    Some(depth) => Some(match key.layer {
                        VxlLayer::Body => {
                            render_part_on(self.body.as_ref()?, &params, vpl, Some(depth))
                        }
                        VxlLayer::Turret => render_part_on(turret?, &params, vpl, Some(depth)),
                        _ => render_part_on(barrel_part?, &part_params, vpl, Some(depth)),
                    }),
                    None => None,
                };
                let requested = live.as_ref().unwrap_or(requested);
                if self.body.is_none() {

                    requested.clone()
                } else {
                    pad_layer_to_union_bounds(requested, &all_layers)
                }
            }
        };

        if sprite.width <= 1 && sprite.height <= 1 {
            log::trace!(
                "VXL {} produced empty sprite at facing {}",
                self.type_id,
                key.facing
            );
            return None;
        }

        Some((sprite, native_draw_bounds))
    }

    pub(crate) fn render_pose(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        tilt: PoseTilt,
        depth_tested: bool,
        depth: Option<&mut vxl_raster::DepthMap>,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        let (layers, params, bounds) = self.pose_draw(key, tilt, depth_tested)?;
        Some((composite_parts(&layers, &params, vpl, depth), bounds))
    }

    pub(crate) fn pose_image(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        tilt: PoseTilt,
        depth_tested: bool,
    ) -> Option<(vxl_raster::VoxelImage<'_>, Option<[i32; 4]>)> {
        let (layers, params, bounds) = self.pose_draw(key, tilt, depth_tested)?;
        let image = match layers[..] {
            [(vxl, hva)] => vxl_raster::voxel_image(vxl, hva, &params, vpl),
            _ => vxl_raster::VoxelImage::Cpu(composite_parts(&layers, &params, vpl, None)),
        };
        Some((image, bounds))
    }

    #[expect(
        clippy::type_complexity,
        reason = "one private draw tuple, named by its doc"
    )]
    fn pose_draw(
        &self,
        key: &UnitSpriteKey,
        tilt: PoseTilt,
        depth_tested: bool,
    ) -> Option<(
        Vec<(&VxlFile, Option<&HvaFile>)>,
        VxlRenderParams,
        Option<[i32; 4]>,
    )> {

        let use_buffer = depth_tested;
        let body = self.body.as_ref()?;
        if let PoseTilt::Ground(pose) = tilt {
            let matrices = vxl_raster::ground_unit_pose_matrices(
                key.slope_type,
                pose,
                crate::rules::voxel_asset_catalog::voxel_tilt_half_sizes(body.vxl())
                    .unwrap_or([0.; 2]),
                key.facing,
                key.barrel_pitch,
            );
            let (turret, barrel) = self.gun_parts(key.turret_index);
            let (part, matrix) = match key.layer {
                VxlLayer::Body => (body, matrices[0]),
                VxlLayer::Turret => (turret?, matrices[1]),
                VxlLayer::Barrel => (barrel?, matrices[2]),

                VxlLayer::Composite | VxlLayer::Shadow => return None,
            };
            let params = VxlRenderParams {
                frame: key.frame,
                body_tilt: Some(vxl_raster::BodyTilt::Matrix(matrix)),
                use_buffer,
                ..VxlRenderParams::default()
            };
            let bounds = part_native_draw_bounds(Some(part), &params).ok().flatten();
            return Some((vec![part_layer(part)], params, bounds));
        }
        let body_tilt = match tilt {
            PoseTilt::Fly(angles) => vxl_raster::BodyTilt::Fly(angles),
            PoseTilt::FlyNormal { pitch, roll } => vxl_raster::BodyTilt::FlyNormal { pitch, roll },
            PoseTilt::Jumpjet(angles) => vxl_raster::BodyTilt::Jumpjet {
                angles,
                half_sizes: crate::rules::voxel_asset_catalog::voxel_tilt_half_sizes(body.vxl())
                    .unwrap_or([0.0; 2]),
            },
            PoseTilt::Rocket(pitch) => vxl_raster::BodyTilt::Rocket(pitch),
            PoseTilt::Ground(_) => unreachable!("ground parts returned above"),
        };
        let params = VxlRenderParams {
            frame: key.frame,
            facing: key.facing,
            slope_type: key.slope_type,
            body_tilt: Some(body_tilt),
            use_buffer,
            ..VxlRenderParams::default()
        };
        let (turret, barrel) = self.gun_parts(key.turret_index);
        let layers = [Some(body), turret, barrel]
            .into_iter()
            .flatten()
            .map(part_layer)
            .collect();
        let bounds = self.native_draw_bounds(&params, VxlLayer::Composite, key.turret_index);
        Some((layers, params, bounds))
    }

    pub(crate) fn render_tumble(
        body: &VoxelPart,
        section: i32,
        matrix: glam::Mat4,
        vpl: Option<&VplFile>,
        use_buffer: bool,
        depth: Option<&mut vxl_raster::DepthMap>,
    ) -> Option<(VxlSprite, Option<VxlSprite>)> {
        let index = usize::try_from(section).ok()?;
        let (vxl, hva, params, _) = Self::matrix_draw(
            body,
            matrix,
            0,
            false,
            vxl_raster::VxlLighting::Diffuse,
            use_buffer,
            Some(index),
        )?;
        Some((
            vxl_raster::render_vxl_on(vxl, hva, &params, vpl, depth),
            vxl_raster::shadow::render_matrix(vxl, matrix, section, false),
        ))
    }

    pub(crate) fn tumble_images<'a>(
        body: &'a VoxelPart,
        section: i32,
        matrix: glam::Mat4,
        vpl: Option<&VplFile>,
        use_buffer: bool,
    ) -> Option<(
        vxl_raster::VoxelImage<'a>,
        Option<vxl_raster::VoxelImage<'a>>,
    )> {
        let index = usize::try_from(section).ok()?;
        let (vxl, hva, params, _) = Self::matrix_draw(
            body,
            matrix,
            0,
            false,
            vxl_raster::VxlLighting::Diffuse,
            use_buffer,
            Some(index),
        )?;
        Some((
            vxl_raster::voxel_image(vxl, hva, &params, vpl),
            vxl_raster::shadow::matrix_image(vxl, matrix, section, false),
        ))
    }

    pub(crate) fn render_matrix(
        &self,
        matrix: glam::Mat4,
        frame: u32,
        use_hva: bool,
        lighting: vxl_raster::VxlLighting,
        vpl: Option<&VplFile>,
        use_buffer: bool,
        depth: Option<&mut vxl_raster::DepthMap>,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        let (vxl, hva, params, bounds) = Self::matrix_draw(
            self.body.as_ref()?,
            matrix,
            frame,
            use_hva,
            lighting,
            use_buffer,
            None,
        )?;
        Some((
            vxl_raster::render_vxl_on(vxl, hva, &params, vpl, depth),
            Some(bounds),
        ))
    }

    pub(crate) fn matrix_image(
        &self,
        matrix: glam::Mat4,
        frame: u32,
        use_hva: bool,
        lighting: vxl_raster::VxlLighting,
        vpl: Option<&VplFile>,
        use_buffer: bool,
    ) -> Option<(vxl_raster::VoxelImage<'_>, Option<[i32; 4]>)> {
        let (vxl, hva, params, bounds) = Self::matrix_draw(
            self.body.as_ref()?,
            matrix,
            frame,
            use_hva,
            lighting,
            use_buffer,
            None,
        )?;
        Some((
            vxl_raster::voxel_image(vxl, hva, &params, vpl),
            Some(bounds),
        ))
    }

    fn matrix_draw(
        body: &VoxelPart,
        matrix: glam::Mat4,
        frame: u32,
        use_hva: bool,
        lighting: vxl_raster::VxlLighting,
        use_buffer: bool,
        section: Option<usize>,
    ) -> Option<(&VxlFile, Option<&HvaFile>, VxlRenderParams, [i32; 4])> {
        let hva = if use_hva { Some(body.hva()?) } else { None };
        let frame = if let Some(hva) = hva {
            frame.checked_rem(hva.frame_count)?
        } else {
            frame
        };
        let params = VxlRenderParams {
            body_tilt: Some(vxl_raster::BodyTilt::Matrix(matrix)),
            lighting,
            frame,
            section,
            use_buffer,
            ..VxlRenderParams::default()
        };
        let bounds = vxl_raster::native_vxl_draw_bounds(body.vxl(), hva, &params)?;
        Some((body.vxl(), hva, params, bounds))
    }

    fn native_draw_bounds(
        &self,
        params: &VxlRenderParams,
        layer: VxlLayer,
        turret_index: i32,
    ) -> Option<[i32; 4]> {
        let (turret, barrel) = self.gun_parts(turret_index);
        let part = |part| part_native_draw_bounds(part, params);
        match layer {
            VxlLayer::Shadow => None,
            VxlLayer::Body => part(self.body.as_ref()).ok().flatten(),
            VxlLayer::Turret => part(turret).ok().flatten(),
            VxlLayer::Barrel => part(barrel).ok().flatten(),
            VxlLayer::Composite => {
                let mut bounds = part(self.body.as_ref()).ok()?;
                let turret = part(turret).ok()?;
                let barrel = part(barrel).ok()?;
                for part in [turret, barrel].into_iter().flatten() {
                    crate::util::rect::union_native_draw_bounds(&mut bounds, part);
                }
                bounds
            }
        }
    }
}

pub fn composite_unit_vxl_cpu(
    asset_manager: &AssetManager,
    body: &VxlFile,
    body_hva: Option<&HvaFile>,
    image: &str,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
) -> VxlSprite {
    let part = |layer| VoxelPart::load(asset_manager, &voxel_gun_basename(image, layer, 0), false);
    let turret = part(VxlLayer::Turret);
    let barrel = part(VxlLayer::Barrel);
    let layers: Vec<_> = [Some((body, body_hva))]
        .into_iter()
        .chain([turret.as_ref(), barrel.as_ref()].map(|part| part.map(part_layer)))
        .flatten()
        .collect();
    composite_parts(&layers, params, vpl, None)
}

fn composite_parts(
    parts: &[(&VxlFile, Option<&HvaFile>)],
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    mut depth: Option<&mut vxl_raster::DepthMap>,
) -> VxlSprite {
    let mut layers: Vec<VxlSprite> = parts
        .iter()
        .map(|&(vxl, hva)| vxl_raster::render_vxl_on(vxl, hva, params, vpl, depth.as_deref_mut()))
        .collect();
    if layers.len() == 1 {
        return layers.pop().expect("one layer");
    }
    composite_vxl_layers(&layers)
}

fn composite_vxl_layers(layers: &[VxlSprite]) -> VxlSprite {
    if layers.is_empty() {
        return VxlSprite {
            palette_indices: vec![0],
            depth: vec![f32::NEG_INFINITY],
            width: 1,
            height: 1,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
    }
    if layers.len() == 1 {
        return layers[0].clone();
    }

    let min_x_i: i32 = layers.iter().map(|s| s.offset_x as i32).min().unwrap_or(0);
    let min_y_i: i32 = layers.iter().map(|s| s.offset_y as i32).min().unwrap_or(0);
    let max_x_i: i32 = layers
        .iter()
        .map(|s| s.offset_x as i32 + s.width as i32)
        .max()
        .unwrap_or(1);
    let max_y_i: i32 = layers
        .iter()
        .map(|s| s.offset_y as i32 + s.height as i32)
        .max()
        .unwrap_or(1);

    let width: u32 = (max_x_i - min_x_i).max(1) as u32;
    let height: u32 = (max_y_i - min_y_i).max(1) as u32;
    let pixel_count: usize = (width * height) as usize;
    let mut palette_indices: Vec<u8> = vec![0u8; pixel_count];
    let mut depth_buf: Vec<f32> = vec![f32::NEG_INFINITY; pixel_count];

    for layer in layers {
        let dx: i32 = layer.offset_x as i32 - min_x_i;
        let dy: i32 = layer.offset_y as i32 - min_y_i;
        for y in 0..layer.height as i32 {
            for x in 0..layer.width as i32 {
                let src_pix: usize = (y as u32 * layer.width + x as u32) as usize;
                let src_byte: u8 = layer.palette_indices[src_pix];
                if src_byte == 0 {
                    continue;
                }
                let px = dx + x;
                let py = dy + y;
                if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                    continue;
                }
                let dst_pix: usize = (py as u32 * width + px as u32) as usize;
                let src_depth: f32 = layer.depth[src_pix];

                if src_depth >= depth_buf[dst_pix] {
                    depth_buf[dst_pix] = src_depth;
                    palette_indices[dst_pix] = src_byte;
                }
            }
        }
    }

    let hd = hd_union(layers.iter(), [min_x_i, min_y_i], [width, height]);
    VxlSprite {
        palette_indices,
        depth: depth_buf,
        width,
        height,
        offset_x: min_x_i as f32,
        offset_y: min_y_i as f32,
        hd,
    }
}

fn hd_union<'a>(
    layers: impl Iterator<Item = &'a VxlSprite> + Clone,
    corner: [i32; 2],
    size: [u32; 2],
) -> Option<std::sync::Arc<vxl_raster::VxlHd>> {
    if layers.clone().any(|layer| layer.hd.is_none()) {
        return None;
    }
    let [width, height] = size.map(|side| side as i32 * 2);
    let mut palette_indices = vec![0u8; (width * height) as usize];
    let mut depth = vec![f32::NEG_INFINITY; (width * height) as usize];
    for layer in layers {
        let hd = layer.hd.as_ref()?;
        let dx = (layer.offset_x as i32 - corner[0]) * 2;
        let dy = (layer.offset_y as i32 - corner[1]) * 2;
        let layer_width = layer.width as i32 * 2;
        for (index, &byte) in hd.palette_indices.iter().enumerate() {
            if byte == 0 {
                continue;
            }
            let px = dx + index as i32 % layer_width;
            let py = dy + index as i32 / layer_width;
            if px < 0 || py < 0 || px >= width || py >= height {
                continue;
            }
            let at = (py * width + px) as usize;
            if hd.depth[index] >= depth[at] {
                depth[at] = hd.depth[index];
                palette_indices[at] = byte;
            }
        }
    }
    Some(std::sync::Arc::new(vxl_raster::VxlHd {
        palette_indices,
        depth,
    }))
}

fn pad_layer_to_union_bounds(layer: &VxlSprite, all_layers: &[&VxlSprite]) -> VxlSprite {

    let min_x_i: i32 = all_layers
        .iter()
        .map(|s| s.offset_x as i32)
        .min()
        .unwrap_or(0);
    let min_y_i: i32 = all_layers
        .iter()
        .map(|s| s.offset_y as i32)
        .min()
        .unwrap_or(0);
    let max_x_i: i32 = all_layers
        .iter()
        .map(|s| s.offset_x as i32 + s.width as i32)
        .max()
        .unwrap_or(1);
    let max_y_i: i32 = all_layers
        .iter()
        .map(|s| s.offset_y as i32 + s.height as i32)
        .max()
        .unwrap_or(1);

    let width: u32 = (max_x_i - min_x_i).max(1) as u32;
    let height: u32 = (max_y_i - min_y_i).max(1) as u32;
    let pixel_count: usize = (width * height) as usize;
    let mut palette_indices: Vec<u8> = vec![0u8; pixel_count];
    let mut depth_buf: Vec<f32> = vec![f32::NEG_INFINITY; pixel_count];

    let dx: i32 = layer.offset_x as i32 - min_x_i;
    let dy: i32 = layer.offset_y as i32 - min_y_i;
    for y in 0..layer.height as i32 {
        for x in 0..layer.width as i32 {
            let src_pix: usize = (y as u32 * layer.width + x as u32) as usize;
            let src_byte: u8 = layer.palette_indices[src_pix];
            if src_byte == 0 {
                continue;
            }
            let px: i32 = dx + x;
            let py: i32 = dy + y;
            if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                continue;
            }
            let dst_pix: usize = (py as u32 * width + px as u32) as usize;
            palette_indices[dst_pix] = src_byte;
            depth_buf[dst_pix] = layer.depth[src_pix];
        }
    }

    let hd = hd_union(std::iter::once(layer), [min_x_i, min_y_i], [width, height]);
    VxlSprite {
        palette_indices,
        depth: depth_buf,
        width,
        height,
        offset_x: min_x_i as f32,
        offset_y: min_y_i as f32,
        hd,
    }
}

pub fn canonical_unit_facing(facing: u8) -> u8 {
    vxl_raster::voxel_facing_step(facing) * UNIT_FACING_STEP
}

pub fn canonical_turret_facing(facing_u16: u16) -> u8 {
    vxl_raster::voxel_facing_step_u16(facing_u16) * TURRET_FACING_STEP
}

fn facing_config_for_layer(layer: VxlLayer) -> (u8, u16) {
    match layer {
        VxlLayer::Body | VxlLayer::Composite | VxlLayer::Shadow => {
            (UNIT_FACING_STEP, UNIT_FACING_BUCKETS)
        }
        VxlLayer::Turret | VxlLayer::Barrel => (TURRET_FACING_STEP, TURRET_FACING_BUCKETS),
    }
}

#[cfg(all(test, tests_render_s_z))]
#[path = "unit_atlas_tests.rs"]
mod tests;

#[cfg(test)]
impl UnitAtlas {

    pub(crate) fn from_test_pages(pages: Vec<UnitAtlasPage>) -> Self {
        let atlas = Self {
            pages,
            ..Self::new(8192)
        };
        atlas.resident.borrow_mut().page_sizes = atlas
            .pages
            .iter()
            .map(|page| [page.texture.width, page.texture.height])
            .collect();
        atlas
    }

    pub(crate) fn from_test_entries(entries: HashMap<UnitSpriteKey, UnitSpriteEntry>) -> Self {
        let atlas = Self::new(8192);
        atlas.resident.borrow_mut().entries = entries.into_iter().collect();
        atlas
    }

    fn from_test_sprites(sprites: Vec<CachedUnitSprite>) -> Self {
        let atlas = Self::new(8192);
        for sprite in sprites {
            atlas.place_test_sprite(sprite);
        }
        atlas
    }

    fn place_test_sprite(&self, sprite: CachedUnitSprite) {
        self.resident
            .borrow_mut()
            .place(sprite, self.max_texture_dim);
    }

    pub(crate) fn admitted_keys(&self) -> HashSet<UnitSpriteKey> {
        let resident = self.resident.borrow();
        resident
            .entries
            .keys()
            .chain(&resident.undrawn)
            .cloned()
            .collect()
    }
}
