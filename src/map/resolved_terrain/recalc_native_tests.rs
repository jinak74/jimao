pub fn bridge_constructor_terrain() -> ResolvedTerrainGrid {
    let theater = synthetic_theater_from_ini(
        b"[TileSet0000]\nTilesInSet=1\nFileName=source\nSetName=Plain\n",
    );
    let tmp = gsi_04_02_last_tiles_tmp_bytes(11, [0; 3], [0; 3]);
    let (_directory, assets) = gsi_04_02_asset_manager_with_loose_tmps(&[("source01.tem", &tmp)]);
    let rules = TerrainRules::from_ini(&IniFile::from_str(
        "[Clear]\nWheel=100%\n[Road]\nWheel=100%\n",
    ));
    let cells = (0..33)
        .flat_map(|y| {
            (0..33).map(move |x| {
                let mut cell = make_test_cell(x, y);
                cell.final_tile_index = 0;
                cell.final_sub_tile = 0;
                cell.level = 6;
                cell
            })
        })
        .collect();
    let mut grid = ResolvedTerrainGrid::from_cells(33, 33, cells);
    grid.native_allocated = Some(
        (0..33)
            .flat_map(|y| (0..33).map(move |x| (12..=20).contains(&x) && (12..=20).contains(&y)))
            .collect::<Vec<_>>()
            .into(),
    );
    grid.bridge_recalc_catalog = Some(Arc::new(BridgeRecalcCatalog::for_tiles(
        &theater,
        &assets,
        &rules,
        false,
        0,
        [0],
    )));
    grid
}

pub fn install_bridge_batch_test_catalog(grid: &mut ResolvedTerrainGrid, slope: bool) {
    install_repair_test_catalog(grid, (11, u8::from(slope)), (11, 0), true);
}

pub fn install_ordinary_repair_test_catalog(grid: &mut ResolvedTerrainGrid) {
    install_repair_test_catalog(grid, (11, 0), (11, 0), false);
}

pub fn install_no_registered_tiles_test_catalog(
    grid: &mut ResolvedTerrainGrid,
    rules: &TerrainRules,
) {
    let theater = synthetic_theater_from_ini(b"");
    assert_eq!(theater.lookup.len(), 0);
    let (_directory, assets) = gsi_04_02_asset_manager_with_loose_tmps(&[]);
    grid.bridge_recalc_catalog = Some(Arc::new(BridgeRecalcCatalog::for_tiles(
        &theater,
        &assets,
        rules,
        false,
        0,
        [],
    )));
}

pub fn install_bridge_query_test_catalog(grid: &mut ResolvedTerrainGrid, width: u8, tiles: &[u16]) {
    let theater = synthetic_theater_from_ini(
        b"[TileSet0000]\nTilesInSet=1\nFileName=source\nSetName=Plain\n",
    );
    let mut tmp = vec![0u8; 16 + usize::from(width) * 4];
    tmp[0..4].copy_from_slice(&u32::from(width).to_le_bytes());
    tmp[4..8].copy_from_slice(&1u32.to_le_bytes());
    tmp[8..12].copy_from_slice(&60u32.to_le_bytes());
    tmp[12..16].copy_from_slice(&30u32.to_le_bytes());
    let (_directory, assets) = gsi_04_02_asset_manager_with_loose_tmps(&[("source01.tem", &tmp)]);
    let rules = TerrainRules::from_ini(&IniFile::from_str("[Clear]\nFoot=100%\n"));
    let mut catalog = BridgeRecalcCatalog::for_tiles(&theater, &assets, &rules, false, 0, [0]);
    for &tile in tiles {
        catalog = catalog.with_fixture_files(tile, &assets, &["source01.tem"], [0; 64]);
    }
    grid.bridge_recalc_catalog = Some(Arc::new(catalog));
}

pub fn install_tunnel_repair_test_catalog(grid: &mut ResolvedTerrainGrid) {
    install_repair_test_catalog(grid, (11, 0), (5, 0), false);
}

pub fn install_water_repair_test_catalog(grid: &mut ResolvedTerrainGrid) {
    install_repair_test_catalog(grid, (11, 0), (9, 0), false);
}

pub fn install_clear_test_catalog(grid: &mut ResolvedTerrainGrid, ramp: u8) {
    install_repair_test_catalog(grid, (0, 0), (0, ramp), false);
}

fn install_repair_test_catalog(
    grid: &mut ResolvedTerrainGrid,
    first: (u8, u8),
    second: (u8, u8),
    wheel_only: bool,
) {
    grid.bridge_recalc_catalog = crate::test_fixture::once_per_process(
        ("repair test catalog", first, second, wheel_only),
        || Some(Arc::new(repair_test_catalog(first, second, wheel_only))),
    );
}

fn repair_test_catalog(
    (first_terrain, first_ramp): (u8, u8),
    (second_terrain, second_ramp): (u8, u8),
    wheel_only: bool,
) -> BridgeRecalcCatalog {
    let theater = synthetic_theater_from_ini(
        b"[TileSet0000]\nTilesInSet=2\nFileName=source\nSetName=Plain\n",
    );
    let mut first = gsi_04_02_last_tiles_tmp_bytes(first_terrain, [0; 3], [0; 3]);
    first[62] = first_ramp;
    let mut second = gsi_04_02_last_tiles_tmp_bytes(second_terrain, [0; 3], [0; 3]);
    second[62] = second_ramp;
    let (_directory, assets) = gsi_04_02_asset_manager_with_loose_tmps(&[
        ("source01.tem", &first),
        ("source02.tem", &second),
    ]);
    let rules_text: String = crate::rules::terrain_rules::LandType::ALL
        .iter()
        .take(9)
        .map(|land| format!("[{}]\n{}", land.section_name(),if wheel_only {"Wheel=100%\n"} else {"Foot=100%\nTrack=100%\nWheel=100%\nFloat=100%\nHover=100%\nAmphibious=100%\nFloatBeach=100%\nBuildable=yes\n"}))
        .collect();
    let rules = TerrainRules::from_ini(&IniFile::from_str(&rules_text));
    BridgeRecalcCatalog::for_tiles(&theater, &assets, &rules, false, 0, [0, 1])

        .with_fixture_files(0, &assets, &["source01.tem"], [0; 64])
}

#[test]
fn resident_recalc_distinguishes_uncached_unavailable_and_native_sparse() {
    let theater =
        synthetic_theater_from_ini(b"[TileSet0000]\nTilesInSet=5\nFileName=tile\nSetName=Plain\n");
    let valid = gsi_04_02_last_tiles_tmp_bytes(11, [0; 3], [0; 3]);
    let mut sparse = valid.clone();
    sparse[16..20].copy_from_slice(&0u32.to_le_bytes());
    let (_directory, assets) = gsi_04_02_asset_manager_with_loose_tmps(&[
        ("tile01.tem", &valid),
        ("tile02.tem", &sparse),
        ("tile04.tem", &[0; 4]),
    ]);
    let rules = TerrainRules::from_ini(&IniFile::from_str("[Clear]\nWheel=100%\n"));
    let catalog = Arc::new(BridgeRecalcCatalog::for_tiles(
        &theater,
        &assets,
        &rules,
        false,
        0,
        0..4,
    ));
    assert_eq!(
        catalog.metadata(0, 0).unwrap().unwrap().subtile_entry_valid,
        Some(true)
    );
    for (tile, sub) in [(0, 1), (0, 255), (1, 0)] {
        let metadata = catalog.metadata(tile, sub).unwrap().unwrap();
        assert!(metadata.tmp_file_valid);
        assert_eq!(metadata.subtile_entry_valid, Some(false));
    }
    for tile in [2, 3] {
        assert!(matches!(
            catalog.metadata(tile, 0),
            Err(BridgeRecalcCatalogError::Unavailable { .. })
        ));
    }
    assert!(matches!(
        catalog.metadata(4, 0),
        Err(BridgeRecalcCatalogError::Uncached { tile: 4 })
    ));
    for tile in [-1, 5, 0xFFFF, i32::MAX] {
        assert!(catalog.metadata(tile, 0).unwrap().is_none());
    }
    for tile in [2, 3, 4] {
        assert_resident_source_rejection_preserves_cell(catalog.clone(), tile);
    }
}

fn assert_resident_source_rejection_preserves_cell(catalog: Arc<BridgeRecalcCatalog>, tile: i32) {
    let registry = OverlayTypeRegistry::from_ini(
        &IniFile::from_str(
            "[Road]\nWheel=37%\n[OverlayTypes]\n0=EARLY\n\
             [EARLY]\nLand=Road\nNoUseTileLandType=yes\n",
        ),
        None,
    );
    let mut cell = make_test_cell(0, 0);
    cell.final_tile_index = tile;
    let mut grid = ResolvedTerrainGrid::from_cells(1, 1, vec![cell]);
    grid.bridge_recalc_catalog = Some(catalog);
    let before = DynamicTerrainCellState::capture(&grid.cells[0]);
    assert!(matches!(
        grid.recalc_resident_bridge_cell(
            0,
            FinalizedOverlayCell::from_parts(0, 0),
            2,
            &registry,
            None,
        ),
        Err(LoadCellRecalcError::ResidentInput(_))
    ));
    assert_eq!(
        DynamicTerrainCellState::capture(&grid.cells[0]),
        before,
        "rejected early-overlay source {tile} must leave the live cell unchanged"
    );
}

#[test]
fn resident_recalc_rejects_unadmitted_lifecycle_requirements() {
    for (declaration, raw_land, effect) in [
        (
            "ShadowCaster=yes\nShadowTiles=1\n",
            11,
            "declared shadow policy",
        ),
        (
            "[Plain]\nTile01Anim=FIRE\nTile01AttachesTo=0\n",
            11,
            "terrain animation attachment",
        ),
        ("", 5, "Tube land"),
    ] {
        let ini =
            format!("[TileSet0000]\nTilesInSet=1\nFileName=tile\nSetName=Plain\n{declaration}");
        let theater = synthetic_theater_from_ini(ini.as_bytes());
        let tmp = gsi_04_02_last_tiles_tmp_bytes(raw_land, [0; 3], [0; 3]);
        let (_directory, assets) = gsi_04_02_asset_manager_with_loose_tmps(&[("tile01.tem", &tmp)]);
        let catalog = BridgeRecalcCatalog::for_tiles(
            &theater,
            &assets,
            &TerrainRules::default(),
            false,
            0,
            [0],
        );
        assert!(
            matches!(catalog.metadata(0, 0),
                Err(BridgeRecalcCatalogError::Unsupported { effect: actual, .. }) if actual == effect
            ),
            "{effect}"
        );
        assert_resident_source_rejection_preserves_cell(Arc::new(catalog), 0);
    }
}

#[test]
#[ignore = "requires RA2_DIR and JIMAO_C3Y02MD_MAP / JIMAO_C3Y03MD_MAP"]
fn retail_bridge_catalog_after_normal_map_loading() {
    let retail = std::env::var("RA2_DIR").expect("retail directory");
    let mut total_wood = 0;
    let mut total_ordinary = 0;
    for (variable, fallback) in [
        ("JIMAO_C3Y02MD_MAP", "c3y02md.map"),
        ("JIMAO_C3Y03MD_MAP", "c3y03md.map"),
    ] {
        let map = std::env::var(variable).unwrap_or_else(|_| fallback.into());
        let began = std::time::Instant::now();
        let scenario =
            crate::headless_scenario::load(std::path::Path::new(&retail), &map, 0xB21D6E5).unwrap();
        let loaded_in = began.elapsed();
        let sim = scenario.sim();
        let mut terrain = sim.resolved_terrain.as_ref().unwrap().clone();
        let concrete = terrain.concrete_bridge_set_base();
        let wood = terrain.wood_bridge_set_base();
        let indices: Vec<_> = terrain
            .cells
            .iter()
            .enumerate()
            .filter_map(|(index, cell)| {
                let in_concrete =
                    concrete >= 0 && (concrete..concrete + 16).contains(&cell.final_tile_index);
                let in_wood = wood >= 0 && (wood..wood + 16).contains(&cell.final_tile_index);
                if in_wood {
                    total_wood += 1;
                }
                let structural = cell.bridge_facts.raw_flags & 0x500 != 0;
                if structural && !in_concrete && !in_wood {
                    total_ordinary += 1;
                }
                (in_concrete || in_wood || structural).then_some(index)
            })
            .collect();
        assert!(!indices.is_empty());
        for &index in &indices {
            let cell = &terrain.cells[index];
            let coord = (cell.rx, cell.ry);
            let input = (cell.final_tile_index, cell.final_sub_tile);
            let overlay = sim
                .overlay_grid
                .as_ref()
                .unwrap()
                .finalized_map_cell(coord.0, coord.1)
                .unwrap();
            terrain
                .recalc_resident_bridge_cell(
                    index,
                    overlay,
                    -1,
                    scenario.runtime.resources.rules.overlay_registry(),
                    sim.playfield_bounds(),
                )
                .unwrap_or_else(|error| panic!("{fallback} {coord:?} source{input:?}: {error}"));
            terrain
                .refresh_resident_bridge_presentation(index, &mut || {
                    panic!("native fixture table is warm")
                })
                .unwrap_or_else(|error| {
                    panic!("{fallback} {coord:?} presentation{input:?}: {error}")
                });
        }
        println!(
            "{fallback}: normal loading {loaded_in:?}; resident Recalc/presentation accepted {} bridge/under-span cells after loader assets dropped",
            indices.len()
        );
    }
    assert!(total_wood > 0, "actual authored Wood sources required");
    assert!(total_ordinary > 0, "ordinary under-span sources required");
    println!(
        "covered {total_wood} authored Wood cells and {total_ordinary} ordinary under-span cells"
    );
}

#[test]
fn repair_tile_queries_use_registered_names_and_live_index_validity() {
    let grid = bridge_constructor_terrain();
    assert_eq!(grid.current_tile_dimensions(0).unwrap(), (1, 1));
    assert!(grid.current_tile_dimensions(-1).is_err());
    assert!(grid.current_tile_dimensions(1).is_err());
    assert_eq!(
        grid.resolve_registered_tile_name("SOURCE01").unwrap(),
        Some(0)
    );
    assert_eq!(
        grid.resolve_registered_tile_name("source01.tem").unwrap(),
        None
    );
    assert_eq!(grid.resolve_registered_tile_name("absent").unwrap(), None);
    assert!(!grid.tile_allows_morph_placement(0).unwrap());
    assert!(grid.tile_allows_morph_placement(-1).unwrap());
    assert!(grid.tile_allows_morph_placement(1).unwrap());
    assert!(grid.tile_allows_morph_placement(0xffff).unwrap());
}

#[test]
fn saved_variant_beyond_registered_files_restores_with_first_file() {
    let mut grid = bridge_constructor_terrain();
    let index = grid.index(16, 16).unwrap();
    grid.cells[index].variant = 3;
    grid.refresh_saved_cell_presentation(index)
        .expect("the saved cell restores");
    assert_eq!(grid.cells[index].variant, 0);

    grid.cells[index].variant = 3;
    let catalog = grid.bridge_recalc_catalog.clone().unwrap();
    grid.bind_saved_damaged_radar(&catalog)
        .expect("the saved baseline binds");
}
