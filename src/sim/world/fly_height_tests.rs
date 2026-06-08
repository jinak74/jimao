use super::lifecycle_tests::{insert_entity, install_common_raw_terrain};
use super::{PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation};
use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::util::fixed_math::SimFixed;

fn fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    let input = &row["input"];
    let integer = |name: &str, default: i32| input[name].as_i64().map_or(default, |v| v as i32);
    let flag = |name: &str| input[name].as_bool().unwrap_or(false);
    let text = format!(
        "[General]\nFlightLevel=1500\n[AircraftTypes]\n0=TEST\n\
         [TEST]\nStrength=100\nSpeed={}\nLandable={}\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         FlightLevel={}\nIsDropship={}\nCarryall={}\n\
         [BuildingTypes]\n0=PLAIN\n1=REPAIR\n2=HELIPAD\n\
         [PLAIN]\nStrength=100\n[REPAIR]\nStrength=100\nUnitRepair=yes\n\
         [HELIPAD]\nStrength=100\nHelipad=yes\n",
        integer("speed", 10),
        if input["landable"].as_bool().unwrap_or(true) {
            "yes"
        } else {
            "no"
        },
        integer("flight_level", -1),
        if flag("dropship") { "yes" } else { "no" },
        if flag("carryall") { "yes" } else { "no" },
    );

    let rules = crate::test_fixture::once_per_process(("fly height rules", text.clone()), || {
        Some(RuleSet::from_ini(&IniFile::from_str(&text)).unwrap())
    })
    .unwrap()
    .with_fresh_serial();
    let mut sim = Simulation::with_seed(0);
    install_common_raw_terrain(
        &mut sim,
        22,
        22,
        integer("level", 0) as u8,
        flag("bridge").then_some((10, 10)),
    );
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(10, 10)
        .unwrap()
        .slope_type = integer("slope", 0) as u8;
    assert_eq!(sim.substrate.allocate_stable_id(), 1);
    let category = if input["kind"] == "unit" {
        EntityCategory::Unit
    } else {
        EntityCategory::Aircraft
    };
    insert_entity(&mut sim, 1, category);
    sim.substrate.entities.get_mut(1).unwrap().locomotor = Some(LocomotorState::from_object_type(
        rules.object("TEST").unwrap(),
        0,
    ));
    assert!(matches!(
        sim.try_reveal_entity(
            1,
            RevealRequest {
                position: RevealPosition::new(
                    10,
                    10,
                    integer("level", 0) as u8,
                    None,
                    SimFixed::from_num(128),
                    SimFixed::from_num(128)
                ),
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            }
        ),
        RevealOutcome::Revealed { .. }
    ));
    sim.remove_entity_occupancy(1);
    if flag("loaded") {
        assert_eq!(sim.substrate.allocate_stable_id(), 2);
        insert_entity(&mut sim, 2, EntityCategory::Infantry);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
        let mut cargo = PassengerCargo::new(1, 0.0);
        cargo.board_forced_chain(&[(2, 1.0)]);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::transport(cargo));
    }
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity
        .position
        .set_exact_z_leptons_for_test(Some(integer("z", 0)));
    entity.set_on_bridge(flag("on_bridge"));
    entity.health.set_for_test(integer("health", 100));
    let loco = entity.locomotor.as_mut().unwrap();
    if flag("landing") {
        loco.begin_fly_landing();
    }
    loco.set_fly_target_height(integer("target", 0));

    loco.fly_runtime_mut().unwrap().retain_destination(
        crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 },
        None,
        || 0,
    );
    sim.add_entity_occupancy(1);
    (sim, rules)
}

fn landing_base_fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};

    let mut row = row.clone();
    let input = row["input"].as_object_mut().unwrap();
    input.entry("z").or_insert(serde_json::json!(100));
    input.insert("target".into(), serde_json::json!(37));
    let (mut sim, rules) = fixture(&row);
    let input = &row["input"];
    let contacts = input["contacts"].as_array().cloned().unwrap_or_default();
    let mut slots = crate::sim::radio::contacts::Contacts::with_capacity(contacts.len());
    let mut holes = Vec::new();
    for contact in contacts {
        let id = sim.substrate.allocate_stable_id();
        slots.insert(id).unwrap();
        let Some(kind) = contact.as_str() else {
            holes.push(id);
            continue;
        };
        insert_entity(
            &mut sim,
            id,
            if kind == "unit" {
                EntityCategory::Unit
            } else {
                EntityCategory::Structure
            },
        );
        let type_ref = sim.interner.intern(match kind {
            "repair" => "REPAIR",
            "helipad" => "HELIPAD",
            _ => "PLAIN",
        });
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_type_ref_for_test(type_ref);
    }
    for id in holes {
        slots.remove(id);
    }
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    *entity.seldom.radio_contacts = slots;
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(input["current"].as_i64().unwrap_or(7) as i32),
        queued: MissionId::from_raw(input["queued"].as_i64().unwrap_or(-1) as i32),
        suspended: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });

    *entity
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap() = serde_json::from_value(serde_json::json!({
    "target_height": 37,
    "taking_off": input["taking_off"].as_bool().unwrap_or(false),
    "landing": input["landing"].as_bool().unwrap_or(false),
    "destination": [0, 0, 0],
    }))
    .unwrap();
    if input["missing_cell"].as_bool().unwrap_or(false) {
        let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(0, 0, vec![]);
        terrain.shared_cell_dummy().stamp_coord(-7, -8);
        *sim.resolved_terrain = Some(terrain);
    }
    (sim, rules)
}

fn assert_native_move_takeoff(sim: &mut Simulation, rules: &RuleSet, row: &serde_json::Value) {
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        crate::sim::aircraft::landing_base::landing_base(
            entity,
            &sim.substrate.entities,
            Some((rules, &sim.interner)),
        ),
        row["landing_base"].as_i64().unwrap() as i32,
        "{row}"
    );
    let before_rng = sim.scenario_rng.logical_state();
    let cells = sim
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let coordinate = crate::sim::movement::target_cell_coord(12, 10, cells.as_ref());
    assert!(Simulation::move_air_coordinate(
        &mut sim.interner,
        &sim.session,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.resolved_terrain,
        1,
        coordinate,
        None,
        rules
    ));
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        entity.locomotor.as_ref().unwrap().fly_target_height(),
        if row["begin_takeoff"].as_bool().unwrap() {
            1500
        } else {
            37
        },
        "{row}"
    );
    assert_eq!(sim.scenario_rng.logical_state(), before_rng);
    if row["input"]["missing_cell"].as_bool().unwrap_or(false) {
        let actual = sim
            .resolved_terrain
            .as_ref()
            .unwrap()
            .shared_cell_dummy()
            .snapshot()
            .coord;

        assert_eq!(
            [actual.0, actual.1],
            [12, 10],
            "final mode-query stamp: {row}"
        );
    }
}

fn destination_fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    use crate::sim::ammo::TechnoAmmo;
    use crate::sim::combat::TargetKind;
    let input = &row["input"];
    let height_row = serde_json::json!({"input": {
        "z": input["z"].as_i64().unwrap_or(500),
        "target": 37,
        "flight_level": input["flight_level"].as_i64().unwrap_or(-1),
        "landable": input["landable"].as_bool().unwrap_or(true),
    }});
    let (mut sim, rules) = fixture(&height_row);
    sim.remove_entity_occupancy(1);
    install_common_raw_terrain(&mut sim, 128, 128, 0, None);
    let target_cell = sim
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(64, 64)
        .unwrap();
    target_cell.level = input["level"].as_u64().unwrap_or(0) as u8;
    target_cell.slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.position.set_rx_for_test(40);
    entity.position.set_ry_for_test(64);
    entity.install_ammo_for_test(Some(TechnoAmmo::new(
        input["ammo"].as_i64().unwrap_or(2) as i32
    )));
    entity.attack_target.set_for_test(
        input["target"]
            .as_bool()
            .unwrap_or(false)
            .then(|| TargetKind::Entity(2)),
    );
    entity
        .mission_leaf
        .set_aircraft_action_latch(input["ready"].as_bool().unwrap_or(false));
    let loco = entity.locomotor.as_mut().unwrap();
    loco.set_powered_for_test(input["powered"].as_bool().unwrap_or(true));
    *loco.fly_runtime_mut().unwrap() = serde_json::from_value(serde_json::json!({
        "target_height": 37,
        "taking_off": input["taking_off"].as_bool().unwrap_or(false),
        "landing": input["landing"].as_bool().unwrap_or(false),
        "destination": input.get("previous").cloned().unwrap_or(serde_json::json!([0,0,0])),
        "cruise_mode": input["mode"].as_bool().unwrap_or(false),
        "moving": input["moving"].as_bool().unwrap_or(false),
    }))
    .unwrap();
    sim.add_entity_occupancy(1);
    (sim, rules)
}

fn issue_coordinate(sim: &mut Simulation, rules: &RuleSet, xyz: [i32; 3]) -> bool {
    Simulation::move_air_coordinate(
        &mut sim.interner,
        &sim.session,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.resolved_terrain,
        1,
        crate::sim::components::DriveCoord {
            x: xyz[0],
            y: xyz[1],
            z: xyz[2],
        },
        Some(crate::sim::movement::DestinationTiming::from_rules(
            sim.session.binary_frame(),
            rules,
        )),
        rules,
    )
}

fn takeoff_fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    let input = &row["input"];
    let mut height_row = row.clone();
    height_row["input"]["target"] = input
        .get("target")
        .cloned()
        .unwrap_or(serde_json::json!(1500));
    let (mut sim, rules) = fixture(&height_row);
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    let rot = input["rot"].as_i64().unwrap_or(5) as i32;
    let facing = |initial, destination| {
        let mut facing = crate::sim::movement::FacingClass::new(initial, rot);
        facing.snap(initial, 90);
        facing.set(destination, 90);
        facing
    };
    entity.body_facing = facing(0x4000, 0xC000);
    entity.barrel_facing = Some(facing(0x6000, 0x2000));
    let loco = entity.locomotor.as_mut().unwrap();
    *loco.fly_runtime_mut().unwrap() = serde_json::from_value(serde_json::json!({
        "target_height": input["target"].as_i64().unwrap_or(1500),
        "taking_off": input["taking_off"].as_bool().unwrap_or(true),
        "landing": input["landing"].as_bool().unwrap_or(false),
        "destination": input.get("destination").cloned().unwrap_or(serde_json::json!([3456,2688,0])),
        "cruise_mode": input["mode"].as_bool().unwrap_or(false),
        "moving": input["moving"].as_bool().unwrap_or(false),
    })).unwrap();
    loco.fly_runtime_mut()
        .unwrap()
        .set_target_speed_for_test(SimFixed::lit("0.25"));
    sim.session.set_binary_frame_for_test(100);
    (sim, rules)
}

fn assert_native_takeoff_result(sim: &Simulation, row: &serde_json::Value) {
    let entity = sim.substrate.entities.get(1).unwrap();
    let loco = entity.locomotor.as_ref().unwrap();
    let (_, taking_off, landing) = loco.fly_runtime().unwrap().height_hash_fields();
    assert_eq!(
        serde_json::json!([u8::from(taking_off), u8::from(landing)]),
        row["phase"],
        "{row}"
    );
    assert_eq!(
        loco.fly_runtime().unwrap().target_speed(),
        crate::util::native_x87::NativeF64Bits::from_bits(row["speed"].as_f64().unwrap().to_bits()),
        "{row}"
    );
    let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    assert_eq!(
        serde_json::json!([coord.x, coord.y, coord.z]),
        row["coordinates"],
        "{row}"
    );
    assert_eq!(
        entity.on_bridge(),
        row["on_bridge"].as_bool().unwrap(),
        "{row}"
    );
    for (facing, expected) in [entity.body_facing, entity.barrel_facing.unwrap()]
        .into_iter()
        .zip(row["facings"].as_array().unwrap())
    {
        let fields = serde_json::to_value(facing).unwrap();
        assert_eq!(fields["current"], expected["destination"], "{row}");
        assert_eq!(fields["prev"], expected["previous"], "{row}");
        assert_eq!(fields["start_frame"], expected["start"], "{row}");
        assert_eq!(fields["duration_frames"], expected["duration"], "{row}");
        assert_eq!(
            serde_json::json!(facing.rot_per_frame()),
            expected["rate"],
            "{row}"
        );
        assert_eq!(
            serde_json::json!(facing.current(100)),
            expected["current"],
            "{row}"
        );
    }
}

#[test]
fn fly_nonlandable_production_tick_replaces_landing_target_and_restores() {

    let row = serde_json::json!({"input": {
        "z":900, "target":0, "taking_off":false, "landing":true,
        "landable":false, "flight_level":40000, "moving":true,
    }});
    let (mut sim, rules) = takeoff_fixture(&row);
    Simulation::submit_entity_display(
        &sim.interner,
        &mut sim.substrate,
        &sim.resolved_terrain,
        1,
        &rules,
        None,
    );
    sim.tick_air_movement_with_cell_lists_one(
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        entity.position.exact_z_leptons(),
        Some(855),
        "movement precedes phase override"
    );
    let state = entity.locomotor.as_ref().unwrap().fly_runtime().unwrap();
    assert!(state.cruise_mode());
    assert!(!state.has_phase_callback());
    assert_eq!(state.target_height(), 40000);
    let bytes = GameSnapshot::save(&sim, 0, 0, "Non-Landable Fly continuation", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    *restored.resolved_terrain = (*sim.resolved_terrain).clone();
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.state_hash(), sim.state_hash());
    for frame in 101..105 {
        for instance in [&mut sim, &mut restored] {
            instance.session.set_binary_frame_for_test(frame);
            instance
                .tick_air_movement_with_cell_lists_one(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            assert_eq!(
                instance
                    .substrate
                    .entities
                    .get(1)
                    .unwrap()
                    .position
                    .exact_z_leptons(),
                Some(855 + (frame as i32 - 100) * 20)
            );
        }
        assert_eq!(restored.state_hash(), sim.state_hash(), "frame{frame}");
    }
}

#[test]
fn fly_phase_outer_health_power_and_life_gates_precede_nonlandable_override() {
    for gate in ["health", "power", "life"] {
        let row = serde_json::json!({"input": {
            "z":900, "target":123, "landing":true, "landable":false,
        }});
        let (mut sim, rules) = takeoff_fixture(&row);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        match gate {
            "health" => entity.health.set_for_test(0),
            "power" => entity
                .locomotor
                .as_mut()
                .unwrap()
                .set_powered_for_test(false),
            "life" => entity.lifecycle.set_object_alive_for_test(false),
            _ => unreachable!(),
        }
        let before = sim.state_hash();
        assert!(!sim.complete_fly_phase(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert_eq!(sim.state_hash(), before, "{gate}");
    }
}

#[test]
fn fly_production_tick_uses_primary_current_and_continues_after_restore() {

    let row = serde_json::json!({"input":{"z":900, "destination":[0, 0, 0]}});
    let (mut sim, rules) = takeoff_fixture(&row);

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .set_fly_target_height(900);
    let primary = sim.substrate.entities.get(1).unwrap().body_facing;
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let bytes = GameSnapshot::save(&sim, 0, 0, "Fly takeoff continuation", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    *restored.resolved_terrain = (*sim.resolved_terrain).clone();
    restored.restore_after_snapshot_load().unwrap();
    for frame in 100..104 {
        for instance in [&mut sim, &mut restored] {
            instance.session.set_binary_frame_for_test(frame);
            instance
                .tick_air_movement_with_cell_lists_one(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            let entity = instance.substrate.entities.get(1).unwrap();
            assert_eq!(
                entity.body_facing, primary,
                "callback copies Primary destination to Secondary"
            );
            assert_eq!(
                entity.barrel_facing.unwrap().destination(),
                primary.destination()
            );
            assert!(
                !entity
                    .locomotor
                    .as_ref()
                    .unwrap()
                    .fly_runtime()
                    .unwrap()
                    .has_phase_callback()
            );
        }
        assert_eq!(restored.state_hash(), sim.state_hash(), "frame{frame}");
    }
}
