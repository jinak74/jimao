use super::EntityDamageEvent;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::ares_tiberium::ares_leaves_tiberium_remains;
use crate::sim::combat::destruction_effects::dropped_bomb_water_death_location;
use crate::sim::world::Simulation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DeathPlan {
    pub(super) explode: bool,
    pub(super) death_weapon: bool,
    pub(super) debris: bool,
    pub(super) survivors: bool,
    pub(super) crew: bool,
    pub(super) announce: bool,

    pub(super) tiberium_remains: bool,
    pub(super) inf_death: i32,
}

pub(super) fn death_plan(
    world: &Simulation,
    rules: &RuleSet,
    dead_id: u64,
    damage_events: &[EntityDamageEvent],
) -> Option<DeathPlan> {
    let entities = &world.substrate.entities;
    let interner = &world.interner;
    let entity = entities.get(dead_id)?;
    let object = interner.object_type(entity.type_ref(), rules);

    let low_water_bomb = dropped_bomb_water_death_location(
        entities,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        dead_id,
    )
    .is_some();
    let explode = !low_water_bomb
        && object.is_some_and(|object| {
            let numbered_weapon = super::combat_weapon::get_weapon(
                entity,
                object,
                super::combat_weapon::attacker_facts(entity, object).current_weapon_number,
                entities,
                rules,
                interner,
            );
            super::death_arm_explodes(object, entity.veterancy.rank(), numbered_weapon)
        });
    let killing = damage_events
        .iter()
        .rfind(|event| event.target_id == dead_id);
    let warhead = killing.and_then(|event| interner.warhead_type(event.warhead_ref, rules));

    let suppressed = rules.ares()
        && warhead
            .and_then(WarheadType::ares_combat)
            .zip(object)
            .is_some_and(|(combat, object)| {
                combat.suppresses_death_weapon(object.category, &object.id)
            });

    let unit_lost_suppressed = rules.ares_form()
        && warhead
            .and_then(WarheadType::ares_combat)
            .is_some_and(|combat| combat.unit_lost_suppress());
    let flags = killing.map(|event| event.receiver_flags);
    Some(DeathPlan {
        explode,
        death_weapon: !suppressed,
        debris: !low_water_bomb,
        survivors: !flags.is_some_and(|flags| flags.ignore_defenses),
        crew: !flags.is_some_and(|flags| flags.arg6),
        announce: !unit_lost_suppressed,

        tiberium_remains: rules.ares()
            && ares_leaves_tiberium_remains(entities, interner, dead_id, rules),
        inf_death: warhead.map_or(WarheadType::DEFAULT_INF_DEATH, |warhead| warhead.inf_death),
    })
}
