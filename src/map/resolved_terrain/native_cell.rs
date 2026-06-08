use super::bridge_flags::refresh_runtime_bridge_projection;
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SharedCellDummySnapshot {
    pub coord: (i32, i32),
    pub level: i8,
    pub slope_type: u8,

    pub bridge_flags_0x1180: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellClassProjectionView {
    pub signed_level: i32,
    pub raw_flags_0x1180: u32,
}

#[derive(Debug, Clone)]
pub struct SharedCellDummy {
    state: Arc<SharedCellDummyState>,
}

#[derive(Debug)]
struct SharedCellDummyState {
    cell: AtomicU64,

    land_type: AtomicI32,

    raw_flags: AtomicU32,

    native_anchor: AtomicU64,

    overlay: AtomicU64,

    smudge: AtomicU64,

    tube_index: AtomicI16,

    neighbor_count: AtomicU8,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedSharedCellDummy {
    cell: u64,
    land_type: i32,
    raw_flags: u32,
    native_anchor: Option<NativeCellIdentity>,
    overlay: u64,
    smudge: u64,
    tube_index: i16,
    neighbor_count: u8,
}

thread_local! {

    static DETACHED_CELL: std::cell::Cell<Option<DetachedWord>> =
        const { std::cell::Cell::new(None) };
}

#[must_use = "dropping the run ends it at once"]
pub(crate) struct DetachedRun {
    enclosing: Option<DetachedWord>,

    _thread: std::marker::PhantomData<*const ()>,
}

impl Drop for DetachedRun {
    fn drop(&mut self) {
        DETACHED_CELL.set(self.enclosing);
    }
}

#[derive(Clone, Copy)]
struct DetachedWord {

    address: usize,
    word: u64,

    changed: bool,
}

#[derive(Debug)]
pub struct NativeCellQuery<'a> {
    terrain: &'a ResolvedTerrainGrid,
    dummy: std::borrow::Cow<'a, SharedCellDummy>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct NativeLocalCellCursor {
    x: i32,
    y: i32,
}

impl NativeLocalCellCursor {
    pub(crate) fn reset(bounds: PlayfieldBounds) -> Self {
        Self {
            x: bounds.off_fc.wrapping_add(bounds.off_100).wrapping_add(1),
            y: bounds
                .base
                .wrapping_sub(bounds.off_fc)
                .wrapping_add(bounds.off_100),
        }
    }

    pub(crate) fn next_in_query(
        &mut self,
        bounds: PlayfieldBounds,
        query: &NativeCellQuery<'_>,
    ) -> Option<NativeCellIdentity> {
        let limit = bounds
            .off_100
            .wrapping_add(bounds.off_108)
            .wrapping_mul(2)
            .wrapping_add(bounds.base)
            .wrapping_add(12);
        let threshold = bounds
            .off_fc
            .wrapping_add(bounds.off_104)
            .wrapping_mul(2)
            .wrapping_sub(bounds.base)
            .wrapping_sub(2);
        while self.x.wrapping_add(self.y) <= limit {
            let candidate = (self.x as i16, self.y as i16);
            if self.x.wrapping_sub(self.y) < threshold {
                self.x = self.x.wrapping_add(1);
                self.y = self.y.wrapping_sub(1);
            } else {
                let odd = self
                    .x
                    .wrapping_sub(bounds.base)
                    .wrapping_add(self.y)
                    .wrapping_sub(1)
                    & 1
                    != 0;
                let adjustment = bounds.off_104.wrapping_sub(if odd { 2 } else { 1 });
                self.x = self.x.wrapping_sub(adjustment);
                self.y = self.y.wrapping_add(adjustment);
                if odd {
                    self.y = self.y.wrapping_add(1);
                } else {
                    self.x = self.x.wrapping_add(1);
                }
            }
            let (level, slope) = query.ground_fields(query.lookup(candidate));
            if bounds.contains_height_aware_packed(
                i32::from(candidate.0),
                i32::from(candidate.1),
                level as i8,
                slope,
            ) {
                return Some(query.lookup(candidate));
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NativeAllocatedCellCursor {
    x: i32,
    y: i32,
    remaining: i32,
}

impl NativeAllocatedCellCursor {
    pub(crate) fn reset(size_width: i32) -> Self {
        Self {
            x: 1,
            y: size_width,
            remaining: size_width.wrapping_sub(1),
        }
    }

    pub(super) fn at(x: i32, y: i32, remaining: i32) -> Self {
        Self { x, y, remaining }
    }

    pub(crate) fn next_in_terrain(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        size_width: i32,
    ) -> Option<NativeCellIdentity> {
        let grid = terrain.cell_grid();
        let index = self.y.wrapping_shl(grid.shift()).wrapping_add(self.x);
        let selected = grid
            .coord_from_index(i64::from(index))
            .and_then(|(x, y)| terrain.native_fixed_cell_index(x as i16, y as i16))
            .map(NativeCellIdentity::Real);
        self.advance(size_width);
        selected
    }

    pub(crate) fn take_coord(&mut self, size_width: i32) -> (i32, i32) {
        let at = (self.x, self.y);
        self.advance(size_width);
        at
    }

    pub(super) fn advance(&mut self, size_width: i32) {
        if self.remaining != 0 {
            self.x = self.x.wrapping_add(1);
            self.y = self.y.wrapping_sub(1);
            self.remaining = self.remaining.wrapping_sub(1);
        } else {
            (self.x, self.y) = (self.y, self.x);
            if self
                .x
                .wrapping_sub(size_width)
                .wrapping_sub(1)
                .wrapping_add(self.y)
                & 1
                == 0
            {
                self.remaining = size_width.wrapping_sub(2);
                self.x = self.x.wrapping_add(1);
            } else {
                self.remaining = size_width.wrapping_sub(1);
                self.y = self.y.wrapping_add(1);
            }
        }
    }
}

impl<'a> NativeCellQuery<'a> {

    pub fn canonical(terrain: &'a ResolvedTerrainGrid) -> Self {
        Self {
            terrain,
            dummy: std::borrow::Cow::Borrowed(&terrain.shared_cell_dummy),
        }
    }

    pub fn isolated(terrain: &'a ResolvedTerrainGrid) -> Self {
        Self {
            terrain,
            dummy: std::borrow::Cow::Owned(terrain.shared_cell_dummy.fork_query_identity()),
        }
    }

    pub fn for_local_input(terrain: &'a ResolvedTerrainGrid, network: bool) -> Self {
        if network {
            Self::isolated(terrain)
        } else {
            Self::canonical(terrain)
        }
    }

    pub fn terrain(&self) -> &'a ResolvedTerrainGrid {
        self.terrain
    }
    pub fn dummy(&self) -> SharedCellDummy {
        self.dummy.as_ref().clone()
    }

    pub fn lookup(&self, coord: (i16, i16)) -> NativeCellIdentity {
        self.terrain
            .native_fixed_cell_index(coord.0, coord.1)
            .map_or_else(
                || {
                    self.dummy
                        .stamp_coord(i32::from(coord.0), i32::from(coord.1));
                    NativeCellIdentity::Dummy
                },
                NativeCellIdentity::Real,
            )
    }

    pub fn lookup_world(&self, x: i32, y: i32) -> NativeCellIdentity {
        let (x, y) = (x / 256, y / 256);
        let grid = self.terrain.cell_grid();
        let index = y.wrapping_shl(grid.shift()).wrapping_add(x);
        if let Some((rx, ry)) = grid.coord_from_index(i64::from(index))
            && let Some(real) = self.terrain.native_fixed_cell_index(rx as i16, ry as i16)
        {
            return NativeCellIdentity::Real(real);
        }
        self.dummy
            .stamp_coord(i32::from(x as i16), i32::from(y as i16));
        NativeCellIdentity::Dummy
    }

    pub fn coord(&self, cell: NativeCellIdentity) -> (i16, i16) {
        match cell {
            NativeCellIdentity::Real(_) => self.terrain.native_cell_coord(cell),
            NativeCellIdentity::Dummy => {
                let (x, y) = self.dummy.snapshot().coord;
                (x as i16, y as i16)
            }
        }
    }

    pub fn neighbor(&self, cell: NativeCellIdentity, direction: usize) -> NativeCellIdentity {
        let Some(&(dx, dy)) = crate::util::direction::DIRECTION_DELTAS.get(direction) else {
            return cell;
        };
        let (x, y) = self.coord(cell);
        self.lookup((x.wrapping_add(dx as i16), y.wrapping_add(dy as i16)))
    }

    pub fn ground_fields(&self, cell: NativeCellIdentity) -> (u8, u8) {
        match cell {
            NativeCellIdentity::Real(_) => self.terrain.native_cell_ground_fields(cell),
            NativeCellIdentity::Dummy => {
                let state = self.dummy.snapshot();
                (state.level as u8, state.slope_type)
            }
        }
    }

    pub fn flags(&self, cell: NativeCellIdentity) -> u32 {
        match cell {
            NativeCellIdentity::Real(_) => self.terrain.native_cell_flags(cell),
            NativeCellIdentity::Dummy => self.dummy.raw_flags(),
        }
    }

    pub(crate) fn dummy_overlay_identity(&self) -> i32 {
        self.dummy.overlay_identity_state().0
    }

    pub fn land_type(&self, cell: NativeCellIdentity) -> i32 {
        match cell {
            NativeCellIdentity::Real(index) => i32::from(self.terrain.cells[index].land_type),
            NativeCellIdentity::Dummy => self.dummy.land_type(),
        }
    }

    pub(crate) fn projection_view(&self, x: i32, y: i32) -> CellClassProjectionView {
        let cell = self.lookup((x as i16, y as i16));
        CellClassProjectionView {
            signed_level: i32::from(self.ground_fields(cell).0 as i8),
            raw_flags_0x1180: self.flags(cell) & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
        }
    }
}

const SHARED_DUMMY_DEFAULT_OVERLAY: u64 = u32::MAX as u64;

const SHARED_DUMMY_DEFAULT_SMUDGE: u64 = u32::MAX as u64;

impl Default for SharedCellDummy {
    fn default() -> Self {
        Self::fresh()
    }
}

impl SharedCellDummy {
    pub fn fresh() -> Self {
        Self {
            state: Arc::new(SharedCellDummyState {
                cell: AtomicU64::new(0),
                land_type: AtomicI32::new(0),
                raw_flags: AtomicU32::new(0),
                native_anchor: AtomicU64::new(0),
                overlay: AtomicU64::new(SHARED_DUMMY_DEFAULT_OVERLAY),
                smudge: AtomicU64::new(SHARED_DUMMY_DEFAULT_SMUDGE),
                tube_index: AtomicI16::new(-1),
                neighbor_count: AtomicU8::new(0),
            }),
        }
    }

    pub(crate) fn fork_query_identity(&self) -> Self {
        Self {
            state: Arc::new(SharedCellDummyState {
                cell: AtomicU64::new(self.cell_word()),
                land_type: AtomicI32::new(self.land_type()),
                raw_flags: AtomicU32::new(self.state.raw_flags.load(Ordering::Relaxed)),
                native_anchor: AtomicU64::new(self.state.native_anchor.load(Ordering::Relaxed)),
                overlay: AtomicU64::new(self.state.overlay.load(Ordering::Relaxed)),
                smudge: AtomicU64::new(self.state.smudge.load(Ordering::Relaxed)),
                tube_index: AtomicI16::new(self.state.tube_index.load(Ordering::Relaxed)),
                neighbor_count: AtomicU8::new(self.neighbor_count()),
            }),
        }
    }

    pub(crate) fn saved_continuation(&self) -> SavedSharedCellDummy {
        SavedSharedCellDummy {
            cell: self.cell_word(),
            land_type: self.land_type(),
            raw_flags: self.raw_flags(),
            native_anchor: self.native_anchor(),
            overlay: self.state.overlay.load(Ordering::Relaxed),
            smudge: self.state.smudge.load(Ordering::Relaxed),
            tube_index: self.raw_tube_index(),
            neighbor_count: self.neighbor_count(),
        }
    }

    pub(crate) fn restore_saved_continuation(
        &self,
        saved: SavedSharedCellDummy,
        terrain: &ResolvedTerrainGrid,
    ) -> Result<(), &'static str> {
        if let Some(NativeCellIdentity::Real(index)) = saved.native_anchor
            && !terrain
                .cells()
                .get(index)
                .is_some_and(|cell| terrain.cell(cell.rx, cell.ry).is_some())
        {
            return Err("fallback Cell anchor is not allocated");
        }
        if u8::try_from(saved.land_type)
            .ok()
            .and_then(LandType::from_index)
            .is_none()
        {
            return Err("fallback Cell LandType is invalid");
        }
        if ((saved.cell >> 40) as u8) > super::build::MAX_TMP_RAMP_TYPE {
            return Err("fallback Cell slope is outside the native table");
        }
        self.apply_saved_continuation(saved);
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn state_words(&self) -> [u64; 8] {
        [
            self.cell_word(),
            u64::from(self.land_type() as u32),
            u64::from(self.state.raw_flags.load(Ordering::Relaxed)),
            self.state.native_anchor.load(Ordering::Relaxed),
            self.state.overlay.load(Ordering::Relaxed),
            self.state.smudge.load(Ordering::Relaxed),
            u64::from(self.raw_tube_index() as u16),
            u64::from(self.neighbor_count()),
        ]
    }

    pub fn reconstruct_for_map_resize(&self) {
        self.update_cell_word(|_| 0);
        self.state.land_type.store(0, Ordering::Relaxed);

        self.state
            .raw_flags
            .fetch_and(0xff80_0000, Ordering::Relaxed);
        self.state.native_anchor.store(0, Ordering::Relaxed);
        self.state.tube_index.store(-1, Ordering::Relaxed);
        self.state.neighbor_count.store(0, Ordering::Relaxed);
        self.state
            .overlay
            .store(SHARED_DUMMY_DEFAULT_OVERLAY, Ordering::Relaxed);
        self.state
            .smudge
            .store(SHARED_DUMMY_DEFAULT_SMUDGE, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> SharedCellDummySnapshot {
        let packed = self.cell_word();
        SharedCellDummySnapshot {
            coord: (
                i32::from((packed as u16) as i16),
                i32::from(((packed >> 16) as u16) as i16),
            ),
            level: ((packed >> 32) as u8) as i8,
            slope_type: (packed >> 40) as u8,
            bridge_flags_0x1180: self.raw_flags() & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
        }
    }

    pub(crate) fn neighbor_count(&self) -> u8 {
        self.state.neighbor_count.load(Ordering::Relaxed)
    }

    pub fn land_type(&self) -> i32 {
        self.state.land_type.load(Ordering::Relaxed)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_land_type(&self, land_type: i32) {
        self.state.land_type.store(land_type, Ordering::Relaxed);
    }

    pub(crate) fn adjust_neighbor_count(&self, add: bool) {
        self.state
            .neighbor_count
            .fetch_add(if add { 1 } else { u8::MAX }, Ordering::Relaxed);
    }

    pub fn raw_tube_index(&self) -> i16 {
        self.state.tube_index.load(Ordering::Relaxed)
    }

    pub(crate) fn write_raw_tube_index(&self, index: i16) {
        self.state.tube_index.store(index, Ordering::Relaxed);
    }

    pub fn adopt_prepared_load_state(&self, prepared: &Self) {
        self.apply_saved_continuation(prepared.saved_continuation());
    }

    fn apply_saved_continuation(&self, saved: SavedSharedCellDummy) {
        self.state
            .land_type
            .store(saved.land_type, Ordering::Relaxed);
        self.update_cell_word(|_| saved.cell);
        self.state.overlay.store(saved.overlay, Ordering::Relaxed);
        self.state.smudge.store(saved.smudge, Ordering::Relaxed);
        self.write_raw_flags(saved.raw_flags);
        self.write_native_anchor(saved.native_anchor);
        self.state
            .neighbor_count
            .store(saved.neighbor_count, Ordering::Relaxed);
        self.write_raw_tube_index(saved.tube_index);
    }

    pub fn stamp_coord(&self, x: i32, y: i32) {
        let coord = u64::from(x as i16 as u16) | (u64::from(y as i16 as u16) << 16);
        self.update_cell_word(|current| (current & !0xffff_ffff) | coord);
    }

    pub fn detached<R>(&self, work: impl FnOnce() -> R) -> R {
        self.detached_stamps(work).0
    }

    pub(crate) fn detached_stamps<R>(&self, work: impl FnOnce() -> R) -> (R, bool) {
        let _run = self.detach();
        let result = work();
        let changed = DETACHED_CELL.get().is_some_and(|run| run.changed);
        (result, changed)
    }

    pub(crate) fn detach(&self) -> DetachedRun {
        let run = DetachedWord {
            address: self.address(),
            word: self.state.cell.load(Ordering::Relaxed),
            changed: false,
        };
        DetachedRun {
            enclosing: DETACHED_CELL.replace(Some(run)),
            _thread: std::marker::PhantomData,
        }
    }

    fn address(&self) -> usize {
        Arc::as_ptr(&self.state) as usize
    }

    fn cell_word(&self) -> u64 {
        match DETACHED_CELL.get() {
            Some(run) if run.address == self.address() => run.word,
            _ => self.state.cell.load(Ordering::Relaxed),
        }
    }

    fn update_cell_word(&self, update: impl Fn(u64) -> u64) {
        match DETACHED_CELL.get() {
            Some(run) if run.address == self.address() => {
                let word = update(run.word);
                DETACHED_CELL.set(Some(DetachedWord {
                    word,
                    changed: run.changed || word != run.word,
                    ..run
                }));
            }
            _ => {
                let _ =
                    self.state
                        .cell
                        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                            Some(update(current))
                        });
            }
        }
    }

    pub fn same_identity(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }

    pub(crate) fn raw_flags(&self) -> u32 {
        self.state.raw_flags.load(Ordering::Relaxed)
    }

    pub(crate) fn write_raw_flags(&self, flags: u32) {
        self.state.raw_flags.store(flags, Ordering::Relaxed);
    }

    pub(crate) fn native_anchor(&self) -> Option<NativeCellIdentity> {
        match self.state.native_anchor.load(Ordering::Relaxed) {
            0 => None,
            1 => Some(NativeCellIdentity::Dummy),
            value => Some(NativeCellIdentity::Real((value - 2) as usize)),
        }
    }

    pub(crate) fn write_native_anchor(&self, anchor: Option<NativeCellIdentity>) {
        let encoded = match anchor {
            None => 0,
            Some(NativeCellIdentity::Dummy) => 1,
            Some(NativeCellIdentity::Real(index)) => index as u64 + 2,
        };
        self.state.native_anchor.store(encoded, Ordering::Relaxed);
    }

    pub fn overlay_identity_state(&self) -> (i32, u8) {
        let packed = self.state.overlay.load(Ordering::Relaxed);
        (packed as u32 as i32, (packed >> 32) as u8)
    }

    pub(crate) fn write_overlay_identity(&self, identity: i32) {
        let identity = u64::from(identity as u32);
        let _ = self
            .state
            .overlay
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some((current & !u64::from(u32::MAX)) | identity)
            });
    }

    pub(crate) fn write_overlay_state(&self, state: u8) {
        const STATE_MASK: u64 = 0xff << 32;
        let state = u64::from(state) << 32;
        let _ = self
            .state
            .overlay
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some((current & !STATE_MASK) | state)
            });
    }

    pub fn write_overlay_identity_state(&self, identity: i32, state: u8) {
        self.state.overlay.store(
            u64::from(identity as u32) | (u64::from(state) << 32),
            Ordering::Relaxed,
        );
    }

    pub(crate) fn smudge_identity_data(&self) -> (i32, u8) {
        let packed = self.state.smudge.load(Ordering::Relaxed);
        (packed as u32 as i32, (packed >> 32) as u8)
    }

    pub(crate) fn write_smudge_identity_data(&self, identity: i32, data: u8) {
        self.state.smudge.store(
            u64::from(identity as u32) | (u64::from(data) << 32),
            Ordering::Relaxed,
        );
    }

    pub fn overlay_fields(&self) -> (Option<u8>, u8) {
        let (identity, state) = self.overlay_identity_state();
        (u8::try_from(identity).ok(), state)
    }

    pub fn set_overlay_fields(&self, overlay_id: Option<u8>, overlay_data: u8) {
        self.write_overlay_identity_state(overlay_id.map_or(-1, i32::from), overlay_data);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_bridge_flag_slot(&self, slot: BridgeStampSlot, set: bool) {
        let _ = self
            .state
            .raw_flags
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                let mut flags = current;
                crate::map::bridge_facts::apply_modeled_cellclass_bridge_slot(
                    &mut flags, slot, set,
                );
                Some(flags)
            });
    }

    pub(crate) fn bridge_flags_0x1180(&self) -> u32 {
        self.snapshot().bridge_flags_0x1180
    }

    pub(crate) fn retained_bridge_flags(&self) -> u32 {
        self.raw_flags() & RETAINED_CELLCLASS_BRIDGE_FLAG_MASK
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_retained_bridge_flags(&self, flags: u32) {
        self.update_retained_bridge_flags(|_| flags);
    }

    pub(super) fn update_retained_bridge_flags(&self, update: impl Fn(u32) -> u32) {
        let _ = self
            .state
            .raw_flags
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                let flags = update(current) & RETAINED_CELLCLASS_BRIDGE_FLAG_MASK;
                Some((current & !RETAINED_CELLCLASS_BRIDGE_FLAG_MASK) | flags)
            });
    }

    pub(crate) fn apply_retained_bridge_flag_slot(
        &self,
        slot: BridgeStampSlot,
        set: bool,
        direction: u8,
    ) {
        self.update_retained_bridge_flags(|mut flags| {
            crate::map::bridge_facts::apply_retained_cellclass_bridge_slot(
                &mut flags, slot, set, direction,
            );
            flags
        });
    }

    pub(super) fn apply_full_bridge_flag_slot(
        &self,
        slot: BridgeStampSlot,
        stamp: BridgeFlagStamp,
        family: BridgeStampFamily,
        anchor: NativeCellIdentity,
    ) {
        let mut facts = BridgeCellFacts {
            raw_flags: self.raw_flags(),
            ..Default::default()
        };
        crate::map::bridge_facts::apply_bridge_fact_slot(
            &mut facts,
            slot,
            BridgeAnchorRelation {
                anchor: (stamp.anchor.0 as u16, stamp.anchor.1 as u16),
                slot,
                family,
                direction: stamp.direction,
            },
            stamp.set,
        );
        self.write_raw_flags(facts.raw_flags);
        if slot.writes_native_anchor() {
            self.write_native_anchor(stamp.set.then_some(anchor));
        }
        if matches!(
            slot,
            BridgeStampSlot::Anchor
                | BridgeStampSlot::Forward1
                | BridgeStampSlot::Forward2
                | BridgeStampSlot::Opposite
        ) {
            self.write_overlay_state(if stamp.set {
                crate::map::bridge_facts::bridge_setter_state(stamp.direction)
            } else {
                0
            });
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_bridge_flags_0x1180(&self, flags: u32) {
        let _ = self
            .state
            .raw_flags
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some(
                    (current & !MODELED_CELLCLASS_BRIDGE_FLAG_MASK)
                        | (flags & MODELED_CELLCLASS_BRIDGE_FLAG_MASK),
                )
            });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_level_slope(&self, level: i8, slope_type: u8) {
        const LEVEL_SLOPE_MASK: u64 = 0xffff << 32;
        let value = (u64::from(level as u8) << 32) | (u64::from(slope_type) << 40);
        self.update_cell_word(|current| (current & !LEVEL_SLOPE_MASK) | value);
    }

    pub(crate) fn set_level(&self, level: i8) {
        const LEVEL_MASK: u64 = 0xff << 32;
        let value = u64::from(level as u8) << 32;
        self.update_cell_word(|current| (current & !LEVEL_MASK) | value);
    }
}

pub(super) fn native_resolved_cell_index(
    width: u16,
    height: u16,
    native_allocated: Option<&[bool]>,
    cell_count: usize,
    x: i32,
    y: i32,
) -> Option<usize> {
    let grid = crate::map::cell_index::CellGrid::for_extent(width, height);
    let (rx, ry) = grid.canonical_coord(x, y)?;
    let (rx, ry) = (usize::from(rx), usize::from(ry));
    if rx >= usize::from(width) || ry >= usize::from(height) {
        return None;
    }
    let index = ry * usize::from(width) + rx;
    (index < cell_count
        && native_allocated.is_none_or(|mask| mask.get(index).copied().unwrap_or(false)))
    .then_some(index)
}

impl ResolvedTerrainGrid {

    pub fn cell_grid(&self) -> crate::map::cell_index::CellGrid {
        crate::map::cell_index::CellGrid::for_extent(self.width, self.height)
    }

    pub fn shared_cell_dummy(&self) -> SharedCellDummy {
        self.shared_cell_dummy.clone()
    }

    pub(crate) fn fork_cell_dummy(&mut self) {
        self.shared_cell_dummy = self.shared_cell_dummy.fork_query_identity();
    }

    pub fn native_fixed_cell_index(&self, x: i16, y: i16) -> Option<usize> {
        native_resolved_cell_index(
            self.width,
            self.height,
            self.native_allocated.as_deref().map(Vec::as_slice),
            self.cells.len(),
            i32::from(x),
            i32::from(y),
        )
    }

    pub(crate) fn allocated_cell_coord(&self, (x, y): (u16, u16)) -> Option<(u16, u16)> {
        let index = self.native_fixed_cell_index(x as i16, y as i16)?;
        let (x, y) = self.native_cell_coord(NativeCellIdentity::Real(index));
        Some((x as u16, y as u16))
    }

    pub fn native_cell_identity(&self, coord: (i16, i16)) -> NativeCellIdentity {
        self.native_fixed_cell_index(coord.0, coord.1).map_or_else(
            || {
                self.shared_cell_dummy
                    .stamp_coord(i32::from(coord.0), i32::from(coord.1));
                NativeCellIdentity::Dummy
            },
            NativeCellIdentity::Real,
        )
    }

    pub(crate) fn regular_cell_index(&self, (x, y): (i16, i16)) -> Option<usize> {
        let width = usize::from(self.width);
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        let index = y * width + x;
        (x < width && index < self.cells.len() && self.is_regular()).then_some(index)
    }

    pub(crate) fn native_cell_coord(&self, cell: NativeCellIdentity) -> (i16, i16) {
        match cell {
            NativeCellIdentity::Real(index) if self.is_regular() => {

                assert!(index < self.cells.len(), "a real cell's index is in range");
                let width = usize::from(self.width);
                let coord = ((index % width) as i16, (index / width) as i16);
                debug_assert_eq!(
                    coord,
                    (self.cells[index].rx as i16, self.cells[index].ry as i16),
                    "a regular terrain's cells are stored row-major"
                );
                coord
            }
            NativeCellIdentity::Real(index) => {
                (self.cells[index].rx as i16, self.cells[index].ry as i16)
            }
            NativeCellIdentity::Dummy => {
                let (x, y) = self.shared_cell_dummy.snapshot().coord;
                (x as i16, y as i16)
            }
        }
    }

    pub fn native_cell_flags(&self, cell: NativeCellIdentity) -> u32 {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].bridge_facts.raw_flags,
            NativeCellIdentity::Dummy => self.shared_cell_dummy.raw_flags(),
        }
    }

    pub(crate) fn native_cell_tile_index(&self, cell: NativeCellIdentity) -> i32 {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].final_tile_index,
            NativeCellIdentity::Dummy => 0xFFFF,
        }
    }

    pub(crate) fn native_cell_sub_tile(&self, cell: NativeCellIdentity) -> u8 {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].final_sub_tile,
            NativeCellIdentity::Dummy => 0,
        }
    }

    pub(crate) fn native_cell_zone_type(&self, cell: NativeCellIdentity) -> u8 {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].zone_type,
            NativeCellIdentity::Dummy => 0,
        }
    }

    pub(crate) fn native_cell_accepts_smudge(&self, cell: NativeCellIdentity) -> bool {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].accepts_smudge,
            NativeCellIdentity::Dummy => self.dummy_accepts_smudge,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_set_dummy_accepts_smudge(&mut self, accepts: bool) {
        self.dummy_accepts_smudge = accepts;
    }

    pub(crate) fn native_cell_ground_fields(&self, cell: NativeCellIdentity) -> (u8, u8) {
        match cell {
            NativeCellIdentity::Real(index) => {
                let cell = &self.cells[index];
                (cell.level, cell.slope_type)
            }
            NativeCellIdentity::Dummy => {
                let state = self.shared_cell_dummy.snapshot();
                (state.level as u8, state.slope_type)
            }
        }
    }

    pub(crate) fn native_cell_anchor(
        &self,
        cell: NativeCellIdentity,
    ) -> Option<NativeCellIdentity> {
        match cell {
            NativeCellIdentity::Real(index) => self.cells[index].bridge_facts.native_anchor,
            NativeCellIdentity::Dummy => self.shared_cell_dummy.native_anchor(),
        }
    }

    pub(crate) fn write_native_cell_flags(&mut self, cell: NativeCellIdentity, flags: u32) {
        match cell {
            NativeCellIdentity::Real(index) => {
                let previous = self.cells[index].bridge_facts.raw_flags;
                self.cells[index].bridge_facts.raw_flags = flags;

                if flags
                    & (BRIDGE_FLAG_ANCHOR_SELF
                        | BRIDGE_FLAG_STRUCTURAL
                        | BRIDGE_FLAG_DESTROYED_OR_RAMP)
                    != 0
                {
                    self.cells[index].bridge_facts.direction =
                        Some(if flags & 0x800 != 0 { 0 } else { 6 });
                }

                let structural_removed =
                    previous & BRIDGE_FLAG_STRUCTURAL != 0 && flags & BRIDGE_FLAG_STRUCTURAL == 0;
                refresh_runtime_bridge_projection(&mut self.cells[index], structural_removed);
                if structural_removed
                    || (previous ^ flags) & crate::map::bridge_facts::BRIDGE_FLAG_TRANSITION != 0
                {
                    self.cells[index].bridge_transition =
                        self.cells[index].bridge_facts.has_transition_flag();
                }
            }
            NativeCellIdentity::Dummy => self.shared_cell_dummy.write_raw_flags(flags),
        }
    }

    pub(crate) fn write_native_cell_level(&mut self, cell: NativeCellIdentity, level: u8) {
        match cell {
            NativeCellIdentity::Real(index) => {
                self.set_cell_level(index, level);
                self.cells[index].refresh_current_height_projection();
            }
            NativeCellIdentity::Dummy => self.shared_cell_dummy.set_level(level as i8),
        }
    }

    pub(crate) fn write_native_cell_anchor(
        &mut self,
        cell: NativeCellIdentity,
        anchor: Option<NativeCellIdentity>,
    ) {
        match cell {
            NativeCellIdentity::Real(index) => {
                self.cells[index].bridge_facts.native_anchor = anchor
            }
            NativeCellIdentity::Dummy => self.shared_cell_dummy.write_native_anchor(anchor),
        }
    }

    pub(crate) fn native_allocation_mask(&self) -> Option<&[bool]> {
        self.native_allocated.as_deref().map(Vec::as_slice)
    }

    pub fn bind_shared_cell_dummy(&mut self, shared_cell_dummy: SharedCellDummy) {
        self.shared_cell_dummy = shared_cell_dummy;
    }

    pub(crate) fn cellclass_projection_view(&self, x: i32, y: i32) -> CellClassProjectionView {
        let (x, y) = crate::map::cell_index::packed_cell_coord(x, y);
        if let Some(index) = native_resolved_cell_index(
            self.width,
            self.height,
            self.native_allocated.as_deref().map(Vec::as_slice),
            self.cells.len(),
            x,
            y,
        ) {
            let cell = &self.cells[index];
            return CellClassProjectionView {
                signed_level: i32::from(cell.level as i8),
                raw_flags_0x1180: cell.bridge_facts.raw_flags & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
            };
        }
        self.shared_cell_dummy.stamp_coord(x, y);
        let dummy = self.shared_cell_dummy.snapshot();
        CellClassProjectionView {
            signed_level: i32::from(dummy.level),
            raw_flags_0x1180: dummy.bridge_flags_0x1180,
        }
    }

    pub(crate) fn cellclass_bridge_flags_0x1180(&self, x: i32, y: i32) -> u32 {
        self.cellclass_projection_view(x, y).raw_flags_0x1180
    }

    pub fn dummy_cell_level_slope(&self) -> (i8, u8) {
        let snapshot = self.shared_cell_dummy.snapshot();
        (snapshot.level, snapshot.slope_type)
    }

    pub fn dummy_cell_requested_coord(&self) -> (i32, i32) {
        self.shared_cell_dummy.snapshot().coord
    }

    pub fn stamp_dummy_cell_requested_coord(&self, x: i32, y: i32) {
        self.shared_cell_dummy.stamp_coord(x, y);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn cellclass_allocation_probe(&self, x: i32, y: i32) -> bool {
        let Some((rx, ry)) = self.cell_grid().canonical_coord(x, y) else {
            return false;
        };
        self.cell(rx, ry).is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_dummy_cell_level(&self, level: i8) {
        self.shared_cell_dummy.set_level(level);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_set_dummy_cell_level_slope(&self, level: i8, slope_type: u8) {
        self.shared_cell_dummy.set_level_slope(level, slope_type);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_native_allocated_cells(&mut self, allocated: &[(u16, u16)]) {
        let mut mask = vec![false; usize::from(self.width) * usize::from(self.height)];
        for &(rx, ry) in allocated {
            if rx < self.width && ry < self.height {
                mask[usize::from(ry) * usize::from(self.width) + usize::from(rx)] = true;
            }
        }
        self.native_allocated = Some(mask.into());
        self.allocation_caches = Default::default();
    }

    pub(crate) fn native_cell_iterator(
        &self,
        size_width: i32,
    ) -> impl Iterator<Item = &ResolvedTerrainCell> {
        let mut cursor = NativeAllocatedCellCursor::reset(size_width);
        let mut ended = false;
        std::iter::from_fn(move || {
            if ended {
                return None;
            }
            let selected = cursor.next_in_terrain(self, size_width);
            ended = selected.is_none();
            selected.map(|cell| match cell {
                NativeCellIdentity::Real(index) => &self.cells[index],
                NativeCellIdentity::Dummy => unreachable!("allocated iterator has no Dummy"),
            })
        })
    }
}
