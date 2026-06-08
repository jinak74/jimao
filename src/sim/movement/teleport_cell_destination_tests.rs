use crate::map::entities::EntityCategory;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::retail_ini_fixture::retail_battle_rules_for_map;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::infantry_scatter::infantry_destination_inputs_available;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::locomotor_owner::end_admitted_piggyback;
use crate::sim::movement::track_path::complete_pending_order;
use crate::sim::occupancy::RawCellKey;
use crate::sim::rng::SimRng;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::stage::StageClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::world::rng_state;
use crate::util::save_codec;
use serde_json::{Value, json};

fn signed(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: signed(&value[0]),
        y: signed(&value[1]),
        z: signed(&value[2]),
    }
}

fn nullable_coord(value: &Value) -> Option<DriveCoord> {
    let point = coord(value);
    (point != DriveCoord { x: 0, y: 0, z: 0 }).then_some(point)
}

fn pair(value: &Value) -> (u16, u16) {
    (signed(&value[0]) as u16, signed(&value[1]) as u16)
}

fn timer(value: &Value) -> CdTimer {
    CdTimer::from_raw(signed(&value[0]), signed(&value[1]))
}

fn row_named<'a>(data: &'a Value, name: &str) -> &'a Value {
    data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == name)
        .unwrap()
}

fn fixture(row: &Value, rules: &RuleSet) -> (Simulation, u64, InternedId) {
    let before = &row["before"];
    let input = &row["input"];
    let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap());
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.session
        .set_binary_frame_for_test(input["frame"].as_u64().unwrap() as u32);
    sim.session.game_options_mut_for_test().game_speed = signed(&input["game_speed"]);
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            row["human_input"]["game_mode"].as_u64().unwrap() != 0,
        ),
    );
    sim.session.set_map_width_for_test(32);
    sim.session.set_map_height_for_test(32);
    sim.session
        .set_map_name_for_test("CLEG supplied command cells".into());
    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds {
        base: 16,
        off_fc: -16,
        off_100: -16,
        off_104: 64,
        off_108: 64,
    }));

    sim.set_playfield_size_height_for_test(Some(0));
    let mut cells: Vec<_> = (0..32)
        .flat_map(|y| {
            (0..32).map(move |x| {
                let mut cell = crate::sim::world::common_raw_test_terrain_cell(x, y, 0, false);

                cell.speed_costs = crate::rules::terrain_rules::SpeedCostProfile {
                    foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    track: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    float: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
                };
                cell.base_speed_costs = cell.speed_costs;
                cell
            })
        })
        .collect();

    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(32, 32);
    for native in before["cells"].as_array().unwrap() {
        let (x, y) = pair(&native["coord"]);
        let cell = &mut cells[usize::from(y) * 32 + usize::from(x)];
        cell.level = native["level"].as_u64().unwrap() as u8;
        cell.slope_type = native["slope"].as_u64().unwrap() as u8;
        if let Some(overlay) = native.get("overlay_id") {
            overlays.cell_mut_for_test(x, y).overlay_id =
                overlay.as_i64().and_then(|id| u8::try_from(id).ok());
        }
        cell.bridge_facts.raw_flags = native["structural_flags"].as_u64().unwrap() as u32;
        assert_eq!(native["land"], 0, "fixture has only native land0");
    }
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(32, 32, cells));
    *sim.overlay_grid = Some(overlays);
    let owner = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, None, input["human"].as_bool().unwrap(), 0, 10);
    house.set_player_control_for_test(
        row["human_input"]["player_control_byte"].as_u64().unwrap() != 0,
    );
    sim.houses.register(house);
    assert_eq!(row["human_input"]["house_index"], 0);
    assert_eq!(row["human_input"]["player_control_byte"], 0);
    assert_eq!(row["human_input"]["original_predicate_al"], 1);
    let id = sim
        .construct_object_limbo_at_height(
            "CLEG",
            "Americans",
            10,
            10,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    assert_eq!(actor.category(), EntityCategory::Infantry);
    assert_eq!(
        actor.locomotor.as_ref().unwrap().active_kind(),
        LocomotorKind::Teleport
    );
    actor.lifecycle.set_in_limbo_for_test(false);
    actor.lifecycle.set_cell_marked_for_test(true);
    actor
        .position
        .put_location(coord(&before["actor"]["coords"]));
    actor.set_on_bridge(signed(&before["actor"]["on_bridge"]) != 0);
    actor.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(signed(&before["actor"]["mission"])),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(signed(&before["actor"]["queued_mission"])),
        movement_bypass_latch: 0,
        handler_state: before["actor"]["mission_status"].as_u64().unwrap() as u32,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(
            signed(&before["actor"]["mission_timer"][0]),
            signed(&before["actor"]["mission_timer"][1]),
        ),
    });
    actor
        .mission_leaf
        .set_infantry_doing_verified(signed(&before["actor"]["doing"]))
        .unwrap();
    let infantry = actor.infantry.as_mut().unwrap();
    infantry.set_is_prone_for_test(signed(&before["actor"]["prone"]) != 0);
    infantry.set_cell_entry_blocked_for_test(signed(&before["actor"]["entry_blocked"]) != 0);
    let stage = &before["actor"]["stage"];
    actor.install_native_stage_fixture(StageClass::from_native_fixture(
        signed(&stage[0]),
        signed(&stage[1]) as u8,
        CdTimer::from_raw(signed(&stage[2]), signed(&stage[3])),
        signed(&stage[4]),
        signed(&stage[5]),
    ));

    let aux = before["actor"]["aux"].as_u64().unwrap();
    actor
        .navigation
        .set_nav_com_aux_for_test((aux != 0).then_some(NavTargetRef::Object { id: aux }));
    actor
        .navigation
        .set_nav_com_for_test((!before["actor"]["navcell"].is_null()).then(|| {
            let (rx, ry) = pair(&before["actor"]["navcell"]);
            NavTargetRef::cell(rx, ry)
        }));
    actor.navigation.path_replay_mut().set_directions_for_test(
        before["actor"]["path"]
            .as_array()
            .unwrap()
            .iter()
            .map(|word| signed(word) as u8)
            .collect(),
    );
    actor.navigation.path_replay_mut().set_cursor_for_test(0);
    actor
        .navigation
        .path_replay_mut()
        .set_reference_cell_for_test(Some((
            signed(&before["actor"]["reference"][0]) as i16,
            signed(&before["actor"]["reference"][1]) as i16,
        )));
    actor
        .navigation
        .path_runtime_mut()
        .set_movement_timer_for_test(timer(&before["actor"]["movement_timer"]));
    actor
        .navigation
        .path_runtime_mut()
        .set_blocked_timer_for_test(timer(&before["actor"]["blocked_timer"]));
    actor
        .navigation
        .path_runtime_mut()
        .set_retries_left_for_test(before["actor"]["retries"].as_u64().unwrap() as u32);

    for native in before["cells"].as_array().unwrap() {
        let (x, y) = pair(&native["coord"]);
        for (plane, layer) in [(0, MovementLayer::Ground), (1, MovementLayer::Bridge)] {
            let raw = native["raw"][plane].as_u64().unwrap() as u8;
            let index = native["owners"][plane].as_u64().unwrap();
            assert!(index == 0 || index == u64::from(u32::MAX));
            assert!(raw != 0 || index == u64::from(u32::MAX));
            sim.substrate.raw_cell_occupation.write_occupant(
                RawCellKey::Real(x, y),
                layer,
                raw,
                (index == 0).then_some(owner),
                true,
            );
        }
    }
    if let Some(transport) = input.get("transport") {
        let target = sim
            .construct_object_limbo_at_height(
                "FV",
                "Americans",
                12,
                10,
                0,
                0,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let supplied = coord(&transport["coords"]);
        let vehicle = sim.substrate.entities.get_mut(target).unwrap();
        vehicle.lifecycle.set_in_limbo_for_test(false);
        vehicle.lifecycle.set_cell_marked_for_test(true);
        vehicle.position.put_location(supplied);
        vehicle.health.set_for_test(signed(&transport["health"]));
        vehicle.set_on_bridge(
            transport
                .get("on_bridge")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        );
        let layer = if vehicle.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let cell = (vehicle.position.rx(), vehicle.position.ry());
        if transport["cell_content"].as_bool().unwrap() {
            sim.substrate.occupancy.add(
                cell.0,
                cell.1,
                target,
                layer,
                None,
                crate::sim::occupancy::CellListInsertion::from_category(EntityCategory::Unit),
            );
        }
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::object(target)));
        if input.get("chrono_timer").and_then(Value::as_bool) == Some(true) {

            assert_ne!(before["actor"]["target"], "0x0");
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .attack_target
                .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target)));
        }
        assert_eq!((cell.0, cell.1), pair(&row["transport_input"]["mapcoords"]));
        assert_eq!(
            foot_navigation_coordinate(
                &sim.substrate.entities,
                sim.resolved_terrain.as_ref(),
                target
            )
            .unwrap(),
            coord(&row["transport_input"]["navcoords"])
        );
        assert_eq!(
            row["transport_input"]["rtti"], 1,
            "original Unit target receiver"
        );
    }
    import_rng(&mut sim, &row["rng_before"]);
    (sim, id, owner)
}

fn import_rng(sim: &mut Simulation, native: &Value) {
    *sim.main_rng = SimRng::from_native_state_hex_for_test(native["main"].as_str().unwrap());
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(native["scenario"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(native["mapgen"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, native: &Value, context: &str) {
    for (name, rng) in [
        ("main", sim.main_rng.native_state_hex()),
        ("scenario", sim.scenario_rng.native_state_hex()),
        ("mapgen", sim.mapgen_rng.native_state_hex()),
    ] {
        assert_eq!(
            rng,
            native[name].as_str().unwrap(),
            "{context}: full {name} RNG"
        );
    }
}

fn assert_runtime(sim: &Simulation, id: u64, native: &Value, context: &str) {
    let loco = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap();
    let runtime = loco.teleport_runtime().unwrap();
    assert_eq!(
        runtime.warp.as_ref().and_then(|warp| warp.destination),
        nullable_coord(&native["armed_xyz"]),
        "{context}: armed+1C"
    );
    assert_eq!(
        runtime.resolved,
        nullable_coord(&native["resolved_xyz"]),
        "{context}: resolved+28"
    );
    assert_eq!(
        runtime.requested,
        signed(&native["request_byte"]) != 0,
        "{context}: request+34"
    );
    assert_eq!(
        loco.is_powered(),
        signed(&native["powered"]) != 0,
        "{context}: powered"
    );

    assert_eq!(native["reference_count"], 1);
    assert_eq!(native["secondary_byte"], 0);
}

fn assert_state(sim: &Simulation, id: u64, owner: InternedId, native: &Value, context: &str) {
    let actor = sim.substrate.entities.get(id).unwrap();
    let expected = &native["actor"];
    assert_eq!(
        super::super::ground_pose::position_world_coord(&actor.position),
        coord(&expected["coords"]),
        "{context}: physical Location"
    );
    assert_eq!(
        actor.on_bridge(),
        signed(&expected["on_bridge"]) != 0,
        "{context}: OnBridge"
    );
    assert_eq!(
        actor.mission.current().raw(),
        signed(&expected["mission"]),
        "{context}: current mission"
    );
    assert_eq!(
        actor.mission.queued().raw(),
        signed(&expected["queued_mission"]),
        "{context}: queued mission"
    );
    assert_eq!(
        actor.mission.handler_state(),
        expected["mission_status"].as_u64().unwrap() as u32,
        "{context}: handler state"
    );
    let dispatch = actor.mission.dispatch_timer();
    assert_eq!(
        json!([dispatch.start_frame(), dispatch.delay()]),
        expected["mission_timer"],
        "{context}: Mission timer"
    );
    assert_eq!(
        actor.mission_leaf.as_infantry().unwrap().doing(),
        signed(&expected["doing"]),
        "{context}: Doing"
    );
    assert_eq!(
        actor.infantry.unwrap().is_prone(),
        signed(&expected["prone"]) != 0,
        "{context}: prone"
    );
    assert_eq!(
        actor.infantry.unwrap().cell_entry_blocked(),
        signed(&expected["entry_blocked"]) != 0,
        "{context}: entry blocked"
    );
    let stage = actor.native_stage();
    let serialized = serde_json::to_value(stage).unwrap();
    assert_eq!(
        json!([
            stage.value(),
            serialized["changed"],
            stage.timer().start_frame(),
            stage.timer().duration(),
            stage.rate(),
            serialized["increment"]
        ]),
        expected["stage"],
        "{context}: retained Stage"
    );
    let expected_nav = (!expected["navcell"].is_null()).then(|| {
        let (rx, ry) = pair(&expected["navcell"]);
        NavTargetRef::cell(rx, ry)
    });
    assert_eq!(
        actor.navigation.nav_com(),
        expected_nav,
        "{context}: NavCom receiver identity"
    );
    let aux = expected["aux"].as_u64().unwrap();
    assert_eq!(
        actor.navigation.nav_com_aux(),
        (aux != 0).then_some(NavTargetRef::Object { id: aux }),
        "{context}: retained auxiliary identity"
    );
    assert_eq!(
        actor.navigation.path_replay().cursor(),
        0,
        "{context}: no Process consumes this queue"
    );
    let path: Vec<_> = actor
        .navigation
        .path_replay()
        .directions()
        .iter()
        .map(|&word| if word == u8::MAX { -1 } else { i32::from(word) })
        .collect();
    assert_eq!(
        json!(path),
        expected["path"],
        "{context}: retained path head/suffix"
    );
    let reference = actor.navigation.path_replay().reference_cell().unwrap();
    assert_eq!(
        json!([reference.0, reference.1]),
        expected["reference"],
        "{context}: Foot reference cell"
    );
    let path = actor.navigation.path_runtime();
    assert_eq!(
        json!([
            path.movement_timer().start_frame(),
            path.movement_timer().duration()
        ]),
        expected["movement_timer"],
        "{context}: movement timer"
    );
    assert_eq!(
        json!([
            path.blocked_timer().start_frame(),
            path.blocked_timer().duration()
        ]),
        expected["blocked_timer"],
        "{context}: blocked timer"
    );
    assert_eq!(
        u64::from(path.retries_left()),
        expected["retries"].as_u64().unwrap(),
        "{context}: retained retries"
    );
    assert_runtime(sim, id, &native["locomotor"], context);
    for cell in native["cells"].as_array().unwrap() {
        let (x, y) = pair(&cell["coord"]);
        for (plane, layer) in [(0, MovementLayer::Ground), (1, MovementLayer::Bridge)] {
            let key = RawCellKey::Real(x, y);
            assert_eq!(
                u64::from(sim.substrate.raw_cell_occupation.bits_at(key, layer)),
                cell["raw"][plane].as_u64().unwrap(),
                "{context}: raw {x},{y} {layer:?}"
            );
            let native_owner = cell["owners"][plane].as_u64().unwrap();
            assert!(native_owner == 0 || native_owner == u64::from(u32::MAX));
            assert_eq!(
                sim.substrate.raw_cell_occupation.occupant_at(key, layer).1,
                (native_owner == 0).then_some(owner),
                "{context}: raw owner {x},{y} {layer:?}"
            );
        }
    }
}

fn execute(
    sim: &mut Simulation,
    id: u64,
    command: &Value,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    match command["kind"].as_str().unwrap() {
        "set_destination" => {
            assert_eq!(command["flag"], 1);
            let (rx, ry) = pair(&command["cell"]);

            let _ = sim
                .assign_infantry_destination(
                    id,
                    NavTargetRef::cell(rx, ry),
                    rules,
                    registry,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
        }
        "stop_moving" => sim.locomotor_stop_moving(id, rules).unwrap(),
        "queue_mission" => {
            sim.mission_queue_exact(
                id,
                MissionId::from_raw(signed(&command["mission"])),
                signed(&command["start"]),
                sim.session.binary_frame(),
                &LiveReadyInputProvider { rules },
            )
            .unwrap();
        }
        other => panic!("unsupported native command {other}"),
    }
}

fn command_fixture_rules() -> Option<RuleSet> {
    let mut rules = retail_battle_rules_for_map("XMP03T4.MAP")?.rules;
    rules.general.blockage_path_delay_ticks = 22;
    Some(rules)
}
