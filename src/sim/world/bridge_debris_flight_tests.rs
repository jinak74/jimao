use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::sim::bounce::BounceState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::clear_lifecycle_test_events_for_test;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::overlay_cell_mut_for_test;

fn flight_rules(producer: &Value, inputs: &Value) -> Option<RuleSet> {
    let mut rules = retail_rules(producer)?;
    for row in inputs["rows"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        if let Some(frames) = row["raw_shp_frame_count"].as_i64() {
            rules.bind_anim_frame_count_for_test(name, frames as i32);
        }
        if row["missing_runtime_config"] == true {
            continue;
        }
        let config = rules.art().anim_runtime_config(name).unwrap();
        assert_eq!(
            serde_json::json!(config.raw_shp_frame_count),
            row["raw_shp_frame_count"],
            "{name}"
        );
        assert_eq!(
            serde_json::json!(config.trailer_anim),
            row["trailer_anim"],
            "{name}"
        );
        assert_eq!(
            serde_json::json!(config.expire_anim),
            row["expire_anim"],
            "{name}"
        );
        assert_eq!(
            i64::from(config.trailer_seperation),
            row["trailer_seperation"].as_i64().unwrap(),
            "{name}"
        );
    }
    assert_eq!(serde_json::json!(rules.general.wake.name), inputs["wake"]);
    assert_eq!(
        serde_json::json!(rules.combat_damage.splash_list),
        inputs["splash_list"]
    );
    assert_eq!(
        i64::from(rules.bridge_rules.strength),
        inputs["bridge_strength"].as_i64().unwrap()
    );
    assert_eq!(
        rules.warhead("HE").unwrap().wall,
        inputs["he_wall"].as_bool().unwrap()
    );
    Some(rules)
}

fn flight_fixture(rules: &RuleSet, input: &Value) -> (Simulation, BTreeSet<(u16, u16)>) {
    let (mut sim, source) = fixture(rules, input);
    let shape = input["terrain"].as_str().unwrap();
    let bridge = matches!(shape, "bridge" | "waterbridge");
    let water = matches!(shape, "water" | "waterbridge");
    let cells = (0..30_u16)
        .flat_map(|y| {
            (0..32_u16).map(move |x| {
                let mut cell = test_flat_cell(x, y);
                let distance = (i32::from(x) - 12).abs().max((i32::from(y) - 9).abs());
                cell.level = match shape {
                    "ground0" => 0,
                    "mesa" if distance > 1 => 0,
                    "pit" if distance <= 2 => 0,
                    "cliff" if distance != 0 => 12,
                    _ => 4,
                };
                cell.final_tile_index = if bridge { 1020 } else { -1 };
                cell.bridge_facts.raw_flags = if bridge { 0x100 } else { 0 };
                cell.land_type = if water { 2 } else { 0 };
                cell
            })
        })
        .collect();
    let mut terrain = ResolvedTerrainGrid::from_cells(32, 30, cells);
    terrain.set_dummy_cell_level(0);
    terrain.test_set_high_bridge_set_starts(Some(1000), Some(2000));
    terrain.test_set_high_bridge_rim_tiles(
        crate::map::bridge_rim_tiles::HighBridgeRimTiles::from_ini(
            1000,
            b"[General]\nBridgeMiddle1=20\nBridgeMiddle2=40\n",
        ),
    );
    if bridge {

        let anchor = terrain.native_cell_identity((0, 0));
        for cell in terrain.cells_mut_for_test() {
            cell.bridge_facts.native_anchor = Some(anchor);
        }
    }
    *sim.bridge_state = Some(
        crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain(
            &terrain,
            true,
            rules.bridge_rules.strength,
        ),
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
    if bridge {
        let anchor =
            overlay_cell_mut_for_test(sim.resolved_terrain.as_ref(), &mut sim.overlay_grid, 0, 0);
        anchor.overlay_id = Some(0x18);
        anchor.overlay_data = 255;
    }
    sim.session.set_binary_frame_for_test(1000);
    (sim, source)
}

fn compare_body(body: &BounceState, native: &str, terminal: bool, context: &str) {
    let bytes = (0..native.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&native[index..index + 2], 16).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(bytes.len(), 0x50);
    let dword = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    let qword = |offset| u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
    assert_eq!(body.elasticity().bits(), qword(0), "{context}: elasticity");
    assert_eq!(body.gravity().bits(), qword(8), "{context}: gravity");
    assert_eq!(
        body.angular_velocity_magnitude().bits(),
        qword(16),
        "{context}: clamp"
    );
    for axis in 0..3 {
        assert_eq!(
            body.position()[axis].bits(),
            dword(24 + axis * 4),
            "{context}: position{axis}"
        );
        let actual = body.velocity()[axis].bits();
        let expected = dword(36 + axis * 4);
        if actual != expected && actual & 0x7fff_ffff == 0 && expected & 0x7fff_ffff == 0 {

            assert!(terminal, "{context}: airborne signed-zero difference");
            assert_eq!(body.elasticity().bits() & 0x7fff_ffff_ffff_ffff, 0);
        } else {
            assert_eq!(actual, expected, "{context}: velocity{axis}");
        }
    }

    for i in 0..4 {
        assert_eq!(
            body.orientation()[i].bits(),
            dword(0x30 + i * 4),
            "{context}: orientation{i}"
        );
        assert_eq!(
            body.rotation()[i].bits(),
            dword(0x40 + i * 4),
            "{context}: rotation{i}"
        );
    }
}
