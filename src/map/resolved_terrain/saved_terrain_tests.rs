#[test]
fn saved_burrowing_permissions_follow_current_tile_and_survive_asset_rebinding() {

    let Some(bytes) = crate::rules::retail_ini_fixture::retail_ini_bytes("snowmd.ini") else {
        return;
    };
    let ini = IniFile::from_bytes(&bytes).unwrap();
    assert!(
        !ini.section("TileSet0000")
            .unwrap()
            .is_present("AllowBurrowing")
    );
    let theater = synthetic_theater_from_ini(&bytes);
    let clear = i32::from(theater.lookup.bounds()[0].start);

    assert!(
        !ini.section("TileSet0021")
            .unwrap()
            .read_bool("AllowBurrowing", true)
    );
    let water = i32::from(theater.lookup.bounds()[21].start);
    assert!(theater.lookup.allows_burrowing(clear as u16));
    assert!(!theater.lookup.allows_burrowing(water as u16));

    let mut grid = test_flat_ground_grid(1);
    grid.bind_asset_catalogs(
        Some(&theater),
        None,
        None,
        None,
        false,
        0,
        Default::default(),
    );
    grid.cell_mut(0, 0).unwrap().final_tile_index = water;
    let mut replacement = DynamicTerrainCellState::capture(grid.cell(0, 0).unwrap());
    assert!(!grid.tile_allows_burrowing(replacement.final_tile_index));
    replacement.final_tile_index = clear;
    assert!(grid.apply_dynamic_cell_state(0, 0, &replacement));
    assert!(grid.tile_allows_burrowing(grid.cell(0, 0).unwrap().final_tile_index));
    assert!(grid.tile_allows_burrowing(-1));
    assert!(grid.tile_allows_burrowing(theater.lookup.len() as i32));

    let encoded = save_codec::serialize(&grid.capture_saved_template().unwrap()).unwrap();
    let saved: SavedTerrainTemplate = save_codec::deserialize(&encoded).unwrap();
    let mut restored = saved.restore_values(SharedCellDummy::fresh()).unwrap();
    let changed = synthetic_theater_from_ini(
        format!(
            "[TileSet0000]\nTilesInSet={water}\nFileName=clear\n\
             [TileSet0001]\nTilesInSet=1\nFileName=water\nAllowBurrowing=yes\n"
        )
        .as_bytes(),
    );
    assert!(changed.lookup.allows_burrowing(water as u16));

    restored.bind_asset_catalogs(
        Some(&changed),
        None,
        None,
        None,
        false,
        0,
        Default::default(),
    );
    replacement.final_tile_index = water;
    assert!(restored.apply_dynamic_cell_state(0, 0, &replacement));
    assert!(!restored.tile_allows_burrowing(restored.cell(0, 0).unwrap().final_tile_index));
}

#[test]
fn saved_terrain_roundtrip_retains_materialized_values_without_constructor_effects() {
    let mut grid = test_grid(2, 2, test_clear_cell);
    grid.native_allocated = Some(vec![true, false, true, true].into());
    grid.radar_color_valid = vec![true, false, true, false].into();
    grid.cells[0].radar_left = [0; 3];
    grid.cells[0].radar_right = [0; 3];
    grid.cells[1].radar_left = [123, 45, 67];
    grid.cells[2].source_tile_index = 1234;
    grid.cells[2].final_tile_index = 0xffff;
    grid.cells[2].variant = 7;
    grid.cells[2].legacy_ice_byte = 0x80;
    grid.cells[2].terrain_object_occupation = Some(7);
    grid.cells[2].bridge_facts.raw_flags = 0x1_2580;
    grid.cells[2].tube_index = Some(TubeId(0));
    grid.native_tube_indices = [-32768, 234, 0, -1]
        .map(NativeTubeCellIndex::from_raw)
        .to_vec();
    grid.tube_facts = vec![TubeFact::explicit((0xffff, 3), (7, 4), -19, vec![3, -1, 7])];
    grid.tube_native_ids = vec![Some(42_013)];
    grid.tile_animations = vec![TerrainTileAnimation {
        rx: 1,
        ry: 1,
        anim_name: "WA01X".into(),
        world_x: 357,
        world_y: -461,
        world_z: 512,
        z_adjust: -7,
    }];
    grid.cell_mut(1, 1).unwrap().level = 7;
    let saved = grid.capture_saved_template().unwrap();
    let value = serde_json::to_value(&saved).unwrap();
    let encoded = save_codec::serialize(&saved).unwrap();
    let decoded: SavedTerrainTemplate = save_codec::deserialize(&encoded).unwrap();
    let dummy = SharedCellDummy::fresh();
    let mut restored = decoded.restore_values(dummy.clone()).unwrap();
    assert_eq!(restored.cells(), grid.cells());
    assert_eq!(restored.native_allocated, grid.native_allocated);
    assert_eq!(restored.radar_color_valid, grid.radar_color_valid);
    assert_eq!(restored.native_tube_indices, grid.native_tube_indices);
    assert_eq!(restored.tube_native_ids, grid.tube_native_ids);
    assert_eq!(restored.tile_animations(), grid.tile_animations());
    assert!(restored.shared_cell_dummy().same_identity(&dummy));
    assert!(
        !restored
            .shared_cell_dummy()
            .same_identity(&grid.shared_cell_dummy())
    );
    assert_eq!(restored.mutation_epoch(), 0);
    assert!(restored.bridge_recalc_catalog.is_none());
    assert_eq!(
        serde_json::to_value(restored.capture_saved_template().unwrap()).unwrap(),
        value
    );
    let mut replacement = DynamicTerrainCellState::capture(restored.cell(0, 1).unwrap());
    replacement.final_tile_index = 4321;
    replacement.level = 2;
    assert!(restored.apply_dynamic_cell_state(0, 1, &replacement));
    assert_eq!(restored.cell(0, 1).unwrap().legacy_ice_byte, 0x80);
}

#[test]
fn saved_terrain_rejects_malformed_planes_coordinates_and_references() {
    let good =
        serde_json::to_value(test_flat_ground_grid(2).capture_saved_template().unwrap()).unwrap();
    let mut corruptions = Vec::new();
    for field in ["cells", "radar_color_valid", "native_tube_indices"] {
        let mut bad = good.clone();
        bad[field].as_array_mut().unwrap().pop();
        corruptions.push(bad);
    }
    let mut bad = good.clone();
    bad["native_allocated"] = serde_json::json!([true]);
    corruptions.push(bad);
    let mut bad = good.clone();
    bad["cells"][0]["rx"] = serde_json::json!(1);
    corruptions.push(bad);
    let mut bad = good.clone();
    bad["cells"][0]["tube_index"] = serde_json::json!(0);
    corruptions.push(bad);
    let mut bad = good.clone();
    bad["tube_native_ids"] = serde_json::json!([42]);
    corruptions.push(bad);
    let mut bad = good.clone();
    bad["width"] = serde_json::json!(1025);
    corruptions.push(bad);
    let mut bad = good;
    bad["tile_animations"] = serde_json::json!([{
        "rx": 8, "ry": 0, "anim_name": "WA01X", "world_x": 0,
        "world_y": 0, "world_z": 0, "z_adjust": 0,
    }]);
    corruptions.push(bad);
    for bad in corruptions {
        let saved: SavedTerrainTemplate = serde_json::from_value(bad).unwrap();
        assert!(saved.validate().is_err());
        assert!(saved.restore_values(SharedCellDummy::fresh()).is_err());
    }
}

#[test]
fn saved_terrain_refuses_a_slope_past_the_tables() {
    let good =
        serde_json::to_value(test_flat_ground_grid(2).capture_saved_template().unwrap()).unwrap();
    for (slope, admitted) in [(20, true), (21, false)] {
        let mut saved = good.clone();
        saved["cells"][3]["slope_type"] = serde_json::json!(slope);
        let saved: SavedTerrainTemplate = serde_json::from_value(saved).unwrap();
        assert_eq!(saved.validate().is_ok(), admitted, "slope {slope}");
        assert_eq!(
            saved.restore_values(SharedCellDummy::fresh()).is_ok(),
            admitted,
            "slope {slope}"
        );
    }
}
