use crate::sim::house_state::HouseState;
use crate::sim::world::greatest_threat_represented;

const EXTRA: &str = "[CombatDamage]\nFireSupress=3\n\
     [InfantryTypes]\n2=SUPMAN\n[VehicleTypes]\n0=SCOUTCAR\n[BuildingTypes]\n1=OWNHUT\n\
     [SUPMAN]\nSpeed=4\nSpeedType=Foot\nStrength=75\nPrimary=SupGun\n\
     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
     [SupGun]\nDamage=10\nRange=8\nROF=60\nProjectile=TestShot\nWarhead=TestWH\nSupress=yes\n\
     [TestShot]\nROT=0\n[TestWH]\nVerses=100%\n\
     [SCOUTCAR]\nStrength=500\nSpeed=6\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [OWNHUT]\nFoundation=2x2\nStrength=200\n";

fn hunt_with_hut(hut: (u16, u16)) -> (Option<u64>, u64, u64) {
    let (mut sim, rules, registry) =
        crate::sim::world::entry_test_fixture::fixture_with_rules(EXTRA);
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let owner = sim.intern(name);
        sim.houses.get_or_register_for_test(owner, || {
            HouseState::new(owner, index as u8, None, false, 0, 10)
        });
    }
    let scanner = sim
        .spawn_object("SUPMAN", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let near = sim
        .spawn_object("SCOUTCAR", "Russians", 17, 15, 0, &rules)
        .unwrap();
    let far = sim
        .spawn_object("SCOUTCAR", "Russians", 12, 15, 0, &rules)
        .unwrap();
    sim.spawn_object("OWNHUT", "Americans", hut.0, hut.1, 0, &rules)
        .unwrap();
    let held = greatest_threat_represented(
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
        &rules,
        Some(&registry),
        scanner,
        super::super::ScanMission::Hunt,
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    (held, near, far)
}

#[test]
fn a_supress_scanner_avoids_a_car_beside_its_own_building() {
    let (held, _, far) = hunt_with_hut((18, 16));
    assert_eq!(held, Some(far));
}

#[test]
fn a_building_on_the_fire_supress_ring_is_not_counted() {
    let (held, near, _) = hunt_with_hut((20, 15));
    assert_eq!(held, Some(near));
}
