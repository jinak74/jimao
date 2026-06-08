fn gap_fixture(case: &serde_json::Value) -> (ResolvedTerrainGrid, Vec<BridgeEndpointRecord>) {
    let int = |v: &serde_json::Value| v.as_i64().unwrap();
    let base = make_bridge_terrain().cell(4, 0).unwrap().clone();
    let mut allocated = Vec::new();
    let mut cells = Vec::new();
    for y in 0..12u16 {
        for x in 0..12u16 {
            let mut cell = base.clone();
            cell.rx = x;
            cell.ry = y;
            cell.bridge_facts.raw_flags = case["default"].as_u64().unwrap() as u32;
            for row in case["cells"].as_array().unwrap() {
                if (int(&row[0]), int(&row[1])) == (i64::from(x), i64::from(y)) {
                    cell.bridge_facts.raw_flags = row[2].as_u64().unwrap() as u32;
                }
            }
            if !case["holes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| (int(&p[0]), int(&p[1])) == (i64::from(x), i64::from(y)))
            {
                allocated.push((x, y));
            }
            cells.push(cell);
        }
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(12, 12, cells);
    terrain.test_set_native_allocated_cells(&allocated);
    terrain
        .shared_cell_dummy()
        .test_set_retained_bridge_flags(case["dummy"].as_u64().unwrap() as u32);
    terrain.stamp_dummy_cell_requested_coord(1234, -2345);
    let records = case["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| BridgeEndpointRecord {
            endpoint_a: (int(&r[0]) as u16, int(&r[1]) as u16),
            endpoint_b: (int(&r[2]) as u16, int(&r[3]) as u16),
            active: int(&r[4]) != 0,
            bridge_kind: if int(&r[5]) == 0 {
                BridgeRecordKind::High
            } else {
                BridgeRecordKind::Low
            },
        })
        .collect();
    (terrain, records)
}
