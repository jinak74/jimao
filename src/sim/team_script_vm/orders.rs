use crate::rules::ruleset::RuleSet;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};

use super::TeamTarget;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;

pub(super) fn team_member_queue_mission(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &RuleSet,
) {
    team_member_queue_mission_id(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        rules,
    );
}

pub(super) fn team_member_queue_mission_id(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionId,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let readiness = LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        mission,
        0,
        now,
        &readiness,
    );
}

pub(super) fn team_member_commence(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    if mission_ready_to_commence(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        rules,
    ) {
        let now = binary_frame;
        let _ = substrate.mission_commence_exact(id, now);
    }
}

pub(super) fn team_member_clear_target(
    entities: &EntityStore,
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
    rules: &RuleSet,
) {
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        true,
    );
}

pub(super) fn team_member_assign_target(
    entities: &EntityStore,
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
    target: TeamTarget,
    rules: &RuleSet,
) {
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(target.target_kind()),
        rules,
        false,
    );
}

pub(super) fn team_member_set_destination(
    entities: &EntityStore,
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
    target: Option<TeamTarget>,
    rules: &RuleSet,
) {
    let requested = target.map(|target| match target {
        TeamTarget::Cell { x, y } => crate::sim::components::NavTargetRef::cell(x as u16, y as u16),
        TeamTarget::Object(id) => crate::sim::components::NavTargetRef::object(id),
    });
    let _ = leave_destination_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        requested,
        rules,
        false,
    );
}

impl crate::sim::world::ObjectSubstrate {

    pub(super) fn team_member_clear_archive_target(&mut self, id: u64) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.set_archive_target(None);
        }
    }
}
