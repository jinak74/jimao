use super::*;
use crate::map::bridge_facts::BridgeCellFacts;
use crate::map::bridge_rim_tiles::HighBridgeRimTiles;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::cell_trigger_tag_for_test;
use crate::sim::trigger_runtime::classify_map_triggers;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::clear_tag_dispatch_trace_for_test;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_authored_cell_trigger_tags;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::tag_dispatch_trace_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::trigger_local_is_set_for_test;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_map_services::install_playfield_from_map_header;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use serde_json::{Value, json};

fn stock_world(rules: &RuleSet, input: &Value) -> Simulation {
    let rows = input["cells"].as_array().unwrap();
    let height = rows
        .iter()
        .map(|r| r[1].as_u64().unwrap() as u16)
        .max()
        .unwrap()
        + 1;
    let cells = (0..height)
        .flat_map(|y| {
            (0..512).map(move |x| {
                crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, 0, false)
            })
        })
        .collect();
    let mut terrain = ResolvedTerrainGrid::from_cells(512, height, cells);
    let mut allocated = Vec::new();
    let mut grid = OverlayGrid::new(512, height);
    type RimRow = (
        u16,
        u16,
        i32,
        u8,
        u32,
        Option<u8>,
        u8,
        Option<(u16, u16)>,
        u8,
        u8,
    );
    for row in rows {
        let (x, y, tile, subtile, flags, overlay, state, anchor, level, land): RimRow =
            serde_json::from_value(row.clone()).unwrap();
        let index = usize::from(y) * 512 + usize::from(x);
        allocated.push((x, y));
        let cell = &mut terrain.cells_mut_for_test()[index];
        cell.final_tile_index = tile;
        cell.final_sub_tile = subtile;
        cell.level = level;
        cell.land_type = land;
        cell.bridge_facts = BridgeCellFacts {
            family: if flags & 0x1f80 != 0 {
                BridgeStampFamily::Nesw
            } else {
                BridgeStampFamily::None
            },
            direction: (flags & 0x1f80 != 0).then_some(6),
            native_anchor: anchor
                .filter(|_| flags & 0x80 == 0)
                .map(|(x, y)| Cell::Real(usize::from(y) * 512 + usize::from(x))),
            ..Default::default()
        };
        terrain.write_native_cell_flags(Cell::Real(index), flags);
        if let Some(overlay) = overlay {
            grid.place_overlay(x, y, overlay, state);
        }
        grid.write_literal_bridge_state(x, y, state);
    }
    terrain.test_set_native_allocated_cells(&allocated);
    let mut ini = String::from("[General]\n");
    for (key, value) in input["rim_keys"].as_object().unwrap() {
        ini.push_str(&format!("{key}={value}\n"));
    }
    terrain.test_set_high_bridge_rim_tiles(HighBridgeRimTiles::from_ini(
        input["bridge_base"].as_i64().unwrap() as i32,
        ini.as_bytes(),
    ));
    let size: (i32, i32) = serde_json::from_value(input["size"].clone()).unwrap();
    let state = BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 1, size);
    let mut sim = Simulation::with_seed(31);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);

    let local: [u32; 4] = serde_json::from_value(input["local_size"].clone()).unwrap();
    install_playfield_from_map_header(
        &mut sim.playfield_bounds,
        &mut sim.playfield_size_height,
        &mut sim.playfield_revision,
        &crate::map::map_file::MapHeader {
            theater: input["theater"].as_str().unwrap().to_owned(),
            fill: "Clear".to_owned(),
            level: 0,
            width: size.0 as u32,
            height: size.1 as u32,
            local_left: local[0],
            local_top: local[1],
            local_width: local[2],
            local_height: local[3],
        },
    );
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        terrain,
    );
    *sim.bridge_state = Some(state);
    *sim.overlay_grid = Some(grid);
    sim
}

fn snapshot(sim: &Simulation, coord: (u16, u16)) -> Value {
    let terrain = sim.resolved_terrain.as_ref().unwrap();
    let cell = terrain.cell(coord.0, coord.1).unwrap();
    let live = sim.overlay_grid.as_ref().unwrap().cell(coord.0, coord.1);
    json!({"coord": coord, "flags": cell.bridge_facts.raw_flags,
        "state": live.overlay_data,
        "overlay": live.overlay_id.map_or(-1, i32::from),
        "anchor": cell.bridge_facts.native_anchor.map(|a| terrain.native_cell_coord(a))})
}

fn install_event31_cell_tags(sim: &mut Simulation, rules: &RuleSet, tags: &[(u16, u16, u32, u8)]) {
    let mut sections: [String; 5] = Default::default();
    for (index, &(x, y, local, repeat)) in tags.iter().enumerate() {
        sections[0].push_str(&format!(
            "T{index}=Neutral,<none>,Bridge{index},0,1,1,1,0\n"
        ));
        sections[1].push_str(&format!("T{index}=1,31,0,0\n"));
        sections[2].push_str(&format!("T{index}=1,56,0,{local},0,0,0,0,A\n"));
        sections[3].push_str(&format!("G{index}={repeat},Bridge{index},T{index}\n"));
        sections[4].push_str(&format!(
            "{}=G{index}\n",
            u32::from(y) * 1000 + u32::from(x)
        ));
    }
    let mut body = String::new();
    for (name, rows) in ["Triggers", "Events", "Actions", "Tags", "CellTags"]
        .into_iter()
        .zip(sections)
    {
        body.push_str(&format!("[{name}]\n{rows}"));
    }
    let map = crate::map::map_file::MapFile::from_bytes(
        format!(
            "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
             [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
             [Basic]\nNewINIFormat=4\n{body}"
        )
        .as_bytes(),
    )
    .unwrap();
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    );
    install_authored_cell_trigger_tags(
        &sim.session,
        &mut sim.scenario_rng,
        &sim.resolved_terrain,
        &mut sim.trigger_runtime,
        &map,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        rules,
    );
}

fn rim_hit_raises(sim: &mut Simulation, rules: &RuleSet, coord: (u16, u16)) -> Vec<usize> {
    let mut damage = event(sim, coord);
    damage.impact_z_leptons = 416
        + 104
            * i32::from(
                sim.resolved_terrain
                    .as_ref()
                    .unwrap()
                    .cell(coord.0, coord.1)
                    .unwrap()
                    .level,
            );
    clear_tag_dispatch_trace_for_test(&mut sim.trigger_runtime);
    apply_bridge_damage_events_with_overlay_registry(
        sim,
        rules,
        &[damage],
        &mut crate::sim::world::FrameEffects::default(),
    );
    tag_dispatch_trace_for_test(&sim.trigger_runtime)
        .iter()
        .filter(|(_, kind)| *kind == 31)
        .map(|&(tag, _)| tag)
        .collect()
}

fn rim_case<'a>(original: &'a Value, name: &str) -> &'a Value {
    original["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == name)
        .unwrap()
}

fn native_notifies(hit: &Value) -> Vec<&Value> {
    hit["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|call| call["kind"] == "notify")
        .collect()
}

#[path = "bridge_ifv_impact_tests.rs"]
mod ifv_impact;
