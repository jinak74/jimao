use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::snapshot::SnapshotRestoreError;

use super::Simulation;
use crate::sim::houses::Houses;

const CATEGORIES: [ObjectCategory; 4] = [
    ObjectCategory::Infantry,
    ObjectCategory::Vehicle,
    ObjectCategory::Aircraft,
    ObjectCategory::Building,
];

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct TypeTechLevels {
    changed: [BTreeMap<String, i32>; 4],
}

impl TypeTechLevels {
    fn category_index(category: ObjectCategory) -> usize {
        match category {
            ObjectCategory::Infantry => 0,
            ObjectCategory::Vehicle => 1,
            ObjectCategory::Aircraft => 2,
            ObjectCategory::Building => 3,
        }
    }

    pub(crate) fn get(&self, object: &ObjectType) -> i32 {
        self.changed[Self::category_index(object.category)]
            .get(object.id.as_str())
            .copied()
            .unwrap_or(object.tech_level)
    }

    fn set(&mut self, object: &ObjectType, value: i32) {
        let values = &mut self.changed[Self::category_index(object.category)];

        if value == object.tech_level {
            values.remove(object.id.as_str());
        } else {
            values.insert(object.id.clone(), value);
        }
    }
}

impl Simulation {

    pub fn object_tech_level(&self, object: &ObjectType) -> i32 {
        self.type_tech_levels.get(object)
    }

    #[cfg(test)]
    pub(crate) fn supply_object_tech_level_for_test(&mut self, object: &ObjectType, value: i32) {
        supply_object_tech_level_for_test(&mut self.type_tech_levels, object, value)
    }
}

#[cfg(test)]
pub(crate) fn supply_object_tech_level_for_test(
    type_tech_levels: &mut crate::sim::world::TypeTechLevels,
    object: &ObjectType,
    value: i32,
) {
    type_tech_levels.set(object, value);
}

impl Simulation {

    pub(crate) fn set_object_type_tech_level(&mut self, name: &str, value: i32, rules: &RuleSet) {
        set_object_type_tech_level(
            &mut self.type_tech_levels,
            &mut self.houses,
            name,
            value,
            rules,
        )
    }
}

pub(crate) fn set_object_type_tech_level(
    type_tech_levels: &mut crate::sim::world::TypeTechLevels,
    houses: &mut Houses,
    name: &str,
    value: i32,
    rules: &RuleSet,
) {
    if let Some(object) = rules.native_techno_type_exact(name) {
        type_tech_levels.set(object, value);
    }
    houses.request_tech_tree_recheck_for_all();
}

impl Simulation {

    pub fn retire_object_type_tech_levels(&mut self) -> Vec<(ObjectCategory, String, i32)> {
        retire_object_type_tech_levels(&mut self.type_tech_levels)
    }
}

pub fn retire_object_type_tech_levels(
    type_tech_levels: &mut crate::sim::world::TypeTechLevels,
) -> Vec<(ObjectCategory, String, i32)> {
    std::mem::take(&mut type_tech_levels.changed)
        .into_iter()
        .zip(CATEGORIES)
        .flat_map(|(values, category)| {
            values
                .into_iter()
                .map(move |(id, value)| (category, id, value))
        })
        .collect()
}

pub(super) fn hash_type_tech_levels(
    type_tech_levels: &crate::sim::world::TypeTechLevels,
    hasher: &mut impl Hasher,
) {
    if type_tech_levels
        .changed
        .iter()
        .any(|values| !values.is_empty())
    {
        b"type-tech-levels-v1".hash(hasher);
        type_tech_levels.changed.hash(hasher);
    }
}

impl Simulation {
    pub(crate) fn validate_type_tech_levels(
        &self,
        rules: &RuleSet,
    ) -> Result<(), SnapshotRestoreError> {
        validate_type_tech_levels(&self.type_tech_levels, rules)
    }
}

pub(crate) fn validate_type_tech_levels(
    type_tech_levels: &crate::sim::world::TypeTechLevels,
    rules: &RuleSet,
) -> Result<(), SnapshotRestoreError> {
    for (values, category) in type_tech_levels.changed.iter().zip(CATEGORIES) {
        for id in values.keys() {
            if !rules
                .object_in_category(category, id)
                .is_some_and(|object| object.id == *id)
            {
                return Err(SnapshotRestoreError::InvalidTypeTechLevels {
                    reason: format!("unresolved {category:?} constructor identity {id:?}"),
                });
            }
        }
    }
    Ok(())
}
