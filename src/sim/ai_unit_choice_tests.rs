use super::*;
use crate::rules::rule_policy::RulePolicy;
use crate::sim::ai_team_creation::tests::{Draws, events, index};
use crate::sim::ai_team_creation::tests::{dword, flag, native_draws};
use crate::sim::house_state::HouseState;
use crate::sim::team_script_vm::create_team;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use serde_json::Value;

#[test]
#[ignore = "slow; CI runs it"]
fn retail_infantry_choice_waits_for_the_retained_corpse_to_finish() {
    use crate::sim::world::FrameEffects;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
    let mut sim = Simulation::with_seed(0x4FF050);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    *sim.fog = crate::sim::vision::FogState::new(32, 32);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.resolve_rule_animation_lists(&rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), false, 10_000, 10));
    let registry = crate::rules::team_ai_ini::TeamAiIniRegistry::load_retail(
        &assets,
        &crate::rules::ini_parser::IniFile::from_str(""),
        sim.session.rule_policy(),
    )
    .unwrap();
    assert!(
        install_team_ai_registry(
            &mut sim.interner,
            &mut sim.team_script_vm,
            &mut sim.trigger_runtime,
            &registry,
            &rules
        )
        .is_empty()
    );

    if rules.ares_form() {
        sim.spawn_object("GAPILE", "Americans", 20, 20, 0, &rules)
            .unwrap();
    }

    let team_type = sim.interner.get("06175EFC-G").unwrap();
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
        Some(owner),
        &rules,
    )
    .unwrap();
    let mut victim = None;
    for (index, type_name) in ["E1", "E1", "E1", "GGI", "GGI", "GGI"]
        .into_iter()
        .enumerate()
    {
        let id = sim
            .spawn_object(type_name, "Americans", 8 + index as u16 * 2, 8, 0, &rules)
            .unwrap();
        victim.get_or_insert(id);
    }
    let victim = victim.unwrap();
    let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
        victim,
        100_000,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        sim.interner.intern("SA"),
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    assert_eq!(rules.warhead("SA").unwrap().inf_death, 1);
    sim.commit_noncombat_aoe_hits(&rules, None, &[hit], &mut FrameEffects::default());
    let corpse = sim.substrate.entities.get(victim).unwrap();
    assert_eq!(corpse.health.current(), 0);
    assert!(corpse.lifecycle.object_alive());
    assert!(!corpse.lifecycle.in_limbo());
    assert!(!corpse.death.is_dying());
    assert_eq!(corpse.mission_leaf.as_infantry().unwrap().doing(), 11);
    assert_eq!(
        corpse.mission.effective(),
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard)
    );
    assert!(corpse.seldom.base_defense_response.recruitable_a());
    assert!(sim.team_script_vm.team_for_member(victim).is_none());
    crate::sim::ai_base_building::update_production_choices(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.team_script_vm,
        &mut sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &rules,
        owner,
        None,
    );
    assert_eq!(
        sim.houses
            .get(&owner)
            .unwrap()
            .ai_unit_choices()
            .get(UnitChoiceKind::Infantry),
        -1,
        "the retained body still covers the GI need"
    );
    let barracks_rtti = rules.object("GAPILE").unwrap().factory_rtti();
    assert!(
        crate::sim::ai_base_building::suggest_new_object(
            &sim.houses,
            &rules,
            owner,
            barracks_rtti,
            false
        )
        .is_none()
    );

    for _ in 0..180 {
        let grid = path_grid_snapshot(&sim.path_grid).unwrap();
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
        let retained = sim
            .substrate
            .entities
            .get(victim)
            .is_some_and(|entity| entity.lifecycle.object_alive());
        let choice = sim
            .houses
            .get(&owner)
            .unwrap()
            .ai_unit_choices()
            .get(UnitChoiceKind::Infantry);
        if !retained && choice != -1 {
            assert_eq!(
                crate::sim::ai_base_building::suggest_new_object(
                    &sim.houses,
                    &rules,
                    owner,
                    barracks_rtti,
                    false
                )
                .map(|object| object.id.as_str()),
                Some("E1"),
                "the barracks now receives the replacement GI choice"
            );
            return;
        }
        if retained {
            assert_eq!(choice, -1, "no replacement while the body remains");
        }
    }
    panic!("the physical GI Die1 sequence must retire and permit its replacement");
}

#[test]
fn a_class_no_team_needs_still_draws_once() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::team_ai_ini::TeamAiIniRegistry;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n\
         [AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=100\n",
    ))
    .expect("minimal rules");
    let aimd = IniFile::from_str(
        "[TeamTypes]\n0=TT\n[TT]\nScript=S\nTaskForce=F\n\
         [ScriptTypes]\n0=S\n[S]\n0=5,1\n\
         [TaskForces]\n0=F\n[F]\n0=2,E1\n",
    );
    let registry = TeamAiIniRegistry::from_sources(
        &aimd,
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    let mut sim = Simulation::with_seed(0x4FF210);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );
    let owner = sim.interner.intern("Computer");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    let team_type = sim.interner.get("TT").expect("TT interned");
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
        Some(owner),
        &rules,
    )
    .expect("no Max= limit");
    let mut expected = sim.scenario_rng.clone();

    if rules.ares_form() {
        expected.next_range_i32_inclusive(0, 99);
    } else {
        expected.next_range_i32_inclusive(0, 0x7FFF_FFFE);
    }

    choose(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.team_script_vm,
        &mut sim.houses,
        &sim.trigger_runtime,
        &rules,
        owner,
        UnitChoiceKind::Aircraft,
    );

    assert_eq!(
        sim.houses[&owner]
            .ai_unit_choices()
            .get(UnitChoiceKind::Aircraft),
        -1
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected.logical_state(),
        "one draw"
    );
}



#[test]
fn ares_the_choice_draws_a_percent() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let candidates = [
        Candidate {
            index: 4,
            need: 1,
            earliest: 10,
        },
        Candidate {
            index: 7,
            need: 2,
            earliest: 20,
        },
    ];
    for (roll, choice) in [(49, 4), (50, 7)] {
        let mut asked = Vec::new();
        let mut draws = [roll, 0].into_iter();
        let picked = pick(&candidates, 50, true, |low, high| {
            asked.push((low, high));
            draws.next().unwrap()
        });
        assert_eq!(picked, Some(choice), "draw {roll}");
        assert_eq!(asked[0], (0, 99));
    }
    let facts = HarvesterFacts {
        harvester: Some((7, -1)),
        refinery: Some(None),
        gatherers: 0,
        destinations: 1,
        harvesters_per_refinery: 2,
        slave_miners: 0,
        current_iq: 5,
        iq_harvester: 0,
        no_ore: false,
        human: false,
        tech_level: 10,
    };
    assert_eq!(harvester_decision(&facts, true), Some(7));
}

#[test]
fn a_saved_state_without_the_naval_slot_loads_as_none() {
    let choices: HouseAiUnitChoices =
        serde_json::from_str(r#"{"unit":0,"infantry":-1,"aircraft":-1}"#).unwrap();
    assert_eq!(choices.get(UnitChoiceKind::Unit), 0);
    assert_eq!(choices.get(UnitChoiceKind::NavalUnit), -1);
    let round_trip: HouseAiUnitChoices =
        serde_json::from_str(&serde_json::to_string(&choices).unwrap()).unwrap();
    assert_eq!(round_trip, choices);
    let mut restarted = choices;
    restarted.set(UnitChoiceKind::NavalUnit, 1);
    restarted.clear_all();
    assert_eq!(restarted.get(UnitChoiceKind::Unit), -1);
    assert_eq!(
        restarted.get(UnitChoiceKind::NavalUnit),
        1,
        "native restart preserves an unconsumed naval choice"
    );
}

#[test]
fn naval_choice_runs_the_shared_harvester_branch_without_a_shipyard() {
    use crate::rules::ini_parser::IniFile;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nDisableParallelAIQueues=no\nHarvesterUnit=SHIP\n\
         AISlaveMinerNumber=1,1,1\n\
         [IQ]\nHarvester=0\n[Countries]\n0=AI\n[AI]\nSide=GDI\n\
         [VehicleTypes]\n0=SHIP\n[SHIP]\nOwner=AI\nNaval=yes\nTechLevel=1\n",
    ))
    .unwrap();
    assert!(
        rules.npatch(),
        "the fixture's NPatch key turns the switch on"
    );
    let mut sim = Simulation::with_seed(39);
    let owner = sim.interner.intern("AI");
    sim.houses
        .register(HouseState::new(owner, 0, Some(owner), false, 1_000, 10));
    crate::sim::ai_base_building::update_production_choices(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.team_script_vm,
        &mut sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &rules,
        owner,
        None,
    );
    let choices = sim.houses[&owner].ai_unit_choices();
    assert_eq!(choices.get(UnitChoiceKind::Unit), -1);
    assert_eq!(choices.get(UnitChoiceKind::NavalUnit), 0);
}
