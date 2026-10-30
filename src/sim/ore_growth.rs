use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use crate::map::authored_overlay::NativeOverlayMapShape;
use crate::map::basic::BasicSection;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::ruleset::RuleSet;
use crate::rules::tiberium_type::{TiberiumTypeId, TiberiumTypeRegistry};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::rng::SimRng;
use crate::sim::tiberium::{
    ADJACENT_OFFSETS, NativeCellObjectView, NewTiberiumAdmission, TiberiumPlacementObjectContext,
    admit_new_tiberium_target, can_spread_tiberium, place_tiberium, spread_tiberium,
};
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;
use crate::util::native_heap::NativeHeap;
use crate::util::native_x87::{NativeF64Bits, X87Chop53, X87Ordering};

#[cfg(all(test, any(tests_sim_h_o, tests_sim_world_c_o)))]
pub(crate) mod queue_oracle_tests;

const NATIVE_PERCENT_MIN_BITS: u64 = 0x3EE4_F8B5_88E3_68F1;

const GROWTH_QUEUE_DENSITY_LIMIT: u8 = 0x0B;

const GROWTH_PROCESSOR_REBUILD_BATCH_FACTOR: i64 = 2;

const SPREAD_PROCESSOR_REBUILD_SLACK: i64 = 0x14;

const GROWTH_QUEUE_PRIORITY_WINDOW: u32 = 50;
const GROWTH_BATCH_MIN: u32 = 5;
const GROWTH_BATCH_MAX: u32 = 50;
const SPREAD_BATCH_MIN: u32 = 5;
const SPREAD_BATCH_MAX: u32 = 25;

const NATIVE_GROWTH_RELOAD_FAST_MULTIPLIER_BITS: u64 = 0x3FD3_3333_3333_3333;

const NATIVE_GROWTH_RELOAD_UNIT_MULTIPLIER_BITS: u64 = 0x3FF0_0000_0000_0000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OreGrowthConfig {

    grows: bool,

    spreads: bool,

    #[serde(default)]
    tiberium_grows_flag: bool,
}

impl OreGrowthConfig {
    pub const fn grows(&self) -> bool {
        self.grows
    }

    pub const fn spreads(&self) -> bool {
        self.spreads
    }

    pub const fn tiberium_grows_flag(&self) -> bool {
        self.tiberium_grows_flag
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_grows_for_test(&mut self, grows: bool) {
        self.grows = grows;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spreads_for_test(&mut self, spreads: bool) {
        self.spreads = spreads;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(grows: bool, spreads: bool, tiberium_grows_flag: bool) -> Self {
        Self {
            grows,
            spreads,
            tiberium_grows_flag,
        }
    }

    pub(crate) fn set_enabled_from_trigger(&mut self, value: i32) {
        self.grows = value as u8 != 0;
    }

    pub(crate) fn hash_enabled(&self, hasher: &mut impl Hasher) {
        if self.grows {
            b"ore-growth-enabled-v1".hash(hasher);
            self.grows.hash(hasher);
        }
    }

    pub fn resolve(
        basic: &BasicSection,
        session: &crate::sim::scenario_session::ScenarioSession,
    ) -> Self {
        let grows = basic.tiberium_growth_enabled.unwrap_or(true);
        let tiberium_grows_flag = session.tiberium_grows_flag();
        let spreads = session.tiberium_spreads_flag();
        log::info!(
            "OreGrowthConfig: grows={}, spreads={}, tiberium_grows_flag={}",
            grows,
            spreads,
            tiberium_grows_flag,
        );

        Self {
            grows,
            spreads,
            tiberium_grows_flag,
        }
    }

    pub(crate) fn reload_for_scenario(
        &mut self,
        basic: &BasicSection,
        session: &crate::sim::scenario_session::ScenarioSession,
    ) {
        *self = Self::resolve(basic, session);
    }

    pub fn disabled() -> Self {
        Self {
            grows: false,
            spreads: false,
            tiberium_grows_flag: false,
        }
    }
}

pub(crate) fn native_growth_timer_reload(growth: i32, tiberium_grows_flag: bool) -> i32 {
    let multiplier_bits = if tiberium_grows_flag {
        NATIVE_GROWTH_RELOAD_FAST_MULTIPLIER_BITS
    } else {
        NATIVE_GROWTH_RELOAD_UNIT_MULTIPLIER_BITS
    };
    let multiplier = X87Chop53::load_f64(NativeF64Bits::from_bits(multiplier_bits))
        .expect("retail reload multipliers are finite normals");
    let product = X87Chop53::mul(X87Chop53::load_i32(growth), multiplier);

    X87Chop53::ftol_i32_low_masked(product)
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct NativeTiberiumState {
    pub classes: Vec<NativeTiberiumClassState>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NativeTiberiumClassState {
    pub growth_timer: CdTimer,
    pub spread_timer: CdTimer,

    pub growth: NativeTiberiumQueue,

    pub spread: NativeTiberiumQueue,

    pub growth_bitmap: BTreeSet<(u16, u16)>,

    pub spread_bitmap: BTreeSet<(u16, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeTiberiumQueue {

    entries: Vec<NativeTiberiumQueueEntry>,

    heap: NativeHeap<u32>,
}

impl Default for NativeTiberiumQueue {

    fn default() -> Self {
        Self::with_capacity(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeQueueInsert {

    Heaped,

    ArrayOnly,
}

impl NativeTiberiumQueue {
    pub fn with_capacity(capacity: u32) -> Self {
        Self {
            entries: Vec::new(),
            heap: NativeHeap::new(capacity as usize),
        }
    }

    pub fn len(&self) -> usize {
        self.heap.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn array_len(&self) -> usize {
        self.entries.len()
    }

    pub fn capacity(&self) -> u32 {
        u32::try_from(self.heap.size()).expect("the store capacity is a native dword")
    }

    fn reset_for_rebuild(&mut self, capacity: u32) {
        self.entries.clear();
        self.heap.reset(capacity as usize);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn iter_heap(&self) -> impl Iterator<Item = &NativeTiberiumQueueEntry> + '_ {
        self.heap
            .as_slice()
            .iter()
            .map(move |&index| &self.entries[index as usize])
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn heap_entry(&self, slot: usize) -> Option<&NativeTiberiumQueueEntry> {
        self.heap
            .as_slice()
            .get(slot)
            .map(|&index| &self.entries[index as usize])
    }

    pub fn push(&mut self, entry: NativeTiberiumQueueEntry) -> NativeQueueInsert {
        let index = u32::try_from(self.entries.len()).expect("queue array fits u32");
        self.entries.push(entry);
        if self.heap.push(index, by_priority(&self.entries)) {
            NativeQueueInsert::Heaped
        } else {
            NativeQueueInsert::ArrayOnly
        }
    }

    pub fn pop_root(&mut self) -> Option<NativeTiberiumQueueEntry> {
        let root = self.heap.pop(by_priority(&self.entries))?;
        Some(self.entries[root as usize])
    }

    fn hash_into(&self, hasher: &mut impl Hasher) {
        self.capacity().hash(hasher);
        self.entries.len().hash(hasher);
        for entry in &self.entries {
            entry.rx.hash(hasher);
            entry.ry.hash(hasher);
            entry.priority_bits.hash(hasher);
        }
        self.heap.as_slice().hash(hasher);
    }
}

fn by_priority(entries: &[NativeTiberiumQueueEntry]) -> impl Fn(&u32, &u32) -> bool + '_ {
    move |&a, &b| priority_f32(&entries[a as usize]) < priority_f32(&entries[b as usize])
}

pub fn native_tiberium_queue_capacity(native_rect: (u16, u16)) -> u32 {
    (u32::from(native_rect.1) + 4) * u32::from(native_rect.0) * 2
}

pub(crate) fn native_percentage_admits(bits: u64) -> bool {
    let Ok(value) = X87Chop53::load_f64(NativeF64Bits::from_bits(bits)) else {
        return false;
    };
    let Ok(min) = X87Chop53::load_f64(NativeF64Bits::from_bits(NATIVE_PERCENT_MIN_BITS)) else {
        return false;
    };
    X87Chop53::compare(value, min) != X87Ordering::Less
}

fn native_percentage_drives(bits: u64) -> bool {
    let Ok(value) = X87Chop53::load_f64(NativeF64Bits::from_bits(bits)) else {
        return false;
    };
    let Ok(min) = X87Chop53::load_f64(NativeF64Bits::from_bits(NATIVE_PERCENT_MIN_BITS)) else {
        return false;
    };
    X87Chop53::compare(value, min) == X87Ordering::Greater
}

fn native_processor_batch(heap_count: usize, percentage_bits: u64, min: u32, max: u32) -> u32 {
    let count = i32::try_from(heap_count).unwrap_or(i32::MAX);
    let scaled = X87Chop53::load_f64(NativeF64Bits::from_bits(percentage_bits))
        .map(|percentage| X87Chop53::mul(X87Chop53::load_i32(count), percentage))
        .map_or(0, X87Chop53::ftol_i32_low_masked);
    scaled.clamp(min as i32, max as i32) as u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeTiberiumQueueEntry {
    pub rx: u16,
    pub ry: u16,

    pub priority_bits: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeTiberiumRebuildStats {
    pub growth_entries: usize,
    pub spread_entries: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeGrowthProcessStats {
    pub processor_calls: u32,
    pub attempt_rng_draws: u32,
    pub requested_attempts: u32,
    pub popped_entries: u32,
    pub stale_entries: u32,
    pub grown_entries: u32,
    pub reinserted_entries: u32,
    pub full_clears: u32,
    pub spread_feed_calls: u32,
    pub spread_enqueued_entries: u32,
}

impl NativeGrowthProcessStats {
    fn add(&mut self, other: Self) {
        self.processor_calls += other.processor_calls;
        self.attempt_rng_draws += other.attempt_rng_draws;
        self.requested_attempts += other.requested_attempts;
        self.popped_entries += other.popped_entries;
        self.stale_entries += other.stale_entries;
        self.grown_entries += other.grown_entries;
        self.reinserted_entries += other.reinserted_entries;
        self.full_clears += other.full_clears;
        self.spread_feed_calls += other.spread_feed_calls;
        self.spread_enqueued_entries += other.spread_enqueued_entries;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeSpreadProcessStats {
    pub processor_calls: u32,
    pub budget_rng_draws: u32,
    pub requested_budget: u32,
    pub popped_entries: u32,
    pub zero_target_entries: u32,
    pub spread_calls: u32,
    pub placed_entries: u32,
    pub reinserted_entries: u32,
    pub bitmap_clears: u32,
}

impl NativeSpreadProcessStats {
    fn add(&mut self, other: Self) {
        self.processor_calls += other.processor_calls;
        self.budget_rng_draws += other.budget_rng_draws;
        self.requested_budget += other.requested_budget;
        self.popped_entries += other.popped_entries;
        self.zero_target_entries += other.zero_target_entries;
        self.spread_calls += other.spread_calls;
        self.placed_entries += other.placed_entries;
        self.reinserted_entries += other.reinserted_entries;
        self.bitmap_clears += other.bitmap_clears;
    }
}

impl NativeTiberiumClassState {

    pub fn new_due(current_frame: u32, queue_capacity: u32) -> Self {
        Self {
            growth_timer: CdTimer::started(current_frame as i32, 0),
            spread_timer: CdTimer::started(current_frame as i32, 0),
            growth: NativeTiberiumQueue::with_capacity(queue_capacity),
            spread: NativeTiberiumQueue::with_capacity(queue_capacity),
            growth_bitmap: BTreeSet::new(),
            spread_bitmap: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OreGrowthState {

    total_cells: usize,

    map_width: u16,

    #[serde(default)]
    map_height: u16,

    #[serde(default)]
    native_tiberium: NativeTiberiumState,

    #[serde(default)]
    native_rect: (u16, u16),
}

impl OreGrowthState {

    pub fn new(map_width: u16, map_height: u16) -> Self {
        Self {
            total_cells: map_width as usize * map_height as usize,
            map_width,
            map_height,
            native_tiberium: NativeTiberiumState::default(),
            native_rect: (map_width, map_height),
        }
    }

    pub(crate) fn reset_for_cell_array(&mut self, map_width: u16, map_height: u16) {
        *self = Self::new(map_width, map_height);
    }

    pub fn native_rect(&self) -> (u16, u16) {
        self.native_rect
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_native_rect_for_tests(&mut self, native_rect: (u16, u16)) {
        self.native_rect = native_rect;
    }

    pub fn reset_native_tiberium_classes_for_rect(
        &mut self,
        native_rect: (u16, u16),
        type_count: usize,
        current_frame: u32,
    ) {
        self.native_rect = native_rect;
        self.reset_native_tiberium_classes(type_count, current_frame);
    }

    pub fn reset_native_tiberium_classes(&mut self, type_count: usize, current_frame: u32) {
        let capacity = native_tiberium_queue_capacity(self.native_rect);
        self.native_tiberium.classes = (0..type_count)
            .map(|_| NativeTiberiumClassState::new_due(current_frame, capacity))
            .collect();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mark_native_spread_bitmap_for_tests(
        &mut self,
        type_index: usize,
        cell: (u16, u16),
    ) {
        self.native_tiberium.classes[type_index]
            .spread_bitmap
            .insert(cell);
    }

    pub fn native_tiberium_state(&self) -> &NativeTiberiumState {
        &self.native_tiberium
    }

    pub fn add_native_growth_queue_cell(
        &mut self,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        growth_enabled: bool,
        type_id: TiberiumTypeId,
        rx: u16,
        ry: u16,
        native_frame: u32,
        rng: &mut SimRng,
    ) -> Result<Option<NativeTiberiumQueueEntry>, TiberiumImageError> {
        let cell = overlay_grid.cell(rx, ry);

        if cell.overlay_data >= GROWTH_QUEUE_DENSITY_LIMIT {
            return Ok(None);
        }
        let Some(class) = self.native_tiberium.classes.get(type_id.0 as usize) else {
            return Ok(None);
        };
        if class.growth.array_len() as i64
            > i64::from(native_tiberium_queue_capacity(self.native_rect)) - 10
        {
            let cells = native_rebuild_cells(self.native_rect, overlay_grid);
            self.rebuild_growth_queue_for_type(
                type_id,
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                growth_enabled,
                &cells,
            )?;
        }
        let Some(class) = self.native_tiberium.classes.get_mut(type_id.0 as usize) else {
            return Ok(None);
        };
        let entry = NativeTiberiumQueueEntry {
            rx,
            ry,
            priority_bits: growth_queue_priority(native_frame, rng.next_u32()).to_bits(),
        };
        class.growth.push(entry);
        class.growth_bitmap.insert((rx, ry));
        Ok(Some(entry))
    }

    pub fn add_native_spread_queue_cell(
        &mut self,
        store_type: TiberiumTypeId,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<NativeCellObjectView<'_>>,
        rx: u16,
        ry: u16,
        native_frame: u32,
        spread_enabled: bool,
        rng: &mut SimRng,
    ) -> Result<Option<NativeTiberiumQueueEntry>, TiberiumImageError> {
        if can_spread_tiberium(
            overlay_grid,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            cell_has_native_object(source_object_cells, live_objects, (rx, ry)),
            rx,
            ry,
            spread_enabled,
        )?
        .is_none()
        {
            return Ok(None);
        }
        let Some(class) = self.native_tiberium.classes.get(store_type.0 as usize) else {
            return Ok(None);
        };
        if class.spread_bitmap.contains(&(rx, ry)) {
            return Ok(None);
        }

        if class.spread.array_len() as i64
            >= i64::from(native_tiberium_queue_capacity(self.native_rect)) - 0x14
        {
            let cells = native_rebuild_cells(self.native_rect, overlay_grid);
            let occupied_cells = native_occupied_cells(source_object_cells, live_objects);
            self.rebuild_spread_queue_for_type(
                store_type,
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                &occupied_cells,
                spread_enabled,
                &cells,
            )?;
        }
        let class = &mut self.native_tiberium.classes[store_type.0 as usize];
        let entry = NativeTiberiumQueueEntry {
            rx,
            ry,
            priority_bits: growth_queue_priority(native_frame, rng.next_u32()).to_bits(),
        };
        class.spread.push(entry);
        class.spread_bitmap.insert((rx, ry));
        Ok(Some(entry))
    }

    pub fn rebuild_native_tiberium_queues_from_overlays(
        &mut self,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        occupied_cells: &BTreeSet<(u16, u16)>,
        basic_growth_enabled: bool,
        tiberium_spreads_enabled: bool,
        current_frame: u32,
        native_rect: (u16, u16),
    ) -> Result<NativeTiberiumRebuildStats, TiberiumImageError> {
        self.native_rect = native_rect;
        self.reset_native_tiberium_classes(tiberium_types.len(), current_frame);
        let cells = native_rebuild_cells(native_rect, overlay_grid);
        let mut stats = NativeTiberiumRebuildStats::default();
        // One cell pass: resolve overlay→type once, then seed growth and spread for that type.
        for &(rx, ry) in &cells {
            let Some(type_id) =
                current_tiberium_type(overlay_grid, overlay_registry, tiberium_types, rx, ry)?
            else {
                continue;
            };
            if self
                .native_tiberium
                .classes
                .get(type_id.0 as usize)
                .is_none()
            {
                continue;
            }
            let Some(ty) = tiberium_types.get(type_id) else {
                continue;
            };
            let overlay_data = overlay_grid.cell(rx, ry).overlay_data;
            if native_can_grow_tiberium(
                ty,
                overlay_data,
                resolved_terrain,
                (rx, ry),
                basic_growth_enabled,
            ) {
                let class = &mut self.native_tiberium.classes[type_id.0 as usize];
                class.growth.push(NativeTiberiumQueueEntry {
                    rx,
                    ry,
                    priority_bits: 0.0f32.to_bits(),
                });
                class.growth_bitmap.insert((rx, ry));
                stats.growth_entries += 1;
            }
            if can_spread_tiberium(
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                occupied_cells.contains(&(rx, ry)),
                rx,
                ry,
                tiberium_spreads_enabled,
            )?
            .is_some()
            {
                let class = &mut self.native_tiberium.classes[type_id.0 as usize];
                class.spread.push(NativeTiberiumQueueEntry {
                    rx,
                    ry,
                    priority_bits: 0.0f32.to_bits(),
                });
                class.spread_bitmap.insert((rx, ry));
                stats.spread_entries += 1;
            }
        }
        Ok(stats)
    }

    fn rebuild_growth_queue_for_type(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        growth_enabled: bool,
        cells: &[(u16, u16)],
    ) -> Result<usize, TiberiumImageError> {
        let capacity = native_tiberium_queue_capacity(self.native_rect);
        let Some(ty) = tiberium_types.get(type_id) else {
            return Ok(0);
        };
        let Some(class) = self.native_tiberium.classes.get_mut(type_id.0 as usize) else {
            return Ok(0);
        };
        class.growth.reset_for_rebuild(capacity);
        class.growth_bitmap.clear();
        let mut seeded = 0;
        for &(rx, ry) in cells {
            if current_tiberium_type(overlay_grid, overlay_registry, tiberium_types, rx, ry)?
                != Some(type_id)
                || !native_can_grow_tiberium(
                    ty,
                    overlay_grid.cell(rx, ry).overlay_data,
                    resolved_terrain,
                    (rx, ry),
                    growth_enabled,
                )
            {
                continue;
            }
            class.growth.push(NativeTiberiumQueueEntry {
                rx,
                ry,
                priority_bits: 0.0f32.to_bits(),
            });
            class.growth_bitmap.insert((rx, ry));
            seeded += 1;
        }
        Ok(seeded)
    }

    fn rebuild_spread_queue_for_type(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        occupied_cells: &BTreeSet<(u16, u16)>,
        spread_enabled: bool,
        cells: &[(u16, u16)],
    ) -> Result<usize, TiberiumImageError> {
        let capacity = native_tiberium_queue_capacity(self.native_rect);
        if tiberium_types.get(type_id).is_none() {
            return Ok(0);
        }
        if self
            .native_tiberium
            .classes
            .get(type_id.0 as usize)
            .is_none()
        {
            return Ok(0);
        }
        {
            let class = &mut self.native_tiberium.classes[type_id.0 as usize];
            class.spread.reset_for_rebuild(capacity);
            class.spread_bitmap.clear();
        }
        let mut seeded = 0;
        for &(rx, ry) in cells {

            if current_tiberium_type(overlay_grid, overlay_registry, tiberium_types, rx, ry)?
                != Some(type_id)
            {
                continue;
            }
            if can_spread_tiberium(
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                occupied_cells.contains(&(rx, ry)),
                rx,
                ry,
                spread_enabled,
            )?
            .is_none()
            {
                continue;
            }
            let class = &mut self.native_tiberium.classes[type_id.0 as usize];
            class.spread.push(NativeTiberiumQueueEntry {
                rx,
                ry,
                priority_bits: 0.0f32.to_bits(),
            });
            class.spread_bitmap.insert((rx, ry));
            seeded += 1;
        }
        Ok(seeded)
    }

    pub fn clear_native_spread_bitmap_cell(&mut self, rx: u16, ry: u16) {
        for class in &mut self.native_tiberium.classes {
            class.spread_bitmap.remove(&(rx, ry));
        }
    }

    pub fn reseed_native_spread_neighbors_after_reduction(
        &mut self,
        removed_type: TiberiumTypeId,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<NativeCellObjectView<'_>>,
        removed_cell: (u16, u16),
        native_frame: u32,
        spread_enabled: bool,
        rng: &mut SimRng,
    ) -> Result<usize, TiberiumImageError> {
        let map_height = self.effective_map_height();

        let shape = (self.native_rect != (0, 0)).then(|| {
            NativeOverlayMapShape::new(i32::from(self.native_rect.0), i32::from(self.native_rect.1))
        });
        let mut inserted = 0usize;
        for &(dx, dy) in &ADJACENT_OFFSETS {
            let nx = removed_cell.0 as i32 + dx;
            let ny = removed_cell.1 as i32 + dy;
            if nx < 0 || ny < 0 || nx >= self.map_width as i32 || ny >= map_height as i32 {
                continue;
            }
            if let (Some(shape), Ok(sx), Ok(sy)) = (shape, i16::try_from(nx), i16::try_from(ny))
                && !shape.admits(sx, sy)
            {
                continue;
            }
            let neighbor = (nx as u16, ny as u16);
            if self
                .add_native_spread_queue_cell(
                    removed_type,
                    overlay_grid,
                    overlay_registry,
                    tiberium_types,
                    resolved_terrain,
                    source_object_cells,
                    live_objects,
                    neighbor.0,
                    neighbor.1,
                    native_frame,
                    spread_enabled,
                    rng,
                )?
                .is_some()
            {
                inserted += 1;
            }
        }
        Ok(inserted)
    }

    fn effective_map_height(&self) -> u16 {
        if self.map_height != 0 || self.map_width == 0 {
            return self.map_height;
        }
        (self.total_cells / self.map_width as usize) as u16
    }

    pub fn hash_state(&self, hasher: &mut impl Hasher, retired_scanner_fold: bool) {
        if retired_scanner_fold {
            0usize.hash(hasher);
        }
        self.total_cells.hash(hasher);
        self.map_width.hash(hasher);
        self.effective_map_height().hash(hasher);
        if retired_scanner_fold {
            let no_candidates: Vec<(u16, u16)> = Vec::new();
            no_candidates.hash(hasher);
            no_candidates.hash(hasher);
            0usize.hash(hasher);
            0usize.hash(hasher);
        }
        self.native_rect.hash(hasher);
        self.native_tiberium.classes.len().hash(hasher);
        for class in &self.native_tiberium.classes {
            class.growth_timer.start_frame().hash(hasher);
            class.growth_timer.duration().hash(hasher);
            class.spread_timer.start_frame().hash(hasher);
            class.spread_timer.duration().hash(hasher);
            class.growth.hash_into(hasher);
            class.spread.hash_into(hasher);
            class.growth_bitmap.hash(hasher);
            class.spread_bitmap.hash(hasher);
        }
    }
}

fn native_rebuild_cells(native_rect: (u16, u16), overlay_grid: &OverlayGrid) -> Vec<(u16, u16)> {
    NativeOverlayMapShape::new(i32::from(native_rect.0), i32::from(native_rect.1))
        .recalc_cells()
        .into_iter()
        .filter_map(|(x, y)| {
            let (rx, ry) = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
            (rx < overlay_grid.width() && ry < overlay_grid.height()).then_some((rx, ry))
        })
        .collect()
}

pub(crate) fn cell_has_native_object(
    source_object_cells: &BTreeSet<(u16, u16)>,
    live_objects: Option<NativeCellObjectView<'_>>,
    cell: (u16, u16),
) -> bool {
    source_object_cells.contains(&cell)
        || live_objects.is_some_and(|objects| objects.ground_object_present(cell))
}

fn native_occupied_cells(
    source_object_cells: &BTreeSet<(u16, u16)>,
    live_objects: Option<NativeCellObjectView<'_>>,
) -> BTreeSet<(u16, u16)> {
    let mut cells = source_object_cells.clone();
    if let Some(objects) = live_objects {
        cells.extend(objects.occupied_ground_cells());
    }
    cells
}

fn native_can_grow_tiberium(
    ty: &crate::rules::tiberium_type::TiberiumType,
    overlay_data: u8,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
    growth_enabled: bool,
) -> bool {
    growth_enabled
        && cell_is_flat(resolved_terrain, cell.0, cell.1)
        && i32::from(overlay_data) < ty.image().density_levels().wrapping_sub(1)
        && native_percentage_admits(ty.growth_percentage_bits)
}

fn cell_is_flat(resolved_terrain: Option<&ResolvedTerrainGrid>, rx: u16, ry: u16) -> bool {
    resolved_terrain
        .and_then(|grid| grid.cell(rx, ry))
        .is_none_or(|cell| cell.slope_type == 0)
}

fn priority_f32(entry: &NativeTiberiumQueueEntry) -> f32 {
    f32::from_bits(entry.priority_bits)
}

fn signed_abs_mod_plus_one(raw: u32, modulus: u32) -> i32 {
    debug_assert!(modulus > 0);
    let signed = raw as i32;
    signed
        .wrapping_abs()
        .wrapping_rem(modulus as i32)
        .wrapping_add(1)
}

fn processor_reinsert_priority(native_frame: u32, raw: u32) -> f32 {
    let remainder = (raw as i32).wrapping_rem(GROWTH_QUEUE_PRIORITY_WINDOW as i32);
    queue_priority_float((native_frame as i32).wrapping_add(remainder.wrapping_abs()))
}

fn current_tiberium_type(
    overlay_grid: &OverlayGrid,
    overlay_registry: &OverlayTypeRegistry,
    tiberium_types: &TiberiumTypeRegistry,
    rx: u16,
    ry: u16,
) -> Result<Option<TiberiumTypeId>, TiberiumImageError> {
    let Some(overlay_id) = overlay_grid.cell(rx, ry).overlay_id else {
        return Ok(None);
    };
    overlay_registry.tiberium_type_for_overlay(tiberium_types, overlay_id)
}

fn count_native_spread_targets(
    overlay_grid: &OverlayGrid,
    source_object_cells: &BTreeSet<(u16, u16)>,
    new_cell_admission: Option<NewTiberiumAdmission<'_>>,
    rx: u16,
    ry: u16,
) -> u8 {
    let mut count = 0u8;
    for &(dx, dy) in &ADJACENT_OFFSETS {
        let target = (
            (rx as i16).wrapping_add(dx as i16) as u16,
            (ry as i16).wrapping_add(dy as i16) as u16,
        );
        if new_cell_admission.is_some_and(|admission| {
            admit_new_tiberium_target(overlay_grid, source_object_cells, admission, target)
                .is_some()
        }) {
            count = count.saturating_add(1);
        }
    }
    count
}

fn growth_queue_priority(native_frame: u32, raw: u32) -> f32 {
    queue_priority_float((native_frame as i32).wrapping_add(growth_queue_priority_delay(raw)))
}

fn queue_priority_float(value: i32) -> f32 {
    f32::from_bits(
        X87Chop53::store_f32(X87Chop53::load_i32(value))
            .expect("signed dword priorities fit finite f32")
            .bits(),
    )
}

fn growth_queue_priority_delay(raw: u32) -> i32 {
    (raw as i32)
        .wrapping_abs()
        .wrapping_rem(GROWTH_QUEUE_PRIORITY_WINDOW as i32)
}

const DUE_TYPE_STACK: usize = 8;

struct DueTypeIds {
    stack: [TiberiumTypeId; DUE_TYPE_STACK],
    len: usize,
    spilled: Vec<TiberiumTypeId>,
}

impl DueTypeIds {
    fn collect(
        classes: &[NativeTiberiumClassState],
        frame: i32,
        due: impl Fn(&NativeTiberiumClassState, i32) -> bool,
    ) -> Self {
        let mut ids = Self {
            stack: [TiberiumTypeId(0); DUE_TYPE_STACK],
            len: 0,
            spilled: Vec::new(),
        };
        for (idx, class) in classes.iter().enumerate() {
            if due(class, frame)
                && let Ok(id) = u8::try_from(idx)
            {
                ids.push(TiberiumTypeId(id));
            }
        }
        ids
    }

    fn push(&mut self, id: TiberiumTypeId) {
        if self.spilled.is_empty() && self.len < DUE_TYPE_STACK {
            self.stack[self.len] = id;
            self.len += 1;
        } else {
            if self.spilled.is_empty() {
                self.spilled.extend_from_slice(&self.stack[..self.len]);
            }
            self.spilled.push(id);
        }
    }

    fn as_slice(&self) -> &[TiberiumTypeId] {
        if self.spilled.is_empty() {
            &self.stack[..self.len]
        } else {
            &self.spilled
        }
    }
}

impl Simulation {
    pub(crate) fn tick_native_growth_driver(
        &mut self,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
    ) -> Result<NativeGrowthProcessStats, RuntimeOverlayError> {
        let tiberium_types = &rules.tiberium_types;
        let current_frame = self.session.binary_frame();
        let growth_enabled = self.ore_growth_config.grows();
        let tiberium_grows_flag = self.ore_growth_config.tiberium_grows_flag();

        if !growth_enabled {
            return Ok(NativeGrowthProcessStats::default());
        }
        let due_ids = DueTypeIds::collect(
            &self.ore_growth_state.native_tiberium.classes,
            current_frame as i32,
            |class, frame| class.growth_timer.expired(frame),
        );
        let mut stats = NativeGrowthProcessStats::default();
        for &type_id in due_ids.as_slice() {
            stats.add(self.process_native_growth_for_type_with_placement(
                type_id,
                rules,
                overlay_registry,
            )?);
            if let (Some(class), Some(ty)) = (
                self.ore_growth_state
                    .native_tiberium
                    .classes
                    .get_mut(type_id.0 as usize),
                tiberium_types.get(type_id),
            ) {

                class.growth_timer = CdTimer::started(
                    current_frame as i32,
                    native_growth_timer_reload(ty.growth, tiberium_grows_flag),
                );
            }
        }
        Ok(stats)
    }

    pub(crate) fn process_native_growth_for_type_with_placement(
        &mut self,
        type_id: TiberiumTypeId,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
    ) -> Result<NativeGrowthProcessStats, RuntimeOverlayError> {
        let tiberium_types = &rules.tiberium_types;
        let current_frame = self.session.binary_frame();
        let growth_enabled = self.ore_growth_config.grows();
        let spread_enabled = self.ore_growth_config.spreads();

        let Some(ty) = tiberium_types.get(type_id) else {
            return Ok(NativeGrowthProcessStats::default());
        };
        let class_idx = type_id.0 as usize;
        let Some(class) = self.ore_growth_state.native_tiberium.classes.get(class_idx) else {
            return Ok(NativeGrowthProcessStats::default());
        };

        if class.growth.is_empty() || !native_percentage_drives(ty.growth_percentage_bits) {
            return Ok(NativeGrowthProcessStats::default());
        }

        let batch = native_processor_batch(
            class.growth.len(),
            ty.growth_percentage_bits,
            GROWTH_BATCH_MIN,
            GROWTH_BATCH_MAX,
        );
        let actual_attempts = signed_abs_mod_plus_one(self.scenario_rng.next_u32(), batch);
        let mut stats = NativeGrowthProcessStats {
            processor_calls: 1,
            attempt_rng_draws: 1,
            requested_attempts: actual_attempts.max(0) as u32,
            ..NativeGrowthProcessStats::default()
        };

        {
            let class = &self.ore_growth_state.native_tiberium.classes[class_idx];
            let heap_count = class.growth.len() as i64;
            let threshold = i64::from(class.growth.capacity())
                - GROWTH_PROCESSOR_REBUILD_BATCH_FACTOR * i64::from(actual_attempts);
            if threshold < heap_count {
                let cells = native_rebuild_cells(
                    self.ore_growth_state.native_rect,
                    self.overlay_grid
                        .as_ref()
                        .expect("ore driver has a live grid"),
                );
                self.ore_growth_state.rebuild_growth_queue_for_type(
                    type_id,
                    self.overlay_grid
                        .as_ref()
                        .expect("ore driver has a live grid"),
                    overlay_registry,
                    tiberium_types,
                    self.resolved_terrain.as_ref(),
                    growth_enabled,
                    &cells,
                )?;
            }
        }

        let mut pending = self.ore_growth_state.native_tiberium.classes[class_idx]
            .growth
            .pop_root();
        if pending.is_some() {
            stats.popped_entries += 1;
        }
        if actual_attempts < 1 {
            return Ok(stats);
        }
        let mut processed: i32 = 0;
        while let Some(entry) = pending.take() {
            let current_type = current_tiberium_type(
                self.overlay_grid
                    .as_ref()
                    .expect("ore driver has a live grid"),
                overlay_registry,
                tiberium_types,
                entry.rx,
                entry.ry,
            )?;
            if current_type == Some(type_id) {
                let spread_was_queued = self.ore_growth_state.native_tiberium.classes[class_idx]
                    .spread_bitmap
                    .contains(&(entry.rx, entry.ry));
                let placed = place_tiberium(
                    self,
                    rules,
                    overlay_registry,
                    (entry.rx, entry.ry),
                    type_id,
                    1,
                )?
                .is_some();
                if placed {
                    stats.grown_entries += 1;
                    stats.spread_feed_calls += 1;
                    if !spread_was_queued
                        && self.ore_growth_state.native_tiberium.classes[class_idx]
                            .spread_bitmap
                            .contains(&(entry.rx, entry.ry))
                    {
                        stats.spread_enqueued_entries += 1;
                    }
                }

                let post_data = self
                    .overlay_grid
                    .as_ref()
                    .expect("ore driver has a live grid")
                    .cell(entry.rx, entry.ry)
                    .overlay_data;
                if post_data < GROWTH_QUEUE_DENSITY_LIMIT {
                    let replacement = NativeTiberiumQueueEntry {
                        rx: entry.rx,
                        ry: entry.ry,
                        priority_bits: processor_reinsert_priority(
                            current_frame,
                            self.scenario_rng.next_u32(),
                        )
                        .to_bits(),
                    };
                    let class = &mut self.ore_growth_state.native_tiberium.classes[class_idx];
                    class.growth.push(replacement);
                    class.growth_bitmap.insert((entry.rx, entry.ry));
                    stats.reinserted_entries += 1;
                    self.ore_growth_state.add_native_spread_queue_cell(
                        type_id,
                        self.overlay_grid
                            .as_ref()
                            .expect("ore driver has a live grid"),
                        overlay_registry,
                        tiberium_types,
                        self.resolved_terrain.as_ref(),
                        self.terrain_objects.spawning_cells(),
                        Some(NativeCellObjectView::new(
                            &self.substrate.occupancy,
                            self.terrain_objects.cell_index(),
                        )),
                        entry.rx,
                        entry.ry,
                        current_frame,
                        spread_enabled,
                        &mut self.scenario_rng,
                    )?;
                } else {
                    self.ore_growth_state.native_tiberium.classes[class_idx]
                        .growth_bitmap
                        .remove(&(entry.rx, entry.ry));
                    stats.full_clears += 1;
                }
            } else {

                stats.stale_entries += 1;
            }

            processed += 1;
            if actual_attempts <= processed {
                break;
            }
            pending = self.ore_growth_state.native_tiberium.classes[class_idx]
                .growth
                .pop_root();
            if pending.is_some() {
                stats.popped_entries += 1;
            }
        }

        Ok(stats)
    }

    pub(crate) fn tick_native_spread_driver(
        &mut self,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
    ) -> Result<NativeSpreadProcessStats, RuntimeOverlayError> {
        let tiberium_types = &rules.tiberium_types;
        let current_frame = self.session.binary_frame();
        let growth_enabled = self.ore_growth_config.grows();

        if !growth_enabled {
            return Ok(NativeSpreadProcessStats::default());
        }
        let due_ids = DueTypeIds::collect(
            &self.ore_growth_state.native_tiberium.classes,
            current_frame as i32,
            |class, frame| class.spread_timer.expired(frame),
        );
        let mut stats = NativeSpreadProcessStats::default();
        for &type_id in due_ids.as_slice() {
            stats.add(self.process_native_spread_for_type_with_placement(
                type_id,
                rules,
                overlay_registry,
            )?);
            if let (Some(class), Some(ty)) = (
                self.ore_growth_state
                    .native_tiberium
                    .classes
                    .get_mut(type_id.0 as usize),
                tiberium_types.get(type_id),
            ) {

                class.spread_timer = CdTimer::started(current_frame as i32, ty.spread);
            }
        }
        Ok(stats)
    }

    pub(crate) fn process_native_spread_for_type_with_placement(
        &mut self,
        type_id: TiberiumTypeId,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
    ) -> Result<NativeSpreadProcessStats, RuntimeOverlayError> {
        let tiberium_types = &rules.tiberium_types;
        let spread_enabled = self.ore_growth_config.spreads();

        let Some(ty) = tiberium_types.get(type_id) else {
            return Ok(NativeSpreadProcessStats::default());
        };
        let class_idx = type_id.0 as usize;
        if self
            .ore_growth_state
            .native_tiberium
            .classes
            .get(class_idx)
            .is_none()
        {
            return Ok(NativeSpreadProcessStats::default());
        };

        if self.ore_growth_state.native_tiberium.classes[class_idx]
            .spread
            .is_empty()
            || !native_percentage_drives(ty.spread_percentage_bits)
        {
            return Ok(NativeSpreadProcessStats::default());
        }

        let batch = native_processor_batch(
            self.ore_growth_state.native_tiberium.classes[class_idx]
                .spread
                .len(),
            ty.spread_percentage_bits,
            SPREAD_BATCH_MIN,
            SPREAD_BATCH_MAX,
        );
        let budget = signed_abs_mod_plus_one(self.scenario_rng.next_u32(), batch);
        let mut stats = NativeSpreadProcessStats {
            processor_calls: 1,
            budget_rng_draws: 1,
            requested_budget: budget.max(0) as u32,
            ..NativeSpreadProcessStats::default()
        };

        {
            let class = &self.ore_growth_state.native_tiberium.classes[class_idx];
            let heap_count = class.spread.len() as i64;
            if i64::from(class.spread.capacity()) - SPREAD_PROCESSOR_REBUILD_SLACK < heap_count {
                let cells = native_rebuild_cells(
                    self.ore_growth_state.native_rect,
                    self.overlay_grid
                        .as_ref()
                        .expect("ore driver has a live grid"),
                );
                let occupied_cells = native_occupied_cells(
                    self.terrain_objects.spawning_cells(),
                    self.resolved_terrain
                        .as_ref()
                        .map(|terrain| {
                            NewTiberiumAdmission::runtime(
                                terrain,
                                TiberiumPlacementObjectContext::new(
                                    &self.substrate.entities,
                                    &self.substrate.occupancy,
                                    &self.substrate.raw_cell_occupation,
                                    rules,
                                    &self.interner,
                                    self.terrain_objects.cell_index(),
                                ),
                            )
                        })
                        .map(|admission| admission.live_objects().object_view()),
                );
                self.ore_growth_state.rebuild_spread_queue_for_type(
                    type_id,
                    self.overlay_grid
                        .as_ref()
                        .expect("ore driver has a live grid"),
                    overlay_registry,
                    tiberium_types,
                    self.resolved_terrain.as_ref(),
                    &occupied_cells,
                    spread_enabled,
                    &cells,
                )?;
            }
        }

        let mut pending = self.ore_growth_state.native_tiberium.classes[class_idx]
            .spread
            .pop_root();
        if pending.is_some() {
            stats.popped_entries += 1;
        }
        if budget < 1 {
            return Ok(stats);
        }
        let mut processed_sources: i32 = 0;
        while let Some(entry) = pending.take() {
            let valid_targets = count_native_spread_targets(
                self.overlay_grid
                    .as_ref()
                    .expect("ore driver has a live grid"),
                self.terrain_objects.spawning_cells(),
                self.resolved_terrain.as_ref().map(|terrain| {
                    NewTiberiumAdmission::runtime(
                        terrain,
                        TiberiumPlacementObjectContext::new(
                            &self.substrate.entities,
                            &self.substrate.occupancy,
                            &self.substrate.raw_cell_occupation,
                            rules,
                            &self.interner,
                            self.terrain_objects.cell_index(),
                        ),
                    )
                }),
                entry.rx,
                entry.ry,
            );
            if valid_targets == 0 {
                self.ore_growth_state.native_tiberium.classes[class_idx]
                    .spread_bitmap
                    .remove(&(entry.rx, entry.ry));
                stats.zero_target_entries += 1;
                stats.bitmap_clears += 1;

                pending = self.ore_growth_state.native_tiberium.classes[class_idx]
                    .spread
                    .pop_root();
                if pending.is_some() {
                    stats.popped_entries += 1;
                }
                continue;
            }

            stats.spread_calls += 1;
            processed_sources += 1;

            if spread_tiberium(
                self,
                rules,
                overlay_registry,
                (entry.rx, entry.ry),
                false,
                None,
            )?
            .is_some()
            {
                stats.placed_entries += 1;
            }

            if valid_targets > 1 {
                let class = &mut self.ore_growth_state.native_tiberium.classes[class_idx];
                class.spread.push(NativeTiberiumQueueEntry {
                    rx: entry.rx,
                    ry: entry.ry,
                    priority_bits: 0.0f32.to_bits(),
                });
                class.spread_bitmap.insert((entry.rx, entry.ry));
                stats.reinserted_entries += 1;
            }

            if budget <= processed_sources {
                break;
            }
            pending = self.ore_growth_state.native_tiberium.classes[class_idx]
                .spread
                .pop_root();
            if pending.is_some() {
                stats.popped_entries += 1;
            }
        }

        Ok(stats)
    }
}

impl OreGrowthState {
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_native_growth_for_type_with_placement(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<TiberiumPlacementObjectContext<'_>>,
        rng: &mut SimRng,
        current_frame: u32,
        growth_enabled: bool,
        spread_enabled: bool,
        dirty_cells: Option<&mut crate::sim::dirty_cells::DirtyCells>,
    ) -> NativeGrowthProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission: resolved_terrain
                .zip(live_objects)
                .map(|(terrain, objects)| NewTiberiumAdmission::runtime(terrain, objects)),
            live_objects: live_objects.map(|objects| objects.object_view()),
            rng,
            binary_frame: current_frame,
            growth_enabled,
            spread_enabled,
            dirty_cells,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                sim.process_native_growth_for_type_with_placement(type_id, rules, registry)
            },
        )
        .expect("valid queue fixture")
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_native_growth_driver(
        &mut self,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<TiberiumPlacementObjectContext<'_>>,
        rng: &mut SimRng,
        current_frame: u32,
        growth_enabled: bool,
        spread_enabled: bool,
        tiberium_grows_flag: bool,
        dirty_cells: Option<&mut crate::sim::dirty_cells::DirtyCells>,
    ) -> NativeGrowthProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission: resolved_terrain
                .zip(live_objects)
                .map(|(terrain, objects)| NewTiberiumAdmission::runtime(terrain, objects)),
            live_objects: live_objects.map(|objects| objects.object_view()),
            rng,
            binary_frame: current_frame,
            growth_enabled,
            spread_enabled,
            dirty_cells,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                *sim.ore_growth_config =
                    OreGrowthConfig::for_test(growth_enabled, spread_enabled, tiberium_grows_flag);
                sim.tick_native_growth_driver(rules, registry)
            },
        )
        .expect("valid queue fixture")
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_native_growth_for_type(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        rng: &mut SimRng,
        current_frame: u32,
        spread_enabled: bool,
    ) -> NativeGrowthProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission: None,
            live_objects: None,
            rng,
            binary_frame: current_frame,
            growth_enabled: true,
            spread_enabled,
            dirty_cells: None,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                *sim.ore_growth_config = OreGrowthConfig::for_test(true, spread_enabled, false);
                sim.process_native_growth_for_type_with_placement(type_id, rules, registry)
            },
        )
        .expect("valid queue fixture")
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_native_spread_driver(
        &mut self,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<TiberiumPlacementObjectContext<'_>>,
        rng: &mut SimRng,
        current_frame: u32,
        growth_enabled: bool,
        spread_enabled: bool,
        dirty_cells: Option<&mut crate::sim::dirty_cells::DirtyCells>,
    ) -> NativeSpreadProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission: resolved_terrain
                .zip(live_objects)
                .map(|(terrain, objects)| NewTiberiumAdmission::runtime(terrain, objects)),
            live_objects: live_objects.map(|objects| objects.object_view()),
            rng,
            binary_frame: current_frame,
            growth_enabled,
            spread_enabled,
            dirty_cells,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                *sim.ore_growth_config =
                    OreGrowthConfig::for_test(growth_enabled, spread_enabled, false);
                sim.tick_native_spread_driver(rules, registry)
            },
        )
        .expect("valid queue fixture")
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_native_spread_for_type_with_placement(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        new_cell_admission: Option<NewTiberiumAdmission<'_>>,
        rng: &mut SimRng,
        current_frame: u32,
        spread_enabled: bool,
        dirty_cells: Option<&mut crate::sim::dirty_cells::DirtyCells>,
    ) -> NativeSpreadProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission,
            live_objects: new_cell_admission
                .map(|admission| admission.live_objects().object_view()),
            rng,
            binary_frame: current_frame,
            growth_enabled: true,
            spread_enabled,
            dirty_cells,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                *sim.ore_growth_config = OreGrowthConfig::for_test(true, spread_enabled, false);
                sim.process_native_spread_for_type_with_placement(type_id, rules, registry)
            },
        )
        .expect("valid queue fixture")
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use crate::map::entities::EntityCategory;
    use crate::map::overlay::OverlayEntry;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::rules::ini_parser::IniFile;
    use crate::rules::overlay_types::OverlayTypeRegistry;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::tiberium_type::{TiberiumTypeId, TiberiumTypeRegistry};
    use crate::sim::entity_store::EntityStore;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::StringInterner;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::occupancy::{CellListInsertion, OccupancyGrid, RawCellOccupationGrid};
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::rng::SimRng;

    fn make_state(width: u16, height: u16) -> OreGrowthState {
        OreGrowthState::new(width, height)
    }

    fn flat_clear_resolved_grid(width: u16, height: u16) -> ResolvedTerrainGrid {
        use crate::map::resolved_terrain::test_retail_clear_speed_costs;
        crate::map::resolved_terrain::test_grid(width, height, |rx, ry| ResolvedTerrainCell {
            allows_tiberium: true,
            speed_costs: test_retail_clear_speed_costs(),
            base_speed_costs: test_retail_clear_speed_costs(),
            ..crate::map::resolved_terrain::test_loader_clear_cell(rx, ry)
        })
    }

    fn tiberium_rebuild_fixture() -> (IniFile, OverlayTypeRegistry, TiberiumTypeRegistry) {
        let mut text = String::from(
            "\
[Tiberiums]
0=Riparius
1=Cruentus
2=Vinifera

[Riparius]
Image=1
Value=25
Growth=2200
GrowthPercentage=.06
Spread=2200
SpreadPercentage=.06

[Cruentus]
Image=2
Value=50
Growth=10000
GrowthPercentage=0
Spread=10000
SpreadPercentage=0

[Vinifera]
Image=3
Value=25
Growth=2200
GrowthPercentage=.06
Spread=2200
SpreadPercentage=.06

[OverlayTypes]
",
        );
        let mut tiberium_names = Vec::new();
        for raw_key in (1..=149).filter(|key| *key != 40 && *key != 41) {
            let name = match raw_key {
                28..=39 => format!("GEM{:02}", raw_key - 27),
                105..=124 => format!("TIB{:02}", raw_key - 104),
                130..=149 => format!("TIB2_{:02}", raw_key - 129),
                _ => format!("FILL{raw_key:03}"),
            };
            text.push_str(&format!("{raw_key}={name}\n"));
            if name.starts_with("TIB") || name.starts_with("GEM") {
                tiberium_names.push(name);
            }
        }
        for name in tiberium_names {
            text.push_str(&format!("[{name}]\nTiberium=yes\n"));
        }
        let ini = IniFile::from_str(&text);
        let overlay_registry = OverlayTypeRegistry::from_ini(&ini, None);
        let tiberium_types = TiberiumTypeRegistry::from_ini(&ini);
        (ini, overlay_registry, tiberium_types)
    }

    #[test]
    fn growth_queue_priority_uses_signed_abs_raw_modulo() {
        assert_eq!(growth_queue_priority_delay(0), 0);
        assert_eq!(growth_queue_priority_delay(0xFFFF_FFFF), 1);
        assert_eq!(growth_queue_priority_delay(51), 1);

        assert_eq!(growth_queue_priority_delay(0x8000_0000), -48);
        assert_eq!(growth_queue_priority(100, 0x8000_0000), 52.0);
        assert_eq!(processor_reinsert_priority(100, 0x8000_0000), 148.0);
        assert_eq!(processor_reinsert_priority(100, 51), 101.0);
        assert_eq!(signed_abs_mod_plus_one(0x8000_0000, 5), -2);
        assert_eq!(signed_abs_mod_plus_one(0xFFFF_FFFB, 5), 1);
        assert_eq!(signed_abs_mod_plus_one(7, 5), 3);
    }

    #[test]
    fn native_tiberium_shell_hashes_timers_heaps_and_bitmaps() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::Hasher;

        let mut base = make_state(20, 20);
        base.reset_native_tiberium_classes(1, 10);

        let mut changed = base.clone();
        let class = &mut changed.native_tiberium.classes[0];
        class.growth_timer = CdTimer::started(class.growth_timer.start_frame(), 2200);
        class.growth.push(NativeTiberiumQueueEntry {
            rx: 4,
            ry: 7,
            priority_bits: 0.0f32.to_bits(),
        });
        class.spread_bitmap.insert((5, 8));

        let mut base_hasher = DefaultHasher::new();
        base.hash_state(&mut base_hasher, false);
        let mut changed_hasher = DefaultHasher::new();
        changed.hash_state(&mut changed_hasher, false);

        assert_ne!(base_hasher.finish(), changed_hasher.finish());
    }

    #[test]
    fn native_tiberium_rebuild_seeds_growth_and_spread_from_overlay_cells() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let tib02 = overlay_registry.id_for_name("TIB02").expect("TIB02");
        let gem01 = overlay_registry.id_for_name("GEM01").expect("GEM01");
        let gem02 = overlay_registry.id_for_name("GEM02").expect("GEM02");
        let overlay_grid = OverlayGrid::from_overlay_entries(
            &[
                OverlayEntry {
                    rx: 5,
                    ry: 5,
                    overlay_id: tib01,
                    frame: 10,
                },
                OverlayEntry {
                    rx: 6,
                    ry: 5,
                    overlay_id: tib02,
                    frame: 11,
                },
                OverlayEntry {
                    rx: 5,
                    ry: 6,
                    overlay_id: gem01,
                    frame: 0,
                },
                OverlayEntry {
                    rx: 6,
                    ry: 6,
                    overlay_id: gem02,
                    frame: 1,
                },
            ],
            8,
            8,
        );
        let mut state = make_state(8, 8);

        let stats = state
            .rebuild_native_tiberium_queues_from_overlays(
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                true,
                true,
                77,
                (8, 8),
            )
            .expect("valid native image fixture");

        assert_eq!(
            stats,
            NativeTiberiumRebuildStats {
                growth_entries: 1,
                spread_entries: 2,
            }
        );
        let native = state.native_tiberium_state();
        let riparius = &native.classes[TiberiumTypeId(0).0 as usize];
        let cruentus = &native.classes[TiberiumTypeId(1).0 as usize];
        assert_eq!(riparius.growth.len(), 1, "data 11 does not grow");
        assert_eq!(riparius.spread.len(), 2, "data 10 and 11 spread");
        assert_eq!(
            cruentus.growth.len(),
            0,
            "a zero GrowthPercentage fails the CanGrowTiberium 1e-05 gate"
        );
        assert_eq!(
            cruentus.spread.len(),
            0,
            "a zero SpreadPercentage fails the CanSpreadTiberium 1e-05 gate"
        );
        assert!(
            riparius
                .growth
                .iter_heap()
                .all(|entry| entry.priority_bits == 0.0f32.to_bits())
        );
        assert_eq!(riparius.growth_bitmap.len(), riparius.growth.len());
        assert_eq!(cruentus.spread_bitmap.len(), cruentus.spread.len());
    }

    #[test]
    fn native_queue_rebuild_classifies_nonzero_extra_variant_through_production_method() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib2_20 = overlay_registry.id_for_name("TIB2_20").expect("TIB2_20");
        assert_eq!(tib2_20, 146);
        let overlay_grid = OverlayGrid::from_overlay_entries(
            &[OverlayEntry {
                rx: 7,
                ry: 7,
                overlay_id: tib2_20,
                frame: 3,
            }],
            8,
            8,
        );
        let mut state = make_state(8, 8);

        let stats = state
            .rebuild_native_tiberium_queues_from_overlays(
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                true,
                false,
                77,
                (8, 8),
            )
            .expect("valid native image fixture");

        assert_eq!(
            stats,
            NativeTiberiumRebuildStats {
                growth_entries: 1,
                spread_entries: 0,
            }
        );
        for (class_index, class) in state.native_tiberium_state().classes.iter().enumerate() {
            if class_index == 2 {
                assert_eq!(class.growth.len(), 1);
                assert_eq!(
                    (
                        class.growth.heap_entry(0).unwrap().rx,
                        class.growth.heap_entry(0).unwrap().ry
                    ),
                    (7, 7)
                );
                assert_eq!(
                    class.growth.heap_entry(0).unwrap().priority_bits,
                    0.0f32.to_bits()
                );
                assert_eq!(class.growth_bitmap, BTreeSet::from([(7, 7)]));
            } else {
                assert!(class.growth.is_empty(), "wrong class {class_index}");
                assert!(class.growth_bitmap.is_empty(), "wrong class {class_index}");
            }
            assert!(class.spread.is_empty());
            assert!(class.spread_bitmap.is_empty());
        }
    }

    #[test]
    fn native_tiberium_rebuild_respects_basic_growth_and_source_object_gates() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let tib02 = overlay_registry.id_for_name("TIB02").expect("TIB02");
        let overlay_grid = OverlayGrid::from_overlay_entries(
            &[
                OverlayEntry {
                    rx: 5,
                    ry: 5,
                    overlay_id: tib01,
                    frame: 10,
                },
                OverlayEntry {
                    rx: 6,
                    ry: 5,
                    overlay_id: tib02,
                    frame: 10,
                },
            ],
            8,
            8,
        );
        let mut source_object_cells = BTreeSet::new();
        source_object_cells.insert((5, 5));
        let mut state = make_state(8, 8);

        let stats = state
            .rebuild_native_tiberium_queues_from_overlays(
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &source_object_cells,
                false,
                true,
                99,
                (8, 8),
            )
            .expect("valid native image fixture");

        assert_eq!(
            stats,
            NativeTiberiumRebuildStats {
                growth_entries: 0,
                spread_entries: 1,
            }
        );
        let riparius = &state.native_tiberium_state().classes[0];
        assert!(riparius.growth.is_empty());
        assert_eq!(riparius.spread.len(), 1);
        assert_eq!(
            (
                riparius.spread.heap_entry(0).unwrap().rx,
                riparius.spread.heap_entry(0).unwrap().ry
            ),
            (6, 5)
        );
    }

    #[test]
    fn native_tiberium_rebuild_clears_previous_native_queue_state() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let populated = OverlayGrid::from_overlay_entries(
            &[OverlayEntry {
                rx: 5,
                ry: 5,
                overlay_id: tib01,
                frame: 10,
            }],
            8,
            8,
        );
        let empty = OverlayGrid::new(8, 8);
        let mut state = make_state(8, 8);
        state
            .rebuild_native_tiberium_queues_from_overlays(
                &populated,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                true,
                true,
                1,
                (8, 8),
            )
            .expect("valid native image fixture");
        assert!(!state.native_tiberium_state().classes[0].growth.is_empty());

        let stats = state
            .rebuild_native_tiberium_queues_from_overlays(
                &empty,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                true,
                true,
                2,
                (8, 8),
            )
            .expect("valid native image fixture");

        assert_eq!(stats, NativeTiberiumRebuildStats::default());
        for class in &state.native_tiberium_state().classes {
            assert!(class.growth.is_empty());
            assert!(class.spread.is_empty());
            assert!(class.growth_bitmap.is_empty());
            assert!(class.spread_bitmap.is_empty());
            assert_eq!(class.growth_timer, CdTimer::started(2, 0));
            assert_eq!(class.spread_timer, CdTimer::started(2, 0));
        }
    }

    #[test]
    fn native_add_to_growth_queue_allows_duplicates_and_rejects_density_11_without_rng() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(1, 1, tib01, 3);
        overlay_grid.place_overlay(2, 1, tib01, 11);
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        let mut rng = SimRng::new(1);
        let mut expected_after_accepts = rng.clone();
        expected_after_accepts.next_u32();
        expected_after_accepts.next_u32();

        let first = state
            .add_native_growth_queue_cell(
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                true,
                TiberiumTypeId(0),
                1,
                1,
                100,
                &mut rng,
            )
            .expect("valid native image fixture");
        let second = state
            .add_native_growth_queue_cell(
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                true,
                TiberiumTypeId(0),
                1,
                1,
                100,
                &mut rng,
            )
            .expect("valid native image fixture");
        assert_eq!(
            rng.logical_state(),
            expected_after_accepts.logical_state(),
            "each accepted growth insertion consumes exactly one raw draw"
        );
        let before_reject = rng.state();
        let before_reject_logical = rng.logical_state();
        let rejected = state
            .add_native_growth_queue_cell(
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                true,
                TiberiumTypeId(0),
                2,
                1,
                100,
                &mut rng,
            )
            .expect("valid native image fixture");

        assert!(first.is_some());
        assert!(second.is_some());
        assert_eq!(
            state.native_tiberium_state().classes[0].growth.len(),
            2,
            "growth inserts are not deduped by bitmap"
        );
        assert_eq!(
            state.native_tiberium_state().classes[0].growth_bitmap.len(),
            1
        );
        assert_eq!(rejected, None);
        assert_eq!(
            rng.state(),
            before_reject,
            "density-11 rejection consumes no RNG"
        );
        assert_eq!(
            rng.logical_state(),
            before_reject_logical,
            "density-11 rejection preserves every logical RNG field"
        );
    }

    #[test]
    fn enqueue_growth_rebuilds_a_drained_heap_after_array_counter_threshold() {
        let (_, registry, types) = tiberium_rebuild_fixture();
        let mut grid = OverlayGrid::new(9, 9);
        grid.place_overlay(4, 4, registry.id_for_name("TIB01").unwrap(), 3);
        let mut state = make_state(9, 9);
        state.reset_native_tiberium_classes_for_rect((4, 4), types.len(), 10);
        let queue = &mut state.native_tiberium.classes[0].growth;
        for _ in 0..55 {
            queue.push(NativeTiberiumQueueEntry {
                rx: 3,
                ry: 3,
                priority_bits: 0,
            });
            queue.pop_root();
        }
        assert!(queue.is_empty());
        let mut rng = SimRng::new(1);
        state
            .add_native_growth_queue_cell(
                &grid,
                &registry,
                &types,
                None,
                true,
                TiberiumTypeId(0),
                4,
                4,
                100,
                &mut rng,
            )
            .expect("valid native image fixture");
        assert!(state.native_tiberium.classes[0].growth.array_len() < 55);
    }

    #[test]
    fn enqueue_spread_rebuilds_a_drained_heap_at_array_counter_threshold() {
        let (_, registry, types) = tiberium_rebuild_fixture();
        let mut grid = OverlayGrid::new(9, 9);
        grid.place_overlay(4, 4, registry.id_for_name("TIB01").unwrap(), 3);
        let mut state = make_state(9, 9);
        state.reset_native_tiberium_classes_for_rect((4, 4), types.len(), 10);
        let queue = &mut state.native_tiberium.classes[0].spread;
        for _ in 0..44 {
            queue.push(NativeTiberiumQueueEntry {
                rx: 3,
                ry: 3,
                priority_bits: 0,
            });
            queue.pop_root();
        }
        assert!(queue.is_empty());
        let mut rng = SimRng::new(1);
        state
            .add_native_spread_queue_cell(
                TiberiumTypeId(0),
                &grid,
                &registry,
                &types,
                None,
                &BTreeSet::new(),
                None,
                4,
                4,
                100,
                true,
                &mut rng,
            )
            .expect("valid native image fixture");
        assert!(state.native_tiberium.classes[0].spread.array_len() < 44);
    }

    #[test]
    fn native_growth_processor_zero_percentage_exits_without_rng() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let gem01 = overlay_registry.id_for_name("GEM01").expect("GEM01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(1, 1, gem01, 1);
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[1]
            .growth
            .push(NativeTiberiumQueueEntry {
                rx: 1,
                ry: 1,
                priority_bits: 0.0f32.to_bits(),
            });
        let mut rng = SimRng::new(7);
        let before = rng.state();

        let stats = state.process_native_growth_for_type(
            TiberiumTypeId(1),
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            None,
            &BTreeSet::new(),
            &mut rng,
            100,
            true,
        );

        assert_eq!(stats, NativeGrowthProcessStats::default());
        assert_eq!(rng.state(), before);
        assert_eq!(state.native_tiberium_state().classes[1].growth.len(), 1);
    }

    #[test]
    fn native_growth_processor_failed_growth_pop_still_clears_the_full_cell_flag() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(5, 5, tib01, 11);
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .growth
            .push(NativeTiberiumQueueEntry {
                rx: 5,
                ry: 5,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .growth_bitmap
            .insert((5, 5));
        let mut rng = SimRng::new(9);
        let mut expected_rng = rng.clone();
        expected_rng.next_u32();

        let stats = state.process_native_growth_for_type(
            TiberiumTypeId(0),
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            None,
            &BTreeSet::new(),
            &mut rng,
            100,
            true,
        );

        assert_eq!(overlay_grid.cell(5, 5).overlay_data, 11);
        assert_eq!(stats.popped_entries, 1);
        assert_eq!(stats.grown_entries, 0);
        assert_eq!(stats.reinserted_entries, 0);
        assert_eq!(stats.full_clears, 1);
        let class = &state.native_tiberium_state().classes[0];
        assert!(class.growth.is_empty());
        assert!(!class.growth_bitmap.contains(&(5, 5)));
        assert_eq!(
            rng.logical_state(),
            expected_rng.logical_state(),
            "only the attempts draw"
        );
    }

    #[test]
    fn native_growth_processor_drops_stale_entry_without_clearing_bitmap() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let mut overlay_grid = OverlayGrid::new(8, 8);
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .growth
            .push(NativeTiberiumQueueEntry {
                rx: 1,
                ry: 1,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .growth_bitmap
            .insert((1, 1));
        let mut rng = SimRng::new(3);

        let stats = state.process_native_growth_for_type(
            TiberiumTypeId(0),
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            None,
            &BTreeSet::new(),
            &mut rng,
            100,
            true,
        );

        assert_eq!(stats.processor_calls, 1);
        assert_eq!(stats.attempt_rng_draws, 1);
        assert_eq!(stats.popped_entries, 1);
        assert_eq!(stats.stale_entries, 1);
        assert!(state.native_tiberium_state().classes[0].growth.is_empty());
        assert!(
            state.native_tiberium_state().classes[0]
                .growth_bitmap
                .contains(&(1, 1)),
            "stale pop does not clear the growth bitmap"
        );
    }

    #[test]
    fn gsi_04_09_scheduled_growth_10_to_11_uses_shared_mutation_contract() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(1, 1, tib01, 10);
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .growth
            .push(NativeTiberiumQueueEntry {
                rx: 1,
                ry: 1,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .growth_bitmap
            .insert((1, 1));
        let mut rng = SimRng::new(5);
        let mut expected_rng = rng.clone();
        expected_rng.next_u32();
        let spread_priority_raw = expected_rng.next_u32();
        let mut dirty = crate::sim::dirty_cells::DirtyCells::default();

        let stats = state.tick_native_growth_driver(
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            None,
            &BTreeSet::new(),
            None,
            &mut rng,
            100,
            true,
            true,
            false,
            Some(&mut dirty),
        );

        assert_eq!(overlay_grid.cell(1, 1).overlay_data, 11);
        assert_eq!(stats.grown_entries, 1);
        assert_eq!(stats.full_clears, 1);
        assert_eq!(stats.spread_feed_calls, 1);
        assert_eq!(stats.spread_enqueued_entries, 1);
        assert!(state.native_tiberium_state().classes[0].growth.is_empty());
        assert!(
            !state.native_tiberium_state().classes[0]
                .growth_bitmap
                .contains(&(1, 1))
        );
        let spread_class = &state.native_tiberium_state().classes[0];
        assert_eq!(spread_class.spread.len(), 1);
        assert!(spread_class.spread_bitmap.contains(&(1, 1)));
        assert_eq!(
            spread_class.spread.heap_entry(0).unwrap().priority_bits,
            growth_queue_priority(100, spread_priority_raw).to_bits()
        );
        assert_eq!(dirty.tactical_for_test(), vec![(1, 1)]);
        assert!(
            dirty.radar().is_empty(),
            "existing growth does not dirty radar"
        );
        assert_eq!(dirty.radar_generation(), 0);
        assert_eq!(rng.logical_state(), expected_rng.logical_state());
    }

    #[test]
    fn gsi_09_04_growth_reload_is_chopped_growth_times_point_three_when_flag_set() {
        assert_eq!(native_growth_timer_reload(2200, true), 659);
        assert_eq!(native_growth_timer_reload(10000, true), 2999);
        assert_eq!(native_growth_timer_reload(2200, false), 2200);
        assert_eq!(native_growth_timer_reload(10000, false), 10000);
        assert_eq!(native_growth_timer_reload(0, true), 0);
        assert_eq!(native_growth_timer_reload(1, true), 0);

        assert_eq!(native_growth_timer_reload(10, true), 2);
    }

    #[test]
    fn gsi_09_04_growth_driver_uses_the_session_cadence() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let riparius = TiberiumTypeId(0);
        assert_eq!(tiberium_types.get(riparius).unwrap().growth, 2200);
        let run = |tiberium_grows_flag: bool| -> Vec<u32> {
            let mut overlay_grid = OverlayGrid::new(8, 8);
            let mut state = make_state(8, 8);
            state.reset_native_tiberium_classes(tiberium_types.len(), 0);
            let mut rng = SimRng::new(3);
            let mut fired = Vec::with_capacity(1400);
            for frame in 0..1400u32 {
                let before = state.native_tiberium_state().classes[0].growth_timer;
                state.tick_native_growth_driver(
                    &mut overlay_grid,
                    &overlay_registry,
                    &tiberium_types,
                    None,
                    &BTreeSet::new(),
                    None,
                    &mut rng,
                    frame,
                    true,
                    true,
                    tiberium_grows_flag,
                    None,
                );
                let after = state.native_tiberium_state().classes[0].growth_timer;
                if after != before || frame == 0 {
                    assert_eq!(after.start_frame(), frame as i32);
                    fired.push(frame);
                }
            }
            let interval = state.native_tiberium_state().classes[0]
                .growth_timer
                .duration();
            assert_eq!(
                interval,
                native_growth_timer_reload(2200, tiberium_grows_flag)
            );
            fired
        };

        assert_eq!(run(true), vec![0, 659, 1318]);
        assert_eq!(run(false), vec![0]);
    }

    #[test]
    fn gsi_09_04_config_resolves_flag_bits_from_the_session() {
        use crate::map::basic::BasicSection;
        use crate::sim::scenario_session::{ScenarioDescriptor, ScenarioSession};

        let basic = BasicSection::default();
        let skirmish = ScenarioSession::from_descriptor(&ScenarioDescriptor {
            rule_policy: crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            tiberium_grows_flag: true,
            tiberium_spreads_flag: true,
            ..ScenarioDescriptor::default()
        });
        let config = OreGrowthConfig::resolve(&basic, &skirmish);
        assert!(config.grows && config.spreads && config.tiberium_grows_flag);

        let campaign = ScenarioSession::from_descriptor(&ScenarioDescriptor {
            tiberium_grows_flag: true,
            ..ScenarioDescriptor::default()
        });
        let config = OreGrowthConfig::resolve(&basic, &campaign);
        assert!(config.grows && !config.spreads && config.tiberium_grows_flag);

        let basic_off = BasicSection {
            tiberium_growth_enabled: Some(false),
            ..BasicSection::default()
        };
        let config = OreGrowthConfig::resolve(&basic_off, &skirmish);
        assert!(!config.grows && config.spreads && config.tiberium_grows_flag);
    }

    #[test]
    fn native_growth_processor_reinserts_submax_cell_and_counts_spread_feed() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(1, 1, tib01, 3);
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .growth
            .push(NativeTiberiumQueueEntry {
                rx: 1,
                ry: 1,
                priority_bits: 0.0f32.to_bits(),
            });
        let mut rng = SimRng::new(9);

        let stats = state.process_native_growth_for_type(
            TiberiumTypeId(0),
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            None,
            &BTreeSet::new(),
            &mut rng,
            100,
            true,
        );

        assert_eq!(overlay_grid.cell(1, 1).overlay_data, 8);
        assert_eq!(stats.requested_attempts, 5);
        assert_eq!(stats.grown_entries, 5);
        assert_eq!(stats.reinserted_entries, 5);
        assert_eq!(stats.spread_feed_calls, 5);
        assert_eq!(stats.spread_enqueued_entries, 1);
        assert_eq!(state.native_tiberium_state().classes[0].growth.len(), 1);
        assert_eq!(state.native_tiberium_state().classes[0].spread.len(), 1);
        assert!(
            state.native_tiberium_state().classes[0]
                .growth_bitmap
                .contains(&(1, 1))
        );
    }

    #[test]
    fn native_growth_processor_skips_spread_feed_under_a_plain_terrain_object() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let rules_ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");
        let interner = StringInterner::default();
        let entities = EntityStore::new();
        let occupancy = OccupancyGrid::new();
        let raw_occupation = RawCellOccupationGrid::new();

        let run = |terrain_object_cells: &BTreeMap<(u16, u16), u64>| {
            let mut overlay_grid = OverlayGrid::new(8, 8);
            overlay_grid.place_overlay(5, 5, tib01, 3);
            let mut state = make_state(8, 8);
            state.reset_native_tiberium_classes(tiberium_types.len(), 10);
            state.native_tiberium.classes[0]
                .growth
                .push(NativeTiberiumQueueEntry {
                    rx: 5,
                    ry: 5,
                    priority_bits: 0.0f32.to_bits(),
                });
            let live_objects = TiberiumPlacementObjectContext::new(
                &entities,
                &occupancy,
                &raw_occupation,
                &rules,
                &interner,
                terrain_object_cells,
            );
            let mut rng = SimRng::new(9);
            let stats = state.process_native_growth_for_type_with_placement(
                TiberiumTypeId(0),
                &mut overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                Some(live_objects),
                &mut rng,
                100,
                true,
                true,
                None,
            );
            (overlay_grid.cell(5, 5).overlay_data, stats, state)
        };

        let (open_data, open_stats, open_state) = run(&BTreeMap::new());
        let open_class = &open_state.native_tiberium_state().classes[0];
        assert_eq!(open_data, 8);
        assert_eq!(open_stats.grown_entries, 5);
        assert_eq!(open_stats.reinserted_entries, 5);
        assert_eq!(open_stats.spread_feed_calls, 5);
        assert_eq!(open_stats.spread_enqueued_entries, 1);
        assert!(open_class.spread_bitmap.contains(&(5, 5)));
        assert_eq!(open_class.spread.len(), 1);

        let tree_cells = BTreeMap::from([((5u16, 5u16), 77u64)]);
        let (tree_data, tree_stats, tree_state) = run(&tree_cells);
        let tree_class = &tree_state.native_tiberium_state().classes[0];
        assert_eq!(tree_data, 8, "the tree does not stop growth");
        assert_eq!(tree_stats.grown_entries, 5);
        assert_eq!(tree_stats.reinserted_entries, 5);
        assert_eq!(
            tree_stats.spread_feed_calls, 5,
            "AddToSpreadQueue is still called and rejects inside"
        );
        assert_eq!(tree_stats.spread_enqueued_entries, 0);
        assert!(tree_class.growth_bitmap.contains(&(5, 5)));
        assert!(tree_class.spread.is_empty());
        assert!(!tree_class.spread_bitmap.contains(&(5, 5)));
    }

    #[test]
    fn native_add_to_spread_queue_dedupes_and_rejects_without_rng() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(1, 1, tib01, 3);
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        let mut rng = SimRng::new(11);

        let first = state
            .add_native_spread_queue_cell(
                TiberiumTypeId(0),
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                None,
                1,
                1,
                100,
                true,
                &mut rng,
            )
            .expect("valid native image fixture");
        let before_dedupe = rng.state();
        let second = state
            .add_native_spread_queue_cell(
                TiberiumTypeId(0),
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                None,
                1,
                1,
                100,
                true,
                &mut rng,
            )
            .expect("valid native image fixture");
        let disabled = state
            .add_native_spread_queue_cell(
                TiberiumTypeId(0),
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                None,
                1,
                1,
                100,
                false,
                &mut rng,
            )
            .expect("valid native image fixture");

        assert!(first.is_some());
        assert_eq!(second, None);
        assert_eq!(disabled, None);
        assert_eq!(rng.state(), before_dedupe);
        assert_eq!(state.native_tiberium_state().classes[0].spread.len(), 1);
        assert!(
            state.native_tiberium_state().classes[0]
                .spread_bitmap
                .contains(&(1, 1))
        );
    }

    fn block_all_neighbors_except(
        overlay_grid: &mut OverlayGrid,
        blocker_id: u8,
        source: (u16, u16),
        open: Option<(u16, u16)>,
    ) {
        for &(dx, dy) in &ADJACENT_OFFSETS {
            let cell = ((source.0 as i32 + dx) as u16, (source.1 as i32 + dy) as u16);
            if Some(cell) != open {
                overlay_grid.place_overlay(cell.0, cell.1, blocker_id, 0);
            }
        }
    }

    #[test]
    fn native_spread_processor_zero_target_entries_do_not_spend_budget() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let blocker = overlay_registry.id_for_name("GEM01").expect("GEM01");
        let mut overlay_grid = OverlayGrid::new(10, 10);
        overlay_grid.place_overlay(2, 2, tib01, 3);
        overlay_grid.place_overlay(7, 7, tib01, 3);
        block_all_neighbors_except(&mut overlay_grid, blocker, (2, 2), None);
        block_all_neighbors_except(&mut overlay_grid, blocker, (7, 7), Some((8, 7)));
        let mut state = make_state(10, 10);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .spread
            .push(NativeTiberiumQueueEntry {
                rx: 2,
                ry: 2,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .spread
            .push(NativeTiberiumQueueEntry {
                rx: 7,
                ry: 7,
                priority_bits: 1.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .spread_bitmap
            .insert((2, 2));
        state.native_tiberium.classes[0]
            .spread_bitmap
            .insert((7, 7));
        let mut rng = SimRng::new(12);
        let terrain = crate::sim::tiberium::test_support::flat_terrain(10, 10);
        let no_objects = crate::sim::tiberium::test_support::NoLiveObjects::new();

        let stats = state.process_native_spread_for_type_with_placement(
            TiberiumTypeId(0),
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            Some(&terrain),
            &BTreeSet::new(),
            Some(NewTiberiumAdmission::runtime(
                &terrain,
                no_objects.context(),
            )),
            &mut rng,
            200,
            true,
            None,
        );

        assert_eq!(stats.processor_calls, 1);
        assert_eq!(stats.zero_target_entries, 1);
        assert_eq!(stats.spread_calls, 1);
        assert_eq!(stats.popped_entries, 2);
        assert!(
            !state.native_tiberium_state().classes[0]
                .spread_bitmap
                .contains(&(2, 2))
        );
    }

    #[test]
    fn native_spread_processor_spreads_the_cells_current_type_for_a_stale_entry() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let vinifera = TiberiumTypeId(2);
        let tib2_01 = overlay_registry.id_for_name("TIB2_01").expect("TIB2_01");
        let blocker = overlay_registry.id_for_name("GEM01").expect("GEM01");
        let vinifera_variants = overlay_registry
            .flat_tiberium_variant_ids(tiberium_types.get(vinifera).expect("Vinifera"))
            .expect("Vinifera variants");
        let mut overlay_grid = OverlayGrid::new(10, 10);
        overlay_grid.place_overlay(5, 5, tib2_01, 3);
        block_all_neighbors_except(&mut overlay_grid, blocker, (5, 5), Some((6, 5)));
        let mut state = make_state(10, 10);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .spread
            .push(NativeTiberiumQueueEntry {
                rx: 5,
                ry: 5,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .spread_bitmap
            .insert((5, 5));
        let mut rng = SimRng::new(12);
        let before = rng.state();
        let terrain = crate::sim::tiberium::test_support::flat_terrain(10, 10);
        let no_objects = crate::sim::tiberium::test_support::NoLiveObjects::new();

        let stats = state.process_native_spread_for_type_with_placement(
            TiberiumTypeId(0),
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            Some(&terrain),
            &BTreeSet::new(),
            Some(NewTiberiumAdmission::runtime(
                &terrain,
                no_objects.context(),
            )),
            &mut rng,
            200,
            true,
            None,
        );

        assert_eq!(stats.popped_entries, 1);
        assert_eq!(stats.zero_target_entries, 0);
        assert_eq!(stats.spread_calls, 1);
        assert_ne!(rng.state(), before, "the spread drew its start direction");
        let placed = overlay_grid
            .cell(6, 5)
            .overlay_id
            .expect("spread landed on the open cell");
        assert!(
            vinifera_variants.contains(&placed),
            "the stale Riparius entry spread the cell's current Vinifera"
        );
        assert!(
            state.native_tiberium_state().classes[2]
                .growth_bitmap
                .contains(&(6, 5)),
            "the new cell joins Vinifera's growth queue"
        );
        assert!(
            !state.native_tiberium_state().classes[0]
                .growth_bitmap
                .contains(&(6, 5))
        );
    }

    #[test]
    fn gsi_04_09_scheduled_spread_uses_shared_new_placement_contract() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let blocker = overlay_registry.id_for_name("GEM01").expect("GEM01");
        let variants = overlay_registry
            .flat_tiberium_variant_ids(tiberium_types.get(TiberiumTypeId(0)).unwrap())
            .expect("Riparius variants");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(3, 3, tib01, 3);
        block_all_neighbors_except(&mut overlay_grid, blocker, (3, 3), Some((4, 3)));
        let terrain = flat_clear_resolved_grid(8, 8);
        let rules_ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");
        let interner = StringInterner::default();
        let entities = EntityStore::new();
        let occupancy = OccupancyGrid::new();
        let raw_occupation = RawCellOccupationGrid::new();
        let terrain_object_cells = BTreeMap::new();
        let live_objects = TiberiumPlacementObjectContext::new(
            &entities,
            &occupancy,
            &raw_occupation,
            &rules,
            &interner,
            &terrain_object_cells,
        );
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .spread
            .push(NativeTiberiumQueueEntry {
                rx: 3,
                ry: 3,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .spread_bitmap
            .insert((3, 3));
        let mut rng = SimRng::new(13);
        let mut expected_rng = rng.clone();
        expected_rng.next_u32();
        expected_rng.next_range_u32(8);
        let expected_overlay = variants[expected_rng.next_range_u32(12) as usize];
        let growth_priority_raw = expected_rng.next_u32();
        let mut dirty = crate::sim::dirty_cells::DirtyCells::default();

        let stats = state.tick_native_spread_driver(
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            Some(&terrain),
            &BTreeSet::new(),
            Some(live_objects),
            &mut rng,
            200,
            true,
            true,
            Some(&mut dirty),
        );

        assert_eq!(stats.spread_calls, 1);
        assert_eq!(stats.reinserted_entries, 0);
        assert!(state.native_tiberium_state().classes[0].spread.is_empty());
        assert!(
            state.native_tiberium_state().classes[0]
                .spread_bitmap
                .contains(&(3, 3))
        );
        assert_eq!(overlay_grid.cell(4, 3).overlay_data, 3);
        assert_eq!(overlay_grid.cell(4, 3).overlay_id, Some(expected_overlay));
        let class = &state.native_tiberium_state().classes[0];
        assert_eq!(class.growth.len(), 1);
        assert_eq!(
            (
                class.growth.heap_entry(0).unwrap().rx,
                class.growth.heap_entry(0).unwrap().ry
            ),
            (4, 3)
        );
        assert_eq!(
            class.growth.heap_entry(0).unwrap().priority_bits,
            growth_queue_priority(200, growth_priority_raw).to_bits(),
            "AddToGrowthQueue runs after Mark germination and before the final amount write"
        );
        assert!(class.growth_bitmap.contains(&(4, 3)));
        assert_eq!(dirty.radar(), vec![(4, 3)]);
        assert_eq!(dirty.radar_generation(), 1);
        assert_eq!(dirty.tactical_for_test(), vec![(4, 3)]);
        assert_eq!(rng.logical_state(), expected_rng.logical_state());
    }

    #[test]
    fn scheduled_spread_places_no_ore_under_a_landed_aircraft() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let blocker = overlay_registry.id_for_name("GEM01").expect("GEM01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(3, 3, tib01, 3);
        block_all_neighbors_except(&mut overlay_grid, blocker, (3, 3), Some((4, 3)));
        let terrain = flat_clear_resolved_grid(8, 8);
        let rules_ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");
        let interner = StringInterner::default();
        let entities = EntityStore::new();
        let occupancy = OccupancyGrid::new();
        let mut raw_occupation = RawCellOccupationGrid::new();
        raw_occupation.mark_ground(4, 3, crate::sim::occupancy::OBJECT_OCCUPATION_BIT);
        let terrain_object_cells = BTreeMap::new();
        let live_objects = TiberiumPlacementObjectContext::new(
            &entities,
            &occupancy,
            &raw_occupation,
            &rules,
            &interner,
            &terrain_object_cells,
        );
        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .spread
            .push(NativeTiberiumQueueEntry {
                rx: 3,
                ry: 3,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .spread_bitmap
            .insert((3, 3));
        let mut rng = SimRng::new(13);
        let mut expected_rng = rng.clone();
        expected_rng.next_u32();
        expected_rng.next_range_u32(8);
        expected_rng.next_range_u32(12);
        let growth_priority_raw = expected_rng.next_u32();
        let mut dirty = crate::sim::dirty_cells::DirtyCells::default();

        let stats = state.tick_native_spread_driver(
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            Some(&terrain),
            &BTreeSet::new(),
            Some(live_objects),
            &mut rng,
            200,
            true,
            true,
            Some(&mut dirty),
        );

        assert_eq!(stats.spread_calls, 1);
        assert_eq!(overlay_grid.cell(4, 3).overlay_id, None);
        assert_eq!(overlay_grid.cell(4, 3).overlay_data, 3);
        let class = &state.native_tiberium_state().classes[0];
        assert_eq!(class.growth.len(), 1);
        assert_eq!(
            class.growth.heap_entry(0).unwrap().priority_bits,
            growth_queue_priority(200, growth_priority_raw).to_bits(),
            "AddToGrowthQueue still runs after the refused Mark"
        );
        assert_eq!(dirty.radar(), vec![(4, 3)]);
        assert_eq!(dirty.tactical_for_test(), vec![(4, 3)]);
        assert_eq!(rng.logical_state(), expected_rng.logical_state());
    }

    #[test]
    fn gsi_04_09_scheduled_spread_rejects_visible_live_building_target() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let blocker = overlay_registry.id_for_name("GEM01").expect("GEM01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(3, 3, tib01, 3);
        block_all_neighbors_except(&mut overlay_grid, blocker, (3, 3), Some((4, 3)));
        let terrain = flat_clear_resolved_grid(8, 8);

        let rules_ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=100\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");
        let mut interner = StringInterner::default();
        let mut entities = EntityStore::new();
        let mut building = GameEntity::test_default_of_category(
            1,
            "GAPOWR",
            "Neutral",
            4,
            3,
            EntityCategory::Structure,
        );
        building.set_type_ref_for_test(interner.intern("GAPOWR"));
        entities.insert(building);
        let raw_occupation = RawCellOccupationGrid::new();
        let mut occupancy = OccupancyGrid::new();
        occupancy.add(
            4,
            3,
            1,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
        let terrain_object_cells = BTreeMap::new();
        let live_objects = TiberiumPlacementObjectContext::new(
            &entities,
            &occupancy,
            &raw_occupation,
            &rules,
            &interner,
            &terrain_object_cells,
        );

        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .spread
            .push(NativeTiberiumQueueEntry {
                rx: 3,
                ry: 3,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .spread_bitmap
            .insert((3, 3));
        let mut rng = SimRng::new(0x409);
        let mut expected_rng = rng.clone();
        expected_rng.next_u32();
        let mut dirty = crate::sim::dirty_cells::DirtyCells::default();

        let stats = state.tick_native_spread_driver(
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            Some(&terrain),
            &BTreeSet::new(),
            Some(live_objects),
            &mut rng,
            200,
            true,
            true,
            Some(&mut dirty),
        );

        assert_eq!(stats.processor_calls, 1);
        assert_eq!(stats.zero_target_entries, 1);
        assert_eq!(stats.spread_calls, 0);
        assert_eq!(overlay_grid.cell(4, 3).overlay_id, None);
        assert!(state.native_tiberium_state().classes[0].growth.is_empty());
        assert!(dirty.radar().is_empty());
        assert_eq!(dirty.radar_generation(), 0);
        assert!(dirty.tactical_for_test().is_empty());
        assert_eq!(rng.logical_state(), expected_rng.logical_state());
    }

    #[test]
    fn gsi_04_09_scheduled_spread_rejects_outside_playfield_target() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let blocker = overlay_registry.id_for_name("GEM01").expect("GEM01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(3, 3, tib01, 3);
        block_all_neighbors_except(&mut overlay_grid, blocker, (3, 3), Some((4, 3)));
        let mut terrain = flat_clear_resolved_grid(8, 8);
        terrain.cell_mut_for_test(4, 3).unwrap().outside_playfield = true;

        let rules_ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n",
        );
        let rules = RuleSet::from_ini(&rules_ini).expect("rules");
        let interner = StringInterner::default();
        let entities = EntityStore::new();
        let occupancy = OccupancyGrid::new();
        let raw_occupation = RawCellOccupationGrid::new();
        let terrain_object_cells = BTreeMap::new();
        let live_objects = TiberiumPlacementObjectContext::new(
            &entities,
            &occupancy,
            &raw_occupation,
            &rules,
            &interner,
            &terrain_object_cells,
        );

        let mut state = make_state(8, 8);
        state.reset_native_tiberium_classes(tiberium_types.len(), 10);
        state.native_tiberium.classes[0]
            .spread
            .push(NativeTiberiumQueueEntry {
                rx: 3,
                ry: 3,
                priority_bits: 0.0f32.to_bits(),
            });
        state.native_tiberium.classes[0]
            .spread_bitmap
            .insert((3, 3));
        let mut rng = SimRng::new(0x409);
        let mut expected_rng = rng.clone();
        expected_rng.next_u32();
        let mut dirty = crate::sim::dirty_cells::DirtyCells::default();

        let stats = state.tick_native_spread_driver(
            &mut overlay_grid,
            &overlay_registry,
            &tiberium_types,
            Some(&terrain),
            &BTreeSet::new(),
            Some(live_objects),
            &mut rng,
            200,
            true,
            true,
            Some(&mut dirty),
        );

        assert_eq!(stats.processor_calls, 1);
        assert_eq!(stats.zero_target_entries, 1);
        assert_eq!(stats.spread_calls, 0);
        assert_eq!(overlay_grid.cell(4, 3).overlay_id, None);
        assert!(state.native_tiberium_state().classes[0].growth.is_empty());
        assert!(dirty.radar().is_empty());
        assert_eq!(dirty.radar_generation(), 0);
        assert!(dirty.tactical_for_test().is_empty());
        assert_eq!(rng.logical_state(), expected_rng.logical_state());
    }

    fn entry(rx: u16, ry: u16, priority: f32) -> NativeTiberiumQueueEntry {
        NativeTiberiumQueueEntry {
            rx,
            ry,
            priority_bits: priority.to_bits(),
        }
    }

    #[test]
    fn native_queue_equal_priorities_pop_root_then_last_slot() {
        let mut queue = NativeTiberiumQueue::with_capacity(16);
        for (index, cell) in [(1u16, 1u16), (2, 1), (3, 1), (4, 1)]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                queue.push(entry(cell.0, cell.1, 0.0)),
                NativeQueueInsert::Heaped
            );
            assert_eq!(queue.len(), index + 1);
        }
        let popped: Vec<(u16, u16)> = std::iter::from_fn(|| queue.pop_root())
            .map(|entry| (entry.rx, entry.ry))
            .collect();
        assert_eq!(popped, vec![(1, 1), (4, 1), (3, 1), (2, 1)]);
        assert_eq!(queue.array_len(), 4, "the entry array is never compacted");
    }

    #[test]
    fn native_queue_orders_by_priority_with_heap_position_tie_breaks() {
        let mut queue = NativeTiberiumQueue::with_capacity(16);
        queue.push(entry(1, 1, 30.0));
        queue.push(entry(2, 1, 10.0));
        queue.push(entry(3, 1, 20.0));
        queue.push(entry(4, 1, 10.0));
        queue.push(entry(5, 1, 5.0));
        let heap_order: Vec<(u16, u16)> = queue.iter_heap().map(|e| (e.rx, e.ry)).collect();
        assert_eq!(heap_order, vec![(5, 1), (2, 1), (3, 1), (1, 1), (4, 1)]);
        let popped: Vec<(u16, u16)> = std::iter::from_fn(|| queue.pop_root())
            .map(|entry| (entry.rx, entry.ry))
            .collect();
        assert_eq!(popped, vec![(5, 1), (4, 1), (2, 1), (3, 1), (1, 1)]);
    }

    #[test]
    fn native_queue_over_capacity_insert_appends_to_the_array_only() {
        let mut queue = NativeTiberiumQueue::with_capacity(3);
        assert_eq!(queue.push(entry(1, 1, 0.0)), NativeQueueInsert::Heaped);
        assert_eq!(queue.push(entry(2, 1, 0.0)), NativeQueueInsert::Heaped);
        assert_eq!(queue.push(entry(3, 1, 0.0)), NativeQueueInsert::ArrayOnly);
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.array_len(), 3);
        assert_eq!(
            native_tiberium_queue_capacity((100, 100)),
            20_800,
            "FUN_0042B1F0: (H + 4) * W * 2"
        );
    }

    #[test]
    fn native_rebuild_seeds_in_cell_iterator_order() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let mut overlay_grid = OverlayGrid::new(8, 8);

        for cell in [(7u16, 7u16), (5, 5), (6, 5), (5, 6), (4, 6)] {
            overlay_grid.place_overlay(cell.0, cell.1, tib01, 3);
        }
        let mut state = make_state(8, 8);
        state
            .rebuild_native_tiberium_queues_from_overlays(
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &BTreeSet::new(),
                true,
                true,
                77,
                (8, 8),
            )
            .expect("valid native image fixture");
        let class = &state.native_tiberium_state().classes[0];
        let heap_order: Vec<(u16, u16)> = class
            .growth
            .iter_heap()
            .map(|entry| (entry.rx, entry.ry))
            .collect();
        assert_eq!(
            heap_order,
            vec![(4, 6), (5, 5), (5, 6), (6, 5), (7, 7)],
            "equal priorities keep the CellIterator insertion order"
        );
        assert_eq!(
            class.growth.capacity(),
            native_tiberium_queue_capacity((8, 8))
        );
        assert_eq!(state.native_rect(), (8, 8));
    }

    #[test]
    fn native_processor_batch_chops_the_x87_product() {
        let pct = 0.06f64.to_bits();
        assert_eq!(native_processor_batch(50, pct, 5, 50), 5);
        assert_eq!(native_processor_batch(100, pct, 5, 50), 5);
        assert_eq!(native_processor_batch(150, pct, 5, 50), 8);
        assert_eq!(native_processor_batch(175, pct, 5, 50), 10);
        assert_eq!(native_processor_batch(1000, pct, 5, 50), 50);
        assert_eq!(native_processor_batch(1000, pct, 5, 25), 25);
        assert_eq!(native_processor_batch(0, pct, 5, 50), 5);
    }

    #[test]
    fn native_processor_batch_clamps_the_ftol_low_dword() {
        let low_seven = 4_294_967_303.0f64.to_bits();
        assert_eq!(native_processor_batch(1, low_seven, 5, 50), 7);
        let negative_low = 2_147_483_664.0f64.to_bits();
        assert_eq!(native_processor_batch(1, negative_low, 5, 25), 5);
    }

    #[test]
    fn native_percentage_gates_compare_against_the_1e_minus_5_double() {
        let min = 0.00001f64.to_bits();
        assert_eq!(min, NATIVE_PERCENT_MIN_BITS);
        assert!(native_percentage_admits(min));
        assert!(!native_percentage_drives(min));
        assert!(!native_percentage_admits(0.000009f64.to_bits()));
        assert!(!native_percentage_admits(0.0f64.to_bits()));
        assert!(native_percentage_drives(0.00001001f64.to_bits()));
        assert!(native_percentage_drives(0.06f64.to_bits()));
    }

    #[test]
    fn native_spread_admission_rejects_occupied_source_cells() {
        let (_ini, overlay_registry, tiberium_types) = tiberium_rebuild_fixture();
        let tib01 = overlay_registry.id_for_name("TIB01").expect("TIB01");
        let mut overlay_grid = OverlayGrid::new(8, 8);
        overlay_grid.place_overlay(5, 5, tib01, 4);
        overlay_grid.place_overlay(6, 5, tib01, 4);
        let occupied = BTreeSet::from([(5u16, 5u16)]);
        let mut state = make_state(8, 8);
        let stats = state
            .rebuild_native_tiberium_queues_from_overlays(
                &overlay_grid,
                &overlay_registry,
                &tiberium_types,
                None,
                &occupied,
                true,
                true,
                77,
                (8, 8),
            )
            .expect("valid native image fixture");
        assert_eq!(
            stats,
            NativeTiberiumRebuildStats {
                growth_entries: 2,
                spread_entries: 1,
            }
        );
        let class = &state.native_tiberium_state().classes[0];
        assert_eq!(class.spread_bitmap, BTreeSet::from([(6, 5)]));
        assert_eq!(class.growth_bitmap, BTreeSet::from([(5, 5), (6, 5)]));

        let mut rng = SimRng::new(4);
        let before = rng.state();
        assert_eq!(
            state
                .add_native_spread_queue_cell(
                    TiberiumTypeId(0),
                    &overlay_grid,
                    &overlay_registry,
                    &tiberium_types,
                    None,
                    &occupied,
                    None,
                    5,
                    5,
                    100,
                    true,
                    &mut rng,
                )
                .expect("valid native image fixture"),
            None,
            "an occupied source is rejected before the priority draw"
        );
        assert_eq!(rng.state(), before);
    }
}
