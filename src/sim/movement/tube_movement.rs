use super::infantry_entry::InfantryEntryArgs;
use super::track_process::TrackFamily;
use super::{MovementTickStats, PerCellReason, walk_head};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::map::tube_facts::{TubeFact, TubeId};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, NavTargetRef, Position};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::track_path::complete_pending_order;
use crate::sim::movement::walk_head::foot_force_immediate_destination;
use crate::sim::movement::walk_path::walk_stop_moving;
use crate::sim::occupancy::OccupancyGrid;
#[cfg(all(test, tests_sim_movement))]
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::update_techno_discovery_from_shroud;
use crate::sim::world::{FrameAdvanceError, FrameEffects, Simulation};
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO};
use crate::util::native_x87::{NativeF64Bits, X87Chop53, distance_3d_leptons};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LowBridgeTubeMovementState {
    tube_id: TubeId,
    cursor: u8,
    target: DriveCoord,
}

impl LowBridgeTubeMovementState {

    fn entered(index: TubeId, target: DriveCoord) -> Option<Self> {
        let byte = index.0 as u8;
        (byte != u8::MAX).then_some(Self {
            tube_id: TubeId(u16::from(byte)),
            cursor: 0,
            target,
        })
    }

    pub fn tube_id(&self) -> TubeId {
        self.tube_id
    }

    pub(crate) fn cursor(&self) -> u8 {
        self.cursor
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(tube_id: TubeId, cursor: u8, target: DriveCoord) -> Self {
        Self {
            tube_id,
            cursor,
            target,
        }
    }
}

fn movement_tube_at<'a>(
    position: &Position,
    terrain: &'a ResolvedTerrainGrid,
) -> Option<(TubeId, &'a TubeFact)> {
    let id = terrain.cell(position.rx(), position.ry())?.tube_index?;
    let tube = terrain.tube(id)?;
    Some((id, tube))
}

fn tube_exit_centre(tube: &TubeFact) -> DriveCoord {
    DriveCoord {
        x: i32::from(tube.exit.0 as i16) * 256 + 128,
        y: i32::from(tube.exit.1 as i16) * 256 + 128,
        z: 0,
    }
}

fn tube_first_z(
    position: &mut Position,
    on_bridge: bool,
    tube: &TubeFact,
    terrain: &ResolvedTerrainGrid,
    hover: bool,
) -> Result<i32, String> {
    let steps = i32::try_from(tube.path_len()).map_err(|_| "tube path too long")?;
    let [x, y] = ground_pose::position_world_xy(position);
    let cells = NativeCellQuery::canonical(terrain);
    let ground = ground_pose::query_ground_height(&cells, DriveCoord { x, y, z: 0 })?;
    let exit = ground_pose::query_ground_height(&cells, tube_exit_centre(tube))?;
    if position.exact_z_leptons().is_none() {
        let z = if on_bridge {
            ground_pose::deck_surface_z(&cells, cells.lookup_world(x, y), ground)
        } else {
            ground
        };
        position.put_z(z);
    }

    let base = if hover {
        ground_pose::position_world_coord(position).z
    } else {
        ground
    };
    Ok(base.wrapping_add(exit.wrapping_sub(ground) / steps))
}

fn walk_or_hover_tube_target(
    position: &mut Position,
    on_bridge: bool,
    tube: &TubeFact,
    terrain: &ResolvedTerrainGrid,
    hover: bool,
) -> Result<DriveCoord, String> {
    let (dx, dy) = crate::util::direction::cell_delta_unchecked((tube.path_steps[0] & 7) as u8);
    let [x, y] = ground_pose::position_world_xy(position);
    Ok(DriveCoord {
        x: x.wrapping_add(dx.wrapping_mul(256)),
        y: y.wrapping_add(dy.wrapping_mul(256)),
        z: tube_first_z(position, on_bridge, tube, terrain, hover)?,
    })
}

fn track_tube_target(
    position: &mut Position,
    on_bridge: bool,
    tube: &TubeFact,
    terrain: &ResolvedTerrainGrid,
) -> Result<DriveCoord, String> {
    let (dx, dy) = crate::util::direction::cell_delta_unchecked((tube.path_steps[0] & 7) as u8);
    let cell_x = (tube.entry.0 as i16).wrapping_add(dx as i16);
    let cell_y = (tube.entry.1 as i16).wrapping_add(dy as i16);
    Ok(DriveCoord {
        x: i32::from(cell_x) * 256 + 128,
        y: i32::from(cell_y) * 256 + 128,
        z: tube_first_z(position, on_bridge, tube, terrain, false)?,
    })
}

#[derive(PartialEq, Eq)]
pub(super) enum TubeEntry {
    Entered,
    Missing,
    Empty,
}

impl GameEntity {

    pub fn active_tube(&self) -> Option<&LowBridgeTubeMovementState> {
        self.low_bridge_tube_state
            .as_ref()
            .filter(|state| state.tube_id.0 <= i8::MAX as u16)
    }
}

pub(crate) fn walk_tube_head(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Walk tube owner")?;
    if resolved_terrain.as_ref().is_none()
        || actor
            .navigation
            .path_replay()
            .remaining_directions()
            .first()
            != Some(&crate::util::direction::TUBE_STEP_DIRECTION)
    {
        return Ok(false);
    }
    match enter_walk_or_hover_tube(
        playfield_bounds,
        &mut *substrate,
        &*interner,
        &mut *lifecycle_test_events,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        structure_navigation_cells,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        id,
        rules,
        registry,
    )? {
        TubeEntry::Entered => return Ok(true),
        TubeEntry::Empty => return Ok(false),
        TubeEntry::Missing => {}
    }
    if let Some(actor) = substrate.entities.get_mut(id) {
        actor.navigation.path_replay_mut().clear_live_head();
        if let Some(locomotor) = actor.locomotor.as_mut() {
            locomotor.set_step_head(None);
        }
    }
    let answer = walk_stop_moving(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        houses,
        zone_grid_slot.as_ref(),
        &*path_grid_slot,
        &*resolved_terrain,
        shared_cell_dummy,
        overlay_grid.as_ref(),
        ares_firestorm,
        triggers,
        id,
        rules,
    );
    answer?;

    substrate.call_follow_ups.null_destination(id);
    Ok(true)
}

pub(super) fn enter_walk_or_hover_tube(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<TubeEntry, String> {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return Ok(TubeEntry::Missing);
    };
    let actor = substrate.entities.get_mut(id).ok_or("retired tube owner")?;
    let Some((tube_id, tube)) = movement_tube_at(&actor.position, terrain) else {
        return Ok(TubeEntry::Missing);
    };
    if tube.path_len() == 0 {
        return Ok(TubeEntry::Empty);
    }
    let head = tube_exit_centre(tube);
    let hover = actor
        .locomotor
        .as_ref()
        .is_some_and(|l| l.hover_runtime().is_some());
    let on_bridge = actor.on_bridge();
    let target = walk_or_hover_tube_target(&mut actor.position, on_bridge, tube, terrain, hover)?;
    let location = ground_pose::position_world_coord(&actor.position);
    foot_mark_remove(
        playfield_bounds,
        substrate,
        interner,
        lifecycle_test_events,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        id,
        rules,
        registry,
    );
    Simulation::object_raw_receiver_at(
        &mut *substrate,
        &*path_grid_slot,
        &*resolved_terrain,
        id,
        location,
        false,
        rules.ares_form(),
    );
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("retired Walk tube owner")?;
    if let Some(locomotor) = actor.locomotor.as_mut() {
        if let Some(hover) = locomotor.hover_runtime_mut() {
            hover.set_head(Some(head));
        } else {
            locomotor.set_step_head(Some(head));
        }
    }
    let queue = actor.navigation.path_replay_mut();
    if hover {
        queue.accept(super::foot_path::coord_cell(head), 1);
    } else {
        queue.consume(1);
    }
    actor.low_bridge_tube_state = LowBridgeTubeMovementState::entered(tube_id, target);
    Ok(TubeEntry::Entered)
}

pub(crate) fn track_tube_head(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    family: TrackFamily,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return Ok(false);
    };
    let Some(actor) = substrate.entities.get_mut(id) else {
        return Ok(false);
    };
    if actor
        .locomotor
        .as_ref()
        .and_then(|loco| loco.track_progress(family))
        .is_none_or(|progress| progress.turn_index() != -1)
    {
        return Ok(false);
    }
    if actor
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
        != Some(&crate::util::direction::TUBE_STEP_DIRECTION)
    {
        return Ok(false);
    }

    let entry = if let Some((tube_id, tube)) = movement_tube_at(&actor.position, terrain) {
        if tube.path_len() == 0 {
            return Ok(false);
        }
        let on_bridge = actor.on_bridge();
        let target = track_tube_target(&mut actor.position, on_bridge, tube, terrain)?;
        Some((tube_id, tube_exit_centre(tube), target))
    } else {
        None
    };
    foot_mark_remove(
        playfield_bounds,
        substrate,
        interner,
        lifecycle_test_events,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        id,
        rules,
        registry,
    );
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("retired Drive tube owner")?;
    let locomotor = actor
        .locomotor
        .as_mut()
        .ok_or("Drive tube entry lost its locomotor")?;
    if locomotor.track_head(family).is_some() {
        locomotor.store_track_head(family, None);
        locomotor.store_track_valid(family, false);
    }
    let mut progress = locomotor
        .track_progress(family)
        .ok_or("Drive tube entry lost its track state")?;
    match entry {
        Some((tube_id, head, target)) => {
            locomotor.store_track_head(family, Some(head));
            actor.navigation.path_replay_mut().consume(1);
            actor.low_bridge_tube_state = LowBridgeTubeMovementState::entered(tube_id, target);
            locomotor.store_track_valid(family, true);
        }
        None => actor.navigation.path_replay_mut().clear_live_head(),
    }
    progress.retire_selector();
    locomotor.store_track_progress(family, progress);
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TubeTurn {

    Inactive,

    Moved,

    Blocked,

    UnitExit,

    InfantryExit,
}

fn tick_active_tube_object(
    entities: &mut EntityStore,
    entity_id: u64,
    terrain: &ResolvedTerrainGrid,
    occupancy: &OccupancyGrid,
    rules: &RuleSet,
    interner: &StringInterner,
) -> TubeTurn {
    let Some(entity) = entities.get(entity_id) else {
        return TubeTurn::Inactive;
    };
    let Some(mut state) = entity.active_tube().copied() else {
        return TubeTurn::Inactive;
    };
    let Some(tube) = terrain.tube(state.tube_id) else {
        return TubeTurn::Moved;
    };
    let category = entity.category();
    let speed = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| {
            crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed)
        });
    let budget = if category == EntityCategory::Unit {
        speed.wrapping_mul(3) / 2
    } else {
        speed
    };
    let z_step = live_z_step(terrain, tube).unwrap_or(0);

    if usize::from(state.cursor) >= tube.path_len() {
        return tube_end(entity, occupancy);
    }

    let current = ground_pose::object_get_coords(entity, Some(terrain));
    let distance = distance_3d_leptons(
        [current.x, current.y, current.z],
        [state.target.x, state.target.y, state.target.z],
    );
    if distance > budget {
        let raw_step = tube.path_steps[usize::from(state.cursor)];
        let next = advance_amount(current, state.target, budget, raw_step, z_step);
        ground_pose::foot_set_location(entities, entity_id, next, rules, interner);
        return TubeTurn::Moved;
    }

    state.cursor = state.cursor.saturating_add(1);
    if let Some(entity) = entities.get_mut(entity_id) {
        entity.low_bridge_tube_state = Some(state);
    }
    ground_pose::foot_set_location(entities, entity_id, state.target, rules, interner);
    if usize::from(state.cursor) >= tube.path_len() {
        return entities
            .get(entity_id)
            .map_or(TubeTurn::Moved, |entity| tube_end(entity, occupancy));
    }

    let next_raw = tube.path_steps[usize::from(state.cursor)];
    let (dx, dy) = crate::util::direction::cell_delta_unchecked((next_raw & 7) as u8);
    let old_target = state.target;
    state.target.x = state.target.x.wrapping_add(dx.wrapping_mul(256));
    state.target.y = state.target.y.wrapping_add(dy.wrapping_mul(256));
    state.target.z = state.target.z.wrapping_add(z_step);
    let leftover = budget.wrapping_sub(distance);
    let next = advance_amount(old_target, state.target, leftover, next_raw, z_step);
    if let Some(entity) = entities.get_mut(entity_id) {
        entity.low_bridge_tube_state = Some(state);
    }
    ground_pose::foot_set_location(entities, entity_id, next, rules, interner);
    TubeTurn::Moved
}

fn tube_end(entity: &GameEntity, occupancy: &OccupancyGrid) -> TubeTurn {
    if entity.category() == EntityCategory::Infantry {
        return TubeTurn::InfantryExit;
    }
    if occupancy
        .get(entity.position.rx(), entity.position.ry())
        .is_some_and(|cell| cell.iter_layer(MovementLayer::Ground).next().is_some())
    {
        TubeTurn::Blocked
    } else {
        TubeTurn::UnitExit
    }
}

#[derive(Debug, Default)]
pub(crate) struct TubeObjectTurn {
    pub(crate) movement: MovementTickStats,
    pub(crate) bridge_state_changed: bool,

    pub(crate) per_cell_ran: bool,
}

impl Simulation {

    pub(crate) fn tube_object_turn(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<TubeObjectTurn, FrameAdvanceError> {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::MOVEMENT);
        let mut turn = TubeObjectTurn::default();
        complete_pending_order(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return Ok(turn);
        };
        let step = tick_active_tube_object(
            &mut self.substrate.entities,
            id,
            terrain,
            &self.substrate.occupancy,
            rules,
            &self.interner,
        );
        let exit = match step {
            TubeTurn::Inactive => return Ok(turn),
            TubeTurn::Moved => Ok(false),
            TubeTurn::Blocked => self.tube_exit_blocked(id, rules, registry, effects),
            TubeTurn::UnitExit => self.unit_tube_exit(id, rules, registry, effects),
            TubeTurn::InfantryExit => self.infantry_tube_exit(id, rules, registry, effects),
        };
        turn.movement.movers_total = 1;
        turn.bridge_state_changed = exit.map_err(|cause| {
            FrameAdvanceError::new(self.session.tick(), self.session.binary_frame(), id, cause)
        })?;

        turn.per_cell_ran = self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.active_tube().is_none());

        update_techno_discovery_from_shroud(
            &mut self.substrate.entities,
            &self.session,
            &self.fog,
            self.resolved_terrain.as_ref(),
            id,
        );
        Ok(turn)
    }

    fn tube_exit_blocked(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let occupants = self
            .substrate
            .entities
            .get(id)
            .and_then(|actor| {
                self.substrate
                    .occupancy
                    .get(actor.position.rx(), actor.position.ry())
            })
            .map_or_else(crate::sim::occupancy::LayerIds::new, |cell| {
                cell.snapshot_layer(MovementLayer::Ground)
            });
        let mut bridge_state_changed = false;
        for blocker in occupants {
            if self
                .substrate
                .entities
                .get(blocker)
                .is_some_and(tube_exit_scatters)
            {
                bridge_state_changed |= self.scatter(
                    blocker,
                    None,
                    ScatterFlags::new(true, true),
                    rules,
                    registry,
                    effects,
                )?;
            }
        }
        stop_blocked_mover(&mut self.substrate.entities, id);
        Ok(bridge_state_changed)
    }

    fn unit_tube_exit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("Unit tube exit requires map cells")?;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired tube mover")?;
        let state = actor
            .low_bridge_tube_state
            .ok_or("Unit tube exit without a tube")?;
        let tube = terrain
            .tube(state.tube_id)
            .ok_or("Unit tube exit lost its tube")?;
        let at = (actor.position.rx(), actor.position.ry());
        let exit = DriveCoord::cell(tube.exit.0, tube.exit.1, state.target.z);
        let level = {
            let cells = NativeCellQuery::canonical(terrain);
            cells.ground_fields(cells.lookup_world(exit.x, exit.y)).0
        };
        foot_set_location_marked(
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
            exit,
            rules,
            registry,
        );
        if let Some(actor) = self.substrate.entities.get_mut(id) {

            let on_bridge = actor.on_bridge();
            actor.position.store_cell_level(level, on_bridge);
            actor.low_bridge_tube_state = None;
        }
        foot_mark_put(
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
            registry,
        );
        let navcom_names_cell = self.substrate.entities.get(id).is_some_and(|actor| {
            matches!(actor.navigation.nav_com(), Some(NavTargetRef::Cell { rx, ry }) if (rx, ry) == at)
        });
        if navcom_names_cell {
            self.scatter(
                id,
                None,
                ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            )?;
        }
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.seldom.runtime_bridge_transition.latch();
        }
        let bridge_state_changed = self
            .per_cell_process(id, PerCellReason::Arrival, rules, registry, effects)
            .map_err(|error| error.cause)?;
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.foot_speed.set_speed_fraction(SIM_ONE);
        }
        if let Some(terrain) = self.resolved_terrain.as_ref() {
            update_unit_final_facing(
                &mut self.substrate.entities,
                id,
                terrain,
                self.session.binary_frame(),
            );
        }
        Ok(bridge_state_changed)
    }

    fn infantry_tube_exit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("Infantry tube exit requires map cells")?;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired tube mover")?;
        let location = ground_pose::position_world_coord(&actor.position);
        let at = (actor.position.rx(), actor.position.ry());
        let cell = NativeCellQuery::canonical(terrain).lookup_world(location.x, location.y);
        let args = InfantryEntryArgs {
            direction: -1,
            height: 0,
            previous_cell: None,
        };
        if foot_can_enter(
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
            args,
            rules,
        )? != 0
        {
            return self.tube_exit_blocked(id, rules, registry, effects);
        }

        let out = Self::place_infantry_in_ground_cell(
            &self.interner,
            &mut self.scenario_rng,
            &self.substrate,
            &self.resolved_terrain,
            rules,
            location,
        )
        .map_or(DriveCoord { x: 0, y: 0, z: 0 }, |spot| {
            walk_head::selected_head(location, spot, 0, false)
        });
        let (exit, level) = {
            let cells = NativeCellQuery::canonical(
                self.resolved_terrain
                    .as_ref()
                    .ok_or("Infantry tube exit requires map cells")?,
            );
            let exit = DriveCoord {
                z: ground_pose::query_ground_height(&cells, out)?,
                ..out
            };
            (
                exit,
                cells.ground_fields(cells.lookup_world(exit.x, exit.y)).0,
            )
        };
        ground_pose::foot_set_location(
            &mut self.substrate.entities,
            id,
            exit,
            rules,
            &self.interner,
        );
        if let Some(actor) = self.substrate.entities.get_mut(id) {

            actor
                .seldom
                .sub_cell
                .hold(cell_kernel::infantry_preferred_spot(
                    cell_kernel::CellQueryPoint {
                        x: exit.x,
                        y: exit.y,
                    },
                ));
            let on_bridge = actor.on_bridge();
            actor.position.store_cell_level(level, on_bridge);
        }
        let forced = foot_force_immediate_destination(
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
            &self.trigger_runtime,
            id,
            None,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);
        forced?;
        if let Some(locomotor) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|actor| actor.locomotor.as_mut())
        {
            locomotor.stop_movement_animation();
        }
        foot_mark_put(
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
            registry,
        );
        if let Some(actor) = self.substrate.entities.get(id) {
            let location = ground_pose::position_world_coord(&actor.position);
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                id,
                location,
                true,
                rules.ares_form(),
            );
        }

        let navcom_names_cell = self.substrate.entities.get(id).is_some_and(|actor| {
            matches!(actor.navigation.nav_com(), Some(NavTargetRef::Cell { rx, ry }) if (rx, ry) == at)
        });
        let mut bridge_state_changed = false;
        if navcom_names_cell {
            bridge_state_changed = self.scatter(
                id,
                None,
                ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            )?;
        } else if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.foot_speed.set_speed_fraction(SIM_ONE);
        }
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.low_bridge_tube_state = None;
            actor.seldom.runtime_bridge_transition.latch();
        }
        bridge_state_changed |= self
            .per_cell_process(id, PerCellReason::Arrival, rules, registry, effects)
            .map_err(|error| error.cause)?;
        Ok(bridge_state_changed)
    }
}

fn tube_exit_scatters(blocker: &GameEntity) -> bool {
    matches!(
        blocker.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && blocker.locomotor.is_some()
        && super::motion_query::is_moving(blocker) != Some(true)
}

fn stop_blocked_mover(entities: &mut EntityStore, entity_id: u64) {
    if let Some(entity) = entities.get_mut(entity_id) {
        entity.foot_speed.set_speed_fraction(SIM_ZERO);
    }
}

fn update_unit_final_facing(
    entities: &mut EntityStore,
    entity_id: u64,
    terrain: &ResolvedTerrainGrid,
    native_frame: u32,
) {
    let Some(entity) = entities.get_mut(entity_id) else {
        return;
    };
    let Some(tube) = terrain
        .cell(entity.position.rx(), entity.position.ry())
        .and_then(|cell| cell.tube_index)
        .and_then(|tube_id| terrain.tube(tube_id))
    else {
        return;
    };
    let q32 = tube.direction.wrapping_shl(13).wrapping_sub(0x6001) & 0xffff_e000_u32 as i32;
    entity.body_facing.snap(q32 as u16, native_frame);
}

fn live_z_step(terrain: &ResolvedTerrainGrid, tube: &TubeFact) -> Option<i32> {
    let count = i32::try_from(tube.path_len()).ok()?;
    if count == 0 {
        return None;
    }
    let entry = floor_at_cell_center(terrain, tube.entry)?;
    let exit = floor_at_cell_center(terrain, tube.exit)?;
    Some(exit.wrapping_sub(entry) / count)
}

fn floor_at_cell_center(terrain: &ResolvedTerrainGrid, cell: (u16, u16)) -> Option<i32> {
    let center = DriveCoord::cell(cell.0, cell.1, 0);
    ground_pose::ground_surface_z_at([center.x, center.y], false, Some(terrain), None)
}

fn advance_amount(
    base: DriveCoord,
    target: DriveCoord,
    amount: i32,
    raw_step: i32,
    z_step: i32,
) -> DriveCoord {
    let facing = crate::util::direction_tables::facing16_from_delta(
        target.x.wrapping_sub(base.x),
        target.y.wrapping_sub(base.y),
    );

    let [x, y] = crate::util::native_trig::facing_step_world_xy([base.x, base.y], facing, amount);
    let amount_x87 = X87Chop53::load_i32(amount);

    let nominal_bits = if raw_step & 1 == 0 {
        256.0_f64.to_bits()
    } else {
        0x4076_a09e_667f_3bcd
    };
    let nominal = X87Chop53::load_f64(NativeF64Bits::from_bits(nominal_bits))
        .expect("nominal tube segment length is finite");
    let ratio = X87Chop53::div(amount_x87, nominal).expect("nominal length is nonzero");
    let z_delta = X87Chop53::mul(ratio, X87Chop53::load_i32(z_step));
    let z = X87Chop53::ftol_i64(X87Chop53::add(X87Chop53::load_i32(base.z), z_delta))
        .expect("tube Z fits i32") as i32;
    DriveCoord { x, y, z }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::map::tube_facts::TubeSource;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::occupancy::VEHICLE_OCCUPATION_BIT;

    fn flat_cell(rx: u16, ry: u16, tube_index: Option<TubeId>) -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            tube_index,
            ..crate::map::resolved_terrain::test_loader_clear_cell(rx, ry)
        }
    }

    fn explicit_terrain(path: Vec<i32>) -> ResolvedTerrainGrid {
        let exit = path.len() as u16;
        tube_terrain(path, exit)
    }

    fn tube_terrain(path: Vec<i32>, exit: u16) -> ResolvedTerrainGrid {
        let mut cells = Vec::new();
        for x in 0..=3 {
            cells.push(flat_cell(x, 0, (x == 0).then_some(TubeId(0))));
        }
        ResolvedTerrainGrid::from_cells_with_tubes(
            4,
            1,
            cells,
            vec![TubeFact {
                entry: (0, 0),
                exit: (exit, 0),
                direction: 2,
                path_steps: path,
                source: TubeSource::ExplicitMap,
            }],
        )
    }

    fn unit(id: u64) -> GameEntity {
        unit_of(id, "MTNK")
    }

    fn unit_of(id: u64, kind: &str) -> GameEntity {
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            id,
            0,
            0,
            0,
            0,
            crate::sim::intern::test_intern("Americans"),
            Health::new(100),
            crate::sim::intern::test_intern(kind),
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.lifecycle.set_cell_marked_for_test(true);
        entity.locomotor = Some(LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ));
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .ensure_installed_track_state();
        entity
    }

    fn infantry_at_tube_end() -> (Simulation, RuleSet) {
        use crate::rules::ini_parser::IniFile;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=APC\n[AircraftTypes]\n[BuildingTypes]\n\
             [E1]\nStrength=100\nSpeed=4\n[APC]\nStrength=100\nSpeed=4\n",
        ))
        .expect("rules");
        let mut terrain = explicit_terrain(vec![2, 2]);
        for x in 0..=3 {
            terrain.cell_mut_for_test(x, 0).unwrap().speed_costs.foot =
                Some(crate::util::native_x87::NativeF32Bits::ONE);
        }
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let kind = sim.interner.intern("E1");
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            1,
            2,
            0,
            0,
            0,
            owner,
            Health::new(100),
            kind,
            EntityCategory::Infantry,
            0,
            5,
            true,
        );
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.lifecycle.set_cell_marked_for_test(false);
        let spot = DriveCoord {
            x: 2 * 256 + 64,
            y: 192,
            z: 0,
        };
        entity.position.put_location(spot);
        let mut walk = crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Walk,
        );
        walk.set_step_head(Some(spot));
        walk.begin_walk_motion();

        walk.set_step_head(Some(DriveCoord::cell(2, 0, 0)));
        entity.locomotor = Some(walk);
        entity.low_bridge_tube_state = Some(LowBridgeTubeMovementState {
            tube_id: TubeId(0),
            cursor: 2,
            target: spot,
        });
        sim.substrate.entities.insert(entity);
        *sim.resolved_terrain = Some(terrain);
        (sim, rules)
    }

    #[test]
    fn infantry_leaves_a_tube_at_the_floor_of_its_spot() {
        let (mut sim, rules) = infantry_at_tube_end();
        sim.set_playfield_bounds_for_test(Some(crate::sim::arena_fixture::OPEN_PLAYFIELD));
        let rider = sim.substrate.entities.get_mut(1).unwrap();
        rider.set_in_playfield(false);
        rider
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(3, 0)));
        sim.resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(2, 0)
            .unwrap()
            .slope_type = 1;
        let turn = sim
            .tube_object_turn(1, &rules, None, &mut FrameEffects::default())
            .expect("tube turn");
        assert!(turn.per_cell_ran);
        assert_eq!(turn.movement.movers_total, 1);
        let owner = sim.substrate.entities.get(1).unwrap();
        assert!(owner.low_bridge_tube_state.is_none());
        assert_eq!(
            owner.locomotor.as_ref().unwrap().walk_animation_moving(),
            Some(false)
        );
        assert_eq!(owner.sub_cell(), Some(3));
        assert_eq!(
            ground_pose::position_world_coord(&owner.position),
            DriveCoord {
                x: 2 * 256 + 64,
                y: 192,
                z: 26
            }
        );
        assert!(owner.lifecycle.cell_marked());
        assert!(sim.substrate.occupancy.contains_entity(2, 0, 1));
        assert_eq!(
            sim.substrate.raw_cell_occupation.bits_at(
                crate::sim::occupancy::RawCellKey::Real(2, 0),
                MovementLayer::Ground
            ),
            1 << 3
        );
        assert_eq!(owner.foot_speed.applied_fraction(), SIM_ONE);
        assert!(owner.seldom.runtime_bridge_transition.pending_mismatch());
        assert!(owner.in_playfield());
    }

    fn infantry_walking_into(rx: u16) -> (Simulation, RuleSet) {
        let (mut sim, rules) = infantry_at_tube_end();
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let spot = DriveCoord {
            x: i32::from(rx) * 256 + 64,
            y: 192,
            z: 0,
        };
        let infantry = sim.substrate.entities.get_mut(1).unwrap();
        infantry.low_bridge_tube_state = None;
        infantry.locomotor.as_mut().unwrap().set_step_head(None);
        infantry.position.put_location(spot);
        infantry.set_sub_cell(Some(3));
        infantry.navigation.set_path_replay_for_test(
            crate::sim::components::FootPathQueue::for_test(vec![8, 2], 0, Some((0, 0))),
        );
        infantry
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 3, ry: 0 }));
        infantry
            .locomotor
            .as_mut()
            .unwrap()
            .set_walk_destination(Some(DriveCoord::cell(3, 0, 0)));
        sim.add_entity_occupancy(1);
        Simulation::object_raw_receiver_at(
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            1,
            spot,
            true,
            rules.ares_form(),
        );
        (sim, rules)
    }

    #[test]
    fn the_exit_releases_the_head_the_entry_stored() {
        let (mut sim, rules) = infantry_walking_into(0);
        let owner = sim.interner.intern("Americans");
        let kind = sim.interner.intern("E1");
        let mut friend = GameEntity::new_at_frame_zero_for_test(
            2,
            2,
            0,
            0,
            0,
            owner,
            Health::new(100),
            kind,
            EntityCategory::Infantry,
            0,
            5,
            true,
        );
        let centre = DriveCoord::cell(2, 0, 0);
        friend.position.put_location(centre);
        friend.set_sub_cell(Some(0));
        friend.locomotor = Some(LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Walk,
        ));
        sim.substrate.entities.insert(friend);
        sim.add_entity_occupancy(2);
        Simulation::object_raw_receiver_at(
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            2,
            centre,
            true,
            rules.ares_form(),
        );
        let exit_bits = |sim: &Simulation| {
            sim.substrate.raw_cell_occupation.bits_at(
                crate::sim::occupancy::RawCellKey::Real(2, 0),
                MovementLayer::Ground,
            )
        };
        assert_eq!(exit_bits(&sim), 1);

        sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
            .expect("Walk Process");
        let mut turns = 0;
        while sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .low_bridge_tube_state
            .is_some()
        {
            sim.tube_object_turn(1, &rules, None, &mut FrameEffects::default())
                .expect("tube turn");
            turns += 1;
            assert!(turns < 1000, "the tube's two steps end");
        }
        let infantry = sim.substrate.entities.get(1).unwrap();
        assert_eq!(infantry.sub_cell(), Some(3));
        assert_eq!(infantry.locomotor.as_ref().unwrap().step_head(), None);
        assert_eq!(exit_bits(&sim), 1 << 3, "the centre's bit is released");
    }

    #[test]
    fn a_tube_word_without_a_tube_stops_the_infantryman() {
        let (mut sim, rules) = infantry_walking_into(1);
        sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
            .expect("Walk Process");
        let infantry = sim.substrate.entities.get(1).unwrap();
        assert!(infantry.low_bridge_tube_state.is_none());
        assert!(
            infantry
                .navigation
                .path_replay()
                .remaining_directions()
                .is_empty()
        );
        let walk = infantry.locomotor.as_ref().unwrap();
        assert_eq!(walk.step_head(), None);
        assert_eq!(walk.walk_destination(), None);
        assert_eq!(infantry.navigation.nav_com(), None);
        assert!(sim.substrate.occupancy.contains_entity(1, 0, 1));
        assert_eq!(
            ground_pose::position_world_coord(&infantry.position),
            DriveCoord {
                x: 256 + 64,
                y: 192,
                z: 0
            }
        );
    }

    fn vehicle_bits(raw_occupation: &RawCellOccupationGrid, rx: u16) -> u8 {
        raw_occupation.bits_at(
            crate::sim::occupancy::RawCellKey::Real(rx, 0),
            MovementLayer::Ground,
        ) & VEHICLE_OCCUPATION_BIT
    }

    fn unit_driving_into(rx: u16) -> (Simulation, RuleSet) {
        unit_driving_on(rx, explicit_terrain(vec![2, 2]))
    }

    fn unit_driving_on(rx: u16, terrain: ResolvedTerrainGrid) -> (Simulation, RuleSet) {
        use crate::rules::ini_parser::IniFile;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n0=APC\n[AircraftTypes]\n[BuildingTypes]\n\
             [APC]\nStrength=100\nSpeed=4\n",
        ))
        .expect("rules");
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let kind = sim.interner.intern("APC");
        let mut vehicle = unit(1);
        vehicle.set_owner_for_test(owner);
        vehicle.set_type_ref_for_test(kind);
        vehicle.mission.set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
            0,
        );
        vehicle.lifecycle.set_cell_marked_for_test(false);
        vehicle.position.put_location(DriveCoord::cell(rx, 0, 0));
        vehicle.navigation.set_path_replay_for_test(
            crate::sim::components::FootPathQueue::for_test(vec![8, 2], 0, Some((rx as i16, 0))),
        );
        vehicle
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 3, ry: 0 }));
        let locomotor = vehicle.locomotor.as_mut().unwrap();
        locomotor.store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(rx, 0, 0)));
        locomotor.store_track_valid(TrackFamily::Drive, true);
        sim.substrate.entities.insert(vehicle);
        *sim.resolved_terrain = Some(terrain);
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        sim.add_entity_occupancy(1);
        assert!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .lifecycle
                .cell_marked()
        );
        assert_ne!(vehicle_bits(&sim.substrate.raw_cell_occupation, rx), 0);
        (sim, rules)
    }

    #[test]
    fn a_tube_word_takes_a_drive_unit_into_the_tube() {
        let (mut sim, rules) = unit_driving_into(0);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .position
            .put_location(DriveCoord {
                x: 60,
                y: 200,
                z: 0,
            });
        assert_eq!(
            track_tube_head(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &sim.interner,
                &mut sim.lifecycle_test_events,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                1,
                TrackFamily::Drive,
                &rules,
                None
            ),
            Ok(true)
        );
        let vehicle = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            vehicle.low_bridge_tube_state,
            Some(LowBridgeTubeMovementState {
                tube_id: TubeId(0),
                cursor: 0,
                target: DriveCoord::cell(1, 0, 0),
            })
        );
        let locomotor = vehicle.locomotor.as_ref().unwrap();
        assert_eq!(
            locomotor.track_head(TrackFamily::Drive),
            Some(DriveCoord::cell(2, 0, 0))
        );
        assert_eq!(locomotor.track_valid(TrackFamily::Drive), Some(true));
        assert_eq!(
            locomotor
                .track_progress(TrackFamily::Drive)
                .unwrap()
                .turn_index(),
            -1
        );
        assert!(!vehicle.lifecycle.cell_marked());
        assert!(!sim.substrate.occupancy.contains_entity(0, 0, 1));
        assert_eq!(vehicle_bits(&sim.substrate.raw_cell_occupation, 0), 0);
        assert!(vehicle.foot_occupation_enabled.get());
        assert_eq!(vehicle.navigation.path_replay().remaining_directions(), [2]);
        assert_eq!(
            vehicle.navigation.path_replay().reference_cell(),
            Some((0, 0))
        );
        assert_eq!(
            vehicle.navigation.nav_com(),
            Some(NavTargetRef::Cell { rx: 3, ry: 0 })
        );
    }

    #[test]
    fn hover_enters_at_its_live_altitude_and_rebases_the_path() {
        let (mut sim, rules) = unit_driving_into(0);
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        let mut loco =
            LocomotorState::for_test_kind(crate::rules::locomotor_type::LocomotorKind::Hover);
        *loco.hover_runtime_mut().unwrap() =
            crate::sim::movement::hover::HoverRuntime::moving_for_test(
                Some(DriveCoord::cell(3, 0, 0)),
                NativeF64Bits::ONE,
            );
        unit.locomotor = Some(loco);
        unit.position.put_location(DriveCoord {
            x: 60,
            y: 200,
            z: 42,
        });
        sim.hover_move_to_path_step(1, &rules, &mut FrameEffects::default())
            .unwrap();
        let unit = sim.substrate.entities.get(1).unwrap();
        let transit = unit.low_bridge_tube_state.expect("Hover entered the tube");
        assert_eq!(
            transit.target,
            DriveCoord {
                x: 316,
                y: 200,
                z: 42
            }
        );
        assert_eq!(
            unit.locomotor.as_ref().unwrap().step_head(),
            Some(DriveCoord::cell(2, 0, 0))
        );
        assert_eq!(unit.navigation.path_replay().reference_cell(), Some((2, 0)));
        assert_eq!(unit.navigation.path_replay().remaining_directions(), [2]);
        assert_eq!(vehicle_bits(&sim.substrate.raw_cell_occupation, 0), 0);
    }

    #[test]
    fn tube_movement_uses_the_low_three_bits_of_each_authored_word() {
        let (mut sim, rules) = unit_driving_on(0, explicit_terrain(vec![10, -6]));
        assert!(
            track_tube_head(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &sim.interner,
                &mut sim.lifecycle_test_events,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                1,
                TrackFamily::Drive,
                &rules,
                None
            )
            .unwrap()
        );
        let unit = sim.substrate.entities.get_mut(1).unwrap();
        let first = unit.low_bridge_tube_state.unwrap().target;
        assert_eq!(first, DriveCoord::cell(1, 0, 0));
        unit.position.put_location(first);
        sim.tube_object_turn(1, &rules, None, &mut FrameEffects::default())
            .unwrap();
        let state = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .low_bridge_tube_state
            .unwrap();
        assert_eq!((state.cursor, state.target), (1, DriveCoord::cell(2, 0, 0)));
    }

    #[test]
    fn a_large_map_tube_index_keeps_the_native_byte_at_entry() {
        for (index, retained, advances) in [
            (128, Some(128), false),
            (255, None, false),
            (256, Some(0), true),
        ] {
            let cells = (0..4)
                .map(|x| flat_cell(x, 0, (x == 0).then_some(TubeId(index))))
                .collect();
            let routes =
                vec![TubeFact::explicit((0, 0), (2, 0), 2, vec![2, 2]); usize::from(index) + 1];
            let (mut sim, rules) = unit_driving_on(
                0,
                ResolvedTerrainGrid::from_cells_with_tubes(4, 1, cells, routes),
            );
            let mut effects = FrameEffects::default();
            assert!(
                track_tube_head(
                    sim.playfield_bounds(),
                    &mut sim.substrate,
                    &sim.interner,
                    &mut sim.lifecycle_test_events,
                    &mut sim.zone_grid,
                    &mut sim.path_grid,
                    &sim.structure_navigation_cells,
                    &mut sim.resolved_terrain,
                    &mut sim.overlay_grid,
                    1,
                    TrackFamily::Drive,
                    &rules,
                    None
                )
                .unwrap()
            );
            let unit = sim.substrate.entities.get(1).unwrap();
            assert_eq!(unit.low_bridge_tube_state.map(|s| s.tube_id.0), retained);
            assert_eq!(unit.navigation.path_replay().remaining_directions(), [2]);
            let before = ground_pose::position_world_coord(&unit.position);
            sim.tube_object_turn(1, &rules, None, &mut effects).unwrap();
            assert_eq!(
                ground_pose::position_world_coord(&sim.substrate.entities.get(1).unwrap().position)
                    != before,
                advances
            );
        }
    }

    fn unit_at_tube_end() -> (Simulation, RuleSet) {
        let (mut sim, rules) = unit_driving_into(2);
        sim.remove_entity_occupancy(1);
        let vehicle = sim.substrate.entities.get_mut(1).unwrap();
        vehicle.navigation.set_path_replay_for_test(
            crate::sim::components::FootPathQueue::for_test(vec![8, 2], 1, Some((0, 0))),
        );
        vehicle.low_bridge_tube_state = Some(LowBridgeTubeMovementState {
            tube_id: TubeId(0),
            cursor: 2,
            target: DriveCoord::cell(2, 0, 0),
        });
        assert!(!vehicle.lifecycle.cell_marked());
        assert_eq!(vehicle_bits(&sim.substrate.raw_cell_occupation, 2), 0);
        (sim, rules)
    }

    #[test]
    fn a_unit_leaves_a_tube_through_mark() {
        let (mut sim, rules) = unit_at_tube_end();
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .set_in_playfield(false);
        let turn = sim
            .tube_object_turn(1, &rules, None, &mut FrameEffects::default())
            .expect("tube turn");
        assert!(turn.per_cell_ran);
        let vehicle = sim.substrate.entities.get(1).unwrap();
        assert!(vehicle.low_bridge_tube_state.is_none());
        assert_eq!(
            ground_pose::position_world_coord(&vehicle.position),
            DriveCoord::cell(2, 0, 0)
        );
        assert!(vehicle.lifecycle.cell_marked());
        assert!(sim.substrate.occupancy.contains_entity(2, 0, 1));
        assert_ne!(vehicle_bits(&sim.substrate.raw_cell_occupation, 2), 0);
        assert!(vehicle.seldom.runtime_bridge_transition.pending_mismatch());
        assert!(vehicle.in_playfield());
        assert_eq!(vehicle.foot_speed.applied_fraction(), SIM_ONE);
        assert_eq!(
            vehicle.navigation.nav_com(),
            Some(NavTargetRef::Cell { rx: 3, ry: 0 })
        );
    }

    #[test]
    fn tube_only_turns_promote_campaign_discovery_without_cell_entry() {

        for (mut sim, rules) in [infantry_at_tube_end(), unit_at_tube_end()] {
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Campaign);
            let player = sim.intern("Russians");
            sim.session.set_current_house_for_test(Some(player));
            *sim.fog = crate::sim::vision::FogState::new(4, 1);
            sim.fog.reveal_all_for_owner(player);
            let rider = sim.substrate.entities.get_mut(1).unwrap();
            rider.position.put_location(DriveCoord::cell(0, 0, 0));
            rider.low_bridge_tube_state = Some(LowBridgeTubeMovementState {
                tube_id: TubeId(0),
                cursor: 0,
                target: DriveCoord::cell(2, 0, 0),
            });
            assert!(!rider.seldom.discovery.discovered_by_current_house());
            let turn = sim
                .tube_object_turn(1, &rules, None, &mut FrameEffects::default())
                .unwrap();
            assert!(
                !turn.per_cell_ran,
                "movement inside the tube has no cell entry"
            );
            let rider = sim.substrate.entities.get(1).unwrap();
            assert!(rider.low_bridge_tube_state.is_some());
            assert!(!rider.lifecycle.cell_marked());
            assert!(rider.seldom.discovery.discovered_by_current_house());
            assert!(!rider.seldom.discovery.discovered_by_other_house());
        }
    }
}
