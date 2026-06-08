use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::set_building_stuff_enabled;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::world::CallFollowUps;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct BuildingOnline {
    online: bool,

    toggle_power_has_power: bool,
}

impl Default for BuildingOnline {
    fn default() -> Self {
        Self {
            online: true,
            toggle_power_has_power: true,
        }
    }
}

impl BuildingOnline {

    fn toggle(&mut self, online: bool, ares: bool) {
        self.online = online;
        if ares {
            self.toggle_power_has_power = online;
        }
    }

    fn temporal(&mut self, online: bool) {

        let online = online && self.toggle_power_has_power;
        self.online = online;
    }

    pub(crate) fn ares_toggled_off(&self) -> bool {
        !self.toggle_power_has_power
    }
}

impl GameEntity {

    pub fn building_online(&self) -> bool {
        self.building.building_online.online
    }

    pub fn ares_toggled_off(&self) -> bool {
        self.building.building_online.ares_toggled_off()
    }

    #[cfg(feature = "phobos")]
    pub fn is_power_plant_enhancer_active(&self) -> bool {
        self.is_active()
            && self.health.current() > 0
            && !self.lifecycle.in_limbo()
            && self.temporal.chain_head().is_none()
            && !self.is_warped_out()
            && !self.deactivated.is_offline()
            && self.emp_remaining() <= 0
            && self.building_online()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_online_for_test(&mut self, online: bool) {
        self.building.building_online.online = online;
    }
}

impl Simulation {

    pub(crate) fn go_building_offline(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if entity.category() != EntityCategory::Structure || !entity.building_online() {
            return false;
        }
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return false;
        };
        if object.power_drain() <= 0 && !object.powered {
            return false;
        }
        let owner = entity.owner();
        let factory = crate::sim::production::factory_category_for_building(object);
        self.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .building
            .building_online
            .toggle(false, rules.ares_form());
        Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, true);
        self.houses.request_house_tech_tree_recheck(owner);
        set_building_stuff_enabled(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.lifecycle_outputs,
            &mut self.lighting_sources,
            &self.houses,
            &self.resolved_terrain,
            &self.power_states,
            id,
            false,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);

        if house_is_human_player(&self.session, &self.houses, owner) {
            self.sound_events.emit(SimSoundEvent::HouseEva {
                event: "EVA_BuildingOffLine",
                owner,
            });
        }
        if let Some(category) = factory {
            crate::sim::production::update_factory_queue(self, rules, owner, category, effects);
        }
        true
    }

    pub(crate) fn go_building_online(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if entity.category() != EntityCategory::Structure
            || entity.building_online()
            || entity.emp_remaining() != 0
        {
            return false;
        }
        let owner = entity.owner();
        let factory = self
            .object_type(entity.type_ref(), rules)
            .and_then(crate::sim::production::factory_category_for_building);
        self.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .building
            .building_online
            .toggle(true, rules.ares_form());
        Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, true);
        self.houses.request_house_tech_tree_recheck(owner);
        set_building_stuff_enabled(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.lifecycle_outputs,
            &mut self.lighting_sources,
            &self.houses,
            &self.resolved_terrain,
            &self.power_states,
            id,
            true,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(category) = factory {
            crate::sim::production::update_factory_queue(self, rules, owner, category, effects);
        }
        if house_is_human_player(&self.session, &self.houses, owner) {
            self.sound_events.emit(SimSoundEvent::HouseEva {
                event: "EVA_BuildingOnLine",
                owner,
            });
        }
        true
    }

    pub(crate) fn ares_refresh_temporal_factories(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        for id in self.substrate.take_ares_temporal_factory_refresh() {
            ares_update_factory_queues(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
    }
}

pub(crate) fn ares_update_factory_queues(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.category() != EntityCategory::Structure {
        return;
    }
    let owner = entity.owner();
    if let Some(category) = interner
        .object_type(entity.type_ref(), rules)
        .and_then(crate::sim::production::factory_category_for_building)
    {
        call_follow_ups.push(crate::sim::world::CallFollowUp::FactoryQueues { owner, category });
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn set_building_online_for_temporal(&mut self, id: u64, online: bool, ares: bool) {
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        entity.building.building_online.temporal(online);
        let slots = *entity.building_art.anim_slots();
        if ares {
            self.queue_ares_temporal_factory_refresh(id);
        }
        for slot in slots.into_iter().flatten() {
            if let Some(anim) = self.anims.get_mut(slot) {
                anim.set_temporal_erase(!online);
            }
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod ares_tests {
    use crate::rules::ruleset::RuleSet;
    use crate::sim::world::{FrameEffects, Simulation};

    #[test]
    fn ares_temporal_release_restores_the_power_toggle() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=DRAIN\n[DRAIN]\nStrength=100\nPower=-10\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.interner.intern("A");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, false, 0, 10,
            ));
        let off = sim.spawn_object("DRAIN", "A", 10, 10, 0, &rules).unwrap();
        let on = sim.spawn_object("DRAIN", "A", 14, 10, 0, &rules).unwrap();
        assert!(sim.go_building_offline(off, &rules, &mut FrameEffects::default()));
        for id in [off, on] {
            sim.substrate
                .set_building_online_for_temporal(id, false, rules.ares_form());
            sim.substrate
                .set_building_online_for_temporal(id, true, rules.ares_form());
        }
        let online = |sim: &Simulation, id| sim.entities().get(id).unwrap().building_online();
        assert!(!online(&sim, off));
        assert!(online(&sim, on));
        assert!(sim.go_building_online(off, &rules, &mut FrameEffects::default()));
        sim.substrate
            .set_building_online_for_temporal(off, false, rules.ares_form());
        sim.substrate
            .set_building_online_for_temporal(off, true, rules.ares_form());
        assert!(online(&sim, off));
    }
}
