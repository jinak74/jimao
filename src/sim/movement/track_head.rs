use super::locomotor::LocomotorState;
use super::track_process::TrackFamily;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::util::direction_tables::lepton::LEPTON_DELTAS;

pub(crate) fn motion_state(entity: &GameEntity, family: TrackFamily) -> (bool, bool) {
    let (destination, head) = entity.locomotor.as_ref().map_or((None, None), |loco| {
        (loco.track_destination(family), loco.track_head(family))
    });
    let nonnull = |c: &DriveCoord| c.x != 0 || c.y != 0 || c.z != 0;
    let head = head.filter(nonnull);
    let current = super::ground_pose::position_world_xy(&entity.position);
    (
        destination.is_some_and(|c| nonnull(&c)) || head.is_some_and(|c| [c.x, c.y] != current),
        head.is_some(),
    )
}

pub(super) fn offset_head(base: DriveCoord, direction: u8) -> DriveCoord {
    let (dx, dy) = LEPTON_DELTAS[usize::from(direction & 7)];
    DriveCoord {
        x: base.x.wrapping_add(dx),
        y: base.y.wrapping_add(dy),
        z: base.z,
    }
}

pub(super) fn accept_fresh_progress(loco: &mut LocomotorState, turn_index: usize) {
    let Some(mut progress) = select_fresh_progress(loco, turn_index) else {
        return;
    };
    progress.accept_fresh();
    let family = TrackFamily::from_kind(loco.active_kind()).unwrap();
    loco.store_track_progress(family, progress);

    loco.store_track_valid(family, true);
}

pub(super) fn select_fresh_progress(
    loco: &mut LocomotorState,
    turn_index: usize,
) -> Option<crate::sim::components::TrackProgress> {
    let family = TrackFamily::from_kind(loco.active_kind())?;
    loco.ensure_installed_track_state();
    let mut progress = loco.track_progress(family)?;
    progress.select_fresh(turn_index);
    loco.store_track_progress(family, progress);
    Some(progress)
}

pub(super) fn active_track_family(
    entity: &GameEntity,
) -> Option<super::track_process::TrackFamily> {
    let loco = entity.locomotor.as_ref()?;
    let family = TrackFamily::from_kind(loco.active_kind())?;
    let valid = loco.track_valid(family)?;
    let selector = loco.track_progress(family)?.turn_index();
    (valid && selector != -1).then_some(family)
}

pub(crate) fn committed_track_head(entity: &GameEntity) -> Option<DriveCoord> {
    let loco = entity.locomotor.as_ref()?;
    let family = TrackFamily::from_kind(loco.active_kind())?;
    let head = loco.track_head(family)?;
    let track = loco.track_progress(family)?;
    (track.turn_index() >= 0).then_some(head)
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_head_tests.rs"]
mod tests;
