use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;

pub(crate) fn live_threat_posed(
    candidate: &GameEntity,
    candidate_type: Option<&ObjectType>,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> i32 {
    let Some(candidate_type) = candidate_type else {
        return 0;
    };
    if candidate.category() == EntityCategory::Structure {
        let occupants = candidate.passenger_role().occupants().count();
        if occupants > 0 {
            return occupants.wrapping_mul(rules.general.threat_per_occupant);
        }
        if let Some(tank_id) = candidate.bunker.occupant() {

            return entities
                .get(tank_id)
                .and_then(|tank| interner.object_type(tank.type_ref(), rules))
                .map_or(0, |tank_type| tank_type.threat_posed);
        }
    }
    candidate_type.threat_posed
}
