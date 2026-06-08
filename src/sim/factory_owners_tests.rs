use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::intern::InternedId;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::FrameEffects;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::retain_process_state_for_load;

fn fixture(extra: &str) -> (Simulation, RuleSet, InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=SOURCE\n1=CHILD\n2=BUYER\n\
         [SOURCE]\nParentCountry=SOURCE\n[CHILD]\nParentCountry=SOURCE\n\
         [BUYER]\nParentCountry=BUYER\n[BuildingTypes]\n0=YARD\n1=PASS\n2=UP\n3=TARGET\n\
         [VehicleTypes]\n0=MCV\n[MCV]\nStrength=100\n\
         [YARD]\nStrength=100\nFactory=BuildingType\nUpgrades=1\n\
         [PASS]\nStrength=100\nFactoryOwners.HasAllPlans=yes\n\
         [UP]\nStrength=100\nFactoryOwners.Permanent=yes\nPowersUpBuilding=YARD\n\
         [TARGET]\nStrength=100\nFactoryOwners=SOURCE\n{extra}"
    )))
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("HUMAN");
    let country = sim.interner.intern("CHILD");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 0, 10));
    (sim, rules, owner)
}

fn construct(sim: &mut Simulation, rules: &RuleSet, ty: &str) -> u64 {
    sim.construct_object_limbo_at_height(
        ty,
        "HUMAN",
        8,
        8,
        0,
        0,
        rules,
        &mut FrameEffects::default(),
    )
    .unwrap()
}

fn list(sim: &mut Simulation, owner: InternedId, ids: Vec<u64>) {
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(ids);
}

#[test]
fn factory_country_is_initialized_from_direct_parent_and_survives_owner_transfer_and_conversion() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, owner) = fixture("");
    assert!(
        sim.houses[&owner].permanent_factory_plans().is_empty(),
        "ordinary House ctor does not read scenario INI"
    );
    let source = construct(&mut sim, &rules, "YARD");
    let expected = rules.country_index("SOURCE");
    assert_eq!(
        sim.entities()
            .get(source)
            .unwrap()
            .original_factory_country(),
        expected
    );
    let buyer = sim.interner.intern("BUYER-HOUSE");
    let country = sim.interner.intern("BUYER");
    sim.houses
        .register(HouseState::new(buyer, 0, Some(country), true, 0, 10));
    sim.substrate
        .entities
        .get_mut(source)
        .unwrap()
        .set_owner_for_test(buyer);
    assert_eq!(
        sim.entities()
            .get(source)
            .unwrap()
            .original_factory_country(),
        expected
    );
    let target = construct(&mut sim, &rules, "MCV");
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .initialize_factory_country(rules.country_index("BUYER"));
    transfer_factory_country(&mut sim.substrate.entities, source, target);
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .original_factory_country(),
        expected
    );

    sim.substrate
        .entities
        .get_mut(source)
        .unwrap()
        .initialize_factory_country(None);
    transfer_factory_country(&mut sim.substrate.entities, source, target);
    assert_eq!(
        sim.entities()
            .get(target)
            .unwrap()
            .original_factory_country(),
        None
    );
}

#[test]
fn factory_qualification_uses_one_candidate_for_both_lists_and_requires_a_matching_factory_kind() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, owner) = fixture("");
    let target = rules.object("TARGET").unwrap();
    assert!(!qualifies(
        &sim.substrate.entities,
        &sim.interner,
        &rules,
        &sim.houses[&owner],
        target
    ));
    let yard = construct(&mut sim, &rules, "YARD");
    list(&mut sim, owner, vec![yard]);
    assert!(
        qualifies(
            &sim.substrate.entities,
            &sim.interner,
            &rules,
            &sim.houses[&owner],
            target
        ),
        "suffix does not impose limbo/power gates"
    );
    let pass = construct(&mut sim, &rules, "PASS");
    list(&mut sim, owner, vec![pass]);
    assert!(
        qualifies(
            &sim.substrate.entities,
            &sim.interner,
            &rules,
            &sim.houses[&owner],
            target
        ),
        "HasAllPlans admits the base type without Factory"
    );
    list(&mut sim, owner, vec![]);
    assert!(!qualifies(
        &sim.substrate.entities,
        &sim.interner,
        &rules,
        &sim.houses[&owner],
        target
    ));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .acquire_factory_plan(rules.country_index("SOURCE").unwrap());
    assert!(qualifies(
        &sim.substrate.entities,
        &sim.interner,
        &rules,
        &sim.houses[&owner],
        target
    ));
    let (_, forbidden, _) = fixture("FactoryOwners.Forbidden=SOURCE\n");
    assert!(!qualifies(
        &sim.substrate.entities,
        &sim.interner,
        &forbidden,
        &sim.houses[&owner],
        forbidden.object("TARGET").unwrap()
    ));
}

#[test]
fn a_put_upgrade_grants_its_own_country_not_the_captured_hosts() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, _) = fixture("");
    let host = construct(&mut sim, &rules, "YARD");
    let buyer = sim.interner.intern("BUYER-HOUSE");
    let country = sim.interner.intern("BUYER");
    sim.houses
        .register(HouseState::new(buyer, 0, Some(country), true, 0, 10));
    sim.substrate
        .entities
        .get_mut(host)
        .unwrap()
        .set_owner_for_test(buyer);
    assert_eq!(
        sim.entities().get(host).unwrap().original_factory_country(),
        rules.country_index("SOURCE")
    );
    let upgrade = sim
        .construct_object_limbo_at_height(
            "UP",
            "BUYER-HOUSE",
            8,
            8,
            0,
            0,
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
    assert!(sim.try_install_building_upgrade(
        upgrade,
        host,
        &rules,
        crate::sim::world::UninitContext::new(&rules)
    ));
    assert_eq!(
        sim.houses[&buyer].permanent_factory_plans(),
        &[rules.country_index("BUYER").unwrap()]
    );
}

#[test]
fn permanent_grant_scans_all_upgrade_slots_and_persists_without_the_building() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, owner) = fixture("");
    let yard = construct(&mut sim, &rules, "YARD");
    let upgrade = sim.interner.get("UP").unwrap();
    sim.substrate
        .entities
        .get_mut(yard)
        .unwrap()
        .set_building_upgrades_for_test(0, [None, None, Some(upgrade)]);

    sim.substrate
        .entities
        .get_mut(yard)
        .unwrap()
        .building_art
        .set_actually_placed_for_test(true);
    sim.grand_opening(
        yard,
        false,
        false,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    sim.grand_opening(
        yard,
        false,
        false,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    let source = rules.country_index("SOURCE").unwrap();
    assert_eq!(sim.houses[&owner].permanent_factory_plans(), &[source]);
    list(&mut sim, owner, vec![]);
    assert!(qualifies(
        &sim.substrate.entities,
        &sim.interner,
        &rules,
        &sim.houses[&owner],
        rules.object("TARGET").unwrap()
    ));

    sim.houses
        .get_mut(&owner)
        .unwrap()
        .read_scenario_factory_plan(Some(source));
    assert_eq!(
        sim.houses[&owner].permanent_factory_plans(),
        &[source, source]
    );

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    sim.reset_planning_after_player_load();
    let before = sim.state_hash();
    let bytes = GameSnapshot::save_validated(&sim, 1, 2, "factory plans", 0);
    let mut restored = GameSnapshot::load_validated(&bytes, 1, 2, "").unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    restored.restore_after_snapshot_load().unwrap();
    validate_factory_country_references(&restored.substrate.entities, &restored.houses, &rules)
        .unwrap();
    assert_eq!(restored.state_hash(), before);
    assert_eq!(
        restored.houses[&owner].permanent_factory_plans(),
        &[source, source]
    );
    assert_eq!(
        restored
            .entities()
            .get(yard)
            .unwrap()
            .original_factory_country(),
        Some(source)
    );
    assert!(Simulation::new().houses.is_empty());
}
