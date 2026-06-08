use super::track_process::TrackFamily;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::track_path::complete_pending_order;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::Simulation;

impl Simulation {

    #[cfg(test)]
    pub(crate) fn begin_track_end_continuation(
        &mut self,
        id: u64,
        family: TrackFamily,
        rules: &RuleSet,
    ) -> Result<bool, String> {
        begin_track_end_continuation(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            family,
            rules,
        )
    }
}

pub(crate) fn begin_track_end_continuation(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    family: TrackFamily,
    rules: &RuleSet,
) -> Result<bool, String> {
    let Some(entity) = entities.get(id) else {
        return Ok(false);
    };

    if !entity.lifecycle.object_alive() {
        return Ok(false);
    }

    let selector = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.track_progress(family))
        .map(|p| p.turn_index());
    if selector.is_some_and(|selector| selector != -1) {
        return Ok(false);
    }

    complete_pending_order(
        &mut *entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        rules,
    );

    let Some(entity) = entities.get(id) else {
        return Ok(false);
    };

    if !super::motion_query::is_moving(entity).unwrap_or(false)
        && entity
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty()
    {
        return Ok(false);
    }

    if entity.category() == EntityCategory::Unit
        && entity.miner().is_some_and(|miner| miner.unload_active())
    {
        return Ok(false);
    }
    if family == TrackFamily::Drive {
        reaim_drive_infantry_navcom(
            &mut *entities,
            voxel_anims,
            interner,
            terrain_objects,
            terrain,
            session.binary_frame(),
            id,
            rules,
        )?;
    }
    Ok(true)
}

fn reaim_drive_infantry_navcom(
    entity_store: &mut EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let entities = &*entity_store;
    let Some(entity) = entities.get(id) else {
        return Ok(());
    };
    let target = entity.navigation.nav_com().filter(|target| {
        entity.category() == EntityCategory::Unit
            && match *target {
                NavTargetRef::Cell { .. } => false,
                NavTargetRef::Object { id } => entities
                    .get(id)
                    .is_some_and(|object| object.category() == EntityCategory::Infantry),
            }
    });
    let Some(target) = target else {
        return Ok(());
    };
    let coord = super::navcom::nav_target_coordinate(
        target,
        Some(id),
        &*entity_store,
        voxel_anims,
        terrain_objects,
        resolved_terrain,
        Some((rules, interner)),
    )?;
    let terrain = resolved_terrain;
    if let Some(entity) = entity_store.get_mut(id) {
        super::navcom::refresh_drive_destination_coord(entity, coord, terrain, binary_frame);
    }
    Ok(())
}
