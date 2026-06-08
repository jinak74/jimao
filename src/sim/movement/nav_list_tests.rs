use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::nav_list::queue_navigation_list;
use crate::sim::movement::track_path::set_unit_null_destination;
use crate::sim::world::{FrameEffects, Simulation};

const A: NavTargetRef = NavTargetRef::Cell { rx: 14, ry: 10 };
const B: NavTargetRef = NavTargetRef::Cell { rx: 16, ry: 12 };
const ELSEWHERE: NavTargetRef = NavTargetRef::Cell { rx: 8, ry: 14 };

fn retail_world(human: bool) -> Option<(Simulation, RuleSet)> {
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let owner = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, human, 0, 10,
        ));
    Some((sim, rules))
}

fn set_mission(sim: &mut Simulation, id: u64, current: MissionType) {
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .mission
        .apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(current),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
}

fn list(sim: &Simulation, id: u64) -> (Vec<NavTargetRef>, bool) {
    let navigation = &sim.substrate.entities.get(id).unwrap().navigation;
    (navigation.nav_list().to_vec(), navigation.nav_list_loops())
}

fn nav_com(sim: &Simulation, id: u64) -> Option<NavTargetRef> {
    sim.substrate.entities.get(id).unwrap().navigation.nav_com()
}

#[test]
fn a_queued_post_sends_an_idle_guard_there_at_once() {
    for case in ["guard", "nav_com", "move", "factory_contact"] {
        let Some((mut sim, rules)) = retail_world(true) else {
            return;
        };
        let e1 = sim
            .spawn_object("E1", "Americans", 10, 10, 0, &rules)
            .unwrap();
        set_mission(
            &mut sim,
            e1,
            if case == "move" {
                MissionType::Move
            } else {
                MissionType::Guard
            },
        );
        if case == "nav_com" {
            sim.substrate
                .entities
                .get_mut(e1)
                .unwrap()
                .navigation
                .set_nav_com_for_test(Some(ELSEWHERE));
        }
        if case == "factory_contact" {
            let factory = sim
                .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(e1)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(factory);
        }
        queue_navigation_list(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            e1,
            A,
            &rules,
        );
        sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
        if case == "guard" {
            assert_eq!(nav_com(&sim, e1), Some(A), "{case}");
            assert_eq!(list(&sim, e1), (vec![], false), "{case}");
        } else {
            assert_ne!(nav_com(&sim, e1), Some(A), "{case}");
            assert_eq!(list(&sim, e1), (vec![A], false), "{case}");
        }
    }
}

#[test]
fn queueing_itself_makes_the_list_loop() {
    let Some((mut sim, rules)) = retail_world(true) else {
        return;
    };
    let e1 = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .unwrap();
    set_mission(&mut sim, e1, MissionType::Move);
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        A,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    let itself = NavTargetRef::object(e1);
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        itself,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, e1), (vec![A], true));
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        B,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, e1), (vec![A, B], true));
    sim.substrate
        .entities
        .get_mut(e1)
        .unwrap()
        .navigation
        .set_nav_list_for_test(vec![], true);
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        B,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, e1), (vec![B], false));
    sim.substrate
        .entities
        .get_mut(e1)
        .unwrap()
        .navigation
        .set_nav_list_for_test(vec![], true);
    queue_navigation_list(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        e1,
        itself,
        &rules,
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, e1), (vec![itself], false));
}

fn enter_idle_sends_the_list_head(type_name: &str, case: &str) {
    let Some((mut sim, rules)) = retail_world(true) else {
        return;
    };
    let id = sim
        .spawn_object(type_name, "Americans", 10, 10, 0, &rules)
        .unwrap();
    let mission = if case == "wait" {
        MissionType::Deliberate
    } else {
        MissionType::Move
    };
    set_mission(&mut sim, id, mission);
    let foot = sim.substrate.entities.get_mut(id).unwrap();
    foot.navigation
        .set_nav_list_for_test(vec![A, B], case == "loop");
    if case == "nav_com" {
        foot.navigation.set_nav_com_for_test(Some(ELSEWHERE));
    }
    if case == "tar_com" {
        foot.attack_target
            .set_for_test(Some(TargetKind::from(ELSEWHERE)));
    }
    if type_name == "MTNK" {
        sim.unit_enter_idle_mode(id, &rules, false, &mut FrameEffects::default());
    } else {
        sim.infantry_enter_idle_mode(id, &rules, None, &mut FrameEffects::default());
    }
    let context = format!("{type_name} {case}");
    match case {
        "send" => {
            assert_eq!(nav_com(&sim, id), Some(A), "{context}");
            assert_eq!(list(&sim, id), (vec![B], false), "{context}");
        }
        "loop" => {
            assert_eq!(nav_com(&sim, id), Some(A), "{context}");
            assert_eq!(list(&sim, id), (vec![B, A], true), "{context}");
        }
        _ => assert_eq!(list(&sim, id), (vec![A, B], false), "{context}"),
    }
}

#[test]
fn unit_enter_idle_sends_it_to_its_list_head() {
    for case in ["send", "loop", "nav_com", "wait"] {
        enter_idle_sends_the_list_head("MTNK", case);
    }
}

#[test]
fn infantry_enter_idle_sends_him_to_his_list_head() {
    for case in ["send", "loop", "nav_com", "wait", "tar_com"] {
        enter_idle_sends_the_list_head("E1", case);
    }
}

#[test]
fn a_computer_area_guard_takes_its_archived_list_head() {
    for (human, archive) in [(false, A), (true, A), (false, B)] {
        let Some((mut sim, rules)) = retail_world(human) else {
            return;
        };
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        set_mission(&mut sim, id, MissionType::AreaGuard);
        let foot = sim.substrate.entities.get_mut(id).unwrap();
        foot.navigation.set_nav_list_for_test(vec![A, B], false);
        foot.set_archive_target(Some(TargetKind::from(archive)));
        crate::sim::world::dispatch_foot_mission(
            &mut sim,
            id,
            &rules,
            &mut crate::sim::world::ObjectAiCtx::default(),
        )
        .unwrap();
        let context = format!("human {human}, archive {archive:?}");
        if !human && archive == A {
            assert_eq!(nav_com(&sim, id), Some(A), "{context}");
            assert_eq!(list(&sim, id), (vec![B], false), "{context}");
        } else {
            assert_eq!(list(&sim, id), (vec![A, B], false), "{context}");
        }
    }
}

fn listing_tank() -> Option<(Simulation, RuleSet, u64, u64)> {
    let (mut sim, rules) = retail_world(true)?;
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let victim = sim
        .spawn_object("MTNK", "Americans", 20, 20, 0, &rules)
        .unwrap();
    let named = NavTargetRef::Object { id: victim };
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .set_nav_list_for_test(vec![named, A, named], true);
    Some((sim, rules, id, victim))
}

#[test]
fn a_move_order_empties_the_list() {
    let Some((mut sim, rules, id, _)) = listing_tank() else {
        return;
    };
    let order = crate::sim::command::Command::Move {
        entity_id: id,
        target_rx: 12,
        target_ry: 12,
    };
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    assert_eq!(list(&sim, id), (vec![], true));
}

#[test]
fn a_harvest_order_empties_the_list() {
    let Some((mut sim, rules)) = retail_world(true) else {
        return;
    };
    let id = sim
        .spawn_object("HARV", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .set_nav_list_for_test(vec![A, B], true);
    let order = crate::sim::command::Command::clicked_mission(
        id,
        MissionType::Harvest,
        TargetKind::Cell(12, 12),
    );
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    assert_eq!(list(&sim, id), (vec![], true));
}

#[test]
fn an_area_guard_order_keeps_the_list() {
    let Some((mut sim, rules, id, victim)) = listing_tank() else {
        return;
    };
    let order = crate::sim::command::Command::Guard {
        entity_id: id,
        target: None,
    };
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    let named = NavTargetRef::Object { id: victim };
    assert_eq!(list(&sim, id), (vec![named, A, named], true));
}

#[test]
fn a_stop_order_empties_the_list() {
    let Some((mut sim, rules, id, _)) = listing_tank() else {
        return;
    };
    let order = crate::sim::command::Command::Stop { entity_id: id };
    assert!(sim.apply_command("Americans", &order, Some(&rules)));
    assert_eq!(list(&sim, id), (vec![], true));
}

#[test]
fn a_war_factory_null_destination_empties_the_list() {
    for factory_contact in [true, false] {
        let Some((mut sim, rules)) = retail_world(true) else {
            return;
        };
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        set_mission(&mut sim, id, MissionType::Move);
        if factory_contact {
            let factory = sim
                .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(factory);
        }
        let tank = sim.substrate.entities.get_mut(id).unwrap();
        tank.navigation.set_nav_com_for_test(Some(ELSEWHERE));
        tank.navigation.set_nav_list_for_test(vec![A, B], true);
        set_unit_null_destination(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &sim.team_script_vm,
            &sim.houses,
            sim.zone_grid.as_ref(),
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            &sim.ares_tunnels,
            &sim.trigger_runtime,
            id,
            &rules,
        );
        if factory_contact {
            assert_eq!(nav_com(&sim, id), Some(ELSEWHERE));
            assert_eq!(list(&sim, id), (vec![], true));
        } else {
            assert_eq!(list(&sim, id), (vec![A, B], true));
        }
    }
}

#[test]
fn an_order_during_a_war_factory_exit_waits_on_the_list() {
    for case in ["exit", "exit_cell", "enter", "no_contact", "magnetron"] {
        let Some((mut sim, rules)) = retail_world(true) else {
            return;
        };
        let factory = sim
            .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let mission = if case == "enter" {
            MissionType::Enter
        } else {
            MissionType::Move
        };
        set_mission(&mut sim, tank, mission);
        let unit = sim.substrate.entities.get_mut(tank).unwrap();
        unit.navigation.set_nav_com_for_test(Some(ELSEWHERE));
        unit.navigation.set_nav_list_for_test(vec![B], false);
        if case != "no_contact" {
            unit.seldom.radio_contacts.insert(factory);
        }
        if case == "magnetron" {
            unit.lift.set_source_for_test(Some(factory + 1));
        }
        let order = if case == "exit_cell" {
            NavTargetRef::Cell { rx: 24, ry: 21 }
        } else {
            A
        };
        crate::sim::radio::take_transmit_log();
        sim.assign_destination_represented(tank, Some(order), &rules, &mut FrameEffects::default())
            .unwrap();
        let over_out = crate::sim::radio::take_transmit_log()
            .iter()
            .any(|send| send.sender_sid == tank && send.target_sid == factory && send.msg == 3);
        assert_eq!(over_out, case == "magnetron", "{case}");
        if case == "exit" {
            assert_eq!(nav_com(&sim, tank), Some(ELSEWHERE), "{case}");
            assert_eq!(list(&sim, tank), (vec![A], false), "{case}");
        } else {
            if case != "magnetron" {
                assert_eq!(nav_com(&sim, tank), Some(order), "{case}");
            }
            assert_eq!(list(&sim, tank), (vec![B], false), "{case}");
        }
    }
}

#[test]
fn an_order_before_the_factory_door_opens_goes_at_once_or_is_dropped() {
    for at_centre in [true, false] {
        let Some((mut sim, rules)) = retail_world(true) else {
            return;
        };
        let factory = sim
            .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        set_mission(&mut sim, tank, MissionType::Guard);
        let unit = sim.substrate.entities.get_mut(tank).unwrap();
        unit.seldom.radio_contacts.insert(factory);
        if !at_centre {
            unit.position
                .put_location(crate::sim::components::DriveCoord {
                    x: 10 * 256 + 129,
                    y: 10 * 256 + 128,
                    z: 0,
                });
        }
        sim.assign_destination_represented(tank, Some(A), &rules, &mut FrameEffects::default())
            .unwrap();
        assert_eq!(list(&sim, tank), (vec![A], false), "listed");
        assert_eq!(nav_com(&sim, tank), None, "listed");
        set_mission(&mut sim, tank, MissionType::Move);
        sim.unit_enter_idle_mode(tank, &rules, false, &mut FrameEffects::default());
        assert_eq!(list(&sim, tank), (vec![], false), "at centre {at_centre}");
        let linked = sim
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(factory);
        if at_centre {
            assert_eq!(nav_com(&sim, tank), Some(A));
            assert!(!linked);
        } else {
            assert_eq!(nav_com(&sim, tank), None);
            assert!(linked);
        }
    }
}

#[test]
fn pointer_expiry_prunes_the_list() {
    let Some((mut sim, rules, id, victim)) = listing_tank() else {
        return;
    };
    sim.detach_all_pointer_expired(victim, &rules, &mut FrameEffects::default());
    assert_eq!(list(&sim, id), (vec![A], true));
}
