use super::*;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_path::astar_code2_chain;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::foot_can_enter;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::rng_state;

fn assert_original_route(case: &serde_json::Value, actual: &[(u16, u16)]) {
    assert_eq!(case["returned_null"], false);
    assert_eq!(case["prestate"]["mission"], 2);
    assert_eq!(case["rng_before"], case["rng_after"]);
    let mut cell = (
        case["source"][0].as_i64().unwrap() as i32,
        case["source"][1].as_i64().unwrap() as i32,
    );
    let mut expected = vec![(cell.0 as u16, cell.1 as u16)];
    for direction in case["path"]["directions"].as_array().unwrap() {
        let direction = direction.as_i64().unwrap();
        if direction == -1 {
            break;
        }
        let delta = crate::util::direction::DIRECTION_DELTAS[direction as usize];
        cell.0 += delta.0;
        cell.1 += delta.1;
        expected.push((cell.0 as u16, cell.1 as u16));
    }
    assert_eq!(
        actual, expected,
        "original full search and both finishing passes: {}",
        case["name"]
    );
    let snapshots = case["pass_snapshots"].as_array().unwrap();
    assert_eq!(snapshots.len(), 3);
    let height = case["height"].as_i64().unwrap();
    for snapshot in snapshots {
        for retained in snapshot["retained_heights"].as_array().unwrap() {
            assert_eq!(retained.as_i64().unwrap(), height);
        }
    }
}

fn spawn_mtnk(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    owner: &str,
    at: (u16, u16),
) -> u64 {
    let SimRuntime {
        simulation,
        resources,
    } = &mut scenario.runtime;
    let id = simulation
        .spawn_object("MTNK", owner, at.0, at.1, 0, &resources.rules)
        .expect("retail MTNK placed through the ordinary spawn owner");
    simulation.resolve_type_handles(&resources.rules);
    id
}

fn spawn_supplied_ground_mtnk(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    owner: &str,
    cell: (u16, u16),
    height: u8,
) -> u64 {
    let SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let id = sim
        .construct_object_limbo_at_height(
            "MTNK",
            owner,
            cell.0,
            cell.1,
            0,
            height,
            &resources.rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let terrain = sim.resolved_terrain.as_ref().unwrap();
    assert_eq!(
        foot_can_enter(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            id,
            terrain.native_cell_identity((cell.0 as i16, cell.1 as i16)),
            InfantryEntryArgs {
                direction: 0,
                height: i32::from(height),
                previous_cell: None,
            },
            &resources.rules,
        )
        .unwrap(),
        0
    );
    sim.reveal_constructed_object_at_height(
        id,
        cell.0,
        cell.1,
        0,
        height,
        crate::sim::world::PlacementEvidence::FootEntryAdmitted,
        &resources.rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap()
}

fn installed_route(
    scenario: &crate::headless_scenario::HeadlessScenario,
    id: u64,
    start: (u16, u16),
) -> Vec<(u16, u16)> {
    let queue = scenario
        .sim()
        .entities()
        .get(id)
        .unwrap()
        .navigation
        .path_replay();
    let route = queue.installed_cells(start);
    let reference = queue.reference_cell().expect("installed route reference");
    assert!(
        route.contains(&(reference.0 as u16, reference.1 as u16)),
        "Foot+558 {reference:?} is not on the route installed from {start:?}: {route:?}"
    );
    route
}

fn await_ordinary_route(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    id: u64,
) -> Vec<(u16, u16)> {
    let ordered = scenario
        .sim()
        .entities()
        .get(id)
        .unwrap()
        .navigation
        .path_replay()
        .clone();
    for _ in 0..MAX_TICKS {
        let sim = scenario.sim();
        let actor = sim.entities().get(id).expect("live ordinary Move receiver");
        assert!(
            crate::sim::movement::motion_query::is_moving(&actor) == Some(true),
            "Move remains scheduled before Find_Path"
        );
        let start = (actor.position.rx(), actor.position.ry());
        let facts = sim.path_grid().unwrap().cell(start.0, start.1).unwrap();
        assert_eq!(
            actor.position.z(),
            facts.ground_level + if actor.on_bridge() { 4 } else { 0 }
        );
        scenario.tick();
        let queue = scenario
            .sim()
            .entities()
            .get(id)
            .unwrap()
            .navigation
            .path_replay();
        if !queue.directions().is_empty() && *queue != ordered {
            return installed_route(scenario, id, start);
        }
    }
    panic!("ordinary Move never published its first route within {MAX_TICKS} ticks");
}

fn await_stopped_deck_pose(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    id: u64,
    cell: (u16, u16),
) {
    for _ in 0..MAX_TICKS {
        let sim = scenario.sim();
        let actor = sim.entities().get(id).expect("live stopped deck receiver");
        assert_eq!(
            (actor.position.rx(), actor.position.ry()),
            cell,
            "paid Stop head changed the native fixture cell"
        );
        assert!(actor.on_bridge());
        assert_eq!(actor.position.z(), 6);
        assert!(
            actor.navigation.nav_com().is_none(),
            "accepted Stop clears NavCom"
        );
        if actor.passive_acquire_mission() == crate::sim::mission::MissionType::Guard
            && !actor.body_facing.is_rotating(sim.session.binary_frame())
            && crate::sim::movement::motion_query::is_moving(actor) == Some(false)
        {
            return;
        }
        scenario.tick();
    }
    panic!("Stop never reached canonical stationary Guard deck state within {MAX_TICKS} ticks");
}
