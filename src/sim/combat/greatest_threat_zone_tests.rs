use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{RetailBattleRules, retail_battle_rules_with_map_patch};
use crate::sim::combat::threat_range::ScanMission;
use crate::sim::world::greatest_threat_represented;
use crate::sim::world::intern_rule_type_ids;

fn phobos_rules() -> Option<RetailBattleRules> {
    let rules = retail_battle_rules_with_map_patch(&IniFile::from_str(
        "[HTNK]\nTargetZoneScanType=any\n[MTNK]\nTargetZoneScanType=InRange\n\
         [APOC]\nTargetZoneScanType=nowhere\n",
    ))?;
    assert!(rules.rules.phobos());
    Some(rules)
}

fn hunt_takes_ship(rules: &RuleSet, hunter: &str, ship_x: u16) -> bool {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let hunter = sim
        .spawn_object(hunter, "Russians", 20, 24, 64, rules)
        .expect("tank on land");
    let ship = sim
        .spawn_object("DEST", "Americans", ship_x, 24, 64, rules)
        .expect("destroyer on water");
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
        None,
        hunter,
        ScanMission::Hunt,
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id)
        == Some(ship)
}

#[test]
#[ignore = "slow; CI runs it"]
fn phobos_any_hunts_a_ship_in_another_zone() {
    let Some(stock) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let Some(phobos) = phobos_rules() else {
        return;
    };
    assert!(!hunt_takes_ship(&stock.rules, "HTNK", 40));
    assert!(hunt_takes_ship(&phobos.rules, "HTNK", 40));
    let apocalypse = phobos.rules.object("APOC").unwrap();
    assert_eq!(apocalypse.target_zone_scan_type, TargetZoneScanType::Same);
    assert!(!hunt_takes_ship(&phobos.rules, "APOC", 40));
}

#[test]
fn phobos_inrange_hunts_a_ship_its_gun_reaches_from_the_shore() {
    let Some(phobos) = phobos_rules() else {
        return;
    };
    assert!(hunt_takes_ship(&phobos.rules, "MTNK", 26));
    assert!(!hunt_takes_ship(&phobos.rules, "MTNK", 40));
}
