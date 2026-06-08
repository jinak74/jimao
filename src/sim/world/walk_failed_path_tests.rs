use super::tests::fixture;
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::mission::MissionId;
use crate::sim::movement::find_path_goal_for_answer;
use crate::sim::world::Simulation;

fn human_house(sim: &mut Simulation) {
    let owner = sim.interner.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 0, 0);
    house.set_player_control_for_test(true);
    sim.houses.register(house);
}

fn engineer_at(sim: &mut Simulation, rules: &RuleSet, cell: (u16, u16)) -> u64 {
    let id = sim
        .spawn_object("ENGINEER", "Americans", cell.0, cell.1, 0, rules)
        .unwrap();
    sim.substrate
        .mission_assign_exact(
            id,
            MissionId::from_known(MissionType::Move),
            sim.session.binary_frame(),
        )
        .unwrap();
    id
}

fn order_walk(sim: &mut Simulation, rules: &RuleSet, id: u64, target: (u16, u16)) {
    assert!(
        sim.assign_infantry_destination(
            id,
            crate::sim::components::NavTargetRef::cell(target.0, target.1),
            rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap()
    );
}

fn hut_house(sim: &mut Simulation) {
    let soviets = sim.interner.intern("Soviets");
    sim.houses.get_or_register_for_test(soviets, || {
        crate::sim::house_state::HouseState::new(soviets, 1, None, false, 0, 0)
    });
}

pub(super) fn enclose(sim: &mut Simulation, rules: &RuleSet, centre: (u16, u16)) {
    hut_house(sim);
    for dx in -1i32..=1 {
        for dy in -1i32..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            sim.spawn_object(
                "CABHUT",
                "Soviets",
                (i32::from(centre.0) + dx) as u16,
                (i32::from(centre.1) + dy) as u16,
                0,
                rules,
            )
            .unwrap();
        }
    }
}

#[test]
fn far_failure_stops_walk_clears_target_and_queues_guard_for_a_human_house() {
    let (mut sim, rules, registry) = fixture();
    human_house(&mut sim);
    enclose(&mut sim, &rules, (15, 15));
    let id = engineer_at(&mut sim, &rules, (10, 10));
    let retries_before = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .navigation
        .path_runtime()
        .retries_left();
    order_walk(&mut sim, &rules, id, (15, 15));
    let guard = MissionId::from_known(MissionType::Guard);
    let mut frames = 0;
    for _ in 0..30 {
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        frames += 1;
        let mission = sim.substrate.entities.get(id).unwrap().mission.clone();
        if mission.queued() == guard || mission.current() == guard {
            break;
        }
    }

    let e = sim.substrate.entities.get(id).unwrap();
    assert!(
        e.mission.current() == guard || e.mission.queued() == guard,
        "no Guard after {frames} frames: {:?}/{:?}",
        e.mission.current(),
        e.mission.queued()
    );

    assert!(e.locomotor.as_ref().unwrap().walk_destination().is_none());
    assert_eq!(e.locomotor.as_ref().unwrap().walk_is_moving(), Some(false));
    assert!(e.navigation.nav_com().is_none());
    assert!(crate::sim::movement::motion_query::is_moving(&e) != Some(true));

    assert!(e.attack_target.target().is_none());

    assert!(!e.infantry.as_ref().unwrap().cell_entry_blocked());

    assert_eq!(e.navigation.path_runtime().retries_left(), retries_before);

    assert_eq!(e.navigation.path_runtime().movement_timer().duration(), 0);
    assert_eq!(e.position.rx(), 10);
    assert_eq!(e.position.ry(), 10);
}

#[test]
fn obstructed_target_beyond_close_enough_redirects_only_when_the_nearby_cell_is_closer() {
    let (mut sim, rules, _registry) = fixture();
    human_house(&mut sim);
    let id = engineer_at(&mut sim, &rules, (10, 10));

    hut_house(&mut sim);
    sim.spawn_object("CABHUT", "Soviets", 13, 10, 0, &rules)
        .unwrap();

    order_walk(&mut sim, &rules, id, (13, 10));
    let goal = find_path_goal_for_answer(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        id,
        DriveCoord::cell(13, 10, 0),
        6,
        &rules,
    )
    .unwrap();
    sim.apply_call_follow_ups_for_test(&rules);
    assert_eq!((goal.x / 256, goal.y / 256), (12, 10));
    let e = sim.substrate.entities.get(id).unwrap();
    let destination = e.locomotor.as_ref().unwrap().walk_destination().unwrap();
    assert_eq!((destination.x / 256, destination.y / 256), (12, 10));
    assert_eq!(
        e.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::Cell { rx: 12, ry: 10 })
    );

    order_walk(&mut sim, &rules, id, (12, 10));
    let goal = find_path_goal_for_answer(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        id,
        DriveCoord::cell(12, 10, 0),
        6,
        &rules,
    )
    .unwrap();
    assert_eq!((goal.x / 256, goal.y / 256), (12, 10));
}

#[test]
fn near_failure_returns_before_the_null_setter_and_guard_queue() {
    let (mut sim, rules, _) = fixture();
    human_house(&mut sim);
    let id = engineer_at(&mut sim, &rules, (10, 10));
    order_walk(&mut sim, &rules, id, (11, 10));
    sim.infantry_stop_driver(id, &rules).unwrap();

    sim.finish_find_path_failure(
        id,
        DriveCoord::cell(11, 10, 0),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let e = sim.substrate.entities.get(id).unwrap();
    assert_eq!(e.mission.queued(), MissionId::NONE);
    assert_eq!(
        e.mission.current(),
        MissionId::from_known(MissionType::Move)
    );

    assert!(e.locomotor.as_ref().unwrap().walk_destination().is_none());
    assert!(e.navigation.nav_com().is_some());
    assert!(!e.infantry.as_ref().unwrap().cell_entry_blocked());
}

#[test]
fn receiver_records_an_impassable_current_cell() {
    let (mut sim, rules, _) = fixture();
    human_house(&mut sim);
    let id = engineer_at(&mut sim, &rules, (10, 10));

    {
        let cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(10, 10)
            .unwrap();
        cell.land_type = 2;
        cell.speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
        cell.base_speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    }
    order_walk(&mut sim, &rules, id, (11, 10));
    let before = sim.state_hash();
    sim.infantry_stop_driver(id, &rules).unwrap();
    let e = sim.substrate.entities.get(id).unwrap();
    assert!(e.infantry.as_ref().unwrap().cell_entry_blocked());
    assert!(e.locomotor.as_ref().unwrap().walk_destination().is_none());
    assert_ne!(sim.state_hash(), before);
}

#[test]
fn jumpjet_infantry_damage_scatter_takes_the_infantry_setter() {
    use crate::sim::combat::{EntityDamageEvent, world_receiver};
    use crate::sim::components::NavTargetRef;
    let (mut sim, rules, registry) = super::tests::fixture_with_rules(
        "[JUMPJET]\nFraidycat=yes\n[Guard]\nScatter=yes\n[CombatDamage]\nPlayerScatter=yes\n",
    );
    let victim = sim
        .spawn_object("JUMPJET", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let attacker = engineer_at(&mut sim, &rules, (8, 10));
    sim.substrate
        .mission_assign_exact(
            victim,
            MissionId::from_known(MissionType::Guard),
            sim.session.binary_frame(),
        )
        .unwrap();
    sim.substrate
        .entities
        .get_mut(victim)
        .unwrap()
        .mission_leaf
        .set_infantry_doing_verified(-1)
        .unwrap();
    let attacker_house = sim.substrate.entities.get(attacker).unwrap().owner();
    let warhead = sim.interner.intern("SA");
    let event = EntityDamageEvent::area(victim, 10, 0, attacker, Some(attacker_house), warhead);
    world_receiver::commit_entities(
        &mut sim,
        &mut world_receiver::ReceiverRun::default(),
        &[event],
        None,
        &rules,
        Some(&registry),
        &mut Vec::new(),
    );
    let e = sim.substrate.entities.get(victim).unwrap();
    assert!(e.health.current() < 125);
    assert!(
        matches!(e.navigation.nav_com(), Some(NavTargetRef::Cell { .. })),
        "Scatter published the cell NavCom"
    );
    let state = e.locomotor.as_ref().unwrap().jumpjet_runtime().unwrap();
    assert!(state.moving(), "Jumpjet Move_To accepted the scatter cell");
    assert_eq!(
        state.phase(),
        1,
        "Scatter's immediate Process lifted him off"
    );
    assert_eq!(e.mission.queued(), MissionId::from_known(MissionType::Move));
}

#[test]
fn infantry_damage_scatter_reaches_the_ordinary_walk_process() {
    use crate::sim::combat::{EntityDamageEvent, world_receiver};
    use crate::sim::components::NavTargetRef;
    use crate::sim::movement::ground_pose::position_world_coord;
    let (mut sim, rules, registry) = super::tests::fixture_with_rules(
        "[General]\nFixtureOnly=1\n[ENGINEER]\nFraidycat=yes\n[Guard]\nScatter=yes\n[CombatDamage]\nPlayerScatter=yes\n",
    );
    assert!(rules.object("ENGINEER").unwrap().fraidycat);
    assert!(
        rules.general.player_scatter,
        "human Scatter input was parsed"
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let victim = engineer_at(&mut sim, &rules, (10, 10));
    let attacker = engineer_at(&mut sim, &rules, (8, 10));
    sim.substrate
        .mission_assign_exact(
            victim,
            MissionId::from_known(MissionType::Guard),
            sim.session.binary_frame(),
        )
        .unwrap();
    let e = sim.substrate.entities.get_mut(victim).unwrap();
    e.mission_leaf.set_infantry_doing_verified(-1).unwrap();

    e.attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(attacker)));
    let before = position_world_coord(&e.position);
    let facing = e.body_facing;
    let attacker_house = sim.substrate.entities.get(attacker).unwrap().owner();
    let warhead = sim.interner.intern("SA");
    let event = EntityDamageEvent::area(victim, 10, 0, attacker, Some(attacker_house), warhead);
    world_receiver::commit_entities(
        &mut sim,
        &mut world_receiver::ReceiverRun::default(),
        &[event],
        None,
        &rules,
        Some(&registry),
        &mut Vec::new(),
    );
    let e = sim.substrate.entities.get(victim).unwrap();
    assert_eq!(e.health.current(), 65);
    assert_eq!(e.body_facing, facing, "Scatter setter does not snap facing");
    assert_eq!(
        position_world_coord(&e.position),
        before,
        "no immediate Process for source Scatter"
    );
    let Some(NavTargetRef::Cell { rx, ry }) = e.navigation.nav_com() else {
        panic!("scatter cell");
    };
    assert_eq!(
        e.locomotor.as_ref().unwrap().walk_destination(),
        Some(DriveCoord::cell(rx, ry, 0))
    );
    assert!(
        e.navigation.path_replay().remaining_directions().is_empty(),
        "first path belongs to Process"
    );
    assert_eq!(e.locomotor.as_ref().unwrap().step_head(), None);
    assert_eq!(e.mission.queued(), MissionId::from_known(MissionType::Move));
    assert_eq!(e.infantry.as_ref().unwrap().fear_level(), 300);

    let e = sim.substrate.entities.get_mut(victim).unwrap();
    e.infantry.as_mut().unwrap().set_fear_level_for_test(0);
    e.attack_target.set_for_test(None);

    sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
    let e = sim.substrate.entities.get(victim).unwrap();
    assert_eq!(position_world_coord(&e.position), before);
    assert!(e.locomotor.as_ref().unwrap().step_head().is_some());
    sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
    assert_ne!(
        position_world_coord(&sim.substrate.entities.get(victim).unwrap().position),
        before
    );
    for _ in 0..200 {
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        if crate::sim::movement::motion_query::is_moving(
            sim.substrate.entities.get(victim).unwrap(),
        ) != Some(true)
        {
            break;
        }
    }
    let e = sim.substrate.entities.get(victim).unwrap();
    assert_eq!((e.position.rx(), e.position.ry()), (rx, ry));
    assert!(e.navigation.nav_com().is_none());
    assert!(e.locomotor.as_ref().unwrap().walk_destination().is_none());
}
