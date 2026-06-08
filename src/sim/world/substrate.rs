use serde::{Deserialize, Serialize};
use std::hash::Hash;

use super::LogicVector;
use crate::sim::anim_class::AnimStore;
use crate::sim::cell_rect::CellReservationGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::occupancy::{
    AirSlotGrid, HiddenOccupationGrid, OccupancyGrid, RawCellOccupationGrid,
};
use crate::sim::particles::ParticleSystemStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::util::forked::Forked;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DeferredDeleteTicket {
    Object(u64),
    Overlay(u64),
    Tag(usize),
    Trigger(usize),
    DiskLaser(u64),
}

#[derive(Debug, Clone, Default)]
pub struct DeferredDeleteQueue {
    entries: Vec<Option<DeferredDeleteTicket>>,

    positions: std::collections::BTreeMap<DeferredDeleteTicket, Vec<usize>>,

    prefix_counts: Vec<usize>,
    live_count: usize,
}

impl DeferredDeleteQueue {
    pub(crate) fn queue_object(&mut self, id: u64) {
        self.append(DeferredDeleteTicket::Object(id));
    }
    pub(crate) fn queue_tag(&mut self, id: usize) {
        self.append(DeferredDeleteTicket::Tag(id));
    }
    pub(crate) fn queue_trigger(&mut self, id: usize) {
        self.append(DeferredDeleteTicket::Trigger(id));
    }
    pub(super) fn queue_disk_laser(&mut self, id: u64) {
        self.append(DeferredDeleteTicket::DiskLaser(id));
    }
    pub(crate) fn queue_overlay(&mut self, id: u64) -> Result<(), ()> {
        self.entries.try_reserve(1).map_err(|_| ())?;
        self.append(DeferredDeleteTicket::Overlay(id));
        Ok(())
    }
    pub fn contains_object(&self, id: &u64) -> bool {
        self.positions
            .contains_key(&DeferredDeleteTicket::Object(*id))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn contains_overlay(&self, id: u64) -> bool {
        self.positions
            .contains_key(&DeferredDeleteTicket::Overlay(id))
    }
    pub(crate) fn remove_object(&mut self, id: u64) {
        self.remove(DeferredDeleteTicket::Object(id));
    }
    pub(super) fn remove(&mut self, ticket: DeferredDeleteTicket) {
        if let Some(positions) = self.positions.remove(&ticket) {
            for position in positions {
                self.entries[position] = None;
                self.live_count -= 1;
                self.change_prefix(position, false);
            }
        }
    }
    pub(super) fn ticket(&self, index: usize) -> Option<DeferredDeleteTicket> {
        let position = self.storage_position(index)?;
        self.entries[position]
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn len(&self) -> usize {
        self.live_count
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn is_empty(&self) -> bool {
        self.live_count == 0
    }
    pub(crate) fn retained_tickets(&self) -> impl Iterator<Item = DeferredDeleteTicket> + '_ {
        self.entries.iter().flatten().copied()
    }
    pub fn object_tickets(&self) -> impl Iterator<Item = u64> + '_ {
        self.retained_tickets().filter_map(|ticket| match ticket {
            DeferredDeleteTicket::Object(id) => Some(id),
            _ => None,
        })
    }
    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        self.live_count.hash(hasher);
        for ticket in self.entries.iter().flatten() {

            match ticket {
                DeferredDeleteTicket::Object(id) => id.hash(hasher),
                _ => {
                    "AbstractDeferredTicket".hash(hasher);
                    ticket.hash(hasher);
                }
            }
        }
    }
    fn append(&mut self, ticket: DeferredDeleteTicket) {
        let position = self.entries.len();
        self.entries.push(Some(ticket));
        self.positions.entry(ticket).or_default().push(position);
        self.live_count += 1;
        if position + 1 >= self.prefix_counts.len() {
            self.rebuild_prefix();
        } else {
            self.change_prefix(position, true);
        }
    }
    fn change_prefix(&mut self, position: usize, add: bool) {
        let mut index = position + 1;
        while index < self.prefix_counts.len() {
            if add {
                self.prefix_counts[index] += 1;
            } else {
                self.prefix_counts[index] -= 1;
            }
            index += index.isolate_lowest_one();
        }
    }
    fn rebuild_prefix(&mut self) {
        let capacity = self.entries.len().max(8).next_power_of_two();
        self.prefix_counts = vec![0; capacity + 1];
        for (index, entry) in self.entries.iter().enumerate() {
            self.prefix_counts[index + 1] = usize::from(entry.is_some());
        }
        for index in 1..=capacity {
            let parent = index + index.isolate_lowest_one();
            if parent <= capacity {
                self.prefix_counts[parent] += self.prefix_counts[index];
            }
        }
    }
    fn storage_position(&self, logical_index: usize) -> Option<usize> {
        if logical_index >= self.live_count {
            return None;
        }
        let capacity = self.prefix_counts.len() - 1;
        let mut target = logical_index + 1;
        let mut position = 0;
        let mut step = capacity;
        while step != 0 {
            let next = position + step;
            if next <= capacity && self.prefix_counts[next] < target {
                target -= self.prefix_counts[next];
                position = next;
            }
            step /= 2;
        }
        Some(position)
    }

    pub(super) fn finish_drain(&mut self) {
        if self.entries.len() != self.live_count {
            self.entries.retain(Option::is_some);
            self.rebuild_indexes();
        }
    }
    fn rebuild_indexes(&mut self) {
        self.positions.clear();
        self.live_count = 0;
        for (position, ticket) in self.entries.iter().enumerate() {
            if let Some(ticket) = ticket {
                self.positions.entry(*ticket).or_default().push(position);
                self.live_count += 1;
            }
        }
        self.rebuild_prefix();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn tickets(&self) -> Vec<DeferredDeleteTicket> {
        self.entries.iter().flatten().copied().collect()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn assert_consistent_for_test(&self) {
        let mut rebuilt = Self {
            entries: self.entries.clone(),
            ..Self::default()
        };
        rebuilt.rebuild_indexes();
        assert_eq!(self.positions, rebuilt.positions);
        if self.prefix_counts.is_empty() {
            assert!(self.entries.is_empty());
        } else {
            assert_eq!(self.prefix_counts, rebuilt.prefix_counts);
        }
        assert_eq!(self.live_count, rebuilt.live_count);
        for (index, ticket) in self.retained_tickets().enumerate() {
            assert_eq!(self.ticket(index), Some(ticket));
        }
        assert_eq!(self.ticket(self.live_count), None);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn object_ids(&self) -> Vec<u64> {
        self.object_tickets().collect()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn overlay_count(&self) -> usize {
        self.entries
            .iter()
            .flatten()
            .filter(|ticket| matches!(ticket, DeferredDeleteTicket::Overlay(_)))
            .count()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn clear_for_test(&mut self) {
        *self = Self::default();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn remove_ticket_for_test(&mut self, ticket: DeferredDeleteTicket) {
        self.remove(ticket);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn swap_for_test(&mut self, a: usize, b: usize) {
        let a = self.storage_position(a).unwrap();
        let b = self.storage_position(b).unwrap();
        self.entries.swap(a, b);
        self.rebuild_indexes();
    }
}

impl PartialEq for DeferredDeleteQueue {
    fn eq(&self, other: &Self) -> bool {
        self.entries
            .iter()
            .flatten()
            .eq(other.entries.iter().flatten())
    }
}
impl Eq for DeferredDeleteQueue {}

impl Serialize for DeferredDeleteQueue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.live_count))?;
        for ticket in self.entries.iter().flatten() {
            seq.serialize_element(ticket)?;
        }
        seq.end()
    }
}
impl<'de> Deserialize<'de> for DeferredDeleteQueue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let tickets = Vec::<DeferredDeleteTicket>::deserialize(deserializer)?;
        let mut queue = Self {
            entries: tickets.into_iter().map(Some).collect(),
            ..Self::default()
        };
        queue.rebuild_indexes();
        Ok(queue)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EnterOrderCounter(u64);

impl EnterOrderCounter {

    pub(crate) const fn new() -> Self {
        Self(1)
    }

    pub(crate) fn next(&mut self) -> u64 {
        let order = self.0;
        self.0 = self.0.saturating_add(1);
        order
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn current(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StableIdCursor(u64);

impl StableIdCursor {

    pub(crate) const fn new() -> Self {
        Self(1)
    }

    pub(crate) const fn peek(self) -> u64 {
        self.0
    }

    pub(crate) fn allocate(&mut self, entities: &EntityStore) -> u64 {
        let id = self.0;

        #[cfg(any(test, feature = "test-support"))]
        let id = {
            let mut id = id;
            while entities.contains(id) {
                id += 1;
            }
            id
        };
        #[cfg(not(any(test, feature = "test-support")))]
        debug_assert!(!entities.contains(id), "stable id {id} is already live");
        self.0 = id.saturating_add(1);
        id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, next: u64) {
        self.0 = next;
    }
}

macro_rules! object_kinds {
    ($($(#[$doc:meta])* $kind:ident,)+) => {

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum ObjectKind {
            $($(#[$doc])* $kind,)+
        }

        impl ObjectKind {

            pub(crate) const ALL: [Self; [$(ObjectKind::$kind),+].len()] = [$(Self::$kind),+];
        }
    };
}

object_kinds! {
    Entity,
    Anim,
    VoxelAnim,
    Spotlight,
    ParticleSystem,
    Terrain,
    Projectile,
    Wave,
    Smudge,

    Particle,
}

impl ObjectKind {

    pub(crate) const fn joins_logic(self) -> bool {
        match self {
            Self::Smudge | Self::Particle => false,
            Self::Entity
            | Self::Anim
            | Self::VoxelAnim
            | Self::Spotlight
            | Self::ParticleSystem
            | Self::Terrain
            | Self::Projectile
            | Self::Wave => true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectSubstrate {

    pub(crate) next_stable_object_id: Forked<StableIdCursor>,

    pub(crate) next_air_tracker_order: Forked<EnterOrderCounter>,

    #[serde(default)]
    pub(crate) logic: Forked<LogicVector>,

    pub(crate) display: Forked<super::display_layers::DisplayLayers>,

    pub(crate) occupancy: Forked<OccupancyGrid>,

    #[serde(default)]
    pub(crate) raw_cell_occupation: Forked<RawCellOccupationGrid>,

    #[serde(default)]
    pub(crate) hidden_occupation: Forked<HiddenOccupationGrid>,

    #[serde(default)]
    pub(crate) air_slots: Forked<AirSlotGrid>,

    #[serde(default)]
    pub(crate) base_reservations: Forked<CellReservationGrid>,

    pub(in crate::sim) entities: Forked<EntityStore>,

    #[serde(skip)]
    pub(crate) capture_managers: Forked<crate::sim::capture_manager::CaptureManagerStore>,

    #[serde(skip)]
    pub(crate) spawn_managers: Forked<crate::sim::spawn_manager::SpawnManagerStore>,

    #[serde(skip)]
    pub(crate) slave_managers: Forked<crate::sim::slave_manager::SlaveManagerStore>,

    #[serde(skip)]
    pub(crate) cloaks: Forked<crate::sim::cloak_disguise::CloakStore>,

    #[serde(skip)]
    pub(crate) miners: Forked<crate::sim::miner::MinerStore>,

    #[serde(skip)]
    pub(crate) phobos_limbo_control: Forked<crate::sim::world::gated::PhobosLimboControl>,

    #[serde(default)]
    pub(crate) anims: Forked<AnimStore>,

    #[serde(skip)]
    pub(crate) discovery_follow_ups: Forked<crate::sim::world::DiscoveryFollowUps>,

    #[serde(skip)]
    pub(crate) call_follow_ups: Forked<crate::sim::world::CallFollowUps>,

    #[serde(default)]
    pub(crate) voxel_anims: Forked<VoxelAnimStore>,
    #[serde(default)]
    pub(crate) spotlights: Forked<super::spotlight::SpotlightStore>,

    #[serde(default)]
    pub(crate) particle_systems: Forked<ParticleSystemStore>,

    #[serde(default)]
    pub(crate) pending_delete: Forked<DeferredDeleteQueue>,

    #[serde(default)]
    ares_temporal_factory_refresh: Forked<Vec<u64>>,
}

impl ObjectSubstrate {

    pub(crate) fn ares_temporal_factory_refresh(&self) -> &[u64] {
        &self.ares_temporal_factory_refresh
    }

    pub(crate) fn queue_ares_temporal_factory_refresh(&mut self, id: u64) {
        self.ares_temporal_factory_refresh.push(id);
    }

    pub(crate) fn take_ares_temporal_factory_refresh(&mut self) -> Vec<u64> {
        std::mem::take(&mut *self.ares_temporal_factory_refresh)
    }
}

impl ObjectSubstrate {

    pub(crate) fn new() -> Self {
        Self {
            next_stable_object_id: Forked::new(StableIdCursor::new()),
            next_air_tracker_order: Forked::new(EnterOrderCounter::new()),
            logic: Forked::new(LogicVector::new()),
            display: Default::default(),
            occupancy: Forked::new(OccupancyGrid::new()),
            raw_cell_occupation: Forked::new(RawCellOccupationGrid::new()),
            hidden_occupation: Forked::new(HiddenOccupationGrid::new()),
            air_slots: Forked::new(AirSlotGrid::default()),
            base_reservations: Forked::new(CellReservationGrid::new()),
            entities: Forked::new(EntityStore::new()),
            capture_managers: Default::default(),
            spawn_managers: Default::default(),
            slave_managers: Default::default(),
            cloaks: Default::default(),
            miners: Default::default(),
            phobos_limbo_control: Default::default(),
            anims: Forked::new(AnimStore::default()),
            discovery_follow_ups: Default::default(),
            call_follow_ups: Default::default(),
            voxel_anims: Forked::new(VoxelAnimStore::default()),
            spotlights: Default::default(),
            particle_systems: Forked::new(ParticleSystemStore::default()),
            pending_delete: Forked::new(DeferredDeleteQueue::default()),
            ares_temporal_factory_refresh: Forked::new(Vec::new()),
        }
    }
}

impl ObjectSubstrate {

    pub fn allocate_stable_id(&mut self) -> u64 {
        self.next_stable_object_id.allocate(&self.entities)
    }

    pub(crate) fn validate_restored_counters_and_logic(
        &self,
        highest_id: u64,
        identities: &std::collections::BTreeMap<u64, &'static str>,
    ) -> Result<std::collections::BTreeSet<u64>, crate::sim::snapshot::SnapshotRestoreError> {
        use crate::sim::snapshot::SnapshotRestoreError;
        if self.next_stable_object_id.peek() <= highest_id {
            return Err(SnapshotRestoreError::ObjectIdCounterBehind {
                next_id: self.next_stable_object_id.peek(),
                highest_id,
            });
        }

        let mut seen_logic = std::collections::BTreeSet::new();
        for &object_id in self.display.ordered_ids() {
            if !identities.contains_key(&object_id) {
                return Err(SnapshotRestoreError::MissingDisplayIdentity { object_id });
            }
        }
        for &object_id in self.logic.as_slice() {
            if !seen_logic.insert(object_id) {
                return Err(SnapshotRestoreError::DuplicateLogicIdentity { object_id });
            }
            if !identities.contains_key(&object_id) {
                return Err(SnapshotRestoreError::MissingLogicIdentity { object_id });
            }
        }
        Ok(seen_logic)
    }

    pub(crate) fn fold_raw_cell_occupation(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(dummy) = self.raw_cell_occupation.dummy_for_hash() {
            b"raw-dummy-occupation-v1".hash(hasher);
            dummy.hash(hasher);
        }
        let entry_count = self.raw_cell_occupation.entry_count();
        if entry_count == 0 {
            return;
        }

        b"raw-cell-occupation-v2".hash(hasher);
        entry_count.hash(hasher);
        for (rx, ry, ground, deck, ground_owner, deck_owner) in self.raw_cell_occupation.entries() {
            0xC1u8.hash(hasher);
            rx.hash(hasher);
            ry.hash(hasher);
            0u8.hash(hasher);
            ground.hash(hasher);
            1u8.hash(hasher);
            deck.hash(hasher);
            ground_owner.hash(hasher);
            deck_owner.hash(hasher);
        }
    }

    pub(crate) fn fold_air_slots(&self, hasher: &mut impl std::hash::Hasher) {
        let entry_count = self.air_slots.entry_count();
        if entry_count == 0 {
            return;
        }

        b"cell-air-slots-v1".hash(hasher);
        entry_count.hash(hasher);
        for (rx, ry, owner) in self.air_slots.entries() {
            rx.hash(hasher);
            ry.hash(hasher);
            owner.hash(hasher);
        }
    }

    pub(crate) fn cell_hides_objects(&self, rx: u16, ry: u16) -> bool {
        let count = self.hidden_occupation.count(rx, ry);
        let building = self
            .occupancy
            .first_building_on_layer(
                rx,
                ry,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            )
            .is_some();
        count != 0 && !(building && count == 1)
    }

    pub(crate) fn fold_hidden_occupation(&self, hasher: &mut impl std::hash::Hasher) {
        let entry_count = self.hidden_occupation.entry_count();
        if entry_count == 0 {
            return;
        }

        b"hidden-cell-occupation-v1".hash(hasher);
        entry_count.hash(hasher);
        for (rx, ry, count) in self.hidden_occupation.entries() {
            rx.hash(hasher);
            ry.hash(hasher);
            count.hash(hasher);
        }
    }

    pub(crate) fn fold_base_reservations(&self, hasher: &mut impl std::hash::Hasher) {
        b"building-base-reservation-v1".hash(hasher);
        let entry_count = self.base_reservations.entries().len();
        entry_count.hash(hasher);
        for (rx, ry, mask) in self.base_reservations.entries() {
            rx.hash(hasher);
            ry.hash(hasher);
            (mask as u32).hash(hasher);
            if mask > u128::from(u32::MAX) {

                u16::MAX.hash(hasher);
                (mask >> u32::BITS).hash(hasher);
            }
        }
        let dummy = self.base_reservations.dummy_mask();
        (dummy as u32).hash(hasher);
        if dummy > u128::from(u32::MAX) {
            b"extended-reservation-dummy".hash(hasher);
            (dummy >> u32::BITS).hash(hasher);
        }
    }
}

impl Default for ObjectSubstrate {
    fn default() -> Self {
        Self::new()
    }
}

super::fork::fork_helpers! {
    ObjectSubstrate, "substrate.":
    next_stable_object_id,
    next_air_tracker_order,
    logic,
    display,
    occupancy,
    raw_cell_occupation,
    hidden_occupation,
    air_slots,
    base_reservations,
    entities,
    capture_managers,
    miners,
    spawn_managers,
    slave_managers,
    cloaks,
    phobos_limbo_control,
    anims,
    discovery_follow_ups,
    call_follow_ups,
    voxel_anims,
    spotlights,
    particle_systems,
    pending_delete,
    ares_temporal_factory_refresh,
}
