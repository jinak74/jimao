use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::movement::estimate_zone_cost;
use crate::sim::pathfinding::{
    PathGrid,
    zone_map::{ZoneGrid, ZoneId},
};
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

const WIDTH: u16 = 160;

fn grid_value(grid: &Value, index: i32) -> i32 {
    grid["overrides"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[0].as_i64().unwrap() == i64::from(index))
        .map_or(grid["default"].as_i64().unwrap() as i32, |row| {
            row[1].as_i64().unwrap() as i32
        })
}

fn cell(value: &Value) -> (i16, i16) {
    (
        value[0].as_i64().unwrap() as i16,
        value[1].as_i64().unwrap() as i16,
    )
}

type HierarchyEndpoints = ((u16, u16), (u16, u16), [ZoneId; 3], [ZoneId; 3]);

fn hierarchy(graphs: &Value, endpoints: Option<HierarchyEndpoints>) -> ZoneHierarchy {
    let levels: [ZoneLevelGraph; 3] = graphs
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(level, graph)| {
            let rows = graph["records"]
                .as_array()
                .unwrap_or_else(|| graph.as_array().unwrap());
            let mut ids = graph.get("ids").map_or_else(
                || vec![0; usize::from(WIDTH) * usize::from(WIDTH)],
                |ids| {
                    ids.as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_u64().unwrap() as ZoneId)
                        .collect()
                },
            );
            if let Some((start, goal, start_id, goal_id)) = endpoints {
                ids[usize::from(start.1) * usize::from(WIDTH) + usize::from(start.0)] =
                    start_id[level];
                ids[usize::from(goal.1) * usize::from(WIDTH) + usize::from(goal.0)] =
                    goal_id[level];
            }
            let mut result = ZoneLevelGraph::new((rows.len() - 1) as ZoneId)
                .with_cell_zone_ids(ids, WIDTH, WIDTH);
            for (id, record) in rows.iter().enumerate() {
                let mut native_record = ZoneRecord::new(
                    id as ZoneId,
                    record["parent"].as_u64().unwrap() as ZoneId,
                    record["zone_type"].as_u64().unwrap() as u8,
                );
                native_record.native_threat_index =
                    record["threat_index"].as_i64().map(|v| v as i32);
                result.set_record(native_record);
                for edge in record["edges"].as_array().unwrap() {
                    result.push_edge(
                        id as ZoneId,
                        ZoneEdgeRecord::new(
                            edge[0].as_u64().unwrap() as ZoneId,
                            edge[1].as_u64().unwrap() as u8,
                        ),
                    );
                }
            }
            result
        })
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let [fine, middle, coarse] = levels;
    ZoneHierarchy::new(fine, middle, coarse)
}

fn simulation() -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=FV\n[FV]\nStrength=200\nSpeed=10\nSpeedType=Wheel\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    )).unwrap();
    let terrain = test_flat_ground_grid(WIDTH);
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&grid, &terrain, &[], WIDTH, WIDTH);
    let mut sim = Simulation::new();
    sim.session.set_map_width_for_test(WIDTH);
    sim.session.set_map_height_for_test(WIDTH);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    *sim.zone_grid = Some(zones.into());
    sim.install_resolved_terrain_for_new_map(terrain);
    let id = sim.substrate.allocate_stable_id();
    let mut actor =
        crate::sim::game_entity::GameEntity::test_default(id, "FV", "Americans", 87, 48);
    actor.set_type_ref_for_test(sim.interner.intern("FV"));
    sim.substrate.entities.insert(actor);
    (sim, rules, id)
}

fn expected_paths(native: &Value) -> [Vec<ZoneId>; 3] {
    native["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| {
            path.as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap() as ZoneId)
                .collect()
        })
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

fn expected_pops(events: &Value) -> Vec<(usize, ZoneId, u32, u32)> {
    events
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "heap_pop")
        .map(|event| {
            let bytes = event["cost_bits"].as_str().unwrap();
            let bits = u32::from_le_bytes(std::array::from_fn(|i| {
                u8::from_str_radix(&bytes[i * 2..i * 2 + 2], 16).unwrap()
            }));
            (
                event["level"].as_u64().unwrap() as usize,
                event["zone_id"].as_u64().unwrap() as ZoneId,
                bits,
                event["depth"].as_u64().unwrap() as u32,
            )
        })
        .collect()
}
