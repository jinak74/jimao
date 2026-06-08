use super::*;
use crate::sim::combat::threat_range::ScanMission;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::greatest_threat_represented;
use crate::sim::world::intern_rule_type_ids;
use crate::util::fixed_math::SimFixed;

fn repair_scan(rules: &RuleSet, offset: (i32, i32), mission: MissionType) -> (Option<u64>, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let ifv = sim
        .spawn_object("FV", "Americans", 16, 16, 64, rules)
        .expect("IFV");
    let (east, south) = (128 + offset.0, 128 + offset.1);
    let tank = sim
        .spawn_object(
            "MTNK",
            "Americans",
            16 + (east / 256) as u16,
            16 + (south / 256) as u16,
            64,
            rules,
        )
        .expect("Grizzly");

    crate::sim::arena_fixture::own(&mut sim, tank);
    let mode = rules.object("ENGINEER").expect("ENGINEER").ifv_mode;
    let ifv_type = rules.object("FV").expect("FV");
    sim.substrate
        .entities
        .get_mut(ifv)
        .unwrap()
        .set_gunner_weapon(mode, ifv_type, rules.ares());
    let grizzly = sim.substrate.entities.get_mut(tank).unwrap();
    grizzly
        .position
        .set_sub_x_for_test(SimFixed::from_num(east % 256));
    grizzly
        .position
        .set_sub_y_for_test(SimFixed::from_num(south % 256));
    grizzly.health.set_for_test(grizzly.health.current() / 2);
    let frame = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(ifv, MissionId::from_known(mission), frame)
        .unwrap();
    let pick = greatest_threat_represented(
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
        None,
        ifv,
        ScanMission::Guard,
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    (pick, tank)
}

#[test]
fn a_guarding_repair_ifv_walks_only_the_adjacent_cells() {
    guarding_repair_ifv_walk(false);
}

#[test]
fn ares_guarding_repair_ifv_walks_only_the_adjacent_cells() {
    guarding_repair_ifv_walk(true);
}

fn guarding_repair_ifv_walk(ares_way: bool) {
    let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (pick, tank) = repair_scan(rules, (256, 0), MissionType::Guard);
    assert_eq!(pick, Some(tank), "Guard: ring 1");
    let (pick, _) = repair_scan(rules, (384, 0), MissionType::Guard);
    assert_eq!(pick, None, "Guard: ring 2 is past the walk");
    let (pick, tank) = repair_scan(rules, (346, 346), MissionType::Guard);
    assert_eq!(pick, Some(tank), "Guard: the cutoff, not InRange");
    let (pick, _) = repair_scan(rules, (346, 346), MissionType::Move);
    assert_eq!(pick, None, "Move: InRange");
    let (pick, tank) = repair_scan(rules, (384, 0), MissionType::Move);
    assert_eq!(pick, Some(tank), "Move: inside RepairBullet's range");
    let (pick, _) = repair_scan(rules, (480, 0), MissionType::Move);
    assert_eq!(pick, None, "Move: past RepairBullet's range");
}
