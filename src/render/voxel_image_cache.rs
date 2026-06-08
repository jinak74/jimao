use crate::util::lookup_hash::LookupMap;

use super::unit_atlas::{UnitSpriteEntry, UnitSpriteKey};
use super::vxl_raster::DepthMap;

pub const POOL_BYTES: u32 = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VoxelCache {

    Body,

    Turret,

    Shadow,

    Barrel,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VoxelImageKey {
    pub cache: VoxelCache,

    pub sprite: UnitSpriteKey,

    pub extra: u32,
}

impl VoxelImageKey {
    pub fn new(cache: VoxelCache, sprite: UnitSpriteKey) -> Self {
        Self {
            cache,
            sprite,
            extra: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CachedDraw {

    pub depth_tested: bool,

    pub stale: Option<UnitSpriteEntry>,

    pub barrel_pitch: i8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartRender {

    pub depth_tested: bool,

    pub live: bool,

    pub stale: bool,
}

pub struct VoxelImageCache {

    use_buffer: bool,

    pool_used: u32,
    images: LookupMap<VoxelImageKey, CachedDraw>,

    flushes: u32,

    depth: Box<DepthMap>,

    previous: [i32; 4],

    first_clear: bool,
}

impl Default for VoxelImageCache {
    fn default() -> Self {
        Self {
            use_buffer: false,
            pool_used: 0,
            images: Default::default(),
            flushes: 0,
            depth: vec![0; 65536]
                .into_boxed_slice()
                .try_into()
                .expect("64 KiB depth map"),
            previous: [0, 0, 255, 255],
            first_clear: true,
        }
    }
}

fn crop_rect([width, height]: [i32; 2]) -> [i32; 4] {
    let start = |size: i32| 124 - (size - 8) / 2;
    [start(width), start(height), width, height]
}

fn rect_addresses([x, y, width, height]: [i32; 4]) -> impl Iterator<Item = std::ops::Range<usize>> {
    (0..=height.max(-1)).map(move |row| {
        let start = (y + row) * 256 + x;
        let clamp = |address: i32| address.clamp(0, 65536) as usize;
        clamp(start)..clamp(start + width + 1)
    })
}

impl VoxelImageCache {

    pub fn draw(
        &mut self,
        image: VoxelImageKey,
        use_buffer_type: bool,
        pitch: i8,
        size: [i32; 2],
        render: impl FnOnce(PartRender, &mut DepthMap) -> (Option<UnitSpriteEntry>, u32),
    ) -> CachedDraw {
        if let Some(stored) = self.images.get(&image) {
            return *stored;
        }
        let part = self.render_part(use_buffer_type, size);
        let (stale, bytes) = render(part, &mut self.depth);
        let drawn = CachedDraw {
            depth_tested: part.depth_tested,
            stale,
            barrel_pitch: pitch,
        };
        self.store(image, drawn, bytes);
        drawn
    }

    pub fn hit(&self, image: &VoxelImageKey) -> Option<CachedDraw> {
        self.images.get(image).copied()
    }

    pub fn part_style(&self, use_buffer_type: bool) -> bool {
        use_buffer_type || self.use_buffer
    }

    pub fn render_part(&mut self, use_buffer_type: bool, size: [i32; 2]) -> PartRender {
        if use_buffer_type {
            self.use_buffer = true;
        }
        self.clear();
        let rect = crop_rect(size);
        let depth_tested = self.use_buffer;
        let stale = depth_tested
            && rect_addresses(rect).any(|addresses| self.depth[addresses].iter().any(|&z| z != 0));
        self.previous = rect;
        if use_buffer_type {
            self.use_buffer = false;
        }
        PartRender {
            depth_tested,
            live: stale || (depth_tested && use_buffer_type),
            stale,
        }
    }

    pub fn depth_map(&mut self) -> &mut DepthMap {
        &mut self.depth
    }

    pub fn shadow_hit(&self, image: &VoxelImageKey) -> bool {
        self.images.contains_key(image)
    }

    pub fn render_shadow(
        &mut self,
        image: Option<VoxelImageKey>,
        use_buffer_type: bool,
        bytes: u32,
        size: [i32; 2],
    ) {
        if use_buffer_type {
            self.use_buffer = true;
        }
        self.clear();
        self.previous = crop_rect(size);
        if let Some(image) = image {
            let shadow = CachedDraw {
                depth_tested: false,
                stale: None,
                barrel_pitch: 0,
            };
            self.store(image, shadow, bytes);
        }
    }

    fn clear(&mut self) {
        if std::mem::take(&mut self.first_clear) {
            self.depth.fill(0);
        } else if self.use_buffer {
            for addresses in rect_addresses(self.previous) {
                self.depth[addresses].fill(0);
            }
        }
    }

    pub fn flushes(&self) -> u32 {
        self.flushes
    }

    fn store(&mut self, image: VoxelImageKey, drawn: CachedDraw, bytes: u32) {
        if self.pool_used.saturating_add(bytes) > POOL_BYTES {
            self.images.clear();
            self.pool_used = 0;
            self.flushes += 1;
        }

        self.pool_used = self.pool_used.saturating_add(bytes).min(POOL_BYTES);
        self.images.insert(image, drawn);
    }

    pub fn start_scenario(&mut self, reloaded: impl Fn(&str) -> bool) {
        self.images
            .retain(|image, _| !reloaded(&image.sprite.type_id));
    }

    pub fn load_game(&mut self) {
        self.images.clear();
    }
}

pub fn sprite_pool_bytes(
    pixels: &[u8],
    size: [u32; 2],
    offset: [f32; 2],
    bounds: Option<[i32; 4]>,
) -> u32 {
    let whole = [0, 0, size[0], size[1]];
    let crop = bounds.map_or(whole, |[x, y, width, height]| {
        let x = (x - offset[0] as i32).clamp(0, size[0] as i32) as u32;
        let y = (y - offset[1] as i32).clamp(0, size[1] as i32) as u32;
        [
            x,
            y,
            (width.max(0) as u32).min(size[0] - x),
            (height.max(0) as u32).min(size[1] - y),
        ]
    });
    pool_bytes(pixels, size[0], crop)
}

pub fn pool_bytes(pixels: &[u8], stride: u32, [x, y, width, height]: [u32; 4]) -> u32 {
    let mut bytes = 12;
    for row in y..y + height {
        let start = (row * stride + x) as usize;
        let Some(row) = pixels.get(start..start + width as usize) else {
            break;
        };
        bytes += 2 + row_bytes(row);
    }
    bytes
}

fn row_bytes(row: &[u8]) -> u32 {
    let mut bytes = 0;
    let mut zeros = 0u32;
    for &pixel in row {
        if pixel == 0 {
            if zeros % 255 == 0 {
                bytes += 2;
            }
            zeros += 1;
        } else {
            zeros = 0;
            bytes += 1;
        }
    }
    bytes
}

#[cfg(all(test, tests_render_s_z))]
#[path = "voxel_image_cache_tests.rs"]
mod tests;
