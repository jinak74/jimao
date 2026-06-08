use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::game_entity::GameEntity;

use super::locomotor::LocomotorState;
use super::locomotor_ready::LocomotorReadyState;
use super::track_process::TrackFamily;

pub(crate) fn ready_state_for(
    entity: &GameEntity,
    rules: super::SpeedRules<'_>,
    binary_frame: u32,
) -> Option<LocomotorReadyState> {
    let locomotor = entity.locomotor.as_ref()?;
    match locomotor.active_kind() {
        LocomotorKind::Drive => Some(drive_family(
            entity,
            rules,
            binary_frame,
            TrackFamily::Drive,
        )),
        LocomotorKind::Ship => Some(drive_family(entity, rules, binary_frame, TrackFamily::Ship)),
        LocomotorKind::Teleport => Some(teleport(entity)),
        LocomotorKind::Jumpjet => Some(jumpjet(locomotor)),
        LocomotorKind::Walk => Some(walk(entity, locomotor)),

        LocomotorKind::Mech => Some(LocomotorReadyState::Mech {
            turning: entity.body_facing.is_rotating(binary_frame),
            advancing: locomotor.walk_is_moving() == Some(true)
                && locomotor.step_head().is_some()
                && rules.owner_current_speed(entity) > 0,
        }),
        LocomotorKind::Hover => Some(hover(locomotor)),
        LocomotorKind::Tunnel => {
            locomotor
                .tunnel_runtime()
                .map(|runtime| LocomotorReadyState::Tunnel {
                    state: runtime.state().raw(),
                })
        }

        LocomotorKind::Fly | LocomotorKind::Rocket => None,
    }
}

const F64_BITS_ONE: u64 = 0x3FF0_0000_0000_0000;

fn drive_family(
    entity: &GameEntity,
    rules: super::SpeedRules<'_>,
    binary_frame: u32,
    family: TrackFamily,
) -> LocomotorReadyState {
    let turning_active = entity.body_facing.is_rotating(binary_frame);

    let (slot_moving, head_to_nonnull) = super::track_head::motion_state(entity, family);

    let owner_speed = if !turning_active && slot_moving && head_to_nonnull {
        rules.owner_current_speed(entity)
    } else {
        0
    };

    match family {
        TrackFamily::Drive => LocomotorReadyState::Drive {
            turning_active,
            slot_moving,
            head_to_nonnull,
            owner_speed,
        },
        TrackFamily::Ship => LocomotorReadyState::Ship {
            turning_active,
            slot_moving,
            head_to_nonnull,
            owner_speed,
        },
    }
}

fn teleport(entity: &GameEntity) -> LocomotorReadyState {
    LocomotorReadyState::Teleport {
        state: u8::from(super::motion_query::is_moving(entity).unwrap_or(false)),
    }
}

fn jumpjet(locomotor: &LocomotorState) -> LocomotorReadyState {
    LocomotorReadyState::Jumpjet {
        state: locomotor
            .jumpjet_runtime()
            .map_or(0, |runtime| runtime.phase()),
    }
}

fn walk(entity: &GameEntity, locomotor: &LocomotorState) -> LocomotorReadyState {
    LocomotorReadyState::Walk {
        moving_byte: u8::from(locomotor.walk_is_moving().unwrap_or(false)),
        applied_speed_bits: if entity.foot_speed.speed_fraction_is_positive() {
            F64_BITS_ONE
        } else {
            0
        },
        destination_nonnull: locomotor
            .step_head()
            .is_some_and(|c| c.x != 0 || c.y != 0 || c.z != 0),
    }
}

fn hover(locomotor: &LocomotorState) -> LocomotorReadyState {
    locomotor.hover_runtime().map_or(
        LocomotorReadyState::Hover {
            slot_moving: false,
            speed_bits: 0,
        },
        super::hover::HoverRuntime::ready_state,
    )
}

#[cfg(all(test, tests_sim_movement))]
#[path = "ready_producer_tests.rs"]
mod ready_producer_tests;
