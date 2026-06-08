use super::substrate::ObjectKind;
use crate::util::lookup_hash::LookupMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LogicMembership {
    member: bool,
}

impl LogicMembership {

    pub const fn is_member(self) -> bool {
        self.member
    }

    pub(in crate::sim::world) fn mark(&mut self, member: bool) {
        self.member = member;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, member: bool) {
        self.member = member;
    }
}

#[derive(Debug, Default, Clone)]
pub struct LogicVector {
    order: Vec<u64>,

    slots: SlotIndex,

    #[cfg(any(test, feature = "test-support"))]
    fail_next_insert: bool,
}

#[derive(Debug, Default, Clone)]
struct SlotIndex {

    appended: Vec<u64>,

    first: LookupMap<u64, FirstSlot>,

    repeats: usize,

    next: u64,
}

#[derive(Debug, Clone, Copy)]
struct FirstSlot {

    number: u64,

    kind: Option<ObjectKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogicInsertError {
    Capacity,
    #[cfg(any(test, feature = "test-support"))]
    ForcedTestFailure,
}

impl LogicVector {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn try_push(&mut self, id: u64, kind: ObjectKind) -> Result<(), LogicInsertError> {
        #[cfg(any(test, feature = "test-support"))]
        if std::mem::take(&mut self.fail_next_insert) {
            return Err(LogicInsertError::ForcedTestFailure);
        }

        let capacity = |_| LogicInsertError::Capacity;
        self.order.try_reserve(1).map_err(capacity)?;
        self.slots.appended.try_reserve(1).map_err(capacity)?;
        self.slots.first.try_reserve(1).map_err(capacity)?;
        self.order.push(id);
        self.slots.append(id, Some(kind));
        Ok(())
    }

    pub(crate) fn remove_first(&mut self, id: u64) -> bool {
        let Some(first) = self.slots.first.remove(&id) else {
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled() || !self.order.contains(&id),
                "the Logic slot index misses {id}, which the order holds"
            );
            return false;
        };
        let index = self
            .slots
            .appended
            .binary_search(&first.number)
            .expect("an id's first slot is stored");
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self.order.iter().position(|&candidate| candidate == id) == Some(index),
            "the Logic slot index disagrees with the order for {id}"
        );
        self.order.remove(index);
        self.slots.appended.remove(index);
        if self.slots.repeats > 0
            && let Some(offset) = self.order[index..].iter().position(|&other| other == id)
        {
            self.slots.first.insert(
                id,
                FirstSlot {
                    number: self.slots.appended[index + offset],
                    kind: first.kind,
                },
            );
            self.slots.repeats -= 1;
        }
        true
    }

    fn from_order(order: Vec<u64>) -> Self {
        let mut slots = SlotIndex::default();
        for &id in &order {
            slots.append(id, None);
        }
        Self {
            order,
            slots,
            #[cfg(any(test, feature = "test-support"))]
            fail_next_insert: false,
        }
    }

    pub(crate) fn kind_of(&self, id: u64) -> Option<ObjectKind> {
        self.slots.first.get(&id).and_then(|first| first.kind)
    }

    pub(crate) fn note_kind(&mut self, id: u64, kind: ObjectKind) {
        if let Some(first) = self.slots.first.get_mut(&id) {
            first.kind = Some(kind);
        }
    }

    pub fn snapshot(&self) -> Vec<u64> {
        self.order.clone()
    }

    pub fn as_slice(&self) -> &[u64] {
        &self.order
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_order_for_test(&mut self, order: Vec<u64>) {
        let fail_next_insert = self.fail_next_insert;
        *self = Self::from_order(order);
        self.fail_next_insert = fail_next_insert;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn force_next_insert_failure_for_test(&mut self) {
        self.fail_next_insert = true;
    }
}

impl serde::Serialize for LogicVector {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.order.serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for LogicVector {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_order(Vec::<u64>::deserialize(deserializer)?))
    }
}

impl SlotIndex {

    fn append(&mut self, id: u64, kind: Option<ObjectKind>) {
        self.appended.push(self.next);
        match self.first.entry(id) {
            std::collections::hash_map::Entry::Vacant(first) => {
                first.insert(FirstSlot {
                    number: self.next,
                    kind,
                });
            }
            std::collections::hash_map::Entry::Occupied(_) => self.repeats += 1,
        }
        self.next += 1;
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;

    #[test]
    fn the_kind_follows_the_id_through_removal_and_load() {
        let mut v = LogicVector::new();
        v.try_push(1, ObjectKind::Projectile).unwrap();
        v.try_push(2, ObjectKind::Anim).unwrap();
        assert_eq!(v.kind_of(1), Some(ObjectKind::Projectile));
        assert!(v.remove_first(1));
        assert_eq!(v.kind_of(1), None);
        assert_eq!(v.kind_of(2), Some(ObjectKind::Anim));

        let mut loaded: LogicVector = serde_json::from_str("[7, 7]").unwrap();
        assert_eq!(loaded.kind_of(7), None);
        loaded.note_kind(7, ObjectKind::Wave);
        assert!(loaded.remove_first(7));
        assert_eq!(loaded.kind_of(7), Some(ObjectKind::Wave));
    }

    #[test]
    fn unregister_removes_only_first_matching_slot() {
        let mut v = LogicVector::new();
        v.set_order_for_test(vec![10, 20, 20, 30]);
        assert!(v.remove_first(20));
        assert_eq!(v.snapshot(), vec![10, 20, 30]);
    }

    #[test]
    fn remove_first_finds_the_first_slot_through_appends_removals_and_loads() {
        let mut v = LogicVector::new();
        for id in 1..=5 {
            v.try_push(id, ObjectKind::Entity).unwrap();
        }
        assert!(v.remove_first(3));
        v.try_push(3, ObjectKind::Entity).unwrap();
        assert!(v.remove_first(1));
        assert!(!v.remove_first(1));
        assert!(v.remove_first(4));
        assert_eq!(v.snapshot(), [2, 5, 3]);

        let mut loaded: LogicVector = serde_json::from_str("[7, 2, 7, 3, 7]").unwrap();
        assert!(loaded.remove_first(7));
        assert!(loaded.remove_first(3));
        assert!(loaded.remove_first(7));
        assert_eq!(loaded.snapshot(), [2, 7]);
        loaded.try_push(7, ObjectKind::Entity).unwrap();
        assert!(loaded.remove_first(7));
        assert_eq!(loaded.snapshot(), [2, 7]);
    }
}
