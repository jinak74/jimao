use super::foot_path::FootPathOutcome;
use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::movement_tick::FootPathRequest;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::mission_data::MissionType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::is_carryall;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::in_range::techno_can_fire_at_target;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_wheel_cell;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::concrete_effects::destination_setter_available;
use crate::sim::movement::burrowing::burrowing_setter_destination;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::infantry_scatter::set_infantry_null_destination;
use crate::sim::movement::jumpjet_movement::jumpjet_move_to;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::locomotor_owner::try_end_piggyback;
use crate::sim::movement::nav_list::queue_navigation_list;
use crate::sim::movement::navcom::begin_foot_destination;
use crate::sim::movement::navcom::foot_null_destination;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::movement::teleport_movement::teleport_move_to;
use crate::sim::movement::track_fresh::scatter_blocked_track_cell;
use crate::sim::movement::track_fresh::track_stop_band;
use crate::sim::movement::tunnel_process::tunnel_move_to;
use crate::sim::movement::tunnel_process::unit_tunnel_arm;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::production_spawn::is_weapons_factory;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::team_scan_limit;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::cell_objects;
use crate::sim::world::entity_object_type;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
use crate::util::native_x87::distance_3d_leptons;

fn track_unit(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Unit
        && entity.locomotor.as_ref().is_some_and(|loco| {
            matches!(
                loco.active_kind(),
                LocomotorKind::Drive | LocomotorKind::Ship
            )
        })
}

fn hover_unit(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Unit
        && entity
            .locomotor
            .as_ref()
            .is_some_and(|loco| loco.active_kind() == LocomotorKind::Hover)
}

fn walk_unit(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Unit
        && entity.locomotor.as_ref().is_some_and(|loco| {
            matches!(
                loco.active_kind(),
                LocomotorKind::Walk | LocomotorKind::Mech
            )
        })
}

fn teleport_unit(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Unit
        && entity
            .locomotor
            .as_ref()
            .is_some_and(|loco| loco.active_kind() == LocomotorKind::Teleport)
}

fn tunnel_unit(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Unit
        && entity
            .locomotor
            .as_ref()
            .is_some_and(|loco| loco.active_kind() == LocomotorKind::Tunnel)
}

fn jumpjet_unit(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Unit
        && entity
            .locomotor
            .as_ref()
            .and_then(|loco| loco.jumpjet_runtime())
            .is_some()
}

fn teleporter_unit(interner: &StringInterner, entity: &GameEntity, rules: &RuleSet) -> bool {
    entity.category() == EntityCategory::Unit
        && entity_object_type(interner, entity, rules).is_some_and(|object| object.teleporter)
}

fn deployment_refuses_destination(actor: &GameEntity) -> bool {
    match actor.mission_leaf.as_unit() {
        Some(leaf) if leaf.deployed() != 0 => actor.lift.source().is_none(),
        _ => actor.is_deployed(),
    }
}

pub(super) fn track_destination(entity: &GameEntity) -> Option<DriveCoord> {
    let loco = entity.locomotor.as_ref()?;
    loco.track_destination(super::track_process::TrackFamily::from_kind(
        loco.active_kind(),
    )?)
}

pub(super) fn track_destination_or_null(entity: &GameEntity) -> DriveCoord {
    track_destination(entity).unwrap_or(super::foot_coordinate::NULL_COORD)
}

pub(super) fn clear_track_head(entity: &mut GameEntity) {
    if let Some(loco) = entity.locomotor.as_mut()
        && let Some(family) = super::track_process::TrackFamily::from_kind(loco.active_kind())
        && loco.track_head(family).is_some()
    {
        loco.store_track_head(family, None);
        loco.store_track_valid(family, false);
    }
}

fn facing_octant(entity: &GameEntity, frame: u32) -> u8 {
    crate::util::direction_tables::dir_from_facing16(entity.body_facing_current(frame))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct SetterForceReassign {
    raised: bool,
}

impl SetterForceReassign {

    pub(crate) const fn is_raised(self) -> bool {
        self.raised
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, raised: bool) {
        self.raised = raised;
    }
}

enum UnitDockArm {
    Keep,
    Cell((u16, u16)),
    Null,
}

impl Simulation {

    pub(crate) fn run_track_path_request(
        &mut self,
        request: &FootPathRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<FootPathOutcome, String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();

        self.substrate
            .entities
            .get_mut(id)
            .ok_or("retired Drive/Ship path requester")?
            .navigation
            .path_runtime_mut()
            .start_movement(frame, rules.general.path_delay_ticks());
        let found = self.foot_find_path(request, rules, registry, frame_effects)?;
        self.continue_track_path_request(id, found, rules, registry, frame_effects)
    }

    pub(crate) fn continue_track_path_request(
        &mut self,
        id: u64,
        found: super::foot_path::FindPathResult,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<FootPathOutcome, String> {
        use super::foot_path::FindPathResult;

        if self.substrate.entities.get(id).is_none() {
            return Ok(FootPathOutcome::Deleted);
        }
        match found {
            FindPathResult::Route => self.finish_found_track_path(id, rules, frame_effects),
            FindPathResult::Failed => {
                self.finish_failed_track_path(id, rules, registry, frame_effects)
            }
        }
    }

    fn finish_found_track_path(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<FootPathOutcome, String> {
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship path owner")?;
        let &direction = actor
            .navigation
            .path_replay()
            .remaining_directions()
            .first()
            .ok_or("Find_Path route left no Foot+5E0 head")?;

        if direction == crate::util::direction::TUBE_STEP_DIRECTION {
            return Ok(FootPathOutcome::Returned);
        }
        let (dx, dy) = DIRECTION_DELTAS[usize::from(direction & 7)];

        let location = ground_pose::position_world_coord(&actor.position);
        let current = super::foot_path::coord_cell(location);
        let next = (i32::from(current.0) + dx, i32::from(current.1) + dy);
        let stop = self.answer_track_ahead_cell(id, next, direction, rules, frame_effects)?;
        if stop {
            return Ok(FootPathOutcome::Returned);
        }

        self.substrate
            .entities
            .get_mut(id)
            .ok_or("retired Drive/Ship path owner")?
            .navigation
            .path_runtime_mut()
            .reload_retries();
        Ok(FootPathOutcome::Resume)
    }

    fn finish_failed_track_path(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<FootPathOutcome, String> {
        let destination = self.substrate.entities.get(id).and_then(track_destination);

        let probe = destination.unwrap_or(super::foot_coordinate::NULL_COORD);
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
            probe,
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
            self.apply_call_follow_ups(rules, frame_effects);
            return Ok(FootPathOutcome::Returned);
        }

        let Some(destination) = destination else {
            return Ok(FootPathOutcome::Returned);
        };
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship path owner")?;
        let mission = actor.mission.effective().known();
        let location = ground_pose::position_world_coord(&actor.position);

        if mission != Some(MissionType::Enter)
            && distance_3d_leptons(
                [location.x, location.y, location.z],
                [destination.x, destination.y, destination.z],
            ) < rules.general.close_enough
            && matches!(mission, Some(MissionType::Move | MissionType::AreaGuard))
        {

            if self.stop_or_take_next_waypoint(id, rules, frame_effects) {
                return Ok(FootPathOutcome::Returned);
            }

            if !track_owner_alive(&self.substrate.entities, id) {
                return Ok(FootPathOutcome::Returned);
            }
            let tail = self.finish_track_path_tail(id, rules, registry, frame_effects);
            self.apply_call_follow_ups(rules, frame_effects);
            return tail;
        }

        let frame = self.session.binary_frame();
        let octant = facing_octant(actor, frame);
        let current = super::foot_path::coord_cell(location);
        let (dx, dy) = DIRECTION_DELTAS[usize::from(octant)];
        let ahead = (i32::from(current.0) + dx, i32::from(current.1) + dy);
        if self.answer_track_ahead_cell(id, ahead, octant, rules, frame_effects)? {
            return Ok(FootPathOutcome::Returned);
        }

        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Drive/Ship path owner")?;
        if actor.navigation.path_runtime().retries_left() > 0 {
            actor.navigation.path_runtime_mut().decrement_retries_left();
            let tail = self.finish_track_path_tail(id, rules, registry, frame_effects);
            self.apply_call_follow_ups(rules, frame_effects);
            return tail;
        }

        if self.stop_or_take_next_waypoint(id, rules, frame_effects) {
            return Ok(FootPathOutcome::Returned);
        }

        if !track_owner_alive(&self.substrate.entities, id) {
            return Ok(FootPathOutcome::Returned);
        }
        Self::play_foot_path_scold(&self.substrate, &mut self.sound_events, id, rules);
        self.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .path_runtime_mut()
            .clear_scold_latch();
        let tail = self.finish_track_path_tail(id, rules, registry, frame_effects);
        self.apply_call_follow_ups(rules, frame_effects);
        tail
    }
}

pub(super) fn foot_can_fire_at_target(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<bool> {
    let target = entities.get(id)?.attack_target.target()?;
    Some(techno_can_fire_at_target(
        occupancy,
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        binary_frame,
        id,
        target,
        rules,
        registry,
    ))
}

impl Simulation {

    pub(super) fn drop_unfireable_target(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if foot_can_fire_at_target(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
            registry,
        ) != Some(false)
        {
            return;
        }
        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor
                .seldom
                .foot_retarget_after_stop
                .mark_stopped_cannot_fire();
        }
        if let Some((team_id, _)) = self.team_script_vm.team_for_member(id) {
            team_scan_limit(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &mut self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                team_id,
                rules,
            );
        }
        let _ = self.assign_target_represented(id, None, rules, frame_effects);
    }

    fn finish_track_path_tail(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<FootPathOutcome, String> {
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship path owner")?;
        if !super::motion_query::is_moving(actor).unwrap_or(false) {
            self.drop_unfireable_target(id, rules, registry, frame_effects);
        }
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Drive/Ship path owner")?;
        clear_track_head(actor);

        if let Some(loco) = actor.locomotor.as_mut()
            && let Some(family) = super::track_process::TrackFamily::from_kind(loco.active_kind())
            && let Some(mut progress) = loco.track_progress(family)
        {
            progress.retire_selector();
            loco.store_track_progress(family, progress);
        }
        Ok(FootPathOutcome::Returned)
    }

    fn answer_track_ahead_cell(
        &mut self,
        id: u64,
        cell: (i32, i32),
        direction: u8,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            cell,
            self.playfield_bounds(),
            self.resolved_terrain.as_ref(),
        ) {
            return Ok(false);
        }
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("Drive/Ship cell answer requires map cells")?;
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship path owner")?;
        let location = ground_pose::position_world_coord(&actor.position);
        let cells = NativeCellQuery::canonical(terrain);
        let height = ground_pose::query_object_cell_height(&cells, location, actor.on_bridge());
        let native_cell = terrain.native_cell_identity((cell.0 as i16, cell.1 as i16));
        let code = foot_can_enter(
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
            native_cell,
            InfantryEntryArgs {
                direction: i32::from(direction),
                height,
                previous_cell: None,
            },
            rules,
        )?;
        match code {
            3 => {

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
                Ok(false)
            }
            6 => self.answer_track_ally_cell(id, cell, rules, frame_effects),
            _ => Ok(false),
        }
    }

    fn answer_track_ally_cell(
        &mut self,
        id: u64,
        cell: (i32, i32),
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("Drive/Ship ally arm requires map cells")?;
        let cells = NativeCellQuery::canonical(terrain);
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Drive/Ship path owner")?;
        let location = ground_pose::position_world_coord(&actor.position);
        let centre = DriveCoord {
            x: cell.0 * 256 + 128,
            y: cell.1 * 256 + 128,
            z: 0,
        };

        let ground = ground_pose::query_ground_height(&cells, centre)?;
        let alt = location.z > ground + 2 * GROUND_LEVEL_HEIGHT_LEPTONS;
        let layer = if alt {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let key = (cell.0 as u16, cell.1 as u16);
        let Some(blocker) = nearest_cell_object(
            &self.substrate.occupancy,
            &self.substrate.entities,
            key,
            layer,
            None,
        ) else {
            return Ok(false);
        };

        let allied = self.substrate.entities.get(blocker).is_some_and(|b| {
            crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(&self.house_alliances),
                &self.interner,
                actor.owner(),
                b.owner(),
            )
        });

        if !allied
            || self
                .interner
                .object_type(actor.type_ref(), rules)
                .is_some_and(|object| object.is_train)
        {
            return Ok(false);
        }
        let destination = track_destination_or_null(actor);

        let close = distance_3d_leptons(
            [location.x, location.y, location.z],
            [destination.x, destination.y, destination.z],
        ) < rules.general.close_enough;
        if close
            && actor.seldom.radio_contacts.is_empty()
            && track_stop_band(self.resolved_terrain.as_ref(), location, destination)
        {

            self.stop_or_take_next_waypoint(id, rules, frame_effects);
            return Ok(true);
        }

        scatter_blocked_track_cell(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            id,
            (cell.0 as i16, cell.1 as i16),
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        Ok(false)
    }

    pub(in crate::sim) fn stop_or_take_next_waypoint(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(actor) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        clear_track_head(actor);
        if actor.navigation.nav_queue().is_empty() {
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
            self.apply_call_follow_ups(rules, frame_effects);
            return false;
        }
        actor.navigation.stop_moving();
        crate::sim::world::enter_idle_mode(
            self,
            id,
            rules,
            Some(rules.overlay_registry()),
            frame_effects,
        )
    }
}

pub(super) fn track_navcom_stop(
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
    let Some(actor) = substrate.entities.get_mut(id) else {
        return;
    };
    if actor.navigation.nav_queue().is_empty() {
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
    } else {
        actor.navigation.stop_moving();
        substrate.call_follow_ups.idle(id);
    }
}

pub(super) fn track_zone_drop(call_follow_ups: &mut CallFollowUps, id: u64) {
    call_follow_ups.push(crate::sim::world::CallFollowUp::WaypointStop { id });
}

pub(super) fn track_owner_alive(entities: &EntityStore, id: u64) -> bool {
    entities.get(id).is_some_and(|e| e.lifecycle.object_alive())
}

pub(crate) fn complete_pending_order(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {

    if entities.is_quiet(id) {
        return;
    }
    let Some(actor) = entities.get_mut_if(id, |actor| actor.navigation.destination_setter_owed())
    else {
        return;
    };
    if !actor.navigation.take_destination_setter() {
        return;
    }

    let Some(requested) = actor.navigation.nav_com() else {
        return;
    };
    if !destination_setter_available(
        &*entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        overlays,
        id,
        requested,
        rules,
    ) {
        return;
    }
    if let Some(actor) = entities.get_mut(id) {
        actor.navigation.stop_moving();
    }
    leave_destination_represented(
        &*entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(requested),
        rules,
        false,
    )
    .expect("checked deferred destination setter");
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn assign_null_destination(&mut self, id: u64, rules: &RuleSet) {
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
        )
    }
}

pub(crate) fn assign_null_destination(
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
    let Some(category) = substrate.entities.get(id).map(|actor| actor.category()) else {
        return;
    };
    match category {
        EntityCategory::Unit => {
            set_unit_null_destination(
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
        }
        EntityCategory::Infantry => {
            set_infantry_null_destination(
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
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                triggers,
                id,
                rules,
            );
        }
        EntityCategory::Aircraft => {
            foot_null_destination(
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
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                triggers,
                id,
                rules,
            );
        }
        EntityCategory::Structure => {
            Simulation::set_building_destination(&*interner, &mut *substrate, id, None, rules)
        }
    }
}

pub(crate) fn unit_setter_receiver(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|actor| {
        track_unit(actor)
            || hover_unit(actor)
            || walk_unit(actor)
            || jumpjet_unit(actor)
            || teleport_unit(actor)
            || tunnel_unit(actor)
            || teleporter_unit(interner, actor, rules)
    })
}

impl Simulation {

    pub(crate) fn set_unit_destination(
        &mut self,
        id: u64,
        requested: NavTargetRef,
        rules: &RuleSet,
        clear_queue: bool,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(actor) = self.substrate.entities.get(id) else {
            return false;
        };
        let teleporter = teleporter_unit(&self.interner, actor, rules);
        let hover = hover_unit(actor);
        let jumpjet = jumpjet_unit(actor);
        if !(track_unit(actor)
            || teleporter
            || hover
            || jumpjet
            || walk_unit(actor)
            || teleport_unit(actor)
            || tunnel_unit(actor))
            || !super::can_accept_destination(actor)
        {
            return false;
        }
        if actor
            .navigation
            .nav_com()
            .is_some_and(|held| held.same_pointer(requested, self.resolved_terrain.as_ref()))
            && !actor.seldom.setter_force_reassign.raised
        {
            return true;
        }
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .expect("same Unit setter");
        actor.seldom.setter_force_reassign.raised = false;

        if deployment_refuses_destination(actor) {
            actor.navigation.stop_moving();
            return false;
        }
        let is_harvester = self
            .substrate
            .entities
            .get(id)
            .and_then(|actor| entity_object_type(&self.interner, actor, rules))
            .is_some_and(|object| object.harvester);
        let requested_techno = match requested {
            NavTargetRef::Object { id } => {
                crate::sim::radio::as_techno(&self.substrate.entities, id)
            }
            NavTargetRef::Cell { .. } => None,
        };

        if let Some(target) = requested_techno
            && let Some(unit) = self.substrate.entities.get(id)
            && let Some(contact) = unit.seldom.radio_contacts.slot(0)
            && !unit.seldom.radio_contacts.contains(target)
            && entity_object_type(&self.interner, unit, rules)
                .is_some_and(|object| object.passengers > 0)
            && self
                .substrate
                .entities
                .get(contact)
                .is_some_and(|contact| contact.category() == EntityCategory::Infantry)
        {
            crate::sim::radio::transmit_to_contact(
                self,
                id,
                crate::sim::radio::RadioMessage::Break,
                rules,
                frame_effects,
            );
        }

        if let Some(unit) = self.substrate.entities.get(id)
            && unit.seldom.tether.partner().is_some()
            && unit.mission.effective()
                == crate::sim::mission::MissionId::from_known(MissionType::Sleep)
            && let Some(carryall) = unit.seldom.radio_contacts.slot(0)
            && is_carryall(&self.substrate.entities, &self.interner, carryall, rules)
        {
            self.assign_aircraft_destination(carryall, None, rules, frame_effects);
            for message in [
                crate::sim::radio::RadioMessage::Untether,
                crate::sim::radio::RadioMessage::Break,
            ] {
                crate::sim::radio::transmit_to_contact(self, id, message, rules, frame_effects);
            }
        }

        let enter_radio_arm = {
            let actor = self
                .substrate
                .entities
                .get_mut(id)
                .expect("same setter actor");
            let enter_radio_arm = super::movement_commands::enter_without_contact(actor);
            super::movement_commands::clear_destination_path_head(actor);
            enter_radio_arm
        };
        crate::sim::miner::clear_unload_anim_for_destination(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.fog,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            self.resolved_terrain.as_ref(),
            self.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            rules,
            id,
        );

        let requested_object = match requested {
            NavTargetRef::Object { id } => self
                .substrate
                .entities
                .get(id)
                .map(|target| (id, target.category())),
            _ => None,
        };
        let original_building = requested_object
            .filter(|(_, category)| *category == EntityCategory::Structure)
            .map(|(id, _)| id);
        let enter_building = original_building.and_then(|building| {
            let object = entity_object_type(
                &self.interner,
                self.substrate.entities.get(building)?,
                rules,
            )?;
            (object.unit_repair || object.dock_unload || object.bunker).then_some((
                building,
                object.unit_repair,
                object.dock_unload,
                object.bunker,
            ))
        });
        let mut destination = Some(requested);
        let mut dock_fast_return = false;

        let mobile_target = requested_object
            .filter(|(_, category)| *category == EntityCategory::Unit)
            .map(|(id, _)| id);

        let absorber = original_building.filter(|&building| {
            self.substrate
                .entities
                .get(building)
                .and_then(|building| entity_object_type(&self.interner, building, rules))
                .is_some_and(|object| {
                    if rules.ares_form() && object.building_type_ext().tunnel.is_some() {
                        return true;
                    }
                    object.unit_absorb
                })
        });
        if let Some(target) = mobile_target.or(absorber)
            && enter_radio_arm
        {
            if let Some(unit) = self.substrate.entities.get_mut(id) {
                let note = unit.note_names();
                unit.pending_entry.install(target, note);
                unit.set_archive_target(None);
            }
            destination = None;
        }
        if let Some((building, unit_repair, dock_unload, bunker)) = enter_building
            && absorber.is_none()
        {
            if enter_radio_arm {
                let busy = self
                    .substrate
                    .entities
                    .get(building)
                    .is_some_and(|building| !building.seldom.radio_contacts.is_empty());
                if busy {

                    if !bunker && let Some(unit) = self.substrate.entities.get_mut(id) {
                        unit.set_archive_target(Some(crate::sim::combat::TargetKind::Entity(
                            building,
                        )));
                    }
                    if bunker {

                        crate::sim::radio::transmit_to_contact(
                            self,
                            id,
                            crate::sim::radio::RadioMessage::Break,
                            rules,
                            frame_effects,
                        );
                        destination = None;
                    }
                    if unit_repair {

                        let damaged = self
                            .substrate
                            .entities
                            .get(id)
                            .and_then(|unit| {
                                entity_object_type(&self.interner, unit, rules).map(|object| {
                                    !unit.health.is_full(object.strength)
                                        || unit.foot_speed.limpeted()
                                })
                            })
                            .unwrap_or(false);
                        if damaged {

                            if let Some(unit) = self.substrate.entities.get_mut(id) {
                                let note = unit.note_names();
                                unit.pending_entry.install(building, note);
                            }
                        } else {
                            crate::sim::radio::transmit_to_contact(
                                self,
                                id,
                                crate::sim::radio::RadioMessage::Break,
                                rules,
                                frame_effects,
                            );
                        }
                        destination = None;
                    }
                } else {

                    let nav_before = self
                        .substrate
                        .entities
                        .get(id)
                        .and_then(|unit| unit.navigation.nav_com());
                    if crate::sim::radio::transmit(
                        self,
                        id,
                        building,
                        crate::sim::radio::RadioMessage::CanDock,
                        crate::sim::radio::RadioPayload::default(),
                        rules,
                        frame_effects,
                    ) != crate::sim::radio::RadioResponse::Roger
                    {

                        crate::sim::radio::transmit_to_contact(
                            self,
                            id,
                            crate::sim::radio::RadioMessage::Break,
                            rules,
                            frame_effects,
                        );
                        if unit_repair && let Some(unit) = self.substrate.entities.get_mut(id) {
                            unit.set_archive_target(Some(crate::sim::combat::TargetKind::Entity(
                                building,
                            )));
                        }
                    } else if dock_unload {

                        let nav_after = self
                            .substrate
                            .entities
                            .get(id)
                            .and_then(|unit| unit.navigation.nav_com());
                        if nav_after != nav_before {
                            destination = nav_after;
                        }
                    }
                }
            }
        }
        let requested_clear = clear_queue;
        let (burrowing_destination, clear_queue) = burrowing_setter_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            destination,
            clear_queue,
            rules,
        )
        .unwrap_or_else(|cause| panic!("Unit {id} burrowing destination: {cause}"));
        destination = burrowing_destination;

        if (clear_queue || destination.is_none())
            && let Some(unit) = self.substrate.entities.get_mut(id)
        {
            unit.navigation.clear_nav_queue();
        }

        if requested_clear
            && let Some(requested) = destination
            && let Some(unit) = self.substrate.entities.get_mut(id)
            && unit
                .locomotor
                .as_ref()
                .and_then(|loco| loco.tunnel_runtime())
                .is_some_and(super::tunnel_movement::TunnelRuntime::is_surfacing)
        {
            let note = unit.note_names();
            unit.navigation.push_nav_queue_front(requested, note);
            let location =
                super::ground_pose::object_location(unit, self.resolved_terrain.as_ref());
            destination = Some(NavTargetRef::Cell {
                rx: (location.x / 256) as u16,
                ry: (location.y / 256) as u16,
            });
        }

        if let Some((depot, true, _, _)) = enter_building {
            let held_by_other = self.substrate.entities.get(depot).is_some_and(|building| {
                !building.seldom.radio_contacts.is_empty()
                    && building.seldom.radio_contacts.slot(0) != Some(id)
            });
            if held_by_other {
                if let Some(unit) = self.substrate.entities.get_mut(id) {
                    unit.set_archive_target(
                        destination.map(|_| crate::sim::combat::TargetKind::Entity(depot)),
                    );
                }
            } else if crate::sim::radio::transmit(
                self,
                id,
                depot,
                crate::sim::radio::RadioMessage::Hello,
                crate::sim::radio::RadioPayload::default(),
                rules,
                frame_effects,
            ) == crate::sim::radio::RadioResponse::Roger
            {
                if crate::sim::radio::transmit_to_contact(
                    self,
                    id,
                    crate::sim::radio::RadioMessage::CanDock,
                    rules,
                    frame_effects,
                ) != crate::sim::radio::RadioResponse::Roger
                {
                    crate::sim::radio::transmit_to_contact(
                        self,
                        id,
                        crate::sim::radio::RadioMessage::Break,
                        rules,
                        frame_effects,
                    );
                    destination = None;
                } else {
                    dock_fast_return = true;
                }
            }
        }

        if !dock_fast_return && let Some((bunker, _, _, true)) = enter_building {
            let held_by_other = self.substrate.entities.get(bunker).is_some_and(|building| {
                !building.seldom.radio_contacts.is_empty()
                    && building.seldom.radio_contacts.slot(0) != Some(id)
            });
            if !held_by_other
                && crate::sim::radio::transmit(
                    self,
                    id,
                    bunker,
                    crate::sim::radio::RadioMessage::Hello,
                    crate::sim::radio::RadioPayload::default(),
                    rules,
                    frame_effects,
                ) == crate::sim::radio::RadioResponse::Roger
            {
                if crate::sim::radio::transmit_to_contact(
                    self,
                    id,
                    crate::sim::radio::RadioMessage::CanDock,
                    rules,
                    frame_effects,
                ) == crate::sim::radio::RadioResponse::Roger
                {
                    dock_fast_return = true;
                } else {
                    crate::sim::radio::transmit_to_contact(
                        self,
                        id,
                        crate::sim::radio::RadioMessage::Break,
                        rules,
                        frame_effects,
                    );
                    destination = None;
                }
            }
        }
        let Some(requested) = destination else {
            if teleporter {
                let _ = unit_teleporter_arm(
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
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
            if !dock_fast_return
                && let FactoryExitArm::Returns(_) = unit_factory_exit_arm(
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    &self.ares_tunnels,
                    self.session.binary_frame(),
                    id,
                    None,
                    rules,
                )
            {
                return true;
            }
            unit_destination_power_on(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                id,
                rules,
            );
            foot_null_destination(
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
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            return true;
        };

        let requested_cell = match requested {
            NavTargetRef::Cell { rx, ry } => Some((rx, ry)),
            _ => None,
        };
        let skip_move_to = teleporter
            && unit_teleporter_arm(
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
                requested_cell,
                rules,
            );
        self.apply_call_follow_ups(rules, frame_effects);
        unit_tunnel_arm(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            requested,
            rules,
        );

        if !dock_fast_return
            && let FactoryExitArm::Returns(order) = unit_factory_exit_arm(
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.ares_tunnels,
                self.session.binary_frame(),
                id,
                Some(requested),
                rules,
            )
        {

            if let Some(order) = order {
                queue_navigation_list(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    id,
                    order,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
            return true;
        }
        let requested = match original_building.filter(|_| !dock_fast_return) {
            Some(building) => {
                match unit_dock_arm(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    &self.ares_tunnels,
                    self.session.binary_frame(),
                    id,
                    building,
                    requested,
                    rules,
                ) {
                    UnitDockArm::Keep => requested,
                    UnitDockArm::Cell((rx, ry)) => NavTargetRef::Cell { rx, ry },
                    UnitDockArm::Null => {
                        unit_destination_power_on(
                            &self.substrate.occupancy,
                            &mut self.substrate.entities,
                            &self.interner,
                            &self.terrain_objects,
                            self.resolved_terrain.as_ref(),
                            id,
                            rules,
                        );
                        foot_null_destination(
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
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        return true;
                    }
                }
            }
            None => requested,
        };
        if !dock_fast_return {
            unit_destination_power_on(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                id,
                rules,
            );
        }
        let admitted = begin_foot_destination(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            id,
            true,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !admitted {
            if dock_fast_return && let Some(actor) = self.substrate.entities.get_mut(id) {
                actor.navigation.path_replay_mut().clear_live_head();
            }
            return false;
        }
        let frame = self.session.binary_frame();
        let timing = super::DestinationTiming::from_rules(frame, rules);
        let coord = (!skip_move_to).then(|| {
            super::navcom::nav_target_coordinate(
                requested,
                Some(id),
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                Some((rules, &self.interner)),
            )
            .unwrap_or_else(|cause| panic!("Unit destination for {id}: {cause}"))
        });
        let jumpjet_accepted = if skip_move_to {
            None
        } else if jumpjet {
            let actor = self.substrate.entities.get_mut(id).expect("same Jumpjet");
            if super::air_movement::fly_coordinate_admitted(actor)
                && self.resolved_terrain.is_some()
            {
                super::navcom::publish_nav_com(actor, requested);
                let accepted = jumpjet_move_to(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.scenario_rng,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    id,
                    coord.expect("captured destination +4C"),
                    rules,
                )
                .is_some();
                Some(accepted)
            } else {
                Some(false)
            }
        } else {
            None
        };
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .expect("same setter actor");
        let accepted = if let Some(accepted) = jumpjet_accepted {
            accepted
        } else if skip_move_to {
            super::navcom::publish_nav_com(actor, requested);
            true
        } else {
            match actor.locomotor.as_ref().map(|loco| loco.active_kind()) {
                Some(
                    LocomotorKind::Drive
                    | LocomotorKind::Ship
                    | LocomotorKind::Hover
                    | LocomotorKind::Walk
                    | LocomotorKind::Mech,
                ) => {
                    let coord = coord.expect("accepted Move_To captures target +4C");
                    if let Err(error) =
                        self.ground_foot_move_to(id, requested, coord, rules, frame_effects)
                    {
                        log::warn!("Unit Hover MoveTo {id}: {}", error.cause);
                    }
                    true
                }
                Some(LocomotorKind::Tunnel) => {
                    super::navcom::publish_nav_com(actor, requested);
                    let coord = coord.expect("accepted Move_To captures target +4C");
                    tunnel_move_to(
                        self.playfield_bounds(),
                        &mut self.substrate,
                        &self.interner,
                        &mut self.lifecycle_test_events,
                        &mut self.zone_grid,
                        &mut self.path_grid,
                        &self.structure_navigation_cells,
                        &mut self.resolved_terrain,
                        &mut self.overlay_grid,
                        self.session.binary_frame(),
                        id,
                        coord,
                        rules,
                        Some(rules.overlay_registry()),
                    );
                    true
                }
                Some(LocomotorKind::Teleport) => {
                    super::navcom::publish_nav_com(actor, requested);

                    let coord = coord.expect("accepted Move_To captures target +4C");
                    let moved = teleport_move_to(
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
                        coord,
                        rules,
                        is_harvester,
                        Some(rules.overlay_registry()),
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    moved.unwrap_or_else(|error| {
                        log::debug!("Unit Teleport MoveTo {id}: {error}");
                        false
                    })
                }
                _ => false,
            }
        };

        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .expect("same setter actor");
        timing.accept(actor);

        if dock_fast_return {
            actor.navigation.path_replay_mut().clear_live_head();
        }
        accepted
    }
}

fn unit_dock_arm(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    id: u64,
    dock: u64,
    current: NavTargetRef,
    rules: &RuleSet,
) -> UnitDockArm {
    let Some(actor) = substrate.entities.get(id) else {
        return UnitDockArm::Keep;
    };
    let Some(building) = substrate.entities.get(dock) else {
        return UnitDockArm::Keep;
    };
    let Some(object) = entity_object_type(interner, actor, rules) else {
        return UnitDockArm::Keep;
    };
    if actor.category() != EntityCategory::Unit
        || !(object.harvester || object.weeder)
        || !rules.harvester_can_dock_at(
            interner.resolve(actor.type_ref()),
            interner.resolve(building.type_ref()),
        )
        || actor.mission.effective().known() == Some(MissionType::Unload)
    {
        return UnitDockArm::Keep;
    }
    let movement_zone = object.movement_zone;
    let dock_cell = (building.position.rx(), building.position.ry());
    let mission_is_enter_or_harvest = |entities: &EntityStore| {
        entities.get(id).is_some_and(|actor| {
            matches!(
                actor.mission.effective().known(),
                Some(MissionType::Enter | MissionType::Harvest)
            )
        })
    };
    let contact = actor.seldom.radio_contacts.slot(0) == Some(dock);
    let busy = !building.seldom.radio_contacts.is_empty();
    let queue_near = contact
        || busy
        || crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            id,
            dock,
            crate::sim::radio::RadioMessage::Hello,
            crate::sim::radio::RadioPayload::default(),
            rules,
        ) != crate::sim::radio::RadioResponse::Roger
        || mission_is_enter_or_harvest(&substrate.entities);
    if !queue_near {
        let now = binary_frame;
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            interner,
            houses,
            terrain,
            binary_frame,
            id,
            crate::sim::mission::MissionId::from_known(MissionType::Enter),
            0,
            now,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        return UnitDockArm::Null;
    }
    let current_building = match current {
        NavTargetRef::Object { id: target } => substrate
            .entities
            .get(target)
            .filter(|target| target.category() == EntityCategory::Structure)
            .map(|_| target),
        _ => None,
    };
    let Some(current_building) = current_building else {
        return UnitDockArm::Keep;
    };
    if substrate
        .entities
        .get(id)
        .and_then(|actor| actor.seldom.radio_contacts.slot(0))
        == Some(current_building)
    {
        return UnitDockArm::Keep;
    }
    match nearby_wheel_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        dock_cell,
        movement_zone,
        crate::sim::find_nearby_cell::NearbySearchOptions::default(),
    ) {
        Some(cell) => UnitDockArm::Cell(cell),
        None => UnitDockArm::Null,
    }
}

fn unit_destination_power_on(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(actor) = entities.get(id) else {
        return;
    };
    if !actor
        .locomotor
        .as_ref()
        .is_some_and(|loco| !loco.is_powered())
    {
        return;
    }
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let cell =
        ground_pose::query_object_cell(&cells, ground_pose::position_world_coord(&actor.position));
    if cells.flags(cell) & 0x100 != 0 {
        return;
    }

    if cell == crate::map::cell_index::NativeCellIdentity::Dummy {
        return;
    }
    let (rx, ry) = cells.coord(cell);
    let service_building = cell_objects(
        occupancy,
        terrain_objects,
        (rx as u16, ry as u16),
        MovementLayer::Ground,
    )
    .any(|member| {
        let crate::sim::occupancy::CellObjectMember::Entity(candidate) = member else {
            return false;
        };
        candidate != id
            && entities.get(candidate).is_some_and(|building| {
                building.category() == EntityCategory::Structure
                    && entity_object_type(interner, building, rules)
                        .is_some_and(|object| object.unit_repair || object.bunker)
            })
    });
    if service_building
        && let Some(loco) = entities
            .get_mut(id)
            .and_then(|actor| actor.locomotor.as_mut())
    {

        loco.power_on();
    }
}

pub(crate) fn unit_teleporter_arm(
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
    triggers: &TriggerRuntime,
    id: u64,
    cell: Option<(u16, u16)>,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = substrate.entities.get(id) else {
        return false;
    };
    if !teleporter_unit(&*interner, actor, rules)
        || actor.chrono_warp_latch()
        || actor.lift.source().is_some()
        || actor.lift.swap_active()
    {
        return false;
    }
    let Some(active) = actor.locomotor.as_ref().map(|loco| loco.active_kind()) else {
        return false;
    };
    let dock_contact = actor
        .seldom
        .radio_contacts
        .slot(0)
        .and_then(|contact| substrate.entities.get(contact))
        .filter(|contact| contact.category() == EntityCategory::Structure)
        .and_then(|contact| entity_object_type(&*interner, contact, rules))
        .is_some_and(|object| object.dock_unload);

    let pad = dock_contact
        && cell.is_some_and(|(x, y)| {
            substrate
                .occupancy
                .first_category_on_layer(
                    x,
                    y,
                    MovementLayer::Ground,
                    EntityCategory::Unit,
                    &substrate.entities,
                )
                .is_none()
        });
    let frame = session.binary_frame();
    if pad {
        if active == LocomotorKind::Teleport {
            return false;
        }

        if try_end_piggyback(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            rules,
        ) {
            return false;
        }
        if let Err(cause) = locomotor_stop_moving(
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
            triggers,
            id,
            rules,
        ) {
            log::warn!("Teleporter {id} could not stop: {cause}");
        }
        let Some(actor) = substrate.entities.get_mut(id) else {
            return false;
        };
        actor.seldom.setter_force_reassign.raised = true;
        let _ = substrate.mission_assign_exact(id, crate::sim::mission::MissionId::NONE, frame);
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            crate::sim::mission::MissionId::from_known(MissionType::Enter),
            0,
            frame,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        return true;
    }
    if active != LocomotorKind::Drive
        && let Some(actor) = substrate.entities.get_mut(id)
    {
        super::locomotor_owner::begin_drive_for_teleporter(actor, frame);
    }
    false
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn set_unit_null_destination(&mut self, id: u64, rules: &RuleSet) -> bool {
        set_unit_null_destination(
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
        )
    }
}

pub(crate) fn set_unit_null_destination(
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
) -> bool {
    if balloon_hover_keeps_nav_com(
        &mut *substrate,
        &*interner,
        terrain_objects,
        resolved_terrain.as_ref(),
        session.binary_frame(),
        id,
        rules,
    ) {
        return false;
    }
    let Some(actor) = substrate.entities.get(id) else {
        return false;
    };
    if actor.navigation.nav_com().is_none() && !actor.seldom.setter_force_reassign.raised {
        return false;
    }
    let teleporter = teleporter_unit(&*interner, actor, rules);
    if let Some(actor) = substrate.entities.get_mut(id) {
        actor.seldom.setter_force_reassign.raised = false;

        if deployment_refuses_destination(actor) {
            actor.navigation.stop_moving();
            return false;
        }
    }
    if teleporter {
        let _ = unit_teleporter_arm(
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
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            None,
            rules,
        );
    }
    let Some(actor) = substrate.entities.get_mut(id) else {
        return false;
    };
    super::movement_commands::clear_destination_path_head(actor);
    if let FactoryExitArm::Returns(_) = unit_factory_exit_arm(
        &mut *substrate,
        &*interner,
        terrain_objects,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        resolved_terrain.as_ref(),
        ares_tunnels,
        session.binary_frame(),
        id,
        None,
        rules,
    ) {
        return false;
    }
    if let Some(actor) = substrate.entities.get_mut(id) {
        actor.navigation.clear_nav_queue();
    }
    unit_destination_power_on(
        &substrate.occupancy,
        &mut substrate.entities,
        &*interner,
        terrain_objects,
        resolved_terrain.as_ref(),
        id,
        rules,
    );
    foot_null_destination(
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
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        id,
        rules,
    );
    true
}

fn unit_factory_exit_arm(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    id: u64,
    destination: Option<NavTargetRef>,
    rules: &RuleSet,
) -> FactoryExitArm {
    let Some(actor) = substrate.entities.get(id) else {
        return FactoryExitArm::Passes;
    };
    let Some(factory) = actor
        .seldom
        .radio_contacts
        .slot(0)
        .filter(|&contact| is_weapons_factory(&substrate.entities, interner, contact, rules))
        .and_then(|contact| substrate.entities.get(contact))
    else {
        return FactoryExitArm::Passes;
    };
    if actor.mission.current().raw() == 7 {
        return FactoryExitArm::Passes;
    }
    if actor.lift.source().is_some() {
        crate::sim::radio::transmit_object_message_to_contact(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        return FactoryExitArm::Passes;
    }
    let (rx, ry) =
        super::war_factory_exit_cell(ground_pose::position_world_coord(&factory.position));
    if destination == Some(NavTargetRef::Cell { rx, ry }) {
        return FactoryExitArm::Passes;
    }
    let actor = substrate.entities.get_mut(id).expect("same setter actor");
    actor.navigation.clear_nav_list();
    actor.navigation.clear_nav_queue();
    FactoryExitArm::Returns(destination)
}

enum FactoryExitArm {

    Passes,

    Returns(Option<NavTargetRef>),
}

pub(crate) fn balloon_hover_keeps_nav_com(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = substrate.entities.get(id) else {
        return false;
    };
    let (Some(nav_com), Some(target)) = (actor.navigation.nav_com(), actor.attack_target.target())
    else {
        return false;
    };
    if !entity_object_type(interner, actor, rules).is_some_and(|object| object.balloon_hover) {
        return false;
    }
    let frame = binary_frame;
    let leads_to_target = match (nav_com, target) {
        (_, crate::sim::combat::TargetKind::Cell(rx, ry)) => nav_com == NavTargetRef::cell(rx, ry),
        (NavTargetRef::Cell { rx, ry }, crate::sim::combat::TargetKind::Entity(target)) => {
            substrate
                .occupancy
                .get(rx, ry)
                .and_then(|cell| cell.first_on_layer(MovementLayer::Ground))
                == Some(target)
        }
        (_, crate::sim::combat::TargetKind::Entity(target)) => {
            nav_com == NavTargetRef::object(target)
        }
    };
    let keeps = leads_to_target
        || super::turret::facing_toward_target(
            actor,
            &target,
            &substrate.entities,
            terrain_objects,
            terrain,
        )
        .is_some_and(|direction| {
            let turn = direction.wrapping_sub(actor.body_facing_current(frame)) as i16;
            i32::from(turn).abs() <= 0x4000
        });
    if !keeps {
        return false;
    }
    let attack = crate::sim::mission::MissionId::from_known(MissionType::Attack);
    if actor.mission.effective() != attack {
        let _ = substrate.mission_assign_exact(id, attack, frame);
    }
    true
}
