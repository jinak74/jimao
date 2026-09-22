use super::{PlacementEvidence, Simulation, entry_test_fixture};
use crate::map::entities::parse_map_entities;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::retail_ini_fixture::retail_rules_and_art;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::TerrainRules;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::timer::MissionDispatchTimer;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
use crate::sim::pathfinding::PathGrid;
use crate::sim::production::{self, ProductionCategory};
use crate::sim::radio::{self, RadioMessage, RadioPayload};
use crate::sim::rng::SimRng;
use crate::sim::stage::StageClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::object_entry::foot_can_enter;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::sim_state_access::rng_state;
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

fn in_scopes<R>(
    sim: &mut Simulation,
    depth: u32,
    operation: &mut impl FnMut(&mut Simulation) -> R,
) -> R {
    if depth == 0 {
        operation(sim)
    } else {
        sim.with_object_placement_scope(|sim| in_scopes(sim, depth - 1, operation))
    }
}

fn retail_rules() -> Option<(RuleSet, OverlayTypeRegistry, TerrainRules)> {
    let (ini, art) = retail_rules_and_art()?;
    let rules =
        crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().expect("retail rules");
    let overlays = OverlayTypeRegistry::from_ini(&ini, Some(&art));
    Some((rules, overlays, TerrainRules::from_ini(&ini)))
}

fn retail_world(rules: &RuleSet, terrain_rules: &TerrainRules) -> Simulation {
    let mut sim = Simulation::with_seed(0);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    let road = terrain_rules.semantics_for_land_type(1).unwrap();
    let cells = (0..128)
        .flat_map(|ry| {
            (0..128).map(move |rx| {
                let mut cell = super::lifecycle_tests::common_raw_terrain_cell(rx, ry, 4, false);
                cell.land_type = 1;
                cell.speed_costs = road.speed_costs;
                cell.base_speed_costs = road.speed_costs;
                cell.final_tile_index = 294;
                cell.final_sub_tile = 1;
                cell
            })
        })
        .collect();
    let terrain = ResolvedTerrainGrid::from_cells(128, 128, cells);
    let path = PathGrid::from_resolved_terrain(&terrain);
    install_fixture_path_grid(&mut sim.path_grid, Some(&path));
    *sim.playfield_bounds = Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -128,
        off_100: -128,
        off_104: 256,
        off_108: 256,
    });
    sim.session.set_map_width_for_test(128);
    sim.session.set_map_height_for_test(128);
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
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 50_000, 10));
    sim
}

fn apply_cell_inputs(sim: &mut Simulation, cell: (u16, u16), input: &Value) {
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    let target = terrain.cell_mut_for_test(cell.0, cell.1).unwrap();
    let has_bridge = input["bridge"].as_bool().unwrap_or(false);
    target.bridge_facts.raw_flags = if has_bridge { 0x100 } else { 0 };
    target.has_bridge_deck = has_bridge;
    target.bridge_walkable = has_bridge;
    target.bridge_deck_level = if has_bridge {
        target.level + 4
    } else {
        target.level
    };
    sim.substrate.raw_cell_occupation.mark_ground(
        cell.0,
        cell.1,
        input["ground_bits"].as_u64().unwrap() as u8,
    );
    sim.substrate.raw_cell_occupation.mark_deck(
        cell.0,
        cell.1,
        input["deck_bits"].as_u64().unwrap() as u8,
    );
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            int(&input["actual_game_mode"]) != 0,
        ),
    );
}

fn assert_actor(sim: &Simulation, id: u64, native: &Value, name: &str) {
    let actor = sim.substrate.entities.get(id).unwrap();
    let actual = ground_pose::position_world_coord(&actor.position);
    assert_eq!(
        json!([actual.x, actual.y, actual.z]),
        native["position"],
        "{name}: Location"
    );
    for (label, actual) in [
        ("alive", u8::from(actor.lifecycle.object_alive())),
        ("limbo", u8::from(actor.lifecycle.in_limbo())),
        ("marked", u8::from(actor.lifecycle.cell_marked())),
        (
            "logic_registered",
            u8::from(actor.seldom.in_logic_vector.is_member()),
        ),
    ] {
        assert_eq!(json!(actual), native[label], "{name}: {label}");
    }
    assert_eq!(
        json!(actor.health.current()),
        native["health"],
        "{name}: Health"
    );
    assert_eq!(
        json!(actor.mission.current().raw()),
        native["mission"],
        "{name}: Mission"
    );
    assert_eq!(
        json!(actor.mission.queued().raw()),
        native["queued"],
        "{name}: QueueMission"
    );
    assert_eq!(
        json!(actor.techno_ctor_random_word()),
        native["random_phase_raw_u16"],
        "{name}: retained constructor phase"
    );
    assert_eq!(
        json!([
            actor.body_facing.destination(),
            actor.body_facing.start_word()
        ]),
        native["primary_facing"],
        "{name}: body facing words"
    );
    let turret = actor
        .barrel_facing
        .as_ref()
        .expect("retail MTNK turret owner");
    assert_eq!(
        json!([turret.destination(), turret.start_word()]),
        native["turret_facing"],
        "{name}: turret facing words"
    );
}

fn assert_stage(sim: &Simulation, id: u64, native: &Value, name: &str) {
    let retained =
        serde_json::to_value(sim.substrate.entities.get(id).unwrap().native_stage()).unwrap();
    for (label, actual, expected) in [
        ("value", &retained["value"], &native["value"]),
        ("changed", &retained["changed"], &native["changed"]),
        (
            "start",
            &retained["timer"]["start_frame"],
            &native["timer"]["start"],
        ),
        (
            "duration",
            &retained["timer"]["duration"],
            &native["timer"]["duration"],
        ),
        ("rate", &retained["rate"], &native["rate"]),
        ("increment", &retained["increment"], &native["increment"]),
    ] {
        assert_eq!(actual, expected, "{name}: retained Unit Stage {label}");
    }

}

fn assert_rng(sim: &Simulation, native: &Value, boundary: &str, name: &str) {
    for (stream, rng) in [
        ("main", sim.main_rng.native_state_hex()),
        ("scenario", sim.scenario_rng.native_state_hex()),
        ("mapgen", sim.mapgen_rng.native_state_hex()),
    ] {

        assert!(
            rng == native[stream][boundary].as_str().unwrap(),
            "{name}: {stream} {boundary} complete native RNG"
        );
    }
}

fn assert_planes(
    sim: &Simulation,
    id: u64,
    cell: (u16, u16),
    raw: &Value,
    lists: &Value,
    name: &str,
) {
    for (index, layer, bits) in [
        (
            0,
            MovementLayer::Ground,
            sim.substrate
                .raw_cell_occupation
                .ground_bits(cell.0, cell.1),
        ),
        (
            1,
            MovementLayer::Bridge,
            sim.substrate.raw_cell_occupation.deck_bits(cell.0, cell.1),
        ),
    ] {
        assert_eq!(json!(bits), raw[index], "{name}: {layer:?} raw byte");
        let members = sim
            .substrate
            .occupancy
            .get(cell.0, cell.1)
            .map_or_else(crate::sim::occupancy::LayerIds::new, |list| {
                list.snapshot_layer(layer)
            });
        let expected = if lists[index].as_str().unwrap() == "0x0" {
            Vec::new()
        } else {
            vec![id]
        };
        assert_eq!(members, expected, "{name}: {layer:?} object list");
    }

}

fn radio_role(state: &Value, pointer: &str) -> Option<&'static str> {
    if pointer == "0x0" {
        None
    } else if pointer == state["unit"]["address"].as_str().unwrap() {
        Some("unit")
    } else if pointer == state["producer"]["address"].as_str().unwrap() {
        Some("producer")
    } else {
        panic!("unmapped original radio endpoint {pointer}");
    }
}

fn assert_radio_pair(sim: &Simulation, ids: (u64, u64), native: &Value, name: &str) {
    assert_actor(sim, ids.0, &native["actor"], name);
    for (role, id, peer) in [("unit", ids.0, ids.1), ("producer", ids.1, ids.0)] {
        let endpoint = sim.substrate.entities.get(id).unwrap();
        let expected = &native[role];
        let position = ground_pose::position_world_coord(&endpoint.position);
        assert_eq!(
            json!([position.x, position.y, position.z]),
            expected["position"],
            "{name}: {role} Location"
        );
        assert_eq!(
            json!(endpoint.seldom.radio_contacts.capacity()),
            expected["contact_capacity"],
            "{name}: {role} sparse contact capacity"
        );
        let actual_contacts: Vec<_> = (0..endpoint.seldom.radio_contacts.capacity())
            .map(|slot| {
                endpoint.seldom.radio_contacts.slot(slot).map(|target| {
                    if target == ids.0 {
                        "unit"
                    } else {
                        assert_eq!(target, ids.1, "{name}: retained radio endpoint");
                        "producer"
                    }
                })
            })
            .collect();
        let expected_contacts: Vec<_> = expected["contacts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pointer| radio_role(native, pointer.as_str().unwrap()))
            .collect();
        assert_eq!(
            actual_contacts, expected_contacts,
            "{name}: {role} Contacts"
        );
        assert_eq!(
            endpoint.seldom.tether.partner(),
            (expected["tether"] == 1).then_some(peer),
            "{name}: {role} tether owner"
        );
        for (label, actual) in [
            ("alive", i32::from(endpoint.lifecycle.object_alive())),
            ("limbo", i32::from(endpoint.lifecycle.in_limbo())),
            ("marked", i32::from(endpoint.lifecycle.cell_marked())),
            ("in_playfield", i32::from(endpoint.in_playfield())),
            ("health", endpoint.health.current()),
            ("mission", endpoint.mission.current().raw()),
            ("queued", endpoint.mission.queued().raw()),
        ] {
            assert_eq!(json!(actual), expected[label], "{name}: {role} {label}");
        }
        assert_eq!(
            json!([
                endpoint.mission.dispatch_timer().start_frame(),
                endpoint.mission.dispatch_timer().delay()
            ]),
            expected["dispatch"],
            "{name}: {role} Mission dispatch timer"
        );
        assert_eq!(
            json!([
                endpoint.body_facing.destination(),
                endpoint.body_facing.start_word()
            ]),
            expected["primary_facing"],
            "{name}: {role} retained body facing"
        );
    }
}

fn assert_radio_transmits(native: &Value, ids: (u64, u64), name: &str) {
    let actual: Vec<_> = radio::take_transmit_log()
        .into_iter()
        .map(|record| {
            let role = |id| {
                if id == ids.0 {
                    "unit"
                } else {
                    assert_eq!(id, ids.1, "{name}: transmitted endpoint");
                    "producer"
                }
            };
            (
                role(record.sender_sid),
                record.msg,
                role(record.target_sid),
                record.reply.unwrap(),
            )
        })
        .collect();
    let before = &native["before"];
    let mut null_attempts = 0;
    let expected: Vec<_> = native["trace"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "transmit")
        .filter_map(|entry| {
            let sender = radio_role(before, entry["this"].as_str().unwrap()).unwrap();
            let target = entry["args"][2].as_u64().unwrap();
            let receiver = if target == 0 {
                assert_eq!(native["route"], "null_sender");

                radio_role(before, before[sender]["contacts"][0].as_str().unwrap())
            } else {
                radio_role(before, &format!("0x{target:x}"))
            };
            let Some(receiver) = receiver else {

                assert_eq!(entry["returned_eax"], 0);
                null_attempts += 1;
                return None;
            };
            Some((
                sender,
                entry["args"][0].as_u64().unwrap() as u8,
                receiver,
                entry["returned_eax"].as_u64().unwrap() as u8,
            ))
        })
        .collect();
    if null_attempts != 0 {
        assert_eq!(null_attempts, 2, "{name}: original null-target control");
        assert!(
            actual.is_empty(),
            "{name}: no represented receiver dispatch"
        );
    }
    assert_eq!(
        actual, expected,
        "{name}: nested native transmit order and replies"
    );
}

fn compare_factory_radio_call(
    sim: &mut Simulation,
    rules: &RuleSet,
    ids: (u64, u64),
    native: &Value,
    name: &str,
) {
    assert_radio_pair(sim, ids, &native["before"], name);
    assert_rng(sim, &native["rng"], "before_hex", name);
    let prior_rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let _ = radio::take_transmit_log();
    let scope = native["before"]["scope_counter"].as_u64().unwrap() as u32;
    let reply = in_scopes(sim, scope, &mut |sim| {
        let reply = if native["route"] == "null_sender" {
            radio::receive_radio(
                sim,
                ids.1,
                None,
                RadioMessage::RequestClearance,
                RadioPayload::default(),
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
        } else {

            assert!(native["route"] == "contact0" || native["route"] == "caller_cmp");
            radio::transmit_to_contact(
                sim,
                ids.0,
                RadioMessage::RequestClearance,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
        };
        assert_eq!(
            object_placement_scope_active(*sim.object_placement_scope_depth),
            scope != 0,
            "{name}: radio preserves the enclosing placement scope"
        );
        reply
    });
    assert_eq!(
        json!(reply.code()),
        native["eax"],
        "{name}: original radio reply"
    );
    assert_eq!(
        native["before"]["scope_counter"],
        native["after"]["scope_counter"]
    );
    assert!(!object_placement_scope_active(
        *sim.object_placement_scope_depth
    ));
    assert_radio_pair(sim, ids, &native["after"], name);
    assert_radio_transmits(native, ids, name);
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        prior_rng,
        "{name}: all RNG owners unchanged"
    );
    assert_rng(sim, &native["rng"], "after_hex", name);
}

#[test]
fn nested_placement_scope_restores_the_caller_after_failed_reveal() {
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    let before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    sim.with_object_placement_scope(|sim| {
        assert!(object_placement_scope_active(
            *sim.object_placement_scope_depth
        ));
        let result = in_scopes(sim, 3, &mut |sim| {
            sim.reveal_constructed_object_at_height(
                999,
                0,
                0,
                0,
                0,
                PlacementEvidence::RejectedEarly,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
        });
        assert!(result.is_none());
        assert!(
            object_placement_scope_active(*sim.object_placement_scope_depth),
            "retain the enclosing caller scope"
        );
    });
    assert!(!object_placement_scope_active(
        *sim.object_placement_scope_depth
    ));
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        before
    );
}
