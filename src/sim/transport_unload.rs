use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::is_carryall;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::ares_tunnel_type;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::retask::queue_order_mission;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::bump_crush;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_mark::foot_pick_up;
use crate::sim::movement::foot_mark::foot_place_down;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotion::power::locomotor_power_off;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::passenger::{
    DepartureFailure, DepartureRoute, depart_cargo_head, exit_cell_position,
    reveal_unloaded_passenger,
};
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::passability::LandType;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{FrameEffects, PlacementEvidence, SimSoundEvent, Simulation};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::{dir_from_facing16, round_facing16_to_8};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct UnloadKeep {
    count: u32,
}

impl UnloadKeep {

    pub(crate) const fn count(self) -> u32 {
        self.count
    }
}

const fn opposite_octant(octant: usize) -> usize {
    (octant + 4) & 7
}

const STATE_PICK_EXIT: u32 = 0;
const STATE_TURNING: u32 = 1;
const STATE_EJECT: u32 = 3;
const STATE_DONE: u32 = 4;

const AIR_STATE_CHECK_LANDED: u32 = 0;
const AIR_STATE_WAIT_STOP: u32 = 2;
const AIR_STATE_EJECT: u32 = 3;
const AIR_STATE_RESET: u32 = 4;

const WAIT_MOVING_FRAMES: i32 = 10;

fn unload_epilogue(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    rules: &RuleSet,
    id: u64,
) -> i32 {
    Simulation::mission_rate_epilogue_for(scenario_rng, substrate, rules, id, MissionType::Unload)
}

pub(crate) fn is_vehicle_transport_type(
    interner: &StringInterner,
    entity: &GameEntity,
    rules: &RuleSet,
) -> bool {
    interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|obj| obj.passengers > 0)
}

fn cell_from(base: (u16, u16), delta: (i32, i32)) -> Option<(u16, u16)> {
    let x = i32::from(base.0) + delta.0;
    let y = i32::from(base.1) + delta.1;
    (x >= 0 && y >= 0 && x <= i32::from(u16::MAX) && y <= i32::from(u16::MAX))
        .then_some((x as u16, y as u16))
}

fn object_cell_height(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    object: &GameEntity,
) -> i32 {
    resolved_terrain.map_or(0, |terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        crate::sim::movement::ground_pose::query_object_cell_height(
            &cells,
            crate::sim::movement::ground_pose::position_world_coord(&object.position),
            object.on_bridge(),
        )
    })
}

fn cell_level_or(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
    fallback: u8,
) -> u8 {
    terrain_cell_level(terrain, cell.0, cell.1).unwrap_or(fallback)
}

fn cell_has_structural_bridge(
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> bool {
    path_grid
        .and_then(|grid| grid.cell(cell.0, cell.1))
        .is_some_and(|c| c.has_structural_bridge())
        || resolved_terrain
            .and_then(|terrain| terrain.cell(cell.0, cell.1))
            .is_some_and(|c| c.bridge_facts.has_structural_bridge())
}

fn octant_cell_open(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
    transport_owner: crate::sim::intern::InternedId,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let native = cells.lookup((cell.0 as i16, cell.1 as i16));
    if terrain
        .land_speed_costs(cells.land_type(native))
        .cost_for_speed_type(SpeedType::Foot)
        .is_some_and(|cost| cost.is_zero())
    {
        return false;
    }
    let raw = raw_occupation.bits_at(
        crate::sim::occupancy::RawCellKey::from_native(terrain, native),
        MovementLayer::Ground,
    );
    if raw & 0xE0 != 0 || raw & 0x1F == 0x1F {
        return false;
    }
    nearest_cell_object(occupancy, entities, cell, MovementLayer::Ground, None)
        .and_then(|id| entities.get(id))
        .is_none_or(|object| alliances.is_allied(interner, transport_owner, object.owner()))
}

fn pick_exit_octant(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    entity: &GameEntity,
) -> Option<((u16, u16), usize)> {
    let owner = entity.owner();
    let base = (entity.position.rx(), entity.position.ry());

    let facing16 = entity.body_facing_current(binary_frame);
    let rear16 = facing16.wrapping_add(0x7FFF);
    let rear8 = i32::from(round_facing16_to_8(rear16) as i8);

    let mut best_score: i32 = -1;
    let mut best_octant: usize = 0;
    for (octant, &delta) in DIRECTION_DELTAS.iter().enumerate() {
        let open = cell_from(base, delta).is_some_and(|cell| {
            octant_cell_open(
                occupancy,
                raw_occupation,
                entities,
                interner,
                alliances,
                terrain,
                cell,
                owner,
            )
        });
        let mut score: i32 = if open { 0x80 } else { -0x80 };
        let dir8 = i32::from(((octant as u32) << 5) as u8 as i8);
        score -= (dir8 - rear8).abs();
        if octant == 4 {
            score -= 100;
        }
        if best_score == -1 || best_score < score {
            best_score = score;
            best_octant = octant;
        }
    }
    if best_score <= 0 {
        return None;
    }
    let cell = cell_from(base, DIRECTION_DELTAS[best_octant])?;
    Some((cell, opposite_octant(best_octant)))
}

fn passenger_can_enter(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    passenger_id: u64,
    cell: (u16, u16),
    args: InfantryEntryArgs,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
        .lookup((cell.0 as i16, cell.1 as i16));
    foot_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        passenger_id,
        cell,
        args,
        rules,
    )
    .is_ok_and(|code| code == 0)
}

fn queue_guard(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

enum EjectOutcome {

    Placed,

    Failed,
}

fn eject_head_passenger(
    sim: &mut Simulation,
    rules: &RuleSet,
    transport_id: u64,
    effects: &mut FrameEffects<'_>,
) -> EjectOutcome {
    match depart_cargo_head(
        sim,
        rules,
        transport_id,
        DepartureRoute::Vehicle,
        |sim, pax_id, effects| {
            let now = sim.session.binary_frame();
            let (base, facing16, transport_z, height, leave_sound) = {
                let transport = sim
                    .substrate
                    .entities
                    .get(transport_id)
                    .expect("transport resolved before the head pop");
                let obj = sim.object_type(transport.type_ref(), rules);

                let height = object_cell_height(sim.resolved_terrain.as_ref(), transport);
                (
                    (transport.position.rx(), transport.position.ry()),

                    transport.body_facing_current(now),
                    transport.position.z(),
                    height,
                    obj.and_then(|o| o.leave_transport_sound.as_deref())
                        .map(|sound| rules.sound_name(sound)),
                )
            };
            let Some(passenger_snapshot) = sim.substrate.entities.get(pax_id) else {

                return Err(DepartureFailure::MissingPassenger);
            };
            let passenger_is_infantry = passenger_snapshot.category() == EntityCategory::Infantry;

            let start = usize::from(dir_from_facing16(facing16.wrapping_add(0x7FFF)));
            let mut strict_pass = true;
            let mut i: usize = 0;

            type Placement = ((u16, u16), Option<(u16, u16)>, usize);
            let mut placement: Option<Placement> = None;
            while i < 8 {
                let octant = (start + i) & 7;
                let exit_cell = cell_from(base, DIRECTION_DELTAS[octant]);
                let beyond_cell =
                    exit_cell.and_then(|cell| cell_from(cell, DIRECTION_DELTAS[octant]));

                let args = InfantryEntryArgs {
                    direction: octant as i32,
                    height,
                    previous_cell: None,
                };
                let beyond_ok = beyond_cell.is_some_and(|cell| {
                    passenger_can_enter(
                        sim.playfield_bounds(),
                        sim.object_placement_scope_depth(),
                        &sim.substrate.occupancy,
                        &sim.substrate.raw_cell_occupation,
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.fog,
                        &sim.house_alliances,
                        &sim.team_script_vm,
                        &sim.houses,
                        sim.resolved_terrain.as_ref(),
                        sim.overlay_grid.as_ref(),
                        &sim.ares_firestorm,
                        rules,
                        pax_id,
                        cell,
                        args,
                    )
                });
                let adjacent_ok = exit_cell.is_some_and(|cell| {
                    passenger_can_enter(
                        sim.playfield_bounds(),
                        sim.object_placement_scope_depth(),
                        &sim.substrate.occupancy,
                        &sim.substrate.raw_cell_occupation,
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.fog,
                        &sim.house_alliances,
                        &sim.team_script_vm,
                        &sim.houses,
                        sim.resolved_terrain.as_ref(),
                        sim.overlay_grid.as_ref(),
                        &sim.ares_firestorm,
                        rules,
                        pax_id,
                        cell,
                        args,
                    )
                });
                let accept = adjacent_ok && (beyond_ok || !strict_pass);
                if !accept {
                    if strict_pass && i == 7 {
                        strict_pass = false;
                        i = 1;
                    } else {
                        i += 1;
                    }
                    continue;
                }

                let exit = exit_cell.expect("an accepted exit exists");
                if cell_has_structural_bridge(
                    sim.path_grid.as_deref(),
                    sim.resolved_terrain.as_ref(),
                    exit,
                ) {
                    i += 1;
                    continue;
                }
                placement = Some((exit, beyond_cell.filter(|_| strict_pass), octant));
                break;
            }

            let Some((exit, strict_beyond, octant)) = placement else {
                return Err(DepartureFailure::Placement);
            };

            let (place_cell, sub_cell) = if passenger_is_infantry {

                let spot = bump_crush::pick_infantry_sublocation(
                    sim.resolved_terrain.as_ref(),
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    rules,
                    &sim.interner,
                    &mut sim.scenario_rng,
                    DriveCoord::cell(exit.0, exit.1, 0),
                )
                .map(|(spot, _)| spot);
                (exit, spot)
            } else {
                let passenger = sim
                    .substrate
                    .entities
                    .get(pax_id)
                    .expect("passenger resolved above");

                let cell = sim
                    .object_type(passenger.type_ref(), rules)
                    .and_then(|object| {
                        nearby_passable_cell(
                            sim.playfield_bounds(),
                            sim.playfield_size_height(),
                            &sim.substrate.occupancy,
                            &sim.substrate.raw_cell_occupation,
                            &sim.substrate.entities,
                            &sim.terrain_objects,
                            sim.zone_grid.as_ref(),
                            sim.path_grid.as_deref(),
                            sim.resolved_terrain.as_ref(),
                            sim.overlay_grid.as_ref(),
                            sim.session.binary_frame(),
                            (i32::from(exit.0), i32::from(exit.1)),
                            NearbyArgs::plain(
                                PassabilityArgs {
                                    speed_type: object.speed_type,
                                    required_zone_id: None,
                                    movement_zone: MovementZone::Normal,
                                    bridge_aware_zone: false,
                                },
                                NearbyFootprint::SINGLE,
                            ),
                        )
                    })
                    .unwrap_or(exit);
                (cell, None)
            };
            if passenger_is_infantry && sub_cell.is_none() {
                return Err(DepartureFailure::Placement);
            }

            let dest = strict_beyond.unwrap_or(place_cell);

            if let Some(passenger) = sim.substrate.entities.get_mut(pax_id) {
                match sub_cell {
                    Some(spot) => passenger.seldom.sub_cell.hold(spot),
                    None => passenger.seldom.sub_cell.release(),
                }
                if let Some(loco) = passenger.locomotor.as_mut() {
                    loco.store_ground_layer(false);
                }
            }
            let z = cell_level_or(sim.resolved_terrain.as_ref(), place_cell, transport_z);

            let position = exit_cell_position(
                &sim.substrate.entities,
                pax_id,
                place_cell.0,
                place_cell.1,
                z,
            );
            reveal_unloaded_passenger(
                sim,
                rules,
                transport_id,
                pax_id,
                position,
                PlacementEvidence::MarkSucceeded,
                Some((octant as u8) << 5),
                effects,
            )?;

            let leaves_other_houses_open_transport = {
                let transport = sim
                    .substrate
                    .entities
                    .get(transport_id)
                    .expect("transport resolved before the head pop");
                sim.object_type(transport.type_ref(), rules)
                    .is_some_and(|object| object.open_topped)
                    && sim
                        .substrate
                        .entities
                        .get(pax_id)
                        .is_some_and(|passenger| passenger.owner() != transport.owner())
            };
            if leaves_other_houses_open_transport
                && let Err(cause) = sim.assign_target_represented(pax_id, None, rules, effects)
            {
                log::warn!("Unload target {pax_id}: {cause}");
            }

            if let Some(passenger) = sim.substrate.entities.get_mut(pax_id) {
                passenger.passenger_role_mut().clear_transporter();
            }
            queue_order_mission(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                pax_id,
                MissionType::Move,
                rules,
            );

            let dest = if rules.ares_form() {
                if sim
                    .substrate
                    .entities
                    .get(pax_id)
                    .is_some_and(|passenger| passenger.deactivated.is_offline())
                {
                    locomotor_power_off(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.lifecycle_test_events,
                        &sim.team_script_vm,
                        &sim.houses,
                        sim.zone_grid.as_ref(),
                        sim.path_grid.as_deref(),
                        &sim.resolved_terrain,
                        sim.overlay_grid.as_ref(),
                        pax_id,
                        rules,
                    );
                    sim.apply_call_follow_ups(rules, effects);
                }
                let powered = sim.substrate.entities.get(pax_id).and_then(|passenger| {
                    let cells = sim
                        .resolved_terrain
                        .as_ref()
                        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                    crate::sim::movement::motion_query::is_powered(passenger, cells.as_ref())
                });
                if powered == Some(false) {
                    place_cell
                } else {
                    dest
                }
            } else {
                dest
            };
            if let Err(cause) = sim.assign_destination_represented(
                pax_id,
                Some(crate::sim::components::NavTargetRef::cell(dest.0, dest.1)),
                rules,
                effects,
            ) {
                log::warn!("Unload destination {pax_id}: {cause}");
            }

            if let Some(team) = sim.team_script_vm.team_of(transport_id) {
                sim.team_add_member(team, pax_id, false, rules, effects);
            }

            if let Some(sound_id) = leave_sound {
                let coordinate = crate::sim::movement::ground_pose::object_location(
                    sim.substrate
                        .entities
                        .get(transport_id)
                        .expect("transport resolved before the head pop"),
                    sim.resolved_terrain.as_ref(),
                );
                sim.sound_events.emit(SimSoundEvent::VocAtCoord {
                    sound_id,
                    coordinate,
                    flags: 0,
                });
            }
            Ok(())
        },
        effects,
    ) {
        Ok(()) => EjectOutcome::Placed,
        Err(_) => EjectOutcome::Failed,
    }
}

pub(crate) fn building_mission_unload_absorber(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let now = sim.session.binary_frame();
    let Some((base, facing16, building_owner, extra_power, height)) =
        sim.substrate.entities.get(id).and_then(|building| {
            let object = sim.object_type(building.type_ref(), rules)?;

            let base = (building.position.rx(), building.position.ry());
            let height = object_cell_height(sim.resolved_terrain.as_ref(), building);
            Some((
                base,
                building.body_facing_current(now),
                building.owner(),

                object.extra_power.output() > 0,
                height,
            ))
        })
    else {
        return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
    };

    let _ = depart_cargo_head(
        sim,
        rules,
        id,
        DepartureRoute::Absorber,
        |sim, passenger_id, effects| {
            let Some(passenger_category) = sim
                .substrate
                .entities
                .get(passenger_id)
                .map(|passenger| passenger.category())
            else {
                return Err(DepartureFailure::MissingPassenger);
            };
            if passenger_category != EntityCategory::Infantry {
                return Err(DepartureFailure::Placement);
            }
            let start = usize::from(dir_from_facing16(facing16.wrapping_add(0x7FFF)));
            let mut strict_pass = true;
            let mut index = 0usize;
            let mut placement = None;
            while index < 8 {
                let octant = (start + index) & 7;
                let adjacent = cell_from(base, DIRECTION_DELTAS[octant]);
                let beyond = adjacent.and_then(|cell| cell_from(cell, DIRECTION_DELTAS[octant]));
                let args = InfantryEntryArgs {
                    direction: octant as i32,
                    height,
                    previous_cell: None,
                };
                let accepts = if strict_pass {

                    let beyond_open = beyond.is_some_and(|cell| {
                        passenger_can_enter(
                            sim.playfield_bounds(),
                            sim.object_placement_scope_depth(),
                            &sim.substrate.occupancy,
                            &sim.substrate.raw_cell_occupation,
                            &sim.substrate.entities,
                            &sim.interner,
                            &sim.terrain_objects,
                            &sim.session,
                            &sim.debug_tools,
                            &sim.fog,
                            &sim.house_alliances,
                            &sim.team_script_vm,
                            &sim.houses,
                            sim.resolved_terrain.as_ref(),
                            sim.overlay_grid.as_ref(),
                            &sim.ares_firestorm,
                            rules,
                            passenger_id,
                            cell,
                            args,
                        )
                    });
                    beyond_open
                        && adjacent.is_some_and(|cell| {
                            passenger_can_enter(
                                sim.playfield_bounds(),
                                sim.object_placement_scope_depth(),
                                &sim.substrate.occupancy,
                                &sim.substrate.raw_cell_occupation,
                                &sim.substrate.entities,
                                &sim.interner,
                                &sim.terrain_objects,
                                &sim.session,
                                &sim.debug_tools,
                                &sim.fog,
                                &sim.house_alliances,
                                &sim.team_script_vm,
                                &sim.houses,
                                sim.resolved_terrain.as_ref(),
                                sim.overlay_grid.as_ref(),
                                &sim.ares_firestorm,
                                rules,
                                passenger_id,
                                cell,
                                args,
                            )
                        })
                } else {
                    adjacent.is_some_and(|cell| {
                        passenger_can_enter(
                            sim.playfield_bounds(),
                            sim.object_placement_scope_depth(),
                            &sim.substrate.occupancy,
                            &sim.substrate.raw_cell_occupation,
                            &sim.substrate.entities,
                            &sim.interner,
                            &sim.terrain_objects,
                            &sim.session,
                            &sim.debug_tools,
                            &sim.fog,
                            &sim.house_alliances,
                            &sim.team_script_vm,
                            &sim.houses,
                            sim.resolved_terrain.as_ref(),
                            sim.overlay_grid.as_ref(),
                            &sim.ares_firestorm,
                            rules,
                            passenger_id,
                            cell,
                            args,
                        )
                    })
                };
                if !accepts {
                    if strict_pass && index == 7 {
                        strict_pass = false;
                        index = 1;
                    } else {
                        index += 1;
                    }
                    continue;
                }
                let adjacent = adjacent.expect("accepted adjacent cell exists");

                if cell_has_structural_bridge(
                    sim.path_grid.as_deref(),
                    sim.resolved_terrain.as_ref(),
                    adjacent,
                ) {
                    index += 1;
                    continue;
                }
                let strict_beyond = if strict_pass { beyond } else { None };
                placement = Some((adjacent, strict_beyond, octant));
                break;
            }
            let Some((adjacent, strict_beyond, octant)) = placement else {
                return Err(DepartureFailure::Placement);
            };

            let Some((sub_cell, _)) = bump_crush::pick_infantry_sublocation(
                sim.resolved_terrain.as_ref(),
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                rules,
                &sim.interner,
                &mut sim.scenario_rng,
                DriveCoord::cell(adjacent.0, adjacent.1, 0),
            ) else {
                return Err(DepartureFailure::Placement);
            };
            let destination = strict_beyond.unwrap_or(adjacent);
            if let Some(passenger) = sim.substrate.entities.get_mut(passenger_id) {
                passenger.seldom.sub_cell.hold(sub_cell);
                if let Some(locomotor) = passenger.locomotor.as_mut() {
                    locomotor.store_ground_layer(false);
                }
            }
            let fallback_z = sim
                .substrate
                .entities
                .get(id)
                .map_or(0, |building| building.position.z());
            let z = cell_level_or(sim.resolved_terrain.as_ref(), adjacent, fallback_z);

            let position = exit_cell_position(
                &sim.substrate.entities,
                passenger_id,
                adjacent.0,
                adjacent.1,
                z,
            );
            reveal_unloaded_passenger(
                sim,
                rules,
                id,
                passenger_id,
                position,
                PlacementEvidence::MarkSucceeded,
                Some((octant as u8) << 5),
                effects,
            )?;

            if let Some(sound) = rules.general.leave_bio_reactor_sound.as_ref() {
                let coordinate = sim.substrate.entities.get(id).map(|building| {
                    crate::sim::movement::ground_pose::object_get_coords(
                        building,
                        sim.resolved_terrain.as_ref(),
                    )
                });
                if let Some(coordinate) = coordinate {
                    sim.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                        rules.sound_name(sound),
                        crate::sim::anim_class::AnimWorldCoord {
                            x: coordinate.x,
                            y: coordinate.y,
                            z: coordinate.z,
                        },
                    ));
                }
            }
            Simulation::clear_human_absorber_seek_on_unload(
                &mut sim.substrate,
                &sim.houses,
                passenger_id,
            );
            Simulation::restore_absorbed_infantry_tracking(
                &mut sim.substrate,
                &mut sim.houses,
                passenger_id,
            );

            queue_order_mission(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                passenger_id,
                MissionType::Move,
                rules,
            );
            if let Err(cause) = sim.assign_destination_represented(
                passenger_id,
                Some(crate::sim::components::NavTargetRef::cell(
                    destination.0,
                    destination.1,
                )),
                rules,
                effects,
            ) {
                log::warn!("Building Unload destination {passenger_id}: {cause}");
            }
            if extra_power {
                Simulation::invalidate_house_power(
                    &sim.houses,
                    &mut sim.power_states,
                    building_owner,
                    false,
                );
            }
            Ok(())
        },
        effects,
    );
    unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
}

pub(crate) fn ares_tunnel_mission_unload(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> Option<i32> {
    let tunnel = ares_tunnel_type(&sim.substrate.entities, &sim.interner, id, rules)?;
    let owner = sim.substrate.entities.get(id)?.owner();
    let member = *sim.ares_tunnels.members(owner, tunnel).last()?;
    ares_tunnel_unload_one(sim, rules, id, owner, tunnel, member, effects);
    Some(unload_epilogue(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
    ))
}

fn ares_tunnel_unload_one(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    owner: crate::sim::intern::InternedId,
    tunnel: usize,
    member: u64,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let now = sim.session.binary_frame();
    let Some((base, facing16, height, fallback_z, sound, coords)) =
        sim.substrate.entities.get(id).and_then(|building| {
            let object = sim.object_type(building.type_ref(), rules)?;
            Some((
                (building.position.rx(), building.position.ry()),
                building.body_facing_current(now),
                object_cell_height(sim.resolved_terrain.as_ref(), building),
                building.position.z(),
                object
                    .leave_transport_sound
                    .as_deref()
                    .map(|sound| rules.sound_name(sound)),
                crate::sim::movement::ground_pose::object_get_coords(
                    building,
                    sim.resolved_terrain.as_ref(),
                ),
            ))
        })
    else {
        return false;
    };
    let Some((category, speed_type)) = sim.substrate.entities.get(member).and_then(|foot| {
        Some((
            foot.category(),
            sim.object_type(foot.type_ref(), rules)?.speed_type,
        ))
    }) else {
        return false;
    };
    let start = usize::from(dir_from_facing16(facing16.wrapping_add(0x8000)));
    let mut need_far = true;
    for step in 0..16 {
        let dir = (start + step) & 7;
        let near = cell_from(base, DIRECTION_DELTAS[dir]);
        let far = near.and_then(|cell| cell_from(cell, DIRECTION_DELTAS[dir]));
        let args = InfantryEntryArgs {
            direction: dir as i32,
            height,
            previous_cell: None,
        };
        let near_open = near.is_some_and(|cell| {
            passenger_can_enter(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                rules,
                member,
                cell,
                args,
            )
        });
        let far_open = far.is_some_and(|cell| {
            passenger_can_enter(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                rules,
                member,
                cell,
                args,
            )
        });
        if let Some(near) = near
            && near_open
            && (!need_far || far_open)
            && !cell_has_structural_bridge(
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                near,
            )
        {
            let cell = if category == EntityCategory::Infantry {
                let Some((sub_cell, _)) = bump_crush::pick_infantry_sublocation(
                    sim.resolved_terrain.as_ref(),
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    rules,
                    &sim.interner,
                    &mut sim.scenario_rng,
                    DriveCoord::cell(near.0, near.1, 0),
                ) else {
                    return false;
                };
                if let Some(foot) = sim.substrate.entities.get_mut(member) {
                    foot.seldom.sub_cell.hold(sub_cell);
                    if let Some(locomotor) = foot.locomotor.as_mut() {
                        locomotor.store_ground_layer(false);
                    }
                }
                near
            } else {
                let passability = PassabilityArgs {
                    speed_type,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                };
                let Some(found) = nearby_passable_cell(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.terrain_objects,
                    sim.zone_grid.as_ref(),
                    sim.path_grid.as_deref(),
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    sim.session.binary_frame(),
                    (i32::from(near.0), i32::from(near.1)),
                    NearbyArgs::plain(passability, NearbyFootprint::SINGLE),
                ) else {
                    return false;
                };
                found
            };
            let z = cell_level_or(sim.resolved_terrain.as_ref(), cell, fallback_z);
            let position = exit_cell_position(&sim.substrate.entities, member, cell.0, cell.1, z);
            let outcome = sim.try_reveal_entity_with_context(
                member,
                crate::sim::world::RevealRequest {
                    position,
                    placement: PlacementEvidence::MarkSucceeded,
                    logic_eligible: true,
                },
                crate::sim::world::UninitContext::new(rules)
                    .with_effects(effects)
                    .with_unlimbo_facing(Some((dir as u8) << 5)),
            );
            if !matches!(outcome, crate::sim::world::RevealOutcome::Revealed { .. }) {
                return false;
            }
            sim.ares_tunnels.pop(owner, tunnel);
            if let Some(sound) = sound {
                sim.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                    sound,
                    crate::sim::anim_class::AnimWorldCoord {
                        x: coords.x,
                        y: coords.y,
                        z: coords.z,
                    },
                ));
            }
            let destination = if need_far { far.unwrap_or(near) } else { near };
            queue_order_mission(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                member,
                MissionType::Move,
                rules,
            );
            if let Err(cause) = sim.assign_destination_represented(
                member,
                Some(crate::sim::components::NavTargetRef::cell(
                    destination.0,
                    destination.1,
                )),
                rules,
                effects,
            ) {
                log::warn!("Tunnel unload destination {member}: {cause}");
            }
            return true;
        }
        need_far = step != 7 && need_far;
    }
    false
}

pub(crate) fn unit_mission_unload(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let now = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get(id) else {
        return unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id);
    };
    match entity.mission.handler_state() {
        STATE_PICK_EXIT => {

            if crate::sim::movement::motion_query::is_moving(entity) == Some(true) {
                return WAIT_MOVING_FRAMES;
            }

            let on_water = sim
                .resolved_terrain
                .as_ref()
                .and_then(|terrain| terrain.cell(entity.position.rx(), entity.position.ry()))
                .is_some_and(|cell| cell.land_type == LandType::Water.as_index());
            if entity.navigation.nav_com().is_none() && on_water {

                let seed = (
                    i32::from(entity.position.rx()),
                    i32::from(entity.position.ry()),
                );
                let wheel_land = PassabilityArgs {
                    speed_type: SpeedType::Wheel,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                };
                let cell = nearby_passable_cell(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.terrain_objects,
                    sim.zone_grid.as_ref(),
                    sim.path_grid.as_deref(),
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    sim.session.binary_frame(),
                    seed,
                    NearbyArgs::plain(wheel_land, NearbyFootprint::SINGLE),
                )
                .unwrap_or((0, 0));
                if let Some(terrain) = sim.resolved_terrain.as_ref() {

                    terrain.native_cell_identity((cell.0 as i16, cell.1 as i16));
                }

                if let Err(cause) = sim.assign_destination_represented(
                    id,
                    Some(crate::sim::components::NavTargetRef::cell(cell.0, cell.1)),
                    rules,
                    effects,
                ) {
                    log::warn!("Unload destination {id}: {cause}");
                }
                return WAIT_MOVING_FRAMES;
            }
            let cargo = entity.passenger_role().passenger_count();
            let pick = pick_exit_octant(
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.house_alliances,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                entity,
            );
            if let (true, Some((_exit_cell, face_octant))) = (cargo != 0, pick) {

                let turreted = sim
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|obj| {
                        if rules.ares() {
                            obj.gunner
                        } else {
                            obj.turret_count > 0
                        }
                    });
                let smooth_jumpjet_turn = rules.general.jumpjet_smooth_facing
                    && entity.locomotor.as_ref().is_some_and(|locomotor| {
                        locomotor.active_kind()
                            == crate::rules::locomotor_type::LocomotorKind::Jumpjet
                    });
                if let Some(entity) = sim.substrate.entities.get_mut(id) {
                    if turreted {
                        entity.seldom.transport_unload_keep_count.count =
                            if cargo == 1 { 0 } else { 1 };
                    }

                    let desired = (face_octant as u16) << 13;
                    if smooth_jumpjet_turn {
                        entity.body_facing.set(desired, now);
                    } else {
                        crate::sim::movement::locomotor_do_turn(entity, desired, now);
                    }
                    entity.mission.set_handler_state(STATE_TURNING);
                }
                return 1;
            }

            queue_guard(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            );
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        STATE_TURNING => {

            if !entity.turret_rotation_latch.is_set() {
                if let Some(entity) = sim.substrate.entities.get_mut(id) {
                    entity.mission.set_handler_state(STATE_EJECT);
                }
                return 1;
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        STATE_EJECT => {
            if entity.passenger_role().passenger_count()
                > entity.seldom.transport_unload_keep_count.count()
            {
                let _ = eject_head_passenger(sim, rules, id, effects);
            } else if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.mission.set_handler_state(STATE_DONE);
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        STATE_DONE => {

            queue_guard(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            );
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.mission.set_movement_bypass_latch();
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        _ => unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id),
    }
}

fn aircraft_landed(
    entity: &GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    crate::sim::movement::air_movement::current_fly_height(entity, terrain) == 0
        && entity.flight_attitude.is_level()
}

pub(crate) fn mission_unload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let entity = sim.substrate.entities.get(id).expect("dispatched aircraft");
    match entity.mission.handler_state() {
        AIR_STATE_CHECK_LANDED => {

            let next = if aircraft_landed(entity, sim.resolved_terrain.as_ref()) {
                AIR_STATE_EJECT
            } else {
                AIR_STATE_WAIT_STOP
            };
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.mission.set_handler_state(next);
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        AIR_STATE_WAIT_STOP => {

            if crate::sim::movement::motion_query::is_moving(entity) != Some(true)
                && (aircraft_landed(entity, sim.resolved_terrain.as_ref())
                    || is_carryall(&sim.substrate.entities, &sim.interner, id, rules))
                && let Some(entity) = sim.substrate.entities.get_mut(id)
            {
                entity.mission.set_handler_state(AIR_STATE_EJECT);
            }
            1
        }

        AIR_STATE_EJECT if entity.seldom.tether.partner().is_some() => {
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        AIR_STATE_EJECT => {
            if entity.passenger_role().passenger_count() == 0 {
                crate::sim::aircraft::enter_idle_mode_for(sim, id, rules, effects);
            } else if is_carryall(&sim.substrate.entities, &sim.interner, id, rules) {

                foot_mark_remove(
                    sim.playfield_bounds(),
                    &mut sim.substrate,
                    &sim.interner,
                    &mut sim.lifecycle_test_events,
                    &mut sim.zone_grid,
                    &mut sim.path_grid,
                    &sim.structure_navigation_cells,
                    &mut sim.resolved_terrain,
                    &mut sim.overlay_grid,
                    id,
                    rules,
                    overlay_registry,
                );
                sim.carryall_unload(id, rules, overlay_registry, effects);
                foot_mark_put(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.houses,
                    &mut sim.zone_grid,
                    &mut sim.path_grid,
                    &sim.structure_navigation_cells,
                    &mut sim.resolved_terrain,
                    &mut sim.overlay_grid,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    id,
                    rules,
                    overlay_registry,
                );
            } else {
                let ejected = eject_from_aircraft(sim, rules, overlay_registry, id, effects);

                if let Some(pax) = ejected.and_then(|pax| sim.substrate.entities.get_mut(pax)) {
                    pax.seldom.on_carryall.set(false);

                    if rules.ares_form() {
                        pax.passenger_role_mut().clear_transporter();
                    }
                }

                if let Some(pax_id) = ejected
                    && sim
                        .substrate
                        .entities
                        .get(pax_id)
                        .is_some_and(|pax| !pax.is_on_carryall())
                    && sim.team_script_vm.team_of(pax_id).is_some()
                    && let Some(team) = sim.team_script_vm.team_of(id)
                {
                    sim.team_add_member(team, pax_id, false, rules, effects);
                }
                let hold_empty = sim
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.passenger_role().passenger_count() == 0);

                if hold_empty || ejected.is_none() {
                    crate::sim::aircraft::enter_idle_mode_for(sim, id, rules, effects);
                }
            }
            unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id)
        }
        AIR_STATE_RESET => {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.mission.set_handler_state(AIR_STATE_CHECK_LANDED);
            }
            1
        }
        _ => unload_epilogue(&mut sim.scenario_rng, &sim.substrate, rules, id),
    }
}

const AIRCRAFT_EXIT_SCAN: [usize; 9] = [4, 5, 3, 7, 1, 0, 6, 2, 4];

fn eject_from_aircraft(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    aircraft_id: u64,
    effects: &mut FrameEffects<'_>,
) -> Option<u64> {
    let mut picked_up = false;
    let mut passenger = None;
    let ejected = depart_cargo_head(
        sim,
        rules,
        aircraft_id,
        DepartureRoute::LandedAircraft,
        |sim, pax_id, effects| {

            foot_pick_up(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &mut sim.lifecycle_test_events,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                aircraft_id,
                rules,
                overlay_registry,
                true,
            );
            picked_up = true;
            let location = match sim.substrate.entities.get(aircraft_id) {
                Some(aircraft) => aircraft.position,
                None => unreachable!("aircraft resolved before cargo departure"),
            };
            let cell = (location.rx(), location.ry());
            if sim.substrate.entities.get(pax_id).is_none() {
                return Err(DepartureFailure::MissingPassenger);
            }
            passenger = Some(pax_id);

            let mut index = 8usize;
            let mut scan_cell: Option<(u16, u16)> = None;

            let args = InfantryEntryArgs {
                direction: -1,
                height: -1,
                previous_cell: None,
            };
            for (i, &octant) in AIRCRAFT_EXIT_SCAN[..8].iter().enumerate() {
                let candidate = cell_from(cell, DIRECTION_DELTAS[octant & 7]);
                scan_cell = candidate;
                if candidate.is_some_and(|cell| {
                    passenger_can_enter(
                        sim.playfield_bounds(),
                        sim.object_placement_scope_depth(),
                        &sim.substrate.occupancy,
                        &sim.substrate.raw_cell_occupation,
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.fog,
                        &sim.house_alliances,
                        &sim.team_script_vm,
                        &sim.houses,
                        sim.resolved_terrain.as_ref(),
                        sim.overlay_grid.as_ref(),
                        &sim.ares_firestorm,
                        rules,
                        pax_id,
                        cell,
                        args,
                    )
                }) {
                    index = i;
                    break;
                }
            }
            let facing = ((AIRCRAFT_EXIT_SCAN[index] & 7) as u8) << 5;

            let Some((position, placement)) = unlimbo_class_entry(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                pax_id,
                location,
                PlacementEvidence::EvaluateMark,
                rules,
            ) else {
                return Err(DepartureFailure::Placement);
            };
            if let Some(passenger) = sim.substrate.entities.get_mut(pax_id)
                && let Some(loco) = passenger.locomotor.as_mut()
            {
                loco.store_ground_layer(false);
            }
            reveal_unloaded_passenger(
                sim,
                rules,
                aircraft_id,
                pax_id,
                position,
                placement,
                Some(facing),
                effects,
            )?;

            queue_order_mission(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                pax_id,
                MissionType::Move,
                rules,
            );
            if let Some(dest) = scan_cell
                && let Err(cause) = sim.assign_destination_represented(
                    pax_id,
                    Some(crate::sim::components::NavTargetRef::cell(dest.0, dest.1)),
                    rules,
                    effects,
                )
            {
                log::warn!("Unload destination {pax_id}: {cause}");
            }

            if crate::sim::radio::transmit_object_message(
                &mut sim.substrate,
                &sim.interner,
                &sim.house_alliances,
                &sim.houses,
                &sim.ares_tunnels,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &mut sim.lifecycle_test_events,
                aircraft_id,
                pax_id,
                crate::sim::radio::RadioMessage::Hello,
                crate::sim::radio::RadioPayload::default(),
                rules,
            ) == crate::sim::radio::RadioResponse::Roger
            {
                crate::sim::radio::transmit_object_message_to_contact(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.house_alliances,
                    &sim.houses,
                    &sim.ares_tunnels,
                    &sim.terrain_objects,
                    sim.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    &mut sim.lifecycle_test_events,
                    aircraft_id,
                    crate::sim::radio::RadioMessage::TetherBack,
                    rules,
                );
            }
            Ok(())
        },
        effects,
    )
    .is_ok();

    if picked_up {
        foot_place_down(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            aircraft_id,
            rules,
            overlay_registry,
            true,
        );
    }
    passenger.filter(|_| ejected)
}

#[cfg(all(test, tests_sim_t_z))]
mod tests;
