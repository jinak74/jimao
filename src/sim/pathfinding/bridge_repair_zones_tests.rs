use super::*;
use crate::sim::bridge_state::{BridgeRecordKind, BridgeRuntimeState};
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_hierarchy::ZoneLevelGraph;
use serde_json::{Value, json};

fn coord(value: &Value) -> (u16, u16) {
    (
        value[0].as_i64().unwrap() as u16,
        value[1].as_i64().unwrap() as u16,
    )
}

fn record(value: &Value) -> BridgeEndpointRecord {
    BridgeEndpointRecord {
        endpoint_a: coord(&value[0]),
        endpoint_b: coord(&value[1]),
        active: value[2].as_bool().unwrap(),
        bridge_kind: if value[3] == 0 {
            BridgeRecordKind::High
        } else {
            BridgeRecordKind::Low
        },
    }
}

fn hierarchy(original: &Value) -> ZoneHierarchy {
    let width = original["width"].as_u64().unwrap() as u16;
    let mut levels = std::array::from_fn::<_, 3, _>(|level| {
        let ids = serde_json::from_value(original["zones"][level].clone()).unwrap();
        ZoneLevelGraph::new(31).with_cell_zone_ids(ids, width, width)
    });
    for graph in &mut levels {
        for zone in 0..32 {
            graph.push_edge(zone, ZoneEdgeRecord::new(zone, 1));
        }
    }
    let [a, b, c] = levels;
    ZoneHierarchy::new(a, b, c)
}

fn edges(hierarchy: &ZoneHierarchy) -> Value {
    json!(
        (0..3)
            .map(|level| (0..32)
                .map(|zone| hierarchy
                    .level(level)
                    .unwrap()
                    .edges(zone)
                    .iter()
                    .map(|edge| [u32::from(edge.neighbor), u32::from(edge.flag)])
                    .collect::<Vec<_>>())
                .collect::<Vec<_>>())
            .collect::<Vec<_>>()
    )
}

#[test]
fn recalc_publication_updates_only_touched_class_and_unsigned_height() {
    let mut terrain = crate::sim::pathfinding::zone_map_tests::terrain_from_zone_classes(
        4, 4, &[0; 16], &[0; 16],
    );
    let path = PathGrid::from_resolved_terrain(&terrain);
    let mut zones = ZoneGrid::build_with_terrain(&path, &terrain, &[], 4, 4);
    let before_hierarchy = format!("{:?}", zones.hierarchy);
    let before_base = zones.base_topology.clone();
    for (x, level, class) in [(1, 255, 3), (2, 4, 2)] {
        let cell = terrain.cell_mut_for_test(x, 1).unwrap();
        cell.level = level;
        cell.zone_type = class;
    }
    assert!(zones.refresh_base_cell_attributes_at(&terrain, 1, 1));
    let base = &zones.base_topology;
    let mut expected_classes = before_base.movement_classes.clone();
    let mut expected_levels = before_base.levels.clone();
    expected_classes[5] = 3;
    expected_levels[5] = 255;
    assert_eq!(base.movement_classes, expected_classes);
    assert_eq!(base.levels, expected_levels);
    assert_eq!(base.zone_ids, before_base.zone_ids);
    assert_eq!(base.raw_zone_ids_by_row, before_base.raw_zone_ids_by_row);
    assert_eq!(format!("{:?}", zones.hierarchy), before_hierarchy);
}

#[test]
fn connectivity_rebuild_shares_one_bridge_redirect_across_rows() {
    let mut terrain =
        crate::sim::pathfinding::zone_map_tests::terrain_from_zone_classes(6, 1, &[0; 6], &[0; 6]);
    for rx in 1..=3 {
        terrain
            .cell_mut_for_test(rx, 0)
            .unwrap()
            .bridge_facts
            .raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    }
    let path = PathGrid::from_resolved_terrain(&terrain);
    let records = [BridgeEndpointRecord {
        endpoint_a: (0, 0),
        endpoint_b: (4, 0),
        active: true,
        bridge_kind: BridgeRecordKind::High,
    }];
    let mut zones =
        ZoneGrid::build_with_native_bridge_geometry(&path, &terrain, &records, 6, 1, None);
    zones.rebuild_base_connectivity_preserving_hierarchy(&path, &terrain, &records);

    let mut shared: Option<&crate::sim::pathfinding::zone_map::BridgeRedirect> = None;
    for (movement, map) in &zones.maps {
        if !movement.can_use_bridges() {
            assert!(
                map.bridge_redirect.is_none(),
                "{movement:?} has no bridge layer"
            );
            continue;
        }
        let redirect = map
            .bridge_redirect
            .as_ref()
            .expect("a structural cell builds a table");
        assert_eq!(redirect[2], Some((0, 0)));
        let first = shared.get_or_insert(redirect);
        assert!(
            std::sync::Arc::ptr_eq(first, redirect),
            "{movement:?} built its own table"
        );
    }
    assert!(shared.is_some());
}
