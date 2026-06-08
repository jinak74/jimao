use super::ground_pose;
use super::infantry_entry::InfantryEntryArgs;
use super::movement_tick::FootPathRequest;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::mission_data::MissionType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::{cell_center, native_xy_distance, native_xyz_distance};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::movement::path_batch::answered_recursion;
use crate::sim::movement::path_batch::empty_entry_facts;
use crate::sim::movement::path_batch::entry_facts;
use crate::sim::movement::path_batch::take_batched_search;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::walk_path::infantry_stop_driver;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_hierarchy::ThreatPrecheckMemo;
use crate::sim::pathfinding::zone_map::{ZoneGrid, ZoneQueryCell};
use crate::sim::pathfinding::{CODE2_CHAIN_MAX_HOPS, TrainSearchPose};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::leave_team;
use crate::sim::team_script_vm::member_team_is_moving_outside_playfield;
use crate::sim::team_script_vm::team_stray;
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
use crate::sim::world::foot_can_enter;
use crate::sim::world::foot_entry_receiver;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_return_cell;
use crate::sim::world::map_size_diamond;
use crate::sim::world::owner_is_human;
use crate::sim::world::path_grid_snapshot;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::direction_tables::dir_from_facing16;
#[cfg(test)]
use crate::util::fixed_math::SIM_ZERO;

struct FootSearchEntry<'a> {
    occupancy: &'a OccupancyGrid,
    entities: &'a EntityStore,
    terrain_objects: &'a TerrainObjectStore,
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: Result<crate::sim::world::FootEntryReceiver<'a>, String>,

    chains: Option<&'a crate::sim::world::EntryFacts>,
    threat_coefficient: crate::util::native_x87::NativeF64Bits,
    markers: super::path_markers::DeferredBridgeMarkerSearch<'a>,

    unlisted: Option<u64>,

    own_cell: Option<(i16, i16)>,

    own_index: Option<usize>,

    read_own_cell: std::cell::Cell<bool>,

    previous: LastRealCell,
    train_pose: Option<TrainSearchPose>,

    passive_unit: bool,

    keep_searching: Option<&'a dyn Fn(u32) -> bool>,
}

#[derive(Default)]
struct LastRealCell(std::cell::Cell<Option<((u16, u16), NativeCellIdentity)>>);

impl LastRealCell {

    fn lookup(
        &self,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        coord: (u16, u16),
    ) -> NativeCellIdentity {
        if let Some((kept, cell)) = self.0.get()
            && kept == coord
        {
            return cell;
        }
        let cell = terrain.native_cell_identity((coord.0 as i16, coord.1 as i16));
        if let NativeCellIdentity::Real(_) = cell {
            self.0.set(Some((coord, cell)));
        }
        cell
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MoverLift {

    Marked,

    Emulated,
}

impl crate::sim::pathfinding::SearchFootEntry for FootSearchEntry<'_> {
    fn train_pose(&self) -> Option<TrainSearchPose> {
        self.train_pose
    }

    fn classify(&self, query: crate::sim::pathfinding::SearchEntryQuery) -> Result<u8, String> {
        let terrain = self.terrain.ok_or("Foot search requires map cells")?;
        let receiver = self.receiver.as_ref().map_err(Clone::clone)?;
        let previous = query.from.map(|coord| self.previous.lookup(terrain, coord));
        let candidate = match query.candidate {
            crate::sim::pathfinding::SearchEntryCandidate::CopiedCoord(coord) => {
                terrain.native_cell_identity((coord.0 as i16, coord.1 as i16))
            }
            crate::sim::pathfinding::SearchEntryCandidate::RetainedNativeCell(cell) => cell,
        };
        if let Some(own) = self.own_cell
            && let NativeCellIdentity::Real(index) = candidate
        {
            let at_own = self.own_index.map_or_else(
                || terrain.native_cell_coord(candidate) == own,
                |own_index| index == own_index,
            );
            debug_assert_eq!(at_own, terrain.native_cell_coord(candidate) == own);
            if at_own {
                self.read_own_cell.set(true);
            }
        }
        receiver.can_enter(
            candidate,
            InfantryEntryArgs {
                direction: query.direction,
                height: query.path_height,
                previous_cell: previous,
            },
        )
    }
    fn hierarchy_house_threat(&self, padded_index: i32) -> Result<i32, String> {
        self.receiver
            .as_ref()
            .map_err(Clone::clone)?
            .hierarchy_house_threat(padded_index)
    }
    fn code2_chain_jams(&self, cell: (u16, u16), layer: MovementLayer) -> Result<bool, String> {
        let walk = || {
            astar_code2_chain(
                self.occupancy,
                self.entities,
                self.terrain_objects,
                self.terrain,
                self.binary_frame,
                cell,
                layer,
                self.unlisted,
            )
        };

        let index = self
            .terrain
            .and_then(|terrain| terrain.regular_cell_index((cell.0 as i16, cell.1 as i16)));
        match self.chains.zip(index) {
            Some((chains, index)) => chains.code2_chain(index, layer, self.unlisted, walk),
            None => walk().map(|chain| chain.jams),
        }
    }
    fn prepare_search_markers(
        &self,
    ) -> Result<Option<(u8, &crate::sim::pathfinding::SearchMarkerOverlay)>, String> {
        Ok(Some(self.markers.prepare()))
    }
    fn prepared_search_markers(&self) -> Option<&crate::sim::pathfinding::SearchMarkerOverlay> {
        self.markers.prepared()
    }
    fn is_passive_unit(&self) -> bool {
        self.passive_unit
    }
    fn keeps_searching(&self, expanded: u32) -> bool {
        self.keep_searching
            .is_none_or(|keep_searching| keep_searching(expanded))
    }
    fn finishing_threat_coefficient(
        &self,
    ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
        Ok(self.threat_coefficient)
    }
    fn finishing_house_threat(&self, coord: (i16, i16)) -> Result<i32, String> {
        let terrain = self.terrain.ok_or("Foot finishing requires map cells")?;

        if self.threat_coefficient.bits() & 0x7fff_ffff_ffff_ffff == 0 {
            let _ = terrain.native_cell_identity(coord);
            Ok(0)
        } else {
            self.receiver
                .as_ref()
                .map_err(Clone::clone)?
                .house_threat(coord)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Code2Chain {

    pub(crate) jams: bool,

    pub(crate) named: u64,

    pub(crate) shared: bool,
}

impl Code2Chain {

    pub(crate) fn name_bit(id: u64) -> u64 {
        1 << (id % 62)
    }
}

pub(crate) fn astar_code2_chain(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    cell: (u16, u16),
    layer: MovementLayer,
    unlisted: Option<u64>,
) -> Result<Code2Chain, String> {
    let terrain = resolved_terrain.ok_or("the code-2 chain requires map cells")?;
    let frame = binary_frame;
    let mut chain = Code2Chain {
        jams: true,
        named: 0,
        shared: true,
    };
    let clears = |chain: Code2Chain| -> Result<Code2Chain, String> {
        Ok(Code2Chain {
            jams: false,
            ..chain
        })
    };
    let mut list = Some((cell, layer));
    for _ in 0..CODE2_CHAIN_MAX_HOPS {
        let Some(object) = list.and_then(|(cell, layer)| {
            cell_objects(occupancy, terrain_objects, cell, layer).find(|object| {
                let mover = matches!(*object, CellObjectMember::Entity(id) if Some(id) == unlisted);
                chain.shared &= !mover;
                !mover
            })
        }) else {
            return clears(chain);
        };

        let CellObjectMember::Entity(id) = object else {
            return Ok(chain);
        };
        chain.named |= Code2Chain::name_bit(id);
        let foot = entities
            .get(id)
            .ok_or("a cell list names a retired object")?;
        if !foot.category().is_foot() {
            return Ok(chain);
        }
        let direction = if !foot.foot_speed.speed_fraction_is_positive() {
            let Some(&word) = foot.navigation.path_replay().remaining_directions().first() else {
                return clears(chain);
            };
            word & 7
        } else {
            dir_from_facing16(foot.body_facing_current(frame))
        };
        let (dx, dy) = DIRECTION_DELTAS[usize::from(direction)];
        let own = (foot.position.rx() as i16, foot.position.ry() as i16);
        let next = terrain
            .native_cell_identity((own.0.wrapping_add(dx as i16), own.1.wrapping_add(dy as i16)));
        let level = |cell| i32::from(terrain.native_cell_ground_fields(cell).0 as i8);
        let bridge = terrain.native_cell_flags(next) & 0x100 != 0
            && (foot.on_bridge() || {
                let own_cell = terrain.native_cell_identity(own);
                chain.shared &= matches!(own_cell, NativeCellIdentity::Real(_));
                level(own_cell) - level(next) > 2
            });
        list = match next {
            NativeCellIdentity::Real(_) => {
                let (x, y) = terrain.native_cell_coord(next);
                let layer = if bridge {
                    MovementLayer::Bridge
                } else {
                    MovementLayer::Ground
                };
                Some(((x as u16, y as u16), layer))
            }
            NativeCellIdentity::Dummy => {
                chain.shared = false;
                None
            }
        };
    }
    Ok(chain)
}

struct FootZoneQuery {
    source: DriveCoord,
    current: DriveCoord,
    destination: (i16, i16),
    movement_zone: MovementZone,
    on_bridge: bool,
    in_tube: bool,
    allow_destination_fringe: bool,
}

fn query_foot_zone(
    cells: &NativeCellQuery<'_>,
    zones: &ZoneGrid,
    bounds: PlayfieldBounds,
    size: (i32, i32),
    query: &FootZoneQuery,
) -> Result<bool, String> {

    let destination_bridge = cells.flags(cells.lookup(query.destination)) & 0x100 != 0;
    let source_bridge = ground_pose::navigation_should_be_on_bridge(
        cells,
        query.source,
        query.current,
        query.on_bridge,
        query.in_tube,
    )?;
    zones
        .can_reach_native(
            cells,
            ZoneQueryCell::Copied(((query.source.x / 256) as i16, (query.source.y / 256) as i16)),
            ZoneQueryCell::Copied(query.destination),
            query.movement_zone,
            source_bridge,
            destination_bridge,
            query.allow_destination_fringe,
            bounds,
            size,
        )
        .ok_or_else(|| "Foot precheck requires native zone topology".into())
}

pub(crate) fn coord_cell(coord: DriveCoord) -> (i16, i16) {
    (
        crate::util::lepton::lepton_to_cell_packed(coord.x),
        crate::util::lepton::lepton_to_cell_packed(coord.y),
    )
}

pub(super) fn chebyshev(a: (i16, i16), b: (i16, i16)) -> i32 {
    (i32::from(a.0) - i32::from(b.0))
        .abs()
        .max((i32::from(a.1) - i32::from(b.1)).abs())
}

fn find_path_search_zone(zone: MovementZone) -> Option<MovementZone> {
    Some(match zone {
        MovementZone::Normal
        | MovementZone::Crusher
        | MovementZone::Destroyer
        | MovementZone::CrusherAll => MovementZone::Normal,
        MovementZone::AmphibiousDestroyer
        | MovementZone::AmphibiousCrusher
        | MovementZone::Amphibious => MovementZone::Amphibious,
        MovementZone::Subterranean => MovementZone::Subterranean,
        MovementZone::Infantry | MovementZone::InfantryDestroyer => MovementZone::Infantry,
        MovementZone::Fly => MovementZone::Fly,
        MovementZone::Water => MovementZone::Water,
        MovementZone::WaterBeach => MovementZone::WaterBeach,
        MovementZone::Invalid => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CoreRefusal {

    Native,

    JimOnly(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FindPathResult {

    Route,

    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FootPathOutcome {

    Resume,

    Returned,

    Deleted,
}

impl Simulation {

    pub(crate) fn play_foot_path_scold(
        substrate: &ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(actor) = substrate.entities.get(id) else {
            return;
        };
        if actor.navigation.path_runtime().scold_latch_raw() != 0
            && let Some(sound_id) = rules.general.scold_sound.as_deref()
        {
            sound_events.emit(crate::sim::world::SimSoundEvent::VocCentered {
                sound_id: rules.sound_name(sound_id),
            });
        }
    }

    pub(crate) fn run_foot_path_request(
        &mut self,
        request: &mut FootPathRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<FootPathOutcome, String> {

        let resumes_recursion = answered_recursion(self.path_batch.as_ref(), request.entity_id)
            == Some(super::path_batch::WaitingRequest::RetryRecursion);
        let waiting = if request.walk_retry_spent() {
            super::path_batch::WaitingRequest::RetryRecursion
        } else {
            super::path_batch::WaitingRequest::NoQueue
        };
        if Self::defer_path_search(
            &mut self.path_batch,
            &self.resolved_terrain,
            &self.overlay_grid,
            &self.substrate.entities,
            request.entity_id,
            waiting,
        ) {
            self.substrate.walk_owner_clear_doing(request.entity_id)?;
            return Ok(FootPathOutcome::Returned);
        }
        if resumes_recursion {
            request.spend_walk_retry();
        }
        self.run_walk_path_request(request, rules, registry, frame_effects)
            .map(|resumed| {
                if resumed {
                    FootPathOutcome::Resume
                } else {
                    FootPathOutcome::Returned
                }
            })
    }

    pub(crate) fn foot_find_path(
        &mut self,
        request: &FootPathRequest,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<FindPathResult, String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();
        #[cfg(test)]
        if let Some(path) = super::fresh_oracle_seam::supplied_path(
            (request.destination.x / 256, request.destination.y / 256),
            request.urgency,
        ) {
            use super::fresh_oracle_seam::SuppliedPath;
            let queue = self
                .substrate
                .entities
                .get_mut(id)
                .ok_or("retired Find_Path requester")?
                .navigation
                .path_replay_mut();
            match path {
                SuppliedPath::FoundUnchanged => return Ok(FindPathResult::Route),
                SuppliedPath::Found(words) => {
                    queue.set_directions_for_test(words);
                    queue.set_cursor_for_test(0);
                    return Ok(FindPathResult::Route);
                }
                SuppliedPath::Failed => return Ok(FindPathResult::Failed),
                SuppliedPath::CoreNull => super::fresh_oracle_seam::arm_core_null(),
            }
        }

        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Find_Path requester")?;
        if !request.retain_head {
            actor.clear_live_path_head();
        }
        let Some(answer) = find_path_target_answer(
            self.playfield_bounds(),
            self.playfield_size_height(),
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
            self.zone_grid.as_ref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            request.destination,
            rules,
        )?
        else {
            self.substrate.clear_path_head(id);
            return Ok(FindPathResult::Failed);
        };
        let goal = find_path_goal_for_answer(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            request.destination,
            answer,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        let goal = goal?;
        match self.search_foot_path(request, goal, rules, registry, frame_effects)? {
            Ok(()) => Ok(FindPathResult::Route),
            Err(refusal) => {
                if let CoreRefusal::JimOnly(reason) = refusal {

                    log::debug!("Find_Path core: JIM-only refusal {reason} for {id}");
                }

                self.substrate
                    .entities
                    .get_mut(id)
                    .ok_or("retired Find_Path core receiver")?
                    .navigation
                    .path_runtime_mut()
                    .start_movement(frame, rules.general.path_delay_ticks());
                let answer = foot_stop_driver(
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
                let failure = finish_find_path_failure(
                    self.object_placement_scope_depth(),
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.session,
                    &mut self.team_script_vm,
                    &self.houses,
                    &mut self.trigger_runtime,
                    self.resolved_terrain.as_ref(),
                    id,
                    goal,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                failure?;
                Ok(FindPathResult::Failed)
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn foot_stop_driver(&mut self, id: u64, rules: &RuleSet) -> Result<(), String> {
        foot_stop_driver(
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

pub(crate) fn foot_stop_driver(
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
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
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
        .ok_or("retired Foot Stop_Driver receiver")?;
    match actor.category() {
        EntityCategory::Infantry => infantry_stop_driver(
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
        ),
        EntityCategory::Unit | EntityCategory::Aircraft => locomotor_stop_moving(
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
        ),
        EntityCategory::Structure => {
            Err("Foot +0x500 receiver for this class is not represented".into())
        }
    }
}

impl Simulation {

    fn search_foot_path(
        &mut self,
        request: &FootPathRequest,
        goal: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Result<(), CoreRefusal>, String> {
        let id = request.entity_id;
        let frame = self.session.binary_frame();
        if self.path_grid.is_none() {
            return Err("Find_Path core requires PathGrid; no native failure inferred".into());
        }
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
            registry,
        );

        if !request.retain_head {
            self.substrate.clear_path_head(id);
        }
        #[cfg(test)]
        self.export_bridge_engineer_entry_inputs(id, rules, "mark0");
        let searched = match take_batched_search(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.team_script_vm,
            &mut self.path_batch,
            self.resolved_terrain.as_ref(),
            request,
            goal,
            rules,
        ) {
            Some(searched) => searched,
            None => {

                let snapshot = path_grid_snapshot(&self.path_grid);
                let grid = snapshot.as_deref().expect("checked above");
                self.movement_pass_cache.blocker_plane(
                    &mut self.substrate.entities,
                    grid,
                    self.resolved_terrain.as_ref(),
                    &self.terrain_objects,
                    self.overlay_grid.as_ref(),
                    &self.interner,
                    rules,
                );

                empty_entry_facts(
                    &self.substrate.entities,
                    &mut self.path_batch,
                    self.resolved_terrain.as_ref(),
                    false,
                );
                let counts = self.movement_pass_cache.current_blocker_plane();

                #[cfg(test)]
                let core_null = super::fresh_oracle_seam::take_core_null();
                #[cfg(not(test))]
                let core_null = false;
                if core_null {
                    Err(super::movement_path::MovePathFailure::Search(
                crate::sim::pathfinding::zone_search::PathSearchFailure::CellSearchExhausted,
            ))
                } else {
                    foot_core_search(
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
                        self.zone_grid.as_ref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        request,
                        goal,
                        rules,
                        grid,
                        counts,
                        MoverLift::Marked,
                        entry_facts(&self.path_batch),
                        None,
                    )
                    .0
                }
            }
        };

        let searched = if request.retain_head {
            searched
        } else {
            use super::movement_path::MovePathFailure as Failure;
            use crate::sim::pathfinding::zone_search::PathSearchFailure as Search;
            searched.map_err(|failure| match failure {
                Failure::Search(Search::NativeEntryRejected) => {
                    Failure::Search(Search::CellSearchExhausted)
                }
                failure => failure,
            })
        };

        if let Ok(directions) = &searched {
            let actor = self
                .substrate
                .entities
                .get_mut(id)
                .ok_or("retired Find_Path direction receiver")?;
            actor
                .navigation
                .path_replay_mut()
                .install_directions(directions, request.retain_head);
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
        if let Err(super::movement_path::MovePathFailure::Search(
            crate::sim::pathfinding::zone_search::PathSearchFailure::CellEntryUnavailable(cause),
        )) = &searched
        {
            return Err(cause.clone());
        }
        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("retired Find_Path core receiver")?;

        actor.navigation.path_runtime_mut().start_movement(frame, 0);
        use super::movement_path::MovePathFailure;
        use crate::sim::pathfinding::zone_search::PathSearchFailure as Search;

        let last = match &searched {
            Ok(directions) => directions.last().map(|&word| word as u8),
            Err(_) if request.retain_head => actor
                .navigation
                .path_replay()
                .remaining_directions()
                .first()
                .copied(),
            _ => None,
        };
        if let Some(last) = last {
            self.continue_unit_follower_paths(request, goal, last, rules, registry, frame_effects)?;
        }
        match searched {
            Ok(_) => {

                let actor = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .ok_or("Find_Path initiator retired during follower callbacks")?;
                let current = (actor.position.rx() as i16, actor.position.ry() as i16);
                actor.navigation.path_replay_mut().rebase(current);
                Ok(Ok(()))
            }
            Err(MovePathFailure::Search(
                Search::NativeEntryRejected | Search::CellSearchExhausted,
            )) => Ok(Err(CoreRefusal::Native)),
            Err(MovePathFailure::Search(Search::MissingHierarchyCell)) => {
                Ok(Err(CoreRefusal::JimOnly("MissingHierarchyCell")))
            }
            Err(MovePathFailure::Search(Search::CompatibilityZoneRejected)) => {
                Ok(Err(CoreRefusal::JimOnly("CompatibilityZoneRejected")))
            }
            Err(MovePathFailure::UnrepresentedPrefix) => {
                Ok(Err(CoreRefusal::JimOnly("unrepresented train prefix")))
            }
            Err(MovePathFailure::MissingGrid) => {
                Err("Find_Path core requires PathGrid; no native failure inferred".into())
            }
            Err(MovePathFailure::Search(Search::CellEntryUnavailable(cause))) => Err(cause),
            Err(MovePathFailure::Search(Search::Stopped)) => {
                Err("Find_Path's own search stopped; only batched searches stop".into())
            }
        }
    }

    fn continue_unit_follower_paths(
        &mut self,
        request: &FootPathRequest,
        goal: DriveCoord,
        last_direction: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let actor = self
            .substrate
            .entities
            .get(request.entity_id)
            .ok_or("retired Find_Path follower initiator")?;
        if actor.category() != EntityCategory::Unit
            || actor
                .navigation
                .path_replay()
                .remaining_directions()
                .is_empty()
            || actor.is_unit_follower()
        {
            return Ok(());
        }
        let Some(first) = actor.unit_follower() else {
            return Ok(());
        };
        let mut next = Some(first);
        let mut destination = coord_cell(goal);
        let reverse = crate::util::direction::opposite_direction(last_direction & 7)
            .expect("masked path direction");
        let mut visited = std::collections::BTreeSet::from([request.entity_id]);

        let mut probe = next;
        while let Some(id) = probe {
            if !visited.insert(id) {
                log::warn!(
                    "Unit {} heads a cyclic FOLLOWS chain (repeats at {id}); its followers are not routed",
                    request.entity_id
                );
                return Ok(());
            }
            let peer = self
                .substrate
                .entities
                .get(id)
                .filter(|peer| peer.category() == EntityCategory::Unit)
                .ok_or("Find_Path follower reference names a missing Unit")?;
            probe = peer.unit_follower();
        }
        visited.clear();
        visited.insert(request.entity_id);
        while let Some(id) = next {

            if !visited.insert(id) {
                log::warn!("Unit follower chain closed on {id} during its walk; ended there");
                break;
            }
            destination = {
                let cells = NativeCellQuery::canonical(
                    self.resolved_terrain
                        .as_ref()
                        .ok_or("Find_Path followers require map cells")?,
                );
                let cell = cells.lookup(destination);
                cells.coord(cells.neighbor(cell, usize::from(reverse)))
            };
            let nav = self
                .substrate
                .entities
                .get(id)
                .ok_or("Find_Path follower reference names a retired Unit")?
                .navigation
                .nav_com();
            let already_routed = match nav {
                Some(nav) => {
                    coord_cell(super::navcom::nav_target_coordinate(
                        nav,
                        None,
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.terrain_objects,
                        self.resolved_terrain.as_ref(),
                        Some((rules, &self.interner)),
                    )?) == destination
                }
                None => false,
            };
            if !already_routed {
                crate::sim::mission::authority::queue_entity_mission_deferred(
                    self.substrate
                        .entities
                        .get_mut(id)
                        .ok_or("retired Find_Path follower queue receiver")?,
                    MissionId::from_known(MissionType::Move),
                );
                let redirected = redirect_find_path_destination(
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
                    destination,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                redirected?;
                let peer_request = FootPathRequest::track(
                    &self.substrate.entities,
                    id,
                    DriveCoord::from(cell_center(destination.into(), 0)),
                    0,
                    self.playfield_bounds(),
                )
                .ok_or("retired Find_Path follower search receiver")?;

                let _ = self.foot_find_path(&peer_request, rules, registry, frame_effects)?;
            }
            next = self
                .substrate
                .entities
                .get(id)
                .ok_or("Find_Path follower retired during its callbacks")?
                .unit_follower();
        }
        Ok(())
    }
}

pub(super) fn foot_core_search(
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
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    request: &FootPathRequest,
    goal: DriveCoord,
    rules: &RuleSet,
    grid: &crate::sim::pathfinding::PathGrid,
    counts: &crate::sim::pathfinding::BlockerNeighborCounts,
    lift: MoverLift,
    facts: Option<&crate::sim::world::EntryFacts>,
    keep_searching: Option<&dyn Fn(u32) -> bool>,
) -> (
    Result<Vec<i32>, super::movement_path::MovePathFailure>,
    bool,
) {
    let id = request.entity_id;
    let frame = session.binary_frame();

    let mover_peer = super::path_markers::bridge_marker_peer(entities, id, rules, interner);
    let marker_context = super::path_markers::DeferredBridgeMarker {
        mover_id: id,
        mover: mover_peer.as_ref(),
        rules,
        interner,
        grid,
        terrain: resolved_terrain,
        playfield_bounds,
    }
    .reading(entities, raw_occupation);
    let actor = entities.get(id).expect("live path requester");
    let own_cell = (actor.position.rx(), actor.position.ry());
    let unlisted = (lift == MoverLift::Emulated).then_some(id);
    let marker_search = marker_context.defer_search(
        occupancy,
        id,
        own_cell,
        actor.body_facing.current(frame),
        actor.on_bridge(),
        request.urgency,
        unlisted,
    );

    let object = interner.object_type(actor.type_ref(), rules);
    let is_train = object.is_some_and(|object| object.is_train);
    let entry = FootSearchEntry {
        occupancy,
        entities,
        terrain_objects,
        terrain: resolved_terrain,
        binary_frame: session.binary_frame(),
        markers: marker_search,
        receiver: foot_entry_receiver(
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
            rules,
            facts,
        ),
        chains: facts.filter(|_| lift == MoverLift::Emulated),
        threat_coefficient: foot_path_threat_coefficient(entities, teams, id),
        unlisted,
        own_cell: unlisted.map(|_| (own_cell.0 as i16, own_cell.1 as i16)),
        own_index: unlisted
            .and(resolved_terrain)
            .and_then(|terrain| terrain.regular_cell_index((own_cell.0 as i16, own_cell.1 as i16))),
        read_own_cell: std::cell::Cell::new(false),
        previous: LastRealCell::default(),
        train_pose: is_train.then(|| TrainSearchPose {
            facing_octant: dir_from_facing16(actor.body_facing.current(frame)),
            level: ground_pose::position_world_coord(&actor.position).z
                / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        }),
        passive_unit: actor.category() == EntityCategory::Unit
            && object.is_some_and(|object| object.passive),
        keep_searching,
    };
    let searched = request.search(
        goal,
        entities,
        super::PathfindingContext {
            path_grid: Some(grid),
            zone_grid,
            resolved_terrain,
            playfield_bounds,
            blocker_neighbor_counts: Some(counts),
        },
        &entry,
        foot_search_allows_hierarchy(
            playfield_bounds,
            entities,
            session,
            teams,
            resolved_terrain,
            request,
            is_train,
        ),
    );
    (searched, entry.read_own_cell.get())
}

pub(crate) fn foot_search_allows_hierarchy(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    request: &FootPathRequest,
    is_train: bool,
) -> bool {
    !is_train
        && request.snapshot().allow_zone_hierarchy
        && !foot_allows_outside_playfield(
            playfield_bounds,
            entities,
            session,
            teams,
            terrain,
            request.entity_id,
            is_train,
        )
        .expect("live path requester")
}

pub(super) fn foot_path_threat_coefficient(
    entities: &EntityStore,
    teams: &TeamScriptVm,
    id: u64,
) -> crate::util::native_x87::NativeF64Bits {
    entities
        .get(id)
        .expect("live Foot")
        .navigation
        .path_threat_coefficient_for_team(teams.member_avoids_threats(id))
}

fn store_drive_end_permission(entities: &mut EntityStore, id: u64, permitted: bool) {
    if let Some(loco) = entities
        .get_mut(id)
        .filter(|actor| {
            actor
                .locomotor
                .as_ref()
                .is_some_and(|loco| loco.active_kind() == LocomotorKind::Drive)
        })
        .and_then(|actor| actor.locomotor.as_mut())
    {
        loco.store_drive_end_permission(permitted);
    }
}

pub(crate) fn finish_find_path_failure(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    goal: DriveCoord,
) -> Result<(), String> {
    let actor = entities.get(id).ok_or("retired failed Find_Path actor")?;
    let current = coord_cell(ground_pose::position_world_coord(&actor.position));

    let target = ((goal.x / 256) as i16, (goal.y / 256) as i16);
    if chebyshev(current, target) <= 1 {
        if actor.on_bridge() {
            return Ok(());
        }
        let terrain = resolved_terrain.ok_or("Find_Path failure requires map cells")?;
        let cells = NativeCellQuery::canonical(terrain);
        if cells.flags(cells.lookup(target)) & 0x100 == 0 {
            return Ok(());
        }
    }
    let left_team = teams.team_for_member(id).is_some();
    if left_team {

        store_drive_end_permission(entities, id, false);
        leave_team(
            object_placement_scope_depth,
            entities,
            call_follow_ups,
            session,
            teams,
            houses,
            triggers,
            id,
            false,
        );
    }

    call_follow_ups.push(crate::sim::world::CallFollowUp::FindPathFailureTail { id, left_team });
    Ok(())
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn finish_find_path_failure(
        &mut self,
        id: u64,
        goal: DriveCoord,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let failure = finish_find_path_failure(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            &mut self.team_script_vm,
            &self.houses,
            &mut self.trigger_runtime,
            self.resolved_terrain.as_ref(),
            id,
            goal,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        failure
    }

    pub(crate) fn find_path_failure_tail(
        &mut self,
        id: u64,
        left_team: bool,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        if left_team {
            store_drive_end_permission(&mut self.substrate.entities, id, true);
        }
        let owner = self
            .substrate
            .entities
            .get(id)
            .ok_or("retired failed Find_Path actor")?
            .owner();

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

        self.assign_target_represented(id, None, rules, frame_effects)
            .map_err(|_| "retired failed Find_Path actor")?;
        let human = owner_is_human(&self.session, &self.houses, owner);
        let mission = if human {
            MissionType::Guard
        } else {
            MissionType::AreaGuard
        };
        let now = self.session.binary_frame();

        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            MissionId::from_known(mission),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );

        if !human
            && self.session.game_mode_nonzero()
            && let Some((rx, ry)) = house_return_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.terrain_objects,
                &mut self.scenario_rng,
                &self.houses,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                owner,
                id,
            )
        {
            self.assign_destination_represented(
                id,
                Some(crate::sim::components::NavTargetRef::cell(rx, ry)),
                rules,
                frame_effects,
            )
            .map_err(|cause| format!("Find_Path failure post: {cause}"))?;
        }
        Ok(())
    }
}

pub(super) fn find_path_target_answer(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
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
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    destination: DriveCoord,
    rules: &RuleSet,
) -> Result<Option<u8>, String> {
    if !foot_path_zone_precheck(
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
    )? {
        return Ok(None);
    }
    let terrain = resolved_terrain.ok_or("Find_Path goal requires map cells")?;
    let target = ((destination.x / 256) as i16, (destination.y / 256) as i16);
    let cell = terrain.native_cell_identity(target);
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
        cell,
        InfantryEntryArgs::REPAIR,
        rules,
    )
    .map(Some)
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn find_path_goal_for_answer(
        &mut self,
        id: u64,
        destination: DriveCoord,
        answer: u8,
        rules: &RuleSet,
    ) -> Result<DriveCoord, String> {
        let goal = find_path_goal_for_answer(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            destination,
            answer,
            rules,
        );
        self.apply_call_follow_ups_for_test(rules);
        goal
    }
}

pub(crate) fn find_path_goal_for_answer(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    destination: DriveCoord,
    answer: u8,
    rules: &RuleSet,
) -> Result<DriveCoord, String> {
    let Some(near) = find_path_redirect(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        session.binary_frame(),
        id,
        destination,
        answer,
        rules,
    )?
    else {
        return Ok(destination);
    };
    let redirected = redirect_find_path_destination(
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
        near,
        rules,
    );
    redirected?;
    Ok(DriveCoord::from(cell_center(near.into(), 0)))
}

pub(crate) fn find_path_redirect(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    destination: DriveCoord,
    answer: u8,
    rules: &RuleSet,
) -> Result<Option<(i16, i16)>, String> {
    let target = ((destination.x / 256) as i16, (destination.y / 256) as i16);
    let cell = resolved_terrain
        .ok_or("Find_Path goal requires map cells")?
        .native_cell_identity(target);
    match answer {
        6 => {
            let actor = entities.get(id).ok_or("retired Find_Path goal actor")?;

            let keep_within = match teams.team_of(id) {
                Some(team_id) => team_stray(teams, team_id, rules),
                None => rules.general.close_enough,
            };

            let coord = ground_pose::position_world_coord(&actor.position);
            let centre = cell_center(target.into(), 0);
            let distance =
                native_xyz_distance(coord.x - centre.x, coord.y - centre.y, coord.z - centre.z);

            if distance <= keep_within
                || interner
                    .object_type(actor.type_ref(), rules)
                    .is_some_and(|object| object.is_train)
            {
                return Ok(None);
            }
            let Some(near) = find_path_nearby_cell(
                playfield_bounds,
                playfield_size_height,
                occupancy,
                raw_occupation,
                entities,
                interner,
                terrain_objects,
                zone_grid,
                path_grid,
                resolved_terrain,
                overlays,
                binary_frame,
                id,
                target,
                rules,
            )?
            else {

                return Ok(None);
            };

            let near_centre = cell_center(near.into(), 0);
            let between = native_xy_distance(centre.x - near_centre.x, centre.y - near_centre.y);
            if between >= distance {
                return Ok(None);
            }

            let terrain = resolved_terrain.unwrap();
            let cells = NativeCellQuery::canonical(terrain);
            let target_bridge = cells.flags(cells.lookup(target)) & 0x100 != 0;
            let near_bridge = cells.flags(cells.lookup(near)) & 0x100 != 0;
            let cost = estimate_zone_cost(
                playfield_bounds,
                entities,
                interner,
                teams,
                houses,
                zone_grid,
                resolved_terrain,
                id,
                near,
                target,
                near_bridge,
                target_bridge,
                rules,
                None,
            )?;
            let direct = (i32::from(near.0) - i32::from(target.0))
                .abs()
                .max((i32::from(near.1) - i32::from(target.1)).abs());
            if cost > direct + 6 {
                return Ok(None);
            }
            Ok(Some(near))
        }
        7 => {

            let coord = resolved_terrain.unwrap().native_cell_coord(cell);
            if occupancy
                .first_building_on_layer(
                    coord.0 as u16,
                    coord.1 as u16,
                    super::locomotor::MovementLayer::Ground,
                )
                .is_none()
            {
                return Ok(None);
            }

            let near = find_path_nearby_cell(
                playfield_bounds,
                playfield_size_height,
                occupancy,
                raw_occupation,
                entities,
                interner,
                terrain_objects,
                zone_grid,
                path_grid,
                resolved_terrain,
                overlays,
                binary_frame,
                id,
                target,
                rules,
            )?
            .unwrap_or((0, 0));
            Ok(Some(near))
        }
        _ => Ok(None),
    }
}

fn find_path_nearby_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    target: (i16, i16),
    rules: &RuleSet,
) -> Result<Option<(i16, i16)>, String> {
    let actor = entities.get(id).ok_or("retired FNPC requester")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Find_Path FNPC requires the mover type")?;
    let Some(zone) = find_path_search_zone(object.movement_zone) else {

        log::debug!(
            "Find_Path FNPC: entity {id} has invalid MovementZone {:?}; no nearby cell",
            object.movement_zone
        );
        return Ok(None);
    };
    let terrain = resolved_terrain.ok_or("Find_Path FNPC requires map cells")?;
    let zones = zone_grid.ok_or("Find_Path FNPC requires zone topology")?;
    map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("Find_Path FNPC requires original Map Size")?;
    let current = coord_cell(ground_pose::position_world_coord(&actor.position));
    let current = (i32::from(current.0), i32::from(current.1));

    let require_burrowable = object.movement_zone == MovementZone::Subterranean && {
        let cells = NativeCellQuery::canonical(terrain);
        let target = cells.lookup(target);
        crate::sim::cell_rect::cell_allows_burrowing(
            &cells,
            target,
            playfield_bounds,
            Some(crate::sim::cell_rect::BurrowingContents {
                occupancy,
                terrain_objects: terrain_objects.cell_index(),
            }),
        )
    };
    let required_zone_id = zones.get_zone_id_native(
        terrain,
        (current.0 as u16, current.1 as u16),
        zone,
        actor.on_bridge(),
    );
    Ok(nearby_passable_cell(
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
        (i32::from(target.0), i32::from(target.1)),
        NearbyArgs {
            check_height: true,
            require_burrowable,
            target_cell: Some(current),
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: object.speed_type,
                    required_zone_id,
                    movement_zone: zone,
                    bridge_aware_zone: actor.on_bridge(),
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|cell| *cell != (0, 0))
    .map(|cell| (cell.0 as i16, cell.1 as i16)))
}

pub(crate) fn estimate_zone_cost(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    start: (i16, i16),
    goal: (i16, i16),
    start_bridge: bool,
    goal_bridge: bool,
    rules: &RuleSet,
    memo: Option<&ThreatPrecheckMemo>,
) -> Result<i32, String> {
    estimate_zone_cost_in(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        terrain,
        id,
        ZoneQueryCell::Copied(start),
        ZoneQueryCell::Copied(goal),
        start_bridge,
        goal_bridge,
        rules,
        None,
        memo,
    )
}

pub(crate) fn estimate_zone_cost_in_query(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    start: ZoneQueryCell,
    goal: ZoneQueryCell,
    start_bridge: bool,
    goal_bridge: bool,
    rules: &RuleSet,
    movement_override: Option<MovementZone>,
) -> Result<i32, String> {
    estimate_zone_cost_in(
        playfield_bounds,
        entities,
        interner,
        teams,
        houses,
        zone_grid,
        terrain,
        id,
        start,
        goal,
        start_bridge,
        goal_bridge,
        rules,
        movement_override,
        None,
    )
}

fn estimate_zone_cost_in(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    start: ZoneQueryCell,
    goal: ZoneQueryCell,
    start_bridge: bool,
    goal_bridge: bool,
    rules: &RuleSet,
    movement_override: Option<MovementZone>,
    memo: Option<&ThreatPrecheckMemo>,
) -> Result<i32, String> {
    use crate::sim::pathfinding::zone_build::find_high_bridge_record_index;
    use crate::sim::pathfinding::zone_hierarchy::{
        ZonePrecheckExclusions, ZonePrecheckOutcome, ZonePrecheckThreat, zone_precheck_flat,
        zone_precheck_flat_memoized,
    };
    use crate::sim::pathfinding::zone_search::native_path_entry::live_hierarchy_projection;

    let actor = entities.get(id).ok_or("retired zone-cost requester")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("EstimateZoneCost requires the mover type")?;
    let terrain = resolved_terrain.ok_or("EstimateZoneCost requires map cells")?;
    let zones = zone_grid.ok_or("EstimateZoneCost requires zone topology")?;
    let cells = NativeCellQuery::canonical(terrain);
    let start_cell = cells.lookup(start.coord(&cells));
    let goal_cell = cells.lookup(goal.coord(&cells));
    let start_projection = live_hierarchy_projection(
        &cells,
        zones.bridge_records(),
        start_cell,
        start_bridge,
        playfield_bounds,
    )?;
    let goal_projection = live_hierarchy_projection(
        &cells,
        zones.bridge_records(),
        goal_cell,
        goal_bridge,
        playfield_bounds,
    )?;
    let movement_zone = movement_override.unwrap_or(object.movement_zone);
    let hierarchy = zones
        .hierarchy_for(movement_zone)
        .ok_or("EstimateZoneCost requires the native movement row")?;
    let start_zone = zones
        .hierarchy_zone_at_native(0, start_projection)
        .ok_or("EstimateZoneCost requires the projected source zone")?;
    let goal_zone = zones
        .hierarchy_zone_at_native(0, goal_projection)
        .ok_or("EstimateZoneCost requires the projected destination zone")?;

    let coefficient = actor
        .navigation
        .path_threat_coefficient_for_team(teams.member_avoids_threats(id));
    let threat_lookup = |index| {
        houses
            .get(&actor.owner())
            .ok_or("EstimateZoneCost threat requires a live House")?
            .spatial_threat_at_padded_index(index)
    };
    let threat = ZonePrecheckThreat::new(coefficient, &threat_lookup);
    let outcome = match memo {
        Some(memo) => zone_precheck_flat_memoized(
            hierarchy,
            start_zone,
            goal_zone,
            movement_zone,
            threat,
            memo,
        )?,
        None => zone_precheck_flat(
            hierarchy,
            start_zone,
            goal_zone,
            movement_zone,
            &ZonePrecheckExclusions::default(),
            Some(threat),
        )?,
    };
    let ZonePrecheckOutcome::Passed(path) = outcome else {
        return Ok(i32::MAX);
    };
    let packed = |cell: (i16, i16)| (cell.0 as u16, cell.1 as u16);
    let signed = |cell: (u16, u16)| (cell.0 as i16, cell.1 as i16);
    let direct = chebyshev(start.coord(&cells), goal.coord(&cells));
    let fine_path = path.route(0);
    let count = fine_path.len();
    let mut cost = 2 * (count as i32 - 1);

    if goal_bridge {
        if start_bridge {

            let goal_record = find_high_bridge_record_index(
                zones.bridge_records(),
                0,
                packed(goal.coord(&cells)),
                3,
            );
            let start_record = find_high_bridge_record_index(
                zones.bridge_records(),
                0,
                packed(start.coord(&cells)),
                3,
            );
            if goal_record.is_some() && goal_record == start_record {
                return Ok(direct);
            }
        }
        let mut adjacent = (0, 0);
        if count >= 4 {
            adjacent = zones.bridge_cell_for_hierarchy_zone(
                terrain,
                packed(goal.coord(&cells)),
                0,
                fine_path[count - 2],
                playfield_bounds,
            )?;
        }
        if adjacent == (0, 0) {
            adjacent = zones.bridge_cell_for_hierarchy_zone(
                terrain,
                packed(goal.coord(&cells)),
                0,
                fine_path[count - 1],
                playfield_bounds,
            )?;
        }
        if adjacent == (0, 0) {
            adjacent = goal_projection;
        }
        if adjacent != (0, 0) {
            cost += chebyshev(goal.coord(&cells), signed(adjacent));
        }
    }
    if start_bridge {
        let mut adjacent = (0, 0);
        if count >= 4 {
            adjacent = zones.bridge_cell_for_hierarchy_zone(
                terrain,
                packed(start.coord(&cells)),
                0,
                fine_path[1],
                playfield_bounds,
            )?;
        }
        if adjacent == (0, 0) {
            adjacent = zones.bridge_cell_for_hierarchy_zone(
                terrain,
                packed(start.coord(&cells)),
                0,
                fine_path[0],
                playfield_bounds,
            )?;
        }
        if adjacent == (0, 0) {
            adjacent = start_projection;
        }
        if adjacent != (0, 0) {
            cost += chebyshev(start.coord(&cells), signed(adjacent));
        }
    };
    Ok(cost.max(direct))
}

fn redirect_find_path_destination(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    cell: (i16, i16),
    rules: &RuleSet,
) -> Result<(), String> {

    if let Some(terrain) = resolved_terrain {
        terrain.native_cell_identity(cell);
    }
    let requested = crate::sim::components::NavTargetRef::cell(cell.0 as u16, cell.1 as u16);
    leave_destination_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        resolved_terrain,
        overlays,
        id,
        Some(requested),
        rules,
        false,
    )
    .map_err(|cause| format!("Find_Path redirect: {cause}"))
}

pub(crate) fn foot_allows_outside_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    is_train: bool,
) -> Result<bool, String> {
    let actor = entities.get(id).ok_or("missing Foot edge receiver")?;
    if !actor.in_playfield() {
        return Ok(false);
    }
    if is_train || actor.is_mission_only() || actor.mission.effective().raw() == 4 {
        return Ok(true);
    }
    Ok(member_team_is_moving_outside_playfield(
        playfield_bounds,
        session,
        teams,
        terrain,
        id,
    ))
}

pub(crate) fn foot_is_in_same_zone_as(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    target: crate::sim::combat::TargetKind,
    rules: &RuleSet,
) -> Result<bool, String> {
    let coord = super::navcom::nav_target_coordinate(
        target.into(),
        Some(id),
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        Some((rules, interner)),
    )?;
    let centre = DriveCoord::from(cell_center(coord_cell(coord).into(), 0));
    foot_path_zone_precheck(
        playfield_bounds,
        playfield_size_height,
        entities,
        interner,
        session,
        teams,
        zone_grid,
        terrain,
        id,
        centre,
        rules,
    )
}

pub(crate) fn foot_path_zone_precheck(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    destination: DriveCoord,
    rules: &RuleSet,
) -> Result<bool, String> {
    let actor = entities.get(id).ok_or("missing Foot precheck actor")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("missing Foot precheck type")?;
    if object.movement_zone == MovementZone::Invalid {
        return Ok(true);
    }
    if coord_cell(destination) == (0, 0) {
        return Ok(false);
    }
    foot_can_reach_navigation_cell(
        playfield_bounds,
        playfield_size_height,
        entities,
        interner,
        session,
        teams,
        zone_grid,
        terrain,
        id,
        destination,
        rules,
    )
}

pub(super) fn foot_can_reach_navigation_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    destination: DriveCoord,
    rules: &RuleSet,
) -> Result<bool, String> {
    let actor = entities
        .get(id)
        .ok_or("missing Foot navigation reachability actor")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("missing Foot navigation reachability type")?;
    let destination = coord_cell(destination);
    let source = foot_navigation_coordinate(entities, resolved_terrain, id)?;
    let allow_destination_fringe = foot_allows_outside_playfield(
        playfield_bounds,
        entities,
        session,
        teams,
        resolved_terrain,
        id,
        object.is_train,
    )?;
    let terrain = resolved_terrain.ok_or("Foot precheck requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let zones = zone_grid.ok_or("Foot precheck requires zone topology")?;
    let bounds = playfield_bounds.ok_or("Foot precheck requires playfield bounds")?;
    let size = map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("Foot precheck requires original Map Size")?;
    query_foot_zone(
        &cells,
        zones,
        bounds,
        size,
        &FootZoneQuery {
            source,
            current: ground_pose::position_world_coord(&actor.position),
            destination,
            movement_zone: object.movement_zone,
            on_bridge: actor.on_bridge(),
            in_tube: actor.active_tube().is_some(),
            allow_destination_fringe,
        },
    )
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn only_a_lookup_that_found_a_real_cell_is_kept() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let mut terrain = test_grid(4, 4, test_flat_cell);
        let hole = (3, 3);
        let allocated: Vec<_> = (0..4)
            .flat_map(|y| (0..4).map(move |x| (x, y)))
            .filter(|&cell| cell != hole)
            .collect();
        terrain.test_set_native_allocated_cells(&allocated);
        let dummy = terrain.shared_cell_dummy();
        let last = LastRealCell::default();
        let real = terrain.native_cell_identity((1, 2));
        assert!(matches!(real, NativeCellIdentity::Real(_)));
        assert_eq!(last.lookup(&terrain, (1, 2)), real);
        assert_eq!(last.lookup(&terrain, (1, 2)), real);
        for _ in 0..2 {
            dummy.stamp_coord(-5, -6);
            assert_eq!(last.lookup(&terrain, hole), NativeCellIdentity::Dummy);
            assert_eq!(dummy.snapshot().coord, (3, 3), "the miss stamps again");
        }
    }

    #[test]
    fn signed_lepton_cell_conversion_truncates_toward_zero() {
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(2624), 10);
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(255), 0);
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(-1), 0);
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(-256), -1);
        assert_eq!(crate::util::lepton::lepton_to_cell_packed(-257), -1);
    }

    #[test]
    fn search_zone_table_matches_0x7e8bf0() {
        let rows = [
            (MovementZone::Normal, MovementZone::Normal),
            (MovementZone::Destroyer, MovementZone::Normal),
            (MovementZone::AmphibiousDestroyer, MovementZone::Amphibious),
            (MovementZone::Amphibious, MovementZone::Amphibious),
            (MovementZone::Subterranean, MovementZone::Subterranean),
            (MovementZone::Infantry, MovementZone::Infantry),
            (MovementZone::InfantryDestroyer, MovementZone::Infantry),
            (MovementZone::Fly, MovementZone::Fly),
            (MovementZone::Water, MovementZone::Water),
            (MovementZone::WaterBeach, MovementZone::WaterBeach),
            (MovementZone::CrusherAll, MovementZone::Normal),
        ];
        for (zone, row) in rows {
            assert_eq!(find_path_search_zone(zone), Some(row), "{zone:?}");
        }
        assert_eq!(find_path_search_zone(MovementZone::Invalid), None);
    }

    #[test]
    fn fnpc_treats_an_invalid_movement_zone_as_no_nearby_cell() {
        let (mut sim, rules, _registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=SAPCX\n[SAPCX]\nStrength=100\nSpeed=6\nSpeedType=Track\nMovementZone=Subterrannean\nLocomotor={4A582743-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let id = sim
            .spawn_object("SAPCX", "Americans", 3, 3, 0, &rules)
            .unwrap();

        let destination = DriveCoord::cell(13, 10, 0);
        let answer = find_path_redirect(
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
            id,
            destination,
            6,
            &rules,
        );
        assert!(
            answer.is_ok(),
            "an invalid MovementZone must not abort Find_Path: {answer:?}"
        );
        assert_eq!(
            answer.unwrap(),
            None,
            "FNPC's no-cell answer keeps the original target"
        );
        let request = FootPathRequest::track(
            &sim.substrate.entities,
            id,
            destination,
            0,
            sim.playfield_bounds(),
        )
        .expect("track request");
        let found = sim.foot_find_path(
            &request,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(
            found.is_ok(),
            "an invalid MovementZone must not abort foot_find_path: {found:?}"
        );
    }

    #[test]
    fn foot_search_takes_the_zone_hierarchy_only_inside_the_playfield() {
        for (in_playfield, is_train) in [(false, false), (true, false), (true, true)] {
            let (mut sim, rules, registry) =
                crate::sim::world::entry_test_fixture::fixture_with_rules(&format!(
                    "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\nIsTrain={is_train}\n"
                ));
            let (start, goal_cell) = ((13, 15), (17, 15));
            let id = sim
                .spawn_object("MTNK", "Americans", start.0, start.1, 0, &rules)
                .unwrap();
            let frame = sim.session.binary_frame();
            let mover = sim.substrate.entities.get_mut(id).unwrap();
            mover.set_in_playfield(in_playfield);
            mover.body_facing.snap(0x4000, frame);
            let mut split = sim.path_grid.as_deref().unwrap().clone();
            for y in 0..split.height() {
                split.set_blocked(15, y, true);
            }
            let zones = ZoneGrid::following_path_grid(&split);
            assert!(!zones.can_reach(
                MovementZone::Normal,
                start,
                MovementLayer::Ground,
                goal_cell,
                MovementLayer::Ground,
            ));
            *sim.zone_grid = Some(zones.into());
            let goal = DriveCoord::cell(goal_cell.0, goal_cell.1, 0);
            let request = FootPathRequest::track(
                &sim.substrate.entities,
                id,
                goal,
                0,
                sim.playfield_bounds(),
            )
            .unwrap();
            let found = sim
                .search_foot_path(
                    &request,
                    goal,
                    &rules,
                    Some(&registry),
                    &mut FrameEffects::default(),
                )
                .unwrap();
            let route = sim
                .substrate
                .entities
                .get(id)
                .unwrap()
                .navigation
                .path_replay()
                .route_cells();
            let should_find = !in_playfield || is_train;
            assert_eq!(
                found.is_ok(),
                should_find,
                "in_playfield={in_playfield} train={is_train}"
            );
            assert_eq!(
                route.last() == Some(&goal_cell),
                should_find,
                "in_playfield={in_playfield}: {route:?}"
            );
        }
    }

    #[test]
    fn a_train_can_route_ahead_but_not_into_the_cell_at_its_tail() {
        let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=ENGINE\n[ENGINE]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nIsTrain=yes\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        let id = sim
            .spawn_object("ENGINE", "Americans", 15, 15, 0, &rules)
            .unwrap();
        let frame = sim.session.binary_frame();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .body_facing
            .snap(0x4000, frame);
        for (x, reachable) in [(16, true), (14, false)] {
            let goal = DriveCoord::cell(x, 15, 0);
            let request = FootPathRequest::track(
                &sim.substrate.entities,
                id,
                goal,
                0,
                sim.playfield_bounds(),
            )
            .unwrap();
            let found = sim
                .search_foot_path(
                    &request,
                    goal,
                    &rules,
                    Some(&registry),
                    &mut FrameEffects::default(),
                )
                .unwrap();
            assert_eq!(
                found.is_ok(),
                reachable,
                "east-facing train going to {x},15"
            );
        }
    }

    #[test]
    fn a_failed_search_sends_a_computer_foot_to_its_house_post() {
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::MissionDispatchTimer;
        use crate::sim::mission::state::MissionTestFixture;

        for (human, skirmish) in [(true, true), (false, false), (false, true)] {
            let world = || {
                let (mut sim, rules, registry) =
                    crate::sim::world::entry_test_fixture::fixture_with_rules(
                        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
                    );
                sim.session.set_game_mode(
                    crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(skirmish),
                );
                let owner = sim.intern("Americans");
                let mut house =
                    crate::sim::house_state::HouseState::new(owner, 0, None, human, 0, 10);
                house.set_base_center_for_test(Some((16, 16)));
                sim.houses.register(house);
                let id = sim
                    .spawn_object("MTNK", "Americans", 13, 15, 0, &rules)
                    .unwrap();
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .mission
                    .apply_test_fixture(MissionTestFixture {
                        current: MissionId::from_known(MissionType::Move),
                        suspended: MissionId::NONE,
                        queued: MissionId::NONE,
                        movement_bypass_latch: 0,
                        handler_state: 0,
                        mission_start_frame: 0,
                        ai_counter: 0,
                        dispatch_timer: MissionDispatchTimer::at_frame(0),
                    });
                (sim, rules, registry, id)
            };
            let (mut twin, _, _, twin_id) = world();
            let owner = twin.substrate.entities.get(twin_id).unwrap().owner();
            let post = crate::sim::world::house_return_cell(
                twin.playfield_bounds(),
                twin.playfield_size_height(),
                &twin.substrate.occupancy,
                &twin.substrate.raw_cell_occupation,
                &twin.substrate.entities,
                &twin.terrain_objects,
                &mut twin.scenario_rng,
                &twin.houses,
                twin.zone_grid.as_ref(),
                twin.path_grid.as_deref(),
                twin.resolved_terrain.as_ref(),
                twin.overlay_grid.as_ref(),
                twin.session.binary_frame(),
                owner,
                twin_id,
            )
            .expect("a post near the base");
            let (mut sim, rules, _, id) = world();
            sim.finish_find_path_failure(
                id,
                DriveCoord::cell(28, 28, 0),
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
            let sent = !human && skirmish;
            let e = sim.substrate.entities.get(id).unwrap();
            assert_eq!(
                e.mission.queued().known(),
                Some(if human {
                    MissionType::Guard
                } else {
                    MissionType::AreaGuard
                }),
                "human {human}, skirmish {skirmish}"
            );
            assert_eq!(
                e.navigation.nav_com(),
                sent.then(|| NavTargetRef::cell(post.0, post.1)),
                "human {human}, skirmish {skirmish}"
            );
            assert_eq!(
                crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                    == crate::sim::world::rng_state(
                        &twin.scenario_rng,
                        &twin.main_rng,
                        &twin.mapgen_rng
                    ),
                sent,
                "only the post draws: human {human}, skirmish {skirmish}"
            );
        }
    }

    #[test]
    fn a_failed_team_member_leaves_its_team_before_its_post() {
        use crate::sim::mission::MissionDispatchTimer;
        use crate::sim::mission::state::MissionTestFixture;

        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        );
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let owner = sim.intern("Americans");
        let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 0, 10);
        house.set_base_center_for_test(Some((16, 16)));
        sim.houses.register(house);
        let id = sim
            .spawn_object("MTNK", "Americans", 13, 15, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .mission
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Move),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        crate::sim::team_script_vm::join_team_for_test(
            &sim.substrate.entities,
            &mut sim.interner,
            &mut sim.team_script_vm,
            &[id],
            false,
            false,
        );
        sim.finish_find_path_failure(
            id,
            DriveCoord::cell(28, 28, 0),
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
        assert!(sim.team_script_vm.team_for_member(id).is_none());
        let e = sim.substrate.entities.get(id).unwrap();
        assert!(e.navigation.nav_com().is_some(), "sent to its post");
        assert_eq!(e.mission.queued().known(), Some(MissionType::AreaGuard));
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_path_marker_integration_tests.rs"]
mod marker_integration_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_path_threat_integration_tests.rs"]
mod threat_integration_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_path_code2_chain_tests.rs"]
mod code2_chain_tests;
