use super::*;
use crate::app::input::cursor::{capability_cursor_for_hover, cursor_id_for_feedback};
use crate::app::types::CursorId;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    let owner = sim.intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim
}

#[test]
fn retail_guard_cursor_and_click_share_alliance_admission() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    for relation in ["own", "ally", "enemy"] {
        let mut sim = arena(&retail.rules);
        if relation == "ally" {
            sim.house_alliances_mut_for_test()
                .entry("AMERICANS".into())
                .or_default()
                .insert("RUSSIANS".into());
        }
        let actor = sim
            .spawn_object("MTNK", "Americans", 16, 16, 64, &retail.rules)
            .unwrap();
        let target = sim
            .spawn_object(
                "MTNK",
                if relation == "own" {
                    "Americans"
                } else {
                    "Russians"
                },
                18,
                16,
                64,
                &retail.rules,
            )
            .unwrap();
        let hover = HoverTargetKindWithId {
            stable_id: target,
            kind: if relation == "enemy" {
                HoverTargetKind::EnemyUnit
            } else {
                HoverTargetKind::FriendlyUnit
            },
        };
        let before = sim.state_hash();
        let feedback = capability_cursor_for_hover(
            &sim,
            &[actor],
            Some(actor),
            &hover,
            Some(&retail.rules),
            Some(&registry),
            OrderModifier::GuardArea,
            true,
            false,
            &mut Default::default(),
        );
        let command = object_attack_click_command(
            &sim,
            &retail.rules,
            &registry,
            sim.session().current_house().unwrap(),
            OrderMode::Move,
            OrderModifier::GuardArea,
            true,
            actor,
            target,
        );
        if relation == "enemy" {
            assert_eq!(cursor_id_for_feedback(feedback), Some(CursorId::Move));
            assert!(matches!(
                command,
                Some(Command::Move { .. } | Command::MoveToObject { .. })
            ));
        } else {
            assert_eq!(cursor_id_for_feedback(feedback), Some(CursorId::GuardArea));
            assert_eq!(
                command,
                Some(Command::Guard {
                    entity_id: actor,
                    target: Some(TargetKind::Entity(target))
                })
            );
        }
        assert_eq!(sim.state_hash(), before);
    }
}

#[test]
fn retail_engineer_forced_attack_keeps_native_no_move_override() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut sim = arena(&retail.rules);
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let actor = sim
        .spawn_object("ENGINEER", "Americans", 16, 16, 64, &retail.rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 18, 16, 64, &retail.rules)
        .unwrap();
    let hover = HoverTargetKindWithId {
        stable_id: target,
        kind: HoverTargetKind::EnemyUnit,
    };
    let feedback = capability_cursor_for_hover(
        &sim,
        &[actor],
        Some(actor),
        &hover,
        Some(&retail.rules),
        Some(&registry),
        OrderModifier::ForceFire,
        false,
        false,
        &mut Default::default(),
    );
    assert_eq!(cursor_id_for_feedback(feedback), Some(CursorId::NoMove));
    let dispatch = attack_branch_orders(
        &sim,
        &retail.rules,
        &[actor],
        TargetKind::Entity(target),
        true,
        OrderMode::Move,
        &registry,
    );
    assert_eq!(dispatch.commands.len(), 1);
    assert!(matches!(
        dispatch.commands[0],
        Command::Move { .. } | Command::MoveToObject { .. }
    ));
}

#[test]
fn a_deployed_gi_answers_nomove_beyond_his_deployed_range() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let mut sim = arena(rules);
    let deployed = sim
        .spawn_object("E1", "Americans", 16, 16, 64, rules)
        .unwrap();
    let standing = sim
        .spawn_object("E1", "Americans", 16, 22, 64, rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::ToggleInfantryDeploy {
            entity_id: deployed
        },
        Some(rules)
    ));
    for _ in 0..32 {
        sim.advance_tick(&[], Some(rules), None, None, 67);
        if sim
            .entities()
            .get(deployed)
            .unwrap()
            .infantry_deploy_doing()
        {
            break;
        }
    }
    assert!(
        sim.entities()
            .get(deployed)
            .unwrap()
            .infantry_deploy_doing()
    );

    let near = sim
        .spawn_object("MTNK", "Russians", 20, 18, 64, rules)
        .unwrap();
    let far = sim
        .spawn_object("MTNK", "Russians", 28, 16, 64, rules)
        .unwrap();
    let action =
        |actor, target, forced| attack_action(&sim, rules, actor, &target, forced, Some(&registry));
    assert_eq!(
        action(deployed, TargetKind::Entity(near), false),
        AttackAction::Attack
    );
    assert_eq!(
        action(deployed, TargetKind::Entity(far), false),
        AttackAction::NoMove
    );
    assert_eq!(
        action(deployed, TargetKind::Cell(20, 19), true),
        AttackAction::Attack
    );
    assert_eq!(
        action(deployed, TargetKind::Cell(28, 17), true),
        AttackAction::NoMove
    );
    assert_eq!(
        action(standing, TargetKind::Entity(far), false),
        AttackAction::Attack
    );
    assert_eq!(
        action(standing, TargetKind::Cell(28, 17), true),
        AttackAction::Attack
    );

    let cursor = |target| {
        cursor_id_for_feedback(capability_cursor_for_hover(
            &sim,
            &[deployed],
            Some(deployed),
            &HoverTargetKindWithId {
                stable_id: target,
                kind: HoverTargetKind::EnemyUnit,
            },
            Some(rules),
            Some(&registry),
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        ))
    };
    assert_eq!(cursor(near), Some(CursorId::Attack));
    assert_eq!(cursor(far), Some(CursorId::NoMove));

    let ctrl = |target| {
        attack_branch_orders(
            &sim,
            rules,
            &[deployed],
            target,
            true,
            OrderMode::Move,
            &registry,
        )
    };
    assert_eq!(
        ctrl(TargetKind::Entity(near)).commands,
        [Command::Attack {
            attacker_id: deployed,
            target_id: near
        }]
    );
    let walk = ctrl(TargetKind::Entity(far));
    assert!(walk.consumed);
    assert!(
        matches!(
            walk.commands.as_slice(),
            [Command::Move { .. } | Command::MoveToObject { .. }]
        ),
        "{:?}",
        walk.commands
    );
    let cell = ctrl(TargetKind::Cell(28, 17));
    assert!(cell.consumed && cell.commands.is_empty());
}
