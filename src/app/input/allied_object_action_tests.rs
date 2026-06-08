use super::*;
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::app::types::CursorId;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;

fn object_pair(rules: &RuleSet, actor_kind: &str, relation: &str) -> (Simulation, u64, u64) {
    let mut sim = Simulation::with_seed(0xC9_0001);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    for (index, (name, human)) in [("Americans", true), ("Russians", false)]
        .into_iter()
        .enumerate()
    {
        let owner = sim.intern(name);
        sim.houses_mut_for_test().register(HouseState::new(
            owner,
            index as u8,
            None,
            human,
            10_000,
            10,
        ));
    }
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    if relation == "ally" || relation == "reverse-ally" {
        let (asker, other) = if relation == "ally" {
            ("AMERICANS", "RUSSIANS")
        } else {
            ("RUSSIANS", "AMERICANS")
        };

        sim.house_alliances_mut_for_test()
            .entry(asker.into())
            .or_default()
            .insert(other.into());
    }
    let actor = sim
        .spawn_object(actor_kind, "Americans", 10, 10, 0, rules)
        .unwrap();
    let target = sim
        .spawn_object(
            "MTNK",
            if relation == "own" {
                "Americans"
            } else {
                "Russians"
            },
            14,
            10,
            0,
            rules,
        )
        .unwrap();
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    sim.entity_mut_for_test(actor)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    (sim, actor, target)
}

fn picked_target(sim: &Simulation, target: u64) -> HoverTargetKindWithId {
    let (x, y) =
        crate::render::locomotor_visual::screen_position(sim.entities().get(target).unwrap());
    let hover =
        crate::app::input::entity_pick::hover_target_at_point(sim, x, y, "Americans", false)
            .expect("revealed ordinary tank is picked");
    assert_eq!(hover.stable_id, target);
    hover
}

fn ivan_grant_scene() -> Option<(
    crate::rules::retail_ini_fixture::RetailBattleRules,
    Simulation,
    u64,
    u64,
)> {
    let patch = crate::rules::ini_parser::IniFile::from_str(
        "[IVAN]\nAttackFriendlies=yes\nAttackCursorOnFriendlies=no\n",
    );
    let battle = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &patch,
    )?;
    let (sim, actor, target) = object_pair(&battle.rules, "IVAN", "ally");
    assert!(battle.rules.object("IVAN").unwrap().attacks_friendlies());
    assert!(
        !battle
            .rules
            .object("IVAN")
            .unwrap()
            .attack_cursor_on_friendlies
    );
    assert_eq!(battle.rules.object("MTNK").unwrap().passengers, 0);
    assert_eq!(
        attack_action(
            &sim,
            &battle.rules,
            actor,
            &TargetKind::Entity(target),
            false,
            None
        ),
        AttackAction::Attack,
        "canonical Techno grant must already admit the action"
    );
    Some((battle, sim, actor, target))
}

#[test]
fn allied_object_click_dispatches_the_existing_move_receiver() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let (sim, actor, target) = object_pair(&battle.rules, "MTNK", "ally");
    assert_eq!(
        object_click_release(
            &sim,
            &battle.rules,
            &[actor],
            &[actor],
            target,
            &overlays,
            false
        ),
        LeftRelease::Dispatch
    );
    let owner = sim.entities().get(actor).unwrap().owner();
    let command = object_attack_click_command(
        &sim,
        &battle.rules,
        &overlays,
        owner,
        OrderMode::Move,
        OrderModifier::Normal,
        false,
        actor,
        target,
    );
    assert!(
        matches!(command, Some(Command::Move { entity_id, .. } | Command::MoveToObject { entity_id, .. }) if entity_id == actor),
        "NoMove2 still dispatches a Move through the existing destination owner: {command:?}"
    );
}

#[test]
fn allied_object_infantry_and_building_owners_answer_their_own_tails() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let rows = [
        ("E1", "ally", CursorId::NoMove, LeftRelease::Dispatch),
        ("ENGINEER", "ally", CursorId::NoMove, LeftRelease::Dispatch),
        ("CIV1", "ally", CursorId::Select, LeftRelease::Select),
        ("GAPILL", "ally", CursorId::Default, LeftRelease::Select),
        ("E1", "own", CursorId::Select, LeftRelease::Select),
        ("CIV1", "own", CursorId::Select, LeftRelease::Select),
        ("GAPILL", "own", CursorId::Select, LeftRelease::Select),
    ];
    for (kind, relation, cursor, release) in rows {
        let (sim, actor, target) = object_pair(&battle.rules, kind, relation);
        let hover = picked_target(&sim, target);
        assert_eq!(hover.kind, HoverTargetKind::FriendlyUnit);
        assert!(object_action_answers_friendly(
            &sim,
            &[actor],
            actor,
            target
        ));
        let feedback = crate::app::input::cursor::capability_cursor_for_hover(
            &sim,
            &[actor],
            Some(actor),
            &hover,
            Some(&battle.rules),
            Some(&overlays),
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        );
        assert_eq!(
            crate::app::input::cursor::cursor_id_for_feedback(feedback),
            Some(cursor),
            "{kind} over {relation}"
        );
        assert_eq!(
            object_click_release(
                &sim,
                &battle.rules,
                &[actor],
                &[actor],
                target,
                &overlays,
                false
            ),
            release,
            "{kind} over {relation}"
        );
    }
    let (sim, gi, tank) = object_pair(&battle.rules, "E1", "ally");
    let owner = sim.entities().get(gi).unwrap().owner();
    let command = object_attack_click_command(
        &sim,
        &battle.rules,
        &overlays,
        owner,
        OrderMode::Move,
        OrderModifier::Normal,
        false,
        gi,
        tank,
    );
    assert!(
        matches!(command, Some(Command::Move { entity_id, .. } | Command::MoveToObject { entity_id, .. }) if entity_id == gi),
        "the GI's NoMove moves him near the tank: {command:?}"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_building_over_another_selected_building_does_nothing() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let (mut sim, pillbox, _) = object_pair(&battle.rules, "GAPILL", "own");
    let other = sim
        .spawn_object("GAPILL", "Americans", 10, 14, 0, &battle.rules)
        .unwrap();
    sim.entity_mut_for_test(other)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    let selected = [pillbox, other];
    let hover = HoverTargetKindWithId {
        kind: HoverTargetKind::FriendlyStructure,
        stable_id: other,
    };
    let owner = sim.entities().get(pillbox).unwrap().owner();
    let best = cursor_owner(&sim, &battle.rules, &selected, other).expect("a cursor owner");
    let feedback = crate::app::input::cursor::capability_cursor_for_hover(
        &sim,
        &selected,
        Some(best),
        &hover,
        Some(&battle.rules),
        Some(&overlays),
        OrderModifier::Normal,
        false,
        false,
        &mut Default::default(),
    );
    assert_eq!(
        crate::app::input::cursor::cursor_id_for_feedback(feedback),
        Some(CursorId::Default)
    );
    assert_eq!(
        building_selection_click(
            &sim,
            &battle.rules,
            &overlays,
            &selected,
            &selected,
            owner,
            Some(&hover),
            None,
            (10, 14),
            OrderModifier::Normal,
            false,
        ),
        BuildingClick::Nothing
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_lone_selected_ivan_clicking_himself_bombs_nothing() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let (sim, ivan, _) = object_pair(&battle.rules, "IVAN", "own");
    let owner = sim.entities().get(ivan).unwrap().owner();
    let hover = HoverTargetKindWithId {
        kind: HoverTargetKind::FriendlyUnit,
        stable_id: ivan,
    };
    assert!(
        self_click_command(
            &sim,
            &battle.rules,
            None,
            owner,
            &[ivan],
            Some(&hover),
            false
        )
        .is_none()
    );
    assert_eq!(
        attack_action(
            &sim,
            &battle.rules,
            ivan,
            &TargetKind::Entity(ivan),
            false,
            None
        ),
        AttackAction::Attack,
        "the attack rung alone would admit the self-bomb"
    );
    let release = lone_self_foot_release(
        &sim,
        &battle.rules,
        owner,
        &[ivan],
        ivan,
        OrderMode::Move,
        false,
    );
    assert!(
        matches!(
            release,
            Some((
                LeftRelease::Dispatch,
                Some(Command::Move { entity_id, .. } | Command::MoveToObject { entity_id, .. })
            )) if entity_id == ivan
        ),
        "{release:?}"
    );
    assert_eq!(
        lone_self_foot_release(
            &sim,
            &battle.rules,
            owner,
            &[ivan, 99],
            ivan,
            OrderMode::Move,
            false
        ),
        None,
        "a group member is no lone self"
    );
    let (sim, tank, _) = object_pair(&battle.rules, "MTNK", "own");
    assert_eq!(
        lone_self_foot_release(
            &sim,
            &battle.rules,
            owner,
            &[tank],
            tank,
            OrderMode::Move,
            false
        ),
        Some((LeftRelease::Dispatch, None))
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_ground_owner_moves_onto_an_ally_worn_as_a_tree() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    for kind in ["E1", "MTNK"] {
        let (mut sim, actor, target) = object_pair(&battle.rules, kind, "ally");
        let hover = picked_target(&sim, target);
        let tree = sim.intern("TREE01");
        let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
        disguise.acquire(0, Some(tree), None);
        sim.entity_mut_for_test(target).unwrap().seldom.disguise = Some(disguise);
        assert_eq!(
            attack_action(
                &sim,
                &battle.rules,
                actor,
                &TargetKind::Entity(target),
                false,
                Some(&overlays)
            ),
            AttackAction::Move,
            "{kind}"
        );
        let feedback = crate::app::input::cursor::capability_cursor_for_hover(
            &sim,
            &[actor],
            Some(actor),
            &hover,
            Some(&battle.rules),
            Some(&overlays),
            OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        );
        assert_eq!(
            crate::app::input::cursor::cursor_id_for_feedback(feedback),
            Some(CursorId::Move),
            "{kind}"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_pillbox_clicking_an_enemy_out_of_range_selects_it() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let (mut sim, pillbox, near) = object_pair(&battle.rules, "GAPILL", "enemy");
    let far = sim
        .spawn_object("MTNK", "Russians", 28, 10, 0, &battle.rules)
        .unwrap();
    let mcv = sim
        .spawn_object("AMCV", "Americans", 10, 14, 0, &battle.rules)
        .unwrap();
    for (target, action, release) in [
        (near, AttackAction::Attack, LeftRelease::Dispatch),
        (far, AttackAction::None, LeftRelease::Select),
    ] {
        assert_eq!(
            attack_action(
                &sim,
                &battle.rules,
                pillbox,
                &TargetKind::Entity(target),
                false,
                Some(&overlays)
            ),
            action
        );
        for selection in [vec![pillbox], vec![pillbox, mcv]] {
            let dispatch = attack_branch_orders(
                &sim,
                &battle.rules,
                &selection,
                TargetKind::Entity(target),
                false,
                OrderMode::Move,
                &overlays,
            );
            let receivers: Vec<u64> = dispatch.receivers.iter().copied().collect();
            assert_eq!(receivers, [pillbox]);
            assert_eq!(
                object_click_release(
                    &sim,
                    &battle.rules,
                    &selection,
                    &receivers,
                    target,
                    &overlays,
                    false,
                ),
                release,
                "{action:?} {selection:?}"
            );
        }
    }
}

#[test]
fn ctrl_alt_on_a_member_guards_it_and_skips_an_unarmed_receiver() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let (mut sim, tank, other) = object_pair(&battle.rules, "MTNK", "own");
    let mcv = sim
        .spawn_object("AMCV", "Americans", 10, 12, 0, &battle.rules)
        .unwrap();
    let owner = sim.entities().get(tank).unwrap().owner();
    let guard = |actor, target| {
        object_attack_click_command(
            &sim,
            &battle.rules,
            &overlays,
            owner,
            OrderMode::Move,
            OrderModifier::GuardArea,
            true,
            actor,
            target,
        )
    };
    let guards = |actor, target| {
        Some(Command::Guard {
            entity_id: actor,
            target: Some(TargetKind::Entity(target)),
        })
    };
    assert_eq!(guard(tank, other), guards(tank, other));
    assert_eq!(guard(tank, tank), guards(tank, tank));
    assert_eq!(guard(mcv, other), None);
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_receiver_the_player_cannot_control_answers_its_attack_rung_under_alt() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let (mut sim, tank, enemy) = object_pair(&battle.rules, "MTNK", "enemy");
    let bunkered = sim
        .spawn_object("MTNK", "Americans", 10, 12, 0, &battle.rules)
        .unwrap();
    sim.entity_mut_for_test(bunkered)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(3));
    let owner = sim.entities().get(tank).unwrap().owner();
    let click = |actor, modifier, target| {
        object_attack_click_command(
            &sim,
            &battle.rules,
            &overlays,
            owner,
            OrderMode::Move,
            modifier,
            true,
            actor,
            target,
        )
    };
    let alt = OrderModifier::ForceMove;
    assert!(
        matches!(
            click(tank, alt, enemy),
            Some(Command::Move { .. } | Command::MoveToObject { .. })
        ),
        "Alt's Move rung admits the controllable tank"
    );
    assert_eq!(
        click(bunkered, alt, enemy),
        Some(Command::Attack {
            attacker_id: bunkered,
            target_id: enemy,
        })
    );
    assert_eq!(
        click(bunkered, OrderModifier::GuardArea, tank),
        Some(Command::Attack {
            attacker_id: bunkered,
            target_id: tank,
        })
    );
    let cursor = |modifier| {
        crate::app::input::cursor::capability_cursor_for_hover(
            &sim,
            &[bunkered],
            Some(bunkered),
            &picked_target(&sim, tank),
            Some(&battle.rules),
            Some(&overlays),
            modifier,
            true,
            false,
            &mut Default::default(),
        )
    };
    assert_ne!(
        cursor(OrderModifier::ForceFire),
        cursor(OrderModifier::Normal)
    );
    assert_eq!(
        cursor(OrderModifier::GuardArea),
        cursor(OrderModifier::ForceFire)
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_terrain_fire_weapon_attacks_an_enemy_worn_as_a_tree() {
    let patch = crate::rules::ini_parser::IniFile::from_str(
        "[105mm]\nTerrainFire=yes\n[MTNK]\nLegalTarget=no\n",
    );
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &patch,
    ) else {
        return;
    };
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &battle.processed_rules,
        Some(&battle.fixed_art),
    );
    let (mut sim, actor, target) = object_pair(&battle.rules, "MTNK", "enemy");
    let action = |sim: &Simulation| {
        attack_action(
            sim,
            &battle.rules,
            actor,
            &TargetKind::Entity(target),
            false,
            Some(&overlays),
        )
    };
    assert_ne!(action(&sim), AttackAction::Attack, "not LegalTarget=");
    let tree = sim.intern("TREE01");
    let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
    disguise.acquire(0, Some(tree), None);
    sim.entity_mut_for_test(target).unwrap().seldom.disguise = Some(disguise);
    assert_eq!(action(&sim), AttackAction::Attack);
}

#[test]
fn npatch_a_warping_in_legionnaire_takes_no_attack_cursor_over_a_friendly() {
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n0=CLEG\n1=GI\n[CLEG]\nStrength=200\nArmor=none\nPrimary=Tor\n[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nArmor=heavy\n\
         [GI]\nStrength=100\nArmor=none\n\n\
         [Tor]\nDamage=120\nROF=50\nRange=6\nWarhead=WH\nOmniFire=yes\n\
         [WH]\nCellSpread=0\nVersus.none=100%\nVersus.none=100%\n",
    ))
    .unwrap();
    rules.set_npatch_for_test(true);
    let (mut sim, actor, target) = object_pair(&rules, "CLEG", "own");
    sim.entity_mut_for_test(actor)
        .unwrap()
        .install_teleport_state_for_test(Some(TeleportState::for_test(
            TeleportPhase::ChronoDelay,
            8,
            8,
            1,
        )));
    assert!(
        sim.entities().get(actor).unwrap().is_warping_in(),
        "the fixture actor is still warping in"
    );
    let forced = attack_action(&sim, &rules, actor, &TargetKind::Entity(target), true, None);
    assert_ne!(
        forced,
        AttackAction::Attack,
        "a warping-in actor takes the warp rung over an entity"
    );
}
