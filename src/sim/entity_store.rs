use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::touch_log::{TouchLogs, Touched};
use crate::util::lookup_hash::LookupMap;

pub(crate) struct OwnerChangeAuthority(());

pub(crate) struct AirMembershipAuthority(());

pub(super) struct AnimHolderAuthority(());

pub(crate) struct UnreadNamesAuthority(());

const SHARED_WRITE: &str = "write to a shared entity store: while shared it is the frozen base its forks read; write through a fork, or unshare it first";

#[derive(Debug)]
pub struct EntityStore {

    cols: Columns,

    view: Option<Box<View>>,

    set_aside: Option<Box<View>>,

    focus: (u64, Option<u32>),

    #[cfg(any(test, feature = "test-support"))]
    lookups: [std::sync::atomic::AtomicU64; 2],

    touched: TouchLogs<{ TouchReader::COUNT }>,

    looks: TouchLogs<1>,

    detached: bool,

    pass: u16,
}

#[derive(Debug, Clone, Default)]
struct Columns {

    ids: Vec<u64>,

    entities: Vec<Option<Arc<GameEntity>>>,

    slot_of: LookupMap<u64, u32>,

    owners: Vec<InternedId>,

    categories: Vec<EntityCategory>,

    sleep: Vec<SleepCell>,

    owned: LookupMap<(InternedId, EntityCategory), Vec<u64>>,

    infantry_registry: Vec<u64>,

    foot_registry: Vec<u64>,

    techno_registry: Vec<u64>,

    building_registry: Vec<u64>,

    airborne: BTreeSet<(u16, u64, u64)>,

    anim_holders: BTreeSet<(u64, u64)>,
}

#[derive(Debug, Clone, Copy, Default)]
struct SleepCell {

    wake_at: u32,

    owed: u32,

    note: u8,

    fit_until: u32,

    marks: u8,

    written: u16,
}

const _: () = assert!(std::mem::size_of::<SleepCell>() == 16);

const QUIET: u8 = 1;

const STEADY: u8 = 2;

const LOCOMOTOR_RESTS: u8 = 4;

#[derive(Debug)]
struct View {

    base: Arc<Columns>,

    fork: bool,

    overlay: Overlay,
}

#[derive(Debug, Clone, Default)]
struct Overlay {

    focus: Written,

    others: Vec<Written>,

    looks: Vec<u64>,
}

#[derive(Debug, Clone, Default)]
struct Written {
    id: u64,

    slot: u32,

    entity: Option<Arc<GameEntity>>,

    cell: Option<SleepCell>,

    noted: bool,
}

#[derive(Debug)]
pub(crate) struct EntityWrites {
    overlay: Overlay,

    structural: bool,
}

#[cfg_attr(
    not(any(test, feature = "test-support")),
    expect(dead_code, reason = "no pass runs object turns on forks yet")
)]
impl EntityWrites {

    pub(crate) fn structural(&self) -> bool {
        self.structural
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.overlay.records().map(|written| written.id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForkWrite {

    HandOut,

    Unlogged,

    Counter,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum TouchReader {

    BlockerPlane = 0,

    ExpiryListeners = 1,
}

impl TouchReader {
    const COUNT: usize = 2;
}

impl Clone for EntityStore {

    fn clone(&self) -> Self {
        let mut cols = match self.view.as_deref() {
            Some(view) => {
                let mut cols = Columns::clone(&view.base);
                view.overlay.clone().apply(&mut cols);
                cols
            }
            None => self.cols.clone(),
        };

        for entity in cols.entities.iter_mut().flatten() {
            *entity = Arc::new(GameEntity::clone(entity));
        }
        for cell in &mut cols.sleep {
            cell.written = 0;
        }
        Self {
            cols,
            view: None,
            set_aside: None,
            focus: self.focus,
            #[cfg(any(test, feature = "test-support"))]
            lookups: Default::default(),
            touched: TouchLogs::everything(),
            looks: TouchLogs::everything(),
            detached: self.detached,
            pass: 0,
        }
    }
}

impl EntityStore {

    pub(crate) fn take_touched(&mut self, reader: TouchReader) -> Touched {
        self.touched.take(reader as usize)
    }

    pub(crate) fn narrow_touched(&mut self, reader: TouchReader, narrow: bool) {
        self.touched.set_narrow(reader as usize, narrow);
    }

    #[inline]
    fn note_hand_out(&mut self, stable_id: u64, slot: usize) {
        let broad = self.cols.categories[slot] != EntityCategory::Structure;
        self.touched
            .note_kind(stable_id, broad, self.cols.slot_of.len());
    }

    pub(crate) fn take_unread_names(&mut self) -> Touched {
        let logged = self.touched.take(TouchReader::ExpiryListeners as usize);
        if self.view.is_some() || self.set_aside.is_some() {
            return logged;
        }
        let cols = &mut self.cols;
        match logged {
            Touched::All => {
                for entity in cols.entities.iter_mut().filter_map(entity_mut) {
                    entity.take_names_unread(UnreadNamesAuthority(()));
                }
                Touched::All
            }
            Touched::Ids(mut ids) => {
                ids.retain(|id| match cols.slot_of.get(id) {
                    Some(&slot) => entity_mut(&mut cols.entities[slot as usize])
                        .is_some_and(|entity| entity.take_names_unread(UnreadNamesAuthority(()))),
                    None => true,
                });
                Touched::Ids(ids)
            }
        }
    }

    pub(crate) fn take_looks(&mut self) -> Touched {
        self.looks.take(0)
    }

    pub(crate) fn note_look(&mut self, stable_id: u64) {
        if self.view.is_some() {
            fork_view(&mut self.view).overlay.looks.push(stable_id);
            return;
        }
        self.looks.note(stable_id, self.cols.slot_of.len());
    }

    pub(crate) fn sleep_until(&mut self, stable_id: u64, wake_at: u32, note: u8) {
        debug_assert!(wake_at != 0, "wake frame 0 means awake");
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.wake_at = wake_at;
            cell.note = note;
        }
    }

    pub(crate) fn fit_to_sleep(&mut self, stable_id: u64, frame: u32) -> bool {
        let Some(cell) = self.cell_mut(stable_id) else {
            return false;
        };
        let rested = cell.fit_until == frame;
        cell.fit_until = frame.wrapping_add(1);
        rested
    }

    pub(crate) fn unfit_to_sleep(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.fit_until = 0;
        }
    }

    #[inline]
    pub(crate) fn sleeps_until(&self, stable_id: u64) -> Option<(u32, u8)> {
        let cell = self.cell(stable_id)?;
        (cell.wake_at != 0).then_some((cell.wake_at, cell.note))
    }

    pub(crate) fn owe_visit(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.owed = cell.owed.wrapping_add(1);
        }
    }

    pub(crate) fn forget_owed(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.owed = 0;
        }
    }

    pub(crate) fn owed_visits(&self, stable_id: u64) -> u32 {
        self.cell(stable_id).map_or(0, |cell| cell.owed)
    }

    pub(crate) fn owed_in_value_order(&self) -> Vec<u32> {
        let cols = self.columns();
        let overlay = self.written_overlay();
        cols.entities
            .iter()
            .zip(&cols.sleep)
            .enumerate()
            .filter(|(_, (entity, _))| entity.is_some())
            .map(|(slot, (_, &cell))| {
                let cell = overlay.map_or(cell, |overlay| overlay.cell_of(cols.ids[slot], cell));
                cell.owed
            })
            .collect()
    }

    pub(crate) fn wake(&mut self, stable_id: u64) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        if self.view.is_some() {
            let focused = stable_id == self.focus.0;
            fork_view(&mut self.view).wake(stable_id, focused, slot);
        } else {
            self.wake_slot(slot as usize);
        }
    }

    pub(crate) fn wake_all(&mut self) {
        self.own_columns();
        for slot in 0..self.cols.sleep.len() {
            self.wake_slot(slot);
        }
    }

    #[inline]
    pub(crate) fn is_quiet(&self, stable_id: u64) -> bool {
        self.cell(stable_id)
            .is_some_and(|cell| cell.marks & QUIET != 0)
    }

    #[inline]
    pub(crate) fn warm(&self, stable_id: u64) {
        let cols = self.columns();
        let Some(&slot) = cols.slot_of.get(&stable_id) else {
            return;
        };
        if cols.sleep[slot as usize].wake_at != 0 {
            return;
        }
        if let Some(entity) = cols.entities[slot as usize].as_deref() {
            crate::util::prefetch::prefetch(entity);
        }
    }

    pub(crate) fn get_and_quiet(&self, stable_id: u64) -> Option<(&GameEntity, bool)> {
        if let Some(view) = self.view.as_deref() {
            let slot = self.slot_in(&view.base.slot_of, stable_id)?;
            let focused = stable_id == self.focus.0;
            let quiet = view.cell(stable_id, focused, slot).marks & QUIET != 0;
            return Some((view.entity(stable_id, focused, slot)?, quiet));
        }
        let slot = self.slot_in(&self.cols.slot_of, stable_id)? as usize;
        Some((
            self.cols.entities[slot].as_deref()?,
            self.cols.sleep[slot].marks & QUIET != 0,
        ))
    }

    pub(crate) fn set_quiet(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.marks |= QUIET;
        }
    }

    #[inline]
    pub(crate) fn is_locomotor_resting(&self, stable_id: u64) -> bool {
        self.cell(stable_id)
            .is_some_and(|cell| cell.marks & LOCOMOTOR_RESTS != 0)
    }

    pub(crate) fn set_locomotor_resting(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.marks |= LOCOMOTOR_RESTS;
        }
    }

    #[inline]
    pub(crate) fn is_steady(&self, stable_id: u64) -> bool {
        self.cell(stable_id)
            .is_some_and(|cell| cell.marks & STEADY != 0)
    }

    pub(crate) fn set_steady(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.marks |= STEADY;
        }
    }

    pub(crate) fn sleeping_count(&self) -> usize {
        let cols = self.columns();
        let overlay = self.written_overlay();
        cols.sleep
            .iter()
            .enumerate()
            .filter(|&(slot, &cell)| {
                let cell = overlay.map_or(cell, |overlay| overlay.cell_of(cols.ids[slot], cell));
                cell.wake_at != 0
            })
            .count()
    }

    #[inline]
    fn cell(&self, stable_id: u64) -> Option<SleepCell> {
        if let Some(view) = self.view.as_deref() {
            let slot = self.slot_in(&view.base.slot_of, stable_id)?;
            return Some(view.cell(stable_id, stable_id == self.focus.0, slot));
        }
        Some(self.cols.sleep[self.slot_in(&self.cols.slot_of, stable_id)? as usize])
    }

    #[inline]
    fn cell_mut(&mut self, stable_id: u64) -> Option<&mut SleepCell> {
        if self.view.is_some() {
            let slot = self.slot(stable_id)?;
            let focused = stable_id == self.focus.0;
            return Some(fork_view(&mut self.view).cell_mut(stable_id, focused, slot));
        }
        let slot = self.slot_in(&self.cols.slot_of, stable_id)? as usize;
        let cell = &mut self.cols.sleep[slot];
        cell.written = self.pass;
        Some(cell)
    }

    #[inline]
    fn wake_slot(&mut self, slot: usize) {
        let pass = self.pass;
        let cell = &mut self.cols.sleep[slot];
        cell.written = pass;
        if cell.wake_at == 0 {
            cell.marks = 0;
            return;
        }
        let owed = cell.owed;
        *cell = SleepCell {
            written: pass,
            ..SleepCell::default()
        };
        if owed == 0 {
            return;
        }

        if let Some(entity) = entity_mut(&mut self.cols.entities[slot]) {
            entity.settle_sleep(owed);
        }
    }

    fn fresh_cell(&self) -> SleepCell {
        SleepCell {
            written: self.pass,
            ..SleepCell::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hand_outs(&self) -> u64 {
        self.touched.hand_outs()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn lookups(&self) -> (u64, u64) {
        let count = |counter: &std::sync::atomic::AtomicU64| {
            counter.load(std::sync::atomic::Ordering::Relaxed)
        };
        (count(&self.lookups[0]), count(&self.lookups[1]))
    }

    pub fn new() -> Self {
        Self {
            cols: Columns::default(),
            view: None,
            set_aside: None,

            focus: (0, None),
            #[cfg(any(test, feature = "test-support"))]
            lookups: Default::default(),
            touched: TouchLogs::everything(),
            looks: TouchLogs::everything(),
            detached: false,
            pass: 0,
        }
    }

    pub(crate) fn detached() -> Self {
        Self {
            detached: true,
            ..Self::new()
        }
    }

    #[inline]
    fn check_attached(&self) {
        debug_assert!(
            !self.detached,
            "read of the objects of a presentation copy of the world: read the presentation frame's records instead"
        );
    }

    #[inline]
    fn columns(&self) -> &Columns {
        match self.view.as_deref() {
            Some(view) => &view.base,
            None => &self.cols,
        }
    }

    fn written_overlay(&self) -> Option<&Overlay> {
        self.view
            .as_deref()
            .map(|view| &view.overlay)
            .filter(|overlay| overlay.is_written())
    }

    #[inline]
    fn entity_at(&self, stable_id: u64, slot: u32) -> Option<&GameEntity> {
        match self.view.as_deref() {
            Some(view) => view.entity(stable_id, stable_id == self.focus.0, slot),
            None => self.cols.entities[slot as usize].as_deref(),
        }
    }

    fn fork_entity_mut(&mut self, stable_id: u64, write: ForkWrite) -> Option<&mut GameEntity> {
        let slot = self.slot(stable_id)?;
        let focused = stable_id == self.focus.0;
        let view = fork_view(&mut self.view);
        if write != ForkWrite::Counter {
            view.wake(stable_id, focused, slot);
        }
        let written = view.copied(stable_id, focused, slot);
        written.noted |= write == ForkWrite::HandOut;
        entity_mut(&mut written.entity)
    }

    #[inline]
    fn own_columns(&mut self) {
        if self.view.is_some() {
            self.materialise();
        }
    }

    #[cold]
    #[inline(never)]
    fn materialise(&mut self) {
        let mut view = self.view.take().expect("a store reading shared columns");
        if !view.fork {
            self.view = Some(view);
            panic!("{SHARED_WRITE}");
        }
        let mut cols = Columns::clone(&view.base);
        std::mem::take(&mut view.overlay).apply(&mut cols);
        self.cols = cols;
        self.set_aside = Some(view);
    }

    pub fn insert(&mut self, mut entity: GameEntity) -> u64 {
        self.own_columns();
        let id = entity.stable_id();

        let _ = entity.note_names();
        self.touched.note(id, self.len());
        self.looks.note(id, self.len());
        let category = entity.category();
        let infantry = category == EntityCategory::Infantry;
        let owner = entity.owner();
        let foot = category.is_foot();

        if let Some((key, entry)) = self.get(id).map(|replaced| {
            (
                (replaced.owner(), replaced.category()),
                airborne_entry(replaced),
            )
        }) {
            self.unlist_owned(id, key);
            if let Some(entry) = entry {
                self.cols.airborne.remove(&entry);
            }
        }
        self.list_owned(id, (owner, category));
        if let Some(entry) = airborne_entry(&entity) {
            self.cols.airborne.insert(entry);
        }
        self.cols
            .anim_holders
            .extend(entity.held_anims().map(|anim| (anim, id)));
        let entity = Some(Arc::new(entity));
        let cell = self.fresh_cell();
        let cols = &mut self.cols;
        if let Some(&slot) = cols.slot_of.get(&id) {
            cols.entities[slot as usize] = entity;
            cols.owners[slot as usize] = owner;
            cols.categories[slot as usize] = category;
            cols.sleep[slot as usize] = cell;
        } else if cols.ids.last().is_none_or(|&last| last < id) {
            cols.slot_of.insert(id, cols.ids.len() as u32);
            cols.ids.push(id);
            cols.entities.push(entity);
            cols.owners.push(owner);
            cols.categories.push(category);
            cols.sleep.push(cell);
        } else {

            let slot = cols.ids.partition_point(|&stored| stored < id);
            if cols.ids[slot] == id {
                cols.entities[slot] = entity;
                cols.owners[slot] = owner;
                cols.categories[slot] = category;
                cols.sleep[slot] = cell;
                cols.slot_of.insert(id, slot as u32);
            } else {
                cols.ids.insert(slot, id);
                cols.entities.insert(slot, entity);
                cols.owners.insert(slot, owner);
                cols.categories.insert(slot, category);
                cols.sleep.insert(slot, cell);
                self.reindex_from(slot);
            }
        }
        self.refocus();
        let cols = &mut self.cols;
        if let Err(index) = cols.techno_registry.binary_search(&id) {
            cols.techno_registry.insert(index, id);
        }
        if let Ok(index) = cols.building_registry.binary_search(&id) {
            cols.building_registry.remove(index);
        }
        if category == EntityCategory::Structure {
            let index = cols
                .building_registry
                .partition_point(|&existing| existing < id);
            cols.building_registry.insert(index, id);
        }
        self.remove_infantry_index(id);
        let cols = &mut self.cols;
        if infantry {
            let index = cols
                .infantry_registry
                .partition_point(|&existing| existing < id);
            cols.infantry_registry.insert(index, id);
        }
        if let Ok(index) = cols.foot_registry.binary_search(&id) {
            cols.foot_registry.remove(index);
        }
        if foot {
            let index = cols
                .foot_registry
                .partition_point(|&existing| existing < id);
            cols.foot_registry.insert(index, id);
        }
        id
    }

    pub fn remove(&mut self, stable_id: u64) -> Option<GameEntity> {
        if self.view.is_some() {
            if !self.contains(stable_id) {
                return None;
            }
            self.materialise();
        }
        let slot = *self.cols.slot_of.get(&stable_id)? as usize;
        self.wake_slot(slot);
        self.cols.slot_of.remove(&stable_id);
        self.refocus();
        let removed = self.cols.entities[slot].take().map(Arc::unwrap_or_clone);
        if let Some(entity) = &removed {
            self.unlist_owned(stable_id, (entity.owner(), entity.category()));
            if let Some(entry) = airborne_entry(entity) {
                self.cols.airborne.remove(&entry);
            }
            for anim in entity.held_anims() {
                self.cols.anim_holders.remove(&(anim, stable_id));
            }
        }
        self.touched.note(stable_id, self.len());
        self.remove_infantry_index(stable_id);
        let cols = &mut self.cols;
        if let Ok(index) = cols.foot_registry.binary_search(&stable_id) {
            cols.foot_registry.remove(index);
        }
        if let Ok(index) = cols.techno_registry.binary_search(&stable_id) {
            cols.techno_registry.remove(index);
        }
        if let Ok(index) = cols.building_registry.binary_search(&stable_id) {
            cols.building_registry.remove(index);
        }

        let empty = cols.ids.len() - cols.slot_of.len();
        if empty >= 64 && empty * 4 >= cols.ids.len() {
            self.compact();
        }
        removed
    }

    fn compact(&mut self) {
        let cols = &mut self.cols;
        let mut kept = 0;
        for slot in 0..cols.ids.len() {
            if cols.entities[slot].is_some() {
                cols.ids.swap(kept, slot);
                cols.entities.swap(kept, slot);
                cols.owners.swap(kept, slot);
                cols.categories.swap(kept, slot);
                cols.sleep.swap(kept, slot);
                kept += 1;
            }
        }
        cols.ids.truncate(kept);
        cols.entities.truncate(kept);
        cols.owners.truncate(kept);
        cols.categories.truncate(kept);
        cols.sleep.truncate(kept);
        self.reindex_from(0);
    }

    fn reindex_from(&mut self, first: usize) {
        let cols = &mut self.cols;
        for slot in first..cols.ids.len() {
            if cols.entities[slot].is_some() {
                cols.slot_of.insert(cols.ids[slot], slot as u32);
            }
        }
        self.refocus();
    }

    pub(crate) fn focus(&mut self, stable_id: u64) {

        if self.focus.0 == stable_id {
            return;
        }
        self.focus.0 = stable_id;
        self.refocus();
        if let Some(view) = self.view.as_deref_mut()
            && view.fork
        {
            view.overlay.refocus(stable_id);
        }
    }

    fn refocus(&mut self) {
        self.focus.1 = self.columns().slot_of.get(&self.focus.0).copied();
    }

    #[inline]
    fn slot(&self, stable_id: u64) -> Option<u32> {
        self.slot_in(&self.columns().slot_of, stable_id)
    }

    #[inline]
    fn slot_in(&self, slot_of: &LookupMap<u64, u32>, stable_id: u64) -> Option<u32> {
        self.check_attached();
        #[cfg(any(test, feature = "test-support"))]
        self.lookups[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if self.focus.0 != stable_id {
            #[cfg(any(test, feature = "test-support"))]
            self.lookups[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return slot_of.get(&stable_id).copied();
        }
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self.focus.1 == slot_of.get(&stable_id).copied(),
            "the focused slot disagrees with the id index for entity {stable_id}"
        );
        self.focus.1
    }

    fn stored(&self) -> Stored<'_> {
        self.check_attached();
        let cols = self.columns();
        Stored {
            ids: cols.ids.iter(),
            entities: cols.entities.iter(),
            remaining: cols.slot_of.len(),
            overlay: self.written_overlay(),
        }
    }

    pub fn clear_radio_contacts_for(&mut self, stable_id: u64) {
        self.own_columns();

        self.wake_all();
        let stored = self.len();
        self.touched.note(stable_id, stored);
        for entity in self.cols.entities.iter_mut().filter_map(entity_mut) {
            if entity.has_live_contact_with(stable_id)
                || entity.seldom.tether.partner() == Some(stable_id)
            {
                self.touched.note(entity.stable_id(), stored);
            }
            entity.clear_live_contact_with(stable_id);

            entity.seldom.tether.forget(stable_id);
            if entity.stable_id() == stable_id {
                entity.seldom.radio_contacts.clear_all();
                entity.seldom.tether.release();
            }
        }
    }

    pub fn get(&self, stable_id: u64) -> Option<&GameEntity> {
        if let Some(view) = self.view.as_deref() {
            let slot = self.slot_in(&view.base.slot_of, stable_id)?;
            return view.entity(stable_id, stable_id == self.focus.0, slot);
        }
        let slot = self.slot_in(&self.cols.slot_of, stable_id)?;
        self.cols.entities[slot as usize].as_deref()
    }

    pub(crate) fn owner_of(&self, stable_id: u64) -> Option<InternedId> {
        let slot = self.slot(stable_id)?;
        let owner = self.columns().owners[slot as usize];
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self.entity_at(stable_id, slot).map(GameEntity::owner) == Some(owner),
            "the owner column disagrees with entity {stable_id}"
        );
        Some(owner)
    }

    pub(crate) fn category_of(&self, stable_id: u64) -> Option<EntityCategory> {
        let slot = self.slot(stable_id)?;
        let category = self.columns().categories[slot as usize];
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self.entity_at(stable_id, slot).map(GameEntity::category) == Some(category),
            "the category column disagrees with entity {stable_id}"
        );
        Some(category)
    }

    pub(crate) fn get_in_slot(&self, stable_id: u64) -> Option<(usize, &GameEntity)> {
        let slot = self.slot(stable_id)?;
        Some((slot as usize, self.entity_at(stable_id, slot)?))
    }

    pub(crate) fn slot_count(&self) -> usize {
        self.columns().entities.len()
    }

    pub(super) fn get_mut(&mut self, stable_id: u64) -> Option<&mut GameEntity> {
        if self.view.is_some() {
            return self.fork_entity_mut(stable_id, ForkWrite::HandOut);
        }
        let slot = self.slot_in(&self.cols.slot_of, stable_id)?;
        self.note_hand_out(stable_id, slot as usize);
        self.wake_slot(slot as usize);
        entity_mut(&mut self.cols.entities[slot as usize])
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn get_mut_for_test(&mut self, stable_id: u64) -> Option<&mut GameEntity> {
        let entity = self.get_mut(stable_id)?;
        let _ = entity.note_names();
        Some(entity)
    }

    pub(super) fn get_mut_if(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(&GameEntity) -> bool,
    ) -> Option<&mut GameEntity> {
        if self.view.is_some() {
            let slot = self.slot(stable_id)?;
            if !admit(self.entity_at(stable_id, slot)?) {
                return None;
            }
            return self.fork_entity_mut(stable_id, ForkWrite::HandOut);
        }
        let slot = self.slot_in(&self.cols.slot_of, stable_id)? as usize;

        if !admit(self.cols.entities[slot].as_deref()?) {
            return None;
        }
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        entity_mut(&mut self.cols.entities[slot])
    }

    pub(super) fn for_each_entry_mut(
        &mut self,
        keep: impl Fn(EntityCategory) -> bool,
        mut visit: impl FnMut(EntryMut<'_>),
    ) {
        self.check_attached();
        for slot in 0..self.columns().entities.len() {
            let cols = self.columns();
            if cols.entities[slot].is_some() && keep(cols.categories[slot]) {
                visit(EntryMut { store: self, slot });
            }
        }
    }

    pub(crate) fn count_mission_ai_visit(&mut self, stable_id: u64) {

        if self.view.is_some() {
            if let Some(entity) = self.fork_entity_mut(stable_id, ForkWrite::Counter) {
                entity.mission.count_ai_visit();
            }
            return;
        }
        if let Some(slot) = self.slot_in(&self.cols.slot_of, stable_id) {
            let slot = slot as usize;
            self.cols.sleep[slot].written = self.pass;
            if let Some(entity) = entity_mut(&mut self.cols.entities[slot]) {
                entity.mission.count_ai_visit();
            }
        }
    }

    pub(crate) fn capture_building_tint_sample(
        &mut self,
        stable_id: u64,
        frame: u32,
        airstrike_active: bool,
    ) {

        if self.get(stable_id).is_none_or(|entity| {
            entity.category() != EntityCategory::Structure
                || entity.building_art.tint_sample_is_current(
                    entity.flashing.flashed(),
                    entity.invulnerability.as_ref(),
                    &entity.airstrike_tint,
                    airstrike_active,
                )
        }) {
            return;
        }
        if let Some(entity) = self.unlogged_mut(stable_id) {
            entity.building_art.capture_tint_sample(
                frame,
                entity.flashing.flashed(),
                entity.invulnerability.as_ref(),
                &entity.airstrike_tint,
                airstrike_active,
            );
        }
    }

    fn unlogged_mut(&mut self, stable_id: u64) -> Option<&mut GameEntity> {
        if self.view.is_some() {
            return self.fork_entity_mut(stable_id, ForkWrite::Unlogged);
        }
        let slot = *self.cols.slot_of.get(&stable_id)?;
        self.wake_slot(slot as usize);
        entity_mut(&mut self.cols.entities[slot as usize])
    }

    pub fn contains(&self, stable_id: u64) -> bool {
        self.slot(stable_id).is_some()
    }

    pub fn len(&self) -> usize {
        self.check_attached();
        self.columns().slot_of.len()
    }

    pub fn is_empty(&self) -> bool {
        self.check_attached();
        self.columns().slot_of.is_empty()
    }

    pub fn keys_sorted(&self) -> Vec<u64> {
        self.stored().map(|(id, _)| id).collect()
    }

    pub(crate) fn descending_ids(keep: fn(EntityCategory) -> bool) -> DescendingIds {
        DescendingIds { below: None, keep }
    }

    pub(crate) fn ids_of_categories(&self, keep: impl Fn(EntityCategory) -> bool) -> Vec<u64> {
        self.check_attached();
        let cols = self.columns();
        cols.ids
            .iter()
            .zip(&cols.categories)
            .zip(&cols.entities)
            .filter(|&((_, &category), entity)| entity.is_some() && keep(category))
            .map(|((&id, _), _)| id)
            .collect()
    }

    pub(crate) fn par_select(&self, keep: impl Fn(u64, &GameEntity) -> bool + Sync) -> Vec<u64> {
        let cols = self.columns();
        let overlay = self.written_overlay();
        crate::sim::parallel::select_indices(cols.ids.len(), |slot| {
            cols.entities[slot].as_deref().is_some_and(|entity| {
                let id = cols.ids[slot];
                let entity = overlay.map_or(entity, |overlay| overlay.entity_of(id, entity));
                keep(id, entity)
            })
        })
        .into_iter()
        .map(|slot| cols.ids[slot])
        .collect()
    }

    pub fn par_map<'a, R: Send>(
        &'a self,
        work: impl Fn(u64, &'a GameEntity) -> R + Sync,
    ) -> Vec<R> {
        self.check_attached();
        let cols = self.columns();
        let overlay = self.written_overlay();
        crate::sim::parallel::filter_map_indices(cols.ids.len(), |slot| {
            let entity = cols.entities[slot].as_deref()?;
            let id = cols.ids[slot];
            let entity = overlay.map_or(entity, |overlay| overlay.entity_of(id, entity));
            Some(work(id, entity))
        })
    }

    pub fn par_filter_map<'a, R: Send>(
        &'a self,
        pick: impl Fn(u64, &'a GameEntity) -> Option<R> + Sync,
    ) -> Vec<R> {
        let cols = self.columns();
        let overlay = self.written_overlay();
        crate::sim::parallel::filter_map_indices(cols.ids.len(), |slot| {
            let entity = cols.entities[slot].as_deref()?;
            let id = cols.ids[slot];
            let entity = overlay.map_or(entity, |overlay| overlay.entity_of(id, entity));
            pick(id, entity)
        })
    }

    pub(crate) fn techno_registry_at(&self, index: usize) -> Option<u64> {
        self.columns().techno_registry.get(index).copied()
    }
    pub(crate) fn techno_registry_len(&self) -> usize {
        self.columns().techno_registry.len()
    }

    pub(crate) fn unit_registry_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.columns()
            .techno_registry
            .iter()
            .copied()
            .filter(|&id| self.category_of(id) == Some(EntityCategory::Unit))
    }

    pub fn building_registry_at(&self, index: usize) -> Option<u64> {
        self.columns().building_registry.get(index).copied()
    }
    pub fn building_registry_len(&self) -> usize {
        self.columns().building_registry.len()
    }

    pub(crate) fn foot_registry_at(&self, index: usize) -> Option<u64> {
        self.columns().foot_registry.get(index).copied()
    }

    pub(crate) fn foot_registry_len(&self) -> usize {
        self.columns().foot_registry.len()
    }

    pub(crate) fn infantry_registry_at(&self, index: usize) -> Option<u64> {
        self.columns().infantry_registry.get(index).copied()
    }

    pub(crate) fn infantry_registry_len(&self) -> usize {
        self.columns().infantry_registry.len()
    }

    fn remove_infantry_index(&mut self, id: u64) {
        if let Ok(index) = self.cols.infantry_registry.binary_search(&id) {
            self.cols.infantry_registry.remove(index);
        }
    }

    pub fn iter_sorted(
        &self,
    ) -> impl DoubleEndedIterator<Item = (u64, &GameEntity)> + ExactSizeIterator {
        self.stored()
    }

    pub(crate) fn iter_sorted_from(&self, after: u64) -> impl Iterator<Item = (u64, &GameEntity)> {
        self.check_attached();
        let cols = self.columns();
        let overlay = self.written_overlay();
        let start = cols.ids.partition_point(|&id| id < after);
        cols.ids[start..]
            .iter()
            .zip(&cols.entities[start..])
            .filter_map(move |(&id, entity)| {
                let entity = entity.as_deref()?;
                Some((
                    id,
                    overlay.map_or(entity, |overlay| overlay.entity_of(id, entity)),
                ))
            })
    }

    pub fn values_sorted(&self) -> impl ExactSizeIterator<Item = &GameEntity> {
        self.stored().map(|(_, entity)| entity)
    }

    pub fn values(&self) -> impl ExactSizeIterator<Item = &GameEntity> {
        self.stored().map(|(_, entity)| entity)
    }

    pub fn values_of_category(
        &self,
        category: EntityCategory,
    ) -> impl Iterator<Item = &GameEntity> {
        self.check_attached();
        let cols = self.columns();
        let overlay = self.written_overlay();
        cols.categories
            .iter()
            .zip(&cols.entities)
            .enumerate()
            .filter(move |&(_, (&stored, _))| stored == category)
            .filter_map(move |(slot, (_, entity))| {
                let entity = entity.as_deref()?;
                Some(overlay.map_or(entity, |overlay| overlay.entity_of(cols.ids[slot], entity)))
            })
    }

    pub(crate) fn values_of_owners(
        &self,
        mut keep: impl FnMut(u64, InternedId) -> bool,
    ) -> impl Iterator<Item = &GameEntity> {
        let cols = self.columns();
        let overlay = self.written_overlay();
        cols.ids
            .iter()
            .zip(&cols.owners)
            .zip(&cols.entities)
            .filter_map(move |((&id, &owner), entity)| {
                let entity = entity.as_deref()?;
                let entity = overlay.map_or(entity, |overlay| overlay.entity_of(id, entity));
                debug_assert!(
                    !crate::sim::touch_log::live_read_check_enabled() || entity.owner() == owner,
                    "the owner column disagrees with entity {id}"
                );
                keep(id, owner).then_some(entity)
            })
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut GameEntity> {
        self.own_columns();
        self.touched.note_all();
        self.looks.note_all();
        self.wake_all();
        self.cols.entities.iter_mut().filter_map(entity_mut)
    }

    pub(super) fn hold_parachute_animation(&mut self, holder: u64, anim: u64) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_parachute_animation(anim, authority)
        })
    }

    pub(super) fn hold_emp_sparkle(&mut self, holder: u64, anim: u64) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_emp_sparkle(anim, authority)
        })
    }

    pub(super) fn hold_attached_effect_anim(
        &mut self,
        holder: u64,
        index: usize,
        anim: u64,
    ) -> Option<u64> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_attached_effect_anim(index, anim, authority)
        })
        .flatten()
    }

    pub(super) fn begin_parasite_grapple(&mut self, holder: u64, anim: Option<u64>) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.parasite.begin_grapple(anim, authority)
        })
        .flatten()
    }

    fn write_held_anim<R>(
        &mut self,
        holder: u64,
        write: impl FnOnce(&mut GameEntity, AnimHolderAuthority) -> R,
    ) -> Option<R> {
        if self.view.is_some() {
            if !self.contains(holder) {
                return None;
            }
            self.materialise();
        }
        let slot = self.slot_in(&self.cols.slot_of, holder)?;
        self.touched.note(holder, self.cols.slot_of.len());
        self.wake_slot(slot as usize);
        let entity = entity_mut(&mut self.cols.entities[slot as usize])?;

        let _ = entity.note_names();
        let written = write(entity, AnimHolderAuthority(()));
        self.cols
            .anim_holders
            .extend(entity.held_anims().map(|anim| (anim, holder)));
        Some(written)
    }

    pub(crate) fn take_anim_holders(&mut self, anim: u64) -> Vec<u64> {
        let noted: Vec<u64> = self
            .columns()
            .anim_holders
            .range((anim, 0)..=(anim, u64::MAX))
            .map(|&(_, holder)| holder)
            .collect();

        if !noted.is_empty() {
            self.own_columns();
            for &holder in &noted {
                self.cols.anim_holders.remove(&(anim, holder));
            }
        }
        let holders: Vec<u64> = noted
            .into_iter()
            .filter(|&holder| self.contains(holder))
            .collect();
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self
                    .par_select(|_, entity| entity.held_anims().any(|held| held == anim))
                    .iter()
                    .all(|holder| holders.binary_search(holder).is_ok()),
            "an entity holds Anim {anim} without a noted pair"
        );
        holders
    }

    fn walk_anim_holders(&self) -> BTreeSet<(u64, u64)> {
        self.stored()
            .flat_map(|(id, entity)| entity.held_anims().map(move |anim| (anim, id)))
            .collect()
    }

    pub fn change_owner(&mut self, stable_id: u64, new_owner: crate::sim::intern::InternedId) {
        self.own_columns();
        self.touched.note(stable_id, self.len());
        if let Some(slot) = self.slot(stable_id) {
            self.wake_slot(slot as usize);
        }
        if let Some(slot) = self.slot(stable_id)
            && let Some(e) = entity_mut(&mut self.cols.entities[slot as usize])
            && e.owner() != new_owner
        {
            let (old_owner, category) = (e.owner(), e.category());
            e.set_owner_from_store(new_owner, OwnerChangeAuthority(()));
            self.cols.owners[slot as usize] = new_owner;
            self.unlist_owned(stable_id, (old_owner, category));
            self.list_owned(stable_id, (new_owner, category));
            self.looks.note(stable_id, self.cols.slot_of.len());
        }
    }

    pub fn owned_ids(&self, owner: InternedId, category: EntityCategory) -> &[u64] {
        let ids = self
            .columns()
            .owned
            .get(&(owner, category))
            .map_or(&[][..], Vec::as_slice);
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || ids.iter().copied().eq(self
                    .stored()
                    .filter(|(_, entity)| entity.owner() == owner && entity.category() == category)
                    .map(|(id, _)| id)),
            "the owned index disagrees with the entities of {owner:?}'s {category:?}"
        );
        ids
    }

    fn list_owned(&mut self, id: u64, key: (InternedId, EntityCategory)) {
        let ids = self.cols.owned.entry(key).or_default();
        if let Err(index) = ids.binary_search(&id) {
            ids.insert(index, id);
        }
    }

    fn unlist_owned(&mut self, id: u64, key: (InternedId, EntityCategory)) {
        if let Some(ids) = self.cols.owned.get_mut(&key)
            && let Ok(index) = ids.binary_search(&id)
        {
            ids.remove(index);
        }
    }

    pub(crate) fn set_air_membership(
        &mut self,
        stable_id: u64,
        bucket: Option<u16>,
        enter_order: u64,
    ) {
        if self.view.is_some() {
            if !self.contains(stable_id) {
                return;
            }
            self.materialise();
        }
        let Some(slot) = self.slot_in(&self.cols.slot_of, stable_id) else {
            return;
        };
        self.touched.note(stable_id, self.cols.slot_of.len());
        self.wake_slot(slot as usize);
        let Some(entity) = entity_mut(&mut self.cols.entities[slot as usize]) else {
            return;
        };
        if let Some(entry) = airborne_entry(entity) {
            self.cols.airborne.remove(&entry);
        }
        entity.set_air_membership_from_store(bucket, enter_order, AirMembershipAuthority(()));
        if let Some(bucket) = bucket {
            self.cols.airborne.insert((bucket, enter_order, stable_id));
        }
    }

    pub fn airborne_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.columns().airborne.iter().map(|&(_, _, id)| id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn airborne(&self) -> impl Iterator<Item = &GameEntity> {
        let mut entries: Vec<(u64, u64)> = self
            .columns()
            .airborne
            .iter()
            .map(|&(_, order, id)| (order, id))
            .collect();
        entries.sort_unstable();
        entries.into_iter().filter_map(|(_, id)| self.get(id))
    }

    pub(crate) fn airborne_in_query_order(
        &self,
        center_cell: &crate::sim::cell_rect::CellRef<'_>,
        radius_cells: i32,
        map_extent: (u16, u16),
    ) -> impl Iterator<Item = u64> + use<'_> {

        let point = center_cell
            .center_coordinate()
            .expect("admitted Cell ground coordinate");
        let center = (
            crate::util::lepton::lepton_to_cell_packed(point.x) as u16,
            crate::util::lepton::lepton_to_cell_packed(point.y) as u16,
        );
        let airborne = &self.columns().airborne;
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled() || *airborne == self.walk_airborne(),
            "the airborne set disagrees with the entities"
        );
        crate::sim::occupancy::air_spatial_query_bucket_order(
            center.0,
            center.1,
            radius_cells,
            map_extent.0,
            map_extent.1,
        )
        .flat_map(move |bucket| {
            airborne
                .range((bucket, 0, 0)..=(bucket, u64::MAX, u64::MAX))
                .map(|&(_, _, id)| id)
        })
    }

    fn walk_airborne(&self) -> BTreeSet<(u16, u64, u64)> {
        self.values().filter_map(airborne_entry).collect()
    }

    pub(crate) fn rebuild_class_registries(&mut self) {
        self.own_columns();
        let mut owned: LookupMap<(InternedId, EntityCategory), Vec<u64>> = LookupMap::default();

        for (id, entity) in self.stored() {
            owned
                .entry((entity.owner(), entity.category()))
                .or_default()
                .push(id);
        }
        self.cols.owned = owned;
        let infantry: Vec<u64> = self
            .stored()
            .filter(|(_, entity)| entity.category() == EntityCategory::Infantry)
            .map(|(id, _)| id)
            .collect();

        self.cols.infantry_registry = infantry;
        self.cols.foot_registry = self
            .stored()
            .filter(|(_, entity)| entity.category().is_foot())
            .map(|(id, _)| id)
            .collect();
        self.cols.techno_registry = self.stored().map(|(id, _)| id).collect();
        self.cols.building_registry = self
            .stored()
            .filter(|(_, entity)| entity.category() == EntityCategory::Structure)
            .map(|(id, _)| id)
            .collect();
    }
}

#[cfg_attr(
    not(any(test, feature = "test-support")),
    expect(dead_code, reason = "no pass runs object turns on forks yet")
)]
impl EntityStore {

    pub(crate) fn share(&mut self) {
        assert!(
            self.view.is_none() && self.set_aside.is_none(),
            "share of an entity store that is shared or a fork"
        );
        let base = Arc::new(std::mem::take(&mut self.cols));
        self.view = Some(Box::new(View {
            base,
            fork: false,
            overlay: Overlay::default(),
        }));
    }

    pub(crate) fn unshare(&mut self) {
        assert!(
            self.view.as_deref().is_some_and(|view| !view.fork),
            "unshare of an entity store that is not shared"
        );
        let view = self.view.take().expect("checked above");
        self.cols = Arc::try_unwrap(view.base).unwrap_or_else(|_| {
            panic!("unshare of an entity store with a fork still alive: drop every fork first")
        });
    }

    pub(crate) fn fork(&self) -> EntityStore {
        let view = self
            .view
            .as_deref()
            .filter(|view| !view.fork)
            .expect("fork of an entity store that is not shared");
        EntityStore {
            cols: Columns::default(),
            view: Some(Box::new(View {
                base: Arc::clone(&view.base),
                fork: true,
                overlay: Overlay {
                    focus: Written::new(self.focus.0),
                    ..Overlay::default()
                },
            })),
            set_aside: None,
            focus: self.focus,
            #[cfg(any(test, feature = "test-support"))]
            lookups: Default::default(),
            touched: TouchLogs::everything(),
            looks: TouchLogs::everything(),
            detached: self.detached,
            pass: 0,
        }
    }

    pub(crate) fn take_fork_writes(&mut self) -> EntityWrites {
        let writes = match self.view.as_deref_mut() {
            Some(view) if view.fork => EntityWrites {
                overlay: std::mem::take(&mut view.overlay),
                structural: false,
            },
            None if self.set_aside.is_some() => EntityWrites {
                overlay: Overlay::default(),
                structural: true,
            },
            _ => panic!("take_fork_writes of an entity store that is not a fork"),
        };
        self.reset_fork();
        writes
    }

    pub(crate) fn reset_fork(&mut self) {
        if let Some(view) = self.set_aside.take() {
            self.cols = Columns::default();
            self.view = Some(view);
            self.refocus();
        }
        let focus = self.focus.0;
        self.view
            .as_deref_mut()
            .filter(|view| view.fork)
            .expect("reset_fork of an entity store that is not a fork")
            .overlay
            .clear(focus);
        self.touched = TouchLogs::everything();
        self.looks = TouchLogs::everything();
    }

    pub(crate) fn commit_writes(&mut self, writes: EntityWrites) {
        assert!(
            self.view.is_none() && self.set_aside.is_none(),
            "commit_writes to an entity store that is shared or a fork"
        );
        debug_assert!(
            !writes.structural,
            "a structural turn's writes cannot be merged: run the turn again"
        );
        if writes.structural {
            return;
        }
        let stored = self.cols.slot_of.len();
        let Overlay {
            focus,
            others,
            looks,
        } = writes.overlay;
        for written in std::iter::once(focus)
            .chain(others)
            .filter(Written::is_written)
        {
            let Some(slot) = self.committed_slot(&written) else {
                continue;
            };
            if let Some(entity) = written.entity {
                debug_assert!(
                    self.cols.entities[slot]
                        .as_deref()
                        .is_some_and(|old| self.indexes_hold(old, &entity)),
                    "a merged write changed what an index of entity {} derives from",
                    written.id
                );
                self.cols.entities[slot] = Some(entity);
            }
            if let Some(cell) = written.cell {
                self.cols.sleep[slot] = cell;
            }
            self.cols.sleep[slot].written = self.pass;
            if written.noted {
                self.note_hand_out(written.id, slot);
            }
        }
        for id in looks {
            self.looks.note(id, stored);
        }
    }

    fn committed_slot(&self, written: &Written) -> Option<usize> {
        let slot = written.slot as usize;
        if self.cols.ids.get(slot) == Some(&written.id) && self.cols.entities[slot].is_some() {
            return Some(slot);
        }
        let slot = self
            .cols
            .slot_of
            .get(&written.id)
            .map(|&slot| slot as usize);
        debug_assert!(
            slot.is_some(),
            "commit_writes of entity {}, which the store no longer holds",
            written.id
        );
        slot
    }

    fn indexes_hold(&self, old: &GameEntity, new: &GameEntity) -> bool {
        old.stable_id() == new.stable_id()
            && old.owner() == new.owner()
            && old.category() == new.category()
            && airborne_entry(old) == airborne_entry(new)
            && new
                .held_anims()
                .all(|anim| self.cols.anim_holders.contains(&(anim, new.stable_id())))
    }

    pub(crate) fn begin_pass(&mut self) {
        assert!(
            self.view.is_none() && self.set_aside.is_none(),
            "begin_pass of an entity store that is shared or a fork"
        );
        self.pass = self.pass.wrapping_add(1);
        if self.pass == 0 {

            for cell in &mut self.cols.sleep {
                cell.written = 0;
            }
            self.pass = 1;
        }
    }

    pub(crate) fn written_this_pass(&self, stable_id: u64) -> bool {
        self.slot(stable_id)
            .is_some_and(|slot| self.stamped(slot as usize))
    }

    fn stamped(&self, slot: usize) -> bool {
        self.pass != 0 && self.columns().sleep[slot].written == self.pass
    }
}

impl View {

    #[inline]
    fn entity(&self, id: u64, focused: bool, slot: u32) -> Option<&GameEntity> {
        match self
            .overlay
            .written(id, focused)
            .and_then(|written| written.entity.as_deref())
        {
            Some(copy) => Some(copy),
            None => self.base.entities[slot as usize].as_deref(),
        }
    }

    #[inline]
    fn cell(&self, id: u64, focused: bool, slot: u32) -> SleepCell {
        self.overlay
            .written(id, focused)
            .and_then(|written| written.cell)
            .unwrap_or_else(|| self.base.sleep[slot as usize])
    }

    fn copied(&mut self, id: u64, focused: bool, slot: u32) -> &mut Written {
        let written = self.overlay.written_mut(id, focused, slot);
        if written.entity.is_none() {
            written.entity = self.base.entities[slot as usize]
                .as_deref()
                .cloned()
                .map(Arc::new);
        }
        written
    }

    fn cell_mut(&mut self, id: u64, focused: bool, slot: u32) -> &mut SleepCell {
        let base = self.base.sleep[slot as usize];
        self.overlay
            .written_mut(id, focused, slot)
            .cell
            .get_or_insert(base)
    }

    fn wake(&mut self, id: u64, focused: bool, slot: u32) {
        let cell = self.cell(id, focused, slot);
        if cell.wake_at == 0 {
            if cell.marks != 0 {
                self.cell_mut(id, focused, slot).marks = 0;
            }
            return;
        }
        *self.cell_mut(id, focused, slot) = SleepCell::default();
        if cell.owed != 0
            && let Some(entity) = entity_mut(&mut self.copied(id, focused, slot).entity)
        {
            entity.settle_sleep(cell.owed);
        }
    }
}

fn fork_view(view: &mut Option<Box<View>>) -> &mut View {
    let view = view.as_deref_mut().expect("a store reading shared columns");
    assert!(view.fork, "{SHARED_WRITE}");
    view
}

impl Overlay {

    #[inline]
    fn written(&self, id: u64, focused: bool) -> Option<&Written> {
        if focused {
            Some(&self.focus)
        } else if self.others.is_empty() {
            None
        } else {
            self.other(id)
        }
    }

    #[inline(never)]
    fn other(&self, id: u64) -> Option<&Written> {
        self.others.iter().find(|written| written.id == id)
    }

    fn written_mut(&mut self, id: u64, focused: bool, slot: u32) -> &mut Written {
        let written = if focused {
            &mut self.focus
        } else if let Some(index) = self.others.iter().position(|written| written.id == id) {
            &mut self.others[index]
        } else {
            self.others.push(Written::new(id));
            self.others.last_mut().expect("just pushed")
        };
        written.slot = slot;
        written
    }

    fn by_id(&self, id: u64) -> Option<&Written> {
        self.written(id, self.focus.id == id)
    }

    fn entity_of<'a>(&'a self, id: u64, entity: &'a GameEntity) -> &'a GameEntity {
        self.by_id(id)
            .and_then(|written| written.entity.as_deref())
            .unwrap_or(entity)
    }

    fn cell_of(&self, id: u64, cell: SleepCell) -> SleepCell {
        self.by_id(id)
            .and_then(|written| written.cell)
            .unwrap_or(cell)
    }

    fn is_written(&self) -> bool {
        self.focus.is_written() || !self.others.is_empty()
    }

    fn records(&self) -> impl Iterator<Item = &Written> {
        std::iter::once(&self.focus)
            .chain(&self.others)
            .filter(|written| written.is_written())
    }

    fn refocus(&mut self, id: u64) {
        let focus = match self.others.iter().position(|written| written.id == id) {
            Some(index) => self.others.swap_remove(index),
            None => Written::new(id),
        };
        let before = std::mem::replace(&mut self.focus, focus);
        if before.is_written() {
            self.others.push(before);
        }
    }

    fn clear(&mut self, focus: u64) {
        self.focus = Written::new(focus);
        self.others.clear();
        self.looks.clear();
    }

    fn apply(self, cols: &mut Columns) {
        for written in std::iter::once(self.focus).chain(self.others) {
            let slot = written.slot as usize;
            if let Some(entity) = written.entity {
                cols.entities[slot] = Some(entity);
            }
            if let Some(cell) = written.cell {
                cols.sleep[slot] = cell;
            }
        }
    }
}

impl Written {
    fn new(id: u64) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }

    fn is_written(&self) -> bool {
        self.entity.is_some() || self.cell.is_some()
    }
}

struct Stored<'a> {
    ids: std::slice::Iter<'a, u64>,
    entities: std::slice::Iter<'a, Option<Arc<GameEntity>>>,

    remaining: usize,

    overlay: Option<&'a Overlay>,
}

impl<'a> Stored<'a> {
    fn yielded(&mut self, id: u64, entity: &'a GameEntity) -> (u64, &'a GameEntity) {
        self.remaining -= 1;
        let entity = self
            .overlay
            .map_or(entity, |overlay| overlay.entity_of(id, entity));
        (id, entity)
    }
}

impl<'a> Iterator for Stored<'a> {
    type Item = (u64, &'a GameEntity);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let id = *self.ids.next()?;
            if let Some(entity) = self.entities.next()?.as_deref() {
                return Some(self.yielded(id, entity));
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl DoubleEndedIterator for Stored<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        loop {
            let id = *self.ids.next_back()?;
            if let Some(entity) = self.entities.next_back()?.as_deref() {
                return Some(self.yielded(id, entity));
            }
        }
    }
}

impl ExactSizeIterator for Stored<'_> {}

pub(super) struct EntryMut<'a> {
    store: &'a mut EntityStore,
    slot: usize,
}

impl<'a> EntryMut<'a> {
    pub(super) fn id(&self) -> u64 {
        self.store.columns().ids[self.slot]
    }

    pub(super) fn get(&self) -> &GameEntity {
        self.store
            .entity_at(self.id(), self.slot as u32)
            .expect("the walk visits filled slots only")
    }

    pub(super) fn into_mut(self) -> &'a mut GameEntity {
        let id = self.id();
        let store = self.store;
        if store.view.is_some() {
            return store
                .fork_entity_mut(id, ForkWrite::HandOut)
                .expect("the walk visits filled slots only");
        }
        store.note_hand_out(id, self.slot);
        store.wake_slot(self.slot);
        entity_mut(&mut store.cols.entities[self.slot]).expect("the walk visits filled slots only")
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DescendingIds {

    below: Option<(u64, usize)>,
    keep: fn(EntityCategory) -> bool,
}

impl DescendingIds {

    pub(crate) fn next(&mut self, store: &EntityStore) -> Option<u64> {
        store.check_attached();
        let cols = store.columns();
        let end = self.below.map_or(cols.ids.len(), |(below, previous_slot)| {
            // 삽입이나 압축으로 슬롯이 바뀌면 안정 ID로 순회 위치를 다시 찾는다.
            if cols.ids.get(previous_slot) == Some(&below) {
                previous_slot
            } else {
                cols.ids.partition_point(|&id| id < below)
            }
        });
        let slot = (0..end)
            .rev()
            .find(|&slot| cols.entities[slot].is_some() && (self.keep)(cols.categories[slot]))?;
        let id = cols.ids[slot];
        self.below = Some((id, slot));
        Some(id)
    }
}

impl serde::Serialize for EntityStore {

    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (id, entity) in self.stored() {

            match self.owed_visits(id) {
                0 => map.serialize_entry(&id, entity)?,
                owed => {
                    let mut settled = entity.clone();
                    settled.settle_sleep(owed);
                    map.serialize_entry(&id, &settled)?;
                }
            }
        }
        map.end()
    }
}

impl<'de> serde::Deserialize<'de> for EntityStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entities = BTreeMap::<u64, Box<GameEntity>>::deserialize(deserializer)?;
        let mut store = Self::new();
        let cols = &mut store.cols;
        cols.ids.reserve(entities.len());
        cols.entities.reserve(entities.len());
        for (id, mut entity) in entities {
            entity.restore_legacy_warp_out();
            cols.slot_of.insert(id, cols.ids.len() as u32);
            cols.ids.push(id);
            cols.owners.push(entity.owner());
            cols.categories.push(entity.category());
            cols.sleep.push(SleepCell::default());
            cols.entities.push(Some(Arc::from(entity)));
        }
        store.refocus();
        store.rebuild_class_registries();
        store.cols.airborne = store.walk_airborne();
        store.cols.anim_holders = store.walk_anim_holders();
        Ok(store)
    }
}

impl Default for EntityStore {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn entity_mut(entity: &mut Option<Arc<GameEntity>>) -> Option<&mut GameEntity> {
    entity.as_mut().map(Arc::make_mut)
}

fn airborne_entry(entity: &GameEntity) -> Option<(u16, u64, u64)> {
    entity
        .air_spatial_bucket()
        .map(|bucket| (bucket, entity.air_spatial_enter_order(), entity.stable_id()))
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::sim::game_entity::GameEntity;

    #[test]
    fn an_ai_visit_hands_nothing_out() {
        let mut store = EntityStore::new();
        store.insert(GameEntity::test_default(7, "MTNK", "Americans", 5, 5));
        let handed_out = store.hand_outs();
        store.count_mission_ai_visit(7);
        store.count_mission_ai_visit(7);
        assert!(store.get_mut_if(7, |_| false).is_none());
        assert_eq!(store.hand_outs(), handed_out);
        assert_eq!(store.get(7).unwrap().mission.ai_counter(), 2);
    }

    #[test]
    fn warming_a_record_reads_and_wakes_nothing() {
        let mut store = EntityStore::new();
        for id in [3, 5] {
            store.insert(GameEntity::test_default(id, "MTNK", "Americans", 5, 5));
        }
        store.sleep_until(5, 100, 0);
        store.focus(3);
        let (lookups, handed_out) = (store.lookups(), store.hand_outs());
        for id in [3, 5, 9] {
            store.warm(id);
        }
        assert_eq!(store.lookups(), lookups);
        assert_eq!(store.hand_outs(), handed_out);
        assert_eq!(store.sleeps_until(5), Some((100, 0)));
        let by_index = store.lookups().1;
        assert!(store.get(3).is_some());
        assert_eq!(store.lookups().1, by_index, "3 is still the focused id");
    }

    #[test]
    fn the_entry_walk_hands_out_only_entries_taken_for_writing() {
        let mut store = EntityStore::new();
        for id in [3, 5, 8, 9] {
            store.insert(GameEntity::test_default(id, "MTNK", "Americans", 5, 5));
        }
        store.insert(GameEntity::test_default_of_category(
            11,
            "GI",
            "Americans",
            5,
            5,
            EntityCategory::Infantry,
        ));
        store.remove(5);
        store.sleep_until(3, 100, 0);
        store.sleep_until(8, 100, 0);
        let handed_out = store.hand_outs();
        let mut visited = Vec::new();
        store.for_each_entry_mut(
            |category| category == EntityCategory::Unit,
            |entry| {
                visited.push(entry.id());
                if entry.id() == 8 {
                    entry.into_mut();
                }
            },
        );
        assert_eq!(visited, [3, 8, 9]);
        assert_eq!(store.hand_outs() - handed_out, 1);
        assert_eq!(
            store.sleeps_until(3),
            Some((100, 0)),
            "only read: still asleep"
        );
        assert_eq!(store.sleeps_until(8), None, "taken for writing: woken");
    }

    #[test]
    fn the_descending_cursor_walks_as_a_snapshot_would() {
        let mut store = EntityStore::new();
        for id in 1..=100 {
            store.insert(GameEntity::test_default(id, "MTNK", "Americans", 5, 5));
        }
        store.insert(GameEntity::test_default_of_category(
            101,
            "GI",
            "Americans",
            5,
            5,
            EntityCategory::Infantry,
        ));
        let mut visited = Vec::new();
        let mut cursor = EntityStore::descending_ids(|category| category == EntityCategory::Unit);
        while let Some(id) = cursor.next(&store) {
            visited.push(id);
            if id == 90 {

                for removed in 2..80 {
                    store.remove(removed);
                }
                store.insert(GameEntity::test_default(200, "MTNK", "Americans", 5, 5));
            }
        }
        assert!(store.cols.ids.len() < 100, "the walk crossed a compaction");
        let expected: Vec<u64> = (80..=100).rev().chain([1]).collect();
        assert_eq!(visited, expected);
    }

    #[test]
    fn the_descending_cursor_rechecks_its_boundary_after_insertion() {
        let mut store = EntityStore::new();
        for id in [10, 20, 30, 40] {
            store.insert(make_entity(id));
        }
        let mut cursor = EntityStore::descending_ids(|_| true);
        assert_eq!(cursor.next(&store), Some(40));

        for id in [25, 35, 45] {
            store.insert(make_entity(id));
        }
        assert_eq!(cursor.next(&store), Some(35));
        assert!(store.remove(35).is_some());
        assert!(store.remove(30).is_some());
        assert_eq!(cursor.next(&store), Some(25));
        assert_eq!(cursor.next(&store), Some(20));
        assert_eq!(cursor.next(&store), Some(10));
        assert_eq!(cursor.next(&store), None);
    }

    fn make_entity(id: u64) -> GameEntity {
        GameEntity::test_default(id, "HTNK", "Americans", 10, 10)
    }

    #[test]
    fn each_touch_reader_takes_its_own_log() {
        let mut store = EntityStore::new();
        for id in [1, 2, 3] {
            store.insert(make_entity(id));
        }

        assert_eq!(store.take_touched(TouchReader::BlockerPlane), Touched::All);
        assert_eq!(
            store.take_touched(TouchReader::ExpiryListeners),
            Touched::All
        );
        {
            let position = &mut store.get_mut(2).unwrap().position;
            position.set_rx_for_test(position.rx() + 1);
        }
        store.get_mut(3);
        assert_eq!(
            store.take_touched(TouchReader::BlockerPlane),
            Touched::Ids(vec![2, 3])
        );
        store.get_mut(1);
        assert_eq!(
            store.take_touched(TouchReader::ExpiryListeners),
            Touched::Ids(vec![2, 3, 1])
        );
        assert_eq!(
            store.take_touched(TouchReader::BlockerPlane),
            Touched::Ids(vec![1])
        );
        let mut copy = store.clone();
        assert_eq!(
            copy.take_touched(TouchReader::ExpiryListeners),
            Touched::All
        );
        assert_eq!(copy.take_touched(TouchReader::BlockerPlane), Touched::All);
        let _ = store.values_mut().count();
        assert_eq!(
            store.take_touched(TouchReader::ExpiryListeners),
            Touched::All
        );
        assert_eq!(store.take_touched(TouchReader::BlockerPlane), Touched::All);
    }

    #[test]
    fn a_narrowed_touch_log_names_only_buildings() {
        let mut store = EntityStore::new();
        store.insert(make_entity(1));
        store.insert(GameEntity::test_default_of_category(
            2,
            "GAPOWR",
            "Americans",
            10,
            10,
            EntityCategory::Structure,
        ));
        store.insert(make_entity(3));
        let _ = store.take_touched(TouchReader::BlockerPlane);
        let _ = store.take_touched(TouchReader::ExpiryListeners);
        store.narrow_touched(TouchReader::BlockerPlane, true);
        store.get_mut(1);
        store.get_mut(2);
        let _ = store.get_mut_if(3, |_| true);
        store.remove(3);
        assert_eq!(
            store.take_touched(TouchReader::BlockerPlane),
            Touched::Ids(vec![2, 3])
        );
        assert_eq!(
            store.take_touched(TouchReader::ExpiryListeners),
            Touched::Ids(vec![1, 2, 3])
        );
        store.narrow_touched(TouchReader::BlockerPlane, false);
        store.get_mut(1);
        assert_eq!(
            store.take_touched(TouchReader::BlockerPlane),
            Touched::Ids(vec![1])
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn storage_answers_as_an_ordered_map_through_compactions() {
        let mut store = EntityStore::new();
        let mut model: BTreeMap<u64, u16> = BTreeMap::new();
        let houses = ["Americans", "Russians", "YuriCountry"].map(crate::sim::intern::test_intern);
        let mut owners: BTreeMap<u64, InternedId> = BTreeMap::new();
        let classes = [
            EntityCategory::Unit,
            EntityCategory::Infantry,
            EntityCategory::Structure,
            EntityCategory::Aircraft,
        ];
        let mut categories: BTreeMap<u64, EntityCategory> = BTreeMap::new();

        let mut tracked: BTreeMap<u64, (u16, u64)> = BTreeMap::new();
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % bound
        };
        let mut newest = 0;
        let mut compactions = 0;
        let mut largest_compaction = 0;
        for step in 0..20_000 {
            let slots = store.cols.ids.len();

            let removing = step % 6_000 >= 4_000;
            match next(10) {

                0..=4 if !removing => {
                    newest += 1 + next(3);
                    let mut entity = make_entity(newest);
                    entity.position.set_rx_for_test(step as u16);
                    entity.set_owner_for_test(houses[step % 3]);
                    entity.set_category_for_test(classes[step % 4]);
                    if next(4) == 0 {
                        let membership = (next(400) as u16, next(1_000));
                        entity = entity
                            .with_air_spatial_membership_for_test(Some(membership.0), membership.1);
                        tracked.insert(newest, membership);
                    }
                    store.insert(entity);
                    model.insert(newest, step as u16);
                    owners.insert(newest, houses[step % 3]);
                    categories.insert(newest, classes[step % 4]);
                }

                5 => {
                    let id = next(newest + 1);
                    let mut entity = make_entity(id);
                    entity.position.set_rx_for_test(step as u16);
                    entity.set_owner_for_test(houses[step % 3]);
                    entity.set_category_for_test(classes[step % 4]);

                    tracked.remove(&id);
                    if next(2) == 0 {
                        let membership = (next(400) as u16, next(1_000));
                        entity = entity
                            .with_air_spatial_membership_for_test(Some(membership.0), membership.1);
                        tracked.insert(id, membership);
                    }
                    store.insert(entity);
                    model.insert(id, step as u16);
                    owners.insert(id, houses[step % 3]);
                    categories.insert(id, classes[step % 4]);
                }
                0..=8 => {

                    let id = if removing && !model.is_empty() && next(4) > 0 {
                        *model.keys().nth(next(model.len() as u64) as usize).unwrap()
                    } else {
                        next(newest + 1)
                    };
                    assert_eq!(store.remove(id).map(|e| e.position.rx()), model.remove(&id));
                    owners.remove(&id);
                    categories.remove(&id);
                    tracked.remove(&id);
                }
                _ => {
                    let id = next(newest + 1);
                    if let Some(entity) = store.get_mut(id) {
                        entity.position.set_rx_for_test(step as u16);
                    }
                    if let Some(rx) = model.get_mut(&id) {
                        *rx = step as u16;
                    }
                    store.change_owner(id, houses[step % 3]);
                    if let Some(owner) = owners.get_mut(&id) {
                        *owner = houses[step % 3];
                    }

                    let membership = (next(3) > 0).then(|| (next(400) as u16, next(1_000)));
                    store.set_air_membership(
                        id,
                        membership.map(|(bucket, _)| bucket),
                        membership.map_or(0, |(_, order)| order),
                    );
                    if model.contains_key(&id) {
                        match membership {
                            Some(membership) => tracked.insert(id, membership),
                            None => tracked.remove(&id),
                        };
                    }
                }
            }
            if store.cols.ids.len() < slots {
                compactions += 1;
                largest_compaction = largest_compaction.max(slots);
            }
            let probe = next(newest + 1);
            assert_eq!(store.contains(probe), model.contains_key(&probe));
            assert_eq!(
                store.get(probe).map(|e| e.position.rx()),
                model.get(&probe).copied()
            );
            assert_eq!(store.owner_of(probe), owners.get(&probe).copied());
            assert_eq!(store.category_of(probe), categories.get(&probe).copied());
            if step % 97 == 0 {
                assert!(
                    owners
                        .iter()
                        .all(|(&id, &owner)| store.owner_of(id) == Some(owner)
                            && store.get(id).map(GameEntity::owner) == Some(owner))
                );
                assert!(
                    categories
                        .iter()
                        .all(|(&id, &category)| store.category_of(id) == Some(category))
                );
                for class in classes {
                    assert_eq!(
                        store
                            .values_of_category(class)
                            .map(GameEntity::stable_id)
                            .collect::<Vec<_>>(),
                        categories
                            .iter()
                            .filter(|&(_, &category)| category == class)
                            .map(|(&id, _)| id)
                            .collect::<Vec<_>>()
                    );
                    for house in houses {
                        assert_eq!(
                            store.owned_ids(house, class),
                            owners
                                .iter()
                                .filter(|&(id, &owner)| owner == house && categories[id] == class)
                                .map(|(&id, _)| id)
                                .collect::<Vec<_>>()
                        );
                    }
                }
                assert_eq!(
                    store.cols.building_registry,
                    categories
                        .iter()
                        .filter(|(_, category)| **category == EntityCategory::Structure)
                        .map(|(&id, _)| id)
                        .collect::<Vec<_>>(),
                    "Building registry derives from the model's immutable class"
                );
                let mut expected_airborne: Vec<(u64, u64, u16)> = tracked
                    .iter()
                    .map(|(&id, &(bucket, order))| (order, id, bucket))
                    .collect();
                expected_airborne.sort_unstable();
                let airborne: Vec<(u64, u64, u16)> = store
                    .airborne()
                    .map(|e| {
                        (
                            e.air_spatial_enter_order(),
                            e.stable_id(),
                            e.air_spatial_bucket().unwrap(),
                        )
                    })
                    .collect();
                assert_eq!(airborne, expected_airborne);
                assert_eq!(store.len(), model.len());
                assert_eq!(
                    store.keys_sorted(),
                    model.keys().copied().collect::<Vec<_>>()
                );
                assert_eq!(
                    store.cols.techno_registry,
                    model.keys().copied().collect::<Vec<_>>(),
                    "native registration rows must not follow dense empty slots"
                );
                let stored: Vec<(u64, u16)> = store
                    .iter_sorted()
                    .rev()
                    .map(|(id, e)| (id, e.position.rx()))
                    .collect();
                let expected: Vec<(u64, u16)> = model.iter().rev().map(|(&k, &v)| (k, v)).collect();
                assert_eq!(stored, expected);
                assert!(
                    store.cols.ids.len() - store.len() < 64
                        || (store.cols.ids.len() - store.len()) * 4 < store.cols.ids.len()
                );
                assert_eq!(store.iter_sorted().len(), model.len());
            }
        }
        assert!(
            compactions >= 5 && largest_compaction >= 2_000,
            "{compactions} compactions, the largest at {largest_compaction} slots"
        );
    }

    #[test]
    fn saved_form_is_the_ordered_map_form() {
        let mut store = EntityStore::new();
        for id in [4, 9, 2, 7] {
            store.insert(make_entity(id));
        }
        store.remove(9);
        store.change_owner(7, crate::sim::intern::test_intern("Russians"));
        store.set_air_membership(4, Some(12), 30);
        store.set_air_membership(2, Some(12), 31);
        let map: BTreeMap<u64, Box<GameEntity>> = [2, 4, 7]
            .into_iter()
            .map(|id| (id, Box::new(store.get(id).unwrap().clone())))
            .collect();
        let saved = crate::util::save_codec::serialize(&store).unwrap();
        assert_eq!(saved, crate::util::save_codec::serialize(&map).unwrap());
        let restored: EntityStore = crate::util::save_codec::deserialize(&saved).unwrap();
        assert_eq!(restored.keys_sorted(), [2, 4, 7]);
        assert_eq!(restored.cols.techno_registry, [2, 4, 7]);
        for id in [2, 4, 7] {
            assert_eq!(restored.owner_of(id), Some(store.get(id).unwrap().owner()));
        }
        let (americans, russians) = (
            crate::sim::intern::test_intern("Americans"),
            crate::sim::intern::test_intern("Russians"),
        );
        for copy in [&restored, &store.clone()] {
            assert_eq!(copy.owned_ids(americans, EntityCategory::Unit), [2, 4]);
            assert_eq!(copy.owned_ids(russians, EntityCategory::Unit), [7]);
        }
        let airborne: Vec<u64> = restored.airborne().map(GameEntity::stable_id).collect();
        assert_eq!(
            airborne,
            [4, 2],
            "tracked entities come back in enter order"
        );
        assert_eq!(
            crate::util::save_codec::serialize(&restored).unwrap(),
            saved
        );
    }

    #[test]
    fn building_registry_tracks_class_replacement_removal_clone_and_restore() {
        let mut store = EntityStore::new();
        let mut building = make_entity(7);
        building.set_category_for_test(EntityCategory::Structure);
        store.insert(building);
        store.insert(make_entity(2));
        let mut earlier = make_entity(3);
        earlier.set_category_for_test(EntityCategory::Structure);
        store.insert(earlier);
        store
            .get_mut(3)
            .unwrap()
            .lifecycle
            .set_object_alive_for_test(false);
        assert_eq!(
            store.cols.building_registry,
            [3, 7],
            "UnInit does not remove a class row"
        );
        store.insert(make_entity(3));
        assert_eq!(store.cols.building_registry, [7]);
        let mut replacement = make_entity(2);
        replacement.set_category_for_test(EntityCategory::Structure);
        store.insert(replacement);
        assert_eq!(store.building_registry_at(0), Some(2));
        store.remove(2);
        assert_eq!(store.building_registry_at(0), Some(7));
        assert_eq!(store.building_registry_at(1), None);
        let restored: EntityStore = crate::util::save_codec::deserialize(
            &crate::util::save_codec::serialize(&store).unwrap(),
        )
        .unwrap();
        assert_eq!(
            restored.cols.building_registry,
            store.cols.building_registry
        );
        assert_eq!(
            store.clone().cols.building_registry,
            store.cols.building_registry
        );
    }

    #[test]
    fn infantry_registry_retains_uninit_compacts_and_rebuilds_after_restore() {
        use crate::map::entities::EntityCategory;
        let mut store = EntityStore::new();
        for id in [1, 2, 3] {
            let mut e = make_entity(id);
            e.set_category_for_test(EntityCategory::Infantry);
            store.insert(e);
        }
        store
            .get_mut(1)
            .unwrap()
            .lifecycle
            .set_object_alive_for_test(false);
        store
            .get_mut(1)
            .unwrap()
            .lifecycle
            .set_in_limbo_for_test(true);
        assert_eq!(store.infantry_registry_at(0), Some(1));
        store.remove(1);

        assert_eq!(store.infantry_registry_at(1), Some(3));
        let mut appended = make_entity(4);
        appended.set_category_for_test(EntityCategory::Infantry);
        store.insert(appended);
        assert_eq!(store.infantry_registry_at(2), Some(4));

        store.insert(make_entity(3));
        assert_eq!(store.cols.infantry_registry, [2, 4]);
        let restored: EntityStore =
            serde_json::from_str(&serde_json::to_string(&store).unwrap()).unwrap();
        assert_eq!(restored.cols.infantry_registry, [2, 4]);
        assert_eq!(restored.infantry_registry_at(2), None);
        assert_eq!(store.cols.foot_registry, [2, 3, 4]);
        assert_eq!(restored.cols.foot_registry, store.cols.foot_registry);
        let mut building = make_entity(3);
        building.set_category_for_test(EntityCategory::Structure);
        store.insert(building);
        assert_eq!(store.cols.foot_registry, [2, 4]);
    }

    #[test]
    fn anim_holders_reach_every_holder_through_writes_inserts_and_loads() {
        let mut source = EntityStore::new();
        source.insert(make_entity(3));
        source.hold_parachute_animation(3, 50).unwrap();
        let mut store = EntityStore::new();
        store.insert(source.remove(3).unwrap());
        for id in [1, 2, 4] {
            store.insert(make_entity(id));
        }
        for id in [1, 4] {
            store.hold_parachute_animation(id, 50).unwrap();
        }

        assert_eq!(store.hold_attached_effect_anim(1, 0, 51), None);
        assert!(store.take_anim_holders(51).is_empty());
        store.remove(4);
        let loaded: EntityStore = crate::util::save_codec::deserialize(
            &crate::util::save_codec::serialize(&store).unwrap(),
        )
        .unwrap();
        for mut copy in [store.clone(), loaded] {
            assert_eq!(copy.take_anim_holders(50), [1, 3]);
        }
    }

    #[test]
    fn a_focused_id_answers_as_the_id_index_does_while_its_slot_moves() {
        let mut store = EntityStore::new();
        for id in (10..=400).step_by(2) {
            store.insert(make_entity(id));
        }
        let held = |store: &mut EntityStore, id: u64| {
            let found = [
                store.get(id).map(GameEntity::stable_id),
                store.get_mut(id).map(|entity| entity.stable_id()),
                store.get_in_slot(id).map(|(_, entity)| entity.stable_id()),
            ];
            assert_eq!(found, [store.contains(id).then_some(id); 3]);
            assert_eq!(store.owner_of(id).is_some(), store.contains(id));
            assert_eq!(store.category_of(id).is_some(), store.contains(id));
            store.contains(id)
        };
        store.focus(300);
        assert!(held(&mut store, 300));

        store.insert(make_entity(11));
        assert!(held(&mut store, 300));

        let slots = store.cols.ids.len();
        let mut below = (10..200).step_by(2);
        while store.cols.ids.len() == slots {
            store.remove(below.next().expect("a removal compacts the store"));
        }
        assert!(held(&mut store, 300));
        store.remove(300);
        assert!(!held(&mut store, 300));
        store.insert(make_entity(300));
        assert!(held(&mut store, 300));

        store.focus(7);
        assert!(!held(&mut store, 7));
        store.insert(make_entity(7));
        assert!(held(&mut store, 7) && held(&mut store, 300) && !held(&mut store, 10));
        let mut loaded: EntityStore = crate::util::save_codec::deserialize(
            &crate::util::save_codec::serialize(&store).unwrap(),
        )
        .unwrap();
        let mut copy = store.clone();
        for other in [&mut loaded, &mut copy] {
            assert!(held(other, 7) && held(other, 300) && !held(other, 0));
        }
    }

    #[test]
    fn clear_radio_contacts_removes_reciprocal_contacts() {
        let mut store = EntityStore::new();
        let mut first = make_entity(1);
        let mut second = make_entity(2);
        first.mark_live_contact_with(2);
        second.mark_live_contact_with(1);
        store.insert(first);
        store.insert(second);

        store.clear_radio_contacts_for(1);

        assert!(store.get(1).unwrap().seldom.radio_contacts.is_empty());
        assert!(store.get(2).unwrap().seldom.radio_contacts.is_empty());
    }

    #[test]
    fn clear_radio_contacts_preserves_remaining_order() {
        let mut store = EntityStore::new();
        let mut entity = make_entity(1);
        entity.seldom.radio_contacts.set_capacity(4);
        entity.mark_live_contact_with(2);
        entity.mark_live_contact_with(3);
        entity.mark_live_contact_with(4);
        store.insert(entity);
        store.insert(make_entity(3));

        store.clear_radio_contacts_for(3);

        let contacts = &store.get(1).unwrap().seldom.radio_contacts;
        assert_eq!(contacts.len(), 2);
        assert!(contacts.contains(2) && contacts.contains(4) && !contacts.contains(3));
        assert_eq!(contacts.find_slot(2), Some(0));
        assert_eq!(contacts.find_slot(4), Some(2));
    }

    fn save(store: &EntityStore) -> Vec<u8> {
        crate::util::save_codec::serialize(store).unwrap()
    }

    fn store_of(ids: impl IntoIterator<Item = u64>) -> EntityStore {
        let mut store = EntityStore::new();
        for id in ids {
            let mut entity = make_entity(id);
            entity.position.set_rx_for_test(id as u16);
            store.insert(entity);
        }
        store
    }

    fn reads(store: &EntityStore, ids: &[u64]) -> Vec<Option<(usize, String, [u32; 5])>> {
        ids.iter()
            .map(|&id| {
                let (slot, entity) = store.get_in_slot(id)?;
                assert!(std::ptr::eq(store.get(id)?, entity));
                let cell = store.cell(id)?;
                let marks = [
                    cell.wake_at,
                    cell.owed,
                    cell.note.into(),
                    cell.fit_until,
                    cell.marks.into(),
                ];
                Some((slot, serde_json::to_string(entity).unwrap(), marks))
            })
            .collect()
    }

    fn walks(store: &EntityStore) -> Vec<String> {
        let fact = |entity: &GameEntity| {
            format!(
                "{}:{}:{}",
                entity.stable_id(),
                entity.position.rx(),
                entity.mission.ai_counter()
            )
        };
        vec![
            store.values().map(fact).collect::<Vec<_>>().join(" "),
            store
                .iter_sorted()
                .rev()
                .map(|(_, entity)| fact(entity))
                .collect::<Vec<_>>()
                .join(" "),
            store
                .values_of_category(EntityCategory::Unit)
                .map(fact)
                .collect::<Vec<_>>()
                .join(" "),
            store
                .values_of_owners(|_, _| true)
                .map(fact)
                .collect::<Vec<_>>()
                .join(" "),
            store.par_map(|_, entity| fact(entity)).join(" "),
            store
                .par_filter_map(|_, entity| Some(fact(entity)))
                .join(" "),
            format!(
                "{:?} {:?} {}",
                store.par_select(|_, entity| entity.position.rx() % 2 == 0),
                store.owed_in_value_order(),
                store.sleeping_count()
            ),
        ]
    }

    fn logged(store: &mut EntityStore) -> [BTreeSet<u64>; 3] {
        let set = |touched| match touched {
            Touched::Ids(ids) => ids.into_iter().collect(),
            Touched::All => panic!("a log of ids"),
        };
        [
            set(store.take_touched(TouchReader::BlockerPlane)),
            set(store.take_touched(TouchReader::ExpiryListeners)),
            set(store.take_looks()),
        ]
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_fork_reads_and_commits_as_a_copy_making_its_writes() {
        let ids = [2, 3, 5, 8, 13, 21, 34];
        let mut base = store_of([2, 3, 5, 8, 13, 21]);
        base.insert(GameEntity::test_default_of_category(
            34,
            "GAPOWR",
            "Americans",
            10,
            10,
            EntityCategory::Structure,
        ));
        base.sleep_until(5, 50, 1);
        base.owe_visit(5);
        base.owe_visit(5);
        base.set_quiet(8);
        let mut copy = base.clone();

        for store in [&mut base, &mut copy] {
            store.take_touched(TouchReader::BlockerPlane);
            store.take_touched(TouchReader::ExpiryListeners);
            store.take_looks();
            store.narrow_touched(TouchReader::BlockerPlane, true);
        }
        let before = (reads(&base, &ids), walks(&base));
        base.share();
        let mut fork = base.fork();
        let sibling = base.fork();
        fn worker_safe<T: Send + Sync>(_: &T) {}
        worker_safe(&fork);
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        for step in 0..400_u32 {
            let id = ids[next(ids.len())];
            let op = next(11);
            let x = step as u16;
            for store in [&mut fork, &mut copy] {
                match op {
                    0 => store.focus(id),
                    1 => {
                        if let Some(entity) = store.get_mut(id) {
                            entity.position.set_rx_for_test(x);
                        }
                    }
                    2 => {
                        if let Some(entity) =
                            store.get_mut_if(id, |entity| entity.position.rx() % 2 == 0)
                        {
                            entity.position.set_rx_for_test(x + 1);
                        }
                    }
                    3 => store.for_each_entry_mut(
                        |_| true,
                        |entry| {
                            if entry.id() == id && entry.get().position.rx() != x {
                                entry.into_mut().position.set_rx_for_test(x);
                            }
                        },
                    ),
                    4 => store.count_mission_ai_visit(id),
                    5 => {
                        if let Some(entity) = store.unlogged_mut(id) {
                            entity.position.set_rx_for_test(x + 2);
                        }
                    }
                    6 => store.sleep_until(id, 60 + step, 2),
                    7 => {
                        store.owe_visit(id);
                        store.fit_to_sleep(id, step % 3);
                    }
                    8 => store.set_quiet(id),
                    9 => store.wake(id),
                    _ => store.note_look(id),
                }
            }
            assert_eq!(reads(&fork, &ids), reads(&copy, &ids), "step {step}");
        }
        assert_eq!(walks(&fork), walks(&copy));
        assert_eq!(
            (reads(&base, &ids), walks(&base)),
            before,
            "the base reads as before"
        );
        assert_eq!(
            (reads(&sibling, &ids), walks(&sibling)),
            before,
            "and so does a sibling fork"
        );
        let writes = fork.take_fork_writes();
        assert!(!writes.structural());
        drop((fork, sibling));
        base.unshare();
        base.commit_writes(writes);
        assert_eq!(save(&base), save(&copy));
        assert_eq!(
            (reads(&base, &ids), walks(&base)),
            (reads(&copy, &ids), walks(&copy))
        );
        let logs = logged(&mut copy);
        assert_eq!(logs[0], BTreeSet::from([34]), "the narrowed log");
        assert!(logs[1].len() > 1 && !logs[2].is_empty());
        assert_eq!(logged(&mut base), logs);
    }

    #[test]
    fn a_fork_wakes_and_settles_in_its_own_copy_until_reset() {
        let mut base = store_of([1, 2]);
        base.sleep_until(1, 90, 3);
        base.owe_visit(1);
        base.owe_visit(1);
        base.set_quiet(2);
        base.set_steady(2);
        base.share();
        let marks = |store: &EntityStore| {
            (
                store.sleeps_until(1),
                store.owed_visits(1),
                store.get(1).unwrap().mission.ai_counter(),
                (store.is_quiet(2), store.is_steady(2)),
            )
        };
        let asleep = marks(&base);
        assert_eq!(
            (asleep.0, asleep.1, asleep.3),
            (Some((90, 3)), 2, (true, true))
        );
        let mut fork = base.fork();
        fork.focus(1);
        fork.get_mut(1);
        fork.get_mut(2);
        assert_eq!(marks(&fork), (None, 0, asleep.2 + 2, (false, false)));
        assert_eq!(marks(&base), asleep);
        fork.reset_fork();
        assert_eq!(marks(&fork), asleep);
        assert_eq!(fork.take_fork_writes().ids().count(), 0);
        fork.get_mut(2);
        assert_eq!(fork.take_fork_writes().ids().collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_structural_write_keeps_the_fork_a_store_of_its_own() {
        let mut base = store_of([1, 2, 3]);
        let saved = save(&base);
        let russians = crate::sim::intern::test_intern("Russians");
        base.share();
        let mut fork = base.fork();
        fork.focus(2);
        fork.get_mut(2).unwrap().position.set_rx_for_test(77);
        fork.insert(make_entity(9));
        fork.remove(1);
        fork.change_owner(3, russians);
        fork.get_mut(9).unwrap().position.set_rx_for_test(78);
        assert_eq!(fork.keys_sorted(), [2, 3, 9]);
        assert_eq!(
            [2, 9].map(|id| fork.get(id).unwrap().position.rx()),
            [77, 78]
        );
        assert_eq!(fork.owned_ids(russians, EntityCategory::Unit), [3]);
        assert_eq!(fork.cols.techno_registry, [2, 3, 9]);
        let writes = fork.take_fork_writes();
        assert!(writes.structural() && writes.ids().next().is_none());
        assert_eq!(save(&fork), saved, "a taken fork reads its base");
        drop(fork);
        assert_eq!(save(&base), saved);
        base.unshare();
        assert_eq!(save(&base), saved);
    }

    #[test]
    #[should_panic(expected = "fork still alive")]
    fn unsharing_with_a_live_fork_panics() {
        let mut store = store_of([1]);
        store.share();
        let _fork = store.fork();
        store.unshare();
    }

    #[test]
    #[should_panic(expected = "write to a shared entity store")]
    fn a_write_to_a_shared_store_panics() {
        let mut store = store_of([1]);
        store.share();
        store.get_mut(1);
    }

    #[test]
    fn written_this_pass_follows_hand_outs_and_commits() {
        let mut store = store_of([1, 2, 3]);
        store.get_mut(1);
        store.begin_pass();
        assert!(!store.written_this_pass(1), "written before the pass");
        store.get_mut(1);
        store.set_quiet(3);
        assert_eq!(
            [1, 2, 3].map(|id| store.written_this_pass(id)),
            [true, false, true]
        );
        store.share();
        let [first, second] = [store.fork(), store.fork()].map(|mut fork| {
            fork.get_mut(2);
            fork.take_fork_writes()
        });
        store.unshare();
        assert!(!store.written_this_pass(2));
        store.commit_writes(first);
        assert!(store.written_this_pass(2), "a commit stamps what it writes");
        assert!(
            second.ids().any(|id| store.written_this_pass(id)),
            "so the second turn's write of 2 meets a stamp"
        );
        let loaded: EntityStore = crate::util::save_codec::deserialize(&save(&store)).unwrap();
        for copy in [store.clone(), loaded] {
            assert!(!copy.written_this_pass(1), "a copy starts unstamped");
        }
        store.begin_pass();
        assert_eq!([1, 2, 3].map(|id| store.written_this_pass(id)), [false; 3]);
    }

    #[test]
    fn a_share_and_unshare_leave_the_saved_form_as_it_was() {
        let mut store = store_of([4, 9, 2]);
        store.sleep_until(9, 30, 0);
        store.owe_visit(9);
        let saved = save(&store);
        store.share();
        assert_eq!(save(&store), saved);
        assert_eq!(save(&store.fork()), saved);
        store.unshare();
        assert_eq!(save(&store), saved);
    }
}
