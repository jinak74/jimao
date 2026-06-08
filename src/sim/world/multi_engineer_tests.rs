use super::*;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::mission::MissionId;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::scenario_session::ScenarioGameMode;

fn scene(rules: &RuleSet, mode: ScenarioGameMode, multi_engineer: bool) -> (Simulation, u64) {
    scene_with(rules, "GAPOWR", mode, multi_engineer)
}

fn scene_with(
    rules: &RuleSet,
    type_id: &str,
    mode: ScenarioGameMode,
    multi_engineer: bool,
) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x519D82);
    sim.session.set_game_mode(mode);
    sim.session.game_options_mut_for_test().multi_engineer = multi_engineer;
    let building = sim
        .spawn_object(type_id, "Americans", 10, 10, 0, rules)
        .expect("building spawns");
    (sim, building)
}

fn enter(sim: &mut Simulation, rules: &RuleSet, building: u64) -> bool {
    let engineer = sim
        .spawn_object("ENGINEER", "Russians", 13, 10, 0, rules)
        .expect("ENGINEER spawns");
    sim.substrate
        .mission_assign_exact(engineer, MissionId::from_known(MissionType::Capture), 0)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(engineer)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::Object { id: building }));
    foot_set_location_marked(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        engineer,
        DriveCoord {
            x: 10 * 256 + 128,
            y: 10 * 256 + 128,
            z: 0,
        },
        rules,
        None,
    );
    let result = sim
        .infantry_per_cell_building_entry(engineer, rules, None, &mut FrameEffects::default())
        .unwrap();
    assert!(result.return_before_foot);
    sim.substrate
        .entities
        .get(engineer)
        .is_some_and(|engineer| engineer.is_object_alive())
}

fn health_and_owner(sim: &Simulation, building: u64) -> (i32, &str) {
    let building = sim.substrate.entities.get(building).unwrap();
    (
        building.health.current(),
        sim.interner.resolve(building.owner()),
    )
}

#[test]
fn multi_engineers_wear_a_hostile_building_to_its_red_line_then_capture_it() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    assert_eq!(rules.general.condition_red, 0.25);
    assert_eq!(rules.object("GAPOWR").unwrap().strength, 750);
    let (mut sim, building) = scene(rules, ScenarioGameMode::Skirmish, true);
    let mut seen = Vec::new();
    for _ in 0..3 {
        let alive = enter(&mut sim, rules, building);
        let (health, owner) = health_and_owner(&sim, building);
        seen.push((alive, health, owner.to_string()));
    }
    assert_eq!(
        seen,
        [
            (false, 422, "Americans".to_string()),
            (false, 94, "Americans".to_string()),
            (false, 94, "Russians".to_string()),
        ]
    );

    let (mut sim, building) = scene(rules, ScenarioGameMode::Skirmish, true);
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .health
        .set_for_test(400);
    assert!(!enter(&mut sim, rules, building));
    assert_eq!(health_and_owner(&sim, building), (93, "Americans"));
}

#[test]
fn multi_engineers_damage_selling_and_uncapturable_buildings_too() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, plant) = scene(rules, ScenarioGameMode::Skirmish, true);
    sim.substrate
        .mission_assign_exact(plant, MissionId::from_known(MissionType::Selling), 0)
        .unwrap();
    assert!(!enter(&mut sim, rules, plant));
    assert_eq!(health_and_owner(&sim, plant), (422, "Americans"));

    let pillbox = rules.object("GAPILL").unwrap();
    assert!(!pillbox.capturable);
    let (mut sim, building) = scene_with(rules, "GAPILL", ScenarioGameMode::Skirmish, true);
    assert!(!enter(&mut sim, rules, building));

    assert_eq!(health_and_owner(&sim, building), (225, "Americans"));
}

#[test]
fn without_multi_engineer_the_first_engineer_captures() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    for (mode, multi_engineer) in [
        (ScenarioGameMode::Skirmish, false),
        (ScenarioGameMode::Campaign, true),
    ] {
        let (mut sim, building) = scene(rules, mode, multi_engineer);
        assert!(!enter(&mut sim, rules, building));
        assert_eq!(health_and_owner(&sim, building), (750, "Russians"));
    }
}
