use super::*;
use crate::sim::world::effective_shared_cell_dummy;

fn inviso_weapon_rules(inviso: bool, with_anim: bool) -> RuleSet {
    shooter_rules(
        if inviso {
            "Inviso=yes\n"
        } else {
            "Inviso=no\n"
        },
        if with_anim { "AnimList=PIFF\n" } else { "" },
    )
}

fn shooter_rules(projectile: &str, warhead: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "\
[Animations]\n0=PIFF\n\
[InfantryTypes]\n\n\
[VehicleTypes]\n0=SHOOTER\n1=TARGET\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[SHOOTER]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n\n\
[TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\n\n\
[GUN]\nDamage=10\nROF=20\nRange=10\nProjectile=TESTPROJ\nWarhead=TESTWH\n\n\
[TESTPROJ]\n{projectile}\n\
[TESTWH]\n{warhead}\
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .expect("shooter test rules should parse")
}

fn persistent_projectile_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\n[VehicleTypes]\n0=SHOOTER\n1=TARGET\n\n[AircraftTypes]\n\n[BuildingTypes]\n\n[SHOOTER]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n\n[TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\n\n[GUN]\nDamage=10\nROF=20\nRange=10\nSpeed=128\nProjectile=TESTPROJ\nWarhead=TESTWH\n\n[TESTPROJ]\nInviso=no\nImage=TESTBULLET\n\n[TESTWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("persistent projectile rules should parse")
}

#[test]
fn fire_admission_preserves_flat_projectile_layer_through_save_and_retirement() {
    use crate::sim::world::display_layers::DisplayLayer;
    for flat in [false, true] {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[VehicleTypes]\n0=SHOOTER\n1=TARGET\n\
                [SHOOTER]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n\
                [TARGET]\nStrength=500\nArmor=heavy\nSpeed=6\n\
                [GUN]\nDamage=10\nROF=20\nRange=10\nSpeed=128\nProjectile=TESTPROJ\nWarhead=TESTWH\n\
                [TESTPROJ]\nImage=SHOT\nROT=0\nArcing=yes\n\
                [TESTWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"),
            &IniFile::from_str(&format!("[SHOT]\nFlat={}\n", if flat { "yes" } else { "no" })),
        ).unwrap();
        assert_eq!(rules.projectile("TESTPROJ").unwrap().flat, flat);
        let mut entities = EntityStore::new();
        entities.insert(make_entity(1, "SHOOTER", 5, 5, 300));
        entities.insert(make_entity(2, "TARGET", 8, 5, 500));
        let mut interner = test_interner();
        install_entity_attack_target_for_test(&mut entities, 1, 2);
        align_attackers_to_targets(&mut entities);
        let fire = tick(&mut entities, &rules, &mut interner, 0, &mut SimRng::new(1));
        assert_eq!(fire.projectile_spawns.len(), 1);
        assert_eq!(fire.projectile_spawns[0].flat, flat);
        let mut sim = crate::sim::world::Simulation::new();
        *sim.interner = interner;

        assert_eq!(sim.substrate.allocate_stable_id(), 1);
        assert_eq!(sim.substrate.allocate_stable_id(), 2);
        *sim.substrate.entities = entities;
        let id = sim.substrate.allocate_stable_id();
        sim.admit_projectile(id, fire.projectile_spawns[0]);
        let layer = if flat {
            DisplayLayer::SURFACE
        } else {
            DisplayLayer::AIR
        };
        assert_eq!(sim.substrate.display.members(layer), [id]);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "flat-shot", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(restored.substrate.display.members(layer), [id]);
        assert!(restored.retire_non_entity_object(id, crate::sim::world::UninitContext::default()));
        assert_eq!(restored.substrate.display.layer_of(id), None);
        assert!(
            restored.projectiles.get(id).is_some(),
            "display removal precedes deferred free"
        );
        restored.process_pending_delete();
        assert!(restored.projectiles.get(id).is_none());
    }
}

#[test]
fn gsi_04_11_persistent_projectile_keeps_exact_lepton_z() {
    let rules = persistent_projectile_rules();

    let mut terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
        12,
        12,
        (0..12)
            .flat_map(|y| {
                (0..12).map(move |x| {
                    let mut cell = crate::map::resolved_terrain::test_flat_cell(x, y);
                    cell.level = if x >= 8 { 11 } else { 7 };
                    cell
                })
            })
            .collect(),
    );
    let mut entities = EntityStore::new();
    let mut shooter = make_entity(1, "SHOOTER", 5, 5, 300);
    shooter.position.set_z_for_test(7);
    shooter.position.set_exact_z_leptons_for_test(Some(733));
    entities.insert(shooter);
    let mut target = make_entity(2, "TARGET", 8, 5, 500);
    target.position.set_z_for_test(11);
    target.position.set_exact_z_leptons_for_test(Some(1_177));
    entities.insert(target);
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut entities, 1, 2);

    align_attackers_to_targets(&mut entities);
    let result = tick_with_map(
        &mut entities,
        &rules,
        &mut interner,
        None,
        None,
        Some(&mut terrain),
        &[],
        &mut SimRng::new(1),
    );

    assert_eq!(result.projectile_spawns.len(), 1);
    assert_eq!(result.projectile_spawns[0].origin.z, 733);
    assert_eq!(result.projectile_spawns[0].initial_target_position.z, 1_177);
}

#[test]
fn persistent_projectile_delays_damage_across_save_load_continuation() {
    let rules = persistent_projectile_rules();
    assert!(matches!(
        classify_projectile_delivery(rules.weapon("GUN").unwrap(), &rules),
        ProjectileDelivery { .. }
    ));
    let mut entities = EntityStore::new();
    entities.insert(make_entity(1, "SHOOTER", 5, 5, 300));
    entities.insert(make_entity(2, "TARGET", 8, 5, 500));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut entities, 1, 2);

    let mut scenario_rng = SimRng::new(1);
    align_attackers_to_targets(&mut entities);
    let fire = tick(&mut entities, &rules, &mut interner, 0, &mut scenario_rng);
    assert_eq!(entities.get(2).unwrap().health.current(), 500);
    assert_eq!(fire.projectile_spawns.len(), 1);

    let mut sim = crate::sim::world::Simulation::new();
    let projectile_id = sim.substrate.allocate_stable_id();
    sim.admit_projectile(projectile_id, fire.projectile_spawns[0]);
    let target_positions =
        BTreeMap::from([(2, ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0))]);
    let shared_cell_dummy =
        effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy);
    assert!(
        sim.projectiles
            .advance(0, &target_positions, None, &shared_cell_dummy, |_, _| None,)
            .detonations
            .is_empty()
    );

    let snapshot = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "projectile-flight", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&snapshot)
        .expect("pending projectile snapshot should load")
        .sim;
    let restored_shared_cell_dummy = effective_shared_cell_dummy(
        restored.resolved_terrain.as_ref(),
        &restored.shared_cell_dummy,
    );
    let mut detonations = Vec::new();
    for _ in 0..8 {
        detonations = restored
            .projectiles
            .advance(
                0,
                &target_positions,
                None,
                &restored_shared_cell_dummy,
                |_, _| {
                    Some(
                        crate::sim::projectile::ProjectileCollisionResponse::TargetZClamp(
                            target_positions[&2],
                        ),
                    )
                },
            )
            .detonations;
        if !detonations.is_empty() {
            break;
        }
    }
    assert_eq!(
        detonations.len(),
        1,
        "resumed projectile must deliver the supplied world admission"
    );

    entities.remove(1);
    align_attackers_to_targets(&mut entities);
    tick_detonations(
        &mut entities,
        &mut OccupancyGrid::new(),
        &rules,
        &mut interner,
        &mut crate::sim::houses::Houses::default(),
        &HouseAllianceMap::new(),
        1,
        &[2],
        &detonations,
        &mut scenario_rng,
        &mut SimRng::new(1),
    );
    assert_eq!(entities.get(2).unwrap().health.current(), 490);
}

fn inviso_detonation_draws(
    rng: &mut SimRng,
    coord: (u16, u16, SimFixed, SimFixed),
) -> (u16, u16, SimFixed, SimFixed) {
    let effect = inviso_scatter::scatter_inviso_effect_coord(
        crate::map::cell_index::CellGrid::Retail,
        rng,
        coord.0,
        coord.1,
        coord.2,
        coord.3,
    );
    let _ = crate::sim::projectile::projectile_next_cluster_coord(
        crate::map::cell_index::CellGrid::Retail,
        ProjectileCoord::new(0, 0, 0),
        rng,
    );
    effect
}

#[cfg(not(feature = "phobos"))]
#[test]
fn inviso_scatter_uses_scenario_rng_only_for_effect_and_paired_smudge() {
    let mut rules = inviso_weapon_rules(true, true);
    initialize_fixture_anim_types(&mut rules);
    let mut store = EntityStore::new();
    store.insert(make_entity(1, "SHOOTER", 5, 5, 300));
    store.insert(make_entity(2, "TARGET", 8, 5, 500));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    let target_coord = (
        store.get(2).unwrap().position.rx(),
        store.get(2).unwrap().position.ry(),
        store.get(2).unwrap().position.sub_x(),
        store.get(2).unwrap().position.sub_y(),
    );

    let mut scenario_rng = SimRng::new(1);
    let mut expected_rng = scenario_rng.clone();

    expected_rng.next_range_u32_inclusive(0, 2);
    let expected_effect = inviso_detonation_draws(&mut expected_rng, target_coord);
    align_attackers_to_targets(&mut store);
    let result = tick(&mut store, &rules, &mut interner, 0, &mut scenario_rng);

    assert_eq!(scenario_rng.logical_state(), expected_rng.logical_state());
    assert_eq!(store.get(2).unwrap().health.current(), 490);
    assert_eq!(result.fixture_anims.len(), 1);
    assert_eq!(
        constructed_anim_coord(&result.fixture_anims[0]),
        expected_effect
    );
    assert_ne!(expected_effect, target_coord);
    assert!(
        result
            .consequences
            .effects()
            .tiberium_reduction_requests
            .is_empty(),
        "a non-Tiberium warhead without authoritative overlay context must not reduce ore"
    );
}

#[cfg(not(feature = "phobos"))]
#[test]
fn a_flak_burst_goes_off_where_fire_moved_it() {
    let mut rules = shooter_rules(
        "Inviso=yes\nAA=yes\nAG=no\nRanged=yes\nInaccurate=yes\nFlakScatter=yes\n",
        "AnimList=PIFF\n",
    );
    rules.combat_damage.ballistic_scatter = 0x400;
    initialize_fixture_anim_types(&mut rules);
    let altitude = 1_177;
    let mut store = EntityStore::new();
    store.insert(make_entity(1, "SHOOTER", 5, 5, 300));
    let mut aircraft = make_entity(2, "TARGET", 8, 5, 500);
    aircraft
        .position
        .set_exact_z_leptons_for_test(Some(altitude));
    store.insert(aircraft);
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    let centre = |cell: i32| cell * 256 + 128;
    let target = ProjectileCoord::new(centre(8), centre(5), altitude);
    let place = |rng: &mut SimRng| {
        crate::sim::projectile::launch::bullet_fire_flak_placement(
            ProjectileCoord::new(centre(5), centre(5), 0),
            target,
            rules.combat_damage.ballistic_scatter,
            rules.weapon("GUN").unwrap().range_leptons,
            rng,
        )
    };
    let seed = (1..)
        .find(|&seed| {
            crate::sim::projectile::coord_distance(place(&mut SimRng::new(seed)), target) >= 0x240
        })
        .unwrap();

    let mut scenario_rng = SimRng::new(seed);
    let mut expected_rng = scenario_rng.clone();
    let placement = place(&mut expected_rng);
    expected_rng.next_range_u32_inclusive(0, 2);
    let expected_effect = inviso_detonation_draws(
        &mut expected_rng,
        (
            placement.x.div_euclid(256) as u16,
            placement.y.div_euclid(256) as u16,
            SimFixed::from_num(placement.x.rem_euclid(256)),
            SimFixed::from_num(placement.y.rem_euclid(256)),
        ),
    );
    align_attackers_to_targets(&mut store);
    let result = tick(&mut store, &rules, &mut interner, 0, &mut scenario_rng);

    assert_eq!(scenario_rng.logical_state(), expected_rng.logical_state());
    assert_eq!(result.fixture_anims.len(), 1);
    assert_eq!(
        constructed_anim_coord(&result.fixture_anims[0]),
        expected_effect
    );
}

#[test]
fn inviso_empty_animlist_still_consumes_one_draw() {
    let rules = inviso_weapon_rules(true, false);
    let mut store = EntityStore::new();
    store.insert(make_entity(1, "SHOOTER", 5, 5, 300));
    store.insert(make_entity(2, "TARGET", 8, 5, 500));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    let mut scenario_rng = SimRng::new(1);
    let mut expected_rng = scenario_rng.clone();

    expected_rng.next_range_u32_inclusive(0, 2);
    let _ = inviso_detonation_draws(
        &mut expected_rng,
        (8, 5, SimFixed::from_num(128), SimFixed::from_num(128)),
    );
    align_attackers_to_targets(&mut store);
    let result = tick(&mut store, &rules, &mut interner, 0, &mut scenario_rng);

    assert_eq!(scenario_rng.logical_state(), expected_rng.logical_state());
    assert!(result.consequences.effects().explosion_effects.is_empty());
    assert!(
        result
            .consequences
            .effects()
            .smudge_spawn_requests
            .is_empty()
    );
}

#[cfg(not(feature = "phobos"))]
#[test]
fn gsi_08_05_non_inviso_projectile_advances_scenario_rng_by_the_reload_jitter() {
    let rules = inviso_weapon_rules(false, true);
    let mut store = EntityStore::new();
    store.insert(make_entity(1, "SHOOTER", 5, 5, 300));
    store.insert(make_entity(2, "TARGET", 8, 5, 500));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    let target_coord = (
        store.get(2).unwrap().position.rx(),
        store.get(2).unwrap().position.ry(),
        store.get(2).unwrap().position.sub_x(),
        store.get(2).unwrap().position.sub_y(),
    );

    let mut scenario_rng = SimRng::new(1);

    let mut expected_rng = scenario_rng.clone();
    expected_rng.next_range_u32_inclusive(0, 2);
    align_attackers_to_targets(&mut store);
    let result = tick(&mut store, &rules, &mut interner, 0, &mut scenario_rng);

    assert_eq!(scenario_rng.logical_state(), expected_rng.logical_state());
    assert!(
        result.consequences.effects().explosion_effects.is_empty(),
        "non-Inviso Speed=0 still creates a persistent native shot"
    );
    assert_eq!(result.projectile_spawns.len(), 1);
    let target = result.projectile_spawns[0].initial_target_position;
    assert_eq!(
        (target.x, target.y),
        (
            i32::from(target_coord.0) * 256 + target_coord.2.to_num::<i32>(),
            i32::from(target_coord.1) * 256 + target_coord.3.to_num::<i32>()
        )
    );
}

#[cfg(not(feature = "phobos"))]
#[test]
fn two_inviso_attackers_fire_in_live_order_and_the_second_bullet_waits_a_frame() {
    let mut rules = inviso_weapon_rules(true, true);
    initialize_fixture_anim_types(&mut rules);
    let mut store = EntityStore::new();
    store.insert(make_entity(1, "SHOOTER", 5, 5, 300));
    store.insert(make_entity(2, "SHOOTER", 6, 5, 300));
    store.insert(make_entity(3, "TARGET", 8, 5, 500));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 3);
    install_entity_attack_target_for_test(&mut store, 2, 3);
    let target = store.get(3).unwrap();
    let target_coord = (
        target.position.rx(),
        target.position.ry(),
        target.position.sub_x(),
        target.position.sub_y(),
    );

    let mut scenario_rng = SimRng::new(1);
    let mut expected_rng = scenario_rng.clone();
    expected_rng.next_range_u32_inclusive(0, 2);
    expected_rng.next_range_u32_inclusive(0, 2);
    let expected = inviso_detonation_draws(&mut expected_rng, target_coord);
    align_attackers_to_targets(&mut store);
    let result = tick_with_map(
        &mut store,
        &rules,
        &mut interner,
        None,
        None,
        None,
        &[2, 1],
        &mut scenario_rng,
    );

    assert_eq!(
        result
            .consequences
            .fire_events()
            .iter()
            .map(|event| event.attacker_id)
            .collect::<Vec<_>>(),
        vec![2, 1]
    );
    assert_eq!(scenario_rng.logical_state(), expected_rng.logical_state());
    assert_eq!(result.fixture_anims.len(), 1);
    assert_eq!(constructed_anim_coord(&result.fixture_anims[0]), expected);
    assert_eq!(
        result.projectile_spawns.len(),
        1,
        "attacker 1's bullet was skipped"
    );
    assert_eq!(result.projectile_spawns[0].source_id, 1);
}

fn inviso_special_rules(special_key: &str) -> RuleSet {
    shooter_rules("Inviso=yes\n", &format!("AnimList=PIFF\n{special_key}\n"))
}

#[cfg(not(feature = "phobos"))]
#[test]
fn inviso_special_arms_claim_the_impact_and_keep_the_shared_tail() {

    for special_key in [
        "ElectricAssault=yes",
        "IsLocomotor=yes",
        "Airstrike=yes",
        "DirectRocker=yes",
        "MakesDisguise=yes",
        "NukeMaker=yes",
    ] {
        let mut rules = inviso_special_rules(special_key);
        initialize_fixture_anim_types(&mut rules);
        let mut store = EntityStore::new();
        store.insert(make_entity(1, "SHOOTER", 5, 5, 300));
        store.insert(make_entity(2, "TARGET", 8, 5, 500));
        let mut interner = test_interner();
        install_entity_attack_target_for_test(&mut store, 1, 2);
        let target = store.get(2).unwrap();
        let target_coord = (
            target.position.rx(),
            target.position.ry(),
            target.position.sub_x(),
            target.position.sub_y(),
        );
        let mut scenario_rng = SimRng::new(1);
        let mut expected_rng = scenario_rng.clone();
        expected_rng.next_range_u32_inclusive(0, 2);
        let expected_effect = inviso_detonation_draws(&mut expected_rng, target_coord);
        align_attackers_to_targets(&mut store);
        let result = tick(&mut store, &rules, &mut interner, 0, &mut scenario_rng);

        assert_eq!(
            store.get(2).unwrap().health.current(),
            500,
            "{special_key}: the arm claims the impact, so no area damage"
        );
        assert_eq!(
            result.consequences.fire_events().len(),
            1,
            "{special_key}: the shot itself is fired"
        );
        assert_eq!(
            scenario_rng.logical_state(),
            expected_rng.logical_state(),
            "{special_key}: the reload jitter, then the tail's scatter and cluster draws"
        );
        let anims = &result.fixture_anims;
        assert_eq!(anims.len(), 1, "{special_key}");
        assert_eq!(
            constructed_anim_coord(&anims[0]),
            expected_effect,
            "{special_key}: the shared tail places the AnimList anim"
        );
    }
}

#[test]
fn inviso_parasite_grapple_claims_the_impact() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=SQUID\n1=SHIP\n\
         [SQUID]\nStrength=300\nArmor=heavy\nSpeed=6\nNaval=yes\nOrganic=yes\nPrimary=GRAB\n\
         [SHIP]\nStrength=500\nArmor=heavy\nSpeed=6\nNaval=yes\n\
         [GRAB]\nDamage=40\nROF=99\nRange=2\nProjectile=TESTPROJ\nWarhead=TESTWH\n\
         [TESTPROJ]\nInviso=yes\n\
         [TESTWH]\nParasite=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut store = EntityStore::new();
    store.insert(make_entity(1, "SQUID", 5, 5, 300));
    store.insert(make_entity(2, "SHIP", 6, 5, 500));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    align_attackers_to_targets(&mut store);
    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(1));

    assert_eq!(result.consequences.fire_events().len(), 1);
    assert_eq!(store.get(2).unwrap().health.current(), 500);
}

#[test]
fn inviso_direct_rocker_at_a_cell_keeps_ordinary_damage() {
    let rules = inviso_special_rules("DirectRocker=yes\nCellSpread=1");
    let mut store = EntityStore::new();
    store.insert(make_entity(1, "SHOOTER", 5, 5, 300));
    store.insert(make_entity(2, "TARGET", 8, 5, 500));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);
    store
        .get_mut(1)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Cell(8, 5)));
    align_attackers_to_targets(&mut store);
    tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(1));

    assert!(
        store.get(2).unwrap().health.current() < 500,
        "a cell target is never a UnitClass, so the ordinary arm runs"
    );
}

#[test]
fn retail_special_inviso_weapons_claim_their_impact() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    for (weapon_id, expected) in [
        ("AssaultBolt", SpecialDetonationAction::ElectricAssault),
        ("MagneticBeam", SpecialDetonationAction::Locomotor),
        ("MagneticBeamE", SpecialDetonationAction::Locomotor),
        ("Flare", SpecialDetonationAction::Airstrike),
        ("MakeupKit", SpecialDetonationAction::MakesDisguise),
    ] {
        let weapon = rules.weapon(weapon_id).unwrap();
        let warhead = rules.warhead(weapon.warhead.as_deref().unwrap()).unwrap();
        let action = projectile_special_detonation_action(
            SpecialDetonationFlags::of(warhead),
            SpecialDetonationTarget { is_unit: true },
        );
        assert_eq!(action, expected, "{weapon_id}");
        assert!(action.suppresses_ordinary_damage(), "{weapon_id}");
        assert!(
            classify_projectile_delivery(weapon, &rules).inviso,
            "{weapon_id} is an Inviso shot"
        );
    }
}

#[test]
fn gsi_08_04_projectile_spawns_at_the_muzzle_not_the_hull_centre() {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n1=HTNK\n[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=105mm\nTurret=yes\n[HTNK]\nStrength=2000\nArmor=heavy\nSpeed=4\nCost=900\nPrimary=105mm\n[105mm]\nDamage=65\nROF=50\nRange=6\nSpeed=40\nProjectile=Cannon\nWarhead=AP\n[Cannon]\nArcing=true\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ),

        &IniFile::from_str("[MTNK]\nPrimaryFireFLH=190,25,120\n"),
).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str("[MTNK]\nPrimaryFireFLH=190,25,120\n"),
    ));

    let mut store = EntityStore::new();
    let mut shooter = make_entity_owned(1, "MTNK", 5, 5, 300, "Soviet");

    shooter.body_facing.snap(0x0000, 0);
    shooter.barrel_facing = Some(crate::sim::movement::facing_class::FacingClass::new(
        0x4000, 0,
    ));
    store.insert(shooter);
    let _ = test_intern("HTNK");
    store.insert(make_entity_owned(2, "HTNK", 8, 5, 2000, "Americans"));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(3));

    let spawn = result
        .projectile_spawns
        .first()
        .expect("the shot creates a tracked projectile");
    let hull_x = i32::from(store.get(1).unwrap().position.rx()) * 256
        + store.get(1).unwrap().position.sub_x().to_num::<i32>();
    let hull_y = i32::from(store.get(1).unwrap().position.ry()) * 256
        + store.get(1).unwrap().position.sub_y().to_num::<i32>();
    assert_eq!(
        (spawn.origin.x - hull_x, spawn.origin.y - hull_y),
        (189, -25),
        "muzzle offset in leptons"
    );
}

#[test]
fn gsi_08_04_a_dropping_shell_leaves_the_hull_centre() {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n1=HTNK\n[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=105mm\nTurret=yes\n[HTNK]\nStrength=2000\nArmor=heavy\nSpeed=4\nCost=900\nPrimary=105mm\n[105mm]\nDamage=65\nROF=50\nRange=6\nSpeed=40\nProjectile=Bomb\nWarhead=AP\n[Bomb]\nDropping=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ),

        &IniFile::from_str("[MTNK]\nPrimaryFireFLH=190,25,120\n"),
).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str("[MTNK]\nPrimaryFireFLH=190,25,120\n"),
    ));

    let mut store = EntityStore::new();
    let mut shooter = make_entity_owned(1, "MTNK", 5, 5, 300, "Soviet");
    shooter.body_facing.snap(0x0000, 0);
    shooter.barrel_facing = Some(crate::sim::movement::facing_class::FacingClass::new(
        0x4000, 0,
    ));
    store.insert(shooter);
    let _ = test_intern("HTNK");
    store.insert(make_entity_owned(2, "HTNK", 8, 5, 2000, "Americans"));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(3));

    let spawn = result
        .projectile_spawns
        .first()
        .expect("the shot creates a tracked projectile");
    let shooter = store.get(1).unwrap();
    let hull = (
        i32::from(shooter.position.rx()) * 256 + shooter.position.sub_x().to_num::<i32>(),
        i32::from(shooter.position.ry()) * 256 + shooter.position.sub_y().to_num::<i32>(),
    );
    assert_eq!((spawn.origin.x, spawn.origin.y), hull);
}

#[test]
fn gsi_08_06_homing_launch_uses_one_lepton_and_stores_speed_as_the_ceiling() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=LNCHR\n1=HTNK\n\
         [LNCHR]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=Rocket\nTurret=yes\n\
         [HTNK]\nStrength=2000\nArmor=heavy\nSpeed=4\nCost=900\nPrimary=Rocket\n\
         [Rocket]\nDamage=65\nROF=50\nRange=6\nSpeed=30\nProjectile=Seeker\nWarhead=AP\n\
         [Seeker]\nROT=60\nArm=2\nRanged=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("homing launch fixture parses");

    let mut store = EntityStore::new();
    let mut shooter = make_entity_owned(1, "LNCHR", 5, 5, 300, "Soviet");
    shooter.body_facing.snap(0x0000, 0);
    shooter.barrel_facing = Some(crate::sim::movement::facing_class::FacingClass::new(
        0x4000, 0,
    ));
    store.insert(shooter);
    let _ = test_intern("HTNK");
    store.insert(make_entity_owned(2, "HTNK", 8, 5, 2000, "Americans"));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(3));

    let spawn = result
        .projectile_spawns
        .first()
        .expect("the missile is a tracked projectile");
    assert_eq!(
        spawn.speed_leptons_per_frame, 1,
        "every ROT > 0 launch starts at one lepton per frame"
    );
    let guidance = spawn.guidance.expect("a ROT > 0 shot carries guidance");

    assert_eq!(
        guidance.max_speed, 76,
        "effective weapon Speed is the ceiling"
    );
    assert_eq!(guidance.acceleration, 3, "BulletTypeClass ctor default");

    assert_eq!(
        spawn.velocity.integer_projection(),
        ProjectileCoord::new(1, 0, 0)
    );
}

#[test]
fn gsi_08_06_a_failed_arc_launch_skips_the_rest_of_the_shot() {
    let shoot = |arcing: &str| {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nFixtureOnly=1\n[AudioVisual]\nGravity=200\n\
             [VehicleTypes]\n0=ARTY\n1=HTNK\n\
             [ARTY]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=Shell\n\
             [HTNK]\nStrength=2000\nArmor=heavy\nSpeed=4\n\
             [Shell]\nDamage=65\nROF=50\nBurst=2\nRange=6\nSpeed=200\nProjectile=Lob\nWarhead=AP\n\
             [Lob]\nArcing={arcing}\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        )))
        .expect("failed launch fixture parses");
        let mut store = EntityStore::new();
        let mut shooter = make_entity_owned(1, "ARTY", 5, 5, 300, "Soviet");
        shooter.body_facing.snap(0x4000, 0);
        store.insert(shooter);
        let _ = test_intern("HTNK");
        store.insert(make_entity_owned(2, "HTNK", 6, 5, 2000, "Americans"));
        let mut interner = test_interner();
        install_entity_attack_target_for_test(&mut store, 1, 2);
        let before = store.get(1).unwrap().clone();
        let mut rng = SimRng::new(3);
        let rng_before = rng.logical_state();
        let result = tick(&mut store, &rules, &mut interner, 0, &mut rng);
        let shooter = store.get(1).unwrap();
        (
            result.projectile_spawns.len(),
            result.consequences.fire_events().len(),
            rng.logical_state() != rng_before,
            shooter.seldom.rearm_timer.timer() != before.seldom.rearm_timer.timer(),
            shooter.seldom.weapon_burst.index() != before.seldom.weapon_burst.index(),
            shooter.last_fire_frame != before.last_fire_frame,
        )
    };
    assert_eq!(
        shoot("no"),
        (1, 1, true, true, true, true),
        "the control launches"
    );
    assert_eq!(
        shoot("yes"),
        (0, 0, false, false, false, false),
        "no bullet, no report or anim, no GetROF draw, no rearm, no burst step, no \
         last-fire store"
    );
}

#[test]
fn gsi_08_06_point_blank_shot_clamps_the_launch_speed_to_half_the_distance() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nFixtureOnly=1\n[AudioVisual]\nGravity=200\n\
         [VehicleTypes]\n0=ARTY\n1=HTNK\n\
         [ARTY]\nStrength=300\nArmor=heavy\nSpeed=6\nCost=700\nPrimary=Shell\n\
         [HTNK]\nStrength=2000\nArmor=heavy\nSpeed=4\nCost=900\nPrimary=Shell\n\
         [Shell]\nDamage=65\nROF=50\nRange=6\nSpeed=200\nProjectile=Lob\nWarhead=AP\n\
         [Lob]\nArcing=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("clamp fixture parses");

    let mut store = EntityStore::new();
    let mut shooter = make_entity_owned(1, "ARTY", 5, 5, 300, "Soviet");

    shooter.body_facing.snap(0x4000, 0);
    store.insert(shooter);
    let _ = test_intern("HTNK");
    store.insert(make_entity_owned(2, "HTNK", 6, 5, 2000, "Americans"));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(3));

    let spawn = result
        .projectile_spawns
        .first()
        .expect("the shell is a tracked projectile");
    let dx = spawn.initial_target_position.x - spawn.origin.x;
    let dy = spawn.initial_target_position.y - spawn.origin.y;
    let dz = spawn.initial_target_position.z - spawn.origin.z;
    let distance = (f64::from(dx * dx + dy * dy + dz * dz)).sqrt().trunc() as i32;
    let get_speed = crate::sim::projectile::launch::weapon_launch_speed(
        200,
        Some(crate::sim::projectile::launch::LaunchSpeedProjectile {
            rot: 0,
            floater: false,
            gravity: None,
        }),
        200,
        crate::sim::projectile::launch::fireat_launch_distance(
            spawn.origin,
            spawn.initial_target_position,
            false,
        ),
    );
    assert!(
        distance / 2 < get_speed,
        "the fixture must be closer than twice GetSpeed's launch speed ({get_speed})"
    );
    assert_eq!(
        i32::from(spawn.speed_leptons_per_frame),
        distance / 2,
        "the launch speed is clamped to dist/2"
    );
}

#[test]
fn gsi_08_08_kirov_vertical_bomb_falls_and_detonates() {
    use crate::map::resolved_terrain::SharedCellDummy;
    use crate::sim::projectile::{ProjectileStore, ProjectileTrajectory};

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=ZEP\n1=HTNK\n\
         [ZEP]\nStrength=2000\nArmor=medium\nSpeed=5\nPrimary=BlimpBomb\n\
         BalloonHover=yes\nJumpjetHeight=750\nConsideredAircraft=yes\n\
         MovementZone=Fly\nSpeedType=Hover\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
         [HTNK]\nStrength=2000\nArmor=heavy\nSpeed=4\n\
         [BlimpBomb]\nDamage=250\nBurst=1\nROF=50\nRange=6\nSpeed=20\n\
         Projectile=BlimpBombP\nWarhead=BlimpHE\nOmniFire=yes\n\
         [BlimpBombP]\nArm=10\nAcceleration=1\nVertical=yes\nDetonationAltitude=20000\n\
         [BlimpHE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("Kirov bomb fixture parses");

    let mut store = EntityStore::new();

    let mut kirov = make_entity_owned(1, "ZEP", 5, 5, 2000, "Soviet");
    let zep_object = rules.object("ZEP").expect("ZEP object type");
    let locomotor =
        crate::sim::movement::locomotor::LocomotorState::from_object_type(zep_object, 0);

    assert_eq!(
        locomotor.jumpjet_runtime().unwrap().params().height(),
        750,
        "`JumpjetHeight=750` must reach the locomotor's hover target; a 500 here \
         means the rules->locomotor hop is broken, not the flight model"
    );
    kirov
        .position
        .set_exact_z_leptons_for_test(Some(locomotor.jumpjet_runtime().unwrap().params().height()));
    kirov.locomotor = Some(locomotor);
    store.insert(kirov);
    let _ = test_intern("HTNK");

    store.insert(make_entity_owned(2, "HTNK", 5, 5, 2000, "Americans"));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    align_attackers_to_targets(&mut store);

    let result = tick(&mut store, &rules, &mut interner, 0, &mut SimRng::new(7));

    let spawn = *result
        .projectile_spawns
        .first()
        .expect("the Kirov bomb is a tracked projectile");
    assert!(
        matches!(spawn.trajectory, ProjectileTrajectory::Vertical { .. }),
        "Vertical=yes takes the third arm"
    );
    assert!(
        spawn.origin.z >= 750,
        "the Jumpjet hover altitude must reach the launch coordinate, else the \
         bomb leaves level and never terminates; got {}",
        spawn.origin.z
    );
    assert!(
        f64::from_bits(spawn.velocity.z.bits()) < 0.0,
        "the launch pitch has to point the bomb DOWN; got {:?}",
        spawn.velocity
    );

    let terrain = flat_level_zero_terrain(10, 10);
    let ground = ProjectileCoord::new(5 * 256, 5 * 256, 0);
    let mut projectiles = ProjectileStore::new();
    let id = projectiles.spawn(1, spawn);
    let dummy = SharedCellDummy::fresh();
    for frame in 1..600u32 {
        let step = projectiles
            .advance_one(
                id,
                frame,
                |_| Some(ground),
                Some(&terrain),
                &dummy,
                rules.general.gravity,
                false,
                false,
                rules.general.safety_altitude,
                |_, _, _| None,
                None,
            )
            .expect("the bomb is still in flight");
        assert!(
            step.expired.is_empty(),
            "the bomb must not vanish unexploded at frame {frame}"
        );
        if let Some(detonation) = step.detonations.first() {
            assert_eq!(detonation.projectile_id, id);

            assert_eq!(
                detonation.impact.z, 0,
                "the below-floor admission hands damage off at the level-0 floor"
            );
            return;
        }
    }
    panic!("the Kirov bomb never detonated");
}

#[test]
fn gsi_08_08_special_arm_suppresses_damage_but_keeps_the_detonation_tail() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=TARGET\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [TARGET]\nStrength=200\nArmor=heavy\n\
         [Warheads]\n0=Controller\n1=Plain\n[Animations]\n0=YURICNTL\n\
         [Controller]\nMindControl=yes\nAnimList=YURICNTL\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Plain]\nAnimList=YURICNTL\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("Controller/Plain warhead rules");
    initialize_fixture_anim_types(&mut rules);

    struct TailOutcome {
        damage_events: usize,
        anims: Vec<(String, u16, u16, u8)>,
    }

    fn run(rules: &RuleSet, warhead_name: &str) -> TailOutcome {
        let mut interner = test_interner();
        let mut entities = EntityStore::new();
        entities.insert(make_entity(10, "TARGET", 8, 5, 200));
        let warhead_ref = interner.intern(warhead_name);
        let detonation = ProjectileDetonation {
            projectile_id: 1,
            source_id: 77,
            target: ProjectileTarget::Entity(10),
            impact: ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0),
            payload: payload_from_weapon(
                50,
                warhead_ref,
                interner.intern("MissingWeapon"),
                &rules,
                &mut interner,
            ),
            reason: ProjectileDetonationReason::ReachedTarget,
        };
        let mut trace = FixtureTrace::default();
        let emitted = emit_detonations(
            &[detonation],
            &mut entities,
            rules,
            &mut interner,
            false,
            &mut SimRng::new(9),
            Some(&mut trace),
        );
        let anims: Vec<(String, u16, u16, u8)> = trace
            .constructed_anims
            .iter()
            .map(|effect| {
                (
                    interner.resolve(effect.type_id).to_string(),
                    (effect.world_coord.x / 256) as u16,
                    (effect.world_coord.y / 256) as u16,
                    (effect.world_coord.z / 104) as u8,
                )
            })
            .collect();
        TailOutcome {
            damage_events: emitted.damage_events.len(),
            anims,
        }
    }

    let mind_control = run(&rules, "Controller");
    assert_eq!(
        mind_control.damage_events, 0,
        "the MindControl arm at 0x00469211 shadows Apply_area_damage"
    );
    assert_eq!(
        mind_control.anims,
        vec![("YURICNTL".to_string(), 8, 5, 0)],
        "LAB_00469AA4 still selects and starts the AnimList explosion"
    );

    let plain = run(&rules, "Plain");
    assert_eq!(
        plain.damage_events, 1,
        "the ordinary arm at 0x00469a3f is unchanged"
    );
    assert_eq!(
        plain.anims, mind_control.anims,
        "the tail selects the same anim at the same place whichever arm reached it"
    );
}

#[test]
fn clusters_scatter_around_the_impact() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=LAUNCHER\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [LAUNCHER]\nStrength=100\nPrimary=ClusterGun\n\
         [ClusterGun]\nDamage=10\nProjectile=ClusterP\nWarhead=Blast\n\
         [ClusterP]\nCluster=5\n\
         [Warheads]\n0=Blast\n[Animations]\n0=EXPLOSML\n\
         [Blast]\nAnimList=EXPLOSML\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("cluster rules");
    initialize_fixture_anim_types(&mut rules);
    let mut interner = test_interner();
    let mut entities = EntityStore::new();
    let impact = ProjectileCoord::new(40 * 256 + 64, 50 * 256 + 200, 0);
    let detonation = ProjectileDetonation {
        projectile_id: 1,
        source_id: 77,
        target: ProjectileTarget::Cell { rx: 40, ry: 50 },
        impact,
        payload: payload_from_weapon(
            10,
            interner.intern("Blast"),
            interner.intern("ClusterGun"),
            &rules,
            &mut interner,
        ),
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    let mut trace = FixtureTrace::default();
    emit_detonations(
        &[detonation],
        &mut entities,
        &rules,
        &mut interner,
        false,
        &mut SimRng::new(11),
        Some(&mut trace),
    );
    let points: Vec<(i32, i32)> = trace
        .constructed_anims
        .iter()
        .map(|effect| (effect.world_coord.x, effect.world_coord.y))
        .collect();
    assert_eq!(points.len(), 5, "one anim per cluster");
    assert_eq!(points[0], (impact.x, impact.y), "the first at the impact");
    for &(x, y) in &points[1..] {
        let (dx, dy) = (f64::from(x - impact.x), f64::from(y - impact.y));
        let distance = dx.hypot(dy);
        assert!(
            (255.0..=513.0).contains(&distance),
            "each later cluster lies 256..512 leptons from the impact, got {distance}"
        );
    }
}

#[test]
fn gsi_08_33_direct_rocker_only_claims_a_vehicle_target() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=FOOT\n\
         [VehicleTypes]\n0=TARGET\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [TARGET]\nStrength=200\nArmor=heavy\n\
         [FOOT]\nStrength=200\nArmor=none\n\
         [Warheads]\n0=Rocker\n[Animations]\n0=YURICNTL\n\
         [Rocker]\nDirectRocker=yes\nAnimList=YURICNTL\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("DirectRocker warhead rules");
    initialize_fixture_anim_types(&mut rules);
    assert!(
        rules.warhead("Rocker").expect("Rocker").direct_rocker,
        "DirectRocker= must reach the parsed field, not a dead raw byte"
    );

    fn run(rules: &RuleSet, category: EntityCategory, type_ref: &str) -> usize {
        let mut interner = test_interner();
        let mut entities = EntityStore::new();
        let mut target = make_entity(10, type_ref, 8, 5, 200);
        target.set_category_for_test(category);
        entities.insert(target);
        let detonation = ProjectileDetonation {
            projectile_id: 1,
            source_id: 77,
            target: ProjectileTarget::Entity(10),
            impact: ProjectileCoord::new(8 * 256 + 128, 5 * 256 + 128, 0),
            payload: payload_from_weapon(
                50,
                interner.intern("Rocker"),
                interner.intern("MissingWeapon"),
                &rules,
                &mut interner,
            ),
            reason: ProjectileDetonationReason::ReachedTarget,
        };
        let mut trace = FixtureTrace::default();
        let emitted = emit_detonations(
            &[detonation],
            &mut entities,
            rules,
            &mut interner,
            false,
            &mut SimRng::new(9),
            Some(&mut trace),
        );
        assert_eq!(
            trace.constructed_anims.len(),
            1,
            "both branches reach LAB_00469AA4"
        );
        emitted.damage_events.len()
    }

    assert_eq!(
        run(&rules, EntityCategory::Unit, "TARGET"),
        0,
        "a vehicle target enters the arm and shadows Apply_area_damage"
    );
    assert_eq!(
        run(&rules, EntityCategory::Infantry, "FOOT"),
        1,
        "infantry falls through 0x004697b2 to the next test, so damage runs"
    );
}
