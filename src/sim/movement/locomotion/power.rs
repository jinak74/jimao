use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::fly_power_off;
use crate::sim::world::gated::LifecycleTestEvents;

pub(crate) fn locomotor_power_off(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    if crate::sim::world::Simulation::hover_power_off(
        &mut *rng,
        &mut *substrate,
        resolved_terrain,
        id,
    ) {
        return;
    }
    if fly_power_off(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &mut substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        rng,
        lifecycle_test_events,
        teams,
        houses,
        zone_grid,
        path_grid,
        resolved_terrain.as_ref(),
        overlays,
        id,
        rules,
    ) {
        return;
    }
    if let Some(locomotor) = substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
    {
        locomotor.power_off();
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::LocomotorState;

    #[test]
    fn powering_off_does_not_disturb_the_rest_of_the_locomotor() {
        let mut state = LocomotorState::for_test_kind(LocomotorKind::Drive);
        let before = state.clone();
        state.power_off();

        assert_eq!(state.active_kind(), before.active_kind());
        assert_eq!(state.layer(), before.layer());
        assert_eq!(state.piggyback(), before.piggyback());
    }
}
