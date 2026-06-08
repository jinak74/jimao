use super::*;
use crate::rules::house_colors::{HouseColorIndex, house_text_rgb};
use crate::sim::house_state::{HouseState, MatchStatistics};
use crate::skirmish_modes::MpModeClass;

#[test]
fn alliance_order_admission_uses_the_admitted_policy_in_skirmish() {
    let Fixture {
        mut sim, mut rules, ..
    } = fixture();
    rules.general.allies_allowed = true;
    rules.general.ally_change_allowed = true;
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .ally_change_allowed = true;

    let mode = SessionMode::Skirmish;
    let stock = mode.stock_rule_policy(Some(MpModeClass::Battle));
    sim.install_session_admission(
        mode,
        Some(MpModeClass::Battle),
        stock.with_uses_campaign_diplomacy(true),
    );
    assert!(alliance_change_allowed(sim.session(), &rules));
    sim.install_session_admission(
        mode,
        Some(MpModeClass::Battle),
        stock.with_allows_manual_alliances(false),
    );
    assert!(!alliance_change_allowed(sim.session(), &rules));
}

#[test]
fn entry_follows_the_native_gadget_and_tab_rules_per_mode() {
    use DiplomacyRequest::{Hotkey, SidebarButton};
    use RequestedState::{Diplomacy, MissionBriefing, Nothing};
    let campaign = SessionMode::from_game_mode(0);
    let offline = SessionMode::from_game_mode(5);
    let coop = Some(MpModeClass::Cooperative);
    let battle = Some(MpModeClass::Battle);
    for (request, mode, class, expected) in [
        (SidebarButton, campaign, None, MissionBriefing),
        (Hotkey, campaign, None, Nothing),
        (SidebarButton, offline, battle, Diplomacy),
        (Hotkey, offline, battle, Diplomacy),
        (SidebarButton, SessionMode::Other, None, Diplomacy),
        (Hotkey, SessionMode::Other, None, Diplomacy),
        (SidebarButton, SessionMode::Lan, battle, Diplomacy),
        (SidebarButton, SessionMode::Lan, coop, MissionBriefing),
        (SidebarButton, SessionMode::Jol, coop, MissionBriefing),

        (Hotkey, SessionMode::Lan, coop, Diplomacy),
        (SidebarButton, offline, coop, Diplomacy),
    ] {
        assert_eq!(
            requested_state(
                request,
                mode.execution_topology(),
                mode.stock_rule_policy(class)
            ),
            expected,
            "{request:?} in {mode:?} with {class:?}"
        );
    }

    let lan = SessionMode::Lan;
    let briefing = lan
        .stock_rule_policy(battle)
        .with_network_diplomacy_briefing(true);
    assert_eq!(
        requested_state(SidebarButton, lan.execution_topology(), briefing),
        MissionBriefing
    );
    assert_eq!(
        requested_state(Hotkey, lan.execution_topology(), briefing),
        Diplomacy
    );

    let rules = offline
        .stock_rule_policy(battle)
        .with_uses_campaign_diplomacy(true);
    assert_eq!(
        requested_state(SidebarButton, offline.execution_topology(), rules),
        MissionBriefing
    );
    assert_eq!(
        requested_state(Hotkey, offline.execution_topology(), rules),
        Nothing
    );
}

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    schemes: Vec<crate::rules::color_scheme::ColorSchemeEntry>,
    colors: crate::map::houses::HouseColorMap,
    player: InternedId,
    first_ai: InternedId,
    second_ai: InternedId,
}

fn fixture() -> Fixture {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=Neutral\n\
         [Americans]\nMultiplay=yes\n[Alliance]\nMultiplay=yes\n\
         [Russians]\nMultiplay=yes\n[Neutral]\nMultiplayPassive=yes\n",
    ))
    .unwrap();
    let schemes = crate::rules::color_scheme::parse_color_schemes(
        &crate::rules::ini_parser::IniFile::from_str(
            "[Colors]\nDarkRed=0,230,255\nDarkBlue=153,214,212\nGrey=0,0,131\nLightGrey=0,0,200\n",
        ),
    );
    let mut sim = Simulation::with_seed(1);
    let mut house = |name: &str, country: &str, human: bool| {
        let name = sim.intern(name);
        let country = sim.intern(country);
        let mut state = HouseState::new(name, 0, Some(country), human, 0, 10);

        state.set_ui_name_for_test(if human {
            crate::sim::house_state::HouseUiName::handle("[New Player]")
        } else {
            crate::sim::house_state::HouseUiName::Computer
        });
        sim.houses_mut_for_test().register(state);
        name
    };
    let first_ai = house("Computer1", "Americans", false);
    let second_ai = house("Computer2", "Alliance", false);
    let player = house("Player", "Russians", true);
    house("Neutral", "Neutral", false);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    let colors = [("Computer1", 0), ("Computer2", 0), ("Player", 1)]
        .into_iter()
        .map(|(name, index)| (name.to_string(), HouseColorIndex(index)))
        .collect();
    Fixture {
        sim,
        rules,
        schemes,
        colors,
        player,
        first_ai,
        second_ai,
    }
}

const SKIRMISH: DiplomacyRules<'static> = DiplomacyRules {
    allies_allowed: true,
    quick_coop: false,
    local_inactive: false,
    listeners: &[true; 8],
};

fn rows(fixture: &Fixture, switches: DiplomacyRules) -> ResolvedRows {
    resolve_rows(
        &fixture.sim,
        &fixture.rules,
        switches,
        &HouseUiSources {
            csf: None,
            computer: "Computer",
            schemes: &fixture.schemes,
            colors: &fixture.colors,
        },
        |_| None,
    )
}

#[test]
fn a_connection_watcher_adds_no_row_and_a_native_observer_keeps_light_grey() {
    let mut scene = fixture();
    scene.sim.install_session_mode(SessionMode::Jol);
    let before = rows(&scene, SKIRMISH).rows;
    scene.sim.install_watcher();
    assert!(scene.sim.session().observer_houses().is_empty());
    assert_eq!(rows(&scene, SKIRMISH).rows, before);
    assert_eq!(
        crate::sim::crates::human_player_count(scene.sim.houses()),
        1
    );
    assert_eq!(scene.sim.houses().len(), 4);

    let mut classic = fixture();
    classic.sim.install_session_mode(SessionMode::Jol);
    let country = classic.sim.intern("Russians");
    let observer = classic.sim.intern("ClassicObserver");
    let mut house = HouseState::new(observer, 0, Some(country), true, 0, 10);
    house.set_ui_name_for_test(crate::sim::house_state::HouseUiName::handle(
        "Classic Observer",
    ));
    classic.sim.houses_mut_for_test().register(house);
    classic
        .sim
        .session_mut_for_test()
        .install_observer_houses_for_test(vec![observer]);
    let light_grey = HouseUiSources {
        csf: None,
        computer: "Computer",
        schemes: &classic.schemes,
        colors: &classic.colors,
    }
    .named_scheme_rgb("LightGrey")
    .unwrap();
    let rows = rows(&classic, SKIRMISH).rows;
    assert_eq!(rows.len(), 8);
    let visible = rows[4].as_ref().unwrap();
    assert_eq!(visible.name, "Classic Observer");
    assert_eq!(visible.rgb, light_grey);
}

fn ally(sim: &mut Simulation, asker: &str, other: &str) {
    sim.house_alliances_mut_for_test()
        .entry(asker.to_ascii_uppercase())
        .or_default()
        .insert(other.to_ascii_uppercase());
}

#[test]
fn rows_swap_the_local_player_into_row_zero_and_skip_non_multiplay_houses() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let fixture = fixture();
        let resolved = rows(&fixture, SKIRMISH);
        let names: Vec<Option<&str>> = resolved
            .rows
            .iter()
            .map(|row| row.as_ref().map(|row| row.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                Some("[New Player]"),
                Some("Computer"),
                Some("Computer"),
                None,
                None,
                None,
                None,
                None
            ]
        );

        let local = if ares_way { "rusi.pcx" } else { "frai.pcx" };
        let insignia: Vec<_> = resolved.rows[..3]
            .iter()
            .map(|row| row.as_ref().unwrap().insignia.as_deref())
            .collect();
        assert_eq!(insignia, [Some(local), Some("japi.pcx"), Some("usai.pcx")]);
        assert!(resolved.rows[0].as_ref().unwrap().allies.is_none());
        let mut large = self::fixture();
        for index in 4..32 {
            let name = format!("Player{index}");
            let id = large.sim.intern(&name);
            let country = large
                .sim
                .intern(if index == 4 { "Neutral" } else { "Americans" });
            let mut state = HouseState::new(id, 0, Some(country), index != 4, 0, 10);
            state.set_ui_name_for_test(crate::sim::house_state::HouseUiName::handle(&name));
            large.sim.houses_mut_for_test().register(state);
            if index == 31 {
                large
                    .sim
                    .session_mut_for_test()
                    .set_current_house_for_test(Some(id));
            }
        }
        let resolved = rows(&large, SKIRMISH);
        assert_eq!(resolved.rows.len(), 32);
        assert_eq!(resolved.rows[0].as_ref().unwrap().name, "Player31");
        assert!(
            resolved.rows[31].is_some(),
            "House0 remains reachable when local House is31"
        );
        assert_eq!(resolved.rows.iter().flatten().count(), 30);

        let mut ordinary = self::fixture();
        ordinary.sim = Simulation::with_seed(1);
        for index in 0..10 {
            let id = ordinary.sim.intern(&format!("House{index}"));
            let country = ordinary
                .sim
                .intern(if index < 8 { "Americans" } else { "Neutral" });
            ordinary.sim.houses_mut_for_test().register(HouseState::new(
                id,
                0,
                Some(country),
                index < 8,
                0,
                10,
            ));
            if index == 7 {
                ordinary
                    .sim
                    .session_mut_for_test()
                    .set_current_house_for_test(Some(id));
            }
        }
        let resolved = rows(&ordinary, SKIRMISH);
        assert_eq!(resolved.rows.len(), 8);
        assert!(resolved.rows.iter().all(Option::is_some));
    }
}

#[test]
fn rows_colour_by_scheme_grey_when_defeated_and_count_kills() {
    let mut fixture = fixture();
    let second_ai = fixture.second_ai;
    fixture
        .sim
        .houses_mut_for_test()
        .get_mut(&second_ai)
        .unwrap()
        .set_is_defeated_for_test(true);
    fixture
        .sim
        .houses_mut_for_test()
        .get_mut(&fixture.player)
        .unwrap()
        .set_stats_for_test(MatchStatistics::from_totals_for_test(3, 2, 0, 0, 0));
    let resolved = rows(&fixture, SKIRMISH);
    let scheme = |name| {
        let entry =
            crate::rules::color_scheme::scheme_entry_by_name(&fixture.schemes, name).unwrap();
        house_text_rgb(&fixture.schemes, HouseColorIndex(entry as u8))
    };
    let row = |index: usize| resolved.rows[index].as_ref().unwrap();
    assert_eq!(row(0).rgb, scheme("DarkBlue"));
    assert_eq!(row(0).kills, Some(5));
    assert_eq!(row(1).rgb, scheme("Grey"));
    assert_eq!(row(2).rgb, scheme("DarkRed"));

    assert!(row(1).allies.is_none());
    assert!(resolved.allies_header);
}

#[test]
fn allies_boxes_read_both_alliance_directions_and_disable_computer_rows() {
    let mut fixture = fixture();
    ally(&mut fixture.sim, "Player", "Computer1");
    ally(&mut fixture.sim, "Computer2", "Player");
    let resolved = rows(&fixture, SKIRMISH);
    let allies = |index: usize| resolved.rows[index].as_ref().unwrap().allies.unwrap();
    assert_eq!(
        allies(1),
        DiplomacyAlliesBox {
            checked: false,
            partner: true,
            enabled: false
        }
    );
    assert_eq!(
        allies(2),
        DiplomacyAlliesBox {
            checked: true,
            partner: false,
            enabled: false
        }
    );
    assert!(resolved.rows.iter().flatten().all(|row| row.chat.is_none()));
    assert!(!resolved.chat_header);
}

#[test]
fn allies_column_follows_allies_allowed() {
    let fixture = fixture();
    for switches in [
        DiplomacyRules {
            allies_allowed: false,
            ..SKIRMISH
        },
        DiplomacyRules {
            quick_coop: true,
            ..SKIRMISH
        },
    ] {
        let resolved = rows(&fixture, switches);
        assert!(!resolved.allies_header);
        assert!(
            resolved
                .rows
                .iter()
                .flatten()
                .all(|row| row.allies.is_none())
        );
    }
}

#[test]
fn human_rows_enable_allies_until_the_local_player_is_inactive() {
    let mut fixture = fixture();
    let first_ai = fixture.first_ai;
    let mut human = fixture.sim.houses().get(&first_ai).unwrap().clone();
    human.set_is_human_for_test(true);
    fixture.sim.houses_mut_for_test().replace_for_test(human);
    let resolved = rows(&fixture, SKIRMISH);
    let row = resolved.rows[2].as_ref().unwrap();
    assert!(row.allies.unwrap().enabled);
    assert_eq!(
        row.chat,
        Some(DiplomacyChatBox {
            checked: true,
            enabled: true
        })
    );
    assert!(resolved.chat_header);
    let inactive = rows(
        &fixture,
        DiplomacyRules {
            local_inactive: true,
            ..SKIRMISH
        },
    );
    let row = inactive.rows[2].as_ref().unwrap();
    assert!(!row.allies.unwrap().enabled);
    assert!(!row.chat.unwrap().enabled);

    let index = fixture.sim.houses().index_of(first_ai).unwrap();
    let mut listeners = [true; 8];
    listeners[index] = false;
    let muted = DiplomacyRules {
        listeners: &listeners,
        ..SKIRMISH
    };
    assert!(
        !rows(&fixture, muted).rows[2]
            .as_ref()
            .unwrap()
            .chat
            .unwrap()
            .checked
    );
    let muted_inactive = DiplomacyRules {
        local_inactive: true,
        ..muted
    };
    assert!(
        rows(&fixture, muted_inactive).rows[2]
            .as_ref()
            .unwrap()
            .chat
            .unwrap()
            .checked
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_allies_allowed_layers_by_mode_and_rows_take_the_playable_countries() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let Some((root, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let layered = |mode: Option<&str>| {
        let mut layers = RulesLayerStack::new(root.clone());
        if let Some(mode) = mode {
            layers.push(
                RulesLayerKind::GameMode,
                crate::rules::retail_ini_fixture::retail_ini(mode).expect(mode),
            );
        }
        RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap()
    };
    assert!(!layered(None).general.allies_allowed);
    assert!(layered(Some("mpbattlemd.ini")).general.allies_allowed);
    assert!(!layered(Some("mpfreeforallmd.ini")).general.allies_allowed);

    assert!(layered(None).general.ally_change_allowed);
    assert!(layered(Some("mpbattlemd.ini")).general.ally_change_allowed);
    let team = layered(Some("mpteammd.ini"));
    assert!(team.general.allies_allowed && !team.general.ally_change_allowed);
    let rules = layered(Some("mpbattlemd.ini"));
    for country in [
        "Americans",
        "Alliance",
        "French",
        "Germans",
        "British",
        "Africans",
        "Arabs",
        "Confederation",
        "Russians",
        "YuriCountry",
    ] {
        assert!(rules.country_multiplay(country), "{country}");
    }
    for country in ["Neutral", "Special"] {
        assert!(!rules.country_multiplay(country), "{country}");
    }

    assert_eq!(
        rules.country_index("Americans").map(|index| index.0),
        Some(0)
    );
    assert_eq!(
        rules.country_index("YuriCountry").map(|index| index.0),
        Some(9)
    );
}

#[test]
fn state_machine_refuses_modals_once_the_local_house_is_flagged() {
    let mut fixture = fixture();
    let player = fixture.player;
    let house = |fixture: &Fixture| fixture.sim.houses().get(&player).cloned();
    let live = house(&fixture);
    assert_eq!(
        App::state_machine_admission(true, true, live.as_ref()),
        Some(true)
    );

    assert_eq!(
        App::state_machine_admission(true, false, live.as_ref()),
        None
    );
    let mut defeated = live.clone().unwrap();
    defeated.set_is_defeated_for_test(true);
    assert_eq!(
        App::state_machine_admission(true, false, Some(&defeated)),
        Some(true)
    );
    assert!(fixture.sim.flag_house_to_die(player));
    let flagged = house(&fixture);
    assert_eq!(
        App::state_machine_admission(true, true, flagged.as_ref()),
        None
    );
    assert_eq!(
        App::state_machine_admission(false, false, flagged.as_ref()),
        Some(false)
    );
}
