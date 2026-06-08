use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::game_entity::GameEntity;
use crate::sim::miner::{CargoBale, ResourceType};
use crate::sim::movement::PerCellReason;
use crate::sim::tiberium::test_support::{
    TEST_GRID_SIZE, flat_terrain, place_tiberium_on_map, tiberium_rules_text,
};
use crate::sim::world::rng_state;

fn scene(riparius: &str, objects: &[(&str, EntityCategory)]) -> (Simulation, RuleSet, Vec<u64>) {
    scene_from(riparius, "", objects)
}

fn scene_with_harvester(harvester: &str) -> (Simulation, RuleSet, Vec<u64>) {
    scene_from("Power=4\n", harvester, &[])
}

fn scene_from(
    riparius: &str,
    harvester: &str,
    objects: &[(&str, EntityCategory)],
) -> (Simulation, RuleSet, Vec<u64>) {
    let tiberium =
        tiberium_rules_text().replacen("[Riparius]\n", &format!("[Riparius]\n{riparius}"), 1);
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nTiberiumDamageEnabled=yes\nTiberiumHealEnabled=yes\nRepairStep=8\n\
         [InfantryTypes]\n0=E1\n1=PROOF\n[VehicleTypes]\n0=HEALER\n1=HARV\n\
         [E1]\nStrength=100\n[PROOF]\nStrength=100\nTiberiumProof=yes\n\
         [HEALER]\nStrength=300\nTiberiumHeal=yes\n\
         [Warheads]\n0=TIBWH\n[TIBWH]\nCellSpread=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         {tiberium}\n[HARV]\nStrength=300\nStorage=20\n{harvester}"
    )))
    .unwrap();
    let mut sim = Simulation::new();
    *sim.resolved_terrain = Some(flat_terrain(16, 16));
    place_tiberium_on_map(&mut sim, (5, 5), ResourceType::Ore, 6);
    let ids = objects
        .iter()
        .map(|&(name, category)| {
            let id = sim.substrate.allocate_stable_id();
            let mut entity = GameEntity::test_default_of_category(id, name, "A", 5, 5, category);
            entity.set_type_ref_for_test(sim.interner.intern(name));
            entity.set_owner_for_test(sim.interner.intern("A"));
            entity.lifecycle.set_object_alive_for_test(true);
            sim.substrate.entities.insert(entity);
            id
        })
        .collect();
    (sim, rules, ids)
}

fn health(sim: &Simulation, id: u64) -> i32 {
    sim.substrate.entities.get(id).unwrap().health.current()
}

#[test]
fn per_cell_arrival_on_tiberium_applies_the_mineral_damage() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, ids) = scene(
        "Damage=7\nWarhead=TIBWH\n",
        &[
            ("E1", EntityCategory::Infantry),
            ("PROOF", EntityCategory::Infantry),
            ("HEALER", EntityCategory::Unit),
        ],
    );
    for &id in &ids {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(100);
        sim.per_cell_process(
            id,
            PerCellReason::Arrival,
            &rules,
            Some(rules.overlay_registry()),
            &mut FrameEffects::default(),
        )
        .unwrap();
    }
    assert_eq!(health(&sim, ids[0]), 93);
    assert_eq!(health(&sim, ids[1]), 100, "TiberiumProof=yes");
    assert_eq!(health(&sim, ids[2]), 100, "vehicles default to proof");
}

#[test]
fn tiberium_heal_steps_on_the_delay_cadence_up_to_strength() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, ids) = scene(
        "Heal.UStep=11\n",
        &[
            ("HEALER", EntityCategory::Unit),
            ("E1", EntityCategory::Infantry),
        ],
    );
    let (unit, infantry) = (ids[0], ids[1]);
    sim.substrate
        .entities
        .get_mut(unit)
        .unwrap()
        .health
        .set_for_test(100);
    sim.substrate
        .entities
        .get_mut(infantry)
        .unwrap()
        .health
        .set_for_test(50);
    sim.session.set_binary_frame_for_test(30);
    ares_foot_tiberium_heal(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        unit,
        &rules,
    );
    assert_eq!(health(&sim, unit), 100, "off the 14-frame cadence");
    sim.session.set_binary_frame_for_test(28);
    ares_foot_tiberium_heal(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        unit,
        &rules,
    );
    ares_foot_tiberium_heal(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        infantry,
        &rules,
    );
    assert_eq!(health(&sim, unit), 111);
    assert_eq!(health(&sim, infantry), 50, "no TiberiumHeal=");
    sim.substrate
        .entities
        .get_mut(unit)
        .unwrap()
        .health
        .set_for_test(295);
    ares_foot_tiberium_heal(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        unit,
        &rules,
    );
    assert_eq!(health(&sim, unit), 300);
}

fn kill(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let warhead = sim.interner.intern("TIBWH");
    let event = EntityDamageEvent::direct_receiver(
        id,
        10_000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    sim.commit_direct_damage_receiver(
        rules,
        Some(rules.overlay_registry()),
        event,
        &mut FrameEffects::default(),
    );
    assert!(
        sim.substrate
            .entities
            .get(id)
            .is_none_or(|entity| !entity.lifecycle.object_alive())
    );
}

fn ore_around(sim: &Simulation) -> u32 {
    (7..=9)
        .flat_map(|x| (7..=9).map(move |y| (x, y)))
        .map(|(x, y)| u32::from(crate::sim::tiberium::test_support::bales_at(sim, x, y)))
        .sum()
}

fn harvester(sim: &mut Simulation, rules: &RuleSet, name: &str, bales: u16) -> u64 {
    let id = sim.substrate.allocate_stable_id();
    let mut entity =
        GameEntity::test_default_of_category(id, name, "A", 8, 8, EntityCategory::Unit);
    entity.set_type_ref_for_test(sim.interner.intern(name));
    entity.set_owner_for_test(sim.interner.intern("A"));
    entity.lifecycle.set_object_alive_for_test(true);
    let bale = CargoBale::of_type(TiberiumTypeId(0), ResourceType::Ore, rules).unwrap();
    let mut miner =
        crate::sim::miner::Miner::new(crate::sim::miner::MinerKind::War, &Default::default(), 20);
    miner.add_bales(bale, bales);
    entity.install_miner(Box::new(miner));
    sim.substrate.entities.insert(entity);
    id
}

#[test]
fn dying_spill_and_remains_types_leave_ore_around_their_cell() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (keys, bales, leaves_ore) in [
        ("TiberiumSpill=yes\n", 10, true),
        ("TiberiumRemains=yes\n", 0, true),
        ("", 10, false),
    ] {
        let (mut sim, rules, _) = scene_with_harvester(keys);
        let id = harvester(&mut sim, &rules, "HARV", bales);
        let before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        kill(&mut sim, &rules, id);
        assert_eq!(ore_around(&sim) > 0, leaves_ore, "{keys:?}");
        if leaves_ore {
            assert_ne!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                before,
                "{keys:?} draws RandomRanged(0, 2)"
            );
        }
    }
}

#[test]
fn tiberium_explosive_harvester_blasts_bales_times_power() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (explosion, blasts) in [("Explosion=TWLT070\n", 1), ("", 0)] {
        let (mut sim, rules, _) = scene_with_harvester(&format!(
            "{explosion}[CombatDamage]\nTiberiumExplosive=yes\nTiberiumExplosiveWarhead=TIBWH\n"
        ));
        let id = harvester(&mut sim, &rules, "HARV", 10);
        let (_, visits) =
            crate::sim::combat::receiver_fixture::trace_area_visits(|| kill(&mut sim, &rules, id));
        assert_eq!(visits.len(), blasts, "{explosion:?}");
        if blasts == 0 {
            continue;
        }

        assert_eq!(visits[0]["damage"], 40);
        assert_eq!(visits[0]["warhead"], "TIBWH");
        assert_eq!(visits[0]["affects_tiberium"], false);
    }
}

fn visceroid_scene() -> (Simulation, RuleSet, u64) {
    let tiberium = tiberium_rules_text().replacen(
        "[Riparius]\n",
        "[Riparius]\nDamage=150\nWarhead=TIBWH\n",
        1,
    );
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nTiberiumDamageEnabled=yes\nTiberiumTransmogrify=100\n\
         SmallVisceroid=VISC\n[Countries]\n0=Americans\n1=Neutral\n\
         [Americans]\n[Neutral]\n\
         [InfantryTypes]\n0=E1\n[VehicleTypes]\n0=VISC\n\
         [E1]\nStrength=100\n[VISC]\nStrength=200\nSmallVisceroid=yes\n\
         [Warheads]\n0=TIBWH\n[TIBWH]\nCellSpread=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         {tiberium}\n"
    )))
    .unwrap();
    let mut sim = Simulation::new();
    *sim.resolved_terrain = Some(flat_terrain(TEST_GRID_SIZE, TEST_GRID_SIZE));
    place_tiberium_on_map(&mut sim, (5, 5), ResourceType::Ore, 6);
    for (house, country) in [("A", "Americans"), ("Neutral", "Neutral")] {
        let name = sim.interner.intern(house);
        let country = sim.interner.intern(country);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                name,
                0,
                Some(country),
                false,
                0,
                10,
            ));
    }
    let id = sim.substrate.allocate_stable_id();
    let mut entity =
        GameEntity::test_default_of_category(id, "E1", "A", 5, 5, EntityCategory::Infantry);
    entity.set_type_ref_for_test(sim.interner.intern("E1"));
    entity.set_owner_for_test(sim.interner.intern("A"));
    entity.lifecycle.set_object_alive_for_test(true);
    sim.substrate.entities.insert(entity);
    (sim, rules, id)
}

fn visceroids(sim: &Simulation) -> Vec<(String, u16, u16)> {
    let visc = sim.interner.get("VISC");
    sim.substrate
        .entities
        .values()
        .filter(|entity| Some(entity.type_ref()) == visc)
        .map(|entity| {
            (
                sim.interner.resolve(entity.owner()).to_owned(),
                entity.position.rx(),
                entity.position.ry(),
            )
        })
        .collect()
}

#[test]
fn tiberium_death_spawns_a_neutral_small_visceroid() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, id) = visceroid_scene();
    let killed = sim.ares_foot_tiberium_damage(
        id,
        &rules,
        Some(rules.overlay_registry()),
        &mut FrameEffects::default(),
    );
    assert!(killed);
    assert_eq!(visceroids(&sim), [("Neutral".to_owned(), 5, 5)]);
}

#[test]
fn visceroid_needs_the_map_flag_and_a_cell_without_a_unit() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, _) = visceroid_scene();
    let coord = DriveCoord {
        x: 5 * 256 + 128,
        y: 5 * 256 + 128,
        z: 0,
    };
    let registry = Some(rules.overlay_registry());
    sim.session
        .read_map_tiberium_death_to_visceroid(Some(false));
    let before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(!sim.ares_spawn_visceroid(
        coord,
        "VISC",
        100,
        false,
        &rules,
        registry,
        &mut FrameEffects::default()
    ));
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        before,
        "no draw without the map flag"
    );

    sim.session.read_map_tiberium_death_to_visceroid(None);
    sim.substrate.raw_cell_occupation.mark_ground(
        5,
        5,
        crate::sim::occupancy::VEHICLE_OCCUPATION_BIT,
    );
    assert!(!sim.ares_spawn_visceroid(
        coord,
        "VISC",
        100,
        false,
        &rules,
        registry,
        &mut FrameEffects::default()
    ));
    assert_ne!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        before,
        "RandomRanged(0, 99)"
    );
    assert!(visceroids(&sim).is_empty());
}

#[test]
fn chain_reacting_ore_halves_and_blasts_power_times_the_loss() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for chain_reaction in [true, false] {
        let mut tiberium = tiberium_rules_text().replacen(
            "[Riparius]\n",
            "[Riparius]\nPower=4\nExplosionWarhead=TIBWH\n",
            1,
        );
        if chain_reaction {
            tiberium = tiberium.replace(
                "Tiberium=yes\nLand=Tiberium\n",
                "Tiberium=yes\nLand=Tiberium\nChainReaction=yes\n",
            );
        }
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[Warheads]\n0=TIBWH\n[TIBWH]\nCellSpread=1\nTiberium=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{tiberium}"
        )))
        .unwrap();
        let mut sim = Simulation::new();
        *sim.resolved_terrain = Some(flat_terrain(TEST_GRID_SIZE, TEST_GRID_SIZE));
        place_tiberium_on_map(&mut sim, (5, 5), ResourceType::Ore, 6);
        sim.overlay_grid
            .as_mut()
            .unwrap()
            .set_overlay_data(5, 5, 20);
        let warhead = rules.warhead("TIBWH").unwrap();
        let warhead_ref = sim.interner.intern("TIBWH");
        let (_, visits) = crate::sim::combat::receiver_fixture::trace_area_visits(|| {
            crate::sim::combat::world_receiver::apply_area_damage(
                &mut sim,
                &rules,
                Some(rules.overlay_registry()),
                crate::sim::projectile::ProjectileCoord::new(5 * 256 + 128, 5 * 256 + 128, 0),
                5,
                warhead,
                true,
                (RAD_NO_ATTACKER, None, warhead_ref),
                &mut FrameEffects::default(),
            )
        });
        let density = sim.overlay_grid.as_ref().unwrap().cell(5, 5).overlay_data;
        if chain_reaction {
            assert_eq!(density, 10);
            assert_eq!(visits.len(), 2);
            assert_eq!(visits[1]["damage"], 40);
            assert_eq!(visits[1]["warhead"], "TIBWH");
            assert_eq!(visits[1]["affects_tiberium"], false);
        } else {
            assert_eq!(density, 20);
            assert_eq!(visits.len(), 1);
        }
    }
}
