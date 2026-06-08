use super::HoverRuntime;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::mission_data::MissionType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_kernel::{native_xy_distance, native_xyz_distance};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::cell_contact::uncloak_contacts_at_cell;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::foot_path::{FindPathResult, coord_cell};
use crate::sim::movement::ground_pose;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::movement_tick::FootPathRequest;
use crate::sim::movement::track_fresh::scatter_blocked_track_cell;
use crate::sim::movement::track_fresh::track_stop_band;
use crate::sim::movement::track_host::track_survives;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::track_path::foot_can_fire_at_target;
use crate::sim::movement::tube_movement::enter_walk_or_hover_tube;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::drop_as_bomb;
use crate::sim::world::{FrameAdvanceError, FrameEffects, Simulation};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::facing16_from_delta;
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO};
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};
use crate::util::native_x87::distance_3d_leptons;
use std::sync::Arc;

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct HoverProcessOutcome {

    pub(crate) per_cell_ran: bool,
    pub(crate) bridge_state_changed: bool,
}

fn runtime(entity: &GameEntity) -> Option<&HoverRuntime> {
    entity.locomotor.as_ref()?.hover_runtime()
}

fn runtime_mut(entity: &mut GameEntity) -> Option<&mut HoverRuntime> {
    entity.locomotor.as_mut()?.hover_runtime_mut()
}

fn null_coord(coord: Option<DriveCoord>) -> DriveCoord {
    coord.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 })
}

fn path_word(entity: &GameEntity, index: usize) -> Option<u8> {
    entity
        .navigation
        .path_replay()
        .remaining_directions()
        .get(index)
        .copied()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoverMoveTo {

    NotHover,

    Done,

    PathStepOwed,
}

pub(crate) fn hover_move_to(
    entity: &mut GameEntity,
    coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    frame: u32,
) -> HoverMoveTo {
    let paralyzed = entity.parasite.is_paralyzed(frame);
    let airborne = hover_is_powered(entity, terrain.map(NativeCellQuery::canonical).as_ref());
    let Some(hover) = runtime_mut(entity) else {
        return HoverMoveTo::NotHover;
    };

    hover.destination = Some(coord);
    if paralyzed {
        return HoverMoveTo::Done;
    }

    let z = terrain.map_or(coord.z, |terrain| {
        let cells = NativeCellQuery::canonical(terrain);
        let ground = ground_pose::query_ground_height(&cells, coord).unwrap_or(coord.z);
        let cell = cells.lookup_world(coord.x, coord.y);
        if cells.flags(cell) & 0x100 != 0 {
            ground_pose::deck_surface_z(&cells, cell, ground)
        } else {
            ground
        }
    });
    hover.destination = Some(DriveCoord { z, ..coord });
    if !airborne {
        return HoverMoveTo::Done;
    }

    let moving_now = hover.ready_state().is_moving_now();
    if moving_now && hover.head.is_some() {
        return HoverMoveTo::Done;
    }
    if moving_now {
        hover.speed_request = crate::util::native_x87::NativeF64Bits::ONE;
    }
    entity.foot_speed.set_speed_fraction(SIM_ONE);
    HoverMoveTo::PathStepOwed
}

pub(crate) fn hover_stop_moving(entity: &mut GameEntity) -> bool {
    let Some(hover) = runtime_mut(entity) else {
        return false;
    };
    if hover.stop_moving() {
        entity.navigation.path_replay_mut().clear_live_head();
    }
    true
}

pub(crate) fn hover_is_powered(entity: &GameEntity, cells: Option<&NativeCellQuery<'_>>) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|loco| loco.is_powered())
        || super::super::air_movement::queried_flight_height(entity, cells) > 0
}

fn hover_error(
    binary_frame: u32,
    tick: u64,
    id: u64,
    cause: impl Into<String>,
) -> FrameAdvanceError {
    FrameAdvanceError {
        tick,
        binary_frame,
        entity_id: id,
        cause: cause.into(),
    }
}

fn hover(entities: &EntityStore, id: u64) -> Option<&HoverRuntime> {
    entities.get(id).and_then(runtime)
}

fn hover_alive(entities: &EntityStore, id: u64) -> bool {
    entities.get(id).is_some_and(|e| e.lifecycle.object_alive())
}

fn hover_is_moving(entities: &EntityStore, id: u64) -> bool {
    hover(entities, id).is_some_and(HoverRuntime::is_moving)
}

fn hover_location(entities: &EntityStore, id: u64) -> Option<DriveCoord> {
    entities
        .get(id)
        .map(|e| ground_pose::position_world_coord(&e.position))
}

fn hover_drop_track(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) {
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.navigation.path_replay_mut().clear_live_head();
        if let Some(hover) = runtime_mut(entity) {
            hover.head = None;
        }
    }
    assign_null_destination(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        ares_tunnels,
        triggers,
        id,
        rules,
    );
    substrate.hover_halt(id);
}

impl Simulation {

    pub(crate) fn hover_power_off(
        scenario_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
    ) -> bool {
        let Some(entity) = substrate.entities.get(id) else {
            return false;
        };
        if runtime(entity).is_none() {
            return false;
        }
        let powered = hover_is_powered(
            entity,
            resolved_terrain
                .as_ref()
                .map(NativeCellQuery::canonical)
                .as_ref(),
        );
        let settled = matches!(
            entity.mission.current().known(),
            Some(MissionType::Sleep | MissionType::Enter)
        );
        if powered && !settled {
            let steps = scenario_rng.next_range_i32_inclusive(20, 30);
            let negate = scenario_rng.next_range_i32_inclusive(0, 99) < 50;
            let hover = substrate.hover_mut(id).expect("same Hover Foot");
            hover.shove_turning = true;
            hover.shove_steps = if negate { steps.wrapping_neg() } else { steps };
        }
        let entity = substrate.entities.get_mut(id).expect("same Hover Foot");
        if runtime(entity).is_some_and(HoverRuntime::is_moving) {
            hover_stop_moving(entity);
        }
        if let Some(locomotor) = entity.locomotor.as_mut() {
            locomotor.power_off();
        }
        true
    }

    fn hover_release_head(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        ares: bool,
    ) {
        if let Some(head) = substrate.hover_mut(id).and_then(|hover| hover.head.take()) {
            Self::track_raw_mark_at(
                substrate,
                path_grid,
                resolved_terrain,
                id,
                head,
                false,
                ares,
            );
        }
    }
}

fn hover_foot_speed(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let Some(entity) = entities.get(id) else {
        return 0;
    };
    super::super::foot_speed::owner_current_speed(
        entity,
        interner.object_type(entity.type_ref(), rules),
        rules.general.veteran_speed,
        houses,
    )
}

impl Simulation {

    pub(crate) fn hover_move_to_path_step(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {
        let registry = Some(rules.overlay_registry());
        self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
        let mut out = HoverProcessOutcome::default();
        self.hover_process_movement(id, true, rules, registry, &mut out, effects)?;
        Ok(())
    }

    pub(crate) fn process_hover_locomotor(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<HoverProcessOutcome, FrameAdvanceError> {
        let mut out = HoverProcessOutcome::default();
        if hover_is_moving(&self.substrate.entities, id)
            && !self.hover_move(id, rules, registry, &mut out, effects)?
        {
            return Ok(out);
        }
        hover_process_tail(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            rules,
            effects,
        );
        Ok(out)
    }

    fn hover_move(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        out: &mut HoverProcessOutcome,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        let frame = self.session.binary_frame();
        self.hover_speed_update(id, rules, registry, out, effects)?;

        if !hover_alive(&self.substrate.entities, id) {
            return Ok(false);
        }
        let Some(start) = hover_location(&self.substrate.entities, id) else {
            return Ok(false);
        };
        let mut speed = self::hover(&self.substrate.entities, id).map_or(0, |hover| {
            hover.step_leptons(hover_foot_speed(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                id,
                rules,
            ))
        });
        let head =
            null_coord(self::hover(&self.substrate.entities, id).and_then(|hover| hover.head));
        let desired =
            facing16_from_delta(head.x.wrapping_sub(start.x), head.y.wrapping_sub(start.y));

        let aligned = self::hover(&self.substrate.entities, id)
            .is_some_and(|hover| hover.facing.current(frame) == desired);
        if speed == 0 && aligned {
            let at_head_cell = self::hover(&self.substrate.entities, id)
                .and_then(|hover| hover.head)
                .is_none_or(|head| coord_cell(head) == coord_cell(start));
            if let Some(hover) = self.substrate.hover_mut(id) {
                hover.speed_request = crate::util::native_x87::NativeF64Bits::ONE;
            }
            self.substrate.hover_set_speed(id, true);
            self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
            if at_head_cell {
                self.hover_process_movement(id, true, rules, registry, out, effects)?;
            }
            speed = self::hover(&self.substrate.entities, id).map_or(0, |hover| {
                hover.step_leptons(hover_foot_speed(
                    &self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    id,
                    rules,
                ))
            });
        }

        let Some(location) = hover_location(&self.substrate.entities, id) else {
            return Ok(false);
        };
        let head =
            null_coord(self::hover(&self.substrate.entities, id).and_then(|hover| hover.head));
        let reach = native_xy_distance(
            location.x.wrapping_sub(head.x),
            location.y.wrapping_sub(head.y),
        );
        if speed >= reach {
            match self.hover_arrive(id, rules, registry, out, effects)? {
                Arrival::Return => return Ok(false),
                Arrival::Tail => return Ok(true),
                Arrival::Step => {}
            }
        }
        if speed > 0 {
            hover_step(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.zone_grid,
                &mut self.path_grid,
                &self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                start.z,
                speed,
                rules,
                registry,
            );
        }
        Ok(true)
    }

    fn hover_arrive(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        out: &mut HoverProcessOutcome,
        effects: &mut FrameEffects<'_>,
    ) -> Result<Arrival, FrameAdvanceError> {
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.foot_occupation_enabled.resume();
            entity.navigation.path_runtime_mut().clear_blockage();
            if let Some(hover) = runtime_mut(entity) {
                hover.pushed = false;
            }
        }
        self.hover_path_and_arrival(id, 0, rules, registry, effects)?;

        if let Some(entity) = self.substrate.entities.get_mut(id)
            && path_word(entity, 0).is_none()
            && let Some(hover) = runtime_mut(entity)
            && hover.destination.is_none()
        {
            hover.head = None;
        }

        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(Arrival::Return);
        };
        let contact_cell = match entity.seldom.radio_contacts.slot(0) {
            Some(contact) => {
                let coord = super::super::navcom::nav_target_coordinate(
                    NavTargetRef::Object { id: contact },
                    Some(id),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )
                .map_err(|cause| {
                    hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
                })?;
                coord_cell(coord)
            }
            None => (0, 0),
        };
        let at_contact =
            coord_cell(ground_pose::position_world_coord(&entity.position)) == contact_cell;
        let has_destination = runtime(entity).is_some_and(|hover| hover.destination.is_some());
        if !has_destination && !at_contact {
            return Ok(Arrival::Step);
        }
        let code = self.hover_process_movement(id, true, rules, registry, out, effects)?;
        if !track_survives(&self.substrate.entities, id) {
            return Ok(Arrival::Return);
        }
        let head_null =
            self::hover(&self.substrate.entities, id).is_some_and(|hover| hover.head.is_none());
        if code == 0 && head_null {

            if let Some(location) = hover_location(&self.substrate.entities, id) {
                Self::track_raw_mark_at(
                    &mut self.substrate,
                    &self.path_grid,
                    &self.resolved_terrain,
                    id,
                    location,
                    true,
                    rules.ares_form(),
                );
            }
            out.bridge_state_changed |= self.per_cell_process(
                id,
                super::super::PerCellReason::Arrival,
                rules,
                registry,
                effects,
            )?;
            out.per_cell_ran = true;
            if !track_survives(&self.substrate.entities, id) {
                return Ok(Arrival::Return);
            }
        }
        if code == 7 {

            if self
                .substrate
                .entities
                .get(id)
                .is_some_and(|e| e.active_tube().is_some())
            {
                return Ok(Arrival::Return);
            }
            assign_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            self.substrate.hover_halt(id);
        } else if code != 0 {

            self.substrate.hover_halt(id);
            Self::hover_release_head(
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                rules.ares_form(),
            );
            return Ok(Arrival::Tail);
        }
        Ok(Arrival::Step)
    }
}

fn hover_step(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    z: i32,
    speed: i32,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let frame = session.binary_frame();
    let Some(location) = hover_location(&substrate.entities, id) else {
        return;
    };

    let release = substrate.entities.get(id).is_some_and(|entity| {
        entity.foot_occupation_enabled() && runtime(entity).is_some_and(|h| h.head.is_some())
    });
    if release {
        Simulation::track_raw_mark_at(
            &mut *substrate,
            &*path_grid_slot,
            &*resolved_terrain,
            id,
            location,
            false,
            rules.ares_form(),
        );
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.foot_occupation_enabled.suspend();
            entity.navigation.path_runtime_mut().clear_blockage();
        }
    }
    let Some(facing) =
        self::hover(&substrate.entities, id).map(|hover| hover.facing.current(frame))
    else {
        return;
    };
    let [x, y] =
        crate::util::native_trig::facing_step_world_xy([location.x, location.y], facing, speed);
    let next = DriveCoord { x, y, z };
    if coord_cell(next) == coord_cell(location) {

        super::super::ground_pose::foot_set_location(
            &mut substrate.entities,
            id,
            next,
            rules,
            interner,
        );
        return;
    }

    foot_mark_remove(
        playfield_bounds,
        &mut *substrate,
        interner,
        &mut *lifecycle_test_events,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        structure_navigation_cells,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        id,
        rules,
        registry,
    );
    super::super::ground_pose::foot_set_location(
        &mut substrate.entities,
        id,
        next,
        rules,
        interner,
    );
    let terrain = resolved_terrain.as_ref();
    if let (Some(terrain), Some(entity)) = (terrain, substrate.entities.get(id)) {
        let cells = NativeCellQuery::canonical(terrain);
        let entered = cells.lookup_world(x, y);
        let structural = cells.flags(entered) & 0x100 != 0;
        let height = super::super::air_movement::current_fly_height(entity, Some(terrain));
        let reaches_deck = ground_pose::corrected_deck_z(terrain, entered)
            .map_or(height >= BRIDGE_DECK_HEIGHT_LEPTONS, |deck| next.z >= deck);
        let on_bridge = structural && (entity.on_bridge() || reaches_deck);
        let level = cells.ground_fields(entered).0;
        let deck = terrain.corrected_high_bridge_deck_at(entered);
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.on_bridge.store(on_bridge);
            entity
                .position
                .store_cell_level_on_deck(level, on_bridge, deck);
        }
    }
    foot_mark_put(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        rules,
        registry,
    );
}

fn hover_process_tail(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    Simulation::hover_altitude(session, &mut *substrate, &*resolved_terrain, id, rules);
    hover_spin_tail(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        rules,
        effects,
    );
}

fn hover_spin_tail(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {

    let was_spinning = substrate
        .entities
        .get(id)
        .and_then(runtime)
        .is_some_and(|hover| hover.shove_turning);
    Simulation::hover_shove(session, &mut *substrate, &*resolved_terrain, id);

    let drop = was_spinning
        && substrate.entities.get(id).is_some_and(|entity| {
            runtime(entity).is_some_and(|h| !h.shove_turning)
                && resolved_terrain.as_ref().is_some_and(|terrain| {
                    let cells = NativeCellQuery::canonical(terrain);
                    let at = ground_pose::position_world_coord(&entity.position);
                    let cell = cells.lookup_world(at.x, at.y);
                    cells.land_type(cell) == 2
                        && ground_pose::query_ground_height(&cells, at).is_ok_and(|floor| {
                            at.z < floor.wrapping_add(GROUND_LEVEL_HEIGHT_LEPTONS)
                        })
                })
        });
    if drop {
        drop_as_bomb(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            crate::sim::world::UninitContext::new(rules).with_effects(effects),
        );
    }
}

impl Simulation {
    fn hover_shove(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
    ) {
        let frame = session.binary_frame();
        let cells = resolved_terrain.as_ref().map(NativeCellQuery::canonical);
        let powered = substrate
            .entities
            .get(id)
            .is_some_and(|entity| hover_is_powered(entity, cells.as_ref()));
        let Some(entity) = substrate.entities.get_mut(id) else {
            return;
        };
        let Some(hover) = runtime_mut(entity) else {
            return;
        };
        if !hover.shove_turning {
            return;
        }
        if !powered {
            hover.shove_turning = false;
            return;
        }

        let steps = hover.shove_steps;
        let paid = steps.signum();
        hover.shove_steps = steps - paid;
        if hover.shove_steps == 0 {
            hover.shove_turning = false;
        }
        let current = entity.body_facing.current(frame);
        entity
            .body_facing
            .snap(current.wrapping_add((steps << 8) as u16), frame);
    }

    fn hover_altitude(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        let frame = session.binary_frame() as i32;
        let terrain = resolved_terrain.as_ref();
        let Some(entity) = substrate.entities.get_mut(id) else {
            return;
        };
        let height = super::super::air_movement::current_fly_height(entity, terrain);
        let location = ground_pose::position_world_coord(&entity.position);

        let climbing = terrain.is_some_and(|terrain| {
            let cells = NativeCellQuery::canonical(terrain);
            path_word(entity, 0).is_some_and(|direction| {
                let ahead = super::super::track_head::offset_head(location, direction);
                let ground = |at: DriveCoord| ground_pose::query_ground_height(&cells, at).ok();
                matches!((ground(ahead), ground(location)), (Some(next), Some(here)) if next > here)
            })
        });
        let powered = entity
            .locomotor
            .as_ref()
            .is_some_and(|loco| loco.is_powered());
        let Some(hover) = runtime_mut(entity) else {
            return;
        };
        let visible = hover.altitude_step(height, climbing, id as i32, frame, powered, rules);

        Self::set_object_height_unmarked(substrate, resolved_terrain, id, visible);
    }

    fn hover_speed_update(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        out: &mut HoverProcessOutcome,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {
        let frame = self.session.binary_frame();
        let terrain = self.resolved_terrain.as_ref();
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(());
        };
        let Some(hover) = runtime(entity) else {
            return Ok(());
        };
        let Some(head) = hover.head else {

            if hover.is_moving() {
                self.substrate.hover_set_speed(id, true);
                self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
                self.hover_process_movement(id, true, rules, registry, out, effects)?;
            }
            return Ok(());
        };
        let foot = ground_pose::position_world_coord(&entity.position);
        let airborne = hover_is_powered(entity, terrain.map(NativeCellQuery::canonical).as_ref());
        let pushed = hover.pushed;
        let boost = matches!(
            (path_word(entity, 0), path_word(entity, 1)),
            (Some(first), Some(second)) if first == second
        );
        let look_ahead = match path_word(entity, 0) {
            Some(direction) if direction != crate::util::direction::TUBE_STEP_DIRECTION => {
                super::super::track_head::offset_head(head, direction)
            }
            _ => head,
        };
        let entity = self
            .substrate
            .entities
            .get_mut(id)
            .expect("same Hover Foot");
        let Some(hover) = runtime_mut(entity) else {
            return Ok(());
        };
        hover.choose_request(foot, head, airborne, frame);
        hover.ramp_speed(boost, rules);

        let request_positive =
            hover.speed_request.bits() != 0 && hover.speed_request.bits() >> 63 == 0;
        if request_positive && !pushed {
            let look = facing16_from_delta(
                look_ahead.x.wrapping_sub(foot.x),
                look_ahead.y.wrapping_sub(foot.y),
            );
            entity.body_facing.set(look, frame);
        }
        Ok(())
    }
}

fn hover_trim_path(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if !runtime(entity).is_some_and(HoverRuntime::is_moving) || path_word(entity, 0).is_none() {
        return;
    }
    let destination = null_coord(runtime(entity).and_then(|hover| hover.destination));
    if substrate.trim_path_for_object_navcom(id, destination) {
        return;
    }
    if foot_can_fire_at_target(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        binary_frame,
        id,
        rules,
        registry,
    ) == Some(true)
        && let Some(entity) = substrate.entities.get_mut(id)
    {
        entity.navigation.path_replay_mut().clear_live_head();
    }
}

impl Simulation {

    fn hover_path_and_arrival(
        &mut self,
        id: u64,
        urgency: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {
        let frame = self.session.binary_frame();
        hover_trim_path(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
            registry,
        );
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(());
        };
        let location = ground_pose::position_world_coord(&entity.position);
        let navigation = foot_navigation_coordinate(
            &self.substrate.entities,
            self.resolved_terrain.as_ref(),
            id,
        )
        .map_err(|cause| {
            hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
        })?;
        let entity = self.substrate.entities.get(id).expect("same Hover Foot");
        let Some(destination) = runtime(entity).and_then(|hover| hover.destination) else {
            return Ok(());
        };
        let same_cell = coord_cell(location) == coord_cell(destination);
        let dz = navigation.z.wrapping_sub(destination.z).wrapping_abs();

        if same_cell && dz < 2 * GROUND_LEVEL_HEIGHT_LEPTONS {
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                hover_stop_moving(entity);
            }
            assign_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            return Ok(());
        }
        if path_word(entity, 0).is_some() {
            return Ok(());
        }
        if same_cell && dz <= 2 * GROUND_LEVEL_HEIGHT_LEPTONS {
            return Ok(());
        }
        if !entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame as i32)
        {
            return Ok(());
        }
        let request = FootPathRequest::track(
            &self.substrate.entities,
            id,
            destination,
            urgency,
            self.playfield_bounds(),
        )
        .ok_or_else(|| {
            hover_error(
                self.session.binary_frame(),
                self.session.tick(),
                id,
                "retired Hover Find_Path requester",
            )
        })?;
        let found = self
            .foot_find_path(&request, rules, registry, effects)
            .map_err(|cause| {
                hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
            })?;

        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity
                .navigation
                .path_runtime_mut()
                .start_movement(frame, rules.general.path_delay_ticks());
        } else {
            return Ok(());
        }
        if found != FindPathResult::Failed {
            let answer = hover_found_path(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            return answer;
        }
        let answer = self.hover_failed_path(id, rules, registry, effects);
        self.apply_call_follow_ups(rules, effects);
        answer
    }
}

fn hover_found_path(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), FrameAdvanceError> {
    let Some(entity) = substrate.entities.get(id) else {
        return Ok(());
    };
    if let Some(direction) = path_word(entity, 0) {
        let location = ground_pose::position_world_coord(&entity.position);
        let (dx, dy) = DIRECTION_DELTAS[usize::from(direction & 7)];
        let current = coord_cell(location);
        let cell = (i32::from(current.0) + dx, i32::from(current.1) + dy);
        if crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            cell,
            playfield_bounds,
            resolved_terrain.as_ref(),
        ) && hover_can_enter(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &*interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            ares_firestorm,
            id,
            (cell.0 as i16, cell.1 as i16),
            direction,
            rules,
        )? == 6
            && hover_ally_cell(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                session,
                debug_tools,
                rng,
                fog,
                alliances,
                lifecycle_test_events,
                sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                ares_tunnels,
                triggers,
                id,
                cell,
                rules,
            )?
        {
            return Ok(());
        }
    }
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.navigation.path_runtime_mut().reload_retries();
    }
    Ok(())
}

fn hover_ally_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    cell: (i32, i32),
    rules: &RuleSet,
) -> Result<bool, FrameAdvanceError> {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return Ok(false);
    };
    let cells = NativeCellQuery::canonical(terrain);
    let Some(entity) = substrate.entities.get(id) else {
        return Ok(false);
    };
    let location = ground_pose::position_world_coord(&entity.position);
    let centre = DriveCoord {
        x: cell.0 * 256 + 128,
        y: cell.1 * 256 + 128,
        z: 0,
    };
    let ground = ground_pose::query_ground_height(&cells, centre)
        .map_err(|cause| hover_error(session.binary_frame(), session.tick(), id, cause))?;
    let layer = if location.z > ground + 3 * GROUND_LEVEL_HEIGHT_LEPTONS {
        super::super::locomotor::MovementLayer::Bridge
    } else {
        super::super::locomotor::MovementLayer::Ground
    };
    let Some(nearest) = nearest_cell_object(
        &substrate.occupancy,
        &substrate.entities,
        (cell.0 as u16, cell.1 as u16),
        layer,
        None,
    ) else {
        return Ok(false);
    };
    let allied = substrate
        .entities
        .get(nearest)
        .is_some_and(|object| alliances.is_allied(&*interner, entity.owner(), object.owner()));
    if !allied {
        return Ok(false);
    }
    let destination = null_coord(runtime(entity).and_then(|hover| hover.destination));
    let close = native_xyz_distance(
        location.x.wrapping_sub(destination.x),
        location.y.wrapping_sub(destination.y),
        location.z.wrapping_sub(destination.z),
    ) < rules.general.close_enough;
    if close
        && entity.seldom.radio_contacts.is_empty()
        && track_stop_band(resolved_terrain.as_ref(), location, destination)
    {
        if let Some(entity) = substrate.entities.get_mut(id) {
            hover_stop_moving(entity);
        }
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        return Ok(true);
    }
    scatter_blocked_track_cell(
        &substrate.occupancy,
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &*interner,
        houses,
        resolved_terrain.as_ref(),
        id,
        (cell.0 as i16, cell.1 as i16),
        rules,
    );
    Ok(false)
}

impl Simulation {

    fn hover_failed_path(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), FrameAdvanceError> {

        let destination = null_coord(
            self::hover(&self.substrate.entities, id).and_then(|hover| hover.destination),
        );
        if !foot_path_zone_precheck(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.team_script_vm,
            self.zone_grid.as_ref(),
            self.resolved_terrain.as_ref(),
            id,
            destination,
            rules,
        )
        .map_err(|cause| hover_error(self.session.binary_frame(), self.session.tick(), id, cause))?
        {
            assign_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            return Ok(());
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(());
        };
        let mission = entity.mission.effective().known();
        let location = ground_pose::position_world_coord(&entity.position);

        if mission != Some(MissionType::Enter)
            && native_xyz_distance(
                location.x.wrapping_sub(destination.x),
                location.y.wrapping_sub(destination.y),
                location.z.wrapping_sub(destination.z),
            ) < rules.general.close_enough
            && matches!(mission, Some(MissionType::Move | MissionType::AreaGuard))
        {
            assign_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            if !hover_alive(&self.substrate.entities, id) {
                return Ok(());
            }
        } else if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|e| e.navigation.path_runtime().retries_left() > 0)
        {
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                entity
                    .navigation
                    .path_runtime_mut()
                    .decrement_retries_left();
            }
        } else {

            assign_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            if !hover_alive(&self.substrate.entities, id) {
                return Ok(());
            }
            Self::play_foot_path_scold(&self.substrate, &mut self.sound_events, id, rules);
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                entity.navigation.path_runtime_mut().clear_scold_latch();
            }
        }

        if !hover_is_moving(&self.substrate.entities, id) {
            self.drop_unfireable_target(id, rules, registry, effects);
        }
        Self::hover_release_head(
            &mut self.substrate,
            &self.path_grid,
            &self.resolved_terrain,
            id,
            rules.ares_form(),
        );
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            hover_stop_moving(entity);
        }
        Ok(())
    }
}

fn hover_can_enter(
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
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    cell: (i16, i16),
    direction: u8,
    rules: &RuleSet,
) -> Result<u8, FrameAdvanceError> {
    let terrain = resolved_terrain.ok_or_else(|| {
        hover_error(
            session.binary_frame(),
            session.tick(),
            id,
            "Hover Can_Enter_Cell requires map cells",
        )
    })?;
    let entity = entities.get(id).ok_or_else(|| {
        hover_error(
            session.binary_frame(),
            session.tick(),
            id,
            "retired Hover Foot",
        )
    })?;
    let cells = NativeCellQuery::canonical(terrain);
    let height = ground_pose::query_object_cell_height(
        &cells,
        ground_pose::position_world_coord(&entity.position),
        entity.on_bridge(),
    );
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
        id,
        terrain.native_cell_identity(cell),
        InfantryEntryArgs {
            direction: i32::from(direction),
            height,
            previous_cell: None,
        },
        rules,
    )
    .map_err(|cause| hover_error(session.binary_frame(), session.tick(), id, cause))
}

impl Simulation {

    fn hover_process_movement(
        &mut self,
        id: u64,
        retry: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        out: &mut HoverProcessOutcome,
        effects: &mut FrameEffects<'_>,
    ) -> Result<u8, FrameAdvanceError> {
        let frame = self.session.binary_frame();

        Self::hover_release_head(
            &mut self.substrate,
            &self.path_grid,
            &self.resolved_terrain,
            id,
            rules.ares_form(),
        );
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(7);
        };
        if entity.parasite.is_paralyzed(frame) {
            return Ok(7);
        }
        let Some(hover) = runtime(entity) else {
            return Ok(0);
        };
        if !hover.is_moving() || hover.destination.is_none() {
            return Ok(0);
        }
        let Some(direction) = path_word(entity, 0) else {

            self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
            return Ok(0);
        };
        if direction == crate::util::direction::TUBE_STEP_DIRECTION {
            if enter_walk_or_hover_tube(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &mut self.lifecycle_test_events,
                &mut self.zone_grid,
                &mut self.path_grid,
                &self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                id,
                rules,
                registry,
            )
            .map_err(|cause| {
                hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
            })? != crate::sim::movement::tube_movement::TubeEntry::Entered
            {

                hover_drop_track(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.ares_tunnels,
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                assign_null_destination(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.ares_tunnels,
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            return Ok(7);
        }
        let location = ground_pose::position_world_coord(&entity.position);
        let current = coord_cell(location);
        let (dx, dy) = DIRECTION_DELTAS[usize::from(direction & 7)];
        let cell = (
            current.0.wrapping_add(dx as i16),
            current.1.wrapping_add(dy as i16),
        );
        let terrain = self.resolved_terrain.as_ref().ok_or_else(|| {
            hover_error(
                self.session.binary_frame(),
                self.session.tick(),
                id,
                "Hover ProcessMovement requires map cells",
            )
        })?;
        let cells = NativeCellQuery::canonical(terrain);

        let mut head = DriveCoord {
            x: i32::from(cell.0) * 256 + 128,
            y: i32::from(cell.1) * 256 + 128,
            z: 0,
        };
        let ground = ground_pose::query_ground_height(&cells, head).map_err(|cause| {
            hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
        })?;
        head.z = if ground + 3 * GROUND_LEVEL_HEIGHT_LEPTONS <= location.z {
            ground + BRIDGE_DECK_HEIGHT_LEPTONS
        } else {
            ground
        };
        let probe = super::super::track_head::offset_head(location, direction);
        let probe_structural = cells.flags(cells.lookup_world(probe.x, probe.y)) & 0x100 != 0;
        if let Some(hover) = self.substrate.hover_mut(id) {
            hover.head = Some(head);
        }

        if !self.pickup_crate_at(id, cell, rules, registry, effects) {

            let in_limbo = self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.lifecycle.in_limbo());
            if !in_limbo {
                if track_survives(&self.substrate.entities, id) {
                    hover_drop_track(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &self.team_script_vm,
                        &self.houses,
                        self.zone_grid.as_ref(),
                        &self.path_grid,
                        &self.resolved_terrain,
                        &self.shared_cell_dummy,
                        self.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.ares_tunnels,
                        &self.trigger_runtime,
                        id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                }
                return Ok(7);
            }
        }

        if !track_survives(&self.substrate.entities, id) {
            return Ok(7);
        }

        let entity = self
            .substrate
            .entities
            .get(id)
            .expect("surviving Hover Foot");
        if probe_structural != entity.on_bridge() {
            self.substrate.latch_foot_68b(id);
        }
        let code = hover_can_enter(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            cell,
            direction,
            rules,
        )?;
        match code {
            0 => {

                out.bridge_state_changed |= self.per_cell_process(
                    id,
                    super::super::PerCellReason::Arrival,
                    rules,
                    registry,
                    effects,
                )?;
                out.per_cell_ran = true;
                if !track_survives(&self.substrate.entities, id) {
                    return Ok(7);
                }
                let in_playfield = self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.in_playfield());
                if in_playfield
                    && let Some(head) =
                        self::hover(&self.substrate.entities, id).and_then(|hover| hover.head)
                {
                    Self::track_raw_mark_at(
                        &mut self.substrate,
                        &self.path_grid,
                        &self.resolved_terrain,
                        id,
                        head,
                        true,
                        rules.ares_form(),
                    );
                }
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    let queue = entity.navigation.path_replay_mut();
                    queue.consume(1);
                    queue.rebase(coord_cell(head));
                }
                Ok(0)
            }
            1 | 7 => {
                uncloak_contacts_at_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.sound_events,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    cell,
                    rules,
                )
                .map_err(|cause| {
                    hover_error(self.session.binary_frame(), self.session.tick(), id, cause)
                })?;
                let mut code = code;
                if retry {
                    self.substrate.hover_halt(id);
                    Self::hover_release_head(
                        &mut self.substrate,
                        &self.path_grid,
                        &self.resolved_terrain,
                        id,
                        rules.ares_form(),
                    );
                    Self::hover_restart_path(&self.session, &mut self.substrate, id);
                    self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
                    code = self.hover_process_movement(id, false, rules, registry, out, effects)?;
                }
                if code != 0 {
                    if let Some(hover) = self.substrate.hover_mut(id) {
                        hover.head = None;
                    }
                    self.substrate.hover_halt(id);
                }
                Ok(code)
            }
            2 => {
                if let Some(hover) = self.substrate.hover_mut(id) {
                    hover.head = None;
                }
                self.substrate.hover_halt(id);
                let entity = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .expect("same Hover Foot");
                let runtime = entity.navigation.path_runtime_mut();
                runtime.latch_blockage(frame, rules.general.blockage_path_delay_ticks);
                if runtime.movement_timer().expired(frame as i32) {
                    entity.navigation.path_replay_mut().clear_live_head();
                }
                let runtime = &entity.navigation.path_runtime_mut();
                let urgency =
                    if runtime.path_blocked() && runtime.blocked_timer().expired(frame as i32) {
                        2
                    } else {
                        1
                    };
                self.hover_path_and_arrival(id, urgency, rules, registry, effects)?;
                Ok(2)
            }
            3 => {
                if let Some(hover) = self.substrate.hover_mut(id) {
                    hover.head = None;
                }
                let _ = crate::sim::gate_runtime::request_gate_open_for_cell(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    (cell.0 as u16, cell.1 as u16),
                    id,
                    rules,
                );
                self.substrate.hover_halt(id);
                Ok(3)
            }
            4 | 5 => {
                if let Some(hover) = self.substrate.hover_mut(id) {
                    hover.head = None;
                }
                if retry {
                    self.substrate.hover_halt(id);
                    Self::hover_restart_path(&self.session, &mut self.substrate, id);
                    self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
                    return self.hover_process_movement(id, false, rules, registry, out, effects);
                }
                self.override_movement_blocker_at(id, cell, rules, registry, effects);
                Ok(code)
            }
            6 => {
                if retry {
                    if let Some(hover) = self.substrate.hover_mut(id) {
                        hover.head = None;
                    }
                    self.substrate.hover_halt(id);
                    Self::hover_restart_path(&self.session, &mut self.substrate, id);
                    self.hover_path_and_arrival(id, 0, rules, registry, effects)?;
                    return self.hover_process_movement(id, false, rules, registry, out, effects);
                }

                let entity = self.substrate.entities.get(id).expect("same Hover Foot");
                let destination = null_coord(runtime(entity).and_then(|hover| hover.destination));
                let close = distance_3d_leptons(
                    [location.x, location.y, location.z],
                    [destination.x, destination.y, destination.z],
                ) < rules.general.close_enough;
                if close && track_stop_band(self.resolved_terrain.as_ref(), location, destination) {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        hover_stop_moving(entity);
                    }
                    assign_null_destination(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &self.team_script_vm,
                        &self.houses,
                        self.zone_grid.as_ref(),
                        &self.path_grid,
                        &self.resolved_terrain,
                        &self.shared_cell_dummy,
                        self.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.ares_tunnels,
                        &self.trigger_runtime,
                        id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    return Ok(7);
                }

                scatter_blocked_track_cell(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    id,
                    cell,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                if let Some(hover) = self.substrate.hover_mut(id) {
                    hover.head = None;
                }
                self.substrate.hover_halt(id);
                Ok(6)
            }
            other => Err(hover_error(
                self.session.binary_frame(),
                self.session.tick(),
                id,
                format!("Can_Enter_Cell code {other}"),
            )),
        }
    }

    fn hover_restart_path(session: &ScenarioSession, substrate: &mut ObjectSubstrate, id: u64) {
        let frame = session.binary_frame();
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity
                .navigation
                .path_runtime_mut()
                .start_movement(frame, 0);
            entity.navigation.path_replay_mut().clear_live_head();
        }
    }
}

impl crate::sim::world::ObjectSubstrate {
    fn hover_mut(&mut self, id: u64) -> Option<&mut HoverRuntime> {
        self.entities.get_mut(id).and_then(runtime_mut)
    }

    fn hover_set_speed(&mut self, id: u64, full: bool) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity
                .foot_speed
                .set_speed_fraction(if full { SIM_ONE } else { SIM_ZERO });
        }
    }

    fn hover_halt(&mut self, id: u64) {
        if let Some(hover) = self.hover_mut(id) {
            hover.zero_speeds();
        }
        self.hover_set_speed(id, false);
    }
}

enum Arrival {

    Return,

    Tail,

    Step,
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn hover_arrival_obeys_the_infantry_destination_receiver() {
        let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[InfantryTypes]\n0=GUARD\n[GUARD]\nStrength=100\nSpeed=4\nSpeedType=Foot\nMovementZone=Infantry\nLocomotor={4A582742-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let house = sim.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house, 0, None, true, 0, 10,
            ));
        let id = sim
            .spawn_object("GUARD", "Americans", 15, 15, 0, &rules)
            .unwrap();
        let destination = crate::sim::components::NavTargetRef::cell(15, 15);
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        let at = ground_pose::position_world_coord(&actor.position);
        let note = actor.note_names();
        actor.navigation.publish_nav_com(Some(destination), note);
        actor.mission_leaf.set_infantry_doing_verified(27).unwrap();
        runtime_mut(actor).unwrap().destination = Some(at);
        sim.hover_path_and_arrival(id, 0, &rules, Some(&registry), &mut FrameEffects::default())
            .unwrap();
        let actor = sim.entities().get(id).unwrap();
        assert_eq!(actor.navigation.nav_com(), Some(destination));
        assert!(runtime(actor).unwrap().destination.is_none());
    }

    #[test]
    fn hover_cell_entry_over_a_dip_stores_the_decks_level() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};

        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0);

        let mut terrain = test_grid(32, 32, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = if (x, y) == (10, 9) { 0 } else { 5 };
            cell
        });
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new((10, 8), 0, true),
            BridgeStampFamily::Nesw,
        );
        sim.install_resolved_terrain_for_new_map(terrain);
        let mut entity = GameEntity::test_default(1, "ROBO", "Americans", 10, 10);
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Hover,
            ),
        );
        sim.substrate.entities.insert(entity);

        hover_step(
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
            1,
            9 * 104,
            256,
            &rules,
            None,
        );

        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (10, 9));
        assert!(entity.on_bridge());
        assert_eq!(entity.position.z(), 9);
    }

}
