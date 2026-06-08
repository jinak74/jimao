use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::Simulation;

pub(super) const NULL_COORD: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

pub(super) fn head_or_current(stored: Option<DriveCoord>, current: DriveCoord) -> DriveCoord {
    stored
        .filter(|coord| *coord != NULL_COORD)
        .unwrap_or(current)
}

pub(super) fn current_coordinate(entity: &GameEntity) -> DriveCoord {
    let [x, y] = super::ground_pose::position_world_xy(&entity.position);
    DriveCoord {
        x,
        y,
        z: super::ground_pose::object_world_z_leptons(entity, None),
    }
}

pub(super) fn stored_head(entity: &GameEntity) -> Option<DriveCoord> {
    match entity.locomotor.as_ref()?.active_kind() {
        LocomotorKind::Drive => entity
            .locomotor
            .as_ref()?
            .track_head(super::track_process::TrackFamily::Drive),
        LocomotorKind::Ship => entity
            .locomotor
            .as_ref()?
            .track_head(super::track_process::TrackFamily::Ship),
        LocomotorKind::Walk | LocomotorKind::Mech | LocomotorKind::Hover => {
            entity.locomotor.as_ref()?.step_head()
        }
        _ => None,
    }
}

pub(super) fn navigation_coordinate(
    entity: &GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Result<DriveCoord, String> {

    if let Some(state) = entity.active_tube() {
        let tube = terrain
            .and_then(|grid| grid.tube(state.tube_id()))
            .ok_or("Foot coordinate references a missing active TubeClass")?;
        return Ok(DriveCoord {
            x: i32::from(tube.exit.0 as i16) * 256 + 128,
            y: i32::from(tube.exit.1 as i16) * 256 + 128,
            z: 0,
        });
    }
    let loco = entity
        .locomotor
        .as_ref()
        .ok_or("Foot coordinate requires an active locomotor")?;
    let current = current_coordinate(entity);
    match loco.active_kind() {
        LocomotorKind::Drive
        | LocomotorKind::Ship
        | LocomotorKind::Walk
        | LocomotorKind::Mech
        | LocomotorKind::Hover => {

            Ok(head_or_current(stored_head(entity), current))
        }

        LocomotorKind::Teleport
        | LocomotorKind::Fly
        | LocomotorKind::Rocket
        | LocomotorKind::Tunnel => Ok(current),
        LocomotorKind::Jumpjet => {
            let state = loco
                .jumpjet_runtime()
                .ok_or("Jumpjet payload does not match active class")?;
            Ok(head_or_current(Some(state.coordinate(current)), current))
        }
    }
}

pub(crate) fn foot_should_be_on_bridge(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Result<bool, String> {
    let entity = entities.get(id).ok_or("Foot bridge owner disappeared")?;
    let terrain = resolved_terrain.ok_or("ShouldBeOnBridge requires map cells")?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let current = super::ground_pose::position_world_coord(&entity.position);
    let in_tube = entity.active_tube().is_some();
    let navigation = if in_tube {
        current
    } else {
        foot_navigation_coordinate(entities, resolved_terrain, id)?
    };
    super::ground_pose::navigation_should_be_on_bridge(
        &cells,
        navigation,
        current,
        entity.on_bridge(),
        in_tube,
    )
}

impl Simulation {
    pub fn foot_navigation_coordinate(&self, id: u64) -> Result<DriveCoord, String> {
        foot_navigation_coordinate(&self.substrate.entities, self.resolved_terrain.as_ref(), id)
    }
}

pub fn foot_navigation_coordinate(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Result<DriveCoord, String> {
    let entity = entities
        .get(id)
        .ok_or("Foot coordinate owner disappeared")?;
    navigation_coordinate(entity, terrain)
}

pub(crate) fn foot_current_coordinate(
    entities: &EntityStore,
    id: u64,
) -> Result<DriveCoord, String> {
    let entity = entities
        .get(id)
        .ok_or("Foot coordinate owner disappeared")?;
    Ok(current_coordinate(entity))
}

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_coordinate_tests.rs"]
mod tests;
