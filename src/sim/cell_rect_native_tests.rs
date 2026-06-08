#[test]
fn retained_playfield_query_does_not_relookup_a_dummy_alias() {
    use crate::map::cell_index::NativeCellIdentity;
    let terrain = flat_terrain(33, 33);
    let real = terrain.native_cell_identity((11, 10));
    terrain.stamp_dummy_cell_requested_coord(11, 10);
    terrain.test_set_dummy_cell_level_slope(4, 0);
    let before = terrain.shared_cell_dummy().snapshot();
    let bounds = Some(PlayfieldBounds {
        base: 16,
        off_fc: 0,
        off_100: 2,
        off_104: 16,
        off_108: 16,
    });

    let query = crate::map::resolved_terrain::NativeCellQuery::canonical(&terrain);
    assert!(retained_cell_is_in_playfield(real, bounds, &query));
    assert!(!retained_cell_is_in_playfield(
        NativeCellIdentity::Dummy,
        bounds,
        &query
    ));
    assert_eq!(terrain.shared_cell_dummy().snapshot(), before);
}

fn native_pair(value: &serde_json::Value) -> (i32, i32) {
    (
        value[0].as_i64().unwrap() as i32,
        value[1].as_i64().unwrap() as i32,
    )
}

fn native_fixture_terrain(vectors: &serde_json::Value) -> ResolvedTerrainGrid {
    let mut terrain = flat_terrain(512, 82);
    let allocated = vectors["allocated"].as_array().unwrap();
    assert_eq!(allocated.len(), 7);
    let coords: Vec<_> = allocated
        .iter()
        .map(|row| {
            let (x, y) = native_pair(row);
            let cell = terrain.cell_mut_for_test(x as u16, y as u16).unwrap();
            cell.level = row[2].as_i64().unwrap() as u8;
            cell.slope_type = row[3].as_u64().unwrap() as u8;
            (x as u16, y as u16)
        })
        .collect();
    terrain.test_set_native_allocated_cells(&coords);
    terrain
}
