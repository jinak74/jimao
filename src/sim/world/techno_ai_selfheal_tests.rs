use super::*;
use crate::map::playfield::PlayfieldBounds;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_combat_commit::terrain_cell_level;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_house_ownership::remove_house_self_heal;
use crate::sim::world::sim_house_ownership::remove_old_owner_self_heal;

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nRepairRate=.016\nSelfHealInfantryFrames=50\nSelfHealInfantryAmount=20\n\
         SelfHealUnitFrames=75\nSelfHealUnitAmount=5\n\
         [InfantryTypes]\n0=E1\n1=E2\n\
         [VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n0=ORCA\n\
         [BuildingTypes]\n0=GACNST\n1=CAHOSP\n2=CAMACH\n3=NAPOWR\n\
         [E1]\nStrength=125\nSpeed=4\nCost=100\n\
         [E2]\nStrength=125\nSpeed=4\nCost=100\nOrganic=no\n\
         [MTNK]\nStrength=300\nSpeed=7\nCost=700\nROT=5\n\
         [ORCA]\nStrength=200\nSpeed=14\nCost=1200\n\
         [GACNST]\nStrength=1000\nCost=2000\nFoundation=4x4\n\
         [CAHOSP]\nStrength=800\nCost=1000\nFoundation=2x2\nInfantryGainSelfHeal=1\n\
         [CAMACH]\nStrength=800\nCost=1000\nFoundation=2x2\nUnitsGainSelfHeal=1\n\
         [NAPOWR]\nStrength=750\nCost=800\nFoundation=2x2\nOrganic=yes\n\
         [Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("self-heal rules")
}

fn scene() -> (Simulation, RuleSet, InternedId) {
    let rules = rules();
    let mut sim = Simulation::with_seed(0x5E1F_4EA1);
    sim.fog.set_width_for_test(64);
    sim.fog.set_height_for_test(64);
    *sim.playfield_bounds = Some(PlayfieldBounds::from_normalized_local_size(
        64, 2, 2, 56, 52,
    ));
    intern_rule_type_ids(&mut sim.interner, &rules);
    let owner = sim.interner.intern("Soviet");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    (sim, rules, owner)
}

fn free_cell(sim: &Simulation) -> (u16, u16) {
    let bounds = sim.playfield_bounds.unwrap();
    (8u16..56)
        .flat_map(|ry| (8u16..56).map(move |rx| (rx, ry)))
        .find(|&(rx, ry)| bounds.contains_height_aware_packed(rx.into(), ry.into(), 0, 0))
        .expect("interior mode-one cell")
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, type_id: &str) -> u64 {
    let (rx, ry) = free_cell(sim);
    sim.spawn_object_at_height(type_id, "Soviet", rx, ry, 0, 0, rules)
        .expect("spawn")
}

#[test]
fn limbo_clamps_a_shortfall_at_zero() {
    let (mut sim, rules, owner) = scene();
    let shop = spawn(&mut sim, &rules, "CAMACH");
    assert_eq!(sim.houses[&owner].self_heal_units(), 1);

    remove_house_self_heal(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.houses,
        shop,
        &rules,
    );
    assert_eq!(sim.houses[&owner].self_heal_units(), 0);
    remove_house_self_heal(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.houses,
        shop,
        &rules,
    );
    assert_eq!(
        sim.houses[&owner].self_heal_units(),
        0,
        "clamped, not negative"
    );
}

#[test]
fn the_old_owners_share_requires_the_placed_byte() {
    let (mut sim, rules, owner) = scene();
    let hospital = spawn(&mut sim, &rules, "CAHOSP");
    assert_eq!(sim.houses[&owner].self_heal_infantry(), 1);

    sim.substrate
        .entities
        .get_mut(hospital)
        .unwrap()
        .building_art
        .set_actually_placed_for_test(false);
    remove_old_owner_self_heal(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.houses,
        hospital,
        owner,
        &rules,
    );
    assert_eq!(
        sim.houses[&owner].self_heal_infantry(),
        1,
        "the old house keeps its count while the building is not placed"
    );
}

#[test]
fn losing_one_of_three_hospitals_releases_one_share() {
    let (mut sim, rules, owner) = scene();
    let second = spawn(&mut sim, &rules, "CAHOSP");
    let _third = spawn(&mut sim, &rules, "CAHOSP");
    let fourth = spawn(&mut sim, &rules, "CAHOSP");
    assert_eq!(sim.houses[&owner].self_heal_infantry(), 3);

    let man = spawn(&mut sim, &rules, "E1");
    sim.substrate
        .entities
        .get_mut(man)
        .unwrap()
        .health
        .set_for_test(20);
    sim.session.set_binary_frame_for_test(50);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        man,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(man).unwrap().health.current(),
        80,
        "three shares pay SelfHealInfantryAmount(20) x 3"
    );

    let warhead = sim.intern("AP");
    for target in [fourth, second] {
        let hit = EntityDamageEvent::direct_receiver(
            target,
            1000,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        sim.commit_noncombat_aoe_hits(
            &rules,
            None,
            &[hit],
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    assert_eq!(
        sim.houses[&owner].self_heal_infantry(),
        1,
        "each destroyed hospital takes one share off the house"
    );

    sim.substrate
        .entities
        .get_mut(man)
        .unwrap()
        .health
        .set_for_test(20);
    sim.session.set_binary_frame_for_test(100);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        man,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(man).unwrap().health.current(),
        40,
        "one share left: 20 x 1"
    );
}

#[test]
fn only_infantry_and_units_reach_a_house_heal_arm() {
    let (mut sim, rules, owner) = scene();

    sim.houses.get_mut(&owner).unwrap().grant_self_heal(1, 1);
    let plant = spawn(&mut sim, &rules, "NAPOWR");
    let aircraft = spawn(&mut sim, &rules, "ORCA");
    for id in [plant, aircraft] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(40);
    }

    sim.session.set_binary_frame_for_test(150);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        plant,
        &rules,
    );
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        aircraft,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(plant).unwrap().health.current(),
        40,
        "a Structure never house-heals, Organic=yes included"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(aircraft)
            .unwrap()
            .health
            .current(),
        40,
        "an Aircraft never house-heals"
    );
}

#[test]
fn an_organic_no_infantry_takes_the_hospital_arm() {
    let (mut sim, rules, owner) = scene();
    let man = spawn(&mut sim, &rules, "E2");
    assert!(
        !rules.object("E2").unwrap().organic,
        "the fixture this pins is an Organic=no infantry"
    );
    sim.substrate
        .entities
        .get_mut(man)
        .unwrap()
        .health
        .set_for_test(100);

    sim.houses.get_mut(&owner).unwrap().grant_self_heal(1, 0);
    sim.session.set_binary_frame_for_test(150);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        man,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(man).unwrap().health.current(),
        120,
        "0x006FA8A9 admits Infantry before reading Organic"
    );

    let house = sim.houses.get_mut(&owner).unwrap();
    house.revoke_self_heal(1, 0);
    house.grant_self_heal(0, 1);
    sim.substrate
        .entities
        .get_mut(man)
        .unwrap()
        .health
        .set_for_test(100);
    sim.session.set_binary_frame_for_test(300);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        man,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(man).unwrap().health.current(),
        100,
        "an Infantry never takes the units arm, Organic=no included"
    );
}

#[test]
fn an_over_strength_or_dead_object_never_heals() {
    let (mut sim, rules, owner) = scene();
    let tank = spawn(&mut sim, &rules, "MTNK");
    sim.houses.get_mut(&owner).unwrap().grant_self_heal(0, 1);

    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .health
        .set_for_test(320);
    sim.session.set_binary_frame_for_test(75);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        tank,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(tank).unwrap().health.current(),
        320,
        "an over-strength object is skipped, not clamped down"
    );

    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .health
        .set_for_test(0);
    sim.session.set_binary_frame_for_test(150);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        tank,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(tank).unwrap().health.current(),
        0,
        "0x006FA7AC rejects a zero-Health object"
    );
}

#[test]
fn the_heal_stops_at_full_strength() {
    let (mut sim, rules, owner) = scene();
    let tank = spawn(&mut sim, &rules, "MTNK");
    let strength = rules.object("MTNK").unwrap().strength;
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .health
        .set_for_test(strength - 3);
    sim.houses.get_mut(&owner).unwrap().grant_self_heal(0, 2);

    sim.session.set_binary_frame_for_test(75);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        tank,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(tank).unwrap().health.current(),
        strength,
        "0x6FA852 clamps the added step to Strength - Health"
    );

    sim.session.set_binary_frame_for_test(150);
    house_self_heal_step(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &sim.resolved_terrain,
        tank,
        &rules,
    );
    assert_eq!(
        sim.substrate.entities.get(tank).unwrap().health.current(),
        strength,
        "a full-strength object never overshoots"
    );
}

#[test]
fn the_production_ai_stage_consumes_the_hospital_count() {
    let (mut sim, rules, owner) = scene();

    spawn(&mut sim, &rules, "CAHOSP");
    assert_eq!(sim.houses[&owner].self_heal_infantry(), 1);

    let infantry = spawn(&mut sim, &rules, "E1");
    sim.substrate
        .entities
        .get_mut(infantry)
        .unwrap()
        .health
        .set_for_test(40);

    sim.session.set_binary_frame_for_test(50);
    sim.object_ai_stage(Some(&rules));
    assert_eq!(
        sim.substrate
            .entities
            .get(infantry)
            .unwrap()
            .health
            .current(),
        60,
        "the production AI stage applies SelfHealInfantryAmount x the count"
    );

    let hospital = sim
        .substrate
        .entities
        .values()
        .find(|entity| entity.category() == crate::map::entities::EntityCategory::Structure)
        .map(|entity| entity.stable_id())
        .expect("hospital");
    remove_house_self_heal(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.houses,
        hospital,
        &rules,
    );
    assert_eq!(sim.houses[&owner].self_heal_infantry(), 0);
    sim.session.set_binary_frame_for_test(100);
    sim.object_ai_stage(Some(&rules));
    assert_eq!(
        sim.substrate
            .entities
            .get(infantry)
            .unwrap()
            .health
            .current(),
        60,
        "no ability, no pulse"
    );
}

#[test]
fn missing_house_self_heal_keys_retain_constructor_defaults_and_completed_building_grants() {
    let (mut sim, _rules, owner) = scene();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nRepairRate=.016\n\
         [InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n\
         [BuildingTypes]\n0=CAHOSP\n1=CAMACH\n\
         [E1]\nStrength=125\nSpeed=4\nCost=100\n\
         [MTNK]\nStrength=300\nSpeed=6\nCost=700\n\
         [CAHOSP]\nStrength=800\nCost=1000\nFoundation=2x2\nInfantryGainSelfHeal=1\n\
         [CAMACH]\nStrength=800\nCost=1000\nFoundation=2x2\nUnitsGainSelfHeal=1\n",
    ))
    .expect("rules without the SelfHeal keys");
    assert_eq!(rules.general.self_heal_infantry_frames, 1000);
    assert_eq!(rules.general.self_heal_infantry_amount, 1);
    assert_eq!(rules.general.self_heal_unit_frames, 1000);
    assert_eq!(rules.general.self_heal_unit_amount, 1);
    let hospital = spawn(&mut sim, &rules, "CAHOSP");
    let machine_shop = spawn(&mut sim, &rules, "CAMACH");
    assert_eq!(sim.houses[&owner].self_heal_infantry(), 1);
    assert_eq!(sim.houses[&owner].self_heal_units(), 1);
    let infantry = spawn(&mut sim, &rules, "E1");
    let tank = spawn(&mut sim, &rules, "MTNK");
    for actor in [infantry, tank] {
        sim.substrate
            .entities
            .get_mut(actor)
            .unwrap()
            .health
            .set_for_test(10);
    }
    for (frame, expected) in [(999, 10), (1000, 11), (1001, 11)] {
        sim.session.set_binary_frame_for_test(frame);
        for actor in [infantry, tank] {
            house_self_heal_step(
                &sim.interner,
                &sim.session,
                &mut sim.substrate,
                &sim.houses,
                &sim.resolved_terrain,
                actor,
                &rules,
            );
            assert_eq!(
                sim.entities().get(actor).unwrap().health.current(),
                expected
            );
        }
    }

    let other = sim.interner.intern("Other");
    sim.houses
        .register(HouseState::new(other, 1, None, false, 0, 10));
    for building in [hospital, machine_shop] {
        sim.change_owner_with_rules(building, other, &rules, None, &mut FrameEffects::empty());
    }
    assert_eq!(sim.houses[&owner].self_heal_infantry(), 0);
    assert_eq!(sim.houses[&owner].self_heal_units(), 0);
    assert_eq!(sim.houses[&other].self_heal_infantry(), 1);
    assert_eq!(sim.houses[&other].self_heal_units(), 1);
    sim.session.set_binary_frame_for_test(2000);
    for actor in [infantry, tank] {
        house_self_heal_step(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &sim.houses,
            &sim.resolved_terrain,
            actor,
            &rules,
        );
        assert_eq!(sim.entities().get(actor).unwrap().health.current(), 11);
    }
}

#[test]
#[ignore = "needs a retail install; set RA2_DIR and pass --ignored"]
fn the_mechanism_runs_on_a_real_map() {
    let dir = std::env::var("RA2_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            crate::test_fixture::game_config()
                .ok()
                .map(|config| config.paths.ra2_dir)
        })
        .expect("set RA2_DIR (or a config.toml with ra2_dir) to run this test");
    let mut scene = crate::headless_scenario::load(&dir, "Arena.mmx", 0x5E1F_4EA1)
        .expect("load the retail map");
    let runtime = &mut scene.runtime;

    let has_hospital = runtime
        .simulation
        .entities()
        .values()
        .any(|entity| runtime.simulation.resolve(entity.type_ref()) == "CATHOSP");
    assert!(
        has_hospital,
        "Arena.mmx should place a Tech Hospital for this test"
    );
    {
        let parses_gain = runtime.resources.rules.object("CATHOSP").unwrap();
        assert_eq!(
            parses_gain.infantry_gain_self_heal, 1,
            "the production loader must read InfantryGainSelfHeal from retail rules"
        );
        assert_eq!(parses_gain.units_gain_self_heal, 0);
    }

    let owner = runtime.simulation.session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let cadence = runtime.resources.rules.general.self_heal_infantry_frames;
    assert_eq!(cadence, 50, "retail SelfHealInfantryFrames");

    let site = {
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let registry = Some(runtime.resources.rules.overlay_registry());
        let hospital = rules.object("CATHOSP").unwrap();
        (6i16..70)
            .flat_map(|ry| (6i16..70).map(move |rx| (rx, ry)))
            .find(|&(rx, ry)| {
                terrain_cell_level(sim.resolved_terrain.as_ref(), rx as u16, ry as u16).is_some()
                    && crate::sim::build_site::can_place_building_at(
                        sim.playfield_bounds(),
                        sim.object_placement_scope_depth(),
                        &sim.substrate.occupancy,
                        &sim.substrate.raw_cell_occupation,
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.houses,
                        sim.resolved_terrain.as_ref(),
                        sim.overlay_grid.as_ref(),
                        rules,
                        registry,
                        hospital,
                        (rx, ry),
                        Some(owner),
                        None,
                        None,
                    )
            })
            .expect("a placeable hospital site on the retail map")
    };
    let level = terrain_cell_level(
        runtime.simulation.resolved_terrain.as_ref(),
        site.0 as u16,
        site.1 as u16,
    )
    .unwrap();

    let (hospital, infantry, strength) = {
        let rules = &runtime.resources.rules;
        let hospital = runtime
            .simulation
            .spawn_object(
                "CATHOSP",
                &owner_name,
                site.0 as u16,
                site.1 as u16,
                0,
                rules,
            )
            .expect("spawn the hospital on an admitted site");
        runtime.simulation.grand_opening(
            hospital,
            false,
            false,
            rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );

        let mut infantry = None;
        'place: for distance in 0i16..8 {
            for (rx, ry) in [
                (site.0 + distance, site.1),
                (site.0 - distance, site.1),
                (site.0, site.1 + distance),
                (site.0, site.1 - distance),
            ] {
                if rx <= 0 || ry <= 0 {
                    continue;
                }
                if terrain_cell_level(
                    runtime.simulation.resolved_terrain.as_ref(),
                    rx as u16,
                    ry as u16,
                ) != Some(level)
                {
                    continue;
                }
                if let Some(id) = runtime.simulation.spawn_object(
                    "E1",
                    &owner_name,
                    rx as u16,
                    ry as u16,
                    0,
                    rules,
                ) {
                    infantry = Some(id);
                    break 'place;
                }
            }
        }
        let infantry = infantry.expect("an admitted cell for the G.I. near the hospital");
        let strength = rules.object("E1").unwrap().strength;
        (hospital, infantry, strength)
    };
    assert_eq!(
        runtime.simulation.houses[&owner].self_heal_infantry(),
        1,
        "the opening granted the house its infantry count"
    );
    let _ = hospital;

    runtime
        .simulation
        .substrate
        .entities
        .get_mut(infantry)
        .unwrap()
        .health
        .set_for_test(strength / 2);

    let start = strength / 2;
    let mut previous = start;
    let mut heals: Vec<(u32, u32, i32)> = Vec::new();
    for _ in 0..(cadence as usize * 3) {
        let due = take_due_commands(
            &runtime.simulation.session,
            &mut runtime.simulation.pending_commands,
        );
        let before = runtime.simulation.session.binary_frame();
        runtime
            .advance_frame(
                &due,
                crate::headless_scenario::SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("frame");
        let after = runtime.simulation.session.binary_frame();
        let current = runtime
            .simulation
            .substrate
            .entities
            .get(infantry)
            .map(|entity| entity.health.current());
        if let Some(current) = current
            && current != previous
        {

            heals.push((before, after, current - previous));
            previous = current;
        }
    }
    let current = runtime
        .simulation
        .substrate
        .entities
        .get(infantry)
        .expect("the G.I. is alive")
        .health
        .current();
    assert!(
        current > start,
        "the hospital must heal its owner's infantry on a real map: {start} -> {current}"
    );
    assert!(
        !heals.is_empty(),
        "at least one heal step was observed over {} frames",
        cadence as usize * 3
    );

    let amount = runtime.resources.rules.general.self_heal_infantry_amount;
    for (before, after, delta) in &heals {
        let runs_on = if (*before as i32) % cadence == 0 {
            *before
        } else {
            *after
        };
        assert_eq!(
            (runs_on as i32) % cadence,
            0,
            "a heal landed off the SelfHealInfantryFrames cadence (frames {before}->{after})"
        );
        assert_eq!(
            *delta, amount,
            "each step adds SelfHealInfantryAmount at one hospital (frame {runs_on})"
        );
    }
}
