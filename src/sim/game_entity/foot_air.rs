use super::GameEntity;
use crate::map::entities::EntityCategory;
use crate::sim::occupancy::air_spatial_bucket_index;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;

const NATIVE_NULL_CELL: (i16, i16) = (0, 0);

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct FootAirState {
    air_spatial_bucket: Option<u16>,
    air_spatial_enter_order: u64,
    air_tracker_cell: (i16, i16),
    air_slot_cell: (i16, i16),
}

impl FootAirState {
    pub(super) fn new(stable_id: u64) -> Self {
        Self {
            air_spatial_enter_order: stable_id,
            ..Self::default()
        }
    }
}

impl GameEntity {

    pub fn air_tracker_cell(&self) -> (i16, i16) {
        self.foot_air.air_tracker_cell
    }

    pub fn air_slot_cell(&self) -> (i16, i16) {
        self.foot_air.air_slot_cell
    }

    pub fn air_spatial_bucket(&self) -> Option<u16> {
        self.foot_air.air_spatial_bucket
    }

    pub fn air_spatial_enter_order(&self) -> u64 {
        self.foot_air.air_spatial_enter_order
    }

    pub(crate) fn set_air_membership_from_store(
        &mut self,
        bucket: Option<u16>,
        enter_order: u64,
        _: crate::sim::entity_store::AirMembershipAuthority,
    ) {
        self.foot_air.air_spatial_bucket = bucket;
        self.foot_air.air_spatial_enter_order = enter_order;
    }

    fn retain_air_tracker_cell(&mut self, cell: (i16, i16)) {
        self.foot_air.air_tracker_cell = cell;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_air_spatial_membership_for_test(
        mut self,
        bucket: Option<u16>,
        enter_order: u64,
    ) -> Self {
        self.foot_air.air_spatial_bucket = bucket;
        self.foot_air.air_spatial_enter_order = enter_order;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_air_tracker_cell_for_test(mut self, cell: (i16, i16)) -> Self {
        self.foot_air.air_tracker_cell = cell;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_air_slot_cell_for_test(mut self, cell: (i16, i16)) -> Self {
        self.foot_air.air_slot_cell = cell;
        self
    }
}

impl Simulation {

    pub(crate) fn aircraft_tracker_add(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: u64,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        if entity.foot_air.air_spatial_bucket.is_some() {
            return;
        }
        let cell = (entity.position.rx() as i16, entity.position.ry() as i16);
        let bucket = air_spatial_bucket_index(
            entity.position.rx(),
            entity.position.ry(),
            session.map_width(),
            session.map_height(),
        );
        let order = substrate.next_air_tracker_order.next();
        let entities = &mut substrate.entities;
        entities.get_mut(id).unwrap().retain_air_tracker_cell(cell);
        entities.set_air_membership(id, Some(bucket), order);
    }

    pub(crate) fn aircraft_tracker_update_cell(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: u64,
        new_cell: (i16, i16),
    ) {
        let Some(entity) = substrate.entities.get_mut(id) else {
            return;
        };
        entity.retain_air_tracker_cell(new_cell);
        let bucket = air_spatial_bucket_index(
            new_cell.0 as u16,
            new_cell.1 as u16,
            session.map_width(),
            session.map_height(),
        );
        if entity.foot_air.air_spatial_bucket == Some(bucket) {
            return;
        }
        let order = substrate.next_air_tracker_order.next();
        substrate
            .entities
            .set_air_membership(id, Some(bucket), order);
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn aircraft_tracker_remove(&mut self, id: u64) {
        let entities = &mut self.entities;
        if let Some(entity) = entities.get_mut(id) {
            entity.retain_air_tracker_cell(NATIVE_NULL_CELL);
            entities.set_air_membership(id, None, 0);
        }
    }

    pub(crate) fn set_cell_air_slot(&mut self, cell: (i16, i16), owner: Option<u64>) -> bool {
        let held = self.air_slots.holder(cell.0 as u16, cell.1 as u16);
        if let Some(owner) = owner {
            if held.is_some_and(|held| held != owner) {
                return false;
            }
            self.air_slots.set_holder(cell, Some(owner));
            self.notify_foot_air_slot(owner, cell);
        } else {
            if let Some(held) = held {
                self.notify_foot_air_slot(held, NATIVE_NULL_CELL);
            }
            self.air_slots.set_holder(cell, None);
        }
        true
    }

    fn notify_foot_air_slot(&mut self, id: u64, new_cell: (i16, i16)) {
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.category == EntityCategory::Structure {
            return;
        }
        let old_cell = entity.foot_air.air_slot_cell;
        if old_cell != NATIVE_NULL_CELL
            && new_cell != NATIVE_NULL_CELL
            && self.air_slots.holder(old_cell.0 as u16, old_cell.1 as u16) == Some(id)
        {
            self.air_slots.set_holder(old_cell, None);
        }
        self.entities.get_mut(id).unwrap().foot_air.air_slot_cell = new_cell;
    }

    pub(crate) fn clear_foot_air_slot_at_destruction(&mut self, id: u64) {
        let Some(entity) = self.entities.get(id) else {
            return;
        };
        if entity.category == EntityCategory::Structure {
            return;
        }
        let cell = entity.foot_air.air_slot_cell;
        if cell != NATIVE_NULL_CELL
            && self.air_slots.holder(cell.0 as u16, cell.1 as u16) == Some(id)
        {
            self.air_slots.set_holder(cell, None);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    fn native_control_world() -> Simulation {
        let mut sim = Simulation::new();

        sim.session.set_map_width_for_test(40);
        sim.session.set_map_height_for_test(40);
        for (id, rx) in [(1, 10), (2, 12)] {
            sim.substrate.entities.insert(GameEntity::test_default(
                id,
                "SHAD",
                "Americans",
                rx,
                10,
            ));
            sim.add_entity_occupancy(id);
        }
        *sim.interner = crate::sim::intern::test_interner();

        Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 2);
        assert!(sim.substrate.set_cell_air_slot((12, 10), Some(2)));
        sim
    }

    #[test]
    fn native_tracker_crossings_preserve_or_append_vector_order() {
        let mut sim = native_control_world();
        Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 1);
        let actor_order = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .air_spatial_enter_order();
        let foreign_order = sim
            .substrate
            .entities
            .get(2)
            .unwrap()
            .air_spatial_enter_order();
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_spatial_bucket(),
            Some(105)
        );
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().air_spatial_bucket(),
            Some(106)
        );

        Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, 1, (11, 10));
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_tracker_cell(), (11, 10));
        assert_eq!(actor.air_spatial_enter_order(), actor_order);
        Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, 1, (12, 10));
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_spatial_bucket(), Some(106));
        assert!(actor.air_spatial_enter_order() > foreign_order);
        let crossed_order = actor.air_spatial_enter_order();
        for cell in [(13, 10), (13, 11)] {
            Simulation::aircraft_tracker_update_cell(&sim.session, &mut sim.substrate, 1, cell);
            let actor = sim.substrate.entities.get(1).unwrap();
            assert_eq!(actor.air_tracker_cell(), cell);
            assert_eq!(actor.air_spatial_enter_order(), crossed_order);
        }
        sim.substrate.aircraft_tracker_remove(1);
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_tracker_cell(), NATIVE_NULL_CELL);
        assert_eq!(actor.air_spatial_bucket(), None);
        assert_eq!(actor.air_spatial_enter_order(), 0);
        let foreign = sim.substrate.entities.get(2).unwrap();
        assert_eq!(foreign.air_spatial_bucket(), Some(106));
        assert_eq!(foreign.air_spatial_enter_order(), foreign_order);
    }

    #[test]
    fn native_slot_claim_refusal_replacement_same_owner_and_release() {
        let mut sim = native_control_world();
        Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 1);
        assert!(!sim.substrate.set_cell_air_slot((12, 10), Some(1)));
        assert_eq!(sim.substrate.air_slots.holder(12, 10), Some(2));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            NATIVE_NULL_CELL
        );
        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(1)));
        assert!(sim.substrate.set_cell_air_slot((11, 10), Some(1)));
        assert_eq!(sim.substrate.air_slots.holder(10, 10), None);
        assert_eq!(sim.substrate.air_slots.holder(11, 10), Some(1));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            (11, 10)
        );
        assert!(sim.substrate.set_cell_air_slot((11, 10), Some(1)));
        assert_eq!(sim.substrate.air_slots.holder(11, 10), None);
        assert!(sim.substrate.set_cell_air_slot((11, 10), None));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            (11, 10)
        );
        assert!(sim.substrate.set_cell_air_slot((12, 10), None));
        assert!(sim.substrate.set_cell_air_slot((12, 10), Some(1)));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            (12, 10)
        );
        assert!(sim.substrate.set_cell_air_slot((12, 10), None));
        assert_eq!(sim.substrate.air_slots.holder(12, 10), None);
        let actor = sim.substrate.entities.get(1).unwrap();
        assert_eq!(actor.air_slot_cell(), NATIVE_NULL_CELL);
        assert_eq!(actor.air_tracker_cell(), (10, 10));
        assert_eq!(actor.air_spatial_bucket(), Some(105));
    }

    #[test]
    fn destructor_cached_cell_preserves_a_foreign_holder_and_stale_cache() {
        let mut sim = native_control_world();
        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(1)));

        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(1)));
        assert!(sim.substrate.set_cell_air_slot((10, 10), Some(2)));
        sim.uninit(1);
        let foreign_before = sim.substrate.entities.get(2).unwrap().air_slot_cell();
        sim.substrate.clear_foot_air_slot_at_destruction(1);
        assert_eq!(sim.substrate.air_slots.holder(10, 10), Some(2));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().air_slot_cell(),
            (10, 10)
        );
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().air_slot_cell(),
            foreign_before
        );
    }
}
