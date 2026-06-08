use super::*;
use crate::map::entities::EntityCategory;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::vision::{assert_native_cell_history, native_map_cell_fixture};
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::lifecycle::techno_discovered_by_viewer;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_map_services::install_playfield_from_map_header;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::{FrameEffects, TechnoDiscoveryHistory};
use crate::util::save_codec;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn pair(v: &Value) -> (u16, u16) {
    (v[0].as_i64().unwrap() as u16, v[1].as_i64().unwrap() as u16)
}

fn fixture(topology: &Value) -> (Simulation, InternedId, InternedId) {
    let mut sim = Simulation::with_seed(31);

    *sim.mapgen_rng = crate::sim::rng::SimRng::new(31);
    let player = sim.interner.intern("Player");
    let other = sim.interner.intern("Other");
    sim.session.set_current_house_for_test(Some(player));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    for (owner, human) in [(player, true), (other, false)] {
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
        sim.power_states.map_mut_for_test().insert(
            owner,
            crate::sim::power_system::PowerState::settled_for_test(),
        );
    }
    let (fog, terrain) = native_map_cell_fixture(topology, player);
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
    *sim.fog = fog;
    (sim, player, other)
}

fn actor(
    sim: &mut Simulation,
    owner: InternedId,
    cell: (u16, u16),
    offset: (i32, i32),
    category: EntityCategory,
) -> u64 {
    let typ = sim
        .interner
        .intern(if category == EntityCategory::Structure {
            "GTGCAN"
        } else {
            "E1"
        });
    let mut entity = GameEntity::new_at_frame_for_test(
        sim.substrate.allocate_stable_id(),
        cell.0,
        cell.1,
        0,
        0,
        owner,
        Health::new(100),
        typ,
        category,
        0,
        0,
        false,
        0,
    );
    entity
        .position
        .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(offset.0));
    entity
        .position
        .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(offset.1));

    entity
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(Some(owner) == sim.session.current_house());
    sim.substrate.entities.insert(entity)
}

fn put(sim: &mut Simulation, id: u64, cell: (u16, u16), upper: bool) {
    sim.substrate.occupancy.add(
        cell.0,
        cell.1,
        id,
        if upper {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
        None,
        CellListInsertion::from_category(sim.substrate.entities.get(id).unwrap().category()),
    );
    sim.discover_by_player(id, Some(cell), UninitContext::default());
}

fn discovery(sim: &Simulation, id: u64) -> Value {
    let h = sim.substrate.entities.get(id).unwrap().seldom.discovery;
    json!([
        u8::from(h.owned_by_current_house()),
        u8::from(h.discovered_by_current_house()),
        u8::from(h.discovered_by_other_house())
    ])
}

fn rng_hashes(sim: &Simulation) -> Value {
    let hash = |hex: String| {
        let bytes: Vec<_> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        crate::util::sha256::sha256_hex(&bytes)
    };
    json!({"scenario":hash(sim.scenario_rng.native_state_hex()),"main":hash(sim.main_rng.native_state_hex()),"mapgen":hash(sim.mapgen_rng.native_state_hex())})
}

fn reveal_cell(sim: &mut Simulation, viewer: InternedId, cell: (u16, u16), final_pass: bool) {
    let notification = {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(
            sim.resolved_terrain.as_ref().unwrap(),
        );
        sim.fog.reveal_map_cell(
            viewer,
            cell,
            final_pass,
            Some(&cells),
            crate::sim::vision::MapRevealProjection::Transient,
        )
    };
    if let Some(notification) = notification {
        notify_cell_change(
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &mut sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            notification.cell,
            viewer,
            notification.fresh,
            UninitContext::default(),
        );
    }
}

fn conceal_topology(corpus: &Value, input: &Value) -> Value {
    let fixture = &corpus["fixture"];
    let mut allocated = Vec::new();
    for cell in fixture["allocated_cells"].as_array().unwrap() {
        let mut prior = fixture["default_prior"].clone();
        prior["cell"] = cell.clone();
        if let Some(overrides) = input["overrides"].as_array() {
            for change in overrides.iter().filter(|change| change["cell"] == *cell) {
                for (field, value) in change.as_object().unwrap() {
                    prior[field] = value.clone();
                }
            }
        }
        if *cell == json!([4, 4]) {
            if !input["level"].is_null() {
                prior["level"] = input["level"].clone();
            }
            if !input["flags"].is_null() {
                prior["flags"] = input["flags"].clone();
            }
        }
        allocated.push(prior);
    }
    json!({"allocated_cells": allocated,
        "dummy_prior": {"cell": [0,0], "level":0, "counter":1,
                        "gap":0, "alt":0, "flags":0, "cache":[-2,-2]}})
}

fn conceal_expected_after(topology: &Value, row: &Value) -> BTreeMap<(u16, u16), Value> {
    let mut expected: BTreeMap<_, _> = topology["allocated_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cell| (pair(&cell["cell"]), cell.clone()))
        .collect();
    for phase in ["after_conceal_delta", "after_update_delta"] {
        for delta in row[phase].as_array().unwrap() {
            let cell = (
                delta[0].as_i64().unwrap() as u16,
                delta[1].as_i64().unwrap() as u16,
            );
            expected.insert(
                cell,
                json!({"cell":[cell.0,cell.1], "level":delta[2],
                "counter":delta[3], "gap":delta[4], "alt":delta[5], "flags":delta[6],
                "cache":[delta[7],delta[8]]}),
            );
        }
    }
    expected
}





fn discovery_building(sim: &mut Simulation, owner: InternedId, input: &Value) -> u64 {
    let id = actor(sim, owner, (9, 10), (128, 128), EntityCategory::Structure);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity
        .building_art
        .set_actually_placed_for_test(input["actually_placed"] == 1);
    let mission = &entity.mission;
    let fixture = crate::sim::mission::state::MissionTestFixture {
        current: crate::sim::mission::MissionId::from_raw(
            input["mission"].as_i64().unwrap_or(0) as i32
        ),
        queued: crate::sim::mission::MissionId::from_raw(
            input["queued"].as_i64().unwrap_or(-1) as i32
        ),
        suspended: mission.suspended(),
        movement_bypass_latch: mission.movement_bypass_latch(),
        handler_state: mission.handler_state(),
        mission_start_frame: mission.mission_start_frame(),
        ai_counter: mission.ai_counter(),
        dispatch_timer: mission.dispatch_timer(),
    };
    entity.mission.apply_test_fixture(fixture);
    if let Some(contacts) = input["contacts"].as_array() {
        entity.seldom.radio_contacts.set_capacity(contacts.len());
        for (slot, contact) in contacts.iter().enumerate() {
            if contact != &json!(0) {
                entity.seldom.radio_contacts.set_slot(slot, 99);
            }
        }
    }
    id
}

fn expected_grand_calls(row: &Value, id: u64) -> Vec<(u64, bool)> {
    row["trace"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["pc"] == "00445F80")
        .map(|_| (id, false))
        .collect()
}



#[test]
fn reveal_entire_map_walks_the_size_diamond_and_notifies_each_cell() {
    let mut sim = Simulation::with_seed(31);
    let player = sim.interner.intern("Player");
    let other = sim.interner.intern("Other");
    sim.session.set_current_house_for_test(Some(player));

    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    for (owner, human) in [(player, true), (other, false)] {
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
    }

    let (width, height) = (6u32, 4u32);
    let side = (width + height) as u16;
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        crate::map::resolved_terrain::test_grid(
            side,
            side,
            crate::map::resolved_terrain::test_flat_cell,
        ),
    );
    *sim.fog = crate::sim::vision::FogState::new(side, side);
    install_playfield_from_map_header(
        &mut sim.playfield_bounds,
        &mut sim.playfield_size_height,
        &mut sim.playfield_revision,
        &crate::map::map_file::MapHeader {
            theater: "TEMPERATE".to_string(),
            fill: "Clear".to_string(),
            level: 0,
            width,
            height,
            local_left: 0,
            local_top: 0,
            local_width: width,
            local_height: height,
        },
    );
    let walk: Vec<(u16, u16)> = sim
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_iterator(width as i32)
        .map(|cell| (cell.rx, cell.ry))
        .collect();
    assert_eq!(walk.len(), 4 * (2 * 6 - 1));
    let resident = actor(
        &mut sim,
        other,
        walk[20],
        (128, 128),
        EntityCategory::Infantry,
    );
    put(&mut sim, resident, walk[20], false);
    assert_eq!(discovery(&sim, resident), json!([0, 0, 0]));
    assert!(sim.dirty_cells.radar().is_empty());

    let ((), calls) = trace_reveal_calls(|| {
        reveal_entire_map(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &mut sim.houses,
            sim.resolved_terrain.as_ref(),
            &mut sim.native_allocated_cell_cursor,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            Some(player),
            UninitContext::default(),
        )
    });

    for &(rx, ry) in &walk {
        assert!(sim.fog.is_cell_revealed(player, rx, ry), "{rx},{ry}");
    }
    for (rx, ry) in [(0, 0), (9, 0), (0, 9), (9, 9)] {
        assert!(!sim.fog.is_cell_revealed(player, rx, ry), "{rx},{ry}");
    }

    assert_eq!(
        calls.discovery_queries,
        walk.iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
    );
    assert_eq!(sim.dirty_cells.radar(), walk);
    assert_eq!(discovery(&sim, resident), json!([0, 1, 0]));
}

fn edge_update_record(sim: &Simulation, calls: &RevealCalls, residents: &[u64]) -> Value {
    use std::hash::Hasher;
    let planes: BTreeMap<_, _> = sim
        .fog
        .by_owner()
        .iter()
        .map(|(viewer, plane)| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            plane.hash_cells(&mut hasher);
            (sim.interner.resolve(*viewer).to_string(), hasher.finish())
        })
        .collect();
    json!({
        "planes": planes,
        "dummy": format!("{:?}", sim.resolved_terrain.as_ref().unwrap().shared_cell_dummy().snapshot()),
        "cursor": format!("{:?}", sim.native_allocated_cell_cursor),
        "notifications": calls.notifications,
        "queries": calls.discovery_queries,
        "radar": sim.dirty_cells.radar(),
        "discovery": residents.iter().map(|&id| discovery(sim, id)).collect::<Vec<_>>(),
    })
}

fn edge_visits(record: &Value) -> u64 {
    record["visits"].as_u64().unwrap()
}

struct EdgeScript {
    sim: Simulation,
    viewers: Vec<InternedId>,

    walk: Vec<(u16, u16)>,

    edge: Vec<(u16, u16)>,
    residents: Vec<u64>,
    seed: u32,
}

impl EdgeScript {
    const SIZE: (u32, u32) = (12, 8);

    fn new() -> Self {
        let mut sim = Simulation::with_seed(31);
        let viewers: Vec<_> = ["Player", "Other", "Third"]
            .into_iter()
            .map(|name| sim.interner.intern(name))
            .collect();
        sim.session.set_current_house_for_test(Some(viewers[0]));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false),
        );
        for (index, &owner) in viewers.iter().enumerate() {
            sim.houses
                .register(HouseState::new(owner, 0, None, index == 0, 0, 10));
        }
        let (width, height) = Self::SIZE;
        let side = (width + height) as u16;
        let mut terrain = crate::map::resolved_terrain::test_grid(side, side, |rx, ry| {
            let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
            cell.level = ((rx * 7 + ry * 3) % 4) as u8;
            cell
        });
        let walk: Vec<(u16, u16)> = terrain
            .native_cell_iterator(width as i32)
            .map(|cell| (cell.rx, cell.ry))
            .collect();
        terrain.test_set_native_allocated_cells(&walk);
        let edge = walk
            .iter()
            .copied()
            .filter(|&(x, y)| {
                crate::map::resolved_terrain::ROW_NEIGHBORS
                    .iter()
                    .any(|&(dx, dy)| {
                        terrain
                            .native_fixed_cell_index(
                                (x as i16).wrapping_add(dx),
                                (y as i16).wrapping_add(dy),
                            )
                            .is_none()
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
            terrain,
        );
        *sim.fog = crate::sim::vision::FogState::new(side, side);
        install_playfield_from_map_header(
            &mut sim.playfield_bounds,
            &mut sim.playfield_size_height,
            &mut sim.playfield_revision,
            &crate::map::map_file::MapHeader {
                theater: "TEMPERATE".to_string(),
                fill: "Clear".to_string(),
                level: 0,
                width,
                height,
                local_left: 0,
                local_top: 0,
                local_width: width,
                local_height: height,
            },
        );
        let residents = [walk[17], walk[60], walk[101], walk[140]]
            .into_iter()
            .enumerate()
            .map(|(index, cell)| {
                let id = actor(
                    &mut sim,
                    viewers[index % 3],
                    cell,
                    (128, 128),
                    EntityCategory::Infantry,
                );
                put(&mut sim, id, cell, false);
                id
            })
            .collect();
        Self {
            sim,
            viewers,
            walk,
            edge,
            residents,
            seed: 0x9E37_79B9,
        }
    }

    fn next(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as usize % n
    }

    fn pick(&mut self, edge: bool) -> (u16, u16) {
        let cells = if edge { &self.edge } else { &self.walk };
        let index = self.next(cells.len());
        if edge {
            self.edge[index]
        } else {
            self.walk[index]
        }
    }

    fn write(&mut self, round: u32) {
        for viewer in self.viewers.clone() {
            for _ in 0..3 {
                let (x, y) = self.pick(false);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)] {
                    let cell = ((x as i16 + dx) as u16, (y as i16 + dy) as u16);
                    reveal_cell(&mut self.sim, viewer, cell, false);
                    if self.next(2) == 0 {
                        reveal_cell(&mut self.sim, viewer, cell, true);
                    }
                }
            }
            for _ in 0..4 {
                let cell = self.pick(false);
                conceal(&mut self.sim, viewer, cell);
            }
            let cell = self.pick(false);
            fire_reveal(&mut self.sim, viewer, cell);
            let cell = self.pick(true);
            reveal_cell(&mut self.sim, viewer, cell, false);
            if round % 2 == 1 {
                reveal_cell(&mut self.sim, viewer, (0, 0), round == 3);
            }
        }
    }
}

fn conceal(sim: &mut Simulation, viewer: InternedId, cell: (u16, u16)) {
    let query = crate::map::resolved_terrain::NativeCellQuery::canonical(
        sim.resolved_terrain.as_ref().unwrap(),
    );
    sim.fog.conceal_map_cell(viewer, cell, Some(&query));
}

fn fire_reveal(sim: &mut Simulation, viewer: InternedId, cell: (u16, u16)) {
    crate::sim::vision::reveal_shroud_on_fire(
        &mut sim.fog,
        viewer,
        crate::sim::components::DriveCoord {
            x: i32::from(cell.0) * 256 + 128,
            y: i32::from(cell.1) * 256 + 128,
            z: 0,
        },
        &crate::sim::vision::VisionConfig::default(),
        None,
    );
}

fn scripted_edge_updates() -> Vec<Value> {
    let mut script = EdgeScript::new();
    let mut records = Vec::new();
    for round in 0..6u32 {
        if round == 3 {
            *script.sim.fog =
                save_codec::deserialize(&save_codec::serialize(&script.sim.fog).unwrap()).unwrap();
        }
        script.write(round);
        script
            .sim
            .session
            .set_binary_frame_for_test(120 * (round + 1));
        let ((), calls) = trace_reveal_calls(|| {
            script
                .sim
                .tick_pending_shroud_conceal(UninitContext::default())
        });
        let mut record = edge_update_record(&script.sim, &calls, &script.residents);
        record["visits"] = json!(calls.edge_visits);
        records.push(record);
    }
    assert!(
        script
            .sim
            .resolved_terrain
            .as_ref()
            .unwrap()
            .allocated_cell_order(EdgeScript::SIZE.0 as i32)
            .is_some()
    );
    records
}

#[test]
fn listed_shroud_edge_updates_match_the_complete_walk() {
    crate::sim::vision::VISIT_EVERY_CELL.set(true);
    let complete = scripted_edge_updates();
    crate::sim::vision::VISIT_EVERY_CELL.set(false);
    let listed = scripted_edge_updates();
    let notified = complete
        .iter()
        .filter(|record| !record["notifications"].as_array().unwrap().is_empty())
        .count();
    assert!(notified >= 3, "the script makes the updates notify");
    for (round, (listed, complete)) in listed.iter().zip(&complete).enumerate() {

        assert_eq!(edge_visits(complete), 3 * 2 * 184, "update {round}");
        if round != 3 {
            assert!(
                edge_visits(listed) < edge_visits(complete) / 2,
                "update {round}"
            );
        }
        let mut listed = listed.clone();
        listed["visits"] = complete["visits"].clone();
        assert_eq!(&listed, complete, "update {round}");
    }
}

fn edge_updates_with_callbacks() -> Vec<Value> {
    let mut script = EdgeScript::new();
    let mut records = Vec::new();
    let walk = script.walk.clone();
    for round in 0..4u32 {
        script.write(round);
        let mut log = Vec::new();
        let mut count = 0usize;
        let viewers = script.viewers.clone();
        for (index, &viewer) in viewers.iter().enumerate() {
            let other = viewers[(index + 1) % viewers.len()];
            let mut callback = |sim: &mut Simulation,
                                change: vision::MapCellNotification,
                                _: &mut UninitContext<'_>| {
                count += 1;
                let seen = |sim: &Simulation, nested: bool| {
                    json!([
                        change.cell,
                        change.fresh,
                        nested,
                        format!("{:?}", sim.native_allocated_cell_cursor),
                        format!(
                            "{:?}",
                            sim.resolved_terrain
                                .as_ref()
                                .unwrap()
                                .shared_cell_dummy()
                                .snapshot()
                        )
                    ])
                };
                log.push(seen(sim, false));
                notify_cell_change(
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.discovery_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &mut sim.houses,
                    sim.resolved_terrain.as_ref(),
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    change.cell,
                    viewer,
                    change.fresh,
                    UninitContext::default(),
                );
                if count % 3 == 0 {
                    for step in 0..3 {
                        let cell = walk[(count * 37 + step * 61) % walk.len()];
                        reveal_cell(sim, viewer, cell, step == 1);
                        conceal(sim, viewer, walk[(count * 53 + step * 17) % walk.len()]);
                    }
                    fire_reveal(sim, viewer, walk[(count * 29) % walk.len()]);
                }
                for (every, nested) in [(4, viewer), (5, other)] {
                    if count % every == 0 {
                        sim.update_shroud_edges_notifying(
                            nested,
                            UninitContext::default(),
                            &mut |sim, change, _| {
                                log.push(json!([change.cell, change.fresh, true]));
                                notify_cell_change(
                                    sim.object_placement_scope_depth(),
                                    &sim.substrate.occupancy,
                                    &mut sim.substrate.entities,
                                    &mut sim.substrate.discovery_follow_ups,
                                    &sim.interner,
                                    &sim.session,
                                    &mut sim.fog,
                                    &mut sim.houses,
                                    sim.resolved_terrain.as_ref(),
                                    &mut sim.dirty_cells,
                                    &mut sim.power_states,
                                    &sim.trigger_runtime,
                                    change.cell,
                                    nested,
                                    change.fresh,
                                    UninitContext::default(),
                                );
                            },
                        );
                    }
                }
            };
            let ((), calls) = trace_reveal_calls(|| {
                script.sim.update_shroud_edges_notifying(
                    viewer,
                    UninitContext::default(),
                    &mut callback,
                )
            });
            let mut record = edge_update_record(&script.sim, &calls, &script.residents);
            record["visits"] = json!(calls.edge_visits);
            records.push(record);
        }
        records.push(json!(log));
    }
    records
}

#[test]
fn listed_shroud_edge_updates_survive_their_callbacks() {
    crate::sim::vision::VISIT_EVERY_CELL.set(true);
    let complete = edge_updates_with_callbacks();
    crate::sim::vision::VISIT_EVERY_CELL.set(false);
    let listed = edge_updates_with_callbacks();
    let nested = complete
        .iter()
        .filter_map(|record| record.as_array())
        .flatten()
        .filter(|entry| entry[2] == true)
        .count();
    assert!(nested > 0, "the callbacks nest updates");
    for (index, (listed, complete)) in listed.iter().zip(&complete).enumerate() {
        let mut listed = listed.clone();
        if listed.get("visits").is_some() {
            listed["visits"] = complete["visits"].clone();
        }
        assert_eq!(&listed, complete, "record {index}");
    }
}

#[test]
fn a_selected_enemy_aircraft_is_deselected_over_the_players_shroud() {
    let (mut sim, rules, registry, player, enemy_house) = shroud_selection_fixture(true);
    let own = sim
        .spawn_object_with_overlay_registry("HORNET", "Americans", 6, 12, 0, &rules, &registry)
        .unwrap();
    let enemy = sim
        .spawn_object_with_overlay_registry("HORNET", "Russians", 8, 15, 0, &rules, &registry)
        .unwrap();
    let flights = [(own, player, 12), (enemy, enemy_house, 15)];
    let tracks = move_east_selected(&mut sim, &rules, &registry, &flights, 600);
    for (id, track) in [own, enemy].into_iter().zip(tracks) {
        assert!(
            track.selected_over_mapped_ground,
            "{id}: over mapped ground it stays selected"
        );
        assert!(track.reached_shroud, "{id}: it flies into the shroud");
    }
    assert!(
        !selected(&sim, enemy),
        "over the player's shroud it leaves the selection"
    );
    assert!(
        selected(&sim, own),
        "the player's own aircraft stays selected"
    );
}

#[test]
fn a_selected_enemy_infantryman_is_deselected_walking_into_the_players_shroud() {
    let (mut sim, rules, registry, _, enemy_house) = shroud_selection_fixture(true);

    sim.spawn_object_with_overlay_registry("ENGINEER", "Americans", 6, 12, 0, &rules, &registry)
        .unwrap();
    let enemy = sim
        .spawn_object_with_overlay_registry("ENGINEER", "Russians", 8, 15, 0, &rules, &registry)
        .unwrap();
    let [track] = move_east_selected(
        &mut sim,
        &rules,
        &registry,
        &[(enemy, enemy_house, 15)],
        4000,
    )
    .try_into()
    .ok()
    .unwrap();
    assert!(
        track.selected_over_mapped_ground,
        "over mapped ground he stays selected"
    );
    assert!(track.reached_shroud, "he walks into the shroud");
    assert!(
        !selected(&sim, enemy),
        "in the player's shroud he leaves the selection"
    );
}

#[test]
fn a_selected_enemy_jumpjet_is_deselected_over_the_players_shroud() {
    let (mut sim, rules, registry, player, enemy_house) = shroud_selection_fixture(true);
    let own = sim
        .spawn_object_with_overlay_registry("JUMPJET", "Americans", 6, 12, 0, &rules, &registry)
        .unwrap();
    let enemy = sim
        .spawn_object_with_overlay_registry("JUMPJET", "Russians", 8, 15, 0, &rules, &registry)
        .unwrap();
    let flights = [(own, player, 12), (enemy, enemy_house, 15)];
    let tracks = move_east_selected(&mut sim, &rules, &registry, &flights, 600);
    for (id, track) in [own, enemy].into_iter().zip(tracks) {
        assert!(
            track.selected_over_mapped_ground,
            "{id}: over mapped ground it stays selected"
        );
        assert!(track.reached_shroud, "{id}: it flies into the shroud");
    }
    assert!(
        !selected(&sim, enemy),
        "over the player's shroud it leaves the selection"
    );
    assert!(
        selected(&sim, own),
        "the player's own jumpjet stays selected"
    );
}

#[test]
fn a_network_shroud_deselect_probe_leaves_the_shared_dummy_alone() {
    for network in [false, true] {
        let (mut sim, rules, registry, _, _) = shroud_selection_fixture(true);
        if network {
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        }
        let enemy = sim
            .spawn_object_with_overlay_registry("ENGINEER", "Russians", 2, 2, 0, &rules, &registry)
            .unwrap();
        let entity = sim.substrate.entities.get_mut(enemy).unwrap();
        entity.seldom.selection.set_selected_for_test(true);

        entity.position.set_exact_z_leptons_for_test(Some(
            6 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        ));
        let dummy =
            effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy);
        dummy.stamp_coord(7, 9);
        deselect_over_player_shroud(
            &mut sim.substrate.entities,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_outputs,
            sim.resolved_terrain.as_ref(),
            enemy,
            |_, _, _, _, _, _| false,
        );
        let expected = if network { (7, 9) } else { (-1, -1) };
        assert_eq!(dummy.snapshot().coord, expected, "network: {network}");
    }
}

#[test]
fn a_campaign_enemy_jumpjet_is_discovered_flying_over_mapped_ground() {
    use crate::sim::command::{Command, CommandEnvelope};
    let (mut sim, rules, registry, _, enemy_house) = shroud_selection_fixture(false);
    let enemy = sim
        .spawn_object_with_overlay_registry("JUMPJET", "Russians", 30, 15, 0, &rules, &registry)
        .unwrap();
    let discovered = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(enemy)
            .unwrap()
            .seldom
            .discovery
            .discovered_by_current_house()
    };
    assert!(
        !discovered(&sim),
        "put down in the shroud, it is undiscovered"
    );
    let grid = sim.path_grid.clone();
    let order = CommandEnvelope::new(
        enemy_house,
        sim.session.tick(),
        Command::Move {
            entity_id: enemy,
            target_rx: 8,
            target_ry: 15,
        },
    );
    sim.advance_tick(&[order], Some(&rules), grid.as_deref(), Some(&registry), 67);

    let over_shroud = |sim: &Simulation| {
        let entity = sim.substrate.entities.get(enemy).unwrap();
        let terrain = sim.resolved_terrain.as_ref().unwrap();
        crate::sim::vision::point_is_shrouded(
            &sim.fog,
            &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
            sim.session.current_house().unwrap(),
            crate::sim::movement::ground_pose::object_location(entity, Some(terrain)),
        )
    };
    let mut flew_over_shroud = false;
    let mut discovered_in_flight = false;
    for _ in 0..600 {
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&due, Some(&rules), grid.as_deref(), Some(&registry), 67);
        if !discovered(&sim) {
            assert!(
                over_shroud(&sim),
                "over mapped ground it is discovered the same frame"
            );
            flew_over_shroud = true;
            continue;
        }
        let entity = sim.substrate.entities.get(enemy).unwrap();
        discovered_in_flight = crate::sim::movement::air_movement::current_fly_height(
            entity,
            sim.resolved_terrain.as_ref(),
        ) > 0
            && !over_shroud(&sim);
        break;
    }
    assert!(flew_over_shroud, "it flew undiscovered over the shroud");
    assert!(
        discovered_in_flight,
        "the player discovers it in flight over mapped ground"
    );
}

#[test]
fn a_campaign_enemy_walking_onto_mapped_ground_runs_its_discovered_tag_that_frame() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::trigger_runtime::{tag_dispatch_trace_for_test, trigger_local_is_set_for_test};
    let (mut sim, rules, registry, _, enemy_house) = shroud_selection_fixture(false);

    sim.spawn_object_with_overlay_registry("ENGINEER", "Americans", 6, 12, 0, &rules, &registry)
        .unwrap();
    let enemy = sim
        .spawn_object_with_overlay_registry("ENGINEER", "Russians", 30, 15, 0, &rules, &registry)
        .unwrap();
    let map = crate::map::map_file::MapFile::from_bytes(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Basic]\nNewINIFormat=4\n\
         [Triggers]\nFOUND=Russians,<none>,Found,0,1,1,1,0\n\
         [Events]\nFOUND=1,4,0,0\n[Tags]\nTAG=0,Found,FOUND\n\
         [Actions]\nFOUND=1,56,0,16,0,0,0,0,A\n"
            .as_bytes(),
    )
    .unwrap();
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::from_sources(
            &crate::rules::ini_parser::IniFile::empty(),
            &map.ini,
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
        ),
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
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        enemy,
        Some("TAG"),
    );
    let discovered = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(enemy)
            .unwrap()
            .seldom
            .discovery
            .discovered_by_current_house()
    };
    let raised = |sim: &Simulation| {
        tag_dispatch_trace_for_test(&sim.trigger_runtime)
            .iter()
            .filter(|&&(_, kind)| kind == 4)
            .count()
    };
    let local_set = |sim: &Simulation| trigger_local_is_set_for_test(&sim.trigger_runtime, 16);
    assert!(
        !discovered(&sim),
        "put down in the shroud, he is undiscovered"
    );
    let grid = sim.path_grid.clone();
    let order = CommandEnvelope::new(
        enemy_house,
        sim.session.tick(),
        Command::Move {
            entity_id: enemy,
            target_rx: 8,
            target_ry: 15,
        },
    );
    sim.advance_tick(&[order], Some(&rules), grid.as_deref(), Some(&registry), 67);
    let mut discovered_at = None;
    for frame in 0..4000 {
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&due, Some(&rules), grid.as_deref(), Some(&registry), 67);
        match discovered_at {
            Some(at) if frame >= at + 30 => break,
            Some(_) => {}
            None if discovered(&sim) => {
                assert!(local_set(&sim), "the Tag ran in the discovering frame");
                discovered_at = Some(frame);
            }
            None => assert!(!local_set(&sim), "nothing ran before the discovery"),
        }
    }
    assert!(discovered_at.is_some(), "he walked onto mapped ground");
    assert_eq!(raised(&sim), 1, "the discovery raised the Tag once");
}

#[test]
fn a_sight_discovery_runs_the_discovered_tags_create_crate_action() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("Hills.mmx")
    else {
        return;
    };
    let rules = retail.rules;
    let mut sim = Simulation::with_seed(0x143);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    sim.fog.set_width_for_test(32);
    sim.fog.set_height_for_test(32);

    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Campaign);
    for (index, name, human) in [(0, "Americans", true), (1, "French", false)] {
        let owner = sim.interner.intern(name);
        sim.houses.register(HouseState::new(
            owner,
            index,
            Some(owner),
            human,
            10_000,
            10,
        ));
    }
    let player = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(player));
    let enemy = sim
        .spawn_object("GTGCAN", "French", 20, 10, 0, &rules)
        .unwrap();
    let scout = sim
        .spawn_object("E1", "Americans", 4, 10, 0, &rules)
        .unwrap();
    let map = crate::map::map_file::MapFile::from_bytes(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n[Basic]\nNewINIFormat=4\n\
         [Triggers]\nFOUND=French,<none>,Found,0,1,1,1,0\n\
         [Events]\nFOUND=1,4,0,0\n[Tags]\nTAG=0,Found,FOUND\n\
         [Actions]\nFOUND=1,108,0,0,0,0,0,0,A\n[Waypoints]\n0=14014\n"
            .as_bytes(),
    )
    .unwrap();
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::from_sources(
            &crate::rules::ini_parser::IniFile::empty(),
            &map.ini,
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
        ),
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
    sim.session.install_waypoints(&map.waypoints);
    attach_object_trigger_tag(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.trigger_runtime,
        enemy,
        Some("TAG"),
    );
    let crates = |sim: &Simulation| {
        let grid = sim.overlay_grid.as_ref().unwrap();
        (0..32u16)
            .flat_map(|y| (0..32u16).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                grid.cell(x, y).overlay_id.is_some_and(|id| {
                    rules
                        .overlay_registry()
                        .flags(id)
                        .is_some_and(|flags| flags.crate_type)
                })
            })
            .count()
    };
    assert!(!techno_discovered_by_viewer(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        enemy,
        player
    ));

    let entity = sim.substrate.entities.get_mut(scout).unwrap();
    entity.position.set_rx_for_test(16);
    refresh_object_sight(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        scout,
        &rules,
        0,
        &mut FrameEffects::default(),
    );
    assert!(techno_discovered_by_viewer(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        enemy,
        player
    ));

    assert_eq!(crates(&sim), 0);
    sim.apply_world_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(crates(&sim), 1, "the Discovered Tag's crate");
}

fn shroud_selection_fixture(
    skirmish: bool,
) -> (
    Simulation,
    crate::rules::ruleset::RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    crate::sim::intern::InternedId,
    crate::sim::intern::InternedId,
) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules("");
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(skirmish),
    );
    sim.session.game_options_mut_for_test().short_game = false;
    for (side, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let house = sim.interner.intern(name);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house, side as u8, None, true, 0, 10,
            ));
    }
    let player = sim.interner.get("Americans").unwrap();
    let enemy = sim.interner.get("Russians").unwrap();
    sim.session.set_current_house_for_test(Some(player));
    *sim.fog = FogState::new(33, 33);
    sim.fog.ensure_viewer(player);

    let config = sight_reveal_config(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.houses,
        &rules,
    );
    for final_pass in [false, true] {
        let _ = sim.reveal_area(
            &[player],
            (6, 12),
            0,
            12,
            None,
            final_pass,
            &config,
            UninitContext::default(),
            crate::sim::vision::MapRevealProjection::Transient,
            Some(player),
        );
    }
    (sim, rules, registry, player, enemy)
}

fn selected(sim: &Simulation, id: u64) -> bool {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .seldom
        .selection
        .is_selected()
}

struct EastTrack {

    selected_over_mapped_ground: bool,

    reached_shroud: bool,
}

fn move_east_selected(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    flights: &[(u64, crate::sim::intern::InternedId, u16)],
    frames: u32,
) -> Vec<EastTrack> {
    use crate::sim::command::{Command, CommandEnvelope};
    for &(id, ..) in flights {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .selection
            .set_selected_for_test(true);
    }
    let orders: Vec<_> = flights
        .iter()
        .map(|&(id, owner, row)| {
            CommandEnvelope::new(
                owner,
                sim.session.tick(),
                Command::Move {
                    entity_id: id,
                    target_rx: 30,
                    target_ry: row,
                },
            )
        })
        .collect();
    let grid = sim.path_grid.clone();
    sim.advance_tick(&orders, Some(rules), grid.as_deref(), Some(registry), 67);
    let mut tracks: Vec<_> = flights
        .iter()
        .map(|_| EastTrack {
            selected_over_mapped_ground: true,
            reached_shroud: false,
        })
        .collect();
    let mut over_mapped = vec![false; flights.len()];
    for _ in 0..frames {
        if tracks.iter().all(|track| track.reached_shroud) {
            break;
        }
        let due = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&due, Some(rules), grid.as_deref(), Some(registry), 67);
        for (index, &(id, ..)) in flights.iter().enumerate() {
            let rx = sim.substrate.entities.get(id).unwrap().position.rx();
            if (10..=14).contains(&rx) {
                over_mapped[index] = true;
                tracks[index].selected_over_mapped_ground &= selected(sim, id);
            }
            tracks[index].reached_shroud |= rx >= 24;
        }
    }
    for (track, seen) in tracks.iter_mut().zip(over_mapped) {
        track.selected_over_mapped_ground &= seen;
    }
    tracks
}

#[test]
fn initial_house_sight_pending_survives_snapshot_and_current_house_change() {
    use crate::sim::snapshot::GameSnapshot;
    let mut sim = Simulation::new();
    let player = sim.interner.intern("Player");
    let other = sim.interner.intern("Other");
    for owner in [player, other] {
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
    }
    sim.session.set_current_house_for_test(Some(player));
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    for consumed in [false, true] {
        if consumed {
            update_initial_house_sight(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                player,
                UninitContext::default(),
            );
        }
        let before = sim.state_hash();
        let bytes = GameSnapshot::save(&sim, 0, 0, "initial-house-sight", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        assert_eq!(restored.state_hash(), before);
        assert_eq!(
            restored.houses[&player].initial_sight_refresh_pending(),
            !consumed
        );
        assert!(restored.houses[&other].initial_sight_refresh_pending());
        update_initial_house_sight(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.path_grid,
            &restored.resolved_terrain,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            other,
            UninitContext::default(),
        );
        assert_eq!(
            restored.state_hash(),
            before,
            "nonlocal House cannot consume its flag"
        );
        update_initial_house_sight(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.path_grid,
            &restored.resolved_terrain,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            player,
            UninitContext::default(),
        );
        if !consumed {
            assert_ne!(restored.state_hash(), before, "pending flag is hashed");
        }
        restored.session.set_current_house_for_test(Some(other));
        update_initial_house_sight(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.path_grid,
            &restored.resolved_terrain,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            other,
            UninitContext::default(),
        );
        assert!(!restored.houses[&other].initial_sight_refresh_pending());
        let after = restored.state_hash();
        update_initial_house_sight(
            restored.playfield_bounds(),
            restored.playfield_size_height(),
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &restored.interner,
            &restored.session,
            &mut restored.fog,
            &restored.house_alliances,
            &mut restored.houses,
            &restored.reveal_viewers,
            &restored.path_grid,
            &restored.resolved_terrain,
            &mut restored.dirty_cells,
            &mut restored.power_states,
            &restored.trigger_runtime,
            other,
            UninitContext::default(),
        );
        assert_eq!(restored.state_hash(), after, "repeat is inert");
    }
}

#[test]
fn a_rejected_owner_still_enters_the_client_map_once() {
    use crate::rules::ini_parser::IniFile;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[General]\n[VehicleTypes]\n0=TANK\n[InfantryTypes]\n[BuildingTypes]\n\
         [AircraftTypes]\n[TANK]\nStrength=300\nSight=6\n",
    ))
    .expect("rejected-owner fixture rules");
    let mut sim = Simulation::with_seed(7);
    let player = sim.interner.intern("Player");
    let enemy = sim.interner.intern("Enemy");
    sim.session.set_current_house_for_test(Some(player));
    for (owner, human) in [(player, true), (enemy, false)] {
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
    }
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    *sim.fog = crate::sim::vision::FogState::new(32, 32);
    let id = sim
        .spawn_object("TANK", "Enemy", 8, 8, 0, &rules)
        .expect("the computer house's tank");
    let ((), trace) = trace_reveal_calls(|| {
        reveal_uncached_object_sight(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            id,
            false,
            false,
            None,
            UninitContext::new(&rules),
        );
    });
    assert_eq!(trace.map_calls, 1, "the rejected call still happens");
    assert!(trace.notifications.is_empty(), "and writes no cell");
    assert!(
        !sim.fog.is_cell_visible(player, 8, 8),
        "a computer house opens no client map"
    );
}

fn arrival_scene() -> (
    Simulation,
    crate::rules::ruleset::RuleSet,
    InternedId,
    u64,
    u64,
) {
    use crate::rules::ini_parser::IniFile;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[General]\n[VehicleTypes]\n0=TANK\n[InfantryTypes]\n[BuildingTypes]\n\
         [AircraftTypes]\n[TANK]\nStrength=300\nSight=6\n",
    ))
    .expect("arrival fixture rules");
    let mut sim = Simulation::with_seed(7);
    let player = sim.interner.intern("Player");
    let enemy = sim.interner.intern("Enemy");
    sim.session.set_current_house_for_test(Some(player));
    for (owner, human) in [(player, true), (enemy, false)] {
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
    }
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    *sim.fog = crate::sim::vision::FogState::new(32, 32);
    let theirs = sim
        .spawn_object("TANK", "Enemy", 8, 8, 0, &rules)
        .expect("the computer house's tank");
    let ours = sim
        .spawn_object("TANK", "Player", 20, 20, 0, &rules)
        .expect("the player's tank");
    (sim, rules, player, theirs, ours)
}

#[test]
fn an_arrival_reads_the_reveal_settings_once() {
    let (mut sim, rules, _, theirs, ours) = arrival_scene();
    for id in [theirs, ours] {
        let ((), trace) = trace_reveal_calls(|| {
            refresh_object_sight(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                sim.resolved_terrain.as_ref(),
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                &rules,
                0,
                &mut FrameEffects::default(),
            );
        });
        assert_eq!(trace.settings_reads, 1);
    }
}

#[test]
fn an_arrival_derives_a_footprint_only_for_an_admitting_map() {
    let (mut sim, rules, player, theirs, ours) = arrival_scene();
    for (id, footprints) in [(theirs, 0), (ours, 1)] {
        let ((), trace) = trace_reveal_calls(|| {
            refresh_object_sight(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                sim.resolved_terrain.as_ref(),
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                &rules,
                0,
                &mut FrameEffects::default(),
            );
        });
        assert_eq!(trace.footprints, footprints);
        let source = sim.fog.source_sight(id, player).expect("a published cache");
        assert!(source.latched);
        assert_eq!(source.radius, 6);
    }
    assert!(!sim.fog.is_cell_visible(player, 8, 8));
    assert!(sim.fog.is_cell_visible(player, 20, 20));
}
