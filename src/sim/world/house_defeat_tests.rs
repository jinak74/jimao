use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::capture_manager::{CaptureManagerState, MindControlLink};
use crate::sim::combat::{RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::{HouseOutcomeKind, HouseState};
use crate::sim::intern::InternedId;
use crate::sim::world::house_defeat::civilian_side_house;
use crate::sim::world::house_defeat::civilian_side_house_in_pass;
use crate::sim::world::house_defeat::flag_house_to_die;
use crate::sim::world::house_defeat::flag_house_to_lose;
use crate::sim::world::house_defeat::flag_house_to_win;
use crate::sim::world::house_defeat::local_player_defeated;
use crate::sim::world::house_defeat::multiplayer_decision;
use crate::sim::world::house_defeat::network_match_winners;
use crate::sim::world::house_defeat::request_player_outcome;
use crate::sim::world::lifecycle::install_watcher;
use crate::sim::world::shroud_refresh::reveal_entire_map;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_map_services::ready_outcome_for_owner;
use crate::sim::world::sim_state_access::install_session_admission;
use crate::sim::world::sim_state_access::make_house_multiplay_passive;
use crate::sim::world::{PlayerOutcomeRequest, Simulation};
use crate::util::save_codec;

fn rules(civilian_side: usize) -> RuleSet {
    let mut sides = String::from("[Countries]\n0=Country0\n1=Country1\n2=Country2\n3=Country3\n");
    sides.push_str("[Country0]\n[Country1]\n[Country2]\n[Country3]\n[Sides]\n");
    for index in 0..4 {
        if index == civilian_side {
            sides.push_str(&format!("Civilian=Country{index}\n"));
        } else {
            sides.push_str(&format!("Side{index}=Country{index}\n"));
        }
    }
    let text = format!(
        "{sides}\
[General]
BaseUnit=AMCV,SMCV,PCV
[AI]
BuildRefinery=NAREFN,GAREFN,YAREFN
[CombatDamage]
C4Warhead=Super
[InfantryTypes]
0=CLEG
[VehicleTypes]
0=TANK
1=AMCV
2=SMCV
3=PCV
4=SHIP
[AircraftTypes]
0=AIR
[BuildingTypes]
0=NAREFN
1=GAREFN
2=YAREFN
[CLEG]
Strength=125
Primary=NeutronRifle
[TANK]
Strength=1000
Armor=heavy
[AMCV]
Strength=1000
[SMCV]
Strength=1000
[PCV]
Strength=1000
[SHIP]
Strength=1000
Naval=yes
[AIR]
Strength=1000
[NAREFN]
Strength=1000
[GAREFN]
Strength=1000
[YAREFN]
Strength=1000
[NeutronRifle]
Damage=8
Projectile=Invisible
Warhead=ChronoBeam
[Invisible]
Inviso=yes
[Warheads]
0=Super
1=ChronoBeam
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[ChronoBeam]
Temporal=yes
"
    );
    RuleSet::from_ini(&IniFile::from_str(&text)).expect("house defeat rules")
}

fn sim_with_houses(sides: &[u8]) -> (Simulation, Vec<InternedId>) {
    let mut sim = Simulation::with_seed(5);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.set_binary_frame_for_test(100);
    let houses = sides
        .iter()
        .enumerate()
        .map(|(n, &side)| {
            let id = sim.interner.intern(&format!("house{n}"));
            let country = sim.interner.intern(&format!("Country{side}"));
            sim.houses
                .register(HouseState::new(id, side, Some(country), false, 0, 10));
            id
        })
        .collect();
    (sim, houses)
}

#[test]
fn jol_outcome_uses_rule_delay_without_legacy_network_timing() {
    use super::outcome_savour_frames;
    use crate::sim::scenario_session::ScenarioGameMode;

    let (mut sim, _) = sim_with_houses(&[0, 1]);
    let mut rules = rules(3);
    rules.general.savour_delay_minutes = 0.125;
    assert_eq!(outcome_savour_frames(&sim.session, &rules), 112);

    sim.session.set_game_mode(ScenarioGameMode::Jol);
    assert_eq!(sim.session.network_max_ahead_frames(), None);
    assert_eq!(outcome_savour_frames(&sim.session, &rules), 112);

    sim.session.set_game_mode(ScenarioGameMode::Lan);
    sim.session.install_network_timing(113);
    assert_eq!(outcome_savour_frames(&sim.session, &rules), 120);
}

#[test]
fn a_spectated_match_runs_on_after_the_first_computer_falls() {
    let (mut sim, owners) = sim_with_houses(&[0, 1, 2, 3]);
    sim.session.set_current_house_for_test(Some(owners[3]));
    sim.session.install_multiplayer_house_identity(
        crate::skirmish_modes::MpModeClass::Battle,
        vec![owners[3]],
    );
    make_house_multiplay_passive(&mut sim.houses, owners[3]);
    sim.houses
        .get_mut(&owners[3])
        .unwrap()
        .set_is_human_for_test(true);
    for owner in &owners {
        sim.houses
            .get_mut(owner)
            .unwrap()
            .tracking_mut_for_test()
            .set_for_test(1, &[], (0, 0, 0), &[]);
    }
    sim.houses
        .get_mut(&owners[0])
        .unwrap()
        .tracking_mut_for_test()
        .set_for_test(0, &[], (0, 0, 0), &[]);
    sim.check_defeat(None, None);
    assert!(sim.houses[&owners[0]].is_defeated());
    assert!(
        multiplayer_decision(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.houses
        )
        .is_none(),
        "the observer is still watching two hostile computers"
    );

    sim.houses
        .get_mut(&owners[1])
        .unwrap()
        .tracking_mut_for_test()
        .set_for_test(0, &[], (0, 0, 0), &[]);
    sim.check_defeat(None, None);
    assert!(
        multiplayer_decision(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.houses
        )
        .is_some(),
        "the last surviving computer ends the watched match"
    );
}

#[test]
fn observer_defeat_waits_for_hostile_players_then_finishes_without_loss_voice() {
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::SimSoundEvent;

    let (mut sim, owners) = sim_with_houses(&[0, 1, 2, 3]);
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    sim.session.install_network_timing(10);
    sim.session.set_current_house_for_test(Some(owners[0]));
    sim.session.install_multiplayer_house_identity(
        crate::skirmish_modes::MpModeClass::Battle,
        vec![owners[0], owners[1]],
    );
    for (index, owner) in owners.iter().enumerate() {
        let house = sim.houses.get_mut(owner).unwrap();
        house.set_is_human_for_test(true);
        house
            .tracking_mut_for_test()
            .set_for_test(i32::from(index >= 2), &[], (0, 0, 0), &[]);
    }
    sim.check_defeat(None, None);

    let defeats = |sim: &mut Simulation| -> Vec<_> {
        sim.lifecycle_outputs
            .take()
            .into_iter()
            .filter_map(|output| match output {
                crate::sim::world::LifecycleOutput::MultiplayerHouseDefeated {
                    owner,
                    match_decided,
                } => Some((owner, match_decided)),
                _ => None,
            })
            .collect()
    };
    assert_eq!(defeats(&mut sim), [(owners[0], false), (owners[1], false)]);
    for observer in &owners[..2] {
        assert!(sim.houses[observer].is_defeated());
        assert!(
            !sim.houses[observer].has_lost(),
            "observers watch the two hostile human players"
        );
        assert!(sim.houses[observer].map_is_clear());
    }
    assert!(
        !sim.sound_events
            .iter()
            .any(|event| matches!(event, SimSoundEvent::PlayerDefeated { .. }))
    );
    sim.houses
        .get_mut(&owners[2])
        .unwrap()
        .tracking_mut_for_test()
        .set_for_test(0, &[], (0, 0, 0), &[]);
    sim.check_defeat(None, None);
    assert_eq!(defeats(&mut sim), [(owners[2], true)]);
    assert!(sim.houses[&owners[0]].has_lost());
    assert_eq!(
        sim.houses[&owners[0]].outcome_timer(),
        crate::sim::timer::CdTimer::started(100, 30)
    );
    assert!(sim.houses[&owners[1]].has_lost());
    assert!(sim.houses[&owners[2]].has_lost());
    assert!(
        sim.houses[&owners[3]].has_won(),
        "JIM retains each network human's result identically on all clients"
    );
    assert!(
        !sim.sound_events
            .iter()
            .any(|event| matches!(event, SimSoundEvent::MatchOutcome { .. }))
    );
}

#[test]
fn an_observer_beside_a_player_and_ai_decides_nothing() {
    use crate::sim::scenario_session::ScenarioGameMode;
    let (mut sim, owners) = sim_with_houses(&[0, 1, 2]);
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    sim.session.install_network_timing(10);
    sim.session.set_current_house_for_test(Some(owners[0]));
    sim.session.install_multiplayer_house_identity(
        crate::skirmish_modes::MpModeClass::Battle,
        vec![owners[0]],
    );
    for (index, owner) in owners.iter().enumerate() {
        let house = sim.houses.get_mut(owner).unwrap();

        house.set_is_human_for_test(index < 2);
        house
            .tracking_mut_for_test()
            .set_for_test(i32::from(index > 0), &[], (0, 0, 0), &[]);
    }
    sim.check_defeat(None, None);
    assert!(sim.houses[&owners[0]].is_defeated());
    for owner in &owners {
        let house = &sim.houses[owner];
        assert!(!house.has_lost() && !house.has_won());
    }
    assert!(!sim.houses[&owners[1]].is_defeated() && !sim.houses[&owners[2]].is_defeated());

    sim.houses
        .get_mut(&owners[2])
        .unwrap()
        .tracking_mut_for_test()
        .set_for_test(0, &[], (0, 0, 0), &[]);
    sim.check_defeat(None, None);
    assert!(sim.houses[&owners[1]].has_won());
    assert!(sim.houses[&owners[0]].has_lost());
}

#[test]
fn a_watcher_on_the_observers_view_hears_no_verdict() {
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::SimSoundEvent;
    let verdicts = |observing: bool| {
        let (mut sim, owners) = sim_with_houses(&[0, 1]);
        sim.session.set_game_mode(ScenarioGameMode::Jol);
        sim.session.install_network_timing(10);
        sim.session.set_current_house_for_test(Some(owners[0]));
        for (index, owner) in owners.iter().enumerate() {
            let house = sim.houses.get_mut(owner).unwrap();
            house.set_is_human_for_test(index == 0);
            house
                .tracking_mut_for_test()
                .set_for_test(i32::from(index == 0), &[], (0, 0, 0), &[]);
        }
        install_watcher(&mut sim.session);
        if observing {
            assert!(sim.observe());
        }
        sim.check_defeat(None, None);
        assert!(sim.houses[&owners[0]].has_won());
        sim.sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::MatchOutcome { .. }))
            .count()
    };
    assert_eq!(verdicts(false), 1);
    assert_eq!(verdicts(true), 0);
}

#[test]
fn cooperative_defeated_local_waits_for_partner_and_shares_completed_victory() {
    use crate::sim::scenario_session::ScenarioGameMode;
    let (mut sim, owners) = sim_with_houses(&[0, 1, 2]);
    sim.session.set_game_mode(ScenarioGameMode::Lan);
    sim.session.install_network_timing(10);
    sim.session.set_current_house_for_test(Some(owners[0]));
    sim.session.install_multiplayer_house_identity(
        crate::skirmish_modes::MpModeClass::Cooperative,
        Vec::new(),
    );
    for (index, owner) in owners.iter().enumerate() {
        let house = sim.houses.get_mut(owner).unwrap();
        house.set_is_human_for_test(index < 2);
        house
            .tracking_mut_for_test()
            .set_for_test(i32::from(index != 0), &[], (0, 0, 0), &[]);
    }
    let mut individual = sim.clone();
    install_session_admission(
        &mut individual.session,
        &mut individual.mapgen_rng,
        ScenarioGameMode::Lan,
        Some(crate::skirmish_modes::MpModeClass::Cooperative),
        sim.session.rule_policy().with_shared_allied_victory(false),
    );

    for (mut world, shared_victory) in [(sim, true), (individual, false)] {
        world.check_defeat(None, None);
        assert!(world.houses[&owners[0]].is_defeated());
        assert!(!world.houses[&owners[0]].has_lost());
        world
            .houses
            .get_mut(&owners[2])
            .unwrap()
            .tracking_mut_for_test()
            .set_for_test(0, &[], (0, 0, 0), &[]);
        world.check_defeat(None, None);
        assert_eq!(world.houses[&owners[0]].has_won(), shared_victory);
        assert!(world.houses[&owners[1]].has_won());
    }
}

fn network_result_world(local: usize) -> (Simulation, Vec<InternedId>) {
    let (mut sim, owners) = sim_with_houses(&[0, 1, 2]);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
    sim.session.install_network_timing(10);
    sim.session.set_current_house_for_test(Some(owners[local]));
    sim.session
        .install_multiplayer_house_identity(crate::skirmish_modes::MpModeClass::Battle, Vec::new());
    for (index, owner) in owners.iter().enumerate() {
        let house = sim.houses.get_mut(owner).unwrap();
        house.set_is_human_for_test(index < 2);
        house.set_multiplay_passive_for_test(index == 2);
        house
            .tracking_mut_for_test()
            .set_for_test(1, &[], (0, 0, 0), &[]);
    }
    (sim, owners)
}

fn result_state(
    sim: &Simulation,
    owners: &[InternedId],
) -> Vec<(bool, bool, bool, crate::sim::timer::CdTimer)> {
    owners
        .iter()
        .map(|owner| {
            let house = &sim.houses[owner];
            (
                house.is_to_die(),
                house.has_won(),
                house.has_lost(),
                house.outcome_timer(),
            )
        })
        .collect()
}

#[test]
fn network_completion_keeps_shared_house_results_and_only_local_exit_and_vox() {
    use crate::sim::house_state::HouseOutcomeKind;
    use crate::sim::world::{FrameEffects, OutcomeWaitBoundary, SimSoundEvent};
    struct LocalVox {
        owner: InternedId,
        calls: std::cell::Cell<usize>,
    }
    impl OutcomeWaitBoundary for LocalVox {
        fn wait_complete(&mut self, owner: InternedId, _: HouseOutcomeKind) -> bool {
            assert_eq!(
                owner, self.owner,
                "remote results cannot start local Vox waits"
            );
            self.calls.set(self.calls.get() + 1);
            true
        }
    }
    let rules = rules(3);
    let mut snapshots = Vec::new();
    for local in [0, 1] {
        let (mut sim, owners) = network_result_world(local);
        sim.houses
            .get_mut(&owners[1])
            .unwrap()
            .tracking_mut_for_test()
            .set_for_test(0, &[], (0, 0, 0), &[]);
        sim.check_defeat(Some(&rules), None);
        assert!(sim.houses[&owners[0]].has_won());
        assert!(sim.houses[&owners[1]].has_lost());
        assert!(sim.houses[&owners[2]].outcome().is_none());
        assert!(
            ready_outcome_for_owner(
                &sim.session,
                &sim.houses,
                sim.frame_continuation.as_ref(),
                owners[local]
            )
            .is_none()
        );
        let expected = if local == 0 {
            HouseOutcomeKind::Victory
        } else {
            HouseOutcomeKind::Defeat
        };
        let announcements: Vec<_> = sim
            .sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::MatchOutcome { owner, kind } => Some((*owner, *kind)),
                _ => None,
            })
            .collect();
        assert_eq!(announcements, [(owners[local], expected)]);
        let accepted = (result_state(&sim, &owners), sim.state_hash());
        let timer = sim.houses[&owners[local]].outcome_timer();
        sim.session
            .set_binary_frame_for_test(timer.start_frame().wrapping_add(timer.duration()) as u32);
        let mut vox = LocalVox {
            owner: owners[local],
            calls: std::cell::Cell::new(0),
        };
        sim.house_rung(
            &rules,
            None,
            false,
            &mut FrameEffects::empty().with_outcome_wait(&mut vox),
            None,
        )
        .unwrap();
        assert_eq!(vox.calls.get(), 1);
        assert_eq!(
            ready_outcome_for_owner(
                &sim.session,
                &sim.houses,
                sim.frame_continuation.as_ref(),
                owners[local]
            )
            .unwrap()
            .kind,
            expected
        );
        assert!(
            ready_outcome_for_owner(
                &sim.session,
                &sim.houses,
                sim.frame_continuation.as_ref(),
                owners[1 - local]
            )
            .is_none()
        );
        snapshots.push((accepted, (result_state(&sim, &owners), sim.state_hash())));
    }
    assert_eq!(snapshots[0], snapshots[1]);
}

#[test]
fn network_match_winners_are_the_humans_the_completion_flags_to_win() {
    let rules = rules(3);
    let (mut sim, owners) = network_result_world(1);
    assert_eq!(
        network_match_winners(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.houses
        ),
        None
    );
    sim.houses
        .get_mut(&owners[1])
        .unwrap()
        .tracking_mut_for_test()
        .set_for_test(0, &[], (0, 0, 0), &[]);
    sim.check_defeat(Some(&rules), None);
    assert_eq!(
        network_match_winners(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.houses
        ),
        Some(vec![owners[0]])
    );
}

#[test]
fn a_match_only_ai_play_runs_until_one_ai_is_left() {
    let mut rules = rules(3);
    rules.general.paranoid = true;
    rules.general.allies_allowed = true;
    let (mut sim, owners) = sim_with_houses(&[0, 1, 2, 2, 2, 2]);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
    sim.session.install_network_timing(10);
    sim.session.set_current_house_for_test(Some(owners[0]));
    sim.session.install_multiplayer_house_identity(
        crate::skirmish_modes::MpModeClass::Battle,
        vec![owners[0], owners[1]],
    );
    for (index, owner) in owners.iter().enumerate() {
        let house = sim.houses.get_mut(owner).unwrap();
        house.set_is_human_for_test(index < 2);
        house.set_current_iq_for_test(rules.general.max_iq_levels);
        house
            .tracking_mut_for_test()
            .set_for_test(i32::from(index >= 2), &[], (0, 0, 0), &[]);
    }
    let defeat = |sim: &mut Simulation, owner: InternedId| {
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .tracking_mut_for_test()
            .set_for_test(0, &[], (0, 0, 0), &[]);
        sim.check_defeat(Some(&rules), None);
    };
    sim.check_defeat(Some(&rules), None);
    assert!(
        owners[..2]
            .iter()
            .all(|owner| sim.houses[owner].is_defeated())
    );
    assert_eq!(
        network_match_winners(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.houses
        ),
        None
    );
    defeat(&mut sim, owners[2]);
    assert!(
        sim.house_alliances()
            .as_map()
            .values()
            .all(|allies| allies.is_empty())
    );
    assert_eq!(
        network_match_winners(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.houses
        ),
        None
    );
    defeat(&mut sim, owners[3]);
    assert_eq!(
        network_match_winners(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.houses
        ),
        None
    );
    defeat(&mut sim, owners[4]);
    assert_eq!(
        network_match_winners(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.houses
        ),
        Some(Vec::new())
    );
}

#[test]
fn network_country_result_actions_keep_each_human_decision_in_both_views() {
    use crate::sim::house_state::HouseOutcomeKind;
    let rules = rules(3);
    for action in [1, 2] {
        let mut snapshots = Vec::new();
        for local in [0, 1] {
            let (mut sim, owners) = network_result_world(local);
            assert!(request_player_outcome(
                &sim.substrate.entities,
                &sim.interner,
                &mut sim.session,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.trigger_effects,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.super_weapons,
                PlayerOutcomeRequest::Country {
                    country_index: 0,
                    win_on_match: action == 1
                },
                &rules,
                &mut Default::default(),
            ));
            assert_eq!(sim.houses[&owners[0]].has_won(), action == 1);
            assert_eq!(sim.houses[&owners[1]].has_won(), action == 2);
            assert_eq!(sim.houses[&owners[0]].has_lost(), action == 2);
            assert_eq!(sim.houses[&owners[1]].has_lost(), action == 1);
            assert!(sim.houses[&owners[2]].outcome().is_none());
            let accepted = result_state(&sim, &owners);
            let timer = sim.houses[&owners[local]].outcome_timer();
            sim.session.set_binary_frame_for_test(
                timer.start_frame().wrapping_add(timer.duration()) as u32,
            );
            sim.house_rung(&rules, None, false, &mut Default::default(), None)
                .unwrap();
            let expected = if (local == 0) == (action == 1) {
                HouseOutcomeKind::Victory
            } else {
                HouseOutcomeKind::Defeat
            };
            assert_eq!(
                ready_outcome_for_owner(
                    &sim.session,
                    &sim.houses,
                    sim.frame_continuation.as_ref(),
                    owners[local]
                )
                .unwrap()
                .kind,
                expected
            );
            snapshots.push((accepted, result_state(&sim, &owners)));
        }
        assert_eq!(snapshots[0], snapshots[1]);
    }
}

#[test]
fn network_results_preserve_the_shared_to_die_and_allow_win_timer() {
    let rules = rules(3);
    let mut snapshots = Vec::new();
    for local in [0, 1] {
        let (mut sim, owners) = network_result_world(local);
        let dying = owners[0];
        assert!(flag_house_to_die(
            &mut sim.houses,
            sim.session.binary_frame(),
            dying
        ));
        let house = sim.houses.get_mut(&dying).unwrap();
        house.register_allow_win_tag_type();
        house.removed_allow_win_tag(100);
        assert!(request_player_outcome(
            &sim.substrate.entities,
            &sim.interner,
            &mut sim.session,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.trigger_effects,
            &mut sim.sound_events,
            &mut sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            PlayerOutcomeRequest::Flag {
                kind: HouseOutcomeKind::Victory,
                skip_timer: true
            },
            &rules,
            &mut Default::default()
        ));
        assert!(request_player_outcome(
            &sim.substrate.entities,
            &sim.interner,
            &mut sim.session,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.trigger_effects,
            &mut sim.sound_events,
            &mut sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            PlayerOutcomeRequest::EndScenario,
            &rules,
            &mut Default::default()
        ));
        let house = sim.houses.get_mut(&dying).unwrap();
        assert!(!house.has_won(), "FlagToDie blocks AnnounceWin/EndScenario");
        assert_eq!(
            house.outcome_timer(),
            crate::sim::timer::CdTimer::started(100, 60)
        );
        assert!(!house.take_due_to_die(159));
        assert!(
            house.take_due_to_die(160),
            "AllowWin removal postpones the same destruction timer"
        );

        assert!(request_player_outcome(
            &sim.substrate.entities,
            &sim.interner,
            &mut sim.session,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.trigger_effects,
            &mut sim.sound_events,
            &mut sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            PlayerOutcomeRequest::Flag {
                kind: HouseOutcomeKind::Defeat,
                skip_timer: true
            },
            &rules,
            &mut Default::default()
        ));
        assert!(sim.houses[&dying].has_lost());
        assert_eq!(
            sim.houses[&dying].outcome_timer(),
            crate::sim::timer::CdTimer::started(100, 60)
        );
        snapshots.push(result_state(&sim, &owners));
    }
    assert_eq!(snapshots[0], snapshots[1]);
}

#[derive(serde::Deserialize)]
struct NativeGateCase {
    input: serde_json::Value,
    events: Vec<String>,
}

#[test]
fn elimination_policy_controls_the_automatic_house_defeat_gate() {
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let rules = rules(3);
    let stock_skirmish = Skirmish.stock_rule_policy(None);
    for (mode, policy, defeated) in [
        (Campaign, Campaign.stock_rule_policy(None), false),
        (Skirmish, stock_skirmish, true),
        (
            Skirmish,
            stock_skirmish.with_uses_elimination_results(false),
            false,
        ),
    ] {
        let (mut sim, houses) = sim_with_houses(&[0]);
        sim.session.install_admission(mode, None, policy);
        sim.check_defeat(Some(&rules), None);
        assert_eq!(sim.houses[&houses[0]].is_defeated(), defeated);
    }
}

#[test]
fn fourth_base_unit_survival_reaches_the_production_defeat_gate() {
    let mut rules = rules(3);
    rules.general.base_unit_types.push("TANK".into());
    let (mut sim, houses) = sim_with_houses(&[0]);
    let owner = houses[0];
    sim.session.game_options_mut_for_test().short_game = true;
    let extra_mcv = sim
        .spawn_object_limbo_at_height("TANK", "house0", 10, 10, 0, 0, &rules)
        .unwrap();
    sim.check_defeat(Some(&rules), None);
    assert_eq!(sim.houses[&owner].is_defeated(), !rules.ares());
    if rules.ares() {
        sim.uninit_with_rules(extra_mcv, &rules);
        sim.flush_pending_delete();
        sim.check_defeat(Some(&rules), None);
        assert!(sim.houses[&owner].is_defeated());
    }
}

#[test]
fn explicit_keep_alive_false_reaches_both_production_mode_arms() {
    for short_game in [false, true] {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=MARKER\n[MARKER]\nStrength=100\nKeepAlive=no\n",
        ))
        .unwrap();
        let (mut sim, houses) = sim_with_houses(&[0]);
        sim.session.game_options_mut_for_test().short_game = short_game;
        sim.spawn_object_limbo_at_height("MARKER", "house0", 10, 10, 0, 0, &rules)
            .unwrap();
        sim.check_defeat(Some(&rules), None);
        assert_eq!(sim.houses[&houses[0]].is_defeated(), rules.ares());
    }
}

#[derive(serde::Deserialize)]
struct NativeBlowupCase {
    input: serde_json::Value,
    events: Vec<serde_json::Value>,
    original_owners: std::collections::BTreeMap<String, Vec<String>>,
}

#[test]
fn a_computer_defeat_turns_the_computers_left_paranoid() {
    let mut rules = rules(3);
    rules.general.allies_allowed = true;
    let (mut sim, houses) = sim_with_houses(&[0, 1, 1, 1]);
    sim.session.game_options_mut_for_test().short_game = true;
    sim.houses
        .get_mut(&houses[0])
        .unwrap()
        .set_is_human_for_test(true);
    for computer in &houses[1..] {
        sim.houses
            .get_mut(computer)
            .unwrap()
            .set_current_iq_for_test(rules.general.max_iq_levels);
    }

    for (n, refinery) in ["GAREFN", "NAREFN", "NAREFN"].into_iter().enumerate() {
        sim.spawn_object_at_height(
            refinery,
            &format!("house{n}"),
            10 + 10 * n as u16,
            10,
            0,
            0,
            &rules,
        )
        .unwrap();
    }
    for _ in 0..3 {
        if sim.houses[&houses[3]].is_defeated() {
            break;
        }
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert!(sim.houses[&houses[3]].is_defeated());
    let allies = |n: usize| {
        sim.house_alliances()
            .as_map()
            .get(&format!("HOUSE{n}"))
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(
        allies(1),
        std::collections::BTreeSet::from(["HOUSE2".to_string()])
    );
    assert_eq!(
        allies(2),
        std::collections::BTreeSet::from(["HOUSE1".to_string()])
    );
    assert!(allies(0).is_empty() && allies(3).is_empty());
    assert_eq!(sim.houses[&houses[1]].enemy_house(), Some(houses[0]));
}

fn two_house_plane(rules: &RuleSet) -> (Simulation, Vec<InternedId>, [u64; 2]) {
    let (mut sim, houses) = sim_with_houses(&[0, 1]);
    sim.fog.set_width_for_test(40);
    sim.fog.set_height_for_test(40);
    sim.session.game_options_mut_for_test().short_game = true;
    sim.session.set_current_house_for_test(Some(houses[0]));
    let own = sim
        .spawn_object_at_height("GAREFN", "house0", 10, 10, 0, 0, rules)
        .unwrap();
    let enemy = sim
        .spawn_object_at_height("NAREFN", "house1", 30, 30, 0, 0, rules)
        .unwrap();
    (sim, houses, [own, enemy])
}

const CORNERS: [(u16, u16); 4] = [(0, 0), (39, 0), (0, 39), (39, 39)];

#[test]
fn a_local_defeat_reveals_the_whole_map_and_keeps_the_radar_on() {
    let rules = rules(3);
    let (mut sim, houses, [own, _]) = two_house_plane(&rules);
    let step = |sim: &mut Simulation| {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    };
    step(&mut sim);
    for (x, y) in CORNERS {
        assert!(!sim.fog.is_cell_revealed(houses[0], x, y));
    }
    assert!(!crate::sim::radar::has_radar_for_owner(
        &sim, &rules, "house0"
    ));

    sim.uninit_with_rules(own, &rules);
    step(&mut sim);
    step(&mut sim);
    let local = &sim.houses[&houses[0]];
    assert!(local.is_defeated() && local.map_is_clear());
    assert!(local_player_defeated(&sim.session, &sim.houses));
    assert!(sim.fog.whole_map_revealed_for_owner(houses[0]));
    for (x, y) in CORNERS {
        assert!(sim.fog.is_cell_revealed(houses[0], x, y), "{x},{y}");
        assert!(sim.fog.is_ground_unshrouded(houses[0], x, y), "{x},{y}");
        assert!(!sim.fog.is_cell_revealed(houses[1], x, y), "{x},{y}");
    }
    assert!(!sim.fog.whole_map_revealed_for_owner(houses[1]));
    assert!(crate::sim::radar::has_radar_for_owner(
        &sim, &rules, "house0"
    ));
    sim.power_states
        .get_mut(&houses[0])
        .unwrap()
        .recheck_radar();
    step(&mut sim);
    assert!(
        crate::sim::radar::has_radar_for_owner(&sim, &rules, "house0"),
        "no House rechecks radar after the local defeat"
    );
}

#[test]
fn reveal_entire_map_reveals_once_and_only_to_the_current_house() {
    let (mut sim, houses) = sim_with_houses(&[0, 1]);
    sim.fog.set_width_for_test(8);
    sim.fog.set_height_for_test(8);
    let mut context = crate::sim::world::UninitContext::default();
    reveal_entire_map(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        &mut sim.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        None,
        context.reborrow(),
    );
    assert!(
        !sim.fog.whole_map_revealed_for_owner(houses[0]),
        "no current house, no PlayerPtr"
    );

    sim.session.set_current_house_for_test(Some(houses[0]));
    reveal_entire_map(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        &mut sim.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        None,
        context.reborrow(),
    );
    assert!(!sim.houses[&houses[0]].map_is_clear());
    assert!(sim.fog.whole_map_revealed_for_owner(houses[0]));
    assert!(sim.fog.is_cell_revealed(houses[0], 7, 7));
    let plane = save_codec::serialize(&sim.fog.by_owner()[&houses[0]]).unwrap();

    reveal_entire_map(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        &mut sim.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        Some(houses[0]),
        context.reborrow(),
    );
    assert!(sim.houses[&houses[0]].map_is_clear());
    assert_eq!(
        save_codec::serialize(&sim.fog.by_owner()[&houses[0]]).unwrap(),
        plane
    );

    reveal_entire_map(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        &mut sim.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        Some(houses[1]),
        context,
    );
    assert!(sim.houses[&houses[1]].map_is_clear());
    assert!(!sim.fog.whole_map_revealed_for_owner(houses[1]));
    assert!(!sim.fog.is_cell_revealed(houses[1], 7, 7));
}

#[test]
fn the_civilian_house_is_asked_of_its_house_type() {
    for (civilian_side, expected) in [("Civilian", 1), ("Other", 0)] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Countries]\n0=Americans\n1=MapCountry\n2=Neutral\n\
             [Americans]\n[MapCountry]\n[Neutral]\n\
             [Sides]\nAllied=Americans\n{civilian_side}=Neutral\n"
        )))
        .expect("civilian house rules");
        let mut sim = Simulation::with_seed(5);
        let houses: Vec<InternedId> = [("MapHouse", "MapCountry"), ("Neutral", "Neutral")]
            .into_iter()
            .map(|(name, country)| {
                let side = crate::sim::house_state::resolve_house_side_index(
                    &rules,
                    Some(country),
                    Some(civilian_side),
                    0,
                );
                let id = sim.interner.intern(name);
                let country = sim.interner.intern(country);
                sim.houses
                    .register(HouseState::new(id, side, Some(country), false, 0, 10));
                id
            })
            .collect();
        assert_eq!(
            sim.houses[&houses[0]].side_index(),
            -1,
            "a registered sideless Country must not adopt the declared fallback"
        );
        assert_eq!(sim.houses[&houses[1]].side_index(), 1);
        assert_eq!(
            civilian_side_house(&sim.interner, &sim.houses, &rules),
            Some(houses[expected]),
            "{civilian_side}"
        );
    }
}

#[test]
fn an_object_pass_walks_the_houses_for_the_civilian_house_once() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Neutral\n[Americans]\n[Neutral]\n\
         [Sides]\nAllied=Americans\nCivilian=Neutral\n",
    ))
    .expect("civilian house rules");
    let mut sim = Simulation::with_seed(5);
    let register = |sim: &mut Simulation, name: &str| {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, Some(id), false, 0, 10));
        id
    };
    register(&mut sim, "Americans");
    for walks in [1, 2] {
        assert_eq!(
            civilian_side_house_in_pass(
                &sim.interner,
                &sim.houses,
                &mut sim.civilian_house_memo,
                &rules
            ),
            None
        );
        assert_eq!(sim.civilian_house_memo.walks(), walks);
    }
    sim.civilian_house_memo.begin();
    for _ in 0..2 {
        assert_eq!(
            civilian_side_house_in_pass(
                &sim.interner,
                &sim.houses,
                &mut sim.civilian_house_memo,
                &rules
            ),
            None
        );
        assert_eq!(sim.civilian_house_memo.walks(), 3);
    }
    let neutral = register(&mut sim, "Neutral");
    for _ in 0..2 {
        assert_eq!(
            civilian_side_house_in_pass(
                &sim.interner,
                &sim.houses,
                &mut sim.civilian_house_memo,
                &rules
            ),
            Some(neutral)
        );
        assert_eq!(sim.civilian_house_memo.walks(), 4);
    }
    sim.civilian_house_memo.end();
    assert_eq!(
        civilian_side_house_in_pass(
            &sim.interner,
            &sim.houses,
            &mut sim.civilian_house_memo,
            &rules
        ),
        Some(neutral)
    );
    assert_eq!(sim.civilian_house_memo.walks(), 5);
}

#[test]
fn garrisonable_civilian_buildings_share_one_house_walk_in_a_pass() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n2=Neutral\n[Americans]\n[Russians]\n[Neutral]\n\
         [Sides]\nAllied=Americans\nSoviet=Russians\nCivilian=Neutral\n\
         [BuildingTypes]\n0=CITY\n\
         [CITY]\nStrength=400\nTechLevel=-1\nCanBeOccupied=yes\nMaxNumberOccupants=5\n",
    ))
    .expect("city rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x458200);
    let neutral = sim.interner.intern("Neutral");
    sim.houses
        .register(HouseState::new(neutral, 0, Some(neutral), false, 0, 10));
    let buildings: Vec<u64> = [8, 14, 20]
        .into_iter()
        .map(|x| {
            sim.spawn_object("CITY", "Neutral", x, 10, 0, &rules)
                .expect("city building")
        })
        .collect();
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    assert_eq!(
        civilian_side_house(&sim.interner, &sim.houses, &rules),
        Some(neutral)
    );

    sim.advance_live_object_pass(
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    assert_eq!(sim.civilian_house_memo.walks(), 1);
    for building in buildings {
        assert_eq!(sim.substrate.entities.owner_of(building), Some(neutral));
    }
}

#[test]
fn ares_blowup_returns_a_captured_tech_building_to_its_passive_owner() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (returnable, returned) in [("", true), ("Returnable=no\n", false)] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nReturnStructures=yes\n[CombatDamage]\nC4Warhead=Super\n\
             [Warheads]\n0=Super\n\
             [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [BuildingTypes]\n0=OIL\n[OIL]\nStrength=1000\nNeedsEngineer=yes\n{returnable}"
        )))
        .unwrap();
        let (mut sim, houses) = sim_with_houses(&[0, 1]);
        sim.houses
            .get_mut(&houses[1])
            .unwrap()
            .set_multiplay_passive_for_test(true);
        let oil = sim
            .spawn_object_at_height("OIL", "house1", 10, 10, 0, 0, &rules)
            .unwrap();
        sim.change_owner_with_rules(oil, houses[0], &rules, None, &mut Default::default());
        assert!(
            sim.substrate
                .entities
                .get(oil)
                .unwrap()
                .building
                .building_has_engineer
                .is_set()
        );

        sim.house_blowup(
            houses[0],
            super::HouseBlowupSubset::All,
            &rules,
            None,
            &mut Default::default(),
        );
        let building = sim
            .substrate
            .entities
            .get(oil)
            .filter(|building| building.health.current() > 0);
        assert_eq!(building.is_some(), returned, "{returnable:?}");
        if let Some(building) = building {
            assert_eq!(building.owner(), houses[1]);
            assert_eq!(building.health.current(), 1000);
            assert!(!building.building.building_has_engineer.is_set());
            assert!(!building.building_art.stuff_enabled());
        }
    }
}
