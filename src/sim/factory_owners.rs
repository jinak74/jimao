use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::{CountryIdx, RuleSet};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
#[cfg(all(test, tests_sim_c_g))]
use crate::sim::world::Simulation;

pub(crate) fn parent_or_self_country(rules: &RuleSet, country: &str) -> Option<CountryIdx> {
    rules
        .country_parent_name(country)
        .and_then(|parent| rules.ares_find_country(parent))
        .or_else(|| rules.country_index(country))
}

pub(crate) fn validate_factory_country_references(
    entities: &EntityStore,
    houses: &Houses,
    rules: &RuleSet,
) -> Result<(), &'static str> {
    for entity in entities.values() {
        if entity
            .original_factory_country()
            .is_some_and(|country| rules.country_name(country).is_none())
        {
            return Err("Techno original Country is absent from Rules");
        }
    }
    for house in houses.values() {
        if house
            .permanent_factory_plans()
            .iter()
            .any(|&country| rules.country_name(country).is_none())
        {
            return Err("House permanent plan Country is absent from Rules");
        }
    }
    Ok(())
}

pub(crate) fn transfer_factory_country(entities: &mut EntityStore, source: u64, target: u64) {
    let Some(country) = entities
        .get(source)
        .map(|entity| entity.original_factory_country())
    else {
        return;
    };
    if let Some(target) = entities.get_mut(target) {
        target.initialize_factory_country(country);
    }
}

pub(crate) fn grant_factory_plans(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    id: u64,
    rules: &RuleSet,
) {
    let Some(building) = entities.get(id) else {
        return;
    };
    if building.category() != EntityCategory::Structure {
        return;
    }
    let Some(country) = building.original_factory_country() else {
        return;
    };
    let grants = std::iter::once(building.type_ref())
        .chain(
            building
                .building_upgrades()
                .types()
                .iter()
                .flatten()
                .copied(),
        )
        .any(|type_id| {
            interner
                .object_type(type_id, rules)
                .is_some_and(ObjectType::factory_owners_permanent)
        });
    if grants && let Some(house) = houses.get_mut(&building.owner()) {
        house.acquire_factory_plan(country);
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "factory_owners_tests.rs"]
mod tests;

pub(crate) fn qualifies(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    target: &ObjectType,
) -> bool {
    let allowed = target.factory_owners();
    let forbidden = target.forbidden_factory_owners();
    if allowed.is_empty() && forbidden.is_empty() {
        return true;
    }

    let accepts = |country: Option<CountryIdx>| {
        (allowed.is_empty() || country.is_some_and(|country| allowed.contains(&country)))
            && !country.is_some_and(|country| forbidden.contains(&country))
    };
    if house
        .permanent_factory_plans()
        .iter()
        .copied()
        .map(Some)
        .any(accepts)
    {
        return true;
    }

    house.base_projection().buildings().iter().any(|&id| {
        entities.get(id).is_some_and(|building| {
            accepts(building.original_factory_country())
                && interner
                    .object_type(building.type_ref(), rules)
                    .is_some_and(|ty| {
                        ty.factory_has_all_plans()
                            || ty.factory_type() == Some(FactoryType::for_category(target.category))
                    })
        })
    })
}
