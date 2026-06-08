use super::foot_path::{FindPathResult, FootPathOutcome, coord_cell};
use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::movement_tick::FootPathRequest;
use super::path_batch::WaitingRequest;
use super::track_fresh_dispatch::{
    FreshDispatch, FreshStage, coerce_entry_code, dispatch_entry, normalize_second_direction,
};
use super::track_path::{clear_track_head, track_destination, track_destination_or_null};
use super::track_process::TrackFamily;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::mission_data::MissionType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::native_xyz_distance;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::cell_contact::uncloak_contacts_at_cell;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_query_lift;
use crate::sim::movement::foot_mark::foot_mark_query_restore;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::path_batch::answered_recursion;
use crate::sim::movement::path_batch::batched_code2_urgency;
use crate::sim::movement::scatter::scatter_cell_objects;
use crate::sim::movement::track_host::leave_crate_pickup;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::track_path::track_owner_alive;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::cell_overlay;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::util::direction::TUBE_STEP_DIRECTION;
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEVELS, GROUND_LEVEL_HEIGHT_LEPTONS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProcessMovementArgs {

    pub allow_retry: bool,

    pub force_single: bool,
}

impl ProcessMovementArgs {

    pub(crate) const OUTER: Self = Self {
        allow_retry: true,
        force_single: false,
    };

    const RETRY: Self = Self {
        allow_retry: false,
        force_single: false,
    };

    fn waiting_request(self) -> WaitingRequest {
        match self {
            Self {
                allow_retry,
                force_single: true,
            } => WaitingRequest::StraightReentry { allow_retry },
            Self {
                allow_retry: false, ..
            } => WaitingRequest::RetryRecursion,
            Self {
                allow_retry: true, ..
            } => WaitingRequest::NoQueue,
        }
    }

    fn of_recursion(request: WaitingRequest) -> Option<Self> {
        match request {
            WaitingRequest::RetryRecursion => Some(Self::RETRY),
            WaitingRequest::StraightReentry { allow_retry } => Some(Self {
                allow_retry,
                force_single: true,
            }),
            WaitingRequest::NoQueue | WaitingRequest::Code2Ladder { .. } => None,
        }
    }
}

struct FreshCall<'a> {
    id: u64,
    family: TrackFamily,
    args: ProcessMovementArgs,
    rules: &'a RuleSet,
    frame_effects: FrameEffects<'a>,
}

fn path_word(entity: &GameEntity, index: usize) -> Option<u8> {
    entity
        .navigation
        .path_replay()
        .remaining_directions()
        .get(index)
        .copied()
}

impl Simulation {

    pub(crate) fn run_track_process_movement(
        &mut self,
        id: u64,
        family: TrackFamily,
        args: ProcessMovementArgs,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let mut call = FreshCall {
            id,
            family,
            args,
            rules,
            frame_effects: frame_effects.reborrow(),
        };
        self.track_process_movement(&mut call)
    }

    fn track_process_movement(&mut self, call: &mut FreshCall<'_>) -> Result<bool, String> {
        let id = call.id;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship Process_Movement owner")?;
        let head = path_word(actor, 0);
        let (moving, _) = super::track_head::motion_state(actor, call.family);

        if !moving && head.is_none() {
            let mission = actor.mission.effective().known();
            let actor = self
                .substrate
                .entities
                .get_mut(id)
                .expect("same Process_Movement owner");
            clear_track_head(actor);
            if mission == Some(MissionType::Move) {
                return Ok(crate::sim::world::enter_idle_mode(
                    self,
                    id,
                    call.rules,
                    Some(call.rules.overlay_registry()),
                    &mut call.frame_effects,
                ));
            }
            return Ok(false);
        }

        if track_destination(actor).is_none() {
            return Ok(false);
        }

        if super::locomotor_owner::owner_is_warping(actor) {
            return Ok(false);
        }

        if actor.spawn_manager().is_some_and(|manager| {
            manager.count_launched_missiles(&self.substrate.entities, call.rules, &self.interner)
                > 0
        }) {
            return Ok(false);
        }

        if actor.parasite.is_paralyzed(self.session.binary_frame()) {
            return Ok(false);
        }
        let head = if head.is_some() {
            if let Some(destination) = track_destination(actor) {
                self.substrate.trim_path_for_object_navcom(id, destination);
            }
            self.substrate
                .entities
                .get(id)
                .and_then(|actor| path_word(actor, 0))
        } else {
            None
        };
        match head {

            None => self.track_no_queue_arm(call),
            Some(direction) => self.track_fresh_arm(call, direction),
        }
    }

    fn track_no_queue_arm(&mut self, call: &mut FreshCall<'_>) -> Result<bool, String> {
        let id = call.id;
        let frame = self.session.binary_frame() as i32;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship no-queue owner")?;

        if !actor
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame)
        {
            return Ok(false);
        }
        let destination = track_destination(actor).ok_or("no-queue arm without destination")?;

        let resumed = answered_recursion(self.path_batch.as_ref(), id)
            .and_then(ProcessMovementArgs::of_recursion);
        if Self::defer_path_search(
            &mut self.path_batch,
            &self.resolved_terrain,
            &self.overlay_grid,
            &self.substrate.entities,
            id,
            call.args.waiting_request(),
        ) {
            return Ok(false);
        }
        let args = resumed.unwrap_or(call.args);
        let call = &mut call.with_args(args);
        let request = track_path_request(
            self.playfield_bounds(),
            &self.substrate.entities,
            call,
            destination,
            0,
        )?;
        match self.run_track_path_request(
            &request,
            call.rules,
            Some(call.rules.overlay_registry()),
            &mut call.frame_effects,
        )? {
            FootPathOutcome::Deleted => Ok(true),
            FootPathOutcome::Returned => Ok(false),
            FootPathOutcome::Resume => {
                let head = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|actor| path_word(actor, 0));
                match head {
                    Some(direction) => self.track_fresh_arm(call, direction),
                    None => Ok(false),
                }
            }
        }
    }
}

fn track_path_request(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    call: &mut FreshCall<'_>,
    destination: DriveCoord,
    urgency: u8,
) -> Result<FootPathRequest, String> {
    FootPathRequest::track(entities, call.id, destination, urgency, playfield_bounds)
        .ok_or_else(|| "retired Drive/Ship Find_Path requester".into())
}

impl Simulation {

    fn track_fresh_arm(&mut self, call: &mut FreshCall<'_>, direction: u8) -> Result<bool, String> {
        let id = call.id;
        let rules = call.rules;

        if direction == TUBE_STEP_DIRECTION {
            return Ok(false);
        }
        let frame = self.session.binary_frame();
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("Drive/Ship fresh arm requires map cells")?;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship fresh owner")?;

        let location = ground_pose::position_world_coord(&actor.position);
        let candidate = super::track_head::offset_head(location, direction);
        let cell = coord_cell(candidate);

        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let height = ground_pose::query_object_cell_height(&cells, location, actor.on_bridge());

        let bridge_mismatch = (cells.flags(cells.lookup(cell)) & 0x100 != 0) != actor.on_bridge();
        let door_closed = actor.door_phase() == crate::sim::door::DoorPhase::ClosedStable;
        if bridge_mismatch {
            self.substrate.latch_foot_68b(id);
        }

        if !door_closed {
            return Ok(false);
        }

        if !crate::sim::gate_runtime::request_gate_open_for_cell(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            (cell.0 as u16, cell.1 as u16),
            id,
            rules,
        ) {
            return Ok(false);
        }

        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship fresh owner")?;
        if !fresh_heading_ready(actor.body_facing_current(frame), direction) {
            Self::track_do_turn(
                &self.session,
                &mut self.substrate,
                id,
                u16::from(direction) << 13,
            );
            return Ok(false);
        }

        let code = if coord_cell(location) == cell {
            foot_mark_remove(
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
                Some(call.rules.overlay_registry()),
            );
            let code = track_can_enter(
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
                rules,
                cell,
                direction,
                height,
            )?;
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
                Some(call.rules.overlay_registry()),
            );
            code
        } else {
            let registry = Some(call.rules.overlay_registry());
            let marked = foot_mark_query_lift(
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
            );
            let code = track_can_enter(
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
                rules,
                cell,
                direction,
                height,
            );
            foot_mark_query_restore(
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
                marked,
            );
            code?
        };
        let object = track_object(&self.substrate.entities, &self.interner, id, rules)?;
        let overlay = track_overlay(
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            cell,
        );

        let code = coerce_entry_code(
            code,
            object.is_train,
            object.crusher,
            overlay.map_or(-1, i32::from),
        )
        .ok_or("Unit+1AC answered outside 0..7")?;

        let crush_overlay = code == 0
            && overlay.is_some_and(|overlay| {
                overlay_flags(Some(call.rules.overlay_registry()), overlay).is_some_and(
                    |(crushable, wall)| {
                        crushable || (wall && object.movement_zone == MovementZone::CrusherAll)
                    },
                )
            });
        let dispatch = dispatch_entry(FreshStage::First, code, call.args.allow_retry, true)
            .ok_or("fresh dispatch outside 0..7")?;
        match dispatch {
            FreshDispatch::Accept => {
                self.track_fresh_accept(call, direction, candidate, cell, height, crush_overlay)
            }
            FreshDispatch::UncloakContacts { retry } => {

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
                )?;
                if retry.is_some() {
                    self.substrate.clear_path_head(id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }

                self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects);
                Ok(false)
            }
            FreshDispatch::BlockedDelay => self.track_blocked_delay(call),
            FreshDispatch::Gate { .. } => {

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
                self.substrate.track_first_rejected_tail(id);
                Ok(false)
            }
            FreshDispatch::WallOrObject { retry } => {
                self.substrate.clear_track_head_of(id);
                if retry.is_some() {

                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }

                self.override_movement_blocker_at(
                    call.id,
                    cell,
                    call.rules,
                    Some(call.rules.overlay_registry()),
                    &mut call.frame_effects,
                );

                if let Some(actor) = self.substrate.entities.get_mut(id) {
                    actor.navigation.path_runtime_mut().clear_scold_latch();
                }
                self.substrate.track_retire_selector(id);
                Ok(false)
            }
            FreshDispatch::ScatterOrStop { retry, .. } => {
                if retry.is_some() {

                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }

                if track_close_enough_stop(
                    &self.substrate.entities,
                    self.resolved_terrain.as_ref(),
                    id,
                    rules,
                )? {
                    if self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects) {

                        return Ok(false);
                    }
                } else {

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
                    self.apply_call_follow_ups(rules, &mut call.frame_effects);
                }
                self.substrate.track_first_rejected_tail(id);
                Ok(false)
            }
            FreshDispatch::FirstOtherBlocked { retry } => {

                self.substrate.clear_track_head_of(id);
                Self::play_foot_path_scold(&self.substrate, &mut self.sound_events, id, rules);
                if retry.is_some() {

                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }

                self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects);
                Ok(false)
            }
            FreshDispatch::OwnerNotAlive
            | FreshDispatch::Retry(_)
            | FreshDispatch::ClearSecondThenRetry(_)
            | FreshDispatch::SecondRetryOrStop { .. } => {
                Err("second-stage dispatch at the first candidate".into())
            }
        }
    }

    fn track_blocked_delay(&mut self, call: &mut FreshCall<'_>) -> Result<bool, String> {
        let id = call.id;
        let rules = call.rules;
        let frame = self.session.binary_frame();
        self.substrate.clear_track_head_of(id);
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Drive/Ship code-2 owner")?;
        let runtime = actor.navigation.path_runtime_mut();

        runtime.latch_blockage(frame, rules.general.blockage_path_delay_ticks);

        if !runtime.movement_timer().expired(frame as i32) {
            self.substrate.track_first_rejected_tail(id);
            return Ok(false);
        }

        let urgency = runtime.code2_urgency(frame);
        let destination = super::path_batch::code2_ladder_destination(actor)
            .ok_or("Drive/Ship code-2 ladder without a track locomotor")?;

        if Self::defer_path_search(
            &mut self.path_batch,
            &self.resolved_terrain,
            &self.overlay_grid,
            &self.substrate.entities,
            id,
            super::path_batch::WaitingRequest::Code2Ladder { urgency },
        ) {
            self.substrate.track_first_rejected_tail(id);
            return Ok(false);
        }

        let urgency = batched_code2_urgency(self.path_batch.as_ref(), id, urgency);
        let request = track_path_request(
            self.playfield_bounds(),
            &self.substrate.entities,
            call,
            destination,
            urgency,
        )?;
        let found = self.foot_find_path(
            &request,
            rules,
            Some(call.rules.overlay_registry()),
            &mut call.frame_effects,
        )?;

        if self.substrate.entities.get(id).is_none() {
            return Ok(true);
        }

        if found != FindPathResult::Failed
            || foot_path_zone_precheck(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.team_script_vm,
                self.zone_grid.as_ref(),
                self.resolved_terrain.as_ref(),
                id,
                live_track_destination(&self.substrate.entities, id),
                rules,
            )?
        {

            if let Some(actor) = self.substrate.entities.get_mut(id) {
                actor
                    .navigation
                    .path_runtime_mut()
                    .start_movement(frame, rules.general.path_delay_ticks());
            }
            return Ok(false);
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
        self.apply_call_follow_ups(rules, &mut call.frame_effects);
        Ok(false)
    }

    fn track_fresh_accept(
        &mut self,
        call: &mut FreshCall<'_>,
        direction: u8,
        candidate: DriveCoord,
        cell: (i16, i16),
        height: i32,
        crush_overlay: bool,
    ) -> Result<bool, String> {
        let id = call.id;
        let rules = call.rules;

        let (level, fixed_deck) = track_cell_levels(self.resolved_terrain.as_ref(), cell)?;
        let road = fixed_deck == Some(height) || (height - level).abs() >= 2;
        let height2 = if road { height } else { level };

        publish_fresh_speed(
            *self.terrain_speed_config(),
            &mut self.substrate.entities,
            &self.interner,
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            id,
            cell,
            road,
            rules,
        );

        let scattered = track_crusher_pre_scatter(
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            call,
            cell,
        );
        self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
        scattered?;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship accept owner")?;
        let mut second = path_word(actor, 1).map_or(-1, i32::from);

        if second == -1 {
            let destination = live_track_destination(&self.substrate.entities, id);
            let location = ground_pose::position_world_coord(&actor.position);
            let distance = native_xyz_distance(
                location.x.wrapping_sub(destination.x),
                location.y.wrapping_sub(destination.y),
                location.z.wrapping_sub(destination.z),
            );
            if distance > 0x200 {

                let mut request = track_path_request(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    call,
                    destination,
                    0,
                )?;
                request.retain_head =
                    track_object(&self.substrate.entities, &self.interner, id, rules)?.is_train;
                let found = self.foot_find_path(
                    &request,
                    rules,
                    Some(call.rules.overlay_registry()),
                    &mut call.frame_effects,
                )?;
                if found == FindPathResult::Failed {

                    if self.substrate.entities.get(id).is_none() {
                        return Ok(true);
                    }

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
                        live_track_destination(&self.substrate.entities, id),
                        rules,
                    )? {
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
                        self.apply_call_follow_ups(rules, &mut call.frame_effects);
                    }
                }
                second = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|actor| path_word(actor, 1))
                    .map_or(-1, i32::from);
            } else {
                second = i32::from(direction);
            }
        }

        let mut second =
            normalize_second_direction(i32::from(direction), second, call.args.force_single);

        let object = track_object(&self.substrate.entities, &self.interner, id, rules)?;
        let next_cell = {
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[(second & 7) as usize];
            (cell.0 + dx as i16, cell.1 + dy as i16)
        };
        let straight = crush_overlay || {
            match track_overlay(
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                next_cell,
            ) {
                Some(overlay) => {
                    let (crushable, wall) =
                        overlay_flags(Some(call.rules.overlay_registry()), overlay)
                            .unwrap_or((false, false));

                    crushable
                        || (object.movement_zone == MovementZone::CrusherAll
                            && (wall
                                || (call.family == TrackFamily::Drive
                                    && next_cell.0 >= 0
                                    && next_cell.1 >= 0
                                    && self
                                        .substrate
                                        .occupancy
                                        .first_category_on_layer(
                                            next_cell.0 as u16,
                                            next_cell.1 as u16,
                                            MovementLayer::Ground,
                                            EntityCategory::Unit,
                                            &self.substrate.entities,
                                        )
                                        .is_some())))
                }
                None => false,
            }
        };
        if straight {
            second = i32::from(direction);
        }

        let turn_index = super::drive_track::fresh_turn_index(direction, second as u8);
        if let Some(loco) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|actor| actor.locomotor.as_mut())
        {
            if call.family == TrackFamily::Drive {

                loco.ensure_installed_track_state();
                loco.store_drive_straight(straight);
            }
            super::track_head::select_fresh_progress(loco, turn_index);
        }
        let two_node = super::drive_track::turn_track_at(turn_index)
            .is_some_and(|turn| turn.flags & super::drive_track::TURN_TRACK_TURNS_FLAG != 0);
        if !two_node {

            let accepted = track_fresh_finalize(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                call,
                Some(candidate),
                1,
                turn_index,
            );
            self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
            return accepted;
        }

        let picked = self.pickup_crate_at(
            id,
            coord_cell(candidate),
            call.rules,
            Some(call.rules.overlay_registry()),
            &mut call.frame_effects,
        );

        let mut forced_code = None;
        if !picked {
            let (in_limbo, alive) = self
                .substrate
                .entities
                .get(id)
                .map_or((false, false), |actor| {
                    (actor.lifecycle.in_limbo(), actor.lifecycle.object_alive())
                });
            if !in_limbo {
                if !alive {
                    return Ok(false);
                }
                forced_code = Some(7);
            }
        }

        if !track_owner_alive(&self.substrate.entities, id) {
            return Ok(false);
        }

        let second_candidate = super::track_head::offset_head(candidate, second as u8);
        let second_cell = coord_cell(second_candidate);
        let code = match forced_code {
            Some(code) => code,
            None => {
                let code = track_can_enter(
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
                    call.id,
                    call.rules,
                    second_cell,
                    second as u8,
                    height2,
                )?;
                let overlay = track_overlay(
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    second_cell,
                );
                coerce_entry_code(
                    code,
                    object.is_train,
                    object.crusher,
                    overlay.map_or(-1, i32::from),
                )
                .ok_or("Unit+1AC answered outside 0..7")?
            }
        };

        let alive = track_owner_alive(&self.substrate.entities, id);
        let dispatch = dispatch_entry(FreshStage::Second, code, call.args.allow_retry, alive)
            .ok_or("fresh dispatch outside 0..7")?;
        match dispatch {
            FreshDispatch::OwnerNotAlive => Ok(false),
            FreshDispatch::Accept => {

                self.substrate.latch_foot_68b(id);
                let accepted = track_fresh_finalize(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    call,
                    Some(second_candidate),
                    2,
                    turn_index,
                );
                self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
                accepted
            }
            FreshDispatch::Gate { .. } => {

                let _ = crate::sim::gate_runtime::request_gate_open_for_cell(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    (second_cell.0 as u16, second_cell.1 as u16),
                    id,
                    rules,
                );
                let refused = track_second_refused(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    call,
                );
                self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
                refused
            }
            FreshDispatch::Retry(retry) => {

                self.track_process_movement(&mut call.with_args(ProcessMovementArgs {
                    allow_retry: retry.allow_retry,
                    force_single: retry.force_single_direction,
                }))
            }
            FreshDispatch::ClearSecondThenRetry(retry) => {

                self.substrate.clear_path_head(id);
                self.substrate.track_retire_selector(id);
                self.track_process_movement(&mut call.with_args(ProcessMovementArgs {
                    allow_retry: retry.allow_retry,
                    force_single: retry.force_single_direction,
                }))
            }
            FreshDispatch::ScatterOrStop { retry, .. } => {
                if retry.is_some() {

                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }

                if track_close_enough_stop(
                    &self.substrate.entities,
                    self.resolved_terrain.as_ref(),
                    id,
                    rules,
                )? {
                    if self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects) {
                        return Ok(false);
                    }
                } else {

                    scatter_blocked_track_cell(
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        id,
                        second_cell,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, &mut call.frame_effects);
                }
                let refused = track_second_refused(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    call,
                );
                self.apply_call_follow_ups(call.rules, &mut call.frame_effects);
                refused
            }
            FreshDispatch::UncloakContacts { retry } => {

                uncloak_contacts_at_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.sound_events,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    second_cell,
                    rules,
                )?;
                if retry.is_some() {
                    self.substrate.clear_path_head(id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }

                self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects);
                Ok(false)
            }
            FreshDispatch::SecondRetryOrStop { retry } => {
                if retry.is_some() {

                    self.substrate.clear_path_head(id);
                    Self::expire_movement_timer(&self.session, &mut self.substrate, id);
                    return self
                        .track_process_movement(&mut call.with_args(ProcessMovementArgs::RETRY));
                }

                self.stop_or_take_next_waypoint(id, rules, &mut call.frame_effects);
                Ok(false)
            }
            FreshDispatch::BlockedDelay
            | FreshDispatch::WallOrObject { .. }
            | FreshDispatch::FirstOtherBlocked { .. } => {
                Err("first-stage dispatch at the second candidate".into())
            }
        }
    }
}

fn track_second_refused(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    call: &mut FreshCall<'_>,
) -> Result<bool, String> {
    substrate.clear_path_head(call.id);
    substrate.track_retire_selector(call.id);
    track_fresh_finalize(
        playfield_bounds,
        playfield_size_height,
        substrate,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        call,
        None,
        0,
        0,
    )
}

fn track_fresh_finalize(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    call: &mut FreshCall<'_>,
    candidate: Option<DriveCoord>,
    consumed: usize,
    turn_index: usize,
) -> Result<bool, String> {
    let id = call.id;
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("retired Drive/Ship finalize owner")?;

    let reference = candidate.map_or((0, 0), coord_cell);
    actor.navigation.path_runtime_mut().clear_scold_latch();
    clear_track_head(actor);
    let Some(candidate) = candidate else {
        actor.navigation.path_replay_mut().rebase(reference);
        return substrate.track_finalize_stop(id);
    };
    actor
        .navigation
        .path_replay_mut()
        .accept(reference, consumed);

    if let Some(loco) = actor.locomotor.as_mut() {
        super::track_head::accept_fresh_progress(loco, turn_index);
        loco.store_track_head(call.family, Some(candidate));
    }

    leave_crate_pickup(
        playfield_bounds,
        playfield_size_height,
        &mut substrate.call_follow_ups,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        overlays,
        id,
        reference,
        Some(call.rules.overlay_registry()),
    );
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("retired Drive/Ship finalize owner")?;
    if !actor.lifecycle.in_limbo() {

        Simulation::track_apply_occupation(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            call.family,
            true,
            call.rules.ares_form(),
        );
        return Ok(false);
    }

    if actor.lifecycle.object_alive() {
        clear_track_head(actor);
    }
    substrate.track_finalize_stop(id)
}

fn track_can_enter(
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
    rules: &RuleSet,
    cell: (i16, i16),
    direction: u8,
    height: i32,
) -> Result<u8, String> {
    let terrain = resolved_terrain.ok_or("Drive/Ship candidate query requires map cells")?;
    let native_cell = terrain.native_cell_identity(cell);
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
        native_cell,
        InfantryEntryArgs {
            direction: i32::from(direction),
            height,
            previous_cell: None,
        },
        rules,
    )
}

fn track_object<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &'r RuleSet,
) -> Result<&'r crate::rules::object_type::ObjectType, String> {
    let actor = entities.get(id).ok_or("retired Drive/Ship owner")?;
    interner
        .object_type(actor.type_ref(), rules)
        .ok_or_else(|| "Drive/Ship owner without ObjectType".into())
}

fn track_overlay(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cell: (i16, i16),
) -> Option<u8> {
    let terrain = resolved_terrain?;
    cell_overlay(
        resolved_terrain,
        overlays,
        terrain.native_cell_identity(cell),
    )
    .overlay_id
}

fn overlay_flags(registry: Option<&OverlayTypeRegistry>, overlay: u8) -> Option<(bool, bool)> {
    registry
        .and_then(|registry| registry.flags(overlay))
        .map(|flags| (flags.crushable, flags.wall))
}

fn track_cell_levels(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> Result<(i32, Option<i32>), String> {
    let terrain = resolved_terrain.ok_or("Drive/Ship accept arm requires map cells")?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let cell = cells.lookup(cell);
    Ok((
        i32::from(cells.ground_fields(cell).0 as i8),
        terrain.corrected_high_bridge_deck_at(cell).map(i32::from),
    ))
}

fn publish_fresh_speed(
    terrain_speed_config: TerrainSpeedConfig,
    entities: &mut EntityStore,
    interner: &StringInterner,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell: (i16, i16),
    road: bool,
    rules: &RuleSet,
) {
    if cell.0 < 0 || cell.1 < 0 {
        return;
    }
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let Some(strength) = entities
        .get(id)
        .and_then(|actor| interner.object_type(actor.type_ref(), rules))
        .map(|object| object.strength)
    else {
        return;
    };
    let terrain_speed = *&terrain_speed_config;
    let Some(actor) = entities.get_mut(id) else {
        return;
    };
    super::track_speed::publish_fresh_track_target(
        actor,
        strength,
        rules,
        terrain,
        path_grid,
        &terrain_speed,
        (cell.0 as u16, cell.1 as u16),
        road,
    );
}

fn live_track_destination(entities: &EntityStore, id: u64) -> DriveCoord {
    entities.get(id).map_or(
        super::foot_coordinate::NULL_COORD,
        track_destination_or_null,
    )
}

impl Simulation {

    fn expire_movement_timer(session: &ScenarioSession, substrate: &mut ObjectSubstrate, id: u64) {
        let frame = session.binary_frame();
        if let Some(actor) = substrate.entities.get_mut(id) {
            actor.navigation.path_runtime_mut().start_movement(frame, 0);
        }
    }

    fn track_do_turn(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: u64,
        desired: u16,
    ) {
        let frame = session.binary_frame();
        let Some(actor) = substrate.entities.get_mut(id) else {
            return;
        };
        super::drive_do_turn(actor, desired, frame);
    }
}

fn track_close_enough_stop(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Result<bool, String> {
    let actor = entities.get(id).ok_or("retired Drive/Ship code-6 owner")?;
    let destination = track_destination_or_null(actor);
    let location = ground_pose::position_world_coord(&actor.position);
    let distance = native_xyz_distance(
        location.x.wrapping_sub(destination.x),
        location.y.wrapping_sub(destination.y),
        location.z.wrapping_sub(destination.z),
    );
    Ok(distance < rules.general.close_enough && track_stop_band(terrain, location, destination))
}

pub(super) fn track_stop_band(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    location: DriveCoord,
    destination: DriveCoord,
) -> bool {
    if destination.z.wrapping_sub(location.z).wrapping_abs() >= 2 * GROUND_LEVEL_HEIGHT_LEPTONS {
        return false;
    }
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);

    let current = cells.lookup_world(location.x, location.y);
    cells.land_type(current) != i32::from(LAND_TUNNEL)
}

pub(super) fn scatter_blocked_track_cell(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell: (i16, i16),
    rules: &RuleSet,
) {
    scatter_blocked_track_list(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        terrain,
        id,
        cell,
        cell,
        rules,
    );
}

pub(super) fn scatter_blocked_track_list(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    deck_cell: (i16, i16),
    list_cell: (i16, i16),
    rules: &RuleSet,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let Some(actor) = entities.get(id) else {
        return;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let native = cells.lookup(deck_cell);
    let level = i32::from(cells.ground_fields(native).0 as i8);
    let location = ground_pose::position_world_coord(&actor.position);
    let deck = cells.flags(native) & 0x100 != 0
        && ground_pose::corrected_deck_z(terrain, native).map_or_else(
            || (location.z / GROUND_LEVEL_HEIGHT_LEPTONS - level).abs() > 2,
            |deck_z| location.z >= deck_z,
        );
    scatter_cell_contacts(
        occupancy,
        entities,
        &mut *call_follow_ups,
        interner,
        houses,
        list_cell,
        deck,
        true,
        rules,
    );
}

pub(crate) fn scatter_cell_contacts(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    cell: (i16, i16),
    deck: bool,
    no_kidding: bool,
    rules: &RuleSet,
) {
    #[cfg(test)]
    if super::fresh_oracle_seam::substitute(super::fresh_oracle_seam::FreshCallRecord::Scatter {
        cell,
        no_kidding,
        deck,
    }) {
        return;
    }
    if cell.0 < 0 || cell.1 < 0 {
        return;
    }
    scatter_cell_objects(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        (cell.0 as u16, cell.1 as u16),
        if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
        None,
        super::ScatterFlags::new(true, no_kidding),
        rules,
    );
}

fn track_crusher_pre_scatter(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    call: &mut FreshCall<'_>,
    cell: (i16, i16),
) -> Result<(), String> {
    let Some(terrain) = resolved_terrain else {
        return Ok(());
    };
    let Some(actor) = entities.get(call.id) else {
        return Ok(());
    };
    let Some(object) = interner.object_type(actor.type_ref(), call.rules) else {
        return Ok(());
    };

    let crusher = crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), object);
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let native = cells.lookup(cell);
    let deck = cells.flags(native) & 0x100 != 0 && {
        let level = i32::from(cells.ground_fields(native).0 as i8);
        let location = ground_pose::position_world_coord(&actor.position);
        let here = cells.lookup_world(location.x, location.y);
        let deck_level = terrain
            .corrected_high_bridge_deck_at(native)
            .map_or(level + BRIDGE_DECK_HEIGHT_LEVELS, i32::from);
        actor.on_bridge() || i32::from(cells.ground_fields(here).0 as i8) == deck_level
    };
    if !crusher {
        return Ok(());
    }
    let layer = if deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let infantry = raw_occupation.bits_at(
        crate::sim::occupancy::RawCellKey::from_native(terrain, native),
        layer,
    ) & 0x1F
        != 0;
    if infantry {
        scatter_cell_contacts(
            occupancy,
            entities,
            &mut *call_follow_ups,
            interner,
            houses,
            cell,
            deck,
            false,
            call.rules,
        );
    }
    Ok(())
}

impl Simulation {

    pub(super) fn override_movement_blocker_at(
        &mut self,
        id: u64,
        cell: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if cell.0 < 0 || cell.1 < 0 {
            return;
        }
        let key = (cell.0 as u16, cell.1 as u16);
        match find_blocking_object(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.terrain_objects,
            key,
            MovementLayer::Ground,
        ) {
            Some(BlockingObject::Entity(blocker)) => {
                let (Some(actor), Some(target)) = (
                    self.substrate.entities.get(id),
                    self.substrate.entities.get(blocker),
                ) else {
                    return;
                };

                if self
                    .house_alliances
                    .is_allied(&self.interner, actor.owner(), target.owner())
                {
                    return;
                }
                self.track_override(id, TargetKind::Entity(blocker), rules, frame_effects);
            }
            Some(BlockingObject::Terrain(blocker)) => {

                self.track_override(id, TargetKind::Entity(blocker), rules, frame_effects);
            }
            None => {

                let wall = track_overlay(
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    cell,
                )
                .and_then(|overlay| overlay_flags(registry, overlay))
                .is_some_and(|(_, wall)| wall);
                if wall {
                    self.track_override(id, TargetKind::Cell(key.0, key.1), rules, frame_effects);
                }
            }
        }
    }

    fn track_override(
        &mut self,
        id: u64,
        target: TargetKind,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        #[cfg(test)]
        if super::fresh_oracle_seam::substitute(
            super::fresh_oracle_seam::FreshCallRecord::Override { target },
        ) {
            return;
        }
        self.mission_override_movement_blocker(id, target, rules, frame_effects);
    }
}

pub(crate) fn find_blocking_object(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    cell: (u16, u16),
    layer: MovementLayer,
) -> Option<BlockingObject> {
    let list = occupancy.get(cell.0, cell.1);
    if let Some(aircraft) = list
        .into_iter()
        .flat_map(|list| list.iter_layer(MovementLayer::Ground))
        .find(|entry| {
            entities
                .get(entry.entity_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Aircraft)
        })
    {
        return Some(BlockingObject::Entity(aircraft.entity_id));
    }
    let nearest = nearest_cell_object(occupancy, entities, cell, layer, None);
    if let Some(object) = nearest {
        return Some(BlockingObject::Entity(object));
    }
    terrain_objects
        .cell_index()
        .get(&cell)
        .copied()
        .map(BlockingObject::Terrain)
}

impl crate::sim::world::ObjectSubstrate {

    pub(super) fn trim_path_for_object_navcom(&mut self, id: u64, destination: DriveCoord) -> bool {
        let Some(actor) = self.entities.get(id) else {
            return false;
        };
        let object = match actor.navigation.nav_com() {
            Some(NavTargetRef::Object { id: object }) => object,
            _ => return false,
        };
        if !self.entities.get(object).is_some_and(|nav| {
            matches!(
                nav.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            )
        }) {
            return false;
        }
        let location = ground_pose::position_world_coord(&actor.position);
        let distance = crate::util::native_x87::distance_3d_leptons(
            [location.x, location.y, location.z],
            [destination.x, destination.y, destination.z],
        );
        let cells = crate::util::lepton::lepton_to_cell(distance);
        if cells >= 24 {
            return false;
        }
        let queue = &mut self
            .entities
            .get_mut(id)
            .expect("same NavCom trim owner")
            .navigation
            .path_replay_mut();
        let slot = usize::from(queue.cursor()) + cells as usize;
        queue.terminate_at(slot);
        true
    }

    fn track_first_rejected_tail(&mut self, id: u64) {
        self.clear_track_head_of(id);
        if let Some(actor) = self.entities.get_mut(id) {
            actor.navigation.path_runtime_mut().clear_scold_latch();
        }
        self.track_retire_selector(id);
    }

    fn track_finalize_stop(&mut self, id: u64) -> Result<bool, String> {
        self.track_retire_selector(id);
        self.clear_path_head(id);
        if let Some(actor) = self.entities.get_mut(id) {
            actor
                .foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        }
        Ok(false)
    }
    fn clear_track_head_of(&mut self, id: u64) {
        if let Some(actor) = self.entities.get_mut(id) {
            clear_track_head(actor);
        }
    }

    pub(super) fn latch_foot_68b(&mut self, id: u64) {
        if let Some(actor) = self.entities.get_mut(id) {
            actor.seldom.runtime_bridge_transition.latch();
        }
    }

    pub(super) fn clear_path_head(&mut self, id: u64) {
        if let Some(actor) = self.entities.get_mut(id) {
            actor.clear_live_path_head();
        }
    }

    fn track_retire_selector(&mut self, id: u64) {
        let Some(actor) = self.entities.get_mut(id) else {
            return;
        };
        if let Some(loco) = actor.locomotor.as_mut()
            && let Some(family) = TrackFamily::from_kind(loco.active_kind())
            && let Some(mut progress) = loco.track_progress(family)
        {
            progress.retire_selector();
            loco.store_track_progress(family, progress);
        }
    }
}

pub(crate) enum BlockingObject {
    Entity(u64),
    Terrain(u64),
}

const LAND_TUNNEL: u8 = 10;

impl FreshCall<'_> {

    fn with_args(&mut self, args: ProcessMovementArgs) -> FreshCall<'_> {
        FreshCall {
            id: self.id,
            family: self.family,
            args,
            rules: self.rules,
            frame_effects: self.frame_effects.reborrow(),
        }
    }
}

pub(super) fn fresh_heading_ready(body_facing: u16, direction: u8) -> bool {
    body_facing == u16::from(direction) << 13
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::mission::MissionId;

    #[test]
    fn train_extends_its_remaining_head_toward_the_original_destination() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=TRAIN\n[TRAIN]\nStrength=400\nSpeed=5\nSpeedType=Track\n\
             MovementZone=Normal\nIsTrain=yes\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let start = (15, 15);
        let goal = (15, 21);
        let id = sim
            .spawn_object("TRAIN", "Americans", start.0, start.1, 64, &rules)
            .unwrap();
        let mut effects = FrameEffects::default();
        assert!(sim.set_unit_destination(
            id,
            NavTargetRef::cell(goal.0, goal.1),
            &rules,
            true,
            &mut effects
        ));
        let frame = sim.session.binary_frame();
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        actor.body_facing.snap(0x4000, frame);
        actor
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![2]);
        sim.run_track_process_movement(
            id,
            TrackFamily::Drive,
            ProcessMovementArgs::OUTER,
            &rules,
            &mut effects,
        )
        .unwrap();

        let queue = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .path_replay();
        assert_eq!(
            queue.directions().first(),
            Some(&2),
            "retain the unpaid east step"
        );
        assert_eq!(
            queue.installed_cells(start).last(),
            Some(&goal),
            "search from the end of that step"
        );
    }

    #[test]
    fn train_keeps_the_distant_cell_occupied_by_a_parked_ally() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=ENGINE\n1=TRUCK\n\
             [ENGINE]\nStrength=400\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
             IsTrain=yes\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [TRUCK]\nStrength=400\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let destination = DriveCoord::cell(19, 15, 0);
        sim.spawn_object("TRUCK", "Americans", 19, 15, 0, &rules)
            .unwrap();
        for (kind, y, keeps_goal) in [("ENGINE", 15, true), ("TRUCK", 16, false)] {
            let mover = sim
                .spawn_object(kind, "Americans", 15, y, 0, &rules)
                .unwrap();
            let answer = crate::sim::movement::foot_path::find_path_target_answer(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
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
                sim.zone_grid.as_ref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                mover,
                destination,
                &rules,
            )
            .unwrap();
            assert_eq!(answer, Some(6), "{kind} encounters the stationary ally");
            let redirect = crate::sim::movement::foot_path::find_path_redirect(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                mover,
                destination,
                answer.unwrap(),
                &rules,
            )
            .unwrap();
            assert_eq!(redirect.is_none(), keeps_goal, "{kind}: {redirect:?}");
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn terrain_blocker_response_preserves_object_target_and_move_archive() {

        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let tank = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("stock tank admitted on clear ground");
        assert_eq!(
            crate::sim::terrain_spawn::construct_terrain_objects(
                &mut sim,
                &[crate::map::overlay::TerrainObject {
                    rx: 11,
                    ry: 10,
                    name: "TREE01".into(),
                }],
                &rules,
                false,
            ),
            1
        );
        let tree = sim.terrain_objects.cell_index()[&(11, 10)];
        assert!(!sim.substrate.entities.contains(tree));

        assert!(!sim.terrain_objects.objects()[&tree].in_logic_vector());
        let cell = sim
            .resolved_terrain
            .as_ref()
            .unwrap()
            .native_cell_identity((11, 10));
        assert_eq!(
            crate::sim::world::foot_can_enter(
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
                tank,
                cell,
                InfantryEntryArgs {
                    direction: 2,
                    height: 0,
                    previous_cell: None,
                },
                &rules,
            )
            .expect("real Unit entry receiver"),
            5,
            "stock AP Wood admits the live Terrain as a destructible blocker"
        );
        let destination = NavTargetRef::cell(14, 10);
        assert!(sim.set_unit_destination(
            tank,
            destination,
            &rules,
            true,
            &mut FrameEffects::default(),
        ));
        sim.substrate
            .mission_assign_exact(tank, MissionId::from_known(MissionType::Move), 0)
            .unwrap();
        assert_eq!(
            sim.substrate
                .entities
                .get(tank)
                .unwrap()
                .mission
                .effective()
                .known(),
            Some(MissionType::Move)
        );

        sim.override_movement_blocker_at(
            tank,
            (11, 10),
            &rules,
            None,
            &mut FrameEffects::default(),
        );

        let actor = sim.substrate.entities.get(tank).unwrap();
        assert_eq!(actor.mission.effective().known(), Some(MissionType::Attack));
        assert_eq!(actor.attack_target.target(), Some(TargetKind::Entity(tree)));
        assert_eq!(actor.mission.suspended().known(), Some(MissionType::Move));
        assert_eq!(actor.navigation.suspended_nav_com(), Some(destination));
        assert_eq!(actor.navigation.nav_com(), None);

        let terrain = sim.resolved_terrain.as_ref().unwrap().clone();
        let speed_config = *sim.terrain_speed_config();
        let bytes =
            crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Terrain blocker interrupt", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("represented Terrain target has the existing wire shape")
            .sim;
        restored
            .restore_after_snapshot_load()
            .expect("real Terrain target resolves in its authoritative store");
        restored.resolve_type_handles(&rules);
        restored.rebuild_caches_after_load(terrain, speed_config, &rules);
        assert!(restored.rebuild_dynamic_navigation(&rules));
        let actor = restored.substrate.entities.get(tank).unwrap();
        assert_eq!(actor.attack_target.target(), Some(TargetKind::Entity(tree)));
        assert_eq!(actor.mission.suspended().known(), Some(MissionType::Move));
        assert_eq!(actor.navigation.suspended_nav_com(), Some(destination));

        for sim in [&mut sim, &mut restored] {

            sim.clear_lifecycle_test_events_for_test();
            let mut fired_at_tree = false;
            for _ in 0..1200 {
                sim.advance_tick(&[], Some(&rules), None, None, 22);
                fired_at_tree |= sim.fire_events.iter().any(|event| {
                    event.attacker_id == tank && event.target == TargetKind::Entity(tree)
                });
                if !sim.terrain_objects.cell_index().contains_key(&(11, 10)) {
                    break;
                }
            }
            assert!(fired_at_tree, "the retained Object target reaches FireAt");
            assert!(
                !sim.terrain_objects.cell_index().contains_key(&(11, 10)),
                "the existing Terrain receiver takes the cannon's Wood damage"
            );
            let actor = sim.substrate.entities.get(tank).unwrap();
            assert_eq!(actor.attack_target.target(), None);
            assert_eq!(actor.mission.suspended(), MissionId::NONE);

            assert_eq!(actor.navigation.suspended_nav_com(), Some(destination));
            assert_eq!(actor.navigation.nav_com(), Some(destination));
            assert_eq!(actor.mission.effective().known(), Some(MissionType::Move));
            assert_eq!(
                sim.lifecycle_test_events_for_test()
                    .iter()
                    .filter(|event| matches!(
                        event, crate::sim::world::LifecycleTestEvent::TerrainExpiryBoundary {
                            stable_id, indexed: true, in_logic: false, live: true, ..
                        } if *stable_id == tree
                    ))
                    .count(),
                4,
                "all four lethal callbacks precede Terrain unlink"
            );
        }
    }
}
