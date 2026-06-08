use super::DestinationTiming;
use super::locomotor::LocomotorState;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::components::{DriveCoord, FootPathQueue};
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

fn rules(path_delay: &str, blockage: &str, walk: bool) -> RuleSet {
    let registry = if walk {
        "InfantryTypes"
    } else {
        "VehicleTypes"
    };
    let speed = if walk { 4 } else { 0 };
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[AI]\nPathDelay={path_delay}\nBlockagePathDelay={blockage}\n\
         [{registry}]\n0=TIMER\n[TIMER]\nStrength=100\nSpeed={speed}\nAccelerates=no\n",
    )))
    .unwrap()
}

fn fixture(kind: LocomotorKind) -> Simulation {
    let mut sim = Simulation::with_seed(41);
    let owner = sim.intern("Americans");
    let type_ref = sim.intern("TIMER");
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        1,
        8,
        8,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        if kind == LocomotorKind::Walk {
            EntityCategory::Infantry
        } else {
            EntityCategory::Unit
        },
        0,
        5,
        false,
    );
    entity.position.set_sub_x_for_test(SimFixed::from_num(128));
    entity.position.set_sub_y_for_test(SimFixed::from_num(128));
    entity.lifecycle.set_object_alive_for_test(true);
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(true);
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    entity.mover_facts.set_drive_accelerates_for_test(false);
    match kind {
        LocomotorKind::Drive => assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(DriveLocomotionRuntime::default()))
        ),
        LocomotorKind::Ship => assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_ship_state_for_test(Some(ShipLocomotionRuntime::default()))
        ),
        LocomotorKind::Walk => {}
        _ => unreachable!(),
    }
    sim.substrate.entities.insert(entity);
    *sim.substrate.occupancy = OccupancyGrid::rebuild(&sim.substrate.entities);
    sim
}

fn timer_pair(entity: &GameEntity) -> (CdTimer, CdTimer, u32) {
    let path = entity.navigation.path_runtime();
    (
        path.movement_timer(),
        path.blocked_timer(),
        path.retries_left(),
    )
}

fn json_i32(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn install_stationary_path_request(sim: &mut Simulation) {
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity
        .navigation
        .set_path_replay_for_test(FootPathQueue::for_test(vec![0, 0], 0, Some((8, 8))));
}

#[test]
fn paid_walk_progress_clears_only_blocked_latch_and_retains_timer_words() {
    let rules = rules("0.01", "65536", true);
    let grid = PathGrid::new(20, 20);
    let mut sim = fixture(LocomotorKind::Walk);
    sim.session.set_binary_frame_for_test(107);
    sim.session.set_tick_for_test(107);
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.body_facing.snap(0x4000, 0);
    entity
        .locomotor
        .as_mut()
        .unwrap()
        .set_step_head(Some(DriveCoord {
            x: 8 * 256 + 192,
            y: 8 * 256 + 128,
            z: 0,
        }));
    entity
        .navigation
        .path_runtime_mut()
        .start_blocked(101, rules.general.blockage_path_delay_ticks);
    entity
        .navigation
        .path_runtime_mut()
        .set_path_blocked_for_test(true);
    entity
        .navigation
        .path_runtime_mut()
        .set_retries_left_for_test(0x8000_0001);
    let expected_blocked = entity.navigation.path_runtime().blocked_timer();
    let before = super::ground_pose::position_world_xy(&entity.position);
    sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
        .unwrap();
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_ne!(
        super::ground_pose::position_world_xy(&entity.position),
        before,
        "paid Walk step reached"
    );
    assert_eq!(
        (entity.position.rx(), entity.position.ry()),
        (8, 8),
        "no boundary receiver needed"
    );
    assert!(!entity.navigation.path_runtime().path_blocked());
    assert_eq!(
        entity.navigation.path_runtime().blocked_timer(),
        expected_blocked
    );
    assert_eq!(entity.navigation.path_runtime().retries_left(), 0x8000_0001);
}
