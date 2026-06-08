use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::components::{FootPathQueue, NavTargetRef};
use crate::sim::movement::FacingClass;
use crate::sim::pathfinding::code2_multiplier;
use crate::sim::world::cell_objects;
use crate::util::fixed_math::SIM_ONE;

const NORTH: u8 = 0;
const NORTH_EAST: u8 = 1;
const EAST: u8 = 2;

fn rules() -> RuleSet {

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=HUT\n\
         [TANK]\nStrength=300\nSpeed=6\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [HUT]\nStrength=100\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("[HUT]\nFoundation=1x1\n"))
        .expect("chain rules")
}

fn arena(rules: &RuleSet) -> Simulation {
    crate::sim::arena_fixture::rival_arena(rules, 0x429830)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, type_name: &str, cell: (u16, u16)) -> u64 {
    sim.spawn_object_at_height(type_name, "Americans", cell.0, cell.1, 0, 0, rules)
        .expect("spawns")
}

fn stopped(sim: &mut Simulation, rules: &RuleSet, cell: (u16, u16), head: Option<u8>) -> u64 {
    let id = spawn(sim, rules, "TANK", cell);
    let tank = sim.substrate.entities.get_mut(id).unwrap();
    tank.foot_speed.set_speed_fraction(SIM_ZERO);
    tank.body_facing = FacingClass::new(0, 0);
    tank.navigation
        .set_path_replay_for_test(FootPathQueue::for_test(
            head.into_iter().collect(),
            0,
            Some((cell.0 as i16, cell.1 as i16)),
        ));
    id
}

fn moving(sim: &mut Simulation, rules: &RuleSet, cell: (u16, u16), facing: u16) -> u64 {
    let id = stopped(sim, rules, cell, Some(NORTH));
    let tank = sim.substrate.entities.get_mut(id).unwrap();
    tank.foot_speed.set_speed_fraction(SIM_ONE);
    tank.body_facing = FacingClass::new(facing, 0);
    id
}

fn jams(sim: &Simulation, cell: (u16, u16)) -> bool {
    astar_code2_chain(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        cell,
        MovementLayer::Ground,
        None,
    )
    .expect("the arena has map cells")
    .jams
}

fn set_head(sim: &mut Simulation, id: u64, head: Option<u8>) {
    let queue = sim
        .substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .path_replay_mut();
    queue.set_directions_for_test(head.into_iter().collect());
    queue.set_cursor_for_test(0);
}

#[test]
fn a_building_jams_and_an_empty_cell_clears() {
    let rules = rules();
    let mut sim = arena(&rules);
    let hut = spawn(&mut sim, &rules, "HUT", (11, 10));
    assert_eq!(
        cell_objects(
            &sim.substrate.occupancy,
            &sim.terrain_objects,
            (11, 10),
            MovementLayer::Ground
        )
        .next(),
        Some(CellObjectMember::Entity(hut))
    );

    assert!(jams(&sim, (11, 10)));
    assert!(!jams(&sim, (12, 10)));
}

#[test]
fn a_chain_off_the_map_is_not_shared() {
    let rules = rules();
    let mut sim = arena(&rules);
    let tank = stopped(&mut sim, &rules, (31, 10), Some(EAST));
    let walk = |sim: &Simulation| {
        let chain = astar_code2_chain(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            (31, 10),
            MovementLayer::Ground,
            None,
        )
        .expect("the arena has map cells");
        (chain.jams, chain.shared)
    };

    assert_eq!(walk(&sim), (false, false), "east of (31,10) is off the map");
    set_head(&mut sim, tank, Some(NORTH));
    assert_eq!(walk(&sim), (false, true));
}

#[test]
fn a_stopped_foot_heads_for_its_path_head() {
    let rules = rules();
    let mut sim = arena(&rules);
    spawn(&mut sim, &rules, "HUT", (11, 10));
    let tank = stopped(&mut sim, &rules, (10, 10), Some(EAST));
    sim.substrate.entities.get_mut(tank).unwrap().body_facing = FacingClass::new(0x4000, 0);

    assert!(jams(&sim, (10, 10)), "the head steps east onto the hut");
    set_head(&mut sim, tank, Some(NORTH));
    assert!(!jams(&sim, (10, 10)), "the head steps north onto nothing");
    set_head(&mut sim, tank, None);
    assert!(!jams(&sim, (10, 10)), "no head clears, facing east or not");
}

#[test]
fn a_tube_head_word_steps_north() {
    let rules = rules();
    let mut sim = arena(&rules);
    spawn(&mut sim, &rules, "HUT", (10, 9));
    stopped(&mut sim, &rules, (10, 10), Some(8));

    assert!(jams(&sim, (10, 10)));
}

#[test]
fn a_moving_foot_heads_along_its_facing() {
    let rules = rules();
    let mut sim = arena(&rules);
    spawn(&mut sim, &rules, "HUT", (11, 10));
    let tank = moving(&mut sim, &rules, (10, 10), 0x4000);

    assert!(jams(&sim, (10, 10)), "facing east, onto the hut");
    for (facing, onto_hut) in [(0x3000, true), (0x2FFF, false), (0, false)] {
        sim.substrate.entities.get_mut(tank).unwrap().body_facing = FacingClass::new(facing, 0);
        assert_eq!(jams(&sim, (10, 10)), onto_hut, "facing {facing:#06x}");
    }
    assert_eq!(dir_from_facing16(0x2FFF), NORTH_EAST);
}

#[test]
fn the_chain_jams_after_ten_foots() {
    let rules = rules();
    let mut sim = arena(&rules);
    for x in 5..=13 {
        stopped(&mut sim, &rules, (x, 10), Some(EAST));
    }
    assert!(!jams(&sim, (5, 10)), "nine Foots, then an empty cell");

    stopped(&mut sim, &rules, (14, 10), Some(EAST));
    assert!(jams(&sim, (5, 10)), "ten Foots");
}

#[test]
fn a_bridge_cell_lists_a_bridge_occupant_on_its_deck() {
    let rules = rules();
    let mut sim = arena(&rules);
    spawn(&mut sim, &rules, "HUT", (11, 10));
    let tank = stopped(&mut sim, &rules, (10, 10), Some(EAST));
    let set_on_bridge = |sim: &mut Simulation, on: bool| {
        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .set_on_bridge(on);
    };
    let set_level = |sim: &mut Simulation, cell: (u16, u16), level: u8| {
        let terrain = sim.resolved_terrain.as_mut().unwrap();
        terrain.cell_mut_for_test(cell.0, cell.1).unwrap().level = level;
    };

    set_on_bridge(&mut sim, true);
    assert!(jams(&sim, (10, 10)), "no bridge: the ground list");

    let terrain = sim.resolved_terrain.as_mut().unwrap();
    terrain
        .cell_mut_for_test(11, 10)
        .unwrap()
        .bridge_facts
        .raw_flags |= 0x100;
    assert!(!jams(&sim, (10, 10)), "on a bridge: the empty deck list");

    set_on_bridge(&mut sim, false);
    assert!(jams(&sim, (10, 10)), "level with the cell: the ground list");
    set_level(&mut sim, (10, 10), 3);
    assert!(!jams(&sim, (10, 10)), "three levels up: the deck list");
    set_level(&mut sim, (10, 10), 2);
    assert!(jams(&sim, (10, 10)), "two levels up: the ground list");
}

#[test]
fn a_jammed_chain_detours_the_route_and_a_clear_one_runs_through() {
    let rules = rules();
    for (head, through) in [(EAST, true), (NORTH, false)] {
        let mut sim = arena(&rules);
        spawn(&mut sim, &rules, "HUT", (10, 9));
        spawn(&mut sim, &rules, "HUT", (10, 11));
        let blocker = stopped(&mut sim, &rules, (10, 10), Some(head));
        sim.substrate
            .entities
            .get_mut(blocker)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(10, 5)));
        let tank = spawn(&mut sim, &rules, "TANK", (9, 10));
        let request = FootPathRequest::track(
            &sim.substrate.entities,
            tank,
            DriveCoord::cell(11, 10, 0),
            0,
            sim.playfield_bounds(),
        )
        .unwrap();

        assert_eq!(
            sim.foot_find_path(&request, &rules, None, &mut FrameEffects::default()),
            Ok(FindPathResult::Route)
        );
        let route = sim
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .navigation
            .path_replay()
            .route_cells();
        assert_eq!(route.contains(&(10, 10)), through, "head {head}: {route:?}");
        assert_eq!(route.last(), Some(&(11, 10)));
    }
}
