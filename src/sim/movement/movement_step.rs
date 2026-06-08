use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::Position;
use crate::sim::movement::locomotor::LocomotorState;

pub(super) enum RotationResult {

    StillRotating,

    ReadyToMove,
}

pub(super) fn handle_vehicle_rotation(
    body_facing: &super::facing_class::FacingClass,
    native_frame: u32,
) -> RotationResult {
    if !body_facing.is_rotating(native_frame) {
        return RotationResult::ReadyToMove;
    }

    RotationResult::StillRotating
}

#[cfg(all(test, tests_sim_movement))]
#[path = "movement_step_tests.rs"]
mod tests;

pub(super) fn completed_walk_head(
    position: &Position,
    locomotor: &Option<LocomotorState>,
) -> Option<crate::sim::components::DriveCoord> {
    let loco = locomotor.as_ref()?;

    let threshold = match loco.active_kind() {
        LocomotorKind::Walk => 17,
        LocomotorKind::Mech => 16,
        _ => return None,
    };
    let head = loco.step_head()?;
    let [x, y] = super::ground_pose::position_world_xy(position);
    (crate::util::native_x87::sqrt_approx_length([x.wrapping_sub(head.x), y.wrapping_sub(head.y)])
        < threshold)
        .then_some(head)
}

pub(super) fn walk_boundary_crossing(
    position: &Position,
) -> Option<crate::sim::components::DriveCoord> {
    let [x, y] = super::ground_pose::position_world_xy(position);
    (((x / 256) as u16, (y / 256) as u16) != (position.rx(), position.ry()))
        .then(|| super::ground_pose::position_world_coord(position))
}
