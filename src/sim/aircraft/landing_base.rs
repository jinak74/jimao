use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};

pub(crate) fn landing_base(
    entity: &GameEntity,
    entities: &EntityStore,
    rules_context: Option<(&RuleSet, &StringInterner)>,
) -> i32 {
    if entity.category() != EntityCategory::Aircraft {
        return 0;
    }
    let Some((rules, interner)) = rules_context else {
        return 0;
    };
    if !interner
        .object_type_in_category(entity.type_ref(), entity.category().into(), rules)
        .is_some_and(|object| object.carryall)
    {
        return 0;
    }
    let loaded = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| cargo.count() != 0);
    if !loaded && entity.mission.effective() == MissionId::from_known(MissionType::Enter) {

        let docking_at_ground = entity
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|id| entities.get(id))
            .filter(|contact| contact.category() == EntityCategory::Structure)
            .and_then(|contact| {
                interner.object_type_in_category(
                    contact.type_ref(),
                    contact.category().into(),
                    rules,
                )
            })
            .is_some_and(|object| object.unit_repair || object.helipad);
        if docking_at_ground {
            return 0;
        }
    }

    if loaded || !entity.seldom.radio_contacts.is_empty() {
        100
    } else {
        0
    }
}

pub(crate) fn landing_direction(
    entity: &GameEntity,
    entities: &EntityStore,
    frame: u32,
    pose_dir: i32,
) -> i32 {
    let dir8 = |facing: u16| i32::from(crate::util::direction_tables::dir_from_facing16(facing));
    if !entity.seldom.radio_contacts.is_empty()
        && let Some(contact) = entity
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|id| entities.get(id))
    {
        return dir8(contact.body_facing.current(frame));
    }
    if entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| cargo.count() != 0)
    {
        return entity
            .barrel_facing
            .as_ref()
            .map_or(0, |facing| dir8(facing.current(frame)));
    }
    pose_dir
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

}
