use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::batch::{BatchRenderer, BatchTexture};
use super::hd_loader::HdLoader;
use super::overlay_atlas::OverlayAtlas;
use super::sprite_atlas::{ShpSpriteEntry, ShpSpriteKey, SpriteAtlas, SpriteAtlasPage};
use super::tile_atlas::TileAtlas;

const SHP_PAGE: u32 = 2048;

const MAX_SHP_PAGES: usize = 4;

const MAX_IN_FLIGHT: usize = 256;

const UPLOAD_BYTES_PER_FRAME: usize = 32 << 20;

const KEYS_PER_FRAME: usize = 512;

pub(crate) const TWIN_LEVELS: u32 = 2;

pub(crate) fn frame_hash(width: u32, height: u32, indices: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for byte in (width as u16)
        .to_le_bytes()
        .into_iter()
        .chain((height as u16).to_le_bytes())
    {
        eat(byte);
    }
    for &byte in indices {
        eat(byte);
    }
    hash
}

pub(crate) fn pack_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("JIMAO_HD_ART_PACK") {
        return Some(PathBuf::from(dir));
    }
    crate::map::source::mod_dir()
        .map(|mod_dir| mod_dir.join("hd_art").join("pack"))
        .filter(|dir| dir.is_dir())
}

static PACK_AVAILABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn refresh_pack_available() {
    let found = pack_dir().is_some_and(|dir| dir.is_dir());
    PACK_AVAILABLE.store(found, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn pack_available() -> bool {
    PACK_AVAILABLE.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn pack_subdir(name: &str) -> Option<PathBuf> {
    Some(pack_dir()?.join(name))
}

static ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn set_active(on: bool) {
    ACTIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn sidebar_active() -> bool {
    ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

fn load_reference_palette(dir: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(dir.join("reference.pal")).ok()?;
    if bytes.len() < 768 {
        return None;
    }

    let mut rgba = Vec::with_capacity(1024);
    for entry in bytes[..768].chunks_exact(3) {
        for &c in entry {
            rgba.push(((u32::from(c) * 255) / 63).min(255) as u8);
        }
        rgba.push(255);
    }
    Some(rgba)
}

pub(crate) fn debug_tint(rgb: [u8; 3], colour: [u8; 3]) -> [u8; 3] {
    if !super::hd_switch::env_override().is_some_and(|(_, debug)| debug) {
        return rgb;
    }
    std::array::from_fn(|c| ((u32::from(rgb[c]) * 65 + u32::from(colour[c]) * 35) / 100) as u8)
}

const SHP_DEBUG: [u8; 3] = [0, 255, 0];

pub(crate) fn twins_on(device: &wgpu::Device, camera_zoom: f32, hd_art_on: bool) -> bool {
    camera_zoom > 1.0 && hd_art_on && !super::gpu::webgl_fallback(device)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn bind_hd_twins(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    sprites: Option<&mut SpriteAtlas>,
    tiles: Option<&mut TileAtlas>,
    overlays: Option<&mut OverlayAtlas>,
    camera_zoom: f32,
    hd_art_on: bool,
) {
    let on = twins_on(device, camera_zoom, hd_art_on);
    if let Some(sprites) = sprites {
        sprites.bind_hd_art(device, queue, batch, on);
    }
    if let Some(tiles) = tiles {
        tiles.bind_hd_twin(device, queue, batch, on);
    }
    if let Some(overlays) = overlays {
        overlays.bind_hd_twin(device, queue, batch, on);
    }
}

pub(crate) fn read_at_once() -> bool {
    super::hd_switch::capture_zoom().is_some()
}

pub(crate) fn create_twin_texture(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: TWIN_LEVELS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

pub(crate) fn write_twin(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    origin: [u32; 2],
    size: [u32; 2],
    texels: &[u8],
) {
    let [width, height] = size;
    if width == 0 || height == 0 || texels.len() != (width * height * 4) as usize {
        return;
    }
    super::atlas_growth::write_texels(queue, texture, origin, size, 4, texels);
    let half = half_level(texels, size);
    let [w, h] = [width / 2, height / 2];
    if w == 0 || h == 0 {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 1,
            origin: wgpu::Origin3d {
                x: origin[0] / 2,
                y: origin[1] / 2,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        &half,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}

fn half_level(texels: &[u8], [width, height]: [u32; 2]) -> Vec<u8> {
    let [w, h] = [(width / 2) as usize, (height / 2) as usize];
    let row = width as usize * 4;
    let mut half = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let at = 2 * y * row + 2 * x * 4;
            for c in 0..4 {
                let sum = u32::from(texels[at + c])
                    + u32::from(texels[at + 4 + c])
                    + u32::from(texels[at + row + c])
                    + u32::from(texels[at + row + 4 + c]);
                half.push(((sum + 2) / 4) as u8);
            }
        }
    }
    half
}

pub(crate) fn compose_shp_twin(
    indices: &[u8],
    [width, height]: [u32; 2],
    art: &[u8],
    reference: &[u8],
) -> Vec<u8> {
    let (w2, h2) = (2 * width as usize, 2 * height as usize);
    let mut texels = vec![0u8; w2 * h2 * 4];
    if indices.len() != width as usize * height as usize
        || art.len() != w2 * h2 * 4
        || reference.len() < 1024
    {
        return texels;
    }
    for y in 0..h2 {
        for x in 0..w2 {
            let index = usize::from(indices[(y / 2) * width as usize + x / 2]);
            if index == 0 {
                continue;
            }
            let at = (y * w2 + x) * 4;
            let base = &reference[index * 4..index * 4 + 3];
            let covered = art[at + 3] >= 128;
            let hd = debug_tint([art[at], art[at + 1], art[at + 2]], SHP_DEBUG);
            let stored = if (16..32).contains(&index) {
                let ratio = if covered {
                    let peak = f32::from(hd[0].max(hd[1]).max(hd[2]));
                    let reference_peak = f32::from(base[0].max(base[1]).max(base[2]));
                    (peak / reference_peak.max(5.1)).clamp(0.0, 2.5)
                } else {
                    1.0
                };
                [(ratio / 2.5 * 255.0).round() as u8; 3]
            } else if covered {
                std::array::from_fn(|c| {
                    let difference = i32::from(hd[c]) - i32::from(base[c]);
                    (128 + difference.div_euclid(2) + difference.rem_euclid(2)).clamp(0, 255) as u8
                })
            } else {
                [128; 3]
            };
            texels[at..at + 3].copy_from_slice(&stored);
            texels[at + 3] = 255;
        }
    }
    texels
}

pub(crate) fn compose_rgba_twin(
    native: &[u8],
    [width, height]: [u32; 2],
    art: Option<&[u8]>,
    debug: [u8; 3],
) -> Vec<u8> {
    let (w2, h2) = (2 * width as usize, 2 * height as usize);
    let mut texels = vec![0u8; w2 * h2 * 4];
    if native.len() != width as usize * height as usize * 4 {
        return texels;
    }
    let art = art.filter(|art| art.len() == w2 * h2 * 4);
    for y in 0..h2 {
        for x in 0..w2 {
            let from = ((y / 2) * width as usize + x / 2) * 4;
            let alpha = native[from + 3];
            if alpha == 0 {
                continue;
            }
            let at = (y * w2 + x) * 4;
            let rgb = match art {
                Some(art) if art[at + 3] >= 128 => {
                    debug_tint([art[at], art[at + 1], art[at + 2]], debug)
                }
                _ => [native[from], native[from + 1], native[from + 2]],
            };
            for c in 0..3 {
                texels[at + c] = ((u32::from(rgb[c]) * u32::from(alpha) + 127) / 255) as u8;
            }
            texels[at + 3] = alpha;
        }
    }
    texels
}

#[derive(Default)]
pub(crate) struct TwinSwap {
    low: Option<wgpu::BindGroup>,
}

impl TwinSwap {

    pub(crate) fn set(
        &mut self,
        slot: &mut wgpu::BindGroup,
        hd: Option<&wgpu::BindGroup>,
        on: bool,
    ) {
        match hd.filter(|_| on) {
            Some(hd) => {
                let low = std::mem::replace(slot, hd.clone());
                self.low.get_or_insert(low);
            }
            None => {
                if let Some(low) = self.low.take() {
                    *slot = low;
                }
            }
        }
    }
}

struct ShpHdPage {
    atlas_page: usize,
    indices: wgpu::TextureView,
    twin: wgpu::TextureView,
}

pub(crate) struct ShpHd {
    dir: PathBuf,
    dump: Option<PathBuf>,
    reference: Vec<u8>,

    side: u32,
    pages: Vec<ShpHdPage>,

    shelf: [u32; 3],

    frames: HashMap<u64, Option<(usize, [u32; 2])>>,

    entries: HashMap<ShpSpriteKey, ShpSpriteEntry>,

    checked: HashSet<ShpSpriteKey>,

    demand: std::sync::Mutex<HashSet<ShpSpriteKey>>,

    waiting: HashMap<u64, ([u32; 2], Vec<u8>)>,

    loader: Option<HdLoader>,
    active: bool,

    full: bool,
}

impl ShpHd {

    pub(crate) fn open(device: &wgpu::Device) -> Option<Self> {
        let dir = pack_dir()?;
        let reference = load_reference_palette(&dir)?;
        log::info!("HD art pack: {}", dir.display());
        Some(Self {
            dir,
            dump: std::env::var("JIMAO_HD_DUMP").ok().map(PathBuf::from),
            reference,
            side: SHP_PAGE.min(device.limits().max_texture_dimension_2d / 2),
            pages: Vec::new(),
            shelf: [0, 0, 0],
            frames: HashMap::new(),
            entries: HashMap::new(),
            checked: HashSet::new(),
            demand: std::sync::Mutex::new(HashSet::new()),
            waiting: HashMap::new(),
            loader: None,
            active: false,
            full: false,
        })
    }

    pub(crate) fn set_active(&mut self, on: bool) {
        self.active = on;
    }

    pub(crate) fn entry(&self, key: &ShpSpriteKey) -> Option<&ShpSpriteEntry> {
        if !self.active {
            return None;
        }
        if let Some(entry) = self.entries.get(key) {
            return Some(entry);
        }
        if !self.checked.contains(key) {
            self.demand
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key.clone());
        }
        None
    }

    pub(crate) fn is_page(&self, page: usize) -> bool {
        self.pages.iter().any(|hd| hd.atlas_page == page)
    }

    pub(crate) fn rebind(
        &self,
        device: &wgpu::Device,
        batch: &BatchRenderer,
        pages: &mut [SpriteAtlasPage],
        palette_rows: &wgpu::TextureView,
    ) {
        for hd in &self.pages {
            if let Some(page) = pages.get_mut(hd.atlas_page) {
                page.texture.bind_group =
                    batch.create_shp_hd_binding(device, palette_rows, &hd.indices, &hd.twin);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn load(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<SpriteAtlasPage>,
        palette_rows: &wgpu::TextureView,
        lookup: impl Fn(&ShpSpriteKey) -> Option<(ShpSpriteEntry, Vec<u8>)>,
    ) {
        let mut uploaded = 0;
        while uploaded < UPLOAD_BYTES_PER_FRAME {
            let Some(loaded) = self.loader.as_mut().and_then(HdLoader::take) else {
                break;
            };
            uploaded += self.finish(
                device,
                queue,
                batch,
                pages,
                palette_rows,
                loaded.key,
                loaded.rgba,
            );
        }
        let demand = std::mem::take(
            &mut *self
                .demand
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let at_once = read_at_once();
        let keys = if at_once { usize::MAX } else { KEYS_PER_FRAME };
        for key in demand.into_iter().take(keys) {
            if self.checked.contains(&key) {
                continue;
            }
            let Some((entry, indices)) = lookup(&key) else {
                self.checked.insert(key);
                continue;
            };
            let size = entry.pixel_size.map(|side| side as u32);
            if !super::sprite_atlas::source_palette_indexed(entry.source_palette)
                || size.contains(&0)
                || indices.len() != (size[0] * size[1]) as usize
            {
                self.checked.insert(key);
                continue;
            }
            let hash = frame_hash(size[0], size[1], &indices);
            if !self.frames.contains_key(&hash) {
                if self.waiting.contains_key(&hash) {

                    continue;
                }
                if size[0] >= self.side || size[1] >= self.side {
                    self.frames.insert(hash, None);
                } else {
                    let path = self.dir.join(format!("{hash:016x}.png"));
                    let art_size = size.map(|side| side * 2);
                    if at_once {
                        let art = super::hd_loader::read_picture(&path, art_size);
                        self.waiting.insert(hash, (size, indices));
                        self.finish(device, queue, batch, pages, palette_rows, hash, art);
                    } else {
                        let loader = self
                            .loader
                            .get_or_insert_with(|| HdLoader::new("HD art reader"));
                        if loader.in_flight() < MAX_IN_FLIGHT {
                            loader.request(hash, path, art_size);
                            self.waiting.insert(hash, (size, indices));
                        }
                        continue;
                    }
                }
            }
            if let Some(Some((page, origin))) = self.frames.get(&hash).copied()
                && let Some(hd) = self.pages.get(page)
                && let Ok(page_byte) = u8::try_from(hd.atlas_page)
            {
                let side = self.side as f32;
                self.entries.insert(
                    key.clone(),
                    ShpSpriteEntry {
                        uv_origin: origin.map(|v| v as f32 / side),
                        uv_size: size.map(|v| v as f32 / side),
                        page: page_byte,
                        ..entry
                    },
                );
            }
            self.checked.insert(key);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<SpriteAtlasPage>,
        palette_rows: &wgpu::TextureView,
        hash: u64,
        art: Option<Vec<u8>>,
    ) -> usize {
        let Some(([width, height], indices)) = self.waiting.remove(&hash) else {
            return 0;
        };
        let Some(art) = art else {
            if let Some(dump) = &self.dump {
                let mut bytes = Vec::with_capacity(4 + indices.len());
                bytes.extend_from_slice(&(width as u16).to_le_bytes());
                bytes.extend_from_slice(&(height as u16).to_le_bytes());
                bytes.extend_from_slice(&indices);
                let _ = std::fs::create_dir_all(dump);
                let _ = std::fs::write(dump.join(format!("{hash:016x}.idx")), bytes);
            }
            self.frames.insert(hash, None);
            return 0;
        };
        let place = self.place(device, batch, pages, palette_rows, width, height);
        if let Some((page, origin)) = place {
            let hd = &self.pages[page];
            super::atlas_growth::write_texels(
                queue,
                hd.indices.texture(),
                origin,
                [width, height],
                1,
                &indices,
            );
            let texels = compose_shp_twin(&indices, [width, height], &art, &self.reference);
            write_twin(
                queue,
                hd.twin.texture(),
                origin.map(|v| v * 2),
                [width * 2, height * 2],
                &texels,
            );
        }
        self.frames.insert(hash, place);
        art.len()
    }

    fn place(
        &mut self,
        device: &wgpu::Device,
        batch: &BatchRenderer,
        pages: &mut Vec<SpriteAtlasPage>,
        palette_rows: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> Option<(usize, [u32; 2])> {
        if !self.pages.is_empty() && !self.full {
            let [x, y, row] = &mut self.shelf;
            if *x + width > self.side {
                *y += *row + 1;
                *x = 0;
                *row = 0;
            }
            if *y + height <= self.side {
                let origin = [*x, *y];
                *x += width + 1;
                *row = (*row).max(height);
                return Some((self.pages.len() - 1, origin));
            }
        }
        if self.full {
            return None;
        }
        if self.pages.len() >= MAX_SHP_PAGES || u8::try_from(pages.len()).is_err() {
            log::info!("HD art: no HD page left; further frames stay 1x");
            self.full = true;
            return None;
        }
        let indices = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("HD art 1x indices"),
                size: wgpu::Extent3d {
                    width: self.side,
                    height: self.side,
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
        let twin = create_twin_texture(device, "HD art twin", [self.side * 2; 2])
            .create_view(&Default::default());
        let atlas_page = pages.len();
        pages.push(SpriteAtlasPage {
            texture: BatchTexture {
                bind_group: batch.create_shp_hd_binding(device, palette_rows, &indices, &twin),
                view: indices.clone(),
                source_indices: indices.clone(),
                width: self.side,
                height: self.side,
            },
        });
        log::info!(
            "HD art page {} (sprite atlas page {atlas_page}, {}x{})",
            self.pages.len(),
            self.side,
            self.side
        );
        self.pages.push(ShpHdPage {
            atlas_page,
            indices,
            twin,
        });
        self.shelf = [width + 1, 0, height];
        Some((self.pages.len() - 1, [0, 0]))
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn shp_twin_without_art_differences_reads_the_1x_colour() {
        let mut reference = vec![0u8; 1024];
        reference[5 * 4..5 * 4 + 4].copy_from_slice(&[40, 80, 120, 255]);
        reference[20 * 4..20 * 4 + 4].copy_from_slice(&[200, 0, 0, 255]);
        let mut art = vec![0u8; 4 * 2 * 4];

        for at in [0, 1, 4, 5] {
            art[at * 4..at * 4 + 4].copy_from_slice(&[40, 80, 120, 255]);
        }
        for at in [2, 3, 6, 7] {
            art[at * 4..at * 4 + 4].copy_from_slice(&[100, 0, 0, 255]);
        }
        let twin = compose_shp_twin(&[5, 20], [2, 1], &art, &reference);
        assert_eq!(&twin[..4], &[128, 128, 128, 255]);
        assert_eq!(&twin[2 * 4..3 * 4], &[51, 51, 51, 255]);
        assert_eq!(
            &compose_shp_twin(&[0, 5], [2, 1], &art, &reference)[..4],
            &[0; 4]
        );
        assert_eq!(
            half_level(&twin, [4, 2]),
            vec![128, 128, 128, 255, 51, 51, 51, 255]
        );
    }

    #[test]
    fn frame_hash_covers_size_and_indices() {

        assert_eq!(frame_hash(2, 1, &[5, 6]), 0xf10c_ed57_af42_a1d5);
        assert_ne!(frame_hash(2, 1, &[5, 6]), frame_hash(1, 2, &[5, 6]));
        assert_ne!(frame_hash(2, 1, &[5, 6]), frame_hash(2, 1, &[6, 5]));
    }

    #[test]
    fn the_selected_mods_pack_is_the_pack() {
        if std::env::var_os("JIMAO_HD_ART_PACK").is_some() {
            return;
        }
        let root = std::env::temp_dir().join(format!("jim-hd-pack-{}", std::process::id()));
        let with_pack = root.join("Mods").join("HD Pack");
        std::fs::create_dir_all(with_pack.join("hd_art").join("pack")).unwrap();
        let without = root.join("Mods").join("Gameplay");
        std::fs::create_dir_all(&without).unwrap();

        crate::map::source::set_mod_dir(Some(with_pack.clone()));
        refresh_pack_available();
        assert!(pack_available());
        assert_eq!(pack_dir(), Some(with_pack.join("hd_art").join("pack")));
        assert_eq!(
            pack_subdir("terrain"),
            Some(with_pack.join("hd_art").join("pack").join("terrain"))
        );
        crate::map::source::set_mod_dir(Some(without));
        refresh_pack_available();
        assert!(!pack_available());
        assert_eq!(pack_dir(), None);
        crate::map::source::set_mod_dir(None);
        refresh_pack_available();
        assert!(!pack_available());
        assert_eq!(pack_dir(), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
