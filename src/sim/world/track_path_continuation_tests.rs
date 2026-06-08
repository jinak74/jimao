use super::tests::fixture_with_rules;
use super::walk_failed_path_tests::enclose;
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::{DriveCoord, FootPathQueue, NavTargetRef};
use crate::sim::mission::MissionId;
use crate::sim::movement::begin_track_end_continuation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::movement::current_speed_for_test;
use crate::sim::movement::force_track;
use crate::sim::movement::path_batch::batch_path_searches;
use crate::sim::movement::path_batch::finish_batched_path_searches;
use crate::sim::movement::{FindPathResult, FootPathOutcome};
use crate::sim::world::Simulation;
use crate::sim::world::entry_test_fixture::fixture_with_rules_and_fixed_art;
use crate::sim::world::sim_state_access::rng_state;
use serde_json::{Value, json};

fn depot_is_servicing(sim: &Simulation, depot: u64, unit: u64) -> bool {
    sim.substrate.entities.get(depot).is_some_and(|building| {
        building.seldom.radio_contacts.contains(unit)
            && building.mission.current().known() == Some(MissionType::Repair)
            && building.mission.handler_state() == 2
    }) && sim.substrate.entities.get(unit).is_some_and(|contact| {
        contact.seldom.radio_contacts.contains(depot)
            && contact
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| !locomotor.is_powered())
    })
}

const UNITS: &str = "[VehicleTypes]\n0=DRV\n1=SHP\n\
    [DRV]\nStrength=300\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
    Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    [SHP]\nStrength=300\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
    Locomotor={2BEA74E1-7CCA-11D3-BE14-00104B62A16C}\n";

fn cell(v: &Value) -> (u16, u16) {
    (v[0].as_u64().unwrap() as u16, v[1].as_u64().unwrap() as u16)
}

fn unit(
    input: &Value,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    u64,
) {
    let (mut sim, mut rules, registry) = fixture_with_rules(UNITS);
    rules.general.path_delay = 0.01;
    rules.general.blockage_path_delay_ticks = 22;
    assert_eq!(rules.general.path_delay_ticks(), 9);
    rules.general.close_enough = input["close_enough"].as_i64().unwrap_or(128) as i32;
    let owner = sim.interner.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 0, 0);
    house.set_player_control_for_test(input["human"] != false);
    sim.houses.register(house);
    let kind = if input["family"] == "drive" {
        "DRV"
    } else {
        "SHP"
    };
    sim.session.set_binary_frame_for_test(100);
    let id = sim
        .spawn_object(kind, "Americans", 10, 10, 0, &rules)
        .unwrap();
    let mission = input["mission"]
        .as_i64()
        .map_or(MissionType::Guard, |m| match m {
            2 => MissionType::Move,
            5 => MissionType::Guard,
            7 => MissionType::Enter,
            11 => MissionType::AreaGuard,
            _ => panic!("unmapped mission {m}"),
        });
    sim.substrate
        .mission_assign_exact(id, MissionId::from_known(mission), 100)
        .unwrap();
    let e = sim.substrate.entities.get_mut(id).unwrap();
    e.navigation
        .set_path_replay_for_test(FootPathQueue::for_test(vec![2, 3, 4, 5], 0, Some((9, 8))));
    (sim, rules, registry, id)
}

fn order(sim: &mut Simulation, rules: &RuleSet, id: u64, target: (u16, u16)) {
    assert!(sim.set_unit_destination(
        id,
        crate::sim::components::NavTargetRef::cell(target.0, target.1),
        rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    ));
}

fn route_installed(e: &crate::sim::game_entity::GameEntity) -> bool {
    let words = &e.navigation.path_replay().directions();
    !words.is_empty() && !words.contains(&u8::MAX)
}

fn words(queue: &FootPathQueue) -> Vec<i32> {
    queue
        .directions()
        .iter()
        .take(4)
        .map(|&v| if v == u8::MAX { -1 } else { i32::from(v) })
        .collect()
}

fn compare(sim: &Simulation, id: u64, row: &Value, outcome: Option<FootPathOutcome>) {
    let e = sim.substrate.entities.get(id).unwrap();
    let state = &row["state"];
    let (destination, head, selector) = if row["input"]["family"] == "drive" {
        let d = e
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap();
        (d.destination(), d.head_to(), d.track().turn_index())
    } else {
        let s = e
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap();
        (s.destination(), s.head_to(), s.track().turn_index())
    };
    let p = e.navigation.path_runtime();
    let nav = e.navigation.nav_com().map(|n| match n {
        NavTargetRef::Cell { rx, ry } => json!([rx, ry]),
        other => panic!("cell fixture, got {other:?}"),
    });
    let destination = destination.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    let mut fields = vec![
        (
            "destination",
            json!([destination.x, destination.y, destination.z]),
        ),
        ("nav", json!(nav)),
        ("retries", json!(p.retries_left())),
        (
            "movement_timer",
            json!([
                p.movement_timer().start_frame(),
                p.movement_timer().duration()
            ]),
        ),
        (
            "blocked_timer",
            json!([
                p.blocked_timer().start_frame(),
                p.blocked_timer().duration()
            ]),
        ),
        ("mission", json!(e.mission.current().raw())),
        ("queued", json!(e.mission.queued().raw())),
    ];

    if state["returned"] == true {
        let head = head.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        fields.push(("head", json!([head.x, head.y, head.z])));
        fields.push(("selector", json!(selector)));
        fields.push(("path", json!(words(e.navigation.path_replay()))));
    }
    for (key, actual) in fields {
        assert_eq!(actual, state[key], "{key}: {row}");
    }
    if let Some(outcome) = outcome {
        let expected = if state["returned"] == true {
            FootPathOutcome::Returned
        } else {
            FootPathOutcome::Resume
        };
        assert_eq!(outcome, expected, "{row}");
    }
}

#[test]
fn depot_release_and_pad_entry_route_through_find_path() {
    let depot_rules = format!(
        "{UNITS}[BuildingTypes]\n1=DEPOT\n\
         [DEPOT]\nStrength=800\nUnitRepair=yes\nNumberImpassableRows=1\n"
    );
    let (mut sim, rules, registry) = fixture_with_rules_and_fixed_art(
        &depot_rules,
        &crate::rules::ini_parser::IniFile::from_str(
            "[CABHUT]\nFoundation=1x1\n[DEPOT]\nFoundation=3x3\n",
        ),
    );
    let owner = sim.interner.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 5000, 0);
    house.set_player_control_for_test(true);
    sim.houses.register(house);
    let depot = sim
        .spawn_object("DEPOT", "Americans", 16, 9, 0, &rules)
        .unwrap();
    let footprint = |(x, y): (u16, u16)| (16..19).contains(&x) && (9..12).contains(&y);
    let pad = (17, 10);
    let first = sim
        .spawn_object("DRV", "Americans", 20, 10, 0, &rules)
        .unwrap();
    let waiter = sim
        .spawn_object("DRV", "Americans", 10, 10, 0, &rules)
        .unwrap();
    for (tank, hp) in [(first, 290), (waiter, 150)] {
        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .health
            .set_for_test(hp);
        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::clicked_mission(
                tank,
                MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(depot)
            ),
            Some(&rules),
        ));
    }
    let exit = (16, 12);
    let mut first_released = false;
    let mut first_exited = false;
    let mut waiter_on_pad = false;
    for _ in 0..3000 {
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        for tank in [first, waiter] {
            let e = sim.substrate.entities.get(tank).unwrap();
            let at = (e.position.rx(), e.position.ry());
            assert!(
                !footprint(at) || at.0 > 16,
                "tank {tank} entered the impassable west column at {at:?}"
            );
        }
        if !first_released
            && !sim
                .substrate
                .entities
                .get(first)
                .unwrap()
                .seldom
                .radio_contacts
                .contains(depot)
        {
            first_released = true;
            let a = sim.substrate.entities.get(first).unwrap();
            assert_eq!(
                a.navigation.nav_com(),
                Some(NavTargetRef::cell(exit.0, exit.1))
            );
            assert_eq!((a.position.rx(), a.position.ry()), pad);
        }
        let a = sim.substrate.entities.get(first).unwrap();
        first_exited |= first_released && (a.position.rx(), a.position.ry()) == exit;
        if first_exited && depot_is_servicing(&sim, depot, waiter) {
            let e = sim.substrate.entities.get(waiter).unwrap();
            assert_eq!((e.position.rx(), e.position.ry()), pad);
            waiter_on_pad = true;
            break;
        }
    }
    let e = sim.substrate.entities.get(waiter).unwrap();
    assert!(
        first_exited && waiter_on_pad,
        "released {first_released} exited {first_exited}: waiter at {:?} pending {:?} nav {:?} \
         mission {:?}",
        (e.position.rx(), e.position.ry()),
        e.pending_entry(),
        e.navigation.nav_com(),
        e.mission.current(),
    );
}

fn teleporter_bound_for_its_refinery(
    at: (u16, u16),
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    u64,
) {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::FacingClass;
    let refinery_rules = format!(
        "{}[TLP]\nStrength=300\nSpeed=6\nSpeedType=Track\nMovementZone=Crusher\n\
         Crusher=yes\nHarvester=yes\nDock=REFN\nTeleporter=yes\n\
         Locomotor={{4A582747-9839-11d1-B709-00A024DDAFD1}}\n\
         [BuildingTypes]\n1=REFN\n\
         [REFN]\nStrength=800\nDockUnload=yes\n",
        UNITS.replace("1=SHP\n", "1=SHP\n2=TLP\n")
    );
    let (mut sim, rules, registry) = fixture_with_rules_and_fixed_art(
        &refinery_rules,
        &crate::rules::ini_parser::IniFile::from_str(
            "[CABHUT]\nFoundation=1x1\n[REFN]\nFoundation=3x3\n",
        ),
    );
    let owner = sim.interner.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 5000, 0);
    house.set_player_control_for_test(true);
    sim.houses.register(house);
    let refinery = sim
        .spawn_object("REFN", "Americans", 16, 9, 0, &rules)
        .unwrap();
    let miner = sim
        .spawn_object("TLP", "Americans", at.0, at.1, 0, &rules)
        .unwrap();

    sim.assign_destination_represented(
        miner,
        Some(NavTargetRef::cell(16, 10)),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let e = sim.substrate.entities.get_mut(miner).unwrap();
    assert_eq!(
        e.locomotor.as_ref().map(|loco| loco.active_kind()),
        Some(LocomotorKind::Drive)
    );
    e.seldom.radio_contacts.set_slot(0, refinery);

    e.body_facing = FacingClass::with_rate_of(2 << 13, &e.body_facing);
    sim.session.set_binary_frame_for_test(100);
    (sim, rules, registry, miner)
}

fn teleporter_behind_a_moving_tank() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    u64,
) {
    let (mut sim, rules, registry, miner) = teleporter_bound_for_its_refinery((13, 10));
    for y in [9, 11] {
        sim.spawn_object("CABHUT", "Americans", 14, y, 0, &rules)
            .unwrap();
    }
    let tank = sim
        .spawn_object("DRV", "Americans", 14, 10, 0, &rules)
        .unwrap();
    sim.assign_destination_represented(
        tank,
        Some(NavTargetRef::cell(14, 2)),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .navigation
            .nav_com()
            .is_some()
    );
    (sim, rules, registry, miner)
}

fn process_drive(sim: &mut Simulation, miner: u64, rules: &RuleSet) -> Result<bool, String> {
    sim.run_track_process_movement(
        miner,
        crate::sim::movement::track_process::TrackFamily::Drive,
        crate::sim::movement::ProcessMovementArgs::OUTER,
        rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
}

fn assert_stopped_for_enter(sim: &Simulation, miner: u64) {
    use crate::sim::movement::track_process::TrackFamily;
    let e = sim.substrate.entities.get(miner).unwrap();
    assert_eq!(
        e.mission.current(),
        MissionId::NONE,
        "the Teleporter arm ran"
    );
    assert_eq!(
        e.mission.queued(),
        MissionId::from_known(MissionType::Enter)
    );
    let loco = e.locomotor.as_ref().unwrap();
    assert_eq!(loco.track_destination(TrackFamily::Drive), None);
}

#[test]
fn a_teleporter_its_redirect_stops_takes_its_last_step_without_a_destination() {
    use crate::sim::movement::track_process::TrackFamily;
    let (mut sim, rules, _, miner) = teleporter_bound_for_its_refinery((14, 10));

    assert_eq!(process_drive(&mut sim, miner, &rules), Ok(false));

    assert_stopped_for_enter(&sim, miner);
    let e = sim.substrate.entities.get(miner).unwrap();
    assert_eq!(e.navigation.nav_com(), None, "the NULL destination");
    assert!(
        e.locomotor
            .as_ref()
            .unwrap()
            .track_head(TrackFamily::Drive)
            .is_some(),
        "the Drive steps toward the redirect cell"
    );
}

#[test]
fn a_teleporter_its_redirect_stops_waits_behind_a_moving_tank_without_a_destination() {
    use crate::sim::movement::track_process::TrackFamily;
    let (mut sim, rules, _, miner) = teleporter_behind_a_moving_tank();

    assert_eq!(process_drive(&mut sim, miner, &rules), Ok(false));

    assert_stopped_for_enter(&sim, miner);
    let e = sim.substrate.entities.get(miner).unwrap();
    assert_eq!(e.navigation.nav_com(), None, "the NULL destination");
    assert_eq!((e.position.rx(), e.position.ry()), (13, 10));
    assert!(
        e.locomotor
            .as_ref()
            .unwrap()
            .track_head(TrackFamily::Drive)
            .is_none(),
        "the ladder cleared the head"
    );
    assert!(
        words(e.navigation.path_replay()).starts_with(&[-1, 2]),
        "the redirect's route without its head word: {:?}",
        words(e.navigation.path_replay())
    );
}

#[test]
fn batched_the_teleporter_ladder_waits_and_keeps_the_redirect_navcom() {
    let (mut sim, rules, _, miner) = teleporter_behind_a_moving_tank();
    batch_path_searches(&mut sim.path_batch);

    for frame in 100..103 {
        sim.session.set_binary_frame_for_test(frame);
        sim.answer_batched_work(&rules, None);
        assert_eq!(
            process_drive(&mut sim, miner, &rules),
            Ok(false),
            "frame {frame}"
        );
        finish_batched_path_searches(&mut sim.path_batch);
    }

    assert_stopped_for_enter(&sim, miner);
    let e = sim.substrate.entities.get(miner).unwrap();
    assert!(e.navigation.nav_com().is_some(), "no NULL destination");
    assert!(
        e.navigation.path_runtime().path_blocked(),
        "the ladder latched its blockage and waited"
    );
    assert_eq!((e.position.rx(), e.position.ry()), (13, 10));
}

#[test]
fn a_teleporter_and_a_hover_unit_are_serviced_at_a_depot() {

    let depot_rules = format!(
        "{}[TLP]\nStrength=300\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
         Teleporter=yes\nLocomotor={{4A582747-9839-11d1-B709-00A024DDAFD1}}\n\
         [HOV]\nStrength=300\nSpeed=6\nSpeedType=Hover\nMovementZone=Normal\n\
         Locomotor={{4A582742-9839-11d1-B709-00A024DDAFD1}}\n\
         [BuildingTypes]\n1=DEPOT\n\
         [DEPOT]\nStrength=800\nUnitRepair=yes\nNumberImpassableRows=1\n",
        UNITS.replace("1=SHP\n", "1=SHP\n2=TLP\n3=HOV\n")
    );
    for (kind, at) in [("TLP", (10, 10)), ("HOV", (22, 10))] {
        let (mut sim, rules, registry) = fixture_with_rules_and_fixed_art(
            &depot_rules,
            &crate::rules::ini_parser::IniFile::from_str(
                "[CABHUT]\nFoundation=1x1\n[DEPOT]\nFoundation=3x3\n",
            ),
        );
        let owner = sim.interner.intern("Americans");
        let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 5000, 0);
        house.set_player_control_for_test(true);
        sim.houses.register(house);
        let depot = sim
            .spawn_object("DEPOT", "Americans", 16, 9, 0, &rules)
            .unwrap();
        let id = sim
            .spawn_object(kind, "Americans", at.0, at.1, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(150);
        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::clicked_mission(
                id,
                MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(depot)
            ),
            Some(&rules),
        ));

        let mut serviced = false;
        let mut left = kind == "HOV";
        for _ in 0..1500 {
            sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
            let e = sim.substrate.entities.get(id).unwrap();
            serviced |= depot_is_servicing(&sim, depot, id);
            if serviced && left {
                break;
            }
            let on_footprint =
                (16..19).contains(&e.position.rx()) && (9..12).contains(&e.position.ry());
            let teleport = e.locomotor.as_ref().is_some_and(|loco| {
                loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Teleport
            });
            if serviced && !e.seldom.radio_contacts.contains(depot) && !on_footprint && teleport {
                left = true;
                break;
            }
        }
        let e = sim.substrate.entities.get(id).unwrap();
        assert!(
            serviced && left,
            "{kind}: serviced {serviced}: cell {:?} pending {:?} nav {:?} loco {:?}",
            (e.position.rx(), e.position.ry()),
            e.pending_entry(),
            e.navigation.nav_com(),
            e.locomotor.as_ref().map(|loco| loco.active_kind()),
        );
    }
}

fn visit(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    id: u64,
    frame: u32,
) {
    sim.session.set_binary_frame_for_test(frame);

    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission_leaf
        .set_foot_idle_entry_latch(0);
    let grid = sim.path_grid.clone();
    sim.process_ground_locomotor_for_test(id, Some(rules), grid.as_deref(), Some(registry))
        .unwrap();
}

#[test]
fn forced_track_end_requests_its_own_cell_in_the_same_process() {
    use crate::sim::movement::track_head::committed_track_head;
    let (mut sim, rules, registry, id) = unit(&json!({"family": "drive"}));

    let e = sim.substrate.entities.get_mut(id).unwrap();
    e.navigation
        .set_path_replay_for_test(FootPathQueue::default());
    e.mover_facts.set_drive_accelerates_for_test(false);
    let head = DriveCoord {
        x: 10 * 256,
        y: 11 * 256,
        z: 0,
    };
    assert!(force_track(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.path_grid,
        &sim.resolved_terrain,
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        id,
        0x47,
        head,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    for frame in 101..300 {
        visit(&mut sim, &rules, &registry, id, frame);
        let e = sim.substrate.entities.get(id).unwrap();
        if committed_track_head(e).is_some() {
            continue;
        }
        assert!(e.navigation.nav_com().is_none());
        assert_eq!(
            e.locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .unwrap()
                .destination(),
            None
        );

        let timer = e.navigation.path_runtime().movement_timer();
        assert_eq!(
            (timer.start_frame(), timer.duration()),
            (frame as i32, rules.general.path_delay_ticks())
        );
        assert!(
            crate::sim::movement::motion_query::is_moving(&e) != Some(true),
            "nothing schedules it again"
        );
        let cell = (e.position.rx(), e.position.ry());
        for later in frame + 1..frame + 10 {
            visit(&mut sim, &rules, &registry, id, later);
            let e = sim.substrate.entities.get(id).unwrap();
            let timer = e.navigation.path_runtime().movement_timer();
            assert_eq!(timer.start_frame(), frame as i32, "frame {later} searched");
            assert_eq!((e.position.rx(), e.position.ry()), cell);
        }
        return;
    }
    panic!("the forced track never ended");
}

fn drive_to_first_head(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    id: u64,
) -> (DriveCoord, u32) {
    use crate::sim::movement::track_head::committed_track_head;
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .body_facing
        .snap(0x4000, 0);
    order(sim, rules, id, (20, 10));
    for frame in 101..200 {
        visit(sim, rules, registry, id, frame);
        if let Some(head) = committed_track_head(sim.substrate.entities.get(id).unwrap()) {
            return (head, frame + 1);
        }
    }
    panic!("the unit never committed a head");
}

fn visit_until_head_changes(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    id: u64,
    head: DriveCoord,
    mut frame: u32,
) -> u32 {
    use crate::sim::movement::track_head::committed_track_head;
    loop {
        assert!(frame < 400, "the running track never ended");
        visit(sim, rules, registry, id, frame);
        if committed_track_head(sim.substrate.entities.get(id).unwrap()) != Some(head) {
            return frame;
        }
        frame += 1;
    }
}

#[test]
fn null_destination_mid_track_stops_the_tank_at_its_track_end() {
    let destination = |sim: &Simulation, id: u64| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination()
    };
    for caller in ["ordered attack", "retaliation", "owner change"] {
        let (mut sim, rules, registry, id) = unit(&json!({"family": "drive"}));
        let (head, frame) = drive_to_first_head(&mut sim, &rules, &registry, id);
        match caller {
            "ordered attack" => {
                sim.assign_null_destination(id, &rules);
            }
            "retaliation" => {
                let attacker = sim
                    .spawn_object("DRV", "Russians", 20, 20, 0, &rules)
                    .unwrap();
                assert!(sim.override_mission_on_damage_response(
                    id,
                    attacker,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                ));
                assert_eq!(
                    sim.substrate
                        .entities
                        .get(id)
                        .unwrap()
                        .navigation
                        .suspended_nav_com(),
                    Some(NavTargetRef::cell(20, 10))
                );
            }
            _ => {
                let owner = sim.interner.intern("Russians");
                sim.houses
                    .register(crate::sim::house_state::HouseState::new(
                        owner, 1, None, false, 0, 0,
                    ));
                sim.change_owner_with_rules(
                    id,
                    owner,
                    &rules,
                    Some(&registry),
                    &mut crate::sim::world::FrameEffects::default(),
                );
            }
        }
        let e = sim.substrate.entities.get(id).unwrap();
        assert!(e.navigation.nav_com().is_none(), "{caller}");
        assert!(destination(&sim, id).is_none(), "{caller}");
        for frame in frame..frame + 120 {
            visit(&mut sim, &rules, &registry, id, frame);
        }
        let e = sim.substrate.entities.get(id).unwrap();
        assert!(destination(&sim, id).is_none(), "{caller}");
        assert!(
            crate::sim::movement::motion_query::is_moving(&e) != Some(true),
            "{caller}: nothing re-armed the old destination"
        );
        if caller == "ordered attack" {
            assert!(e.navigation.nav_com().is_none());
            assert!(!e.navigation.pending_destination_setter());
        }
        assert_eq!(
            (e.position.rx(), e.position.ry()),
            ((head.x / 256) as u16, (head.y / 256) as u16),
            "{caller}: the tank stopped at the head of its running track"
        );
    }
}

#[test]
fn a_still_drive_is_reaimed_at_its_navcom_by_the_outer_process_unless_guarding() {
    for (mission, reaimed) in [(2, Some((14, 10))), (5, None)] {
        let (mut sim, rules, registry, id) = unit(&json!({"family": "drive", "mission": mission}));
        let e = sim.substrate.entities.get_mut(id).unwrap();
        e.navigation
            .set_path_replay_for_test(FootPathQueue::default());
        e.navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(14, 10)));
        visit(&mut sim, &rules, &registry, id, 101);
        let e = sim.substrate.entities.get(id).unwrap();
        let destination = e
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .and_then(|r| r.destination())
            .map(|d| (d.x / 256, d.y / 256));
        assert_eq!(destination, reaimed, "mission {mission}");
        assert_eq!(e.navigation.nav_com(), Some(NavTargetRef::cell(14, 10)));
        assert!(!e.navigation.pending_destination_setter());
        assert!(
            crate::sim::movement::track_head::committed_track_head(e).is_none(),
            "the tail follows: no Process_Movement in this visit"
        );
    }
}

#[test]
fn restore_mid_track_heads_for_the_restored_order_at_the_track_end() {
    let (mut sim, rules, registry, id) = unit(&json!({"family": "drive"}));
    let (head, frame) = drive_to_first_head(&mut sim, &rules, &registry, id);
    let attacker = sim
        .spawn_object("DRV", "Russians", 20, 20, 0, &rules)
        .unwrap();
    assert!(sim.override_mission_on_damage_response(
        id,
        attacker,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    sim.session.set_binary_frame_for_test(frame);
    order(&mut sim, &rules, id, (10, 16));
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .attack_target
        .set_for_test(None);
    assert!(
        sim.mission_restore_represented(
            id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap()
    );
    let e = sim.substrate.entities.get(id).unwrap();
    assert_eq!(e.navigation.nav_com(), Some(NavTargetRef::cell(20, 10)));
    assert!(
        !e.navigation.pending_destination_setter(),
        "the setter ran; none is owed"
    );
    let drive = e
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .unwrap();
    let restored = drive.destination().unwrap();
    assert_eq!((restored.x / 256, restored.y / 256), (20, 10));
    assert_eq!(
        crate::sim::movement::track_head::committed_track_head(e),
        Some(head)
    );
    assert_eq!(crate::sim::movement::movement_goal_cell(e), Some((20, 10)));
    let ended = visit_until_head_changes(&mut sim, &rules, &registry, id, head, frame);
    let e = sim.substrate.entities.get(id).unwrap();
    let destination = e
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .unwrap()
        .destination()
        .unwrap();
    assert_eq!((destination.x / 256, destination.y / 256), (20, 10));
    assert!(!e.navigation.pending_destination_setter());
    assert!(
        crate::sim::movement::movement_goal_cell(e) == Some((20, 10)) && route_installed(e),
        "frame {ended}: the Process that ended the track requested the restored route"
    );
}

#[test]
fn track_end_frame_spends_one_speed_budget() {
    use crate::sim::movement::track_head::committed_track_head;
    for family in ["drive", "ship"] {
        let (mut sim, rules, registry, id) = unit(&json!({"family": family}));
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .body_facing
            .snap(0x4000, 0);
        order(&mut sim, &rules, id, (20, 10));
        let grid = sim.path_grid.clone();
        let progress = |sim: &Simulation| {
            let e = sim.substrate.entities.get(id).unwrap();
            let residual = if family == "drive" {
                e.locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap()
                    .track()
                    .residual()
            } else {
                e.locomotor
                    .as_ref()
                    .and_then(|l| l.selected_ship_runtime())
                    .and_then(|r| r.retained())
                    .unwrap()
                    .track()
                    .residual()
            };
            (
                committed_track_head(e),
                residual,
                current_speed_for_test(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    id,
                    &rules,
                ),
            )
        };
        let mut checked = 0;
        let mut previous_speed = None;
        for frame in 101..400 {
            let (head_before, residual_before, _) = progress(&sim);
            sim.session.set_binary_frame_for_test(frame);
            let stats = sim
                .process_ground_locomotor_for_test(
                    id,
                    Some(&rules),
                    grid.as_deref(),
                    Some(&registry),
                )
                .unwrap();
            let (head_after, _, speed) = progress(&sim);
            let ended = head_before.is_some() && head_after.is_some() && head_after != head_before;
            if ended && previous_speed == Some(speed) && speed > 7 {
                assert!(
                    7 * stats.moved_steps as i32 <= residual_before + speed + 7,
                    "{family} frame {frame}: {} steps from residual {residual_before} and speed {speed}",
                    stats.moved_steps
                );
                checked += 1;
            }
            previous_speed = Some(speed);
            let e = sim.substrate.entities.get(id).unwrap();
            if (e.position.rx(), e.position.ry()) == (20, 10) && head_after.is_none() {
                break;
            }
        }
        assert!(
            checked >= 2,
            "{family}: {checked} cruise track ends checked"
        );
    }
}

#[test]
fn queued_waypoint_arrival_returns_before_the_continuation() {
    use crate::sim::movement::track_head::committed_track_head;
    let (mut sim, rules, registry, id) = unit(&json!({"family": "drive", "mission": 2}));
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .body_facing
        .snap(0x4000, 0);
    order(&mut sim, &rules, id, (12, 10));
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .push_nav_queue_for_test(NavTargetRef::cell(14, 10));
    for frame in 101..400 {
        visit(&mut sim, &rules, &registry, id, frame);
        let e = sim.substrate.entities.get(id).unwrap();
        if e.navigation.nav_com() != Some(NavTargetRef::cell(14, 10)) {
            continue;
        }
        assert_eq!((e.position.rx(), e.position.ry()), (12, 10));
        assert!(!e.navigation.pending_destination_setter(), "the setter ran");
        let destination = e
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .and_then(|r| r.destination())
            .expect("the setter's Move_To");
        assert_eq!((destination.x / 256, destination.y / 256), (14, 10));
        assert!(committed_track_head(e).is_none());
        assert!(
            e.navigation.path_replay().remaining_directions().is_empty(),
            "frame {frame}: the arrival Process requested no route"
        );
        visit(&mut sim, &rules, &registry, id, frame + 1);
        let e = sim.substrate.entities.get(id).unwrap();
        assert!(!e.navigation.pending_destination_setter());
        assert!(
            crate::sim::movement::movement_goal_cell(e) == Some((14, 10)) && route_installed(e),
            "the next Process requested the waypoint route"
        );
        return;
    }
    panic!("the unit never took its waypoint");
}

const WALK_AND_HOVER: &str = "[HOV]\nStrength=300\nSpeed=6\nSpeedType=Hover\n\
    MovementZone=Normal\nLocomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n\
    [WLK]\nStrength=300\nSpeed=6\nSpeedType=Foot\nMovementZone=Normal\n\
    Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n";

fn walk_and_hover_fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    fixture_with_rules(&format!(
        "{}{WALK_AND_HOVER}",
        UNITS.replace("1=SHP\n", "1=SHP\n2=HOV\n3=WLK\n")
    ))
}

fn advance_until_order_ends(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    id: u64,
) -> (u16, u16) {
    for _ in 0..900 {
        sim.advance_tick(&[], Some(rules), None, Some(registry), 67);
        let e = sim.substrate.entities.get(id).unwrap();
        if e.navigation.nav_com().is_none() {
            return (e.position.rx(), e.position.ry());
        }
    }
    let e = sim.substrate.entities.get(id).unwrap();
    panic!(
        "order never ended: at {:?}",
        (e.position.rx(), e.position.ry())
    );
}

#[test]
fn owed_restore_setter_moves_walk_and_hover_objects_to_the_saved_order() {
    for kind in ["DRV", "HOV", "WLK", "ENGINEER"] {
        let (mut sim, rules, registry) = walk_and_hover_fixture();
        let id = sim
            .spawn_object(kind, "Americans", 10, 10, 0, &rules)
            .unwrap();
        let e = sim.substrate.entities.get_mut(id).unwrap();
        crate::sim::mission::concrete_effects::represented_assign_destination(
            e,
            Some(NavTargetRef::cell(14, 12)),
        );
        e.navigation.set_pending_destination_setter_for_test(true);
        e.navigation
            .set_nav_queue_for_test(vec![NavTargetRef::cell(16, 12)]);
        sim.advance_tick(&[], Some(&rules), None, Some(&registry), 67);
        let e = sim.substrate.entities.get(id).unwrap();
        assert!(!e.navigation.pending_destination_setter(), "{kind}");

        assert_eq!(
            e.navigation.nav_queue().is_empty(),
            kind != "ENGINEER",
            "{kind}: NavQueue after the owed setter"
        );
        assert_eq!(e.navigation.nav_com(), Some(NavTargetRef::cell(14, 12)));
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .clear_nav_queue();
        assert_eq!(
            advance_until_order_ends(&mut sim, &rules, &registry, id),
            (14, 12),
            "{kind}"
        );
    }
}
