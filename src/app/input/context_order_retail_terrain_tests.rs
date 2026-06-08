use super::retail_entry_tests::{arena, retail};
use super::*;
use crate::app::input::entity_pick::HoverObject;
use crate::app::types::CursorFeedbackKind;
use crate::map::overlay::TerrainObject;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

const TERRAIN_CELL: (u16, u16) = (16, 17);

fn scene(rules: &RuleSet, kind: &str) -> (Simulation, u64, u64, u64) {
    let mut sim = arena(rules);

    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    let tank = sim
        .spawn_object("MTNK", "Americans", 13, 16, 0, rules)
        .expect("tank");
    let gi = sim
        .spawn_object("E1", "Americans", 13, 19, 0, rules)
        .expect("gi");
    assert_eq!(
        crate::sim::terrain_spawn::construct_terrain_objects(
            &mut sim,
            &[TerrainObject {
                rx: TERRAIN_CELL.0,
                ry: TERRAIN_CELL.1,
                name: kind.into(),
            }],
            rules,
            false,
        ),
        1
    );
    let terrain = sim.terrain_objects().id_at(TERRAIN_CELL).expect(kind);
    (sim, tank, gi, terrain)
}

fn picked(sim: &Simulation, cell: (u16, u16)) -> Option<HoverObject> {
    let half = crate::util::fixed_math::SimFixed::from_num(128);
    let (x, y) = crate::util::lepton::lepton_to_screen(cell.0, cell.1, half, half, 0);
    crate::app::input::entity_pick::hover_object_at_point(sim, x, y, "Americans", true)
}

fn cursor(
    sim: &Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    actor: u64,
    terrain: u64,
    ctrl: bool,
) -> Option<CursorFeedbackKind> {
    crate::app::input::cursor::terrain_object_feedback(
        sim,
        actor,
        terrain,
        ctrl,
        1,
        Some(rules),
        Some(registry),
    )
}

fn assert_moves_near(commands: &[Command], movers: &[u64]) {
    assert_eq!(commands.len(), movers.len(), "{commands:?}");
    for (command, &mover) in commands.iter().zip(movers) {
        assert!(
            matches!(
                command,
                Command::Move { entity_id, .. } | Command::MoveToObject { entity_id, .. }
                    if *entity_id == mover
            ),
            "{command:?}"
        );
    }
}

#[test]
fn a_tree_under_ctrl_is_attacked() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, gi, tree) = scene(rules, "TREE01");
    assert!(
        !rules
            .terrain_object_type_case_insensitive("TREE01")
            .unwrap()
            .immune
    );
    assert_eq!(picked(&sim, TERRAIN_CELL), Some(HoverObject::Terrain(tree)));
    for actor in [tank, gi] {
        assert_eq!(
            cursor(&sim, rules, &registry, actor, tree, true),
            Some(CursorFeedbackKind::EnemyUnit)
        );
    }
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi],
        TargetKind::Entity(tree),
        true,
        OrderMode::Move,
        &registry,
    );
    assert_eq!(
        dispatch.commands,
        [tank, gi].map(|attacker_id| Command::Attack {
            attacker_id,
            target_id: tree,
        })
    );
    assert!(sim.apply_command("Americans", &dispatch.commands[0], Some(rules)));
    assert_eq!(
        sim.entities().get(tank).unwrap().attack_target.target(),
        Some(TargetKind::Entity(tree))
    );
}

#[test]
fn an_immune_terrain_object_under_ctrl_is_no_move() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (sim, tank, gi, tree) = scene(rules, "TIBTRE01");
    assert!(
        rules
            .terrain_object_type_case_insensitive("TIBTRE01")
            .unwrap()
            .immune
    );
    assert_eq!(picked(&sim, TERRAIN_CELL), Some(HoverObject::Terrain(tree)));
    for actor in [tank, gi] {
        assert_eq!(
            cursor(&sim, rules, &registry, actor, tree, true),
            Some(CursorFeedbackKind::Invalid)
        );
    }
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi],
        TargetKind::Entity(tree),
        true,
        OrderMode::Move,
        &registry,
    );
    assert!(dispatch.consumed);
    assert_moves_near(&dispatch.commands, &[tank, gi]);
}

#[test]
fn a_plain_click_over_a_tree_moves_near_it_and_sets_no_rally() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, gi, tree) = scene(rules, "TREE01");
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 20, 4, 0, rules)
        .expect("war factory");
    for actor in [tank, gi] {
        assert_eq!(
            cursor(&sim, rules, &registry, actor, tree, false),
            Some(CursorFeedbackKind::Invalid)
        );
    }
    assert_eq!(
        cursor(&sim, rules, &registry, factory, tree, false),
        Some(CursorFeedbackKind::Default)
    );
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi, factory],
        TargetKind::Entity(tree),
        false,
        OrderMode::Move,
        &registry,
    );
    assert!(dispatch.consumed);
    assert!(dispatch.receivers.contains(&factory));
    assert_moves_near(&dispatch.commands, &[tank, gi]);
}

#[test]
fn an_unarmed_engineer_under_ctrl_moves_near_a_tree() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _, _, tree) = scene(rules, "TREE01");
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 13, 21, 0, rules)
        .expect("engineer");
    assert_eq!(
        cursor(&sim, rules, &registry, engineer, tree, true),
        Some(CursorFeedbackKind::Invalid)
    );
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[engineer],
        TargetKind::Entity(tree),
        true,
        OrderMode::Move,
        &registry,
    );
    assert_moves_near(&dispatch.commands, &[engineer]);
}

#[test]
fn shift_alt_and_ctrl_alt_over_a_tree_take_the_key_rungs() {
    let Some((retail, _)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, gi, tree) = scene(rules, "TREE01");
    for actor in [tank, gi] {
        for (modifier, alt, action) in [
            (
                OrderModifier::Shift,
                false,
                Some(ObjectKeyAction::ToggleSelect),
            ),
            (OrderModifier::ForceMove, true, Some(ObjectKeyAction::Move)),
            (OrderModifier::GuardArea, true, Some(ObjectKeyAction::Move)),
            (OrderModifier::AttackMove, true, Some(ObjectKeyAction::Move)),
            (OrderModifier::AttackMove, false, None),
            (OrderModifier::Normal, false, None),
            (OrderModifier::ForceFire, false, None),
        ] {
            assert_eq!(
                object_key_action(&sim, rules, actor, tree, None, modifier, alt),
                action,
                "{modifier:?} alt {alt}"
            );
        }
        let owner = sim.entities().get(actor).unwrap().owner();
        assert!(
            crate::app::input::commands::object_move_destination(
                &sim,
                rules,
                owner,
                actor,
                tree,
                crate::sim::world::MoveAction::Move,
                true,
            )
            .is_some(),
            "a move near the tree"
        );
    }

    for (modifier, action) in [
        (OrderModifier::Shift, ObjectKeyAction::ToggleSelect),
        (OrderModifier::GuardArea, ObjectKeyAction::GuardArea),
        (OrderModifier::ForceMove, ObjectKeyAction::Move),
    ] {
        assert_eq!(
            object_key_action(&sim, rules, tank, gi, Some(gi), modifier, true),
            Some(action),
            "{modifier:?} over the GI"
        );
    }
    sim.entity_mut_for_test(tank)
        .unwrap()
        .berserk
        .set_active_for_test(true);
    assert_eq!(
        object_key_action(&sim, rules, tank, tree, None, OrderModifier::Shift, false),
        None
    );
}

#[test]
fn a_crazy_ivan_under_ctrl_bombs_a_tree_without_planting_a_bomb() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    assert!(
        rules
            .terrain_object_type_case_insensitive("TREE01")
            .unwrap()
            .bombable
    );
    let (mut sim, _, _, tree) = scene(rules, "TREE01");

    sim.spawn_object("GAPOWR", "Americans", 3, 24, 0, rules)
        .expect("american power plant");
    let ivan = sim
        .spawn_object("IVAN", "Americans", 14, 17, 0, rules)
        .expect("ivan");
    assert_eq!(
        cursor(&sim, rules, &registry, ivan, tree, true),
        Some(CursorFeedbackKind::IvanBomb)
    );
    assert_eq!(
        cursor(&sim, rules, &registry, ivan, tree, false),
        Some(CursorFeedbackKind::Invalid)
    );

    let plain = attack_branch_orders(
        &sim,
        rules,
        &[ivan],
        TargetKind::Entity(tree),
        false,
        OrderMode::Move,
        &registry,
    );
    assert_moves_near(&plain.commands, &[ivan]);
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[ivan],
        TargetKind::Entity(tree),
        true,
        OrderMode::Move,
        &registry,
    );
    assert_eq!(
        dispatch.commands,
        [Command::Attack {
            attacker_id: ivan,
            target_id: tree,
        }]
    );
    let before = sim.terrain_objects().get(tree).cloned();
    assert!(sim.apply_command("Americans", &dispatch.commands[0], Some(rules)));
    for _ in 0..150 {
        sim.advance_tick(&[], Some(rules), None, None, 67);
    }

    let ivan = sim.entities().get(ivan).unwrap();
    assert!(ivan.last_fire_frame.frame() >= 0, "the Ivan fired");
    assert_eq!(ivan.attack_target.target(), None);
    assert_eq!(sim.terrain_objects().get(tree).cloned(), before);
    assert!(
        sim.entities()
            .values()
            .all(|entity| entity.bomb().is_none())
    );
}

#[test]
fn ctrl_shift_over_a_tree_attack_moves_near_it() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (sim, tank, gi, tree) = scene(rules, "TREE01");
    for actor in [tank, gi] {
        assert_eq!(
            object_key_action(
                &sim,
                rules,
                actor,
                tree,
                None,
                OrderModifier::AttackMove,
                false
            ),
            None
        );
        assert_eq!(
            cursor(&sim, rules, &registry, actor, tree, false),
            Some(CursorFeedbackKind::Invalid)
        );
    }
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi],
        TargetKind::Entity(tree),
        false,
        OrderMode::AttackMove,
        &registry,
    );
    assert!(dispatch.consumed);
    assert_eq!(dispatch.commands.len(), 2, "{:?}", dispatch.commands);
    for (command, actor) in dispatch.commands.iter().zip([tank, gi]) {
        let owner = sim.entities().get(actor).unwrap().owner();
        let near = crate::app::input::commands::object_move_destination(
            &sim,
            rules,
            owner,
            actor,
            tree,
            crate::sim::world::MoveAction::NoMove,
            false,
        )
        .expect("a cell near the tree");
        assert_eq!(
            *command,
            Command::AttackMove {
                entity_id: actor,
                target: None,
                destination: Some(near),
            }
        );
    }
}

#[test]
fn the_cursor_owner_decides_the_release_over_a_tree() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, _, tree) = scene(rules, "TREE01");
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 20, 4, 0, rules)
        .expect("war factory");
    for (selection, release) in [
        ([tank], LeftRelease::Dispatch),
        ([factory], LeftRelease::Nothing),
    ] {
        assert_eq!(
            object_click_release(&sim, rules, &selection, &selection, tree, &registry, false),
            release,
            "{selection:?}"
        );
    }
}

#[test]
fn ctrl_alt_over_a_tree_forces_a_pillbox_that_takes_no_key_rung() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _, _, tree) = scene(rules, "TREE01");
    let pillbox = sim
        .spawn_object("GAPILL", "Americans", 15, 15, 0, rules)
        .expect("pillbox");
    assert_eq!(
        object_key_action(
            &sim,
            rules,
            pillbox,
            tree,
            None,
            OrderModifier::GuardArea,
            true
        ),
        None
    );
    assert!(terrain_forced(OrderModifier::GuardArea));
    assert!(!terrain_forced(OrderModifier::AttackMove));
    assert_eq!(
        cursor(&sim, rules, &registry, pillbox, tree, true),
        Some(CursorFeedbackKind::EnemyUnit)
    );
    assert_eq!(
        object_click_release(&sim, rules, &[pillbox], &[pillbox], tree, &registry, true),
        LeftRelease::Dispatch
    );
}

#[test]
fn ctrl_over_a_tree_in_the_attack_move_mode_attack_moves_onto_it() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, gi, tree) = scene(rules, "TREE01");
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi],
        TargetKind::Entity(tree),
        true,
        OrderMode::AttackMove,
        &registry,
    );
    assert_eq!(
        dispatch.commands,
        [tank, gi].map(|entity_id| Command::AttackMove {
            entity_id,
            target: Some(TargetKind::Entity(tree)),
            destination: None,
        })
    );
    assert!(sim.apply_command("Americans", &dispatch.commands[0], Some(rules)));
    assert_eq!(
        sim.entities().get(tank).unwrap().attack_target.target(),
        Some(TargetKind::Entity(tree))
    );
}

#[test]
fn ctrl_on_the_ground_in_the_attack_move_mode_attack_moves_onto_the_cell() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, _, _) = scene(rules, "TREE01");
    let ground = TargetKind::Cell(16, 13);
    let dispatch = |sim: &Simulation, mode| {
        attack_branch_orders(sim, rules, &[tank], ground, true, mode, &registry).commands
    };
    assert_eq!(
        dispatch(&sim, OrderMode::Move),
        [Command::ForceAttackCell {
            attacker_id: tank,
            target_rx: 16,
            target_ry: 13,
        }]
    );
    let promoted = dispatch(&sim, OrderMode::AttackMove);
    assert_eq!(
        promoted,
        [Command::AttackMove {
            entity_id: tank,
            target: Some(ground),
            destination: None,
        }]
    );
    assert!(sim.apply_command("Americans", &promoted[0], Some(rules)));
    assert_eq!(
        sim.entities().get(tank).unwrap().attack_target.target(),
        Some(ground)
    );
}
