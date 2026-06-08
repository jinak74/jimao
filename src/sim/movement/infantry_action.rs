use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::infantry_sequence::{action_kind, action_record};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_path::foot_can_reach_navigation_cell;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::ground_pose::set_object_z;
use crate::sim::movement::walk_path::infantry_stop_driver;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::slave_is_full;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::damage_consequences::DamageCommitReceipt;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::infantry_can_enter;
use crate::sim::world::leave_dead_body;
use crate::sim::world::object_ai_post_movement_promote_one;

pub(crate) const DO_READY: i32 = 0;
pub(crate) const DO_GUARD: i32 = 1;
pub(crate) const DO_PRONE: i32 = 2;
pub(crate) const DO_WALK: i32 = 3;
pub(crate) const DO_DOWN: i32 = 5;
pub(crate) const DO_CRAWL: i32 = 6;
pub(crate) const DO_UP: i32 = 7;
pub(crate) const DO_IDLE1: i32 = 9;
pub(crate) const DO_IDLE2: i32 = 0x0A;
pub(crate) const DO_TREAD: i32 = 0x10;
pub(crate) const DO_SWIM: i32 = 0x11;
pub(crate) const DO_HOVER: i32 = 0x17;
pub(crate) const DO_FLY: i32 = 0x18;
pub(crate) const DO_FIRE_FLY: i32 = 0x1A;
pub(crate) const DO_DEPLOY: i32 = 0x1B;
pub(crate) const DO_DEPLOYED: i32 = 0x1C;
pub(crate) const DO_DEPLOYED_IDLE: i32 = 0x1E;
pub(crate) const DO_UNDEPLOY: i32 = 0x1F;
pub(crate) const DO_CHEER: i32 = 0x20;
pub(crate) const DO_PARADROP: i32 = 0x21;
pub(crate) const DO_AIR_DEATH_START: i32 = 0x22;
pub(crate) const DO_AIR_DEATH_FALLING: i32 = 0x23;
pub(crate) const DO_AIR_DEATH_FINISH: i32 = 0x24;
pub(crate) const DO_PANIC: i32 = 0x25;
pub(crate) const DO_CARRY: i32 = 0x27;

pub(crate) const DO_STRUGGLE: i32 = crate::rules::infantry_sequence::DO_STRUGGLE;

pub(crate) fn in_death_sequence(doing: i32) -> bool {
    matches!(doing, 0x0B..=0x0F | 0x14 | 0x15 | 0x22..=0x24)
}

pub(crate) fn doing_owns_sequence(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Infantry
}

pub(crate) fn uses_jumpjet_locomotor(entity: &GameEntity) -> bool {
    entity.category() == EntityCategory::Infantry
        && entity
            .locomotor
            .as_ref()
            .is_some_and(|locomotor| locomotor.jumpjet_runtime().is_some())
}

pub(crate) fn do_action_admits(current: i32, requested: i32, force: bool) -> bool {
    if requested == current {
        return false;
    }
    force || current == -1 || action_record(current).is_some_and(|record| record.interruptible)
}

pub(crate) fn takes_default_arm(action: i32) -> bool {
    !matches!(
        action,
        0x0B..=0x0F | 0x14 | 0x15 | 0x1B | 0x1F | 0x21 | 0x22 | 0x24 | 0x26
    )
}

fn is_prone(entity: &GameEntity) -> bool {
    entity
        .infantry
        .as_ref()
        .is_some_and(|infantry| infantry.is_prone())
}

fn deploy_action(doing: i32) -> bool {
    (DO_DEPLOY..=DO_DEPLOYED_IDLE).contains(&doing)
}

pub(crate) fn infantry_cheer(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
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
    bypass_admission: bool,
    rules: &RuleSet,
) {
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };
    let Some(infantry) = actor.mission_leaf.as_infantry() else {
        return;
    };
    if !bypass_admission
        && (!matches!(actor.mission.effective().raw(), 5 | 11)
            || !matches!(infantry.doing(), DO_READY | DO_IDLE1 | DO_IDLE2 | DO_CHEER))
    {
        return;
    }
    if let Err(cause) = infantry_do_action(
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
        DO_CHEER,
        false,
        rules,
    ) {
        log::debug!("infantry {id} Cheer: {cause}");
    }
}

impl Simulation {

    pub(crate) fn foot_play_idle_animation(
        &mut self,
        id: u64,
        variant: i32,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self
            .substrate
            .entities
            .get(id)
            .is_some_and(|actor| actor.category() == EntityCategory::Infantry)
        {
            return;
        }
        let action = if variant == 1 { DO_IDLE2 } else { DO_IDLE1 };
        let answer = infantry_do_action(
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
            action,
            false,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Err(cause) = answer {
            log::debug!("infantry {id} PlayIdleAnim: {cause}");
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn infantry_do_action(
        &mut self,
        id: u64,
        requested: i32,
        force: bool,
        rules: &RuleSet,
    ) -> Result<bool, String> {
        infantry_do_action(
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
            requested,
            force,
            rules,
        )
    }
}

pub(crate) fn infantry_do_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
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
    requested: i32,
    force: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    infantry_do_action_from(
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
        force,
        false,
        rules,
    )
}

pub(crate) fn infantry_do_action_random_start(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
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
    requested: i32,
    force: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    infantry_do_action_from(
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
        force,
        true,
        rules,
    )
}

fn infantry_do_action_from(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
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
    requested: i32,
    force: bool,
    random_start: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Do_Action receiver")?;
    let facts = DoActionType::of(&*interner, actor.type_ref(), rules)
        .ok_or("Do_Action requires the Infantry type")?;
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
        force,
        random_start,
        &facts,
        rules,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_infantry_do_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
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
    requested: i32,
    force: bool,
    random_start: bool,
    facts: &DoActionType,
    rules: &RuleSet,
) -> Result<bool, String> {

    if requested == -1 {
        return Ok(false);
    }
    if action_record(requested).is_none() {
        return Err(format!(
            "Do_Action request {requested} has no native action record"
        ));
    }

    let kind = action_kind(requested);
    let sequences = rules.animation_sequence_by_handle(facts.handle);

    let record = |action: i32| sequences.and_then(|set| set.infantry_action(action));

    let has_sequence = match record(requested) {
        Some(record) => record.frames_per_facing != 0,
        None => kind
            .and_then(|kind| sequences.and_then(|set| set.get(&kind)))
            .is_some_and(|sequence| sequence.frame_count != 0),
    };
    if !has_sequence {
        return Ok(false);
    }
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Do_Action receiver")?;
    let current = actor
        .mission_leaf
        .as_infantry()
        .ok_or("Do_Action requires Infantry Doing")?
        .doing();
    let on_bridge = actor.on_bridge();
    if current == DO_PARADROP && actor.is_falling_down() {
        return Ok(false);
    }
    if requested == DO_DOWN && !facts.crawls {
        return Ok(false);
    }

    let mut requested = if requested == DO_WALK
        && actor.seldom.slave.owner().is_some()
        && slave_is_full(&substrate.entities, &*interner, id, rules)
    {
        DO_CARRY
    } else {
        requested
    };
    if facts.movement_zone == MovementZone::AmphibiousDestroyer {

        let physical = super::ground_pose::position_world_coord(&actor.position);
        let packed = ((physical.x / 256) as i16, (physical.y / 256) as i16);
        let land = if let Some(terrain) = resolved_terrain.as_ref() {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            cells.land_type(cells.lookup(packed))
        } else {
            let dummy = effective_shared_cell_dummy(resolved_terrain.as_ref(), shared_cell_dummy);
            dummy.stamp_coord(i32::from(packed.0), i32::from(packed.1));
            dummy.land_type()
        };
        let on_land = !matches!(land, 2 | 6) || on_bridge;
        if !on_land {

            requested = match requested {
                0 | 2 => DO_TREAD,

                5 if rules.npatch_fixes() => DO_TREAD,
                3 | 6 => DO_SWIM,
                9 => 18,
                10 => 19,
                11 => 20,
                12 => 21,
                4 | 8 => 22,
                other => other,
            };
        }
        let old_water_state = actor.mission_leaf.as_infantry().unwrap().water_state();
        let object = rules.object_by_handle(facts.handle);
        let sound_id = match (old_water_state, on_land) {
            (0, true) => object.leave_water_sound.as_ref(),
            (1, false) => object.enter_water_sound.as_ref(),
            _ => None,
        };
        if let Some(sound_id) = sound_id {

            sounds.emit(crate::sim::world::SimSoundEvent::voc_at_location(
                rules.sound_name(sound_id),
                actor,
                resolved_terrain.as_ref(),
            ));
        }

        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .mission_leaf
            .set_infantry_water_state(on_land);
    }
    let actor = substrate
        .entities
        .get(id)
        .ok_or("retired Do_Action receiver")?;

    let hover_frames = match record(DO_HOVER) {
        Some(record) => record.start_frame > 0,
        None => sequences
            .and_then(|set| set.get(&crate::sim::animation::SequenceKind::Hover))
            .is_some_and(|sequence| sequence.start_frame > 0),
    };
    if requested == DO_READY
        && crate::sim::movement::air_movement::is_high_flying(
            actor,
            resolved_terrain.as_ref(),
            Some((rules, &*interner)),
        )
        && !on_bridge
        && hover_frames
    {
        requested = DO_HOVER;
    }
    let fear = actor
        .infantry
        .as_ref()
        .map_or(0, |infantry| infantry.fear_level());
    if requested == DO_WALK && fear >= 200 {
        requested = DO_PANIC;
    }
    if !do_action_admits(current, requested, force) {
        return Ok(false);
    }

    let mut rate = i32::from(
        action_record(requested)
            .ok_or("Do_Action has no native action record")?
            .frame_delay,
    );
    if matches!(requested, 9 | 10 | 18 | 19 | 23 | 32) {
        rate = session.game_options().speed_normalize(rate);
    }

    Simulation::emit_deploy_action_sound(
        &mut *interner,
        &*substrate,
        resolved_terrain.as_ref(),
        &mut *sounds,
        id,
        requested,
        rules,
    )?;

    let first_stage = if random_start {
        let count = match record(requested) {
            Some(record) => record.frames_per_facing,
            None => action_kind(requested)
                .and_then(|kind| sequences.and_then(|set| set.get(&kind)))
                .map_or(0, |sequence| i32::from(sequence.frame_count)),
        };
        rng.next_range_i32_inclusive(0, count.max(1) - 1)
    } else {
        0
    };
    let actor = substrate
        .entities
        .get_mut(id)
        .ok_or("retired Do_Action receiver")?;
    actor
        .mission_leaf
        .set_infantry_doing_verified(requested)
        .map_err(|error| format!("Do_Action wrote an invalid Doing: {error:?}"))?;

    actor.restart_native_stage(first_stage, session.binary_frame() as i32, rate);

    if actor.health.current() == 0
        && let Err(cause) = infantry_stop_driver(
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
    {
        log::debug!("infantry {id} Do_Action Stop_Driver: {cause}");
    }
    let Some(actor) = substrate.entities.get_mut(id) else {
        return Ok(true);
    };
    if let Some(infantry) = actor.infantry.as_mut() {
        match requested {
            DO_DOWN => infantry.lie_down(),
            DO_UP | DO_DEPLOY => infantry.stand_up(),
            _ => {}
        }
    }
    Ok(true)
}

impl Simulation {

    pub(crate) fn infantry_action_turn(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<DamageCommitReceipt, String> {
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(DamageCommitReceipt::default());
        };

        if actor.category() != EntityCategory::Infantry || !actor.is_object_alive() {
            return Ok(DamageCommitReceipt::default());
        }

        if actor.mission_leaf.foot_firing_sequence_latch() != 0 && actor.native_stage().rate() == 0
        {
            let requested = if actor.infantry_deploy_doing() {
                DO_DEPLOYED
            } else {
                DO_READY
            };
            self.substrate
                .entities
                .get_mut(id)
                .expect("retained action receiver")
                .mission_leaf
                .set_foot_firing_sequence(0);
            let answer = infantry_do_action(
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
                requested,
                false,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            answer?;
        }

        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|actor| actor.in_playfield())
            && self.team_script_vm.member_team_leaving_map(id) == Some(false)
        {
            self.team_script_vm.mark_member_team_leaving_map(id);
        }

        let capture = self.infantry_try_thief_capture(id, rules, registry, effects)?;
        if capture.consumed {
            let mut receipt = DamageCommitReceipt::default();
            receipt.bridge_state_changed = capture.bridge_state_changed;
            return Ok(receipt);
        }
        object_ai_post_movement_promote_one(
            &mut self.substrate,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        );

        let bridge_changed = self.infantry_fear_turn(id, rules, registry, effects)?;

        let mut receipt = self.commit_fire_visit(
            crate::sim::combat::world_fire::FireVisit::InfantryTarget(id),
            rules,
            registry,
            effects,
        );
        receipt.bridge_state_changed |= bridge_changed || capture.bridge_state_changed;
        if self
            .substrate
            .entities
            .get(id)
            .is_none_or(|actor| !actor.is_object_alive())
        {
            return Ok(receipt);
        }
        if self.infantry_sequencer(id, rules, effects) {
            return Ok(receipt);
        }
        self.infantry_movement_actions(id, rules, registry, effects);
        Ok(receipt)
    }

    pub(crate) fn infantry_sequencer(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(actor) = self.substrate.entities.get(id) else {
            return false;
        };
        let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
            return false;
        };
        let actor_type = actor.type_ref();
        let complete = if doing != -1 {
            let stage = actor.native_stage().value();
            let sequences = self.interner.animation_sequence_in_category(
                actor.type_ref(),
                crate::rules::object_type::ObjectCategory::Infantry,
                rules,
            );
            let count = match sequences.and_then(|set| set.infantry_action(doing)) {
                Some(record) => record.frames_per_facing,
                None => action_kind(doing)
                    .and_then(|kind| sequences.and_then(|set| set.get(&kind)))
                    .map_or(0, |def| i32::from(def.frame_count)),
            };
            stage >= count
        } else {
            true
        };

        let webbed = actor.is_webbed(self.session.binary_frame() as i32);
        let complete = complete && !(webbed && !in_death_sequence(doing));
        let uninitialized = if complete {
            match doing {
                DO_STRUGGLE => {

                    let answer = infantry_do_action(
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
                        DO_PRONE,
                        true,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    if let Err(cause) = answer {
                        log::debug!("infantry {id} Struggle completion: {cause}");
                    }
                    false
                }
                DO_AIR_DEATH_START => {
                    let answer = infantry_do_action(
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
                        DO_AIR_DEATH_FALLING,
                        true,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    if let Err(cause) = answer {
                        log::debug!("infantry {id} AirDeathFalling: {cause}");
                    }
                    false
                }
                0x14 | 0x15 | DO_AIR_DEATH_FINISH => {

                    self.uninit_with_context(
                        id,
                        crate::sim::world::UninitContext::new(rules).with_effects(effects),
                    );
                    true
                }
                action if takes_default_arm(action) => {

                    if let Some(facing) = self
                        .interner
                        .animation_sequence_in_category(
                            actor_type,
                            crate::rules::object_type::ObjectCategory::Infantry,
                            rules,
                        )
                        .and_then(|set| set.infantry_action(action))
                        .and_then(|record| {
                            crate::rules::infantry_sequence::completion_facing(record.facing_hint)
                        })
                        && let Some(actor) = self.substrate.entities.get_mut(id)
                    {
                        crate::sim::animation::snap_completion_facing(
                            &mut actor.body_facing,
                            facing,
                            self.session.binary_frame(),
                        );
                    }
                    infantry_default_action(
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
                        action,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    false
                }
                DO_DEPLOY | 31 => {
                    let completion = self.infantry_deploy_completion(id, doing, rules, effects);
                    self.apply_call_follow_ups(rules, effects);
                    if let Err(cause) = completion {
                        log::debug!("infantry {id} deployment completion: {cause}");
                    }
                    false
                }
                11..=15 => {
                    leave_dead_body(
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
                        &mut self.houses,
                        &mut self.resolved_terrain,
                        &self.shared_cell_dummy,
                        &mut self.overlay_grid,
                        &mut self.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        id,
                        rules,
                    );
                    self.uninit_with_context(
                        id,
                        crate::sim::world::UninitContext::new(rules).with_effects(effects),
                    );
                    true
                }
                38 => {

                    let requested = if self.substrate.entities.get(id).is_some_and(|actor| {
                        actor.mission.effective().known()
                            == Some(crate::sim::mission::MissionType::Harvest)
                    }) {
                        38
                    } else {
                        DO_READY
                    };
                    let answer = infantry_do_action(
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
                        requested,
                        true,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    if let Err(cause) = answer {
                        log::debug!("infantry {id} Shovel completion: {cause}");
                    }
                    false
                }
                _ => false,
            }
        } else {
            false
        };

        if self.substrate.entities.get(id).is_some_and(|actor| {
            actor
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| leaf.doing() == DO_PARADROP)
                && !actor.is_falling_down()
        }) {
            let answer = infantry_do_action(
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
                DO_READY,
                true,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            if let Err(cause) = answer {
                log::debug!("infantry {id} Paradrop completion: {cause}");
            }
        }
        infantry_sequence_sounds(
            &self.substrate.entities,
            &self.interner,
            &mut self.sound_events,
            self.resolved_terrain.as_ref(),
            id,
            rules,
        );

        uninitialized
            || self
                .substrate
                .entities
                .get(id)
                .is_none_or(|actor| !actor.lifecycle.object_alive())
    }
}

fn infantry_sequence_sounds(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    sound_events: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(actor) = entities.get(id) else {
        return;
    };
    let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
        return;
    };
    if doing == -1 || !actor.native_stage().changed() {
        return;
    }
    let Some(object) = interner.object_type_in_category(
        actor.type_ref(),
        crate::rules::object_type::ObjectCategory::Infantry,
        rules,
    ) else {
        return;
    };
    let mut sounds = object.sequence_sounds(doing).peekable();
    if sounds.peek().is_none() {
        return;
    }
    let count = interner
        .animation_sequence_in_category(
            actor.type_ref(),
            crate::rules::object_type::ObjectCategory::Infantry,
            rules,
        )
        .and_then(|set| set.infantry_action(doing))
        .map_or(0, |record| record.frames_per_facing);
    let frame = actor.native_stage().value() % count.max(1);
    for sound in sounds.filter(|sound| sound.frame == frame) {
        sound_events.emit(crate::sim::world::SimSoundEvent::voc_at_location(
            rules.sound_name(&sound.sound_id),
            actor,
            terrain,
        ));
    }
}

impl Simulation {

    pub(crate) fn infantry_crash_impact(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(actor) = self.substrate.entities.get(id) else {
            return;
        };
        let crashable = self
            .interner
            .object_type_in_category(
                actor.type_ref(),
                crate::rules::object_type::ObjectCategory::Infantry,
                rules,
            )
            .is_some_and(|object| object.crashable);
        if !crashable {
            return;
        }

        let [x, y] = crate::sim::movement::ground_pose::object_center_xy(actor);
        let (high_bridge, deck_z) =
            self.resolved_terrain
                .as_ref()
                .map_or((false, None), |terrain| {
                    let cell = terrain.native_cell_identity((
                        crate::util::lepton::lepton_to_cell_packed(x),
                        crate::util::lepton::lepton_to_cell_packed(y),
                    ));
                    (
                        terrain.native_cell_flags(cell) & 0x100 != 0,
                        super::ground_pose::corrected_deck_z(terrain, cell),
                    )
                });
        if let Some(z) = deck_z {

            set_object_z(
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
                z,
                rules,
                Some(rules.overlay_registry()),
            );
        } else {
            let height = if high_bridge {
                crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
            } else {
                0
            };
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
                height,
                rules,
                effects,
            );
        }
        let answer = infantry_do_action(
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
            DO_AIR_DEATH_FINISH,
            true,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Err(cause) = answer {
            log::debug!("infantry {id} AirDeathFinish: {cause}");
        }
    }
}

fn infantry_drop_unreachable_nav_com(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let Some(actor) = entities.get(id) else {
        return Ok(());
    };
    let Some(nav_com) = actor.navigation.nav_com() else {
        return Ok(());
    };
    let destination = super::navcom::nav_target_coordinate(
        nav_com,
        Some(id),
        entities,
        voxel_anims,
        terrain_objects,
        resolved_terrain,
        Some((rules, interner)),
    )?;
    if actor
        .infantry
        .as_ref()
        .is_some_and(|infantry| infantry.cell_entry_blocked())
    {
        let terrain = resolved_terrain.ok_or("the recovery requires map cells")?;
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let here = super::foot_path::coord_cell(foot_navigation_coordinate(
            entities,
            resolved_terrain,
            id,
        )?);
        let answer = infantry_can_enter(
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
            cells.lookup(here),
            super::infantry_entry::InfantryEntryArgs {
                direction: -1,
                height: -1,
                previous_cell: None,
            },
            rules,
        )?;
        if answer == super::infantry_entry::InfantryEntryClass::Impassable7 {
            return Ok(());
        }
    }
    let actor = entities
        .get(id)
        .ok_or("the recovery's infantryman disappeared")?;
    if super::motion_query::is_moving(actor) != Some(false)
        || actor.seldom.tether.partner().is_some()
        || !actor.in_playfield()
        || foot_can_reach_navigation_cell(
            playfield_bounds,
            playfield_size_height,
            entities,
            interner,
            session,
            teams,
            zone_grid,
            resolved_terrain,
            id,
            destination,
            rules,
        )?
    {
        return Ok(());
    }
    let actor = entities
        .get(id)
        .ok_or("the recovery's infantryman disappeared")?;
    if interner
        .object_type_in_category(
            actor.type_ref(),
            crate::rules::object_type::ObjectCategory::Infantry,
            rules,
        )
        .is_some_and(|object| object.infiltrate)
        || actor.mission.effective().known() == Some(crate::sim::mission::MissionType::Enter)
    {
        return Ok(());
    }
    call_follow_ups.null_destination(id);
    Ok(())
}

impl Simulation {

    pub(crate) fn infantry_movement_actions(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let stopped_move = self.substrate.entities.get(id).is_some_and(|actor| {
            actor.category() == EntityCategory::Infantry
                && actor.mission.effective().known() == Some(crate::sim::mission::MissionType::Move)
                && super::motion_query::is_moving(actor) == Some(false)
        });
        if stopped_move {
            let destination = self
                .substrate
                .entities
                .get(id)
                .and_then(|actor| actor.navigation.nav_com());
            if let Some(destination) = destination {
                if let Err(cause) =
                    self.assign_infantry_destination(id, destination, rules, registry, effects)
                {
                    log::debug!("Infantry {id} stopped Move destination: {cause}");
                }
                if let Some(actor) = self.substrate.entities.get_mut(id) {
                    actor
                        .foot_speed
                        .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
                }
            } else {
                self.infantry_enter_idle_mode(id, rules, registry, effects);
            }
        }
        if let Err(cause) = infantry_drop_unreachable_nav_com(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            rules,
        ) {
            log::debug!("Infantry {id} unreachable NavCom recovery: {cause}");
        }
        self.apply_call_follow_ups(rules, effects);
        let Some(actor) = self.substrate.entities.get(id) else {
            return;
        };
        if !doing_owns_sequence(actor) {
            return;
        }
        let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
            return;
        };
        let moving_now = super::motion_query::is_really_moving_now(
            actor,
            super::SpeedRules::new(rules, &self.interner, &self.houses),
            self.session.binary_frame(),
        );
        let requested = if moving_now {
            let jumpjet_type = self
                .interner
                .object_type_in_category(
                    actor.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )
                .is_some_and(|object| object.jumpjet);
            if jumpjet_type && uses_jumpjet_locomotor(actor) {
                let firing = actor.mission_leaf.foot_firing_sequence_latch() != 0;
                if firing {
                    return;
                }
                if actor.foot_speed.above_eight_tenths() {
                    DO_FLY
                } else {
                    DO_HOVER
                }
            } else if is_prone(actor) {
                DO_CRAWL
            } else {
                DO_WALK
            }
        } else {
            match doing {
                DO_WALK | DO_FLY | DO_HOVER => DO_READY,
                DO_CRAWL => DO_PRONE,
                DO_SWIM => DO_TREAD,
                _ => return,
            }
        };
        let answer = infantry_do_action(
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
            requested,
            false,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Err(cause) = answer {
            log::debug!("infantry {id} locomotion action: {cause}");
        }
    }

    pub(crate) fn infantry_target_change_action(&mut self, id: u64, rules: &RuleSet) {
        let Some(actor) = self.substrate.entities.get(id) else {
            return;
        };
        if actor.category() != EntityCategory::Infantry || actor.health.current() <= 0 {
            return;
        }
        let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
            return;
        };
        let requested = if deploy_action(doing) {
            DO_DEPLOYED
        } else if is_prone(actor) {
            DO_PRONE
        } else {
            DO_READY
        };
        self.substrate
            .entities
            .get_mut(id)
            .expect("target-change receiver was borrowed above")
            .mission_leaf
            .set_foot_firing_sequence(0);

        let mut effects = crate::sim::world::FrameEffects::default();
        let answer = infantry_do_action(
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
            requested,
            false,
            rules,
        );
        self.apply_call_follow_ups(rules, &mut effects);
        if let Err(cause) = answer {
            log::debug!("infantry {id} target change action: {cause}");
        }
    }
}

pub(crate) fn infantry_fire_refused_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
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
) {
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };
    if !doing_owns_sequence(actor) {
        return;
    }
    let Some(doing) = actor.mission_leaf.as_infantry().map(|leaf| leaf.doing()) else {
        return;
    };
    let requested = if is_prone(actor) {
        DO_PRONE
    } else if deploy_action(doing) {
        DO_DEPLOYED
    } else {
        DO_READY
    };
    substrate
        .entities
        .get_mut(id)
        .expect("retained refused-fire receiver")
        .mission_leaf
        .set_foot_firing_sequence(0);
    if let Err(cause) = infantry_do_action(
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
        rules,
    ) {
        log::debug!("infantry {id} refused fire action: {cause}");
    }
}

fn infantry_default_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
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
    action: i32,
    rules: &RuleSet,
) {
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };

    let is_moving = super::motion_query::is_moving(actor) == Some(true);
    let moving = is_moving && actor.foot_speed.above_tenth();

    if matches!(action, 40 | 41)
        && actor.airstrike_link().is_some()
        && actor.attack_target.target().is_some()
        && !is_moving
    {
        let requested = if is_prone(actor) { 41 } else { 40 };
        if let Err(cause) = infantry_do_action(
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
            true,
            rules,
        ) {
            log::debug!("infantry {id} designation repeat: {cause}");
        }
        if let Some(actor) = substrate.entities.get_mut(id) {
            actor.mission_leaf.set_foot_firing_sequence(0);
        }
        return;
    }
    let requested = if moving {
        if is_prone(actor) { DO_CRAWL } else { DO_WALK }
    } else if deploy_action(action) {
        DO_DEPLOYED
    } else if is_prone(actor) {
        DO_PRONE
    } else {
        DO_READY
    };
    let result = infantry_do_action(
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
        true,
        rules,
    );
    if let Err(cause) = result {
        log::debug!("infantry {id} action {action} completion: {cause}");
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn infantry_health_reset(&mut self, id: u64) {
        if let Some(actor) = self.entities.get_mut_if(id, |actor| {
            actor.health.current() <= 0
                && actor
                    .mission_leaf
                    .as_infantry()
                    .is_some_and(|leaf| !in_death_sequence(leaf.doing()))
        }) {
            actor.health.set(1);
        }
    }
}

pub(super) struct DoActionType {

    pub(super) handle: crate::rules::ruleset::TypeHandle,

    pub(super) movement_zone: MovementZone,

    pub(super) crawls: bool,
}

impl DoActionType {

    pub(super) fn of(
        interner: &crate::sim::intern::StringInterner,
        type_ref: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) -> Option<Self> {
        let handle = interner.type_handle_in_category(
            type_ref,
            crate::rules::object_type::ObjectCategory::Infantry,
            rules,
        )?;
        let object = rules.object_by_handle(handle);
        Some(Self {
            handle,
            movement_zone: object.movement_zone,
            crawls: object.crawls,
        })
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "infantry_action_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "infantry_water_action_tests.rs"]
mod water_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "infantry_unreachable_navcom_tests.rs"]
mod unreachable_navcom_tests;
