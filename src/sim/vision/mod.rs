mod cell_reveal;
mod fog_objects;
pub use fog_objects::{FoggedDrawKind, FoggedDrawRecord, FrozenBuilding};
mod map_journal;
mod map_reveal;
pub(crate) use map_reveal::MapTransition;
mod planes;
use planes::PlaneWrite;
pub use planes::Planes;
mod reveal_viewers;
pub(crate) use reveal_viewers::RevealViewers;
mod shroud_knowledge;
pub use cell_reveal::SHROUD_EDGE_LUT;
#[cfg(test)]
pub(crate) use cell_reveal::tests::{
    assert_native_cell_history, native_map_cell_fixture,
};
use cell_reveal::{CellBounds, DummyVisibility, EdgeCells, MapCellEdgeCache, StaleFrames};
pub(crate) use cell_reveal::{ListedEdgeCells, MapCellNotification, MapRevealProjection};
use shroud_knowledge::ShroudKnowledge;
pub(crate) use shroud_knowledge::SightAdmission;
pub(crate) use shroud_knowledge::{SightFacts, SightRefreshTimers, SightSource};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::map::houses::HouseAllianceMap;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::ground_pose;
use crate::sim::pathfinding::PathGrid;

pub const FLAG_REVEALED: u8 = 0x01;

const FLAG_VISIBLE: u8 = 0x02;

pub const FLAG_GAP_COVERED: u8 = 0x04;

pub const FLAG_GAP_FOG: u8 = 0x08;

const FLAG_SUSTAINED_SIGHT: u8 = 0x10;

const FLAG_PENDING_GAP_CONCEAL: u8 = 0x20;
const FLAG_HOSTILE_GAP_PRESENT: u8 = 0x40;

const FLAG_EFFECTIVE_GAP_SIGHT: u8 = 0x80;

const GROUND_VISIBLE: u8 = 0x08;
const GROUND_OPEN: u8 = 0x10;

const PUBLISHED_FLAGS: u8 = FLAG_REVEALED
    | FLAG_VISIBLE
    | FLAG_GAP_COVERED
    | FLAG_SUSTAINED_SIGHT
    | FLAG_EFFECTIVE_GAP_SIGHT
    | FLAG_PENDING_GAP_CONCEAL
    | FLAG_HOSTILE_GAP_PRESENT
    | FLAG_GAP_FOG;

pub const MAX_SIGHT_RANGE: u16 = 10;

const LEPTONS_PER_HEIGHT_LEVEL: i32 = 104;

const CELL_HEIGHT_PX: i32 = crate::map::terrain::TILE_HEIGHT as i32;

const ELEVATION_SIGHT_PERCENT_PER_STEP: i32 = 10;

fn height_lift_px(height_leptons: i32) -> i32 {
    crate::util::native_x87::adjust_for_z_standard(height_leptons)
}

fn iso_height_shift_cells(height_leptons: i32) -> i32 {
    height_lift_px(height_leptons) / CELL_HEIGHT_PX
}

pub(crate) fn conceal_area_centre(coord: [i32; 3]) -> (i16, i16) {
    let shift = crate::util::native_x87::adjust_for_z_standard(coord[2]) / -30;
    (
        (coord[0].wrapping_add(shift.wrapping_shl(8)) / 256) as i16,
        (coord[1].wrapping_add(shift.wrapping_shl(8)) / 256) as i16,
    )
}

pub(crate) fn conceal_area_cells(coord: [i32; 3], radius: i32) -> Vec<(u16, u16)> {
    let (x, y) = conceal_area_centre(coord);
    let lower = (-2i32).wrapping_sub(radius);
    let upper = radius.wrapping_add(2);
    let squared_radius = radius.wrapping_add(1).wrapping_mul(radius.wrapping_add(1));
    let mut cells = Vec::new();
    for dx in lower..upper {
        for dy in lower..upper {
            if dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy)) < squared_radius {
                cells.push((
                    x.wrapping_add(dx as i16) as u16,
                    y.wrapping_add(dy as i16) as u16,
                ));
            }
        }
    }
    cells
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct OwnerVisibility {
    cells: Vec<u8>,
    width: u16,
    height: u16,

    ground_flags: Vec<u8>,

    shroud_knowledge: crate::util::synced::ChunkedVec<ShroudKnowledge>,
    map_cell_edge_cache: Vec<MapCellEdgeCache>,

    #[serde(skip)]
    edge_inputs_cache: crate::util::synced::DerivedCache<Vec<u16>>,
    dummy_visibility: DummyVisibility,

    #[serde(skip)]
    tracked: TrackedCells,

    #[serde(skip)]
    edge_cells: EdgeCells,

    #[serde(skip)]
    stale_frames: StaleFrames,
}

impl Clone for OwnerVisibility {
    fn clone(&self) -> Self {
        let mut copy = Self::default();
        copy.clone_from(self);
        copy
    }

    fn clone_from(&mut self, source: &Self) {
        let Self {
            cells,
            width,
            height,
            ground_flags,
            shroud_knowledge,
            map_cell_edge_cache,
            edge_inputs_cache,
            dummy_visibility,
            tracked,
            edge_cells,
            stale_frames,
        } = source;
        self.cells.clone_from(cells);
        self.width = *width;
        self.height = *height;
        self.ground_flags.clone_from(ground_flags);
        self.shroud_knowledge.clone_from(shroud_knowledge);
        self.map_cell_edge_cache.clone_from(map_cell_edge_cache);
        self.edge_inputs_cache.clone_from(edge_inputs_cache);
        self.dummy_visibility.clone_from(dummy_visibility);
        self.tracked.clone_from(tracked);
        self.edge_cells.clone_from(edge_cells);
        self.stale_frames.clone_from(stale_frames);
    }
}

impl OwnerVisibility {

    pub(super) fn sync_presentation_into(&mut self, mirror: &mut Self) {
        let Self {
            cells,
            width,
            height,
            ground_flags,
            shroud_knowledge,
            map_cell_edge_cache,
            edge_inputs_cache,
            dummy_visibility,
            tracked,
            edge_cells,
            stale_frames,
        } = self;
        mirror.cells.clone_from(cells);
        mirror.width = *width;
        mirror.height = *height;
        mirror.ground_flags.clone_from(ground_flags);
        shroud_knowledge.sync_into(&mut mirror.shroud_knowledge);
        mirror.map_cell_edge_cache.clone_from(map_cell_edge_cache);
        mirror.edge_inputs_cache.clone_from(edge_inputs_cache);
        mirror.dummy_visibility.clone_from(dummy_visibility);
        mirror.tracked.clone_from(tracked);
        mirror.edge_cells.clone_from(edge_cells);
        mirror.stale_frames.clone_from(stale_frames);
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    pub(crate) static VISIT_EVERY_CELL: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

pub(crate) fn visit_every_cell() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    return VISIT_EVERY_CELL.get();
    #[cfg(not(any(test, feature = "test-support")))]
    false
}

#[derive(Debug, Clone, Default)]
struct TrackedCells {
    complete: bool,

    transient: Vec<u32>,

    unground: Vec<u32>,

    cleared: Vec<u32>,
}

impl OwnerVisibility {

    pub fn new(width: u16, height: u16) -> Self {
        let len: usize = (width as usize) * (height as usize);
        Self {
            cells: vec![0u8; len],
            width,
            height,
            ground_flags: vec![0; len],
            shroud_knowledge: crate::util::synced::ChunkedVec::filled(
                ShroudKnowledge::default(),
                len,
            ),
            map_cell_edge_cache: vec![MapCellEdgeCache::default(); len],
            edge_inputs_cache: Default::default(),
            dummy_visibility: DummyVisibility::default(),

            tracked: TrackedCells {
                complete: true,
                ..TrackedCells::default()
            },
            edge_cells: EdgeCells::complete(),
            stale_frames: StaleFrames::current(len),
        }
    }

    fn index(&self, rx: u16, ry: u16) -> Option<usize> {
        if rx < self.width && ry < self.height {
            Some((ry as usize) * (self.width as usize) + (rx as usize))
        } else {
            None
        }
    }

    pub fn is_visible(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .is_some_and(|i| self.cells[i] & FLAG_VISIBLE != 0)
    }

    pub fn is_revealed(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .is_some_and(|i| self.cells[i] & FLAG_REVEALED != 0)
    }

    pub fn is_gap_covered(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .is_some_and(|i| self.cells[i] & FLAG_GAP_COVERED != 0)
    }

    pub fn is_gap_fog(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .is_some_and(|i| self.cells[i] & FLAG_GAP_FOG != 0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_visible(&mut self, rx: u16, ry: u16) {
        self.mark_sight(rx, ry);
        if let Some(index) = self.index(rx, ry) {
            self.shroud_knowledge[index].mark_visible_for_test();
            self.set_transient_visible(index);
            self.publish_knowledge(index);
        }
    }

    fn set_transient_visible(&mut self, index: usize) {
        self.shroud_knowledge[index].see_this_frame();
        self.tracked.transient.push(index as u32);
    }

    fn mark_sight(&mut self, rx: u16, ry: u16) {
        if let Some(i) = self.index(rx, ry) {
            self.set_ground_bits(i, self.ground_flags[i] | GROUND_VISIBLE | GROUND_OPEN);
            self.cells[i] |= FLAG_VISIBLE | FLAG_REVEALED;
        }
    }

    fn count_sources(&mut self, cells: &[(u16, u16)], local: bool, add: bool) {
        for &(x, y) in cells {
            let Some(index) = self.index(x, y) else {
                continue;
            };
            self.shroud_knowledge[index].count_source(local, add);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_all_visible(&mut self) {
        self.clear_every_cell();
        self.tracked.complete = false;
    }

    fn clear_frame_sight(&mut self) -> bool {
        if !self.tracked.complete || visit_every_cell() {
            self.clear_every_cell();
            return false;
        }
        for unground in 0..self.tracked.unground.len() {
            let index = self.tracked.unground[unground] as usize;
            if self.cells[index] & FLAG_VISIBLE != 0 {
                self.set_ground_bits(
                    index,
                    self.ground_flags[index] | GROUND_VISIBLE | GROUND_OPEN,
                );
            }
        }
        self.tracked.unground.clear();
        let mut transient = std::mem::take(&mut self.tracked.transient);
        for &index in &transient {
            self.shroud_knowledge[index as usize].end_frame_sight();
        }

        for &index in &transient {
            self.publish_knowledge(index as usize);
        }
        transient.clear();
        self.tracked.transient = transient;
        true
    }

    fn clear_every_cell(&mut self) {
        for knowledge in self.shroud_knowledge.iter_mut() {
            knowledge.end_frame_sight();
        }
        for index in 0..self.cells.len() {
            if self.cells[index] & FLAG_VISIBLE != 0 {
                self.set_ground_bits(
                    index,
                    self.ground_flags[index] | GROUND_VISIBLE | GROUND_OPEN,
                );
            }
            self.cells[index] &= !(FLAG_VISIBLE
                | FLAG_GAP_COVERED
                | FLAG_GAP_FOG
                | FLAG_SUSTAINED_SIGHT
                | FLAG_EFFECTIVE_GAP_SIGHT);
        }
        self.tracked.transient.clear();
        self.tracked.unground.clear();

        self.tracked.cleared.clear();
        self.tracked.complete = true;
        for index in 0..self.cells.len() {
            self.publish_knowledge(index);
        }
    }

    fn publish_knowledge(&mut self, index: usize) {
        let cell = &mut self.cells[index];
        let was_pending = *cell & FLAG_PENDING_GAP_CONCEAL != 0;
        *cell = *cell & !PUBLISHED_FLAGS | self.shroud_knowledge[index].published_flags();

        if *cell & FLAG_PENDING_GAP_CONCEAL != 0 && !was_pending {
            self.edge_cells.pending.push(index as u32);
        }
        if *cell & FLAG_VISIBLE != 0
            && self.ground_flags[index] & (GROUND_VISIBLE | GROUND_OPEN)
                != GROUND_VISIBLE | GROUND_OPEN
        {
            self.tracked.unground.push(index as u32);
        }
    }

    fn add_gap_cell(&mut self, index: usize) {
        if self.shroud_knowledge[index].add_gap() {
            self.set_ground_bits(
                index,
                self.ground_flags[index] & !(GROUND_VISIBLE | GROUND_OPEN),
            );
        }
        self.publish_knowledge(index);
    }

    fn remove_gap_cell(&mut self, index: usize, spy_sat_active: bool) {
        if self.shroud_knowledge[index].remove_gap(spy_sat_active) {
            self.set_ground_bits(
                index,
                self.ground_flags[index] | GROUND_VISIBLE | GROUND_OPEN,
            );
        }
        self.publish_knowledge(index);
    }

    fn count_friendly_gap_cell(&mut self, index: usize, active: bool) {
        self.shroud_knowledge[index].count_friendly_gap(active);
        self.publish_knowledge(index);
    }

    #[cfg(any(test, feature = "test-support"))]
    fn assert_tracked(&self) {
        if !self.tracked.complete {
            return;
        }
        let listed = |list: &[u32]| {
            let mut listed = vec![false; self.cells.len()];
            for &index in list {
                listed[index as usize] = true;
            }
            listed
        };
        let transient = listed(&self.tracked.transient);
        let unground = listed(&self.tracked.unground);
        for (index, (&cell, knowledge)) in self.cells.iter().zip(&self.shroud_knowledge).enumerate()
        {
            assert_eq!(
                cell & PUBLISHED_FLAGS,
                knowledge.published_flags(),
                "cell {index}: published bits"
            );
            assert!(
                !knowledge.transient_visible() || transient[index],
                "cell {index}: unlisted transient sight"
            );
            assert!(
                cell & FLAG_VISIBLE == 0
                    || self.ground_flags[index] & (GROUND_VISIBLE | GROUND_OPEN)
                        == GROUND_VISIBLE | GROUND_OPEN
                    || unground[index],
                "cell {index}: unlisted visible cell without ground bits"
            );
        }
    }

    pub fn cells(&self) -> &[u8] {
        &self.cells
    }

    pub fn cells_raw(&self) -> Vec<u8> {
        self.cells.to_vec()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn ground_flags_raw(&self) -> Vec<u8> {
        self.ground_flags.to_vec()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn shroud_knowledge_raw(&self) -> Vec<ShroudKnowledge> {
        self.shroud_knowledge.to_vec()
    }

    pub(crate) fn hash_cells(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.cells.hash(hasher);
        crate::util::state_hasher::hash_record_iter(
            self.shroud_knowledge.len(),
            self.shroud_knowledge.iter(),
            hasher,
            ShroudKnowledge::hash_record,
        );

        if self
            .shroud_knowledge
            .iter()
            .any(|cell| cell.friendly_gap_counter() != 0)
        {
            b"friendly-gap-counts-v1".hash(hasher);
            for cell in &self.shroud_knowledge {
                cell.friendly_gap_counter().hash(hasher);
            }
        }

        self.ground_flags.hash(hasher);
        self.hash_map_cell_edge_cache(hasher);
    }

    #[cfg(any(test, feature = "test-support"))]
    fn resized_preserving_state(&self, width: u16, height: u16) -> Self {
        let mut expanded = Self::new(width, height);
        expanded.dummy_visibility = self.dummy_visibility;
        for ry in 0..self.height.min(height) {
            for rx in 0..self.width.min(width) {
                let old = ry as usize * self.width as usize + rx as usize;
                let new = ry as usize * width as usize + rx as usize;
                expanded.cells[new] = self.cells[old];
                expanded.shroud_knowledge[new] =
                    self.shroud_knowledge.get(old).copied().unwrap_or_default();
                expanded.ground_flags[new] = self.ground_flags[old];
                expanded.map_cell_edge_cache[new] = self.map_cell_edge_cache[old];
            }
        }

        expanded.tracked.complete = false;
        expanded.edge_cells = EdgeCells::default();
        expanded.stale_frames = StaleFrames::default();
        expanded
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn merge_revealed_from(&mut self, other: &OwnerVisibility) {

        self.tracked.complete = false;

        if self.width == other.width && self.height == other.height {
            for (dst, src) in self.cells.iter_mut().zip(other.cells.iter()) {
                *dst |= *src & FLAG_REVEALED;
            }
        } else {
            let overlap_w: u16 = self.width.min(other.width);
            let overlap_h: u16 = self.height.min(other.height);
            for ry in 0..overlap_h {
                for rx in 0..overlap_w {
                    if other.is_revealed(rx, ry)
                        && let Some(i) = self.index(rx, ry)
                    {
                        self.cells[i] |= FLAG_REVEALED;
                    }
                }
            }
        }
    }
}

pub type FoggedObjectId = u64;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FoggedObjectFootprintRecord {
    pub id: FoggedObjectId,

    pub viewer: InternedId,
    pub source_entity_id: u64,

    pub occupied_cells: Vec<(u16, u16)>,
    #[serde(default)]
    pub drawing: Option<FrozenBuilding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub(crate) struct GapGeneratorSource {
    pub stable_id: u64,
    pub owner: InternedId,

    pub rx: u16,
    pub ry: u16,
    pub radius: i32,
}

#[derive(Clone, Copy)]
pub(crate) struct FireFog<'a> {
    pub(crate) alliances: &'a HouseAlliances,
    sensors_by_house: &'a BTreeMap<InternedId, Vec<i16>>,
    width: u16,
    height: u16,
}

impl FireFog<'_> {

    pub(crate) fn has_sensor_for_house(&self, house: InternedId, rx: u16, ry: u16) -> bool {
        sensor_counted(
            self.sensors_by_house,
            self.width,
            self.height,
            house,
            rx,
            ry,
        )
    }
}

fn sensor_counted(
    sensors_by_house: &BTreeMap<InternedId, Vec<i16>>,
    width: u16,
    height: u16,
    house: InternedId,
    rx: u16,
    ry: u16,
) -> bool {
    if rx >= width || ry >= height {
        return false;
    }
    let index = usize::from(ry) * usize::from(width) + usize::from(rx);
    sensors_by_house
        .get(&house)
        .and_then(|counters| counters.get(index))
        .is_some_and(|count| *count > 0)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FogState {
    width: u16,
    height: u16,
    by_owner: Planes,

    #[serde(skip)]
    border_geometry: BorderGeometry,
    #[serde(skip)]
    gap_geometry: GapGeometry,

    sight_admissions: BTreeMap<(u64, InternedId), SightAdmission>,

    sight_sources: BTreeMap<(u64, InternedId), SightSource>,

    alternate_sight_admissions: BTreeMap<(u64, InternedId), SightAdmission>,

    whole_map_revealed_owners: std::collections::BTreeSet<InternedId>,

    gap_sources: BTreeMap<InternedId, std::collections::BTreeSet<GapGeneratorSource>>,

    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    gap_source_inputs: BTreeMap<InternedId, std::collections::BTreeSet<GapGeneratorSource>>,

    #[serde(skip)]
    view_generation: u64,

    #[serde(default)]
    fogged_object_cells: BTreeMap<(InternedId, u16, u16), Vec<FoggedObjectId>>,

    #[serde(default)]
    fogged_objects: BTreeMap<FoggedObjectId, FoggedObjectFootprintRecord>,

    #[serde(default)]
    fogged_live_objects: std::collections::BTreeSet<(InternedId, u64)>,

    #[serde(default)]
    next_fogged_object_id: FoggedObjectId,

    #[serde(default)]
    sensors_by_house: BTreeMap<InternedId, Vec<i16>>,

    #[serde(default)]
    unit_sensor_centers: BTreeMap<u64, (u16, u16)>,

    #[serde(default)]
    disguise_detect_by_house: BTreeMap<InternedId, Vec<i16>>,

    #[serde(default)]
    cloaked_by_houses: Vec<u32>,

    #[serde(skip)]
    journal: Option<Box<map_journal::MapJournal>>,

    #[serde(skip)]
    reveal_cells: Vec<(u16, u16)>,

    #[serde(skip)]
    admitted_viewers: Vec<InternedId>,

    #[serde(skip)]
    spare_footprint: Vec<(u16, u16)>,
}

impl FogState {

    pub(crate) fn take_reveal_cells(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.reveal_cells)
    }

    pub(crate) fn restore_reveal_cells(&mut self, mut cells: Vec<(u16, u16)>) {
        cells.clear();
        self.reveal_cells = cells;
    }

    pub(crate) fn take_admitted_viewers(&mut self) -> Vec<InternedId> {
        std::mem::take(&mut self.admitted_viewers)
    }

    pub(crate) fn restore_admitted_viewers(&mut self, mut viewers: Vec<InternedId>) {
        viewers.clear();
        self.admitted_viewers = viewers;
    }

    pub(crate) fn take_footprint(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.spare_footprint)
    }

    pub(crate) fn recycle_footprint(&mut self, mut cells: Vec<(u16, u16)>) {
        if cells.capacity() > self.spare_footprint.capacity() {
            cells.clear();
            self.spare_footprint = cells;
        }
    }

    pub(crate) fn presentation_copy(&mut self, viewer: Option<InternedId>, reuse: Self) -> Self {
        let mine = |house: &InternedId| Some(*house) == viewer;
        let Self {
            by_owner: old,
            sensors_by_house: mut old_sensors,
            disguise_detect_by_house: mut old_disguise,
            cloaked_by_houses: mut cloaked_by_houses,
            ..
        } = reuse;

        let reuse_counts = |old: &mut BTreeMap<InternedId, Vec<i16>>,
                            live: &BTreeMap<InternedId, Vec<i16>>|
         -> BTreeMap<InternedId, Vec<i16>> {
            live.iter()
                .filter(|(house, _)| mine(house))
                .map(|(house, counts)| {
                    let mut kept = old.remove(house).unwrap_or_default();
                    kept.clone_from(counts);
                    (*house, kept)
                })
                .collect()
        };
        let sensors_by_house = reuse_counts(&mut old_sensors, &self.sensors_by_house);
        let disguise_detect_by_house =
            reuse_counts(&mut old_disguise, &self.disguise_detect_by_house);
        cloaked_by_houses.clone_from(&self.cloaked_by_houses);
        let mut by_owner = Planes::default();
        if let Some(viewer) = viewer
            && self.by_owner.contains_key(&viewer)
        {
            if old.keys().eq([&viewer]) {
                by_owner = old;
                let mirror = by_owner
                    .get_mut(&viewer)
                    .expect("the previous copy's plane");
                self.by_owner.sync_presentation_into(&viewer, mirror);
            } else {
                let mut mirror = OwnerVisibility::default();
                self.by_owner.sync_presentation_into(&viewer, &mut mirror);
                by_owner.insert(viewer, mirror);
            }
        }
        Self {
            width: self.width,
            height: self.height,
            by_owner,
            whole_map_revealed_owners: self
                .whole_map_revealed_owners
                .iter()
                .copied()
                .filter(mine)
                .collect(),
            view_generation: self.view_generation,
            fogged_object_cells: self
                .fogged_object_cells
                .iter()
                .filter(|((house, _, _), _)| mine(house))
                .map(|(key, ids)| (*key, ids.clone()))
                .collect(),
            fogged_objects: self
                .fogged_objects
                .iter()
                .filter(|(_, record)| mine(&record.viewer))
                .map(|(id, record)| (*id, record.clone()))
                .collect(),
            fogged_live_objects: self
                .fogged_live_objects
                .iter()
                .copied()
                .filter(|(house, _)| mine(house))
                .collect(),
            next_fogged_object_id: self.next_fogged_object_id,
            sensors_by_house,
            disguise_detect_by_house,
            cloaked_by_houses,
            ..Self::default()
        }
    }

    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            ..Self::default()
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn by_owner(&self) -> &Planes {
        &self.by_owner
    }

    pub(crate) fn defer_plane_writes(&mut self, kept: Vec<InternedId>) {
        self.by_owner.defer(kept);
    }

    pub(crate) fn settle_plane_writes(&mut self) {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::VISION);
        self.by_owner.settle();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn by_owner_mut_for_test(&mut self) -> &mut Planes {
        &mut self.by_owner
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_width_for_test(&mut self, value: u16) {
        self.width = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_height_for_test(&mut self, value: u16) {
        self.height = value;
    }

    pub(crate) fn ensure_viewer(&mut self, viewer: InternedId) {
        let (width, height) = (self.width, self.height);
        self.by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(width, height));
    }

    pub fn fogged_object_cells(&self) -> &BTreeMap<(InternedId, u16, u16), Vec<FoggedObjectId>> {
        &self.fogged_object_cells
    }

    pub fn fogged_objects(&self) -> &BTreeMap<FoggedObjectId, FoggedObjectFootprintRecord> {
        &self.fogged_objects
    }

    pub fn sensors_by_house(&self) -> &BTreeMap<InternedId, Vec<i16>> {
        &self.sensors_by_house
    }

    pub(crate) fn unit_sensor_center(&self, id: u64) -> Option<(u16, u16)> {
        self.unit_sensor_centers.get(&id).copied()
    }

    pub(crate) fn set_unit_sensor_center(&mut self, id: u64, cell: (u16, u16)) {
        self.unit_sensor_centers.insert(id, cell);
    }

    pub(crate) fn clear_unit_sensor_center(&mut self, id: u64) {
        self.unit_sensor_centers.remove(&id);
    }

    pub fn disguise_detect_by_house(&self) -> &BTreeMap<InternedId, Vec<i16>> {
        &self.disguise_detect_by_house
    }

    pub fn cloaked_by_houses(&self) -> &[u32] {
        &self.cloaked_by_houses
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn gap_sources(
        &self,
    ) -> &BTreeMap<InternedId, std::collections::BTreeSet<GapGeneratorSource>> {
        &self.gap_sources
    }

    pub(crate) fn plane_digests(&self) -> Vec<u64> {
        let grids: Vec<_> = self.by_owner.values().collect();
        let cells = usize::from(self.width) * usize::from(self.height) * grids.len();
        crate::sim::state_hasher::digests(&grids, cells >= 1 << 20, |grid, hasher| {
            grid.hash_cells(hasher)
        })
    }

    pub(crate) fn hash_state(&self, plane_digests: &[u64], hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.width.hash(hasher);
        self.height.hash(hasher);
        debug_assert_eq!(plane_digests.len(), self.by_owner.len());
        for (owner, digest) in self.by_owner.keys().zip(plane_digests) {
            owner.hash(hasher);
            digest.hash(hasher);
        }
        self.gap_sources.hash(hasher);
        self.hash_sight_admissions(hasher);
        self.hash_whole_map_reveal_state(hasher);
        b"fogged-object-footprints-v1".hash(hasher);
        self.next_fogged_object_id.hash(hasher);
        self.fogged_object_cells.hash(hasher);
        self.fogged_objects.hash(hasher);
        if !self.fogged_live_objects.is_empty() {
            b"fogged-live-objects-v1".hash(hasher);
            self.fogged_live_objects.hash(hasher);
        }
        self.sensors_by_house.hash(hasher);

        self.disguise_detect_by_house.hash(hasher);
        self.cloaked_by_houses.hash(hasher);
    }

    pub(crate) fn retain_sight_admission(
        &mut self,
        id: u64,
        viewer: InternedId,
        mut admission: SightAdmission,
        alternate: bool,
    ) {

        self.note_sight(id, viewer);
        admission.latched = true;
        self.adjust_sight_sources(viewer, &admission, true);
        let map = if alternate {
            &mut self.alternate_sight_admissions
        } else {
            &mut self.sight_admissions
        };
        let old = map.insert((id, viewer), admission);
        assert!(
            old.is_none_or(|old| !old.latched),
            "source already retained"
        );
    }

    pub(crate) fn source_sight(&self, id: u64, viewer: InternedId) -> Option<SightSource> {
        self.sight_sources.get(&(id, viewer)).copied()
    }

    pub(crate) fn source_sight_is_latched(&self, id: u64, viewer: InternedId) -> bool {
        self.sight_sources
            .get(&(id, viewer))
            .is_some_and(|source| source.latched)
    }

    pub(crate) fn retain_source_sight(
        &mut self,
        id: u64,
        viewer: InternedId,
        source_owner: InternedId,
        source: impl Into<SightSource>,
    ) -> bool {
        if self.source_sight_is_latched(id, viewer) {
            return false;
        }

        let mut source = source.into();
        source.owner = source_owner;
        self.note_sight(id, viewer);
        self.sight_sources.insert((id, viewer), source);
        true
    }

    pub(crate) fn clear_source_sight_latch(
        &mut self,
        id: u64,
        viewer: InternedId,
    ) -> Option<SightSource> {
        self.note_sight(id, viewer);
        let source = self.sight_sources.get_mut(&(id, viewer))?;
        if !source.latched {
            return None;
        }
        source.latched = false;
        Some(*source)
    }

    pub(crate) fn take_sight_admission(
        &mut self,
        id: u64,
        viewer: InternedId,
        alternate: bool,
    ) -> Option<SightAdmission> {
        self.note_sight(id, viewer);
        let map = if alternate {
            &mut self.alternate_sight_admissions
        } else {
            &mut self.sight_admissions
        };
        let admission = if alternate {
            map.remove(&(id, viewer))?
        } else {
            let retained = map.get_mut(&(id, viewer)).filter(|source| source.latched)?;
            retained.latched = false;

            SightAdmission {
                latched: retained.latched,
                owner: retained.owner,
                origin: retained.origin,
                radius: retained.radius,
                cells: std::mem::take(&mut retained.cells),
            }
        };
        self.adjust_sight_sources(viewer, &admission, false);
        Some(admission)
    }

    pub(crate) fn abandon_sight_admission(
        &mut self,
        id: u64,
        viewer: InternedId,
    ) -> Option<SightAdmission> {
        self.note_sight(id, viewer);
        self.sight_admissions.remove(&(id, viewer))
    }

    fn adjust_sight_sources(&mut self, viewer: InternedId, admission: &SightAdmission, add: bool) {
        let local = viewer == admission.owner;
        self.by_owner.write(
            viewer,
            (self.width, self.height),
            PlaneWrite::Sources { local, add },
            &admission.cells,
            None,
        );
    }

    pub(crate) fn source_sight_viewers(&self, id: u64) -> impl Iterator<Item = InternedId> + '_ {
        self.sight_sources
            .range(source_keys(id))
            .map(|(&(_, viewer), _)| viewer)
    }

    pub(crate) fn alternate_sight_viewers(&self, id: u64) -> Vec<InternedId> {
        self.alternate_sight_admissions
            .range(source_keys(id))
            .map(|(&(_, viewer), _)| viewer)
            .collect()
    }

    pub(crate) fn sight_is_latched(&self, id: u64, viewer: InternedId) -> bool {
        self.sight_admissions
            .get(&(id, viewer))
            .is_some_and(|source| source.latched)
    }

    pub(crate) fn forget_sight_source(&mut self, id: u64) {
        self.note_shared_write();
        while let Some((&key, _)) = self.sight_sources.range(source_keys(id)).next() {
            self.sight_sources.remove(&key);
        }
        for admissions in [
            &mut self.sight_admissions,
            &mut self.alternate_sight_admissions,
        ] {
            while let Some((&key, _)) = admissions.range(source_keys(id)).next() {
                admissions.remove(&key);
            }
        }
    }

    fn mark_sight_admission(
        by_owner: &mut Planes,
        (width, height): (u16, u16),
        viewer: InternedId,
        admission: &SightAdmission,
    ) {
        let vis = by_owner.get_or_insert_with(viewer, || OwnerVisibility::new(width, height));
        for &(x, y) in &admission.cells {
            let Some(index) = vis.index(x, y) else {
                continue;
            };
            vis.mark_sight(x, y);
            vis.publish_knowledge(index);
        }
    }

    pub(crate) fn mark_untracked_sight(
        &mut self,
        untracked: &std::collections::BTreeSet<InternedId>,
    ) {
        if untracked.is_empty() {
            return;
        }
        let size = (self.width, self.height);
        for (&(_, viewer), admission) in self
            .sight_admissions
            .iter()
            .filter(|&(&(_, viewer), source)| source.latched && untracked.contains(&viewer))
        {
            Self::mark_sight_admission(&mut self.by_owner, size, viewer, admission);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn sight_admission(&self, id: u64, viewer: InternedId) -> Option<&SightAdmission> {
        self.sight_admissions.get(&(id, viewer))
    }

    pub(crate) fn holds_alternate_sight(&self, id: u64, viewer: InternedId) -> bool {
        self.alternate_sight_admissions.contains_key(&(id, viewer))
    }

    pub(crate) fn hash_sight_admissions(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.sight_sources.is_empty() {
            b"client-sight-sources-v1".hash(hasher);
            self.sight_sources.hash(hasher);
        }
        self.sight_admissions.hash(hasher);
        if !self.alternate_sight_admissions.is_empty() {
            b"alternate-sight-admissions-v1".hash(hasher);
            self.alternate_sight_admissions.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn sight_admissions_for_test(&self) -> &BTreeMap<(u64, InternedId), SightAdmission> {
        &self.sight_admissions
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn sight_admissions_mut_for_test(
        &mut self,
    ) -> &mut BTreeMap<(u64, InternedId), SightAdmission> {
        &mut self.sight_admissions
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn alternate_sight_admissions_for_test(
        &self,
    ) -> &BTreeMap<(u64, InternedId), SightAdmission> {
        &self.alternate_sight_admissions
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn alternate_sight_admissions_mut_for_test(
        &mut self,
    ) -> &mut BTreeMap<(u64, InternedId), SightAdmission> {
        &mut self.alternate_sight_admissions
    }

    pub(crate) fn mark_cleared_cells(&mut self) {
        for (&viewer, vis) in self.by_owner.iter_mut() {
            if vis.tracked.cleared.is_empty() {
                continue;
            }
            let mut alternate: Vec<usize> = self
                .alternate_sight_admissions
                .iter()
                .filter(|&(&(_, alternate_viewer), _)| alternate_viewer == viewer)
                .flat_map(|(_, admission)| &admission.cells)
                .filter_map(|&(x, y)| vis.index(x, y))
                .collect();
            alternate.sort_unstable();
            let mut cleared = std::mem::take(&mut vis.tracked.cleared);
            for &index in &cleared {
                let index = index as usize;
                let knowledge = vis.shroud_knowledge[index];
                let sources =
                    u64::from(knowledge.local_sources()) + u64::from(knowledge.allied_sources());
                let alternates = alternate.partition_point(|&cell| cell <= index)
                    - alternate.partition_point(|&cell| cell < index);
                if sources > alternates as u64 {
                    let width = usize::from(vis.width);
                    vis.mark_sight((index % width) as u16, (index / width) as u16);
                    vis.publish_knowledge(index);
                }
            }
            cleared.clear();
            vis.tracked.cleared = cleared;
        }
    }

    pub(crate) fn clear_sight_latch(
        &mut self,
        stable_id: u64,
        preferred_viewer: InternedId,
    ) -> Option<SightAdmission> {
        let footprint = self
            .source_sight(stable_id, preferred_viewer)
            .map(|source| SightAdmission {
                latched: source.latched,
                owner: source.owner,
                origin: source.origin,
                radius: source.radius,
                cells: Vec::new(),
            })
            .or_else(|| {
                self.sight_admissions
                    .get(&(stable_id, preferred_viewer))
                    .cloned()
            });
        self.clear_source_sight_latch(stable_id, preferred_viewer);
        if self.sight_is_latched(stable_id, preferred_viewer) {
            if let Some(admission) = self.take_sight_admission(stable_id, preferred_viewer, false) {
                let viewer = preferred_viewer;
                if let Some(vis) = self.by_owner.get_mut(&viewer) {
                    for &(x, y) in &admission.cells {
                        if let Some(index) = vis.index(x, y) {
                            vis.publish_knowledge(index);
                        }
                    }
                }
            }
        }
        footprint
    }

    pub(crate) fn insert_frozen_building(
        &mut self,
        viewer: InternedId,
        source_entity_id: u64,
        occupied_cells: Vec<(u16, u16)>,
        drawing: FrozenBuilding,
    ) -> FoggedObjectId {
        self.insert_fogged_object(viewer, source_entity_id, occupied_cells, Some(drawing))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_fogged_object_footprint(
        &mut self,
        viewer: InternedId,
        source_entity_id: u64,
        occupied_cells: Vec<(u16, u16)>,
    ) -> FoggedObjectId {
        self.insert_fogged_object(viewer, source_entity_id, occupied_cells, None)
    }

    fn insert_fogged_object(
        &mut self,
        viewer: InternedId,
        source_entity_id: u64,
        occupied_cells: Vec<(u16, u16)>,
        drawing: Option<FrozenBuilding>,
    ) -> FoggedObjectId {
        self.note_shared_write();
        let id = self.next_fogged_object_id.max(1);
        self.next_fogged_object_id = id.wrapping_add(1);
        let record = FoggedObjectFootprintRecord {
            id,
            viewer,
            source_entity_id,
            occupied_cells,
            drawing,
        };
        for &(rx, ry) in &record.occupied_cells {
            self.fogged_object_cells
                .entry((viewer, rx, ry))
                .or_default()
                .push(id);
        }
        self.fogged_objects.insert(id, record);
        id
    }

    pub fn is_object_fogged(&self, viewer: InternedId, id: u64) -> bool {
        self.fogged_live_objects.contains(&(viewer, id))
    }

    pub(crate) fn set_object_fogged(&mut self, viewer: InternedId, id: u64, fogged: bool) {
        self.note_shared_write();
        if fogged {
            self.fogged_live_objects.insert((viewer, id));
        } else {
            self.fogged_live_objects.remove(&(viewer, id));
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_object_fogged_for_test(&mut self, viewer: InternedId, id: u64, fogged: bool) {
        self.set_object_fogged(viewer, id, fogged);
    }

    pub(crate) fn forget_fogged_live_object(&mut self, id: u64) {
        self.note_shared_write();
        self.fogged_live_objects
            .retain(|(_, candidate)| *candidate != id);
    }

    pub(crate) fn inherit_object_fog(&mut self, parent: u64, child: u64) {
        let viewers: Vec<_> = self
            .fogged_live_objects
            .iter()
            .filter_map(|&(viewer, id)| (id == parent).then_some(viewer))
            .collect();
        for viewer in viewers {
            self.set_object_fogged(viewer, child, true);
        }
    }

    pub fn clear_fogged_objects_at(
        &mut self,
        viewer: InternedId,
        rx: u16,
        ry: u16,
    ) -> Vec<FoggedObjectFootprintRecord> {
        self.note_shared_write();
        let Some(mut ids) = self.fogged_object_cells.remove(&(viewer, rx, ry)) else {
            return Vec::new();
        };
        let mut removed = Vec::with_capacity(ids.len());
        while let Some(id) = ids.pop() {
            let Some(record) = self.fogged_objects.remove(&id) else {
                continue;
            };
            for &(record_rx, record_ry) in &record.occupied_cells {
                if (record_rx, record_ry) == (rx, ry) {
                    continue;
                }
                if let Some(cell_ids) = self
                    .fogged_object_cells
                    .get_mut(&(viewer, record_rx, record_ry))
                {
                    cell_ids.retain(|candidate| *candidate != id);
                }
            }
            removed.push(record);
        }
        removed
    }

    pub fn reset_sensor_counts(&mut self) {
        self.note_shared_write();
        self.sensors_by_house.clear();
        self.unit_sensor_centers.clear();
        self.disguise_detect_by_house.clear();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_cloaked_by_houses(&mut self) {
        self.cloaked_by_houses.clear();
        self.cloaked_by_houses
            .resize(usize::from(self.width) * usize::from(self.height), 0);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cloaked_by_house(&mut self, house_index: u8, rx: u16, ry: u16) -> bool {
        let Some(word) = self.cloak_word_mut(rx, ry) else {
            return false;
        };
        let bit = 1_u32 << (u32::from(house_index) & 31);
        let changed = *word & bit == 0;
        *word |= bit;
        changed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_cloaked_by_house(&mut self, house_index: u8, rx: u16, ry: u16) -> bool {
        let Some(word) = self.cloak_word_mut(rx, ry) else {
            return false;
        };
        let bit = 1_u32 << (u32::from(house_index) & 31);
        let changed = *word & bit != 0;
        *word &= !bit;
        changed
    }

    pub fn is_cloaked_by_house(&self, house_index: u8, rx: u16, ry: u16) -> bool {
        let Some(word) = self.cloak_word(rx, ry) else {
            return false;
        };
        let bit = 1_u32 << (u32::from(house_index) & 31);
        word & bit != 0
    }

    fn cloak_word(&self, rx: u16, ry: u16) -> Option<u32> {
        if rx >= self.width || ry >= self.height {
            return None;
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        self.cloaked_by_houses.get(index).copied()
    }

    #[cfg(any(test, feature = "test-support"))]
    fn cloak_word_mut(&mut self, rx: u16, ry: u16) -> Option<&mut u32> {
        if rx >= self.width || ry >= self.height {
            return None;
        }
        let cell_count = usize::from(self.width) * usize::from(self.height);
        if self.cloaked_by_houses.len() != cell_count {
            self.reset_cloaked_by_houses();
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        self.cloaked_by_houses.get_mut(index)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn sensors_add_at(
        &mut self,
        house: InternedId,
        center: (u16, u16),
        radius: u16,
    ) -> Vec<(u16, u16)> {
        let touched: Vec<_> = self.sensor_circle_cells(center, radius).collect();
        for &(rx, ry) in &touched {
            self.increment_sensor_at(house, rx, ry);
        }
        touched
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn sensors_remove_at(
        &mut self,
        house: InternedId,
        center: (u16, u16),
        radius: u16,
    ) -> Vec<(u16, u16)> {
        let touched: Vec<_> = self.sensor_circle_cells(center, radius).collect();
        for &(rx, ry) in &touched {
            let _ = self.decrement_sensor_at_if_positive(house, rx, ry);
        }
        touched
    }

    pub(crate) fn sensor_circle_cells(
        &self,
        center: (u16, u16),
        radius: u16,
    ) -> impl Iterator<Item = (u16, u16)> + use<> {
        let radius = i32::from(radius);
        let (width, height) = (i32::from(self.width), i32::from(self.height));
        (-radius..radius)
            .flat_map(move |dy| (-radius..radius).map(move |dx| (dx, dy)))
            .filter(move |&(dx, dy)| dx * dx + dy * dy < radius * radius)
            .map(move |(dx, dy)| (i32::from(center.0) + dx, i32::from(center.1) + dy))
            .filter(move |&(x, y)| (0..width).contains(&x) && (0..height).contains(&y))
            .map(|(x, y)| (x as u16, y as u16))
    }

    fn sensor_counter_mut(&mut self, house: InternedId, rx: u16, ry: u16) -> &mut i16 {
        let cell_count = usize::from(self.width) * usize::from(self.height);
        let counters = self
            .sensors_by_house
            .entry(house)
            .or_insert_with(|| vec![0; cell_count]);
        if counters.len() != cell_count {
            counters.clear();
            counters.resize(cell_count, 0);
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        &mut counters[index]
    }

    pub fn increment_sensor_at(&mut self, house: InternedId, rx: u16, ry: u16) {
        let counter = self.sensor_counter_mut(house, rx, ry);
        *counter = counter.wrapping_add(1);
    }

    pub(crate) fn decrement_sensor_at_if_positive(
        &mut self,
        house: InternedId,
        rx: u16,
        ry: u16,
    ) -> bool {
        let counter = self.sensor_counter_mut(house, rx, ry);
        if *counter <= 0 {
            return false;
        }
        *counter = counter.wrapping_sub(1);
        true
    }

    pub(crate) fn decrement_sensor_at_unconditional(
        &mut self,
        house: InternedId,
        rx: u16,
        ry: u16,
    ) {
        let counter = self.sensor_counter_mut(house, rx, ry);
        *counter = counter.wrapping_sub(1);
    }

    pub fn has_sensor_for_house(&self, house: InternedId, rx: u16, ry: u16) -> bool {
        sensor_counted(
            &self.sensors_by_house,
            self.width,
            self.height,
            house,
            rx,
            ry,
        )
    }

    pub fn senses_object_for_house(
        &self,
        house: InternedId,
        entity: &crate::sim::game_entity::GameEntity,
    ) -> bool {
        let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
        let cell = |v| u16::try_from(crate::util::lepton::lepton_to_cell(v));
        match (cell(x), cell(y)) {
            (Ok(rx), Ok(ry)) => self.has_sensor_for_house(house, rx, ry),
            _ => false,
        }
    }

    pub(crate) fn fire_view<'a>(&'a self, alliances: &'a HouseAlliances) -> FireFog<'a> {
        FireFog {
            alliances,
            sensors_by_house: &self.sensors_by_house,
            width: self.width,
            height: self.height,
        }
    }

    fn disguise_detect_counter_mut(&mut self, house: InternedId, rx: u16, ry: u16) -> &mut i16 {
        let cell_count = usize::from(self.width) * usize::from(self.height);
        let counters = self
            .disguise_detect_by_house
            .entry(house)
            .or_insert_with(|| vec![0; cell_count]);
        if counters.len() != cell_count {
            counters.clear();
            counters.resize(cell_count, 0);
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        &mut counters[index]
    }

    pub fn disguise_detect_add_at(&mut self, house: InternedId, center: (u16, u16), radius: u16) {
        for (rx, ry) in self.sensor_circle_cells(center, radius) {
            let counter = self.disguise_detect_counter_mut(house, rx, ry);
            *counter = counter.wrapping_add(1);
        }
    }

    pub fn disguise_detect_remove_at(
        &mut self,
        house: InternedId,
        center: (u16, u16),
        radius: u16,
    ) {
        for (rx, ry) in self.sensor_circle_cells(center, radius) {
            let counter = self.disguise_detect_counter_mut(house, rx, ry);
            *counter = counter.wrapping_sub(1);
        }
    }

    pub fn detects_disguise_for_house(&self, house: InternedId, rx: u16, ry: u16) -> bool {
        if rx >= self.width || ry >= self.height {
            return false;
        }
        let index = usize::from(ry) * usize::from(self.width) + usize::from(rx);
        self.disguise_detect_by_house
            .get(&house)
            .and_then(|counters| counters.get(index))
            .is_some_and(|count| *count > 0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn draw_objects_cloaked(
        &self,
        current_player: Option<InternedId>,
        object_owner: InternedId,
        object_owner_index: u8,
        rx: u16,
        ry: u16,
    ) -> bool {
        let Some(current_player) = current_player else {
            return false;
        };
        if !self.is_cloaked_by_house(object_owner_index, rx, ry) {
            return false;
        }
        current_player == object_owner || !self.has_sensor_for_house(current_player, rx, ry)
    }

    pub fn bump_view_generation(&mut self) {
        self.view_generation = self.view_generation.wrapping_add(1);
    }

    pub fn view_generation(&self) -> u64 {
        self.view_generation
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ground_bits_for_test(&mut self, owner: InternedId, rx: u16, ry: u16, bits: u8) {
        let (width, height) = (self.width, self.height);
        let vis = self
            .by_owner
            .get_or_insert_with(owner, || OwnerVisibility::new(width, height));
        let index = vis.index(rx, ry).expect("ground byte cell in bounds");
        vis.set_ground_bits(index, bits & (GROUND_VISIBLE | GROUND_OPEN));
        vis.shroud_knowledge[index].set_open_for_test(bits & GROUND_VISIBLE != 0);

        vis.tracked.complete = false;
        vis.publish_knowledge(index);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn is_ground_unshrouded(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner.get(&owner).is_some_and(|view| {
            view.index(rx, ry)
                .and_then(|i| view.ground_flags.get(i))
                .is_some_and(|&flags| flags & GROUND_VISIBLE != 0)
        })
    }

    pub fn is_ground_open(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner.get(&owner).is_some_and(|view| {
            view.index(rx, ry)
                .and_then(|i| view.ground_flags.get(i))
                .is_some_and(|&flags| flags & GROUND_OPEN != 0)
        })
    }

    pub fn has_ground_bits(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner.get(&owner).is_some_and(|view| {
            view.index(rx, ry)
                .and_then(|i| view.ground_flags.get(i))
                .is_some_and(|&flags| flags & (GROUND_VISIBLE | GROUND_OPEN) != 0)
        })
    }

    pub fn is_cell_visible(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|s| s.is_visible(rx, ry))
    }

    pub fn is_cell_revealed(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|s| s.is_revealed(rx, ry))
    }

    pub fn is_cell_gap_covered(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|s| s.is_gap_covered(rx, ry))
    }

    pub fn shows_objects_to(
        &self,
        viewer: InternedId,
        rx: u16,
        ry: u16,
        current_sight_only: bool,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> bool {
        let Some(view) = self.by_owner.get(&viewer) else {
            return false;
        };
        let required = if current_sight_only {
            FLAG_VISIBLE
        } else {
            FLAG_REVEALED
        };
        let shown = |x, y| {
            view.index(x, y)
                .is_some_and(|i| view.cells[i] & (required | FLAG_GAP_COVERED) == required)
        };
        let Some(terrain) = terrain else {
            return shown(rx, ry);
        };
        let (first, next) = cell_shroud_lattice(terrain, (rx, ry));
        let sees = |cell| match cell {
            crate::map::cell_index::NativeCellIdentity::Real(index) => {
                let cell = &terrain.cells()[index];
                shown(cell.rx, cell.ry)
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => {
                !current_sight_only && self.is_dummy_ground_unshrouded(viewer)
            }
        };
        sees(first) || next.is_some_and(sees)
    }

    pub fn is_cell_gap_fog(&self, owner: InternedId, rx: u16, ry: u16) -> bool {
        self.by_owner
            .get(&owner)
            .is_some_and(|s| s.is_gap_fog(rx, ry))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_explored_for_owner(&mut self, owner: InternedId) {
        let cells = self.rectangular_cells();
        self.transition_whole_map_for_owner(owner, cells, true, false);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn flush_pending_gap_conceal(&mut self, native_frame: i32) {
        if native_frame % 120 != 0 {
            return;
        }
        let viewers: Vec<_> = self.by_owner.keys().copied().collect();
        let cells = self.rectangular_cells();
        for viewer in viewers {
            for &cell in &cells {
                self.sweep_pending_map_cell(viewer, cell, None);
            }
            for &cell in &cells {
                self.refresh_map_cell_ground_frame(viewer, cell, None);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reveal_all_for_owner(&mut self, owner: InternedId) {
        let cells = self.rectangular_cells();
        self.transition_whole_map_for_owner(owner, cells, false, false);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reveal_cells_for_owner<I>(&mut self, owner: InternedId, cells: I)
    where
        I: IntoIterator<Item = (u16, u16)>,
    {
        self.transition_whole_map_for_owner(owner, cells.into_iter().collect(), false, false);
    }

    pub(crate) fn rectangular_cells(&self) -> Vec<(u16, u16)> {
        (0..self.height)
            .flat_map(|y| (0..self.width).map(move |x| (x, y)))
            .collect()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn shroud_edge_mask(&self, owner: InternedId, rx: u16, ry: u16) -> u8 {
        let mut mask: u8 = 0;
        if ry == 0 || !self.is_cell_revealed(owner, rx, ry - 1) {
            mask |= 0x01;
        }
        if !self.is_cell_revealed(owner, rx + 1, ry) {
            mask |= 0x02;
        }
        if !self.is_cell_revealed(owner, rx, ry + 1) {
            mask |= 0x04;
        }
        if rx == 0 || !self.is_cell_revealed(owner, rx - 1, ry) {
            mask |= 0x08;
        }
        mask
    }

    pub fn shroud_edge_mask_8bit(&self, owner: InternedId, rx: u16, ry: u16) -> u8 {
        let mut mask: u8 = 0;

        if ry == 0 || !self.is_cell_revealed(owner, rx + 1, ry - 1) {
            mask |= 0x01;
        }

        if !self.is_cell_revealed(owner, rx + 1, ry) {
            mask |= 0x02;
        }

        if !self.is_cell_revealed(owner, rx + 1, ry + 1) {
            mask |= 0x04;
        }

        if !self.is_cell_revealed(owner, rx, ry + 1) {
            mask |= 0x08;
        }

        if rx == 0 || !self.is_cell_revealed(owner, rx - 1, ry + 1) {
            mask |= 0x10;
        }

        if rx == 0 || !self.is_cell_revealed(owner, rx - 1, ry) {
            mask |= 0x20;
        }

        if rx == 0 || ry == 0 || !self.is_cell_revealed(owner, rx - 1, ry - 1) {
            mask |= 0x40;
        }

        if ry == 0 || !self.is_cell_revealed(owner, rx, ry - 1) {
            mask |= 0x80;
        }
        mask
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_visible_for_owner(&mut self, owner: InternedId, rx: u16, ry: u16) {
        let needed_w: u16 = rx.saturating_add(1);
        let needed_h: u16 = ry.saturating_add(1);
        if self.width < needed_w {
            self.width = needed_w;
        }
        if self.height < needed_h {
            self.height = needed_h;
        }
        let w = self.width;
        let h = self.height;
        let state = self
            .by_owner
            .get_or_insert_with(owner, || OwnerVisibility::new(w, h));
        if state.width() < w || state.height() < h {
            *state = state.resized_preserving_state(w, h);
        }
        state.mark_visible(rx, ry);
    }
}

#[derive(PartialEq)]
pub struct VisionConfig {

    require_playfield_membership: bool,

    veteran_sight: f64,

    leptons_per_sight_increase: i32,

    reveal_by_height: bool,

    map_size: Option<(i32, i32)>,

    ally_reveal: bool,

    passive_owners: PassiveOwners,
}

#[derive(Default, PartialEq)]
struct PassiveOwners {
    inline: [Option<InternedId>; Self::INLINE],
    more: Vec<InternedId>,
}

impl PassiveOwners {

    const INLINE: usize = 8;

    fn contains(&self, owner: InternedId) -> bool {
        self.inline.contains(&Some(owner)) || self.more.contains(&owner)
    }
}

impl FromIterator<InternedId> for PassiveOwners {
    fn from_iter<I: IntoIterator<Item = InternedId>>(owners: I) -> Self {
        let mut held = Self::default();
        let mut owners = owners.into_iter();
        for (slot, owner) in held.inline.iter_mut().zip(&mut owners) {
            *slot = Some(owner);
        }
        held.more.extend(owners);
        held
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Default for VisionConfig {
    fn default() -> Self {
        Self {
            require_playfield_membership: false,
            veteran_sight: 0.0,
            leptons_per_sight_increase: 0,
            reveal_by_height: true,
            map_size: None,
            ally_reveal: true,
            passive_owners: PassiveOwners::default(),
        }
    }
}

impl VisionConfig {

    pub(crate) fn new(
        rules: &crate::rules::ruleset::RuleSet,
        map_size: Option<(i32, i32)>,
        require_playfield_membership: bool,
        passive_owners: impl IntoIterator<Item = InternedId>,
    ) -> Self {
        Self {
            require_playfield_membership,
            veteran_sight: rules.general.veteran_sight,
            leptons_per_sight_increase: rules.general.leptons_per_sight_increase,
            reveal_by_height: rules.general.reveal_by_height,
            map_size,
            ally_reveal: rules.general.ally_reveal,
            passive_owners: passive_owners.into_iter().collect(),
        }
    }

    pub(crate) fn passive_owner(&self, owner: InternedId) -> bool {
        self.passive_owners.contains(owner)
    }

    pub(crate) fn sight_ability(
        &self,
        entity: &crate::sim::game_entity::GameEntity,
        interner: &StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        self.veteran_sight != 0.0 && entity_has_sight_ability(entity, interner, rules)
    }

    pub(crate) fn reveal_by_height(&self) -> bool {
        self.reveal_by_height
    }

    pub(crate) fn require_playfield_membership(&self) -> bool {
        self.require_playfield_membership
    }

    pub(crate) fn area_origin(
        &self,
        cell: (u16, u16),
        radius: u16,
        z: i32,
    ) -> Option<(u16, u16, i32)> {
        reveal_area_origin((cell.0, cell.1, z), radius, self.map_size)
            .map(|(x, y)| (x as u16, y as u16, z))
    }

    pub(crate) fn extend_area_cells(
        &self,
        cells: &mut Vec<(u16, u16)>,
        cell: (u16, u16),
        radius: u16,
        z: i32,
        line_of_sight: Option<CellLevels<'_>>,
        dimensions: (u16, u16),
    ) {
        extend_reveal_cells(
            cells,
            cell.0,
            cell.1,
            radius,
            z,
            line_of_sight.is_some(),
            line_of_sight,
            dimensions,
            self.map_size,
        );
    }
}

fn entity_has_sight_ability(
    entity: &crate::sim::game_entity::GameEntity,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| {
            crate::sim::combat::veterancy::has_weapon_ability(
                entity.veterancy.rank_kind(),
                object,
                crate::rules::object_type::Ability::Sight,
            )
        })
}

#[derive(Debug, Default)]
pub(crate) struct SightFrame {

    pub(crate) untracked: std::collections::BTreeSet<InternedId>,

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) sized: bool,
}

impl FogState {

    pub(crate) fn begin_sight_frame(
        &mut self,
        entities: &EntityStore,
        path_grid: Option<&PathGrid>,
        map_extent: Option<(u16, u16)>,
    ) -> SightFrame {

        let (width, height) = if self.width > 0 && self.height > 0 {
            (self.width, self.height)
        } else {
            resolve_bounds(entities, path_grid, map_extent)
        };
        if width == 0 || height == 0 {
            *self = FogState::default();
            return SightFrame::default();
        }

        let mut frame = SightFrame::default();
        if self.width != width || self.height != height {
            self.note_shared_write();
            #[cfg(any(test, feature = "test-support"))]
            {
                frame.sized = true;
                self.gap_source_inputs.clear();
            }
            self.by_owner.clear();
            self.gap_sources.clear();
            self.sight_admissions.clear();
            self.sight_sources.clear();
            self.alternate_sight_admissions.clear();
            self.whole_map_revealed_owners.clear();
            self.fogged_object_cells.clear();
            self.fogged_objects.clear();
            self.fogged_live_objects.clear();
            self.next_fogged_object_id = 0;
            self.reset_sensor_counts();
            self.width = width;
            self.height = height;
        } else {

            for (&viewer, vis) in self.by_owner.iter_mut() {
                if !vis.clear_frame_sight() {
                    frame.untracked.insert(viewer);
                }
            }
        }

        frame
    }
}

pub(crate) fn holds_sight(
    entity: &crate::sim::game_entity::GameEntity,
    config: &VisionConfig,
) -> bool {
    !entity.death.is_dying()
        && !entity.lifecycle.in_limbo()
        && (!config.require_playfield_membership || entity.in_playfield())
        && !entity.passenger_role().is_inside_transport()
        && !config.passive_owner(entity.owner())
}

pub(crate) fn entity_sight_admission(
    fog: &FogState,
    entity: &crate::sim::game_entity::GameEntity,
    revealer: InternedId,
    config: &VisionConfig,
    height_grid: Option<CellLevels<'_>>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    sight_ability: bool,
    radius_override: Option<i32>,
) -> Option<SightAdmission> {
    if entity.seldom.sight.is_zero() && radius_override.is_none() {
        return None;
    }
    let geometry = entity_sight_geometry(
        entity,
        revealer,
        config,
        terrain,
        sight_ability,
        radius_override,
    );

    sight_admission(fog, geometry, config, height_grid, terrain, Vec::new())
}

pub(crate) fn sight_admission(
    fog: &FogState,
    geometry: SightGeometry,
    config: &VisionConfig,
    height_grid: Option<CellLevels<'_>>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    mut cells: Vec<(u16, u16)>,
) -> Option<SightAdmission> {
    let width = fog.width;
    let height = fog.height;
    if width == 0 || height == 0 {
        return None;
    }
    let (rx, ry, height_leptons) = geometry.origin;
    cells.clear();
    extend_reveal_cells(
        &mut cells,
        rx,
        ry,
        geometry.radius.clamp(0, i32::from(MAX_SIGHT_RANGE)) as u16,
        height_leptons,
        config.reveal_by_height,
        height_grid,
        (width, height),
        config.map_size,
    );

    if let Some(terrain) = terrain {
        let query = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
        cells.retain_mut(|cell| {
            let identity = query.lookup((cell.0 as i16, cell.1 as i16));
            match identity {
                crate::map::cell_index::NativeCellIdentity::Real(_) => {
                    let (x, y) = query.coord(identity);
                    *cell = (x as u16, y as u16);
                    true
                }
                crate::map::cell_index::NativeCellIdentity::Dummy => false,
            }
        });
    }
    Some(SightAdmission {
        latched: true,
        owner: geometry.owner,
        origin: geometry.origin,
        radius: geometry.radius,
        cells,
    })
}

#[derive(Clone, Copy)]
pub(crate) struct SightGeometry {
    pub(crate) owner: InternedId,
    pub(crate) origin: (u16, u16, i32),
    pub(crate) radius: i32,
}

impl From<SightGeometry> for SightSource {

    fn from(geometry: SightGeometry) -> Self {
        Self {
            latched: true,
            owner: geometry.owner,
            origin: geometry.origin,
            radius: geometry.radius,
        }
    }
}

pub(crate) fn entity_sight_geometry(
    entity: &crate::sim::game_entity::GameEntity,
    revealer: InternedId,
    config: &VisionConfig,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    sight_ability: bool,
    radius_override: Option<i32>,
) -> SightGeometry {

    let height_leptons: i32 = ground_pose::object_world_z_leptons(entity, terrain);

    let base_range: i32 = entity.seldom.sight.range();
    let elev_steps: i32 = if config.leptons_per_sight_increase > 0 {
        height_leptons / config.leptons_per_sight_increase
    } else {
        0
    };

    let scale = 100_i128 + i128::from(ELEVATION_SIGHT_PERCENT_PER_STEP) * i128::from(elev_steps);
    let with_elevation = ((i128::from(base_range) * scale) / 100) as i32;

    let with_veterancy: i32 = crate::sim::combat::veterancy::veteran_sight_cells(
        with_elevation,
        sight_ability,
        config.veteran_sight,
    );

    let effective = radius_override.unwrap_or(with_veterancy);
    SightGeometry {
        owner: revealer,
        origin: (entity.position.rx(), entity.position.ry(), height_leptons),
        radius: effective,
    }
}

fn source_keys(stable_id: u64) -> std::ops::RangeInclusive<(u64, InternedId)> {
    (stable_id, InternedId::default())..=(stable_id, InternedId::from_index(u32::MAX))
}

fn resolve_bounds(
    entities: &EntityStore,
    path_grid: Option<&PathGrid>,
    map_extent: Option<(u16, u16)>,
) -> (u16, u16) {
    if let Some(grid) = path_grid {
        return (grid.width(), grid.height());
    }
    if let Some((width, height)) = map_extent.filter(|&(width, height)| width > 0 && height > 0) {
        return (width, height);
    }

    let mut max_x = 0u16;
    let mut max_y = 0u16;
    let mut found = false;
    for entity in entities.values() {
        if entity.lifecycle.in_limbo() {
            continue;
        }
        found = true;
        max_x = max_x.max(entity.position.rx());
        max_y = max_y.max(entity.position.ry());
    }
    if found {
        (max_x.saturating_add(1), max_y.saturating_add(1))
    } else {
        (0, 0)
    }
}

#[cfg(any(test, feature = "test-support"))]
fn reveal_radius_into(
    vis: &mut OwnerVisibility,
    rx: u16,
    ry: u16,
    range: u16,
    height: i32,
    by_height: bool,
    height_grid: Option<CellLevels<'_>>,
    width: u16,
    grid_height: u16,
) {
    for (x, y) in collect_reveal_cells(
        rx,
        ry,
        range,
        height,
        by_height,
        height_grid,
        (width, grid_height),
        None,
    ) {
        vis.mark_sight(x, y);
    }
}

fn height_shifted_cell_origin(origin: (u16, u16, i32)) -> (i32, i32) {
    let shift = iso_height_shift_cells(origin.2);
    (i32::from(origin.0) - shift, i32::from(origin.1) - shift)
}

fn reveal_area_origin(
    origin: (u16, u16, i32),
    radius: u16,
    map_size: Option<(i32, i32)>,
) -> Option<(i32, i32)> {
    if radius == 0 {
        return None;
    }
    let center = height_shifted_cell_origin(origin);
    if map_size.is_some_and(|(width, height)| {
        !crate::map::playfield::size_diamond_contains(
            width,
            height,
            (center.0 as i16, center.1 as i16),
        )
    }) {
        return None;
    }
    Some(center)
}

#[derive(Clone, Copy)]
pub(crate) enum CellLevels<'a> {

    Plane(&'a [u8]),

    Terrain(&'a crate::map::resolved_terrain::ResolvedTerrainGrid),
}

impl CellLevels<'_> {

    fn level(self, x: u16, y: u16, width: u16) -> u8 {
        match self {
            Self::Plane(plane) => plane[usize::from(y) * usize::from(width) + usize::from(x)],
            Self::Terrain(terrain) => terrain.cell(x, y).map_or(0, |cell| cell.level),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn collect_reveal_cells(
    center_rx: u16,
    center_ry: u16,
    range: u16,
    viewer_height_leptons: i32,
    reveal_by_height: bool,
    height_grid: Option<CellLevels<'_>>,
    (width, height): (u16, u16),
    map_size: Option<(i32, i32)>,
) -> Vec<(u16, u16)> {
    let mut cells = Vec::new();
    extend_reveal_cells(
        &mut cells,
        center_rx,
        center_ry,
        range,
        viewer_height_leptons,
        reveal_by_height,
        height_grid,
        (width, height),
        map_size,
    );
    cells
}

pub(crate) fn extend_reveal_cells(
    cells: &mut Vec<(u16, u16)>,
    center_rx: u16,
    center_ry: u16,
    range: u16,
    viewer_height_leptons: i32,
    reveal_by_height: bool,
    height_grid: Option<CellLevels<'_>>,
    (width, height): (u16, u16),
    map_size: Option<(i32, i32)>,
) {
    let Some((cx, cy)) = reveal_area_origin(
        (center_rx, center_ry, viewer_height_leptons),
        range,
        map_size,
    ) else {
        return;
    };

    let clamped = (range as usize).min(MAX_SIGHT_RANGE as usize);
    let spiral_end = REVEAL_RING_SIZES[clamped];
    cells.reserve(spiral_end);
    let viewer_level = viewer_height_leptons / LEPTONS_PER_HEIGHT_LEVEL;
    let z_shift = iso_height_shift_cells(viewer_height_leptons);
    let w = i32::from(width);
    let h = i32::from(height);
    let on_map = |x: i32, y: i32| {
        map_size.is_none_or(|(size_w, size_h)| {
            crate::map::playfield::size_diamond_contains(size_w, size_h, (x as i16, y as i16))
        })
    };

    for i in 0..spiral_end {
        let (dx, dy) = REVEAL_SPIRAL[i];
        let rx = cx + dx as i32;
        let ry = cy + dy as i32;
        if on_map(rx, ry) && rx >= 0 && rx < w && ry >= 0 && ry < h {

            if reveal_by_height && let Some(levels) = height_grid {
                let (mdx, mdy) = REVEAL_MIRROR[i];
                let obs_x = rx + mdx as i32 + 2 + z_shift;
                let obs_y = ry + mdy as i32 + 2 + z_shift;
                if obs_x >= 0 && obs_x < w && obs_y >= 0 && obs_y < h {

                    let obs_level =
                        i32::from(levels.level(obs_x as u16, obs_y as u16, width) as i8);
                    if viewer_level + 3 < obs_level {
                        continue;
                    }
                }
            }
            cells.push((rx as u16, ry as u16));
        }
    }
}

pub(crate) fn sight_border_cells(
    origin: (u16, u16, i32),
    radius: i32,
    inner_height: i32,
) -> Vec<(u16, u16)> {
    let center = height_shifted_cell_origin(origin);
    let center = (center.0 as i16, center.1 as i16);
    let end = REVEAL_RING_SIZES[radius.clamp(3, 11) as usize];
    let start = if inner_height <= 0 {
        0
    } else {
        REVEAL_RING_SIZES[inner_height.min(8) as usize - 1]
    };
    REVEAL_SPIRAL[start..end]
        .iter()
        .map(|&(x, y)| {
            (
                center.0.wrapping_add(i16::from(x)) as u16,
                center.1.wrapping_add(i16::from(y)) as u16,
            )
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
struct BorderGeometry {
    inputs: Option<((u16, u16, i32), i32, i32)>,
    cells: Vec<(u16, u16)>,

    bounds: Option<CellBounds>,
}

#[rustfmt::skip]
const REVEAL_SPIRAL: [(i8, i8); 369] = [

    (0, 0),

    (1, -1), (0, -1), (-1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1),

    (-1, -2), (0, -2), (1, -2), (-2, -1), (2, -1), (-2, 0), (2, 0), (-2, 1), (2, 1), (-1, 2),
    (0, 2), (1, 2),

    (-1, -3), (0, -3), (1, -3), (-2, -2), (2, -2), (-3, -1), (3, -1), (-3, 0), (3, 0), (-3, 1),
    (3, 1), (-2, 2), (2, 2), (-1, 3), (0, 3), (1, 3),

    (-1, -4), (0, -4), (1, -4), (-3, -3), (-2, -3), (2, -3), (3, -3), (-3, -2), (3, -2),
    (-4, -1), (4, -1), (-4, 0), (4, 0), (-4, 1), (4, 1), (-3, 2), (3, 2), (-3, 3), (-2, 3),
    (2, 3), (3, 3), (-1, 4), (0, 4), (1, 4),

    (-1, -5), (0, -5), (1, -5), (-3, -4), (-2, -4), (2, -4), (3, -4), (-4, -3), (4, -3),
    (-4, -2), (4, -2), (-5, -1), (5, -1), (-5, 0), (5, 0), (-5, 1), (5, 1), (-4, 2), (4, 2),
    (-4, 3), (4, 3), (-3, 4), (-2, 4), (2, 4), (3, 4), (-1, 5), (0, 5), (1, 5),

    (-1, -6), (0, -6), (1, -6), (-3, -5), (-2, -5), (2, -5), (3, -5), (-4, -4), (4, -4),
    (-5, -3), (5, -3), (-5, -2), (5, -2), (-6, -1), (6, -1), (-6, 0), (6, 0), (-6, 1), (6, 1),
    (-5, 2), (5, 2), (-5, 3), (5, 3), (-4, 4), (4, 4), (-3, 5), (-2, 5), (2, 5), (3, 5),
    (-1, 6), (0, 6), (1, 6),

    (-1, -7), (0, -7), (1, -7), (-3, -6), (-2, -6), (2, -6), (3, -6), (-5, -5), (-4, -5),
    (4, -5), (5, -5), (-5, -4), (5, -4), (-6, -3), (6, -3), (-6, -2), (6, -2), (-7, -1), (7, -1),
    (-7, 0), (7, 0), (-7, 1), (7, 1), (-6, 2), (6, 2), (-6, 3), (6, 3), (-5, 4), (5, 4),
    (-5, 5), (-4, 5), (4, 5), (5, 5), (-3, 6), (-2, 6), (2, 6), (3, 6), (-1, 7), (0, 7), (1, 7),

    (-1, -8), (0, -8), (1, -8), (-3, -7), (-2, -7), (2, -7), (3, -7), (-5, -6), (-4, -6),
    (4, -6), (5, -6), (-6, -5), (6, -5), (-6, -4), (6, -4), (-7, -3), (7, -3), (-7, -2), (7, -2),
    (-8, -1), (8, -1), (-8, 0), (8, 0), (-8, 1), (8, 1), (-7, 2), (7, 2), (-7, 3), (7, 3),
    (-6, 4), (6, 4), (-6, 5), (6, 5), (-5, 6), (-4, 6), (4, 6), (5, 6), (-3, 7), (-2, 7),
    (2, 7), (3, 7), (-1, 8), (0, 8), (1, 8),

    (-1, -9), (0, -9), (1, -9), (-3, -8), (-2, -8), (2, -8), (3, -8), (-5, -7), (-4, -7),
    (4, -7), (5, -7), (-6, -6), (6, -6), (-7, -5), (7, -5), (-7, -4), (7, -4), (-8, -3), (8, -3),
    (-8, -2), (8, -2), (-9, -1), (9, -1), (-9, 0), (9, 0), (-9, 1), (9, 1), (-8, 2), (8, 2),
    (-8, 3), (8, 3), (-7, 4), (7, 4), (-7, 5), (7, 5), (-6, 6), (6, 6), (-5, 7), (-4, 7),
    (4, 7), (5, 7), (-3, 8), (-2, 8), (2, 8), (3, 8), (-1, 9), (0, 9), (1, 9),

    (-1, -10), (0, -10), (1, -10), (-3, -9), (-2, -9), (2, -9), (3, -9), (-5, -8), (-4, -8),
    (4, -8), (5, -8), (-7, -7), (-6, -7), (6, -7), (7, -7), (-7, -6), (7, -6), (-8, -5), (8, -5),
    (-8, -4), (8, -4), (-9, -3), (9, -3), (-9, -2), (9, -2), (-10, -1), (10, -1), (-10, 0),
    (10, 0), (-10, 1), (10, 1), (-9, 2), (9, 2), (-9, 3), (9, 3), (-8, 4), (8, 4), (-8, 5),
    (8, 5), (-7, 6), (7, 6), (-7, 7), (-6, 7), (6, 7), (7, 7), (-5, 8), (-4, 8), (4, 8), (5, 8),
    (-3, 9), (-2, 9), (2, 9), (3, 9), (-1, 10), (0, 10), (1, 10),

    (0, 11), (0, -11), (-1, 11), (1, 11), (-1, -11), (1, -11), (-2, 11), (2, 11),
    (-2, -11), (2, -11), (-3, 11), (3, 11), (-3, -11), (-3, 11), (-4, 9), (4, 9),
    (-4, -9), (4, -9), (-5, 9), (5, 9), (-5, -9), (5, -9), (-6, 8), (6, 8),
    (-6, -8), (6, -8), (-7, 8), (7, 8), (-7, -8), (7, -8), (-8, 7), (8, 7),
    (-8, -7), (8, -7), (-8, 6), (8, 6), (-8, -6), (8, -6), (-9, 5), (9, 5),
    (-9, -5), (9, -5), (-9, 4), (9, 4), (-9, -4), (9, -4), (-10, 3), (10, 3),
    (-10, -3), (10, -3), (-10, 2), (10, 2), (-10, -2), (10, -2), (-11, 1), (11, 1),
    (-11, -1), (11, -1), (11, 0), (-11, 0),

];

const REVEAL_RING_SIZES: [usize; 12] = [1, 9, 21, 37, 61, 89, 121, 161, 205, 253, 309, 369];

#[rustfmt::skip]
const REVEAL_MIRROR: [(i8, i8); 309] = [

    (0, 0),

    (-1, 1), (0, 1), (1, 1), (1, 0), (-1, 0), (1, -1), (0, -1), (-1, -1),

    (1, 1), (0, 1), (-1, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1),
    (0, -1), (-1, -1),

    (0, 1), (0, 1), (0, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, -1), (-1, -1), (0, -1), (0, -1), (0, -1),

    (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1), (-1, 1), (1, 1), (-1, 1), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1), (1, -1), (-1, -1),
    (-1, -1), (0, -1), (0, -1), (0, -1),

    (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1), (-1, 1), (1, 1), (-1, 1), (1, 1),
    (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1),
    (-1, -1), (1, -1), (1, -1), (-1, -1), (-1, -1), (0, -1), (0, -1), (0, -1),

    (0, 1), (0, 1), (0, 1), (1, 1), (0, 1), (0, 1), (-1, 1), (1, 1), (-1, 1), (1, 1),
    (-1, 1), (1, 0), (1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1), (0, -1), (0, -1), (-1, -1), (0, -1),
    (0, -1), (0, -1),

    (0, 1), (0, 1), (0, 1), (1, 1), (0, 1), (0, 1), (-1, 1), (1, 1), (1, 1), (-1, 1),
    (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1),
    (1, -1), (-1, -1), (-1, -1), (1, -1), (0, -1), (0, -1), (-1, -1), (0, -1), (0, -1), (0, -1),

    (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1),
    (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1),
    (-1, -1), (1, -1), (-1, -1), (1, -1), (1, -1), (-1, -1), (-1, -1), (0, -1), (0, -1), (0, -1),
    (0, -1), (0, -1), (0, -1), (0, -1),

    (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1),
    (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1), (1, -1), (-1, -1),
    (-1, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1),

    (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (1, 1), (1, 1), (-1, 1),
    (-1, 1), (1, 1), (1, 1), (-1, 1), (-1, 1), (1, 1), (-1, 1), (1, 1), (-1, 1), (1, 1),
    (-1, 1), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, 0),
    (-1, 0), (1, 0), (-1, 0), (1, 0), (-1, 0), (1, -1), (-1, -1), (1, -1), (-1, -1), (1, -1),
    (-1, -1), (1, -1), (1, -1), (-1, -1), (-1, -1), (1, -1), (1, -1), (-1, -1), (-1, -1),
    (0, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1), (0, -1),
];

fn shroud_lattice_origin(point: crate::sim::components::DriveCoord) -> ((i16, i16), bool) {
    let level = point.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
    let odd_level = level & 1 != 0;
    let shift = (level / 2 + i32::from(odd_level)) as i16;
    let x = ((point.x / 256) as i16).wrapping_sub(shift);
    let y = ((point.y / 256) as i16).wrapping_sub(shift);
    ((x, y), odd_level)
}

fn raised_cells_all(
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    point: crate::sim::components::DriveCoord,
    mut test: impl FnMut(crate::map::cell_index::NativeCellIdentity) -> Result<bool, String>,
) -> Result<bool, String> {
    let (origin, odd_level) = shroud_lattice_origin(point);
    let first = cells.lookup(origin);
    if !test(first)? {
        return Ok(false);
    }
    if odd_level {
        let (x, y) = cells.coord(first);
        return test(cells.lookup((x.wrapping_add(1), y.wrapping_add(1))));
    }
    Ok(true)
}

pub(crate) fn coordinate_is_shrouded(
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    point: crate::sim::components::DriveCoord,
    open: &impl Fn(crate::map::cell_index::NativeCellIdentity) -> Result<bool, String>,
) -> Result<bool, String> {
    raised_cells_all(cells, point, |cell| open(cell).map(|open| !open))
}

pub fn cell_shroud_lattice(
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    cell: (u16, u16),
) -> (
    crate::map::cell_index::NativeCellIdentity,
    Option<crate::map::cell_index::NativeCellIdentity>,
) {
    use crate::map::cell_index::NativeCellIdentity::{Dummy, Real};
    let lookup = |(x, y)| terrain.native_fixed_cell_index(x, y).map_or(Dummy, Real);
    let point = match lookup((cell.0 as i16, cell.1 as i16)) {
        Real(index) => crate::sim::cell_rect::CellRef::Real(&terrain.cells()[index]).get_coords(),
        Dummy => {
            let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
            crate::sim::movement::target_cell_coord(cell.0, cell.1, Some(&cells))
        }
    };
    let (origin, odd_level) = shroud_lattice_origin(point);
    let first = lookup(origin);
    let next = odd_level.then(|| {
        let (x, y) = match first {
            Real(_) => terrain.native_cell_coord(first),
            Dummy => origin,
        };
        lookup((x.wrapping_add(1), y.wrapping_add(1)))
    });
    (first, next)
}

pub fn cell_is_shrouded(
    fog: &FogState,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    viewer: InternedId,
    cell: (u16, u16),
) -> bool {
    let point = crate::sim::movement::target_cell_coord(cell.0, cell.1, Some(cells));
    point_is_shrouded(fog, cells, viewer, point)
}

pub fn point_is_shrouded(
    fog: &FogState,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    viewer: InternedId,
    point: crate::sim::components::DriveCoord,
) -> bool {
    let terrain = cells.terrain();
    let open = |cell| Ok(cell_ground_mapped(fog, terrain, viewer, cell));
    matches!(coordinate_is_shrouded(cells, point, &open), Ok(true))
}

pub fn cell_ground_mapped(
    fog: &FogState,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    viewer: InternedId,
    cell: crate::map::cell_index::NativeCellIdentity,
) -> bool {
    match cell {
        crate::map::cell_index::NativeCellIdentity::Real(index) => {
            let cell = &terrain.cells()[index];
            fog.is_cell_revealed(viewer, cell.rx, cell.ry)
        }
        crate::map::cell_index::NativeCellIdentity::Dummy => fog.is_dummy_ground_unshrouded(viewer),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn reveal_radius(
    fog: &mut FogState,
    owner: InternedId,
    center_rx: u16,
    center_ry: u16,
    range: u16,
) {
    let cells = collect_reveal_cells(
        center_rx,
        center_ry,
        range,
        0,
        false,
        None,
        (fog.width, fog.height),
        None,
    );
    fire_reveal_cells(fog, owner, cells);
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn reveal_shroud_on_fire(
    fog: &mut FogState,
    house: InternedId,
    coord: crate::sim::components::DriveCoord,
    config: &VisionConfig,
    height_grid: Option<CellLevels<'_>>,
) {
    if coord.x < 0 || coord.y < 0 {
        return;
    }
    let cells = collect_reveal_cells(
        (coord.x / 256) as u16,
        (coord.y / 256) as u16,
        REVEAL_ON_FIRE_RADIUS,
        coord.z,
        config.reveal_by_height,
        height_grid,
        (fog.width, fog.height),
        config.map_size,
    );
    fire_reveal_cells(fog, house, cells);
}

#[cfg(any(test, feature = "test-support"))]
const REVEAL_ON_FIRE_RADIUS: u16 = 3;

#[cfg(any(test, feature = "test-support"))]
fn fire_reveal_cells(fog: &mut FogState, owner: InternedId, cells: Vec<(u16, u16)>) {
    let width = fog.width;
    let height = fog.height;
    if width == 0 || height == 0 {
        return;
    }
    for cell in cells {
        fog.reveal_map_cell(owner, cell, false, None, MapRevealProjection::Fire);
    }
}

pub(crate) fn reveal_admits(
    alliances: &HouseAlliances,
    owner: InternedId,
    viewer: InternedId,
    config: &VisionConfig,
    interner: &StringInterner,
) -> bool {
    viewer == owner || (config.ally_reveal && alliances.is_allied(interner, owner, viewer))
}

fn ally_reveal_test<'a>(
    alliances: &'a HouseAllianceMap,
    owner: InternedId,
    config: &'a VisionConfig,
    interner: &'a StringInterner,
) -> impl Fn(&str) -> bool + 'a {
    let allied = crate::map::houses::ally_test(alliances, interner.resolve(owner));
    move |viewer| config.ally_reveal && allied(viewer)
}

pub(crate) fn direct_reveal_viewers(
    alliances: &HouseAllianceMap,
    owner: InternedId,
    config: &VisionConfig,
    interner: &StringInterner,
    clients: &[InternedId],
) -> Vec<InternedId> {
    let allied = ally_reveal_test(alliances, owner, config, interner);
    let mut viewers: Vec<InternedId> = clients
        .iter()
        .copied()
        .filter(|&viewer| viewer == owner || allied(interner.resolve(viewer)))
        .collect();
    viewers.sort_unstable();
    viewers.dedup();
    viewers
}

pub(crate) fn allied_viewers(
    alliances: &HouseAllianceMap,
    owner: InternedId,
    interner: &StringInterner,
    clients: &[InternedId],
) -> Vec<InternedId> {
    let allied = crate::map::houses::ally_test(alliances, interner.resolve(owner));
    let mut viewers: Vec<InternedId> = clients
        .iter()
        .copied()
        .filter(|&viewer| allied(interner.resolve(viewer)))
        .collect();
    viewers.sort_unstable();
    viewers.dedup();
    viewers
}

#[cfg(any(test, feature = "test-support"))]
pub fn apply_spy_sat(
    fog: &mut FogState,
    spy_sat_owners: &[InternedId],
    _interner: &StringInterner,
) {
    for &owner_id in spy_sat_owners {
        fog.reveal_all_for_owner(owner_id);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn apply_gap_generators(
    fog: &mut FogState,
    alliances: &HouseAlliances,
    gap_generators: &[(InternedId, u16, u16, i32)],
    interner: &StringInterner,
) {
    let sources: Vec<_> = gap_generators
        .iter()
        .enumerate()
        .map(|(index, &(owner, rx, ry, radius))| GapGeneratorSource {
            stable_id: index as u64,
            owner,
            rx,
            ry,
            radius,
        })
        .collect();
    apply_gap_generator_sources(fog, alliances, &sources, interner);
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn apply_gap_generator_sources(
    fog: &mut FogState,
    alliances: &HouseAlliances,
    gap_generators: &[GapGeneratorSource],
    interner: &StringInterner,
) {
    apply_gap_generator_sources_with_spy_sat(
        fog,
        alliances,
        gap_generators,
        interner,
        &std::collections::BTreeSet::new(),
        &std::collections::BTreeSet::new(),
    );
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn apply_gap_generator_sources_with_spy_sat(
    fog: &mut FogState,
    alliances: &HouseAlliances,
    gap_generators: &[GapGeneratorSource],
    interner: &StringInterner,
    spy_sat_active_owners: &std::collections::BTreeSet<InternedId>,
    defeated_viewers: &std::collections::BTreeSet<InternedId>,
) {
    let current: std::collections::BTreeSet<_> = gap_generators
        .iter()
        .copied()
        .filter(|source| source.radius > 0)
        .collect();
    let viewers: Vec<_> = fog.by_owner.keys().copied().collect();
    for viewer in viewers {
        let previous = fog
            .gap_source_inputs
            .insert(viewer, current.clone())
            .unwrap_or_default();
        for (&source, active) in previous
            .difference(&current)
            .map(|source| (source, false))
            .chain(current.difference(&previous).map(|source| (source, true)))
        {
            publish_gap_generator_event(
                fog,
                alliances,
                viewer,
                source,
                active,
                defeated_viewers.contains(&viewer),
                interner,
                spy_sat_active_owners,
            );
        }
    }
}

fn gap_footprint(generator: GapGeneratorSource, width: usize, height: usize) -> Vec<usize> {
    let (cx, cy, radius) = (
        i32::from(generator.rx as i16),
        i32::from(generator.ry as i16),
        generator.radius,
    );
    if radius <= 0 {
        return Vec::new();
    }
    let threshold = (radius + 1) * (radius + 1);
    let mut cells = Vec::new();
    for y in (cy - radius).max(0)..=(cy + radius).min(height as i32 - 1) {
        for x in (cx - radius).max(0)..=(cx + radius).min(width as i32 - 1) {
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) < threshold {
                cells.push(y as usize * width + x as usize);
            }
        }
    }
    cells
}

#[derive(Debug, Clone, Default)]
struct GapGeometry {
    inputs: Option<(u16, u16, i32, usize, usize)>,
    cells: Vec<usize>,
}

impl GapGeometry {
    fn cells(&mut self, source: GapGeneratorSource, width: usize, height: usize) -> &[usize] {
        let inputs = (source.rx, source.ry, source.radius, width, height);
        if self.inputs != Some(inputs) {
            self.cells = gap_footprint(source, width, height);
            self.inputs = Some(inputs);
        }
        &self.cells
    }
}

pub(crate) fn publish_gap_generator_event(
    fog: &mut FogState,
    alliances: &HouseAlliances,
    viewer: InternedId,
    source: GapGeneratorSource,
    active: bool,
    viewer_defeated: bool,
    interner: &StringInterner,
    spy_sat_active_owners: &std::collections::BTreeSet<InternedId>,
) {

    fog.note_map(viewer);
    fog.whole_map_revealed_owners.remove(&viewer);
    let width = usize::from(fog.width);
    let height = usize::from(fog.height);
    if let Some(vis) = fog.by_owner.get_mut(&viewer) {
        let receipts = fog.gap_sources.entry(viewer).or_default();
        let friendly = viewer_defeated || alliances.is_allied(interner, source.owner, viewer);
        if friendly {
            for &index in fog.gap_geometry.cells(source, width, height) {
                vis.count_friendly_gap_cell(index, active);
            }
            return;
        }
        if active {
            if receipts.insert(source) {
                for &index in fog.gap_geometry.cells(source, width, height) {
                    vis.add_gap_cell(index);
                }
            }
        } else {

            let lower = GapGeneratorSource {
                stable_id: source.stable_id,
                owner: InternedId::default(),
                rx: 0,
                ry: 0,
                radius: i32::MIN,
            };
            let removed: Vec<_> = receipts
                .range(lower..)
                .take_while(|old| old.stable_id == source.stable_id)
                .copied()
                .collect();
            for old in removed {
                receipts.remove(&old);
                for &index in fog.gap_geometry.cells(old, width, height) {
                    vis.remove_gap_cell(index, spy_sat_active_owners.contains(&viewer));
                }
            }
        }
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tracked_cells_tests;

#[cfg(all(test, tests_sim_t_z))]
mod vision_tests;

#[cfg(all(test, tests_sim_t_z))]
mod reveal_area_tests;

#[cfg(all(test, tests_sim_t_z))]
mod adjust_for_z_tests {
    use super::{height_lift_px, iso_height_shift_cells};

    #[test]
    fn adjust_for_z_reveal_shift_uses_retail_integer_lift() {
        assert_eq!(height_lift_px(104), 15);
        assert_eq!(height_lift_px(256), 37);
        assert_eq!(height_lift_px(727), 104);
        assert_eq!(height_lift_px(728), 105);
        assert_eq!(height_lift_px(1_500), 216);
        assert_eq!(height_lift_px(-400), -56);
        assert_eq!(iso_height_shift_cells(1_500), 7);
        assert_eq!(iso_height_shift_cells(-400), -1);
    }
}
