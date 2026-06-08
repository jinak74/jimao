use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::GeneralRules;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_coordinate::foot_should_be_on_bridge;
use crate::sim::movement::infantry_scatter::infantry_destination_inputs_available;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::infantry_can_enter;
use crate::sim::world::mover_can_enter;
use std::sync::Arc;

const TELEPORT_WARP_DRAW_FLAGS: u32 = 0x600;

#[derive(Clone, Copy)]
pub(crate) enum WarpSound {
    Out,
    In,
}

impl crate::sim::world::Simulation {

    pub(crate) fn teleport_warp_sound(
        interner: &mut StringInterner,
        substrate: &ObjectSubstrate,
        terrain: Option<&ResolvedTerrainGrid>,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        sound: WarpSound,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let world = super::ground_pose::object_location(entity, terrain).into();
        let object = interner.object_type(entity.type_ref(), rules);
        let name = match sound {
            WarpSound::Out => object
                .and_then(|object| object.chrono_out_sound.clone())
                .or_else(|| rules.general.chrono_out_sound.clone()),
            WarpSound::In => object
                .and_then(|object| object.chrono_in_sound.clone())
                .or_else(|| rules.general.chrono_in_sound.clone()),
        };
        if let Some(name) = name {
            let sound_id = interner.intern(&name);
            sound_events.emit(crate::sim::world::SimSoundEvent::ChronoTeleport { sound_id, world });
        }
    }
}

pub(crate) fn teleport_warp_out(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let location = super::ground_pose::object_location(entity, resolved_terrain.as_ref());
    let world = crate::sim::anim_class::AnimWorldCoord {
        x: location.x,
        y: location.y,
        z: location.z,
    };
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    let type_id = interner.intern(&rules.general.warp_out.name);
    let descriptor = AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: TELEPORT_WARP_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    if let Err(error) = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world,
    ) {

        log::debug!(
            "teleport warp [{}] did not construct: {error}",
            rules.general.warp_out.name
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TeleportPhase {

    Relocate,

    ChronoDelay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialMovementOutcome {
    Continue,
    Complete,
    Abort,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TeleportState {
    phase: TeleportPhase,

    destination: Option<DriveCoord>,

    delay_timer: crate::sim::timer::CdTimer,
}

impl TeleportState {
    pub fn phase(&self) -> TeleportPhase {
        self.phase
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn chrono_delay_ticks(&self) -> u32 {
        self.delay_timer.duration().max(0) as u32
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn destination(&self) -> Option<DriveCoord> {
        self.destination
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn target_cell(&self) -> Option<(u16, u16)> {
        self.destination
            .map(|coord| ((coord.x / 256) as u16, (coord.y / 256) as u16))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(phase: TeleportPhase, rx: u16, ry: u16, ticks: u32) -> Self {
        Self {
            phase,
            destination: Some(DriveCoord::cell(rx, ry, 0)),
            delay_timer: crate::sim::timer::CdTimer::started(0, ticks as i32),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_destination_for_test(&mut self, destination: DriveCoord) {
        self.destination = Some(destination);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_ticks_for_test(&mut self, ticks: u32) {
        self.delay_timer =
            crate::sim::timer::CdTimer::from_raw(self.delay_timer.start_frame(), ticks as i32);
    }

    pub fn warp_in_active(&self) -> bool {
        self.phase == TeleportPhase::ChronoDelay && self.delay_timer.duration() > 0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct ChronoWarpDelay(i32);

impl ChronoWarpDelay {

    pub(crate) const fn get(self) -> i32 {
        self.0
    }

    pub(crate) fn store(&mut self, frames: i32) {
        self.0 = frames;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChronoWarp {

    state: u8,

    pending_state: u8,

    timer: crate::sim::timer::CdTimer,

    destination: DriveCoord,

    latched: bool,

    #[serde(rename = "warped_out")]
    legacy_warped_out: bool,

    warping_in: bool,
}

impl std::hash::Hash for ChronoWarp {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.state.hash(state);
        self.timer.hash(state);
        self.destination.hash(state);
        self.latched.hash(state);
        self.is_departing().hash(state);
        self.warping_in.hash(state);

        if self.pending_state != 0 {
            b"chrono-pending-v376".hash(state);
            self.pending_state.hash(state);
        }
    }
}

impl ChronoWarp {

    pub(crate) fn new(destination: DriveCoord, frame: u32) -> Self {
        Self {
            state: 0,
            pending_state: 0,
            timer: crate::sim::timer::CdTimer::started(frame as i32, 0),
            destination,
            latched: true,
            legacy_warped_out: false,
            warping_in: false,
        }
    }

    pub(crate) fn reinforcement(destination: DriveCoord, frame: u32) -> Self {
        Self {
            latched: false,
            warping_in: true,
            ..Self::new(destination, frame)
        }
    }

    pub(crate) fn pending_state(&self) -> u8 {
        self.pending_state
    }

    pub(crate) fn set_pending_state(&mut self, state: u8) {
        self.pending_state = state;
    }

    pub(crate) fn state(&self) -> u8 {
        self.state
    }

    pub(crate) fn set_state(&mut self, state: u8) {
        self.state = state;
    }

    pub(crate) fn timer(&self) -> crate::sim::timer::CdTimer {
        self.timer
    }

    pub(crate) fn start_timer(&mut self, frame: u32, duration: i32) {
        self.timer.start(frame as i32, duration);
    }

    pub(crate) fn destination(&self) -> DriveCoord {
        self.destination
    }

    pub(crate) fn set_destination(&mut self, destination: DriveCoord) {
        self.destination = destination;
    }

    pub(crate) fn latched(&self) -> bool {
        self.latched
    }

    pub(crate) fn take_legacy_warp_out(&mut self) -> bool {
        std::mem::take(&mut self.legacy_warped_out)
    }

    pub(crate) fn is_departing(&self) -> bool {
        self.latched && matches!(self.state, 1 | 2)
    }

    pub(crate) fn warping_in(&self) -> bool {
        self.warping_in
    }

    pub(crate) fn set_bytes(&mut self, latched: bool, warping_in: bool) {
        self.latched = latched;
        self.warping_in = warping_in;
    }

    pub(crate) fn set_warping_in(&mut self, warping_in: bool) {
        self.warping_in = warping_in;
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TeleportRuntime {
    resolved: Option<DriveCoord>,
    requested: bool,
    warp: Option<TeleportState>,
    #[serde(default)]
    chrono: Option<ChronoWarp>,
}

impl TeleportRuntime {

    pub(crate) fn is_moving(&self) -> bool {
        self.requested
    }

    pub(crate) fn warp(&self) -> Option<&TeleportState> {
        self.warp.as_ref()
    }

    pub(crate) fn resolved_destination(&self) -> Option<DriveCoord> {
        self.resolved
    }

    pub(crate) fn armed_destination(&self) -> Option<DriveCoord> {
        self.warp.as_ref().and_then(|warp| warp.destination)
    }

    pub(crate) fn chrono(&self) -> Option<&ChronoWarp> {
        self.chrono.as_ref()
    }

    pub(crate) fn chrono_mut(&mut self) -> Option<&mut ChronoWarp> {
        self.chrono.as_mut()
    }

    pub(crate) fn arm_chrono(&mut self, warp: ChronoWarp) {

        self.warp = None;
        self.chrono = Some(warp);
    }

    pub(crate) fn end_chrono(&mut self) {
        self.chrono = None;
        self.requested = false;
    }

    pub(crate) fn set_resolved_destination(&mut self, coord: DriveCoord) {
        self.resolved = Some(coord);
    }

    pub(crate) fn forget_resolved_destination(&mut self) {
        self.resolved = None;
    }

    pub(super) fn stop(&mut self) {
        self.requested = false;
        if let Some(warp) = self.warp.as_mut() {
            warp.destination = None;
            if warp.phase == TeleportPhase::Relocate {
                self.warp = None;
            }
        }
    }
}

impl crate::sim::game_entity::GameEntity {

    pub(crate) fn chrono_warp(&self) -> Option<&ChronoWarp> {
        self.locomotor.as_ref()?.warp_teleport()?.chrono()
    }

    pub(crate) fn chrono_warp_mut(&mut self) -> Option<&mut ChronoWarp> {
        self.locomotor.as_mut()?.warp_teleport_mut()?.chrono_mut()
    }

    pub(crate) fn active_chrono_warp(&self) -> Option<&ChronoWarp> {
        self.locomotor.as_ref()?.teleport_runtime()?.chrono()
    }

    pub(crate) fn chrono_warp_latch(&self) -> bool {
        self.chrono_warp().is_some_and(ChronoWarp::latched)
    }

    pub fn teleport_state(&self) -> Option<&TeleportState> {
        self.locomotor.as_ref()?.teleport_effect_state()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_teleport_state_for_test(&mut self, state: Option<TeleportState>) {
        use super::locomotor::LocomotorState;
        if self
            .locomotor
            .as_ref()
            .is_none_or(|l| !l.has_teleport_instance())
        {
            if state.is_none() {
                return;
            }
            let teleport = LocomotorState::for_test_kind(LocomotorKind::Teleport);
            if let Some(active) = self.locomotor.take() {

                self.locomotor = Some(super::locomotion::piggyback::suspend_effect_for_test(
                    active, teleport,
                ));
            } else {
                self.locomotor = Some(teleport);
            }
        }
        let runtime = self
            .locomotor
            .as_mut()
            .unwrap()
            .teleport_instance_for_test_mut()
            .unwrap();
        runtime.resolved = state.as_ref().and_then(|state| state.destination);
        runtime.requested = state
            .as_ref()
            .is_some_and(|state| state.phase == TeleportPhase::Relocate);
        runtime.warp = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn teleport_state_for_test_mut(&mut self) -> Option<&mut TeleportState> {
        self.locomotor
            .as_mut()?
            .teleport_instance_for_test_mut()?
            .warp
            .as_mut()
    }
}

pub fn compute_chrono_delay(rules: &GeneralRules, distance_leptons: i32) -> u32 {
    if !rules.chrono_trigger {
        return rules.chrono_minimum_delay.max(0) as u32;
    }
    let mut delay = if rules.chrono_distance_factor > 0 {
        distance_leptons / rules.chrono_distance_factor
    } else {
        0
    };
    if delay < rules.chrono_minimum_delay {
        delay = rules.chrono_minimum_delay;
    }
    if distance_leptons < rules.chrono_range_minimum {
        delay = rules.chrono_minimum_delay;
    }
    delay.max(0) as u32
}

impl crate::sim::world::Simulation {
    #[cfg(test)]
    pub(crate) fn teleport_move_to(
        &mut self,
        id: u64,
        requested: DriveCoord,
        rules: &crate::rules::ruleset::RuleSet,
        is_harvester: bool,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<bool, String> {
        teleport_move_to(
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
            requested,
            rules,
            is_harvester,
            registry,
        )
    }
}

pub(crate) fn teleport_move_to(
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
    requested: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
    is_harvester: bool,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Result<bool, String> {
    use crate::map::entities::EntityCategory;
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::movement::infantry_entry::InfantryEntryArgs;
    use crate::sim::movement::locomotor::MovementLayer;

    let target = ((requested.x / 256) as u16, (requested.y / 256) as u16);
    let actor = substrate
        .entities
        .get(id)
        .ok_or("Teleport MoveTo lost owner")?;
    if actor
        .locomotor
        .as_ref()
        .and_then(|l| l.teleport_runtime())
        .is_none()
    {
        return Ok(false);
    }

    let ares_refuses = rules.ares_form()
        && (actor.deactivated.is_offline()
            || !actor
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| locomotor.is_powered()));
    if ares_refuses
        || actor.is_under_emp()
        || actor.parasite.is_paralyzed(session.binary_frame())
        || actor.is_warped_out()
        || actor.is_warping_in()
    {

        let entity = substrate.entities.get_mut(id).unwrap();
        let note = entity.note_names();
        entity.navigation.store_nav_com(None, note);
        return Ok(false);
    }
    let infantry = actor.category() == EntityCategory::Infantry;
    let latched = actor.chrono_warp_latch();
    let physical = super::ground_pose::position_world_coord(&actor.position);
    let marked = actor
        .locomotor
        .as_ref()
        .unwrap()
        .teleport_runtime()
        .unwrap()
        .resolved_destination();
    let previous = marked.unwrap_or(physical);

    if latched && !infantry {
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            previous,
            false,
            rules.ares_form(),
        );
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            marked.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 }),
            true,
            rules.ares_form(),
        );
        if let Some(marked) = marked {
            crate::sim::world::Simulation::object_raw_receiver_at(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                marked,
                true,
                rules.ares_form(),
            );
            if let Some(runtime) = substrate
                .entities
                .get_mut(id)
                .and_then(|actor| actor.locomotor.as_mut())
                .and_then(|locomotor| locomotor.teleport_runtime_mut())
            {
                runtime.requested = true;
            }
            return Ok(true);
        }
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            physical,
            true,
            rules.ares_form(),
        );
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
        return Ok(false);
    }
    if infantry
        && !infantry_destination_inputs_available(
            &substrate.entities,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            session,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            id,
            actor
                .navigation
                .nav_com()
                .unwrap_or_else(|| crate::sim::components::NavTargetRef::cell(target.0, target.1)),
            rules,
            registry,
        )
    {
        return Err("Teleport Infantry resolution requires available class inputs".into());
    }

    if resolved_terrain.as_ref().is_none() {
        return Err("Teleport resolution requires map cells".into());
    }
    let resolution = (|| -> Result<Option<DriveCoord>, String> {
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            previous,
            false,
            rules.ares_form(),
        );
        let terrain = resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup_world(requested.x, requested.y);

        let deck = cells.flags(cell) & 0x100 != 0
            && physical.z
                > super::ground_pose::query_ground_height(&cells, requested)?
                    .wrapping_add(3 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS);

        if !infantry {
            return teleport_unit_marked(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                &*interner,
                terrain_objects,
                session,
                debug_tools,
                fog,
                alliances,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                overlays,
                ares_firestorm,
                id,
                requested,
                deck,
                marked,
                rules,
            );
        }

        if mission_ready_to_commence(
            &substrate.occupancy,
            &substrate.entities,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            rules,
        ) {
            substrate
                .mission_commence_exact(id, session.binary_frame())
                .map_err(|error| format!("Teleport resolver Commence: {error}"))?;
        }

        let priority = substrate.entities.get(id).is_some_and(|actor| {
            if !matches!(
                actor.mission.effective().known(),
                Some(
                    crate::sim::mission::MissionType::Enter
                        | crate::sim::mission::MissionType::Eaten
                        | crate::sim::mission::MissionType::Capture
                        | crate::sim::mission::MissionType::Patrol
                )
            ) {
                return false;
            }
            let Some(reference) = actor.navigation.nav_com() else {
                return false;
            };
            let target_id = match reference {
                crate::sim::components::NavTargetRef::Object { id } => id,
                crate::sim::components::NavTargetRef::Cell { .. } => return false,
            };
            let Some(target) = substrate.entities.get(target_id) else {
                return false;
            };
            let cell = ((requested.x / 256) as u16, (requested.y / 256) as u16);
            match target.category() {
                EntityCategory::Unit | EntityCategory::Aircraft => {
                    (target.position.rx(), target.position.ry()) == cell
                }
                EntityCategory::Structure => {
                    substrate.occupancy.first_building_on_layer(
                        cell.0,
                        cell.1,
                        MovementLayer::Ground,
                    ) == Some(target_id)
                }
                EntityCategory::Infantry => false,
            }
        });
        let resolved = teleport_place_infantry(
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &*interner,
            &mut *rng,
            resolved_terrain.as_ref(),
            cell,
            requested,
            priority,
            deck,
            rules,
        )?;
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .teleport_runtime_mut()
            .unwrap()
            .resolved = resolved;
        let point = resolved.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        let cell = NativeCellQuery::canonical(resolved_terrain.as_ref().unwrap())
            .lookup_world(point.x, point.y);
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
                direction: -1,
                height: -1,
                previous_cell: None,
            },
            rules,
        )?;
        let resolved = if answer.is_nonzero() { None } else { resolved };
        if resolved.is_some() {
            return Ok(resolved);
        }
        teleport_infantry_object_fallback(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            &mut *rng,
            zone_grid,
            path_grid_slot.as_deref(),
            resolved_terrain.as_ref(),
            overlays,
            session.binary_frame(),
            id,
            priority,
            deck,
            rules,
        )
    })();
    let resolved = resolution.unwrap_or_else(|error| {

        log::debug!("Teleport resolution {id} refused: {error}");
        None
    });
    substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .teleport_runtime_mut()
        .unwrap()
        .resolved = resolved;
    let Some(resolved) = resolved else {

        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            physical,
            true,
            rules.ares_form(),
        );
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
        return Ok(false);
    };

    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        resolved,
        true,
        rules.ares_form(),
    );
    Ok(arm_teleport(
        substrate.entities.get_mut(id).unwrap(),
        resolved,
        resolved_terrain.as_ref(),
        &rules.general,
        is_harvester,
    ))
}

fn teleport_place_infantry(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: crate::map::cell_index::NativeCellIdentity,
    input: DriveCoord,
    priority: bool,
    deck: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::sim::movement::locomotor::MovementLayer;

    let terrain = resolved_terrain.ok_or("Teleport placement requires map cells")?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let Some(slot) = super::bump_crush::place_infantry_in_native_cell(
        raw_occupation,
        crate::sim::occupancy::RawCellKey::from_native(terrain, cell),
        if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
        input,
        priority,
        super::bump_crush::GroundGate::Live {
            occupancy,
            entities,
            rules,
            interner,
        },
        &mut *rng,
    ) else {
        return Ok(None);
    };
    let floor = super::ground_pose::query_ground_height(&cells, input)?;
    Ok(Some(super::walk_head::selected_head(
        input, slot, floor, deck,
    )))
}

fn teleport_infantry_object_fallback(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    priority: bool,
    deck: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::components::NavTargetRef;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};

    let actor = entities
        .get(id)
        .ok_or("Teleport resolution lost its owner")?;
    let Some(target @ NavTargetRef::Object { .. }) = actor.navigation.nav_com() else {
        return Ok(None);
    };
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Teleport resolution requires its type")?;
    let (speed_type, movement_zone) = (object.speed_type, object.movement_zone);
    let seed = navigation_target_coordinate(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        resolved_terrain,
        target,
        None,
        rules,
    )?;
    let seed = ((seed.x / 256) as i16, (seed.y / 256) as i16);
    let source = foot_navigation_coordinate(entities, resolved_terrain, id)?;
    let on_bridge = foot_should_be_on_bridge(entities, resolved_terrain, id)?;
    let terrain = resolved_terrain.ok_or("Teleport resolution requires map cells")?;
    let bridge_aware_zone = {
        let cells = NativeCellQuery::canonical(terrain);
        cells.flags(cells.lookup(seed)) & 0x100 != 0
    };
    let required_zone_id = zone_grid
        .ok_or("Teleport resolution requires zone topology")?
        .get_zone_id_native(
            terrain,
            (((source.x / 256) as u16), ((source.y / 256) as u16)),
            movement_zone,
            on_bridge,
        );
    let Some(found) = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        (i32::from(seed.0), i32::from(seed.1)),
        NearbyArgs {
            check_height: true,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type,
                    required_zone_id,
                    movement_zone,
                    bridge_aware_zone,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|cell| *cell != (0, 0)) else {
        return Ok(None);
    };
    let terrain = resolved_terrain.ok_or("Teleport resolution requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup((found.0 as i16, found.1 as i16));
    let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(cell, &cells);
    teleport_place_infantry(
        occupancy,
        raw_occupation,
        entities,
        interner,
        rng,
        resolved_terrain,
        cell,
        DriveCoord { x, y, z: 0 },
        priority,
        deck,
        rules,
    )
}

fn teleport_unit_marked(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    requested: DriveCoord,
    deck: bool,
    marked: Option<DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};

    let mut cell = ((requested.x / 256) as i16, (requested.y / 256) as i16);
    if cell != (0, 0) {
        let code = mover_can_enter(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            interner,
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
                direction: -1,
                height: -1,
                previous_cell: None,
            },
            EntryQueryMode::CheckLocomotor,
            rules,
        )?;
        if code != 0 {
            let object = substrate
                .entities
                .get(id)
                .and_then(|actor| interner.object_type(actor.type_ref(), rules))
                .ok_or("Teleport Unit resolution requires its type")?;
            let (speed_type, movement_zone) = (object.speed_type, object.movement_zone);
            let zone = zone_grid
                .zip(resolved_terrain.as_ref())
                .and_then(|(zones, terrain)| {
                    zones.get_zone_id_native(
                        terrain,
                        (cell.0 as u16, cell.1 as u16),
                        movement_zone,
                        deck,
                    )
                });
            cell = nearby_passable_cell(
                playfield_bounds,
                playfield_size_height,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                terrain_objects,
                zone_grid,
                path_grid_slot.as_deref(),
                resolved_terrain.as_ref(),
                overlays,
                session.binary_frame(),
                (i32::from(cell.0), i32::from(cell.1)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type,
                        required_zone_id: zone,
                        movement_zone,
                        bridge_aware_zone: deck,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
            .map_or((0, 0), |(x, y)| (x as i16, y as i16));
        }
    }

    if cell == (0, 0) {
        return Ok(marked);
    }
    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        marked.unwrap_or(super::foot_coordinate::NULL_COORD),
        false,
        rules.ares_form(),
    );
    let cells = NativeCellQuery::canonical(
        resolved_terrain
            .as_ref()
            .ok_or("Teleport resolution requires map cells")?,
    );

    let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(cells.lookup(cell), &cells);
    let own_cell = ((x / 256) as i16, (y / 256) as i16);
    let mut resolved = DriveCoord::from(crate::sim::cell_kernel::cell_center(own_cell.into(), 0));
    resolved.z = super::ground_pose::query_ground_height(&cells, resolved)?;
    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        resolved,
        true,
        rules.ares_form(),
    );
    Ok(Some(resolved))
}

pub(crate) fn teleport_stop_moving(entity: &mut crate::sim::game_entity::GameEntity) {
    if let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|l| l.teleport_runtime_mut())
    {
        runtime.stop();
    }
}

pub(crate) fn teleport_process_active(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Teleport)
}

impl crate::sim::world::Simulation {

    pub(crate) fn release_teleport_occupation_before_foot_limbo(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        ares: bool,
    ) {
        let Some(coord) = substrate.entities.get(id).and_then(|entity| {
            (!entity.lifecycle.in_limbo() && teleport_process_active(entity))
                .then(|| super::ground_pose::position_world_coord(&entity.position))
        }) else {
            return;
        };
        Self::object_raw_receiver_at(
            substrate,
            path_grid,
            resolved_terrain,
            id,
            coord,
            false,
            ares,
        );
    }
}

pub(crate) fn warp_destination_reached(
    entity: &crate::sim::game_entity::GameEntity,
    _terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    entity
        .locomotor
        .as_ref()
        .and_then(|l| l.teleport_runtime())
        .and_then(|runtime| runtime.warp())
        .filter(|state| state.phase == TeleportPhase::Relocate)
        .and_then(|state| state.destination)
        .is_some_and(|destination| {
            super::ground_pose::position_world_coord(&entity.position) == destination
        })
}

fn arm_teleport(
    entity: &mut crate::sim::game_entity::GameEntity,
    destination: DriveCoord,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &GeneralRules,
    is_harvester: bool,
) -> bool {
    let owner = super::ground_pose::object_get_coords(entity, terrain);
    let distance_leptons = crate::util::native_x87::sqrt_approx_length([
        owner.x.wrapping_sub(destination.x),
        owner.z.wrapping_sub(destination.z),
        owner.y.wrapping_sub(destination.y),
    ]);
    let chrono_ticks = if is_harvester {
        0
    } else {
        compute_chrono_delay(rules, distance_leptons)
    };

    let teleport_state = TeleportState {
        phase: TeleportPhase::Relocate,
        destination: Some(destination),

        delay_timer: crate::sim::timer::CdTimer::from_raw(
            crate::sim::timer::PAUSED_START_FRAME,
            chrono_ticks as i32,
        ),
    };
    let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|l| l.teleport_runtime_mut())
    else {
        return false;
    };
    runtime.resolved = Some(destination);
    runtime.requested = true;
    runtime.warp = Some(teleport_state);

    true
}

impl crate::sim::world::Simulation {

    pub(crate) fn teleport_timer_check(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        ctx: &mut crate::sim::world::ObjectAiCtx<'_>,
    ) -> bool {
        let frame = self.session.binary_frame() as i32;
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let (timer, chrono) = if let Some(warp) = entity.chrono_warp() {
            (warp.timer(), true)
        } else {
            let Some(warp) = entity
                .locomotor
                .as_ref()
                .and_then(|locomotor| locomotor.teleport_runtime())
                .and_then(|runtime| runtime.warp.as_ref())
                .filter(|warp| warp.phase == TeleportPhase::ChronoDelay)
            else {
                return false;
            };
            (warp.delay_timer, false)
        };
        if !timer.expired(frame) {
            return false;
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            if chrono {
                if let Some(warp) = entity
                    .locomotor
                    .as_mut()
                    .and_then(|locomotor| locomotor.warp_teleport_mut())
                    .and_then(|runtime| runtime.chrono_mut())
                {
                    warp.set_warping_in(false);
                }
            } else if let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.teleport_runtime_mut())
            {

                runtime.warp = None;
            }
        }
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.attack_target.target().is_none())
        {
            self.shorten_passive_scan_timer(id);
            if !crate::sim::world::passive_target_acquire(self, id, rules, ctx) {
                crate::sim::world::enter_idle_mode(
                    self,
                    id,
                    rules,
                    Some(rules.overlay_registry()),
                    &mut ctx.effects,
                );
            }
        }
        if chrono
            && let Some(warp) = self
                .substrate
                .entities
                .get_mut(id)
                .and_then(|entity| entity.locomotor.as_mut())
                .and_then(|locomotor| locomotor.warp_teleport_mut())
                .and_then(|runtime| runtime.chrono_mut())
            && warp.state() > 0
        {
            warp.set_state(warp.state() + 1);
        }
        true
    }

    pub(crate) fn process_teleport(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        ctx: &mut crate::sim::world::ObjectAiCtx<'_>,
    ) -> Option<SpecialMovementOutcome> {
        let phase = self
            .substrate
            .entities
            .get(id)?
            .locomotor
            .as_ref()?
            .teleport_runtime()?
            .warp
            .as_ref()?
            .phase;
        if phase == TeleportPhase::ChronoDelay {
            return Some(if self.teleport_timer_check(id, rules, ctx) {
                SpecialMovementOutcome::Complete
            } else {
                SpecialMovementOutcome::Continue
            });
        }
        let frame = self.session.binary_frame() as i32;
        let terrain = self.resolved_terrain.as_ref();
        let reached = self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| warp_destination_reached(entity, terrain));
        let entity = self.substrate.entities.get_mut(id)?;

        let mut teleport = entity
            .locomotor
            .as_mut()?
            .teleport_runtime_mut()?
            .warp
            .take()?;
        let mut finished = false;
        let outcome;

        let phase_before = teleport.phase;

        match teleport.phase {

            TeleportPhase::Relocate if reached => {
                finished = true;
                outcome = SpecialMovementOutcome::Abort;
            }
            TeleportPhase::Relocate => {
                teleport
                    .delay_timer
                    .start(frame, teleport.delay_timer.duration());

                let destination = teleport
                    .destination
                    .expect("armed Teleport has destination XYZ");
                entity.position.put_world_xy([destination.x, destination.y]);

                if let Some(terrain) = terrain {
                    let cell = terrain.native_cell_identity((
                        (destination.x / 256) as i16,
                        (destination.y / 256) as i16,
                    ));
                    entity
                        .on_bridge
                        .store(terrain.native_cell_flags(cell) & 0x100 != 0);
                    entity.position.store_cell_level_on_deck(
                        terrain.native_cell_ground_fields(cell).0,
                        entity.on_bridge(),
                        terrain.corrected_high_bridge_deck_at(cell),
                    );
                }
                let on_bridge = entity.on_bridge();
                entity.position.set_height(on_bridge, 0, terrain, None);

                if let Some(locomotor) = entity.locomotor.as_mut() {
                    locomotor.store_ground_layer(on_bridge);
                }

                if teleport.delay_timer.duration() == 0 {
                    finished = true;
                    outcome = SpecialMovementOutcome::Complete;
                } else {
                    teleport.phase = TeleportPhase::ChronoDelay;
                    outcome = SpecialMovementOutcome::Continue;
                }
            }
            TeleportPhase::ChronoDelay => unreachable!("delay handled by the shared TimerCheck"),
        }

        let runtime = entity.locomotor.as_mut()?.teleport_runtime_mut()?;
        if phase_before == TeleportPhase::Relocate && reached {

            runtime.requested = false;
        }
        runtime.warp = (!finished).then_some(teleport);
        Some(outcome)
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "teleport_cell_destination_tests.rs"]
mod cell_destination_tests;

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;

    fn teleport_owner(id: u64, name: &str, rx: u16, ry: u16) -> GameEntity {
        let mut entity = GameEntity::test_default(id, name, "Americans", rx, ry);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
        entity
    }

    fn default_rules() -> GeneralRules {
        GeneralRules::default()
    }

    #[test]
    fn stop_moving_drops_an_armed_warp_but_not_a_warp_in() {
        let mut sim = crate::sim::world::Simulation::new();
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CLEG", 5, 5));
        let rules = default_rules();
        let owner = sim.substrate.entities.get_mut(1).unwrap();
        assert!(arm_teleport(
            owner,
            DriveCoord::cell(20, 20, 0),
            None,
            &rules,
            false
        ));
        teleport_stop_moving(owner);
        assert!(owner.teleport_state().is_none());

        assert!(arm_teleport(
            owner,
            DriveCoord::cell(20, 20, 0),
            None,
            &rules,
            false
        ));
        sim.process_teleport(
            1,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::ObjectAiCtx::default(),
        );
        let owner = sim.substrate.entities.get_mut(1).unwrap();
        assert!(owner.is_warping_in());
        teleport_stop_moving(owner);
        assert!(owner.is_warping_in());
    }

    #[test]
    fn test_harvester_relocate_cleans_up_in_one_tick() {
        let mut sim = crate::sim::world::Simulation::new();
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CMIN", 5, 5));
        let rules = default_rules();

        assert!(arm_teleport(
            sim.substrate.entities.get_mut(1).unwrap(),
            DriveCoord::cell(20, 20, 0),
            None,
            &rules,
            true
        ));

        sim.process_teleport(
            1,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::ObjectAiCtx::default(),
        );

        let entity = sim.substrate.entities.get(1).expect("should exist");
        assert_eq!(entity.position.rx(), 20);
        assert_eq!(entity.position.ry(), 20);
        assert!(
            entity.teleport_state().is_none(),
            "harvester teleport should clean up in one frame"
        );
    }

    #[test]
    fn an_arrival_over_a_dip_stores_the_decks_level() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};

        let mut sim = crate::sim::world::Simulation::new();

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
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CMIN", 20, 20));
        assert!(arm_teleport(
            sim.substrate.entities.get_mut(1).unwrap(),
            DriveCoord::cell(10, 9, 0),
            None,
            &default_rules(),
            true
        ));

        sim.process_teleport(
            1,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::ObjectAiCtx::default(),
        );

        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (10, 9));
        assert!(entity.on_bridge());
        assert_eq!(entity.position.z(), 9);
    }

    #[test]
    fn test_non_harvester_uses_full_chrono_delay() {
        let mut sim = crate::sim::world::Simulation::new();
        let e = teleport_owner(1, "CLEG", 5, 5);
        sim.substrate.entities.insert(e);
        let rules = default_rules();

        assert!(arm_teleport(
            sim.substrate.entities.get_mut(1).unwrap(),
            DriveCoord::cell(20, 20, 0),
            None,
            &rules,
            false
        ));
        let initial_ticks = sim
            .substrate
            .entities
            .get(1)
            .and_then(|e| e.teleport_state())
            .map(|t| t.chrono_delay_ticks())
            .expect("teleport_state");
        assert!(
            initial_ticks > 0,
            "non-harvester must keep the distance-based chrono lock"
        );

        sim.process_teleport(
            1,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::ObjectAiCtx::default(),
        );
        let ts = sim
            .substrate
            .entities
            .get(1)
            .and_then(|e| e.teleport_state())
            .expect("still warping after Relocate");
        assert_eq!(ts.phase(), TeleportPhase::ChronoDelay);
        assert_eq!(ts.chrono_delay_ticks(), initial_ticks);
    }
}
