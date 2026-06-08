use std::collections::HashMap;

use serde_json::Value;

use super::*;
use crate::map::entities::EntityCategory;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::map::waypoints::Waypoint;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::retail_ini_fixture::retail_rules_and_art;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::rule_policy::TeamLimitScope;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::rules::terrain_rules::TerrainRules;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::world::house_by_trigger_selector;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::install_session_admission;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::register_house;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::save_codec;

#[test]
fn player_at_thirtieth_slot_resolves_team_owner_through_start_mapping() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[Countries]\n0=Americans\n")).unwrap();
    let map = IniFile::from_str(
        "[TeamTypes]\n0=TT\n[TT]\nHouse=<Player @ AD>\nScript=S\nTaskForce=F\nMax=-1\n\
         [ScriptTypes]\n0=S\n[S]\n0=5,0\n[TaskForces]\n0=F\n",
    );
    let registry =
        TeamAiIniRegistry::from_sources(&IniFile::empty(), &map, RulePolicy::stock_campaign());
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("LastPlayer");
    sim.session
        .start_slot_houses_mut_for_test()
        .insert(29, owner);
    let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut sim.interner, &rules);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    *sim.team_script_vm = vm;
    let team_type = sim.interner.get("TT").unwrap();
    assert_eq!(
        house_by_trigger_selector(&sim.interner, &sim.session, &sim.houses, 0x1198, &rules),
        Some(owner)
    );
    assert_eq!(
        house_by_trigger_selector(&sim.interner, &sim.session, &sim.houses, 0x1199, &rules),
        None
    );
    let team = create_team(
        sim.object_placement_scope_depth(),
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.team_script_vm,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &mut sim.trigger_runtime,
        team_type,
        None,
        &rules,
    )
    .expect("slot 30 team");
    assert_eq!(sim.team_script_vm.team(team).unwrap().owner(), owner);
    sim.session.start_slot_houses_mut_for_test().remove(&29);
    assert!(
        create_team(
            sim.object_placement_scope_depth(),
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.trigger_runtime,
            team_type,
            None,
            &rules
        )
        .is_none()
    );
}

#[test]
fn team_limit_scope_can_be_overridden_in_the_same_skirmish() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let mode = ScenarioGameMode::Skirmish;
    let stock = mode.stock_rule_policy(None);
    let rules = RuleSet::from_ini(&IniFile::from_str("[Countries]\n0=Americans\n")).unwrap();
    let map = IniFile::from_str(
        "[TeamTypes]\n0=TT\n[TT]\nHouse=Americans\nScript=S\nTaskForce=F\nMax=1\n\
         [ScriptTypes]\n0=S\n[S]\n0=5,0\n[TaskForces]\n0=F\n",
    );
    let registry = TeamAiIniRegistry::from_sources(&IniFile::empty(), &map, stock);
    let mut sim = Simulation::new();
    let first = sim.interner.intern("First");
    let second = sim.interner.intern("Second");
    for (index, house) in [first, second].into_iter().enumerate() {
        register_house(
            &mut sim.houses,
            HouseState::new(house, index as u8, None, true, 0, 1),
        );
    }
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );
    let team_type = sim.interner.get("TT").unwrap();

    install_session_admission(
        &mut sim.session,
        &mut sim.mapgen_rng,
        mode,
        None,
        stock.with_team_creation_limit_scope(TeamLimitScope::AllHouses),
    );
    assert!(
        create_team(
            sim.object_placement_scope_depth(),
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.trigger_runtime,
            team_type,
            Some(first),
            &rules
        )
        .is_some()
    );
    assert!(
        create_team(
            sim.object_placement_scope_depth(),
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.trigger_runtime,
            team_type,
            Some(second),
            &rules
        )
        .is_none()
    );

    install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, None, stock);
    assert!(
        create_team(
            sim.object_placement_scope_depth(),
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.trigger_runtime,
            team_type,
            Some(second),
            &rules
        )
        .is_some()
    );
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn waypoint(sim: &mut Simulation, index: u32, cell: (i16, i16)) {
    sim.session.install_waypoints(&HashMap::from([(
        index,
        Waypoint {
            index,
            rx: cell.0 as u16,
            ry: cell.1 as u16,
        },
    )]));
}

pub(crate) fn reinforcement_world(
    rules: &RuleSet,
    terrain_rules: &TerrainRules,
    input: &Value,
) -> Simulation {
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);

    let road = terrain_rules.semantics_for_land_type(1).unwrap();
    let mut terrain = test_grid(128, 128, |x, y| {
        let mut cell = test_flat_cell(x, y);
        cell.level = 4;
        cell.land_type = 1;
        cell.base_land_type = 1;
        cell.speed_costs = road.speed_costs.clone();
        cell.base_speed_costs = road.speed_costs.clone();
        cell
    });
    if input["droppod"].as_bool().unwrap_or(false) {

        let allocated: Vec<_> = (47_u16..62)
            .flat_map(|y| (82_u16..94).map(move |x| (x, y)))
            .collect();
        terrain.test_set_native_allocated_cells(&allocated);
        assert_eq!(terrain.shared_cell_dummy().snapshot().level, 0);
    }
    let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain);
    install_fixture_path_grid(&mut sim.path_grid, Some(&path));
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.session.set_map_width_for_test(80);
    sim.session.set_map_height_for_test(85);
    sim.session.set_binary_frame_for_test(1);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds::from_normalized_local_size(
        80, 5, 5, 70, 73,
    )));
    sim.set_playfield_size_height_for_test(Some(85));
    let country = sim.interner.intern("Americans");
    let owner = sim.interner.intern("Americans");
    let enemy = sim.interner.intern("ENEMY");
    let mut house = HouseState::new(owner, 0, Some(country), true, 0, 10);
    house.initialize_scenario_parameters(
        crate::map::houses::ScenarioHouseParameters {
            tech_level: 10,
            credits: 0,
            edge: input["edge"].as_i64().unwrap_or(0) as i32,
            ratio_team_aircraft: 75,
            ratio_team_infantry: 75,
            ratio_team_units: 75,
        },
        None,
        Some(&rules.general),
    );
    sim.houses.register(house);
    sim.houses
        .register(HouseState::new(enemy, 0, Some(country), true, 0, 10));
    sim.session
        .set_current_house_for_test(Some(if input["allied"].as_bool().unwrap_or(true) {
            owner
        } else {
            enemy
        }));
    let definitions_inputs = input["definitions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(input));
    let mut definitions = "[TeamTypes]\n".to_string();
    for (index, definition) in definitions_inputs.iter().enumerate() {
        definitions.push_str(&format!(
            "{index}={}\n",
            definition["team_name"].as_str().unwrap_or("TT")
        ));
    }

    definitions.push_str("[ScriptTypes]\n");
    for index in 0..definitions_inputs.len() {
        definitions.push_str(&format!(
            "{index}={}\n",
            if definitions_inputs.len() == 1 {
                "S".to_string()
            } else {
                format!("S{index}")
            }
        ));
    }
    definitions.push_str("[TaskForces]\n");
    for index in 0..definitions_inputs.len() {
        definitions.push_str(&format!(
            "{index}={}\n",
            if definitions_inputs.len() == 1 {
                "F".to_string()
            } else {
                format!("F{index}")
            }
        ));
    }
    for (index, definition) in definitions_inputs.iter().enumerate() {
        let team_name = definition["team_name"].as_str().unwrap_or("TT");
        let script = if definitions_inputs.len() == 1 {
            "S".to_string()
        } else {
            format!("S{index}")
        };
        let task_force = if definitions_inputs.len() == 1 {
            "F".to_string()
        } else {
            format!("F{index}")
        };
        definitions.push_str(&format!(
            "[{team_name}]\nHouse=Americans\nScript={script}\nTaskForce={task_force}\nWaypoint=E\nVeteranLevel={}\nMax={}\n",
            definition["veteran"].as_i64().unwrap_or(1),
            definition["max"].as_i64().unwrap_or(-1)
        ));
        for (field, key) in [
            ("full", "Full"),
            ("transports_return_on_unload", "TransportsReturnOnUnload"),
            ("droppod", "Droppod"),
            ("use_transport_origin", "UseTransportOrigin"),
        ] {
            if let Some(value) = definition[field].as_bool() {
                definitions.push_str(&format!("{key}={}\n", if value { "yes" } else { "no" }));
            }
        }
        if let Some(letters) = definition["transport_waypoint_letters"].as_str() {
            definitions.push_str(&format!("TransportWaypoint={letters}\n"));
        }
        definitions.push_str(&format!("[{script}]\n"));
        if let Some(steps) = definition["script_steps"].as_array() {
            for (index, step) in steps.iter().enumerate() {
                definitions.push_str(&format!("{index}={},{}\n", int(&step[0]), int(&step[1])));
            }
        } else {
            definitions.push_str(&format!(
                "0={}\n",
                definition["script"].as_str().unwrap_or("3,4")
            ));
        }
        definitions.push_str(&format!("[{task_force}]\n"));
        for (index, entry) in definition["entries"].as_array().unwrap().iter().enumerate() {
            definitions.push_str(&format!(
                "{index}={},{}\n",
                int(&entry[1]),
                entry[0].as_str().unwrap()
            ));
        }
    }
    let registry = TeamAiIniRegistry::from_sources(
        &IniFile::from_str(&definitions),
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        rules,
    );
    let mut waypoints = HashMap::from([(
        4,
        Waypoint {
            index: 4,
            rx: int(&input["origin"][0]) as u16,
            ry: int(&input["origin"][1]) as u16,
        },
    )]);
    if let Some(origin) = input["transport_origin"].as_array() {
        waypoints.insert(
            5,
            Waypoint {
                index: 5,
                rx: int(&origin[0]) as u16,
                ry: int(&origin[1]) as u16,
            },
        );
    }
    if let Some(origin) = input["override_cell"].as_array() {
        waypoints.insert(
            6,
            Waypoint {
                index: 6,
                rx: int(&origin[0]) as u16,
                ry: int(&origin[1]) as u16,
            },
        );
    }

    sim.session.install_waypoints(&waypoints);
    assert_eq!(
        sim.session.waypoint_cell(4),
        Some((
            int(&input["origin"][0]) as i16,
            int(&input["origin"][1]) as i16
        )),
        "{input}: supplied native reinforcement waypoint"
    );
    sim
}

#[test]
fn all_infantry_reinforcement_refinery_refusal_deletes_members_and_skips_review_cell() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    assert!(rules.object("GAREFN").unwrap().refinery);
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["E1", 2]], "origin": [85, 50]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let refinery = sim
        .spawn_object_at_height("GAREFN", "Americans", 86, 50, 4, 0, &rules)
        .expect("refinery beside the requested reinforcement origin");

    let before = sim.entities().len();
    let team_type = sim.interner.get("TT").unwrap();

    let (returned, review) = sim.spawn_team_reinforcements(
        team_type,
        -1,
        &rules,
        Some(&overlay),
        &mut FrameEffects::default(),
    );

    assert!(!returned, "no member leaves the refinery's refused exit");
    assert_eq!(review, None, "building exits bypass the recent-cell ring");
    assert_eq!(
        sim.entities().len(),
        before,
        "refused members are destroyed"
    );
    assert!(
        sim.entities()
            .values()
            .all(|entity| entity.category() != EntityCategory::Infantry)
    );
    assert!(sim.entities().get(refinery).unwrap().is_alive());
}

#[test]
fn refinery_exit_scatters_a_fresh_limbo_infantryman_before_caller_cleanup() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["E1", 1]], "origin": [85, 50]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let refinery = sim
        .spawn_object_at_height("GAREFN", "Americans", 86, 50, 4, 0, &rules)
        .unwrap();
    let member = sim
        .construct_object_limbo_at_height(
            "E1",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
    let mut expected_rng = sim.scenario_rng.clone();
    expected_rng.next_range_i32_inclusive(0, 4);
    let before_main = sim.main_rng.native_state_hex();
    assert_eq!(
        crate::sim::production::exit_produced_object(
            &mut sim,
            &rules,
            refinery,
            member,
            (85, 50),
            Some(&overlay),
            &mut FrameEffects::default(),
        ),
        crate::sim::ai_base_building::BuildingExit::Failed
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected_rng.native_state_hex()
    );
    assert_eq!(sim.main_rng.native_state_hex(), before_main);
    let actor = sim.entities().get(member).unwrap();
    assert!(actor.lifecycle.in_limbo() && !actor.lifecycle.cell_marked());
    assert!(actor.is_alive());
}

#[test]
#[ignore = "slow; CI runs it"]
fn infantry_reinforcement_building_exits_release_contacts_and_skip_the_review_ring() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };

    let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini.clone());
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[CAHOSP]\nHospital=yes\n[CAPARS07]\nArmory=yes\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    for (kind, owner, clears_choice) in [
        ("GAPILE", "Americans", true),
        ("GAPOWR", "ENEMY", true),
        ("GAWEAP", "Americans", true),
        ("GAYARD", "Americans", true),
        ("CAHOSP", "ENEMY", false),
        ("CAPARS07", "ENEMY", false),
    ] {
        let producer_type = rules.object(kind).expect("retail exit receiver");
        assert_eq!(
            clears_choice,
            !producer_type.hospital && !producer_type.armory(),
            "{kind}: native4440DD bypasses economy/choice for Hospital/Armory"
        );
        let input = serde_json::json!({"entries": [["E1", 1]], "origin": [85, 50]});
        let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
        if producer_type.naval {

            let water = terrain_rules
                .semantics_for_land_type(crate::rules::terrain_rules::LandType::Water.as_index())
                .unwrap();
            let (width, height) = producer_type.foundation.dimensions();
            let terrain = sim.resolved_terrain.as_mut().unwrap();
            for x in 86..86 + width as u16 {
                for y in 50..50 + height as u16 {
                    let cell = terrain.cell_mut_for_test(x, y).unwrap();
                    cell.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
                    cell.base_land_type = cell.land_type;
                    cell.speed_costs = water.speed_costs.clone();
                    cell.base_speed_costs = water.speed_costs.clone();
                }
            }
            let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain);
            install_fixture_path_grid(&mut sim.path_grid, Some(&path));
        }
        let building = sim
            .spawn_object_at_height(kind, owner, 86, 50, 4, 0, &rules)
            .unwrap_or_else(|| panic!("{kind}: building beside the reinforcement origin"));
        let choice = crate::sim::ai_unit_choice::UnitChoiceKind::Infantry;
        for name in ["Americans", "ENEMY"] {
            let house = sim.interner.get(name).unwrap();
            sim.houses
                .get_mut(&house)
                .unwrap()
                .ai_unit_choices_mut()
                .set(choice, 0);
        }
        let team_type = sim.interner.get("TT").unwrap();
        let (returned, review) = sim.spawn_team_reinforcements(
            team_type,
            -1,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        );
        assert!(returned, "{kind}: one successful ExitObject");
        assert_eq!(review, None, "{kind}: no ordinary placement review");
        assert_eq!(sim.entities().len(), 2, "{kind}: retained member");
        let member = sim
            .entities()
            .values()
            .find(|entity| entity.category() == EntityCategory::Infantry)
            .unwrap();
        assert!(!member.lifecycle.in_limbo(), "{kind}");
        assert!(
            member.seldom.radio_contacts.is_empty(),
            "{kind}: member BREAK"
        );
        assert!(
            sim.entities()
                .get(building)
                .unwrap()
                .seldom
                .radio_contacts
                .is_empty(),
            "{kind}: producer BREAK"
        );
        let producer_owner = sim.interner.get(owner).unwrap();
        let member_owner = sim.interner.get("Americans").unwrap();
        assert_eq!(
            sim.houses[&producer_owner].ai_unit_choices().get(choice),
            if clears_choice { -1 } else { 0 },
            "{kind}: the producer's pending choice follows its exit prelude"
        );
        if producer_owner != member_owner {
            assert_eq!(
                sim.houses[&member_owner].ai_unit_choices().get(choice),
                0,
                "{kind}: the reinforcement owner's choice is retained"
            );
        }
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn reinforcement_exit_breaks_slot_zero_instead_of_the_new_members_contact() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };

    let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini.clone());
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[GAPILE]\nNumberOfDocks=2\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["E1", 2]], "origin": [85, 50]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let building = sim
        .spawn_object_at_height("GAPILE", "Americans", 86, 50, 4, 0, &rules)
        .unwrap();
    let old_contact = sim
        .spawn_object_at_height("E1", "Americans", 90, 55, 4, 0, &rules)
        .unwrap();
    assert_eq!(
        crate::sim::radio::transmit(
            &mut sim,
            building,
            old_contact,
            crate::sim::radio::RadioMessage::Hello,
            crate::sim::radio::RadioPayload::default(),
            &rules,
            &mut FrameEffects::default(),
        ),
        crate::sim::radio::RadioResponse::Roger
    );
    let team_type = sim.interner.get("TT").unwrap();
    assert_eq!(
        sim.spawn_team_reinforcements(
            team_type,
            -1,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        ),
        (true, None)
    );
    let producer = sim.entities().get(building).unwrap();
    assert_eq!(producer.seldom.radio_contacts.slot(0), None);
    let retained = producer
        .seldom
        .radio_contacts
        .slot(1)
        .expect("the first new member retains its slot1 contact");
    assert_ne!(retained, old_contact);
    assert_eq!(
        sim.entities()
            .get(retained)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        Some(building)
    );
    assert!(
        sim.entities()
            .get(old_contact)
            .unwrap()
            .seldom
            .radio_contacts
            .is_empty()
    );
    let members: Vec<_> = sim
        .entities()
        .values()
        .filter(|entity| {
            entity.category() == EntityCategory::Infantry && entity.stable_id() != old_contact
        })
        .collect();
    assert_eq!(members.len(), 2);
    assert!(members.iter().all(|member| !member.lifecycle.in_limbo()));
    assert!(
        members
            .iter()
            .filter(|member| member.stable_id() != retained)
            .all(|member| member.seldom.radio_contacts.is_empty())
    );
}

#[test]
fn vehicle_reinforcement_commences_guard_on_a_war_factory_exit() {
    use crate::sim::mission::{MissionId, MissionType};

    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let terrain_rules = TerrainRules::from_ini(&ini);
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let input = serde_json::json!({"entries": [["MTNK", 1]], "origin": [85, 50]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    sim.spawn_object_at_height("GAWEAP", "Americans", 85, 49, 4, 0, &rules)
        .unwrap();
    let team_type = sim.interner.get("TT").unwrap();
    let (placed, review_cell) = sim.spawn_team_reinforcements(
        team_type,
        -1,
        &rules,
        Some(&overlay),
        &mut FrameEffects::default(),
    );
    assert!(placed);
    assert_eq!(review_cell, Some((85, 50)));
    let tank = sim
        .entities()
        .values()
        .find(|e| e.category() == EntityCategory::Unit)
        .unwrap();
    assert_eq!(
        tank.mission.current(),
        MissionId::from_known(MissionType::Guard)
    );
    assert_eq!(tank.mission.queued(), MissionId::NONE);
}

#[test]
fn mixed_reinforcements_bypass_the_building_exit_branch() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["MTNK", 1], ["E1", 1]], "origin": [85, 50]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    sim.spawn_object_at_height("GAREFN", "Americans", 86, 50, 4, 0, &rules)
        .unwrap();
    let before = sim.entities().len();
    let team_type = sim.interner.get("TT").unwrap();
    let (returned, review) = sim.spawn_team_reinforcements(
        team_type,
        -1,
        &rules,
        Some(&overlay),
        &mut FrameEffects::default(),
    );
    assert!(returned);
    assert_eq!(review, Some((85, 50)));
    assert_eq!(
        sim.entities().len(),
        before + 2,
        "mixed members use ordinary placement"
    );
}

#[test]
fn reinforcement_receiver_is_the_last_healthy_building_with_a_free_exit() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    for west_healthy in [true, false] {
        let input = serde_json::json!({"entries": [["E1", 1]], "origin": [85, 50]});
        let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
        sim.spawn_object_at_height("GAPOWR", "ENEMY", 86, 50, 4, 0, &rules)
            .unwrap();
        let west = sim
            .spawn_object_at_height("GAPILL", "Americans", 84, 50, 4, 0, &rules)
            .unwrap();
        if !west_healthy {
            sim.substrate.entities.get_mut(west).unwrap().health.set(0);
        }
        let american = sim.interner.get("Americans").unwrap();
        let enemy = sim.interner.get("ENEMY").unwrap();
        let choice = crate::sim::ai_unit_choice::UnitChoiceKind::Infantry;
        for house in [american, enemy] {
            sim.houses
                .get_mut(&house)
                .unwrap()
                .ai_unit_choices_mut()
                .set(choice, 0);
        }
        let team_type = sim.interner.get("TT").unwrap();
        let (returned, review) = sim.spawn_team_reinforcements(
            team_type,
            -1,
            &rules,
            Some(&overlay),
            &mut FrameEffects::default(),
        );
        assert!(returned);
        assert_eq!(review, None);

        let selected = if west_healthy { american } else { enemy };
        let skipped = if west_healthy { enemy } else { american };
        assert_eq!(sim.houses[&selected].ai_unit_choices().get(choice), -1);
        assert_eq!(sim.houses[&skipped].ai_unit_choices().get(choice), 0);
    }
}

#[test]
fn reinforcement_busy_exit_deletes_the_member_without_breaking_the_existing_contact() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["E1", 1]], "origin": [85, 50]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let building = sim
        .spawn_object_at_height("GAPOWR", "Americans", 86, 50, 4, 0, &rules)
        .unwrap();
    let contact = sim
        .spawn_object_at_height("E1", "Americans", 90, 60, 4, 0, &rules)
        .unwrap();
    let _ = crate::sim::radio::transmit(
        &mut sim,
        building,
        contact,
        crate::sim::radio::RadioMessage::Hello,
        crate::sim::radio::RadioPayload::default(),
        &rules,
        &mut FrameEffects::default(),
    );
    let before = sim.entities().len();
    let producer_contacts = sim
        .entities()
        .get(building)
        .unwrap()
        .seldom
        .radio_contacts
        .clone();
    let member_contacts = sim
        .entities()
        .get(contact)
        .unwrap()
        .seldom
        .radio_contacts
        .clone();
    assert!(producer_contacts.first_free().is_none());
    let team_type = sim.interner.get("TT").unwrap();
    let (returned, review) = sim.spawn_team_reinforcements(
        team_type,
        -1,
        &rules,
        Some(&overlay),
        &mut FrameEffects::default(),
    );
    assert!(
        !returned,
        "ExitObject1 is not a retained factory retry here"
    );
    assert_eq!(review, None);
    assert_eq!(sim.entities().len(), before);
    assert_eq!(
        *sim.entities().get(building).unwrap().seldom.radio_contacts,
        *producer_contacts
    );
    assert_eq!(
        *sim.entities().get(contact).unwrap().seldom.radio_contacts,
        *member_contacts
    );
}

#[test]
fn a_building_without_a_clear_foundation_exit_keeps_ordinary_reinforcement_placement() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlay = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["E1", 1]], "origin": [85, 50]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    sim.spawn_object_at_height("GAPILL", "Americans", 86, 50, 4, 0, &rules)
        .unwrap();
    for dx in -1_i32..=1 {
        for dy in -1_i32..=1 {
            if (dx, dy) != (0, 0) {
                sim.spawn_object_at_height(
                    "E1",
                    "Americans",
                    (86 + dx) as u16,
                    (50 + dy) as u16,
                    4,
                    0,
                    &rules,
                )
                .unwrap();
            }
        }
    }
    let before = sim.entities().len();
    let team_type = sim.interner.get("TT").unwrap();
    let (returned, review) = sim.spawn_team_reinforcements(
        team_type,
        -1,
        &rules,
        Some(&overlay),
        &mut FrameEffects::default(),
    );
    assert!(returned);
    assert_eq!(review, Some((85, 50)), "no qualifying building receiver");
    assert_eq!(sim.entities().len(), before + 1);
}

#[test]
#[ignore = "slow; CI runs it"]
fn all01_full_transport_inputs_fit_the_selected_retail_cargo_chain() {
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let bytes = assets.get_ref("ALL01UMD.MAP").expect("retail ALL01 map");
    assert_eq!(
        crate::util::sha256::sha256_hex(bytes),
        "dee38769f2247a85908705486c175ef14a4cf90437899defe7c8b4c0d1c51fb0",
        "physical selected mission data"
    );
    let map = crate::map::map_file::MapFile::from_bytes(bytes).unwrap();
    let named = assets.resolve_ref("ALL01UMD.INI").map(|_| {
        crate::rules::retail_sources::select_ini(&assets, "ALL01UMD.INI")
            .expect("present campaign prepass parses")
            .ini
    });
    let mut owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let (rules, _, _, _) = owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &map.ini,
        )
        .unwrap()
        .into_parts();
    let aimd = crate::rules::retail_sources::select_ini(&assets, "AIMD.INI")
        .expect("retail fixed team definitions");
    let registry =
        TeamAiIniRegistry::from_sources(&aimd.ini, &map.ini, RulePolicy::stock_campaign());
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );

    for (name, expected) in [
        ("0A2BD90C", vec![("LTNK", 1), ("INIT", 3), ("YHVR", 1)]),
        ("0A80332C", vec![("LTNK", 4), ("YHVR", 1)]),
        ("0A7F16AC", vec![("LTNK", 3), ("INIT", 2), ("YHVR", 1)]),
    ] {
        let team_type = sim.interner.get(name).unwrap();
        let metadata = &sim.team_script_vm.team_type_ini[&team_type];
        assert!(metadata.full && !metadata.droppod && metadata.transports_return_on_unload);
        let definition = &sim.team_script_vm.team_types[&team_type];
        let entries = &sim.team_script_vm.task_forces[&definition.task_force_id].entries;
        assert_eq!(
            entries
                .iter()
                .map(|entry| (sim.interner.resolve(entry.member_type.id), entry.count))
                .collect::<Vec<_>>(),
            expected,
            "{name} resolved physical TaskForce"
        );
        for entry in entries {
            let object = rules
                .object_in_category(
                    entry.member_type.category,
                    sim.interner.resolve(entry.member_type.id),
                )
                .unwrap();
            assert_eq!(
                object.storage, 0,
                "{name}: Full Storage fill is outside this selected chain"
            );
        }
        assert!(
            sim.team_script_vm.scripts[&definition.script_id]
                .actions
                .iter()
                .any(|action| action.action_id == 8 && action.argument == 2)
        );
    }
    let carrier = rules.object("YHVR").unwrap();
    assert!(
        carrier.naval && carrier.passengers > 0,
        "retail hover-carrier data reaches the selected Full branch"
    );
    for (name, expected, transport_waypoint) in [
        ("0A2BC12C", vec![("INIT", 8)], 9),
        ("0D2AF91C", vec![("INIT", 5)], 86),
        ("0908B07C", vec![("ENGINEER", 4)], 143),
    ] {
        let team_type = sim.interner.get(name).unwrap();
        let metadata = &sim.team_script_vm.team_type_ini[&team_type];
        assert!(metadata.droppod && !metadata.full && metadata.use_transport_origin);
        assert_eq!(
            metadata.transport_waypoint, transport_waypoint,
            "{name}: physical TransportWaypoint letters"
        );
        let definition = &sim.team_script_vm.team_types[&team_type];
        assert_eq!(
            sim.team_script_vm.task_forces[&definition.task_force_id]
                .entries
                .iter()
                .map(|entry| (sim.interner.resolve(entry.member_type.id), entry.count))
                .collect::<Vec<_>>(),
            expected,
            "{name}"
        );
    }
    let plane = rules
        .object_in_category(
            crate::rules::object_type::ObjectCategory::Aircraft,
            crate::sim::superweapon::paradrop::PDPLANE,
        )
        .unwrap();
    assert!(
        !plane.selectable,
        "native payload-latch fire/selection residual is dormant on this retail carrier"
    );
}

#[test]
fn ordinary_team_limit_and_empty_timeout_follow_stock_rules() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let terrain = TerrainRules::from_ini(&retail.processed_rules);
    let rules = retail.rules;
    let delay = u32::try_from(rules.general.dissolve_unfilled_team_delay).unwrap();
    let input = serde_json::json!({"entries":[["MTNK",1]],"origin":[87,50],"max":1});

    for (mode, per_house_limit, empty_team_expires) in [
        (ScenarioGameMode::Campaign, false, false),
        (ScenarioGameMode::Skirmish, true, true),
    ] {
        let mut sim = reinforcement_world(&rules, &terrain, &input);
        sim.session.set_game_mode(mode);
        let team_type = sim.interner.get("TT").unwrap();
        let first_house = sim.interner.get("Americans").unwrap();
        let second_house = sim.interner.get("ENEMY").unwrap();
        let start = sim.session.binary_frame();
        let team = create_team(
            sim.object_placement_scope_depth(),
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.trigger_runtime,
            team_type,
            Some(first_house),
            &rules,
        )
        .unwrap();
        assert!(
            create_team(
                sim.object_placement_scope_depth(),
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.trigger_runtime,
                team_type,
                Some(first_house),
                &rules
            )
            .is_none()
        );
        assert_eq!(
            create_team(
                sim.object_placement_scope_depth(),
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.trigger_runtime,
                team_type,
                Some(second_house),
                &rules
            )
            .is_some(),
            per_house_limit,
        );

        sim.session.set_binary_frame_for_test(start + delay);
        sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
        assert!(sim.team_script_vm.team(team).is_some());
        sim.session.set_binary_frame_for_test(start + delay + 1);
        sim.run_team_ai_pass(&rules, None, &mut FrameEffects::default());
        assert_eq!(sim.team_script_vm.team(team).is_none(), empty_team_expires);
        assert_eq!(
            create_team(
                sim.object_placement_scope_depth(),
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.trigger_runtime,
                team_type,
                Some(first_house),
                &rules
            )
            .is_some(),
            empty_team_expires,
        );
    }
}

fn place_full_team(
    rules: &RuleSet,
    seed: u64,
    members: &str,
) -> (Simulation, crate::sim::intern::InternedId, Vec<u64>) {
    use crate::sim::world::TickLane;
    let mut sim = Simulation::with_seed(seed);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), true, 0, 10));
    sim.session.set_current_house_for_test(Some(owner));

    let map = crate::map::map_file::MapFile::from_bytes(format!("[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
        [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Basic]\nNewINIFormat=4\n\
        [Waypoints]\n4=16016\n[TeamTypes]\n0=FULL_MINER\n\
        [FULL_MINER]\nHouse=Americans\nScript=FULL_SCRIPT\nTaskForce=FULL_FORCE\nWaypoint=E\nFull=yes\n\
        [ScriptTypes]\n0=FULL_SCRIPT\n[FULL_SCRIPT]\n0=50,60\n\
        [TaskForces]\n0=FULL_FORCE\n[FULL_FORCE]\n{members}\n\
        [Triggers]\nARRIVAL=Americans,<none>,Full miner arrives,0,1,1,1,0\n\
        [Events]\nARRIVAL=1,13,0,0\n[Actions]\nARRIVAL=1,80,1,FULL_MINER,0,0,0,0,E\n\
        [Tags]\nARRIVAL_TAG=0,Full arrival,ARRIVAL\n").as_bytes()).unwrap();
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let teams =
        TeamAiIniRegistry::load_retail(&assets, &map.ini, RulePolicy::stock_multiplayer()).unwrap();
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &teams,
        None,
        None,
        None,
    );
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &teams,
        rules,
    );
    sim.session.install_waypoints(&map.waypoints);
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        rules,
    );
    let team_type = sim.interner.get("FULL_MINER").unwrap();
    for _ in 0..32 {
        let result = sim
            .advance_app_frame(
                &[],
                rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("ordinary frame");
        assert!(result.tick.frame_committed);
        if let Some(team) = sim.team_script_vm.first_team_of_type(team_type) {
            let members = team.members().collect();
            return (sim, owner, members);
        }
    }
    panic!("Full=yes must place its positive-Storage members");
}

#[test]
fn full_harvester_reinforcement_fills_its_hold_with_slot_zero_before_placement() {

    use crate::rules::tiberium_type::TiberiumTypeId;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let object = rules.object("HARV").unwrap();
    assert_eq!(object.storage, 40, "selected retail HARV capacity");
    assert_eq!(
        rules.tiberium_types.get(TiberiumTypeId(0)).unwrap().section,
        "Riparius"
    );

    let (sim, owner, members) = place_full_team(rules, 0x65DD_0030, "0=1,HARV");
    assert_eq!(members.len(), 1);
    let entity = sim.entities().get(members[0]).unwrap();
    assert!(!entity.lifecycle.in_limbo() && entity.lifecycle.cell_marked());
    assert_eq!(sim.interner.resolve(entity.type_ref()), "HARV");
    let cargo = entity.miner().unwrap().cargo();
    assert_eq!(cargo.len(), 40);
    assert!(
        cargo
            .iter()
            .all(|bale| bale.tiberium_type == TiberiumTypeId(0))
    );
    assert_eq!(
        entity.techno_pip_fill_level(object, rules, None),
        object.pip_max(rules)
    );
    assert_eq!(
        sim.houses[&owner].economy().credits(),
        0,
        "fill is not payment"
    );
}

#[test]
fn full_slave_miner_reinforcement_fills_the_miner_and_slave_holds() {

    use crate::rules::tiberium_type::TiberiumTypeId;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (sim, _, members) = place_full_team(rules, 0x65DD_0031, "0=1,SMIN\n1=2,SLAV");
    assert_eq!(members.len(), 3);
    for member in members {
        let entity = sim.entities().get(member).unwrap();
        let object = sim.object_type(entity.type_ref(), rules).unwrap();
        let bales = entity.storage_bales();
        assert_eq!(bales.len() as i32, object.storage, "{} hold", object.id);
        assert!(
            bales
                .iter()
                .all(|bale| bale.tiberium_type == TiberiumTypeId(0))
        );
        if object.id == "SLAV" {
            assert!(entity.miner().is_none());
            assert_eq!(
                entity.techno_pip_fill_level(object, rules, None),
                object.pip_max(rules),
                "SLAV PipScale=Tiberium shows the full hold"
            );
        }
    }
}

#[test]
fn a_tunnel_team_arrives_underground_and_digs_out_at_its_cell() {
    use crate::sim::movement::tunnel_movement::{TUNNEL_DEPTH_Z, TunnelState};
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=DRIL\n[DRIL]\nStrength=240\nSpeed=4\nROT=4\nSpeedType=Track\n\
         MovementZone=Subterannean\nLocomotor={4A582743-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let member = sim
        .construct_object_limbo_at_height(
            "DRIL",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
    let owner = sim.interner.intern("Americans");
    assert!(sim.place_reinforcement_members(
        &[member],
        owner,
        (15, 15),
        false,
        &rules,
        Some(&registry),
        &mut FrameEffects::default(),
    ));
    let state = |sim: &Simulation| {
        sim.entities()
            .get(member)
            .and_then(|actor| actor.locomotor.as_ref()?.tunnel_runtime())
            .map(|runtime| runtime.state())
    };
    let location = |sim: &Simulation| {
        crate::sim::movement::ground_pose::object_location(
            sim.entities().get(member).unwrap(),
            sim.resolved_terrain.as_ref(),
        )
    };
    let actor = sim.entities().get(member).unwrap();
    assert_eq!(state(&sim), Some(TunnelState::Digging));
    assert_eq!(location(&sim).z, TUNNEL_DEPTH_Z);
    assert!(!actor.lifecycle.in_limbo() && !actor.lifecycle.cell_marked());
    let mut rose = false;
    for frame in 1..600 {
        sim.session.set_binary_frame_for_test(frame);
        sim.process_tunnel_locomotor(
            member,
            &rules,
            Some(&registry),
            &mut FrameEffects::default(),
        );
        rose |= state(&sim) == Some(TunnelState::PreDigOut);
        if state(&sim) == Some(TunnelState::Idle) {
            break;
        }
    }
    assert!(rose, "it digs out rather than appearing");
    assert_eq!(state(&sim), Some(TunnelState::Idle));
    assert!(sim.entities().get(member).unwrap().lifecycle.cell_marked());
    let location = location(&sim);
    assert_eq!(
        (location.x / 256, location.y / 256, location.z),
        (15, 15, 0)
    );
}

#[test]
fn chrono_reinforcement_places_a_zero_speed_jumpjet_unit() {
    use crate::rules::locomotor_type::LocomotorKind;

    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n[VehicleTypes]\n0=YANH\n\
         [YANH]\nStrength=100\nImage=MTNK\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let terrain_rules = TerrainRules::from_ini(&ini);
    let input = serde_json::json!({"entries": [["YANH", 1]], "origin": [40, 20]});
    let mut sim = reinforcement_world(&rules, &terrain_rules, &input);
    let team_type = sim.interner.get("TT").unwrap();
    let (placed, _) = sim.spawn_chrono_team_reinforcements(
        team_type,
        4,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    assert!(placed, "65EC30 places the zero-speed Jumpjet Unit");
    let member = sim
        .entities()
        .values()
        .find(|entity| sim.interner.resolve(entity.type_ref()) == "YANH")
        .map(|entity| entity.stable_id())
        .expect("the placed member");
    let (speed, kind) = {
        let entity = sim.substrate.entities.get(member).unwrap();
        (
            sim.object_type(entity.type_ref(), &rules).unwrap().speed,
            entity
                .locomotor
                .as_ref()
                .map(|locomotor| locomotor.effective_kind()),
        )
    };
    assert_eq!(speed, 0);
    assert_eq!(
        kind,
        Some(LocomotorKind::Jumpjet),
        "the Foot keeps its constructed Jumpjet under the Teleport piggyback"
    );
}
