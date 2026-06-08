use super::*;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{
    NativeCellQuery, NativeLocalCellCursor, ResolvedTerrainGrid, test_clear_cell, test_grid,
};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::trigger_runtime::dispatch::trigger_action_context;
use crate::sim::vision::{FogState, OwnerVisibility};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn number(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn rng_hashes(sim: &Simulation) -> Value {
    let hash = |hex: String| {
        let bytes: Vec<_> = hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        crate::util::sha256::sha256_hex(&bytes)
    };
    json!({"scenario":hash(sim.scenario_rng.native_state_hex()),
        "main":hash(sim.main_rng.native_state_hex()),"mapgen":hash(sim.mapgen_rng.native_state_hex())})
}

fn supplied_cells(row: &Value) -> (ResolvedTerrainGrid, Vec<(u16, u16)>) {
    let mut terrain = test_grid(128, 128, test_clear_cell);
    let size = (number(&row["size"][0]), number(&row["size"][1]));

    let allocated: Vec<_> = (67..=115u16)
        .flat_map(|y| (44..=92u16).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            crate::map::playfield::size_diamond_contains(size.0, size.1, (x as i16, y as i16))
        })
        .collect();
    assert_eq!(
        allocated.len(),
        row["allocated_cells"].as_u64().unwrap() as usize
    );
    let source = &row["input"]["cell"];
    let identity =
        terrain.native_cell_identity((number(&source[0]) as i16, number(&source[1]) as i16));
    terrain.write_native_cell_level(identity, number(&row["input"]["level"]) as u8);
    let mut live = allocated.clone();
    if let Some(removed) = row["removed_cell"].as_array() {
        live.retain(|&(x, y)| {
            (i32::from(x), i32::from(y)) != (number(&removed[0]), number(&removed[1]))
        });
    }
    terrain.test_set_native_allocated_cells(&live);
    (terrain, allocated)
}

fn bounds(row: &Value) -> crate::map::playfield::PlayfieldBounds {
    let local = &row["local_size"];
    crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
        number(&row["size"][0]),
        number(&local[0]),
        number(&local[1]),
        number(&local[2]),
        number(&local[3]),
    )
}
