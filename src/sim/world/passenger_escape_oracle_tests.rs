use super::refinery_dock_oracle_tests::{cell, world_with};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::crew_survival::DyingTransport;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::RawCellKey;
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::rng::SimRng;
use crate::sim::world::lifecycle::register_open_topped_passenger;
use crate::sim::world::{
    PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation, UninitContext,
};
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

const RULES: &str = "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=APC\n\
    [E1]\nStrength=125\nSpeed=4\nMovementZone=Infantry\n\
    Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
    [APC]\nStrength=200\nSpeed=6\nPassengers=5\n\
    Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n";

const SPOT_OFFSETS: [(i32, i32); 5] = [(128, 128), (64, 64), (192, 64), (64, 192), (192, 192)];
const MISSION_HUNT: i64 = 15;

struct Scene {
    sim: Simulation,
    rules: RuleSet,
    transport: u64,
    passengers: Vec<u64>,
    attacker: u64,
}

fn rules_ini(input: &Value) -> IniFile {
    let mut text = String::from(RULES);
    for (flag, key) in [
        ("crashable", "Crashable"),
        ("open_topped", "OpenTopped"),
        ("gunner", "Gunner"),
    ] {
        if input[flag] == true {
            text = text.replacen("[APC]\n", &format!("[APC]\n{key}=yes\n"), 1);
        }
    }
    for land in crate::rules::terrain_rules::LandType::ALL.iter().take(9) {
        text.push_str(&format!(
            "[{}]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=100%\nAmphibious=100%\n\
             FloatBeach=100%\nHover=100%\nBuildable=yes\n",
            land.section_name()
        ));
    }
    IniFile::from_str(&text)
}

fn edit_cells(input: &Value, terrain: &mut ResolvedTerrainGrid) {
    let (x, y) = input.get("cell").map_or((15, 15), cell);
    let bridge: Vec<(u16, u16)> = if input["bridge"] == true {
        vec![(x - 1, y), (x, y), (x + 1, y)]
    } else {
        Vec::new()
    };
    for &(bx, by) in &bridge {
        let c = terrain.cell_mut_for_test(bx, by).unwrap();
        c.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        c.has_bridge_deck = true;
        c.bridge_walkable = true;
        c.bridge_deck_level = c.level + 4;
    }
    if input["water"] == true {
        let water: Vec<(u16, u16)> = if bridge.is_empty() {
            vec![(x, y)]
        } else {
            bridge.clone()
        };
        let none = SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            track: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            wheel: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            float: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            float_beach: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            hover: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        };
        for (wx, wy) in water {
            let c = terrain.cell_mut_for_test(wx, wy).unwrap();
            c.land_type = 2;
            c.base_land_type = 2;
            c.speed_costs = none;
            c.base_speed_costs = none;
        }
    }
    if let Some(slope) = input["slope"].as_u64() {

        crate::map::resolved_terrain::install_clear_test_catalog(terrain, slope as u8);
        let c = terrain.cell_mut_for_test(x, y).unwrap();
        c.final_tile_index = 1;
        c.final_sub_tile = 0;
        c.slope_type = slope as u8;
        c.has_ramp = true;
    }
}

fn scene(input: &Value) -> Scene {
    let ini = rules_ini(input);
    let rules = RuleSet::from_ini(&ini).expect("passenger escape rules");
    let mut sim = world_with(&rules, &ini, |terrain| edit_cells(input, terrain));
    let human = input["human"] == true;
    let americans = sim.interner.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(americans, 0, None, human, 0, 10);
    house.set_player_control_for_test(human);
    sim.houses.register(house);
    let foreign = sim.interner.intern("Foreign");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            foreign, 1, None, false, 0, 10,
        ));
    if input["foreign_allied"] == true {
        for (a, b) in [("AMERICANS", "FOREIGN"), ("FOREIGN", "AMERICANS")] {
            sim.house_alliances_mut_for_test()
                .entry(a.to_string())
                .or_default()
                .insert(b.to_string());
        }
    }
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));

    if human {
        sim.session.set_current_house_for_test(Some(americans));
    }
    sim.session
        .set_binary_frame_for_test(input["frame"].as_u64().unwrap_or(200) as u32);
    let frame = sim.session.binary_frame();

    let (x, y) = input.get("cell").map_or((15, 15), cell);
    let on_bridge = input["on_bridge"] == true;
    let transport = sim
        .construct_object_limbo_at_height(
            "APC",
            "Americans",
            x,
            y,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("transport");
    let sub = input.get("sub").map_or((128, 128), |sub| {
        (
            sub[0].as_i64().unwrap() as i32,
            sub[1].as_i64().unwrap() as i32,
        )
    });
    let world_xy = [i32::from(x) * 256 + sub.0, i32::from(y) * 256 + sub.1];
    let floor = crate::sim::movement::ground_pose::ground_surface_z_at(
        world_xy,
        false,
        sim.resolved_terrain.as_ref(),
        None,
    )
    .unwrap();
    let height = input["height"].as_i64().unwrap_or(0) as i32;
    let facing = input["facing"].as_u64().unwrap_or(0xC000) as u16;
    {
        let unit = sim.substrate.entities.get_mut(transport).unwrap();
        if input["dropped"] == true {
            unit.begin_bomb_fall();
        }

        unit.position.put_location(DriveCoord {
            x: world_xy[0],
            y: world_xy[1],
            z: floor + if on_bridge { 416 } else { 0 } + height,
        });
        unit.position.set_z_for_test(if on_bridge { 4 } else { 0 });
        unit.set_on_bridge(on_bridge);

        let mut body = crate::sim::movement::FacingClass::new(facing, 0);
        body.snap(facing, frame);
        unit.body_facing = body;
        if input["gunner"] == true {
            unit.set_gunner_selection_for_test(0, -1);
        }
        if unit.passenger_role().cargo().is_none() {
            unit.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(5, 0.0)));
        }
    }
    let attacker = sim
        .spawn_object("APC", "Foreign", 28, 28, 0, &rules)
        .expect("attacker");

    let specs = input["passengers"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![Value::Object(Default::default())]);
    let mut passengers = Vec::new();
    for (index, spec) in specs.iter().enumerate() {
        let owner = if spec["foreign"] == true {
            "Foreign"
        } else {
            "Americans"
        };
        let id = sim
            .spawn_object("E1", owner, 18 + index as u16, 12, 0, &rules)
            .expect("passenger");
        passengers.push(id);
    }
    for &id in passengers.iter().rev() {
        assert_eq!(
            sim.techno_limbo_with_rules(id, &rules),
            crate::sim::world::ConcealOutcome::Concealed
        );
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::boarded_for_test(
                transport,
                input["open_topped"] == true,
            ));
        sim.substrate
            .entities
            .get_mut(transport)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .board_forced_chain(&[(id, 1.0)]);
        if input["open_topped"] == true {
            assert!(register_open_topped_passenger(
                &mut sim.substrate,
                &mut sim.terrain_objects,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &mut sim.waves,
                sim.smudge_grid.as_ref(),
                id
            ));

            let stored = crate::sim::mission::concrete_effects::assign_target_stored(
                &sim.substrate.entities,
                sim.terrain_objects.objects(),
                id,
                Some(TargetKind::Entity(attacker)),
                None,
            );
            crate::sim::mission::concrete_effects::represented_assign_target_admitted(
                sim.substrate.entities.get_mut(id).unwrap(),
                Some(TargetKind::Entity(attacker)),
                stored,
                rules.ares_form(),
                rules.npatch_fixes(),
            );
        }
    }

    for spec in input["occupants"].as_array().into_iter().flatten() {
        let owner = if spec["foreign"] == true {
            "Foreign"
        } else {
            "Americans"
        };
        let spot = spec["spot"].as_u64().unwrap() as u8;
        let id = sim
            .construct_object_limbo_at_height(
                "E1",
                owner,
                x,
                y,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("occupant");
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_sub_cell(Some(spot));
        let (dx, dy) = SPOT_OFFSETS[usize::from(spot)];
        let outcome = sim.try_reveal_entity_with_context(
            id,
            RevealRequest {
                position: RevealPosition::new(
                    x,
                    y,
                    0,
                    None,
                    SimFixed::from_num(dx),
                    SimFixed::from_num(dy),
                ),
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            },
            UninitContext::new(&rules),
        );
        assert!(matches!(outcome, RevealOutcome::Revealed { .. }));
    }
    if input["team"] == true {
        let script = sim.interner.intern("ESCAPE");
        sim.team_script_vm
            .create_team(americans, script, vec![transport], 0);
    }

    *sim.scenario_rng = SimRng::new(31);
    sim.substrate.pending_delete.clear_for_test();
    Scene {
        sim,
        rules,
        transport,
        passengers,
        attacker,
    }
}

fn house_index(sim: &Simulation, owner: Option<crate::sim::intern::InternedId>) -> i64 {
    match owner.map(|owner| sim.interner.resolve(owner).to_string()) {
        None => -1,
        Some(name) if name == "Americans" => 0,
        Some(name) if name == "Foreign" => 1,
        Some(other) => panic!("occupation owner {other}"),
    }
}

const RAMP_EXACT: &[&str] = &[
    "ramp_off_centre",
    "ramp_2_off_centre",
    "corner_ramp_off_centre",
];

fn compare(row: &Value) {
    let input = &row["input"];
    let name = input["name"].as_str().unwrap();
    let native = &row["state"];
    let events = row["events"].as_array().unwrap();
    let Scene {
        mut sim,
        rules,
        transport,
        passengers,
        attacker,
    } = scene(input);
    let dying = DyingTransport {
        attacker: (input["attacker"] != false).then_some(attacker),
        ignore_defenses: input["ignore_defenses"] == true,
        selected_by_player: input["selected"] == true,
    };

    crate::sim::movement::answered_process::install();
    sim.release_dying_unit_passengers(
        &rules,
        None,
        transport,
        dying,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let processed = crate::sim::movement::answered_process::finish();
    let expected_processed: Vec<u64> = events
        .iter()
        .filter(|event| event[0] == "process")
        .map(|event| passengers[event[1].as_u64().unwrap() as usize])
        .collect();
    assert_eq!(
        processed, expected_processed,
        "row {name}: Walk Process calls"
    );

    let context = format!("row {name}");
    let cargo = sim
        .substrate
        .entities
        .get(transport)
        .unwrap()
        .passenger_role()
        .cargo()
        .unwrap()
        .passengers()
        .to_vec();
    let head = cargo.first().map_or(Value::Null, |id| {
        passengers.iter().position(|p| p == id).into()
    });
    assert_eq!(
        serde_json::json!([cargo.len(), head]),
        native["cargo"],
        "{context}: cargo"
    );
    let rng = sim.scenario_rng.logical_state();
    assert_eq!(
        serde_json::json!([rng.index_a, rng.index_b]),
        native["random_indices"],
        "{context}: RNG cursors"
    );
    let (x, y) = input.get("cell").map_or((15, 15), cell);
    let key = RawCellKey::Real(x, y);
    let raw = &sim.substrate.raw_cell_occupation;
    let occupation = serde_json::json!({
        "ground": raw.bits_at(key, MovementLayer::Ground),
        "deck": raw.bits_at(key, MovementLayer::Bridge),
        "owners": [
            house_index(&sim, raw.occupant_at(key, MovementLayer::Ground).1),
            house_index(&sim, raw.occupant_at(key, MovementLayer::Bridge).1),
        ],
    });
    assert_eq!(occupation, native["occupation"], "{context}: occupation");

    for (index, &id) in passengers.iter().enumerate() {
        let context = format!("{context}: passenger {index}");
        let expected = &native["passengers"][index];
        let of = |kind: &str| {
            events
                .iter()
                .find(|event| event[0] == kind && event[1] == index)
        };
        let killed = of("uninit").is_some();
        assert_eq!(
            sim.substrate.pending_delete.contains_object(&id),
            killed,
            "{context}: UnInit"
        );
        if killed {

            let record = of("record_kill").expect("a killed passenger records its kill");
            let credited = (record[2] == "attacker").then(|| sim.interner.intern("Foreign"));
            assert_eq!(
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .seldom
                    .kill_record
                    .killer(),
                credited,
                "{context}: kill credit"
            );
            continue;
        }
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            u64::from(entity.lifecycle.in_limbo()),
            expected["limbo"].as_u64().unwrap(),
            "{context}: limbo"
        );

        let aboard = entity.passenger_role().inside_transport_id() == Some(transport);
        assert_eq!(
            entity.passenger_role().transporter() == Some(transport),
            expected["transporter"] == "transport",
            "{context}: transporter"
        );
        assert_eq!(
            aboard,
            expected["transporter"] == "transport",
            "{context}: aboard"
        );
        if aboard {
            continue;
        }
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let mut want: Vec<i64> = expected["coord"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        if RAMP_EXACT.contains(&name) {
            want[2] = i64::from(
                crate::sim::movement::ground_pose::ground_surface_z_at(
                    [want[0] as i32, want[1] as i32],
                    false,
                    sim.resolved_terrain.as_ref(),
                    None,
                )
                .unwrap(),
            );
        }
        assert_eq!(
            vec![i64::from(coord.x), i64::from(coord.y), i64::from(coord.z)],
            want,
            "{context}: coordinate"
        );
        assert_eq!(
            u64::from(entity.on_bridge()),
            expected["on_bridge"].as_u64().unwrap(),
            "{context}: OnBridge"
        );
        let unlimbo = of("unlimbo").expect("an escapee Unlimboes");
        assert_eq!(
            u64::from(entity.body_facing.destination() >> 8),
            unlimbo[3].as_u64().unwrap(),
            "{context}: Unlimbo facing"
        );
        let queued = entity.mission.queued().raw() as i64;
        let queued = if queued == MISSION_HUNT { queued } else { -1 };
        assert_eq!(
            queued,
            expected["queued"].as_i64().unwrap(),
            "{context}: queued mission"
        );
        let nav = match entity.navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
            None => Value::Null,
            Some(other) => panic!("{context}: NavCom {other:?}"),
        };
        assert_eq!(nav, expected["nav"], "{context}: NavCom");
        assert_eq!(
            entity.seldom.selection.is_selected(),
            of("select").is_some(),
            "{context}: selected"
        );
        if input["open_topped"] == true {
            assert_eq!(
                entity.attack_target.target().is_none(),
                of("assign_target").is_some(),
                "{context}: target"
            );
        }
    }
    if input["gunner"] == true {
        assert_eq!(
            sim.substrate
                .entities
                .get(transport)
                .unwrap()
                .current_weapon_number(),
            0,
            "{context}: the emptying pop hands the gunner's weapon back"
        );
    }
}
