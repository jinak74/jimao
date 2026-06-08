use super::tests::{event_ingress_fixture, install_event_ingress_map, spawn_event_ingress_unit};
use super::*;
use crate::map::map_file::MapFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::events::has_occurred;
use crate::sim::trigger_runtime::events::register_live_trigger_event;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
use crate::sim::trigger_runtime::lifecycle::validate_restored_trigger_runtime;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::intern_rule_type_ids;
use crate::util::save_codec;
use serde_json::{Value, json};

#[test]
fn a_wave_hit_can_ally_the_next_receiver_before_it_writes_the_shared_damage() {
    use crate::sim::combat::TargetKind;
    use crate::sim::projectile::ProjectileCoord;
    use crate::sim::wave::{Wave, WaveRecordedCell};

    let _stock = crate::rules::ares_switch::read_ares_way(false);
    let (mut sim, rules, _, houses) = super::tests::event_ingress_fixture_with_rules(
        "[SONIC]\nDamage=1\nIsSonic=yes\nAmbientDamage=20\nWarhead=SA\n\
         [SA]\nAffectsAllies=no\n[InfantryTypes]\n2=E1\n3=E2\n\
         [E1]\nStrength=100\nArmor=none\nSpeed=0\nSpeedType=Foot\nFearless=yes\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [E2]\nStrength=100\nArmor=none\nPrimary=SONIC\nSpeed=0\nSpeedType=Foot\nFearless=yes\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [ENGINEER]\nStrength=100\nArmor=none\nSpeed=0\nFearless=yes\n",
    );
    let map = install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nALLY=Country7,<none>,Ally on hit,0,1,1,1,0\n\
         [Tags]\nHIT=0,Ally on hit,ALLY\n[Events]\nALLY=1,6,0,0\n\
         [Actions]\nALLY=1,37,0,0,0,0,0,0,A\n[Infantry]\n\
         0=House2,ENGINEER,256,17,15,1,Sleep,0,None,0,-1,0,1,1\n\
         1=House1,E1,256,17,15,2,Sleep,0,None,0,-1,0,1,1\n\
         2=House1,E2,256,17,15,3,Sleep,0,HIT,0,-1,0,1,1\n",
    );
    assert_eq!(sim.spawn_from_map(&map.entities, Some(&rules)), 3);
    let firer = sim.spawn_object("E2", "House0", 15, 15, 0, &rules).unwrap();
    assert_eq!(rules.object("E2").unwrap().primary(), Some("SONIC"));
    assert!(
        !sim.house_alliances()
            .is_allied(sim.interner(), houses[0], houses[1])
    );

    let occupants: Vec<_> = sim
        .occupancy()
        .get(17, 15)
        .unwrap()
        .occupants
        .iter()
        .map(|slot| slot.entity_id)
        .collect();
    let types: Vec<_> = occupants
        .iter()
        .map(|&id| sim.resolve(sim.entities().get(id).unwrap().type_ref()))
        .collect();
    assert_eq!(types, ["E2", "E1", "ENGINEER"]);

    let mut wave = Wave::new_owned(
        0,
        firer,
        TargetKind::Cell(17, 15),
        ProjectileCoord::new(15 * 256, 15 * 256, 0),
        ProjectileCoord::new(17 * 256, 15 * 256, 0),
    );
    wave.set_active_geometry_for_test(false);
    wave.set_decaying_for_test(true);
    wave.replace_recorded_cells(vec![WaveRecordedCell::real(17, 15)]);
    let id = sim.substrate.allocate_stable_id();
    sim.admit_wave(id, wave);
    assert!(sim.object_ai_visit_one(id, Some(&rules), &mut Default::default()));

    assert!(
        sim.house_alliances()
            .is_allied(sim.interner(), houses[0], houses[1])
    );
    let health: Vec<_> = occupants
        .iter()
        .map(|&id| sim.entities().get(id).unwrap().health.current())
        .collect();
    assert_eq!(health, [80, 100, 99]);
}

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap().try_into().unwrap()
}

fn timer(value: &Value) -> CdTimer {

    assert_eq!(value[1], 0);
    CdTimer::from_raw(integer(&value[0]), integer(&value[2]))
}

fn install_rng_boundary(sim: &mut Simulation, states: &Value) {
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(states["scenario"].as_str().unwrap());
    *sim.main_rng = SimRng::from_native_state_hex_for_test(states["main"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(states["mapgen"].as_str().unwrap());
}

fn rng_states(sim: &Simulation) -> Value {
    json!({
        "scenario": sim.scenario_rng.native_state_hex(),
        "main": sim.main_rng.native_state_hex(),
        "mapgen": sim.mapgen_rng.native_state_hex(),
    })
}

#[test]
fn explosion_damage_tag_chain_respects_depth_and_recovers_on_a_small_stack() {

    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let (mut sim, rules, overlays, houses) = super::tests::event_ingress_fixture_with_rules(

                "Primary=ChainBlast\n\
             [ChainBlast]\nDamage=1\nROF=1\nRange=1\nProjectile=ChainInviso\nWarhead=ChainWH\n\
             [ChainInviso]\nInviso=yes\n\
             [ChainWH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            );
            assert_eq!(rules.weapon_by_array_index(0).unwrap().id, "ChainBlast");
            assert_eq!(rules.weapon_by_array_index(0).unwrap().warhead.as_deref(), Some("ChainWH"));
            let count = MAX_TRIGGER_SPRING_DEPTH + 1;
            let (mut triggers, mut tags, mut events, mut actions, mut waypoints) = (
                String::from("[Triggers]\n"),
                String::from("[Tags]\n"),
                String::from("[Events]\n"),
                String::from("[Actions]\n"),
                String::from("[Waypoints]\n"),
            );
            let mut targets = Vec::new();
            for index in 0..=count {
                let cell = (10 + 2 * (index % 6) as u16, 10 + 2 * (index / 6) as u16);
                targets.push(spawn_event_ingress_unit(&mut sim, &rules, houses[0], cell));
                triggers.push_str(&format!("TR{index:02}=Country0,<none>,Chain,0,1,1,1,0\n"));

                tags.push_str(&format!("TAG{index:02}=0,Chain,TR{index:02}\n"));
                events.push_str(&format!("TR{index:02}=1,41,0,0\n"));
                waypoints.push_str(&format!(
                    "{}={}\n",
                    26 + index,
                    u32::from(cell.1) * 1000 + u32::from(cell.0)
                ));
                if index + 1 < count {

                    let next = (index + 1) as u8;
                    let token = format!(
                        "{}{}",
                        char::from(b'A' + next / 26),
                        char::from(b'A' + next % 26)
                    );
                    actions.push_str(&format!("TR{index:02}=1,42,0,0,0,0,0,0,{token}\n"));
                } else {
                    let marker = if index == count { 10 } else { 9 };
                    actions.push_str(&format!("TR{index:02}=1,28,0,{marker},0,0,0,0,A\n"));
                }
            }
            let map = install_event_ingress_map(
                &mut sim,
                &rules,
                &format!("{triggers}{tags}{events}{actions}{waypoints}"),
            );
            sim.session.install_waypoints(&map.waypoints);
            for (index, &target) in targets.iter().enumerate() {
                attach_object_trigger_tag(&sim.session, &mut sim.scenario_rng, &mut sim.trigger_runtime, target, Some(&format!("TAG{index:02}")));
            }
            super::tests::event_ingress_damage(
                &mut sim,
                &rules,
                &overlays,
                targets[0],
                crate::sim::combat::RAD_NO_ATTACKER,
                1,
                &mut FrameEffects::default(),
            );
            assert_eq!(
                sim.trigger_runtime
                    .action_trace
                    .iter()
                    .filter(|row| row.0 == 42)
                    .count(),
                MAX_TRIGGER_SPRING_DEPTH,
            );
            assert_eq!(
                sim.entities()
                    .get(targets[count - 1])
                    .unwrap()
                    .health
                    .current(),
                99,
                "real damage reaches the refused Tag"
            );
            assert!(
                !global_variables(&sim.trigger_runtime)[9],
                "the next nested Spring is refused"
            );
            sim.trigger_runtime.action_trace.clear();
            super::tests::event_ingress_damage(
                &mut sim,
                &rules,
                &overlays,
                targets[count],
                crate::sim::combat::RAD_NO_ATTACKER,
                1,
                &mut FrameEffects::default(),
            );
            assert!(
                global_variables(&sim.trigger_runtime)[10],
                "the next production damage dispatch recovers"
            );
            assert_eq!(sim.trigger_runtime.action_trace, [(28, 10)]);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn retail_no_dock_crash_springs_41_before_record_kill() {
    use crate::sim::world::LifecycleTestEvent;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let object = rules.object("ORCA").unwrap();
    assert!(object.airport_bound && !object.dock.is_empty());
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 5);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let aircraft = sim
        .spawn_object("ORCA", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let owner = sim.entities().get(aircraft).unwrap().owner();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_country_for_test(Some(owner));

    set_object_height(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.building_upgrade_art_names,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        aircraft,
        object.flight_level(rules.general.flight_level),
        &rules,
        &mut FrameEffects::default(),
    );
    assert_eq!(
        sim.entities().get(aircraft).unwrap().health.current(),
        object.strength
    );
    install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nFIRST=Americans,DEATH,Crash,0,1,1,1,0\n\
         DEATH=Americans,<none>,Kill,0,1,1,1,0\n\
         [Tags]\nTAG=1,Crash,FIRST\n\
         [Events]\nFIRST=1,41,0,0\nDEATH=1,29,0,0\n\
         [Actions]\nFIRST=1,28,0,41,0,0,0,0,A\n\
         DEATH=1,28,0,29,0,0,0,0,A\n",
    );
    assert_eq!(
        resolve_trigger_house(&sim.interner, &sim.houses, Some("Americans"), &rules),
        Some(owner)
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        aircraft,
        Some("TAG"),
    );
    let tag = sim.trigger_runtime.attachments[&TagAttachment::Object(aircraft)];
    sim.trigger_runtime.dispatch_trace.clear();
    sim.clear_lifecycle_test_events_for_test();
    *sim.scenario_rng = SimRng::new(5);
    let (_, draws) = crate::sim::rng::trace_draws(|| {
        crate::sim::aircraft::enter_idle_mode_for(
            &mut sim,
            aircraft,
            &rules,
            &mut FrameEffects::default(),
        );
    });

    assert!(global_variables(&sim.trigger_runtime)[41]);
    assert!(!global_variables(&sim.trigger_runtime)[29]);
    assert_eq!(sim.trigger_runtime.dispatch_trace, [(tag, 41)]);
    assert!(!object_has_trigger_tag(&sim.trigger_runtime, aircraft));
    assert_eq!(sim.houses[&owner].stats().units_lost(), 1);
    assert_eq!(sim.lifecycle_test_events_for_test().iter().filter(|event| {
        matches!(event, LifecycleTestEvent::RecordKillBookkeeping { stable_id } if *stable_id == aircraft)
    }).count(), 1);
    let plane = sim.entities().get(aircraft).unwrap();
    assert_eq!(plane.health.current(), 0);
    assert!(plane.lifecycle.object_alive() && plane.crash.is_crashing());
    assert_eq!(
        draws.len(),
        3,
        "the seed5 spin boundary adds no Trigger RNG draws"
    );
}

#[test]
fn live_crash_with_attacker_keeps_both_41_visits() {
    let (mut sim, rules, _overlays, houses) = event_ingress_fixture();
    let victim = spawn_event_ingress_unit(&mut sim, &rules, houses[0], (15, 15));
    let attacker = spawn_event_ingress_unit(&mut sim, &rules, houses[1], (17, 15));
    set_object_height(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.building_upgrade_art_names,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        victim,
        512,
        &rules,
        &mut FrameEffects::default(),
    );
    install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nHIT=Country0,FIRST,Hit,0,1,1,1,0\n\
         FIRST=Country0,<none>,First,0,1,1,1,0\n\
         [Events]\nHIT=1,38,0,0\nFIRST=1,41,0,0\n\
         [Actions]\nHIT=1,28,0,38,0,0,0,0,A\nFIRST=1,28,0,41,0,0,0,0,A\n\
         [Tags]\nTAG=2,Crash,HIT\n",
    );
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        victim,
        Some("TAG"),
    );
    sim.trigger_runtime.dispatch_trace.clear();
    assert!(sim.foot_crash(victim, Some(attacker), &rules, &mut FrameEffects::default(),));

    assert_eq!(
        sim.trigger_runtime
            .dispatch_trace
            .iter()
            .take(3)
            .map(|row| row.1)
            .collect::<Vec<_>>(),
        [38, 41, 41],
    );

    assert!(
        global_variables(&sim.trigger_runtime)[38] && global_variables(&sim.trigger_runtime)[41]
    );
    assert!(object_has_trigger_tag(&sim.trigger_runtime, victim));
}

#[test]
fn crash_stops_when_a_real_tag_action_uninits_before_or_during_record_kill() {
    for kind in [41, 29] {
        let (mut sim, rules, _overlays, houses) = event_ingress_fixture();
        let victim = spawn_event_ingress_unit(&mut sim, &rules, houses[0], (15, 15));
        assert!(!rules.object("TAGUNIT").unwrap().crashable);

        set_object_height(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.building_upgrade_art_names,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &mut sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            sim.bridge_state.as_ref(),
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            victim,
            512,
            &rules,
            &mut FrameEffects::default(),
        );
        install_event_ingress_map(
            &mut sim,
            &rules,
            &format!(
                "[Triggers]\nKILL=Country0,<none>,Kill,0,1,1,1,0\n\
                 [Events]\nKILL=1,{kind},0,0\n\
                 [Actions]\nKILL=1,32,0,0,0,0,0,0,A\n[Tags]\nTAG=2,Kill,KILL\n",
            ),
        );
        attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            victim,
            Some("TAG"),
        );
        let (accepted, draws) = crate::sim::rng::trace_draws(|| {
            sim.foot_crash(victim, None, &rules, &mut FrameEffects::default())
        });
        assert!(
            accepted,
            "event{kind}: a callback removal still accepts Crash"
        );
        let entity = sim.entities().get(victim).unwrap();
        assert!(!entity.is_object_alive(), "event{kind}: real C4/UnInit");
        assert_eq!(entity.health.current(), 0);
        assert!(
            !entity.crash.is_crashing(),
            "event{kind}: no outer crash tail"
        );
        assert!(entity.rocking.is_none());
        if kind == 41 {
            assert_eq!(
                sim.houses[&houses[0]].stats().units_lost(),
                1,
                "the prefix callback's kill is not booked again by outer Crash"
            );
        }
        assert!(
            draws.is_empty(),
            "event{kind}: this minimal death adds no spin draws"
        );
    }
}

struct RetailDamageScene {
    sim: Simulation,
    rules: RuleSet,
    overlays: OverlayTypeRegistry,
    map: MapFile,
}

fn retail_damage_scene(route: &Value) -> Option<RetailDamageScene> {
    use crate::rules::{
        ini_parser::IniFile, process_owner::NativeScenarioRulesPrefix, sound_ini::EvaRegistry,
        team_ai_ini::TeamAiIniRegistry,
    };

    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let map_name = route["map"].as_str().unwrap();
    let raw = assets.get_ref(map_name).unwrap();
    assert_eq!(crate::util::sha256::sha256_hex(raw), route["map_sha256"]);
    let map = MapFile::from_bytes(raw).unwrap();
    let named_name = map_name.replace(".MAP", ".INI");
    let named = assets.resolve_ref(&named_name).map(|_| {
        crate::rules::retail_sources::select_ini(&assets, &named_name)
            .unwrap()
            .ini
    });
    let mut rules_owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let (mut rules, processed, art, _) = rules_owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &map.ini,
        )
        .unwrap()
        .into_parts();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let overlays = OverlayTypeRegistry::from_ini(&processed, Some(&art));
    let fixed_ai = crate::rules::retail_sources::select_ini(&assets, "AIMD.INI")
        .unwrap()
        .ini;
    let teams = TeamAiIniRegistry::from_sources(&fixed_ai, &map.ini, RulePolicy::stock_campaign());
    if let Some(team_id) = route["team_id"].as_str() {
        let team = teams
            .team_types
            .iter()
            .find(|team| team.id == team_id)
            .unwrap();
        for (key, value) in route["team"].as_object().unwrap() {
            assert_eq!(team.section().read_string(key, "", 512), *value);
        }
        for (section, id, expected) in [
            ("TaskForces", "task_force_id", "task_force"),
            ("ScriptTypes", "script_id", "script"),
        ] {
            let name = route[id].as_str().unwrap();
            assert!(
                map.ini
                    .section(section)
                    .unwrap()
                    .raw_entries()
                    .any(|(_, value)| value == name)
            );
            for (key, value) in route[expected].as_object().unwrap() {
                assert_eq!(
                    map.ini.section(name).unwrap().read_string(key, "", 512),
                    *value
                );
            }
        }
        let script = teams
            .scripts
            .iter()
            .find(|script| script.id == route["script_id"].as_str().unwrap())
            .unwrap();
        for (index, action) in script.actions.iter().enumerate() {
            assert_eq!(
                format!("{},{}", action.action_id, action.argument),
                route["script"][index.to_string()]
            );
        }
    }
    let mut records = String::new();
    for section in ["Triggers", "Events", "Actions", "Tags"] {
        records.push_str(&format!("[{section}]\n"));
        for (key, value) in map.ini.section(section).unwrap().raw_entries() {
            let expected = if section == "Tags" {
                route["tags"].get(key)
            } else {
                route["linked_triggers"].get(key).map(|record| {
                    &record[match section {
                        "Triggers" => "trigger",
                        "Events" => "raw_event",
                        "Actions" => "actions",
                        _ => unreachable!(),
                    }]
                })
            };
            if let Some(expected) = expected {
                assert_eq!(value, expected.as_str().unwrap());
                records.push_str(&format!("{key}={value}\n"));
            }
        }
    }
    for (key, value) in route["structures"].as_object().unwrap() {
        assert_eq!(
            map.ini
                .section("Structures")
                .unwrap()
                .read_string(key, "", 512),
            *value
        );
    }
    let excerpt = MapFile::from_bytes(
        format!(
            "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
             [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n{records}"
        )
        .as_bytes(),
    )
    .unwrap();
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let mut sim = Simulation::with_seed(31);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::scenario_bootstrap::initialize_map_roster_houses(
        &mut sim,
        &roster,
        &rules,
        Some(&map.ini),
    );
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &teams,
        &rules,
    );
    let eva =
        EvaRegistry::from_ini(&IniFile::from_bytes(assets.get_ref("EVAMD.INI").unwrap()).unwrap());
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &excerpt,
        &teams,
        Some(&eva),
        None,
        None,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );

    let terrain_rules = crate::rules::terrain_rules::TerrainRules::from_ini(&processed);
    let clear = terrain_rules.semantics_for_land_type(0).unwrap();
    let terrain = crate::map::resolved_terrain::test_grid(64, 64, |x, y| {
        let mut cell = crate::map::resolved_terrain::test_clear_cell(x, y);
        cell.speed_costs = clear.speed_costs;
        cell.base_speed_costs = clear.speed_costs;
        cell
    });
    let bounds =
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(32, 0, 0, 32, 32);
    let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain);
    *sim.zone_grid = Some(
        crate::sim::pathfinding::zone_map::ZoneGrid::build_with_native_map_context(
            &path,
            &terrain,
            &[],
            Some((32, 32)),
            Some(bounds),
        )
        .into(),
    );
    install_fixture_path_grid(&mut sim.path_grid, Some(&path));
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.set_playfield_bounds_for_test(Some(bounds));
    sim.set_playfield_size_height_for_test(Some(32));
    sim.session.set_map_width_for_test(64);
    sim.session.set_map_height_for_test(64);
    Some(RetailDamageScene {
        sim,
        rules,
        overlays,
        map,
    })
}
