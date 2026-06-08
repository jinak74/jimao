#[test]
fn tube_hierarchy_generated_records_connect_full_and_local_precheck() {
    use super::super::zone_hierarchy::{
        ZonePrecheckExclusions, ZonePrecheckOutcome, zone_precheck_flat,
    };
    use crate::map::tube_facts::{TubeFact, TubeId};
    use crate::sim::bridge_state::BridgeRuntimeState;
    let (width, height) = (64, 64);
    let mut cells = redirect_terrain(width, height, None, None, |cell| {
        if cell.rx == 32 {
            cell.zone_type = zone_class::OUTSIDE;
        }
    })
    .cells()
    .to_vec();
    let tubes: Vec<_> = [15u16, 16, 17]
        .into_iter()
        .enumerate()
        .map(|(i, x)| {
            let cell = &mut cells[32 * usize::from(width) + usize::from(x)];
            cell.tube_index = Some(TubeId(i as u16));
            cell.land_type = LandType::Tunnel.as_index();
            TubeFact::explicit((x, 32), (x + 32, 32), 0, vec![2; 32])
        })
        .collect();
    let terrain = ResolvedTerrainGrid::from_cells_with_tubes(width, height, cells, tubes);
    let bridges =
        BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 100, (32, 32));
    let records = bridges.endpoint_records();
    assert!(
        records
            .iter()
            .any(|r| r.endpoint_a == (16, 32) && r.endpoint_b == (48, 32))
    );
    let path = PathGrid::from_resolved_terrain(&terrain);
    let base = build_base_zone_topology(
        &path,
        &terrain,
        records,
        width,
        height,
        bridges.native_zone_source_size(),
    );
    let precheck = |hierarchy: &ZoneHierarchy| {
        let graph = hierarchy.level(0).unwrap();
        zone_precheck_flat(
            hierarchy,
            graph.zone_at(16, 32),
            graph.zone_at(48, 32),
            MovementZone::Normal,
            &ZonePrecheckExclusions::default(),
            None,
        )
        .unwrap()
    };
    let mut hierarchy = build_zone_hierarchy(&base, Some(&terrain), &[], width, height);
    assert!(
        matches!(precheck(&hierarchy), ZonePrecheckOutcome::Failed),
        "the class barrier separates the hierarchy without Tube pairs"
    );
    let full = build_zone_hierarchy(&base, Some(&terrain), records, width, height);
    assert!(
        matches!(precheck(&full), ZonePrecheckOutcome::Passed(_)),
        "generated records connect the live three-level precheck"
    );
    let zone_grid = super::super::zone_map::ZoneGrid::build_with_native_bridge_geometry(
        &path,
        &terrain,
        records,
        width,
        height,
        bridges.native_zone_source_size(),
    );
    let counts = super::super::BlockerNeighborCounts::new(width, height);
    let route = super::super::zone_search::find_layered_path_zoned_marker(
        &path,
        (16, 32),
        crate::sim::movement::locomotor::MovementLayer::Ground,
        (48, 32),
        Some(&zone_grid),
        MovementZone::Normal,
        Some(MovementZone::Normal),
        Some(&terrain),
        None,
        Some(&counts),
        true,
        None,
    )
    .expect("generated Tube graph reaches live route selection");
    assert!(
        route
            .windows(2)
            .any(|pair| pair[0].rx.abs_diff(pair[1].rx) > 1),
        "the class barrier is crossed by the Tube path transition"
    );
    for level in 0..3 {
        let graph = full.level(level).unwrap();
        for (a, b) in [
            ((16, 32), (48, 32)),
            ((17, 32), (49, 32)),
            ((15, 32), (47, 32)),
        ] {
            assert_zero_edge(graph, a, b);
        }
    }
    assert_eq!(
        incremental_rebuild_zone_hierarchy_around_cell(
            &mut hierarchy,
            &base,
            &terrain,
            records,
            (16, 32),
            width,
            height
        ),
        LocalHierarchyPatchResult::Patched
    );
    assert!(
        matches!(precheck(&hierarchy), ZonePrecheckOutcome::Passed(_)),
        "local repair publishes the Tube edges to the same precheck"
    );
}

#[test]
fn a_sign_extended_pair_is_kept_once_per_bucket() {
    let mut buckets = HierarchyEdgeBuckets::new();
    register_native_hierarchy_pair(
        &mut buckets,
        1,
        0x8001,
        0,
        crate::map::cell_index::CellGrid::Retail,
    );
    register_native_hierarchy_pair(
        &mut buckets,
        2,
        0x8001,
        0,
        crate::map::cell_index::CellGrid::Retail,
    );
    register_native_hierarchy_pair(
        &mut buckets,
        1,
        0x8001,
        1,
        crate::map::cell_index::CellGrid::Retail,
    );
    let stored: Vec<_> = buckets
        .buckets
        .iter()
        .enumerate()
        .flat_map(|(i, bucket)| {
            bucket
                .iter()
                .map(move |e| (i, e.existing, e.current, e.flag))
        })
        .collect();
    assert_eq!(
        stored,
        [(0x11, 0xffff, 0x8001, 0), (0x21, 0xffff, 0x8001, 0)]
    );
}
