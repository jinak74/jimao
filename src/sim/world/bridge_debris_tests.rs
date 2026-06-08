use super::*;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use serde_json::Value;

fn retail_rules(corpus: &Value) -> Option<RuleSet> {
    let mut rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    assert_eq!(
        serde_json::json!(rules.general.metallic_debris),
        corpus["metallic_pool"]
    );
    assert_eq!(
        serde_json::json!(rules.bridge_rules.explosions),
        corpus["explosion_pool"]
    );

    for input in corpus["retail_anim_types"].as_array().unwrap() {
        let name = input["name"].as_str().unwrap();
        if let Some(frames) = input["frames"].as_i64().filter(|frames| *frames > 0) {
            rules.bind_anim_frame_count_for_test(name, frames as i32);
        }
        let config = rules.art().anim_runtime_config(name).unwrap();
        assert_eq!(
            serde_json::json!({
                "bouncer": config.bouncer,
                "rate": config.rate_logic_frames,
                "random_rate": config.random_rate_logic_frames.unwrap_or((0, 0)),
                "loop_count": config.loop_count,
                "end": config.end,
                "loop_end": config.loop_end,
                "normalized": config.normalized,
            }),
            serde_json::json!({
                "bouncer": input["bouncer"],
                "rate": input["rate"],
                "random_rate": input["random_rate_stored"],
                "loop_count": input["loop_count"],
                "end": input["end"],
                "loop_end": input["loop_end"],
                "normalized": input["normalized"],
            }),
            "{name}"
        );
        for (actual, key) in [
            (config.elasticity.bits(), "elasticity"),
            (config.max_xy_vel.bits(), "max_xy"),
            (config.min_z_vel.bits(), "min_z"),
        ] {
            assert_eq!(
                actual,
                input[key].as_f64().unwrap().to_bits(),
                "{name}/{key}"
            );
        }

        let source = &input["source"];
        if source["missing_runtime_config"] != true {
            assert_eq!(
                config.art_body_read,
                source["art_body_read"].as_bool().unwrap()
            );
            assert_eq!(
                config.damage.bits(),
                source["damage_f64_bits"].as_u64().unwrap()
            );
            assert_eq!(
                i64::from(config.damage_radius),
                source["damage_radius"].as_i64().unwrap()
            );
            assert_eq!(serde_json::json!(config.warhead), source["warhead"]);
            assert_eq!(serde_json::json!(config.expire_anim), source["expire_anim"]);
            assert_eq!(
                serde_json::json!(config.trailer_anim),
                source["trailer_anim"]
            );
            assert_eq!(
                i64::from(config.trailer_seperation),
                source["trailer_seperation"].as_i64().unwrap()
            );
        } else {
            assert!(!config.art_body_read, "{name}");
            assert_eq!(config.raw_shp_frame_count, None, "{name}");
        }
    }
    Some(rules)
}

fn fixture(rules: &RuleSet, input: &Value) -> (Simulation, BTreeSet<(u16, u16)>) {
    let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap());
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    *sim.metallic_debris = rules
        .general
        .metallic_debris
        .iter()
        .map(|name| sim.interner.intern(name))
        .collect();
    *sim.bridge_explosions = rules
        .bridge_rules
        .explosions
        .iter()
        .map(|name| sim.interner.intern(name))
        .collect();
    let level = input["level"].as_i64().unwrap() as i8;
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    for cell in terrain.cells_mut_for_test() {
        cell.level = level as u8;

        cell.bridge_facts.raw_flags = 0;
        cell.bridge_deck_level = 99;
    }
    terrain.set_dummy_cell_level(level);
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
    let x = input["cell"][0].as_i64().unwrap() as i16 as u16;
    let y = input["cell"][1].as_i64().unwrap() as i16 as u16;
    (sim, BTreeSet::from([(x, y)]))
}

#[path = "bridge_debris_flight_tests.rs"]
mod flight_tests;
