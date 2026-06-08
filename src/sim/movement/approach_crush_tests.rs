use super::ApproachCrush;
use crate::rules::retail_ini_fixture::retail_unlayered_rules;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::foot_approach::unit_approach_head;
use crate::sim::world::Simulation;
use crate::util::native_x87::object_distance;
use std::cell::Cell;

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, cell: (u16, u16)) -> u64 {
    sim.spawn_object(kind, owner, cell.0, cell.1, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn target(sim: &mut Simulation, actor: u64, target: u64) {
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(target)));
}

fn start_mission(sim: &mut Simulation, actor: u64, mission: MissionType) {
    let now = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(actor, MissionId::from_known(mission), now)
        .unwrap();
    let _ = sim.substrate.mission_commence_exact(actor, now);
}

fn set_nav_com(sim: &mut Simulation, actor: u64, nav: NavTargetRef) {
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(nav));
}

#[test]
fn computer_crusher_heads_for_a_crushable_target_within_reach() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let head = |rhino_owner: &str,
                victim: (&str, &str, (u16, u16)),
                setup: &dyn Fn(&mut Simulation, u64)| {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x7414E0);
        let rhino = spawn(&mut sim, &rules, "HTNK", rhino_owner, (10, 10));
        let (kind, owner, cell) = victim;
        let victim = spawn(&mut sim, &rules, kind, owner, cell);
        target(&mut sim, rhino, victim);
        setup(&mut sim, rhino);
        unit_approach_head(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rhino,
            &rules,
        ) == Some(NavTargetRef::object(victim))
    };
    let none = |_: &mut Simulation, _: u64| {};
    assert!(head("Russians", ("E1", "Americans", (11, 10)), &none));
    assert!(!head("Americans", ("E1", "Russians", (11, 10)), &none));
    assert!(!head("Russians", ("E1", "Americans", (12, 10)), &none));
    assert!(!head("Russians", ("MTNK", "Americans", (11, 10)), &none));
    assert!(!head(
        "Russians",
        ("E1", "Americans", (11, 10)),
        &|sim, rhino| set_nav_com(sim, rhino, NavTargetRef::cell(4, 4))
    ));
    assert!(!head(
        "Russians",
        ("E1", "Americans", (11, 10)),
        &|sim, _| {
            *sim.house_alliances_mut_for_test() = crate::map::houses::HouseAllianceMap::from([(
                "RUSSIANS".to_string(),
                std::collections::BTreeSet::from(["AMERICANS".to_string()]),
            )]);
        }
    ));
}

#[test]
fn battle_fortress_heads_for_infantry_it_targets() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let head = |owner: &str, victim: (&str, &str), passive: bool| {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x741603);
        let fortress = spawn(&mut sim, &rules, "BFRT", owner, (10, 10));
        let victim = spawn(&mut sim, &rules, victim.0, victim.1, (17, 10));
        target(&mut sim, fortress, victim);
        sim.substrate
            .entities
            .get_mut(fortress)
            .unwrap()
            .passive_scan
            .set_passively_acquired_target_for_test(passive);
        unit_approach_head(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            fortress,
            &rules,
        ) == Some(NavTargetRef::object(victim))
    };
    assert!(head("Americans", ("E1", "Russians"), false));
    assert!(!head("Americans", ("E1", "Russians"), true));
    assert!(head("Russians", ("E1", "Americans"), true));
    assert!(!head("Americans", ("NAPOWR", "Russians"), false));
}

#[test]
fn a_crush_charge_takes_the_per_cell_range_stop() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D882F);
    let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (11, 10));
    let gi = spawn(&mut sim, &rules, "E1", "Americans", (12, 10));
    target(&mut sim, rhino, gi);
    start_mission(&mut sim, rhino, MissionType::Attack);
    set_nav_com(&mut sim, rhino, NavTargetRef::object(gi));
    sim.per_cell_process(
        rhino,
        crate::sim::movement::PerCellReason::Arrival,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let entity = sim.substrate.entities.get(rhino).unwrap();
    assert_eq!(entity.navigation.nav_com(), None);
    assert!(sim.substrate.entities.contains(gi));
    assert_eq!(
        unit_approach_head(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rhino,
            &rules
        ),
        Some(NavTargetRef::object(gi))
    );
}
