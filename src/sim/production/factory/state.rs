use super::{EnqueueOutcome, FactoryEdit, FactoryHolder, FactoryRegistry, ProductionCategory};
use crate::sim::intern::InternedId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductionState {

    primary_factories: BTreeSet<u64>,

    next_enqueue_order: u64,

    factories: FactoryRegistry,

}

impl ProductionState {

    pub fn next_enqueue_order(&self) -> u64 {
        self.next_enqueue_order
    }

    pub fn factories(&self) -> &FactoryRegistry {
        &self.factories
    }



    pub(in crate::sim::production) fn edit_factories(&mut self) -> FactoryEdit<'_> {
        self.factories.edit()
    }

    pub(crate) fn delete_factory(&mut self, holder: FactoryHolder) {
        self.edit_factories().remove_factory(holder);
    }

    pub(in crate::sim::production) fn enqueue(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        cost: i32,
        max_queued: i32,
        at_build_limit: bool,
        force: bool,
    ) -> EnqueueOutcome {
        let outcome = self.factories.enqueue(
            owner,
            category,
            type_id,
            self.next_enqueue_order,
            cost,
            max_queued,
            at_build_limit,
            force,
        );
        if outcome != EnqueueOutcome::AppendRefused {
            self.next_enqueue_order = self.next_enqueue_order.saturating_add(1);
        }
        outcome
    }

    pub(in crate::sim::production) fn create_building_factory(
        &mut self,
        building: u64,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        cost: i32,
    ) {
        let order = self.next_enqueue_order;
        self.next_enqueue_order = order.saturating_add(1);
        self.factories
            .create_building_factory(building, owner, category, type_id, order, cost);
    }

    pub(in crate::sim) fn factory_product_expired(&mut self, id: u64) -> bool {
        self.factories.pointer_expired(id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn factories_mut(&mut self) -> &mut FactoryRegistry {
        self.factories_mut_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_next_enqueue_order_for_test(&mut self, value: u64) {
        self.next_enqueue_order = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn factories_mut_for_test(&mut self) -> &mut FactoryRegistry {
        &mut self.factories
    }

    pub(in crate::sim::production) fn set_primary_factory(&mut self, id: u64) {
        self.primary_factories.insert(id);
    }

    pub(crate) fn clear_primary_factory(&mut self, id: u64) {
        self.primary_factories.remove(&id);
    }

    pub fn is_primary_factory(&self, id: u64) -> bool {
        self.primary_factories.contains(&id)
    }
    pub(crate) fn retain_primary_factory_links(&mut self, live: &BTreeSet<u64>) {
        self.primary_factories.retain(|id| live.contains(id));
    }

    pub(crate) fn hash_primary_factories(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        for id in &self.primary_factories {
            id.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_primary_factory_for_test(&mut self, id: u64) {
        self.set_primary_factory(id);
    }
}

impl Default for ProductionState {
    fn default() -> Self {
        Self {
            primary_factories: BTreeSet::new(),
            next_enqueue_order: 1,
            factories: FactoryRegistry::default(),
        }
    }
}
