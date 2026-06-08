use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, locomotor_type::LocomotorKind, ruleset::RuleSet};
use crate::sim::components::{DriveCoord, FootPathQueue, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionLeafState};
use crate::sim::movement::walk_host::run_walk_boundary;
use crate::sim::movement::{locomotion::LocomotorRuntimePayload, locomotor::LocomotorState};
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

#[test]
fn completed_corner_keeps_heading_until_next_head_is_accepted() {
    use crate::sim::movement::{FacingClass, ground_pose, walk_head};

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSpeed=4\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();

    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        16,
    ));
    let id = sim
        .spawn_object("E1", "Americans", 6, 5, 0, &rules)
        .unwrap();
    let head = DriveCoord {
        x: 6 * 256 + 192,
        y: 5 * 256 + 64,
        z: 0,
    };
    let body = FacingClass::new(0x3FFF, 0);
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    actor.position.set_sub_x_for_test(SimFixed::from_num(184));
    actor.position.set_sub_y_for_test(SimFixed::from_num(64));
    actor.body_facing = body;
    actor
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(6, 6)));
    actor
        .navigation
        .set_path_replay_for_test(FootPathQueue::for_test(vec![2, 4], 0, Some((5, 5))));
    let loco = actor.locomotor.as_mut().unwrap();
    loco.set_walk_destination(Some(DriveCoord::cell(6, 6, 0)));
    loco.set_step_head(Some(head));

    sim.run_completed_walk_step(
        id,
        head,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let actor = sim.substrate.entities.get(id).unwrap();
    assert_eq!(ground_pose::position_world_coord(&actor.position), head);
    assert_eq!(actor.navigation.path_replay().remaining_directions(), &[4]);
    assert_eq!(actor.locomotor.as_ref().unwrap().step_head(), None);
    assert_eq!(
        actor.body_facing, body,
        "completion must not anticipate the corner"
    );

    for blocked in [true, false] {
        if blocked {
            sim.substrate.raw_cell_occupation.mark_ground(6, 6, 0x20);
        } else {
            sim.substrate.raw_cell_occupation.clear_ground(6, 6, 0x20);
        }
        let accepted = walk_head::prepare_step_head(
            &mut sim.substrate.entities,
            id,
            &sim.substrate.occupancy,
            &mut sim.substrate.raw_cell_occupation,
            sim.resolved_terrain.as_ref(),
            None,
            Some(&rules),
            &sim.interner,
            &mut sim.scenario_rng,
        );
        assert_eq!(accepted, !blocked);
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        assert_eq!(actor.body_facing, body);
        if accepted {
            let next = actor.locomotor.as_ref().unwrap().step_head().unwrap();
            let desired = crate::util::direction_tables::facing16_from_delta(
                next.x - head.x,
                next.y - head.y,
            );
            assert!(walk_head::finish_fresh_head(actor, 101));
            assert_ne!(desired, body.current(101));
            assert_eq!(actor.body_facing.current(101), desired);
        }
    }
}

fn i32_value(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: i32_value(&value[0]),
        y: i32_value(&value[1]),
        z: i32_value(&value[2]),
    }
}

fn retained(value: &Value) -> Option<DriveCoord> {
    let coord = coord(value);
    (coord.x != 0 || coord.y != 0 || coord.z != 0).then_some(coord)
}
