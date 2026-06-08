use super::victim_tests::{emp, fire, missions, offline, rules, run, scene, spawn, step};
use crate::rules::ruleset::RuleSet;
use crate::sim::mission::MissionType;
use crate::sim::production::ProductionCategory;
use crate::sim::world::building_operational_state;
use crate::sim::world::{FrameEffects, Simulation};

fn building(sim: &mut Simulation, rules: &RuleSet, kind: &str, rx: u16, ry: u16) -> u64 {
    let id = finished(sim, rules, kind, "Americans", rx, ry);
    crate::sim::arena_fixture::discover(sim, id);
    crate::sim::arena_fixture::own(sim, id);
    id
}

fn finished(
    sim: &mut Simulation,
    rules: &RuleSet,
    kind: &str,
    owner: &str,
    rx: u16,
    ry: u16,
) -> u64 {
    let id = spawn(sim, rules, kind, owner, rx, ry);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .finish_building_construction_for_test();
    id
}

fn pulse(sim: &mut Simulation, rules: &RuleSet, source: u64, id: u64) {
    let centre = crate::sim::movement::ground_pose::object_get_coords(
        sim.entities().get(id).unwrap(),
        sim.resolved_terrain.as_ref(),
    );
    sim.apply_ares_emp_detonation(
        crate::sim::projectile::ProjectileCoord {
            x: centre.x,
            y: centre.y,
            z: centre.z,
        },
        Some(source),
        rules.warhead("EMPWH").unwrap(),
        rules,
        &mut FrameEffects::default(),
    );
}

#[test]
fn ares_emp_spares_a_tank_in_a_tank_bunker() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, _grid) = scene(&rules, false);
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 4, 4);
    let bunker = building(&mut sim, &rules, "NATBNK", 15, 10);
    let inside = spawn(&mut sim, &rules, "MTNK", "Americans", 15, 12);
    let beside = spawn(&mut sim, &rules, "MTNK", "Americans", 16, 12);
    sim.substrate
        .entities
        .get_mut(bunker)
        .unwrap()
        .bunker
        .set_bunker_occupant_for_test(Some(inside));
    sim.substrate
        .entities
        .get_mut(inside)
        .unwrap()
        .bunker
        .set_bunker_link_for_test(crate::sim::docking::bunker_link::BunkerLink::Installed(
            bunker,
        ));
    pulse(&mut sim, &rules, source, beside);
    assert!(
        emp(&sim, beside) > 0,
        "the pulse reaches the tank beside it"
    );
    assert_eq!(emp(&sim, inside), 0, "the bunkered tank is spared");
}

#[test]
fn ares_emp_on_a_construction_yard_holds_its_production_until_expiry() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, grid) = scene(&rules, false);
    let russians = sim.interner.intern("Russians");
    let source = spawn(&mut sim, &rules, "MTNK", "Americans", 4, 4);
    let yard = finished(&mut sim, &rules, "NACNST", "Russians", 15, 8);
    let plant = sim.interner.intern("NAPOWR");

    assert!(sim.production.factories_mut().test_enqueue_kernel(
        russians,
        ProductionCategory::Building,
        plant,
        1,
        rules.object("NAPOWR").unwrap().cost,
    ));
    assert!(
        crate::sim::production::construct_active_factory_fixture(
            &mut sim,
            &rules,
            russians,
            ProductionCategory::Building,
            plant,
        )
        .is_some()
    );
    let held = |sim: &Simulation| {
        sim.production
            .factories()
            .view(russians, ProductionCategory::Building)
            .map(|factory| factory.suspended)
    };
    assert_eq!(held(&sim), Some(false));
    pulse(&mut sim, &rules, source, yard);
    assert!(emp(&sim, yard) > 0, "the yard is hit");
    assert!(offline(&sim, yard));
    assert_eq!(held(&sim), Some(true), "Deactivate refreshed the queue");
    assert!(run(&mut sim, &rules, &grid, 200, |sim| emp(sim, yard) == 0));
    assert!(!offline(&sim, yard));
    assert_eq!(held(&sim), Some(false), "Reactivate refreshed it again");
}

#[test]
fn ares_emp_rides_out_of_a_repacking_yard_on_its_mcv() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(mut rules) = rules() else {
        return;
    };

    rules.set_buildup_control_for_test("GACNST", [0, 29, 1]);
    let (mut sim, grid) = scene(&rules, false);

    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().mcv_redeploy = true;
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 4, 4);
    let yard = building(&mut sim, &rules, "GACNST", 15, 8);

    assert!(sim.undeploy_building(yard, false, &rules, None, &mut FrameEffects::default()));
    assert_eq!(missions(&sim, yard).0, Some(MissionType::Selling));
    pulse(&mut sim, &rules, source, yard);
    assert!(emp(&sim, yard) > 0, "the repacking yard is hit");
    assert!(!offline(&sim, yard), "Selling defers the deactivation");
    sim.substrate
        .entities
        .get_mut(yard)
        .unwrap()
        .finish_pack_up_for_test();
    step(&mut sim, &rules, &grid);
    let mcv = sim
        .entities()
        .values()
        .find(|entity| {
            entity.lifecycle.object_alive() && sim.interner.resolve(entity.type_ref()) == "AMCV"
        })
        .expect("the yard repacked")
        .stable_id();
    assert!(emp(&sim, mcv) > 0, "the MCV took the yard's counter");
    assert!(run(&mut sim, &rules, &grid, 3, |sim| offline(sim, mcv)));
}

#[test]
fn ares_emp_lifts_a_gap_generators_gap_until_expiry() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, grid) = scene(&rules, false);
    let gun = spawn(&mut sim, &rules, "MTNK", "Russians", 12, 10);
    let gap = building(&mut sim, &rules, "GAGAP", 15, 10);
    building(&mut sim, &rules, "GAPOWR", 24, 24);
    let gapping = |sim: &Simulation| {
        sim.entities()
            .get(gap)
            .unwrap()
            .building
            .gap_generator
            .viewers()
            .values()
            .any(|deposit| deposit.active())
    };
    assert!(
        run(&mut sim, &rules, &grid, 60, |sim| gapping(sim)),
        "the powered generator gaps first"
    );
    assert!(
        fire(&mut sim, &rules, &grid, gun, gap, gap),
        "the generator is hit"
    );
    assert!(!gapping(&sim), "DisableStuff removed the gap at once");
    assert!(run(&mut sim, &rules, &grid, 200, |sim| emp(sim, gap) == 0));
    assert!(run(&mut sim, &rules, &grid, 5, |sim| gapping(sim)));
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_emp_holds_a_psychic_sensors_reveal_until_expiry() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, grid) = scene(&rules, false);
    for house in ["Americans", "Russians"] {
        let house = sim.interner.intern(house);
        crate::sim::superweapon::construct_house_supers(
            &mut sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.super_weapons,
            sim.session.binary_frame(),
            &rules,
            house,
            false,
        );
    }
    let americans = sim.interner.intern("Americans");
    let reveal = sim.interner.intern("PsychicRevealSpecial");
    let gun = spawn(&mut sim, &rules, "MTNK", "Russians", 12, 10);
    let sensor = building(&mut sim, &rules, "NAPSIS", 15, 9);
    building(&mut sim, &rules, "GAPOWR", 24, 24);
    let held = |sim: &Simulation| {
        let instance = &sim.super_weapons[&americans][&reveal];
        instance.is_active().then(|| instance.is_suspended())
    };
    assert!(
        run(&mut sim, &rules, &grid, 60, |sim| held(sim) == Some(false)),
        "granted and charging: {:?}",
        held(&sim)
    );
    assert!(
        fire(&mut sim, &rules, &grid, gun, sensor, sensor),
        "the sensor is hit"
    );
    assert!(
        run(&mut sim, &rules, &grid, 5, |sim| held(sim) == Some(true)),
        "held under EMP: {:?}",
        held(&sim)
    );
    assert!(run(&mut sim, &rules, &grid, 200, |sim| emp(sim, sensor) == 0));
    assert!(
        run(&mut sim, &rules, &grid, 5, |sim| held(sim) == Some(false)),
        "released at expiry: {:?}",
        held(&sim)
    );
}

#[test]
fn ares_emp_on_a_robot_control_center_takes_its_robots_offline() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, grid) = scene(&rules, false);
    let gun = spawn(&mut sim, &rules, "MTNK", "Russians", 12, 10);
    let center = building(&mut sim, &rules, "GAROBO", 15, 9);
    building(&mut sim, &rules, "GAPOWR", 24, 24);
    let robot = spawn(&mut sim, &rules, "ROBO", "Americans", 22, 16);
    let counted = |sim: &Simulation| {
        sim.entities()
            .get(center)
            .unwrap()
            .building
            .building_powered_center
            .is_counted()
    };
    assert!(run(&mut sim, &rules, &grid, 60, |sim| counted(sim)
        && !offline(sim, robot)));
    assert!(
        fire(&mut sim, &rules, &grid, gun, center, center),
        "the center is hit"
    );
    assert!(
        run(&mut sim, &rules, &grid, 5, |sim| offline(sim, robot)),
        "the center's off edge takes the robot offline"
    );
    assert!(run(&mut sim, &rules, &grid, 200, |sim| emp(sim, center) == 0));
    assert!(run(&mut sim, &rules, &grid, 5, |sim| !offline(sim, robot)));
}

#[test]
fn ares_emp_takes_a_charging_prism_supporter_out_of_its_network() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, grid) = scene(&rules, false);
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 2, 28);

    let master = building(&mut sim, &rules, "ATESLA", 14, 13);
    let supporter = building(&mut sim, &rules, "ATESLA", 14, 17);
    building(&mut sim, &rules, "GAPOWR", 24, 24);
    let mark = spawn(&mut sim, &rules, "HTNK", "Russians", 14, 8);
    crate::sim::arena_fixture::discover(&mut sim, mark);
    let feeds = |sim: &Simulation| {
        sim.entities()
            .get(supporter)
            .unwrap()
            .seldom
            .ares
            .ares_prism
            .support_target()
    };
    assert!(
        run(&mut sim, &rules, &grid, 120, |sim| feeds(sim)
            == Some(master)),
        "the master recruits the supporter"
    );
    pulse(&mut sim, &rules, source, supporter);
    assert!(emp(&sim, supporter) > 0, "the charging supporter is hit");
    step(&mut sim, &rules, &grid);
    assert_eq!(feeds(&sim), None);
    assert!(
        sim.entities()
            .get(supporter)
            .unwrap()
            .building
            .pending_building_fire
            .pending()
            .is_none()
    );
}

#[test]
fn ares_emp_takes_a_coil_a_garrisonable_building_and_cloning_vats_offline() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, grid) = scene(&rules, false);
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 2, 28);
    for rx in [22, 25] {
        building(&mut sim, &rules, "GAPOWR", rx, 2);
    }
    let victims = [
        building(&mut sim, &rules, "TESLA", 8, 14),
        building(&mut sim, &rules, "CANEWY05", 14, 14),
        building(&mut sim, &rules, "NACLON", 20, 14),
    ];
    for id in victims {
        pulse(&mut sim, &rules, source, id);
    }
    for id in victims {
        assert!(emp(&sim, id) > 0 && offline(&sim, id), "{id} is hit");
        assert_eq!(
            building_operational_state(
                &sim.substrate.entities,
                &sim.interner,
                &sim.power_states,
                sim.session.binary_frame(),
                id,
                &rules
            ),
            Some(false)
        );
    }
    assert!(run(&mut sim, &rules, &grid, 200, |sim| victims
        .iter()
        .all(|&id| emp(sim, id) == 0)));
    for id in victims {
        assert!(!offline(&sim, id), "{id} recovers");
        assert_eq!(
            building_operational_state(
                &sim.substrate.entities,
                &sim.interner,
                &sim.power_states,
                sim.session.binary_frame(),
                id,
                &rules
            ),
            Some(true)
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_emp_expiry_enables_an_unpowered_laser_fence_posts_stuff() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, grid) = scene(&rules, false);
    let source = spawn(&mut sim, &rules, "MTNK", "Russians", 2, 28);
    let post = building(&mut sim, &rules, "NASAM", 15, 10);
    let stuff = |sim: &Simulation| {
        sim.entities()
            .get(post)
            .unwrap()
            .building_art
            .stuff_enabled()
    };
    pulse(&mut sim, &rules, source, post);
    assert!(emp(&sim, post) > 0, "the post is hit");
    assert!(!stuff(&sim), "DisableStuff 0x452480 at the hit");
    assert!(run(&mut sim, &rules, &grid, 200, |sim| emp(sim, post) == 0));
    assert_eq!(
        building_operational_state(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            post,
            &rules
        ),
        Some(false),
        "no power plant"
    );
    assert!(stuff(&sim), "EnableStuff 0x452410 whatever the power");
    assert!(offline(&sim, post), "no Reactivate without power");
}
