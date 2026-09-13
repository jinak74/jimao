use crate::util::time::{Duration, Instant};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use super::foot_path::MoverLift;
use super::movement_path::MovePathFailure;
use super::movement_tick::FootPathRequest;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::movement::foot_path::find_path_redirect;
use crate::sim::movement::foot_path::find_path_target_answer;
use crate::sim::movement::foot_path::foot_core_search;
use crate::sim::movement::foot_path::foot_path_threat_coefficient;
use crate::sim::movement::foot_path::foot_search_allows_hierarchy;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::pathfinding::zone_search::PathSearchFailure;
use crate::sim::pathfinding::{BlockerNeighborCounts, PathGrid, search_steps};
use crate::sim::radio::Contacts;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::{EntryFacts, Simulation};

const SEARCHES_PER_PASS: usize = 256;

const REPATH_STEPS_PER_PASS: [u64; 2] = [16384, 32768];

const URGENT_SEARCH_STEPS: u64 = 4096;

const URGENT_LIMIT_FROM: usize = 8;

#[derive(Clone, Copy, Debug)]
struct RepathBounds {

    limit: u64,
    limit_from: usize,

    pass: [u64; 2],
}

impl RepathBounds {

    const PASS: Self = Self {
        limit: URGENT_SEARCH_STEPS,
        limit_from: URGENT_LIMIT_FROM,
        pass: REPATH_STEPS_PER_PASS,
    };

    fn limits(self, repaths: [usize; 2]) -> [u64; 2] {
        let urgent = if repaths[0] >= self.limit_from {
            self.limit
        } else {
            u64::MAX
        };
        [urgent, u64::MAX]
    }
}

const PASS_WINDOW: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PathBatchStats {

    pub waiting: u32,

    pub searched: u32,

    pub answered: u32,

    pub left_out: u32,

    #[serde(default)]
    pub capped: u32,

    pub steps: u64,

    pub urgency2_steps: u64,

    #[serde(default)]
    pub urgency1_steps: u64,

    #[serde(default)]
    pub largest_search: u64,

    pub last_ms: f64,
    pub mean_ms: f64,
    pub peak_ms: f64,

    pub samples: u32,
}

#[derive(Clone, Debug)]
struct PassWindow {
    waiting: u32,
    searched: u32,
    answered: u32,
    capped: u32,
    steps: u64,
    urgency2_steps: u64,
    urgency1_steps: u64,
    largest_search: u64,
    last_ns: u64,
    ns: [u64; PASS_WINDOW],
    next: usize,
    filled: usize,
}

impl Default for PassWindow {
    fn default() -> Self {
        Self {
            waiting: 0,
            searched: 0,
            answered: 0,
            capped: 0,
            steps: 0,
            urgency2_steps: 0,
            urgency1_steps: 0,
            largest_search: 0,
            last_ns: 0,
            ns: [0; PASS_WINDOW],
            next: 0,
            filled: 0,
        }
    }
}

impl PassWindow {
    fn finish(
        &mut self,
        took: Duration,
        waiting: usize,
        searched: usize,
        answered: usize,
        capped: usize,
        steps: u64,
        [urgency2_steps, urgency1_steps]: [u64; 2],
        largest_search: u64,
    ) {
        let cast = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        self.waiting = cast(waiting);
        self.searched = cast(searched);
        self.answered = cast(answered);
        self.capped = cast(capped);
        self.steps = steps;
        self.urgency2_steps = urgency2_steps;
        self.urgency1_steps = urgency1_steps;
        self.largest_search = largest_search;
        self.last_ns = u64::try_from(took.as_nanos()).unwrap_or(u64::MAX);
        self.ns[self.next] = self.last_ns;
        self.next = (self.next + 1) % PASS_WINDOW;
        if self.filled < PASS_WINDOW {
            self.filled += 1;
        }
    }

    fn stats(&self) -> PathBatchStats {
        let ms = |ns: u64| ns as f64 / 1.0e6;
        let window = &self.ns[..self.filled];
        let total_ns: u64 = window.iter().sum();
        PathBatchStats {
            waiting: self.waiting,
            searched: self.searched,
            answered: self.answered,
            left_out: self.waiting.saturating_sub(self.answered),
            capped: self.capped,
            steps: self.steps,
            urgency2_steps: self.urgency2_steps,
            urgency1_steps: self.urgency1_steps,
            largest_search: self.largest_search,
            last_ms: ms(self.last_ns),
            mean_ms: if window.is_empty() {
                0.0
            } else {
                ms(total_ns) / window.len() as f64
            },
            peak_ms: ms(window.iter().max().copied().unwrap_or(0)),
            samples: self.filled as u32,
        }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct PathBatch {

    pending: Vec<(u64, WaitingRequest)>,

    left_out_code2: BTreeMap<u64, u8>,

    #[serde(default)]
    left_out_recursions: BTreeMap<u64, WaitingRequest>,

    next_turn: u64,

    next_repath: [u64; 2],

    #[serde(skip)]
    ready: BTreeMap<u64, ReadySlot>,

    #[serde(skip)]
    entry_facts: EntryFacts,

    /// Ephemeral partition buffers reused each search pass (not part of sim hash).
    #[serde(skip)]
    scratch_repath: [Vec<(u64, WaitingRequest)>; 2],
    #[serde(skip)]
    scratch_others: Vec<(u64, WaitingRequest)>,
    #[serde(skip)]
    scratch_turn: Vec<(u64, WaitingRequest)>,

    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    used: [usize; 2],

    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    answered: Vec<u64>,

    #[serde(skip)]
    stats: PassWindow,
}

impl std::hash::Hash for PathBatch {

    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        (self.pending.len() as u64).hash(hasher);
        for &(id, request) in &self.pending {
            id.hash(hasher);
            request.hash_bytes().hash(hasher);
        }
        if !self.left_out_code2.is_empty() {
            (self.left_out_code2.len() as u64).hash(hasher);
            for (&id, &urgency) in &self.left_out_code2 {
                id.hash(hasher);
                urgency.hash(hasher);
            }
        }
        if !self.left_out_recursions.is_empty() {
            (self.left_out_recursions.len() as u64).hash(hasher);
            for (&id, &request) in &self.left_out_recursions {
                id.hash(hasher);
                request.hash_bytes().hash(hasher);
            }
        }
        if self.next_turn != 0 {
            self.next_turn.hash(hasher);
        }
        if self.next_repath != [0; 2] {
            self.next_repath.hash(hasher);
        }
    }
}

fn take_turn(
    mut pending: Vec<(u64, WaitingRequest)>,
    next: &mut u64,
    limit: usize,
) -> (Vec<(u64, WaitingRequest)>, Vec<(u64, WaitingRequest)>) {
    let split = pending.partition_point(|&(id, _)| id < *next);
    pending.rotate_left(split);
    let left_out = pending.split_off(limit.min(pending.len()));
    if let Some(&(id, _)) = left_out.first() {
        *next = id;
    }
    (pending, left_out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum WaitingRequest {

    NoQueue,

    Code2Ladder { urgency: u8 },

    RetryRecursion,

    StraightReentry { allow_retry: bool },
}

impl WaitingRequest {

    fn repath_turn(self) -> Option<usize> {
        match self {
            Self::Code2Ladder { urgency: 2 } => Some(0),
            Self::Code2Ladder { .. } => Some(1),
            Self::NoQueue | Self::RetryRecursion | Self::StraightReentry { .. } => None,
        }
    }

    fn is_recursion(self) -> bool {
        matches!(self, Self::RetryRecursion | Self::StraightReentry { .. })
    }

    #[cfg(any(test, feature = "test-support"))]
    fn kind(self) -> usize {
        match self {
            Self::NoQueue | Self::RetryRecursion | Self::StraightReentry { .. } => 0,
            Self::Code2Ladder { .. } => 1,
        }
    }

    fn hash_bytes(self) -> [u8; 2] {
        match self {
            Self::NoQueue => [0, 0],
            Self::Code2Ladder { urgency } => [1, urgency],
            Self::RetryRecursion => [2, 0],
            Self::StraightReentry { allow_retry } => [3, u8::from(allow_retry)],
        }
    }
}

fn code2_urgency(&(id, request): &(u64, WaitingRequest)) -> Option<(u64, u8)> {
    match request {
        WaitingRequest::Code2Ladder { urgency } => Some((id, urgency)),
        WaitingRequest::NoQueue
        | WaitingRequest::RetryRecursion
        | WaitingRequest::StraightReentry { .. } => None,
    }
}

fn past_cut(before: &[AtomicU64], budget: u64) -> bool {
    before
        .iter()
        .map(|made| made.load(Ordering::Relaxed))
        .sum::<u64>()
        >= budget
}

enum Turn {

    Searched(Option<BatchedSearch>),

    Capped,

    OverBudget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchEnd {

    Done,

    PastCut,

    AtLimit,
}

#[derive(Clone, Debug, PartialEq)]
struct ReadySlot {

    claimed: bool,

    request: WaitingRequest,

    answer: Option<BatchedSearch>,
}

#[derive(Clone, Debug, PartialEq)]
struct BatchedSearch {
    key: FootSearchKey,
    found: Result<Vec<i32>, MovePathFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FootSearchKey {
    location: (i32, i32, i32),
    start: (u16, u16),
    on_bridge: bool,
    facing: u16,
    goal: (i32, i32, i32),
    urgency: u8,
    category: EntityCategory,
    type_ref: InternedId,
    speed_type: Option<SpeedType>,
    movement_zone: MovementZone,
    crushers: (bool, bool),
    locomotor: Option<LocomotorKind>,
    allow_zone_hierarchy: bool,
    threat_coefficient: u64,
    owner: InternedId,
    veterancy: u16,
    in_playfield: bool,
    mission: MissionId,
    nav_com: Option<NavTargetRef>,
    attack_target: Option<TargetKind>,
    radio_contacts: ContactsKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ContactsKey {
    One(Option<u64>),
    Slots(Contacts),
}

impl ContactsKey {
    fn of(contacts: &Contacts) -> Self {
        if contacts.capacity() == 1 {
            Self::One(contacts.slot(0))
        } else {
            Self::Slots(contacts.clone())
        }
    }
}

pub(super) fn code2_ladder_destination(actor: &GameEntity) -> Option<DriveCoord> {
    let loco = actor.locomotor.as_ref()?;
    match loco.active_kind() {
        LocomotorKind::Walk | LocomotorKind::Mech => Some(
            loco.walk_destination()
                .unwrap_or(super::foot_coordinate::NULL_COORD),
        ),
        LocomotorKind::Drive | LocomotorKind::Ship => {
            Some(super::track_path::track_destination_or_null(actor))
        }
        _ => None,
    }
}

fn no_queue_destination(actor: &GameEntity) -> Option<DriveCoord> {
    let loco = actor.locomotor.as_ref()?;
    match loco.active_kind() {
        LocomotorKind::Walk | LocomotorKind::Mech => loco.walk_destination(),
        LocomotorKind::Drive | LocomotorKind::Ship => super::track_path::track_destination(actor),
        _ => None,
    }
}

fn heads_for_own_cell(
    foot: &GameEntity,
    request: WaitingRequest,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let destination = match request {
        WaitingRequest::Code2Ladder { .. } => code2_ladder_destination(foot),
        WaitingRequest::NoQueue
        | WaitingRequest::RetryRecursion
        | WaitingRequest::StraightReentry { .. } => no_queue_destination(foot),
    };
    destination.is_some_and(|destination| {
        let (start, goal) = super::movement_tick::core_search_cells(foot, destination, terrain);
        start == goal
    })
}

impl Simulation {

    pub fn batch_path_searches(&mut self) {
        batch_path_searches(&mut self.path_batch)
    }
}

pub fn batch_path_searches(
    path_batch_slot: &mut Option<crate::sim::movement::path_batch::PathBatch>,
) {
    path_batch_slot.get_or_insert_with(PathBatch::default);
}

impl Simulation {

    pub(super) fn defer_path_search(
        path_batch: &mut Option<PathBatch>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        overlay_grid: &Option<OverlayGrid>,
        entities: &EntityStore,
        id: u64,
        request: WaitingRequest,
    ) -> bool {
        if overlay_grid.is_none() || resolved_terrain.is_none() {
            return false;
        }
        let Some(batch) = path_batch.as_mut() else {
            return false;
        };
        if let Some(slot) = batch.ready.get_mut(&id)
            && !slot.claimed
        {
            slot.claimed = true;
            return false;
        }
        if entities
            .get(id)
            .is_some_and(|foot| heads_for_own_cell(foot, request, resolved_terrain.as_ref()))
        {
            return false;
        }
        let request = match (request, batch.left_out_code2.get(&id)) {
            (WaitingRequest::Code2Ladder { .. }, Some(&urgency)) => {
                WaitingRequest::Code2Ladder { urgency }
            }
            (WaitingRequest::NoQueue, _) => batch
                .left_out_recursions
                .get(&id)
                .copied()
                .unwrap_or(request),
            _ => request,
        };
        batch.pending.push((id, request));
        true
    }
}

pub(super) fn answered_recursion(
    path_batch: Option<&crate::sim::movement::path_batch::PathBatch>,
    id: u64,
) -> Option<WaitingRequest> {
    path_batch?
        .ready
        .get(&id)
        .filter(|slot| !slot.claimed && slot.request.is_recursion())
        .map(|slot| slot.request)
}

pub(super) fn batched_code2_urgency(
    path_batch: Option<&crate::sim::movement::path_batch::PathBatch>,
    id: u64,
    now: u8,
) -> u8 {
    match path_batch
        .and_then(|batch| batch.ready.get(&id))
        .map(|slot| slot.request)
    {
        Some(WaitingRequest::Code2Ladder { urgency }) => urgency,
        _ => now,
    }
}

pub(super) fn take_batched_search(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    path_batch_slot: &mut Option<crate::sim::movement::path_batch::PathBatch>,
    terrain: Option<&ResolvedTerrainGrid>,
    request: &FootPathRequest,
    goal: DriveCoord,
    rules: &RuleSet,
) -> Option<Result<Vec<i32>, MovePathFailure>> {

    if request.retain_head {
        return None;
    }
    let id = request.entity_id;
    if !path_batch_slot
        .as_ref()?
        .ready
        .get(&id)
        .is_some_and(|slot| slot.answer.is_some())
    {
        return None;
    }
    let key = foot_search_key(
        playfield_bounds,
        entities,
        interner,
        session,
        teams,
        terrain,
        request,
        goal,
        rules,
    )?;
    let batch = path_batch_slot.as_mut()?;
    let slot = batch.ready.get_mut(&id)?;
    if slot.answer.as_ref()?.key != key {
        return None;
    }
    let answer = slot.answer.take()?;
    #[cfg(any(test, feature = "test-support"))]
    {
        batch.used[slot.request.kind()] += 1;
    }
    Some(answer.found)
}

impl Simulation {

    pub(crate) fn answer_batched_path_searches<B: Send>(
        &mut self,
        rules: &RuleSet,
        beside: (usize, impl Fn(&Simulation, usize) -> Option<B> + Sync),
    ) -> Option<Vec<B>> {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::PATHFINDING);
        self.answer_path_searches_within(rules, RepathBounds::PASS, beside)
    }

    fn answer_path_searches_within<B: Send>(
        &mut self,
        rules: &RuleSet,
        bounds: RepathBounds,
        beside: (usize, impl Fn(&Simulation, usize) -> Option<B> + Sync),
    ) -> Option<Vec<B>> {
        let frame = self.session.binary_frame();
        let started = Instant::now();
        let (waiting, searched, repaths, turn) = {
            let Some(batch) = self.path_batch.as_mut() else {
                return None;
            };
            batch.ready.clear();
            #[cfg(any(test, feature = "test-support"))]
            batch.answered.clear();

            batch.left_out_code2.clear();
            batch.left_out_recursions.clear();
            let pending = &mut batch.pending;
            if pending.is_empty() {
                batch
                    .stats
                    .finish(started.elapsed(), 0, 0, 0, 0, 0, [0; 2], 0);
                return None;
            }

            pending.sort_by_key(|&(id, _)| id);
            pending.dedup_by(|later, earlier| {
                if later.0 == earlier.0 {
                    earlier.1 = later.1;
                    true
                } else {
                    false
                }
            });
            let waiting = pending.len();
            for bucket in &mut batch.scratch_repath {
                bucket.clear();
            }
            batch.scratch_others.clear();
            batch.scratch_others.reserve(waiting);
            for entry in pending.drain(..) {
                match entry.1.repath_turn() {
                    Some(turn) => batch.scratch_repath[turn].push(entry),
                    None => batch.scratch_others.push(entry),
                }
            }

            batch.scratch_turn.clear();
            let mut repaths = [0; 2];
            for index in 0..2 {
                let taken = std::mem::take(&mut batch.scratch_repath[index]);
                let (taken, left_out) =
                    take_turn(taken, &mut batch.next_repath[index], SEARCHES_PER_PASS);
                batch
                    .left_out_code2
                    .extend(left_out.iter().filter_map(code2_urgency));
                repaths[index] = taken.len();
                batch.scratch_turn.extend(taken);
            }

            let others = std::mem::take(&mut batch.scratch_others);
            let (others, left_out) = take_turn(others, &mut batch.next_turn, SEARCHES_PER_PASS);
            batch.left_out_recursions = left_out
                .into_iter()
                .filter(|&(_, request)| request.is_recursion())
                .collect();
            batch.scratch_turn.extend(others);
            let turn = std::mem::take(&mut batch.scratch_turn);
            let searched = turn.len();
            (waiting, searched, repaths, turn)
        };
        let (turns, expanded, repaths_made, largest_search, beside) =
            match path_grid_snapshot(&self.path_grid) {
                Some(grid) if self.overlay_grid.is_some() && self.resolved_terrain.is_some() => {
                    self.search_batch(&turn, repaths, bounds, rules, &grid, beside)
                }
                _ => (Vec::new(), 0, [0; 2], 0, None),
            };
        let mut turns = turns.into_iter();
        let batch = self.path_batch.as_mut().expect("batching is on");
        let mut cut = [false; 2];
        let mut capped = 0;
        let mut turn = turn;
        for (id, request) in turn.drain(..) {
            match turns.next().unwrap_or(Turn::Searched(None)) {
                Turn::Searched(answer) => {
                    let slot = ReadySlot {
                        claimed: false,
                        request,
                        answer,
                    };
                    batch.ready.insert(id, slot);
                }

                Turn::Capped => {
                    capped += 1;
                    if let Some(foot) = self.substrate.entities.get_mut(id) {
                        foot.navigation
                            .path_runtime_mut()
                            .start_blocked(frame, rules.general.blockage_path_delay_ticks);
                    }
                }

                Turn::OverBudget => {
                    batch.left_out_code2.extend(code2_urgency(&(id, request)));
                    if let Some(index) = request.repath_turn()
                        && !std::mem::replace(&mut cut[index], true)
                    {
                        batch.next_repath[index] = id;
                    }
                }
            }
        }
        // Keep the drained capacity on the batch for the next pass.
        batch.scratch_turn = turn;
        #[cfg(any(test, feature = "test-support"))]
        {
            batch.answered = batch.ready.keys().copied().collect();
        }
        let answered = batch.ready.len();
        batch.stats.finish(
            started.elapsed(),
            waiting,
            searched,
            answered,
            capped,
            expanded,
            repaths_made,
            largest_search,
        );
        beside
    }

    pub fn path_batch_stats(&self) -> Option<PathBatchStats> {
        path_batch_stats(self.path_batch.as_ref())
    }
}

pub fn path_batch_stats(
    path_batch: Option<&crate::sim::movement::path_batch::PathBatch>,
) -> Option<PathBatchStats> {
    Some(path_batch?.stats.stats())
}

impl Simulation {

    pub fn pending_path_search_actor_ids(&self) -> impl Iterator<Item = u64> + '_ {
        pending_path_search_actor_ids(&self.path_batch)
    }
}

pub fn pending_path_search_actor_ids(
    path_batch_slot: &Option<crate::sim::movement::path_batch::PathBatch>,
) -> impl Iterator<Item = u64> + '_ {
    path_batch_slot
        .iter()
        .flat_map(|batch| batch.pending.iter().map(|&(id, _)| id))
}

pub(super) fn empty_entry_facts(
    entities: &EntityStore,
    path_batch_slot: &mut Option<crate::sim::movement::path_batch::PathBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    chains: bool,
) {
    let (Some(terrain), Some(batch)) = (resolved_terrain, path_batch_slot.as_mut()) else {
        return;
    };
    let cells = terrain.cells().len();
    batch.entry_facts.reset(cells, entities.slot_count());
    if chains {
        batch.entry_facts.reset_chains(cells);
    }
}

pub(super) fn entry_facts(
    path_batch_slot: &Option<crate::sim::movement::path_batch::PathBatch>,
) -> Option<&EntryFacts> {
    Some(&path_batch_slot.as_ref()?.entry_facts)
}

pub(crate) fn finish_batched_path_searches(
    path_batch_slot: &mut Option<crate::sim::movement::path_batch::PathBatch>,
) {
    if let Some(batch) = path_batch_slot.as_mut() {
        batch.ready.clear();
    }
}

impl Simulation {

    fn search_batch<B: Send>(
        &mut self,
        turn: &[(u64, WaitingRequest)],
        repaths: [usize; 2],
        bounds: RepathBounds,
        rules: &RuleSet,
        grid: &PathGrid,
        (beside_len, beside): (usize, impl Fn(&Simulation, usize) -> Option<B> + Sync),
    ) -> (Vec<Turn>, u64, [u64; 2], u64, Option<Vec<B>>) {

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
            true,
        );
        let sim = &*self;
        let counts = sim.movement_pass_cache.current_blocker_plane();
        let facts = entry_facts(&sim.path_batch).expect("batching is on");
        let dummy = sim
            .resolved_terrain
            .as_ref()
            .expect("checked by the caller")
            .shared_cell_dummy();

        #[cfg(any(test, feature = "test-support"))]
        let rng = crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);

        let budgeted = repaths[0] + repaths[1];
        let limits = bounds.limits(repaths);
        let made: Vec<AtomicU64> = (0..budgeted).map(|_| AtomicU64::new(0)).collect();
        let search_one = |index: usize, &(id, request): &(u64, WaitingRequest)| {

            let start = if index < repaths[0] { 0 } else { repaths[0] };
            debug_assert_eq!(
                request.repath_turn(),
                (index < budgeted).then_some(usize::from(index >= repaths[0])),
            );
            let base = search_steps();
            let search = |keep_searching: Option<&dyn Fn(u32) -> bool>| {
                dummy.detached(|| {
                    batched_search(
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
                        sim.path_grid.as_deref(),
                        sim.resolved_terrain.as_ref(),
                        sim.overlay_grid.as_ref(),
                        &sim.ares_firestorm,
                        id,
                        request,
                        rules,
                        grid,
                        counts,
                        Some(facts),
                        keep_searching,
                    )
                })
            };
            if index >= budgeted {
                let answer = search(None);
                return Some((answer, search_steps() - base, SearchEnd::Done));
            }
            let repath = usize::from(index >= repaths[0]);
            let (limit, budget) = (limits[repath], bounds.pass[repath]);
            if past_cut(&made[start..index], budget) {
                return None;
            }
            let end = Cell::new(SearchEnd::Done);
            let answer = search(Some(&|expanded| {
                let made_so_far = search_steps() - base + u64::from(expanded);
                made[index].store(made_so_far, Ordering::Relaxed);
                if past_cut(&made[start..index], budget) {
                    end.set(SearchEnd::PastCut);
                } else if made_so_far >= limit {
                    end.set(SearchEnd::AtLimit);
                }
                end.get() == SearchEnd::Done
            }));
            let steps = search_steps() - base;
            made[index].store(steps, Ordering::Relaxed);
            Some((answer, steps, end.get()))
        };

        let (mut searched, beside) = crate::sim::parallel::map_in_order_then_filter_map_indices(
            turn,
            search_one,
            beside_len,
            |index| beside(sim, index),
        );
        #[cfg(any(test, feature = "test-support"))]
        assert_eq!(
            rng,
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            "batched searches draw no RNG"
        );

        let expanded: u64 = searched.iter().flatten().map(|entry| entry.1).sum();
        let largest = searched.iter().flatten().map(|entry| entry.1).max();

        let mut repaths_made = [0; 2];
        let mut start = 0;
        for ((turn_made, count), budget) in repaths_made.iter_mut().zip(repaths).zip(bounds.pass) {
            let end = start + count;
            *turn_made = made[start..end]
                .iter()
                .map(|made| made.load(Ordering::Relaxed))
                .sum();
            let mut steps = 0;
            for searched in &mut searched[start..end] {
                if steps < budget {
                    let &(_, made, how) = searched
                        .as_ref()
                        .expect("a re-path before the cut was searched");
                    assert_ne!(
                        how,
                        SearchEnd::PastCut,
                        "a re-path before the cut searched to its end or its limit"
                    );
                    steps += made;
                } else {
                    *searched = None;
                }
            }
            start = end;
        }
        let turns = searched
            .into_iter()
            .map(|searched| match searched {
                None => Turn::OverBudget,
                Some((_, _, SearchEnd::AtLimit)) => Turn::Capped,
                Some((answer, ..)) => Turn::Searched(answer),
            })
            .collect();
        (
            turns,
            expanded,
            repaths_made,
            largest.unwrap_or(0),
            Some(beside),
        )
    }
}

fn batched_search(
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
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    request: WaitingRequest,
    rules: &RuleSet,
    grid: &PathGrid,
    counts: &BlockerNeighborCounts,
    facts: Option<&EntryFacts>,
    keep_searching: Option<&dyn Fn(u32) -> bool>,
) -> Option<BatchedSearch> {
    let request = match request {
        WaitingRequest::Code2Ladder { urgency } => {
            code2_ladder_request(playfield_bounds, entities, id, urgency)?
        }
        WaitingRequest::NoQueue
        | WaitingRequest::RetryRecursion
        | WaitingRequest::StraightReentry { .. } => {
            no_queue_request(playfield_bounds, entities, id)?
        }
    };
    let goal = request.destination;
    let answer = find_path_target_answer(
        playfield_bounds,
        playfield_size_height,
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
        zone_grid,
        terrain,
        overlays,
        ares_firestorm,
        id,
        goal,
        rules,
    )
    .ok()??;
    if find_path_redirect(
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
        goal,
        answer,
        rules,
    )
    .ok()?
    .is_some()
    {
        return None;
    }
    let (found, read_own_cell) = foot_core_search(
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
        zone_grid,
        terrain,
        overlays,
        ares_firestorm,
        &request,
        goal,
        rules,
        grid,
        counts,
        MoverLift::Emulated,
        facts,
        keep_searching,
    );
    if read_own_cell
        || matches!(
            found,
            Err(MovePathFailure::MissingGrid
                | MovePathFailure::Search(
                    PathSearchFailure::CellEntryUnavailable(_) | PathSearchFailure::Stopped
                ))
        )
    {
        return None;
    }
    Some(BatchedSearch {
        key: foot_search_key(
            playfield_bounds,
            entities,
            interner,
            session,
            teams,
            terrain,
            &request,
            goal,
            rules,
        )?,
        found,
    })
}

fn no_queue_request(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    id: u64,
) -> Option<FootPathRequest> {
    let destination = no_queue_destination(entities.get(id)?)?;
    FootPathRequest::track(entities, id, destination, 0, playfield_bounds)
}

fn code2_ladder_request(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    id: u64,
    urgency: u8,
) -> Option<FootPathRequest> {
    let actor = entities.get(id)?;
    let destination = code2_ladder_destination(actor)?;
    FootPathRequest::track(entities, id, destination, urgency, playfield_bounds)
}

fn foot_search_key(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    request: &FootPathRequest,
    goal: DriveCoord,
    rules: &RuleSet,
) -> Option<FootSearchKey> {
    let actor = entities.get(request.entity_id)?;
    let snap = request.snapshot();
    let location = super::ground_pose::position_world_coord(&actor.position);
    Some(FootSearchKey {
        location: (location.x, location.y, location.z),
        start: super::movement_tick::core_search_cells(actor, goal, terrain).0,
        on_bridge: actor.on_bridge(),
        facing: actor.body_facing.current(session.binary_frame()),
        goal: (goal.x, goal.y, goal.z),
        urgency: request.urgency,
        category: snap.category,
        type_ref: actor.type_ref(),
        speed_type: snap.speed_type,
        movement_zone: snap.movement_zone,
        crushers: (snap.regular_crusher, snap.omni_crusher),
        locomotor: snap.locomotor_kind,
        allow_zone_hierarchy: foot_search_allows_hierarchy(
            playfield_bounds,
            entities,
            session,
            teams,
            terrain,
            request,
            interner.object_type(actor.type_ref(), rules)?.is_train,
        ),
        threat_coefficient: foot_path_threat_coefficient(entities, teams, request.entity_id).bits(),
        owner: actor.owner(),
        veterancy: actor.veterancy.rank(),
        in_playfield: actor.in_playfield(),
        mission: actor.mission.current(),
        nav_com: actor.navigation.nav_com(),
        attack_target: actor.attack_target.target(),
        radio_contacts: ContactsKey::of(&actor.seldom.radio_contacts),
    })
}

#[cfg(all(test, tests_sim_movement))]
#[path = "path_batch_tests.rs"]
mod tests;
