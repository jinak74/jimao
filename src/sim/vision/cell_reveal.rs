use super::{
    FogState, GROUND_OPEN, GROUND_VISIBLE, InternedId, OwnerVisibility, PlaneWrite, ShroudKnowledge,
};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ROW_NEIGHBORS};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[cfg(test)]
#[path = "cell_reveal_tests.rs"]
pub(crate) mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct MapCellEdgeCache {
    initialized: bool,
    fog_open: bool,
    frames: [i8; 2],
    #[serde(default)]
    pending_fog: bool,
    #[serde(default)]
    objects_fogged: bool,
}
impl Default for MapCellEdgeCache {
    fn default() -> Self {
        Self {
            initialized: false,
            fog_open: false,
            frames: [-2, -2],
            pending_fog: false,
            objects_fogged: false,
        }
    }
}
impl MapCellEdgeCache {

    fn hash_record(&self) -> [u8; 4] {
        let Self {
            initialized,
            fog_open,
            frames: [first, second],
            ..
        } = *self;
        [
            u8::from(initialized),
            u8::from(fog_open),
            first as u8,
            second as u8,
        ]
    }
}

impl Hash for MapCellEdgeCache {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.initialized.hash(hasher);
        self.fog_open.hash(hasher);
        self.frames.hash(hasher);
        if self.pending_fog || self.objects_fogged {
            b"native-fog-cell-flags-v1".hash(hasher);
            self.pending_fog.hash(hasher);
            self.objects_fogged.hash(hasher);
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) struct DummyVisibility {
    knowledge: ShroudKnowledge,
    ground: u8,
    cache: MapCellEdgeCache,
}

#[derive(Clone, Copy)]
enum VisibilityCell {
    Real(usize),
    Dummy,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PendingFogMark {
    pub(crate) pending: bool,
    pub(crate) shared_dummy: bool,
}

#[derive(Clone, Copy)]
enum MapCellLookup {
    Interior(usize),
    Real(usize),
    Dummy,
}

impl MapCellLookup {
    fn key(self) -> VisibilityCell {
        match self {
            Self::Interior(index) | Self::Real(index) => VisibilityCell::Real(index),
            Self::Dummy => VisibilityCell::Dummy,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MapRevealProjection {
    Source,
    Transient,

    UncachedConditional,

    Fire,

    FogProtect,

    Rejected,
}

pub(crate) struct MapCellNotification {
    pub(crate) cell: (u16, u16),
    pub(crate) fresh: bool,
    pub(crate) clean_fog: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct EdgeCells {
    complete: bool,

    pub(super) pending: Vec<u32>,

    changed: Vec<u32>,

    dummy_changed: bool,

    walking: u32,
}

impl EdgeCells {

    pub(super) fn complete() -> Self {
        Self {
            complete: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct StaleFrames {
    bits: Vec<u64>,
}

impl StaleFrames {

    pub(super) fn current(len: usize) -> Self {
        Self {
            bits: vec![0; len.div_ceil(64)],
        }
    }

    fn is_stale(&self, index: usize) -> bool {
        self.bits
            .get(index / 64)
            .is_none_or(|word| word >> (index % 64) & 1 != 0)
    }

    fn mark(&mut self, index: usize) {
        if let Some(word) = self.bits.get_mut(index / 64) {
            *word |= 1 << (index % 64);
        }
    }

    fn any_within(&self, first: usize, last: usize) -> bool {
        crate::util::bit_span::span_words(first, last)
            .any(|(word, mask)| self.bits.get(word).is_none_or(|bits| bits & mask != 0))
    }

    fn clear(&mut self, index: usize, len: usize) {
        if self.bits.is_empty() {
            self.bits = vec![u64::MAX; len.div_ceil(64)];
        }
        self.bits[index / 64] &= !(1 << (index % 64));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CellBounds {
    min: (u16, u16),
    max: (u16, u16),
}

impl CellBounds {

    pub(super) fn of(cells: &[(u16, u16)]) -> Option<Self> {
        let (&first, rest) = cells.split_first()?;
        let start = Self {
            min: first,
            max: first,
        };
        Some(rest.iter().fold(start, |bounds, &(x, y)| Self {
            min: (bounds.min.0.min(x), bounds.min.1.min(y)),
            max: (bounds.max.0.max(x), bounds.max.1.max(y)),
        }))
    }
}

#[derive(Debug, Default)]
pub(crate) struct ListedEdgeCells {

    pub(crate) cells: Vec<(u16, u16)>,

    pub(crate) beside_dummy: bool,
}

fn edge_frame_gates(ground: u8, cache: MapCellEdgeCache, fog_channel: bool) -> (bool, bool) {
    if fog_channel {
        (cache.initialized || cache.fog_open, cache.initialized)
    } else {
        (
            ground & (GROUND_VISIBLE | GROUND_OPEN) != 0,
            ground & GROUND_VISIBLE != 0,
        )
    }
}

fn edge_frame(
    ground: u8,
    cache: MapCellEdgeCache,
    fog_channel: bool,
    mask: impl FnOnce() -> u8,
) -> i8 {
    let (any, eligible) = edge_frame_gates(ground, cache, fog_channel);
    if !eligible {
        return if any { -1 } else { -2 };
    }
    SHROUD_EDGE_LUT[usize::from(mask())] as i8
}

fn edge_neighbor_clear(ground: u8, cache: MapCellEdgeCache) -> [bool; 2] {
    [ground & GROUND_VISIBLE == 0, !cache.initialized]
}

fn packed_edge_input(ground: u8, cache: MapCellEdgeCache) -> u16 {
    let [ground, fog] = edge_neighbor_clear(ground, cache);
    u16::from(ground) | (u16::from(fog) << 8)
}

const EDGE_FRAME_BITS: [u8; 8] = [0x40, 0x80, 0x01, 0x20, 0x02, 0x10, 0x08, 0x04];

impl OwnerVisibility {

    pub(super) fn set_ground_bits(&mut self, index: usize, bits: u8) {
        if self.ground_flags[index] != bits {
            let changed = (self.ground_flags[index] ^ bits) & GROUND_VISIBLE != 0;
            self.ground_flags[index] = bits;
            if changed {
                self.update_edge_input(VisibilityCell::Real(index));
            }
            self.list_edge_change(index);
        }
    }

    fn list_edge_change(&mut self, index: usize) {
        self.edge_cells.changed.push(index as u32);
        let width = usize::from(self.width);
        let (x, y) = (index % width, index / width);
        for ny in y.saturating_sub(1)..=(y + 1).min(usize::from(self.height) - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                self.stale_frames.mark(ny * width + nx);
            }
        }
    }

    fn set_cell_initialized(&mut self, key: VisibilityCell, initialized: bool) {
        let cache = self.map_cell_parts_mut(key).2;
        if cache.initialized != initialized {
            cache.initialized = initialized;
            self.update_edge_input(key);
        }
    }

    fn update_edge_input(&mut self, key: VisibilityCell) {
        let VisibilityCell::Real(index) = key else {
            return;
        };
        if let Some(inputs) = self.edge_inputs_cache.get_mut() {
            inputs[index] =
                packed_edge_input(self.ground_flags[index], self.map_cell_edge_cache[index]);
        }
    }

    fn edge_inputs(&self, key: VisibilityCell) -> (u8, i8) {
        let (ground, cache) = self.map_cell_parts(key);
        (ground, cache.frames[0])
    }

    fn note_edge_inputs(&mut self, key: VisibilityCell, before: (u8, i8)) {
        let after = self.edge_inputs(key);
        if (before.0 ^ after.0) & GROUND_VISIBLE != 0 {
            self.update_edge_input(key);
        }
        if after == before {
            return;
        }
        match key {
            VisibilityCell::Real(index) => self.list_edge_change(index),
            VisibilityCell::Dummy => self.edge_cells.dummy_changed = true,
        }
    }

    pub(super) fn store_reshrouded_map_cell(&mut self, cell: (u16, u16)) {
        let Some(index) = self.index(cell.0, cell.1) else {
            return;
        };
        if self.shroud_knowledge[index].leave_reshrouded() {
            self.clear_mapped_ground(index);
        }
        self.publish_knowledge(index);
    }

    pub(super) fn store_cleared_map_cell(&mut self, cell: (u16, u16)) {
        let Some(index) = self.index(cell.0, cell.1) else {
            return;
        };
        self.shroud_knowledge[index].clear_mapped();
        self.clear_mapped_ground(index);
        self.publish_knowledge(index);
    }

    fn clear_mapped_ground(&mut self, index: usize) {
        self.set_ground_bits(
            index,
            self.ground_flags[index] & !(GROUND_VISIBLE | GROUND_OPEN),
        );
        self.set_cell_initialized(VisibilityCell::Real(index), false);
        self.map_cell_edge_cache[index].fog_open = false;
    }

    pub(super) fn store_bulk_map_cell(&mut self, cell: (u16, u16), reset: bool) {
        let Some(index) = self.index(cell.0, cell.1) else {
            return;
        };
        self.shroud_knowledge[index].store_bulk(reset);
        let ground = if reset {
            self.ground_flags[index] & !(GROUND_VISIBLE | GROUND_OPEN)
        } else {
            self.ground_flags[index] | GROUND_VISIBLE | GROUND_OPEN
        };
        self.set_ground_bits(index, ground);
        self.set_cell_initialized(VisibilityCell::Real(index), !reset);
        self.map_cell_edge_cache[index].fog_open = !reset;
        self.publish_knowledge(index);
    }

    pub(super) fn interior_index(
        &self,
        cell: (u16, u16),
        cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<usize> {
        let (x, y) = (u32::from(cell.0), u32::from(cell.1));
        if x == 0 || y == 0 || x + 1 >= u32::from(self.width) || y + 1 >= u32::from(self.height) {
            return None;
        }
        if let Some(cells) = cells
            && !cells
                .terrain()
                .interior_cells()
                .is_some_and(|interior| interior.contains(cell))
        {
            return None;
        }
        Some(usize::from(cell.1) * usize::from(self.width) + usize::from(cell.0))
    }

    fn visibility_cell(
        &self,
        cell: (u16, u16),
        cells: Option<&NativeCellQuery<'_>>,
    ) -> VisibilityCell {
        self.lookup_map_cell(cell, cells).key()
    }

    fn lookup_map_cell(
        &self,
        cell: (u16, u16),
        cells: Option<&NativeCellQuery<'_>>,
    ) -> MapCellLookup {
        if let Some(index) = self.interior_index(cell, cells) {
            return MapCellLookup::Interior(index);
        }
        let coord = match cells {
            Some(cells) => match cells.lookup((cell.0 as i16, cell.1 as i16)) {
                NativeCellIdentity::Real(identity) => {
                    let source = &cells.terrain().cells()[identity];
                    (source.rx, source.ry)
                }
                NativeCellIdentity::Dummy => return MapCellLookup::Dummy,
            },
            None => cell,
        };
        self.index(coord.0, coord.1)
            .map_or(MapCellLookup::Dummy, MapCellLookup::Real)
    }

    fn map_cell_edge_frame(
        &self,
        cell: (u16, u16),
        fog_channel: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> i8 {
        let channel = usize::from(fog_channel);
        if let Some(index) = self.interior_index(cell, native_cells) {
            return self.interior_edge_frame(index, fog_channel);
        }
        let center = self.visibility_cell(cell, native_cells);
        self.center_edge_frame(center, fog_channel, || {
            let mut mask = 0u8;
            for ((dx, dy), bit) in ROW_NEIGHBORS.into_iter().zip(EDGE_FRAME_BITS) {
                let key = self.visibility_cell(
                    (
                        (cell.0 as i16).wrapping_add(dx) as u16,
                        (cell.1 as i16).wrapping_add(dy) as u16,
                    ),
                    native_cells,
                );
                let (ground, cache) = self.map_cell_parts(key);
                if edge_neighbor_clear(ground, cache)[channel] {
                    mask |= bit;
                }
            }
            mask
        })
    }

    fn interior_edge_frame(&self, index: usize, fog_channel: bool) -> i8 {
        self.center_edge_frame(VisibilityCell::Real(index), fog_channel, || {
            self.interior_edge_masks(index)[usize::from(fog_channel)]
        })
    }

    fn center_edge_frame(
        &self,
        center: VisibilityCell,
        fog_channel: bool,
        mask: impl FnOnce() -> u8,
    ) -> i8 {
        let (ground, cache) = self.map_cell_parts(center);
        edge_frame(ground, cache, fog_channel, mask)
    }

    fn interior_map_cell_frames(&self, index: usize) -> [i8; 2] {
        let masks = self.interior_edge_masks(index);
        let (ground, cache) = self.map_cell_parts(VisibilityCell::Real(index));
        [
            edge_frame(ground, cache, false, || masks[0]),
            edge_frame(ground, cache, true, || masks[1]),
        ]
    }

    fn interior_edge_masks(&self, index: usize) -> [u8; 2] {
        let inputs = self.edge_inputs_cache.get_or_init(|| {
            self.ground_flags
                .iter()
                .zip(self.map_cell_edge_cache.iter())
                .map(|(&ground, &cache)| packed_edge_input(ground, cache))
                .collect()
        });
        let width = usize::from(self.width);

        let neighbours = [
            inputs[index - width - 1],
            inputs[index - width],
            inputs[index - width + 1],
            inputs[index - 1],
            inputs[index + 1],
            inputs[index + width - 1],
            inputs[index + width],
            inputs[index + width + 1],
        ];
        let packed = neighbours
            .into_iter()
            .zip(EDGE_FRAME_BITS)
            .fold(0u16, |mask, (input, bit)| mask | input * u16::from(bit));
        let answer = [packed as u8, (packed >> 8) as u8];
        debug_assert_eq!(answer, self.read_interior_edge_masks(index));
        answer
    }

    fn read_interior_edge_masks(&self, index: usize) -> [u8; 2] {
        let width = self.width as isize;
        let mut masks = [0u8; 2];
        for ((dx, dy), bit) in ROW_NEIGHBORS.into_iter().zip(EDGE_FRAME_BITS) {
            let neighbor = index.wrapping_add_signed(isize::from(dy) * width + isize::from(dx));
            let clear = edge_neighbor_clear(
                self.ground_flags[neighbor],
                self.map_cell_edge_cache[neighbor],
            );
            for (mask, clear) in masks.iter_mut().zip(clear) {
                if clear {
                    *mask |= bit;
                }
            }
        }
        masks
    }

    fn store_map_cell_frames(
        &mut self,
        lookup: MapCellLookup,
        cell: (u16, u16),
        before: (u8, i8),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> [i8; 2] {
        let key = lookup.key();
        let frames = match lookup {
            MapCellLookup::Interior(index) => Some(self.interior_map_cell_frames(index)),
            _ => None,
        };
        let frame = |vis: &Self, fog_channel: bool| match frames {
            Some(frames) => frames[usize::from(fog_channel)],
            None => vis.map_cell_edge_frame(cell, fog_channel, native_cells),
        };
        let ground = frame(self, false);
        let (_, flags, cache) = self.map_cell_parts_mut(key);
        cache.frames[0] = ground;
        if ground == -1 {
            *flags |= GROUND_OPEN;
        }
        self.note_edge_inputs(key, before);
        debug_assert!(
            match lookup {
                MapCellLookup::Interior(index) => {
                    frames == Some(self.interior_map_cell_frames(index))
                }
                _ => true,
            },
            "the ground store changed edge-query inputs of {cell:?}"
        );
        let fog = frame(self, true);
        let (_, _, cache) = self.map_cell_parts_mut(key);
        cache.frames[1] = fog;
        if fog == -1 {
            cache.fog_open = true;
        }
        [ground, fog]
    }

    fn reveal_map_cell(
        &mut self,
        cell: (u16, u16),
        final_pass: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
        projection: MapRevealProjection,
    ) -> Option<MapCellNotification> {

        let lookup = self.lookup_map_cell(cell, native_cells);
        let key = lookup.key();
        let before = self.edge_inputs(key);

        self.map_cell_parts_mut(key).2.pending_fog = false;
        if projection == MapRevealProjection::FogProtect {
            return None;
        }
        if projection == MapRevealProjection::Fire {

            let (state, ground, _) = self.map_cell_parts_mut(key);
            state.fire_unshroud();
            *ground |= GROUND_VISIBLE | GROUND_OPEN;
            if let VisibilityCell::Real(index) = key {
                self.set_transient_visible(index);
                self.publish_knowledge(index);
            }
            self.note_edge_inputs(key, before);
            return None;
        }
        let (ground, old) = self.map_cell_parts(key);
        let fresh = !(old.initialized && ground & GROUND_VISIBLE != 0);
        self.set_cell_initialized(key, true);
        let (state, ground, _) = self.map_cell_parts_mut(key);
        if final_pass {
            state.leave();
        } else {
            state
                .reveal(*ground & (GROUND_VISIBLE | GROUND_OPEN) == (GROUND_VISIBLE | GROUND_OPEN));
        }
        if projection != MapRevealProjection::Source {
            state.project_reveal(matches!(key, VisibilityCell::Real(_)));
        }
        let open = state.open();

        if !final_pass && state.counter() <= 0 {
            *ground |= GROUND_VISIBLE | GROUND_OPEN;
        }
        if let VisibilityCell::Real(index) = key {
            if projection != MapRevealProjection::Source {
                self.tracked.transient.push(index as u32);
            }
            if !open {
                self.tracked.cleared.push(index as u32);
            }
            self.publish_knowledge(index);
        }
        let frames = self.store_map_cell_frames(lookup, cell, before, native_cells);
        if !fresh && old.frames == frames {
            return None;
        }
        let cell = match (key, native_cells) {
            (VisibilityCell::Dummy, Some(cells)) => {
                let coord = cells.coord(NativeCellIdentity::Dummy);
                (coord.0 as u16, coord.1 as u16)
            }
            _ => cell,
        };
        Some(MapCellNotification {
            cell,
            fresh,
            clean_fog: !old.initialized,
        })
    }

    pub(super) fn reveal_source_cells(
        &mut self,
        cells: &[(u16, u16)],
        final_pass: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        for &cell in cells {
            self.reveal_map_cell(cell, final_pass, native_cells, MapRevealProjection::Source);
        }
    }

    pub(super) fn refresh_ground_frames(
        &mut self,
        cells: &[(u16, u16)],
        bounds: CellBounds,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {

        if self.frames_current_within(bounds, native_cells) {
            if cfg!(debug_assertions) {
                for &cell in cells {
                    let index = self
                        .interior_index(cell, native_cells)
                        .filter(|&index| !self.stale_frames.is_stale(index))
                        .unwrap_or_else(|| panic!("{cell:?} is outside its border's bounds"));
                    self.check_skipped_frame(cell, index);
                }
            }
            return;
        }
        for &cell in cells {
            let (key, frame) = match self.interior_index(cell, native_cells) {
                Some(index) if !self.stale_frames.is_stale(index) => {
                    self.check_skipped_frame(cell, index);
                    continue;
                }
                Some(index) => {
                    self.stale_frames.clear(index, self.ground_flags.len());
                    (
                        VisibilityCell::Real(index),
                        self.interior_edge_frame(index, false),
                    )
                }
                None => {
                    let frame = self.map_cell_edge_frame(cell, false, native_cells);
                    let key = self.visibility_cell(cell, native_cells);
                    if let VisibilityCell::Real(index) = key {
                        self.stale_frames.mark(index);
                    }
                    (key, frame)
                }
            };
            let cache = match key {
                VisibilityCell::Real(index) => &mut self.map_cell_edge_cache[index],
                VisibilityCell::Dummy => &mut self.dummy_visibility.cache,
            };
            cache.frames[0] = frame;
        }
    }

    fn frames_current_within(
        &self,
        bounds: CellBounds,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let ((x0, y0), (x1, y1)) = (bounds.min, bounds.max);
        if x0 == 0
            || y0 == 0
            || u32::from(x1) + 1 >= u32::from(self.width)
            || u32::from(y1) + 1 >= u32::from(self.height)
        {
            return false;
        }
        let interior = match native_cells {
            Some(cells) => match cells.terrain().interior_cells() {
                Some(interior) => Some(interior),
                None => return false,
            },
            None => None,
        };
        let width = usize::from(self.width);
        (y0..=y1).all(|y| {
            let row = usize::from(y) * width;
            !self
                .stale_frames
                .any_within(row + usize::from(x0), row + usize::from(x1))
                && interior.is_none_or(|interior| interior.contains_row(y, x0, x1))
        })
    }

    fn check_skipped_frame(&self, cell: (u16, u16), index: usize) {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.map_cell_edge_cache[index].frames[0]
                    == self.interior_edge_frame(index, false),
            "{cell:?}'s ground frame is not the one its bits give"
        );
    }

    fn map_cell_parts(&self, key: VisibilityCell) -> (u8, MapCellEdgeCache) {
        match key {
            VisibilityCell::Real(index) => {
                (self.ground_flags[index], self.map_cell_edge_cache[index])
            }
            VisibilityCell::Dummy => (self.dummy_visibility.ground, self.dummy_visibility.cache),
        }
    }

    fn map_cell_parts_mut(
        &mut self,
        key: VisibilityCell,
    ) -> (&mut ShroudKnowledge, &mut u8, &mut MapCellEdgeCache) {
        match key {
            VisibilityCell::Real(index) => (
                &mut self.shroud_knowledge[index],
                &mut self.ground_flags[index],
                &mut self.map_cell_edge_cache[index],
            ),
            VisibilityCell::Dummy => (
                &mut self.dummy_visibility.knowledge,
                &mut self.dummy_visibility.ground,
                &mut self.dummy_visibility.cache,
            ),
        }
    }

    pub(crate) fn hash_map_cell_edge_cache(&self, hasher: &mut impl Hasher) {

        crate::util::state_hasher::hash_record_iter(
            self.map_cell_edge_cache.len(),
            self.map_cell_edge_cache.iter(),
            hasher,
            MapCellEdgeCache::hash_record,
        );
        if self
            .map_cell_edge_cache
            .iter()
            .any(|c| c.pending_fog || c.objects_fogged)
        {
            b"native-fog-cell-flags-v1".hash(hasher);
            for cache in &self.map_cell_edge_cache {
                cache.pending_fog.hash(hasher);
                cache.objects_fogged.hash(hasher);
            }
        }
        if self.dummy_visibility != DummyVisibility::default() {
            b"native-dummy-visibility-v1".hash(hasher);
            self.dummy_visibility.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn map_cell_edge_cache_for_test(&self, cell: (u16, u16)) -> ([i8; 2], u32) {
        let cache = self.map_cell_edge_cache[self.index(cell.0, cell.1).unwrap()];
        (
            cache.frames,
            u32::from(cache.initialized) * 2 | u32::from(cache.fog_open),
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FogState {
    pub(crate) fn assert_sight_projection_consistent(&self, cells: Option<&NativeCellQuery<'_>>) {
        for (&(id, viewer), admission) in &self.sight_admissions {
            if !admission.latched {
                continue;
            }
            let vis = &self.by_owner[&viewer];
            for &cell in &admission.cells {
                let key = vis.visibility_cell(cell, cells);
                let (ground, _) = vis.map_cell_parts(key);
                assert_eq!(
                    ground & (GROUND_VISIBLE | GROUND_OPEN),
                    GROUND_VISIBLE | GROUND_OPEN,
                    "source {id}: footprint cell {cell:?} lost its ground bits"
                );
            }
        }
        for vis in self.by_owner.values() {
            vis.assert_tracked();
        }
    }
}

fn with_shroud_pending(body: impl FnOnce(&mut Vec<(u16, u16)>)) {
    thread_local! {
        static PENDING: std::cell::RefCell<Vec<(u16, u16)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    PENDING.with(|slot| match slot.try_borrow_mut() {
        Ok(mut pending) => {
            pending.clear();
            body(&mut pending);
        }
        Err(_) => {
            let mut pending = Vec::new();
            body(&mut pending);
        }
    });
}

fn diamond_rows_are_exact(size: (i32, i32)) -> bool {
    let (width, height) = size;
    let Some(doubled) = height.checked_mul(2) else {
        return false;
    };
    let Some(far) = width.checked_add(doubled) else {
        return false;
    };
    (-1_048_576..1_048_576).contains(&width) && (-1_048_576..1_048_576).contains(&far)
}

fn diamond_xs(size: (i32, i32), y: u16, side: u16) -> std::ops::Range<u16> {
    let near = i64::from(size.0);
    let far = near + i64::from(size.1) * 2;
    let y = i64::from(y);
    let side = i64::from(side);
    let lo = (near - y).max(y - near) + 1;
    let hi = (far - y).min(near + y - 1);
    let lo = lo.clamp(0, side);
    let hi = hi.clamp(-1, side - 1);
    if lo > hi {
        return 0..0;
    }
    (lo as u16)..(hi as u16 + 1)
}

impl FogState {

    pub(crate) fn grow_shroud(
        &mut self,
        viewer: InternedId,
        size: (i32, i32),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let side = crate::map::cell_index::CellGrid::for_map_size(size.0, size.1).side();
        // Pass 2 consumes every diamond cell that is pending after the frontier
        // mark, including bits set before this call. Many coordinates share one
        // dummy record, and only the first of those aliases can take the bit.
        // The pending list is reused across growth ticks; a nested call keeps
        // its own buffer so the outer scan is not cleared under it.
        with_shroud_pending(|pending_cells| {
        let mut dummy_queued = false;
        // The square address space is larger than the playfield diamond. Each row's
        // x span is the same cells the containment test would keep, in the same order.
        let exact_rows = diamond_rows_are_exact(size);
        for y in 0..side {
            let xs = if exact_rows {
                diamond_xs(size, y, side)
            } else {
                0..side
            };
            for x in xs {
                if !exact_rows
                    && !crate::map::playfield::size_diamond_contains(
                        size.0,
                        size.1,
                        (x as i16, y as i16),
                    )
                {
                    continue;
                }
                let cell = (x, y);
                let key = vis.visibility_cell(cell, native_cells);
                let (frontier, is_pending) = {
                    let (state, ground, _) = vis.map_cell_parts_mut(key);
                    let frontier = *ground & (GROUND_VISIBLE | GROUND_OPEN) == GROUND_VISIBLE;
                    if frontier {
                        state.mark_pending();
                    }
                    (frontier, state.pending())
                };
                if frontier {
                    if let VisibilityCell::Real(index) = key {
                        vis.publish_knowledge(index);
                    }
                }
                let queue = match key {
                    VisibilityCell::Dummy => {
                        let include = is_pending && !dummy_queued;
                        if include {
                            dummy_queued = true;
                        }
                        include
                    }
                    VisibilityCell::Real(_) => is_pending,
                };
                if queue {
                    pending_cells.push(cell);
                }
            }
        }
        for cell in pending_cells.iter().copied() {
            let key = vis.visibility_cell(cell, native_cells);
            let before = vis.edge_inputs(key);
            let (state, ground, _) = vis.map_cell_parts_mut(key);

            if !state.take_pending() {
                continue;
            }
            let hide = *ground & GROUND_VISIBLE != 0;
            if hide {
                *ground &= !(GROUND_VISIBLE | GROUND_OPEN);
                state.hide();
            }
            vis.note_edge_inputs(key, before);
            if let VisibilityCell::Real(index) = key {
                if hide {
                    vis.tracked.cleared.push(index as u32);
                }
                vis.publish_knowledge(index);
            }
            if hide {
                for neighbor in cell_neighbors(cell) {
                    let key = vis.visibility_cell(neighbor, native_cells);
                    let before = vis.edge_inputs(key);
                    let (_, ground, _) = vis.map_cell_parts_mut(key);
                    *ground &= !GROUND_OPEN;
                    vis.note_edge_inputs(key, before);
                    if let VisibilityCell::Real(index) = key {
                        vis.publish_knowledge(index);
                    }
                }
            }
        }
        });
    }

    pub(crate) fn clear_pending_fog(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            let key = vis.visibility_cell(cell, native_cells);
            vis.map_cell_parts_mut(key).2.pending_fog = false;
        }
    }

    pub(crate) fn admits_fog_reveal(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.by_owner.get_mut(&viewer).is_some_and(|vis| {
            let (ground, cache) = vis.map_cell_parts(vis.visibility_cell(cell, native_cells));
            !(cache.fog_open && cache.initialized) && ground & GROUND_VISIBLE != 0
        })
    }

    pub(crate) fn begin_fog_reveal(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let old = vis.map_cell_parts(key).1;
        vis.set_cell_initialized(key, true);
        vis.map_cell_parts_mut(key).2.pending_fog = false;
        let frame = vis.map_cell_edge_frame(cell, true, native_cells);
        let cache = vis.map_cell_parts_mut(key).2;
        cache.frames[1] = frame;
        if frame == -1 {
            cache.fog_open = true;
        }
        (!old.initialized || frame != old.frames[1]).then_some(MapCellNotification {
            cell,
            fresh: !old.initialized,
            clean_fog: !old.initialized,
        })
    }

    pub(crate) fn fog_cell_initialized(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.by_owner.get(&viewer).is_some_and(|vis| {
            vis.map_cell_parts(vis.visibility_cell(cell, native_cells))
                .1
                .initialized
        })
    }

    pub(crate) fn mark_pending_fog(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> PendingFogMark {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let shared_dummy = matches!(key, VisibilityCell::Dummy);
        let cache = vis.map_cell_parts_mut(key).2;
        if cache.initialized && !cache.fog_open {
            cache.pending_fog = true;
        }
        PendingFogMark {
            pending: cache.pending_fog,
            shared_dummy,
        }
    }

    pub(crate) fn take_pending_fog(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let Some(vis) = self.by_owner.get_mut(&viewer) else {
            return false;
        };
        let key = vis.visibility_cell(cell, native_cells);
        std::mem::take(&mut vis.map_cell_parts_mut(key).2.pending_fog)
    }

    pub(crate) fn begin_fog_regrowth_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let old = vis.map_cell_parts(key).1;
        let was_known = old.initialized || old.fog_open;
        vis.set_cell_initialized(key, false);
        let cache = vis.map_cell_parts_mut(key).2;
        cache.fog_open = false;
        cache.frames[1] = -2;
        was_known
    }

    pub(crate) fn refresh_regrown_fog_neighbor(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let own_cell = match (key, native_cells) {
            (VisibilityCell::Dummy, Some(cells)) => {
                let (x, y) = cells.coord(NativeCellIdentity::Dummy);
                (x as u16, y as u16)
            }
            _ => cell,
        };
        let frame = vis.map_cell_edge_frame(own_cell, true, native_cells);
        let cache = vis.map_cell_parts_mut(key).2;
        if frame == -2 && cache.frames[1] != -2 {
            return true;
        }
        if (cache.fog_open || frame != cache.frames[1]) && frame >= 0 && cache.frames[1] >= -1 {
            cache.frames[1] = frame;
            cache.fog_open = false;
            vis.set_cell_initialized(key, true);
        }
        false
    }

    pub(crate) fn is_cell_object_fogged(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.by_owner.get(&viewer).is_some_and(|vis| {
            vis.map_cell_parts(vis.visibility_cell(cell, native_cells))
                .1
                .objects_fogged
        })
    }

    pub(crate) fn set_cell_object_fogged(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
        value: bool,
    ) {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        vis.map_cell_parts_mut(key).2.objects_fogged = value;
    }

    pub(crate) fn conceal_map_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let key = vis.visibility_cell(cell, native_cells);
        let before = vis.edge_inputs(key);
        let (state, ground, _) = vis.map_cell_parts_mut(key);
        if !state.conceal() {
            return;
        }
        *ground &= !(GROUND_VISIBLE | GROUND_OPEN);
        vis.note_edge_inputs(key, before);
        if let VisibilityCell::Real(index) = key {
            vis.tracked.cleared.push(index as u32);
            vis.publish_knowledge(index);
        }
    }

    pub(crate) fn sweep_pending_map_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self.by_owner.get_mut(&viewer)?;
        let key = vis.visibility_cell(cell, native_cells);
        let before = vis.edge_inputs(key);
        let (state, ground, cache) = vis.map_cell_parts_mut(key);
        if !state.pending() {
            return None;
        }
        state.sweep();
        *ground &= !(GROUND_VISIBLE | GROUND_OPEN);
        let notify = cache.frames[0] == -2;
        vis.set_cell_initialized(key, false);
        vis.map_cell_parts_mut(key).2.fog_open = false;
        vis.note_edge_inputs(key, before);
        if let VisibilityCell::Real(index) = key {
            vis.tracked.cleared.push(index as u32);
            vis.publish_knowledge(index);
        }
        notify.then_some(MapCellNotification {
            cell,
            fresh: true,
            clean_fog: false,
        })
    }

    pub(crate) fn refresh_map_cell_ground_frame(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self.by_owner.get_mut(&viewer)?;
        let frame = vis.map_cell_edge_frame(cell, false, native_cells);
        let key = vis.visibility_cell(cell, native_cells);
        let (_, _, cache) = vis.map_cell_parts_mut(key);
        if frame == cache.frames[0] {
            return None;
        }
        cache.frames[0] = frame;
        if let VisibilityCell::Real(index) = key {
            vis.stale_frames.mark(index);
        }
        (frame == -2).then_some(MapCellNotification {
            cell,
            fresh: true,
            clean_fog: false,
        })
    }

    pub(crate) fn map_cell_fully_known(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let Some(vis) = self.by_owner.get_mut(&viewer) else {
            return false;
        };
        let key = vis.visibility_cell(cell, native_cells);
        let (ground, cache) = vis.map_cell_parts(key);
        ground & (GROUND_VISIBLE | GROUND_OPEN) == GROUND_VISIBLE | GROUND_OPEN
            && cache.initialized
            && cache.fog_open
    }

    pub(crate) fn refresh_sight_border(
        &mut self,
        viewer: InternedId,
        origin: (u16, u16, i32),
        radius: i32,
        inner: i32,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        let inputs = (origin, radius, inner);
        if self.border_geometry.inputs != Some(inputs) {
            self.border_geometry.cells = super::sight_border_cells(origin, radius, inner);
            self.border_geometry.bounds = CellBounds::of(&self.border_geometry.cells);
            self.border_geometry.inputs = Some(inputs);
        }
        let Some(bounds) = self.border_geometry.bounds else {
            return;
        };
        self.by_owner.write(
            viewer,
            (self.width, self.height),
            PlaneWrite::Border { bounds },
            &self.border_geometry.cells,
            native_cells,
        );
    }

    pub(crate) fn reveal_forced_map_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let lookup = vis.lookup_map_cell(cell, native_cells);
        let key = lookup.key();
        let before = vis.edge_inputs(key);
        let (ground, old) = vis.map_cell_parts(key);
        let fresh = !(old.initialized && ground & GROUND_VISIBLE != 0);
        vis.set_cell_initialized(key, true);
        let (state, ground, cache) = vis.map_cell_parts_mut(key);
        cache.pending_fog = false;
        *ground |= GROUND_VISIBLE;
        state.open_mapped();
        if let VisibilityCell::Real(index) = key {
            vis.publish_knowledge(index);
        }
        let frames = vis.store_map_cell_frames(lookup, cell, before, native_cells);

        for neighbor in cell_neighbors(cell) {
            self.propagate_map_cell_edge(viewer, neighbor, false, native_cells);
            self.propagate_map_cell_edge(viewer, neighbor, true, native_cells);
        }
        if !fresh && old.frames == frames {
            return None;
        }
        let cell = match (key, native_cells) {
            (VisibilityCell::Dummy, Some(cells)) => {
                let coord = cells.coord(NativeCellIdentity::Dummy);
                (coord.0 as u16, coord.1 as u16)
            }
            _ => cell,
        };
        Some(MapCellNotification {
            cell,
            fresh,
            clean_fog: !old.initialized,
        })
    }

    pub(crate) fn reveal_map_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        final_pass: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
        projection: MapRevealProjection,
    ) -> Option<MapCellNotification> {
        self.by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height))
            .reveal_map_cell(cell, final_pass, native_cells, projection)
    }

    pub(crate) fn reveal_source_map_cells(
        &mut self,
        viewer: InternedId,
        cells: &[(u16, u16)],
        final_pass: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) {
        if cells.is_empty() {
            return;
        }
        self.by_owner.write(
            viewer,
            (self.width, self.height),
            PlaneWrite::Reveal { final_pass },
            cells,
            native_cells,
        );
    }

    pub fn map_cell_edge_frame(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        fog_channel: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> i8 {
        self.by_owner.get(&viewer).map_or(-2, |vis| {
            vis.map_cell_edge_frame(cell, fog_channel, native_cells)
        })
    }

    pub(crate) fn reveal_cell(
        &mut self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<MapCellNotification> {
        let vis = self
            .by_owner
            .get_or_insert_with(viewer, || OwnerVisibility::new(self.width, self.height));
        let center = vis.visibility_cell(cell, native_cells);
        let before = vis.edge_inputs(center);
        let (state, ground, _) = vis.map_cell_parts_mut(center);
        let fresh = *ground & GROUND_VISIBLE == 0;
        *ground |= GROUND_VISIBLE;
        state.open_mapped();
        if let VisibilityCell::Real(index) = center {
            vis.publish_knowledge(index);
        }
        let frame = self.map_cell_edge_frame(viewer, cell, false, native_cells);
        let vis = self.by_owner.get_mut(&viewer).unwrap();
        let (_, ground, cache) = vis.map_cell_parts_mut(center);
        let changed = fresh || frame != cache.frames[0];
        cache.frames[0] = frame;
        if frame == -1 {
            *ground |= GROUND_OPEN;
        }
        vis.note_edge_inputs(center, before);
        for neighbor in cell_neighbors(cell) {
            self.propagate_map_cell_edge(viewer, neighbor, false, native_cells);
        }
        if !changed {
            return None;
        }
        let cell = match (center, native_cells) {
            (VisibilityCell::Dummy, Some(cells)) => {
                let coord = cells.coord(NativeCellIdentity::Dummy);
                (coord.0 as u16, coord.1 as u16)
            }
            _ => cell,
        };
        Some(MapCellNotification {
            cell,
            fresh,
            clean_fog: false,
        })
    }

    pub(crate) fn propagate_map_cell_edge(
        &mut self,
        viewer: InternedId,
        neighbor: (u16, u16),
        fog_channel: bool,
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        let key = self.by_owner[&viewer].visibility_cell(neighbor, native_cells);
        let (ground, cache) = self.by_owner[&viewer].map_cell_parts(key);
        if if fog_channel {
            cache.fog_open
        } else {
            ground & GROUND_OPEN != 0
        } {
            return false;
        }
        let frame = self.map_cell_edge_frame(viewer, neighbor, fog_channel, native_cells);
        if fog_channel && !cache.initialized && frame != -2 {
            return true;
        }
        let vis = self.by_owner.get_mut(&viewer).unwrap();
        let before = vis.edge_inputs(key);
        let (_, ground, cache) = vis.map_cell_parts_mut(key);
        let channel = usize::from(fog_channel);
        if frame == -1 {
            if fog_channel {
                cache.fog_open = true;
            } else {
                *ground |= GROUND_OPEN;
            }
            vis.note_edge_inputs(key, before);
            for next in cell_neighbors(neighbor) {
                let key = self.by_owner[&viewer].visibility_cell(next, native_cells);
                let frame = self.map_cell_edge_frame(viewer, next, fog_channel, native_cells);
                let vis = self.by_owner.get_mut(&viewer).unwrap();
                let before = vis.edge_inputs(key);
                vis.map_cell_parts_mut(key).2.frames[channel] = frame;
                vis.note_edge_inputs(key, before);
            }
        } else if frame >= 0 {
            cache.frames[channel] = frame;
            vis.note_edge_inputs(key, before);
        }
        false
    }

    pub(super) fn is_dummy_ground_unshrouded(&self, viewer: InternedId) -> bool {
        self.by_owner
            .get(&viewer)
            .is_some_and(|vis| vis.dummy_visibility.ground & GROUND_VISIBLE != 0)
    }
}

impl FogState {

    pub(crate) fn take_edge_cells(
        &mut self,
        viewer: InternedId,
        refresh: bool,
        terrain_size: (u16, u16),
    ) -> Option<ListedEdgeCells> {
        let width = self.width;
        let covers = terrain_size.0 <= self.width && terrain_size.1 <= self.height;
        let Some(vis) = self.by_owner.get_mut(&viewer) else {

            return Some(ListedEdgeCells::default());
        };
        let edges = &mut vis.edge_cells;
        let listed = if refresh {
            std::mem::take(&mut edges.changed)
        } else {
            std::mem::take(&mut edges.pending)
        };
        let beside_dummy = refresh && std::mem::take(&mut edges.dummy_changed);
        let nested = edges.walking > 0;
        edges.walking += 1;
        if !edges.complete || !covers || nested {
            return None;
        }
        Some(ListedEdgeCells {
            cells: cells_of(&listed, width),
            beside_dummy,
        })
    }

    pub(crate) fn finish_edge_walk(&mut self, viewer: InternedId) {

        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            vis.edge_cells.walking = vis.edge_cells.walking.saturating_sub(1);
        }
    }

    pub(crate) fn edge_cells_listed(&self, viewer: InternedId, refresh: bool) -> usize {
        self.by_owner.get(&viewer).map_or(0, |vis| {
            if refresh {
                vis.edge_cells.changed.len()
            } else {
                vis.edge_cells.pending.len()
            }
        })
    }

    pub(crate) fn edge_cells_since(
        &self,
        viewer: InternedId,
        refresh: bool,
        mark: usize,
    ) -> ListedEdgeCells {
        let Some(vis) = self.by_owner.get(&viewer) else {
            return ListedEdgeCells::default();
        };
        let edges = &vis.edge_cells;
        let list = if refresh {
            &edges.changed
        } else {
            &edges.pending
        };
        ListedEdgeCells {
            cells: cells_of(list.get(mark..).unwrap_or_default(), self.width),
            beside_dummy: refresh && edges.dummy_changed,
        }
    }

    pub(crate) fn relist_edge_cells(
        &mut self,
        viewer: InternedId,
        refresh: bool,
        cells: impl IntoIterator<Item = (u16, u16)>,
    ) {
        let Some(vis) = self.by_owner.get_mut(&viewer) else {
            return;
        };
        for (x, y) in cells {
            if let Some(index) = vis.index(x, y) {
                let edges = &mut vis.edge_cells;
                if refresh {
                    edges.changed.push(index as u32);
                } else {
                    edges.pending.push(index as u32);
                }
            }
        }
    }

    pub(crate) fn untrack_edge_cells(&mut self, viewer: InternedId) {
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            vis.edge_cells = EdgeCells::default();
        }
    }

    pub(crate) fn complete_edge_cells(&mut self, viewer: InternedId) {
        if let Some(vis) = self.by_owner.get_mut(&viewer) {
            vis.edge_cells.complete = true;
        }
    }

    pub(crate) fn ground_frame_reads_neighbors(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        native_cells: Option<&NativeCellQuery<'_>>,
    ) -> bool {
        self.by_owner.get(&viewer).is_some_and(|vis| {
            let (ground, cache) = vis.map_cell_parts(vis.visibility_cell(cell, native_cells));
            edge_frame_gates(ground, cache, false).1
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FogState {

    pub(crate) fn assert_edge_cell_tracked(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
        beside_dummy: bool,
        cells: &NativeCellQuery<'_>,
    ) {
        let Some(vis) = self.by_owner.get(&viewer) else {
            return;
        };
        let VisibilityCell::Real(index) = vis.visibility_cell(cell, Some(cells)) else {
            return;
        };
        let edges = &vis.edge_cells;
        if !edges.complete {
            return;
        }
        assert!(
            !vis.shroud_knowledge[index].pending() || edges.pending.contains(&(index as u32)),
            "{cell:?}: unlisted pending cell"
        );
        if self.map_cell_edge_frame(viewer, cell, false, Some(cells))
            == vis.map_cell_edge_cache[index].frames[0]
        {
            return;
        }
        let listed = std::iter::once((0, 0))
            .chain(ROW_NEIGHBORS)
            .any(|(dx, dy)| {
                let (x, y) = (
                    (cell.0 as i16).wrapping_add(dx) as u16,
                    (cell.1 as i16).wrapping_add(dy) as u16,
                );
                vis.index(x, y)
                    .is_some_and(|index| edges.changed.contains(&(index as u32)))
            });
        assert!(
            listed || beside_dummy && edges.dummy_changed,
            "{cell:?}: unlisted stale ground frame"
        );
    }
}

fn cells_of(indices: &[u32], width: u16) -> Vec<(u16, u16)> {
    let width = u32::from(width);
    indices
        .iter()
        .map(|&index| ((index % width) as u16, (index / width) as u16))
        .collect()
}

fn cell_neighbors(cell: (u16, u16)) -> impl Iterator<Item = (u16, u16)> {
    crate::util::direction::DIRECTION_DELTAS
        .into_iter()
        .map(move |(dx, dy)| {
            (
                (cell.0 as i16).wrapping_add(dx as i16) as u16,
                (cell.1 as i16).wrapping_add(dy as i16) as u16,
            )
        })
}

#[rustfmt::skip]
pub const SHROUD_EDGE_LUT: [u8; 256] = [

    0xFF, 0x21, 0x02, 0x02, 0x22, 0x25, 0x02, 0x02,
    0x04, 0x1A, 0x06, 0x06, 0x04, 0x1A, 0x06, 0x06,

    0x23, 0x2D, 0x11, 0x11, 0x26, 0x29, 0x11, 0x11,
    0x04, 0x1A, 0x06, 0x06, 0x04, 0x1A, 0x06, 0x06,

    0x08, 0x15, 0x0A, 0x0A, 0x1B, 0x1F, 0x0A, 0x0A,
    0x0C, 0x17, 0x0E, 0x0E, 0x0C, 0x17, 0x0E, 0x0E,

    0x08, 0x15, 0x0A, 0x0A, 0x1B, 0x1F, 0x0A, 0x0A,
    0x0C, 0x17, 0x0E, 0x0E, 0x0C, 0x17, 0x0E, 0x0E,

    0x20, 0x24, 0x19, 0x19, 0x2C, 0x28, 0x19, 0x19,
    0x13, 0x1E, 0x14, 0x14, 0x13, 0x1E, 0x14, 0x14,

    0x27, 0x2B, 0x1D, 0x1D, 0x2A, 0x2E, 0x1D, 0x1D,
    0x13, 0x1E, 0x14, 0x14, 0x13, 0x1E, 0x14, 0x14,

    0x08, 0x15, 0x0A, 0x0A, 0x1B, 0x1F, 0x0A, 0x0A,
    0x0C, 0x17, 0x0E, 0x0E, 0x0C, 0x17, 0x0E, 0x0E,

    0x08, 0x15, 0x0A, 0x0A, 0x1B, 0x1F, 0x0A, 0x0A,
    0x0C, 0x17, 0x0E, 0x0E, 0x0C, 0x17, 0x0E, 0x0E,

    0x01, 0x01, 0x03, 0x03, 0x10, 0x10, 0x03, 0x03,
    0x05, 0x05, 0x07, 0x07, 0x05, 0x05, 0x07, 0x07,

    0x18, 0x18, 0x12, 0x12, 0x1C, 0x1C, 0x12, 0x12,
    0x05, 0x05, 0x07, 0x07, 0x05, 0x05, 0x07, 0x07,

    0x09, 0x09, 0x0B, 0x0B, 0x16, 0x16, 0x0B, 0x0B,
    0x0D, 0x0D, 0xFE, 0xFE, 0x0D, 0x0D, 0xFE, 0xFE,

    0x09, 0x09, 0x0B, 0x0B, 0x16, 0x16, 0x0B, 0x0B,
    0x0D, 0x0D, 0xFE, 0xFE, 0x0D, 0x0D, 0xFE, 0xFE,

    0x01, 0x01, 0x03, 0x03, 0x10, 0x10, 0x03, 0x03,
    0x05, 0x05, 0x07, 0x07, 0x05, 0x05, 0x07, 0x07,

    0x18, 0x18, 0x12, 0x12, 0x1C, 0x1C, 0x12, 0x12,
    0x05, 0x05, 0x07, 0x07, 0x05, 0x05, 0x07, 0x07,

    0x09, 0x09, 0x0B, 0x0B, 0x16, 0x16, 0x0B, 0x0B,
    0x0D, 0x0D, 0xFE, 0xFE, 0x0D, 0x0D, 0xFE, 0xFE,

    0x09, 0x09, 0x0B, 0x0B, 0x16, 0x16, 0x0B, 0x0B,
    0x0D, 0x0D, 0xFE, 0xFE, 0x0D, 0x0D, 0xFE, 0xFE,
];

#[cfg(test)]
mod diamond_row_checks {
    use super::{diamond_rows_are_exact, diamond_xs};

    #[test]
    fn each_row_span_is_the_diamond_containment_test() {
        for (width, height) in [(0, 0), (1, 0), (4, 4), (50, 50), (128, 40), (200, 50), (-3, 8)] {
            let size = (width, height);
            assert!(diamond_rows_are_exact(size), "{width}x{height}");
            let side = crate::map::cell_index::CellGrid::for_map_size(width, height).side();
            for y in 0..side {
                let xs = diamond_xs(size, y, side);
                for x in 0..side {
                    let inside = crate::map::playfield::size_diamond_contains(
                        width,
                        height,
                        (x as i16, y as i16),
                    );
                    assert_eq!(
                        xs.contains(&x),
                        inside,
                        "{width}x{height} cell ({x},{y}) side {side}"
                    );
                }
            }
        }
    }
}
