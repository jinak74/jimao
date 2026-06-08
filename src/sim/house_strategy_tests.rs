use super::*;
use std::collections::BTreeSet;

use crate::map::houses::HouseAllianceMap;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseStrategyEmergencyState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::timer::CdTimer;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::append_house_base_building_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use serde_json::Value;

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn cell(value: &Value) -> (u16, u16) {
    (int(&value[0]) as u16, int(&value[1]) as u16)
}

fn events<'a>(row: &'a Value, kind: &str) -> Vec<&'a Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == kind)
        .collect()
}

fn rules() -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=FOOT\n[VehicleTypes]\n0=WHEELS\n[AircraftTypes]\n0=WINGS\n\
         [BuildingTypes]\n0=FACTORY\n1=PLAIN\n\
         [FACTORY]\nFactory=UnitType\n[PLAIN]\n[FOOT]\n[WHEELS]\n[WINGS]\n",
    ))
    .unwrap();
    for building in ["FACTORY", "PLAIN"] {
        rules.set_buildup_control_for_test(building, [0, 17, 3]);
    }
    rules
}

fn houses(game_mode_nonzero: bool, count: usize) -> (Simulation, Vec<InternedId>) {
    let mut sim = Simulation::new();
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(game_mode_nonzero),
    );
    let names: Vec<InternedId> = (0..count)
        .map(|index| sim.interner.intern(&format!("H{index}")))
        .collect();
    for &name in &names {
        sim.houses
            .register(HouseState::new(name, 0, None, false, 0, 10));
    }
    sim.houses.reorder_for_test(&names);
    (sim, names)
}

fn spawn(
    sim: &mut Simulation,
    owner: InternedId,
    type_id: &str,
    category: EntityCategory,
    health: i32,
) -> u64 {
    let id = sim.next_stable_object_id();
    let type_ref = sim.interner.intern(type_id);
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        id,
        10,
        10,
        0,
        0,
        owner,
        Health::new(health),
        type_ref,
        category,
        0,
        5,
        false,
    );
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(true);
    sim.substrate.entities.insert(entity);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, id + 1);
    id
}

fn spawn_building(
    sim: &mut Simulation,
    owner: InternedId,
    type_id: &str,
    health: i32,
    limbo: bool,
) -> u64 {
    let id = spawn(sim, owner, type_id, EntityCategory::Structure, health);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .lifecycle
        .set_in_limbo_for_test(limbo);
    append_house_base_building_for_test(&sim.substrate, &mut sim.houses, id);
    id
}

fn selling(sim: &Simulation, id: u64) -> bool {
    sim.substrate.entities.get(id).unwrap().building_down()
}

#[test]
fn post_map_ai_hate_delays_defer_enemy_selection_across_save_load() {
    let ini = IniFile::from_str("[General]\nAIHateDelays=30,50,70\n");
    let rules = RuleSet::from_ini(&ini).unwrap();
    let overlays = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let finalize = |sim: &mut Simulation, owner| {
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_base_center_for_test(Some((10, 10)));
        sim.session.set_binary_frame_for_test(100);
        sim.finalize_scenario_post_map(crate::sim::scenario_post_map::ScenarioPostMapInput {
            map_width: 32,
            map_height: 32,
            fill_silos: false,
            rules: &rules,
            construction_rules: crate::rules::rule_policy::RulePolicy::stock_campaign(),
            overlay_registry: &overlays,
            house_roster: &crate::map::houses::HouseRoster::default(),
            skirmish_session: None,
            campaign_map: None,
            stage_home_global: None,
        })
        .unwrap();
    };

    let (mut campaign, campaign_houses) = houses(false, 2);
    let campaign_owner = campaign_houses[0];
    finalize(&mut campaign, campaign_owner);
    assert_eq!(
        campaign.houses[&campaign_owner]
            .enemy_search_timer()
            .duration(),
        0
    );

    let (mut custom, custom_houses) = houses(false, 2);
    let custom_owner = custom_houses[0];
    let policy = RulePolicy::stock_campaign().with_runs_ai_strategy(true);
    custom
        .session
        .install_admission(ScenarioGameMode::Campaign, None, policy);
    finalize(&mut custom, custom_owner);
    assert_eq!(
        custom.houses[&custom_owner].enemy_search_timer().duration(),
        50
    );
    custom.session.set_binary_frame_for_test(150);
    pick_enemy(
        &custom.interner,
        &custom.session,
        &custom.house_alliances,
        &mut custom.houses,
        custom_owner,
        rules.ares_form(),
        false,
    );
    assert_eq!(
        custom.houses[&custom_owner].enemy_house(),
        Some(custom_houses[1])
    );

    let (mut sim, names) = houses(true, 2);
    let owner = names[0];
    finalize(&mut sim, owner);
    sim.session.set_binary_frame_for_test(149);
    pick_enemy(
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &mut sim.houses,
        owner,
        rules.ares_form(),
        false,
    );
    assert_eq!(sim.houses[&owner].enemy_house(), None);

    *sim.scenario_rng = SimRng::new(0);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "hate-delay", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    assert_eq!(restored.state_hash(), sim.state_hash());
    restored.session.set_binary_frame_for_test(150);
    pick_enemy(
        &restored.interner,
        &restored.session,
        &restored.house_alliances,
        &mut restored.houses,
        owner,
        rules.ares_form(),
        false,
    );
    assert_eq!(restored.houses[&owner].enemy_house(), Some(names[1]));
}

#[test]
fn an_ai_never_picks_a_defeated_observer_for_its_enemy() {
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let (mut sim, names) = houses(true, 3);
    let (observer, ai, player) = (names[0], names[1], names[2]);
    sim.houses
        .get_mut(&observer)
        .unwrap()
        .set_is_defeated_for_test(true);
    sim.houses
        .get_mut(&ai)
        .unwrap()
        .set_base_center_for_test(Some((10, 10)));
    sim.session.set_binary_frame_for_test(100);
    pick_enemy(
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &mut sim.houses,
        ai,
        rules.ares_form(),
        false,
    );
    assert_eq!(sim.houses[&ai].enemy_house(), Some(player));
}

fn house(name: InternedId, side: i32) -> HouseState {
    HouseState::new(name, side, None, false, 0, 10)
}

#[test]
fn gsi_04_05_update_anger_nodes_wraps_and_selects_first_positive_eligible_peer() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let allied = interner.intern("ALLIED");
    let defeated = interner.intern("DEFEATED");
    let missing = interner.intern("MISSING");
    let second = interner.intern("SECOND");
    let first = interner.intern("FIRST");
    let unregistered = interner.intern("UNREGISTERED");
    assert!(
        second < first,
        "fixture intern order must oppose the equal-score House order"
    );
    let mut defeated_house = house(defeated, 2);
    defeated_house.set_is_defeated_for_test(true);
    let mut houses = [
        house(owner, 0),
        house(allied, 1),
        defeated_house,
        house(first, 3),
        house(second, 4),
    ]
    .into_iter()
    .collect::<crate::sim::houses::Houses>();
    let alliances = HouseAlliances::new(HouseAllianceMap::from([(
        "OWNER".to_string(),
        BTreeSet::from(["ALLIED".to_string()]),
    )]));
    {
        let anger = houses.get_mut(&owner).unwrap().grudge_scores_mut_for_test();
        anger.insert(allied, 99);
        anger.insert(defeated, 98);
        anger.insert(missing, 97);
        anger.insert(first, 7);
        anger.insert(second, 7);
    }

    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        first,
        0,
        RulePolicy::stock_multiplayer(),
        false,
        false,
    );
    assert_eq!(houses[&owner].enemy_house(), Some(first));

    houses
        .get_mut(&owner)
        .unwrap()
        .set_enemy_house_for_test(None);
    let missing_score = houses[&owner].grudge_scores()[&missing];
    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        missing,
        5,
        RulePolicy::stock_multiplayer(),
        false,
        false,
    );
    assert_eq!(houses[&owner].grudge_scores()[&missing], missing_score);
    assert_eq!(
        houses[&owner].enemy_house(),
        Some(first),
        "a rejected in-order null peer still triggers the full ordered rescan"
    );

    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(first, i32::MAX);
    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(second, 1);
    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        first,
        1,
        RulePolicy::stock_multiplayer(),
        false,
        false,
    );
    assert_eq!(houses[&owner].grudge_scores()[&first], i32::MIN);
    assert_eq!(houses[&owner].enemy_house(), Some(second));

    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        unregistered,
        5,
        RulePolicy::stock_multiplayer(),
        false,
        false,
    );
    assert!(!houses[&owner].grudge_scores().contains_key(&unregistered));
    assert_eq!(houses[&owner].enemy_house(), Some(second));
    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(second, 0);
    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        owner,
        5,
        RulePolicy::stock_multiplayer(),
        false,
        false,
    );
    assert!(!houses[&owner].grudge_scores().contains_key(&owner));
    assert_eq!(houses[&owner].enemy_house(), None);
}

#[test]
fn ares_passive_peer_takes_no_anger_outside_a_campaign() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let passive = interner.intern("PASSIVE");
    let enemy = interner.intern("ENEMY");
    let mut passive_house = house(passive, 1);
    passive_house.set_multiplay_passive_for_test(true);
    let mut houses = [house(owner, 0), passive_house, house(enemy, 2)]
        .into_iter()
        .collect::<crate::sim::houses::Houses>();
    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(enemy, 3);
    let alliances = HouseAlliances::default();
    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        passive,
        9,
        RulePolicy::stock_multiplayer(),
        true,
        false,
    );
    assert!(!houses[&owner].grudge_scores().contains_key(&passive));
    assert_eq!(houses[&owner].enemy_house(), Some(enemy));
    update_anger_nodes(
        &mut houses,
        &alliances,
        &interner,
        owner,
        passive,
        9,
        RulePolicy::stock_campaign(),
        true,
        false,
    );
    assert_eq!(houses[&owner].grudge_scores().get(&passive), Some(&9));
    assert_eq!(houses[&owner].enemy_house(), Some(passive));
}

#[test]
fn gsi_04_05_sparse_zero_updates_preserve_representation_and_rescan() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let first = interner.intern("FIRST");
    let second = interner.intern("SECOND");
    let mut houses = [house(owner, 0), house(first, 1), house(second, 2)]
        .into_iter()
        .collect::<crate::sim::houses::Houses>();
    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(second, 5);
    houses
        .get_mut(&owner)
        .unwrap()
        .set_enemy_house_for_test(Some(first));

    update_anger_nodes(
        &mut houses,
        &HouseAlliances::default(),
        &interner,
        owner,
        first,
        0,
        RulePolicy::stock_multiplayer(),
        false,
        false,
    );
    assert!(!houses[&owner].grudge_scores().contains_key(&first));
    assert_eq!(houses[&owner].enemy_house(), Some(second));

    houses
        .get_mut(&owner)
        .unwrap()
        .grudge_scores_mut_for_test()
        .insert(first, 5);
    houses
        .get_mut(&owner)
        .unwrap()
        .set_enemy_house_for_test(None);
    update_anger_nodes(
        &mut houses,
        &HouseAlliances::default(),
        &interner,
        owner,
        first,
        -5,
        RulePolicy::stock_multiplayer(),
        false,
        false,
    );
    assert_eq!(houses[&owner].grudge_scores().get(&first), Some(&0));
    assert_eq!(houses[&owner].enemy_house(), Some(second));
}

#[test]
fn gsi_04_05_anger_decay_uses_signed_frame_boundaries_and_strict_score_gate() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let minimum = interner.intern("MINIMUM");
    let zero = interner.intern("ZERO");
    let one = interner.intern("ONE");
    let two = interner.intern("TWO");
    let house_order = [owner, minimum, zero, one, two];
    let mut base = house(owner, 0);
    base.grudge_scores_mut_for_test().insert(minimum, i32::MIN);
    base.grudge_scores_mut_for_test().insert(zero, 0);
    base.grudge_scores_mut_for_test().insert(one, 1);
    base.grudge_scores_mut_for_test().insert(two, 2);

    for frame in [99, 101] {
        let mut unchanged = base.clone();
        unchanged.decay_anger_scores(&house_order, frame);
        assert_eq!(unchanged.grudge_scores(), base.grudge_scores());
    }
    for frame in [100, -100, 0] {
        let mut decayed = base.clone();
        decayed.decay_anger_scores(&house_order, frame);
        assert_eq!(decayed.grudge_scores()[&minimum], i32::MIN);
        assert_eq!(decayed.grudge_scores()[&zero], 0);
        assert_eq!(decayed.grudge_scores()[&one], 1);
        assert_eq!(decayed.grudge_scores()[&two], 1);
    }
}

#[test]
fn gsi_04_05_anger_decay_does_not_reselect_enemy() {
    let mut interner = StringInterner::new();
    let owner = interner.intern("OWNER");
    let selected = interner.intern("SELECTED");
    let stronger = interner.intern("STRONGER");
    let house_order = [owner, selected, stronger];
    let mut owner_house = house(owner, 0);
    owner_house.grudge_scores_mut_for_test().insert(selected, 2);
    owner_house.grudge_scores_mut_for_test().insert(stronger, 5);
    owner_house.set_enemy_house_for_test(Some(selected));

    owner_house.decay_anger_scores(&house_order, 100);

    assert_eq!(owner_house.grudge_scores()[&selected], 1);
    assert_eq!(owner_house.grudge_scores()[&stronger], 4);
    assert_eq!(owner_house.enemy_house(), Some(selected));
}

#[test]
fn all_to_hunt_override_is_persistent_and_follows_designated_enemy() {
    let owner = InternedId::from_index(1);
    let first_enemy = InternedId::from_index(2);
    let second_enemy = InternedId::from_index(3);
    let bystander = InternedId::from_index(4);
    let mut house = HouseState::new(owner, 0, None, false, 0, 10);

    house.set_enemy_house_for_test(Some(first_enemy));
    assert_eq!(all_to_hunt_score_override(&house, bystander), None);

    house.strategy_emergency_mut().set_all_to_hunt_bias();
    assert_eq!(all_to_hunt_score_override(&house, first_enemy), None);
    assert_eq!(all_to_hunt_score_override(&house, bystander), Some(1));

    house.set_enemy_house_for_test(Some(second_enemy));
    assert_eq!(all_to_hunt_score_override(&house, first_enemy), Some(1));
    assert_eq!(all_to_hunt_score_override(&house, second_enemy), None);

    house.set_enemy_house_for_test(None);
    assert_eq!(all_to_hunt_score_override(&house, bystander), None);
    assert!(house.strategy_emergency().all_to_hunt_bias());
}

fn last_legs_fixture(general: &str) -> (Simulation, RuleSet, InternedId, u64) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n{general}\n[InfantryTypes]\n0=FOOT\n[VehicleTypes]\n0=WHEELS\n\
         [AircraftTypes]\n0=WINGS\n[BuildingTypes]\n0=PLAIN\n\
         [PLAIN]\n[FOOT]\n[WHEELS]\n[WINGS]\n"
    )))
    .unwrap();
    rules.set_buildup_control_for_test("PLAIN", [0, 17, 3]);
    let (mut sim, names) = houses(true, 1);
    let owner = names[0];
    let plain = spawn_building(&mut sim, owner, "PLAIN", 1000, false);
    let house = sim.houses.get_mut(&owner).unwrap();
    house.tracking_mut_for_test().set_buildings_for_test(1);

    house.tracking_mut_for_test().set_economy_for_test(1, 1, 0);
    house.economy_mut().set_credits_for_test(1000);
    sim.session.set_binary_frame_for_test(1000);
    (sim, rules, owner, plain)
}

fn last_legs_pass(sim: &mut Simulation, rules: &RuleSet, owner: InternedId) {
    building_strategy(
        sim,
        rules,
        owner,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
}

#[test]
fn ai_last_legs_switches_gate_the_sale_and_the_hunt() {
    let (mut sim, rules, owner, plain) = last_legs_fixture("AIFireSale=no");
    last_legs_pass(&mut sim, &rules, owner);
    assert!(!selling(&sim, plain), "AIFireSale=no");
    assert!(sim.houses[&owner].strategy_emergency().all_to_hunt_bias());
    assert_eq!(
        sim.houses[&owner]
            .strategy_emergency()
            .ai_fire_sale_delay_timer(),
        None,
        "the switched-off sale never arms its delay"
    );

    let (mut sim, rules, owner, plain) = last_legs_fixture("AIAllToHunt=no");
    last_legs_pass(&mut sim, &rules, owner);
    assert!(selling(&sim, plain), "AIAllToHunt=no keeps the sale");
    assert!(!sim.houses[&owner].strategy_emergency().all_to_hunt_bias());
}

#[test]
fn ai_fire_sale_delay_defers_only_the_sale() {
    let (mut sim, rules, owner, plain) = last_legs_fixture("AIFireSaleDelay=100");
    last_legs_pass(&mut sim, &rules, owner);
    assert!(!selling(&sim, plain), "armed at frame 1000");
    assert!(sim.houses[&owner].strategy_emergency().all_to_hunt_bias());
    assert_eq!(
        sim.houses[&owner]
            .strategy_emergency()
            .ai_fire_sale_delay_timer(),
        Some(CdTimer::started(1000, 100))
    );
    let restored: HouseState = serde_json::from_value(
        serde_json::to_value(&sim.houses[&owner]).expect("house serializes"),
    )
    .expect("house restores");
    assert_eq!(
        restored.strategy_emergency().ai_fire_sale_delay_timer(),
        Some(CdTimer::started(1000, 100)),
        "the armed timer persists"
    );

    sim.session.set_binary_frame_for_test(1099);
    last_legs_pass(&mut sim, &rules, owner);
    assert!(!selling(&sim, plain), "one frame early");

    sim.session.set_binary_frame_for_test(1100);
    last_legs_pass(&mut sim, &rules, owner);
    assert!(selling(&sim, plain), "timer completed");
}

#[test]
fn non_bincode_missing_house_field_uses_native_constructor_defaults() {
    let owner = InternedId::from_index(1);
    let house = HouseState::new(owner, 0, None, false, 0, 10);
    let mut value = serde_json::to_value(house).expect("HouseState serializes to JSON");
    let object = value.as_object_mut().expect("HouseState JSON is an object");
    object.remove("strategy_emergency");
    object.remove("strategy_timer");

    let restored: HouseState =
        serde_json::from_value(value).expect("serde default fills the absent field");
    assert_eq!(
        *restored.strategy_emergency(),
        HouseStrategyEmergencyState::default()
    );
    assert_eq!(restored.strategy_emergency().mode(), 0);
    assert!(!restored.strategy_emergency().all_to_hunt_bias());
    assert_eq!(
        restored.strategy_emergency().last_building_attack_frame(),
        0
    );
    assert_eq!(
        *restored.strategy_timer(),
        crate::sim::house_state::strategy_timer_at_construction()
    );
}

fn houses_with_bases() -> (Simulation, Vec<InternedId>) {
    let (mut sim, names) = houses(true, 3);
    for (&name, cell) in names.iter().zip([(100, 100), (20, 20), (25, 20)]) {
        sim.houses
            .get_mut(&name)
            .unwrap()
            .set_base_center_for_test(Some(cell));
    }
    (sim, names)
}

#[test]
fn ai_nearest_enemy_key_reads_off_by_default() {
    let off = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    assert!(!off.general.ai_nearest_enemy);
    let on = RuleSet::from_ini(&IniFile::from_str("[General]\nAINearestEnemy=yes\n")).unwrap();
    assert!(on.general.ai_nearest_enemy);
}

#[test]
fn ai_nearest_enemy_search_picks_the_nearest_base_instead_of_the_first_house() {
    for (nearest, expected) in [(false, 0), (true, 2)] {
        let (mut sim, names) = houses_with_bases();
        pick_enemy(
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &mut sim.houses,
            names[1],
            false,
            nearest,
        );
        assert_eq!(
            sim.houses[&names[1]].enemy_house(),
            Some(names[expected]),
            "AINearestEnemy={nearest}"
        );
    }
}

#[test]
fn ai_nearest_enemy_breaks_equal_anger_by_distance_and_keeps_higher_anger() {
    let (mut sim, names) = houses_with_bases();
    let owner = names[1];
    {
        let anger = sim
            .houses
            .get_mut(&owner)
            .unwrap()
            .grudge_scores_mut_for_test();
        anger.insert(names[0], 1);
        anger.insert(names[2], 1);
    }
    let rescan = |sim: &mut Simulation, peer, delta, nearest| {
        update_anger_nodes(
            &mut sim.houses,
            &sim.house_alliances,
            &sim.interner,
            owner,
            peer,
            delta,
            sim.session.rule_policy(),
            false,
            nearest,
        );
        sim.houses[&owner].enemy_house()
    };
    assert_eq!(rescan(&mut sim, names[0], 0, false), Some(names[0]));
    assert_eq!(rescan(&mut sim, names[0], 0, true), Some(names[2]));
    assert_eq!(rescan(&mut sim, names[0], 5, true), Some(names[0]));
}
