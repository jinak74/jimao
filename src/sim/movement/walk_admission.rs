use super::foot_path::{FindPathResult, coord_cell};
use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::locomotor::MovementLayer;
use super::movement_tick::{FootPathRequest, WalkAdmissionRequest};
use super::track_fresh::BlockingObject;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_kernel::native_xyz_distance;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::cell_contact::uncloak_cell_contacts;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::mech::mech_crush_ahead;
use crate::sim::movement::path_batch::batched_code2_urgency;
use crate::sim::movement::track_fresh::find_blocking_object;
use crate::sim::movement::track_fresh::scatter_cell_contacts;
use crate::sim::movement::track_fresh::track_stop_band;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::tube_movement::walk_tube_head;
use crate::sim::movement::walk_head::walk_find_sub_cell_dest;
use crate::sim::movement::walk_path::walk_stop_moving;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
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
use crate::sim::world::cell_overlay;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::fixed_math::SIM_ZERO;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

impl Simulation {

    pub(crate) fn run_walk_admission_request(
        &mut self,
        request: WalkAdmissionRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<FootPathRequest>, String> {
        let id = request.entity_id;
        let tube = walk_tube_head(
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
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.overlay_grid,
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if tube? {
            return Ok(None);
        }
        #[cfg(test)]
        self.export_bridge_engineer_entry_inputs(id, rules, "walk-prehead");
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired Walk admission owner")?;
        let physical = ground_pose::position_world_coord(&actor.position);
        let on_bridge = actor.on_bridge();

        let direction = actor
            .navigation
            .path_replay()
            .remaining_directions()
            .first()
            .map_or(-1, |direction| i32::from(*direction));
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[(direction & 7) as usize];

        let candidate = if actor
            .locomotor
            .as_ref()
            .is_some_and(|l| l.active_kind() == LocomotorKind::Mech)
        {
            DriveCoord::cell(
                (physical.x / 256 + dx) as u16,
                (physical.y / 256 + dy) as u16,
                0,
            )
        } else {
            DriveCoord {
                x: physical.x.wrapping_add(dx * 256),
                y: physical.y.wrapping_add(dy * 256),
                z: physical.z,
            }
        };
        let packed = coord_cell(candidate);

        let mismatch = {
            let terrain = self
                .resolved_terrain
                .as_ref()
                .ok_or("Walk admission requires map cells")?;
            let cells = NativeCellQuery::canonical(terrain);
            let candidate_cell = cells.lookup_world(candidate.x, candidate.y);
            (cells.flags(candidate_cell) & 0x100 != 0) != on_bridge
        };
        if mismatch {
            self.substrate
                .entities
                .get_mut(id)
                .ok_or("retired Walk admission owner")?
                .seldom
                .runtime_bridge_transition
                .latch();
        }
        let (height, cell) = {
            let cells = NativeCellQuery::canonical(self.resolved_terrain.as_ref().unwrap());
            let height = ground_pose::query_object_cell_height(&cells, physical, on_bridge);
            (height, cells.lookup(packed))
        };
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
            cell,
            InfantryEntryArgs {
                direction,
                height,
                previous_cell: None,
            },
            rules,
        )?;
        self.finish_walk_admission_response(
            request,
            candidate,
            code,
            rules,
            registry,
            frame_effects,
        )
    }

    fn finish_walk_admission_response(
        &mut self,
        request: WalkAdmissionRequest,
        candidate: DriveCoord,
        code: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<FootPathRequest>, String> {
        let id = request.entity_id;
        let packed = coord_cell(candidate);
        let mech = self
            .substrate
            .entities
            .get(id)
            .and_then(|a| a.locomotor.as_ref())
            .is_some_and(|l| l.active_kind() == LocomotorKind::Mech);

        let crushes_wall = mech
            && matches!(code, 4 | 5)
            && self
                .substrate
                .entities
                .get(id)
                .and_then(|a| self.interner.object_type(a.type_ref(), rules))
                .is_some_and(|ty| ty.crusher)
            && cell_overlay(
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                walk_lookup_cell(self.resolved_terrain.as_ref(), packed)?,
            )
            .overlay_id
                == Some(0);
        if code == 0 || crushes_wall {
            let selected = walk_find_sub_cell_dest(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &mut self.scenario_rng,
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                id,
                Some(candidate),
                rules,
                registry,
            )?;
            self.apply_call_follow_ups(rules, frame_effects);
            if selected && mech {
                mech_crush_ahead(
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.resolved_terrain,
                    self.overlay_grid.as_ref(),
                    id,
                    rules,
                );
            }
            let actor = self
                .substrate
                .entities
                .get_mut(id)
                .ok_or("retired Walk head owner")?;
            if selected {
                super::walk_head::finish_fresh_head(actor, self.session.binary_frame());
            } else {

                actor.foot_speed.set_speed_fraction(SIM_ZERO);
                actor.navigation.path_runtime_mut().clear_scold_latch();
            }
            return Ok(None);
        }
        if code > 7 {
            return Err("Walk Foot+1AC answered outside0..7".into());
        }
        self.substrate.walk_refused_animation(id)?;
        match code {
            1 => {

                let native = walk_lookup_cell(self.resolved_terrain.as_ref(), packed)?;
                uncloak_cell_contacts(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.sound_events,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    native,
                    rules,
                )?;
                Self::walk_retry_admission(&self.session, &mut self.substrate, request)
            }
            2 => {
                self.walk_blocked_delay(request, rules, registry, frame_effects)?;
                Ok(None)
            }
            3 => {

                crate::sim::gate_runtime::request_gate_open_for_cell(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    (packed.0 as u16, packed.1 as u16),
                    id,
                    rules,
                );
                self.substrate
                    .entities
                    .get_mut(id)
                    .ok_or("retired Walk gate owner")?
                    .navigation
                    .path_runtime_mut()
                    .reload_retries();
                Ok(None)
            }
            4 | 5 => {

                let native = walk_lookup_cell(self.resolved_terrain.as_ref(), packed)?;
                let at = self
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .native_cell_coord(native);
                let blocker = find_blocking_object(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    (at.0 as u16, at.1 as u16),
                    MovementLayer::Ground,
                );
                if request.allows_retry() {
                    return Self::walk_retry_admission(&self.session, &mut self.substrate, request);
                }
                self.walk_override_blocker(id, packed, blocker, rules, registry, frame_effects)?;

                self.substrate.clear_walk_admission_path(id)?;
                let actor = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .ok_or("retired Walk stop owner")?;
                actor.foot_speed.set_speed_fraction(SIM_ZERO);
                let answer = walk_stop_moving(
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
                answer?;
                let actor = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .ok_or("Walk stop owner retired during its callback")?;

                actor.navigation.path_runtime_mut().clear_scold_latch();
                Ok(None)
            }
            6 => {

                let cell = walk_lookup_cell(self.resolved_terrain.as_ref(), packed)?;
                if request.allows_retry() {
                    return Self::walk_retry_admission(&self.session, &mut self.substrate, request);
                }
                let stopped = walk_scatter_or_stop(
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
                    cell,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                stopped?;
                Ok(None)
            }
            7 => Self::walk_retry_admission(&self.session, &mut self.substrate, request),
            _ => unreachable!("nonzero Foot entry domain checked above"),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn replay_walk_admission_response(
        &mut self,
        id: u64,
        allow_retry: bool,
        candidate: DriveCoord,
        code: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Result<Option<FootPathRequest>, String> {
        let request =
            WalkAdmissionRequest::for_response_test(&self.substrate.entities, id, allow_retry)
                .ok_or("missing Walk corpus receiver")?;
        self.finish_walk_admission_response(
            request,
            candidate,
            code,
            rules,
            registry,
            &mut crate::sim::world::FrameEffects::default(),
        )
    }
}

fn walk_lookup_cell(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> Result<NativeCellIdentity, String> {
    Ok(terrain
        .ok_or("Walk response requires map cells")?
        .native_cell_identity(cell))
}

impl Simulation {

    fn walk_retry_admission(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        request: WalkAdmissionRequest,
    ) -> Result<Option<FootPathRequest>, String> {
        if !request.allows_retry() {
            return Ok(None);
        }
        let id = request.entity_id;
        substrate.clear_walk_admission_path(id)?;
        let actor = substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk retry owner")?;
        let loco = actor
            .locomotor
            .as_mut()
            .ok_or("Walk retry requires locomotor")?;
        loco.set_step_head(None);
        let destination = loco
            .walk_destination()
            .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        actor
            .navigation
            .path_runtime_mut()
            .start_movement(session.binary_frame(), 0);
        Ok(Some(request.into_path_request(destination, 0)))
    }

    fn walk_blocked_delay(
        &mut self,
        request: WalkAdmissionRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk code2 owner")?;
        let Some(urgency) = walk_code2_gate(
            actor.navigation.path_runtime_mut(),
            frame,
            rules.general.blockage_path_delay_ticks,
        ) else {
            return Ok(());
        };
        let destination = super::path_batch::code2_ladder_destination(actor)
            .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });

        if Self::defer_path_search(
            &mut self.path_batch,
            &self.resolved_terrain,
            &self.overlay_grid,
            &self.substrate.entities,
            id,
            super::path_batch::WaitingRequest::Code2Ladder { urgency },
        ) {
            return Ok(());
        }

        let urgency = batched_code2_urgency(self.path_batch.as_ref(), id, urgency);
        let request = request.into_path_request(destination, urgency);
        let found = self.foot_find_path(&request, rules, registry, frame_effects)?;
        self.substrate
            .entities
            .get_mut(id)
            .ok_or("Walk code2 owner retired during Find_Path")?
            .navigation
            .path_runtime_mut()
            .start_movement(frame, rules.general.path_delay_ticks());
        if found == FindPathResult::Failed {

            let destination = self
                .substrate
                .entities
                .get(id)
                .and_then(|actor| actor.locomotor.as_ref())
                .and_then(|loco| loco.walk_destination())
                .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
            if foot_path_zone_precheck(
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
            )? {
                walk_failed_path_receiver(
                    &self.substrate.entities,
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
                )?;
                self.apply_call_follow_ups(rules, frame_effects);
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
                self.apply_call_follow_ups(rules, frame_effects);
            }
        } else {
            walk_short_path_receiver(&self.substrate.entities, &self.interner, id, rules)?;
        }
        Ok(())
    }
}

fn walk_scatter_or_stop(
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
    cell: NativeCellIdentity,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Walk code6 owner")?;
    let physical = ground_pose::position_world_coord(&actor.position);
    let destination = actor
        .locomotor
        .as_ref()
        .and_then(|loco| loco.walk_destination())
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    let close = native_xyz_distance(
        physical.x.wrapping_sub(destination.x),
        physical.y.wrapping_sub(destination.y),
        physical.z.wrapping_sub(destination.z),
    ) < rules.general.close_enough;
    if close
        && actor.seldom.radio_contacts.is_empty()
        && track_stop_band(resolved_terrain.as_ref(), physical, destination)
    {

        let actor = substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk code6 owner")?;
        if let Some(loco) = actor.locomotor.as_mut() {
            loco.set_step_head(None);
        }
        let left = substrate.call_follow_ups.len();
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
        answer?;
        substrate
            .entities
            .get_mut(id)
            .ok_or("Walk code6 owner retired during its callback")?
            .foot_speed
            .set_speed_fraction(SIM_ZERO);
        if substrate.call_follow_ups.len() > left {

            substrate.call_follow_ups.null_destination(id);
        } else {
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
        }
        substrate.clear_walk_admission_path(id)?;
        return Ok(());
    }
    let terrain = resolved_terrain
        .as_ref()
        .ok_or("Walk scatter requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let deck = cells.flags(cell) & 0x100 != 0
        && (physical.z / GROUND_LEVEL_HEIGHT_LEPTONS
            - i32::from(cells.ground_fields(cell).0 as i8))
        .wrapping_abs()
            > 2;
    let at = cells.coord(cell);
    scatter_cell_contacts(
        &substrate.occupancy,
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &*interner,
        houses,
        at,
        deck,
        true,
        rules,
    );
    Ok(())
}

impl Simulation {
    fn walk_override_blocker(
        &mut self,
        id: u64,
        cell: (i16, i16),
        blocker: Option<BlockingObject>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let target = match blocker {
            Some(BlockingObject::Entity(blocker)) => {
                let actor = self
                    .substrate
                    .entities
                    .get(id)
                    .ok_or("retired Walk override owner")?;
                let other = self
                    .substrate
                    .entities
                    .get(blocker)
                    .ok_or("retired Walk blocker")?;
                if self
                    .house_alliances
                    .is_allied(&self.interner, actor.owner(), other.owner())
                {
                    return Ok(());
                }
                Some(TargetKind::Entity(blocker))
            }

            Some(BlockingObject::Terrain(blocker)) => Some(TargetKind::Entity(blocker)),
            None => {

                let first = walk_lookup_cell(self.resolved_terrain.as_ref(), cell)?;
                if cell_overlay(
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    first,
                )
                .overlay_id
                .is_none()
                {
                    return Ok(());
                }
                let second = walk_lookup_cell(self.resolved_terrain.as_ref(), cell)?;
                let wall = cell_overlay(
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    second,
                )
                .overlay_id
                .and_then(|overlay| registry.and_then(|registry| registry.flags(overlay)))
                .is_some_and(|flags| flags.wall);
                if !wall {
                    return Ok(());
                }
                let target_cell = walk_lookup_cell(self.resolved_terrain.as_ref(), cell)?;
                let terrain = self.resolved_terrain.as_ref().unwrap();
                let at = terrain.native_cell_coord(target_cell);
                Some(TargetKind::Cell(at.0 as u16, at.1 as u16))
            }
        };
        if let Some(target) = target {
            #[cfg(test)]
            if super::fresh_oracle_seam::substitute(
                super::fresh_oracle_seam::FreshCallRecord::Override { target },
            ) {
                return Ok(());
            }
            self.mission_override_movement_blocker(id, target, rules, frame_effects);
        }
        Ok(())
    }
}

pub(super) fn walk_failed_path_receiver(
    entities: &EntityStore,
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
) -> Result<(), String> {
    let actor = entities
        .get(id)
        .ok_or("retired Walk failed-path receiver")?;
    if actor.mission.effective().raw() == 15 {
        crate::sim::mission::authority::leave_target_represented(
            entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            id,
            None,
            rules,
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
        call_follow_ups.null_destination(id);
    }
    Ok(())
}

pub(super) fn walk_short_path_receiver(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = entities.get(id).ok_or("retired Walk short-path receiver")?;
    if actor.category() == EntityCategory::Infantry
        && actor.locomotor.as_ref().is_some_and(|locomotor| {
            locomotor.active_kind() == LocomotorKind::Jumpjet && locomotor.piggyback().is_none()
        })
        && actor.navigation.path_replay().remaining_directions().len() < 4
        && interner
            .object_type(actor.type_ref(), rules)
            .is_some_and(|object| object.jumpjet)
    {
        return Err(
            "Infantry+4F8 JumpJet short-path continuation requires its locomotor owner".into(),
        );
    }
    Ok(())
}

impl crate::sim::world::ObjectSubstrate {

    fn walk_refused_animation(&mut self, id: u64) -> Result<(), String> {
        self.entities
            .get_mut(id)
            .ok_or("retired Walk refusal owner")?
            .locomotor
            .as_mut()
            .ok_or("Walk refusal requires locomotor")?
            .stop_movement_animation();
        self.walk_owner_clear_doing(id)
    }

    pub(super) fn walk_owner_clear_doing(&mut self, id: u64) -> Result<(), String> {
        let actor = self.entities.get_mut(id).ok_or("retired Walk owner")?;
        clear_walk_doing(actor);
        Ok(())
    }
    fn clear_walk_admission_path(&mut self, id: u64) -> Result<(), String> {
        let actor = self.entities.get_mut(id).ok_or("retired Walk path owner")?;
        actor.clear_live_path_head();
        Ok(())
    }
}

fn walk_code2_gate(
    runtime: &mut crate::sim::components::FootPathRuntime,
    frame: u32,
    blockage_delay: i32,
) -> Option<u8> {
    runtime.latch_blockage(frame, blockage_delay);
    if !runtime.movement_timer().expired(frame as i32) {
        return None;
    }
    Some(runtime.code2_urgency(frame))
}

pub(super) fn walk_doing_to_clear(actor: &crate::sim::game_entity::GameEntity) -> bool {
    actor.category() == EntityCategory::Infantry
        && actor
            .mission_leaf
            .as_infantry()
            .is_some_and(|leaf| matches!(leaf.doing(), 3 | 6 | 17))
}

pub(super) fn clear_walk_doing(actor: &mut crate::sim::game_entity::GameEntity) {
    if walk_doing_to_clear(actor) {
        actor
            .mission_leaf
            .set_infantry_doing_verified(-1)
            .expect("-1 is in the Doing table");
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "walk_jumpjet_flag_tests.rs"]
mod jumpjet_flag_tests;

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use crate::sim::combat::TargetKind;
    use crate::sim::mission::MissionType;
    use crate::sim::timer::CdTimer;

    #[test]
    fn a_tree_blocker_overrides_attack_without_stopping_the_frame() {
        use crate::sim::terrain_object::{TerrainObjectState, mark_terrain_raw_occupation};
        let (mut sim, rules, registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules("");
        let id = sim
            .spawn_object("ENGINEER", "Americans", 10, 10, 0, &rules)
            .expect("spawns");
        let tree = (11, 10);
        let type_ref = sim.interner.intern("TREE01");
        sim.terrain_objects.objects_mut_for_test().insert(
            900,
            TerrainObjectState::for_test(900, type_ref, tree.0, tree.1),
        );
        sim.terrain_objects
            .cell_index_mut_for_test()
            .insert(tree, 900);
        mark_terrain_raw_occupation(&mut sim.substrate.raw_cell_occupation, tree, 5);
        assert!(matches!(
            crate::sim::movement::track_fresh::find_blocking_object(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.terrain_objects,
                tree,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            ),
            Some(super::BlockingObject::Terrain(900))
        ));
        let candidate = crate::sim::components::DriveCoord::cell(11, 10, 0);

        let retry = sim
            .replay_walk_admission_response(id, false, candidate, 5, &rules, Some(&registry))
            .expect("the response completes");

        assert!(retry.is_none());
        let walker = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            walker.mission.effective().known(),
            Some(MissionType::Attack)
        );
        assert_eq!(walker.attack_target.target(), Some(TargetKind::Entity(900)));
        assert_eq!(
            walker.foot_speed.applied_fraction(),
            crate::util::fixed_math::SIM_ZERO
        );
    }

}
