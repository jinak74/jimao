use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
#[cfg(any(test, feature = "test-support"))]
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::{EntityStore, TouchReader};
use crate::sim::infantry;
use crate::sim::pathfinding::PathGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::zone_map::ZoneGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::rng::SimRng;
use crate::sim::touch_log::Touched;

use super::bump_crush;
use super::locomotor::MovementLayer;
use super::movement_step;
use super::{MovementTickStats, MoverSnapshot, PathfindingContext};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};

pub(super) fn snapshot_mover(
    entities: &EntityStore,
    entity_id: u64,
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
) -> Option<MoverSnapshot> {
    let e = entities.get(entity_id)?;
    Some(MoverSnapshot {
        category: e.category(),
        speed_type: e.locomotor.as_ref().map(|l| l.speed_type()),
        movement_zone: e
            .locomotor
            .as_ref()
            .map(|l| l.movement_zone())
            .unwrap_or(MovementZone::Normal),
        omni_crusher: e.mover_facts.omni_crusher(),
        regular_crusher: e.mover_facts.regular_crusher(),
        locomotor_kind: e.locomotor.as_ref().map(|l| l.active_kind()),
        allow_zone_hierarchy: playfield_bounds.is_none() || e.in_playfield(),
    })
}

#[derive(Clone, Copy)]
struct PassGrids<'a> {
    path_grid: Option<&'a PathGrid>,
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
}

struct OrdinaryMoverVisit {
    snap: MoverSnapshot,
    walk_position_before_step: Option<crate::sim::components::Position>,
    prone_crawls: Option<bool>,

    prone_multiplier: Option<f64>,

    walk_retry_allowed: bool,
}

pub(crate) struct WalkAdmissionRequest {
    pub(crate) entity_id: u64,
    visit: OrdinaryMoverVisit,
}

impl WalkAdmissionRequest {
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn for_response_test(
        entities: &EntityStore,
        entity_id: u64,
        allow_retry: bool,
    ) -> Option<Self> {
        let mut request = FootPathRequest::track(
            entities,
            entity_id,
            crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 },
            0,
            None,
        )?;
        request.visit.walk_retry_allowed = allow_retry;
        Some(Self {
            entity_id,
            visit: request.visit,
        })
    }

    pub(super) fn allows_retry(&self) -> bool {
        self.visit.walk_retry_allowed
    }

    pub(super) fn into_path_request(
        self,
        destination: crate::sim::components::DriveCoord,
        urgency: u8,
    ) -> FootPathRequest {
        let mut visit = self.visit;
        visit.walk_retry_allowed = false;
        FootPathRequest {
            entity_id: self.entity_id,
            destination,
            urgency,
            retain_head: false,
            visit,
        }
    }
}

pub(crate) struct FootPathRequest {
    pub(crate) entity_id: u64,
    pub(crate) destination: crate::sim::components::DriveCoord,

    pub(crate) urgency: u8,

    pub(super) retain_head: bool,
    visit: OrdinaryMoverVisit,
}

pub(super) fn core_search_cells(
    actor: &crate::sim::game_entity::GameEntity,
    goal: crate::sim::components::DriveCoord,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> ((u16, u16), (u16, u16)) {
    let start = super::foot_path::coord_cell(
        super::foot_coordinate::navigation_coordinate(actor, terrain)
            .expect("a path requester has its active locomotor"),
    );
    (
        (start.0 as u16, start.1 as u16),
        ((goal.x / 256) as u16, (goal.y / 256) as u16),
    )
}

fn no_queue_path_request(
    entity: &crate::sim::game_entity::GameEntity,
) -> Option<crate::sim::components::DriveCoord> {
    if !entity
        .navigation
        .path_replay()
        .remaining_directions()
        .is_empty()
    {
        return None;
    }
    let loco = entity.locomotor.as_ref()?;
    match loco.active_kind() {
        LocomotorKind::Walk | LocomotorKind::Mech if loco.step_head().is_none() => {
            loco.walk_destination()
        }
        _ => None,
    }
}

impl FootPathRequest {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn into_walk_admission_for_test(self) -> WalkAdmissionRequest {
        WalkAdmissionRequest {
            entity_id: self.entity_id,
            visit: self.visit,
        }
    }

    pub(crate) fn track(
        entities: &EntityStore,
        entity_id: u64,
        destination: crate::sim::components::DriveCoord,
        urgency: u8,
        playfield_bounds: Option<PlayfieldBounds>,
    ) -> Option<Self> {
        let snap = snapshot_mover(entities, entity_id, playfield_bounds)?;
        Some(Self {
            entity_id,
            destination,
            urgency,
            retain_head: false,
            visit: OrdinaryMoverVisit {
                snap,
                walk_position_before_step: None,
                prone_crawls: None,
                prone_multiplier: None,
                walk_retry_allowed: true,
            },
        })
    }

    pub(super) fn snapshot(&self) -> &MoverSnapshot {
        &self.visit.snap
    }

    pub(super) fn walk_retry_spent(&self) -> bool {
        !self.visit.walk_retry_allowed
    }

    pub(super) fn spend_walk_retry(&mut self) {
        self.visit.walk_retry_allowed = false;
    }

    pub(super) fn search(
        &self,
        goal: crate::sim::components::DriveCoord,
        entities: &EntityStore,
        ctx: PathfindingContext<'_>,
        foot_entry: &dyn crate::sim::pathfinding::SearchFootEntry,
        allow_zone_hierarchy: bool,
    ) -> Result<Vec<i32>, super::movement_path::MovePathFailure> {
        use super::movement_path::MovePathFailure;
        let snap = &self.visit.snap;
        let actor = entities.get(self.entity_id).expect("live suspended mover");
        let (mut start, goal) = core_search_cells(actor, goal, ctx.resolved_terrain);
        if self.retain_head {

            let terrain = ctx.resolved_terrain.ok_or(MovePathFailure::MissingGrid)?;
            let first = actor
                .navigation
                .path_replay()
                .remaining_directions()
                .first()
                .map_or(-1, |&d| i32::from(d));
            start = terrain
                .walk_native_path(start, &[first])
                .map_err(|_| MovePathFailure::UnrepresentedPrefix)?;
        }

        let layer = if actor.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        debug_assert!(
            ctx.blocker_neighbor_counts.is_some() == ctx.path_grid.is_some(),
            "path build on a pass that skipped the blocker plane; see pass_may_build_paths"
        );
        super::movement_path::find_move_path(
            ctx,
            start,
            layer,
            goal,
            snap.movement_zone,
            Some(snap.movement_zone),
            None,

            self.urgency,
            allow_zone_hierarchy,
            foot_entry,
        )
    }
}

#[derive(Default)]
struct MovementPassEffects {
    stats: MovementTickStats,
    native_track: Option<super::track_process::TrackInvocation>,
    walk_per_cell: Option<(u64, crate::sim::components::DriveCoord)>,
    walk_boundary: Option<(u64, crate::sim::components::DriveCoord)>,
    foot_path_request: Option<FootPathRequest>,
    walk_admission_request: Option<WalkAdmissionRequest>,

    track_movement: Option<(u64, super::track_process::TrackFamily)>,
}

enum VisitEntry {

    Process,

    AfterTrackEnd,

    FootPathResume(OrdinaryMoverVisit),
}

fn advance_ordinary_mover(
    entities: &mut EntityStore,
    entity_id: u64,
    grids: PassGrids<'_>,
    native_frame: u32,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    houses: &crate::sim::houses::Houses,
    effects: &mut MovementPassEffects,
    entry: VisitEntry,
) {
    let PassGrids {
        path_grid,
        resolved_terrain,
        playfield_bounds,
    } = grids;
    let MovementPassEffects {
        stats,
        native_track,
        walk_per_cell,
        walk_boundary,
        foot_path_request,
        walk_admission_request,
        track_movement,
        ..
    } = effects;
    if matches!(entry, VisitEntry::Process) {
        let continuation = entities
            .get(entity_id)
            .is_some_and(|entity| super::track_head::active_track_family(entity).is_some());
        if continuation {

            let entity = entities.get(entity_id).expect("live retained track");
            *native_track = Some(super::track_process::TrackInvocation {
                entity_id,
                family: if entity
                    .locomotor
                    .as_ref()
                    .is_some_and(|l| l.active_kind() == LocomotorKind::Ship)
                {
                    super::track_process::TrackFamily::Ship
                } else {
                    super::track_process::TrackFamily::Drive
                },
                active_gate: true,
                retry: false,
            });
            stats.movers_total = stats.movers_total.saturating_add(1);
            return;
        }
    }
    let resumed_path_request = matches!(entry, VisitEntry::FootPathResume(_));
    let counts_visit = matches!(entry, VisitEntry::Process);
    let visit = if let VisitEntry::FootPathResume(visit) = entry {
        visit
    } else {
        if counts_visit {
            stats.movers_total = stats.movers_total.saturating_add(1);
        }

        if let Some(family) = entities
            .get(entity_id)
            .and_then(|actor| actor.locomotor.as_ref())
            .and_then(|loco| super::track_process::TrackFamily::from_kind(loco.active_kind()))
        {
            debug_assert!(track_movement.is_none(), "scoped Process has one request");
            *track_movement = Some((entity_id, family));
            return;
        }

        if !entities
            .get(entity_id)
            .and_then(|entity| entity.locomotor.as_ref())
            .is_some_and(|locomotor| {
                matches!(
                    locomotor.active_kind(),
                    LocomotorKind::Walk | LocomotorKind::Mech
                )
            })
        {
            return;
        }

        let Some(snap) = snapshot_mover(entities, entity_id, playfield_bounds) else {
            return;
        };

        let walk_position_before_step = (snap.locomotor_kind == Some(LocomotorKind::Walk))
            .then(|| entities.get(entity_id).map(|entity| entity.position))
            .flatten();

        let prone_type = entities
            .get(entity_id)
            .filter(|entity| infantry::is_prone_for_damage(entity))
            .and_then(|entity| interner.object_type(entity.type_ref(), rules));
        let prone_crawls = prone_type.map(|obj| obj.crawls);
        #[cfg(feature = "phobos")]
        let prone_multiplier = prone_type.map(|obj| rules.prone_speed_for(obj));
        #[cfg(not(feature = "phobos"))]
        let prone_multiplier = None;
        OrdinaryMoverVisit {
            snap,
            walk_position_before_step,
            prone_crawls,
            prone_multiplier,
            walk_retry_allowed: true,
        }
    };
    if !resumed_path_request
        && let Some(destination) = entities.get(entity_id).and_then(no_queue_path_request)
    {
        let entity = entities.get(entity_id).expect("same mover request");

        if !entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(native_frame as i32)
        {
            if let Some(entity) =
                entities.get_mut_if(entity_id, super::walk_admission::walk_doing_to_clear)
            {
                super::walk_admission::clear_walk_doing(entity);
            }
            return;
        }
        debug_assert!(
            foot_path_request.is_none(),
            "scoped Process has one path request"
        );
        *foot_path_request = Some(FootPathRequest {
            entity_id,
            destination,
            urgency: 0,
            retain_head: false,
            visit,
        });
        return;
    }
    let OrdinaryMoverVisit {
        snap,
        walk_position_before_step,
        prone_crawls,
        prone_multiplier,
        walk_retry_allowed,
    } = visit;
    let Some(entity) = entities.get_mut(entity_id) else {
        return;
    };
    if entity
        .locomotor
        .as_ref()
        .is_some_and(|l| l.step_head().is_none())
    {

        debug_assert!(walk_admission_request.is_none());
        *walk_admission_request = Some(WalkAdmissionRequest {
            entity_id,
            visit: OrdinaryMoverVisit {
                snap,
                walk_position_before_step,
                prone_crawls,
                prone_multiplier,
                walk_retry_allowed,
            },
        });
        return;
    }

    if snap.category != EntityCategory::Infantry {
        match movement_step::handle_vehicle_rotation(&entity.body_facing, native_frame) {
            movement_step::RotationResult::StillRotating => return,
            movement_step::RotationResult::ReadyToMove => {}
        }
    }

    if let Some(loco) = entity.locomotor.as_mut() {
        loco.begin_walk_motion();
    }
    if let Some(head) = movement_step::completed_walk_head(&entity.position, &entity.locomotor) {
        *walk_per_cell = Some((entity_id, head));
        return;
    }

    if entity.is_webbed(native_frame as i32)
        && entity.locomotor.as_ref().is_some_and(|loco| {
            loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Walk
        })
    {
        if let Some(loco) = entity.locomotor.as_mut() {
            loco.stop_movement_animation();
        }
        entity.navigation.path_runtime_mut().clear_scold_latch();
        return;
    }
    let object = interner.object_type(entity.type_ref(), rules);
    let adjusted_speed =
        super::foot_speed::adjusted_speed(entity, object, rules.general.veteran_speed, houses);
    super::walk_step::advance(
        entity,
        adjusted_speed,
        prone_crawls,
        prone_multiplier,
        native_frame,
        resolved_terrain,
        path_grid,
    );
    if let Some(coord) = movement_step::walk_boundary_crossing(&entity.position) {
        entity.position.copy_from(
            *walk_position_before_step
                .as_ref()
                .expect("only Walk can suspend a boundary"),
        );
        *walk_boundary = Some((entity_id, coord));
        return;
    }

    if let Some(before) = walk_position_before_step.as_ref()
        && super::ground_pose::position_world_xy(before)
            != super::ground_pose::position_world_xy(&entity.position)
    {
        entity.navigation.path_runtime_mut().clear_blockage();
    }
}

#[derive(Clone, Default)]
pub(crate) struct MovementPassCache {
    blocker: BlockerPlaneCache,
}

#[derive(Clone, Default)]
struct BlockerPlaneCache {
    entry: Option<BlockerPlaneEntry>,

    #[cfg(any(test, feature = "test-support"))]
    world_rebuilds: usize,
}

#[derive(Clone)]

struct BlockerPlaneEntry {
    key: BlockerPlaneKey,
    plane: crate::sim::pathfinding::BlockerNeighborCounts,
    sources: BTreeMap<u64, bump_crush::BlockerPlaneSource>,

    retained: Vec<u8>,
    foot_revision: u64,
    wall_epoch: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BlockerPlaneKey {
    terrain_epoch: Option<u64>,
    terrain_membership_epoch: u64,

    retained_foot: bool,
    width: u16,
    height: u16,

    rules: u64,
}

impl MovementPassCache {

    pub(crate) fn current_blocker_plane(&self) -> &crate::sim::pathfinding::BlockerNeighborCounts {
        &self
            .blocker
            .entry
            .as_ref()
            .expect("blocker plane refreshed before search")
            .plane
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn blocker_plane_world_rebuilds(&self) -> usize {
        self.blocker.world_rebuilds
    }

    pub(crate) fn blocker_plane(
        &mut self,
        entities: &mut EntityStore,
        grid: &PathGrid,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
        overlay_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
        interner: &crate::sim::intern::StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> &crate::sim::pathfinding::BlockerNeighborCounts {
        let blocker = &mut self.blocker;
        let key = BlockerPlaneKey {
            terrain_epoch: resolved_terrain.map(ResolvedTerrainGrid::mutation_epoch),
            terrain_membership_epoch: terrain_objects.membership_epoch(),
            retained_foot: overlay_grid.is_some(),
            width: grid.width(),
            height: grid.height(),
            rules: rules.serial(),
        };
        let retained_foot = key.retained_foot;
        let touched = match entities.take_touched(TouchReader::BlockerPlane) {
            Touched::All => None,
            Touched::Ids(ids) => Some(ids),
        };

        entities.narrow_touched(TouchReader::BlockerPlane, retained_foot);
        match blocker
            .entry
            .as_mut()
            .filter(|entry| entry.key == key && touched.is_some())
        {
            Some(entry) => {
                if let Some(grid) = overlay_grid {
                    let journal = (entry.wall_epoch == grid.blocker_plane_epoch())
                        .then(|| grid.foot_neighbor_changes_since(entry.foot_revision))
                        .flatten();
                    match journal {
                        Some(changes) => {
                            for (index, delta) in changes {
                                entry.plane.apply_retained_delta(index, delta);
                                entry.retained[index] = entry.retained[index].wrapping_add(delta);
                            }
                        }
                        None => entry.plane.apply_retained_difference(
                            &mut entry.retained,
                            grid.retained_neighbor_counts(),
                        ),
                    }
                    entry.foot_revision = grid.foot_neighbor_revision();
                    entry.wall_epoch = grid.blocker_plane_epoch();
                }
                for id in touched.into_iter().flatten() {

                    if retained_foot
                        && entities
                            .category_of(id)
                            .is_some_and(|category| category != EntityCategory::Structure)
                    {
                        debug_assert!(
                            !entry.sources.contains_key(&id),
                            "object {id} is a blocker plane source but no building"
                        );
                        continue;
                    }
                    let now = entities.get(id).and_then(|entity| {
                        bump_crush::blocker_plane_source(
                            entity,
                            resolved_terrain,
                            interner,
                            rules,
                            retained_foot,
                        )
                    });
                    if entry.sources.get(&id) == now.as_ref() {
                        continue;
                    }
                    if let Some(old) = entry.sources.remove(&id) {
                        old.remove_from(&mut entry.plane);
                    }
                    if let Some(now) = now {
                        now.add_to(&mut entry.plane);
                        entry.sources.insert(id, now);
                    }
                }
            }
            None => {
                let mut plane = bump_crush::blocker_plane_base(
                    grid.width(),
                    grid.height(),
                    resolved_terrain,
                    terrain_objects,
                    overlay_grid,
                );
                let mut sources = BTreeMap::new();
                for entity in entities.values() {
                    if let Some(source) = bump_crush::blocker_plane_source(
                        entity,
                        resolved_terrain,
                        interner,
                        rules,
                        retained_foot,
                    ) {
                        source.add_to(&mut plane);
                        sources.insert(entity.stable_id(), source);
                    }
                }
                blocker.entry = Some(BlockerPlaneEntry {
                    key,
                    plane,
                    sources,
                    retained: overlay_grid
                        .map_or_else(Vec::new, |grid| grid.retained_neighbor_counts().to_vec()),
                    foot_revision: overlay_grid.map_or(0, |grid| grid.foot_neighbor_revision()),
                    wall_epoch: overlay_grid.map_or(0, |grid| grid.blocker_plane_epoch()),
                });
                #[cfg(any(test, feature = "test-support"))]
                {
                    blocker.world_rebuilds += 1;
                }
            }
        }
        let plane = &blocker
            .entry
            .as_ref()
            .expect("plane was just ensured")
            .plane;
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || *plane
                    == bump_crush::build_blocker_neighbor_counts_with_overlays(
                        entities,
                        grid.width(),
                        grid.height(),
                        resolved_terrain,
                        terrain_objects,
                        overlay_grid,
                        interner,
                        rules,
                    ),
            "the kept blocker plane diverged from a build of the whole world"
        );
        plane
    }
}

fn prepare_movement_visit(entities: &mut EntityStore, entity_id: u64) -> bool {
    let Some(entity) = entities.get(entity_id) else {
        return false;
    };

    let walk_route = entity.locomotor.as_ref().is_some_and(|loco| {
        matches!(
            loco.active_kind(),
            LocomotorKind::Walk | LocomotorKind::Mech
        ) && (loco.step_head().is_some() || loco.walk_destination().is_some())
    });
    let idle_tail = entity.is_active() && !walk_route;

    let track_route = entity.locomotor.as_ref().is_some_and(|loco| {
        super::track_process::TrackFamily::from_kind(loco.active_kind()).is_some()
    });

    if idle_tail
        && let Some(entity) = entities.get_mut_if(entity_id, super::walk_step::finish_idle_writes)
    {
        super::walk_step::finish_idle(entity);
    }

    walk_route || track_route
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_movement_with_grids(
    entities: &mut EntityStore,
    live_order: Option<&[u64]>,
    path_grid: Option<&PathGrid>,
    alliances: &HouseAllianceMap,
    occupancy: &mut OccupancyGrid,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    rng: &mut SimRng,
    sim_tick: u64,
    native_frame: u32,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
    terrain_speed_config: &TerrainSpeedConfig,
    interner: &mut crate::sim::intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    sound_events: &mut Vec<crate::sim::world::SimSoundEvent>,
) -> MovementTickStats {

    let mut sim = crate::sim::world::Simulation::new();
    *sim.substrate.entities = std::mem::take(entities);
    *sim.substrate.occupancy = std::mem::take(occupancy);
    *sim.substrate.raw_cell_occupation = std::mem::take(raw_cell_occupation);
    *sim.interner = std::mem::take(interner);
    *sim.scenario_rng = rng.clone();
    sim.session.set_tick_for_test(sim_tick);
    sim.session.set_binary_frame_for_test(native_frame);
    *sim.house_alliances_mut_for_test() = alliances.clone();
    *sim.path_grid = path_grid.cloned().map(std::sync::Arc::new);
    *sim.zone_grid = zone_grid.cloned().map(Into::into);
    *sim.resolved_terrain = resolved_terrain.cloned();
    sim.set_playfield_bounds_for_test(playfield_bounds);
    sim.set_terrain_speed_config_for_test(terrain_speed_config.clone());
    let order = live_order
        .map(<[u64]>::to_vec)
        .unwrap_or_else(|| sim.substrate.entities.keys_sorted());
    let mut stats = MovementTickStats::default();
    for id in order {
        stats.merge(
            sim.process_ground_locomotor_stats_for_test(id, rules, None)
                .expect("fixture reached an unsupported production movement receiver"),
        );
    }
    *entities = sim.substrate.entities.into_inner();
    *occupancy = sim.substrate.occupancy.into_inner();
    *raw_cell_occupation = sim.substrate.raw_cell_occupation.into_inner();
    *interner = sim.interner.into_inner();
    *rng = sim.scenario_rng.into_inner();
    sound_events.extend(sim.sound_events.take_for_test());
    stats
}

pub(crate) struct PendingMovementPass {
    effects: MovementPassEffects,
}

pub(crate) enum MoverReentry {

    FootPath(FootPathRequest),

    AfterTrackEnd(u64),
}

impl PendingMovementPass {
    pub(crate) fn take_foot_path_request(&mut self) -> Option<FootPathRequest> {
        self.effects.foot_path_request.take()
    }

    pub(crate) fn take_walk_admission_request(&mut self) -> Option<WalkAdmissionRequest> {
        self.effects.walk_admission_request.take()
    }

    pub(crate) fn request_foot_path(&mut self, request: FootPathRequest) {
        debug_assert!(self.effects.foot_path_request.is_none());
        self.effects.foot_path_request = Some(request);
    }

    pub(crate) fn take_track_movement(
        &mut self,
    ) -> Option<(u64, super::track_process::TrackFamily)> {
        self.effects.track_movement.take()
    }

    pub(crate) fn record_native_track(
        &mut self,
        invocation: super::track_process::TrackInvocation,
    ) {
        self.effects.native_track = Some(invocation);
    }

    pub(crate) fn reenter_mover(
        &mut self,
        playfield_bounds: Option<PlayfieldBounds>,
        entities: &mut EntityStore,
        interner: &crate::sim::intern::StringInterner,
        houses: &crate::sim::houses::Houses,
        path_grid: Option<&PathGrid>,
        terrain: Option<&ResolvedTerrainGrid>,
        binary_frame: u32,
        reentry: MoverReentry,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let grids = PassGrids {
            path_grid,
            resolved_terrain: terrain,
            playfield_bounds,
        };
        let (entity_id, entry) = match reentry {
            MoverReentry::FootPath(request) => {
                (request.entity_id, VisitEntry::FootPathResume(request.visit))
            }
            MoverReentry::AfterTrackEnd(entity_id) => (entity_id, VisitEntry::AfterTrackEnd),
        };
        advance_ordinary_mover(
            &mut *entities,
            entity_id,
            grids,
            binary_frame,
            interner,
            rules,
            houses,
            &mut self.effects,
            entry,
        );
    }

    pub(crate) fn take_walk_boundary(
        &mut self,
    ) -> Option<(u64, crate::sim::components::DriveCoord)> {
        self.effects.walk_boundary.take()
    }

    pub(crate) fn take_walk_per_cell(
        &mut self,
    ) -> Option<(u64, crate::sim::components::DriveCoord)> {
        self.effects.walk_per_cell.take()
    }

    pub(crate) fn take_native_track(&mut self) -> Option<super::track_process::TrackInvocation> {
        self.effects.native_track.take()
    }
    pub(crate) fn record_track_movement(&mut self, moved: u32) {
        self.effects.stats.moved_steps = self.effects.stats.moved_steps.saturating_add(moved);
    }
}

pub(crate) fn begin_movement(
    entities: &mut EntityStore,
    entity_id: u64,
    path_grid: Option<&PathGrid>,
    native_frame: u32,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    houses: &crate::sim::houses::Houses,
) -> PendingMovementPass {
    let grids = PassGrids {
        path_grid,
        resolved_terrain,
        playfield_bounds,
    };
    let mut effects = MovementPassEffects::default();

    if let Some(actor) = entities.get(entity_id)
        && let Some(family) = actor
            .locomotor
            .as_ref()
            .and_then(|loco| super::track_process::TrackFamily::from_kind(loco.active_kind()))
    {
        effects.stats.movers_total = effects.stats.movers_total.saturating_add(1);
        if super::track_head::active_track_family(actor).is_some() {
            effects.native_track = Some(super::track_process::TrackInvocation {
                entity_id,
                family,
                active_gate: true,
                retry: false,
            });
        } else {
            effects.track_movement = Some((entity_id, family));
        }
        return PendingMovementPass { effects };
    }
    let ordinary_mover = prepare_movement_visit(entities, entity_id);
    if ordinary_mover {
        advance_ordinary_mover(
            entities,
            entity_id,
            grids,
            native_frame,
            interner,
            rules,
            houses,
            &mut effects,
            VisitEntry::Process,
        );
    }
    PendingMovementPass { effects }
}

pub(crate) fn finish_movement_pass(pending: PendingMovementPass) -> MovementTickStats {
    pending.effects.stats
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_chain_migration_tests.rs"]
mod track_chain_migration_tests;

#[cfg(all(test, tests_sim_movement))]
mod pass_cache_tests {
    use super::*;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::test_interner;
    use crate::sim::occupancy::CellListInsertion;

    #[test]
    fn retained_foot_changes_replay_without_world_rebuild_or_position_reconstruction() {
        let grid = PathGrid::new(5, 5);
        let terrain = ResolvedTerrainGrid::from_cells(
            5,
            5,
            (0..5)
                .flat_map(|y| {
                    (0..5).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y))
                })
                .collect(),
        );
        let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(5, 5);
        let mut entities = EntityStore::new();
        let mut unit = GameEntity::test_default(7, "MTNK", "Americans", 2, 2);
        unit.lifecycle.set_cell_marked_for_test(true);
        entities.insert(unit);
        let interner = test_interner();
        let mut cache = MovementPassCache::default();
        overlays.adjust_foot_neighbor_source(Some(&terrain), (2, 2), true);
        assert_eq!(
            cache
                .blocker_plane(
                    &mut entities,
                    &grid,
                    Some(&terrain),
                    &Default::default(),
                    Some(&overlays),
                    &interner,
                    crate::rules::ruleset::RuleSet::empty_for_test()
                )
                .count_at(1, 1),
            1,
            "do not double-count live Foot positions"
        );
        entities.get_mut(7).unwrap().position.set_rx_for_test(4);
        assert_eq!(
            cache
                .blocker_plane(
                    &mut entities,
                    &grid,
                    Some(&terrain),
                    &Default::default(),
                    Some(&overlays),
                    &interner,
                    crate::rules::ruleset::RuleSet::empty_for_test()
                )
                .count_at(1, 1),
            1,
            "physical flight preserves history"
        );
        overlays.adjust_foot_neighbor_source(Some(&terrain), (2, 2), false);
        overlays.adjust_foot_neighbor_source(Some(&terrain), (3, 2), true);
        let current = cache.blocker_plane(
            &mut entities,
            &grid,
            Some(&terrain),
            &Default::default(),
            Some(&overlays),
            &interner,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        assert_eq!(current.count_at(1, 1), 0);
        assert_eq!(current.count_at(4, 1), 1);
        assert_eq!(cache.blocker_plane_world_rebuilds(), 1);

        for _ in 0..260 {
            overlays.adjust_foot_neighbor_source(Some(&terrain), (3, 2), false);
            overlays.adjust_foot_neighbor_source(Some(&terrain), (2, 2), true);
        }
        let expected = bump_crush::build_blocker_neighbor_counts_with_overlays(
            &entities,
            5,
            5,
            Some(&terrain),
            &Default::default(),
            Some(&overlays),
            &interner,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        assert_eq!(
            cache.blocker_plane(
                &mut entities,
                &grid,
                Some(&terrain),
                &Default::default(),
                Some(&overlays),
                &interner,
                crate::rules::ruleset::RuleSet::empty_for_test()
            ),
            &expected
        );
        assert_eq!(cache.blocker_plane_world_rebuilds(), 1);
    }

    #[test]
    fn the_kept_blocker_plane_follows_a_marked_object_that_starts_dying() {
        let grid = PathGrid::new(5, 5);
        let mut entities = EntityStore::new();
        let mut occupancy = OccupancyGrid::new();
        let mut unit = GameEntity::test_default(7, "MTNK", "Americans", 2, 2);
        unit.lifecycle.set_cell_marked_for_test(true);
        entities.insert(unit);
        occupancy.add(
            2,
            2,
            7,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        let interner = test_interner();
        let mut cache = MovementPassCache::default();

        let before = cache
            .blocker_plane(
                &mut entities,
                &grid,
                None,
                &Default::default(),
                None,
                &interner,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            )
            .clone();
        assert_eq!(
            before.count_at(1, 1),
            1,
            "the marked unit is a neighbour source"
        );

        let again = cache
            .blocker_plane(
                &mut entities,
                &grid,
                None,
                &Default::default(),
                None,
                &interner,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            )
            .clone();
        assert_eq!(again, before);

        entities.get_mut(7).unwrap().death.set_dying_for_test(true);
        let after = cache
            .blocker_plane(
                &mut entities,
                &grid,
                None,
                &Default::default(),
                None,
                &interner,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            )
            .clone();
        assert_eq!(
            after.count_at(1, 1),
            0,
            "a dying object is not a neighbour source"
        );
        assert_ne!(after, before);
        assert_eq!(
            cache.blocker_plane_world_rebuilds(),
            1,
            "only the first use read the whole world"
        );
    }

    #[test]
    fn ore_writes_do_not_rebuild_the_kept_blocker_plane() {
        let grid = PathGrid::new(5, 5);
        let mut entities = EntityStore::new();
        let interner = test_interner();
        let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(5, 5);
        let mut cache = MovementPassCache::default();
        let mut plane = |cache: &mut MovementPassCache,
                         overlays: &crate::sim::overlay_grid::OverlayGrid| {
            cache
                .blocker_plane(
                    &mut entities,
                    &grid,
                    None,
                    &Default::default(),
                    Some(overlays),
                    &interner,
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                )
                .clone()
        };
        let before = plane(&mut cache, &overlays);
        let epoch = overlays.mutation_epoch();
        overlays.place_overlay(2, 2, 102, 5);
        assert_ne!(
            overlays.mutation_epoch(),
            epoch,
            "the ore write is a mutation"
        );
        assert_eq!(plane(&mut cache, &overlays), before);
        assert_eq!(cache.blocker_plane_world_rebuilds(), 1);

        overlays.seed_neighbor_counts_for_tests(3);
        assert_eq!(plane(&mut cache, &overlays).count_at(2, 2), 3);
        assert_eq!(cache.blocker_plane_world_rebuilds(), 1);
    }

    #[test]
    fn the_kept_blocker_plane_equals_a_whole_world_build_after_random_edits() {
        use crate::rules::ini_parser::IniFile;
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]
0=MTNK
[BuildingTypes]
0=GAPOWR
             [MTNK]
Speed=4
[GAPOWR]
Foundation=2x2
",
        ))
        .expect("rules");
        let grid = PathGrid::new(12, 12);
        let mut entities = EntityStore::new();
        let mut cache = MovementPassCache::default();
        for name in ["Americans", "MTNK", "GAPOWR"] {
            crate::sim::intern::test_intern(name);
        }
        let interner = test_interner();
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |bound: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % bound
        };
        for step in 0..800 {
            let id = 1 + next(10);
            let cell = (next(12) as u16, next(12) as u16);
            match next(6) {
                0 => {
                    entities.remove(id);
                }
                1 | 2 => {
                    let building = next(3) == 0;
                    let kind = if building { "GAPOWR" } else { "MTNK" };
                    let mut entity =
                        GameEntity::test_default(id, kind, "Americans", cell.0, cell.1);
                    if building {
                        entity
                            .set_category_for_test(crate::map::entities::EntityCategory::Structure);
                    }
                    entity.lifecycle.set_cell_marked_for_test(true);
                    entities.insert(entity);
                }
                edit => {
                    if let Some(entity) = entities.get_mut(id) {
                        match edit {
                            3 => {
                                entity.position.set_rx_for_test(cell.0);
                                entity.position.set_ry_for_test(cell.1);
                            }
                            4 => entity.death.set_dying_for_test(!entity.death.is_dying()),
                            _ => entity
                                .lifecycle
                                .set_cell_marked_for_test(!entity.lifecycle.cell_marked()),
                        }
                    }
                }
            }
            if step % 3 == 0 {
                let kept = cache
                    .blocker_plane(
                        &mut entities,
                        &grid,
                        None,
                        &Default::default(),
                        None,
                        &interner,
                        &rules,
                    )
                    .clone();
                let built = bump_crush::build_blocker_neighbor_counts_with_overlays(
                    &entities,
                    12,
                    12,
                    None,
                    &Default::default(),
                    None,
                    &interner,
                    &rules,
                );
                assert_eq!(kept, built, "step {step}");
            }
        }
        assert_eq!(cache.blocker_plane_world_rebuilds(), 1);
    }
}
