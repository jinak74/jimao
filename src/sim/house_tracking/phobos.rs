use super::*;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct PhobosPlacement {
    has_been_placed: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct PhobosLimboControl {
    enabled: bool,
    deletion_depth: u32,
}

impl Default for PhobosLimboControl {
    fn default() -> Self {
        Self {
            enabled: true,
            deletion_depth: 0,
        }
    }
}

fn category_index(category: EntityCategory) -> usize {
    match category {
        EntityCategory::Unit => 0,
        EntityCategory::Infantry => 1,
        EntityCategory::Structure => 2,
        EntityCategory::Aircraft => 3,
    }
}

impl HouseTracking {

    pub(crate) fn count_owned_present_and_limboed(
        &self,
        category: EntityCategory,
        type_id: InternedId,
    ) -> i32 {
        self.active_count(category, type_id).wrapping_add(
            self.phobos_limbo_counts[category_index(category)]
                .get(&type_id)
                .copied()
                .unwrap_or(0),
        )
    }

    fn change_phobos_limbo_count(&mut self, entity: &GameEntity, delta: i32) {
        if entity.tracking_facts().insignificant || entity.tracking_facts().dont_score() {
            return;
        }
        let count = self.phobos_limbo_counts[category_index(entity.category())]
            .entry(entity.type_ref())
            .or_default();
        *count = count.wrapping_add(delta);
    }
}

pub(crate) fn begin_phobos_map_objects(
    phobos_limbo_control: &mut crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
) {
    phobos_limbo_control.enabled = false;
    for house in houses.values_mut() {
        house.tracking_mut(WRITE).phobos_limbo_counts = Default::default();
    }
}

pub(crate) fn finish_phobos_map_objects(
    entities: &EntityStore,
    phobos_limbo_control: &mut crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
) {
    for entity in entities.values_sorted() {
        if entity.category().is_foot()
            && entity.lifecycle.in_limbo()
            && let Some(house) = houses.get_mut(&entity.owner())
        {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, 1);
        }
    }
    phobos_limbo_control.enabled = true;
}

pub(crate) fn phobos_tracking_before_unlimbo(
    entities: &mut EntityStore,
    phobos_limbo_control: &crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    id: u64,
) {
    if let Some(entity) = entities.get_mut(id) {
        if phobos_limbo_control.enabled
            && entity.seldom.phobos_placement.has_been_placed
            && let Some(house) = houses.get_mut(&entity.owner())
        {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, -1);
        }
        entity.seldom.phobos_placement.has_been_placed = true;
    }
}

pub(crate) fn phobos_tracking_before_limbo(
    entities: &EntityStore,
    phobos_limbo_control: &crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    id: u64,
) {
    let control = phobos_limbo_control;
    if control.enabled
        && control.deletion_depth == 0
        && let Some(entity) = entities.get(id)
        && let Some(house) = houses.get_mut(&entity.owner())
    {
        house
            .tracking_mut(WRITE)
            .change_phobos_limbo_count(entity, 1);
    }
}

pub(crate) fn phobos_tracking_begin_uninit(
    entities: &EntityStore,
    phobos_limbo_control: &mut crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    id: u64,
) {
    if phobos_limbo_control.enabled
        && let Some(entity) = entities.get(id)
        && entity.lifecycle.in_limbo()
        && let Some(house) = houses.get_mut(&entity.owner())
    {
        house
            .tracking_mut(WRITE)
            .change_phobos_limbo_count(entity, -1);
    }
    phobos_limbo_control.deletion_depth += 1;
}

pub(crate) fn phobos_tracking_end_uninit(
    phobos_limbo_control: &mut crate::sim::world::gated::PhobosLimboControl,
) {
    phobos_limbo_control.deletion_depth -= 1;
}

pub(crate) fn phobos_tracking_change_owner(
    entities: &EntityStore,
    phobos_limbo_control: &crate::sim::world::gated::PhobosLimboControl,
    houses: &mut Houses,
    id: u64,
    new_owner: InternedId,
) {
    if phobos_limbo_control.enabled
        && let Some(entity) = entities.get(id)
        && entity.lifecycle.in_limbo()
    {
        if let Some(house) = houses.get_mut(&entity.owner()) {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, -1);
        }
        if let Some(house) = houses.get_mut(&new_owner) {
            house
                .tracking_mut(WRITE)
                .change_phobos_limbo_count(entity, 1);
        }
    }

    if let Some(entity) = entities.get(id)
        && entity.category().is_foot()
    {
        let old_owner = entity.owner();
        houses.request_house_tech_tree_recheck(old_owner);
        houses.request_house_tech_tree_recheck(new_owner);
    }
}
