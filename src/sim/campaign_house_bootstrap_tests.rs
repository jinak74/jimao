use serde_json::Value;

use super::{
    AuthoredCampaignStart, FreshScenarioPrefix, FreshScenarioPrefixError, ScenarioBootstrapRng,
    initialize_campaign_current_house, initialize_map_roster_houses,
};
use crate::map::campaign_manifest::{CampaignGrant, CampaignManifest, ManifestControlScope};
use crate::map::houses::{HouseRoster, is_allied_with, parse_house_roster};
use crate::map::map_file::MapFile;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::rng::SimRng;
use crate::sim::scenario_bootstrap::prefix_plan::AuthoredCampaignLaunch;
use crate::sim::scenario_session::{ScenarioDescriptor, ScenarioGameMode};
use crate::sim::world::Simulation;

fn cached_sections(sections: &Value) -> IniFile {
    let mut ini_sections = Vec::new();
    for (name, entries) in sections.as_object().unwrap() {
        let mut section = IniSection::new(name.clone());

        if name == "Houses" {
            let entries = entries.as_object().unwrap();
            for index in 0..entries.len() {
                let key = index.to_string();
                section.set(&key, entries[&key].as_str().unwrap());
            }
        } else {
            for (key, value) in entries.as_object().unwrap() {
                section.set(key, value.as_str().unwrap());
            }
        }
        ini_sections.push(section);
    }
    IniFile::from_sections_for_test(ini_sections)
}

fn i32_at(row: &Value, key: &str) -> i32 {
    row[key].as_i64().unwrap() as i32
}

fn le_bits(value: &Value) -> u64 {
    let hex = value.as_str().unwrap();
    let bytes: Vec<u8> = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    u64::from_le_bytes(bytes.try_into().unwrap())
}

fn assert_houses(
    sim: &Simulation,
    roster: &HouseRoster,
    rules: &crate::rules::ruleset::RuleSet,
    rows: &Value,
    id_offset: i32,
) {
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), sim.houses.order().len());
    for (index, expected) in rows.iter().enumerate() {
        let owner = sim.houses.order()[index];
        let actual = &sim.houses[&owner];
        assert_eq!(
            sim.interner.resolve(owner),
            expected["name"].as_str().unwrap()
        );
        assert_eq!(
            actual.native_unique_id(),
            Some(i32_at(expected, "id").wrapping_add(id_offset))
        );
        assert_eq!(actual.side_index() as i32, i32_at(expected, "side"));
        assert_eq!(
            actual.country().map(|id| sim.interner.resolve(id)),
            expected["country"].as_str()
        );
        assert_eq!(actual.is_human(), expected["human"].as_bool().unwrap());
        assert_eq!(
            actual.player_control(),
            expected["player_control"].as_bool().unwrap()
        );
        assert_eq!(actual.difficulty() as i32, i32_at(expected, "difficulty"));
        assert_eq!(actual.tech_level(), i32_at(expected, "tech_level"));
        assert_eq!(actual.current_iq(), i32_at(expected, "iq"));
        assert_eq!(actual.authored_iq(), i32_at(expected, "iq"));
        assert_eq!(
            actual.economy().scenario_credits(),
            i32_at(expected, "scenario_credits")
        );
        assert_eq!(actual.economy().credits(), i32_at(expected, "balance"));
        assert_eq!(actual.authored_edge(), i32_at(expected, "edge"));
        assert_eq!(
            actual.team_creation().ratio(),
            i32_at(expected, "ratio_ai_trigger_team")
        );
        assert_eq!(
            actual.scenario_team_ratios(),
            ["ratio_aircraft", "ratio_infantry", "ratio_units"].map(|key| i32_at(expected, key))
        );
        for (name, value) in [
            "firepower",
            "groundspeed",
            "airspeed",
            "armor",
            "rof",
            "cost",
            "build_time",
            "repair_delay",
            "build_delay",
        ]
        .into_iter()
        .zip(actual.scalar_difficulty_biases())
        {
            assert_eq!(
                value.bits(),
                le_bits(&expected["doubles"][name]),
                "House{index} {name}"
            );
        }
        let (timer, initial_delay) = actual.native_attack_timer().unwrap();
        assert_eq!(
            [timer.start_frame(), timer.duration(), initial_delay],
            ["start", "duration", "initial_delay"]
                .map(|key| i32_at(&expected["attack_timer"], key))
        );
        let timer = actual.team_creation().timer();
        assert_eq!(
            [timer.start_frame(), timer.duration()],
            ["start", "duration"].map(|key| i32_at(&expected["team_timer"], key))
        );

        assert_eq!(
            u32::from(roster.houses[index].color.0),
            expected["initial_color_index"].as_u64().unwrap() as u32 / 2,
            "House{index} {} inherited/authored Color",
            roster.houses[index].name
        );
        let mask = expected["alliance_mask"].as_u64().unwrap() as u32;
        for (target_index, target) in roster.houses.iter().enumerate() {
            if index != target_index {
                assert_eq!(
                    is_allied_with(
                        sim.house_alliances.as_map(),
                        &roster.houses[index].name,
                        &target.name
                    ),
                    mask & 1u32.wrapping_shl(target_index as u32) != 0,
                    "House{index} -> House{target_index}"
                );
            }
        }
        assert_eq!(
            sim.super_weapons[&owner].len(),
            rules.super_weapon_order.len()
        );
        let supers = expected["supers"].as_array().unwrap();
        assert_eq!(supers.len(), rules.super_weapon_order.len());
        for (name, expected) in rules.super_weapon_order.iter().zip(supers) {
            assert_eq!(name, expected["type_name"].as_str().unwrap());
            let actual = &sim.super_weapons[&owner][&sim.interner.get(name).unwrap()];
            assert_eq!(
                actual.native_unique_id(),
                Some(i32_at(expected, "id").wrapping_add(id_offset))
            );
            assert_eq!(
                actual.charge_start_tick(),
                i32_at(&expected["charge_timer"], "start")
            );
            assert_eq!(
                actual.charge_duration(),
                i32_at(&expected["charge_timer"], "duration")
            );
            assert_eq!(actual.is_active(), expected["granted"].as_bool().unwrap());
            assert_eq!(actual.is_ready(), expected["charged"].as_bool().unwrap());
            assert_eq!(
                actual.is_suspended(),
                expected["on_hold"].as_bool().unwrap()
            );
        }
    }
}

#[test]
fn fresh_campaign_constructs_registered_supers_without_supported_dispatch_bodies() {

    let root = IniFile::from_str(
        "[Colors]\nLightGold=25,255,255\nGold=43,239,255\n\
         [Countries]\n0=Americans\n[Americans]\nColor=Gold\n\
         [General]\nTeamDelays=1,1,1\n\
         [SuperWeaponTypes]\n0=KnownDispatch\n1=UnknownDispatch\n2=UnreadType\n\
         [KnownDispatch]\nType=PsychicReveal\n\
         [UnknownDispatch]\nType=FutureExtension\n",
    );
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let map = MapFile::from_bytes(
        b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
          [Basic]\nPlayer=KnownHouse\n\
          [Houses]\n0=KnownHouse\n1=OtherHouse\n\
          [KnownHouse]\nCountry=Americans\n\
          [OtherHouse]\nCountry=Americans\n",
    )
    .unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    assert_eq!(
        rules.super_weapon_order,
        ["KnownDispatch", "UnknownDispatch", "UnreadType"]
    );
    assert!(rules.super_weapon("KnownDispatch").is_some());
    for name in ["UnknownDispatch", "UnreadType"] {
        assert_eq!(
            rules.super_weapon(name).unwrap().kind,
            crate::rules::superweapon_type::SuperWeaponKind::NoEffect
        );
    }
    let roster = parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let (sim, projection) = ScenarioBootstrapRng::new(31)
        .into_fresh_staged_simulation(
            &ScenarioDescriptor {
                seed: 31,
                ..Default::default()
            },
            FreshScenarioPrefix::Campaign {
                network: None,
                native_rules_receipt: receipt,
                rules: &rules,
                map_data: &map,
                house_roster: &roster,
                difficulty: 1,
                mission_counter: 1,
                game_options: None,
                campaign_index: 0,
                restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
            },
        )
        .expect("registered Super instances do not require a supported launch body");
    assert!(projection.is_none());
    assert_eq!(sim.houses.order().len(), 2);
    for &owner in sim.houses.order() {
        let house_id = sim.houses[&owner].native_unique_id().unwrap();
        let supers = &sim.super_weapons[&owner];
        assert_eq!(supers.len(), 3);
        for (index, name) in rules.super_weapon_order.iter().enumerate() {
            let instance = &supers[&sim.interner.get(name).unwrap()];
            assert_eq!(
                instance.native_unique_id(),
                Some(house_id + index as i32 + 1)
            );
            assert!(!instance.is_active() && !instance.is_ready() && !instance.is_suspended());
        }
    }
}

#[test]
fn fresh_campaign_rejects_an_absent_stock_roster_instead_of_fabricating_offline_houses() {
    let ini =
        IniFile::from_str("[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n");
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        ini,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let map =
        MapFile::from_bytes(b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n").unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    let roster = HouseRoster::default();
    let result = ScenarioBootstrapRng::new(31).into_fresh_staged_simulation(
        &ScenarioDescriptor::default(),
        FreshScenarioPrefix::Campaign {
            network: None,
            native_rules_receipt: receipt,
            rules: &rules,
            map_data: &map,
            house_roster: &roster,
            difficulty: 1,
            mission_counter: 1,
            game_options: None,
            campaign_index: 0,
            restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
        },
    );
    assert!(matches!(
        result,
        Err(FreshScenarioPrefixError::MissingCampaignHouseRoster)
    ));
}

#[test]
fn fresh_campaign_rejects_unknown_country_factory_before_house_construction() {
    let root = IniFile::from_str(
        "[Colors]\nLightGold=25,255,255\nGold=43,239,255\n\
         [Countries]\n0=Americans\n[Americans]\nColor=Gold\n\
         [General]\nTeamDelays=1,1,1\n",
    );
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let map = MapFile::from_bytes(
        b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
          [Houses]\n0=KnownHouse\n1=UnknownHouse\n\
          [KnownHouse]\nCountry=Americans\n\
          [UnknownHouse]\nCountry=UnregisteredCountry\n",
    )
    .unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    let roster = parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let result = ScenarioBootstrapRng::new(31).into_fresh_staged_simulation(
        &ScenarioDescriptor::default(),
        FreshScenarioPrefix::Campaign {
            network: None,
            native_rules_receipt: receipt,
            rules: &rules,
            map_data: &map,
            house_roster: &roster,
            difficulty: 1,
            mission_counter: 1,
            game_options: None,
            campaign_index: 0,
            restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
        },
    );
    assert!(matches!(
        result,
        Err(FreshScenarioPrefixError::UnsupportedCampaignCountryConstructor { house, country })
            if house == "UnknownHouse" && country == "UnregisteredCountry"
    ));
}

fn authored_start(difficulty: i32) -> AuthoredCampaignStart {
    let manifest = CampaignManifest::read(
        "campaign.ini",
        b"[Stage Start]\nMap=first.map\n[Roles Start]\nLead=One\nSupport=Two\n\
          [Grants Start]\nSupport.Computer=UnitsOnly\n"
            .as_slice(),
    )
    .unwrap();
    AuthoredCampaignStart::from_stage(&manifest.stages[0], 0, difficulty, Default::default())
        .unwrap()
}

fn construct_authored_campaign(
    start: &AuthoredCampaignStart,
    local_source: Option<i8>,
) -> Simulation {
    let root = IniFile::from_str(
        "[Colors]\nLightGold=25,255,255\nGold=43,239,255\n\
         [Countries]\n0=Americans\n[Americans]\nColor=Gold\n\
         [General]\nTeamDelays=1,1,1\nCampaignMoneyDeltaEasy=250\nCampaignMoneyDeltaHard=-150\n",
    );
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let map = MapFile::from_bytes(
        b"[Map]\nSize=0,0,4,4\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
          [Basic]\nPlayer=One\n[Houses]\n0=One\n1=Two\n2=Computer\n\
          [One]\nCountry=Americans\nCredits=10\nPlayerControl=Yes\n\
          [Two]\nCountry=Americans\nCredits=10\n\
          [Computer]\nCountry=Americans\nCredits=10\nPlayerControl=Yes\n",
    )
    .unwrap();
    let (rules, _, _, receipt) = process
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &map.ini)
        .unwrap()
        .into_parts();
    let roster = parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    ScenarioBootstrapRng::new(31)
        .into_fresh_staged_simulation(
            &ScenarioDescriptor::default(),
            FreshScenarioPrefix::Campaign {
                native_rules_receipt: receipt,
                rules: &rules,
                map_data: &map,
                house_roster: &roster,
                difficulty: 1,
                mission_counter: 1,
                game_options: None,
                campaign_index: 0,
                restart_carry_over: crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                network: Some(AuthoredCampaignLaunch {
                    start,
                    mode: ScenarioGameMode::Jol,
                    local_source,
                }),
            },
        )
        .unwrap()
        .0
}

#[test]
fn authored_roles_receive_player_difficulty_and_credits_on_easy_and_hard() {
    for (difficulty, balance) in [(0, 1250), (2, 850)] {
        let sim = construct_authored_campaign(&authored_start(difficulty), Some(0));
        let second = &sim.houses[&sim.interner.get("Two").unwrap()];
        assert!(second.is_human() && !second.player_control());
        assert_eq!(
            (second.difficulty(), second.economy().credits()),
            (HouseDifficulty::from_native(difficulty).unwrap(), balance),
        );
        let opponent = &sim.houses[&sim.interner.get("Computer").unwrap()];
        assert!(!opponent.is_human() && opponent.player_control());
        assert_eq!(
            opponent.difficulty(),
            HouseDifficulty::from_native(2 - difficulty).unwrap()
        );
        assert_eq!(opponent.economy().credits(), 1000);
    }
}

#[test]
fn authored_campaign_local_source_changes_only_the_view() {
    let start = authored_start(1);
    let first = construct_authored_campaign(&start, Some(0));
    let second = construct_authored_campaign(&start, Some(1));
    assert_eq!(second.session.game_mode(), ScenarioGameMode::Jol);
    assert_eq!(second.session.local_shared_house_source(), Some(1));
    assert_eq!(second.session.current_house(), second.interner.get("Two"));
    let target = second.interner.get("Computer").unwrap();
    assert_eq!(
        second.control_scope_for_source(1, target),
        crate::sim::control_authority::ControlScope::UnitsOnly
    );
    assert_eq!(first.state_hash(), second.state_hash());
    let watcher = construct_authored_campaign(&start, None);
    assert!(watcher.session.watcher());
    assert_eq!(watcher.session.local_shared_house_source(), None);
    assert_eq!(watcher.houses.len(), first.houses.len());
    assert_eq!(watcher.state_hash(), first.state_hash());
}

#[test]
fn authored_start_rejects_unknown_and_conflicting_grants_before_construction() {
    let start = authored_start(0);
    assert!(start.validate().is_ok());
    let mut unknown = start.clone();
    unknown.grants[0].role = "Watcher".into();
    assert!(
        unknown
            .validate()
            .unwrap_err()
            .to_string()
            .contains("unknown campaign role")
    );
    let mut conflicting = start;
    conflicting.grants.push(CampaignGrant {
        role: "support".into(),
        house: "computer".into(),
        scope: ManifestControlScope::FullControl,
    });
    assert!(
        conflicting
            .validate()
            .unwrap_err()
            .to_string()
            .contains("repeats its grant")
    );
}
