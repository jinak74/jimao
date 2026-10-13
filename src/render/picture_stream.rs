use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use crate::render::batch::BatchRenderer;
use crate::render::picture_atlas::{
    HdSource, HouseColor, PAGE_GAP, PageSprite, PictureFile, PictureFrameId, PictureFrameStream,
    PicturePage, ZOOM_OUT_LEVELS, hd_page_sprite, page_levels, page_scale,
};
use crate::render::picture_zoom::PictureHdPage;
use crate::render::sprite_atlas::{ShpSpriteEntry, ShpSpriteKey, SpriteAtlasPage};

const IDLE: u8 = 0;

const WANTED: u8 = 1;

const PENDING: u8 = 2;

const RESIDENT: u8 = 3;

const FAILED: u8 = 4;

const NO_ROOM: u8 = 5;

const DEFAULT_BUDGET_MB: u64 = 1024;

const PAGE_SIDE: u32 = 2048;

const UPLOAD_BYTES_PER_FRAME: u64 = 16 << 20;

const WORKERS: usize = 2;
const JOBS_IN_FLIGHT: usize = 2 * WORKERS;

const READY_TILES: usize = 8;

const SUMMARY_FRAMES: u64 = 600;

const THREADS: bool = !cfg!(all(
    feature = "wasm",
    target_arch = "wasm32",
    target_os = "unknown"
));

pub(crate) struct PictureStream {
    files: Vec<StreamFile>,
    file_index: HashMap<PictureFile, usize>,
    slots: Vec<Slot>,
    slot_index: HashMap<PictureFrameId, u32>,

    keys: HashMap<ShpSpriteKey, KeyStream>,

    demand: Mutex<Vec<u32>>,

    wanted: Vec<u32>,

    no_room: Vec<u32>,

    jobs: HashMap<usize, Vec<u32>>,

    active: bool,

    frame: u64,
    pool: PagePool,

    gpu: Vec<PictureHdPage>,
    worker: Option<Worker>,

    no_worker: bool,
}

struct StreamFile {
    name: String,
    source: Arc<HdSource>,

    busy: bool,

    told_too_large: bool,
}

struct Slot {
    file: usize,
    frame: usize,
    deferred: bool,

    origin: [u32; 2],
    size: [u32; 2],
    keys: Vec<ShpSpriteKey>,
    state: AtomicU8,

    place: Option<(usize, [u32; 2])>,
}

struct KeyStream {
    slot: u32,
    hd: Option<(ShpSpriteEntry, usize)>,
}

impl Default for PictureStream {
    fn default() -> Self {
        let budget = std::env::var("JIM_PICTURE_HD_BUDGET_MB")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_BUDGET_MB);
        Self {
            files: Vec::new(),
            file_index: HashMap::new(),
            slots: Vec::new(),
            slot_index: HashMap::new(),
            keys: HashMap::new(),
            demand: Mutex::new(Vec::new()),
            wanted: Vec::new(),
            no_room: Vec::new(),
            jobs: HashMap::new(),
            active: false,
            frame: 0,
            pool: PagePool::new(budget.saturating_mul(1 << 20), PAGE_SIDE),
            gpu: Vec::new(),
            worker: None,
            no_worker: false,
        }
    }
}

impl PictureStream {

    pub(crate) fn add_file(&mut self, file: PictureFile, source: HdSource, max_side: u32) {
        self.pool.max_side = max_side;
        use std::collections::hash_map::Entry;
        // One hash probe: skip duplicates without a second contains_key lookup.
        let index = self.files.len();
        let Entry::Vacant(slot) = self.file_index.entry(file.clone()) else {
            return;
        };
        slot.insert(index);
        self.files.push(StreamFile {
            name: file.0,
            source: Arc::new(source),
            busy: false,
            told_too_large: false,
        });
    }

    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        allow(dead_code)
    )]
    pub(crate) fn add_frame(&mut self, id: &PictureFrameId, origin: [u32; 2], size: [u32; 2]) {
        use std::collections::hash_map::Entry;
        let Entry::Vacant(slot_entry) = self.slot_index.entry(id.clone()) else {
            return;
        };
        let Some(&file) = self.file_index.get(&(id.file.clone(), id.size)) else {
            return;
        };
        let scale = page_scale(self.files[file].source.scale);
        let fits = self.pool.fits(scale, tile_extent(size));
        if !fits && !self.files[file].told_too_large {
            self.files[file].told_too_large = true;
            log::info!(
                "Picture HD: {}'s frames over {} game pixels stay at game pixels zoomed in",
                id.file,
                (self.pool.side(scale) / scale).saturating_sub(2 * PAGE_GAP)
            );
        }
        let Ok(slot) = u32::try_from(self.slots.len()) else {
            return;
        };
        slot_entry.insert(slot);
        self.slots.push(Slot {
            file,
            frame: id.frame,
            deferred: id.deferred,
            origin,
            size,
            keys: Vec::new(),
            state: AtomicU8::new(if fits { IDLE } else { FAILED }),
            place: None,
        });
    }

    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        allow(dead_code)
    )]
    pub(crate) fn add_key(
        &mut self,
        key: &ShpSpriteKey,
        frame: &PictureFrameId,
        entry: &ShpSpriteEntry,
    ) {
        let Some(&slot) = self.slot_index.get(frame) else {
            return;
        };
        // Build HD entry before taking the keys map Entry (hd_entry needs &self).
        let hd = self.slots[slot as usize]
            .place
            .map(|(page, at)| (self.hd_entry(slot, page, at, entry), page));
        use std::collections::hash_map::Entry;
        let Entry::Vacant(stream) = self.keys.entry(key.clone()) else {
            return;
        };
        self.slots[slot as usize].keys.push(key.clone());
        stream.insert(KeyStream { slot, hd });
    }

    pub(crate) fn entry(&self, key: &ShpSpriteKey) -> Option<&ShpSpriteEntry> {
        if !self.active {
            return None;
        }
        let stream = self.keys.get(key)?;
        if let Some((entry, page)) = &stream.hd {
            self.pool.pages[*page]
                .used
                .store(self.frame, Ordering::Relaxed);
            return Some(entry);
        }
        if self.slots[stream.slot as usize]
            .state
            .compare_exchange(IDLE, WANTED, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            self.demand
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(stream.slot);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<SpriteAtlasPage>,
        picture_pages: &mut HashSet<usize>,
        entries: &HashMap<ShpSpriteKey, ShpSpriteEntry>,
        camera_zoom: f32,
    ) {
        self.frame += 1;
        self.active = THREADS && !self.no_worker && camera_zoom > 1.0 && !self.slots.is_empty();
        let demand =
            std::mem::take(&mut *self.demand.lock().unwrap_or_else(PoisonError::into_inner));
        if !self.active {
            for slot in demand.into_iter().chain(self.wanted.drain(..)) {
                let _ = self.slots[slot as usize].state.compare_exchange(
                    WANTED,
                    IDLE,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                );
            }
            self.summary();
            return;
        }
        self.wanted.extend(demand);
        self.dispatch();

        let capture = super::hd_switch::capture_zoom().is_some();
        let budget = if capture {
            u64::MAX
        } else {
            UPLOAD_BYTES_PER_FRAME
        };
        let mut uploaded = 0;
        while uploaded < budget {
            let Some(worker) = self.worker.as_mut() else {
                break;
            };
            let results = worker
                .results
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner);
            let message = if capture && !(self.jobs.is_empty() && self.wanted.is_empty()) {
                results.recv().ok()
            } else {
                results.try_recv().ok()
            };
            let Some(message) = message else {
                break;
            };
            uploaded += self.handle(message, device, queue, batch, pages, picture_pages, entries);
            if capture {
                self.dispatch();
            }
        }
        self.summary();
    }

    fn dispatch(&mut self) {
        if self.wanted.is_empty() {
            return;
        }
        if self.worker.is_none() {
            self.worker = Worker::spawn();
            if self.worker.is_none() {
                log::warn!(
                    "Picture HD: no decode thread could start; pictures stay at game pixels"
                );
                self.no_worker = true;
                self.active = false;
                return;
            }
        }
        let mut by_file = vec![Vec::new(); self.files.len()];
        for slot in std::mem::take(&mut self.wanted) {
            if self.slots[slot as usize].state.load(Ordering::Relaxed) == WANTED {
                let file = self.slots[slot as usize].file;
                by_file[file].push(slot);
            }
        }
        for (file, mut slots) in by_file.into_iter().enumerate() {
            if slots.is_empty() {
                continue;
            }
            if self.files[file].busy || self.jobs.len() >= JOBS_IN_FLIGHT {
                self.wanted.extend(slots);
                continue;
            }
            slots.sort_by_key(|&slot| self.slots[slot as usize].frame);
            let frames = slots
                .iter()
                .map(|&slot| {
                    let it = &self.slots[slot as usize];
                    it.state.store(PENDING, Ordering::Relaxed);
                    JobFrame {
                        slot,
                        frame: it.frame,
                        deferred: it.deferred,
                        origin: it.origin,
                        size: it.size,
                    }
                })
                .collect();
            let job = Job {
                file,
                source: self.files[file].source.clone(),
                frames,
            };
            let Some(worker) = &self.worker else {
                return;
            };
            if worker.jobs.send(job).is_err() {

                for &slot in &slots {
                    self.slots[slot as usize]
                        .state
                        .store(FAILED, Ordering::Relaxed);
                }
                self.no_worker = true;
                return;
            }
            self.files[file].busy = true;
            self.jobs.insert(file, slots);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle(
        &mut self,
        message: Message,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<SpriteAtlasPage>,
        picture_pages: &mut HashSet<usize>,
        entries: &HashMap<ShpSpriteKey, ShpSpriteEntry>,
    ) -> u64 {
        match message {
            Message::Tile { slot, tile } => {
                let bytes = tile.bytes();
                self.upload(
                    device,
                    queue,
                    batch,
                    pages,
                    picture_pages,
                    entries,
                    slot,
                    tile,
                );
                bytes
            }
            Message::Done {
                file,
                decoded,
                millis,
                error,
            } => {
                self.files[file].busy = false;

                for slot in self.jobs.remove(&file).unwrap_or_default() {
                    let _ = self.slots[slot as usize].state.compare_exchange(
                        PENDING,
                        FAILED,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    );
                }
                let name = &self.files[file].name;
                match error {
                    None => {
                        log::info!("Picture HD: {name} decoded to frame {decoded} in {millis} ms")
                    }
                    Some(error) => log::warn!("Picture HD: {name} cannot be read again: {error}"),
                }
                0
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<SpriteAtlasPage>,
        picture_pages: &mut HashSet<usize>,
        entries: &HashMap<ShpSpriteKey, ShpSpriteEntry>,
        slot: u32,
        tile: HdTile,
    ) {
        if self.slots[slot as usize].state.load(Ordering::Relaxed) != PENDING {
            return;
        }
        let can_add = u8::try_from(pages.len()).is_ok();
        let Some((page, at, fresh)) = self
            .pool
            .place(tile.scale, tile.extent, self.frame, can_add)
        else {
            self.slots[slot as usize]
                .state
                .store(NO_ROOM, Ordering::Relaxed);
            self.no_room.push(slot);
            return;
        };
        let (side, scale) = (self.pool.pages[page].side, self.pool.pages[page].scale);
        match fresh {
            Fresh::Kept => {}
            Fresh::Created => {
                let hd = PictureHdPage::empty(device, side, page_levels(scale));
                self.pool.pages[page].atlas_page = pages.len();
                picture_pages.insert(pages.len());
                pages.push(SpriteAtlasPage {
                    texture: hd.texture(device, batch),
                });
                self.gpu.push(hd);
            }
            Fresh::Cleared(slots) => {
                self.revert(&slots);
            }
            Fresh::Replaced(slots) => {
                self.revert(&slots);
                let hd = PictureHdPage::empty(device, side, page_levels(scale));
                pages[self.pool.pages[page].atlas_page].texture = hd.texture(device, batch);
                self.gpu[page] = hd;
            }
        }
        self.gpu[page].write(
            queue,
            at.map(|side| side * scale),
            tile.extent.map(|side| side * scale),
            tile.levels,
            &tile.color,
            &tile.house,
            &tile.indices,
        );
        self.set_resident(slot, page, at, entries);
    }

    fn set_resident(
        &mut self,
        slot: u32,
        page: usize,
        at: [u32; 2],
        entries: &HashMap<ShpSpriteKey, ShpSpriteEntry>,
    ) {
        self.pool.pages[page].slots.push(slot);
        self.slots[slot as usize].place = Some((page, at));
        self.slots[slot as usize]
            .state
            .store(RESIDENT, Ordering::Relaxed);
        for index in 0..self.slots[slot as usize].keys.len() {
            let key = &self.slots[slot as usize].keys[index];
            let Some(entry) = entries.get(key) else {
                continue;
            };
            let hd = self.hd_entry(slot, page, at, entry);
            if let Some(stream) = self.keys.get_mut(key) {
                stream.hd = Some((hd, page));
            }
        }
    }

    fn revert(&mut self, slots: &[u32]) {
        for &slot in slots {
            let it = &mut self.slots[slot as usize];
            it.place = None;
            it.state.store(IDLE, Ordering::Relaxed);
            for key in &it.keys {
                if let Some(stream) = self.keys.get_mut(key) {
                    stream.hd = None;
                }
            }
        }
        for slot in std::mem::take(&mut self.no_room) {
            let _ = self.slots[slot as usize].state.compare_exchange(
                NO_ROOM,
                IDLE,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
    }

    fn hd_entry(
        &self,
        slot: u32,
        page: usize,
        at: [u32; 2],
        entry: &ShpSpriteEntry,
    ) -> ShpSpriteEntry {
        let pool_page = &self.pool.pages[page];
        let extent = (pool_page.side / pool_page.scale) as f32;
        let size = self.slots[slot as usize].size;
        ShpSpriteEntry {
            uv_origin: at.map(|side| (side + PAGE_GAP) as f32 / extent),
            uv_size: size.map(|side| side as f32 / extent),
            page: u8::try_from(pool_page.atlas_page).unwrap_or(u8::MAX),
            ..*entry
        }
    }

    fn summary(&mut self) {
        if !self.frame.is_multiple_of(SUMMARY_FRAMES) {
            return;
        }
        for slot in std::mem::take(&mut self.no_room) {
            let _ = self.slots[slot as usize].state.compare_exchange(
                NO_ROOM,
                IDLE,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
        if self.pool.pages.is_empty() && self.jobs.is_empty() && self.wanted.is_empty() {
            return;
        }
        let resident = self
            .slots
            .iter()
            .filter(|slot| slot.state.load(Ordering::Relaxed) == RESIDENT)
            .count();
        let pending = self
            .slots
            .iter()
            .filter(|slot| slot.state.load(Ordering::Relaxed) == PENDING)
            .count();
        log::info!(
            "Picture HD cache: {} pages, {} of {} MiB, {resident} frames HD, {pending} decoding, {} wanted",
            self.pool.pages.len(),
            self.pool.bytes() >> 20,
            self.pool.budget >> 20,
            self.wanted.len()
        );
    }
}

pub(crate) fn tile_extent(size: [u32; 2]) -> [u32; 2] {
    size.map(|side| (side + 2 * PAGE_GAP).next_multiple_of(1 << ZOOM_OUT_LEVELS))
}

struct HdTile {
    scale: u32,
    extent: [u32; 2],
    levels: u32,
    color: Vec<u8>,
    house: Vec<u8>,
    indices: Vec<u8>,
}

impl HdTile {
    fn new(sprite: &PageSprite) -> Self {
        let extent = tile_extent(sprite.size);
        let page = PicturePage::compose(sprite.scale, extent, u32::MAX, &[(sprite, [PAGE_GAP; 2])]);
        let (color, levels) = page.mip_chain();

        let house = page
            .house_mip_chain()
            .unwrap_or_else(|| vec![0; color.len() / 2]);
        Self {
            scale: sprite.scale,
            extent,
            levels,
            color,
            house,
            indices: page.indices,
        }
    }

    fn bytes(&self) -> u64 {
        (self.color.len() + self.house.len() + self.indices.len()) as u64
    }
}

struct Job {
    file: usize,
    source: Arc<HdSource>,
    frames: Vec<JobFrame>,
}

struct JobFrame {
    slot: u32,
    frame: usize,
    deferred: bool,
    origin: [u32; 2],
    size: [u32; 2],
}

enum Message {
    Tile {
        slot: u32,
        tile: HdTile,
    },

    Done {
        file: usize,
        decoded: usize,
        millis: u128,
        error: Option<String>,
    },
}

struct Worker {
    jobs: mpsc::Sender<Job>,
    results: Mutex<mpsc::Receiver<Message>>,
}

impl Worker {

    fn spawn() -> Option<Self> {
        if !THREADS {
            return None;
        }
        let (jobs, job_queue) = mpsc::channel::<Job>();
        let (sender, results) = mpsc::sync_channel::<Message>(READY_TILES);
        let job_queue = Arc::new(Mutex::new(job_queue));
        let mut started = false;
        for index in 0..WORKERS {
            let (job_queue, sender) = (job_queue.clone(), sender.clone());
            let spawned = std::thread::Builder::new()
                .name(format!("picture-hd-{index}"))
                .spawn(move || {
                    loop {
                        let job = job_queue
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .recv();
                        let Ok(job) = job else {
                            return;
                        };
                        if !run_job(job, &sender) {
                            return;
                        }
                    }
                });
            started |= spawned.is_ok();
        }
        started.then(|| Self {
            jobs,
            results: Mutex::new(results),
        })
    }
}

fn run_job(job: Job, results: &mpsc::SyncSender<Message>) -> bool {
    let started = std::time::Instant::now();
    let mut open = true;
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        stream_job(&job, results, &mut open)
    }));
    let (decoded, error) = match outcome {
        Ok(Ok(decoded)) => (decoded, None),
        Ok(Err((decoded, error))) => (decoded, Some(error.to_string())),
        Err(_) => (0, Some("its decoder stopped".to_owned())),
    };
    open && results
        .send(Message::Done {
            file: job.file,
            decoded,
            millis: started.elapsed().as_millis(),
            error,
        })
        .is_ok()
}

fn stream_job(
    job: &Job,
    results: &mpsc::SyncSender<Message>,
    open: &mut bool,
) -> Result<usize, (usize, crate::assets::picture_file::PictureError)> {
    let source = &job.source;
    let mut stream = PictureFrameStream::new(&source.bytes).map_err(|error| (0, error))?;
    let (mut decoded, mut next) = (0, 0);
    while next < job.frames.len() {
        let Some(frame) = stream.next_frame() else {
            break;
        };
        let (rgba, mask) = frame.map_err(|error| (decoded, error))?;
        let index = decoded;
        decoded += 1;
        while let Some(wanted) = job.frames.get(next)
            && wanted.frame == index
        {
            let house = if wanted.deferred {
                HouseColor::Deferred
            } else {
                HouseColor::Own
            };
            let sprite = hd_page_sprite(
                rgba,
                mask,
                source.canvas,
                source.scale,
                wanted.origin,
                wanted.size,
                house,
            );
            let tile = HdTile::new(&sprite);
            drop(sprite);
            if results
                .send(Message::Tile {
                    slot: wanted.slot,
                    tile,
                })
                .is_err()
            {
                *open = false;
                return Ok(decoded);
            }
            next += 1;
        }
    }
    Ok(decoded)
}

#[derive(Debug, PartialEq, Eq)]
enum Fresh {

    Kept,

    Created,

    Cleared(Vec<u32>),

    Replaced(Vec<u32>),
}

struct PagePool {
    pages: Vec<PoolPage>,
    budget: u64,

    page_side: u32,
    max_side: u32,
}

struct PoolPage {

    scale: u32,

    side: u32,
    shelf: Shelf,
    slots: Vec<u32>,

    used: AtomicU64,
    bytes: u64,

    atlas_page: usize,
}

impl PoolPage {
    fn new(scale: u32, side: u32, frame: u64) -> Self {
        Self {
            scale,
            side,
            shelf: Shelf::new(side / scale),
            slots: Vec::new(),
            used: AtomicU64::new(frame),
            bytes: page_bytes(side, scale),
            atlas_page: usize::MAX,
        }
    }

    fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }
}

fn page_bytes(side: u32, scale: u32) -> u64 {
    let side = u64::from(side);
    let levels: u64 = (0..page_levels(scale))
        .map(|level| (side >> level) * (side >> level))
        .sum();
    levels * 6 + side * side
}

impl PagePool {
    fn new(budget: u64, page_side: u32) -> Self {
        Self {
            pages: Vec::new(),
            budget,
            page_side,
            max_side: page_side,
        }
    }

    fn side(&self, _scale: u32) -> u32 {
        self.page_side.min(self.max_side)
    }

    fn fits(&self, scale: u32, extent: [u32; 2]) -> bool {
        let side = self.side(scale) / scale;
        extent.iter().all(|&extent| extent <= side)
    }

    fn bytes(&self) -> u64 {
        self.pages.iter().map(|page| page.bytes).sum()
    }

    fn place(
        &mut self,
        scale: u32,
        extent: [u32; 2],
        frame: u64,
        can_add: bool,
    ) -> Option<(usize, [u32; 2], Fresh)> {
        if !self.fits(scale, extent) {
            return None;
        }
        for (index, page) in self.pages.iter_mut().enumerate() {
            if page.scale == scale
                && let Some(at) = page.shelf.alloc(extent)
            {
                page.used.store(frame, Ordering::Relaxed);
                return Some((index, at, Fresh::Kept));
            }
        }
        let side = self.side(scale);
        if can_add && self.bytes() + page_bytes(side, scale) <= self.budget {
            let mut page = PoolPage::new(scale, side, frame);
            let at = page.shelf.alloc(extent)?;
            self.pages.push(page);
            return Some((self.pages.len() - 1, at, Fresh::Created));
        }
        let victim = (0..self.pages.len())
            .filter(|&index| self.pages[index].used() + 2 <= frame)
            .min_by_key(|&index| self.pages[index].used())?;
        let page = &mut self.pages[victim];
        let slots = std::mem::take(&mut page.slots);
        let fresh = if page.scale == scale {
            page.shelf = Shelf::new(side / scale);
            Fresh::Cleared(slots)
        } else {
            let atlas_page = page.atlas_page;
            *page = PoolPage::new(scale, side, frame);
            page.atlas_page = atlas_page;
            Fresh::Replaced(slots)
        };
        page.used.store(frame, Ordering::Relaxed);

        let at = page.shelf.alloc(extent).unwrap_or([0, 0]);
        Some((victim, at, fresh))
    }
}

#[derive(Clone)]
pub(crate) struct Shelf {
    side: u32,
    x: u32,
    y: u32,
    row: u32,
}

impl Shelf {
    pub(crate) fn new(side: u32) -> Self {
        Self {
            side,
            x: 0,
            y: 0,
            row: 0,
        }
    }

    pub(crate) fn alloc(&mut self, [width, height]: [u32; 2]) -> Option<[u32; 2]> {
        if width > self.side || height > self.side {
            return None;
        }
        if self.x + width > self.side {
            (self.x, self.y, self.row) = (0, self.y + self.row, 0);
        }
        if self.y + height > self.side {
            return None;
        }
        let at = [self.x, self.y];
        self.x += width;
        self.row = self.row.max(height);
        Some(at)
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn a_full_pool_evicts_its_least_recently_drawn_page() {

        let one = page_bytes(64, 4);
        let mut pool = PagePool::new(2 * one, 64);
        let extent = tile_extent([8, 8]);
        assert_eq!(extent, [12, 12]);
        let first = pool.place(4, extent, 1, true).unwrap();
        assert_eq!(first, (0, [0, 0], Fresh::Created));
        pool.pages[0].slots.push(7);
        assert_eq!(pool.place(4, extent, 2, true).unwrap().2, Fresh::Created);
        pool.pages[1].slots.push(8);
        assert_eq!(pool.bytes(), 2 * one);

        let (page, at, fresh) = pool.place(4, extent, 3, true).unwrap();
        assert_eq!((page, at, fresh), (0, [0, 0], Fresh::Cleared(vec![7])));
        assert_eq!(pool.pages.len(), 2, "no page past the budget");
        pool.pages[0].slots.push(9);

        pool.pages[1].used.store(3, Ordering::Relaxed);
        assert!(pool.place(4, extent, 4, true).is_none());

        let (page, _, fresh) = pool.place(2, extent, 6, true).unwrap();
        assert_eq!((page, fresh), (0, Fresh::Replaced(vec![9])));
        assert_eq!(pool.pages[0].scale, 2);

        assert!(pool.place(4, tile_extent([16, 4]), 9, true).is_none());
    }

    fn key(frame: u16) -> ShpSpriteKey {
        ShpSpriteKey {
            palette_context: crate::render::sprite_atlas::ShpPaletteContext::GlobalAnim,
            type_id: "BOOM".into(),
            facing: 0,
            frame,
            house_color: crate::rules::house_colors::HouseColorIndex(0),
        }
    }

    #[test]
    fn a_drawn_frame_is_wanted_then_redirected_with_its_own_offsets() {
        let mut stream = PictureStream::default();
        let file: PictureFile = ("BOOM.png".into(), Some([8, 8]));
        let bytes =
            crate::assets::mix_archive::SharedBytes::from(std::sync::Arc::<[u8]>::from(&[0u8][..]));
        stream.add_file(
            file.clone(),
            HdSource {
                bytes: crate::render::picture_atlas::PictureBytes {
                    picture: bytes,
                    mask: None,
                },
                canvas: [8, 8],
                scale: 4,
            },
            16384,
        );
        let id = PictureFrameId {
            file: file.0.clone(),
            size: file.1,
            frame: 0,
            deferred: false,
        };
        stream.add_frame(&id, [1, 2], [3, 4]);
        let entry = ShpSpriteEntry {
            uv_origin: [0.5, 0.5],
            uv_size: [0.1, 0.1],
            pixel_size: [3.0, 4.0],
            offset_x: -3.0,
            offset_y: -2.0,
            canvas_rect: [-4.0, -4.0, 8.0, 8.0],
            extended: true,
            page: 3,
            source_palette: 0,
        };
        stream.add_key(&key(0), &id, &entry);
        assert!(stream.entry(&key(0)).is_none(), "off at zoom 1");
        assert!(stream.demand.lock().unwrap().is_empty());
        stream.active = true;
        assert!(stream.entry(&key(0)).is_none());
        assert!(stream.entry(&key(0)).is_none());
        assert_eq!(*stream.demand.lock().unwrap(), [0], "wanted once");
        assert!(stream.entry(&key(1)).is_none(), "not a streamed key");

        let (page, at, _) = stream.pool.place(4, tile_extent([3, 4]), 1, true).unwrap();
        stream.pool.pages[page].atlas_page = 9;
        let entries = HashMap::from([(key(0), entry)]);
        stream.set_resident(0, page, at, &entries);
        let hd = *stream.entry(&key(0)).unwrap();
        assert_eq!(hd.page, 9);

        assert_eq!(hd.uv_origin, [2.0 / 512.0, 2.0 / 512.0]);
        assert_eq!(hd.uv_size, [3.0 / 512.0, 4.0 / 512.0]);
        assert_eq!(
            (hd.pixel_size, hd.offset_x, hd.offset_y, hd.canvas_rect),
            (
                entry.pixel_size,
                entry.offset_x,
                entry.offset_y,
                entry.canvas_rect
            )
        );
        assert_eq!((hd.extended, hd.source_palette), (true, 0));

        stream.revert(&[0]);
        assert!(stream.entry(&key(0)).is_none(), "back to game pixels");
    }
}
