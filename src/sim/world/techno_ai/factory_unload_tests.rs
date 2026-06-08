use super::{ObjectAiCtx, RuleSet, Simulation, mission_unload};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::foundation::FOUNDATION_TABLE;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::retail_ini_fixture::retail_rules_and_art;
use crate::rules::terrain_rules::TerrainRules;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::components::{DriveCoord, NavTargetRef, TrackProgress};
use crate::sim::door::{DoorClass, DoorPhase};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::DriveLocomotionRuntime;
use crate::sim::movement::path_batch::batch_path_searches;
use crate::sim::movement::path_batch::path_batch_stats;
use crate::sim::movement::{PerCellReason, factory_exit_track_coordinate, ground_pose};
use crate::sim::radio::{self, RadioMessage, RadioPayload};
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::world_orders::entry_click_action;
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native signed scalar")).unwrap()
}

fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    }
}

fn xyz(value: DriveCoord) -> Value {
    json!([value.x, value.y, value.z])
}

fn bytes(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0);
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn dword(raw: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(raw[offset..offset + 4].try_into().unwrap())
}

fn bits(hex: &Value) -> u64 {
    u64::from_le_bytes(bytes(hex.as_str().unwrap()).try_into().unwrap())
}

fn f64_hex(value: f64) -> String {
    value
        .to_bits()
        .to_le_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn import_rng(sim: &mut Simulation, native: &Value) {
    *sim.main_rng =
        SimRng::from_native_state_hex_for_test(native["main"]["before_hex"].as_str().unwrap());
    *sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(native["scenario"]["before_hex"].as_str().unwrap());
    *sim.mapgen_rng =
        SimRng::from_native_state_hex_for_test(native["mapgen"]["before_hex"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, native: &Value, boundary: &str, name: &str) {
    for (stream, rng) in [
        ("main", sim.main_rng.native_state_hex()),
        ("scenario", sim.scenario_rng.native_state_hex()),
        ("mapgen", sim.mapgen_rng.native_state_hex()),
    ] {
        assert!(
            rng == native[stream][boundary].as_str().unwrap(),
            "{name}: complete {stream} {boundary} native RNG"
        );
    }
}

fn parsed_rules(ini: &IniFile, art: &IniFile, patch: Option<&str>) -> RuleSet {
    let mut layers = RulesLayerStack::new(ini.clone());
    if let Some(patch) = patch {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(patch));
    }
    let mut rules =
        RuleSet::from_processed_rules(&layers.process_with_fixed_art(art).unwrap()).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(art));
    rules
}

fn assert_door(phase: DoorPhase, fields: (i32, i32, i32), hex: &Value, name: &str) {
    let raw = bytes(hex.as_str().unwrap());
    assert_eq!(raw.len(), 0x1c);
    assert_eq!(
        fields,
        (dword(&raw, 8), dword(&raw, 16), dword(&raw, 20)),
        "{name}: shared Door anchor/duration/total"
    );
    let flags = match phase {
        DoorPhase::ClosedStable => (0, 0),
        DoorPhase::Opening => (1, 1),
        DoorPhase::OpenStable => (0, 1),
        DoorPhase::Closing => (1, 0),
    };
    assert_eq!(flags, (raw[24], raw[25]), "{name}: Door active/direction");

}

struct Fixture {
    sim: Simulation,
    product: u64,
    producer: u64,
}

fn fixture(rules: &RuleSet, ini: &IniFile) -> Fixture {
    let mut sim = Simulation::with_seed(0);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    let terrain_rules = TerrainRules::from_ini(ini);
    let road = terrain_rules.semantics_for_land_type(1).unwrap();
    let cells = (0..128)
        .flat_map(|ry| {
            (0..128).map(move |rx| {
                let mut cell =
                    crate::sim::world::lifecycle_tests::common_raw_terrain_cell(rx, ry, 4, false);
                cell.land_type = 1;
                cell.speed_costs = road.speed_costs;
                cell.base_speed_costs = road.speed_costs;
                cell
            })
        })
        .collect();
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        ResolvedTerrainGrid::from_cells(128, 128, cells),
    );
    *sim.playfield_bounds = Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -128,
        off_100: -128,
        off_104: 256,
        off_108: 256,
    });
    sim.session.set_map_width_for_test(128);
    sim.session.set_map_height_for_test(128);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 50_000, 10));
    let product = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            0,
            0,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let producer = sim
        .construct_object_limbo_at_height(
            "GAWEAP",
            "Americans",
            0,
            0,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    Fixture {
        sim,
        product,
        producer,
    }
}

fn actor_input(actor: &mut GameEntity, native: &Value) {
    actor.position.put_location(coord(&native["position"]));
    actor
        .position
        .set_z_for_test((int(&native["position"][2]) / 104) as u8);
    actor
        .lifecycle
        .set_object_alive_for_test(native["alive"] == 1);
    actor.lifecycle.set_in_limbo_for_test(native["limbo"] == 1);
    actor
        .lifecycle
        .set_cell_marked_for_test(native["marked"] == 1);
    actor
        .seldom
        .in_logic_vector
        .set_for_test(native["logic_registered"] == 1);
    actor.set_in_playfield(native["in_playfield"] == 1);
    actor.set_on_bridge(native["on_bridge"] == 1);
    actor.health.set_for_test(int(&native["health"]));
    actor.body_facing.snap(
        native["primary_facing"][0].as_u64().unwrap() as u16,
        int(&native["frame"]) as u32,
    );
    if let Some(barrel) = actor.barrel_facing.as_mut() {
        barrel.snap(
            native["turret_facing"][0].as_u64().unwrap() as u16,
            int(&native["frame"]) as u32,
        );
    }
    assert_eq!(native["target"], "0x0");
    actor.attack_target.set_for_test(None);
    actor.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(int(&native["mission"])),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(int(&native["queued"])),
        movement_bypass_latch: 0,
        handler_state: native["status"].as_u64().unwrap() as u32,
        mission_start_frame: 0,
        ai_counter: native["mission_visit_count"].as_u64().unwrap() as u32,
        dispatch_timer: MissionDispatchTimer::from_raw(
            int(&native["dispatch"][0]),
            int(&native["dispatch"][1]),
        ),
    });
}

fn native_nav(native: &Value) -> Option<NavTargetRef> {
    match native["navcom"].as_str().unwrap() {
        "0x0" => None,

        "0x40006e00" => Some(NavTargetRef::cell(89, 51)),
        other => panic!("unmeasured continuation NavCom {other}"),
    }
}

fn fixture_input(fixture: &mut Fixture, rules: &RuleSet, native: &Value) {
    let Fixture {
        sim,
        product,
        producer,
    } = fixture;
    sim.session
        .set_binary_frame_for_test(native["product"]["frame"].as_u64().unwrap() as u32);
    actor_input(
        sim.substrate.entities.get_mut(*product).unwrap(),
        &native["product"],
    );
    actor_input(
        sim.substrate.entities.get_mut(*producer).unwrap(),
        &native["producer"],
    );
    let drive = &native["drive"];
    let runtime = DriveLocomotionRuntime::default()
        .with_destination_for_test(
            (drive["destination"] != json!([0, 0, 0])).then(|| coord(&drive["destination"])),
        )
        .with_head_to_for_test((drive["head"] != json!([0, 0, 0])).then(|| coord(&drive["head"])))
        .with_track_for_test(TrackProgress::for_test(
            int(&drive["selector"]),
            int(&drive["cursor"]),
            drive["reversed"] == 1,
            int(&drive["residual"]),
        ))
        .with_track_valid_for_test(drive["valid"] == 1)
        .with_target_speed_fraction_for_test(SimFixed::from_num(f64::from_bits(bits(
            &drive["target_fraction_bits"],
        ))));
    let unit = sim.substrate.entities.get_mut(*product).unwrap();
    assert!(
        unit.locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(runtime))
    );
    unit.foot_speed
        .set_speed_fraction_native_bits(bits(&drive["applied_fraction_bits"]));
    unit.navigation.set_nav_com_for_test(native_nav(native));
    assert_eq!(native["producer_archive"], "0x0");
    *sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);

    let linked = native["radio_pair"]["unit"]["contacts"][0] != "0x0";
    assert_eq!(
        linked,
        native["radio_pair"]["producer"]["contacts"][0] != "0x0"
    );
    if linked
        && sim
            .substrate
            .entities
            .get(*product)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0)
            .is_none()
    {
        for message in [RadioMessage::Hello, RadioMessage::Tether] {
            assert_eq!(
                radio::transmit(
                    sim,
                    *producer,
                    *product,
                    message,
                    RadioPayload::default(),
                    rules,
                    &mut crate::sim::world::FrameEffects::default()
                )
                .code(),
                1
            );
        }
    } else if !linked
        && sim
            .substrate
            .entities
            .get(*product)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0)
            .is_some()
    {

        assert_eq!(
            radio::transmit_to_contact(
                sim,
                *product,
                RadioMessage::RequestClearance,
                rules,
                &mut crate::sim::world::FrameEffects::default()
            )
            .code(),
            23
        );
    }
    let _ = radio::take_transmit_log();
}

fn assert_actor(actor: &GameEntity, native: &Value, name: &str) {
    assert_eq!(
        xyz(ground_pose::position_world_coord(&actor.position)),
        native["position"],
        "{name}: Location"
    );
    for (key, actual) in [
        ("alive", actor.lifecycle.object_alive()),
        ("limbo", actor.lifecycle.in_limbo()),
        ("marked", actor.lifecycle.cell_marked()),
        ("logic_registered", actor.seldom.in_logic_vector.is_member()),
        ("in_playfield", actor.in_playfield()),
        ("on_bridge", actor.on_bridge()),
    ] {
        assert_eq!(json!(u8::from(actual)), native[key], "{name}: {key}");
    }
    for (key, actual) in [
        ("mission", actor.mission.current().raw()),
        ("queued", actor.mission.queued().raw()),
        ("health", actor.health.current()),
    ] {
        assert_eq!(json!(actual), native[key], "{name}: {key}");
    }
    assert_eq!(
        json!(actor.mission.handler_state()),
        native["status"],
        "{name}: handler state"
    );
    let dispatch = actor.mission.dispatch_timer();
    assert_eq!(
        json!([dispatch.start_frame(), dispatch.delay()]),
        native["dispatch"],
        "{name}: dispatch timer"
    );
    assert_eq!(
        json!(actor.techno_ctor_random_word()),
        native["random_phase_raw_u16"],
        "{name}: retained original constructor phase"
    );
    assert_eq!(
        json!([
            actor.body_facing.destination(),
            actor.body_facing.start_word()
        ]),
        native["primary_facing"],
        "{name}: body facing"
    );
    let turret = actor
        .barrel_facing
        .as_ref()
        .map_or(json!([0, 0]), |facing| {
            json!([facing.destination(), facing.start_word()])
        });
    assert_eq!(turret, native["turret_facing"], "{name}: turret facing");
}

fn assert_snapshot(fixture: &Fixture, native: &Value, name: &str) {
    let sim = &fixture.sim;
    let product = sim.substrate.entities.get(fixture.product).unwrap();
    let producer = sim.substrate.entities.get(fixture.producer).unwrap();
    assert_actor(product, &native["product"], name);
    assert_actor(producer, &native["producer"], name);
    assert_door(
        producer.door_phase(),
        producer.door_timer_fields(),
        &native["door"],
        name,
    );
    for (role, actor, other) in [
        ("unit", product, fixture.producer),
        ("producer", producer, fixture.product),
    ] {
        let expected = &native["radio_pair"][role];
        assert_eq!(
            json!(actor.seldom.radio_contacts.capacity()),
            expected["contact_capacity"]
        );
        let contact = (expected["contacts"][0] != "0x0").then_some(other);
        assert_eq!(
            actor.seldom.radio_contacts.slot(0),
            contact,
            "{name}: {role} Contact0"
        );
        assert_eq!(
            actor.seldom.tether.partner(),
            (expected["tether"] == 1).then_some(other),
            "{name}: {role} tether"
        );
    }
    assert_eq!(
        product.navigation.nav_com(),
        native_nav(native),
        "{name}: Unit NavCom"
    );
    let actual = product
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .unwrap();
    let drive = &native["drive"];
    for (key, value) in [
        ("selector", actual.track().turn_index()),
        ("cursor", actual.track().cursor()),
        ("residual", actual.track().residual()),
    ] {
        assert_eq!(json!(value), drive[key], "{name}: Drive {key}");
    }
    assert_eq!(
        json!(u8::from(actual.track().reversed())),
        drive["reversed"]
    );
    assert_eq!(json!(u8::from(actual.track_valid())), drive["valid"]);
    let zero = DriveCoord { x: 0, y: 0, z: 0 };
    assert_eq!(
        xyz(actual.head_to().unwrap_or(zero)),
        drive["head"],
        "{name}: Drive head"
    );
    assert_eq!(
        xyz(actual.destination().unwrap_or(zero)),
        drive["destination"],
        "{name}: Drive destination"
    );
    assert_eq!(
        f64_hex(actual.target_speed_fraction().to_num::<f64>()),
        drive["target_fraction_bits"].as_str().unwrap(),
        "{name}: Drive target fraction"
    );
    assert_eq!(
        f64_hex(product.foot_speed.applied_fraction().to_num::<f64>()),
        drive["applied_fraction_bits"].as_str().unwrap(),
        "{name}: Foot applied fraction"
    );
}

#[test]
fn a_busy_factory_exit_pushes_its_neighbours_away_from_the_head() {
    use crate::sim::mission::MissionType;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=200\nSpeed=6\nSpeedType=Track\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    for seed in 0..16 {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
        let spawn = |sim: &mut Simulation, x, y| {
            let id = sim
                .spawn_object("MTNK", "Russians", x, y, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .mission
                .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
            id
        };
        spawn(&mut sim, 15, 15);
        let east = spawn(&mut sim, 16, 15);
        let north = spawn(&mut sim, 15, 14);
        let producer = sim.next_stable_object_id();
        let track = DriveCoord {
            x: 15 * 256 + 255,
            y: 15 * 256 + 1,
            z: 0,
        };
        assert!(super::clear_factory_exit_bib(
            &mut sim,
            producer,
            track,
            &rules,
            &mut ObjectAiCtx::default(),
        ));
        let cell = |id: u64| match sim.substrate.entities.get(id).unwrap().navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => (rx, ry),
            other => panic!("seed {seed}: tank {id} took no cell: {other:?}"),
        };
        assert_eq!(
            cell(east).0,
            17,
            "seed {seed}: east of the head, further east"
        );
        assert_eq!(
            cell(north).1,
            13,
            "seed {seed}: north of the head, further north"
        );
        for id in [east, north] {
            assert_eq!(
                sim.substrate.entities.get(id).unwrap().mission.queued(),
                MissionId::from_known(MissionType::Move)
            );
        }
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_factory_guard_clears_its_exit_after_idle_entry() {
    use crate::sim::mission::MissionType;
    for authored in [false, true] {
        let patch = if authored {
            "[GAWEAP]\nHasStupidGuardMode=no\n"
        } else {
            ""
        };
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
            &IniFile::from_str(patch),
        ) else {
            return;
        };
        let rules = retail.rules;
        let factory_type = rules.object("GAWEAP").unwrap();
        assert!(factory_type.weapons_factory);
        assert_eq!(factory_type.has_stupid_guard_mode, !authored);
        assert!(factory_type.primary().is_none());
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x0044_993B, 48);
        intern_rule_type_ids(&mut sim.interner, &rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        let factory = sim
            .spawn_object("GAWEAP", "Americans", 15, 15, 0, &rules)
            .unwrap();

        super::ready_commence(&sim.session, &mut sim.substrate, factory, false);
        let actor = sim.substrate.entities.get(factory).unwrap();
        let head = factory_exit_track_coordinate(
            ground_pose::position_world_coord(&actor.position),
            factory_type,
        );
        assert_eq!(
            actor.mission.current(),
            MissionId::from_known(MissionType::Guard)
        );
        assert_eq!(actor.mission.handler_state(), 0);
        let cell = ((head.x / 256) as u16, (head.y / 256) as u16);
        let blocker = sim
            .spawn_object("HTNK", "Americans", cell.0, cell.1, 0, &rules)
            .unwrap();
        let east = sim
            .spawn_object("HTNK", "Americans", cell.0 + 1, cell.1, 0, &rules)
            .unwrap();
        let before_rng = sim.scenario_rng.native_state_hex();
        let mut bridge_changed = false;
        super::dispatch(
            &mut sim,
            factory,
            &rules,
            &mut ObjectAiCtx::default(),
            &mut bridge_changed,
        );
        assert!(
            sim.substrate
                .entities
                .get(blocker)
                .unwrap()
                .navigation
                .nav_com()
                .is_none(),
            "status0 must not fall through to ClearBib"
        );
        let actor = sim.substrate.entities.get(factory).unwrap();
        assert_eq!(actor.mission.handler_state(), u32::from(authored));
        let delay = actor.mission.dispatch_timer().delay();
        assert!(delay > 0);
        if !authored {
            assert_eq!(
                sim.scenario_rng.native_state_hex(),
                before_rng,
                "StupidGuard takes no mission jitter or Scatter draw"
            );
        }

        sim.session.set_binary_frame_for_test(delay as u32);
        super::dispatch(
            &mut sim,
            factory,
            &rules,
            &mut ObjectAiCtx::default(),
            &mut bridge_changed,
        );
        for id in [blocker, east] {
            let unit = sim.substrate.entities.get(id).unwrap();
            if authored {
                assert!(
                    unit.navigation.nav_com().is_some(),
                    "Guard must scatter the blocked factory head and its neighbour"
                );
                if id == east {

                    assert_eq!(
                        unit.mission.queued(),
                        MissionId::from_known(MissionType::Move)
                    );
                }
            } else {
                assert!(
                    unit.navigation.nav_com().is_none(),
                    "retail StupidGuard leaves the bib alone"
                );
            }
        }
        assert_eq!(
            sim.substrate
                .entities
                .get(factory)
                .unwrap()
                .mission
                .handler_state(),
            u32::from(authored)
        );
        if authored {

            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
            );
            sim.session
                .set_current_house_for_test(sim.interner.get("Americans"));
            sim.session.game_options_mut_for_test().short_game = false;
            sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, &rules)
                .unwrap();
            let starts = [(blocker, cell), (east, (cell.0 + 1, cell.1))];
            let finished = |sim: &Simulation| {
                starts.iter().all(|&(id, old_cell)| {
                    let unit = sim.substrate.entities.get(id).unwrap();
                    (unit.position.rx(), unit.position.ry()) != old_cell
                        && unit.navigation.nav_com().is_none()
                })
            };
            for _ in 0..180 {
                let output = sim
                    .advance_app_frame(
                        &[],
                        &rules,
                        33,
                        crate::sim::world::TickLane::Ordinary,
                        &mut crate::sim::world::FrameEffects::empty(),
                    )
                    .unwrap();
                assert!(
                    output.tick.frame_committed,
                    "the clearance scene must advance an ordinary simulation frame"
                );
                if finished(&sim) {
                    break;
                }
            }
            assert!(
                finished(&sim),
                "the guarding factory's real Scatter must move both tanks clear and finish their navigation: frame={} tick={} units={:?}",
                sim.session.binary_frame(),
                sim.session.tick(),
                starts
                    .iter()
                    .map(|&(id, old_cell)| {
                        let unit = sim.substrate.entities.get(id).unwrap();
                        (
                            id,
                            old_cell,
                            (unit.position.rx(), unit.position.ry()),
                            unit.navigation.nav_com(),
                            unit.mission.current(),
                            unit.mission.queued(),
                            unit.seldom.radio_contacts.slot(0),
                            unit.locomotor.as_ref().map(|loco| loco.active_kind()),
                        )
                    })
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn a_chrono_miner_leaves_the_war_factory_on_the_bay_track() {
    use crate::rules::locomotor_type::LocomotorKind;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x0044_DFAD, 48);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session
        .set_current_house_for_test(sim.interner.get("Americans"));
    let grid = path_grid_snapshot(&sim.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
        .unwrap();

    sim.spawn_object("NAPOWR", "Russians", 14, 30, 0, &rules)
        .unwrap();

    let miner = sim
        .construct_object_limbo_at_height(
            "CMIN",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert!(matches!(
        crate::sim::production::exit_produced_object(
            &mut sim,
            &rules,
            factory,
            miner,
            (0, 0),
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        crate::sim::ai_base_building::BuildingExit::Placed
    ));
    let active = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(miner)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .active_kind()
    };
    let bay_track = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(miner)
            .unwrap()
            .locomotor
            .as_ref()
            .and_then(|loco| loco.selected_drive_runtime())
            .and_then(|drive| drive.retained())
            .is_some_and(|drive| drive.track().turn_index() == 0x42)
    };
    assert_eq!(active(&sim), LocomotorKind::Teleport);

    let mut on_track = false;
    for _ in 0..600 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if active(&sim) == LocomotorKind::Drive && bay_track(&sim) {
            on_track = true;
            break;
        }
    }
    assert!(on_track, "the Chrono Miner runs the bay track on a Drive");

    let mut teleport_again = false;
    for _ in 0..600 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if active(&sim) == LocomotorKind::Teleport {
            teleport_again = true;
            break;
        }
    }
    assert!(teleport_again, "the Drive piggyback ends past the bay");
    let unit = sim.substrate.entities.get(miner).unwrap();
    let (rx, ry) = (unit.position.rx(), unit.position.ry());
    assert!(
        sim.substrate.occupancy.first_building_on_layer(
            rx,
            ry,
            crate::sim::movement::locomotor::MovementLayer::Ground
        ) != Some(factory),
        "out of the bay at ({rx}, {ry})"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_factory_product_reconnects_to_its_ordered_transport_after_clearance() {
    use crate::sim::combat::TargetKind;
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::mission::MissionType;
    use crate::sim::world::world_orders::{EntryBaseAction, EntryClickAction};
    use crate::sim::world::{FrameEffects, TickLane};

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut sim = Simulation::with_seed(0x0073_A981);

    batch_path_searches(&mut sim.path_batch);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().short_game = false;
    let owner = sim.intern("Americans");
    let side = rules.country_side_index("Americans").unwrap().0;
    let mut house = HouseState::new(owner, side, Some(owner), true, 50_000, 10);
    house.project_country_mults(&rules, &sim.interner);
    sim.houses.register(house);
    let rival = sim.intern("Russians");
    sim.houses
        .register(HouseState::new(rival, 1, Some(rival), false, 0, 10));
    sim.session.set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    for (kind, x, y) in [
        ("GACNST", 10, 14),
        ("GAPOWR", 16, 12),
        ("GAPOWR", 20, 12),
        ("GAPILE", 10, 22),
        ("GAREFN", 14, 22),
    ] {
        sim.spawn_object(kind, "Americans", x, y, 0, &rules)
            .unwrap();
    }
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
        .unwrap();
    sim.spawn_object("NAPOWR", "Russians", 14, 30, 0, &rules)
        .unwrap();
    let transport = sim
        .spawn_object("LCRF", "Americans", 30, 21, 0, &rules)
        .unwrap();
    let product_type = sim.interner.get("MTNK").unwrap();

    let saw_batch_search = std::cell::Cell::new(false);
    let frame = |sim: &mut Simulation, command: Option<Command>| {
        let mut commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        if let Some(command) = command {
            commands.push(CommandEnvelope::new(owner, sim.session.tick() + 1, command));
        }

        let visits = sim.production.factories().strip_visits_for_test(owner);
        let output = sim
            .advance_app_frame(
                &commands,
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::default().with_production_strip(&visits),
            )
            .expect("ordinary local production frame");
        assert!(output.tick.frame_committed);
        if path_batch_stats(sim.path_batch.as_ref()).is_some_and(|stats| stats.searched > 0) {
            saw_batch_search.set(true);
        }
    };
    frame(
        &mut sim,
        Some(Command::QueueProduction {
            type_id: product_type,
        }),
    );
    let bay_head = |sim: &Simulation, id| {
        sim.substrate.entities.get(id).and_then(|unit| {
            unit.locomotor
                .as_ref()
                .and_then(|loco| loco.selected_drive_runtime())
                .and_then(|drive| drive.retained())
                .filter(|drive| drive.track().turn_index() == 0x42)
                .and_then(|drive| drive.head_to())
        })
    };
    let mut product = None;
    for _ in 0..4000 {
        product = sim
            .substrate
            .entities
            .values()
            .find(|unit| {
                unit.type_ref() == product_type
                    && !unit.lifecycle.in_limbo()
                    && unit.mission.current().known() == Some(MissionType::Move)
                    && unit.mission.queued() == MissionId::NONE
                    && unit.seldom.radio_contacts.slot(0) == Some(factory)
                    && unit.seldom.tether.partner() == Some(factory)
                    && bay_head(&sim, unit.stable_id()).is_some()
            })
            .map(|unit| unit.stable_id());
        if product.is_some() {
            break;
        }
        frame(&mut sim, None);
    }
    let product = product.expect("paid production reaches the factory exit track");
    assert!(sim.houses.get(&owner).unwrap().economy().spent_credits() > 0);
    let enter = Command::MegaMission {
        entity_id: product,
        mission: MissionType::Enter,
        target: None,
        destination: Some(TargetKind::Entity(transport)),
    };
    assert_eq!(
        entry_click_action(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            &sim.ares_tunnels,
            product,
            transport,
            EntryBaseAction::Select,
            &rules
        ),
        Some(EntryClickAction::Enter)
    );
    let head = bay_head(&sim, product).unwrap();
    frame(&mut sim, Some(enter.clone()));
    let unit = sim.substrate.entities.get(product).unwrap();
    assert_eq!(
        unit.navigation.nav_list(),
        &[NavTargetRef::Object { id: transport }]
    );
    assert_eq!(bay_head(&sim, product), Some(head));
    for _ in 0..20 {
        frame(&mut sim, None);
        if sim
            .substrate
            .entities
            .get(product)
            .unwrap()
            .mission
            .current()
            .known()
            == Some(MissionType::Enter)
        {
            break;
        }
    }
    let unit = sim.substrate.entities.get(product).unwrap();
    assert_eq!(unit.mission.current().known(), Some(MissionType::Enter));
    assert_eq!(bay_head(&sim, product), Some(head));

    frame(&mut sim, Some(enter));
    let unit = sim.substrate.entities.get(product).unwrap();
    assert_eq!(
        unit.navigation.nav_com(),
        Some(NavTargetRef::Object { id: transport })
    );
    assert_eq!(unit.seldom.radio_contacts.slot(0), Some(factory));
    assert_eq!(unit.seldom.tether.partner(), Some(factory));
    assert_eq!(bay_head(&sim, product), Some(head));

    radio::take_transmit_log();
    let mut clearance = false;
    for _ in 0..600 {
        frame(&mut sim, None);
        let sends = radio::take_transmit_log();
        if let Some(cleared) = sends.iter().position(|send| {
            send.sender_sid == product
                && send.target_sid == factory
                && send.msg == 8
                && send.reply == Some(0x17)
        }) {
            clearance = true;
            assert!(
                saw_batch_search.get(),
                "the enabled path batch must perform a search in this world"
            );
            assert!(
                sends[cleared + 1..]
                    .iter()
                    .any(|send| send.sender_sid == product
                        && send.target_sid == transport
                        && send.msg == 0x0e),
                "Unit73A981 sends CanDock to the retained foreign NavCom after clearance: {sends:?}"
            );
            let unit = sim.substrate.entities.get(product).unwrap();
            assert_eq!(unit.seldom.radio_contacts.slot(0), Some(transport));
            assert_eq!(
                sim.substrate
                    .entities
                    .get(transport)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .slot(0),
                Some(product)
            );
            assert!(
                !sim.substrate
                    .entities
                    .get(factory)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .contains(product)
            );
            assert!(!unit.seldom.radio_contacts.contains(factory));
            assert_ne!(unit.seldom.tether.partner(), Some(factory));
            break;
        }
    }
    assert!(clearance, "the ordered product clears the factory");
    for _ in 0..600 {
        frame(&mut sim, None);
        if sim
            .substrate
            .entities
            .get(product)
            .unwrap()
            .passenger_role()
            .inside_transport()
            .is_some()
        {
            break;
        }
    }
    let unit = sim.substrate.entities.get(product).unwrap();
    assert_eq!(
        unit.passenger_role().inside_transport(),
        Some((transport, false))
    );
    assert!(
        unit.lifecycle.in_limbo(),
        "the original paid product boards without a third order"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(transport)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .passengers(),
        &[product]
    );
}

#[test]
fn a_factory_captured_while_its_door_opens_still_lets_the_product_out() {
    use crate::sim::mission::MissionType;
    use crate::sim::world::FrameEffects;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    for capture_after in [1usize, 20] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x0044_8260, 48);
        intern_rule_type_ids(&mut sim.interner, &rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session
            .set_current_house_for_test(sim.interner.get("Americans"));
        sim.session.game_options_mut_for_test().short_game = false;
        let grid = path_grid_snapshot(&sim.path_grid)
            .map(|grid| (*grid).clone())
            .unwrap();
        let factory = sim
            .spawn_object("GAWEAP", "Russians", 20, 20, 0, &rules)
            .unwrap();

        sim.spawn_object("NAPOWR", "Russians", 14, 30, 0, &rules)
            .unwrap();
        sim.spawn_object("GAPOWR", "Americans", 34, 30, 0, &rules)
            .unwrap();
        let tank = sim
            .construct_object_limbo_at_height(
                "HTNK",
                "Russians",
                0,
                0,
                0,
                0,
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert!(matches!(
            crate::sim::production::exit_produced_object(
                &mut sim,
                &rules,
                factory,
                tank,
                (0, 0),
                None,
                &mut FrameEffects::default(),
            ),
            crate::sim::ai_base_building::BuildingExit::Placed
        ));
        let tick = |sim: &mut Simulation| {
            let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
            sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        };
        for _ in 0..capture_after {
            tick(&mut sim);
        }
        let producer = sim.substrate.entities.get(factory).unwrap();
        assert_eq!(
            producer.mission.current().known(),
            Some(MissionType::Unload)
        );
        assert!(
            producer.mission.handler_state() <= 2,
            "the capture lands before the product starts driving"
        );
        let americans = sim.interner.get("Americans").unwrap();
        sim.change_owner_with_rules(
            factory,
            americans,
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        let left = (0..600).any(|_| {
            tick(&mut sim);
            let unit = sim.substrate.entities.get(tank).unwrap();
            sim.substrate.occupancy.first_building_on_layer(
                unit.position.rx(),
                unit.position.ry(),
                crate::sim::movement::locomotor::MovementLayer::Ground,
            ) != Some(factory)
        });
        assert!(
            left,
            "captured after {capture_after} frames, the tank stayed in the bay"
        );
        let finished = (0..300).any(|_| {
            tick(&mut sim);
            sim.substrate
                .entities
                .get(factory)
                .unwrap()
                .mission
                .current()
                .known()
                != Some(MissionType::Unload)
        });
        assert!(finished, "the captured factory never finished unloading");
        assert_eq!(sim.substrate.entities.get(tank).unwrap().owner(), americans);
    }
}
