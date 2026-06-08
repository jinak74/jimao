use super::foot_path::{FindPathResult, coord_cell};
use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::movement_tick::FootPathRequest;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::deploy::infantry_pending_deploy_stop_callback;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_path::foot_can_reach_navigation_cell;
use crate::sim::movement::foot_path::foot_path_zone_precheck;
use crate::sim::movement::infantry_action::apply_infantry_do_action;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::walk_admission::walk_failed_path_receiver;
use crate::sim::movement::walk_admission::walk_short_path_receiver;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::infantry_can_enter;

pub(crate) fn failed_path_requested_action(doing: i32, prone: bool) -> i32 {
    if (27..=30).contains(&doing) {
        28
    } else if prone {
        2
    } else {
        0
    }
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn walk_stop_moving(&mut self, id: u64, rules: &RuleSet) -> Result<(), String> {
        walk_stop_moving(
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
        )
    }
}

pub(crate) fn walk_stop_moving(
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
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("Walk Stop receiver retired")?;
    let invoke_callback = actor
        .locomotor
        .as_mut()
        .ok_or("Walk Stop requires a locomotor")?
        .stop_walk();
    if invoke_callback {
        infantry_pending_deploy_stop_callback(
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
        )?;
    }
    Ok(())
}

impl Simulation {

    pub(crate) fn run_walk_path_request(
        &mut self,
        request: &FootPathRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();

        self.substrate
            .entities
            .get_mut(id)
            .ok_or("retired Walk path requester")?
            .navigation
            .path_runtime_mut()
            .start_movement(frame, rules.general.path_delay_ticks());
        match self.foot_find_path(request, rules, registry, frame_effects)? {
            FindPathResult::Route => {

                self.substrate
                    .entities
                    .get_mut(id)
                    .ok_or("retired Walk path requester")?
                    .navigation
                    .path_runtime_mut()
                    .reload_retries();
                walk_short_path_receiver(&self.substrate.entities, &self.interner, id, rules)?;
                Ok(true)
            }
            FindPathResult::Failed => {

                if let Some(locomotor) = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .and_then(|actor| actor.locomotor.as_mut())
                {
                    locomotor.stop_movement_animation();
                }
                self.finish_failed_walk_process(id, rules, registry, frame_effects)?;
                Ok(false)
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn infantry_stop_driver(&mut self, id: u64, rules: &RuleSet) -> Result<(), String> {
        infantry_stop_driver(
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
        )
    }
}

pub(crate) fn infantry_stop_driver(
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
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired failed-path receiver")?;
    let facts = super::infantry_action::DoActionType::of(&*interner, actor.type_ref(), rules)
        .ok_or("failed-path receiver requires the Infantry type")?;
    let doing = actor
        .mission_leaf
        .as_infantry()
        .ok_or("failed-path receiver requires Infantry Doing")?
        .doing();
    let prone = actor
        .infantry
        .as_ref()
        .is_some_and(|infantry| infantry.is_prone());
    let on_bridge = actor.on_bridge();
    let coord = ground_pose::position_world_coord(&actor.position);

    let direction = i32::from(crate::util::direction_tables::dir_from_facing16(
        actor.body_facing_current(session.binary_frame()),
    ));
    let requested = failed_path_requested_action(doing, prone);
    apply_infantry_do_action(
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
        requested,
        false,
        false,
        &facts,
        rules,
    )?;

    let terrain = resolved_terrain
        .as_ref()
        .ok_or("failed-path receiver requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup(coord_cell(coord));

    let height = ground_pose::query_object_cell_height(&cells, coord, on_bridge);

    let answer = infantry_can_enter(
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
        cell,
        InfantryEntryArgs {
            direction,
            height,
            previous_cell: None,
        },
        rules,
    );
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("failed-path receiver actor retired during Can_Enter_Cell")?;
    match answer {

        Ok(answer) => {
            actor
                .infantry
                .as_mut()
                .ok_or("failed-path receiver requires Infantry runtime state")?
                .record_cell_entry(answer.is_nonzero());
        }
        Err(cause) => log::debug!("infantry {id} Stop_Driver Can_Enter_Cell: {cause}"),
    }
    if actor.locomotor.is_none() {
        return Err("Stop_Driver requires a locomotor".into());
    }

    locomotor_stop_moving(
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
    )
}

impl Simulation {
    fn finish_failed_walk_process(
        &mut self,
        id: u64,
        rules: &RuleSet,
        _registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {

        let destination = self
            .substrate
            .entities
            .get(id)
            .and_then(|e| e.locomotor.as_ref())
            .and_then(|l| l.walk_destination())
            .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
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
        } else {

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
            let actor = self
                .substrate
                .entities
                .get(id)
                .ok_or("retired failed Walk actor")?;
            let current = ground_pose::position_world_coord(&actor.position);
            let destination = actor
                .locomotor
                .as_ref()
                .and_then(|loco| loco.walk_destination())
                .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
            let close = crate::sim::cell_kernel::native_xyz_distance(
                current.x.wrapping_sub(destination.x),
                current.y.wrapping_sub(destination.y),
                current.z.wrapping_sub(destination.z),
            ) < rules.general.close_enough;
            if close && actor.seldom.tether.partner().is_none() {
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
            } else if actor.navigation.path_runtime().retries_left() != 0 {

                self.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .navigation
                    .path_runtime_mut()
                    .decrement_retries_left();
            } else {
                let retry = self.finish_exhausted_walk_retry(id, rules, frame_effects);
                self.apply_call_follow_ups(rules, frame_effects);
                retry?;
            }
        }
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired failed Walk actor")?;

        actor
            .foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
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
        answer
    }

    fn finish_exhausted_walk_retry(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        Self::play_foot_path_scold(&self.substrate, &mut self.sound_events, id, rules);
        self.substrate
            .entities
            .get_mut(id)
            .ok_or("retired exhausted Walk actor")?
            .navigation
            .path_runtime_mut()
            .clear_scold_latch();
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired exhausted Walk actor")?;
        let destination = actor
            .locomotor
            .as_ref()
            .and_then(|loco| loco.walk_destination())
            .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        if actor.in_playfield()
            && !foot_can_reach_navigation_cell(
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
            )?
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
        }

        let target = self
            .substrate
            .entities
            .get(id)
            .and_then(|e| e.attack_target.target());
        if let Some(target) = target {
            let coordinate = super::navcom::nav_target_coordinate(
                target.into(),
                Some(id),
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                Some((rules, &self.interner)),
            )?;
            let actor = self
                .substrate
                .entities
                .get(id)
                .ok_or("retired exhausted Walk actor")?;
            if actor.in_playfield()
                && actor.attack_target.target().is_some()
                && !foot_can_reach_navigation_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &self.team_script_vm,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    id,
                    coordinate,
                    rules,
                )?
            {
                self.assign_target_represented(id, None, rules, frame_effects)
                    .map_err(|error| format!("{error:?}"))?;
            }
        }
        Ok(())
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn receiver_action_follows_0x51daf6_selection() {
        for doing in 27..=30 {
            assert_eq!(failed_path_requested_action(doing, true), 28);
        }
        assert_eq!(failed_path_requested_action(0, true), 2);
        assert_eq!(failed_path_requested_action(-1, false), 0);
        assert_eq!(failed_path_requested_action(3, false), 0);
    }
}
