use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::jumpjet_movement::release_jumpjet_occupation_before_foot_limbo;
use crate::sim::movement::track_host::track_occupation_cleared;
use crate::sim::movement::walk_head::release_walk_occupation_before_foot_limbo;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;

pub(crate) fn begin_drive_for_teleporter(entity: &mut GameEntity, binary_frame: u32) -> bool {
    let Some(locomotor) = entity.locomotor.as_ref() else {
        return false;
    };
    if locomotor.effective_kind() != LocomotorKind::Teleport {
        return false;
    }
    if locomotor.active_kind() == LocomotorKind::Drive {
        return true;
    }
    if piggyback_end_admitted(entity) {
        let ended = end_piggyback(entity);
        debug_assert!(!ended.lift_ended, "a lifted object takes no Teleporter arm");
    }
    entity
        .locomotor
        .as_mut()
        .is_some_and(|locomotor| locomotor.begin_piggyback(LocomotorKind::Drive, binary_frame))
}

pub(crate) fn piggyback_end_admitted(entity: &GameEntity) -> bool {
    drive_end_admitted(entity)
        || teleport_end_admitted(entity)
        || jumpjet_end_admitted(entity)
        || (!entity.lift.swap_active()
            && entity
                .locomotor
                .as_ref()
                .is_some_and(|loco| loco.walk_can_end()))
}

fn jumpjet_end_admitted(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.piggyback().is_some()
            && locomotor
                .jumpjet_runtime()
                .is_some_and(|runtime| !runtime.moving())
    }) && (!entity.lift.swap_active() || entity.lift.may_end())
}

fn teleport_end_admitted(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.piggyback().is_some()
            && locomotor
                .teleport_runtime()
                .is_some_and(|runtime| !runtime.is_moving() && runtime.chrono().is_none())
    }) && !entity.lift.swap_active()
}

fn drive_end_admitted(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.active_kind() == LocomotorKind::Drive
            && locomotor.piggyback().is_some()
            && locomotor.drive_end_permitted()
    }) && super::motion_query::is_moving(entity) != Some(true)
        && !entity.lift.swap_active()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PiggybackEnd {

    restored: bool,

    lift_ended: bool,
}

fn end_piggyback(entity: &mut GameEntity) -> PiggybackEnd {
    let physical = super::foot_coordinate::current_coordinate(entity);
    let Some(kind) = entity
        .locomotor
        .as_ref()
        .map(|locomotor| locomotor.active_kind())
    else {
        return PiggybackEnd {
            restored: false,
            lift_ended: false,
        };
    };
    let lift_ended = kind == LocomotorKind::Jumpjet && entity.lift.end();
    if matches!(kind, LocomotorKind::Jumpjet | LocomotorKind::Teleport) {
        entity.seldom.drop_credit.forget();
    }
    let restored = entity
        .locomotor
        .as_mut()
        .is_some_and(|locomotor| locomotor.end_piggyback().is_some());
    if restored {

        entity.position.put_z(physical.z);
    }
    PiggybackEnd {
        restored,
        lift_ended,
    }
}

pub(crate) fn try_end_piggyback(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(piggyback_end_admitted)
        && end_admitted_piggyback(
            occupancy,
            entities,
            interner,
            houses,
            terrain,
            binary_frame,
            id,
            rules,
        )
}

pub(crate) fn end_admitted_piggyback(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get_mut(id) else {
        return false;
    };
    let ended = end_piggyback(entity);
    if ended.lift_ended
        && let Some(entity) = entities.get(id)
    {
        let computer = houses
            .get(&entity.owner())
            .is_some_and(|house| !house.is_human());
        let gatherer = interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.resource_gatherer);
        if computer && gatherer {
            let now = binary_frame;
            let _ = mission_queue_exact(
                occupancy,
                entities,
                interner,
                houses,
                terrain,
                binary_frame,
                id,
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Harvest,
                ),
                0,
                now,
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
    }
    ended.restored
}

pub(crate) fn locomotor_mark_all_occupation_bits(
    substrate: &mut ObjectSubstrate,
    lifecycle_test_events: &mut LifecycleTestEvents,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    put: bool,
    ares: bool,
) {
    let kind = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref().map(|loco| loco.active_kind()));
    match kind {
        Some(crate::rules::locomotor_type::LocomotorKind::Drive) => {
            crate::sim::world::Simulation::track_apply_occupation(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                super::track_process::TrackFamily::Drive,
                put,
                ares,
            );
        }
        Some(crate::rules::locomotor_type::LocomotorKind::Ship) => {
            crate::sim::world::Simulation::track_apply_occupation(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                super::track_process::TrackFamily::Ship,
                put,
                ares,
            );
        }
        Some(
            crate::rules::locomotor_type::LocomotorKind::Hover
            | crate::rules::locomotor_type::LocomotorKind::Mech,
        ) => {
            if !put && let Some(entity) = substrate.entities.get(id) {
                let coord = super::foot_coordinate::head_or_current(
                    super::foot_coordinate::stored_head(entity),
                    super::foot_coordinate::current_coordinate(entity),
                );
                crate::sim::world::Simulation::object_raw_receiver_at(
                    &mut *substrate,
                    path_grid_slot,
                    resolved_terrain,
                    id,
                    coord,
                    false,
                    ares,
                );
            }
        }
        Some(
            crate::rules::locomotor_type::LocomotorKind::Fly
            | crate::rules::locomotor_type::LocomotorKind::Rocket,
        ) => {}
        _ if !put => {
            release_walk_occupation_before_foot_limbo(
                &mut substrate.raw_cell_occupation,
                &substrate.entities,
                &mut *lifecycle_test_events,
                path_grid_slot.as_deref(),
                resolved_terrain.as_ref(),
                id,
            );
            crate::sim::world::Simulation::release_teleport_occupation_before_foot_limbo(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                ares,
            );
            release_jumpjet_occupation_before_foot_limbo(
                substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                ares,
            );
        }
        Some(kind) => {
            log::debug!("unported {kind:?} Mark_All_Occupation_Bits(1) for {id}");
        }
        None => {}
    }
}

pub(crate) fn locomotor_occupation_cleared(
    substrate: &ObjectSubstrate,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Vec<((u16, u16), super::locomotor::MovementLayer)> {
    let kind = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref().map(|loco| loco.active_kind()));
    match kind {
        Some(crate::rules::locomotor_type::LocomotorKind::Drive) => track_occupation_cleared(
            substrate,
            path_grid,
            terrain,
            id,
            super::track_process::TrackFamily::Drive,
        ),
        Some(crate::rules::locomotor_type::LocomotorKind::Ship) => track_occupation_cleared(
            substrate,
            path_grid,
            terrain,
            id,
            super::track_process::TrackFamily::Ship,
        ),
        _ => Vec::new(),
    }
}

pub(crate) fn owner_is_warping(entity: &GameEntity) -> bool {
    entity.is_warping_in() || entity.is_warped_out()
}

#[cfg(all(test, tests_sim_movement))]
#[path = "locomotor_owner_tests.rs"]
mod tests;
