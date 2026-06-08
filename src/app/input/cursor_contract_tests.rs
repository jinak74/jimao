use super::*;
use crate::app::input::context_order::OrderModifier;
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::new();
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, side, None, true, 0, 10));
    }
    let house = sim.interner().get("Americans");
    sim.session_mut_for_test().set_current_house_for_test(house);
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);

    let rows = sim.session().map_height();
    reveal_rows(&mut sim, house.unwrap(), rows);
    sim
}

fn reveal_rows(sim: &mut Simulation, owner: crate::sim::intern::InternedId, rows: u16) {
    let (width, height) = (sim.session().map_width(), sim.session().map_height());
    let fog = sim.fog_mut_for_test();
    *fog = crate::sim::vision::FogState::new(width, height);
    fog.reveal_cells_for_owner(
        owner,
        (0..width).flat_map(|x| (0..rows).map(move |y| (x, y))),
    );
}

#[test]
fn retail_berserk_infantry_ctrl_ground_shows_no_move() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let gi = sim
        .spawn_object("E1", "Americans", 12, 10, 0, rules)
        .unwrap();
    sim.entity_mut_for_test(gi)
        .unwrap()
        .berserk
        .set_active_for_test(true);
    let selected = [gi];
    let query = ActionQuery {
        sim: &sim,
        rules: Some(rules),
        overlays: None,
        viewer: sim.session().current_house(),
        selected: &selected,
        modifier: OrderModifier::ForceFire,
        force_move_key: false,
        force_fire_key: true,
        order_mode: crate::app::types::OrderMode::Move,
        planning: false,
        mouse_over: true,
        full_visibility: true,
    };
    assert_eq!(
        query.selection_action((12, 12), None).0,
        Some(CursorFeedbackKind::Invalid)
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_vehicle_capture_cursor_shares_manual_action_and_preserves_shift_selection() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let patch = crate::rules::ini_parser::IniFile::from_str("[E1]\nVehicleThief=yes\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &patch,
    ) else {
        return;
    };
    let mut sim = arena(&retail.rules);
    let actor = sim
        .spawn_object("E1", "Americans", 15, 15, 0, &retail.rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 17, 15, 0, &retail.rules)
        .unwrap();
    let hover = HoverTargetKindWithId {
        stable_id: target,
        kind: HoverTargetKind::EnemyUnit,
    };
    let before = sim.state_hash();
    let control = sim.control_projection();
    assert!(crate::app::input::context_order::vehicle_capture_action(
        &sim,
        &control,
        &retail.rules,
        actor,
        target,
        OrderModifier::Normal,
        false,
    ));
    assert_eq!(
        capability_cursor_for_hover(
            &sim,
            &[actor],
            Some(actor),
            &hover,
            Some(&retail.rules),
            None,
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ),
        CursorFeedbackKind::Enter
    );
    assert!(!crate::app::input::context_order::vehicle_capture_action(
        &sim,
        &control,
        &retail.rules,
        actor,
        target,
        OrderModifier::Shift,
        false,
    ));
    assert_eq!(
        sim.state_hash(),
        before,
        "hover must not change simulation or RNG"
    );
}

#[test]
fn retail_weapon_cursor_overrides_survive_distance() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    assert!(retail.rules.weapon("Sapper").unwrap().sabotage_cursor);
    assert!(retail.rules.weapon("Flare").unwrap().mig_attack_cursor);
    assert!(!retail.rules.weapon("105mm").unwrap().sabotage_cursor);
    assert!(!retail.rules.weapon("105mm").unwrap().mig_attack_cursor);
    for (actor_type, target_type, kind, expected) in [
        (
            "TANY",
            "MTNK",
            HoverTargetKind::EnemyUnit,
            CursorId::Demolish,
        ),
        (
            "BORIS",
            "NAPOWR",
            HoverTargetKind::EnemyStructure,
            CursorId::AirStrike,
        ),
        (
            "TANY",
            "NAPOWR",
            HoverTargetKind::EnemyStructure,
            CursorId::Demolish,
        ),
    ] {
        for x in [17, 27] {
            let mut sim = arena(&retail.rules);
            let actor = sim
                .spawn_object(actor_type, "Americans", 16, 16, 64, &retail.rules)
                .unwrap();
            let target = sim
                .spawn_object(target_type, "Russians", x, 16, 64, &retail.rules)
                .unwrap();
            let before = sim.state_hash();
            let feedback = capability_cursor_for_hover(
                &sim,
                &[actor],
                Some(actor),
                &HoverTargetKindWithId {
                    kind,
                    stable_id: target,
                },
                Some(&retail.rules),
                None,
                crate::app::input::context_order::OrderModifier::Normal,
                false,
                false,
                &mut Default::default(),
            );
            assert_eq!(
                cursor_id_for_feedback(feedback),
                Some(expected),
                "{actor_type} -> {target_type} x={x}"
            );

            assert_eq!(
                crate::app::input::radar::RadarAction::kept(feedback).is_some(),
                actor_type == "TANY" && target_type == "NAPOWR",
                "radar admission: {actor_type} -> {target_type} x={x}"
            );
            assert_eq!(
                sim.state_hash(),
                before,
                "hover must not mutate gameplay/RNG"
            );
        }
    }
}

#[test]
fn retail_cell_chords_have_their_native_cursors() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut sim = arena(&retail.rules);
    let actor = sim
        .spawn_object("MTNK", "Americans", 16, 16, 64, &retail.rules)
        .unwrap();
    for (modifier, expected) in [
        (OrderModifier::AttackMove, CursorId::AttackMove),
        (OrderModifier::GuardArea, CursorId::GuardArea),
    ] {
        let feedback = empty_cell_cursor(
            &sim,
            Some(&retail.rules),
            sim.session().current_house(),
            Some(actor),
            (30, 30),
            modifier,
            crate::app::types::OrderMode::Move,
            true,
        );
        assert_eq!(
            cursor_id_for_feedback(feedback),
            Some(expected),
            "{modifier:?}"
        );
    }
}

#[test]
fn retail_ctrl_alt_over_shroud_is_a_move_for_a_foot() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let tank = sim
        .spawn_object("MTNK", "Americans", 16, 16, 64, rules)
        .unwrap();
    let owner = sim.interner().get("Americans").unwrap();
    reveal_rows(&mut sim, owner, 20);
    let cursor = |sim: &Simulation, cell| {
        cursor_id_for_feedback(empty_cell_cursor(
            sim,
            Some(rules),
            sim.session().current_house(),
            Some(tank),
            cell,
            OrderModifier::GuardArea,
            crate::app::types::OrderMode::Move,
            true,
        ))
    };
    let guards = |sim: &Simulation, cell| {
        crate::app::input::context_order::cell_guard_area_action(
            sim,
            rules,
            tank,
            Some(owner),
            cell,
        )
    };
    assert_eq!(cursor(&sim, (10, 10)), Some(CursorId::GuardArea));
    assert_eq!(cursor(&sim, (10, 30)), Some(CursorId::Move));
    assert!(guards(&sim, (10, 10)));
    assert!(!guards(&sim, (10, 30)));

    sim.entity_mut_for_test(tank)
        .unwrap()
        .berserk
        .set_active_for_test(true);
    assert!(!guards(&sim, (10, 10)));
    assert_eq!(cursor(&sim, (10, 10)), Some(CursorId::Default));
}

#[test]
fn infantry_deploy_and_loaded_transport_self_cursors_share_click_admission() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for (name, loaded, expected) in [
        ("E1", false, CursorId::Deploy),
        ("GGI", false, CursorId::Deploy),
        ("DESO", false, CursorId::Deploy),
        ("FV", true, CursorId::Deploy),
        ("FV", false, CursorId::NoDeploy),
    ] {
        let mut sim = arena(&retail.rules);
        let actor = sim
            .spawn_object(name, "Americans", 16, 16, 64, &retail.rules)
            .unwrap();
        if loaded {
            let passenger = sim
                .spawn_object("E1", "Americans", 15, 16, 64, &retail.rules)
                .unwrap();
            let mut cargo = crate::sim::passenger::PassengerCargo::new(1, 0.0);
            cargo.board_forced_chain(&[(passenger, 1.0)]);
            sim.entity_mut_for_test(actor)
                .unwrap()
                .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::transport(
                    cargo,
                ));
        }
        for modifier in [
            OrderModifier::Normal,
            OrderModifier::ForceFire,
            OrderModifier::ForceMove,
            OrderModifier::GuardArea,
            OrderModifier::AttackMove,
        ] {
            let feedback = capability_cursor_for_hover(
                &sim,
                &[actor],
                Some(actor),
                &HoverTargetKindWithId {
                    stable_id: actor,
                    kind: HoverTargetKind::FriendlyUnit,
                },
                Some(&retail.rules),
                None,
                modifier,
                true,
                false,
                &mut Default::default(),
            );
            assert_eq!(
                cursor_id_for_feedback(feedback),
                Some(expected),
                "{name} {modifier:?}"
            );
        }
    }
}

#[test]
fn retail_infantry_self_click_admission_uses_undeploy_delay() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for (name, delay) in [
        ("E1", -1),
        ("GGI", -1),
        ("DESO", -1),
        ("YURI", 150),
        ("YURIPR", 75),
    ] {
        let rules = &retail.rules;
        let object = rules.object(name).unwrap();
        assert!(object.deployer && object.deploy_fire, "{name}");
        assert_eq!(object.undeploy_delay, delay, "{name}");
        assert_eq!(
            object.deploy_fire_weapon, 1,
            "the unrelated selector: {name}"
        );
        let mut sim = arena(rules);
        let actor = sim
            .spawn_object(name, "Americans", 16, 16, 64, rules)
            .unwrap();
        let owner = sim.session().current_house().unwrap();
        let hover = HoverTargetKindWithId {
            stable_id: actor,
            kind: HoverTargetKind::FriendlyUnit,
        };
        for (doing, delayed_refusal) in [
            (0, false),
            (26, false),
            (27, true),
            (28, true),
            (29, true),
            (30, true),
            (31, true),
            (32, false),
        ] {
            sim.entity_mut_for_test(actor)
                .unwrap()
                .mission_leaf
                .set_infantry_doing_verified(doing)
                .unwrap();
            let refused = delay >= 0 && delayed_refusal;
            let expected = if refused {
                CursorId::NoDeploy
            } else {
                CursorId::Deploy
            };
            for modifier in [
                OrderModifier::Normal,
                OrderModifier::ForceFire,
                OrderModifier::ForceMove,
                OrderModifier::GuardArea,
                OrderModifier::AttackMove,
            ] {
                assert_eq!(
                    cursor_id_for_feedback(capability_cursor_for_hover(
                        &sim,
                        &[actor],
                        Some(actor),
                        &hover,
                        Some(rules),
                        None,
                        modifier,
                        false,
                        false,
                        &mut Default::default(),
                    )),
                    Some(expected),
                    "{name} Doing{doing} {modifier:?}"
                );
            }
            assert_eq!(
                super::super::context_order::self_click_command(
                    &sim,
                    rules,
                    None,
                    owner,
                    &[actor],
                    Some(&hover),
                    false,
                ),
                (!refused).then_some(crate::sim::command::Command::ToggleInfantryDeploy {
                    entity_id: actor,
                }),
                "{name} Doing{doing}"
            );
        }
    }
}

#[test]
fn retail_gi_guardian_and_desolator_self_clicks_complete_both_deployment_directions() {
    fn advance_to(sim: &mut Simulation, rules: &RuleSet, actor: u64, doing: i32) {
        for _ in 0..256 {
            if sim
                .entities()
                .get(actor)
                .unwrap()
                .infantry_sprite_pose()
                .is_some_and(|pose| pose.0 == doing)
            {
                return;
            }
            sim.advance_tick(&[], Some(rules), None, None, 67);
        }
        panic!(
            "deployment did not reach Doing{doing}: {:?}",
            sim.entities().get(actor).unwrap().infantry_sprite_pose()
        );
    }
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    for name in ["E1", "GGI", "DESO"] {
        let mut sim = arena(rules);
        let actor = sim
            .spawn_object(name, "Americans", 16, 16, 64, rules)
            .unwrap();
        let owner = sim.session().current_house().unwrap();
        let hover = HoverTargetKindWithId {
            stable_id: actor,
            kind: HoverTargetKind::FriendlyUnit,
        };
        for destination_doing in [28, 0] {
            assert_eq!(
                cursor_id_for_feedback(capability_cursor_for_hover(
                    &sim,
                    &[actor],
                    Some(actor),
                    &hover,
                    Some(rules),
                    None,
                    OrderModifier::Normal,
                    false,
                    false,
                    &mut Default::default(),
                )),
                Some(CursorId::Deploy),
                "{name}: click toward Doing{destination_doing}"
            );
            let command = super::super::context_order::self_click_command(
                &sim,
                rules,
                None,
                owner,
                &[actor],
                Some(&hover),
                false,
            )
            .unwrap_or_else(|| {
                panic!("{name}: self-click toward Doing{destination_doing} refused")
            });
            assert!(
                sim.apply_command("Americans", &command, Some(rules)),
                "{name}"
            );
            advance_to(&mut sim, rules, actor, destination_doing);
        }
        assert!(
            !sim.entities().get(actor).unwrap().infantry_deploy_doing(),
            "{name}"
        );
    }
}
