use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::game_entity::GameEntity;
use crate::sim::pathfinding::PathGrid;
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO, SimFixed};

pub(super) fn finish_idle(entity: &mut GameEntity) {
    if !idle_walk(entity) {
        return;
    }
    if entity.foot_speed.speed_fraction_is_positive() {
        entity.foot_speed.set_speed_fraction(SIM_ZERO);
    }
    entity.navigation.path_runtime_mut().clear_scold_latch();
}

pub(super) fn finish_idle_writes(entity: &GameEntity) -> bool {
    idle_walk(entity)
        && (entity.foot_speed.speed_fraction_is_positive()
            || entity.navigation.path_runtime().scold_latch_raw() != 0)
}

fn idle_walk(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|loco| {
        matches!(
            loco.active_kind(),
            crate::rules::locomotor_type::LocomotorKind::Walk
                | crate::rules::locomotor_type::LocomotorKind::Mech
        ) && loco.step_head().is_none()
            && loco.walk_destination().is_none()
    })
}

pub(super) fn advance(
    entity: &mut GameEntity,
    adjusted_speed: SimFixed,
    prone_crawls: Option<bool>,

    prone_multiplier: Option<f64>,
    native_frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
) {
    let head = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.step_head())
        .expect("paid Walk requires its admitted head");
    entity.foot_speed.set_speed_fraction(SIM_ONE);
    let speed = super::foot_speed::owner_current_speed_from_native_fraction(
        adjusted_speed,
        entity.foot_speed.native_applied_fraction(),
        entity.phobos_speed_multiplier(),
    );
    let speed = prone_crawls.map_or(speed, |crawls| {
        crate::sim::infantry::apply_prone_speed(SimFixed::from_num(speed), crawls, prone_multiplier)
            .to_num::<i32>()
    });
    entity.navigation.path_runtime_mut().clear_blockage();
    let current = super::ground_pose::position_world_xy(&entity.position);
    let desired = crate::util::direction_tables::facing16_from_delta(
        head.x.wrapping_sub(current[0]),
        head.y.wrapping_sub(current[1]),
    );

    super::locomotor_turn::walk_do_turn(entity, desired, native_frame);
    let proposed = crate::util::native_trig::facing_step_world_xy(current, desired, speed);

    entity.position.put_cell_offset(
        SimFixed::from_num(proposed[0] - i32::from(entity.position.rx()) * 256),
        SimFixed::from_num(proposed[1] - i32::from(entity.position.ry()) * 256),
    );
    if proposed[0] / 256 == i32::from(entity.position.rx())
        && proposed[1] / 256 == i32::from(entity.position.ry())
    {

        let on_bridge = entity.on_bridge();
        entity.position.set_height(on_bridge, 0, terrain, grid);

        entity.navigation.path_runtime_mut().clear_scold_latch();
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "walk_step_tests.rs"]
mod tests;
