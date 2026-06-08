use std::collections::BTreeMap;

use crate::rules::object_type::ObjectType;
use crate::sim::world::ObjectSubstrate;

use super::{Miner, MinerConfig, miner_kind_for_object};

#[derive(Debug, Clone, Default)]
pub(crate) struct MinerStore {
    records: BTreeMap<u64, Miner>,
}

impl crate::sim::world::Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn update_miner_for_test<T>(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut Miner) -> T,
    ) -> Option<T> {
        self.substrate.update_miner(id, update)
    }
}

impl ObjectSubstrate {

    pub(crate) fn miner(&self, id: u64) -> Option<&Miner> {
        self.miners
            .records
            .get(&id)
            .or_else(|| self.entities.get(id)?.miner())
    }

    pub(crate) fn has_miner(&self, id: u64) -> bool {
        self.miners.records.contains_key(&id)
            || self.entities.get(id).is_some_and(|e| e.miner().is_some())
    }

    pub(crate) fn update_miner<T>(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut Miner) -> T,
    ) -> Option<T> {
        if !self.miners.records.contains_key(&id) {
            self.import_miner_cache(id);
        }
        let result = update(self.miners.records.get_mut(&id)?);
        self.mirror_miner_cache(id);
        Some(result)
    }

    pub(crate) fn install_miner_record(&mut self, id: u64, miner: Miner) {
        if self.entities.get(id).is_none() {
            return;
        }
        self.miners.records.insert(id, miner);
        self.mirror_miner_cache(id);
    }

    pub(crate) fn change_miner_type(&mut self, id: u64, object: &ObjectType) {
        if !self.miners.records.contains_key(&id) {
            self.import_miner_cache(id);
        }
        let kind = miner_kind_for_object(object);
        if !self.miners.records.contains_key(&id) {
            let Some(kind) = kind else { return };
            let miner = Miner::new(kind, &MinerConfig::default(), object.storage.max(0) as u16);
            self.install_miner_record(id, miner);
            return;
        }
        let Some(miner) = self.miners.records.get_mut(&id) else {
            return;
        };
        miner.rebind_type(kind, object);
        self.mirror_miner_cache(id);
    }

    fn mirror_miner_cache(&mut self, id: u64) {
        let Some(miner) = self.miners.records.get(&id) else {
            return;
        };
        if self.entities.get(id).and_then(|entity| entity.miner()) == Some(miner) {
            return;
        }
        if let Some(entity) = self.entities.get_mut(id) {
            if let Some(cached) = entity.miner_mut() {
                cached.clone_from(miner);
            } else {
                entity.install_miner(Box::new(miner.clone()));
            }
        }
    }

    pub(crate) fn import_miner_cache(&mut self, id: u64) {
        if let Some(miner) = self
            .entities
            .get(id)
            .and_then(|entity| entity.miner())
            .cloned()
        {
            self.miners.records.insert(id, miner);
        }
    }

    pub(crate) fn rebuild_miners(&mut self) {
        self.miners.records = self
            .entities
            .iter_sorted()
            .filter_map(|(id, entity)| entity.miner().cloned().map(|miner| (id, miner)))
            .collect();
        #[cfg(debug_assertions)]
        self.debug_assert_miners();
    }

    pub(crate) fn remove_miner(&mut self, id: u64) {
        self.miners.records.remove(&id);
        if let Some(entity) = self.entities.get_mut(id) {
            entity.clear_miner();
        }
    }

    #[cfg(debug_assertions)]
    fn debug_assert_miners(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.miner(),
                self.miners.records.get(&id),
                "miner cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.miners.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.miner().is_some())
                .count(),
            "miner table contains a missing entity"
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn miner_record_count_for_test(&self) -> usize {
        self.miners.records.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn assert_miners_consistent_for_test(&self) {
        assert_eq!(
            self.miners.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.miner().is_some())
                .count(),
            "miner table contains a missing entity"
        );
        for (id, entity) in self.entities.iter_sorted() {
            assert_eq!(
                entity.miner(),
                self.miners.records.get(&id),
                "miner cache differs from its authoritative record for {id}"
            );
        }
    }
}
