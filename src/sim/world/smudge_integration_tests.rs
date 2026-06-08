use super::Simulation;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::smudge_grid::{SmudgeCell, SmudgeGrid};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::sim_map_services::commit_smudge_request_inline;
use crate::sim::world::sim_map_services::install_playfield_from_map_header;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::time_warp::trigger_clear_all_smudges;

#[test]
#[ignore = "slow; CI runs it"]
fn signed_empty_smudge_footprints_still_construct_on_an_occupied_cell() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::sim::combat::SmudgeSpawnRequest;
    use crate::sim::combat::smudge_dispatch::AnimMiddleMarks;
    use crate::sim::native_identity::NativeUniqueIdCursor;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::smudge_grid::SimCoord;

    let Some((root, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    for changes in ["Width=0", "Height=-1"] {
        let mut layers = RulesLayerStack::new(root.clone());
        layers.push(
            RulesLayerKind::Scenario,
            crate::rules::ini_parser::IniFile::from_str(&format!("[CRATER11]\n{changes}\n")),
        );
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap();
        let selected = rules.smudge_types.find_by_name("CRATER11").unwrap();
        let occupied = SmudgeCell {
            type_id: rules.smudge_types.find_by_name("CRATER01"),
            ..SmudgeCell::default()
        };
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
        *sim.overlay_grid = Some(OverlayGrid::new(32, 32));
        let mut marks = SmudgeGrid::new(32, 32);
        marks.test_force_set(10, 10, occupied);
        let _ = marks.drain_dirty();
        *sim.smudge_grid = Some(marks);
        *sim.native_unique_ids_mut_for_test() =
            Some(NativeUniqueIdCursor::for_synthetic_simulation());
        let rng = sim.scenario_rng.native_state_hex();
        let dummy =
            effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy)
                .snapshot();
        commit_smudge_request_inline(
            sim.object_placement_scope_depth(),
            &mut sim.substrate.next_stable_object_id,
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.resolved_terrain,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            sim.session.binary_frame(),
            &rules,
            Some(rules.overlay_registry()),
            SmudgeSpawnRequest::AnimMiddle {
                coord: SimCoord {
                    x: 2688,
                    y: 2688,
                    z: 0,
                },
                marks: AnimMiddleMarks {
                    scorch: false,
                    crater: true,
                    force_big_craters: false,
                    width: 30,
                    height: 30,
                },
            },
        );
        sim.apply_call_follow_ups_for_test(&rules);
        let marks = sim.smudge_grid.as_ref().unwrap();
        let objects: Vec<_> = marks.objects().collect();
        assert_eq!(
            objects.len(),
            1,
            "{changes} must select the empty footprint"
        );
        assert_eq!(objects[0].1.type_id(), selected);
        assert!(!objects[0].1.object_alive() && objects[0].1.in_limbo());
        assert_eq!(
            native_identity_cursor(sim.native_unique_ids.as_ref()),
            Some(1)
        );
        assert_eq!(marks.iter_occupied().count(), 1);
        assert_eq!(*marks.cell(10, 10), occupied);
        assert_eq!(
            effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy)
                .snapshot(),
            dummy
        );
        assert_eq!(sim.scenario_rng.native_state_hex(), rng);
    }
}

fn build_test_sim_with_seed(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    let mut grid = SmudgeGrid::new(16, 16);

    grid.test_force_set(
        2,
        3,
        SmudgeCell {
            type_id: Some(0),
            frame_offset: 0,
        },
    );

    let w: u8 = 2;
    for dy in 0..2u16 {
        for dx in 0..2u16 {
            grid.test_force_set(
                5 + dx,
                5 + dy,
                SmudgeCell {
                    type_id: Some(1),
                    frame_offset: (dx as u8) + (dy as u8) * w,
                },
            );
        }
    }

    *sim.smudge_grid = Some(grid);
    sim
}

fn advance_n(sim: &mut Simulation, n: u32) {
    for _ in 0..n {
        sim.advance_tick(&[], None, None, None, 33);
    }
}

#[test]
fn smudge_state_hash_stable_across_advance_tick() {

    let mut sim_a = build_test_sim_with_seed(42);
    let mut sim_b = build_test_sim_with_seed(42);

    for tick in 0..100 {
        advance_n(&mut sim_a, 1);
        advance_n(&mut sim_b, 1);
        assert_eq!(
            sim_a.state_hash(),
            sim_b.state_hash(),
            "state_hash diverged at tick {} (sim_a.tick={}, sim_b.tick={})",
            tick,
            sim_a.session.tick(),
            sim_b.session.tick(),
        );
    }

    let occ_a = sim_a
        .smudge_grid
        .as_ref()
        .map(|g| g.iter_occupied().count())
        .unwrap_or(0);
    let occ_b = sim_b
        .smudge_grid
        .as_ref()
        .map(|g| g.iter_occupied().count())
        .unwrap_or(0);
    assert_eq!(occ_a, occ_b);
    assert_eq!(occ_a, 5, "expected 1 (1x1) + 4 (2x2) = 5 occupied cells");
}

#[test]
fn smudge_grid_survives_snapshot_roundtrip() {

    let mut sim_orig = build_test_sim_with_seed(7);
    advance_n(&mut sim_orig, 25);

    *sim_orig.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash_at_save = sim_orig.state_hash();
    let bytes = GameSnapshot::save(&sim_orig, 0, 0, "smudge_roundtrip_test", 0);
    let snap = GameSnapshot::load(&bytes).expect("snapshot load must succeed");
    let mut sim_restored = snap.sim;

    assert_eq!(
        sim_restored.state_hash(),
        hash_at_save,
        "restored sim must hash identically to the source at save time",
    );

    let orig_cells: Vec<_> = sim_orig
        .smudge_grid
        .as_ref()
        .unwrap()
        .iter_occupied()
        .map(|(rx, ry, c)| (rx, ry, c.type_id, c.frame_offset))
        .collect();
    let restored_cells: Vec<_> = sim_restored
        .smudge_grid
        .as_ref()
        .unwrap()
        .iter_occupied()
        .map(|(rx, ry, c)| (rx, ry, c.type_id, c.frame_offset))
        .collect();
    assert_eq!(
        orig_cells, restored_cells,
        "SmudgeGrid contents must round-trip through bincode unchanged",
    );

    advance_n(&mut sim_orig, 25);
    advance_n(&mut sim_restored, 25);
    assert_eq!(
        sim_orig.state_hash(),
        sim_restored.state_hash(),
        "original and restored sim must reach identical state after 25 more ticks",
    );
}

#[test]
fn gsi_04_11_smudge_dirty_flush_publishes_tactical_then_radar_per_cell() {
    let mut sim = Simulation::with_seed(3);
    let mut grid = SmudgeGrid::new(8, 8);
    for (rx, ry) in [(3, 4), (4, 4), (3, 5), (4, 5)] {
        grid.test_force_set(
            rx,
            ry,
            SmudgeCell {
                type_id: Some(1),
                frame_offset: ((rx - 3) + (ry - 4) * 2) as u8,
            },
        );
    }
    *sim.smudge_grid = Some(grid);
    Simulation::flush_smudge_dirty(&mut sim.smudge_grid, &mut sim.dirty_cells);

    let expected = vec![(3, 4), (4, 4), (3, 5), (4, 5)];
    assert_eq!(sim.dirty_cells.tactical_for_test(), expected);
    assert_eq!(sim.dirty_cells.radar(), expected);
    assert_eq!(sim.dirty_cells.radar_generation(), 4);
    assert!(sim.smudge_grid.as_mut().unwrap().drain_dirty().is_empty());
}
