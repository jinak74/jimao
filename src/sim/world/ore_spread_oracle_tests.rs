use super::*;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::queue_oracle_tests::{
    SuppliedFixture, compare_cells, compare_dummy, compare_overlay_state, compare_state,
    prepare_native_dummy, supplied_fixture,
};
use crate::sim::world::sim_construction::resolve_type_handles;
use serde_json::{Value, json};

fn world(
    row: &Value,
) -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let SuppliedFixture {
        registry,
        rules,
        grid,
        terrain,
        state,
        rng,
        entities,
        occupancy,
        interner,
        trees,
        sources,
    } = supplied_fixture(row);
    let mut sim = super::refinery_dock_oracle_tests::world_with(
        &rules,
        &crate::rules::ini_parser::IniFile::from_str("[Clear]\nBuildable=yes\n"),
        |base| *base = terrain,
    );
    *sim.overlay_grid = Some(grid);
    *sim.ore_growth_state = state;
    *sim.scenario_rng = rng;
    *sim.substrate.entities = entities;
    *sim.substrate.occupancy = occupancy;
    *sim.interner = interner;
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    *sim.terrain_objects.cell_index_mut_for_test() = trees;
    *sim.terrain_objects.spawning_cells_mut_for_test() = sources;
    let input = &row["input"];
    *sim.native_unique_ids = Some(
        crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(
            input["scenario_serial"].as_u64().unwrap_or(0) as u32,
        ),
    );
    let width = input["size"][0].as_i64().unwrap() as i32;
    let height = input["size"][1].as_i64().unwrap() as i32;
    *sim.playfield_bounds = Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
            width, 0, 0, width, height,
        ),
    );
    *sim.playfield_size_height = Some(height);
    *sim.ore_growth_config = OreGrowthConfig::for_test(
        input["grows"] == true,
        input["spreads"] == true,
        input["fast_growth"] == true,
    );
    prepare_native_dummy(sim.resolved_terrain.as_ref().unwrap());
    (sim, rules, registry)
}




#[test]
fn ore_rung_spreads_no_ore_under_a_landed_aircraft() {
    let Some((rules_ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art()
    else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let registry =
        crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&rules_ini, Some(&art_ini));
    let tib01 = registry.id_for_name("TIB01").expect("TIB01");

    let (source, target) = ((20, 20), (21, 20));
    let target_after_rung = |landed: bool| {
        let mut sim =
            super::refinery_dock_oracle_tests::world_with(&rules, &rules_ini, |terrain| {
                for (rx, ry) in [source, target] {
                    terrain
                        .cell_mut_for_test(rx, ry)
                        .expect("cell")
                        .allows_tiberium = true;
                }
            });
        *sim.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(0));
        let grid = sim.overlay_grid.as_mut().expect("overlay grid");
        grid.place_overlay(source.0, source.1, tib01, 11);
        let _ = grid.take_dirty_cells();
        let mut state = crate::sim::ore_growth::OreGrowthState::new(33, 33);
        state
            .rebuild_native_tiberium_queues_from_overlays(
                sim.overlay_grid.as_ref().expect("overlay grid"),
                &registry,
                &rules.tiberium_types,
                sim.resolved_terrain.as_ref(),
                &std::collections::BTreeSet::new(),
                true,
                true,
                sim.session.binary_frame(),
                (32, 32),
            )
            .unwrap();
        *sim.ore_growth_state = state;
        *sim.ore_growth_config = OreGrowthConfig::for_test(true, true, false);
        if landed {
            sim.spawn_object("ORCA", "Americans", target.0, target.1, 0, &rules)
                .expect("retail ORCA spawns");
            assert_eq!(
                sim.substrate
                    .raw_cell_occupation
                    .ground_bits(target.0, target.1)
                    & crate::sim::occupancy::OBJECT_OCCUPATION_BIT,
                crate::sim::occupancy::OBJECT_OCCUPATION_BIT,
                "the aircraft stands landed on the cell"
            );
        }
        sim.tick_ore_growth_rungs(&rules, Some(&registry)).unwrap();
        sim.overlay_grid
            .as_ref()
            .expect("overlay grid")
            .cell(target.0, target.1)
            .overlay_id
    };

    assert!(
        target_after_rung(false).is_some(),
        "the open control spreads ore onto the cell"
    );
    assert_eq!(
        target_after_rung(true),
        None,
        "no ore under the landed aircraft"
    );
}
