use super::refinery_dock_oracle_tests::{Scene, scene, scene_with};
use crate::rules::ruleset::RuleSet;
use crate::sim::miner::{CargoBale, MinerState, ResourceType};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::command_schedule::take_due_commands;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::world_orders::unit_building_click_action;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    cell: (u16, u16),
    mission: MissionId,
    contact: Option<u64>,
    tethered: bool,
    unloading: bool,
    facing: u16,
    ore: usize,
}

fn sample(s: &Scene, id: u64) -> Sample {
    let miner = s.sim.substrate.entities.get(id).unwrap();
    let state = miner.miner().unwrap();
    Sample {
        cell: (miner.position.rx(), miner.position.ry()),
        mission: miner.mission.current(),
        contact: miner.seldom.radio_contacts.slot(0),
        tethered: miner.seldom.tether.partner().is_some(),
        unloading: state.unload_active(),
        facing: miner.body_facing_current(s.sim.session.binary_frame()),
        ore: state
            .cargo()
            .iter()
            .filter(|b| b.resource_type == ResourceType::Ore)
            .count(),
    }
}

fn run_until_unloading(s: &mut Scene) {
    for _ in 0..1500 {
        frame(s);
        if sample(s, s.miner).unloading {
            return;
        }
    }
    panic!("the miner never started unloading");
}

fn credits(s: &Scene) -> i32 {
    let owner = s.sim.interner.get("Americans").unwrap();
    s.sim.houses[&owner].economy().credits()
}

fn frame(s: &mut Scene) -> i32 {
    frame_with_effects(s, &[], &mut crate::sim::world::FrameEffects::default())
}

fn frame_with_effects(
    s: &mut Scene,
    commands: &[crate::sim::command::CommandEnvelope],
    effects: &mut crate::sim::world::FrameEffects<'_>,
) -> i32 {
    let overlay = crate::sim::tiberium::test_support::overlay_registry();
    let grid = path_grid_snapshot(&s.sim.path_grid);
    install_fixture_path_grid(&mut s.sim.path_grid, grid.as_deref());
    s.sim
        .advance_master_frame(
            commands,
            &s.rules,
            Some(overlay),
            67,
            crate::sim::world::TickLane::Ordinary,
            false,
            effects,
        )
        .expect("fixture frame must complete")
        .into_tick();
    credits(s)
}

fn frame_with_production_strip(s: &mut Scene, owner: crate::sim::intern::InternedId) -> i32 {
    let previous_house = s.sim.session.current_house();
    s.sim.session.set_current_house_for_test(Some(owner));
    let due = take_due_commands(&s.sim.session, &mut s.sim.pending_commands);
    let visits = s.sim.production.factories().strip_visits_for_test(owner);
    let mut effects = crate::sim::world::FrameEffects::default().with_production_strip(&visits);
    let balance = frame_with_effects(s, &due, &mut effects);
    s.sim.session.set_current_house_for_test(previous_house);
    balance
}

fn spawn_returning_miner(s: &mut Scene, cell: (u16, u16)) -> u64 {
    let id = s
        .sim
        .spawn_object("HARV", "Americans", cell.0, cell.1, 0, &s.rules)
        .expect("second miner");
    let now = s.sim.session.binary_frame();
    s.sim
        .substrate
        .mission_assign_exact(id, MissionId::from_known(MissionType::Harvest), now)
        .unwrap();
    let entity = s.sim.substrate.entities.get_mut(id).unwrap();
    entity
        .mission
        .set_handler_state(MinerState::ReturnToRefinery.cursor());
    s.sim.substrate.update_miner(id, |record| {
        record.set_cargo_for_test(vec![
            CargoBale {
                tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
                resource_type: ResourceType::Ore,
                value: 25,
            };
            40
        ]);
    });
    id
}

fn returning_input() -> serde_json::Value {
    serde_json::json!({
        "name": "cycle",
        "linked": false,
        "mission": "harvest",
        "status": 2,
        "miner_cell": [14, 12],
        "storage": [40.0, 0.0],
    })
}

fn returning_scene() -> Scene {
    scene(&returning_input())
}

#[test]
fn admission_owner_uses_actual_sparse_contact_slots() {
    let mut s = returning_scene();
    let refinery = s.sim.substrate.entities.get_mut(s.refinery).unwrap();
    *refinery.seldom.radio_contacts = crate::sim::radio::Contacts::with_capacity(2);
    refinery.seldom.radio_contacts.insert(99).unwrap();
    let before_rng = s.sim.scenario_rng.logical_state();
    assert_eq!(
        crate::sim::radio::transmit(
            &mut s.sim,
            s.miner,
            s.refinery,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::default(),
            &s.rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        crate::sim::radio::RadioResponse::Roger,
        "CAN_LOAD must share the actual-slot Radio owner"
    );
    assert_eq!(
        crate::sim::miner::miner_system::find_docking_bay(
            s.sim.playfield_bounds(),
            s.sim.playfield_size_height(),
            &mut s.sim.substrate,
            &s.sim.interner,
            &s.sim.production,
            &s.sim.terrain_objects,
            &s.sim.session,
            &s.sim.house_alliances,
            &mut s.sim.lifecycle_test_events,
            &s.sim.houses,
            s.sim.zone_grid.as_ref(),
            s.sim.resolved_terrain.as_ref(),
            &s.sim.ares_tunnels,
            &s.rules,
            s.miner,
            &s.rules.object("HARV").unwrap().dock,
            false,
            false
        ),
        Some(s.refinery),
        "the narrow scan must share the same actual-slot predicate"
    );
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert_eq!(refinery.seldom.radio_contacts.slot(0), Some(99));
    assert_eq!(refinery.seldom.radio_contacts.slot(1), None);
    assert_eq!(s.sim.scenario_rng.logical_state(), before_rng);
}

fn assert_whole_visit(s: &mut Scene) {
    let mut samples = Vec::new();
    for _ in 0..1500 {
        let paid = frame(s);
        samples.push((sample(s, s.miner), paid));
    }
    let (docked, _) = samples
        .iter()
        .find(|(x, _)| x.tethered)
        .expect("the miner tethers to the refinery");
    assert_eq!(docked.cell, (9, 10), "tethered on the pad");
    assert_eq!(docked.contact, Some(s.refinery));
    let latch = samples
        .iter()
        .position(|(x, _)| x.unloading)
        .expect("the Unload first pass raises the latch");
    let first_pay_frame = samples
        .iter()
        .position(|(_, paid)| *paid > 0)
        .expect("the unload pays");

    assert_eq!(
        first_pay_frame - latch,
        16,
        "first dump at the first pass + 16"
    );
    let (first_pay, _) = &samples[first_pay_frame];
    assert_eq!(
        first_pay.mission,
        MissionId::from_known(MissionType::Unload)
    );
    assert_eq!(
        first_pay.facing, 0x4000,
        "the hull faces east before the first dump"
    );
    let (end, paid) = samples.last().unwrap();
    assert_eq!(end.ore, 0);
    assert_eq!(*paid, 1000, "40 ore bales at 25");
    assert!(!end.tethered);
    assert_eq!(end.contact, None);
    assert_ne!(end.mission, MissionId::from_known(MissionType::Unload));
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert!(
        refinery.seldom.radio_contacts.is_empty(),
        "the slot is free again"
    );
    assert_eq!(refinery.seldom.tether.partner(), None);
}

#[test]
fn war_miner_docks_unloads_and_leaves_through_the_production_frame() {
    assert_whole_visit(&mut returning_scene());
}

#[test]
#[ignore = "slow; CI runs it"]
fn war_miner_visit_on_retail_rules() {
    let Some(rules_ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let refinery = rules.object("GAREFN").unwrap();
    assert!(refinery.dock_unload && refinery.refinery);
    assert_eq!(refinery.queueing_cell, [4, 1]);
    assert_eq!(refinery.number_impassable_rows, 3);
    assert_eq!(rules.general.harvester_dump_frames, 15);
    assert_eq!(rules.general.harvester_too_far_distance, 5);
    assert_whole_visit(&mut scene_with(&returning_input(), rules, &rules_ini));
}

#[test]
fn a_second_war_miner_docks_after_the_first_leaves() {
    let mut s = returning_scene();
    let second = spawn_returning_miner(&mut s, (15, 15));
    let mut tethered: Vec<(u64, usize)> = Vec::new();
    let mut untethered: Vec<(u64, usize)> = Vec::new();
    let mut was = [false, false];
    let mut paid = 0;
    for n in 0..3000 {
        paid = frame(&mut s);
        for (slot, id) in [s.miner, second].into_iter().enumerate() {
            let now = sample(&s, id).tethered;
            if now && !was[slot] {
                tethered.push((id, n));
            }
            if !now && was[slot] {
                untethered.push((id, n));
            }
            was[slot] = now;
        }
        if paid == 2000 && untethered.len() == 2 {
            break;
        }
    }
    assert_eq!(paid, 2000, "both loads pay");
    assert_eq!(tethered.len(), 2, "each miner docks once: {tethered:?}");
    let (first, first_docked) = tethered[0];
    let (next, next_docked) = tethered[1];
    assert_ne!(first, next);
    let first_left = untethered
        .iter()
        .find(|(id, _)| *id == first)
        .map(|&(_, n)| n)
        .expect("the first miner leaves");
    assert!(
        first_docked < first_left && first_left <= next_docked,
        "one miner on the pad at a time: {tethered:?} / {untethered:?}"
    );
}

#[test]
fn mixed_cargo_dumps_ore_then_gems_fifteen_frames_apart() {
    let mut input = returning_input();
    input["storage"] = serde_json::json!([5.0, 3.0]);
    let mut s = scene(&input);
    let mut paid = Vec::new();
    for n in 0..1500 {
        let credits = frame(&mut s);
        if paid
            .last()
            .map_or(credits > 0, |&(_, last)| credits != last)
        {
            paid.push((n, credits));
        }
    }
    assert_eq!(
        paid.iter().map(|&(_, c)| c).collect::<Vec<_>>(),
        vec![125, 125 + 150],
        "ore slot (5 x 25), then the gem slot (3 x 50)"
    );
    assert_eq!(paid[1].0 - paid[0].0, 15);
}

#[test]
fn a_refinery_order_mid_unload_redocks_and_pays() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    assert!(s.sim.apply_command(
        "Americans",
        &crate::sim::command::Command::clicked_mission(
            s.miner,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(s.refinery)
        ),
        Some(&s.rules),
    ));
    let after_order = sample(&s, s.miner);
    assert!(after_order.unloading && after_order.tethered);
    assert_eq!(after_order.contact, Some(s.refinery));
    let mut paid = 0;
    for _ in 0..1500 {
        paid = frame(&mut s);
        if paid == 1000 && !sample(&s, s.miner).tethered {
            break;
        }
    }
    assert_eq!(paid, 1000, "the whole load is paid after the re-dock");
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert!(refinery.seldom.radio_contacts.is_empty());
    assert_eq!(refinery.seldom.tether.partner(), None);
}

#[test]
fn a_busy_refinery_leaves_a_second_miners_click_on_select() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let second = spawn_returning_miner(&mut s, (15, 15));

    s.sim
        .session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    s.sim
        .session
        .set_current_house_for_test(Some(s.sim.substrate.entities.get(s.miner).unwrap().owner()));
    assert_eq!(
        unit_building_click_action(
            &s.sim.substrate.occupancy,
            &s.sim.substrate.entities,
            &s.sim.interner,
            &s.sim.session,
            &s.sim.house_alliances,
            &s.sim.houses,
            &s.sim.ares_tunnels,
            second,
            s.refinery,
            &s.rules
        ),
        None
    );
    assert_eq!(
        unit_building_click_action(
            &s.sim.substrate.occupancy,
            &s.sim.substrate.entities,
            &s.sim.interner,
            &s.sim.session,
            &s.sim.house_alliances,
            &s.sim.houses,
            &s.sim.ares_tunnels,
            s.miner,
            s.refinery,
            &s.rules
        ),
        Some(crate::sim::world::EntryClickAction::Enter)
    );
}

#[test]
fn an_order_to_a_busy_refinery_waits_nearby_and_docks_on_enter_after_it_frees() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let second = spawn_returning_miner(&mut s, (15, 15));

    let now = s.sim.session.binary_frame();
    s.sim
        .substrate
        .mission_assign_exact(second, MissionId::from_known(MissionType::Guard), now)
        .unwrap();
    assert!(s.sim.apply_command(
        "Americans",
        &crate::sim::command::Command::clicked_mission(
            second,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(s.refinery)
        ),
        Some(&s.rules),
    ));
    let waiter = s.sim.substrate.entities.get(second).unwrap();
    assert_eq!(waiter.mission.queued().known(), Some(MissionType::Enter));
    assert_eq!(
        waiter.archive_target(),
        Some(crate::sim::combat::TargetKind::Entity(s.refinery))
    );

    let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) = waiter.navigation.nav_com()
    else {
        panic!(
            "the Dock arm's nearby cell: {:?}",
            waiter.navigation.nav_com()
        );
    };
    assert!(!((6..=9).contains(&rx) && (9..=11).contains(&ry)));
    let mut first_left = None;
    let mut docked = None;
    for n in 0..3000 {
        frame(&mut s);
        if first_left.is_none() && !sample(&s, s.miner).tethered {
            first_left = Some(n);
        }
        let now = sample(&s, second);
        if docked.is_none() && now.tethered {
            docked = Some((n, now.mission));
        }
        if docked.is_some() && now.ore == 0 && !now.tethered {
            break;
        }
    }
    let first_left = first_left.expect("the first miner leaves");
    let (docked_at, docked_on) = docked.expect("the ordered miner docks");
    assert!(first_left <= docked_at);
    assert_eq!(docked_on, MissionId::from_known(MissionType::Enter));
    assert_eq!(
        sample(&s, second).ore,
        0,
        "the ordered miner unloads its load"
    );
}

#[test]
fn a_guarding_miner_sent_to_a_free_refinery_queues_enter_without_a_destination() {
    let mut s = returning_scene();
    let now = s.sim.session.binary_frame();
    s.sim
        .substrate
        .mission_assign_exact(s.miner, MissionId::from_known(MissionType::Guard), now)
        .unwrap();
    s.sim.set_unit_destination(
        s.miner,
        crate::sim::components::NavTargetRef::Object { id: s.refinery },
        &s.rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let miner = s.sim.substrate.entities.get(s.miner).unwrap();
    assert_eq!(miner.seldom.radio_contacts.slot(0), Some(s.refinery));
    assert_eq!(miner.mission.queued().known(), Some(MissionType::Enter));
    assert_eq!(miner.navigation.nav_com(), None);
}

#[test]
fn selling_the_refinery_mid_unload_hands_the_miner_to_harvest() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let refinery = s.refinery;
    let type_id = s
        .sim
        .interner
        .resolve(s.sim.substrate.entities.get(refinery).unwrap().type_ref())
        .to_string();
    s.rules.set_buildup_control_for_test(&type_id, [0, 25, 2]);
    let sale_order = crate::sim::command::CommandEnvelope::new(
        s.sim.substrate.entities.get(refinery).unwrap().owner(),
        s.sim.session.tick() + 1,
        crate::sim::command::Command::SellBuilding {
            entity_id: refinery,
        },
    );

    let overlay = crate::sim::tiberium::test_support::overlay_registry();
    let grid = path_grid_snapshot(&s.sim.path_grid);
    let tick = s.sim.advance_tick(
        &[sale_order],
        Some(&s.rules),
        grid.as_deref(),
        Some(overlay),
        67,
    );
    assert_eq!(tick.executed_commands, 1);
    assert!(
        sample(&s, s.miner).unloading,
        "the order's frame changes nothing"
    );
    frame(&mut s);
    let after = sample(&s, s.miner);
    assert!(!after.unloading, "RUN_AWAY dropped the latch");
    assert!(after.tethered);
    assert_eq!(after.contact, Some(refinery), "RUN_AWAY keeps the contact");
    assert_eq!(after.ore, 40, "nothing was dumped");
    assert_eq!(
        after.mission,
        MissionId::from_known(MissionType::Harvest),
        "Harvest queued and commenced"
    );
    assert_eq!(
        s.sim
            .substrate
            .entities
            .get(s.miner)
            .unwrap()
            .seldom
            .display_type_override
            .image(),
        None
    );
    frame(&mut s);
    let after = sample(&s, s.miner);
    assert!(!after.tethered, "OVER_OUT released the miner");
    assert_eq!(after.contact, None);
    assert_eq!(after.ore, 40);
}

#[test]
fn capturing_the_refinery_mid_unload_sends_the_miner_off() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let owner = s.sim.substrate.entities.get(s.miner).unwrap().owner();
    let russians = s.sim.interner.intern("Russians");
    s.sim
        .houses
        .register(crate::sim::house_state::HouseState::new(
            russians, 1, None, false, 0, 10,
        ));
    s.sim.change_owner_with_rules(
        s.refinery,
        russians,
        &s.rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert_eq!(refinery.owner(), russians);
    assert!(refinery.seldom.radio_contacts.is_empty());
    assert_eq!(refinery.seldom.tether.partner(), None);
    let after = sample(&s, s.miner);
    assert_eq!(
        s.sim.substrate.entities.get(s.miner).unwrap().owner(),
        owner
    );
    assert!(!after.unloading, "RUN_AWAY dropped the latch");
    assert!(!after.tethered, "OVER_OUT released the miner");
    assert_eq!(after.contact, None);
    assert_eq!(after.ore, 40, "nothing was dumped");
}

#[test]
fn a_refinery_destroyed_mid_unload_hands_the_miner_to_harvest() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::{
        EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, world_receiver,
    };
    use crate::sim::docking::building_dock;
    use crate::sim::world::lifecycle::LifecycleTestEvent;

    let ini = IniFile::from_str(&format!(
        "{}\n[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nBuildable=yes\n\
         [Warheads]\n0=C4\n[C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        super::refinery_dock_oracle_tests::RULES,
    ));
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
    let art = IniFile::from_str(
        "[GAREFN]\nFoundation=4x3\nQueueingCell=4,1\n\
         [GAREFX]\nFoundation=4x3\nQueueingCell=4,1\n[GAOREP]\nFoundation=2x2\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut s = scene_with(&returning_input(), rules, &ini);
    run_until_unloading(&mut s);
    let refinery = s.refinery;
    building_dock::set_pending_entry(&mut s.sim.substrate.entities, s.miner, Some(s.other));
    assert_eq!(
        s.sim
            .substrate
            .entities
            .get(s.miner)
            .unwrap()
            .pending_entry(),
        Some(s.other),
    );
    let trace_start = s.sim.lifecycle_test_events_for_test().len();
    let warhead = s.sim.interner.intern("C4");
    let event = EntityDamageEvent::direct_receiver(
        refinery,
        2000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: true,
            arg6: true,
        },
    );
    world_receiver::commit_entities(
        &mut s.sim,
        &mut world_receiver::ReceiverRun::default(),
        &[event],
        None,
        &s.rules,
        Some(crate::sim::tiberium::test_support::overlay_registry()),
        &mut Vec::new(),
    );
    let after = sample(&s, s.miner);
    assert!(!after.unloading);
    assert!(!after.tethered);
    assert_eq!(after.contact, None);
    assert_eq!(after.ore, 40);
    assert_eq!(after.mission, MissionId::from_known(MissionType::Harvest));
    assert_eq!(
        s.sim
            .substrate
            .entities
            .get(s.miner)
            .unwrap()
            .pending_entry(),
        None,
        "NowDead clears pending500 even though it names another building",
    );
    let building = s.sim.substrate.entities.get(refinery).unwrap();
    assert!(!building.lifecycle.object_alive() && !building.lifecycle.cell_marked());
    let trace = &s.sim.lifecycle_test_events_for_test()[trace_start..];
    let expiry = trace
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::UninitRemovalListenerVisited { expired_id, listener_id, .. }
                    if *expired_id == refinery && *listener_id == s.miner
            )
        })
        .expect("Destroy visits the miner before the Building wrapper resumes");
    let run_away = trace
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::BuildingNowDeadRunAway { building_id, contact_id }
                    if *building_id == refinery && *contact_id == s.miner
            )
        })
        .expect("the saved pre-hit contact still receives RUN_AWAY");
    let uninit = trace
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::UninitRemovalNotifyBoundary { stable_id, .. }
                    if *stable_id == refinery
            )
        })
        .expect("the concrete Building postlude reaches UnInit");
    assert!(expiry < run_away && run_away < uninit);
}

#[test]
fn stop_on_the_pad_approach_parks_the_miner() {
    let mut s = returning_scene();
    for _ in 0..1500 {
        frame(&mut s);
        let now = sample(&s, s.miner);
        if now.mission == MissionId::from_known(MissionType::Enter) && !now.tethered {
            break;
        }
    }
    assert_eq!(
        sample(&s, s.miner).mission,
        MissionId::from_known(MissionType::Enter)
    );
    assert!(s.sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Stop { entity_id: s.miner },
        Some(&s.rules),
    ));
    for _ in 0..200 {
        frame(&mut s);
    }
    let end = sample(&s, s.miner);
    assert_eq!(end.mission, MissionId::from_known(MissionType::Guard));
    assert!(!end.tethered && end.contact.is_none());
    assert_eq!(end.ore, 40, "it did not dock and unload");
}
