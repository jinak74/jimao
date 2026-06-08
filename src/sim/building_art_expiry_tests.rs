use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::art_data::{ArtRegistry, BuildingAnimVariantConfig};
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::sim::mission::leaf::MissionLeafState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::rng::SimRng;
use crate::sim::stage::StageClass;
use crate::util::save_codec;
use serde_json::{Value, json};

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn sections(sections: &Value) -> String {
    let mut text = String::new();
    for (section, keys) in sections.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, raw) in keys.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", raw.as_str().unwrap()));
        }
    }
    text
}

fn stock_rules(golden: &Value, case: &Value) -> RuleSet {
    let mut registry = String::from("[BuildingTypes]\n0=NADEPT\n1=GADEPT\n[Animations]\n");
    for (i, anim) in golden["inputs"]["native_anim_types"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        registry.push_str(&format!("{i}={}\n", anim["name"].as_str().unwrap()));
    }
    let layers = golden["inputs"]["layers"].as_array().unwrap();
    let mut stack = RulesLayerStack::new(IniFile::from_str(&format!(
        "{registry}{}",
        sections(&layers[0]["selected"])
    )));
    for layer in &layers[1..] {
        if layer["absent"] == true {
            continue;
        }
        let kind = match layer["file"].as_str().unwrap() {
            "LANGRULE.INI" => RulesLayerKind::LangRule,
            "MPBattleMD.ini" => RulesLayerKind::GameMode,
            "XMP03T4.MAP" => RulesLayerKind::Scenario,
            other => panic!("unknown layer {other}"),
        };
        stack.push(kind, IniFile::from_str(&sections(&layer["selected"])));
    }
    let building = case["building"].as_str().unwrap();
    let mut controls = format!("[{building}]\n");
    for (field, key) in [("unit_repair", "UnitRepair"), ("grinding", "Grinding")] {
        if let Some(value) = case[field].as_i64() {
            controls.push_str(&format!(
                "{key}={}\n",
                if value != 0 { "yes" } else { "no" }
            ));
        }
    }
    stack.push(RulesLayerKind::Scenario, IniFile::from_str(&controls));
    let art_ini = IniFile::from_str(&sections(&golden["inputs"]["art"]["selected"]));
    let mut rules =
        RuleSet::from_processed_rules(&stack.process_with_fixed_art(&art_ini).unwrap()).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for anim in golden["inputs"]["native_anim_types"].as_array().unwrap() {
        art.bind_anim_frame_count_for_test(
            anim["name"].as_str().unwrap(),
            integer(&anim["raw_shp_frame_count"]),
        );
    }

    let entry = art.get_mut(building).unwrap();
    if let Some(value) = case["is_anim_delayed_fire"].as_i64() {
        entry.is_anim_delayed_fire = value != 0;
    }
    let template = entry
        .building_anims
        .iter()
        .find(|c| c.native_slot == 10)
        .unwrap()
        .clone();
    let mut supplied = case["slot_names"].as_object().cloned().unwrap_or_default();
    if let Some(name) = case["initial_type"].as_str() {
        supplied
            .entry(integer(&case["slot"]).to_string())
            .or_insert_with(|| json!({}));
        let names = supplied
            .get_mut(&integer(&case["slot"]).to_string())
            .unwrap();
        names["normal"] = json!(name);
        names["damaged"] = json!(name);
    }
    for (slot, variants) in supplied {
        let slot: u8 = slot.parse().unwrap();
        if !entry
            .building_anims
            .iter()
            .any(|config| config.native_slot == slot)
        {
            let mut config = template.clone();
            config.native_slot = slot;
            config.anim_type.clear();
            config.damaged_variant = None;
            config.garrisoned_variant = None;
            config.z_adjust = 0;
            entry.building_anims.push(config);
        }
        let config = entry
            .building_anims
            .iter_mut()
            .find(|c| c.native_slot == slot)
            .unwrap();
        for (variant, name) in variants.as_object().unwrap() {
            let name = name.as_str().unwrap();
            let variant_config = || BuildingAnimVariantConfig {
                anim_type: name.to_owned(),
                loop_start: 0,
                loop_end: 0,
                loop_count: 0,
                rate: 0,
                start_frame: 0,
                ping_pong: false,
            };
            match variant.as_str() {
                "normal" => config.anim_type = name.to_owned(),
                "damaged" => config.damaged_variant = Some(variant_config()),
                "garrisoned" => config.garrisoned_variant = Some(variant_config()),
                other => panic!("unknown native variant {other}"),
            }
        }
    }
    rules.install_art_data(art);
    rules
}

fn scene(golden: &Value, row: &Value) -> (Simulation, RuleSet, u64, u64) {
    let case = &row["input"];
    let rules = stock_rules(golden, case);
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(200);
    sim.session.game_options_mut_for_test().game_speed = integer(&row["game_speed"]);
    *sim.native_unique_ids =
        Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(0));
    *sim.main_rng =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
    let building = case["building"].as_str().unwrap();
    let id = sim.substrate.allocate_stable_id();
    let contact = sim.substrate.allocate_stable_id();
    let mut actor =
        GameEntity::test_default_of_category(contact, "HTNK", "A", 10, 10, EntityCategory::Unit);
    actor.set_type_ref_for_test(sim.interner.intern("HTNK"));
    actor.set_owner_for_test(sim.interner.intern("A"));
    sim.substrate.entities.insert(actor);
    let mut entity =
        GameEntity::test_default_of_category(id, building, "A", 6, 9, EntityCategory::Structure);
    entity.set_type_ref_for_test(sim.interner.intern(building));
    entity.set_owner_for_test(sim.interner.intern("A"));
    entity
        .health
        .set_for_test(case["health"].as_i64().unwrap_or(1200) as i32);
    entity.install_native_stage_fixture(StageClass::constructed(200));
    entity.mission_leaf = MissionLeafState::constructed(EntityCategory::Structure, 200);
    entity
        .mission_leaf
        .set_building_ready_latch(case["ready"].as_u64().unwrap_or(0) as u8);
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(case["mission"].as_i64().unwrap_or(20) as i32),
        queued: MissionId::from_raw(case["queued"].as_i64().unwrap_or(-1) as i32),
        suspended: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(200, 0),
    });
    let contacts = &row["before"]["contacts"];
    let count = case["contact_count"]
        .as_u64()
        .unwrap_or(contacts.as_array().unwrap().len() as u64) as usize;
    *entity.seldom.radio_contacts = crate::sim::radio::contacts::Contacts::with_capacity(count);
    for (i, pointer) in contacts.as_array().unwrap().iter().take(count).enumerate() {
        if pointer.as_u64().unwrap() != 0 {
            entity.seldom.radio_contacts.set_slot(i, contact);
        }
    }

    if case["garrison_count"].as_i64().unwrap_or(0) > 0 {
        entity
            .passenger_role_mut_for_test()
            .occupants_mut()
            .add_for_test(contact);
    }
    sim.substrate.entities.insert(entity);
    let slot = integer(&case["slot"]) as u8;
    let expired = set_building_anim_slot(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        slot,
        case["health"].as_i64().unwrap_or(1200) <= 600,
        false,
        0,
        &rules,
    )
    .unwrap();
    assert!(!sim.anim(expired).unwrap().completed());
    sim.substrate
        .anims
        .get_mut(expired)
        .unwrap()
        .install_building_expiry_fixture(
            case["slot_marker"].as_i64().unwrap_or(1) != 0,
            case["completion"].as_i64().unwrap_or(0) != 0,
        );
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity
        .lifecycle
        .set_object_alive_for_test(case["alive"].as_i64().unwrap_or(1) != 0);
    if let Some(health) = case["callback_health"].as_i64() {
        entity.health.set_for_test(health as i32);
    }
    if case["unmatched"] == true {
        entity.building_art.anim_slots[usize::from(slot)] = None;
        sim.substrate.rebuild_building_anim_slot_indices();
    }
    (sim, rules, id, expired)
}

fn anim_state(sim: &Simulation, anim: &crate::sim::anim_class::AnimObject) -> Value {
    let runtime = &anim.runtime();
    json!({
        "type_name": sim.interner.resolve(anim.type_id()), "native_id": anim.native_unique_id(),
        "location": [anim.world_coord().x, anim.world_coord().y, anim.world_coord().z],
        "z_adjust": anim.z_adjust(), "draw_flags": anim.draw_flags(),
        "completion_marker": u8::from(anim.completed()), "slot_marker": u8::from(anim.is_building_anim()),
        "owner_object": anim.owner_entity().unwrap_or(0),
        "runtime": {
            "current_frame": runtime.current_frame, "frame_step": runtime.frame_step,
            "delay_remaining": runtime.delay_remaining, "rate_reload": runtime.rate_reload,
            "frame_timer": [runtime.frame_timer.start_frame(), runtime.frame_timer.duration()],
            "loop_remaining": runtime.loop_remaining, "first_ai_guard": u8::from(runtime.first_ai_guard),
            "constructor_reverse": u8::from(runtime.constructor_reverse),
            "inactive": u8::from(runtime.inactive), "paused": u8::from(runtime.paused),
        }
    })
}

fn assert_boundary(sim: &Simulation, id: u64, native: &Value, name: &str) {
    let expected_anims = native["anims"].as_array().unwrap();
    let rust_anims: Vec<_> = sim.substrate.anims.iter().map(|(_, anim)| anim).collect();
    assert_eq!(
        rust_anims.len(),
        expected_anims.len(),
        "{name}: live/deferred store"
    );
    for anim in rust_anims {
        let expected = expected_anims
            .iter()
            .find(|a| integer(&a["native_id"]) == anim.native_unique_id())
            .unwrap();
        let observed = anim_state(sim, anim);
        for (key, value) in observed.as_object().unwrap() {
            assert_eq!(
                value,
                &expected[key],
                "{name}: Anim {} {key}",
                anim.native_unique_id()
            );
        }
    }
    let expected_ids: Vec<_> = native["slots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ptr| {
            if ptr == 0 {
                None
            } else {
                Some(integer(
                    &expected_anims
                        .iter()
                        .find(|a| a["pointer"] == *ptr)
                        .unwrap()["native_id"],
                ))
            }
        })
        .collect();
    let observed_ids: Vec<_> = sim
        .entities()
        .get(id)
        .unwrap()
        .building_art
        .anim_slots
        .iter()
        .map(|id| id.map(|id| sim.anim(id).unwrap().native_unique_id()))
        .collect();
    assert_eq!(observed_ids, expected_ids, "{name}: all21 slots");
    let observed_logic: Vec<_> = sim
        .logic_order()
        .iter()
        .map(|id| sim.anim(*id).unwrap().native_unique_id())
        .collect();
    let expected_logic: Vec<_> = native["logic"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ptr| {
            integer(
                &expected_anims
                    .iter()
                    .find(|a| a["pointer"] == *ptr)
                    .unwrap()["native_id"],
            )
        })
        .collect();
    assert_eq!(observed_logic, expected_logic, "{name}: Logic order");
}
