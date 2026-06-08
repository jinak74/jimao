use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::components::BuildingUp;
use crate::sim::house_state::HouseState;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::radio::{RadioMessage, RadioPayload, transmit, transmit_to_contact};
use crate::sim::rng::{SimRng, trace_draws};
use crate::sim::world::PlacementEvidence;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_object_admission::set_logic_order_for_test;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use serde_json::{Value, json};

fn rng_digest(hex: String) -> String {
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    crate::util::sha256::sha256_hex(&bytes)
}

fn prior_building(sim: &mut Simulation, rules: &RuleSet, name: &str, x: u16, y: u16) -> u64 {
    let id = sim
        .spawn_object_limbo_at_height(name, "Americans", x, y, 0, 0, rules)
        .unwrap();

    let prior_mission = sim.substrate.entities.get(id).unwrap().mission.clone();
    assert!(
        sim.reveal_constructed_object_at_height(
            id,
            x,
            y,
            0,
            0,
            PlacementEvidence::EvaluateMark,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_some()
    );
    sim.substrate.entities.get_mut(id).unwrap().mission = prior_mission;
    id
}

fn joined_fixture(rules: &RuleSet, row: &Value) -> (Simulation, u64) {
    let input = &row["input"];
    let name = input["name"].as_str().unwrap();
    let route = input["route"].as_str().unwrap();
    let mut sim = Simulation::new();

    sim.session.game_options_mut_for_test().game_speed = 3;
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        test_flat_ground_grid(24),
    );
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let owner = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, Some(owner), route == "player", 5000, 10);
    house.set_current_iq_for_test(0);
    sim.houses.register(house);
    let id = prior_building(&mut sim, rules, name, 6, 9);
    let yard = prior_building(&mut sim, rules, "GACNST", 12, 12);
    {
        let entity = sim.substrate.entities.get_mut(yard).unwrap();
        entity.finish_building_construction_for_test();
        entity.building_art.set_actually_placed_for_test(true);
        entity.building.building_last_operational.set_for_test(true);
    }

    *sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(0));
    let seed = input["seed"].as_u64().unwrap();
    *sim.main_rng = SimRng::new(seed);
    *sim.scenario_rng = SimRng::new(seed);
    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.smudge_grid.as_ref(),
        vec![id],
    );
    assert_eq!(sim.main_rng.native_state_hex(), row["rng_before"]["main"]);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        row["rng_before"]["scenario"]
    );
    if let Some(health) = input["health"].as_i64() {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(health as i32);
    }
    let control = rules.buildup_control(name);
    let entry = match route {
        "player" => BuildingUp::placed_by_player(control, 0),
        "computer" => BuildingUp::placed_by_computer(control, 0),
        "deploy" => BuildingUp::deployed(control, 0),
        _ => panic!("unknown native entry {route}"),
    };
    if route == "player" {
        transmit(
            &mut sim,
            yard,
            id,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .install_building_up(entry, 0);
    if route == "player" {
        transmit(
            &mut sim,
            id,
            yard,
            RadioMessage::DockArrived,
            RadioPayload::default(),
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        transmit_to_contact(
            &mut sim,
            yard,
            RadioMessage::Break,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    (sim, id)
}

fn assert_joined_frame(sim: &Simulation, id: u64, frame: &Value, context: &str) {
    let entity = sim.substrate.entities.get(id).unwrap();
    let stage = entity.native_stage();
    let building = json!({
        "bstate": entity.building_body_state().unwrap(),
        "done": entity.building_ready_latch(),
        "mission": entity.mission.current().raw(),
        "queued": entity.mission.queued().raw(),
        "rate": stage.rate(),
        "stage": stage.value(),
        "status": entity.mission.handler_state(),
        "timer": [stage.timer().start_frame(), stage.timer().duration()],
    });
    assert_eq!(building, frame["building"], "{context}: building");
    assert_eq!(
        json!([
            entity.body_facing.destination(),
            entity.body_facing.start_word(),
        ]),
        frame["body_facing"],
        "{context}: both native FacingClass words"
    );
    assert_eq!(
        i64::from(entity.queued_building_body_state().unwrap()),
        frame["queued_bstate"].as_i64().unwrap(),
        "{context}: queued body"
    );
    assert_eq!(
        u64::from(entity.building_art.actually_placed()),
        frame["placed"].as_u64().unwrap(),
        "{context}: placement"
    );
    assert_eq!(
        u64::from(entity.building.building_last_operational.is_operational()),
        frame["old_operational"].as_u64().unwrap(),
        "{context}: operational sample"
    );

    let timer = entity.mission.dispatch_timer();
    assert_eq!(
        [i64::from(timer.start_frame()), i64::from(timer.delay())],
        [
            frame["mission_timer"][0].as_i64().unwrap(),
            frame["mission_timer"][2].as_i64().unwrap()
        ],
        "{context}: mission timer"
    );
    if let Some(rng) = frame.get("rng") {
        assert_eq!(
            sim.main_rng.native_state_hex(),
            rng["main"],
            "{context}: Main RNG"
        );
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            rng["scenario"],
            "{context}: Scenario RNG"
        );
    } else {
        assert_eq!(
            rng_digest(sim.main_rng.native_state_hex()),
            frame["rng_sha256"]["main"],
            "{context}: complete Main state digest"
        );
        assert_eq!(
            rng_digest(sim.scenario_rng.native_state_hex()),
            frame["rng_sha256"]["scenario"],
            "{context}: complete Scenario state digest"
        );
    }
    let native_anims = frame["anims"].as_array().unwrap();
    let rust_anims: Vec<_> = sim.anims().map(|(_, anim)| anim).collect();
    assert_eq!(
        rust_anims.len(),
        native_anims.len(),
        "{context}: live animations"
    );
    for (anim, expected) in rust_anims.iter().zip(native_anims) {
        let runtime = &anim.runtime();
        assert_eq!(
            sim.interner.resolve(anim.type_id()),
            expected["type_name"].as_str().unwrap(),
            "{context}: retained type identity"
        );
        assert_eq!(
            i64::from(anim.native_unique_id()),
            expected["native_id"].as_i64().unwrap(),
            "{context}: native ID"
        );
        assert_eq!(
            u64::from(anim.draw_flags()),
            expected["draw_flags"].as_u64().unwrap(),
            "{context}: draw flags"
        );
        assert_eq!(
            i64::from(anim.z_adjust()),
            expected["z_adjust"].as_i64().unwrap(),
            "{context}: Z adjustment"
        );
        let coord = anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.resolved_terrain.as_ref(),
            anim.stable_id(),
        )
        .unwrap();
        assert_eq!(
            json!([coord.x, coord.y, coord.z]),
            expected["location"],
            "{context}: world location"
        );
        assert!(
            anim.owner_entity().is_none(),
            "{context}: slot reference is distinct from Object owner"
        );
        assert_eq!(expected["owner_object"], 0);
        assert_eq!(expected["alive"], 1);
        assert_eq!(expected["limbo"], 0);
        assert_eq!(expected["is_bouncing"], 0);
        assert!(anim.bounce().is_none());
        assert_eq!(
            json!({
                "constructor_reverse": u8::from(runtime.constructor_reverse),
                "current_frame": runtime.current_frame,
                "delay_remaining": runtime.delay_remaining,
                "first_ai_guard": u8::from(runtime.first_ai_guard),
                "frame_step": runtime.frame_step,
                "frame_timer": [runtime.frame_timer.start_frame(), runtime.frame_timer.duration()],
                "inactive": u8::from(runtime.inactive),
                "loop_remaining": runtime.loop_remaining,
                "paused": u8::from(runtime.paused),
                "rate_reload": runtime.rate_reload,
            }),
            expected["runtime"],
            "{context}: Anim runtime"
        );
    }

    let native_pointer = |rust_id| {
        if rust_id == id {
            return frame["logic"][0].as_u64().unwrap();
        }
        let anim = sim.anim(rust_id).unwrap();
        native_anims
            .iter()
            .find(|row| row["native_id"].as_i64() == Some(i64::from(anim.native_unique_id())))
            .unwrap()["pointer"]
            .as_u64()
            .unwrap()
    };
    let logic: Vec<_> = sim
        .live_object_order_snapshot()
        .into_iter()
        .map(native_pointer)
        .collect();
    assert_eq!(json!(logic), frame["logic"], "{context}: live order");
    let slots: Vec<_> = entity
        .building_art
        .anim_slots()
        .iter()
        .map(|slot| slot.map_or(0, native_pointer))
        .collect();
    assert_eq!(json!(slots), frame["slots"], "{context}: retained slots");
    assert!(
        entity.seldom.radio_contacts.slot(0).is_none(),
        "{context}: contact cleanup"
    );
}
