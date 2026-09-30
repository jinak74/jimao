use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, Serializer};

const RETAIL_SIDE: usize = crate::map::cell_index::CELL_ROW_STRIDE as usize;

const SIDE: usize = crate::map::cell_index::MAX_CELL_SIDE as usize;

const _: () = assert!(RETAIL_SIDE.is_power_of_two() && SIDE.is_power_of_two());

const SHARED_WRITE: &str = "write to a shared cell map: while shared it is the frozen base its forks read; write through a fork, or unshare it first";

pub(crate) struct CellMap<V> {

    own: Cells<V>,

    view: Option<View<V>>,

    set_aside: Option<View<V>>,
    mark: crate::util::synced::SyncMark,
}

#[derive(Clone)]
struct Cells<V> {

    side: usize,

    strips: Vec<Option<Box<[Option<V>]>>>,

    filled: Vec<u64>,
    filled_count: usize,
    outside: BTreeMap<(u16, u16), V>,

    changed_cells: Vec<u64>,

    reshaped: bool,
    stamps: Stamps,
}

#[derive(Default)]
struct Stamps(Vec<u64>);

impl Clone for Stamps {

    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Stamps {

    #[inline]
    fn set(&mut self, slot: usize) {
        if let Some(word) = self.0.get_mut(slot / 64) {
            *word |= 1 << (slot % 64);
        }
    }
}

struct View<V> {

    base: Arc<Cells<V>>,

    fork: bool,

    overlay: Vec<((u16, u16), Option<V>)>,

    unmergeable: bool,
}

#[derive(Debug)]
pub(crate) struct CellWrites<V> {

    cells: Vec<((u16, u16), Option<V>)>,

    structural: bool,
}

impl<V> CellWrites<V> {

    pub(crate) fn structural(&self) -> bool {
        self.structural
    }

    pub(crate) fn cells(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.cells.iter().map(|&(key, _)| key)
    }
}

impl<V> Default for CellMap<V> {
    fn default() -> Self {
        Self {
            own: Cells::default(),
            view: None,
            set_aside: None,
            mark: crate::util::synced::SyncMark::new(),
        }
    }
}

impl<V> Default for Cells<V> {
    fn default() -> Self {
        Self {
            side: RETAIL_SIDE,
            strips: Vec::new(),
            filled: Vec::new(),
            filled_count: 0,
            outside: BTreeMap::new(),
            changed_cells: Vec::new(),
            reshaped: true,
            stamps: Stamps::default(),
        }
    }
}

impl<V: Clone> Clone for CellMap<V> {
    fn clone(&self) -> Self {
        Self {
            own: match &self.view {
                None => self.own.clone(),
                Some(view) => view.copy(),
            },
            view: None,
            set_aside: None,
            mark: self.mark.clone(),
        }
    }
}

#[inline]
fn note_slot(changed_cells: &mut Vec<u64>, side: usize, slot: usize) {
    let words = side * side / 64;
    if changed_cells.len() < words {
        changed_cells.resize(words, 0);
    }
    changed_cells[slot / 64] |= 1 << (slot % 64);
}

pub(crate) trait CellValue: Clone {
    fn copy_cell_from(&mut self, source: &Self);
}

impl CellValue for u32 {
    #[inline]
    fn copy_cell_from(&mut self, source: &Self) {
        *self = *source;
    }
}

impl CellValue for u64 {
    #[inline]
    fn copy_cell_from(&mut self, source: &Self) {
        *self = *source;
    }
}

fn is_dense((x, y): (u16, u16)) -> bool {
    usize::from(x) < SIDE && usize::from(y) < SIDE
}

fn merge_by_key<T>(
    inside: impl Iterator<Item = ((u16, u16), T)>,
    outside: impl Iterator<Item = ((u16, u16), T)>,
) -> impl Iterator<Item = ((u16, u16), T)> {
    let mut inside = inside.peekable();
    let mut outside = outside.peekable();
    std::iter::from_fn(move || match (inside.peek(), outside.peek()) {
        (Some((a, _)), Some((b, _))) if b < a => outside.next(),
        (Some(_), _) => inside.next(),
        (None, _) => outside.next(),
    })
}

enum Entries<A, B> {
    Own(A),
    Merged(B),
}

impl<T, A: Iterator<Item = T>, B: Iterator<Item = T>> Iterator for Entries<A, B> {
    type Item = T;

    #[inline]
    fn next(&mut self) -> Option<T> {
        match self {
            Self::Own(entries) => entries.next(),
            Self::Merged(entries) => entries.next(),
        }
    }
}

impl<V: Clone> CellMap<V> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn len(&self) -> usize {
        match &self.view {
            None => self.own.len(),
            Some(view) => view.len(),
        }
    }

    fn owns_cells(&self) -> bool {
        self.view.is_none() && self.set_aside.is_none()
    }
}

impl<V: Clone + CellValue> CellMap<V> {

    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        assert!(
            self.owns_cells() && mirror.owns_cells(),
            "sync of a shared or forked cell map"
        );
        let (cells, copy) = (&mut self.own, &mut mirror.own);
        let full = cells.reshaped || !self.mark.knows(&mirror.mark);
        if full {
            copy.side = cells.side;
            copy.strips.clone_from(&cells.strips);
            copy.outside.clone_from(&cells.outside);
        } else {
            let side = cells.side;
            for (word, bits) in cells.changed_cells.iter().enumerate() {
                let mut bits = *bits;
                while bits != 0 {
                    let slot = word * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let strip = slot / side;
                    let offset = slot % side;
                    let Some(source) = cells
                        .strips
                        .get(strip)
                        .and_then(|strip| strip.as_deref())
                        .map(|strip| &strip[offset])
                    else {
                        continue;
                    };
                    let target = copy.strips[strip]
                        .get_or_insert_with(|| vec![None; side].into_boxed_slice());
                    match (&mut target[offset], source) {
                        (Some(target), Some(source)) => target.copy_cell_from(source),
                        (target, source) => *target = source.clone(),
                    }
                }
            }
        }
        copy.filled.clone_from(&cells.filled);
        copy.filled_count = cells.filled_count;
        cells.changed_cells.iter_mut().for_each(|word| *word = 0);
        cells.reshaped = false;
        self.mark.synced(&mirror.mark);
    }
}

impl<V: Clone> CellMap<V> {
    #[inline]
    pub(crate) fn get(&self, key: &(u16, u16)) -> Option<&V> {
        match &self.view {
            None => self.own.get(key),
            Some(view) => view.get(key),
        }
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, key: &(u16, u16)) -> Option<&mut V> {
        match &mut self.view {
            None => self.own.get_mut(key),
            Some(view) => view.get_mut(*key),
        }
    }

    #[inline]
    pub(crate) fn get_or_insert_with(
        &mut self,
        key: (u16, u16),
        make: impl FnOnce() -> V,
    ) -> &mut V {
        match &mut self.view {
            None => self.own.get_or_insert_with(key, make),
            Some(view) => view.get_or_insert_with(key, make),
        }
    }

    pub(crate) fn insert(&mut self, key: (u16, u16), value: V) -> Option<V> {
        let previous = self.remove(&key);
        self.get_or_insert_with(key, || value);
        previous
    }

    #[inline]
    pub(crate) fn remove(&mut self, key: &(u16, u16)) -> Option<V> {
        match &mut self.view {
            None => self.own.remove(key),
            Some(view) => view.remove(*key),
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = ((u16, u16), &V)> + '_ {
        match &self.view {
            None => Entries::Own(self.own.iter()),
            Some(view) if view.overlay.is_empty() => Entries::Own(view.base.iter()),
            Some(view) => Entries::Merged(view.iter()),
        }
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = ((u16, u16), &mut V)> + '_ {
        if self.view.is_some() {
            self.materialise();
        }
        self.own.iter_mut()
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> + '_ {
        self.iter().map(|(_, value)| value)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> + '_ {
        self.iter_mut().map(|(_, value)| value)
    }

    #[inline]
    pub(crate) fn note_unmergeable_write(&mut self) {
        if let Some(view) = &mut self.view {
            assert!(view.fork, "{SHARED_WRITE}");
            view.unmergeable = true;
        }
    }

    #[cold]
    #[inline(never)]
    fn materialise(&mut self) {
        let Some(mut view) = self.view.take() else {
            return;
        };
        if !view.fork {
            self.view = Some(view);
            panic!("{SHARED_WRITE}");
        }
        self.own = view.copy();
        view.overlay.clear();
        self.set_aside = Some(view);
    }
}

impl<V: Clone> CellMap<V> {

    pub(crate) fn share(&mut self) {
        assert!(
            self.owns_cells(),
            "share of a cell map that is shared or a fork"
        );
        self.view = Some(View {
            base: Arc::new(std::mem::take(&mut self.own)),
            fork: false,
            overlay: Vec::new(),
            unmergeable: false,
        });
    }

    pub(crate) fn unshare(&mut self) {
        assert!(
            self.view.as_ref().is_some_and(|view| !view.fork),
            "unshare of a cell map that is not shared"
        );
        let view = self.view.take().expect("checked above");
        self.own = Arc::try_unwrap(view.base).unwrap_or_else(|_| {
            panic!("unshare of a cell map with a fork still alive: drop every fork first")
        });
    }

    pub(crate) fn fork(&self) -> Self {
        let view = self
            .view
            .as_ref()
            .filter(|view| !view.fork)
            .expect("fork of a cell map that is not shared");
        Self {
            own: Cells::default(),
            view: Some(View {
                base: Arc::clone(&view.base),
                fork: true,
                overlay: Vec::new(),
                unmergeable: false,
            }),
            set_aside: None,
            mark: crate::util::synced::SyncMark::new(),
        }
    }

    pub(crate) fn take_fork_writes(&mut self) -> CellWrites<V> {
        let writes = match (&mut self.view, &self.set_aside) {
            (Some(view), _) if view.fork => CellWrites {
                cells: if view.unmergeable {
                    Vec::new()
                } else {
                    std::mem::take(&mut view.overlay)
                },
                structural: view.unmergeable,
            },
            (None, Some(_)) => CellWrites {
                cells: Vec::new(),
                structural: true,
            },
            _ => panic!("take_fork_writes of a cell map that is not a fork"),
        };
        self.reset_fork();
        writes
    }

    pub(crate) fn reset_fork(&mut self) {
        if let Some(view) = self.set_aside.take() {
            self.own = Cells::default();
            self.view = Some(view);
        }
        let view = self
            .view
            .as_mut()
            .filter(|view| view.fork)
            .expect("reset_fork of a cell map that is not a fork");
        view.overlay.clear();
        view.unmergeable = false;
    }

    pub(crate) fn commit_writes(&mut self, writes: CellWrites<V>, mut emptied: impl FnMut(V)) {
        assert!(
            self.owns_cells(),
            "commit_writes to a cell map that is shared or a fork"
        );
        debug_assert!(
            !writes.structural,
            "a structural turn's writes cannot be merged: run the turn again"
        );
        if writes.structural {
            return;
        }
        for (key, value) in writes.cells {
            let empties = value.is_none();
            if let Some(old) = self.own.replace(key, value)
                && empties
            {
                emptied(old);
            }
        }
    }

    pub(crate) fn begin_pass(&mut self) {
        assert!(
            self.owns_cells(),
            "begin_pass of a cell map that is shared or a fork"
        );
        let words = self.own.side * self.own.side / 64;
        let stamps = &mut self.own.stamps.0;
        stamps.clear();
        stamps.resize(words, 0);
    }

    pub(crate) fn written_this_pass(&self, key: (u16, u16)) -> bool {
        match &self.view {
            None if self.set_aside.is_none() => self.own.stamped(key),
            Some(view) if !view.fork => view.base.stamped(key),
            _ => false,
        }
    }
}

impl<V: Clone> Cells<V> {
    fn len(&self) -> usize {
        self.filled_count + self.outside.len()
    }

    fn strip_slots(&self) -> usize {
        self.side
    }

    fn slot_of(&self, (x, y): (u16, u16)) -> Option<usize> {
        let (x, y) = (usize::from(x), usize::from(y));
        (x < self.side && y < self.side).then_some(x * self.side + y)
    }

    fn side_shift(&self) -> u32 {
        self.side.trailing_zeros()
    }

    fn key_of(&self, slot: usize) -> (u16, u16) {
        (
            (slot >> self.side_shift()) as u16,
            (slot & (self.side - 1)) as u16,
        )
    }

    fn strip_and_offset(&self, slot: usize) -> (usize, usize) {
        let shift = self.side_shift();
        (slot >> shift, slot & ((1 << shift) - 1))
    }

    fn slot(&self, slot: usize) -> Option<&Option<V>> {
        let (strip, offset) = self.strip_and_offset(slot);
        let strip = self.strips.get(strip)?.as_deref()?;
        Some(&strip[offset])
    }

    fn grow(&mut self) {
        self.reshaped = true;
        self.changed_cells.clear();
        let stamped = std::mem::take(&mut self.stamps.0);
        let old_side = std::mem::replace(&mut self.side, SIDE);
        let old_strips = std::mem::take(&mut self.strips);
        self.filled = Vec::new();
        self.filled_count = 0;
        for (strip, slots) in old_strips.into_iter().enumerate() {
            for (offset, value) in slots
                .into_iter()
                .flat_map(|slots| slots.to_vec())
                .enumerate()
            {
                if let Some(value) = value {

                    let slot = strip * old_side + offset;
                    let key = ((slot / old_side) as u16, (slot % old_side) as u16);
                    self.get_or_insert_with(key, || value);
                }
            }
        }
        if !stamped.is_empty() {
            self.stamps.0 = vec![0; SIDE * SIDE / 64];
            for (word, &bits) in stamped.iter().enumerate() {
                for bit in SetBits(bits) {
                    let slot = word * 64 + bit;
                    self.stamps.set((slot / old_side) * SIDE + slot % old_side);
                }
            }
        }
    }

    fn get(&self, key: &(u16, u16)) -> Option<&V> {
        match self.slot_of(*key) {
            Some(slot) => self.slot(slot)?.as_ref(),
            None if is_dense(*key) => None,
            None => self.outside.get(key),
        }
    }

    fn get_mut(&mut self, key: &(u16, u16)) -> Option<&mut V> {
        match self.slot_of(*key) {
            Some(slot) => {
                let (strip, offset) = self.strip_and_offset(slot);
                let slots = self.strips.get_mut(strip)?.as_mut()?;
                let value = slots[offset].as_mut()?;
                note_slot(&mut self.changed_cells, self.side, slot);
                self.stamps.set(slot);
                Some(value)
            }
            None if is_dense(*key) => None,
            None => self.outside.get_mut(key),
        }
    }

    fn get_or_insert_with(&mut self, key: (u16, u16), make: impl FnOnce() -> V) -> &mut V {
        if !is_dense(key) {
            self.reshaped = true;
            return self.outside.entry(key).or_insert_with(make);
        }
        if self.slot_of(key).is_none() {
            self.grow();
        }
        let slot = self.slot_of(key).expect("grown side holds every dense key");
        let strip_slots = self.strip_slots();
        let (strip, offset) = self.strip_and_offset(slot);
        if self.strips.is_empty() {
            self.strips.resize_with(self.side, || None);
            self.filled = vec![0; self.side * self.side / 64];
            self.changed_cells.clear();
            self.reshaped = true;
        }
        note_slot(&mut self.changed_cells, self.side, slot);
        self.stamps.set(slot);
        let strip =
            self.strips[strip].get_or_insert_with(|| (0..strip_slots).map(|_| None).collect());
        let value = &mut strip[offset];
        let was_filled = value.is_some();
        let value = value.get_or_insert_with(make);
        if !was_filled {
            self.filled[slot / 64] |= 1 << (slot % 64);
            self.filled_count += 1;
        }
        value
    }

    fn remove(&mut self, key: &(u16, u16)) -> Option<V> {
        let Some(slot) = self.slot_of(*key) else {
            return if is_dense(*key) {
                None
            } else {
                self.reshaped = true;
                self.outside.remove(key)
            };
        };
        let (strip, offset) = self.strip_and_offset(slot);
        let slots = self.strips.get_mut(strip)?.as_mut()?;
        let value = slots[offset].take()?;
        note_slot(&mut self.changed_cells, self.side, slot);
        self.filled[slot / 64] &= !(1 << (slot % 64));
        self.filled_count -= 1;
        self.stamps.set(slot);
        Some(value)
    }

    fn replace(&mut self, key: (u16, u16), value: Option<V>) -> Option<V> {
        let old = self.remove(&key);
        if let Some(value) = value {
            self.get_or_insert_with(key, || value);
        }
        if let Some(slot) = self.slot_of(key) {
            self.stamps.set(slot);
        }
        old
    }

    fn stamped(&self, key: (u16, u16)) -> bool {
        !self.stamps.0.is_empty()
            && self
                .slot_of(key)
                .is_none_or(|slot| self.stamps.0[slot / 64] & (1 << (slot % 64)) != 0)
    }

    fn iter(&self) -> impl Iterator<Item = ((u16, u16), &V)> + '_ {
        let inside = self
            .filled
            .iter()
            .enumerate()
            .flat_map(|(word, &bits)| SetBits(bits).map(move |bit| word * 64 + bit))
            .map(|slot| {
                let value = self.slot(slot).and_then(Option::as_ref);
                (self.key_of(slot), value.expect("filled slot"))
            });
        merge_by_key(
            inside,
            self.outside.iter().map(|(&key, value)| (key, value)),
        )
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = ((u16, u16), &mut V)> + '_ {
        let (side, side_shift, strip_slots) = (self.side, self.side_shift(), self.strip_slots());
        self.reshaped = true;
        for (stamps, filled) in self.stamps.0.iter_mut().zip(&self.filled) {
            *stamps |= filled;
        }
        let inside = self
            .strips
            .iter_mut()
            .enumerate()
            .filter_map(|(strip, slots)| Some((strip, &mut **slots.as_mut()?)))
            .flat_map(move |(strip, slots)| {
                slots
                    .iter_mut()
                    .enumerate()
                    .filter_map(move |(offset, value)| {
                        let slot = strip * strip_slots + offset;
                        let key = ((slot >> side_shift) as u16, (slot & (side - 1)) as u16);
                        value.as_mut().map(|value| (key, value))
                    })
            });
        merge_by_key(
            inside,
            self.outside.iter_mut().map(|(&key, value)| (key, value)),
        )
    }
}

impl<V: Clone> View<V> {

    fn position(&self, key: (u16, u16)) -> Option<usize> {
        self.overlay.iter().position(|(written, _)| *written == key)
    }

    #[inline(never)]
    fn get(&self, key: &(u16, u16)) -> Option<&V> {
        match self.overlay.iter().find(|(written, _)| written == key) {
            Some((_, value)) => value.as_ref(),
            None => self.base.get(key),
        }
    }

    fn len(&self) -> usize {
        self.overlay
            .iter()
            .fold(self.base.len(), |len, (key, value)| {
                len + usize::from(value.is_some()) - usize::from(self.base.get(key).is_some())
            })
    }

    fn entry(&mut self, key: (u16, u16), create: bool) -> Option<&mut Option<V>> {
        assert!(self.fork, "{SHARED_WRITE}");
        let index = match self.position(key) {
            Some(index) => index,
            None => {
                let value = self.base.get(&key).cloned();
                if value.is_none() && !create {
                    return None;
                }
                self.overlay.push((key, value));
                self.overlay.len() - 1
            }
        };
        Some(&mut self.overlay[index].1)
    }

    #[inline(never)]
    fn get_mut(&mut self, key: (u16, u16)) -> Option<&mut V> {
        self.entry(key, false)?.as_mut()
    }

    #[inline(never)]
    fn get_or_insert_with(&mut self, key: (u16, u16), make: impl FnOnce() -> V) -> &mut V {
        self.entry(key, true)
            .expect("created on the first write")
            .get_or_insert_with(make)
    }

    #[inline(never)]
    fn remove(&mut self, key: (u16, u16)) -> Option<V> {
        self.entry(key, false)?.take()
    }

    fn copy(&self) -> Cells<V> {
        let mut cells = Cells::clone(&self.base);
        for (key, value) in &self.overlay {
            cells.replace(*key, value.clone());
        }
        cells
    }

    fn iter(&self) -> impl Iterator<Item = ((u16, u16), &V)> + '_ {
        let mut covered: Vec<(u16, u16)> = self.overlay.iter().map(|(key, _)| *key).collect();
        covered.sort_unstable();
        let mut written: Vec<_> = self
            .overlay
            .iter()
            .filter_map(|(key, value)| Some((*key, value.as_ref()?)))
            .collect();
        written.sort_unstable_by_key(|&(key, _)| key);
        let unwritten = self
            .base
            .iter()
            .filter(move |&(key, _)| covered.binary_search(&key).is_err());
        merge_by_key(unwritten, written.into_iter())
    }
}

struct SetBits(u64);

impl Iterator for SetBits {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        (self.0 != 0).then(|| {
            let bit = self.0.trailing_zeros() as usize;
            self.0 &= self.0 - 1;
            bit
        })
    }
}

impl<V: Clone + PartialEq> PartialEq for CellMap<V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl<V: Clone + Eq> Eq for CellMap<V> {}

impl<V: Clone + fmt::Debug> fmt::Debug for CellMap<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<V: Clone + Serialize> Serialize for CellMap<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {

        assert!(
            self.owns_cells(),
            "save of a shared or forked cell map: unshare it first, and save no fork"
        );
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (key, value) in self.iter() {
            map.serialize_entry(&key, value)?;
        }
        map.end()
    }
}

impl<'de, V: Clone + Deserialize<'de>> Deserialize<'de> for CellMap<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CellMapVisitor<V>(PhantomData<V>);

        impl<'de, V: Clone + Deserialize<'de>> Visitor<'de> for CellMapVisitor<V> {
            type Value = CellMap<V>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map from cell coordinates")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut map = CellMap::new();
                while let Some((key, value)) = access.next_entry::<(u16, u16), V>()? {
                    map.insert(key, value);
                }
                Ok(map)
            }
        }

        deserializer.deserialize_map(CellMapVisitor(PhantomData))
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::CellMap;
    use std::collections::BTreeMap;

    fn coordinate(n: u64) -> u16 {
        match n % 7 {
            0 => 0,
            1 => (super::SIDE - 1) as u16,
            2 => super::SIDE as u16,
            3 => u16::MAX,
            4 => (n / 7 % 16) as u16,
            5 => (super::RETAIL_SIDE as u16 - 12) + (n / 7 % 24) as u16,
            _ => (super::SIDE as u16 - 12) + (n / 7 % 24) as u16,
        }
    }

    #[test]
    fn behaves_like_a_sorted_map() {
        let mut cells: CellMap<u32> = CellMap::new();
        let mut sorted: BTreeMap<(u16, u16), u32> = BTreeMap::new();
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut removed = 0;
        for step in 0..20_000u32 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;

            let at = (
                coordinate((state >> 8) & 0xffff),
                coordinate((state >> 24) & 0xffff),
            );
            match state % 4 {
                0 => assert_eq!(cells.insert(at, step), sorted.insert(at, step)),
                1 => {
                    let gone = cells.remove(&at);
                    assert_eq!(gone, sorted.remove(&at));
                    removed += usize::from(gone.is_some());
                }
                2 => {
                    *cells.get_or_insert_with(at, || 7) += 1;
                    *sorted.entry(at).or_insert(7) += 1;
                }
                _ => {
                    if let Some(value) = cells.get_mut(&at) {
                        *value += 2;
                    }
                    if let Some(value) = sorted.get_mut(&at) {
                        *value += 2;
                    }
                }
            }
            assert_eq!(cells.get(&at), sorted.get(&at));
            assert_eq!(cells.len(), sorted.len());
        }
        assert!(removed > 1000, "only {removed} removals found an entry");
        assert!(
            cells
                .iter()
                .map(|(key, &value)| (key, value))
                .eq(sorted.clone())
        );
        for value in cells.values_mut() {
            *value ^= 1;
        }
        for value in sorted.values_mut() {
            *value ^= 1;
        }
        assert!(
            cells
                .iter_mut()
                .map(|(key, value)| (key, *value))
                .eq(sorted.clone())
        );
        assert_eq!(format!("{cells:?}"), format!("{sorted:?}"));

        for key in sorted.keys() {
            cells.remove(key);
        }
        assert!(cells == CellMap::new());
        assert_eq!(cells.len(), 0);
        assert_eq!(format!("{cells:?}"), "{}");
        assert_eq!(
            crate::util::save_codec::serialize(&cells).unwrap(),
            crate::util::save_codec::serialize(&BTreeMap::<(u16, u16), u32>::new()).unwrap()
        );
    }

    #[test]
    fn sync_brings_a_mirror_up_to_the_cells_written_since_its_last_copy() {
        let mut source: CellMap<u32> = CellMap::new();
        let mut mirror: CellMap<u32> = CellMap::new();
        assert!(source.get_mut(&(3, 4)).is_none());
        assert!(source.remove(&(3, 4)).is_none());
        assert!(source.own.changed_cells.is_empty());
        source.insert((3, 4), 1);
        source.sync_into(&mut mirror);
        assert_eq!(mirror.get(&(3, 4)), Some(&1));

        source.insert((3, 5), 2);
        source.insert((200, 6), 3);
        source.sync_into(&mut mirror);
        assert_eq!(mirror.get(&(3, 4)), Some(&1));
        assert_eq!(mirror.get(&(3, 5)), Some(&2));
        assert_eq!(mirror.get(&(200, 6)), Some(&3));

        source.remove(&(3, 5));
        source.sync_into(&mut mirror);
        assert_eq!(mirror.get(&(3, 4)), Some(&1));
        assert_eq!(mirror.get(&(3, 5)), None);
        assert_eq!(mirror.get(&(200, 6)), Some(&3));
    }

    #[test]
    fn retail_keys_keep_the_retail_side_until_an_extended_key_arrives() {
        let mut cells: CellMap<u32> = CellMap::new();
        cells.insert((511, 3), 1);
        cells.insert((2, 511), 2);
        cells.insert((u16::MAX, 0), 3);
        assert_eq!(cells.own.side, super::RETAIL_SIDE);

        cells.insert((600, 1), 4);
        assert_eq!(cells.own.side, super::SIDE);
        assert_eq!(
            cells
                .iter()
                .map(|(key, &value)| (key, value))
                .collect::<Vec<_>>(),
            [
                ((2, 511), 2),
                ((511, 3), 1),
                ((600, 1), 4),
                ((u16::MAX, 0), 3)
            ]
        );
    }

    #[test]
    fn saves_the_same_bytes_as_a_sorted_map() {
        let entries = [
            ((3, 4), 1u64),
            ((511, 0), 2),
            ((0, 600), 3),
            ((700, 2), 4),
            ((3, 3), 5),
        ];
        let cells: CellMap<u64> =
            entries
                .iter()
                .copied()
                .fold(CellMap::new(), |mut map, (k, v)| {
                    map.insert(k, v);
                    map
                });
        let sorted: BTreeMap<(u16, u16), u64> = entries.into_iter().collect();
        let bytes = crate::util::save_codec::serialize(&cells).unwrap();
        assert_eq!(bytes, crate::util::save_codec::serialize(&sorted).unwrap());
        let restored: CellMap<u64> = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored, cells);
    }
}
