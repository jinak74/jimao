use super::{queue_area_guard_orders, selected_stable_ids_in_order};
use crate::audio::events::GameSoundEvent;
use crate::audio::voice_queue::VoiceQueue;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::area_guard_tests as native;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::retail_ini_fixture::RetailBattleRules;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::TerrainRules;
use crate::sim::command::{Command, CommandEnvelope, CommandRecord, MegaMissionRecord};
use crate::sim::components::DriveCoord;
use crate::sim::house_state::HouseState;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) struct Fixture {
    pub(super) sim: Simulation,
    pub(super) rules: RuleSet,
    pub(super) ids: BTreeMap<String, u64>,
    pub(super) native_ids: BTreeMap<u64, u64>,
}

fn rng_hex<'a>(row: &'a Value, state: &Value, stream: &str) -> &'a str {
    let reference = state["rng"][stream].as_str().unwrap();
    row["complete_rng_states"][reference]["bytes"]
        .as_str()
        .unwrap()
}

fn assert_rng(sim: &Simulation, row: &Value, state: &Value) {
    for (name, stream) in [
        ("main", sim.main_rng().native_state_hex()),
        ("scenario", sim.scenario_rng().native_state_hex()),
        ("mapgen", sim.mapgen_rng().native_state_hex()),
    ] {
        assert_eq!(stream, rng_hex(row, state, name), "{}: {name}", row["name"]);
    }
}

pub(super) fn fixture(corpus: &Value, row: &Value, retail: RetailBattleRules) -> Fixture {
    let before = &row["boundaries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|boundary| {
            let label = boundary["label"].as_str().unwrap();
            label.starts_with("original_Guard_execute")
                || label.starts_with("original_Scatter_execute")
        })
        .unwrap()["before"];
    let mut rules = retail.rules;
    let mut ini = (*retail.processed_rules).clone();
    ini.merge(&native::voice_overrides(&row["input"]));
    rules.bind_type_sound_references(&ini, &native::catalog(corpus));
    let registry = OverlayTypeRegistry::from_ini(&ini, Some(&retail.fixed_art));
    let terrain_rules = TerrainRules::from_ini(&ini);
    let profile = terrain_rules
        .semantics_for_land_type(crate::rules::terrain_rules::LandType::Clear.as_index())
        .unwrap()
        .speed_costs;
    let stride = corpus["histories"]["world"]["zone_storage"]["stride"]
        .as_u64()
        .unwrap() as u16;
    let level = corpus["histories"]["world"]["source_recalc"]["after"]["level"]
        .as_u64()
        .unwrap() as u8;
    let mut sim = Simulation::new();
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test().set_map_width_for_test(stride);
    sim.session_mut_for_test().set_map_height_for_test(stride);

    let cells = (0..stride)
        .flat_map(|y| {
            (0..stride).map(move |x| {
                let mut cell = crate::sim::world::common_raw_test_terrain_cell(x, y, level, false);
                cell.speed_costs = profile;
                cell.base_speed_costs = profile;
                cell
            })
        })
        .collect();
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(
        stride, stride, cells,
    ));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.fog_mut_for_test().set_width_for_test(stride);
    sim.fog_mut_for_test().set_height_for_test(stride);
    let current_house = before["current_house"].as_u64().unwrap();
    let mut owners = BTreeMap::new();
    let mut owner_rows: Vec<_> = before["actors"].as_object().unwrap().values().collect();
    owner_rows.sort_by_key(|actor| {
        (
            actor["owner"].as_u64().unwrap() != current_house,
            actor["owner"].as_u64().unwrap(),
        )
    });
    for actor in owner_rows {
        let pointer = actor["owner"].as_u64().unwrap();
        if owners.contains_key(&pointer) {
            continue;
        }
        let name = format!("NativeHouse{pointer}");
        let owner = sim.intern(&name);
        let mut house = HouseState::new(
            owner,
            u8::try_from(owners.len()).unwrap(),
            None,
            actor["human"].as_u64().unwrap() != 0,
            10_000,
            10,
        );
        house.set_player_control_for_test(actor["player_control"].as_u64().unwrap() != 0);
        sim.houses_mut_for_test().register(house);
        if pointer == current_house {
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(owner));
        }
        owners.insert(pointer, name);
    }
    sim.session_mut_for_test().set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            before["game_mode"].as_u64().unwrap() != 0,
        ),
    );
    sim.session_mut_for_test()
        .set_binary_frame_for_test(before["frame"].as_u64().unwrap() as u32);
    sim.session_mut_for_test()
        .set_tick_for_test(before["frame"].as_u64().unwrap());
    let mut ids = BTreeMap::new();
    let mut native_ids = BTreeMap::new();
    let mut actors: Vec<_> = before["actors"].as_object().unwrap().iter().collect();
    actors.sort_by_key(|(_, actor)| actor["id"].as_u64().unwrap());
    for (name, actor) in actors {
        assert_eq!(
            actor["offline"], 0,
            "unrepresented RobotOffline fixture is excluded explicitly"
        );
        assert_eq!(actor["limbo"], 0);
        assert_eq!(actor["alive"], 1);
        assert_eq!(actor["loco_head"], json!([0, 0, 0]), "standing Foot input");
        let xyz = &actor["position"];
        let coord = DriveCoord {
            x: xyz[0].as_i64().unwrap() as i32,
            y: xyz[1].as_i64().unwrap() as i32,
            z: xyz[2].as_i64().unwrap() as i32,
        };
        let type_name = actor["type_name"].as_str().unwrap();
        assert_eq!(
            json!(rules.object(type_name).unwrap().voice_special_attack),
            actor["voice"]["names"]
        );
        let owner = &owners[&actor["owner"].as_u64().unwrap()];
        let id = sim
            .spawn_object_at_height_with_overlay_registry(
                type_name,
                owner,
                (coord.x / 256) as u16,
                (coord.y / 256) as u16,
                64,
                level,
                &rules,
                &registry,
            )
            .expect("ordinary retail receiver enters supplied clear ground");
        sim.foot_set_location_marked(id, coord, &rules, Some(&registry));
        ids.insert(name.clone(), id);
        native_ids.insert(actor["id"].as_u64().unwrap(), id);
    }

    *sim.main_rng_mut_for_test() =
        SimRng::from_native_state_hex_for_test(rng_hex(row, before, "main"));
    *sim.scenario_rng_mut_for_test() =
        SimRng::from_native_state_hex_for_test(rng_hex(row, before, "scenario"));
    *sim.mapgen_rng_mut_for_test() =
        SimRng::from_native_state_hex_for_test(rng_hex(row, before, "mapgen"));
    Fixture {
        sim,
        rules,
        ids,
        native_ids,
    }
}

fn native_record(hex: &str) -> MegaMissionRecord {
    let bytes: Vec<_> = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    MegaMissionRecord::decode(&CommandRecord::decode_exact(&bytes).unwrap()).unwrap()
}

fn boundary_receipts<'a>(row: &'a Value, boundary: &Value) -> impl Iterator<Item = &'a Value> {
    let first = boundary["first_sequence"].as_u64().unwrap();
    let last = boundary["last_sequence"].as_u64().unwrap();
    row["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |receipt| {
            let sequence = receipt["sequence"].as_u64().unwrap();
            (first..=last).contains(&sequence)
        })
}

fn sound_name<'a>(corpus: &'a Value, id: &Value) -> Option<&'a str> {
    corpus["histories"]["sound_registry"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|sound| sound["fixture_index"] == *id)
        .map(|sound| sound["name"].as_str().unwrap())
}
