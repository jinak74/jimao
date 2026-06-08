use crate::sim::intern::InternedId;
use crate::util::state_hasher::hash_records;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct ShroudKnowledge {
    counter: i32,
    gap_counter: i32,

    friendly_gap_counter: i32,
    open: bool,
    pending: bool,
    local_sources: u32,
    allied_sources: u32,
    transient_visible: bool,
}
impl Default for ShroudKnowledge {
    fn default() -> Self {
        Self {
            counter: 1,
            gap_counter: 0,
            friendly_gap_counter: 0,
            open: false,
            pending: false,
            local_sources: 0,
            allied_sources: 0,
            transient_visible: false,
        }
    }
}
impl ShroudKnowledge {

    pub(crate) fn counter(&self) -> i32 {
        self.counter
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn gap_counter(&self) -> i32 {
        self.gap_counter
    }

    pub(crate) fn friendly_gap_counter(&self) -> i32 {
        self.friendly_gap_counter
    }

    pub(super) fn count_friendly_gap(&mut self, active: bool) {
        self.friendly_gap_counter = if active {
            self.friendly_gap_counter.wrapping_add(1)
        } else {
            self.friendly_gap_counter.wrapping_sub(1)
        };
    }

    pub(crate) fn open(&self) -> bool {
        self.open
    }

    pub(crate) fn pending(&self) -> bool {
        self.pending
    }

    pub(crate) fn local_sources(&self) -> u32 {
        self.local_sources
    }

    pub(crate) fn allied_sources(&self) -> u32 {
        self.allied_sources
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn transient_visible(&self) -> bool {
        self.transient_visible
    }

    pub(super) fn published_flags(&self) -> u8 {
        use super::{
            FLAG_EFFECTIVE_GAP_SIGHT, FLAG_GAP_COVERED, FLAG_GAP_FOG, FLAG_HOSTILE_GAP_PRESENT,
            FLAG_PENDING_GAP_CONCEAL, FLAG_REVEALED, FLAG_SUSTAINED_SIGHT, FLAG_VISIBLE,
        };
        let mut flags = 0;
        if self.open {
            flags |= FLAG_REVEALED;
        }
        if self.local_sources > 0 {
            flags |= FLAG_SUSTAINED_SIGHT;
        }
        if self.allied_sources > 0 {
            flags |= FLAG_EFFECTIVE_GAP_SIGHT;
        }
        if self.open
            && (self.local_sources > 0 || self.allied_sources > 0 || self.transient_visible)
        {
            flags |= FLAG_VISIBLE;
        }
        if self.pending {
            flags |= FLAG_PENDING_GAP_CONCEAL;
        }
        if self.gap_counter > 0 {
            flags |= FLAG_HOSTILE_GAP_PRESENT;
            if !self.open {
                flags |= FLAG_GAP_COVERED;
            }
        }

        if self.friendly_gap_counter > 0 {
            flags |= FLAG_GAP_FOG;
        }
        flags
    }

    pub(super) fn count_source(&mut self, local: bool, add: bool) {
        let count = if local {
            &mut self.local_sources
        } else {
            &mut self.allied_sources
        };
        *count = if add {
            count.wrapping_add(1)
        } else {
            count
                .checked_sub(1)
                .expect("retained sight admission is balanced")
        };
    }

    pub(super) fn see_this_frame(&mut self) {
        self.transient_visible = true;
    }

    pub(super) fn end_frame_sight(&mut self) {
        self.transient_visible = false;
    }

    pub(super) fn project_reveal(&mut self, real_cell: bool) {
        self.transient_visible = real_cell;
    }

    pub(super) fn leave_reshrouded(&mut self) -> bool {
        self.leave();
        if self.counter < 0 {
            return false;
        }
        self.clear_mapped();
        true
    }

    pub(super) fn clear_mapped(&mut self) {
        self.open = false;
        self.transient_visible = false;
    }

    pub(super) fn store_bulk(&mut self, reset: bool) {
        self.counter = i32::from(reset);
        self.gap_counter = 0;
        self.open = !reset;
    }

    pub(super) fn mark_pending(&mut self) {
        self.pending = true;
    }

    pub(super) fn take_pending(&mut self) -> bool {
        std::mem::take(&mut self.pending)
    }

    pub(super) fn hide(&mut self) {
        self.open = false;
    }

    pub(super) fn conceal(&mut self) -> bool {
        if self.counter != 0 {
            return false;
        }
        self.counter = 1;
        self.open = false;
        true
    }

    pub(super) fn open_mapped(&mut self) {
        self.open = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn mark_visible_for_test(&mut self) {
        self.counter = 0;
        self.open = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn set_open_for_test(&mut self, value: bool) {
        self.open = value;
    }

    #[cfg(test)]
    pub(super) fn set_counter_for_test(&mut self, value: i32) {
        self.counter = value;
    }

    #[cfg(test)]
    pub(super) fn set_gap_counter_for_test(&mut self, value: i32) {
        self.gap_counter = value;
    }

    #[cfg(test)]
    pub(super) fn set_pending_for_test(&mut self, value: bool) {
        self.pending = value;
    }

    #[cfg(test)]
    pub(super) fn set_local_sources_for_test(&mut self, value: u32) {
        self.local_sources = value;
    }

    #[cfg(test)]
    pub(super) fn set_transient_visible_for_test(&mut self, value: bool) {
        self.transient_visible = value;
    }

    pub(super) fn hash_record(&self) -> [u8; 17] {
        let Self {
            counter,
            gap_counter,
            friendly_gap_counter: _,
            open,
            pending,
            local_sources,
            allied_sources,
            transient_visible,
        } = *self;
        let mut record = [0u8; 17];
        record[..4].copy_from_slice(&counter.to_le_bytes());
        record[4..8].copy_from_slice(&gap_counter.to_le_bytes());
        record[8..12].copy_from_slice(&local_sources.to_le_bytes());
        record[12..16].copy_from_slice(&allied_sources.to_le_bytes());
        record[16] = u8::from(open) | u8::from(pending) << 1 | u8::from(transient_visible) << 2;
        record
    }

    pub fn reveal(&mut self, ground_was_fully_open: bool) {
        if self.counter == 1 {
            self.counter = 0;
        }
        self.counter = self.counter.wrapping_sub(1);
        if self.counter <= 0 {

            if ground_was_fully_open {
                self.pending = false;
            }
            self.open = true;
        }
    }
    pub fn leave(&mut self) {
        let old = self.counter;
        if self.counter == -1 {
            self.counter = 0;
        }
        self.counter = self.counter.wrapping_add(1).min(self.gap_counter);
        if old <= 0 && self.counter > 0 {
            self.pending = true;
        }
    }
    pub fn fire_unshroud(&mut self) {
        self.open = true;
        if self.counter > 0 {
            self.pending = true;
        }
    }

    pub fn add_gap(&mut self) -> bool {
        if self.counter != 1 && self.counter >= 0 {
            self.counter = self.counter.wrapping_add(1);
        }
        self.gap_counter = self.gap_counter.wrapping_add(1);
        if self.counter > 0 {
            self.open = false;
            return true;
        }
        false
    }

    pub fn remove_gap(&mut self, spy_sat_active: bool) -> bool {
        self.gap_counter = self.gap_counter.wrapping_sub(1);
        if spy_sat_active && self.gap_counter <= 0 {
            self.counter = self.counter.wrapping_sub(1);
            if self.counter <= 0 {
                self.open = true;
                return true;
            }
        }
        false
    }
    pub fn sweep(&mut self) {
        if self.pending {
            self.open = false;
            self.pending = false;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SightAdmission {

    #[serde(default = "sight_latched_by_default")]
    pub latched: bool,
    pub owner: InternedId,
    pub origin: (u16, u16, i32),
    pub radius: i32,

    pub cells: Vec<(u16, u16)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct SightSource {
    pub(crate) latched: bool,
    pub(crate) owner: InternedId,
    pub(crate) origin: (u16, u16, i32),
    pub(crate) radius: i32,
}

impl From<&SightAdmission> for SightSource {
    fn from(admission: &SightAdmission) -> Self {
        Self {
            latched: true,
            owner: admission.owner,
            origin: admission.origin,
            radius: admission.radius,
        }
    }
}

fn sight_latched_by_default() -> bool {
    true
}

impl Hash for SightAdmission {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        let Self {
            latched,
            owner,
            origin,
            radius,
            cells,
        } = self;
        latched.hash(hasher);
        owner.hash(hasher);
        origin.hash(hasher);
        radius.hash(hasher);

        hash_records(cells, hasher, |&(rx, ry)| {
            let [x0, x1] = rx.to_le_bytes();
            let [y0, y1] = ry.to_le_bytes();
            [x0, x1, y0, y1]
        });
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SightFacts {
    range: i32,
}

impl SightFacts {

    pub(crate) const fn new(range: u16) -> Self {
        Self {
            range: range as i32,
        }
    }

    pub(crate) const fn range(self) -> i32 {
        self.range
    }

    pub(crate) const fn is_zero(self) -> bool {
        self.range == 0
    }

    pub(crate) fn stamp_type_sight(&mut self, sight: i32) {
        self.range = sight;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_vision_range_for_test(&mut self, range: u16) {
        self.range = i32::from(range);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SightRefreshTimers {
    initial: crate::sim::timer::CdTimer,
    by_viewer:
        crate::util::sparse::Sparse<std::collections::BTreeMap<InternedId, SightRefreshClient>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct SightRefreshClient {
    timer: crate::sim::timer::CdTimer,
    last_height: i32,
}
impl crate::util::sparse::SparseDefault
    for std::collections::BTreeMap<InternedId, SightRefreshClient>
{
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<
            std::collections::BTreeMap<InternedId, SightRefreshClient>,
        > = std::sync::LazyLock::new(std::collections::BTreeMap::new);
        &DEFAULT
    }
}
impl PartialEq for SightRefreshTimers {
    fn eq(&self, other: &Self) -> bool {
        self.initial == other.initial && *self.by_viewer == *other.by_viewer
    }
}
impl Eq for SightRefreshTimers {}
impl Hash for SightRefreshTimers {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.initial.hash(state);
        (*self.by_viewer).hash(state);
    }
}
impl SightRefreshTimers {
    pub(crate) fn at_construction(frame: u32) -> Self {
        Self {
            initial: crate::sim::timer::CdTimer::started(frame as i32, 0),
            by_viewer: Default::default(),
        }
    }
    pub(crate) fn timer(&self, viewer: InternedId) -> crate::sim::timer::CdTimer {
        self.by_viewer
            .get(&viewer)
            .map_or(self.initial, |state| state.timer)
    }
    pub(crate) fn last_height(&self, viewer: InternedId) -> i32 {

        self.by_viewer
            .get(&viewer)
            .map_or(0, |state| state.last_height)
    }
    fn client_mut(&mut self, viewer: InternedId) -> &mut SightRefreshClient {
        self.by_viewer.entry(viewer).or_insert(SightRefreshClient {
            timer: self.initial,
            last_height: 0,
        })
    }
    pub(crate) fn set_last_height(&mut self, viewer: InternedId, height: i32) {
        self.client_mut(viewer).last_height = height;
    }
    pub(crate) fn reload(&mut self, viewer: InternedId, frame: u32) {
        self.client_mut(viewer).timer = crate::sim::timer::CdTimer::started(frame as i32, 15);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn has_timer_for_test(&self, viewer: InternedId) -> bool {
        self.by_viewer.contains_key(&viewer)
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;

    #[test]
    fn sparse_viewer_clocks_avoid_default_storage_and_roundtrip() {
        let viewer = InternedId::from_index(7);
        let mut clocks = SightRefreshTimers::at_construction(33);
        assert!(!clocks.by_viewer.is_stored());
        assert_eq!(
            clocks.timer(viewer),
            crate::sim::timer::CdTimer::started(33, 0)
        );
        assert_eq!(
            crate::util::save_codec::serialize(&clocks.by_viewer).unwrap(),
            crate::util::save_codec::serialize(&std::collections::BTreeMap::<
                InternedId,
                SightRefreshClient,
            >::new())
            .unwrap()
        );

        clocks.set_last_height(viewer, 208);
        clocks.reload(viewer, 34);
        assert!(clocks.by_viewer.is_stored());
        let plain = (*clocks.by_viewer).clone();
        assert_eq!(
            crate::util::save_codec::serialize(&clocks.by_viewer).unwrap(),
            crate::util::save_codec::serialize(&plain).unwrap()
        );
        assert_eq!(
            crate::util::save_codec::layout::describe::<
                crate::util::sparse::Sparse<
                    std::collections::BTreeMap<InternedId, SightRefreshClient>,
                >,
            >()
            .unwrap(),
            crate::util::save_codec::layout::describe::<
                std::collections::BTreeMap<InternedId, SightRefreshClient>,
            >()
            .unwrap()
        );

        let bytes = crate::util::save_codec::serialize(&clocks).unwrap();
        let loaded: SightRefreshTimers = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(loaded, clocks);
        assert_eq!(
            loaded.timer(viewer),
            crate::sim::timer::CdTimer::started(34, 15)
        );
        assert_eq!(loaded.last_height(viewer), 208);
    }
}
