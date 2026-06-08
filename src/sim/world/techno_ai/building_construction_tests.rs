use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::sim::components::BuildingUp;
use crate::sim::world::PlacementEvidence;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use serde_json::Value;

fn constructed(control: [i32; 3], origin: i32) -> (Simulation, RuleSet, u64) {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[BuildingTypes]\n0=B\n[B]\nStrength=100\n",
    ))
    .unwrap();
    rules.set_buildup_control_for_test("B", control);
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(origin as u32);
    sim.session.game_options_mut_for_test().game_speed = 0;
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        test_flat_ground_grid(16),
    );
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let id = sim
        .spawn_object_limbo_at_height("B", "Americans", 5, 5, 0, 0, &rules)
        .unwrap();
    assert!(
        sim.reveal_constructed_object_at_height(
            id,
            5,
            5,
            0,
            0,
            PlacementEvidence::EvaluateMark,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_some()
    );
    (sim, rules, id)
}
