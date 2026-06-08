use crate::map::playfield::PlayfieldBounds;

pub(crate) fn hierarchy_native_bounds(input: &serde_json::Value) -> PlayfieldBounds {
    let size = &input["size"];
    let bounds = input
        .get("bounds")
        .cloned()
        .unwrap_or_else(|| serde_json::json!([0, 0, size[0], size[1]]));
    PlayfieldBounds {
        base: size[0].as_i64().unwrap() as i32,
        off_fc: bounds[0].as_i64().unwrap() as i32,
        off_100: bounds[1].as_i64().unwrap() as i32,
        off_104: bounds[2].as_i64().unwrap() as i32,
        off_108: bounds[3].as_i64().unwrap() as i32,
    }
}

pub(crate) fn hierarchy_native_fixture(
    input: &serde_json::Value,
) -> (
    BaseZoneTopology,
    ResolvedTerrainGrid,
    Vec<BridgeEndpointRecord>,
) {
    let w = input["size"][0].as_i64().unwrap() as i32;
    let h = input["size"][1].as_i64().unwrap() as i32;
    let width = (w + h) as u16;
    let classes = input["classes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    let ids = input["base_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as ZoneId)
        .collect();
    let mut base = hierarchy_base(classes, ids);
    base.levels = input["levels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    base.native_bridge_source_size = Some((w, h));
    let mut terrain = redirect_terrain(width, width, Some(100), Some(200), |cell| {
        let i = usize::from(cell.ry) * usize::from(width) + usize::from(cell.rx);
        cell.level = base.levels[i];
        cell.zone_type = base.movement_classes[i];
        cell.final_tile_index = 2;
        cell.land_type = 3;
    });
    let mut allocated = Vec::new();
    for y in 0..i32::from(width) {
        for x in 0..i32::from(width) {
            if input["allocation"] != "size_diamond"
                || (w < x + y && x + y <= w + 2 * h && (x - y).abs() < w)
            {
                allocated.push((x as u16, y as u16));
            }
        }
    }
    terrain.test_set_native_allocated_cells(&allocated);
    terrain.shared_cell_dummy().stamp_coord(1234, -2345);
    let mut records = Vec::new();
    if let Some(rows) = input["records"].as_array() {
        for row in rows {
            let a = (
                row[0][0].as_u64().unwrap() as u16,
                row[0][1].as_u64().unwrap() as u16,
            );
            let b = (
                row[1][0].as_u64().unwrap() as u16,
                row[1][1].as_u64().unwrap() as u16,
            );
            terrain.cells_mut_for_test()
                [usize::from(a.1) * usize::from(width) + usize::from(a.0)]
            .final_tile_index = row[3].as_i64().unwrap() as i32;
            records.push(BridgeEndpointRecord {
                endpoint_a: a,
                endpoint_b: b,
                active: row[2].as_bool().unwrap(),
                bridge_kind: BridgeRecordKind::High,
            });
        }
    }
    (base, terrain, records)
}

#[derive(Default)]
struct HierarchyQueryTrace {
    queries: Vec<[i32; 2]>,
    dummy_writes: Vec<[i32; 2]>,
}

impl HierarchyQueryTrace {
    fn query(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        bounds: PlayfieldBounds,
        x: i32,
        y: i32,
    ) -> bool {
        let (x, y) = (i32::from(x as i16), i32::from(y as i16));
        self.queries.push([x, y]);
        if terrain
            .native_fixed_cell_index(x as i16, y as i16)
            .is_none()
        {
            self.dummy_writes.push([x, y]);
        }
        crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (x, y),
            Some(bounds),
            Some(terrain),
        )
    }
}

fn hierarchy_native_sequence(actual: serde_json::Value, expected: &serde_json::Value, label: &str) {
    let actual = actual.as_array().unwrap();
    let expected = expected.as_array().unwrap();
    for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(
            a,
            b,
            "{label} at {i}; lengths {}/{}",
            actual.len(),
            expected.len()
        );
    }
    assert_eq!(actual.len(), expected.len(), "{label} length");
}

pub(crate) fn assert_native_hierarchy_graphs(
    hierarchy: &ZoneHierarchy,
    terrain: &ResolvedTerrainGrid,
    expected: &serde_json::Value,
    label: &str,
) {
    let width = usize::from(terrain.width());
    let side = width + 1;
    for level in 0..3 {
        let graph = hierarchy.level(level).unwrap();
        let native = &expected["graphs"][level];
        hierarchy_native_sequence(
            serde_json::json!(graph.cell_zone_ids()),
            &native["ids"],
            &format!("{label} level{level} IDs"),
        );
        for (i, expected) in native["ids"].as_array().unwrap().iter().enumerate() {
            assert_eq!(
                serde_json::json!(
                    graph
                        .native_zone_at(
                            ((i % width) as u16, (i / width) as u16),
                            Some((width as i32, 0))
                        )
                        .unwrap()
                ),
                *expected,
                "{label} level{level} consumer represented {i}"
            );
        }
        let padding: Vec<_> = (0..side * side)
            .filter(|i| i % side >= width || i / side >= width)
            .map(|i| graph.native_padding_zone(i))
            .collect();
        hierarchy_native_sequence(
            serde_json::json!(padding),
            &native["padding_ids"],
            &format!("{label} level{level} padding"),
        );

        for (i, expected) in (0..side * side)
            .filter(|i| i % side >= width || i / side >= width)
            .zip(native["padding_ids"].as_array().unwrap())
        {
            assert_eq!(
                serde_json::json!(
                    graph
                        .native_zone_at(
                            ((i % side) as u16, (i / side) as u16),
                            Some((width as i32, 0))
                        )
                        .unwrap()
                ),
                *expected,
                "{label} level{level} consumer padding {i}"
            );
        }
        let records: Vec<_> = (0..graph.record_slot_count())
            .map(|i| {
                let r = graph.record(i as ZoneId).unwrap();
                let edges: Vec<_> = graph
                    .edges(i as ZoneId)
                    .iter()
                    .map(|e| [u32::from(e.neighbor), u32::from(e.flag)])
                    .collect();
                serde_json::json!({"parent":r.parent, "zone_type":r.zone_type, "edges":edges})
            })
            .collect();
        hierarchy_native_sequence(
            serde_json::json!(records),
            &native["records"],
            &format!("{label} level{level} records"),
        );
    }
}

fn assert_native_hierarchy_state(
    hierarchy: &ZoneHierarchy,
    terrain: &ResolvedTerrainGrid,
    trace: &HierarchyQueryTrace,
    expected: &serde_json::Value,
    label: &str,
) {
    assert_native_hierarchy_graphs(hierarchy, terrain, expected, label);
    hierarchy_native_sequence(
        serde_json::json!(trace.queries),
        &expected["queries"],
        &format!("{label} queries"),
    );
    hierarchy_native_sequence(
        serde_json::json!(trace.dummy_writes),
        &expected["dummy_writes"],
        &format!("{label} dummy writes"),
    );
    assert_eq!(
        serde_json::json!(terrain.shared_cell_dummy().snapshot().coord),
        expected["dummy"],
        "{label} final dummy"
    );
}
