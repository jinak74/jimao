use super::search_table::SearchTable;
use super::zone_hierarchy::{MarkedZones, ZoneLevelGraph};
use super::zone_map::ZoneId;
use super::zone_search::PathSearchFailure;
use crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::tube_facts::TubeId;
use crate::rules::terrain_rules::LandType;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::overlay_grid::OverlayGrid;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, X87Chop53, X87Ordering, chop_sum_f32, sqrt_approx_square_bits,
};
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy)]
struct PathDescriptor {

    parent: u32,
    height: i16,

    g: f32,
}

impl PathDescriptor {
    const UNVISITED: Self = Self {
        parent: u32::MAX,
        height: 0,
        g: 0.0,
    };
}

type ClosedLayer = SearchTable<PathDescriptor>;

type OpenList = crate::util::native_heap::NativeHeap<AStarNode>;
const OPEN_LIST_SIZE: usize = usize::MAX;

struct PathfindWorkspace {
    ground: ClosedLayer,
    bridge: ClosedLayer,
    open: OpenList,
}

impl Default for PathfindWorkspace {
    fn default() -> Self {
        Self {
            ground: ClosedLayer::default(),
            bridge: ClosedLayer::default(),
            open: OpenList::new(OPEN_LIST_SIZE),
        }
    }
}

impl PathfindWorkspace {
    fn reset(&mut self, total_cells: usize) {
        self.ground.begin(total_cells, PathDescriptor::UNVISITED);
        self.bridge.begin(total_cells, PathDescriptor::UNVISITED);
        self.open.clear();
    }
}

thread_local! {

    static PATHFIND_WORKSPACE: RefCell<PathfindWorkspace> =
        RefCell::new(PathfindWorkspace::default());
}

fn with_pathfind_workspace<R>(
    total_cells: usize,
    body: impl FnOnce(&mut PathfindWorkspace) -> R,
) -> R {
    PATHFIND_WORKSPACE.with(|cell| {
        let mut ws = cell
            .try_borrow_mut()
            .expect("PATHFIND_WORKSPACE re-entered — A* is not allowed to call A* recursively");
        ws.reset(total_cells);
        body(&mut ws)
    })
}

thread_local! {

    static SEARCH_STEPS: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn search_steps() -> u64 {
    SEARCH_STEPS.with(Cell::get)
}

const PROGRESS_STRIDE: u32 = 1024;

pub(crate) const MAX_SEARCH_NODES: u32 = 0xFFF7;

const REFUSED_EXPANSION_COUNT: u32 = 10_000;

const CODE2_MULT_CLEARING: i32 = 1;
const CODE2_MULT_JAM: i32 = 4;
const CODE2_MULT_ROUTE_AROUND: i32 = 1000;

pub(crate) const CODE2_CHAIN_MAX_HOPS: usize = 10;

pub(crate) fn code2_multiplier<E>(
    urgency: u8,
    chain_jams: impl FnOnce() -> Result<bool, E>,
) -> Result<i32, E> {
    Ok(match urgency {
        0 if chain_jams()? => CODE2_MULT_JAM,
        0 => CODE2_MULT_CLEARING,
        2 => CODE2_MULT_ROUTE_AROUND,
        _ => CODE2_MULT_JAM,
    })
}

const SEARCH_MARKER_COST_MULTIPLIER: i32 = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchMarkerOverlay {

    cells: Vec<u32>,
}

impl SearchMarkerOverlay {
    pub fn new() -> Self {
        Self::default()
    }

    fn key(cell: (u16, u16)) -> u32 {
        u32::from(cell.0) << 16 | u32::from(cell.1)
    }

    pub fn toggle(&mut self, cell: (u16, u16)) {
        match self.cells.binary_search(&Self::key(cell)) {
            Ok(at) => {
                self.cells.remove(at);
            }
            Err(at) => self.cells.insert(at, Self::key(cell)),
        }
    }

    pub fn contains(&self, cell: (u16, u16)) -> bool {
        let key = Self::key(cell);
        match (self.cells.first(), self.cells.last()) {
            (Some(&first), Some(&last)) if (first..=last).contains(&key) => {
                self.cells.binary_search(&key).is_ok()
            }
            _ => false,
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlockerNeighborCounts {
    width: u16,
    height: u16,
    counts: Vec<u8>,
}

impl BlockerNeighborCounts {
    pub(crate) fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            counts: vec![0; width as usize * height as usize],
        }
    }

    pub(crate) fn from_retained_wall_plane(
        width: u16,
        height: u16,
        counts: &crate::util::synced::ChunkedVec<u8>,
    ) -> Self {
        assert_eq!(
            counts.len(),
            usize::from(width) * usize::from(height),
            "retained wall-neighbor plane must match pathfinding dimensions"
        );
        Self {
            width,
            height,
            counts: counts.to_vec(),
        }
    }

    pub(crate) fn apply_retained_delta(&mut self, index: usize, delta: u8) {
        self.counts[index] = self.counts[index].wrapping_add(delta);
    }

    pub(crate) fn apply_retained_difference(
        &mut self,
        kept: &mut [u8],
        now: &crate::util::synced::ChunkedVec<u8>,
    ) {
        assert_eq!(
            (kept.len(), now.len()),
            (self.counts.len(), self.counts.len()),
            "retained wall-neighbor plane must match pathfinding dimensions"
        );
        for ((count, kept), &now) in self.counts.iter_mut().zip(kept.iter_mut()).zip(now.iter()) {
            *count = count.wrapping_add(now.wrapping_sub(*kept));
            *kept = now;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_count(&mut self, x: u16, y: u16, count: u8) {
        if x < self.width && y < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            self.counts[idx] = count;
        }
    }

    pub(crate) fn add_single_cell_neighbor_source(&mut self, x: u16, y: u16) {
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                self.increment_i32(x as i32 + dx, y as i32 + dy);
            }
        }
    }

    pub(crate) fn remove_single_cell_neighbor_source(&mut self, x: u16, y: u16) {
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                self.decrement_i32(x as i32 + dx, y as i32 + dy);
            }
        }
    }

    pub(crate) fn add_building_expanded_foundation(
        &mut self,
        origin_x: u16,
        origin_y: u16,
        width: u16,
        height: u16,
    ) {
        let min_x = origin_x as i32 - 1;
        let min_y = origin_y as i32 - 1;
        let max_x = origin_x as i32 + width as i32;
        let max_y = origin_y as i32 + height as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                self.increment_i32(x, y);
            }
        }
    }

    pub(crate) fn remove_building_expanded_foundation(
        &mut self,
        origin_x: u16,
        origin_y: u16,
        width: u16,
        height: u16,
    ) {
        let min_x = origin_x as i32 - 1;
        let min_y = origin_y as i32 - 1;
        let max_x = origin_x as i32 + width as i32;
        let max_y = origin_y as i32 + height as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                self.decrement_i32(x, y);
            }
        }
    }

    fn increment_i32(&mut self, x: i32, y: i32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = y as usize * self.width as usize + x as usize;
        self.counts[idx] = self.counts[idx].wrapping_add(1);
    }

    fn decrement_i32(&mut self, x: i32, y: i32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = y as usize * self.width as usize + x as usize;
        self.counts[idx] = self.counts[idx].wrapping_sub(1);
    }

    pub(crate) fn count_at(&self, x: u16, y: u16) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        self.counts[y as usize * self.width as usize + x as usize]
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct HierarchyGate<'a> {
    pub level0_zones: &'a ZoneLevelGraph,
    pub marked_level0: &'a MarkedZones,
    pub blocker_neighbor_counts: &'a BlockerNeighborCounts,

    pub level0_route: &'a [ZoneId],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RouteProgress {
    pub index: usize,
    pub cell: (u16, u16),
}

impl HierarchyGate<'_> {
    fn allows(&self, x: u16, y: u16) -> bool {
        let zone = self.level0_zones.zone_at(x, y);
        self.marked_level0.contains(&zone) || self.blocker_neighbor_counts.count_at(x, y) != 0
    }

    fn advance(&self, progress: &mut RouteProgress, cell: (u16, u16)) {
        let next = self.level0_route.get(progress.index + 1);
        if next == Some(&self.level0_zones.zone_at(cell.0, cell.1)) {
            *progress = RouteProgress {
                index: progress.index + 1,
                cell,
            };
        }
    }
}

const DIR_TIEBREAK: [f32; 8] = [
    f32::from_bits(0x3a83_126f),
    f32::from_bits(0x3ba3_d70a),
    f32::from_bits(0x3b03_126f),
    f32::from_bits(0x3bc4_9ba6),
    f32::from_bits(0x3b44_9ba6),
    f32::from_bits(0x3be5_6042),
    f32::from_bits(0x3b83_126f),
    f32::from_bits(0x3c03_126f),
];

const CLOSED_RETRY_MARGIN: NativeF64Bits = NativeF64Bits::from_bits(0x3ff0_24dd_2f1a_9fbe);

fn compass_edge_cost(cost: i32, direction: usize) -> f32 {
    chop_sum_f32(cost as f32, DIR_TIEBREAK[direction])
}

fn node_costs(parent_g: f32, edge: f32, cell: (u16, u16), goal: (u16, u16)) -> (f32, f32) {
    let g = chop_sum_f32(edge, parent_g);
    (g, chop_sum_f32(heuristic(cell, goal), g))
}

fn cheaper(a: &AStarNode, b: &AStarNode) -> bool {
    a.f_cost < b.f_cost
}

fn closed_candidate_retried(stored_g: f32, current_g: f32) -> bool {
    let load = |value: f32| {
        X87Chop53::load_f32(NativeF32Bits::from_bits(value.to_bits())).expect("finite g")
    };
    let margin = X87Chop53::load_f64(CLOSED_RETRY_MARGIN).expect("finite margin");
    X87Chop53::compare(load(stored_g), X87Chop53::add(load(current_g), margin)) != X87Ordering::Less
}

fn offer_child(held: &mut Option<AStarNode>, open: &mut OpenList, child: AStarNode) {
    match held {
        Some(best) if child.f_cost < best.f_cost => {
            open.push(std::mem::replace(best, child), cheaper);
        }
        Some(_) => {
            open.push(child, cheaper);
        }
        None => *held = Some(child),
    }
}

fn next_node(held: Option<AStarNode>, open: &mut OpenList) -> Option<AStarNode> {
    match held {
        Some(best) => match open.first() {
            Some(root) if root.f_cost <= best.f_cost => Some(open.replace_first(best, cheaper)),
            _ => Some(best),
        },
        None => open.pop(cheaper),
    }
}

const BRIDGE_HEIGHT_THRESHOLD: u16 = 2;

const CAME_FROM_BRIDGE: u32 = 1 << 20;

fn is_at_bridge_level(path_height: i16, cell: &PathCell) -> bool {
    selects_bridge_list(
        path_height,
        (cell.has_structural_bridge(), cell.signed_level()),
    )
}

fn selects_bridge_list(path_height: i16, (structural, level): (bool, i16)) -> bool {
    structural && path_height.abs_diff(level) >= BRIDGE_HEIGHT_THRESHOLD
}

fn initial_search_heights(
    start: &PathCell,
    start_layer: MovementLayer,
    goal: &PathCell,
    corrected_decks: [Option<i16>; 2],
) -> (i16, i16) {
    (
        if start_layer == MovementLayer::Bridge {
            corrected_decks[0].unwrap_or_else(|| start.signed_level() + 4)
        } else {
            start.signed_level()
        },
        if goal.has_structural_bridge() {
            corrected_decks[1].unwrap_or_else(|| goal.signed_level() + 4)
        } else {
            goal.signed_level()
        },
    )
}

fn blocked_goal_height_matches(current: i16, goal: i16) -> bool {
    current.abs_diff(goal) <= 1
}

pub(crate) fn compute_node_height(
    parent_height: i16,
    parent_cell: Option<&PathCell>,
    neighbor_cell: &PathCell,
    corrected_decks: [Option<i16>; 2],
) -> i16 {
    let Some(parent_cell) = parent_cell else {
        return parent_height;
    };
    let ground = neighbor_cell.signed_level();
    if !neighbor_cell.has_structural_bridge() {
        return ground;
    }
    let deck_height = corrected_decks[1].unwrap_or(ground + 4);
    let source_is_deck = parent_cell.has_structural_bridge()
        && parent_height == corrected_decks[0].unwrap_or_else(|| parent_cell.signed_level() + 4);
    let use_deck = if corrected_decks[1].is_some() {
        parent_height == deck_height && (!parent_cell.has_structural_bridge() || source_is_deck)
    } else if parent_cell.has_structural_bridge() {
        source_is_deck
    } else {
        (2..=4).contains(&(parent_height - ground))
    };
    if use_deck { deck_height } else { ground }
}

fn encode_from(cell_idx: usize, on_bridge: bool) -> u32 {
    debug_assert!(cell_idx < CAME_FROM_BRIDGE as usize);
    cell_idx as u32 | if on_bridge { CAME_FROM_BRIDGE } else { 0 }
}

fn decode_from(value: u32) -> (usize, bool) {
    (
        (value & !CAME_FROM_BRIDGE) as usize,
        value & CAME_FROM_BRIDGE != 0,
    )
}

fn search_cell_allocated(terrain: Option<&ResolvedTerrainGrid>, coord: (u16, u16)) -> bool {
    terrain.is_none_or(|terrain| {
        terrain
            .native_fixed_cell_index(coord.0 as i16, coord.1 as i16)
            .is_some()
    })
}

#[inline(always)]
fn neighbour_test(
    grid: &PathGrid,
    ground: &ClosedLayer,
    bridge: &ClosedLayer,
    cell: (u16, u16),
    direction: usize,
    height: i16,
    goal: (u16, u16),
    terrain: Option<&ResolvedTerrainGrid>,
) -> (bool, bool) {
    let (dx, dy) = DIRECTION_DELTAS[direction];
    let (x, y) = (i32::from(cell.0) + dx, i32::from(cell.1) + dy);
    let width = i32::from(grid.width());
    let inside = (x >= 0) & (y >= 0) & (x < width) & (y < i32::from(grid.height()));

    let index = if inside {
        y * width + x
    } else {
        i32::from(cell.1) * width + i32::from(cell.0)
    } as usize;

    let ground_closed = ground.contains(index);
    let bridge_closed = bridge.contains(index);
    let use_bridge = grid.selects_bridge_list_at(
        index,
        height,
        if inside { terrain } else { None },
        (x as u16, y as u16),
    );
    let closed = if use_bridge {
        bridge_closed
    } else {
        ground_closed
    };
    let is_goal = (x, y) == (i32::from(goal.0), i32::from(goal.1));
    (inside & (!closed | is_goal), use_bridge)
}

#[inline(always)]
fn expansion_neighbours(
    grid: &PathGrid,
    ground: &ClosedLayer,
    bridge: &ClosedLayer,
    cell: (u16, u16),
    height: i16,
    goal: (u16, u16),
    terrain: Option<&ResolvedTerrainGrid>,
) -> (u8, u8) {
    let mut asked = 0;
    let mut bridge_lists = 0;
    for direction in 0..DIRECTION_DELTAS.len() {
        let (ask, use_bridge) =
            neighbour_test(grid, ground, bridge, cell, direction, height, goal, terrain);
        asked |= u8::from(ask) << direction;
        bridge_lists |= u8::from(use_bridge) << direction;
    }
    (asked, bridge_lists)
}

pub struct AStarOptions<'a> {

    pub foot_entry: &'a dyn SearchFootEntry,

    pub marker_overlay: Option<&'a SearchMarkerOverlay>,

    pub urgency: u8,

    pub(crate) hierarchy_gate: Option<HierarchyGate<'a>>,

    pub resolved_terrain: Option<&'a ResolvedTerrainGrid>,
}

impl<'a> AStarOptions<'a> {

    pub fn new(foot_entry: &'a dyn SearchFootEntry) -> Self {
        Self {
            foot_entry,
            marker_overlay: None,
            urgency: 0,
            hierarchy_gate: None,
            resolved_terrain: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEntryCandidate {
    CopiedCoord((u16, u16)),
    RetainedNativeCell(crate::map::cell_index::NativeCellIdentity),
}

#[derive(Debug, Clone, Copy)]
pub struct SearchEntryQuery {
    pub from: Option<(u16, u16)>,
    pub candidate: SearchEntryCandidate,
    pub direction: i32,
    pub path_height: i32,
}

#[derive(Clone, Copy)]
pub struct TrainSearchPose {
    pub facing_octant: u8,
    pub level: i32,
}

pub trait SearchFootEntry {

    fn train_pose(&self) -> Option<TrainSearchPose> {
        None
    }

    fn classify(&self, query: SearchEntryQuery) -> Result<u8, String>;

    fn finishing_threat_coefficient(
        &self,
    ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
        Err("Foot finishing coefficient is unavailable".into())
    }
    fn finishing_house_threat(&self, _coord: (i16, i16)) -> Result<i32, String> {
        Err("Foot finishing House threat state is unavailable".into())
    }

    fn hierarchy_house_threat(&self, _padded_index: i32) -> Result<i32, String> {
        Err("Foot hierarchy House threat state is unavailable".into())
    }

    fn code2_chain_jams(&self, _cell: (u16, u16), _layer: MovementLayer) -> Result<bool, String> {
        Err("Foot code-2 chain is unavailable".into())
    }

    fn prepare_search_markers(&self) -> Result<Option<(u8, &SearchMarkerOverlay)>, String> {
        Ok(None)
    }
    fn prepared_search_markers(&self) -> Option<&SearchMarkerOverlay> {
        None
    }

    fn is_passive_unit(&self) -> bool {
        false
    }

    fn keeps_searching(&self, _expanded: u32) -> bool {
        true
    }
}

#[derive(Clone, Copy)]
pub struct MoverSearchFacts<'a> {
    pub urgency: u8,
    pub foot_entry: &'a dyn SearchFootEntry,
}

fn closed_path_descriptor(
    ground: &ClosedLayer,
    bridge: &ClosedLayer,
    index: usize,
    on_bridge: bool,
) -> PathDescriptor {
    if on_bridge {
        bridge.get(index)
    } else {
        ground.get(index)
    }
    .expect("path reconstruction reached a cell this search never closed")
}

fn reconstruct_path_dual(
    ground: &ClosedLayer,
    bridge: &ClosedLayer,
    start_idx: usize,
    start_on_bridge: bool,
    goal_idx: usize,
    goal_on_bridge: bool,
    width: usize,
) -> Vec<LayeredPathStep> {
    let mut steps = 0usize;
    let mut current_idx = goal_idx;
    let mut current_bridge = goal_on_bridge;
    loop {
        steps += 1;
        if current_idx == start_idx && current_bridge == start_on_bridge {
            break;
        }
        let descriptor = closed_path_descriptor(ground, bridge, current_idx, current_bridge);
        let encoded = descriptor.parent;
        debug_assert_ne!(
            encoded,
            u32::MAX,
            "reconstruct_path_dual: hit unvisited cell at idx={} bridge={}",
            current_idx,
            current_bridge
        );
        let (parent_idx, parent_bridge) = decode_from(encoded);
        current_idx = parent_idx;
        current_bridge = parent_bridge;
    }

    let mut path = Vec::with_capacity(steps);
    current_idx = goal_idx;
    current_bridge = goal_on_bridge;
    loop {
        let x = (current_idx % width) as u16;
        let y = (current_idx / width) as u16;
        let layer = if current_bridge {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let descriptor = closed_path_descriptor(ground, bridge, current_idx, current_bridge);
        path.push(LayeredPathStep {
            rx: x,
            ry: y,
            layer,
            path_height: descriptor.height,
        });

        if current_idx == start_idx && current_bridge == start_on_bridge {
            break;
        }

        let encoded = descriptor.parent;
        debug_assert_ne!(
            encoded,
            u32::MAX,
            "reconstruct_path_dual: hit unvisited cell at idx={} bridge={}",
            current_idx,
            current_bridge
        );
        let (parent_idx, parent_bridge) = decode_from(encoded);
        current_idx = parent_idx;
        current_bridge = parent_bridge;
    }

    path.reverse();
    path
}

pub fn astar_search(
    grid: &PathGrid,
    requested_start: (u16, u16),
    start_layer: MovementLayer,
    requested_goal: (u16, u16),
    options: &AStarOptions<'_>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    astar_search_along_route(
        grid,
        requested_start,
        start_layer,
        requested_goal,
        options,
        None,
    )
}

fn astar_search_along_route(
    grid: &PathGrid,
    requested_start: (u16, u16),
    start_layer: MovementLayer,
    requested_goal: (u16, u16),
    options: &AStarOptions<'_>,
    mut progress: Option<&mut RouteProgress>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {

    let resolve_endpoint = |coord: (u16, u16)| {
        let (x, y) = match options.resolved_terrain {
            Some(terrain) => {
                let index = terrain.native_fixed_cell_index(coord.0 as i16, coord.1 as i16)?;
                let (x, y) = terrain
                    .native_cell_coord(crate::map::cell_index::NativeCellIdentity::Real(index));
                (x as u16, y as u16)
            }
            None => coord,
        };
        grid.cell(x, y).map(|cell| ((x, y), cell))
    };
    let (start, start_cell) =
        resolve_endpoint(requested_start).ok_or(PathSearchFailure::CellSearchExhausted)?;
    let (goal, goal_cell) =
        resolve_endpoint(requested_goal).ok_or(PathSearchFailure::CellSearchExhausted)?;

    let corrected_deck = |coord, cell: &PathCell| {
        if !cell.has_structural_bridge() {
            return None;
        }
        options
            .resolved_terrain?
            .corrected_high_bridge_deck_level(coord)
    };
    let start_deck = corrected_deck(start, start_cell);
    let (mut start_height, goal_height) = initial_search_heights(
        start_cell,
        start_layer,
        goal_cell,
        [start_deck, corrected_deck(goal, goal_cell)],
    );

    let train = options.foot_entry.train_pose();
    let train_on_rail = start_cell.has_structural_bridge()
        && train.is_some_and(|pose| pose.level.abs_diff(i32::from(start_height)) > 2);
    if train_on_rail {
        start_height = start_deck.unwrap_or(start_height + 4);
    }
    if options.hierarchy_gate.is_some()
        && let Some(progress) = progress.as_deref_mut()
    {
        *progress = RouteProgress {
            index: 0,
            cell: requested_start,
        };
    }

    if requested_start == requested_goal && start_height == goal_height {
        return Err(PathSearchFailure::CellSearchExhausted);
    }

    let prepared = options
        .foot_entry
        .prepare_search_markers()
        .map_err(PathSearchFailure::CellEntryUnavailable)?;
    let (urgency, marker_overlay) = match prepared {
        Some((urgency, overlay)) => (urgency, Some(overlay)),
        None => (options.urgency, options.marker_overlay),
    };

    let w = grid.width() as usize;
    let h = grid.height() as usize;
    let total_cells = w * h;

    let mut expanded: u32 = 0;

    let found = with_pathfind_workspace(total_cells, |ws| {
        let PathfindWorkspace {
            ref mut ground,
            ref mut bridge,
            ref mut open,
        } = *ws;

        let start_idx = start.1 as usize * w + start.0 as usize;

        let start_on_bridge = if start_deck.is_some() {
            start_layer == MovementLayer::Bridge || train_on_rail
        } else {
            start_height > start_cell.signed_level()
        };

        let start_descriptor = PathDescriptor {
            parent: u32::MAX,
            height: compute_node_height(start_height, None, start_cell, [None; 2]),
            g: 0.0,
        };
        if start_on_bridge {
            bridge.set(start_idx, start_descriptor);
        } else {
            ground.set(start_idx, start_descriptor);
        }

        if let Some(train) = train {
            for (direction, (dx, dy)) in DIRECTION_DELTAS.iter().enumerate() {
                if !(3..=5).contains(&train.facing_octant.abs_diff(direction as u8)) {
                    continue;
                }
                let neighbour = (
                    start.0.wrapping_add_signed(*dx as i16),
                    start.1.wrapping_add_signed(*dy as i16),
                );
                if let Some(((x, y), cell)) = resolve_endpoint(neighbour) {
                    let layer = if start_height > cell.signed_level() + 1 {
                        &mut *bridge
                    } else {
                        &mut *ground
                    };
                    layer.set(
                        usize::from(y) * w + usize::from(x),
                        PathDescriptor::UNVISITED,
                    );
                }
            }
        }

        let mut current = AStarNode {
            f_cost: heuristic(start, requested_goal),
            g_cost: 0.0,
            x: start.0,
            y: start.1,
            height: start_descriptor.height,
            on_bridge: start_on_bridge,
        };

        let passive_unit = options.foot_entry.is_passive_unit();

        let interior_cells = options
            .resolved_terrain
            .and_then(ResolvedTerrainGrid::interior_cells);

        let tail = 'search: loop {
            let cx = current.x;
            let cy = current.y;
            let c_idx = cy as usize * w + cx as usize;
            let cur_cell = grid.cell(cx, cy).unwrap_or(&DEFAULT_BLOCKED_CELL);

            let on_bridge = current.on_bridge;

            if expanded >= MAX_SEARCH_NODES {
                log::warn!(
                    "A* search exhausted {} nodes without finding path from ({},{}) to ({},{})",
                    MAX_SEARCH_NODES,
                    start.0,
                    start.1,
                    goal.0,
                    goal.1,
                );
                return Err(PathSearchFailure::CellSearchExhausted);
            }

            if (cx, cy) == goal && current.height == goal_height {
                break 'search current;
            }

            let mut held = None;

            let (mut asked, bridge_lists) = expansion_neighbours(
                grid,
                ground,
                bridge,
                (cx, cy),
                current.height,
                goal,
                options.resolved_terrain,
            );
            let interior = interior_cells.is_some_and(|cells| cells.contains((cx, cy)));
            let compass = std::iter::from_fn(|| {
                if asked == 0 {
                    return None;
                }
                let dir = asked.trailing_zeros() as usize;
                asked &= asked - 1;
                let (dx, dy) = DIRECTION_DELTAS[dir];
                let coord = ((i32::from(cx) + dx) as u16, (i32::from(cy) + dy) as u16);
                Some((dir, coord, bridge_lists >> dir & 1 != 0))
            });

            let tube = options
                .resolved_terrain
                .and_then(|terrain| terrain.tube_at_cell(cx, cy))
                .and_then(|tube| resolve_endpoint(tube.exit))
                .map(|(coord, cell)| (8, coord, is_at_bridge_level(current.height, cell)));
            for (dir_index, (nx, ny), neighbor_use_bridge) in compass.chain(tube) {
                debug_assert!(
                    dir_index == 8
                        || neighbour_test(
                            grid,
                            ground,
                            bridge,
                            (cx, cy),
                            dir_index,
                            current.height,
                            goal,
                            options.resolved_terrain,
                        ) == (true, neighbor_use_bridge),
                    "an earlier neighbour changed the test of direction {dir_index}"
                );
                let n_idx = ny as usize * w + nx as usize;
                let layer = if neighbor_use_bridge {
                    &*bridge
                } else {
                    &*ground
                };
                let is_goal = (nx, ny) == goal;

                let closed = if is_goal || dir_index == 8 {
                    layer.get(n_idx)
                } else {
                    None
                };
                debug_assert!(
                    !interior || search_cell_allocated(options.resolved_terrain, (nx, ny)),
                    "an interior cell's neighbour ({nx},{ny}) is allocated"
                );
                if !interior && !search_cell_allocated(options.resolved_terrain, (nx, ny)) {
                    continue;
                }
                let neighbor_cell = grid.cell(nx, ny).unwrap_or(&DEFAULT_BLOCKED_CELL);

                let neighbor_height = compute_node_height(
                    current.height,
                    Some(cur_cell),
                    neighbor_cell,
                    [
                        corrected_deck((cx, cy), cur_cell),
                        corrected_deck((nx, ny), neighbor_cell),
                    ],
                );

                if let Some(gate) = options.hierarchy_gate
                    && !neighbor_use_bridge
                    && !gate.allows(nx, ny)
                {
                    continue;
                }

                if closed.is_some_and(|descriptor| {
                    !closed_candidate_retried(descriptor.g, current.g_cost)
                }) {
                    continue;
                }

                let cost_class = options
                    .foot_entry
                    .classify(SearchEntryQuery {
                        from: Some((cx, cy)),
                        candidate: SearchEntryCandidate::CopiedCoord((nx, ny)),
                        direction: dir_index as i32,
                        path_height: i32::from(current.height),
                    })
                    .map_err(PathSearchFailure::CellEntryUnavailable)?;
                if cost_class >= 7 {

                    if (nx, ny) == goal
                        && !passive_unit
                        && blocked_goal_height_matches(current.height, goal_height)
                    {
                        if c_idx == start_idx && on_bridge == start_on_bridge {
                            return Err(PathSearchFailure::CellSearchExhausted);
                        }
                        break 'search current;
                    }
                    continue;
                }
                if closed.is_some() {
                    continue;
                }

                let edge = if dir_index == 8 {

                    f32::from(cx.abs_diff(nx).max(cy.abs_diff(ny)))
                } else {

                    let cost_class = if train.is_some() { 0 } else { cost_class };

                    let mut cost = CLASS_BASE[usize::from(cost_class)];

                    if cost_class == 2 {
                        let list = if neighbor_use_bridge {
                            MovementLayer::Bridge
                        } else {
                            MovementLayer::Ground
                        };
                        cost *= code2_multiplier(urgency, || {
                            options.foot_entry.code2_chain_jams((nx, ny), list)
                        })
                        .map_err(PathSearchFailure::CellEntryUnavailable)?;
                    }

                    cost = apply_search_marker_cost(cost, marker_overlay, (nx, ny));
                    compass_edge_cost(cost, dir_index)
                };
                let (g_cost, f_cost) = node_costs(current.g_cost, edge, (nx, ny), requested_goal);

                let layer = if neighbor_use_bridge {
                    &mut *bridge
                } else {
                    &mut *ground
                };
                layer.set(
                    n_idx,
                    PathDescriptor {
                        parent: encode_from(c_idx, on_bridge),
                        height: neighbor_height,
                        g: g_cost,
                    },
                );
                offer_child(
                    &mut held,
                    open,
                    AStarNode {
                        f_cost,
                        g_cost,
                        x: nx,
                        y: ny,
                        height: neighbor_height,
                        on_bridge: neighbor_use_bridge,
                    },
                );
                if let (Some(gate), Some(progress)) =
                    (options.hierarchy_gate, progress.as_deref_mut())
                {
                    gate.advance(progress, (nx, ny));
                }
            }

            expanded += 1;
            if expanded.is_multiple_of(PROGRESS_STRIDE)
                && !options.foot_entry.keeps_searching(expanded)
            {
                return Err(PathSearchFailure::Stopped);
            }
            current = next_node(held, open).ok_or(PathSearchFailure::CellSearchExhausted)?;
        };

        if expanded == REFUSED_EXPANSION_COUNT || expanded == 0 {
            return Err(PathSearchFailure::CellSearchExhausted);
        }

        Ok(reconstruct_path_dual(
            ground,
            bridge,
            start_idx,
            start_on_bridge,
            tail.y as usize * w + tail.x as usize,
            tail.on_bridge,
            w,
        ))
    });
    SEARCH_STEPS.with(|steps| steps.set(steps.get() + u64::from(expanded)));
    found
}

const CLASS_BASE: [i32; 8] = [1, 1000, 1, 1, 60, 20, 8, 10_000];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathCell {
    pub ground_walkable: bool,
    pub bridge_walkable: bool,

    pub bridge_structural: bool,
    pub bridge_marker_0x80: bool,
    pub transition: bool,
    pub ground_level: u8,
    pub bridge_deck_level: u8,

    pub slope_type: u8,

    pub tube_index: Option<TubeId>,

    pub low_bridge_tube_cell: bool,
}

#[cfg(test)]
pub const INFANTRY_SUBCELL_MASK: u8 = 0x1C;

#[cfg(test)]
fn terrain_object_blocks_infantry(cell_bits: u8) -> bool {
    cell_bits & INFANTRY_SUBCELL_MASK == INFANTRY_SUBCELL_MASK
}

impl PathCell {
    pub fn bridge_deck_level_if_any(&self) -> Option<u8> {
        self.bridge_walkable.then_some(self.bridge_deck_level)
    }

    pub fn has_structural_bridge(&self) -> bool {
        self.bridge_structural
    }

    pub fn signed_level(&self) -> i16 {
        self.ground_level as i8 as i16
    }

    #[cfg(test)]
    pub fn effective_cell_z_for_layer(&self, layer: MovementLayer) -> u8 {
        match layer {
            MovementLayer::Bridge => self.bridge_deck_level_if_any().unwrap_or(self.ground_level),
            MovementLayer::Ground | MovementLayer::Air | MovementLayer::Underground => {
                self.ground_level
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
const DEFAULT_WALKABLE_CELL: PathCell = PathCell {
    ground_walkable: true,
    bridge_walkable: false,
    bridge_structural: false,
    bridge_marker_0x80: false,
    transition: false,
    ground_level: 0,
    bridge_deck_level: 0,
    slope_type: 0,
    tube_index: None,
    low_bridge_tube_cell: false,
};

const DEFAULT_BLOCKED_CELL: PathCell = PathCell {
    ground_walkable: false,
    bridge_walkable: false,
    bridge_structural: false,
    bridge_marker_0x80: false,
    transition: false,
    ground_level: 0,
    bridge_deck_level: 0,
    slope_type: 0,
    tube_index: None,
    low_bridge_tube_cell: false,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathGrid {
    cells: Vec<PathCell>,
    width: u16,
    height: u16,

    terrain_object_cell_bits: Vec<u8>,

    ground_walkable_without_terrain_object: Vec<bool>,

    ground_levels: Vec<u8>,

    bridge_structural: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayeredPathStep {
    pub rx: u16,
    pub ry: u16,
    pub layer: MovementLayer,

    path_height: i16,
}

impl LayeredPathStep {

    pub fn path_height(self) -> i16 {
        self.path_height
    }
}

fn project_terrain_path_cell(
    cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
    overlays: Option<&OverlayGrid>,
) -> (PathCell, u8, bool) {
    let bridge_structural = cell.bridge_facts.has_structural_bridge()
        || (cell.has_bridge_deck
            && !cell.bridge_layer.as_ref().is_some_and(|layer| {
                layer.direction == crate::map::resolved_terrain::BridgeDirection::Low
            })
            && cell.bridge_facts.family == crate::map::bridge_facts::BridgeStampFamily::None);

    let bridge_intact = cell.bridge_facts.has_structural_bridge()
        || !bridge_structural
        || overlays.is_some_and(|grid| {
            crate::sim::bridge_state::cell_render_state(
                grid.cell(cell.rx, cell.ry),
                cell.bridge_facts.raw_flags,
            )
            .is_some()
        });

    let land = cell.land_type;
    let rock = land == LandType::Rock.as_index();
    let water = land == LandType::Water.as_index();
    let path_cell = PathCell {

        ground_walkable: if cell.overlay_blocks || cell.terrain_object_blocks {
            false
        } else if bridge_structural {
            if bridge_intact {
                true
            } else {

                !rock && !cell.ground_walk_blocked
            }
        } else if cell.bridge_walkable && cell.bridge_transition {

            true
        } else if rock {
            false
        } else {
            !cell.ground_walk_blocked || water
        },
        bridge_walkable: if bridge_structural {
            cell.bridge_walkable && bridge_intact
        } else {
            cell.bridge_walkable
        },
        bridge_structural,
        bridge_marker_0x80: cell.bridge_facts.has_flag(BRIDGE_FLAG_ANCHOR_SELF),
        transition: if bridge_structural {
            cell.bridge_transition && bridge_intact
        } else {
            cell.bridge_transition
        },
        ground_level: cell.level,
        bridge_deck_level: cell.bridge_deck_level,
        slope_type: cell.slope_type,
        tube_index: cell.tube_index,
        low_bridge_tube_cell: cell.is_low_bridge_tube_cell(),
    };

    let walkable_without_terrain_object = if cell.overlay_blocks {
        false
    } else if bridge_structural {
        if bridge_intact {
            true
        } else {
            !rock && !(cell.base_ground_walk_blocked || cell.overlay_blocks)
        }
    } else if cell.bridge_walkable && cell.bridge_transition {
        true
    } else if rock {
        false
    } else {
        !(cell.base_ground_walk_blocked || cell.overlay_blocks) || water
    };
    (
        path_cell,
        cell.terrain_object_occupation
            .map_or(0, crate::sim::terrain_object::terrain_raw_occupation_mask),
        walkable_without_terrain_object,
    )
}

impl PathGrid {

    #[cfg(any(test, feature = "test-support"))]
    pub fn new(width: u16, height: u16) -> Self {
        let size = width as usize * height as usize;
        Self::with_cells(
            vec![DEFAULT_WALKABLE_CELL; size],
            width,
            height,
            Vec::new(),
            Vec::new(),
        )
    }

    fn with_cells(
        cells: Vec<PathCell>,
        width: u16,
        height: u16,
        terrain_object_cell_bits: Vec<u8>,
        ground_walkable_without_terrain_object: Vec<bool>,
    ) -> Self {
        let ground_levels = cells.iter().map(|cell| cell.ground_level).collect();
        let mut bridge_structural = vec![0u64; cells.len().div_ceil(64)];
        for (index, cell) in cells.iter().enumerate() {
            bridge_structural[index / 64] |= u64::from(cell.bridge_structural) << (index % 64);
        }
        Self {
            cells,
            width,
            height,
            terrain_object_cell_bits,
            ground_walkable_without_terrain_object,
            ground_levels,
            bridge_structural,
        }
    }

    fn store_cell(&mut self, index: usize, cell: PathCell) {
        self.ground_levels[index] = cell.ground_level;
        let bit = 1u64 << (index % 64);
        if cell.bridge_structural {
            self.bridge_structural[index / 64] |= bit;
        } else {
            self.bridge_structural[index / 64] &= !bit;
        }
        self.cells[index] = cell;
    }

    fn selects_bridge_list_at(
        &self,
        index: usize,
        path_height: i16,
        terrain: Option<&ResolvedTerrainGrid>,
        coord: (u16, u16),
    ) -> bool {
        let structural = self
            .bridge_structural
            .get(index / 64)
            .is_some_and(|word| word >> (index % 64) & 1 != 0);
        if structural
            && let Some(deck) = terrain.and_then(|t| t.corrected_high_bridge_deck_level(coord))
        {
            return path_height == deck;
        }
        let selected = structural
            && selects_bridge_list(path_height, (true, self.ground_levels[index] as i8 as i16));
        debug_assert_eq!(
            selected,
            self.cells
                .get(index)
                .is_some_and(|cell| is_at_bridge_level(path_height, cell)),
            "the kept planes match the cell"
        );
        selected
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn terrain_object_cell_bits_at(&self, x: u16, y: u16) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let idx = y as usize * self.width as usize + x as usize;
        self.terrain_object_cell_bits.get(idx).copied().unwrap_or(0)
    }

    #[cfg(test)]
    pub fn is_walkable_for_infantry(&self, x: u16, y: u16) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let idx = y as usize * self.width as usize + x as usize;
        let bits = self.terrain_object_cell_bits.get(idx).copied().unwrap_or(0);
        if bits == 0 {
            return self.cells[idx].ground_walkable;
        }
        if terrain_object_blocks_infantry(bits) {
            return false;
        }
        self.ground_walkable_without_terrain_object
            .get(idx)
            .copied()
            .unwrap_or(self.cells[idx].ground_walkable)
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn ground_height_grid(&self) -> &[u8] {
        debug_assert!(
            self.cells
                .iter()
                .map(|cell| cell.ground_level)
                .eq(self.ground_levels.iter().copied()),
            "the level table matches the cells"
        );
        &self.ground_levels
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_blocked(&mut self, x: u16, y: u16, blocked: bool) {
        if x < self.width && y < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            self.cells[idx].ground_walkable = !blocked;
        }
    }

    pub fn is_walkable(&self, x: u16, y: u16) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let idx = y as usize * self.width as usize + x as usize;
        self.cells[idx].ground_walkable
    }

    pub fn is_walkable_on_layer(&self, x: u16, y: u16, layer: MovementLayer) -> bool {
        let Some(cell) = self.cell(x, y) else {
            return false;
        };
        match layer {
            MovementLayer::Ground => cell.ground_walkable,
            MovementLayer::Bridge => cell.bridge_walkable,
            MovementLayer::Air | MovementLayer::Underground => false,
        }
    }

    pub fn is_any_layer_walkable(&self, x: u16, y: u16) -> bool {
        if self.is_walkable(x, y) {
            return true;
        }
        self.is_walkable_on_layer(x, y, MovementLayer::Bridge)
    }

    pub fn cell(&self, x: u16, y: u16) -> Option<&PathCell> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.cells
            .get(y as usize * self.width as usize + x as usize)
    }

    pub fn bridge_deck_level(&self, x: u16, y: u16) -> Option<u8> {
        self.cell(x, y).and_then(PathCell::bridge_deck_level_if_any)
    }

    pub fn from_resolved_terrain(terrain: &ResolvedTerrainGrid) -> Self {
        Self::from_resolved_terrain_with_bridges(terrain, None)
    }

    pub fn from_resolved_terrain_with_bridges(
        terrain: &ResolvedTerrainGrid,
        overlays: Option<&OverlayGrid>,
    ) -> Self {
        let size = terrain.width() as usize * terrain.height() as usize;
        let mut cells = vec![DEFAULT_BLOCKED_CELL; size];

        let mut terrain_object_cell_bits = vec![0u8; size];
        let mut ground_walkable_without_terrain_object = vec![false; size];
        for cell in terrain.iter() {
            let (path_cell, bits, walkable_without_terrain_object) =
                project_terrain_path_cell(cell, overlays);
            let index = cell.ry as usize * terrain.width() as usize + cell.rx as usize;
            if let Some(slot) = cells.get_mut(index) {
                *slot = path_cell;
            }
            if let Some(slot) = terrain_object_cell_bits.get_mut(index) {
                *slot = bits;
            }
            if let Some(slot) = ground_walkable_without_terrain_object.get_mut(index) {
                *slot = walkable_without_terrain_object;
            }
        }
        Self::with_cells(
            cells,
            terrain.width(),
            terrain.height(),
            terrain_object_cell_bits,
            ground_walkable_without_terrain_object,
        )
    }

    pub(crate) fn refresh_resolved_cell(
        &mut self,
        cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
        overlays: Option<&OverlayGrid>,
        structure_blocked: bool,
    ) -> bool {
        if cell.rx >= self.width || cell.ry >= self.height {
            return false;
        }
        let index = usize::from(cell.ry) * usize::from(self.width) + usize::from(cell.rx);
        let (path_cell, bits, without_terrain) = project_terrain_path_cell(cell, overlays);
        self.store_cell(index, path_cell);
        if let Some(slot) = self.terrain_object_cell_bits.get_mut(index) {
            *slot = bits;
        }
        if let Some(slot) = self.ground_walkable_without_terrain_object.get_mut(index) {
            *slot = without_terrain;
        }
        if structure_blocked {
            self.block_structure_cell(cell.rx, cell.ry);
        }
        true
    }

    pub(crate) fn resolved_cell_is_current(
        &self,
        cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
        overlays: Option<&OverlayGrid>,
        structure_blocked: bool,
    ) -> bool {
        if cell.rx >= self.width || cell.ry >= self.height {
            return false;
        }
        let index = usize::from(cell.ry) * usize::from(self.width) + usize::from(cell.rx);
        let (mut projected, bits, mut without_terrain) = project_terrain_path_cell(cell, overlays);
        if structure_blocked {
            projected.ground_walkable = false;
            without_terrain = false;
        }
        self.cells[index] == projected
            && self
                .terrain_object_cell_bits
                .get(index)
                .is_none_or(|old| *old == bits)
            && self
                .ground_walkable_without_terrain_object
                .get(index)
                .is_none_or(|old| *old == without_terrain)
    }

    pub(crate) fn block_structure_cell(&mut self, x: u16, y: u16) {
        if x >= self.width || y >= self.height {
            return;
        }
        let index = usize::from(y) * usize::from(self.width) + usize::from(x);
        self.cells[index].ground_walkable = false;
        if let Some(slot) = self.ground_walkable_without_terrain_object.get_mut(index) {
            *slot = false;
        }
    }

    pub fn diff_cells(&self, other: &PathGrid) -> Option<Vec<(u16, u16)>> {
        if self.width != other.width || self.height != other.height {
            return None;
        }
        let w = self.width as usize;
        let mut changed = Vec::new();
        for (idx, (a, b)) in self.cells.iter().zip(other.cells.iter()).enumerate() {
            if a.ground_walkable != b.ground_walkable
                || a.bridge_walkable != b.bridge_walkable
                || a.bridge_structural != b.bridge_structural
                || a.bridge_marker_0x80 != b.bridge_marker_0x80
                || a.transition != b.transition
                || a.ground_level != b.ground_level
                || a.bridge_deck_level != b.bridge_deck_level
                || a.slope_type != b.slope_type
                || a.tube_index != b.tube_index
                || a.low_bridge_tube_cell != b.low_bridge_tube_cell
                || self.terrain_object_cell_bits.get(idx) != other.terrain_object_cell_bits.get(idx)
                || self.ground_walkable_without_terrain_object.get(idx)
                    != other.ground_walkable_without_terrain_object.get(idx)
            {
                changed.push(((idx % w) as u16, (idx / w) as u16));
            }
        }
        Some(changed)
    }

    pub fn block_building_movement_cells(
        &mut self,
        cell_rx: u16,
        cell_ry: u16,
        foundation: &crate::rules::foundation::Foundation,
        has_bib: bool,
    ) {
        let blocking = crate::sim::production::building_movement_blocking_cells(
            (cell_rx, cell_ry),
            foundation,
            has_bib,
        );
        for (rx, ry) in blocking {
            self.block_structure_cell(rx, ry);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_cells(cells: Vec<PathCell>, width: u16, height: u16) -> Self {
        Self::with_cells(cells, width, height, Vec::new(), Vec::new())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cell_for_test(
        &mut self,
        x: u16,
        y: u16,
        ground_level: u8,
        bridge_walkable: bool,
        transition: bool,
    ) {
        if x < self.width && y < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            let bridge_deck_level = if bridge_walkable {
                ground_level.saturating_add(4)
            } else {
                0
            };
            self.store_cell(
                idx,
                PathCell {
                    ground_walkable: true,
                    bridge_walkable,
                    bridge_structural: bridge_walkable,
                    bridge_marker_0x80: false,
                    transition,
                    ground_level,
                    bridge_deck_level,
                    slope_type: 0,
                    tube_index: None,
                    low_bridge_tube_cell: false,
                },
            );
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bridge_cell_decoupled_for_test(
        &mut self,
        x: u16,
        y: u16,
        ground_level: u8,
        bridge_structural: bool,
        bridge_walkable: bool,
        bridge_deck_level: u8,
        transition: bool,
    ) {
        if x < self.width && y < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            self.store_cell(
                idx,
                PathCell {
                    ground_walkable: true,
                    bridge_walkable,
                    bridge_structural,
                    bridge_marker_0x80: false,
                    transition,
                    ground_level,
                    bridge_deck_level,
                    slope_type: 0,
                    tube_index: None,
                    low_bridge_tube_cell: false,
                },
            );
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AStarNode {

    f_cost: f32,

    g_cost: f32,

    x: u16,
    y: u16,

    height: i16,

    on_bridge: bool,
}

fn heuristic(cell: (u16, u16), goal: (u16, u16)) -> f32 {
    let dx = i32::from(cell.0 as i16) - i32::from(goal.0 as i16);
    let dy = i32::from(cell.1 as i16) - i32::from(goal.1 as i16);
    let squares = dy.wrapping_mul(dy).wrapping_add(dx.wrapping_mul(dx));
    f32::from_bits(sqrt_approx_square_bits(squares))
}

fn apply_search_marker_cost(
    step_cost: i32,
    marker_overlay: Option<&SearchMarkerOverlay>,
    destination: (u16, u16),
) -> i32 {
    if marker_overlay.is_some_and(|overlay| overlay.contains(destination)) {
        step_cost * SEARCH_MARKER_COST_MULTIPLIER
    } else {
        step_cost
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) struct WalkableEntry<'a> {
    grid: &'a PathGrid,
    cells: Option<&'a ResolvedTerrainGrid>,
}

#[cfg(any(test, feature = "test-support"))]
impl<'a> WalkableEntry<'a> {
    pub(crate) fn new(grid: &'a PathGrid) -> Self {
        Self { grid, cells: None }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SearchFootEntry for WalkableEntry<'_> {
    fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
        let (x, y) = match query.candidate {
            SearchEntryCandidate::CopiedCoord(coord) => coord,
            SearchEntryCandidate::RetainedNativeCell(cell) => {
                let cells = self
                    .cells
                    .ok_or("WalkableEntry without cells answers copied coordinates only")?;
                let (x, y) = cells.native_cell_coord(cell);
                (x as u16, y as u16)
            }
        };
        Ok(if self.grid.is_walkable(x, y) { 0 } else { 7 })
    }
    fn finishing_threat_coefficient(
        &self,
    ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
        Ok(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO)
    }
    fn finishing_house_threat(&self, _coord: (i16, i16)) -> Result<i32, String> {
        Ok(0)
    }
    fn hierarchy_house_threat(&self, _padded_index: i32) -> Result<i32, String> {
        Ok(0)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn find_path(grid: &PathGrid, start: (u16, u16), goal: (u16, u16)) -> Option<Vec<(u16, u16)>> {
    let steps = astar_search(
        grid,
        start,
        MovementLayer::Ground,
        goal,
        &AStarOptions::new(&WalkableEntry::new(grid)),
    )
    .ok()?;
    Some(steps.into_iter().map(|s| (s.rx, s.ry)).collect())
}

pub type LayeredPath = (Vec<(u16, u16)>, Vec<MovementLayer>);

pub(crate) fn find_layered_path_marker(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    hierarchy: Option<(HierarchyGate<'_>, &mut RouteProgress)>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    facts: MoverSearchFacts<'_>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    if !matches!(start_layer, MovementLayer::Ground | MovementLayer::Bridge) {
        return Err(PathSearchFailure::CellSearchExhausted);
    }
    let (hierarchy_gate, progress) = hierarchy.unzip();
    astar_search_along_route(
        grid,
        start,
        start_layer,
        goal,
        &AStarOptions {
            resolved_terrain,
            hierarchy_gate,
            marker_overlay,
            urgency: facts.urgency,
            ..AStarOptions::new(facts.foot_entry)
        },
        progress,
    )
}

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
#[path = "core_tests.rs"]
mod core_tests;

#[cfg(any(test, feature = "test-support"))]
impl PathGrid {

    pub fn test_all_passable(width: u16, height: u16) -> Self {
        Self::new(width, height)
    }

    pub fn test_all_blocked(width: u16, height: u16) -> Self {
        let size = width as usize * height as usize;
        Self::with_cells(
            vec![DEFAULT_BLOCKED_CELL; size],
            width,
            height,
            Vec::new(),
            Vec::new(),
        )
    }
}

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
#[path = "astar_entry_tests.rs"]
mod astar_entry_tests;
