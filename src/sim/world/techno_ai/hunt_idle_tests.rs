use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::{ObjectAiCtx, Simulation};

#[test]
fn a_hunter_without_a_target_idles_unless_a_campaign_computer_owns_it() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = retail.rules;
    assert!(!rules.object("E1").unwrap().stupid_hunt);
    for (owner, game_mode_nonzero, idles) in [
        ("Russians", true, true),
        ("Americans", true, true),
        ("Americans", false, true),
        ("Russians", false, false),
    ] {
        let mut sim = Simulation::with_seed(9);
        intern_rule_type_ids(&mut sim.interner, &rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        for (name, side, human) in [("Americans", 0, true), ("Russians", 1, false)] {
            let id = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(id, side, None, human, 0, 10));
        }
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(game_mode_nonzero),
        );
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let hunter = sim
            .spawn_object_at_height("E1", owner, 10, 10, 0, 0, &rules)
            .unwrap();

        assert!(
            sim.infantry_do_action(
                hunter,
                crate::sim::movement::infantry_action::DO_READY,
                false,
                &rules,
            )
            .unwrap()
        );
        let now = sim.session.binary_frame();
        let entity = sim.substrate.entities.get_mut(hunter).unwrap();
        entity.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Hunt),
            queued: MissionId::NONE,
            suspended: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: now,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(now),
        });
        let idle_timer = entity.infantry.as_ref().unwrap().idle_action_timer();
        assert!(idle_timer.due(now), "a fresh rifleman is ready to idle");

        crate::sim::world::dispatch_foot_mission(
            &mut sim,
            hunter,
            &rules,
            &mut ObjectAiCtx::default(),
        )
        .unwrap();

        let entity = sim.substrate.entities.get(hunter).unwrap();
        assert_eq!(entity.attack_target.target(), None, "no enemy to hunt");
        assert_eq!(entity.mission.current().known(), Some(MissionType::Hunt));
        assert_eq!(
            !entity
                .infantry
                .as_ref()
                .unwrap()
                .idle_action_timer()
                .due(now),
            idles,
            "{owner}, game mode nonzero {game_mode_nonzero}: idle action re-arms its timer"
        );
    }
}

#[test]
fn campaign_hunt_marches_to_the_current_players_primary_or_alternate_base() {
    use crate::sim::components::NavTargetRef;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = retail.rules;
    for (game_mode_nonzero, human, player_control, primary, alternate, destination) in [
        (false, false, false, (20, 20), (0, 0), Some((20, 20))),
        (false, false, false, (20, 20), (24, 22), Some((24, 22))),
        (false, false, false, (0, 0), (24, 22), Some((24, 22))),
        (false, false, false, (0, 0), (0, 0), None),
        (true, false, false, (20, 20), (0, 0), None),
        (false, true, false, (20, 20), (0, 0), None),
        (false, false, true, (20, 20), (0, 0), None),
    ] {
        let mut sim = Simulation::with_seed(31);
        intern_rule_type_ids(&mut sim.interner, &rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(game_mode_nonzero),
        );
        let player = sim.intern("Americans");
        let owner = sim.intern("YuriCountry");
        let mut player_house = HouseState::new(player, 0, None, true, 0, 10);
        player_house.set_base_center(primary);
        player_house.set_alternate_base(alternate);
        sim.houses.register(player_house);
        let mut ai_house = HouseState::new(owner, 2, None, human, 0, 10);
        ai_house.set_player_control_for_test(player_control);

        ai_house.set_base_center((30, 30));
        sim.houses.register(ai_house);
        sim.session.set_current_house_for_test(Some(player));
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let hunter = sim
            .spawn_object("YTNK", "YuriCountry", 10, 10, 0, &rules)
            .unwrap();
        let now = sim.session.binary_frame();
        sim.substrate
            .entities
            .get_mut(hunter)
            .unwrap()
            .mission
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Hunt),
                queued: MissionId::NONE,
                suspended: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: now,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(now),
            });

        crate::sim::world::dispatch_foot_mission(
            &mut sim,
            hunter,
            &rules,
            &mut ObjectAiCtx::default(),
        )
        .unwrap();

        let actor = sim.entities().get(hunter).unwrap();
        assert_eq!(actor.attack_target.target(), None);
        assert_eq!(
            actor.navigation.nav_com(),
            destination.map(|(x, y)| NavTargetRef::cell(x, y))
        );
        assert_eq!(
            actor.mission.current().known(),
            Some(if destination.is_some() {
                MissionType::Move
            } else {
                MissionType::Hunt
            }),
            "mode={game_mode_nonzero}, human={human}, player_control={player_control}, primary={primary:?}, alternate={alternate:?}",
        );
    }
}
