use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::sim::intern::InternedId;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WarheadAnimRuntime {
    remaining: BTreeMap<InternedId, i32>,
}

impl WarheadAnimRuntime {

    pub(crate) fn interval_allows(&mut self, warhead: InternedId, interval: i32) -> bool {

        if interval < 1 {
            self.remaining.remove(&warhead);
            return true;
        }
        interval_allows(self.remaining.entry(warhead).or_insert(0), interval)
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl Hasher) {
        if self.remaining.is_empty() {
            return;
        }
        b"phobos-warhead-anim-intervals-v1".hash(hasher);
        self.remaining.len().hash(hasher);
        for (warhead, remaining) in &self.remaining {
            warhead.hash(hasher);
            remaining.hash(hasher);
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TechnoWarheadAnimInterval {
    remaining: i32,
}

impl TechnoWarheadAnimInterval {

    pub(crate) fn interval_allows(&mut self, interval: i32) -> bool {
        interval_allows(&mut self.remaining, interval)
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl Hasher) {
        if self.remaining != 0 {
            b"phobos-warhead-anim-techno-interval-v1".hash(hasher);
            self.remaining.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn remaining(&self) -> i32 {
        self.remaining
    }
}

fn interval_allows(counter: &mut i32, interval: i32) -> bool {
    if interval < 1 {
        *counter = interval;
        true
    } else if *counter <= 0 {
        *counter = interval;
        true
    } else {
        *counter -= 1;
        false
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;

    #[test]
    fn interval_gate_resets_creates_and_decrements() {
        let mut counter = 0;
        assert!(interval_allows(&mut counter, 0));
        assert_eq!(counter, 0);
        assert!(interval_allows(&mut counter, 2));
        assert_eq!(counter, 2);
        assert!(!interval_allows(&mut counter, 2));
        assert_eq!(counter, 1);
        assert!(!interval_allows(&mut counter, 2));
        assert_eq!(counter, 0);
        assert!(interval_allows(&mut counter, 2));
        assert_eq!(counter, 2);
        assert!(interval_allows(&mut counter, -1));
        assert_eq!(counter, -1);
    }

    #[test]
    fn zero_interval_does_not_retain_a_counter() {
        let warhead = InternedId::from_index(0);
        let mut runtime = WarheadAnimRuntime::default();
        assert!(runtime.interval_allows(warhead, 0));
        assert!(runtime.remaining.is_empty());
        assert!(runtime.interval_allows(warhead, 2));
        assert_eq!(runtime.remaining.get(&warhead), Some(&2));
        assert!(!runtime.interval_allows(warhead, 2));
        assert!(runtime.interval_allows(warhead, 0));
        assert!(runtime.remaining.is_empty());
    }
}
