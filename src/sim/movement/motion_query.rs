use super::track_process::TrackFamily;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::game_entity::GameEntity;

pub(crate) fn is_powered(
    entity: &GameEntity,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<bool> {
    let locomotor = entity.locomotor.as_ref()?;
    Some(if locomotor.active_kind() == LocomotorKind::Hover {
        super::hover::hover_is_powered(entity, cells)
    } else {
        locomotor.is_powered()
    })
}

pub(crate) fn destination(entity: &GameEntity) -> Option<crate::sim::components::DriveCoord> {
    use crate::sim::components::DriveCoord;
    let null = DriveCoord { x: 0, y: 0, z: 0 };
    let loco = entity.locomotor.as_ref()?;
    Some(match loco.active_kind() {
        LocomotorKind::Drive => loco.track_destination(TrackFamily::Drive).unwrap_or(null),
        LocomotorKind::Ship => loco.track_destination(TrackFamily::Ship).unwrap_or(null),
        LocomotorKind::Hover => loco.hover_runtime()?.destination().unwrap_or(null),
        LocomotorKind::Rocket => loco.rocket_runtime()?.destination(),
        LocomotorKind::Teleport if !is_moving(entity)? => {

            super::foot_coordinate::current_coordinate(entity)
        }
        LocomotorKind::Walk | LocomotorKind::Mech | LocomotorKind::Fly | LocomotorKind::Jumpjet
            if !is_moving(entity)? =>
        {
            null
        }
        LocomotorKind::Walk | LocomotorKind::Mech => loco.walk_destination().unwrap_or(null),
        LocomotorKind::Fly => loco.fly_runtime()?.destination(),
        LocomotorKind::Jumpjet => loco.jumpjet_runtime()?.destination(),
        LocomotorKind::Teleport => loco.teleport_runtime()?.armed_destination().unwrap_or(null),

        LocomotorKind::Tunnel => loco
            .tunnel_runtime()?
            .destination_or(super::foot_coordinate::current_coordinate(entity)),
    })
}

pub fn is_moving(entity: &GameEntity) -> Option<bool> {
    let locomotor = entity.locomotor.as_ref()?;
    match locomotor.active_kind() {
        LocomotorKind::Drive => Some(super::track_head::motion_state(entity, TrackFamily::Drive).0),
        LocomotorKind::Ship => Some(super::track_head::motion_state(entity, TrackFamily::Ship).0),
        LocomotorKind::Walk | LocomotorKind::Mech => locomotor.walk_is_moving(),
        LocomotorKind::Fly => locomotor
            .fly_runtime()
            .map(|state| state.moving() || entity.flight_attitude.blocks_landing()),
        LocomotorKind::Jumpjet => locomotor.jumpjet_runtime().map(|state| state.moving()),
        LocomotorKind::Hover => locomotor
            .hover_runtime()
            .map(super::hover::HoverRuntime::is_moving),
        LocomotorKind::Teleport => locomotor
            .teleport_runtime()
            .map(super::teleport_movement::TeleportRuntime::is_moving),
        LocomotorKind::Rocket => locomotor
            .rocket_runtime()
            .map(super::rocket_movement::RocketRuntime::is_moving),
        LocomotorKind::Tunnel => locomotor
            .tunnel_runtime()
            .map(super::tunnel_movement::TunnelRuntime::is_moving),
    }
}

pub(crate) fn ground_process_rests(entity: &GameEntity, binary_frame: u32) -> bool {
    let Some(locomotor) = entity.locomotor.as_ref() else {
        return false;
    };
    if locomotor.piggyback().is_some()
        || entity.lift.swap_active()
        || entity.lift.may_end()
        || entity.navigation.nav_com().is_some()
        || entity.navigation.destination_setter_owed()
        || !entity
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty()
        || entity.foot_speed.speed_fraction_is_positive()
        || entity.navigation.path_runtime().scold_latch_raw() != 0
        || entity.body_facing.is_rotating(binary_frame)
    {
        return false;
    }
    match locomotor.active_kind() {
        LocomotorKind::Drive | LocomotorKind::Ship => {
            let Some(family) = TrackFamily::from_kind(locomotor.active_kind()) else {
                return false;
            };
            super::track_head::active_track_family(entity).is_none()
                && locomotor.track_turn_latched(family) == Some(false)
                && locomotor.track_destination(family).is_none()
                && locomotor.track_head(family).is_none()
        }
        LocomotorKind::Walk | LocomotorKind::Mech => {
            locomotor.step_head().is_none() && locomotor.walk_destination().is_none()
        }
        _ => false,
    }
}

pub fn is_moving_now(entity: &GameEntity, rules: super::SpeedRules<'_>, binary_frame: u32) -> bool {
    let Some(locomotor) = entity.locomotor.as_ref() else {
        return false;
    };
    match locomotor.active_kind() {
        LocomotorKind::Fly => locomotor
            .fly_runtime()
            .is_some_and(super::fly_height::FlyRuntime::is_moving_now),
        LocomotorKind::Rocket => locomotor
            .rocket_runtime()
            .is_some_and(super::rocket_movement::RocketRuntime::is_moving_now),
        _ => super::ready_producer::ready_state_for(entity, rules, binary_frame)
            .is_some_and(super::locomotor_ready::LocomotorReadyState::is_moving_now),
    }
}

pub(crate) fn is_really_moving_now(
    entity: &GameEntity,
    rules: super::SpeedRules<'_>,
    binary_frame: u32,
) -> bool {
    match entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.walk_animation_moving())
    {
        Some(moving) => moving,
        None => is_moving_now(entity, rules, binary_frame),
    }
}

#[cfg(all(test, any(tests_sim_movement, tests_sim_world_c_o)))]
#[path = "motion_query_tests.rs"]
pub(crate) mod tests;
