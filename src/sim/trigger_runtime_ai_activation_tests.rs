use super::*;
use crate::rules::rule_policy::RulePolicy;
use crate::sim::house_state::HouseAiActivationLatches;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
use crate::sim::world::house_by_country_index;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::reconstruct_cellclass_dummy_for_map_resize;
use crate::sim::world::rng_state;
use crate::util::save_codec;

#[test]
fn team_lookup_fixed_ai_uses_final_map_names_and_dependencies() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet, team_ai_ini::TeamAiIniRegistry};

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n1=E2\n[E1]\nStrength=100\nTechLevel=1\n\
         [E2]\nStrength=100\nTechLevel=7\n",
    ))
    .unwrap();
    let fixed = IniFile::from_str(&format!(
        "[TeamTypes]\n0=FIRST\n[FIRST]\nName=OLD\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n0=5,1\n\
         [TaskForces]\n0=F\n[F]\n0=1,E1\n\
         [AITriggerTypes]\nA=Lookup,FINAL_ALIAS,<all>,0,-1,<none>,{},40,10,40,1,0,0,0,MAP_ALIAS,1,1,1\n",
        "0".repeat(64)
    ));
    let map = crate::map::map_file::MapFile::from_ini(IniFile::from_str(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
         [TeamTypes]\n0=FIRST\n1=MAP\n[FIRST]\nName=FINAL_ALIAS\n\
         [MAP]\nName=MAP_ALIAS\nScript=S\nTaskForce=F\n\
         [TaskForces]\n0=F\n[F]\n0=1,E2\n\
         [Triggers]\nT=Neutral,<none>,constructor,0,1,1,1,0\n\
         [Actions]\nT=1,7,1,LATE,0,0,0,0,A\n",
    ))
    .unwrap();
    let registry =
        TeamAiIniRegistry::from_sources(&fixed, &map.ini, RulePolicy::stock_multiplayer());
    for prepared in [false, true] {
        let mut sim = Simulation::new();
        intern_rule_type_ids(&mut sim.interner, &rules);
        if prepared {
            initialize_trigger_definitions(
                &sim.session,
                &mut sim.trigger_runtime,
                &map,
                &registry,
                None,
                None,
                None,
            );
        }
        let rng = sim.scenario_rng.native_state_hex();
        let diagnostics = install_team_ai_registry(
            &mut sim.interner,
            &mut sim.team_script_vm,
            &mut sim.trigger_runtime,
            &registry,
            &rules,
        );
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let trigger = sim.team_script_vm.ai_triggers_in_order().next().unwrap().0;
        assert_eq!(trigger.primary_team_type, sim.interner.get("FIRST"));
        assert_eq!(trigger.secondary_team_type, sim.interner.get("MAP"));
        assert_eq!(
            trigger.threshold, 7,
            "the selected final TaskForce owns TechLevel"
        );
        let expected = if prepared {
            vec!["FIRST", "MAP", "LATE"]
        } else {
            vec!["FIRST", "MAP"]
        };
        assert_eq!(sim.trigger_runtime.definitions.team_types, expected);
        assert_eq!(sim.scenario_rng.native_state_hex(), rng);
    }
}

#[test]
fn authored_ai_trigger_actions_change_only_the_selected_house_latch() {
    for (kind, initial, expected) in [
        (75, true, false),
        (74, false, true),
        (13, false, true),
        (13, true, true),
    ] {
        let (mut sim, rules, registry, houses) = super::tests::event_ingress_fixture();
        let priors = HouseAiActivationLatches {
            production: true,
            autocreate_allowed: kind == 13 && initial,
            ai_triggers_active: initial,
            auto_base_building: true,
        };
        for owner in houses {
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .set_ai_activation_for_test(priors);
        }

        super::tests::install_event_ingress_map(
            &mut sim,
            &rules,
            &format!(
                "[Triggers]\nAI=Country0,<none>,AI,0,1,1,1,0\n\
                [Events]\nAI=1,13,0,0\n\
                [Actions]\nAI=1,{kind},0,7,0,0,0,0,A\n\
                [Tags]\nAITAG=0,AI,AI\n"
            ),
        );
        let timers: Vec<_> = houses
            .iter()
            .map(|owner| {
                let house = &sim.houses[owner];
                (house.team_creation().timer(), *house.strategy_timer())
            })
            .collect();
        let rng_before = (
            sim.scenario_rng.native_state_hex(),
            sim.main_rng.native_state_hex(),
            sim.mapgen_rng.native_state_hex(),
        );
        let _ = sim.advance_triggers(&rules, Some(&registry), &mut FrameEffects::default());
        for (index, owner) in houses.iter().enumerate() {
            let house = &sim.houses[owner];
            let wanted = HouseAiActivationLatches {
                ai_triggers_active: if index == 1 && kind != 13 {
                    expected
                } else {
                    initial
                },
                autocreate_allowed: if index == 1 && kind == 13 {
                    true
                } else {
                    priors.autocreate_allowed
                },
                ..priors
            };
            assert_eq!(house.ai_activation(), wanted, "Action{kind}, House{index}");
            assert_eq!(
                (house.team_creation().timer(), *house.strategy_timer()),
                timers[index],
                "Action{kind} does not reset House timers"
            );
        }
        assert_eq!(
            (
                sim.scenario_rng.native_state_hex(),
                sim.main_rng.native_state_hex(),
                sim.mapgen_rng.native_state_hex()
            ),
            rng_before,
            "Action{kind} does not draw RNG"
        );
    }
}

fn number(value: &serde_json::Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn latches(value: &serde_json::Value) -> HouseAiActivationLatches {
    let bit = |index: usize| number(&value[index]) != 0;
    HouseAiActivationLatches {
        production: bit(0),
        autocreate_allowed: bit(1),
        ai_triggers_active: bit(2),
        auto_base_building: bit(3),
    }
}

fn supply_rng(sim: &mut Simulation, states: &serde_json::Value) {
    use crate::sim::rng::SimRng;
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(states["scenario"].as_str().unwrap());
    *sim.main_rng = SimRng::from_native_state_hex_for_test(states["main"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(states["mapgen"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, states: &serde_json::Value, context: &str) {
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        states["scenario"],
        "{context}: Scenario RNG"
    );
    assert_eq!(
        sim.main_rng.native_state_hex(),
        states["main"],
        "{context}: Main RNG"
    );
    assert_eq!(
        sim.mapgen_rng.native_state_hex(),
        states["mapgen"],
        "{context}: MapGen RNG"
    );
}

fn assert_house_summary(
    sim: &Simulation,
    owner: crate::sim::intern::InternedId,
    native: &serde_json::Value,
    context: &str,
) {
    let house = &sim.houses[&owner];
    assert_eq!(
        house.ai_activation(),
        latches(&native["latches"]),
        "{context}: activation bytes"
    );
    let timer = house.team_creation().timer();

    assert_eq!(
        [timer.start_frame(), timer.duration()],
        [
            number(&native["team_timer"][0]),
            number(&native["team_timer"][2])
        ],
        "{context}: team timer"
    );
}

fn run_native_action(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    houses: [crate::sim::intern::InternedId; 3],
    row: &serde_json::Value,
) {
    let input = &row["input"];
    let context = format!("Action{} {}", row["kind"], input["name"]);
    sim.houses
        .reorder_for_test(&input["order"].as_array().map_or_else(
            || houses.to_vec(),
            |order| {
                order
                    .iter()
                    .map(|index| houses[index.as_u64().unwrap() as usize])
                    .collect()
            },
        ));

    sim.session.start_slot_houses_mut_for_test().clear();
    sim.session
        .start_slot_houses_mut_for_test()
        .insert(0, houses[1]);
    sim.session
        .start_slot_houses_mut_for_test()
        .insert(1, houses[0]);
    super::tests::install_event_ingress_map(
        sim,
        rules,
        &format!(
            "[Triggers]\nAI=Country0,<none>,AI,0,1,1,1,0\n\
            [Events]\nAI=1,8,0,0\n\
            [Actions]\nAI=1,{}\n[Tags]\nAITAG=2,AI,AI\n",
            row["native_read"]["raw"].as_str().unwrap()
        ),
    );
    let live = sim.trigger_runtime.trigger_order[0];
    sim.trigger_runtime.triggers[live]
        .as_mut()
        .unwrap()
        .retained_house = match input.get("trigger_owner") {
        None => Some(houses[2]),
        Some(value) => value.as_u64().map(|index| houses[index as usize]),
    };
    let typ = sim.trigger_runtime.trigger(live).unwrap().type_index;
    let action = sim.trigger_runtime.definitions.trigger_types[typ].actions[0].clone();
    assert_eq!(action.entry.kind, number(&row["native_read"]["kind"]));
    assert_eq!(action.value, Some(number(&row["native_read"]["value"])));
    let incoming_house = match input.get("incoming") {
        None => Some(houses[1]),
        Some(value) => value.as_u64().map(|index| houses[index as usize]),
    };
    for (index, owner) in houses.iter().enumerate() {
        assert_house_summary(sim, *owner, &row["houses_before"][index], &context);
    }
    let before: Vec<_> = houses
        .iter()
        .map(|owner| serde_json::to_value(&sim.houses[owner]).unwrap())
        .collect();
    let teams_before: Vec<_> = sim
        .team_script_vm
        .teams_in_order()
        .map(|team| save_codec::serialize(team).unwrap())
        .collect();
    let rng_before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let result = sim.apply_live_trigger_action(
        &action,
        TriggerActionContext {
            live_index: (input["null_trigger"].as_bool() != Some(true)).then_some(live),
            incoming_house,
            input: TagEventInput::default(),
        },
        &mut Vec::new(),
        rules,
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(result, number(&row["result"]) != 0, "{context}: AL");
    for (index, owner) in houses.iter().enumerate() {
        let native = &row["houses_after"][index];
        assert_house_summary(sim, *owner, native, &context);
        let mut expected = before[index].clone();
        expected["ai_activation"] = serde_json::to_value(latches(&native["latches"])).unwrap();
        assert_eq!(
            serde_json::to_value(&sim.houses[owner]).unwrap(),
            expected,
            "{context}: all other retained House state"
        );
    }
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng_before,
        "{context}: no draw"
    );
    let teams_after: Vec<_> = sim
        .team_script_vm
        .teams_in_order()
        .map(|team| save_codec::serialize(team).unwrap())
        .collect();
    assert_eq!(teams_after, teams_before, "{context}: existing Teams");
    assert_eq!(row["rng_unchanged"], true);
    assert_eq!(row["existing_team_unchanged"], true);
}

fn install_team_scene(
    sim: &mut Simulation,
    owner: crate::sim::intern::InternedId,
) -> (u64, [crate::sim::intern::InternedId; 2]) {
    use crate::rules::{locomotor_type::MovementZone, team_ai_ini::TeamAiDefinitionSource};
    use crate::sim::team_script_vm::{
        TeamScriptDefinition, TeamTaskForceDefinition, TeamTypeDefinition,
    };
    let script = sim.interner.intern("SCRIPT");
    let task_force = sim.interner.intern("TASKFORCE");
    sim.team_script_vm.register_script(TeamScriptDefinition {
        id: script,
        actions: Vec::new(),
        source: TeamAiDefinitionSource::FixedAimd,
    });
    sim.team_script_vm
        .register_task_force(TeamTaskForceDefinition {
            id: task_force,
            group: -1,
            entries: Vec::new(),
            source: TeamAiDefinitionSource::FixedAimd,
        });
    let team_types = [sim.interner.intern("T0"), sim.interner.intern("T1")];
    for (index, id) in team_types.iter().copied().enumerate() {
        sim.team_script_vm.register_team_type(TeamTypeDefinition {
            id,
            script_id: script,
            task_force_id: task_force,
            priority: 0,
            is_base_defense: index == 1,
            suicide: false,
            aggressive: false,
            combined_movement_zone: MovementZone::Normal,
            base_zone_relation_enforced: false,
            transport_crossing_required: false,
        });
    }
    let trigger = sim.interner.intern("AI_TRIGGER");
    sim.team_script_vm
        .register_ai_trigger(crate::sim::ai_team_creation::tests::ai_trigger(
            trigger,
            team_types[0],
            None,
            crate::util::native_x87::NativeF64Bits::from_bits(100.0_f64.to_bits()),
        ));
    let old_team = sim
        .team_script_vm
        .create_team_from_type(owner, team_types[1], &[], 7);
    (old_team, team_types)
}

fn house_control_action(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: Option<crate::sim::intern::InternedId>,
    kind: i32,
    raw: &str,
) -> bool {
    let ini = crate::rules::ini_parser::IniFile::from_str(&format!(
        "[Actions]\nCONTROL=1,{kind},0,{raw},0,0,0,0,A\n"
    ));
    let entry = crate::map::actions::parse_actions(&ini)
        .remove("CONTROL")
        .unwrap()
        .entries()[0]
        .clone();
    let action = RuntimeDefinitions::default().resolve_action(entry, None, None, None);
    sim.apply_live_trigger_action(
        &action,
        TriggerActionContext {
            live_index: None,
            incoming_house: owner,
            input: TagEventInput::default(),
        },
        &mut Vec::new(),
        rules,
        None,
        &mut FrameEffects::default(),
    )
}

fn house_base_control_rules() -> crate::rules::ruleset::RuleSet {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nHarvesterUnit=HARV\nAIExtraRefineries=0,0,0\nAISlaveMinerNumber=1,1,1\nAlliedBaseDefenseCounts=0,0,0\nSovietBaseDefenseCounts=0,0,0\nThirdBaseDefenseCounts=0,0,0\n\
         [AI]\nBuildConst=CON\nBuildPower=POW\nBuildRefinery=REF\nBuildBarracks=BAR\nBuildWeapons=WEAP\nBuildRadar=RAD\nBuildTech=TECH\n\
         [Countries]\n0=Americans\n[Sides]\nAllied=Americans\n[Americans]\nSide=Allied\n\
         [VehicleTypes]\n0=HARV\n[HARV]\nOwner=Americans\nStrength=1\n\
         [BuildingTypes]\n0=CON\n1=POW\n2=REF\n3=BAR\n4=WEAP\n5=RAD\n6=TECH\n\
         [CON]\nOwner=Americans\nStrength=500\nConstructionYard=yes\nFactory=BuildingType\nAIBuildThis=yes\nTechLevel=1\n\
         [POW]\nOwner=Americans\nStrength=100\nAIBuildThis=yes\nTechLevel=1\n\
         [REF]\nOwner=Americans\nStrength=100\nAIBuildThis=yes\nTechLevel=1\n\
         [BAR]\nOwner=Americans\nStrength=100\nAIBuildThis=yes\nTechLevel=1\n\
         [WEAP]\nOwner=Americans\nStrength=100\nAIBuildThis=yes\nTechLevel=1\n\
         [RAD]\nOwner=Americans\nStrength=100\nAIBuildThis=no\n\
         [TECH]\nOwner=Americans\nStrength=100\nAIBuildThis=no\n\
         [Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
    )).unwrap()
}

fn house_base_control_scene(
    rules: &crate::rules::ruleset::RuleSet,
    yard_type: &str,
    yards: bool,
) -> (Simulation, crate::sim::intern::InternedId) {
    let mut sim = Simulation::with_seed(31);
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner,
            0,
            Some(country),
            false,
            10000,
            10,
        ));
    if yards {
        for (x, y) in [(12, 17), (19, 21)] {
            sim.spawn_object(yard_type, "AIHouse", x, y, 0, rules)
                .expect("control yard Unlimbo");
        }
        assert_eq!(sim.houses[&owner].build_const_order().len(), 2);
    }
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_base_center((3, 4));
    house.set_base_plan_center_for_test((5, 6));
    house.base_plan_mut().nodes_mut_for_test().clear();
    house.base_plan_mut().set_percent_built_for_test(37);
    house.set_ai_activation_for_test(HouseAiActivationLatches {
        production: true,
        autocreate_allowed: true,
        ai_triggers_active: true,
        auto_base_building: true,
    });
    (sim, owner)
}

#[test]
fn house_trigger_base_low_byte_controls_keep_other_latches_and_restore_nested_scope() {
    let rules = house_base_control_rules();
    for (raw, enabled) in [
        ("0", false),
        ("1", true),
        ("2", true),
        ("255", true),
        ("256", false),
        ("257", true),
        ("-1", true),
        ("-256", false),
        ("-257", true),
        ("-2147483648", false),
        ("2147483647", true),
        (".2", false),
        ("257suffix", true),
    ] {
        let (mut sim, owner) = house_base_control_scene(&rules, "CON", true);
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        let timer = sim.houses[&owner].team_creation().timer();
        sim.with_object_placement_scope(|sim| {
            sim.with_object_placement_scope(|sim| {
                sim.with_object_placement_scope(|sim| {
                    assert!(
                        house_control_action(sim, &rules, Some(owner), 30, raw),
                        "{raw}"
                    );
                    assert!(
                        sim.object_placement_scope_active(),
                        "50C311 restores its caller's scope"
                    );
                })
            })
        });
        assert!(!sim.object_placement_scope_active());
        let house = &sim.houses[&owner];
        assert_eq!(
            house.ai_activation(),
            HouseAiActivationLatches {
                production: true,
                autocreate_allowed: true,
                ai_triggers_active: true,
                auto_base_building: enabled,
            },
            "{raw}"
        );
        assert_eq!(house.team_creation().timer(), timer);
        assert_eq!(house.base_plan().percent_built(), 37);
        if enabled {

            assert_eq!(house.base_center(), Some((19, 21)));
            assert_eq!(house.base_plan_center(), (19, 21));
            assert_eq!(
                crate::sim::base_plan::unpack_base_plan_cell(
                    house.base_plan().nodes()[0].packed_cell
                ),
                (19, 21)
            );
        } else {
            assert_eq!(house.base_center(), Some((3, 4)));
            assert_eq!(house.base_plan_center(), (5, 6));
            assert!(house.base_plan().nodes().is_empty());
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng
            );
        }
    }
}

#[test]
fn house_trigger_existing_plan_keeps_node_zero_and_empty_yard_vector_does_not_skip_recalc() {
    let rules = house_base_control_rules();
    let (mut sim, owner) = house_base_control_scene(&rules, "CON", true);
    let node = crate::sim::base_plan::BasePlanNode {
        type_or_control: rules.building_type_index("CON").unwrap(),
        packed_cell: crate::sim::base_plan::pack_base_plan_cell(21, 22),
        filled: true,
        retry_count: 8,
    };
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .nodes_mut_for_test()
        .push(node);
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(house_control_action(&mut sim, &rules, Some(owner), 30, "1"));
    assert_eq!(sim.houses[&owner].base_center(), Some((12, 17)));
    assert_eq!(sim.houses[&owner].base_plan_center(), (12, 17));
    assert_eq!(sim.houses[&owner].base_plan().nodes(), vec![node]);
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );

    let (mut sim, owner) = house_base_control_scene(&rules, "CON", true);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .build_const_order_mut_for_test()
        .clear();
    assert!(house_control_action(&mut sim, &rules, Some(owner), 30, "1"));
    assert_eq!(sim.houses[&owner].base_center(), Some((19, 21)));
    assert_eq!(sim.houses[&owner].base_plan_center(), (19, 21));
    assert!(!sim.houses[&owner].base_plan().nodes().is_empty());
    let (mut sim, owner) = house_base_control_scene(&rules, "CON", false);
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(house_control_action(&mut sim, &rules, Some(owner), 30, "1"));
    assert_eq!(sim.houses[&owner].base_center(), Some((3, 4)));
    assert_eq!(sim.houses[&owner].base_plan_center(), (5, 6));
    assert!(sim.houses[&owner].base_plan().nodes().is_empty());
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

#[test]
fn house_trigger_retail_base_plan_gate_and_anchor_survive_production_snapshot_restore() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let (mut sim, owner) = house_base_control_scene(&rules, "GACNST", true);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_ai_activation_for_test(HouseAiActivationLatches::default());
    assert!(house_control_action(&mut sim, &rules, Some(owner), 30, "1"));
    let house = &sim.houses[&owner];
    assert!(house.ai_activation().auto_base_building);
    assert!(
        !house.ai_activation().production
            && !house.ai_activation().autocreate_allowed
            && !house.ai_activation().ai_triggers_active
    );
    assert_eq!(house.base_center(), Some((19, 21)));
    assert_eq!(house.base_plan_center(), (19, 21));
    assert_eq!(
        house.base_plan().nodes()[0].type_or_control,
        rules.building_type_index("GACNST").unwrap()
    );
    assert_eq!(
        crate::sim::base_plan::unpack_base_plan_cell(house.base_plan().nodes()[0].packed_cell),
        (19, 21)
    );

    sim.houses.get_mut(&owner).unwrap().update_ai_activation(
        crate::rules::rule_policy::RulePolicy::stock_campaign(),
        i32::MAX,
    );
    assert!(sim.houses[&owner].ai_activation().production);
    assert!(sim.houses[&owner].ai_activation().autocreate_allowed);
    assert!(!sim.houses[&owner].ai_activation().ai_triggers_active);
    let plan = sim.houses[&owner].base_plan().clone();
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(house_control_action(
        &mut sim,
        &rules,
        Some(owner),
        30,
        "256"
    ));
    assert!(!sim.houses[&owner].ai_activation().auto_base_building);
    assert_eq!(*sim.houses[&owner].base_plan(), plan);
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Disabled base", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    loaded.bind_shared_cell_dummy(crate::map::resolved_terrain::SharedCellDummy::fresh());
    reconstruct_cellclass_dummy_for_map_resize(
        &mut loaded.substrate.raw_cell_occupation,
        &mut loaded.substrate.base_reservations,
        loaded.resolved_terrain.as_ref(),
        &loaded.shared_cell_dummy,
        &mut loaded.trigger_runtime,
    );
    loaded.restore_after_snapshot_load().unwrap();
    loaded.rebuild_caches_after_load(
        sim.resolved_terrain.as_ref().unwrap().clone(),
        crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
        &rules,
    );
    loaded
        .restore_map_authority_after_snapshot_load(&rules, &registry, None)
        .unwrap();
    loaded.resolve_type_handles(&rules);
    assert!(!loaded.houses[&owner].ai_activation().auto_base_building);
    assert_eq!(*loaded.houses[&owner].base_plan(), plan);
    assert_eq!(loaded.houses[&owner].base_center(), Some((19, 21)));
    assert_eq!(loaded.houses[&owner].base_plan_center(), (19, 21));
    let rng = rng_state(&loaded.scenario_rng, &loaded.main_rng, &loaded.mapgen_rng);
    assert!(house_control_action(
        &mut loaded,
        &rules,
        Some(owner),
        30,
        "257"
    ));
    assert_eq!(loaded.houses[&owner].base_center(), Some((12, 17)));
    assert_eq!(loaded.houses[&owner].base_plan_center(), (12, 17));
    assert_eq!(
        *loaded.houses[&owner].base_plan(),
        plan,
        "an existing plan is not regenerated or reanchored"
    );
    assert_eq!(
        rng_state(&loaded.scenario_rng, &loaded.main_rng, &loaded.mapgen_rng),
        rng,
        "the existing-plan path makes no draw"
    );
}

#[test]
fn house_team_controls_signed_reader_hash_and_null_house_keep_other_state() {
    let rules = house_base_control_rules();
    for (kind, index) in [(77, 0), (78, 1), (79, 2)] {
        for (raw, expected) in [
            ("75", 75),
            ("-2147483648", i32::MIN),
            ("2147483647", i32::MAX),
            ("257suffix", 257),
            (".2", 0),
        ] {
            let mut sim = Simulation::new();
            let owner = sim.interner.intern("House");
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    owner, 0, None, false, 0, 10,
                ));
            let before_hash = sim.state_hash();
            let before = serde_json::to_value(&sim.houses[&owner]).unwrap();
            let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
            assert!(house_control_action(
                &mut sim,
                &rules,
                Some(owner),
                kind,
                raw
            ));
            let mut wanted = [75; 3];
            wanted[index] = expected;
            assert_eq!(sim.houses[&owner].scenario_team_ratios(), wanted);
            assert_eq!(sim.state_hash() == before_hash, expected == 75);
            let mut after = serde_json::to_value(&sim.houses[&owner]).unwrap();
            after["scenario_parameters"] = before["scenario_parameters"].clone();
            assert_eq!(after, before, "only the retained category ratio changes");
            let hash = sim.state_hash();
            assert!(house_control_action(&mut sim, &rules, None, kind, "99"));
            assert_eq!(
                sim.state_hash(),
                hash,
                "native null-House action succeeds without writes"
            );
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng
            );
        }
    }

    let mut sim = Simulation::new();
    assert!(!house_control_action(&mut sim, &rules, None, 13, "0"));
}
