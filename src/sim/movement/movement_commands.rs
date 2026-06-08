#[cfg(test)]
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
#[cfg(test)]
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;

pub(crate) fn can_accept_destination(entity: &GameEntity) -> bool {
    !entity.death.is_dying()
}

pub fn movement_goal_cell(entity: &GameEntity) -> Option<(u16, u16)> {
    if super::motion_query::is_moving(entity) != Some(true) {
        return None;
    }
    if entity.locomotor.as_ref().is_some_and(|loco| {
        matches!(
            loco.active_kind(),
            LocomotorKind::Drive | LocomotorKind::Ship
        )
    }) {
        if let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) =
            entity.navigation.nav_com()
        {
            return Some((rx, ry));
        }
        return super::track_path::track_destination(entity)
            .or_else(|| super::track_head::committed_track_head(entity))
            .map(|coord| ((coord.x / 256) as u16, (coord.y / 256) as u16));
    }
    match entity.navigation.nav_com() {
        Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) => Some((rx, ry)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DestinationTiming {
    pub binary_frame: u32,
    pub blockage_path_delay_ticks: i32,
}

impl DestinationTiming {
    pub const fn new(binary_frame: u32, blockage_path_delay_ticks: i32) -> Self {
        Self {
            binary_frame,
            blockage_path_delay_ticks,
        }
    }

    pub fn from_rules(binary_frame: u32, rules: &crate::rules::ruleset::RuleSet) -> Self {
        Self::new(binary_frame, rules.general.blockage_path_delay_ticks)
    }

    pub(crate) fn accept(self, entity: &mut crate::sim::game_entity::GameEntity) {
        entity
            .navigation
            .path_runtime_mut()
            .accept_destination(self.binary_frame, self.blockage_path_delay_ticks);
    }
}

#[cfg(test)]
pub(crate) fn prepare_walk_destination(
    entities: &mut EntityStore,
    entity_id: u64,
    destination: (
        crate::sim::components::NavTargetRef,
        crate::sim::components::DriveCoord,
    ),
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    timing: crate::sim::movement::DestinationTiming,
) -> bool {
    let Some(entity) = entities.get_mut(entity_id) else {
        return false;
    };
    if !entity
        .locomotor
        .as_ref()
        .is_some_and(|l| matches!(l.active_kind(), LocomotorKind::Walk | LocomotorKind::Mech))
    {
        return false;
    }
    let (reference, coord) = destination;
    super::navcom::set_destination_internal_coord(
        entity,
        reference,
        coord,
        resolved_terrain,
        timing.binary_frame,
    );
    timing.accept(entity);
    true
}

pub(crate) fn enter_without_contact(entity: &GameEntity) -> bool {
    (entity.mission.effective().raw() == 7 || entity.mission.queued().raw() == 7)
        && entity.seldom.radio_contacts.is_empty()
}

pub(crate) fn clear_destination_path_head(entity: &mut GameEntity) {
    if !enter_without_contact(entity) {
        entity.navigation.path_replay_mut().clear_live_head();
    }
}
