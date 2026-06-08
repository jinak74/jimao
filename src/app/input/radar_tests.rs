use super::*;
use crate::app::input::context_order::OrderModifier;
use crate::app::types::OrderMode;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

fn scene() -> Option<(Simulation, RuleSet)> {
    let battle = crate::rules::retail_ini_fixture::retail_battle_rules()?;
    let (sim, rules, _) = Simulation::walk_cell_input_test_scene_with(battle.rules, false);
    Some((sim, rules))
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, type_id: &str, (rx, ry): (u16, u16)) -> u64 {
    let id = sim
        .spawn_object(type_id, "Local", rx, ry, 0, rules)
        .expect(type_id);
    sim.resolve_type_handles(rules);
    id
}

fn query<'a>(sim: &'a Simulation, rules: &'a RuleSet, selected: &'a [u64]) -> ActionQuery<'a> {
    ActionQuery {
        sim,
        rules: Some(rules),
        overlays: None,
        viewer: sim.interner().get("Local"),
        selected,
        modifier: OrderModifier::Normal,
        force_move_key: false,
        force_fire_key: false,
        order_mode: OrderMode::Move,
        planning: false,
        mouse_over: false,
        full_visibility: false,
    }
}

fn planning<'a>(sim: &'a Simulation, rules: &'a RuleSet, selected: &'a [u64]) -> ActionQuery<'a> {
    ActionQuery {
        planning: true,
        ..query(sim, rules, selected)
    }
}

fn ctrl<'a>(sim: &'a Simulation, rules: &'a RuleSet, selected: &'a [u64]) -> ActionQuery<'a> {
    ActionQuery {
        modifier: OrderModifier::ForceFire,
        force_fire_key: true,
        ..query(sim, rules, selected)
    }
}

fn dot(sim: &Simulation, id: u64) -> ((u16, u16), Option<HoverObject>) {
    let entity = sim.entities().get(id).expect("tracked object");
    (
        (entity.position.rx(), entity.position.ry()),
        crate::app::input::entity_pick::hover_object_by_id(sim, id, "Local"),
    )
}

const GROUND: (u16, u16) = (11, 5);

const RIVER: (u16, u16) = (9, 5);

#[test]
fn a_selected_tank_moves_to_the_radar_cell() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", (12, 5));
    assert_eq!(
        action(&query(&sim, &rules, &[tank]), None, GROUND, None),
        Some(RadarAction::Move)
    );
    assert_eq!(
        RadarAction::Move.cursor(false, false),
        CursorId::MinimapMove
    );
}

#[test]
fn the_radar_asks_can_enter_cell() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", (12, 5));
    let selected = [tank];
    assert_eq!(
        action(&query(&sim, &rules, &selected), None, RIVER, None),
        Some(RadarAction::NoMove)
    );
    assert_eq!(
        RadarAction::NoMove.cursor(false, false),
        CursorId::MinimapNoMove
    );
    let tactical = ActionQuery {
        mouse_over: true,
        ..query(&sim, &rules, &selected)
    };
    assert_eq!(
        tactical.selection_action(RIVER, None).0,
        Some(CursorFeedbackKind::Move)
    );
}

#[test]
fn without_a_selection_the_radar_only_recentres() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", (12, 5));
    assert_eq!(action(&query(&sim, &rules, &[]), None, GROUND, None), None);
    let (cell, object) = dot(&sim, tank);
    assert_eq!(action(&query(&sim, &rules, &[]), None, cell, object), None);
}

#[test]
fn minimap_beacons_answer_only_the_empty_radar_click() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let empty = action(&query(&sim, &rules, &[]), None, GROUND, None);
    assert_eq!(with_minimap_beacon(empty, false, true, true, false), None);
    assert_eq!(
        with_minimap_beacon(empty, true, true, true, false),
        Some(RadarAction::PlaceBeacon)
    );
    assert_eq!(
        RadarAction::PlaceBeacon.cursor(true, false),
        CursorId::Beacon
    );
    assert_eq!(with_minimap_beacon(empty, true, false, true, false), None);
    assert_eq!(with_minimap_beacon(empty, true, true, true, true), None);
    let tank = spawn(&mut sim, &rules, "MTNK", (12, 5));
    let moved = action(&query(&sim, &rules, &[tank]), None, GROUND, None);
    assert_eq!(
        with_minimap_beacon(moved, true, true, false, false),
        Some(RadarAction::Move)
    );
}

#[test]
fn own_dots_split_on_the_keep_table() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", (12, 5));
    let other = spawn(&mut sim, &rules, "MTNK", (4, 6));
    let selected = [tank];
    let (cell, object) = dot(&sim, tank);
    assert_eq!(
        action(&query(&sim, &rules, &selected), None, cell, object),
        Some(RadarAction::NoMove)
    );
    let (cell, object) = dot(&sim, other);
    assert_eq!(
        action(&query(&sim, &rules, &selected), None, cell, object),
        None
    );
}

#[test]
fn a_forced_ivan_over_a_bombed_dot_has_no_radar_action() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let ivan = spawn(&mut sim, &rules, "IVAN", (12, 5));
    let tank = sim
        .spawn_object("HTNK", "Enemy", 13, 7, 0, &rules)
        .expect("HTNK");
    sim.resolve_type_handles(&rules);
    sim.bomb_attach_for_test(ivan, Some(tank), &rules);
    sim.bomb_list_update_for_test(&rules);
    sim.bomb_list_update_for_test(&rules);
    let selected = [ivan];
    let forced = ActionQuery {
        modifier: OrderModifier::ForceFire,
        force_fire_key: true,
        ..query(&sim, &rules, &selected)
    };
    let (cell, object) = dot(&sim, tank);
    assert_eq!(
        forced.selection_action(cell, object).0,
        Some(CursorFeedbackKind::NoIvanBomb)
    );
    assert_eq!(action(&forced, None, cell, object), None);
    assert_eq!(
        action(&query(&sim, &rules, &selected), None, cell, object),
        Some(RadarAction::NoMove)
    );
}

#[test]
fn ctrl_over_shroud_keeps_a_buildings_attack() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let pillbox = spawn(&mut sim, &rules, "GAPILL", (12, 5));
    let tank = spawn(&mut sim, &rules, "MTNK", (4, 6));
    let deactivated = spawn(&mut sim, &rules, "MTNK", (12, 6));
    sim.entity_mut_for_test(deactivated)
        .unwrap()
        .deactivated
        .set_for_test(true);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(16, 16);
    let (pillboxes, tanks) = ([pillbox], [tank]);
    assert_eq!(
        action(&ctrl(&sim, &rules, &[deactivated]), None, GROUND, None),
        Some(RadarAction::Move)
    );
    assert!(!ctrl(&sim, &rules, &pillboxes).cell_visible(GROUND));
    assert_eq!(
        action(&ctrl(&sim, &rules, &pillboxes), None, GROUND, None),
        Some(RadarAction::Attack)
    );
    assert_eq!(
        action(&ctrl(&sim, &rules, &tanks), None, GROUND, None),
        Some(RadarAction::Move)
    );
    let tactical = ActionQuery {
        mouse_over: true,
        ..ctrl(&sim, &rules, &pillboxes)
    };
    let kind = tactical.selection_action(GROUND, None).0.unwrap();
    assert_eq!(
        crate::app::input::cursor::shrouded_cell_feedback(kind, tactical.lead_moves_to_shroud()),
        CursorFeedbackKind::Move
    );
    let revealed = ActionQuery {
        full_visibility: true,
        ..ctrl(&sim, &rules, &tanks)
    };
    assert_eq!(
        action(&revealed, None, GROUND, None),
        Some(RadarAction::Attack)
    );
}

#[test]
fn the_foot_shroud_test_reads_the_bridge_deck() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let (mut sim, rules, soldier) = Simulation::walk_cell_input_test_scene_with(battle.rules, true);
    let local = sim.interner().get("Local").unwrap();
    let mapped_but = |sim: &mut Simulation, hidden: (u16, u16)| {
        let fog = sim.fog_mut_for_test();
        *fog = crate::sim::vision::FogState::new(16, 16);
        fog.reveal_cells_for_owner(
            local,
            (0..16)
                .flat_map(|y| (0..16).map(move |x| (x, y)))
                .filter(|&cell| cell != hidden),
        );
    };
    mapped_but(&mut sim, (7, 4));
    assert!(
        sim.foot_cell_shroud_action(local, soldier, (9, 6), &rules)
            .is_some()
    );
    mapped_but(&mut sim, (9, 6));
    assert_eq!(
        sim.foot_cell_shroud_action(local, soldier, (9, 6), &rules),
        None
    );
}

#[test]
fn the_keep_table_reads_the_action_not_its_row() {
    assert_eq!(
        RadarAction::kept(CursorFeedbackKind::Invalid),
        Some(RadarAction::NoMove)
    );
    for kind in [
        CursorFeedbackKind::NoIvanBomb,
        CursorFeedbackKind::Select,
        CursorFeedbackKind::Deploy,
        CursorFeedbackKind::RepairAction(true),
        CursorFeedbackKind::IvanBomb,
        CursorFeedbackKind::Grind,
        CursorFeedbackKind::NoEnter,
        CursorFeedbackKind::WeaponDemolish,
    ] {
        assert_eq!(RadarAction::kept(kind), None, "{kind:?}");
    }
    for kind in [
        CursorFeedbackKind::EnemyUnit,
        CursorFeedbackKind::EnemyOutOfRange,
    ] {
        let attack = RadarAction::kept(kind).unwrap();
        assert_eq!(attack.cursor(false, false), CursorId::MinimapAttack);
        assert_eq!(attack.cursor(true, false), CursorId::MinimapMove);
    }
    for shrouded in [false, true] {
        assert_eq!(
            RadarAction::GuardArea.cursor(shrouded, false),
            CursorId::MinimapGuardArea
        );

        assert_eq!(
            RadarAction::AttackMove.cursor(shrouded, false),
            CursorId::MinimapAttack
        );
    }
    for action in [
        RadarAction::Harvest,
        RadarAction::Enter,
        RadarAction::Sabotage,
    ] {
        assert_eq!(action.cursor(true, false), CursorId::DefaultMini);
    }

    assert_eq!(
        RadarAction::NoMove.cursor(true, true),
        CursorId::MinimapMove
    );
    assert_eq!(
        RadarAction::NoMove.cursor(true, false),
        CursorId::MinimapNoMove
    );
}

#[test]
fn the_armed_superweapon_index_answers_first() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", (12, 5));
    let none = query(&sim, &rules, &[]);
    let selected = [tank];
    let some = query(&sim, &rules, &selected);
    assert_eq!(
        action(&none, Some(0), GROUND, None),
        Some(RadarAction::SuperWeapon(RadarSuperWeapon::Nuke))
    );
    assert_eq!(
        RadarAction::SuperWeapon(RadarSuperWeapon::Nuke).cursor(false, false),
        CursorId::NukeMini
    );
    assert_eq!(action(&some, Some(1), GROUND, None), None);
    assert_eq!(action(&none, Some(3), GROUND, None), None);

    assert_eq!(
        action(&some, Some(3), GROUND, None),
        (!rules.ares_form()).then_some(RadarAction::Move)
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_super_weapon_drawing_another_index_cursor_keeps_its_radar_launch() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "Hills.mmx",
        &crate::rules::ini_parser::IniFile::from_str(
            "[NukeSpecial]\nType=LightningStorm\nCursor=Nuke\n",
        ),
    ) else {
        return;
    };
    let (sim, rules, _) = Simulation::walk_cell_input_test_scene_with(battle.rules, false);
    assert_eq!(rules.super_weapon_index("NukeSpecial"), Some(0));
    let launch = action(&query(&sim, &rules, &[]), Some(0), GROUND, None);
    assert!(
        matches!(
            launch,
            Some(RadarAction::AresSuperWeapon { launch: true, .. })
        ),
        "{launch:?}"
    );
}

#[test]
fn planning_mode_needs_a_selection_that_takes_waypoints() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", (12, 5));
    let harrier = spawn(&mut sim, &rules, "ORCA", (3, 3));
    assert_eq!(
        action(&planning(&sim, &rules, &[tank]), None, GROUND, None),
        Some(RadarAction::Move)
    );
    let mixed = [tank, harrier];
    assert_eq!(
        action(&planning(&sim, &rules, &mixed), None, GROUND, None),
        None
    );
    assert_eq!(
        action(&planning(&sim, &rules, &mixed), Some(0), GROUND, None),
        None
    );
}

#[test]
fn retail_special_place_launches_the_armed_type() {
    use crate::app::input::commands::special_place_type;
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &battle.rules;
    let mut kept = 0;
    for (index, section) in rules.super_weapon_order.iter().enumerate() {
        let own = rules
            .super_weapon(section)
            .and_then(|super_weapon| super_weapon.action.as_deref())
            .unwrap_or("None");
        let armed = Some(section.as_str());
        assert_eq!(
            special_place_type(rules, section, PlaceAction::Stock(own)),
            armed
        );
        if let Armed::Kept(super_weapon) = armed_action(index) {
            let radar = PlaceAction::Stock(super_weapon.action_name());
            assert_eq!(special_place_type(rules, section, radar), armed);
            kept += 1;
        }
    }
    assert_eq!(kept, 7);
}

#[test]
fn the_radar_keeps_the_cursor_where_its_action_writes_none() {
    let nuke = || Some(CursorId::NukeMini);
    assert_eq!(written_cursor(true, true, true, nuke), RadarCursor::Kept);
    assert_eq!(written_cursor(false, false, true, nuke), RadarCursor::Kept);
    assert_eq!(
        written_cursor(false, true, true, || None),
        RadarCursor::Kept
    );
    assert_eq!(written_cursor(false, true, false, nuke), RadarCursor::Arrow);
    assert_eq!(
        written_cursor(false, true, true, nuke),
        RadarCursor::Mini(CursorId::NukeMini)
    );
}

#[test]
fn special_place_names_the_first_type_of_the_release_action() {
    use crate::app::input::commands::special_place_type;
    let read = |ares_key: &str| {
        let ini = format!(
            "[SuperWeaponTypes]\n0=Storm\n1=Bomb\n2=Bomb2\n\
            [Storm]\nType=LightningStorm\nAction=LightningStorm\n\
            [Bomb]\nType=Nuke\nAction=Nuke\n\
            [Bomb2]\nType=Nuke\nAction=nuke\n{ares_key}"
        );
        RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&ini)).unwrap()
    };
    let nuke = PlaceAction::Stock(RadarSuperWeapon::Nuke.action_name());
    let paradrop = PlaceAction::Stock(RadarSuperWeapon::ParaDrop.action_name());
    let stock = read("");
    assert!(!stock.ares_form());
    assert_eq!(special_place_type(&stock, "Storm", nuke), Some("Bomb"));
    assert_eq!(special_place_type(&stock, "Bomb2", nuke), Some("Bomb"));
    assert_eq!(special_place_type(&stock, "Storm", paradrop), None);
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ares = read("SW.Deferment=1\n");
    assert!(ares.ares_form());
    assert_eq!(special_place_type(&ares, "Bomb2", nuke), Some("Bomb2"));
    assert_eq!(special_place_type(&ares, "Storm", nuke), None);
    assert_eq!(
        special_place_type(&ares, "Storm", PlaceAction::Ares),
        Some("Storm")
    );
}
