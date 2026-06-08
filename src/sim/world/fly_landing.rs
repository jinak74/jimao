use super::{Simulation, display_layers::DisplayLayer};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::hunter_seeker::acquire_hunter_seeker_target;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::{air_movement, ground_pose, locomotor::MovementLayer};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::aircraft_fire_location::fire_location_center;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::object_entry::aircraft_can_enter;
use crate::sim::world::shroud_refresh::refresh_object_sight;
use crate::sim::world::sim_combat_commit::receive_own_health_c4;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::util::fixed_math::SIM_ZERO;

impl Simulation {
    pub(crate) fn finish_fly_takeoff_entry(
        interner: &mut StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        Self::aircraft_tracker_add(session, substrate, id);
        let Some(e) = substrate.entities.get_mut(id) else {
            return;
        };
        e.ensure_fly_secondary_facing();
        if air_movement::current_fly_height(e, resolved_terrain.as_ref()) == 0 {
            e.body_facing.snap(
                e.barrel_facing.unwrap().destination(),
                session.binary_frame(),
            );
        }
        let sound = interner
            .object_type(e.type_ref(), rules)
            .and_then(|o| o.aux_sound1.as_deref());
        if let Some(sound) = sound {
            let c = ground_pose::position_world_coord(&e.position);
            let world = crate::sim::anim_class::AnimWorldCoord {
                x: c.x,
                y: c.y,
                z: c.z,
            };
            let sound_id = interner.intern(sound);
            sound_events.emit(super::SimSoundEvent::AircraftPhase { sound_id, world });
        }
    }
}

pub(super) fn fly_building_at(
    occupancy: &OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    coord: DriveCoord,
) -> Option<u64> {
    let requested = ((coord.x / 256) as i16, (coord.y / 256) as i16);

    let (x, y) = resolved_terrain.map_or(requested, |terrain| {
        terrain.native_cell_coord(terrain.native_cell_identity(requested))
    });
    occupancy.first_building_on_layer(x as u16, y as u16, MovementLayer::Ground)
}

impl Simulation {

    pub(crate) fn ares_hunter_seeker_reacquire(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::mission::{MissionId, MissionType};
        let has_target = |sim: &Self| {
            sim.substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.attack_target.target().is_some())
        };
        if has_target(self) {
            return;
        }
        acquire_hunter_seeker_target(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &mut self.scenario_rng,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !has_target(self) {
            return;
        }
        let flight_level = self.substrate.entities.get(id).map_or(0, |entity| {
            air_movement::type_flight_level(entity, Some((rules, &self.interner)))
        });
        if let Some(fly) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|entity| entity.locomotor.as_mut())
            .and_then(|locomotor| locomotor.fly_runtime_mut())
        {
            fly.resume_hunt(flight_level);
        }
        crate::sim::radio::transmit_object_message_to_contact(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        let frame = self.session.binary_frame();
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Attack),
            0,
            frame,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        let _ = self.substrate.mission_commence_exact(id, frame);
    }

    pub(super) fn fly_bridge_relative_height(
        entity: &crate::sim::game_entity::GameEntity,
        terrain: Option<&ResolvedTerrainGrid>,
        landing: bool,
    ) -> i32 {
        let mut height = air_movement::current_fly_height(entity, terrain);
        if entity.on_bridge() && !landing {
            return height;
        }
        let Some(terrain) = terrain else {
            return height;
        };
        let coord = ground_pose::position_world_coord(&entity.position);
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup_world(coord.x, coord.y);
        if cells.flags(cell) & BRIDGE_FLAG_STRUCTURAL == 0 {
            return height;
        }
        let rise = match ground_pose::corrected_deck_z(terrain, cell) {
            Some(_) if entity.on_bridge() => return height,
            Some(deck) => {
                deck.wrapping_sub(ground_pose::query_ground_height(&cells, coord).unwrap_or(0))
            }
            None => crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS,
        };
        if height >= rise {
            height = height.wrapping_sub(rise);
        }
        height
    }

    pub(super) fn apply_fly_landing_callback(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if rules.ares()
            && self
                .substrate
                .entities
                .get(id)
                .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.hunter_seeker)
        {
            self.ares_hunter_seeker_reacquire(id, rules, frame_effects);
            return;
        }
        let entity = self
            .substrate
            .entities
            .get(id)
            .expect("admitted Fly landing");
        let height = Self::fly_bridge_relative_height(entity, self.resolved_terrain.as_ref(), true);
        let object = self.interner.object_type(entity.type_ref(), rules);
        let dropship = object.is_some_and(|o| o.is_dropship);
        let carryall =
            entity.category() == EntityCategory::Aircraft && object.is_some_and(|o| o.carryall);
        let airport_bound = entity
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .airport_bound();
        let sound = object.and_then(|o| o.aux_sound2.clone());
        let entity = self.substrate.entities.get_mut(id).unwrap();
        if dropship && height == 0 {
            entity.flight_attitude.settle();
        }
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .request_stop();
        let entity = self.substrate.entities.get(id).unwrap();
        let base = crate::sim::aircraft::landing_base::landing_base(
            entity,
            &self.substrate.entities,
            Some((rules, &self.interner)),
        );
        let destination = entity
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .destination();
        let admitted = if airport_bound {
            fly_building_at(
                &self.substrate.occupancy,
                self.resolved_terrain.as_ref(),
                destination,
            )
            .is_some_and(|building| {
                self.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .contains(building)
            })
        } else {
            let cell = ((destination.x / 256) as i16, (destination.y / 256) as i16);
            aircraft_can_enter(
                self.playfield_bounds(),
                &self.substrate.entities,
                &self.session,
                &self.fog,
                &self.team_script_vm,
                self.resolved_terrain.as_ref(),
                id,
                cell,
            ) == 0
        };
        if !admitted {
            match retry_fly_landing(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.sound_events,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                &self.resolved_terrain,
                self.overlay_grid.as_ref(),
                id,
                rules,
            ) {
                LandingRetry::Moved => {}
                LandingRetry::NoMap => return,
                LandingRetry::NoCell => {

                    receive_own_health_c4(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    if let Some(state) = self
                        .substrate
                        .entities
                        .get_mut(id)
                        .and_then(|e| e.locomotor.as_mut())
                        .and_then(|l| l.fly_runtime_mut())
                    {
                        state.clear_destination();
                    }
                    return;
                }
            }
        }
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return;
        };
        let effect = entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .admit_landing_effect(height);
        if effect {
            let coord = ground_pose::position_world_coord(&entity.position);
            let ground = ground_pose::ground_surface_z_at(
                [coord.x, coord.y],
                false,
                self.resolved_terrain.as_ref(),
                None,
            )
            .unwrap_or(0);
            let world = crate::sim::anim_class::AnimWorldCoord {
                x: coord.x,
                y: coord.y,
                z: ground,
            };
            let animation = if dropship {
                Some("DROPLAND")
            } else if carryall {
                Some("CARYLAND")
            } else {
                None
            };
            if let Some(animation) = animation {
                let name = self.interner.intern(animation);
                let (rx, ry, sx, sy, z) = world.to_cell_sub_z();
                let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                    loop_count: 1,
                    draw_flags: 0x600,
                    ..crate::sim::components::AnimClassSpawnDescriptor::new(name, rx, ry, sx, sy, z)
                };
                if let Err(error) = spawn_anim_at_world(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    descriptor,
                    world,
                ) {
                    log::debug!("landing animation [{animation}] did not construct: {error}");
                }
            }
            if self
                .substrate
                .entities
                .get(id)
                .is_some_and(|e| e.health.current() > 0)
                && let Some(sound) = sound
            {
                let sound_id = self.interner.intern(&sound);
                self.sound_events
                    .emit(super::SimSoundEvent::AircraftPhase { sound_id, world });
            }
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if height > base || entity.flight_attitude.blocks_landing() {
            return;
        }
        let coord = ground_pose::position_world_coord(&entity.position);

        if let Some(terrain) = self.resolved_terrain.as_ref() {
            let cells = NativeCellQuery::canonical(terrain);
            let cell = cells.lookup_world(coord.x, coord.y);
            if cells.flags(cell) & BRIDGE_FLAG_STRUCTURAL != 0
                && coord.z
                    >= ground_pose::deck_surface_z(
                        &cells,
                        cell,
                        ground_pose::query_ground_height(&cells, coord).unwrap_or(0),
                    )
            {
                self.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .on_bridge
                    .store(true);
            }
        }
        set_object_height(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            base,
            rules,
            frame_effects,
        );
        self.substrate.aircraft_tracker_remove(id);
        let entity = self.substrate.entities.get_mut(id).unwrap();
        let fly = entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap();
        fly.finish_landing();
        fly.halt();
        entity.foot_speed.set_speed_fraction(SIM_ZERO);
        Self::foot_neighbors_after_fly_landing(
            &mut self.substrate,
            &self.resolved_terrain,
            &mut self.overlay_grid,
            id,
        );
        let entity = self.substrate.entities.get(id).unwrap();
        let destination = entity
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .destination();
        let current = ground_pose::position_world_coord(&entity.position);
        let same = ((destination.x / 256) as i16, (destination.y / 256) as i16)
            == ((current.x / 256) as i16, (current.y / 256) as i16);
        if same
            || fly_building_at(
                &self.substrate.occupancy,
                self.resolved_terrain.as_ref(),
                destination,
            ) == entity.seldom.radio_contacts.slot(0)
        {
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap()
                .fly_runtime_mut()
                .unwrap()
                .finish_destination();
            clear_landed_fly_destination(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                self.resolved_terrain.as_ref(),
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
    }
}

fn clear_landed_fly_destination(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let entity = entities.get(id).unwrap();
    if !air_movement::fly_coordinate_admitted(entity) {
        clear_fly_foot_destination(call_follow_ups, id);
        return;
    }
    let current = ground_pose::position_world_coord(&entity.position);
    let height = air_movement::current_fly_height(entity, terrain);
    let base = crate::sim::aircraft::landing_base::landing_base(
        entity,
        &*entities,
        Some((rules, interner)),
    );
    let entity = entities.get_mut(id).unwrap();
    let begin = entity
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap()
        .null_destination(current, height, base);
    debug_assert!(!begin, "landed null MoveTo cannot request another landing");
    clear_fly_foot_destination(call_follow_ups, id);
}

fn clear_fly_foot_destination(call_follow_ups: &mut CallFollowUps, id: u64) {
    call_follow_ups.null_destination(id);
}

pub(super) fn foot_land_zone_clear(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    id: u64,
    destination: NavTargetRef,
    rules: &RuleSet,
    aircraft_claims: Option<&super::aircraft_fire_location::AircraftNavClaims>,
) -> bool {
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::sim::cell_rect::{
        CellPassabilityArgs, canonical_cell_ref, cell_is_in_playfield_height_aware,
        check_cell_passability,
    };
    let e = entities.get(id).unwrap();
    let (requested, object) = match destination {
        NavTargetRef::Cell { rx, ry } => ((rx as i16, ry as i16), None),
        NavTargetRef::Object { id: object } => {
            let Some(center) = fire_location_center(
                entities,
                voxel_anims,
                terrain_objects,
                resolved_terrain,
                destination,
            ) else {
                return false;
            };
            (
                ((center.x / 256) as i16, (center.y / 256) as i16),
                Some(object),
            )
        }
    };

    let identity = resolved_terrain.map(|t| t.native_cell_identity(requested));
    let cell = resolved_terrain.map_or(requested, |t| t.native_cell_coord(identity.unwrap()));
    if !cell_is_in_playfield_height_aware(
        (i32::from(cell.0), i32::from(cell.1)),
        playfield_bounds,
        resolved_terrain,
    ) {
        return false;
    }
    if let Some(other) = nearest_cell_object(
        occupancy,
        entities,
        (cell.0 as u16, cell.1 as u16),
        crate::sim::movement::locomotor::MovementLayer::Ground,
        None,
    ) {
        return other == id
            || e.seldom.radio_contacts.slot(0) == Some(other)
            || interner
                .object_type(e.type_ref(), rules)
                .is_some_and(|o| o.spawned)
                && entities.get(other).is_some_and(|o| {
                    o.spawn_manager().is_some()
                        || interner
                            .object_type(o.type_ref(), rules)
                            .is_some_and(|o| o.spawned)
                });
    }

    let (Some(terrain), Some(retained)) = (resolved_terrain, identity) else {
        return false;
    };
    if !check_cell_passability(
        &canonical_cell_ref(terrain, retained),
        CellPassabilityArgs {
            speed_type: SpeedType::Track,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: None,
            movement_zone: MovementZone::Normal,
            level: None,
            is_bridge: true,
        },
        &cell_passability_map(raw_occupation, zone_grid, resolved_terrain, overlays),
    )
    .admits()
    {
        return false;
    }

    let held = match aircraft_claims {
        Some(claims) => claims.holds(object, retained),
        None => entities.values().any(|other| {
            other.stable_id() != id
                && other.category() == EntityCategory::Aircraft
                && other.lifecycle.object_alive()
                && !other.lifecycle.in_limbo()
                && match (object, other.navigation.nav_com()) {
                    (None, Some(NavTargetRef::Cell { rx, ry })) => {
                        resolved_terrain.map_or((rx, ry) == (cell.0 as u16, cell.1 as u16), |t| {
                            use crate::map::cell_index::NativeCellIdentity;

                            let reserved = t
                                .native_fixed_cell_index(rx as i16, ry as i16)
                                .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real);
                            Some(reserved) == identity
                        })
                    }
                    (Some(object), Some(NavTargetRef::Object { id: nav })) => nav == object,
                    _ => false,
                }
        }),
    };
    !held
}

pub(super) fn finish_fly_layer_transition(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    layer: Option<DisplayLayer>,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    if layer == Some(DisplayLayer::GROUND) {

        clear_fly_foot_destination(&mut substrate.call_follow_ups, id);
        crate::sim::radio::broadcast_object_message(
            &mut *substrate,
            interner,
            alliances,
            &*houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Tether,
            rules,
        );
        refresh_object_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.discovery_follow_ups,
            interner,
            session,
            &mut *fog,
            alliances,
            &mut *houses,
            reveal_viewers,
            path_grid_slot,
            terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            id,
            rules,
            0,
            frame_effects,
        );

    } else {
        crate::sim::radio::broadcast_object_message(
            &mut *substrate,
            interner,
            alliances,
            &*houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Untether,
            rules,
        );
        if substrate.entities.get(id).is_some_and(|e| {
            !e.seldom.radio_contacts.is_empty()
                && e.navigation.nav_com().is_some()
                && match e.navigation.nav_com() {
                    Some(NavTargetRef::Object { id }) => {
                        e.seldom.radio_contacts.slot(0) != Some(id)
                    }
                    Some(NavTargetRef::Cell { .. }) => true,
                    None => false,
                }
        }) {
            crate::sim::radio::broadcast_object_message(
                &mut *substrate,
                interner,
                alliances,
                &*houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                session.binary_frame(),
                &mut *lifecycle_test_events,
                id,
                crate::sim::radio::RadioMessage::Break,
                rules,
            );
        }
    }
}

enum LandingRetry {
    Moved,
    NoMap,
    NoCell,
}

fn retry_fly_landing(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> LandingRetry {
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let e = substrate.entities.get(id).unwrap();
    let coord = ground_pose::position_world_coord(&e.position);
    crate::sim::world::Simulation::begin_fly_takeoff(
        &mut *interner,
        session,
        &mut *substrate,
        &mut *sounds,
        resolved_terrain,
        id,
        rules,
    );
    if map_size_diamond(playfield_bounds, playfield_size_height).is_none() {
        return LandingRetry::NoMap;
    }
    let target = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain.as_ref(),
        overlays,
        session.binary_frame(),
        ((coord.x / 256) as i16 as i32, (coord.y / 256) as i16 as i32),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Track,
                required_zone_id: None,
                movement_zone: MovementZone::Fly,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    );
    if let Some(cell) = target {

        let mut coord = DriveCoord::cell(cell.0, cell.1, 0);
        coord.z = ground_pose::ground_surface_z_at(
            [coord.x, coord.y],
            false,
            resolved_terrain.as_ref(),
            None,
        )
        .unwrap_or(0);
        if let Some(terrain) = resolved_terrain.as_ref() {
            let identity = terrain.native_cell_identity((cell.0 as i16, cell.1 as i16));
            let cells = NativeCellQuery::canonical(terrain);
            if cells.flags(identity) & BRIDGE_FLAG_STRUCTURAL != 0 {
                coord.z = ground_pose::deck_surface_z(&cells, identity, coord.z);
            }
        }
        crate::sim::world::Simulation::move_air_coordinate(
            &mut *interner,
            session,
            &mut *substrate,
            &mut *sounds,
            resolved_terrain,
            id,
            coord,
            None,
            rules,
        );
        LandingRetry::Moved
    } else {
        LandingRetry::NoCell
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(super) fn release_foot_air_tracker_before_limbo(&mut self, id: u64) {
        if self.entities.get(id).is_some_and(|entity| {
            entity.category() != EntityCategory::Structure
                && !entity.lifecycle.in_limbo()
                && entity.air_tracker_cell() != (0, 0)
        }) {
            self.aircraft_tracker_remove(id);
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::movement::{
        fly_height::{FlightAttitude, FlyRuntime},
        locomotor::LocomotorState,
    };
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::lifecycle_tests::{insert_entity, install_common_raw_terrain};
    use crate::util::fixed_math::SimFixed;

    fn fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
        let input = &row["input"];
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nFlightLevel=1500\n[AircraftTypes]\n0=TEST\n[TEST]\nLandable=yes\nStrength=100\nSpeed=10\nFlightLevel={}\nLocomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\nIsDropship={}\nAirportBound={}\n",
            input["flight_level"].as_i64().unwrap_or(-1),
            input["dropship"].as_bool().unwrap_or(false),
            input["airport_bound"].as_bool().unwrap_or(false),
        ))).unwrap();
        let mut rules = rules;
        rules.general.blockage_path_delay_ticks = 11;
        let mut sim = Simulation::with_seed(31);
        sim.session.set_map_width_for_test(128);
        sim.session.set_map_height_for_test(128);
        *sim.playfield_bounds = Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(64, 0, 0, 64, 64),
        );
        *sim.playfield_size_height = Some(64);
        install_common_raw_terrain(
            &mut sim,
            128,
            128,
            0,
            input["bridge"]
                .as_bool()
                .unwrap_or(false)
                .then_some((64, 64)),
        );
        let cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(64, 64)
            .unwrap();
        cell.level = input["level"].as_u64().unwrap_or(0) as u8;
        cell.slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
        *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(128, 128));
        sim.overlay_grid
            .as_mut()
            .unwrap()
            .seed_neighbor_counts_for_tests(input["neighbor_seed"].as_u64().unwrap_or(0) as u8);
        let id = sim.substrate.allocate_stable_id();
        assert_eq!(id, 1);
        insert_entity(&mut sim, id, EntityCategory::Aircraft);
        let before = &row["before"];
        let e = sim.substrate.entities.get_mut(id).unwrap();
        e.lifecycle.set_object_alive_for_test(true);
        e.lifecycle.set_in_limbo_for_test(false);
        e.position.set_rx_for_test(64);
        e.position.set_ry_for_test(64);
        e.position.set_sub_x_for_test(SimFixed::from_num(128));
        e.position.set_sub_y_for_test(SimFixed::from_num(128));
        e.position.set_exact_z_leptons_for_test(Some(
            input["registration_z"].as_i64().unwrap_or(900) as i32,
        ));
        e.health
            .set_for_test(input["health"].as_i64().unwrap_or(100) as i32);
        e.set_on_bridge(input["on_bridge"].as_bool().unwrap_or(false));
        e.locomotor = Some(LocomotorState::from_object_type(
            rules.object("TEST").unwrap(),
            0,
        ));
        let l = e.locomotor.as_mut().unwrap();
        *l.fly_runtime_mut().unwrap()=serde_json::from_value::<FlyRuntime>(serde_json::json!({"target_height":0,"taking_off":false,"landing":before["phase"][1]==1,"landing_effect_latched":before["phase"][2]==1,"airport_bound":input["airport_bound"].as_bool().unwrap_or(false),"moving":true,"destination":before["destination"]})).unwrap();
        let fly = l.fly_runtime_mut().unwrap();
        fly.set_target_speed_for_test(SimFixed::lit("0.75"));
        fly.set_current_speed_for_test(SimFixed::lit("0.5"));
        e.flight_attitude=serde_json::from_value::<FlightAttitude>(serde_json::json!({"pitch":SimFixed::from_num(input["owner_float_2e8"].as_f64().unwrap_or(0.0))})).unwrap();
        e.navigation.set_neighbor_state_for_test(
            serde_json::from_value(serde_json::json!({"cell": before["neighbor_cell"]})).unwrap(),
        );
        e.navigation
            .path_runtime_mut()
            .set_blocked_timer_for_test(crate::sim::timer::CdTimer::from_raw(0, 0));
        if input["air_registered"].as_bool().unwrap_or(true) {
            Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
        }
        sim.add_entity_occupancy(id);
        Simulation::submit_entity_display(
            &sim.interner,
            &mut sim.substrate,
            &sim.resolved_terrain,
            id,
            &rules,
            None,
        );
        let e = sim.substrate.entities.get_mut(id).unwrap();
        e.position
            .set_exact_z_leptons_for_test(Some(before["coordinates"][2].as_i64().unwrap() as i32));
        if input["blocking_unit"].as_bool().unwrap_or(false)
            || input["reserved"].as_bool().unwrap_or(false)
        {
            let id = sim.substrate.allocate_stable_id();
            insert_entity(
                &mut sim,
                id,
                if input["reserved"].as_bool().unwrap_or(false) {
                    EntityCategory::Aircraft
                } else {
                    EntityCategory::Unit
                },
            );
            let e = sim.substrate.entities.get_mut(id).unwrap();
            e.lifecycle.set_object_alive_for_test(true);
            e.lifecycle.set_in_limbo_for_test(false);
            e.position.set_rx_for_test(64);
            e.position.set_ry_for_test(64);
            e.position.set_sub_x_for_test(SimFixed::from_num(128));
            e.position.set_sub_y_for_test(SimFixed::from_num(128));
            e.position.set_exact_z_leptons_for_test(Some(0));
            if input["reserved"].as_bool().unwrap_or(false) {
                e.navigation
                    .set_nav_com_for_test(Some(NavTargetRef::cell(64, 64)));
            } else {
                sim.add_entity_occupancy(id);
            }
        }
        sim.session.set_binary_frame_for_test(100);
        (sim, rules)
    }

}
