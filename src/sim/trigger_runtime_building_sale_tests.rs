use super::*;
use crate::map::map_file::MapFile;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{KillCallback, KillSource};
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
use crate::sim::world::UninitContext;
use crate::sim::world::intern_rule_type_ids;
use serde_json::{Value, json};

fn definitions(case: &Value) -> MapFile {
    let mut text = String::from(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
         [Basic]\nNewINIFormat=4\n",
    );
    if let Some(sections) = case["input"]["definitions"].as_object() {
        for (section, entries) in sections {
            text.push_str(&format!("[{section}]\n"));
            for (key, value) in entries.as_object().unwrap() {
                text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
            }
        }
    }
    MapFile::from_bytes(text.as_bytes()).unwrap()
}

fn scene(case: &Value, corpus: &Value) -> (Simulation, RuleSet, u64) {
    let inputs = &case["native_inputs"];
    let typ = &inputs["type"];
    let type_name = typ["name"].as_str().unwrap();
    let flag = |key: &str| {
        if case["input"][key].as_bool().unwrap_or(false) {
            "yes"
        } else {
            "no"
        }
    };
    let mut rule_text = format!(
        "[General]\nRefundPercent=50%\n[Countries]\n0=Americans\n1=SaleNewCountry\n\
             [Animations]\n0=GAPOWR_A\n1=GAPOWR_AD\n\
             [BuildingTypes]\n0={type_name}\n[{type_name}]\nStrength={}\nCost={}\n\
             DontScore={}\nInsignificant={}\n",
        typ["strength"].as_i64().unwrap(),
        typ["cost"].as_i64().unwrap(),
        flag("dont_score"),
        flag("insignificant"),
    );
    for (name, country) in [("OLD", "Americans"), ("NEW", "SaleNewCountry")] {
        if let Some(house) = inputs["houses"].get(name) {
            rule_text.push_str(&format!("[{country}]\n"));
            for (key, value) in house["country_keys"].as_object().unwrap() {
                rule_text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
            }
        }
    }
    let mut art_text = String::new();
    for (section, entries) in corpus["art_input"].as_object().unwrap() {
        art_text.push_str(&format!("[{section}]\n"));
        for (key, value) in entries.as_object().unwrap() {
            art_text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    let art = IniFile::from_str(&art_text);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&rule_text),
        &art,
    )
    .unwrap();

    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    for animation in corpus["native_anim_inputs"].as_array().unwrap() {
        rules.bind_anim_frame_count_for_test(
            animation["name"].as_str().unwrap(),
            animation["raw_shp_frame_count"].as_i64().unwrap() as i32,
        );
    }
    let mut sim = Simulation::new();
    sim.install_resolved_terrain_for_new_map(test_flat_ground_grid(32));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_game_mode(
            inputs["game_mode"].as_i64().unwrap() as i32,
        ),
    );
    for (name, country) in [("OLD", "Americans"), ("NEW", "SaleNewCountry")] {
        let Some(prior) = case["before"]["houses"].get(name) else {
            continue;
        };
        let owner = sim.intern(name);
        let house_inputs = &inputs["houses"][name];
        assert_eq!(
            u64::from(rules.country_index(country).unwrap().0),
            house_inputs["country_index"].as_u64().unwrap()
        );
        let country = sim.intern(country);
        let mut house = HouseState::new(
            owner,
            0,
            Some(country),
            house_inputs["human"].as_bool().unwrap(),
            prior["credits"].as_i64().unwrap() as i32,
            10,
        );
        house.set_player_control_for_test(house_inputs["player_control"].as_bool().unwrap());
        house.project_country_mults(&rules, &sim.interner);
        let bits =
            house.cost_factors().country[rules.object(type_name).unwrap().factor_slot()].bits();
        let raw = bits
            .to_le_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(
            raw,
            house_inputs["country_cost_buildings_bits"]
                .as_str()
                .unwrap()
        );
        sim.houses.register(house);
    }
    let id = sim
        .spawn_object(type_name, "OLD", 10, 10, 0, &rules)
        .unwrap();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    let mission = if case["input"]["ordinary_record_kill"]
        .as_bool()
        .unwrap_or(false)
    {
        MissionType::Guard
    } else {
        MissionType::Selling
    };
    entity
        .mission
        .set_current_for_test(MissionId::from_known(mission), 2);
    assert_eq!(
        i64::from(entity.building_loss_index()),
        case["constructor_loss_field"].as_i64().unwrap()
    );
    assert_eq!(
        i64::from(entity.health.current()),
        case["before"]["health"].as_i64().unwrap()
    );
    assert_eq!(
        entity.building_art.actually_placed(),
        case["before"]["actually_placed"].as_bool().unwrap()
    );
    assert_eq!(
        entity.building_art.damage_state_active(),
        case["before"]["damaged_mode"].as_bool().unwrap()
    );
    let slot3 = entity.building_art.anim_slots()[3];
    let slot3 = slot3.map(|id| {
        sim.interner
            .resolve(sim.substrate.anims.get(id).unwrap().type_id())
    });
    assert_eq!(json!(slot3), case["before"]["slot3"]);
    let map = definitions(case);
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &Default::default(),
        None,
        None,
        None,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );
    if let Some(tag) = case["input"]["definitions"]["Tags"]
        .as_object()
        .and_then(|tags| tags.keys().next())
    {
        attach_object_trigger_tag(
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.trigger_runtime,
            id,
            Some(tag),
        );
    }
    (sim, rules, id)
}

fn stable_state(sim: &Simulation, id: u64, expected: &Value) -> Value {
    let entity = sim
        .entities()
        .get(id)
        .expect("UnInit retains the receiver until pending deletion drains");
    let houses = expected["houses"].as_object().unwrap().keys().map(|name| {
        let owner = sim.interner.get(name).unwrap();
        let house = &sim.houses[&owner];
        (name.clone(), json!({"credits":house.economy().credits(), "losses":house.stats().buildings_lost(), "score":house.economy().score()}))
    }).collect::<serde_json::Map<_, _>>();
    let triggers = sim
        .trigger_runtime
        .triggers
        .iter()
        .flatten()
        .map(|trigger| json!({"enabled":trigger.enabled, "completed":trigger.completed}))
        .collect::<Vec<_>>();
    json!({"owner":sim.interner.resolve(entity.owner()),
        "loss_field":entity.building_loss_index(), "health":entity.health.current(),
        "globals":sim.trigger_runtime.globals_set, "houses":houses, "triggers":triggers})
}

fn expected_stable_state(state: &Value) -> Value {
    let triggers = state["triggers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|trigger| json!({"enabled":trigger["enabled"], "completed":trigger["completed"]}))
        .collect::<Vec<_>>();
    json!({"owner":state["owner"], "loss_field":state["loss_field"], "health":state["health"],
        "globals":state["globals"], "houses":state["houses"], "triggers":triggers})
}

fn initial_techno_state(sim: &Simulation, objects: &[u64]) -> Value {
    let rows = objects
        .iter()
        .map(|&id| {
            let entity = sim.entities().get(id).unwrap();
            let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            json!({"type": sim.interner.resolve(entity.type_ref()),
                "owner": sim.interner.resolve(entity.owner()),
                "health": entity.health.current(),
                "alive": entity.lifecycle.object_alive(),
                "marked": entity.lifecycle.cell_marked(),
                "limbo": entity.lifecycle.in_limbo(),
                "location": [coord.x, coord.y, coord.z]})
        })
        .collect::<Vec<_>>();
    let records = ["OLD", "NEW"]
        .into_iter()
        .map(|name| {
            let house = &sim.houses[&sim.interner.get(name).unwrap()];
            let records = (0..house.initial_techno_record_count())
                .map(|index| {
                    let (typ, cell) = house.initial_techno_record(index).unwrap();
                    json!({"type": sim.interner.resolve(typ), "cell": [cell.0, cell.1]})
                })
                .collect::<Vec<_>>();
            (name.to_owned(), json!(records))
        })
        .collect::<serde_json::Map<_, _>>();
    let pending = sim
        .pending_delete()
        .object_ids()
        .iter()
        .map(|id| objects.iter().position(|object| object == id).unwrap())
        .collect::<Vec<_>>();
    json!({"objects": rows, "records": records, "pending": pending})
}
