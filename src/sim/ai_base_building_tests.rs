use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::power_system::PowerState;
use crate::sim::rng::SimRng;
use crate::sim::world::install_session_admission;
use serde_json::Value;

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn rules(advanced_prerequisite: &str) -> RuleSet {
    let text = format!(
        "[General]\nWallTower=WALLTOWER\nGDIPowerPlant=GPOWER\nNodRegularPower=NPOWER\n\
         NodAdvancedPower=NAPOWER\nThirdPowerPlant=TPOWER\nAIAlternateProductionCreditCutoff=2000\n\
         AIPickWallDefensePercent=30,50,70\n\
         [AI]\nBuildConst=YARD\nBuildBarracks=BARRA,BARRB\nBuildWeapons=WEAPA,WEAPB\n\
         ConcreteWalls=WALL\n\
         [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=GPOWER\n1=NPOWER\n2=NAPOWER\n3=TPOWER\n4=YARD\n5=DRAINER\n\
         6=WALLTOWER\n7=DOCK\n8=PLAIN\n9=BARRA\n10=BARRB\n11=WEAPA\n12=WEAPB\n\
         13=WALL\n14=GUARDED\n\
         [GPOWER]\nPower=100\n[NPOWER]\nPower=100\n[NAPOWER]\nPower=200\n{advanced_prerequisite}\n\
         [TPOWER]\nPower=100\n[YARD]\nConstructionYard=yes\nPower=-50\n[DRAINER]\nPower=-50\n\
         [WALLTOWER]\n[DOCK]\nNaval=yes\n[PLAIN]\n[BARRA]\n[BARRB]\n[WEAPA]\n[WEAPB]\n\
         [WALL]\nWall=yes\n[GUARDED]\nStrength=500\nProtectWithWall=yes\n"
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&text),
        &IniFile::from_str("[GUARDED]\nFoundation=2x2\n"),
    )
    .unwrap()
}

fn computer_house(game_mode_nonzero: bool) -> (Simulation, InternedId) {
    let mut sim = Simulation::new();
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(game_mode_nonzero),
    );
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 10_000, 10));
    (sim, owner)
}

#[test]
fn managed_ai_base_controls_reservation_and_production_together() {
    use crate::sim::scenario_session::ScenarioGameMode;

    let campaign = ScenarioGameMode::from_game_mode(0);
    let skirmish = ScenarioGameMode::from_game_mode(5);
    let campaign_rules = campaign.stock_rule_policy(None);
    let rules = rules("");
    let building = rules.object("PLAIN").unwrap();
    for (mode, policy, site_admitted, production_mode) in [
        (campaign, campaign_rules, true, 0),
        (skirmish, skirmish.stock_rule_policy(None), false, 2),
        (
            campaign,
            campaign_rules.with_uses_managed_ai_base(true),
            false,
            2,
        ),
        (campaign, campaign_rules.with_uses_ai_economy(true), true, 0),
    ] {
        let (mut sim, owner) = computer_house(false);
        install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, None, policy);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .set_credits_for_test(0);

        assert_eq!(
            reserved_near(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.base_reservations,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &rules,
                owner,
                building,
                (20, 20)
            ),
            site_admitted,
        );
        economy_state_machine(
            &sim.interner,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.houses,
            &sim.power_states,
            &rules,
            owner,
            true,
        );
        assert_eq!(sim.houses[&owner].ai_production().mode(), production_mode);
    }
}

fn expect_draws(sim: &mut Simulation, draws: &[&Value], low: i32, high: i32) -> SimRng {
    if let Some(first) = draws.first() {
        *sim.scenario_rng = SimRng::answering(low, high, int(&first[4]) as i32);
    }
    let mut expected = (*sim.scenario_rng).clone();
    for draw in draws {
        assert_eq!(
            [int(&draw[1]), int(&draw[2]), int(&draw[3])],
            [0x218, i64::from(low), i64::from(high)]
        );
        expected.next_range_i32_inclusive(low, high);
    }
    expected
}

#[test]
fn retail_building_types_set_no_cloak_generator_or_upgrade() {
    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_rulesmd_rules().expect("retail rulesmd.ini");
    assert!(rules.building_ids.len() > 100);
    for name in &rules.building_ids {
        let ty = rules.object(name).unwrap();
        assert!(!ty.cloak_generator, "{name}");
        assert!(
            ini.section(name)
                .is_none_or(|section| section.get_for_test("PowersUpBuilding").is_none()),
            "{name}"
        );
    }
}

#[test]
fn retail_walls_by_difficulty_and_side() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    assert_eq!(rules.general.ai_pick_wall_defense_percent, [50, 25, 10]);
    assert_eq!(rules.concrete_wall_types, ["GAWALL", "NAWALL", "GAFWLL"]);
    for (side, name) in [(0, "GAWALL"), (1, "NAWALL"), (2, "GAFWLL")] {
        assert_eq!(
            wall_type(&rules, side),
            rules.building_type_index(name).unwrap(),
            "side {side}"
        );
    }
}

const EXIT_RULES: &str = "[General]\nAIAlternateProductionCreditCutoff=2000\n\
    MaximumBuildingPlacementFailures=2\n\
    [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n0=TANK\n\
    [BuildingTypes]\n0=YARD\n1=PLAIN\n\
    [YARD]\nStrength=1000\nConstructionYard=yes\n\
    [PLAIN]\nStrength=1000\n\
    [TANK]\nStrength=300\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
    [Clear]\nBuildable=yes\n";

fn exit_fixture() -> (Simulation, RuleSet, InternedId, u64, u64) {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(EXIT_RULES),
        &IniFile::from_str("[YARD]\nFoundation=2x2\n[PLAIN]\nFoundation=2x2\n"),
    )
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("AIHouse");
    let country = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 10_000, 10));
    let yard = sim
        .spawn_object("YARD", "AIHouse", 12, 12, 0, &rules)
        .unwrap();
    let plain = rules.building_type_index("PLAIN").unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
        type_or_control: plain,
        packed_cell: pack_base_plan_cell(16, 16),
        filled: false,
        retry_count: 0,
    }]);
    for (x, y) in [(16, 16), (17, 16), (16, 17), (17, 17)] {
        sim.substrate
            .base_reservations
            .reserve(sim.resolved_terrain.as_ref(), x, y, 0);
    }
    let product = sim
        .construct_object_limbo_at_height(
            "PLAIN",
            "AIHouse",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    (sim, rules, owner, yard, product)
}

fn node_state(sim: &Simulation, owner: InternedId) -> Vec<((i16, i16), i32)> {
    sim.houses[&owner]
        .base_plan()
        .nodes()
        .iter()
        .map(|node| (unpack_base_plan_cell(node.packed_cell), node.retry_count))
        .collect()
}

#[test]
fn a_computer_yard_places_its_building_on_the_node_cell() {
    let (mut sim, rules, owner, yard, product) = exit_fixture();
    let plain = rules.building_type_index("PLAIN").unwrap();
    let house = sim.houses.get_mut(&owner).unwrap();
    house.economy_mut().set_credits_for_test(100);
    house.ai_production_mut().set_for_test(0, plain, true);

    let exit = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(exit, BuildingExit::Placed);
    let building = sim.substrate.entities.get(product).unwrap();
    assert!(!building.lifecycle.in_limbo());
    assert_eq!((building.position.rx(), building.position.ry()), (16, 16));
    assert!(building.building_up(), "the placed building builds up");
    let house = &sim.houses[&owner];

    assert_eq!(house.ai_production().mode(), 2);
    assert_eq!(house.ai_production().building_choice(), -1);
    assert_eq!(node_state(&sim, owner), [((16, 16), 0)]);
}


#[test]
fn a_unit_of_the_house_on_the_site_makes_the_yard_try_later() {
    let (mut sim, rules, owner, yard, product) = exit_fixture();
    let tank = sim
        .spawn_object("TANK", "AIHouse", 17, 17, 0, &rules)
        .unwrap();

    for count in 1..=2 {
        let exit = exit_building(
            &mut sim,
            &rules,
            yard,
            product,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(exit, BuildingExit::TryLater);
        assert!(
            sim.substrate
                .entities
                .get(product)
                .unwrap()
                .lifecycle
                .in_limbo()
        );
        assert_eq!(node_state(&sim, owner), [((16, 16), count)]);
    }
    assert!(sim.substrate.entities.get(tank).is_some());
    let mut retained = sim.clone();
    install_session_admission(
        &mut retained.session,
        &mut retained.mapgen_rng,
        crate::sim::scenario_session::ScenarioGameMode::Skirmish,
        None,
        sim.session
            .rule_policy()
            .with_ai_base(crate::rules::rule_policy::AiBasePolicy::RetainAuthoredNodes),
    );
    assert_eq!(
        exit_building(
            &mut retained,
            &rules,
            yard,
            product,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        BuildingExit::TryLater
    );
    assert_eq!(node_state(&retained, owner), [((16, 16), 3)]);

    let exit = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(exit, BuildingExit::TryLater);
    assert!(node_state(&sim, owner).is_empty());
}

#[test]
fn an_enemy_on_the_site_fails_the_exit_and_the_node_forgets_its_cell() {
    let (mut sim, rules, owner, yard, product) = exit_fixture();
    let enemy = sim.interner.intern("Enemy");
    sim.houses
        .register(HouseState::new(enemy, 1, None, false, 10_000, 10));
    sim.spawn_object("TANK", "Enemy", 16, 16, 0, &rules)
        .unwrap();

    let exit = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(exit, BuildingExit::Failed);
    assert!(
        sim.substrate
            .entities
            .get(product)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert_eq!(node_state(&sim, owner), [((0, 0), 0)]);
}

#[test]
fn a_human_yard_places_nothing() {
    let (mut sim, rules, owner, yard, product) = exit_fixture();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_is_human_for_test(true);

    let exit = exit_building(
        &mut sim,
        &rules,
        yard,
        product,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(exit, BuildingExit::Failed);
    assert!(
        sim.substrate
            .entities
            .get(product)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert_eq!(node_state(&sim, owner), [((16, 16), 0)]);
}

#[test]
fn a_naval_producer_reads_its_own_vehicle_choice() {

    let unit_type_rtti = 40;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[VehicleTypes]\n0=U\n1=SHIP\n[General]\n\
         DisableParallelAIQueues=no\n[U]\n[SHIP]\nNaval=yes\n",
    ))
    .unwrap();
    assert!(
        rules.npatch(),
        "the fixture's NPatch key turns the switch on"
    );
    let mut sim = Simulation::with_seed(37);
    let owner = sim.interner.intern("AI");
    let mut house = HouseState::new(owner, 0, None, false, 1000, 10);
    house.ai_unit_choices_mut().set(UnitChoiceKind::Unit, 0);
    house
        .ai_unit_choices_mut()
        .set(UnitChoiceKind::NavalUnit, 1);
    sim.houses.register(house);

    assert_eq!(
        suggest_new_object(&sim.houses, &rules, owner, unit_type_rtti, false)
            .map(|object| object.id.as_str()),
        Some("U"),
        "a land producer keeps the land channel"
    );
    let naval = suggest_new_object(&sim.houses, &rules, owner, unit_type_rtti, true)
        .map(|object| object.id.as_str());
    assert_eq!(
        naval,
        Some("SHIP"),
        "the NPatch game's naval producer reads its own channel"
    );
}

#[test]
fn ares_power_plants_fall_back_to_the_first_candidate_without_a_draw() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Greece\n[Greece]\nAI.PowerPlants=NAAPWR,NAPOWR\n\
         [BuildingTypes]\n0=GAPOWR\n1=NAAPWR\n2=NAPOWR\n3=RADAR\n\
         [GAPOWR]\n[NAAPWR]\n[NAPOWR]\n[RADAR]\nPower=-50\n\
         [General]\nGDIPowerPlant=GAPOWR\n",
    ))
    .expect("country power plant rules");
    let mut sim = Simulation::new();
    let country = sim.interner.intern("Greece");
    let owner = sim.interner.intern("AI");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), false, 10_000, 10));
    sim.power_states
        .map_mut_for_test()
        .insert(owner, PowerState::default());
    let before = sim.scenario_rng.logical_state();
    let radar = rules.object("RADAR").expect("consumer type");
    assert_eq!(
        super::power_plant_to_splice(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.houses,
            &sim.power_states,
            &sim.trigger_runtime,
            &rules,
            owner,
            radar
        ),
        rules.building_type_index("NAAPWR"),
    );
    assert_eq!(sim.scenario_rng.logical_state(), before, "no draw");
}

#[test]
fn phobos_spare_power_puts_a_power_plant_first() {
    let (mut sim, owner) = computer_house(true);
    let mut power = PowerState::default();
    power.set_total_output_for_test(200);
    power.set_total_drain_for_test(100);
    sim.power_states.map_mut_for_test().insert(owner, power);
    for (ai, plant) in [
        ("PowerSurplus=51", None),
        ("EnablePowerSurplus=yes\nPowerSurplus=50", None),
        ("EnablePowerSurplus=yes\nPowerSurplus=51", Some("GAPOWR")),
    ] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[BuildingTypes]\n0=GAPOWR\n1=RADAR\n[GAPOWR]\nPower=200\n[RADAR]\nPower=-50\n\
             [General]\nGDIPowerPlant=GAPOWR\n[AI]\n{ai}\n"
        )))
        .expect("spare power rules");
        assert_eq!(
            rules.phobos(),
            ai.starts_with("Enable") || crate::rules::PHOBOS_ENABLED
        );
        let radar = rules.object("RADAR").expect("consumer type");
        assert_eq!(
            super::power_plant_to_splice(
                &sim.substrate.entities,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.houses,
                &sim.power_states,
                &sim.trigger_runtime,
                &rules,
                owner,
                radar
            ),
            plant.and_then(|name| rules.building_type_index(name)),
            "{ai:?}"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_retail_soviet_computer_draws_between_both_nod_plants() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let plants = &rules.general.building_types;
    assert_eq!(plants.nod_regular_power.as_deref(), Some("NAPOWR"));
    assert_eq!(plants.nod_advanced_power.as_deref(), Some("NANRCT"));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let owner = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_side_index_for_test(1);
    for (name, x) in [("NACNST", 4), ("NATECH", 12)] {
        sim.spawn_object_at_height(name, "Russians", x, 4, 0, 0, &rules)
            .unwrap_or_else(|| panic!("{name} spawns"));
    }
    sim.power_states
        .map_mut_for_test()
        .insert(owner, PowerState::default());
    *sim.scenario_rng = SimRng::answering(0, 1, 1);
    let mut expected = sim.scenario_rng.clone();
    expected.next_range_i32_inclusive(0, 1);
    let radar = rules.object("NARADR").expect("retail NARADR");
    assert_eq!(
        super::power_plant_to_splice(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.houses,
            &sim.power_states,
            &sim.trigger_runtime,
            &rules,
            owner,
            radar
        ),
        rules.building_type_index("NANRCT"),
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected.logical_state(),
        "one Randomizer(0, 1)"
    );
}
