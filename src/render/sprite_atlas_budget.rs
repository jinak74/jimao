#![cfg_attr(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    allow(dead_code)
)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{PictureFramePlace, ShpSpriteEntry, ShpSpriteKey};
use crate::render::picture_atlas::{PAGE_GAP, PictureFile, PictureFrameId, ZOOM_OUT_LEVELS};
use crate::render::picture_stream::{Shelf, tile_extent};

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
use {
    super::SpriteAtlasPage,
    crate::render::batch::{BatchRenderer, BatchTexture},
    crate::render::picture_atlas::{PageSprite, PictureBytes, PicturePage},
    crate::render::picture_zoom::PictureHdPage,
    crate::util::time::Instant,
    std::collections::HashSet,
    std::time::Duration,
};

const SMALL_BUDGET_MB: u64 = 160;

const MOBILE_BUDGET_MB: u64 = 320;

const LARGE_BUDGET_MB: u64 = 512;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const PAGE_SIDE: u32 = crate::render::picture_atlas::BROWSER_PAGE_SIDE;

const LEVELS: u32 = 1 + ZOOM_OUT_LEVELS;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const UPLOAD_BYTES_PER_FRAME: u64 = 8 << 20;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const SERVICE_TIME: Duration = Duration::from_millis(4);

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const SUMMARY_FRAMES: u64 = 600;

const READ_AHEAD_FRAMES: usize = 8;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(super) fn budget_bytes() -> u64 {
    let get = |target: &wasm_bindgen::JsValue, name: &str| {
        js_sys::Reflect::get(target, &wasm_bindgen::JsValue::from_str(name)).ok()
    };
    let global = js_sys::global();
    let from_query = || -> Option<u64> {
        let location = get(global.as_ref(), "location")?;
        let search = get(&location, "search")?.as_string()?;
        search
            .trim_start_matches('?')
            .split('&')
            .find_map(|pair| pair.strip_prefix("picture_budget_mb=")?.parse().ok())
    };
    let (megabytes, why) = match from_query() {
        Some(megabytes) => (megabytes, "picture_budget_mb= sets it".to_owned()),
        None => {

            let navigator = get(global.as_ref(), "navigator");
            let read = |name: &str| navigator.as_ref().and_then(|it| get(it, name));
            let agent = read("userAgent")
                .and_then(|it| it.as_string())
                .unwrap_or_default();
            let touch_points = read("maxTouchPoints")
                .and_then(|it| it.as_f64())
                .unwrap_or(0.0);
            let memory = read("deviceMemory").and_then(|it| it.as_f64());
            let (ios, mobile) = device_kind(&agent, touch_points);
            let (megabytes, why) = device_budget_mb(ios, mobile, memory);
            let memory = memory.map_or("not reported".to_owned(), |gib| format!("{gib} GiB"));
            (
                megabytes,
                format!("{why}; deviceMemory {memory}; picture_budget_mb= overrides it"),
            )
        }
    };
    log::info!(
        "Picture budget: {megabytes} MiB of picture pages {PAGE_SIDE}x{PAGE_SIDE} texels ({why})"
    );
    megabytes << 20
}

fn device_kind(agent: &str, touch_points: f64) -> (bool, bool) {
    let ios = ["iPhone", "iPad", "iPod"]
        .iter()
        .any(|name| agent.contains(name))
        || (agent.contains("Macintosh") && touch_points > 1.0);
    let mobile = ios || agent.contains("Android") || agent.contains("Mobi");
    (ios, mobile)
}

fn device_budget_mb(ios: bool, mobile: bool, memory: Option<f64>) -> (u64, &'static str) {
    if ios {
        (SMALL_BUDGET_MB, "an iPhone or iPad")
    } else if memory.is_some_and(|gib| gib >= 8.0) {
        (LARGE_BUDGET_MB, "8 GiB or more of memory")
    } else if !mobile {
        (LARGE_BUDGET_MB, "a desktop browser")
    } else if memory.is_some_and(|gib| gib <= 4.0) {
        (SMALL_BUDGET_MB, "a phone or tablet with 4 GiB or less of memory")
    } else {
        (MOBILE_BUDGET_MB, "a phone or tablet")
    }
}

fn page_bytes(side: u32, house: bool) -> u64 {
    let side = u64::from(side);
    let texels: u64 = (0..LEVELS).map(|level| (side >> level).max(1).pow(2)).sum();
    texels * if house { 6 } else { 4 } + side * side
}

fn tile_bytes([width, height]: [u32; 2], house: bool) -> u64 {
    let (width, height) = (u64::from(width), u64::from(height));
    let texels: u64 = (0..LEVELS)
        .map(|level| (width >> level).max(1) * (height >> level).max(1))
        .sum();
    texels * if house { 6 } else { 4 } + width * height
}

struct PoolPage {
    house: bool,
    shelf: Shelf,

    slots: Vec<u32>,

    used: AtomicU64,

    atlas_page: Option<usize>,
}

impl PoolPage {
    fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Placement {

    place: Option<(usize, [u32; 2])>,

    created: bool,

    evicted: Vec<u32>,

    emptied: usize,

    removed: Vec<usize>,
}

struct Pool {

    pages: Vec<Option<PoolPage>>,
    budget: u64,

    side: u32,

    free_atlas: Vec<usize>,
}

impl Pool {
    fn new(budget: u64, side: u32) -> Self {
        Self {
            pages: Vec::new(),
            budget,
            side,
            free_atlas: Vec::new(),
        }
    }

    fn fits(&self, extent: [u32; 2]) -> bool {
        extent.iter().all(|&side| side <= self.side)
    }

    fn live(&self) -> impl Iterator<Item = &PoolPage> {
        self.pages.iter().flatten()
    }

    fn bytes(&self) -> u64 {
        self.live()
            .map(|page| page_bytes(self.side, page.house))
            .sum()
    }

    fn has_room(
        &self,
        house: bool,
        extent: [u32; 2],
        frame: u64,
        can_grow: bool,
        evict: bool,
    ) -> bool {
        self.fits(extent)
            && (self
                .live()
                .any(|page| page.house == house && page.shelf.clone().alloc(extent).is_some())
                || (self.bytes() + page_bytes(self.side, house) <= self.budget
                    && (can_grow || !self.free_atlas.is_empty()))
                || (evict && self.live().any(|page| page.used() + 2 <= frame)))
    }

    fn place(
        &mut self,
        house: bool,
        extent: [u32; 2],
        frame: u64,
        can_grow: bool,
        evict: bool,
    ) -> Placement {
        let mut placement = Placement::default();
        if !self.fits(extent) {
            return placement;
        }
        for (index, page) in self.pages.iter_mut().enumerate() {
            if let Some(page) = page
                && page.house == house
                && let Some(at) = page.shelf.alloc(extent)
            {
                page.used.store(frame, Ordering::Relaxed);
                placement.place = Some((index, at));
                return placement;
            }
        }
        let new_bytes = page_bytes(self.side, house);
        loop {
            if self.bytes() + new_bytes <= self.budget && (can_grow || !self.free_atlas.is_empty())
            {
                let mut page = PoolPage {
                    house,
                    shelf: Shelf::new(self.side),
                    slots: Vec::new(),
                    used: AtomicU64::new(frame),
                    atlas_page: self.free_atlas.pop(),
                };

                let at = page.shelf.alloc(extent).unwrap_or([0, 0]);
                let index = match self.pages.iter().position(Option::is_none) {
                    Some(index) => {
                        self.pages[index] = Some(page);
                        index
                    }
                    None => {
                        self.pages.push(Some(page));
                        self.pages.len() - 1
                    }
                };
                placement.place = Some((index, at));
                placement.created = true;
                return placement;
            }
            if !evict {
                return placement;
            }
            let Some(victim) = self
                .pages
                .iter()
                .enumerate()
                .filter_map(|(index, page)| Some((index, page.as_ref()?.used())))
                .filter(|&(_, used)| used + 2 <= frame)
                .min_by_key(|&(_, used)| used)
                .map(|(index, _)| index)
            else {
                return placement;
            };
            placement.emptied += 1;
            let side = self.side;
            let Some(page) = self.pages[victim].as_mut() else {
                return placement;
            };
            placement.evicted.append(&mut page.slots);
            if page.house == house {
                page.shelf = Shelf::new(side);
                page.used.store(frame, Ordering::Relaxed);
                let at = page.shelf.alloc(extent).unwrap_or([0, 0]);
                placement.place = Some((victim, at));
                return placement;
            }
            if let Some(atlas_page) = self.pages[victim].take().and_then(|page| page.atlas_page) {
                self.free_atlas.push(atlas_page);
                placement.removed.push(atlas_page);
            }
        }
    }
}

struct Slot {
    id: PictureFrameId,

    origin: [u32; 2],
    size: [u32; 2],

    keys: Vec<ShpSpriteKey>,

    wanted: AtomicBool,

    page: Option<usize>,

    failed: bool,

    house: bool,
}

#[derive(Default)]
struct Stats {

    misses: u64,
    drawn_in: u64,

    read_ahead: u64,
    reads: u64,
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    read_time: Duration,
    emptied: u64,
    evicted: u64,
    waited: u64,

    no_room: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Resident {
    page: u8,
    uv_origin: [f32; 2],
    uv_size: [f32; 2],
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(super) struct AtlasParts<'a> {
    pub pages: &'a mut Vec<SpriteAtlasPage>,
    pub picture_pages: &'a mut HashSet<usize>,
    pub entries: &'a mut HashMap<ShpSpriteKey, ShpSpriteEntry>,
    pub frames: &'a mut HashMap<PictureFrameId, Option<PictureFramePlace>>,
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(super) struct Gpu<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub batch: &'a BatchRenderer,
}

pub(super) struct PictureBudget {
    pool: Pool,
    slots: Vec<Slot>,
    slot_index: HashMap<PictureFrameId, u32>,

    file_slots: HashMap<PictureFile, Vec<u32>>,
    keys: HashMap<ShpSpriteKey, u32>,

    type_slots: HashMap<smol_str::SmolStr, Vec<u32>>,

    atlas_pool: Vec<Option<usize>>,

    demand: Mutex<Vec<u32>>,

    blank: Option<u8>,

    frame: u64,
    stats: Stats,

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    sources: HashMap<PictureFile, (PictureBytes, Option<[u32; 2]>)>,

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    gpu: Vec<Option<PictureHdPage>>,
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    blank_texture: Option<BatchTexture>,

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    told_failed: HashSet<String>,
}

impl PictureBudget {

    pub(super) fn new(budget: u64, side: u32) -> Self {
        Self {
            pool: Pool::new(budget, side),
            slots: Vec::new(),
            slot_index: HashMap::new(),
            file_slots: HashMap::new(),
            keys: HashMap::new(),
            type_slots: HashMap::new(),
            atlas_pool: Vec::new(),
            demand: Mutex::new(Vec::new()),
            blank: None,
            frame: 0,
            stats: Stats::default(),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            sources: HashMap::new(),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            gpu: Vec::new(),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            blank_texture: None,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            told_failed: HashSet::new(),
        }
    }

    pub(super) fn blank(&self) -> Option<u8> {
        self.blank
    }

    fn add_slot(
        &mut self,
        id: &PictureFrameId,
        origin: [u32; 2],
        size: [u32; 2],
        house: bool,
    ) -> u32 {
        if let Some(&slot) = self.slot_index.get(id) {
            return slot;
        }
        let slot = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
        self.slot_index.insert(id.clone(), slot);
        self.file_slots
            .entry((id.file.clone(), id.size))
            .or_default()
            .push(slot);
        self.slots.push(Slot {
            id: id.clone(),
            origin,
            size,
            keys: Vec::new(),
            wanted: AtomicBool::new(false),
            page: None,
            failed: false,
            house,
        });
        slot
    }

    pub(super) fn add_key(&mut self, key: &ShpSpriteKey, frame: &PictureFrameId) {
        let Some(&slot) = self.slot_index.get(frame) else {
            return;
        };
        use std::collections::hash_map::Entry;
        let Entry::Vacant(map_slot) = self.keys.entry(key.clone()) else {
            return;
        };
        let keys = &mut self.slots[slot as usize].keys;

        if !keys.iter().any(|other| other.type_id == key.type_id) {
            self.type_slots
                .entry(key.type_id.clone())
                .or_default()
                .push(slot);
        }
        keys.push(key.clone());
        map_slot.insert(slot);
    }

    pub(super) fn drawn(&self, key: &ShpSpriteKey, entry: &ShpSpriteEntry) {
        if self.blank == Some(entry.page) {
            if let Some(&slot) = self.keys.get(key) {
                self.ask(slot);
            }
            return;
        }
        if let Some(Some(page)) = self.atlas_pool.get(usize::from(entry.page))
            && let Some(Some(page)) = self.pool.pages.get(*page)
        {
            page.used.store(self.frame, Ordering::Relaxed);
        }
    }

    pub(super) fn want(&self, key: &ShpSpriteKey) {
        if let Some(&slot) = self.keys.get(key) {
            self.ask(slot);
        }
    }

    pub(super) fn warm_type(&self, type_id: &str) {
        let Some(slots) = self.type_slots.get(type_id) else {
            return;
        };
        for &slot in slots {
            match self.slots[slot as usize].page {
                Some(page) => {
                    if let Some(Some(page)) = self.pool.pages.get(page) {
                        page.used.store(self.frame, Ordering::Relaxed);
                    }
                }
                None => self.ask(slot),
            }
        }
    }

    fn ask(&self, slot: u32) {
        let it = &self.slots[slot as usize];
        if it.page.is_none() && !it.failed && !it.wanted.swap(true, Ordering::Relaxed) {
            self.demand
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(slot);
        }
    }

    fn has_room(&self, slot: u32, can_grow: bool, evict: bool) -> bool {
        let it = &self.slots[slot as usize];
        self.pool
            .has_room(it.house, tile_extent(it.size), self.frame, can_grow, evict)
    }

    fn read_list(
        &self,
        file: &PictureFile,
        demanded: &[u32],
        room_bytes: u64,
        can_grow: bool,
    ) -> Vec<(u32, bool)> {
        let estimate = |slot: u32| {
            let it = &self.slots[slot as usize];
            tile_bytes(tile_extent(it.size), it.house)
        };
        let frame_of = |slot: u32| self.slots[slot as usize].id.frame;
        let mut list: Vec<(u32, bool)> = demanded.iter().map(|&slot| (slot, true)).collect();
        let mut left = room_bytes.saturating_sub(demanded.iter().map(|&slot| estimate(slot)).sum());
        let last = demanded.iter().map(|&slot| frame_of(slot)).max();
        if let (Some(last), Some(all)) = (last, self.file_slots.get(file)) {
            let mut asked = demanded.to_vec();
            asked.sort_unstable();
            let mut extras: Vec<u32> = all
                .iter()
                .copied()
                .filter(|&slot| {
                    let it = &self.slots[slot as usize];
                    it.page.is_none()
                        && !it.failed
                        && it.id.frame <= last + READ_AHEAD_FRAMES
                        && asked.binary_search(&slot).is_err()
                })
                .collect();
            extras.sort_by_key(|&slot| {
                let frame = frame_of(slot);
                (frame <= last, frame.abs_diff(last))
            });
            for slot in extras {
                let bytes = estimate(slot);
                if bytes > left || !self.has_room(slot, can_grow, false) {
                    continue;
                }
                left -= bytes;
                list.push((slot, false));
            }
        }
        list.sort_by_key(|&(slot, _)| {
            let id = &self.slots[slot as usize].id;
            (id.frame, id.deferred)
        });
        list
    }

    fn take_demand(&mut self) -> Vec<u32> {
        let demand =
            std::mem::take(&mut *self.demand.lock().unwrap_or_else(PoisonError::into_inner));
        for &slot in &demand {
            self.slots[slot as usize]
                .wanted
                .store(false, Ordering::Relaxed);
        }
        demand
    }

    fn evict(
        &mut self,
        slots: &[u32],
        entries: &mut HashMap<ShpSpriteKey, ShpSpriteEntry>,
        frames: &mut HashMap<PictureFrameId, Option<PictureFramePlace>>,
    ) {
        let Some(blank) = self.blank else {
            return;
        };
        self.stats.evicted += slots.len() as u64;
        for &slot in slots {
            let it = &mut self.slots[slot as usize];
            it.page = None;
            if let Some(Some(place)) = frames.get_mut(&it.id) {
                place.page = blank;
            }
            for key in &it.keys {
                if let Some(entry) = entries.get_mut(key) {
                    entry.page = blank;
                }
            }
        }
    }

    fn set_resident(
        &mut self,
        slot: u32,
        page: usize,
        at: [u32; 2],
        entries: &mut HashMap<ShpSpriteKey, ShpSpriteEntry>,
        frames: &mut HashMap<PictureFrameId, Option<PictureFramePlace>>,
    ) -> Option<Resident> {
        let side = self.pool.side as f32;
        let pool_page = self.pool.pages.get_mut(page)?.as_mut()?;
        let atlas_page = u8::try_from(pool_page.atlas_page?).ok()?;
        pool_page.slots.push(slot);
        let it = &mut self.slots[slot as usize];
        it.page = Some(page);
        let resident = Resident {
            page: atlas_page,
            uv_origin: at.map(|corner| (corner + PAGE_GAP) as f32 / side),
            uv_size: it.size.map(|length| length as f32 / side),
        };
        if let Some(Some(place)) = frames.get_mut(&it.id) {
            place.page = resident.page;
            place.uv_origin = resident.uv_origin;
            place.uv_size = resident.uv_size;
        }
        for key in &it.keys {
            if let Some(entry) = entries.get_mut(key) {
                entry.page = resident.page;
                entry.uv_origin = resident.uv_origin;
                entry.uv_size = resident.uv_size;
            }
        }
        Some(resident)
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
impl PictureBudget {

    pub(super) fn add_source(
        &mut self,
        file: PictureFile,
        bytes: PictureBytes,
        canvas: Option<[u32; 2]>,
    ) {
        self.sources.entry(file).or_insert((bytes, canvas));
    }

    pub(super) fn add_frame(
        &mut self,
        gpu: &Gpu<'_>,
        atlas: &mut AtlasParts<'_>,
        id: &PictureFrameId,
        canvas: [u32; 2],
        sprite: &PageSprite,
    ) -> Option<PictureFramePlace> {
        if !self.pool.fits(tile_extent(sprite.size)) {
            let side = self.pool.side - 2 * PAGE_GAP;
            log::warn!(
                "[{}] frame {} is {}x{}, larger than a {side} page",
                id.file,
                id.frame,
                sprite.size[0],
                sprite.size[1]
            );
            crate::rules::art_problems::report(
                &id.file,
                "Picture=",
                &format!("a frame is larger than a {side}x{side} page"),
                "such frames draw nothing",
            );
            return None;
        }
        let blank = self.ensure_blank(gpu, atlas)?;
        let slot = self.add_slot(id, sprite.origin, sprite.size, sprite.house.is_some());
        let mut place = PictureFramePlace {
            page: blank,
            uv_origin: [0.0; 2],
            uv_size: [0.0; 2],
            canvas,
            origin: sprite.origin,
            size: sprite.size,
        };
        if let Some((_, resident)) = self.upload(gpu, atlas, slot, sprite, true) {
            place.page = resident.page;
            place.uv_origin = resident.uv_origin;
            place.uv_size = resident.uv_size;
        }
        Some(place)
    }

    pub(super) fn frame(&mut self, gpu: &Gpu<'_>, atlas: &mut AtlasParts<'_>) {
        self.frame += 1;
        let demand = self.take_demand();
        self.stats.misses += demand.len() as u64;
        let mut files: Vec<(PictureFile, Vec<u32>)> = Vec::new();
        let mut file_index: HashMap<PictureFile, usize> = HashMap::with_capacity(demand.len());
        for slot in demand {
            let it = &self.slots[slot as usize];
            if it.page.is_some() || it.failed {
                continue;
            }
            let file = (it.id.file.clone(), it.id.size);
            let at = *file_index.entry(file.clone()).or_insert_with(|| {
                files.push((file, Vec::new()));
                files.len() - 1
            });
            files[at].1.push(slot);
        }
        let started = Instant::now();
        let mut bytes = 0;
        for (file, demanded) in files {
            if bytes >= UPLOAD_BYTES_PER_FRAME || started.elapsed() >= SERVICE_TIME {

                self.stats.waited += demanded.len() as u64;
                continue;
            }
            let can_grow = u8::try_from(atlas.pages.len()).is_ok();
            let (demanded, no_room): (Vec<u32>, Vec<u32>) = demanded
                .into_iter()
                .partition(|&slot| self.has_room(slot, can_grow, true));
            self.stats.no_room += no_room.len() as u64;
            if demanded.is_empty() {
                continue;
            }
            let slots = self.read_list(
                &file,
                &demanded,
                UPLOAD_BYTES_PER_FRAME.saturating_sub(bytes),
                can_grow,
            );
            let wanted: Vec<(usize, bool)> = slots
                .iter()
                .map(|&(slot, _)| {
                    let id = &self.slots[slot as usize].id;
                    (id.frame, id.deferred)
                })
                .collect();
            let read = Instant::now();
            let sprites = match self.sources.get(&file) {
                Some((picture, canvas)) => {
                    crate::render::picture_atlas::redraw_page_sprites(picture, *canvas, &wanted)
                        .map_err(|error| error.to_string())
                }
                None => Err("its file was not kept".to_owned()),
            };
            self.stats.reads += 1;
            self.stats.read_time += read.elapsed();
            let sprites = match sprites {
                Ok(sprites) => sprites,
                Err(error) => {
                    for &(slot, _) in &slots {
                        self.slots[slot as usize].failed = true;
                    }
                    if self.told_failed.insert(file.0.clone()) {
                        log::warn!("Picture budget: {} cannot be drawn again: {error}", file.0);
                    }
                    continue;
                }
            };
            for ((slot, asked), sprite) in slots.into_iter().zip(sprites) {
                let it = &self.slots[slot as usize];
                let Some(sprite) =
                    sprite.filter(|sprite| sprite.origin == it.origin && sprite.size == it.size)
                else {
                    self.slots[slot as usize].failed = true;
                    if self.told_failed.insert(file.0.clone()) {
                        log::warn!(
                            "Picture budget: a frame of {} draws differently again; it draws \
                             nothing",
                            file.0
                        );
                    }
                    continue;
                };

                match self.upload(gpu, atlas, slot, &sprite, asked) {
                    Some((tile, _)) => {
                        bytes += tile;
                        if asked {
                            self.stats.drawn_in += 1;
                        } else {
                            self.stats.read_ahead += 1;
                        }
                    }
                    None if asked => self.stats.no_room += 1,
                    None => {}
                }
            }
        }
        self.summary();
    }

    fn ensure_blank(&mut self, gpu: &Gpu<'_>, atlas: &mut AtlasParts<'_>) -> Option<u8> {
        if let Some(blank) = self.blank {
            return Some(blank);
        }
        let index = atlas.pages.len();
        let Ok(byte) = u8::try_from(index) else {
            log::warn!("Sprite atlas: no page left for the picture budget's blank page");
            return None;
        };

        let texture =
            PictureHdPage::empty_with(gpu.device, 2, 1, false).texture(gpu.device, gpu.batch);
        atlas.pages.push(SpriteAtlasPage {
            texture: texture.clone(),
        });
        atlas.picture_pages.insert(index);
        self.blank_texture = Some(texture);
        self.blank = Some(byte);
        Some(byte)
    }

    fn upload(
        &mut self,
        gpu: &Gpu<'_>,
        atlas: &mut AtlasParts<'_>,
        slot: u32,
        sprite: &PageSprite,
        evict: bool,
    ) -> Option<(u64, Resident)> {
        let blank_texture = self.blank_texture.clone()?;
        let house = sprite.house.is_some();
        let extent = tile_extent(sprite.size);
        let can_grow = u8::try_from(atlas.pages.len()).is_ok();
        let placement = self.pool.place(house, extent, self.frame, can_grow, evict);
        self.stats.emptied += placement.emptied as u64;
        self.evict(&placement.evicted, atlas.entries, atlas.frames);
        for &atlas_page in &placement.removed {
            if let Some(page) = self.atlas_pool.get_mut(atlas_page).and_then(Option::take)
                && let Some(textures) = self.gpu.get_mut(page)
            {
                *textures = None;
            }
            atlas.pages[atlas_page].texture = blank_texture.clone();
        }
        let (page, at) = placement.place?;
        if placement.created {
            let textures = PictureHdPage::empty_with(gpu.device, self.pool.side, LEVELS, house);
            let texture = textures.texture(gpu.device, gpu.batch);
            let pool_page = self.pool.pages[page].as_mut()?;
            let atlas_page = match pool_page.atlas_page {
                Some(atlas_page) => {
                    atlas.pages[atlas_page].texture = texture;
                    atlas_page
                }
                None => {
                    let atlas_page = atlas.pages.len();
                    atlas.pages.push(SpriteAtlasPage { texture });
                    atlas.picture_pages.insert(atlas_page);
                    pool_page.atlas_page = Some(atlas_page);
                    atlas_page
                }
            };
            if self.atlas_pool.len() <= atlas_page {
                self.atlas_pool.resize(atlas_page + 1, None);
            }
            self.atlas_pool[atlas_page] = Some(page);
            if self.gpu.len() <= page {
                self.gpu.resize_with(page + 1, || None);
            }
            self.gpu[page] = Some(textures);
            const MIB: f64 = (1u64 << 20) as f64;
            log::info!(
                "Picture budget page {atlas_page}: {side}x{side} texels{}, {:.1} MiB \
                 ({:.1} of {:.0} MiB)",
                if house { " with a house layer" } else { "" },
                page_bytes(self.pool.side, house) as f64 / MIB,
                self.pool.bytes() as f64 / MIB,
                self.pool.budget as f64 / MIB,
                side = self.pool.side,
            );
        }

        let tile = PicturePage::compose(1, extent, u32::MAX, &[(sprite, [PAGE_GAP; 2])]);
        let (color, levels) = tile.mip_chain();
        let house_layer = tile.house_mip_chain().unwrap_or_default();
        self.gpu.get(page)?.as_ref()?.write(
            gpu.queue,
            at,
            tile.size,
            levels,
            &color,
            &house_layer,
            &tile.indices,
        );
        let bytes = (color.len() + house_layer.len() + tile.indices.len()) as u64;
        let resident = self.set_resident(slot, page, at, atlas.entries, atlas.frames)?;
        Some((bytes, resident))
    }

    pub(super) fn usage(&self) -> String {
        const MIB: f64 = (1u64 << 20) as f64;
        format!(
            "{} picture pages, {:.0} of {:.0} MiB",
            self.pool.live().count(),
            self.pool.bytes() as f64 / MIB,
            self.pool.budget as f64 / MIB
        )
    }

    fn summary(&mut self) {
        if !self.frame.is_multiple_of(SUMMARY_FRAMES) || self.slots.is_empty() {
            return;
        }
        let stats = std::mem::take(&mut self.stats);
        let resident = self.slots.iter().filter(|slot| slot.page.is_some()).count();
        let failed = self.slots.iter().filter(|slot| slot.failed).count();
        let house = self.pool.live().filter(|page| page.house).count();
        log::info!(
            "Picture budget: {} ({house} with a house layer); {resident} of {} frames on them, \
             {failed} cannot be drawn; last {SUMMARY_FRAMES} frames: {} misses, {} frames drawn \
             in and {} read ahead from {} reads ({} ms), {} pages emptied ({} frames off), {} \
             misses waited a frame, {} found no room",
            self.usage(),
            self.slots.len(),
            stats.misses,
            stats.drawn_in,
            stats.read_ahead,
            stats.reads,
            stats.read_time.as_millis(),
            stats.emptied,
            stats.evicted,
            stats.waited,
            stats.no_room,
        );
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[test]
    fn a_pages_bytes_count_each_plane_and_level() {
        let texels = 2048 * 2048 + 1024 * 1024;
        assert_eq!(page_bytes(2048, false), texels * 4 + 2048 * 2048);
        assert_eq!(page_bytes(2048, true), texels * 6 + 2048 * 2048);
        assert_eq!(page_bytes(2048, false) >> 20, 24);
        assert_eq!(page_bytes(2048, true) >> 20, 34);
        assert_eq!(tile_extent([8, 9]), [12, 14]);
    }

    #[test]
    fn a_full_pool_empties_its_least_recently_drawn_page() {

        let (plain, house) = (page_bytes(16, false), page_bytes(16, true));
        let mut pool = Pool::new(2 * house, 16);
        let extent = tile_extent([8, 8]);
        let first = pool.place(false, extent, 1, true, true);
        assert_eq!((first.place, first.created), (Some((0, [0, 0])), true));
        pool.pages[0].as_mut().unwrap().atlas_page = Some(10);
        pool.pages[0].as_mut().unwrap().slots.push(7);
        let second = pool.place(true, extent, 2, true, true);
        assert_eq!((second.place, second.created), (Some((1, [0, 0])), true));
        pool.pages[1].as_mut().unwrap().atlas_page = Some(11);
        pool.pages[1].as_mut().unwrap().slots.push(8);
        assert_eq!(pool.bytes(), plain + house);

        let third = pool.place(false, extent, 3, true, true);
        assert_eq!(third.place, Some((0, [0, 0])));
        assert_eq!(
            (third.created, third.evicted, third.emptied),
            (false, vec![7], 1)
        );
        pool.pages[0].as_mut().unwrap().slots.push(9);

        pool.pages[1]
            .as_mut()
            .unwrap()
            .used
            .store(3, Ordering::Relaxed);
        let none = pool.place(false, extent, 4, true, true);
        assert_eq!(none, Placement::default());
        assert_eq!(pool.bytes(), plain + house);

        pool.pages[1]
            .as_mut()
            .unwrap()
            .used
            .store(5, Ordering::Relaxed);
        let fourth = pool.place(true, extent, 6, false, true);
        assert_eq!(fourth.place, Some((0, [0, 0])));
        assert!(fourth.created);
        assert_eq!((fourth.evicted, fourth.removed), (vec![9], vec![10]));
        let page = pool.pages[0].as_ref().unwrap();
        assert_eq!((page.house, page.atlas_page), (true, Some(10)));
        assert_eq!(pool.bytes(), 2 * house);
        assert!(pool.bytes() <= pool.budget);

        assert_eq!(
            pool.place(false, tile_extent([16, 4]), 9, true, true),
            Placement::default()
        );
    }

    fn key(frame: u16) -> ShpSpriteKey {
        ShpSpriteKey {
            palette_context: super::super::ShpPaletteContext::GlobalAnim,
            type_id: "BOOM".into(),
            facing: 0,
            frame,
            house_color: crate::rules::house_colors::HouseColorIndex(0),
        }
    }

    #[test]
    fn a_frame_off_its_page_is_asked_for_then_drawn_in_and_evicted() {
        let mut budget = PictureBudget::new(page_bytes(16, false), 16);
        budget.blank = Some(5);
        let id = PictureFrameId {
            file: "BOOM.png".into(),
            size: None,
            frame: 0,
            deferred: false,
        };
        let slot = budget.add_slot(&id, [1, 2], [3, 4], false);
        budget.add_key(&key(0), &id);
        let blank = ShpSpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [0.0; 2],
            pixel_size: [3.0, 4.0],
            offset_x: -3.0,
            offset_y: -2.0,
            canvas_rect: [-4.0, -4.0, 8.0, 8.0],
            extended: true,
            page: 5,
            source_palette: 0,
        };
        let mut entries = HashMap::from([(key(0), blank)]);
        let mut frames = HashMap::from([(
            id.clone(),
            Some(PictureFramePlace {
                page: 5,
                uv_origin: [0.0; 2],
                uv_size: [0.0; 2],
                canvas: [8, 8],
                origin: [1, 2],
                size: [3, 4],
            }),
        )]);
        budget.drawn(&key(0), &entries[&key(0)]);
        budget.drawn(&key(0), &entries[&key(0)]);
        budget.drawn(&key(1), &entries[&key(0)]);
        assert_eq!(budget.take_demand(), [slot], "asked for once");
        budget.drawn(&key(0), &entries[&key(0)]);
        assert_eq!(
            budget.take_demand(),
            [slot],
            "asked for again after the hook"
        );

        budget.frame = 3;
        let placement = budget.pool.place(false, tile_extent([3, 4]), 3, true, true);
        let (page, at) = placement.place.unwrap();
        budget.pool.pages[page].as_mut().unwrap().atlas_page = Some(9);
        budget.atlas_pool = vec![None; 10];
        budget.atlas_pool[9] = Some(page);
        let resident = budget
            .set_resident(slot, page, at, &mut entries, &mut frames)
            .unwrap();
        let entry = entries[&key(0)];
        assert_eq!(entry.page, 9);
        assert_eq!(entry.uv_origin, [2.0 / 16.0, 2.0 / 16.0]);
        assert_eq!(entry.uv_size, [3.0 / 16.0, 4.0 / 16.0]);
        assert_eq!(
            (entry.pixel_size, entry.offset_x, entry.offset_y),
            (blank.pixel_size, -3.0, -2.0)
        );
        assert_eq!(entry.canvas_rect, blank.canvas_rect);
        let place = frames[&id].unwrap();
        assert_eq!(
            (place.page, place.uv_origin),
            (resident.page, resident.uv_origin)
        );

        budget.frame = 8;
        budget.drawn(&key(0), &entry);
        assert!(budget.take_demand().is_empty(), "on a page: not asked for");
        assert_eq!(budget.pool.pages[page].as_ref().unwrap().used(), 8);

        let evicted = std::mem::take(&mut budget.pool.pages[page].as_mut().unwrap().slots);
        assert_eq!(evicted, [slot]);
        budget.evict(&evicted, &mut entries, &mut frames);
        assert_eq!(entries[&key(0)].page, 5);
        assert_eq!(frames[&id].unwrap().page, 5);
        assert!(budget.slots[slot as usize].page.is_none());
        budget.drawn(&key(0), &entries[&key(0)]);
        assert_eq!(budget.take_demand(), [slot], "drawn in again when drawn");
    }

    #[test]
    fn a_pool_says_whether_it_has_room_and_places_without_emptying() {
        let mut pool = Pool::new(page_bytes(16, false), 16);
        let extent = tile_extent([8, 8]);
        assert!(pool.has_room(false, extent, 1, true, false));
        assert!(!pool.has_room(false, extent, 1, false, false), "no atlas page");
        pool.place(false, extent, 1, true, true);
        assert_eq!(pool.pages[0].as_ref().unwrap().used(), 1, "placed counts as drawn");
        pool.pages[0].as_mut().unwrap().slots.push(3);

        assert!(!pool.has_room(false, extent, 2, true, true));
        assert!(!pool.has_room(true, extent, 2, true, true), "no budget for a house page");
        assert!(pool.has_room(false, extent, 3, true, true));
        assert!(!pool.has_room(false, extent, 3, true, false));
        assert_eq!(pool.place(false, extent, 3, true, false), Placement::default());
        assert_eq!(pool.pages[0].as_ref().unwrap().slots, [3], "not emptied");
        let emptied = pool.place(false, extent, 3, true, true);
        assert_eq!((emptied.place, emptied.evicted), (Some((0, [0, 0])), vec![3]));
    }

    fn frame_id(frame: usize, deferred: bool) -> PictureFrameId {
        PictureFrameId {
            file: "ANIM.png".into(),
            size: None,
            frame,
            deferred,
        }
    }

    #[test]
    fn a_read_brings_in_the_files_frames_near_those_asked_for() {
        let mut budget = PictureBudget::new(4 * page_bytes(64, false), 64);
        let slots: Vec<u32> = (0..20)
            .map(|frame| budget.add_slot(&frame_id(frame, false), [0, 0], [8, 8], false))
            .collect();
        let other = PictureFrameId {
            file: "OTHER.png".into(),
            ..frame_id(5, false)
        };
        budget.add_slot(&other, [0, 0], [8, 8], false);
        budget.slots[slots[4] as usize].page = Some(0);
        budget.slots[slots[6] as usize].failed = true;
        let file: PictureFile = ("ANIM.png".into(), None);
        let all = budget.read_list(&file, &[slots[5]], u64::MAX, true);
        let frames: Vec<(usize, bool)> = all
            .iter()
            .map(|&(slot, asked)| (budget.slots[slot as usize].id.frame, asked))
            .collect();
        let mut expected: Vec<(usize, bool)> = (0..=5 + READ_AHEAD_FRAMES)
            .filter(|&frame| frame != 4 && frame != 6)
            .map(|frame| (frame, frame == 5))
            .collect();
        expected.sort();
        assert_eq!(frames, expected);

        let tile = tile_bytes(tile_extent([8, 8]), false);
        let few = budget.read_list(&file, &[slots[5]], 3 * tile, true);
        let frames: Vec<usize> = few
            .iter()
            .map(|&(slot, _)| budget.slots[slot as usize].id.frame)
            .collect();
        assert_eq!(frames, [5, 7, 8]);
    }

    #[test]
    fn a_wanted_frame_is_asked_for_without_a_draw() {
        let mut budget = PictureBudget::new(page_bytes(16, false), 16);
        let id = frame_id(0, false);
        let slot = budget.add_slot(&id, [0, 0], [3, 4], false);
        budget.add_key(&key(0), &id);
        budget.want(&key(0));
        budget.want(&key(0));
        budget.want(&key(1));
        assert_eq!(budget.take_demand(), [slot]);
        budget.slots[slot as usize].page = Some(0);
        budget.want(&key(0));
        assert!(budget.take_demand().is_empty(), "on a page: not asked for");

        budget.slots[slot as usize].page = None;
        let other_house = ShpSpriteKey {
            house_color: crate::rules::house_colors::HouseColorIndex(1),
            ..key(0)
        };
        budget.add_key(&other_house, &id);
        assert_eq!(budget.type_slots["BOOM"], [slot], "each slot once");
        budget.warm_type("BOOM");
        budget.warm_type("NONE");
        assert_eq!(budget.take_demand(), [slot]);
        let placement = budget.pool.place(false, tile_extent([3, 4]), 1, true, true);
        let (page, _) = placement.place.unwrap();
        budget.slots[slot as usize].page = Some(page);
        budget.frame = 7;
        budget.warm_type("BOOM");
        assert_eq!(budget.pool.pages[page].as_ref().unwrap().used(), 7);
        assert!(budget.take_demand().is_empty());
    }

    #[test]
    fn the_budget_follows_the_device() {
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Safari/604.1";
        let ipad = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Version/18.0 Safari/605.1.15";
        let android = "Mozilla/5.0 (Linux; Android 14; Pixel 8) Chrome/130.0 Mobile Safari/537.36";
        let desktop = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130.0 Safari/537.36";
        assert_eq!(device_kind(iphone, 5.0), (true, true));
        assert_eq!(device_kind(ipad, 5.0), (true, true));
        assert_eq!(device_kind(ipad, 0.0), (false, false), "a Mac");
        assert_eq!(device_kind(android, 5.0), (false, true));
        assert_eq!(device_kind(desktop, 0.0), (false, false));
        assert_eq!(device_budget_mb(true, true, None).0, SMALL_BUDGET_MB);
        assert_eq!(device_budget_mb(true, true, Some(8.0)).0, SMALL_BUDGET_MB);
        assert_eq!(device_budget_mb(false, false, None).0, LARGE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, false, Some(4.0)).0, LARGE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, true, Some(8.0)).0, LARGE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, true, None).0, MOBILE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, true, Some(6.0)).0, MOBILE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, true, Some(4.0)).0, SMALL_BUDGET_MB);
    }
}
