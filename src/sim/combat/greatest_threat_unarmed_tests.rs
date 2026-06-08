use super::*;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;
use crate::sim::world::greatest_threat_represented;

const EXTRA: &str = "[InfantryTypes]\n2=THIEFMAN\n3=SPYMAN\n4=PLAINMAN\n5=GUNMAN\n\
     [VehicleTypes]\n0=SCOUTCAR\n1=TRAINCAR\n\
     [THIEFMAN]\nVehicleThief=yes\nSpeed=4\nSpeedType=Foot\nStrength=75\nGuardRange=5\n\
     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
     [SPYMAN]\nInfiltrate=yes\nSpeed=4\nSpeedType=Foot\nStrength=75\n\
     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
     [PLAINMAN]\nSpeed=4\nSpeedType=Foot\nStrength=75\n\
     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
     [GUNMAN]\nSpeed=4\nSpeedType=Foot\nStrength=75\nPrimary=TestGun\n\
     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
     [TestGun]\nDamage=10\nRange=6\nROF=60\nProjectile=TestShot\nWarhead=TestWH\n\
     [TestShot]\nROT=0\n[TestWH]\nVerses=100%\n\
     [SCOUTCAR]\nStrength=500\nSpeed=6\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [TRAINCAR]\nStrength=500\nSpeed=6\nIsTrain=yes\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n";

fn unarmed_scene() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let (mut sim, rules, registry) =
        crate::sim::world::entry_test_fixture::fixture_with_rules(EXTRA);
    for (index, (name, human)) in [("Americans", false), ("Russians", true)]
        .into_iter()
        .enumerate()
    {
        let owner = sim.intern(name);
        sim.houses.get_or_register_for_test(owner, || {
            HouseState::new(owner, index as u8, None, human, 0, 10)
        });
    }
    (sim, rules, registry)
}

fn pick(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    scanner: u64,
    mission: super::super::ScanMission,
) -> Option<u64> {
    greatest_threat_represented(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        rules,
        Some(registry),
        scanner,
        mission,
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id)
}

#[test]
fn unarmed_vehicle_thief_hunt_picks_the_enemy_vehicle_over_closer_infantry() {
    let (mut sim, rules, registry) = unarmed_scene();
    let thief = sim
        .spawn_object("THIEFMAN", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let closer_infantry = sim
        .spawn_object("ENGINEER", "Russians", 16, 15, 0, &rules)
        .unwrap();
    let car = sim
        .spawn_object("SCOUTCAR", "Russians", 17, 15, 0, &rules)
        .unwrap();
    let actor = sim.substrate.entities.get(thief).unwrap();
    let object = rules.object("THIEFMAN").unwrap();
    assert!(!is_armed(
        actor,
        object,
        &sim.substrate.entities,
        &rules,
        &sim.interner
    ));

    let held = pick(
        &mut sim,
        &rules,
        &registry,
        thief,
        super::super::ScanMission::Hunt,
    );
    assert_eq!(held, Some(car));
    assert_ne!(held, Some(closer_infantry));
}

#[test]
fn vehicle_thief_hunt_skips_a_train_for_a_farther_car() {
    let (mut sim, rules, registry) = unarmed_scene();
    let thief = sim
        .spawn_object("THIEFMAN", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let train = sim
        .spawn_object("TRAINCAR", "Russians", 16, 15, 0, &rules)
        .unwrap();
    let car = sim
        .spawn_object("SCOUTCAR", "Russians", 19, 15, 0, &rules)
        .unwrap();
    let held = pick(
        &mut sim,
        &rules,
        &registry,
        thief,
        super::super::ScanMission::Hunt,
    );
    assert_ne!(held, Some(train), "a thief never picks a train");
    assert_eq!(held, Some(car));
}

#[test]
fn unarmed_vehicle_thief_area_guard_picks_the_vehicle_within_guard_range() {
    let (mut sim, rules, registry) = unarmed_scene();
    let thief = sim
        .spawn_object("THIEFMAN", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let car = sim
        .spawn_object("SCOUTCAR", "Russians", 17, 15, 0, &rules)
        .unwrap();

    let held = pick(
        &mut sim,
        &rules,
        &registry,
        thief,
        super::super::ScanMission::AreaGuard,
    );
    assert_eq!(held, Some(car));
}

#[test]
fn unarmed_infiltrator_scan_runs_clears_the_latch_and_holds_nothing() {
    let (mut sim, rules, registry) = unarmed_scene();
    let spy = sim
        .spawn_object("SPYMAN", "Americans", 15, 15, 0, &rules)
        .unwrap();
    sim.spawn_object("SCOUTCAR", "Russians", 17, 15, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(spy)
        .unwrap()
        .seldom
        .foot_retarget_after_stop
        .mark_stopped_cannot_fire();
    assert_eq!(
        pick(
            &mut sim,
            &rules,
            &registry,
            spy,
            super::super::ScanMission::Hunt
        ),
        None
    );
    assert!(
        !sim.substrate
            .entities
            .get(spy)
            .unwrap()
            .foot_retarget_after_stop(),
        "the scan entered Foot and its empty result cleared +0x688"
    );

    assert_eq!(
        pick(
            &mut sim,
            &rules,
            &registry,
            spy,
            super::super::ScanMission::Hunt
        ),
        None
    );
}

#[test]
fn unarmed_plain_infantryman_returns_before_the_foot_scan() {
    let (mut sim, rules, registry) = unarmed_scene();
    let plain = sim
        .spawn_object("PLAINMAN", "Americans", 15, 15, 0, &rules)
        .unwrap();
    sim.spawn_object("SCOUTCAR", "Russians", 17, 15, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(plain)
        .unwrap()
        .seldom
        .foot_retarget_after_stop
        .mark_stopped_cannot_fire();
    assert_eq!(
        pick(
            &mut sim,
            &rules,
            &registry,
            plain,
            super::super::ScanMission::Hunt
        ),
        None
    );
    assert!(
        sim.substrate
            .entities
            .get(plain)
            .unwrap()
            .foot_retarget_after_stop(),
        "the override returned before Foot 0x004D9920; +0x688 stands"
    );
}

#[test]
fn an_armed_scanner_keeps_its_pick() {
    let (mut sim, rules, registry) = unarmed_scene();
    let gunman = sim
        .spawn_object("GUNMAN", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let car = sim
        .spawn_object("SCOUTCAR", "Russians", 17, 15, 0, &rules)
        .unwrap();
    let actor = sim.substrate.entities.get(gunman).unwrap();
    let object = rules.object("GUNMAN").unwrap();
    assert!(is_armed(
        actor,
        object,
        &sim.substrate.entities,
        &rules,
        &sim.interner
    ));
    assert_eq!(
        pick(
            &mut sim,
            &rules,
            &registry,
            gunman,
            super::super::ScanMission::Hunt
        ),
        Some(car)
    );
}

#[test]
fn unarmed_computer_engineer_returns_its_house_lost_building() {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture();
    let owner = sim.intern("Americans");
    sim.houses
        .get_or_register_for_test(owner, || HouseState::new(owner, 0, None, false, 0, 10));
    let building = sim
        .spawn_object("CABHUT", "Americans", 17, 15, 0, &rules)
        .unwrap();
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 14, 15, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .health
        .set_for_test(1);
    let actor = sim.substrate.entities.get(engineer).unwrap();
    let object = rules.object("ENGINEER").unwrap();
    assert!(!is_armed(
        actor,
        object,
        &sim.substrate.entities,
        &rules,
        &sim.interner
    ));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .record_lost_building(building);

    assert_eq!(
        pick(
            &mut sim,
            &rules,
            &registry,
            engineer,
            super::super::ScanMission::AreaGuard
        ),
        Some(building)
    );
}

#[test]
fn unarmed_engineer_scans_holds_nothing_and_clears_the_latch() {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture();
    let owner = sim.intern("Americans");
    sim.houses
        .get_or_register_for_test(owner, || HouseState::new(owner, 0, None, false, 0, 10));
    let building = sim
        .spawn_object("CABHUT", "Americans", 17, 15, 0, &rules)
        .unwrap();
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 14, 15, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .health
        .set_for_test(1);
    sim.substrate
        .entities
        .get_mut(engineer)
        .unwrap()
        .seldom
        .foot_retarget_after_stop
        .mark_stopped_cannot_fire();
    assert_eq!(
        pick(
            &mut sim,
            &rules,
            &registry,
            engineer,
            super::super::ScanMission::AreaGuard
        ),
        None
    );
    assert!(
        !sim.substrate
            .entities
            .get(engineer)
            .unwrap()
            .foot_retarget_after_stop(),
        "the implied-infiltrate scan entered Foot; its empty result cleared +0x688"
    );
}

#[test]
fn unarmed_engineer_takes_a_damaged_own_building_in_guard_range() {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[ENGINEER]\nGuardRange=5\n[CABHUT]\nCapturable=yes\nCost=800\n",
    );
    let owner = sim.intern("Americans");
    sim.houses
        .get_or_register_for_test(owner, || HouseState::new(owner, 0, None, false, 0, 10));
    let building = sim
        .spawn_object("CABHUT", "Americans", 17, 15, 0, &rules)
        .unwrap();
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 14, 15, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .health
        .set_for_test(1);
    assert_eq!(
        pick(
            &mut sim,
            &rules,
            &registry,
            engineer,
            super::super::ScanMission::AreaGuard
        ),
        Some(building)
    );
}

#[test]
fn human_engineer_scans_nothing_even_with_a_lost_building() {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture();
    let owner = sim.intern("Russians");
    sim.houses
        .get_or_register_for_test(owner, || HouseState::new(owner, 1, None, true, 0, 10));
    let building = sim
        .spawn_object("CABHUT", "Russians", 17, 15, 0, &rules)
        .unwrap();
    let engineer = sim
        .spawn_object("ENGINEER", "Russians", 14, 15, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .health
        .set_for_test(1);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .record_lost_building(building);
    assert_eq!(
        pick(
            &mut sim,
            &rules,
            &registry,
            engineer,
            super::super::ScanMission::AreaGuard
        ),
        None
    );
}
