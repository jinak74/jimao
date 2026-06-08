use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::production::production_spawn::is_weapons_factory;
use crate::sim::world::CallFollowUps;
use crate::sim::world::{FrameEffects, Simulation};

pub(crate) fn queue_navigation_list(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    id: u64,
    target: NavTargetRef,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let names_self = TargetKind::from(target) == TargetKind::Entity(id);
    let note = entity.note_names();
    entity.navigation.queue_nav_list(target, names_self, note);
    if entity.navigation.nav_com().is_some()
        || entity.mission.effective().known() != Some(MissionType::Guard)
    {
        return;
    }
    let factory_contact = entity
        .seldom
        .radio_contacts
        .slot(0)
        .is_some_and(|contact| is_weapons_factory(&*entities, interner, contact, rules));
    if !factory_contact {
        call_follow_ups.idle(id);
    }
}

impl Simulation {

    pub(crate) fn handle_navigation_list(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if entity.navigation.nav_com().is_some() {
            return;
        }
        let Some(&head) = entity.navigation.nav_list().first() else {
            return;
        };
        self.send_to_navigation_head(id, head, rules, effects);
    }

    pub(crate) fn area_guard_navigation_head(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let computer = self
            .houses
            .get(&entity.owner())
            .is_some_and(|house| !house.is_controlled_by_human(self.session.rule_policy()));
        if !computer || entity.navigation.nav_com().is_some() {
            return;
        }
        let Some(&head) = entity.navigation.nav_list().first() else {
            return;
        };
        if entity.archive_target() != Some(TargetKind::from(head)) {
            return;
        }
        self.send_to_navigation_head(id, head, rules, effects);
    }

    fn send_to_navigation_head(
        &mut self,
        id: u64,
        head: NavTargetRef,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if let Err(cause) = self.assign_destination_represented(id, Some(head), rules, effects) {
            log::debug!("Foot {id} navigation list head: {cause}");
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            let note = entity.note_names();
            entity.navigation.rotate_nav_list(head, note);
        }
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "nav_list_tests.rs"]
mod tests;
