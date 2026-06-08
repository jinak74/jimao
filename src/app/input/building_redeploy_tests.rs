use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::mission::MissionType;
use crate::sim::world::Simulation;

fn step(sim: &mut Simulation, rules: &RuleSet) {
    let commands = sim.take_due_commands();
    sim.advance_app_frame(
        &commands,
        rules,
        33,
        crate::sim::world::TickLane::Ordinary,
        &mut Default::default(),
    )
    .unwrap();
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_mcvs_repack_and_follow_the_ground_click_after_deployment() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    for yard in ["GACNST", "NACNST", "YACNST"] {

        rules.set_buildup_control_for_test(yard, [0, 29, 1]);
    }
    for (mcv, yard_type, contact) in [("AMCV", "GACNST"), ("SMCV", "NACNST"), ("PCV", "YACNST")]
        .into_iter()
        .flat_map(|(mcv, yard)| [false, true].map(move |contact| (mcv, yard, contact)))
    {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4436F0);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .mcv_redeploy = true;
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        sim.set_input_delay_ticks(0);
        sim.spawn_object("GAPOWR", "Russians", 3, 3, 0, &rules)
            .unwrap();
        let actor = sim
            .spawn_object(mcv, "Americans", 12, 12, 96, &rules)
            .unwrap();
        assert!(sim.apply_command(
            "Americans",
            &Command::DeployMcv { entity_id: actor },
            Some(&rules)
        ));
        for _ in 0..120 {
            step(&mut sim, &rules);
        }
        let yard = sim
            .entities()
            .values()
            .find(|e| sim.interner().resolve(e.type_ref()) == yard_type)
            .unwrap_or_else(|| panic!("{mcv} must deploy into {yard_type}"))
            .stable_id();
        assert!(
            !sim.entities().get(yard).unwrap().building_up(),
            "{yard_type}"
        );
        let peer = sim
            .spawn_object("GAPOWR", "Americans", 5, 5, 0, &rules)
            .unwrap();
        if contact {

            sim.entity_mut_for_test(yard)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(peer)
                .unwrap();
            sim.entity_mut_for_test(peer)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(yard)
                .unwrap();
        }
        let (orders, announce) =
            building_cell_orders(&sim, &rules, &[yard], owner, (23, 20), false, false);
        assert!(!announce);
        assert!(
            matches!(orders.as_slice(), [Command::SetRally { .. }, Command::SellBuilding { entity_id }]
            if *entity_id == yard),
            "{yard_type}: {orders:?}"
        );
        let goal = match orders[0] {
            Command::SetRally { rx, ry, .. } => (rx, ry),
            _ => unreachable!(),
        };
        for payload in orders {
            assert!(
                crate::app::input::commands::schedule_command_in_sim(
                    &mut sim,
                    "Americans",
                    payload,
                )
                .is_some()
            );
        }
        assert_eq!(
            sim.network_command_queues()
                .local_records()
                .unwrap()
                .iter()
                .map(|record| record.opcode())
                .collect::<Vec<_>>(),
            [0x1e, 0x16]
        );
        let mut converted = None;
        for _ in 0..80 {
            step(&mut sim, &rules);
            converted = sim
                .entities()
                .values()
                .find(|e| sim.interner().resolve(e.type_ref()) == mcv)
                .map(|e| e.stable_id());
            if converted.is_some() {
                break;
            }
        }
        assert!(
            sim.entities().get(yard).is_none(),
            "{yard_type} did not repack: {:?}",
            sim.entities().get(yard).map(|e| (
                e.mission.effective(),
                e.archive_target(),
                e.building_down()
            ))
        );
        let converted = converted.expect("MCV must return");
        assert!(
            sim.entities()
                .get(peer)
                .unwrap()
                .seldom
                .radio_contacts
                .is_empty()
        );
        let unit = sim.entities().get(converted).unwrap();
        assert!(
            [unit.mission.current(), unit.mission.queued()]
                .iter()
                .any(|mission| mission.known() == Some(MissionType::Move)),
            "{mcv} must receive the archived move"
        );
        for _ in 0..600 {
            step(&mut sim, &rules);
            let unit = sim.entities().get(converted).unwrap();
            if (unit.position.rx(), unit.position.ry()) == goal {
                break;
            }
        }
        let unit = sim.entities().get(converted).unwrap();
        assert_eq!((unit.position.rx(), unit.position.ry()), goal, "{mcv}");
    }
}

#[test]
fn construction_yard_ground_orders_match_native_redeploy_admission() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    for (name, enabled, skirmish, human, contact, admitted) in [
        ("enabled", true, true, true, false, true),
        ("radio contact", true, true, true, true, true),
        ("disabled", false, true, true, false, false),
        ("campaign", true, false, true, false, false),
        ("computer", true, true, false, false, false),
    ] {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4436F0);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Americans").unwrap();
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(human);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(skirmish),
        );
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .mcv_redeploy = enabled;
        let yard = sim
            .spawn_object("GACNST", "Americans", 12, 12, 0, &rules)
            .unwrap();
        let peer = sim
            .spawn_object("GAPOWR", "Americans", 5, 5, 0, &rules)
            .unwrap();
        if contact {
            sim.entity_mut_for_test(yard)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(peer)
                .unwrap();
        }
        assert_eq!(
            sim.takes_rally_point(yard, "Americans", &rules),
            admitted,
            "{name}"
        );
        let (orders, _) =
            building_cell_orders(&sim, &rules, &[yard], owner, (23, 20), false, false);
        assert_eq!(!orders.is_empty(), admitted, "{name}");
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_rally_yard_issues_no_ground_orders_when_redeploy_is_disabled() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::{CellActionQuery, MoveAction};

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &IniFile::from_str("[GACNST]\nFactory=UnitType\n"),
    ) else {
        return;
    };
    let rules = retail.rules;
    let (mut sim, owner) = yard_arena(&rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .mcv_redeploy = false;
    let yard = sim
        .spawn_object("GACNST", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let cell = (23, 20);
    assert_eq!(
        sim.cell_move_action(
            owner,
            yard,
            cell,
            CellActionQuery {
                mouse_over: true,
                shift: false,
            },
            &rules,
        ),
        Ok(MoveAction::Move)
    );
    assert_eq!(
        click(&sim, &rules, &[yard], None, cell, OrderModifier::Normal),
        BuildingClick::Orders(Vec::new(), false)
    );
}

#[test]
fn delegated_ai_yard_uses_the_redeploy_cursor_fallback_and_native_sale_queue() {
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::{CellActionQuery, MoveAction};

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    rules.set_buildup_control_for_test("GACNST", [0, 29, 1]);
    let size = 64;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x443A7B, size);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        size,
        (0..size)
            .flat_map(|y| (0..size).map(move |x| (x, y)))
            .filter(|&(x, y)| x >= 16 || y >= 16),
    );
    sim.resolve_type_handles(&rules);
    let player = sim.interner().get("Americans").unwrap();
    let delegated = sim.interner().get("Russians").unwrap();
    let session = sim.session_mut_for_test();
    session.set_current_house_for_test(Some(player));
    session.set_game_mode(ScenarioGameMode::Lan);
    session.game_options_mut_for_test().mcv_redeploy = true;
    session.game_options_mut_for_test().short_game = false;
    sim.install_network_timing(10);
    sim.network_command_queues()
        .install_timing(1, std::num::NonZeroU8::new(5).unwrap(), [1]);
    sim.spawn_object("GAPOWR", "Americans", 3, 3, 0, &rules)
        .unwrap();
    let yard = sim
        .spawn_object("GACNST", "Russians", 6, 6, 0, &rules)
        .unwrap();
    let origin = sim.object_coords_cell(yard).unwrap();
    assert!(!sim.owner_is_human(delegated));

    let grant = |level| {
        vec![ControlGrant {
            source: 1,
            house: 0,
            level,
        }]
    };
    let mut tactical = sim.clone();
    tactical
        .install_control_grants(grant(ControlGrantLevel::UnitsOnly))
        .unwrap();
    assert!(!tactical.local_takes_rally_point(yard, player, &rules));
    sim.install_control_grants(grant(ControlGrantLevel::FullControl))
        .unwrap();
    assert_eq!(
        sim.cell_move_action(
            player,
            yard,
            (10, 10),
            CellActionQuery {
                mouse_over: true,
                shift: false
            },
            &rules
        )
        .unwrap(),
        MoveAction::Move
    );
    assert_eq!(
        sim.factory_rally_cell_input(yard, (56, 56), &rules)
            .unwrap(),
        Some(origin)
    );
    let (orders, _) = building_cell_orders(&sim, &rules, &[yard], player, (10, 10), false, false);
    assert!(
        matches!(orders.as_slice(), [Command::SetRally { .. }, Command::SellBuilding { entity_id }] if *entity_id == yard)
    );
    for command in orders {
        assert!(
            crate::app::input::commands::schedule_command_in_sim(&mut sim, "Americans", command)
                .is_some()
        );
    }
    let mut queue = sim.network_command_queues();
    let records: Vec<_> = queue
        .local_records()
        .unwrap()
        .into_iter()
        .cloned()
        .collect();
    assert_eq!(
        records
            .iter()
            .map(|record| (record.house_id(), record.opcode()))
            .collect::<Vec<_>>(),
        [(1, 0x1e), (1, 0x16)]
    );
    queue.commit_local_mirrors(&records).unwrap();

    for _ in 0..120 {
        step(&mut sim, &rules);
        if sim.entities().get(yard).is_none() {
            break;
        }
    }
    assert!(
        sim.entities().get(yard).is_none(),
        "the queued sale must finish"
    );
    assert!(
        sim.entities().values().any(|entity| {
            entity.owner() == delegated && sim.interner().resolve(entity.type_ref()) == "AMCV"
        }),
        "the AI house gets an MCV instead of a sale refund"
    );
    assert!(!sim.owner_is_human(delegated));
}

fn yard_arena(rules: &RuleSet) -> (Simulation, InternedId) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x447540);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        32,
        (24..32).flat_map(|y| (24..32).map(move |x| (x, y))),
    );
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .mcv_redeploy = true;
    (sim, owner)
}

fn click(
    sim: &Simulation,
    rules: &RuleSet,
    selection: &[u64],
    hover: Option<(HoverTargetKind, u64)>,
    cell: (u16, u16),
    modifier: OrderModifier,
) -> BuildingClick {
    click_over(sim, rules, selection, hover, None, cell, modifier)
}

fn click_over(
    sim: &Simulation,
    rules: &RuleSet,
    selection: &[u64],
    hover: Option<(HoverTargetKind, u64)>,
    terrain: Option<u64>,
    cell: (u16, u16),
    modifier: OrderModifier,
) -> BuildingClick {
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::empty();
    let hover = hover.map(|(kind, stable_id)| HoverTargetKindWithId { kind, stable_id });
    let force_move_key = matches!(
        modifier,
        OrderModifier::ForceMove | OrderModifier::GuardArea
    );
    building_selection_click(
        sim,
        rules,
        &registry,
        selection,
        selection,
        sim.session().current_house().unwrap(),
        hover.as_ref(),
        terrain,
        cell,
        modifier,
        force_move_key,
    )
}

fn rallies(click: &BuildingClick) -> Vec<u64> {
    match click {
        BuildingClick::Orders(orders, _) => orders
            .iter()
            .flat_map(|order| match order {
                Command::SetRally { producer_ids, .. } => producer_ids.clone(),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn archives(click: &BuildingClick) -> Vec<(u64, u64)> {
    match click {
        BuildingClick::Orders(orders, _) => orders
            .iter()
            .filter_map(|order| match order {
                Command::ArchiveObject {
                    entity_id,
                    target_id,
                } => Some((*entity_id, *target_id)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn packs_up(click: &BuildingClick) -> bool {
    matches!(click, BuildingClick::Orders(orders, _)
        if orders.iter().any(|order| matches!(order, Command::SellBuilding { .. })))
}

#[test]
fn a_selected_factory_or_yard_selects_another_houses_unit_instead_of_rallying() {
    use HoverTargetKind::{EnemyUnit, FriendlyUnit, HiddenEnemy};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let (mut sim, _) = yard_arena(&rules);
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 6, 6, 0, &rules)
        .unwrap();
    let yard = sim
        .spawn_object("GACNST", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let enemy = sim
        .spawn_object("MTNK", "Russians", 20, 18, 64, &rules)
        .unwrap();
    let own = sim
        .spawn_object("MTNK", "Americans", 20, 10, 64, &rules)
        .unwrap();
    for selection in [vec![factory], vec![yard], vec![factory, yard]] {
        let over_enemy = |modifier| {
            click(
                &sim,
                &rules,
                &selection,
                Some((EnemyUnit, enemy)),
                (20, 17),
                modifier,
            )
        };
        for modifier in [OrderModifier::Normal, OrderModifier::ForceFire] {
            assert_eq!(over_enemy(modifier), BuildingClick::Select, "{selection:?}");
        }
        let alt = over_enemy(OrderModifier::ForceMove);
        assert!(!packs_up(&alt), "{selection:?}: {alt:?}");
        let expected = if selection.contains(&factory) {
            vec![factory]
        } else {
            Vec::new()
        };
        assert_eq!(rallies(&alt), expected, "{selection:?}: {alt:?}");
        let archived = if selection.contains(&yard) {
            vec![(yard, enemy)]
        } else {
            Vec::new()
        };
        assert_eq!(archives(&alt), archived, "{selection:?}: {alt:?}");
        assert_eq!(
            click(
                &sim,
                &rules,
                &selection,
                Some((FriendlyUnit, own)),
                (20, 10),
                OrderModifier::GuardArea,
            ),
            BuildingClick::Orders(Vec::new(), false),
            "{selection:?}"
        );

        let hidden = click(
            &sim,
            &rules,
            &selection,
            Some((HiddenEnemy, enemy)),
            (20, 18),
            OrderModifier::Normal,
        );
        assert!(!packs_up(&hidden), "{hidden:?}");
        assert_eq!(
            rallies(&hidden).contains(&factory),
            selection.contains(&factory),
            "{hidden:?}"
        );
    }

    let alt = click(
        &sim,
        &rules,
        &[factory],
        Some((EnemyUnit, enemy)),
        (20, 17),
        OrderModifier::ForceMove,
    );
    let expected = sim
        .factory_rally_cell_input(factory, (20, 18), &rules)
        .unwrap();
    assert!(
        matches!(&alt, BuildingClick::Orders(orders, _)
            if matches!(orders.as_slice(), [Command::SetRally { rx, ry, .. }]
                if Some((*rx, *ry)) == expected)),
        "{alt:?} vs {expected:?}"
    );
}

#[test]
fn a_yard_neither_archives_nor_packs_up_over_a_cell_it_cannot_stand_on() {
    use crate::sim::world::{CellActionQuery, MoveAction};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let (mut sim, owner) = yard_arena(&rules);
    let yard = sim
        .spawn_object("GACNST", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let slave_yard = sim
        .spawn_object("YAREFN", "Americans", 4, 20, 0, &rules)
        .unwrap();
    let enemy_yard = sim
        .spawn_object("GACNST", "Russians", 4, 4, 0, &rules)
        .unwrap();

    let action = |id, cell, shift| {
        sim.cell_move_action(
            owner,
            id,
            cell,
            CellActionQuery {
                mouse_over: true,
                shift,
            },
            &rules,
        )
        .unwrap()
    };
    let (land, water) = ((20, 12), (27, 27));
    assert_eq!(action(yard, land, false), MoveAction::Move);
    assert_eq!(action(yard, water, false), MoveAction::NoMove);
    assert_eq!(action(yard, water, true), MoveAction::Move);
    assert_eq!(action(slave_yard, water, false), MoveAction::Move);
    assert_eq!(action(enemy_yard, land, false), MoveAction::None);

    let ground = |cell| click(&sim, &rules, &[yard], None, cell, OrderModifier::Normal);
    let on_land = ground(land);
    assert!(
        matches!(&on_land, BuildingClick::Orders(orders, _)
            if matches!(orders.as_slice(), [Command::SetRally { .. }, Command::SellBuilding { entity_id }]
                if *entity_id == yard)),
        "{on_land:?}"
    );
    assert_eq!(ground(water), BuildingClick::Orders(Vec::new(), false));
}

#[test]
fn a_yard_click_whose_rally_search_misses_archives_its_own_cell() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let size = 64;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x443A7B, size);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        size,
        (0..size)
            .flat_map(|y| (0..size).map(move |x| (x, y)))
            .filter(|&(x, y)| x >= 16 || y >= 16),
    );
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .mcv_redeploy = true;
    sim.set_input_delay_ticks(0);
    let yard = sim
        .spawn_object("GACNST", "Americans", 6, 6, 0, &rules)
        .unwrap();
    sim.entity_mut_for_test(yard)
        .unwrap()
        .set_archive_target(Some(TargetKind::Cell(12, 12)));
    let own = sim.object_coords_cell(yard).unwrap();

    assert_eq!(own, (8, 8));

    let ordered = click(&sim, &rules, &[yard], None, (56, 56), OrderModifier::Shift);
    let BuildingClick::Orders(orders, false) = ordered else {
        panic!("{ordered:?}");
    };
    assert_eq!(
        orders,
        [
            Command::SetRally {
                rx: own.0,
                ry: own.1,
                producer_ids: vec![yard],
            },
            Command::SellBuilding { entity_id: yard },
        ]
    );
    let tick = sim.session().tick();
    sim.queue_commands(
        orders
            .into_iter()
            .map(|payload| CommandEnvelope::new(owner, tick, payload)),
    );
    step(&mut sim, &rules);
    assert_eq!(
        sim.entities().get(yard).map(|yard| yard.archive_target()),
        Some(Some(TargetKind::Cell(own.0, own.1)))
    );

    let factory = sim
        .spawn_object("GAWEAP", "Americans", 0, 11, 0, &rules)
        .unwrap();
    assert_eq!(
        click(
            &sim,
            &rules,
            &[factory],
            None,
            (56, 56),
            OrderModifier::Shift
        ),
        BuildingClick::Orders(Vec::new(), true)
    );
}

#[test]
fn ctrl_alt_on_the_ground_does_not_pack_up_an_active_yard() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let (mut sim, _) = yard_arena(&rules);
    let slave_yard = sim
        .spawn_object("YAREFN", "Americans", 4, 20, 0, &rules)
        .unwrap();
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 6, 6, 0, &rules)
        .unwrap();
    let ground =
        |selection: &[u64], modifier| click(&sim, &rules, selection, None, (12, 20), modifier);
    assert!(packs_up(&ground(&[slave_yard], OrderModifier::Normal)));
    assert_eq!(
        ground(&[slave_yard], OrderModifier::GuardArea),
        BuildingClick::Orders(Vec::new(), false)
    );
    assert_eq!(
        rallies(&ground(&[factory], OrderModifier::GuardArea)),
        [factory]
    );
}

#[test]
fn a_yard_click_past_the_playfield_edge_packs_up_toward_the_clamped_cell() {
    use crate::sim::world::{CellActionQuery, MoveAction};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let (mut sim, owner) = yard_arena(&rules);
    let yard = sim
        .spawn_object("GACNST", "Americans", 12, 12, 0, &rules)
        .unwrap();
    *sim.playfield_bounds_mut_for_test() = Some(crate::map::playfield::PlayfieldBounds {
        base: 32,
        off_fc: 4,
        off_100: 4,
        off_104: 20,
        off_108: 12,
    });
    let cursor = |cell| {
        sim.cell_move_action(
            owner,
            yard,
            cell,
            CellActionQuery {
                mouse_over: true,
                shift: false,
            },
            &rules,
        )
        .unwrap()
    };
    let edge = (0..24u16)
        .flat_map(|y| (0..24u16).map(move |x| (x, y)))
        .find(|&cell| {
            let clamped = sim.clamped_click_cell(cell);
            clamped != cell && cursor(clamped) == MoveAction::Move
        })
        .expect("a land Cell past the playfield edge");
    assert_eq!(cursor(edge), MoveAction::NoMove);
    let ordered = click(&sim, &rules, &[yard], None, edge, OrderModifier::Normal);
    assert!(packs_up(&ordered), "{edge:?}: {ordered:?}");
}

#[test]
fn an_alt_click_rallies_a_war_factory_only_onto_an_object_it_can_reach() {
    use crate::app::types::CursorFeedbackKind;
    use HoverTargetKind::EnemyUnit;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x447210);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        32,
        (0..32).flat_map(|y| (13..=18).map(move |x| (x, y))),
    );
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 3, 4, 0, &rules)
        .unwrap();
    let depot = sim
        .spawn_object("GADEPT", "Americans", 3, 20, 0, &rules)
        .unwrap();
    let shipyard = sim
        .spawn_object("GAYARD", "Americans", 14, 1, 0, &rules)
        .unwrap();
    let near = sim
        .spawn_object("MTNK", "Russians", 10, 12, 64, &rules)
        .unwrap();
    let across = sim
        .spawn_object("MTNK", "Russians", 24, 8, 64, &rules)
        .unwrap();
    let ship = sim
        .spawn_object("HYD", "Russians", 15, 24, 64, &rules)
        .unwrap();
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let cursor = |building, target| {
        super::super::cursor::capability_cursor_for_hover(
            &sim,
            &[building],
            Some(building),
            &HoverTargetKindWithId {
                kind: EnemyUnit,
                stable_id: target,
            },
            Some(&rules),
            None,
            OrderModifier::ForceMove,
            true,
            false,
            &mut Default::default(),
        )
    };
    let alt = |building, target| {
        let entity = sim.entities().get(target).unwrap();
        click(
            &sim,
            &rules,
            &[building],
            Some((EnemyUnit, target)),
            (entity.position.rx(), entity.position.ry()),
            OrderModifier::ForceMove,
        )
    };
    for (building, target, reaches) in [
        (factory, near, true),
        (factory, across, false),
        (factory, ship, false),
        (shipyard, ship, false),
        (shipyard, near, false),
    ] {
        assert_eq!(
            cursor(building, target),
            if reaches {
                CursorFeedbackKind::Move
            } else {
                CursorFeedbackKind::Invalid
            },
            "{building} over {target}",
        );
        let rallied = if reaches { vec![building] } else { Vec::new() };
        assert_eq!(
            rallies(&alt(building, target)),
            rallied,
            "{building} over {target}"
        );
    }
    for target in [near, across, ship] {
        assert_eq!(cursor(depot, target), CursorFeedbackKind::Move);
    }
}

#[test]
fn a_yard_alt_click_archives_the_object_and_its_mcv_drives_there() {
    use HoverTargetKind::FriendlyUnit;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;

    rules.set_buildup_control_for_test("GACNST", [0, 29, 1]);
    let (mut sim, owner) = yard_arena(&rules);
    sim.set_input_delay_ticks(0);
    sim.spawn_object("GAPOWR", "Russians", 3, 3, 0, &rules)
        .unwrap();
    let yard = sim
        .spawn_object("GACNST", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("MTNK", "Americans", 21, 8, 64, &rules)
        .unwrap();
    let alt = click(
        &sim,
        &rules,
        &[yard],
        Some((FriendlyUnit, tank)),
        (21, 8),
        OrderModifier::ForceMove,
    );
    let BuildingClick::Orders(orders, false) = alt else {
        panic!("{alt:?}");
    };
    assert_eq!(
        orders,
        [Command::ArchiveObject {
            entity_id: yard,
            target_id: tank,
        }]
    );
    let tick = sim.session().tick();
    sim.queue_commands(
        orders
            .into_iter()
            .chain([Command::SellBuilding { entity_id: yard }])
            .map(|payload| CommandEnvelope::new(owner, tick, payload)),
    );
    step(&mut sim, &rules);
    assert_eq!(
        sim.entities().get(yard).map(|yard| yard.archive_target()),
        Some(Some(TargetKind::Entity(tank)))
    );
    let mut mcv = None;
    for _ in 0..80 {
        step(&mut sim, &rules);
        mcv = sim
            .entities()
            .values()
            .find(|e| sim.interner().resolve(e.type_ref()) == "AMCV")
            .map(|e| e.stable_id());
        if mcv.is_some() {
            break;
        }
    }
    let mcv = mcv.expect("the yard must pack up");
    let unit = sim.entities().get(mcv).unwrap();
    assert!(
        [unit.mission.current(), unit.mission.queued()]
            .iter()
            .any(|mission| mission.known() == Some(MissionType::Move))
    );
    let beside_tank = |sim: &Simulation| {
        let unit = sim.entities().get(mcv).unwrap();
        unit.position.rx().abs_diff(21) <= 1 && unit.position.ry().abs_diff(8) <= 1
    };
    for _ in 0..600 {
        if beside_tank(&sim) {
            break;
        }
        step(&mut sim, &rules);
    }
    assert!(beside_tank(&sim), "the MCV must drive to the archived tank");
}

#[test]
fn an_object_archive_whose_target_is_gone_clears_the_archive() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let (mut sim, _) = yard_arena(&rules);
    let yard = sim
        .spawn_object("GACNST", "Americans", 12, 12, 0, &rules)
        .unwrap();
    sim.entity_mut_for_test(yard)
        .unwrap()
        .set_archive_target(Some(TargetKind::Cell(20, 12)));
    assert!(sim.apply_command(
        "Americans",
        &Command::ArchiveObject {
            entity_id: yard,
            target_id: 0xDEAD,
        },
        Some(&rules)
    ));
    assert_eq!(sim.entities().get(yard).unwrap().archive_target(), None);

    assert!(sim.apply_command(
        "Russians",
        &Command::ArchiveObject {
            entity_id: yard,
            target_id: yard,
        },
        Some(&rules)
    ));
    assert_eq!(
        sim.entities().get(yard).unwrap().archive_target(),
        Some(TargetKind::Entity(yard))
    );
}

#[test]
fn a_yard_alt_click_over_a_tree_archives_it_and_its_mcv_drives_there() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    rules.set_buildup_control_for_test("GACNST", [0, 29, 1]);
    let (mut sim, owner) = yard_arena(&rules);
    sim.set_input_delay_ticks(0);
    sim.spawn_object("GAPOWR", "Russians", 3, 3, 0, &rules)
        .unwrap();
    let yard = sim
        .spawn_object("GACNST", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 6, 18, 0, &rules)
        .unwrap();
    assert_eq!(
        crate::sim::terrain_spawn::construct_terrain_objects(
            &mut sim,
            &[crate::map::overlay::TerrainObject {
                rx: 21,
                ry: 8,
                name: "TREE01".into(),
            }],
            &rules,
            false,
        ),
        1
    );
    let tree = sim.terrain_objects().id_at((21, 8)).expect("tree");
    let over_tree = |selection: &[u64], modifier| {
        click_over(&sim, &rules, selection, None, Some(tree), (21, 8), modifier)
    };
    for modifier in [OrderModifier::ForceMove, OrderModifier::GuardArea] {
        let alt = over_tree(&[yard], modifier);
        assert_eq!(archives(&alt), [(yard, tree)], "{modifier:?}");
        assert!(!packs_up(&alt), "{modifier:?}");

        assert_eq!(
            over_tree(&[factory], modifier),
            BuildingClick::Nothing,
            "{modifier:?}"
        );
    }
    let tick = sim.session().tick();
    sim.queue_commands(
        [
            Command::ArchiveObject {
                entity_id: yard,
                target_id: tree,
            },
            Command::SellBuilding { entity_id: yard },
        ]
        .map(|payload| CommandEnvelope::new(owner, tick, payload)),
    );
    step(&mut sim, &rules);
    assert_eq!(
        sim.entities().get(yard).map(|yard| yard.archive_target()),
        Some(Some(TargetKind::Entity(tree)))
    );
    let mut mcv = None;
    for _ in 0..80 {
        step(&mut sim, &rules);
        mcv = sim
            .entities()
            .values()
            .find(|e| sim.interner().resolve(e.type_ref()) == "AMCV")
            .map(|e| e.stable_id());
        if mcv.is_some() {
            break;
        }
    }
    let mcv = mcv.expect("the yard must pack up");
    let beside_tree = |sim: &Simulation| {
        let unit = sim.entities().get(mcv).unwrap();
        unit.position.rx().abs_diff(21) <= 1 && unit.position.ry().abs_diff(8) <= 1
    };
    for _ in 0..600 {
        if beside_tree(&sim) {
            break;
        }
        step(&mut sim, &rules);
    }
    let unit = sim.entities().get(mcv).unwrap();
    assert!(
        beside_tree(&sim),
        "the MCV must drive to the archived tree: {:?}",
        (unit.position.rx(), unit.position.ry())
    );
}

#[test]
fn a_ground_click_during_build_up_repacks_and_a_second_redirects_the_mcv() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    rules.set_buildup_control_for_test("GACNST", [0, 29, 1]);
    let (mut sim, owner) = yard_arena(&rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .short_game = false;
    sim.set_input_delay_ticks(0);
    sim.spawn_object("GAPOWR", "Russians", 3, 3, 0, &rules)
        .unwrap();
    let mcv = sim
        .spawn_object("AMCV", "Americans", 12, 12, 96, &rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::DeployMcv { entity_id: mcv },
        Some(&rules)
    ));
    let mut yard = None;
    for _ in 0..120 {
        step(&mut sim, &rules);
        yard = sim
            .entities()
            .values()
            .find(|e| sim.interner().resolve(e.type_ref()) == "GACNST")
            .map(|e| e.stable_id());
        if yard.is_some() {
            break;
        }
    }
    let yard = yard.expect("the MCV deploys");
    assert!(sim.entities().get(yard).unwrap().building_up());
    let click = |sim: &mut Simulation, cell| {
        let (orders, _) = building_cell_orders(sim, &rules, &[yard], owner, cell, false, false);
        assert!(
            matches!(
                orders.as_slice(),
                [Command::SetRally { .. }, Command::SellBuilding { .. }]
            ),
            "{cell:?}: {orders:?}"
        );
        let goal = match orders[0] {
            Command::SetRally { rx, ry, .. } => (rx, ry),
            _ => unreachable!(),
        };
        for payload in orders {
            crate::app::input::commands::schedule_command_in_sim(sim, "Americans", payload)
                .unwrap();
        }
        goal
    };
    click(&mut sim, (20, 14));
    step(&mut sim, &rules);
    step(&mut sim, &rules);
    assert!(sim.entities().get(yard).unwrap().building_down());
    let goal = click(&mut sim, (14, 20));
    let mut converted = None;
    for _ in 0..80 {
        step(&mut sim, &rules);
        converted = sim
            .entities()
            .values()
            .find(|e| e.stable_id() != mcv && sim.interner().resolve(e.type_ref()) == "AMCV")
            .map(|e| e.stable_id());
        if converted.is_some() {
            break;
        }
    }
    let converted = converted.expect("the yard repacks into its MCV");
    for _ in 0..600 {
        step(&mut sim, &rules);
        let unit = sim.entities().get(converted).unwrap();
        if (unit.position.rx(), unit.position.ry()) == goal {
            break;
        }
    }
    let unit = sim.entities().get(converted).unwrap();
    assert_eq!((unit.position.rx(), unit.position.ry()), goal);
}
