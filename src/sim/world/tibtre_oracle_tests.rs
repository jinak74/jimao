use super::harvest_field_oracle_tests::{registry, row_scene_with};
use super::refinery_dock_oracle_tests::{Scene, cell};
use crate::map::overlay::TerrainObject;
use crate::rules::ini_parser::IniFile;
use crate::sim::terrain_spawn::{
    TerrainAnimationState, construct_terrain_objects, seed_terrain_spawner_animation,
};

use crate::sim::tiberium::spread_tiberium;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
use crate::util::native_x87::NativeF32Bits;
use serde_json::{Value, json};

fn fixture(input: &Value, stock: &Value) -> (Scene, Vec<(u16, u16)>) {
    let typ = input.get("type").unwrap_or(stock);
    let mut scene_input = input.clone();
    scene_input["frame"] = json!(input["constructor_frame"].as_u64().unwrap_or(0));
    scene_input["mission"] = json!("guard");
    scene_input["miner_cell"] = json!([8, 8]);
    scene_input["ore"] = input.get("ore").cloned().unwrap_or(json!([]));
    let mut s = row_scene_with(&scene_input, |text, art| {
        *text = text.replacen("2=GAOREP\n", "2=GAOREP\n3=BLOCK\n", 1);
        art.merge(&IniFile::from_str("[BLOCK]\nFoundation=1x1\n"));
        text.push_str("\n[TerrainTypes]\n0=TIBTRE01\n1=TREE01\n[TIBTRE01]\n");
        for (key, value) in typ["raw_keys"].as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }

        text.push_str(&format!(
            "[BLOCK]\nStrength=100\nInvisible={}\nInvisibleInGame={}\n",
            if input["building_invisible"] == true {
                "yes"
            } else {
                "no"
            },
            if input["building_invisible_in_game"] == true {
                "yes"
            } else {
                "no"
            }
        ));
        *text = text.replacen(
            "[Riparius]\nImage=1\nValue=25\n",
            "[Riparius]\nImage=1\nValue=25\nGrowth=2200\nGrowthPercentage=.1\n",
            1,
        );
        text.push_str("[Riparius]\nGrowthPercentage=.1\nSpreadPercentage=.1\n[Cruentus]\nGrowthPercentage=.1\nSpreadPercentage=.1\n[Clear]\nBuildable=yes\n[Road]\nBuildable=no\n[Tiberium]\nBuildable=yes\n");
    });
    for ry in 0..33 {
        for rx in 0..33 {
            s.sim
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(rx, ry)
                .unwrap()
                .allows_tiberium = input["tile_allows_tiberium"] != false;
        }
    }
    s.rules.set_terrain_spawner_frame_count_for_test(
        "TIBTRE01",
        input["shape_frames"].as_u64().unwrap_or(22) as u16,
    );
    let coords: Vec<_> = input
        .get("tree_cells")
        .and_then(Value::as_array)
        .map(|cs| cs.iter().map(cell).collect())
        .unwrap_or(vec![(16, 16)]);
    let mut trees: Vec<_> = coords
        .iter()
        .map(|&(rx, ry)| TerrainObject {
            rx,
            ry,
            name: "TIBTRE01".into(),
        })
        .collect();
    for blocked in input["blocked"].as_array().into_iter().flatten() {
        if blocked[2] == "ordinary_tree" {
            let at = cell(blocked);
            trees.push(TerrainObject {
                rx: at.0,
                ry: at.1,
                name: "TREE01".into(),
            });
        }
    }
    construct_terrain_objects(&mut s.sim, &trees, &s.rules, false);

    let prepared_heads: Vec<_> = s
        .sim
        .terrain_objects
        .objects()
        .values()
        .filter(|object| object.is_live())
        .map(|object| (object.cell(), object.stable_id()))
        .collect();
    for (at, id) in prepared_heads {
        if s.sim.terrain_objects.id_at(at).is_none() {
            s.sim.terrain_objects.add_to_cell(id, at);
        }
    }
    seed_terrain_spawner_animation(
        &s.sim.interner,
        &mut s.sim.terrain_objects,
        &s.sim.session,
        &s.rules,
    );
    let type_ref = s.sim.interner.get("TIBTRE01").unwrap();
    for &at in &coords {
        let mut animation = TerrainAnimationState::new(
            type_ref,
            NativeF32Bits::from_bits(typ["probability_bits"].as_u64().unwrap() as u32),
            typ["rate"].as_i64().unwrap() as i32,
            22,
            s.sim.session.binary_frame(),
        );
        if let Some(stage) = input.get("stage") {
            let mut retained = serde_json::to_value(&animation).unwrap();
            retained["current_frame"] = stage[0].clone();
            retained["timer"] = json!({"start_frame": stage[1], "duration": stage[3]});
            retained["rate"] = stage[4].clone();
            animation = serde_json::from_value(retained).unwrap();
        }

        let terrain_id = s.sim.terrain_objects.cell_index()[&at];
        s.sim
            .terrain_objects
            .animations_mut_for_test()
            .insert(terrain_id, animation);
    }
    for blocked in input["blocked"].as_array().into_iter().flatten() {
        let at = cell(blocked);
        match blocked[2].as_str().unwrap() {
            "overlay" => s
                .sim
                .overlay_grid
                .as_mut()
                .unwrap()
                .place_overlay(at.0, at.1, 7, 0),
            "land" => {
                let c = s
                    .sim
                    .resolved_terrain
                    .as_mut()
                    .unwrap()
                    .cell_mut_for_test(at.0, at.1)
                    .unwrap();
                c.land_type = 1;
                c.allows_tiberium = false;
            }
            "slope" => {
                s.sim
                    .resolved_terrain
                    .as_mut()
                    .unwrap()
                    .cell_mut_for_test(at.0, at.1)
                    .unwrap()
                    .slope_type = 1
            }
            "bridge" => {
                s.sim
                    .resolved_terrain
                    .as_mut()
                    .unwrap()
                    .cell_mut_for_test(at.0, at.1)
                    .unwrap()
                    .bridge_facts
                    .raw_flags = 0x100
            }
            "tree" => {
                s.sim
                    .terrain_objects
                    .spawning_cells_mut_for_test()
                    .insert(at);
            }
            "ordinary_tree" => {}
            "building" => {
                let id = s
                    .sim
                    .spawn_object("BLOCK", "Americans", at.0, at.1, 0, &s.rules)
                    .unwrap();
                s.sim
                    .substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .health
                    .set_for_test(input["building_health"].as_i64().unwrap_or(100) as i32);
            }
            other => panic!("unhandled native fixture blocker {other}"),
        }
    }

    for ore in input["ore"].as_array().into_iter().flatten() {
        let at = cell(ore);
        let prefix = if ore[2] == 1 { "GEM" } else { "TIB" };
        let name = format!("{prefix}{:02}", ore[3].as_u64().unwrap() + 1);
        s.sim.overlay_grid.as_mut().unwrap().place_overlay(
            at.0,
            at.1,
            registry().id_for_name(&name).unwrap(),
            ore[4].as_u64().unwrap() as u8,
        );
    }

    *s.sim.scenario_rng = crate::sim::rng::SimRng::new(input["seed"].as_u64().unwrap_or(1));
    *s.sim.native_unique_ids =
        Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(0));
    (s, coords)
}

fn compare(s: &Scene, coords: &[(u16, u16)], native: &Value, context: &str) {
    for (at, expected) in coords.iter().zip(native["actors"].as_array().unwrap()) {
        let state = serde_json::to_value(
            &s.sim.terrain_objects.animations()[&s.sim.terrain_objects.cell_index()[at]],
        )
        .unwrap();
        assert_eq!(
            state["current_frame"], expected["stage"],
            "{context}: Stage"
        );
        assert_eq!(state["rate"], expected["rate"], "{context}: rate");
        assert_eq!(
            state["timer"]["start_frame"], expected["timer"][0],
            "{context}: timer anchor"
        );
        assert_eq!(
            state["timer"]["duration"], expected["timer"][2],
            "{context}: timer duration"
        );
    }
    for expected in native["cells"].as_array().unwrap() {
        let at = cell(&expected["cell"]);
        let c = s.sim.overlay_grid.as_ref().unwrap().cell(at.0, at.1);
        assert_eq!(
            json!(c.overlay_id.map_or(-1, i64::from)),
            expected["overlay"],
            "{context}: overlay {at:?}"
        );
        assert_eq!(
            json!(c.overlay_data),
            expected["data"],
            "{context}: density {at:?}"
        );
    }
    let classes = &s.sim.ore_growth_state.native_tiberium_state().classes;
    for queue in native["growth"].as_array().unwrap() {
        let growth = &classes[queue["kind"].as_u64().unwrap() as usize].growth;
        let actual: Vec<_> = (0..growth.len())
            .map(|i| {
                let entry = growth.heap_entry(i).unwrap();
                json!({"cell": [entry.rx, entry.ry], "priority_bits": entry.priority_bits})
            })
            .collect();
        assert_eq!(json!(actual), queue["entries"], "{context}: growth queue");
    }
    let rng = s.sim.scenario_rng.logical_view();
    assert_eq!(
        json!([rng.index_a, rng.index_b]),
        native["rng_indices"],
        "{context}: RNG cursors"
    );
    let bytes = s.sim.scenario_rng.native_state_hex();
    let bytes: Vec<_> = bytes
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(
        crate::util::sha256::sha256_hex(&bytes),
        native["rng_sha256"].as_str().unwrap(),
        "{context}: complete RNG"
    );
}
