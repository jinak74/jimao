use super::*;
use crate::app::input::cursor::capability_cursor_for_hover;
use crate::app::types::CursorFeedbackKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x24);
    let player = sim.interner().get("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(player);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim
}

fn self_click(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    kind: HoverTargetKind,
    planning: bool,
) -> (CursorFeedbackKind, Option<Command>) {
    let hover = HoverTargetKindWithId {
        stable_id: id,
        kind,
    };
    let owner = sim.interner().get("Americans").unwrap();
    (
        capability_cursor_for_hover(
            sim,
            &[id],
            Some(id),
            &hover,
            Some(rules),
            None,
            OrderModifier::Normal,
            false,
            planning,
            &mut Default::default(),
        ),
        self_click_command(sim, rules, None, owner, &[id], Some(&hover), planning),
    )
}

#[test]
fn ares_deactivated_mcv_selects_itself_instead_of_deploying() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let mcv = sim
        .spawn_object("AMCV", "Americans", 12, 12, 0, rules)
        .expect("mcv");
    sim.entity_mut_for_test(mcv)
        .unwrap()
        .deactivated
        .set_for_test(true);
    assert_eq!(
        self_click(&sim, rules, mcv, HoverTargetKind::FriendlyUnit, false),
        (CursorFeedbackKind::Select, None)
    );
}

#[test]
fn an_mcv_offers_no_deploy_where_its_yard_cannot_stand() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let mcv = sim
        .spawn_object("AMCV", "Americans", 12, 12, 0, rules)
        .expect("mcv");
    assert_eq!(
        self_click(&sim, rules, mcv, HoverTargetKind::FriendlyUnit, false),
        (
            CursorFeedbackKind::Deploy,
            Some(Command::DeployMcv { entity_id: mcv })
        )
    );
    sim.spawn_object("HTNK", "Russians", 14, 14, 0, rules)
        .expect("tank on the foundation");
    assert_eq!(
        self_click(&sim, rules, mcv, HoverTargetKind::FriendlyUnit, false),
        (CursorFeedbackKind::NoDeploy, None)
    );
}

#[test]
fn planning_mode_refuses_unit_and_infantry_self_actions() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let mcv = sim
        .spawn_object("AMCV", "Americans", 12, 12, 0, rules)
        .expect("mcv");
    let gi = sim
        .spawn_object("E1", "Americans", 20, 12, 0, rules)
        .expect("gi");
    let tank = sim
        .spawn_object("MTNK", "Americans", 20, 20, 0, rules)
        .expect("tank");
    let barracks = sim
        .spawn_object("GAPILE", "Americans", 4, 20, 0, rules)
        .expect("barracks");
    for id in [mcv, gi, tank] {
        assert_ne!(
            self_click(&sim, rules, id, HoverTargetKind::FriendlyUnit, false).0,
            CursorFeedbackKind::NoDeploy
        );
        assert_eq!(
            self_click(&sim, rules, id, HoverTargetKind::FriendlyUnit, true),
            (CursorFeedbackKind::NoDeploy, None),
            "{id}"
        );
    }
    assert_eq!(
        self_click(
            &sim,
            rules,
            barracks,
            HoverTargetKind::FriendlyStructure,
            true
        ),
        self_click(
            &sim,
            rules,
            barracks,
            HoverTargetKind::FriendlyStructure,
            false
        )
    );
}

#[test]
fn a_bunkered_unit_offers_deploy_over_itself() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let fv = rules.object("FV").expect("[FV]");
    assert!(
        fv.bunkerable && fv.passengers > 0,
        "the IFV is a bunkerable transport"
    );
    let mut sim = arena(rules);
    let bunker = sim
        .spawn_object("NATBNK", "Americans", 6, 6, 0, rules)
        .expect("bunker");
    let tank = sim
        .spawn_object("MTNK", "Americans", 20, 20, 0, rules)
        .expect("tank");
    let ifv = sim
        .spawn_object("FV", "Americans", 24, 20, 0, rules)
        .expect("ifv");
    assert_eq!(
        self_click(&sim, rules, tank, HoverTargetKind::FriendlyUnit, false).1,
        None
    );
    assert_eq!(
        self_click(&sim, rules, ifv, HoverTargetKind::FriendlyUnit, false),
        (CursorFeedbackKind::NoDeploy, None)
    );
    for id in [tank, ifv] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .bunker
            .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(
                bunker,
            ));
        assert_eq!(
            self_click(&sim, rules, id, HoverTargetKind::FriendlyUnit, false),
            (
                CursorFeedbackKind::Deploy,
                Some(Command::DeployMcv { entity_id: id })
            ),
            "{id}"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_no_manual_unload_transport_has_no_self_action() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let patch = crate::rules::ini_parser::IniFile::from_str("[FV]\nNoManualUnload=yes\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "Hills.mmx",
        &patch,
    ) else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let bunker = sim
        .spawn_object("NATBNK", "Americans", 6, 6, 0, rules)
        .expect("bunker");
    let tank = sim
        .spawn_object("MTNK", "Americans", 20, 20, 0, rules)
        .expect("tank");
    let ifv = sim
        .spawn_object("FV", "Americans", 24, 20, 0, rules)
        .expect("ifv");
    let tank_click = self_click(&sim, rules, tank, HoverTargetKind::FriendlyUnit, false);
    assert_eq!(tank_click.1, None);
    assert_eq!(
        self_click(&sim, rules, ifv, HoverTargetKind::FriendlyUnit, false),
        tank_click
    );
    sim.entity_mut_for_test(ifv)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(
            bunker,
        ));
    assert_eq!(
        self_click(&sim, rules, ifv, HoverTargetKind::FriendlyUnit, false),
        (
            CursorFeedbackKind::Deploy,
            Some(Command::DeployMcv { entity_id: ifv })
        )
    );
}

#[test]
fn a_gap_generator_offers_its_supercharge_only_above_the_extra_drain() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let gap = sim
        .spawn_object("GAGAP", "Americans", 16, 26, 0, rules)
        .expect("gap generator");
    for x in [1, 6, 11, 16, 21] {
        sim.spawn_object("NANRCT", "Americans", x, 2, 0, rules)
            .expect("reactor");
    }
    let settle = |sim: &mut Simulation| {
        for _ in 0..4 {
            sim.advance_tick(&[], Some(rules), None, None, 33);
        }
    };
    settle(&mut sim);
    assert_eq!(
        self_click(&sim, rules, gap, HoverTargetKind::FriendlyStructure, false),
        (
            CursorFeedbackKind::Deploy,
            Some(Command::UnloadPassengers { transport_id: gap })
        )
    );

    let owner = sim.interner().get("Americans").unwrap();
    sim.power_states_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_total_output_for_test(9100);
    let (cursor, command) = self_click(&sim, rules, gap, HoverTargetKind::FriendlyStructure, false);
    assert_ne!(cursor, CursorFeedbackKind::Deploy);
    assert_eq!(command, None, "a 9000 surplus is not above the extra drain");
}
