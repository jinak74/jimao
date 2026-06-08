use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::game_entity::GameEntity;

pub(crate) fn locomotor_do_turn(entity: &mut GameEntity, desired: u16, frame: u32) -> bool {
    let Some(kind) = entity
        .locomotor
        .as_ref()
        .map(|locomotor| locomotor.active_kind())
    else {
        return false;
    };
    match kind {
        LocomotorKind::Drive
        | LocomotorKind::Ship
        | LocomotorKind::Hover
        | LocomotorKind::Teleport
        | LocomotorKind::Mech
        | LocomotorKind::Tunnel => {
            super::drive_do_turn(entity, desired, frame);
        }
        LocomotorKind::Walk | LocomotorKind::Jumpjet => {
            walk_do_turn(entity, desired, frame);
        }
        LocomotorKind::Fly => {
            entity.ensure_fly_secondary_facing();
            entity
                .barrel_facing
                .as_mut()
                .expect("Fly secondary controller initialized")
                .snap(desired, frame);
        }
        LocomotorKind::Rocket => {}
    }
    true
}

pub(super) fn walk_do_turn(entity: &mut GameEntity, desired: u16, frame: u32) {
    entity.body_facing.snap(desired, frame);
}
