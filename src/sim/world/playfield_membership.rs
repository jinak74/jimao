#[cfg(all(test, tests_sim_world_p_s))]
use super::Simulation;
use super::UninitContext;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct PlayfieldMembership(bool);

impl PlayfieldMembership {

    pub(crate) const fn get(self) -> bool {
        self.0
    }

    pub(crate) fn enter(&mut self) {
        self.0 = true;
    }

    pub(crate) fn store(&mut self, member: bool) {
        self.0 = member;
    }

    pub(crate) fn leave(&mut self) {
        self.0 = false;
    }
}

pub(super) fn promote_balloon_playfield_membership_before_process(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let Some(entity) = entities.get(stable_id) else {
        return;
    };
    if !entity.category().is_foot()
        || entity.in_playfield()
        || interner
            .object_type(entity.type_ref(), rules)
            .is_none_or(|object| !object.balloon_hover)
    {
        return;
    }
    let (Some(bounds), Some(terrain)) = (playfield_bounds, resolved_terrain) else {

        return;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let cell = crate::sim::movement::ground_pose::query_object_cell(
        &cells,
        crate::sim::movement::ground_pose::position_world_coord(&entity.position),
    );
    if crate::sim::cell_rect::retained_cell_is_in_playfield(cell, Some(bounds), &cells)
        && let Some(entity) = entities.get_mut(stable_id)
    {
        entity.in_playfield.enter();
    }
}

pub(super) fn entity_playfield_membership_mode_one(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    stable_id: u64,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<bool> {
    let bounds = (playfield_bounds)?;
    let entity = entities.get(stable_id)?;
    Some(crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        ),
        Some(bounds),
        terrain,
    ))
}

pub(super) fn establish_entity_playfield_membership_on_unlimbo(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
    context: UninitContext<'_>,
) {
    let Some(member) = entity_playfield_membership_mode_one(
        playfield_bounds,
        &*entities,
        stable_id,
        context.terrain().or(terrain),
    ) else {
        return;
    };
    if let Some(entity) = entities.get_mut(stable_id) {
        entity.in_playfield.store(member);
    }
}

pub(crate) fn promote_entity_playfield_membership_after_move(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
) {
    if entities
        .get(stable_id)
        .is_none_or(|entity| entity.in_playfield())
    {
        return;
    }
    if entity_playfield_membership_mode_one(playfield_bounds, &*entities, stable_id, terrain)
        == Some(true)
        && let Some(entity) = entities.get_mut(stable_id)
    {
        entity.in_playfield.enter();
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "playfield_membership_tests.rs"]
mod tests;
