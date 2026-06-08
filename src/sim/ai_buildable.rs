use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::{CountryIdx, RuleSet};

pub(crate) fn country_bit(index: CountryIdx) -> u32 {
    1u32.wrapping_shl(u32::from(index.0 & 31))
}

pub fn house_country_bit(rules: &RuleSet, country_name: &str) -> u32 {
    rules
        .country_index(country_name)
        .map_or(1 << 31, country_bit)
}

#[derive(Debug, Clone, Copy)]
pub struct CountryBuildMasks {
    owner: u32,
    actual: u32,
}

impl CountryBuildMasks {
    pub fn for_country(rules: &RuleSet, country: &str) -> Self {
        Self {
            owner: rules.country_owner_mask(country),
            actual: house_country_bit(rules, country),
        }
    }

    pub(crate) fn owner_bit(self) -> u32 {
        self.owner
    }
}

pub(crate) fn first_owner_compatible_harvester(
    rules: &RuleSet,
    country_bit: u32,
) -> Option<&ObjectType> {
    first_owner_compatible(
        rules,
        &rules.harvester_unit_types,
        ObjectCategory::Vehicle,
        country_bit,
    )
}

pub(crate) fn first_owner_compatible<'a>(
    rules: &'a RuleSet,
    type_ids: &[String],
    category: ObjectCategory,
    country_bit: u32,
) -> Option<&'a ObjectType> {
    type_ids.iter().find_map(|type_id| {
        let candidate = rules.object_in_category(category, type_id)?;
        owner_allows(candidate, country_bit, rules).then_some(candidate)
    })
}

pub(crate) fn owner_allows(candidate: &ObjectType, country_bit: u32, rules: &RuleSet) -> bool {
    !candidate.owner.is_empty() && candidate.owner_mask(rules) & country_bit != 0
}

pub fn candidate_allowed(
    candidate: &ObjectType,
    country: CountryBuildMasks,
    side_index: i32,
    super_weapons: bool,
    rules: &RuleSet,
) -> bool {
    if !owner_allows(candidate, country.owner, rules) {
        return false;
    }
    let required = candidate.required_houses_mask(rules);
    if required != u32::MAX && required & country.actual == 0 {
        return false;
    }

    let forbidden = candidate.forbidden_houses_mask(rules);
    if forbidden != u32::MAX && forbidden & country.actual != 0 {
        return false;
    }
    if !candidate.planned_for_side(side_index) {
        return false;
    }
    if super_weapons {
        return true;
    }
    let Some(primary) = candidate.super_weapon.as_deref() else {
        return true;
    };
    if rules.is_build_tech(&candidate.id) {
        return true;
    }
    rules
        .super_weapon(primary)
        .is_some_and(|super_weapon| !super_weapon.disableable_from_shell)
}

pub(crate) fn first_buildable_from_array<'a>(
    rules: &'a RuleSet,
    type_ids: &[String],
    country_name: &str,
    side_index: i32,
    super_weapons: bool,
) -> Option<&'a ObjectType> {

    rules.country_index(country_name)?;
    let country = CountryBuildMasks::for_country(rules, country_name);
    type_ids.iter().find_map(|type_id| {
        let candidate = rules.object_in_category(ObjectCategory::Building, type_id)?;
        candidate_allowed(candidate, country, side_index, super_weapons, rules).then_some(candidate)
    })
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_buildable_parent_tests.rs"]
mod parent_tests;
