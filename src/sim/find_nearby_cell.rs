use crate::map::cell_index::square_ring_cells;
use crate::map::resolved_terrain::{CellClassProjectionView, ResolvedTerrainGrid};
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::{
    CellRect, CellRectOccupancyContext, CellRectPassabilityContext,
    cell_is_in_playfield_height_aware_in_query, check_occupancy_rect,
    check_passability_rect_with_raw_occupation,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::map_size_diamond;
use crate::sim::world::mover_can_enter;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS;
use crate::util::native_x87::{X87Chop53, sqrt_approx_f32};

fn find_nearby_foot_cell(
    from: (i16, i16),
    target: (i16, i16),
    radii: std::ops::Range<i32>,
    mut can_enter: impl FnMut((i16, i16), u8) -> bool,
) -> Option<(i16, i16)> {
    use crate::util::direction::DIRECTION_DELTAS;
    use crate::util::direction_tables::{dir_from_facing16, facing16_between};
    let facing = facing16_between(
        [i32::from(from.0), i32::from(from.1)],
        [i32::from(target.0), i32::from(target.1)],
    );
    let start = (dir_from_facing16(facing) ^ 4).wrapping_sub(1) & 7;
    let delta = DIRECTION_DELTAS[usize::from(start)];
    for radius in radii {
        let mut cell = (
            target
                .0
                .wrapping_add((radius as i16).wrapping_mul(delta.0 as i16)),
            target
                .1
                .wrapping_add((radius as i16).wrapping_mul(delta.1 as i16)),
        );
        let segments = if start & 1 != 0 {
            [((start + 3) & 7, radius.wrapping_mul(2)), (0, 0)]
        } else {
            [
                ((start + 2) & 7, radius),
                (start.wrapping_sub(4) & 7, radius),
            ]
        };
        for (direction, count) in segments {
            let step = DIRECTION_DELTAS[usize::from(direction)];
            for _ in 0..count {
                cell.0 = cell.0.wrapping_add(step.0 as i16);
                cell.1 = cell.1.wrapping_add(step.1 as i16);
                if can_enter(cell, direction) {
                    return Some(cell);
                }
            }
        }
    }
    None
}

pub const RADIUS_HARD_CAP: u16 = 32;

pub const MAX_CANDIDATES: usize = 24;

pub(crate) const fn map_owned_radius_cap(size_width: i32, size_height: i32) -> u16 {
    let sum = size_width.wrapping_add(size_height);
    if sum <= 0 {
        0
    } else if sum > RADIUS_HARD_CAP as i32 {
        RADIUS_HARD_CAP
    } else {
        sum as u16
    }
}

const MAX_SEED_LEVEL_DELTA_EXCLUSIVE: i16 = 2;

const PROJECTION_START_LEPTONS: i32 = 0x680;

const PROJECTION_STEP_LEPTONS: i32 = 8;

const PROJECTION_LEVEL_LEPTONS: i32 = 0x80;

#[derive(Debug, Clone, Copy)]
pub struct PassabilityArgs {
    pub speed_type: SpeedType,

    pub required_zone_id: Option<u32>,
    pub movement_zone: MovementZone,
    pub bridge_aware_zone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NearbyFootprint {
    pub width: i32,
    pub height: i32,
}

impl NearbyFootprint {
    pub const SINGLE: Self = Self::new(1, 1);

    pub const fn new(width: i32, height: i32) -> Self {
        Self { width, height }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NearbySearchOptions {

    pub reject_any_overlay: bool,
}

pub struct NearbyQuery<'a> {

    pub native_cells: Option<&'a crate::map::resolved_terrain::NativeCellQuery<'a>>,

    pub(crate) raw_occupation: Option<&'a RawCellOccupationGrid>,

    pub passability: PassabilityArgs,

    pub footprint: NearbyFootprint,

    pub allow_bridge_cells: bool,

    pub check_height: bool,

    pub require_burrowable: bool,
    pub(crate) burrowing_contents: Option<crate::sim::cell_rect::BurrowingContents<'a>>,

    pub check_occupancy: bool,

    pub radius_cap: u16,

    pub target_cell: Option<(i32, i32)>,

    pub path_grid: Option<&'a PathGrid>,
    pub resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub overlay_grid: Option<&'a OverlayGrid>,
    pub occupancy: Option<&'a OccupancyGrid>,
    pub entities: Option<&'a EntityStore>,
    pub zone_grid: Option<&'a ZoneGrid>,

    pub playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
}

#[derive(Debug, Clone, Copy)]
struct Candidate {
    cell: (i32, i32),
    #[cfg(any(test, feature = "test-support"))]
    direct: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProjectionUse {
    Collection,
    FinalPartition,
}

pub fn find_nearby_passable_cell(
    seed: (i32, i32),
    q: &NearbyQuery<'_>,
    frame_counter: u32,
) -> Option<(u16, u16)> {
    find_nearby_passable_cell_with_options(seed, q, NearbySearchOptions::default(), frame_counter)
}

pub fn find_nearby_passable_cell_with_options(
    seed: (i32, i32),
    q: &NearbyQuery<'_>,
    options: NearbySearchOptions,
    frame_counter: u32,
) -> Option<(u16, u16)> {
    let mut project = |_site: ProjectionUse, cx: i32, cy: i32| is_direct_candidate(q, cx, cy);
    find_nearby_passable_cell_with_projection(seed, q, options, frame_counter, &mut project)
}

fn find_nearby_passable_cell_with_projection<F>(
    seed: (i32, i32),
    q: &NearbyQuery<'_>,
    options: NearbySearchOptions,
    frame_counter: u32,
    project: &mut F,
) -> Option<(u16, u16)>
where
    F: FnMut(ProjectionUse, i32, i32) -> bool,
{
    let (candidates, count) = collect_candidates_with_projection(seed, q, options, project);
    if count == 0 {
        return None;
    }

    let mut direct = [0usize; MAX_CANDIDATES];
    let mut indirect = [0usize; MAX_CANDIDATES];
    let mut direct_len = 0usize;
    let mut indirect_len = 0usize;
    for index in 0..count {
        let (cx, cy) = candidates[index].cell;
        if project(ProjectionUse::FinalPartition, cx, cy) {
            direct[direct_len] = index;
            direct_len += 1;
        } else {
            indirect[indirect_len] = index;
            indirect_len += 1;
        }
    }

    let (pool, pool_len) = if direct_len == 0 {
        (indirect, indirect_len)
    } else {
        (direct, direct_len)
    };
    if pool_len == 0 {
        return None;
    }

    let chosen = match q.target_cell {

        None => pool[(frame_counter as usize) % pool_len],
        Some(target) => {
            let at = nearest_to_target(
                (0..pool_len).map(|slot| candidates[pool[slot]].cell),
                target,
            )
            .expect("pool is non-empty");
            pool[at]
        }
    };

    cell_to_u16(candidates[chosen].cell)
}

fn nearest_to_target(
    cells: impl IntoIterator<Item = (i32, i32)>,
    target: (i32, i32),
) -> Option<usize> {
    cells
        .into_iter()
        .enumerate()
        .min_by_key(|&(_, (x, y))| {
            let [dx, dy] = [x.wrapping_sub(target.0), y.wrapping_sub(target.1)];
            let squared = dy.wrapping_mul(dy).wrapping_add(dx.wrapping_mul(dx));

            sqrt_approx_f32(X87Chop53::load_i32(squared))
                .expect("an i32 is a finite f32")
                .bits()
        })
        .map(|(index, _)| index)
}

#[cfg(any(test, feature = "test-support"))]
fn collect_candidates(
    seed: (i32, i32),
    q: &NearbyQuery<'_>,
    options: NearbySearchOptions,
) -> Vec<Candidate> {
    let mut project = |_site: ProjectionUse, cx: i32, cy: i32| is_direct_candidate(q, cx, cy);
    let (found, count) = collect_candidates_with_projection(seed, q, options, &mut project);
    found[..count].to_vec()
}

fn collect_candidates_with_projection<F>(
    seed: (i32, i32),
    q: &NearbyQuery<'_>,
    options: NearbySearchOptions,
    project: &mut F,
) -> ([Candidate; MAX_CANDIDATES], usize)
where
    F: FnMut(ProjectionUse, i32, i32) -> bool,
{
    let mut found = [blank_candidate(); MAX_CANDIDATES];
    let mut count = 0usize;
    let cap = q.radius_cap.min(RADIUS_HARD_CAP) as i32;
    let mut direct_found = false;

    let mut level = projection_cell_view(q, seed.0, seed.1).signed_level as i16;
    if q.passability.bridge_aware_zone
        && if q.resolved_terrain.is_some() {
            projection_cell_view(q, seed.0, seed.1).raw_flags_0x1180
                & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                != 0
        } else {
            candidate_is_bridge_cell(q, seed.0, seed.1)
        }
    {
        level = nearby_terrain(q)
            .and_then(|terrain| fixed_deck_level(terrain, seed.0, seed.1))
            .unwrap_or_else(|| level.wrapping_add(BRIDGE_DECK_HEIGHT_LEVELS as i16));
    }
    let seed_level = q.check_height.then_some(level);

    let mut r = 0;
    while r < cap {
        for (cx, cy) in square_ring_cells(seed, r) {
            if !candidate_passes(q, options, seed_level, cx, cy) {
                continue;
            }

            let direct = if q.passability.bridge_aware_zone {
                false
            } else {
                project(ProjectionUse::Collection, cx, cy)
            };
            direct_found |= q.passability.bridge_aware_zone || direct;
            found[count] = Candidate {
                cell: (cx, cy),
                #[cfg(any(test, feature = "test-support"))]
                direct,
            };
            count += 1;

            if count >= MAX_CANDIDATES {
                return (found, count);
            }
        }

        if direct_found {
            return (found, count);
        }
        r += 1;
    }
    (found, count)
}

const fn blank_candidate() -> Candidate {
    Candidate {
        cell: (0, 0),
        #[cfg(any(test, feature = "test-support"))]
        direct: false,
    }
}

fn is_direct_candidate(q: &NearbyQuery<'_>, cx: i32, cy: i32) -> bool {
    let candidate = crate::map::cell_index::packed_cell_coord(cx, cy);
    project_candidate(q, candidate.0, candidate.1) == candidate
}

fn project_candidate(q: &NearbyQuery<'_>, cx: i32, cy: i32) -> (i32, i32) {
    let (cx, cy) = crate::map::cell_index::packed_cell_coord(cx, cy);
    project_world_coordinate_with_terrain(
        cx * 256 + 128,
        cy * 256 + 128,
        nearby_terrain(q),
        |x, y| projection_cell_view(q, x, y),
    )
}

fn nearby_terrain<'a>(q: &NearbyQuery<'a>) -> Option<&'a ResolvedTerrainGrid> {
    q.native_cells
        .map(|cells| cells.terrain())
        .or(q.resolved_terrain)
}

fn fixed_deck_level(terrain: &ResolvedTerrainGrid, x: i32, y: i32) -> Option<i16> {
    terrain.corrected_high_bridge_deck_level((x as u16, y as u16))
}

fn projection_cell_view(q: &NearbyQuery<'_>, cx: i32, cy: i32) -> CellClassProjectionView {
    if let Some(cells) = q.native_cells {
        return cells.projection_view(cx, cy);
    }
    q.resolved_terrain.map_or_else(
        || CellClassProjectionView {

            signed_level: i32::from(cell_level(q, cx, cy)),
            raw_flags_0x1180: 0,
        },
        |terrain| terrain.cellclass_projection_view(cx, cy),
    )
}

pub(crate) fn project_world_coordinate_with_terrain<F>(
    x: i32,
    y: i32,
    terrain: Option<&ResolvedTerrainGrid>,
    lookup: F,
) -> (i32, i32)
where
    F: FnMut(i32, i32) -> CellClassProjectionView,
{
    project_candidate_with_lookup(
        i32::from(crate::util::lepton::lepton_to_cell_packed(x)),
        i32::from(crate::util::lepton::lepton_to_cell_packed(y)),
        terrain,
        lookup,
    )
}

fn project_candidate_with_lookup<F>(
    cx: i32,
    cy: i32,
    terrain: Option<&ResolvedTerrainGrid>,
    mut lookup: F,
) -> (i32, i32)
where
    F: FnMut(i32, i32) -> CellClassProjectionView,
{
    let (cx, cy) = crate::map::cell_index::packed_cell_coord(cx, cy);

    let candidate_is_forward_side =
        lookup(cx, cy).raw_flags_0x1180 & crate::map::bridge_facts::BRIDGE_FLAG_FORWARD_SIDE != 0;
    let candidate_level = lookup(cx, cy).signed_level;

    let mut probe_world_x = cx
        .wrapping_mul(crate::util::lepton::LEPTONS_PER_CELL_I32)
        .wrapping_add(PROJECTION_START_LEPTONS);
    let mut probe_world_y = cy
        .wrapping_mul(crate::util::lepton::LEPTONS_PER_CELL_I32)
        .wrapping_add(PROJECTION_START_LEPTONS);

    loop {
        probe_world_x = probe_world_x.wrapping_sub(PROJECTION_STEP_LEPTONS);
        probe_world_y = probe_world_y.wrapping_sub(PROJECTION_STEP_LEPTONS);
        let probe = (
            i32::from(crate::util::lepton::lepton_to_cell_packed(probe_world_x)),
            i32::from(crate::util::lepton::lepton_to_cell_packed(probe_world_y)),
        );
        let probe_view = lookup(probe.0, probe.1);
        let probe_level = if candidate_is_forward_side
            && probe_view.raw_flags_0x1180 & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0
        {
            terrain
                .and_then(|terrain| fixed_deck_level(terrain, probe.0, probe.1))
                .map_or_else(
                    || {
                        probe_view
                            .signed_level
                            .wrapping_add(BRIDGE_DECK_HEIGHT_LEVELS)
                    },
                    i32::from,
                )
        } else {
            probe_view.signed_level
        };
        let level_delta = probe_level.wrapping_sub(candidate_level);

        let projection_shift = level_delta.wrapping_mul(PROJECTION_LEVEL_LEPTONS);
        let projected_x = i32::from(crate::util::lepton::lepton_to_cell_packed(
            probe_world_x.wrapping_sub(projection_shift),
        ));
        let projected_y = i32::from(crate::util::lepton::lepton_to_cell_packed(
            probe_world_y.wrapping_sub(projection_shift),
        ));

        if projected_x <= cx && projected_y <= cy {
            return probe;
        }
        if probe == (cx, cy) {
            return (cx, cy);
        }
    }
}

fn candidate_passes(
    q: &NearbyQuery<'_>,
    options: NearbySearchOptions,
    seed_level: Option<i16>,
    cx: i32,
    cy: i32,
) -> bool {

    let canonical = if q.require_burrowable && q.native_cells.is_none() {
        q.resolved_terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
    } else {
        None
    };
    let burrow_cell = if q.require_burrowable {
        let Some(cells) = q.native_cells.or(canonical.as_ref()) else {
            return false;
        };
        let cell = cells.lookup((cx as i16, cy as i16));
        if !crate::sim::cell_rect::retained_cell_is_in_playfield(cell, q.playfield_bounds, cells) {
            return false;
        }
        Some((cells, cell))
    } else {
        None
    };
    if burrow_cell.is_none()
        && !cell_is_in_playfield_height_aware_in_query(
            (cx, cy),
            q.playfield_bounds,
            q.resolved_terrain,
            q.native_cells,
        )
    {
        return false;
    }

    let rect = CellRect::new(cx, cy, q.footprint.width, q.footprint.height);

    let passable = check_passability_rect_with_raw_occupation(
        CellRectPassabilityContext {
            native_cells: q.native_cells,
            rect,
            speed_type: q.passability.speed_type,

            required_zone_id: q
                .passability
                .required_zone_id
                .filter(|&zone| zone != 0xFFFF && zone != u32::MAX),
            movement_zone: q.passability.movement_zone,
            required_height_or_level: None,
            bridge_aware_zone: q.passability.bridge_aware_zone,

            reject_any_overlay: options.reject_any_overlay,
            resolved_terrain: q.resolved_terrain,
            overlay_grid: q.overlay_grid,
            occupancy: q.occupancy,
            zone_grid: q.zone_grid,
        },
        q.raw_occupation,
    );
    if !passable {
        return false;
    }

    if let Some(seed_level) = seed_level
        && !candidate_height_ok(q, seed_level, cx, cy)
    {
        return false;
    }

    if let Some((cells, cell)) = burrow_cell
        && !crate::sim::cell_rect::cell_allows_burrowing(
            cells,
            cell,
            q.playfield_bounds,
            q.burrowing_contents,
        )
    {
        return false;
    }

    if !q.allow_bridge_cells && candidate_is_bridge_cell(q, cx, cy) {
        return false;
    }

    !q.check_occupancy
        || check_occupancy_rect(CellRectOccupancyContext {
            native_cells: q.native_cells,
            rect,
            reservation_arg: -1,
            reservations: None,
            occupancy: q.occupancy,
            terrain_object_cells: None,
            resolved_terrain: q.resolved_terrain,
            overlay_grid: q.overlay_grid,
            playfield_bounds: q.playfield_bounds,
        })
}

fn candidate_height_ok(q: &NearbyQuery<'_>, seed_level: i16, cx: i32, cy: i32) -> bool {
    let bridge_rise = if candidate_is_bridge_cell(q, cx, cy) {
        if let Some(deck) = nearby_terrain(q).and_then(|terrain| fixed_deck_level(terrain, cx, cy))
        {
            return seed_level.abs_diff(deck) < MAX_SEED_LEVEL_DELTA_EXCLUSIVE as u16;
        }
        BRIDGE_DECK_HEIGHT_LEVELS as i16
    } else {
        0
    };
    let delta = seed_level
        .saturating_sub(bridge_rise)
        .saturating_sub(cell_level(q, cx, cy));
    delta.abs() < MAX_SEED_LEVEL_DELTA_EXCLUSIVE
}

fn cell_level(q: &NearbyQuery<'_>, cx: i32, cy: i32) -> i16 {
    if let Some(terrain) = q.resolved_terrain {
        return terrain
            .native_fixed_cell_index(cx as i16, cy as i16)
            .map_or_else(
                || {
                    i16::from(
                        q.native_cells
                            .map_or_else(|| terrain.shared_cell_dummy(), |cells| cells.dummy())
                            .snapshot()
                            .level,
                    )
                },
                |index| i16::from(terrain.cells()[index].level as i8),
            );
    }
    let (Ok(rx), Ok(ry)) = (u16::try_from(cx), u16::try_from(cy)) else {
        return 0;
    };
    q.path_grid
        .and_then(|grid| grid.cell(rx, ry))
        .map(|cell| cell.signed_level())
        .unwrap_or(0)
}

fn candidate_is_bridge_cell(q: &NearbyQuery<'_>, cx: i32, cy: i32) -> bool {
    if let Some(terrain) = q.resolved_terrain {
        return terrain
            .native_fixed_cell_index(cx as i16, cy as i16)
            .map_or_else(
                || {
                    q.native_cells
                        .map_or_else(|| terrain.shared_cell_dummy(), |cells| cells.dummy())
                        .bridge_flags_0x1180()
                        & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                        != 0
                },
                |index| terrain.cells()[index].bridge_facts.has_structural_bridge(),
            );
    }
    let (Ok(rx), Ok(ry)) = (u16::try_from(cx), u16::try_from(cy)) else {
        return false;
    };
    q.path_grid
        .and_then(|g| g.cell(rx, ry))
        .is_some_and(|c| c.has_structural_bridge())
}

fn cell_to_u16(cell: (i32, i32)) -> Option<(u16, u16)> {
    match (u16::try_from(cell.0), u16::try_from(cell.1)) {
        (Ok(x), Ok(y)) => Some((x, y)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NearbyArgs {
    pub passability: PassabilityArgs,
    pub footprint: NearbyFootprint,
    pub allow_bridge_cells: bool,
    pub check_height: bool,
    pub require_burrowable: bool,
    pub check_occupancy: bool,
    pub target_cell: Option<(i32, i32)>,
    pub options: NearbySearchOptions,
}

impl NearbyArgs {

    pub(crate) const fn plain(passability: PassabilityArgs, footprint: NearbyFootprint) -> Self {
        Self {
            passability,
            footprint,
            allow_bridge_cells: true,
            check_height: false,
            require_burrowable: false,
            check_occupancy: false,
            target_cell: None,
            options: NearbySearchOptions {
                reject_any_overlay: false,
            },
        }
    }
}

pub(crate) fn nearby_shrouded_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    origin: crate::sim::combat::TargetKind,
    viewer: crate::sim::intern::InternedId,
) -> Option<crate::sim::components::NavTargetRef> {
    let (width, height) = map_size_diamond(playfield_bounds, playfield_size_height)?;
    let terrain = resolved_terrain?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let coord = crate::sim::movement::ground_pose::target_get_coords(
        origin,
        entities,
        voxel_anims,
        terrain_objects,
        Some(&cells),
    )?;
    let center = ((coord.x / 256) as i16, (coord.y / 256) as i16);
    let mut pool = Vec::with_capacity(MAX_CANDIDATES);
    'rings: for radius in 0..map_owned_radius_cap(width, height) {
        for (x, y) in square_ring_cells(
            (i32::from(center.0), i32::from(center.1)),
            i32::from(radius),
        ) {
            let cell = (x as i16, y as i16);
            if !crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                (i32::from(cell.0), i32::from(cell.1)),
                playfield_bounds,
                Some(terrain),
                Some(&cells),
            ) {
                continue;
            }
            let world = crate::sim::cell_kernel::cell_center(cell.into(), 0);
            let mut point = crate::sim::components::DriveCoord {
                x: world.x,
                y: world.y,
                z: 0,
            };

            point.z = crate::sim::movement::ground_pose::query_ground_height(&cells, point).ok()?;
            if crate::sim::vision::point_is_shrouded(fog, &cells, viewer, point) {
                pool.push(cell);
                if pool.len() == MAX_CANDIDATES {
                    break 'rings;
                }
            }
        }
    }
    let selected = if pool.is_empty() {
        center
    } else {
        pool[rng.next_range_i32_inclusive(0, pool.len() as i32 - 1) as usize]
    };

    let (x, y) = cells.coord(cells.lookup(selected));
    Some(crate::sim::components::NavTargetRef::cell(
        x as u16, y as u16,
    ))
}

pub(crate) fn foot_nearby_location(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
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
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    from: (i16, i16),
    target: (i16, i16),
    radii: std::ops::Range<i32>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<(i16, i16)> {
    use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain?);
    find_nearby_foot_cell(from, target, radii, |cell, direction| {
        let _ = cells.lookup(cell);
        mover_can_enter(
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
            terrain,
            overlays,
            ares_firestorm,
            id,
            cell,
            InfantryEntryArgs {
                direction: i32::from(direction),
                height: -1,
                previous_cell: None,
            },
            EntryQueryMode::CheckLocomotor,
            rules,
        )
        .is_ok_and(|code| code == 0)
    })
    .filter(|&cell| cell != (0, 0))
}

pub(crate) fn nearby_passable_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    seed: (i32, i32),
    args: NearbyArgs,
) -> Option<(u16, u16)> {
    #[cfg(test)]
    if let Some(answer) = crate::sim::movement::fresh_oracle_seam::supplied_nearby_cell(seed, args)
    {
        return answer;
    }
    let (width, height) = map_size_diamond(playfield_bounds, playfield_size_height)?;
    let native_cells = if args.require_burrowable {
        terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical)
    } else {
        None
    };
    find_nearby_passable_cell_with_options(
        seed,
        &NearbyQuery {
            native_cells: native_cells.as_ref(),
            raw_occupation: Some(raw_occupation),
            passability: args.passability,
            footprint: args.footprint,
            allow_bridge_cells: args.allow_bridge_cells,
            check_height: args.check_height,
            require_burrowable: args.require_burrowable,
            burrowing_contents: Some(crate::sim::cell_rect::BurrowingContents {
                occupancy,
                terrain_objects: terrain_objects.cell_index(),
            }),
            check_occupancy: args.check_occupancy,
            radius_cap: map_owned_radius_cap(width, height),
            target_cell: args.target_cell,
            path_grid,
            resolved_terrain: terrain,
            overlay_grid: overlays,
            occupancy: Some(occupancy),
            entities: Some(entities),
            zone_grid,
            playfield_bounds,
        },
        args.options,

        binary_frame,
    )
}

pub(crate) fn techno_nearby_location(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    anchor: Option<u64>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<(i16, i16)> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let speed_type = if object.speed_type == SpeedType::Winged {
        SpeedType::Track
    } else {
        object.speed_type
    };
    let seed = match anchor {
        None => (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        ),
        Some(anchor) => {
            let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entities.get(anchor)?);

            (x / 256, y / 256)
        }
    };
    let zone = zone_grid
        .zip(resolved_terrain)
        .and_then(|(zones, terrain)| {
            zones.get_zone_id_native(
                terrain,
                (seed.0 as u16, seed.1 as u16),
                object.movement_zone,
                entity.on_bridge(),
            )
        });
    let cell = nearby_passable_cell(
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
        seed,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type,
                required_zone_id: zone,
                movement_zone: object.movement_zone,
                bridge_aware_zone: entity.on_bridge(),
            },
            NearbyFootprint::SINGLE,
        ),
    )?;
    Some((cell.0 as i16, cell.1 as i16))
}

pub(crate) fn nearby_wheel_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    seed: (u16, u16),
    movement_zone: MovementZone,
    options: NearbySearchOptions,
) -> Option<(u16, u16)> {
    let zone = zone_grid
        .zip(resolved_terrain)
        .and_then(|(zones, terrain)| zones.get_zone_id_native(terrain, seed, movement_zone, false));
    nearby_passable_cell(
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
            passability: PassabilityArgs {
                speed_type: SpeedType::Wheel,
                required_zone_id: zone,
                movement_zone,
                bridge_aware_zone: false,
            },
            footprint: NearbyFootprint::SINGLE,
            allow_bridge_cells: false,
            check_height: true,
            require_burrowable: false,
            check_occupancy: false,
            target_cell: None,
            options,
        },
    )
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::map::bridge_facts::{BRIDGE_FLAG_FORWARD_SIDE, BRIDGE_FLAG_STRUCTURAL};
    use crate::map::resolved_terrain::ResolvedTerrainGrid;

    fn flat_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_retail_clear_grid(width, height)
    }

    fn plateau_terrain(width: u16, height: u16, level: u8) -> ResolvedTerrainGrid {
        let mut terrain = flat_terrain(width, height);
        for cell in terrain.cells_mut_for_test().iter_mut() {
            cell.level = level;
        }
        terrain
    }

    fn diagonal_ramp_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
        let mut terrain = flat_terrain(width, height);
        for cell in terrain.cells_mut_for_test().iter_mut() {
            cell.level = ((cell.rx as u32 + cell.ry as u32) / 2) as u8;
        }
        terrain
    }

    fn direct_at(terrain: &ResolvedTerrainGrid, cell: (i32, i32)) -> bool {
        let path_grid = PathGrid::from_resolved_terrain(terrain);
        let q = base_query(terrain, &path_grid);
        is_direct_candidate(&q, cell.0, cell.1)
    }

    fn track_args() -> PassabilityArgs {
        PassabilityArgs {
            speed_type: SpeedType::Track,
            required_zone_id: None,
            movement_zone: MovementZone::Normal,
            bridge_aware_zone: false,
        }
    }

    fn base_query<'a>(
        terrain: &'a ResolvedTerrainGrid,
        path_grid: &'a PathGrid,
    ) -> NearbyQuery<'a> {
        NearbyQuery {
            native_cells: None,
            raw_occupation: None,
            passability: track_args(),
            footprint: NearbyFootprint::SINGLE,
            allow_bridge_cells: true,
            check_height: false,
            require_burrowable: false,
            burrowing_contents: None,
            check_occupancy: false,
            radius_cap: RADIUS_HARD_CAP,
            target_cell: None,
            path_grid: Some(path_grid),
            resolved_terrain: Some(terrain),
            overlay_grid: None,
            occupancy: None,
            entities: None,
            zone_grid: None,
            playfield_bounds: Some(covering_bounds()),
        }
    }

    fn covering_bounds() -> crate::sim::cell_rect::PlayfieldBounds {
        crate::sim::cell_rect::PlayfieldBounds {
            base: 0,
            off_fc: -100,
            off_100: -100,
            off_104: 200,
            off_108: 200,
        }
    }

    #[test]
    fn find_nearby_ring_visit_order_matches_engine_segments() {

        assert_eq!(
            square_ring_cells((5, 5), 0).collect::<Vec<_>>(),
            [(5, 5), (5, 5)]
        );

        assert_eq!(
            square_ring_cells((5, 5), 1).collect::<Vec<_>>(),
            [
                (4, 4),
                (4, 6),
                (5, 4),
                (5, 6),
                (6, 4),
                (6, 6),
                (4, 5),
                (6, 5),
            ]
        );

        assert_eq!(square_ring_cells((5, 5), 2).count(), 16);
    }

    #[test]
    fn map_owned_radius_uses_signed_size_sum_and_native_cap() {
        assert_eq!(map_owned_radius_cap(8, 7), 15);
        assert_eq!(map_owned_radius_cap(80, 58), RADIUS_HARD_CAP);
        assert_eq!(map_owned_radius_cap(-10, 10), 0);
        assert_eq!(map_owned_radius_cap(i32::MAX, 1), 0);
    }

    #[test]
    fn find_nearby_8x8_radius_zero_pool_retains_both_seed_entries() {
        let terrain = flat_terrain(20, 20);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);
        q.footprint = NearbyFootprint::new(8, 8);
        q.radius_cap = 1;

        let candidates = collect_candidates((5, 5), &q, NearbySearchOptions::default());
        assert_eq!(candidates.len(), 2);
        assert!(
            candidates
                .iter()
                .all(|candidate| candidate.cell == (5, 5) && candidate.direct)
        );
        assert_eq!(find_nearby_passable_cell((5, 5), &q, 0), Some((5, 5)));
        assert_eq!(find_nearby_passable_cell((5, 5), &q, 1), Some((5, 5)));
    }

    #[test]
    fn find_nearby_early_out_fires_on_a_raised_plateau_exactly_as_at_level_zero() {

        for level in [0u8, 2, 7] {
            let terrain = plateau_terrain(40, 40, level);
            let path_grid = PathGrid::from_resolved_terrain(&terrain);
            let mut q = base_query(&terrain, &path_grid);
            q.radius_cap = 100;
            let candidates = collect_candidates((20, 20), &q, NearbySearchOptions::default());
            assert_eq!(
                candidates.len(),
                2,
                "level {level}: the early-out must stop after ring 0"
            );
            assert!(candidates.iter().all(|c| c.cell == (20, 20) && c.direct));
        }
    }

    #[test]
    fn find_nearby_projection_kernel_reads_candidate_then_repeated_far_to_near_cells() {
        let mut transcript = Vec::new();
        let returned = project_candidate_with_lookup(5, 5, None, |x, y| {
            transcript.push((x, y));
            CellClassProjectionView {
                signed_level: 0,
                raw_flags_0x1180: 0,
            }
        });

        let mut expected = vec![(5, 5), (5, 5)];
        expected.extend(std::iter::repeat_n((11, 11), 16));
        for cell in [(10, 10), (9, 9), (8, 8), (7, 7), (6, 6)] {
            expected.extend(std::iter::repeat_n(cell, 32));
        }
        expected.push((5, 5));

        assert_eq!(returned, (5, 5));
        assert_eq!(transcript, expected);
        assert_eq!(transcript.len(), 179, "two candidate reads plus 177 probes");
    }

    #[test]
    fn find_nearby_uses_the_fixed_deck_for_height_and_projection() {
        use crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellListInsertion;

        let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(8);
        let candidate = terrain.native_cell_identity((1, 1));
        terrain.write_native_cell_flags(candidate, BRIDGE_FLAG_FORWARD_SIDE);
        let deck = terrain.native_cell_identity((2, 2));
        terrain.write_native_cell_flags(deck, BRIDGE_FLAG_ANCHOR_SELF | BRIDGE_FLAG_STRUCTURAL);
        terrain.write_native_cell_level(deck, (-3_i8) as u8);
        terrain.set_authored_high_bridge_deck(deck, 0);

        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);
        assert_eq!(project_candidate(&q, 1, 1), (1, 1));
        assert!(candidate_height_ok(&q, -1, 2, 2));

        let mut occupied = OccupancyGrid::new();
        occupied.add(
            2,
            2,
            1,
            MovementLayer::Bridge,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        q.occupancy = Some(&occupied);
        q.passability.bridge_aware_zone = true;
        q.check_height = true;
        q.target_cell = Some((1, 1));
        q.radius_cap = 2;
        assert_eq!(find_nearby_passable_cell((2, 2), &q, 0), Some((1, 1)));
    }

    #[test]
    fn find_nearby_sparse_edge_uses_one_live_dummy_view_for_level_and_flags() {
        let mut terrain = flat_terrain(3, 3);
        terrain.cells_mut_for_test()[3 + 1].bridge_facts.raw_flags = BRIDGE_FLAG_FORWARD_SIDE;
        terrain.test_set_native_allocated_cells(&[(1, 1)]);
        let dummy = terrain.shared_cell_dummy();
        dummy.set_level_slope(-3, 0);
        dummy.set_bridge_flags_0x1180(0);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let q = base_query(&terrain, &path_grid);

        assert_eq!(
            project_candidate(&q, 1, 1),
            (1, 1),
            "negative dummy level alone leaves the candidate direct"
        );

        dummy.set_bridge_flags_0x1180(BRIDGE_FLAG_STRUCTURAL);
        assert_eq!(
            project_candidate(&q, 1, 1),
            (2, 2),
            "the same dummy lookup contributes -3 + 4 and returns the probe"
        );
        assert!(!is_direct_candidate(&q, 1, 1));
        let snapshot = dummy.snapshot();
        assert_eq!(snapshot.coord, (2, 2));
        assert_eq!(snapshot.level, -3);
        assert_eq!(snapshot.bridge_flags_0x1180, BRIDGE_FLAG_STRUCTURAL);
    }

    #[test]
    fn find_nearby_collection_and_final_partition_project_separately_in_order() {
        let terrain = flat_terrain(3, 3);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);
        q.radius_cap = 1;
        let mut events = Vec::new();
        let mut project = |site, x, y| {
            events.push((site, (x, y)));
            matches!(site, ProjectionUse::FinalPartition)
        };

        assert_eq!(
            find_nearby_passable_cell_with_projection(
                (1, 1),
                &q,
                NearbySearchOptions::default(),
                0,
                &mut project,
            ),
            Some((1, 1))
        );
        assert_eq!(
            events,
            vec![
                (ProjectionUse::Collection, (1, 1)),
                (ProjectionUse::Collection, (1, 1)),
                (ProjectionUse::FinalPartition, (1, 1)),
                (ProjectionUse::FinalPartition, (1, 1)),
            ]
        );
    }

    #[test]
    fn find_nearby_direct_threshold_is_two_levels_per_diagonal_step_minus_one() {

        const GRID: usize = 20;
        for (step, threshold) in [(1i32, 1i16), (2, 3), (3, 5), (4, 7), (5, 9), (6, 11)] {
            for (rise, expect_direct) in [(threshold - 1, true), (threshold, false)] {
                let mut terrain = flat_terrain(GRID as u16, GRID as u16);
                let probe = 5 + step as usize;
                terrain.cells_mut_for_test()[probe * GRID + probe].level = rise as u8;
                assert_eq!(
                    direct_at(&terrain, (5, 5)),
                    expect_direct,
                    "step {step}: a rise of {rise} against a threshold of {threshold}"
                );
            }
        }
    }

    #[test]
    fn find_nearby_direct_ignores_the_candidates_own_bridge_bit() {

        let mut terrain = flat_terrain(20, 20);
        terrain.cells_mut_for_test()[5 * 20 + 5]
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_STRUCTURAL;
        assert!(direct_at(&terrain, (5, 5)));
    }

    #[test]
    fn find_nearby_bridge_projection_adds_exactly_four_probe_levels() {
        const GRID: usize = 20;
        let mut terrain = flat_terrain(GRID as u16, GRID as u16);
        terrain.cells_mut_for_test()[5 * GRID + 5]
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_FORWARD_SIDE;
        terrain.cells_mut_for_test()[8 * GRID + 8]
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_STRUCTURAL;

        assert!(
            direct_at(&terrain, (5, 5)),
            "step-three threshold is five, so a structural probe's +4 remains direct"
        );
        terrain.cells_mut_for_test()[8 * GRID + 8].level = 1;
        assert!(
            !direct_at(&terrain, (5, 5)),
            "the same +1 probe becomes +5 only after the exact four-level correction"
        );
    }

    #[test]
    fn find_nearby_bridge_projection_ignores_structural_probe_without_forward_candidate() {
        const GRID: usize = 20;
        let mut terrain = flat_terrain(GRID as u16, GRID as u16);
        terrain.cells_mut_for_test()[8 * GRID + 8].level = 1;
        terrain.cells_mut_for_test()[8 * GRID + 8]
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_STRUCTURAL;

        assert!(
            direct_at(&terrain, (5, 5)),
            "probe structural bit is ignored while candidate 0x1000 is clear"
        );
        terrain.cells_mut_for_test()[5 * GRID + 5]
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_FORWARD_SIDE;
        assert!(
            !direct_at(&terrain, (5, 5)),
            "the same probe contributes four only after candidate 0x1000 is set"
        );
    }

    #[test]
    fn find_nearby_bridge_projection_changes_collection_stop_and_frame_pool_exactly() {
        const GRID: usize = 20;
        let seed = (5, 5);

        let baseline = flat_terrain(GRID as u16, GRID as u16);
        let baseline_path = PathGrid::from_resolved_terrain(&baseline);
        let mut baseline_query = base_query(&baseline, &baseline_path);
        baseline_query.radius_cap = 2;
        let baseline_candidates =
            collect_candidates(seed, &baseline_query, NearbySearchOptions::default());
        assert_eq!(baseline_candidates.len(), 2);
        assert!(baseline_candidates.iter().all(|candidate| candidate.direct));
        assert_eq!(
            find_nearby_passable_cell(seed, &baseline_query, 0),
            Some((5, 5))
        );
        assert_eq!(
            find_nearby_passable_cell(seed, &baseline_query, 1),
            Some((5, 5))
        );

        let mut projected = flat_terrain(GRID as u16, GRID as u16);
        let projected_path = PathGrid::from_resolved_terrain(&projected);
        projected.cells_mut_for_test()[5 * GRID + 5]
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_FORWARD_SIDE;
        projected.cells_mut_for_test()[6 * GRID + 6]
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_STRUCTURAL;
        let mut projected_query = base_query(&projected, &projected_path);
        projected_query.radius_cap = 2;

        let projected_candidates =
            collect_candidates(seed, &projected_query, NearbySearchOptions::default());
        assert_eq!(
            projected_candidates.len(),
            10,
            "two indirect radius-zero entries defer early-stop through ring one"
        );
        assert!(
            projected_candidates[..2]
                .iter()
                .all(|candidate| !candidate.direct)
        );
        assert!(
            projected_candidates[2..]
                .iter()
                .all(|candidate| candidate.direct)
        );

        for (frame, expected) in square_ring_cells(seed, 1).enumerate() {
            assert_eq!(
                find_nearby_passable_cell(seed, &projected_query, frame as u32),
                cell_to_u16(expected),
                "frame modulo must walk the final direct pool in ring order"
            );
        }
    }

    #[test]
    fn find_nearby_slope_keeps_the_cell_under_the_rise_indirect() {

        const GRID: usize = 20;
        let mut terrain = flat_terrain(GRID as u16, GRID as u16);
        let walls = crate::sim::overlay_grid::test_wall_overlays(&mut terrain, &[(5, 5)]);
        terrain.cells_mut_for_test()[5 * GRID + 5].level = 2;
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);
        q.overlay_grid = Some(&walls);

        let candidates = collect_candidates((5, 5), &q, NearbySearchOptions::default());
        let occluded = candidates
            .iter()
            .find(|c| c.cell == (4, 4))
            .expect("(4,4) is collected on ring 1");
        assert!(
            !occluded.direct,
            "(4,4) sits under a +2 rise one diagonal step south-east"
        );
        assert!(
            candidates
                .iter()
                .filter(|c| c.cell != (4, 4))
                .all(|c| c.direct),
            "every other ring-1 cell is on flat ground and stays direct"
        );
        for frame in 0..12u32 {
            assert_ne!(
                find_nearby_passable_cell((5, 5), &q, frame),
                Some((4, 4)),
                "frame {frame}: the direct pool is non-empty, so the occluded cell is never picked"
            );
        }
    }

    #[test]
    fn find_nearby_bridge_aware_zone_arms_the_early_out_without_the_projection() {

        let terrain = diagonal_ramp_terrain(20, 20);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);

        let unarmed = collect_candidates((8, 8), &q, NearbySearchOptions::default());
        assert_eq!(unarmed.len(), MAX_CANDIDATES);
        assert!(unarmed.iter().all(|c| !c.direct));

        q.passability.bridge_aware_zone = true;
        let armed = collect_candidates((8, 8), &q, NearbySearchOptions::default());
        assert_eq!(armed.len(), 2, "ring 0 alone arms the early-out");
        assert!(
            armed.iter().all(|c| !c.direct),
            "bridge-aware collection stores no projection classification"
        );
    }

    #[test]
    fn find_nearby_calls_occupancy_with_skip_reservation() {

        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::{CellListInsertion, OccupancyGrid};
        let terrain = flat_terrain(5, 5);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut occupancy = OccupancyGrid::new();
        occupancy.add(
            2,
            2,
            7,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        let entities = EntityStore::new();
        let mut q = base_query(&terrain, &path_grid);
        q.check_occupancy = true;
        q.occupancy = Some(&occupancy);
        q.entities = Some(&entities);

        let found = find_nearby_passable_cell((2, 2), &q, 0);

        assert!(found.is_some());
        assert_ne!(found, Some((2, 2)));
    }

    #[test]
    fn find_nearby_allow_bridge_filters_after_passability() {

        let mut terrain = flat_terrain(3, 3);
        terrain.cells_mut_for_test()[3 + 1].bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        let path_grid = PathGrid::from_resolved_terrain(&terrain);

        let mut q = base_query(&terrain, &path_grid);
        q.allow_bridge_cells = false;
        let found = find_nearby_passable_cell((1, 1), &q, 0);

        assert!(found.is_some());
        assert_ne!(found, Some((1, 1)));

        q.allow_bridge_cells = true;
        assert!(find_nearby_passable_cell((1, 1), &q, 0).is_some());
    }

    #[test]
    fn find_nearby_overlay_rejection_is_a_caller_argument() {

        const ORE_OVERLAY_ID: u8 = 102;
        let terrain = flat_terrain(5, 5);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut overlay = OverlayGrid::new(5, 5);
        overlay.place_overlay(2, 2, ORE_OVERLAY_ID, 0);
        let mut q = base_query(&terrain, &path_grid);
        q.overlay_grid = Some(&overlay);

        assert_eq!(
            find_nearby_passable_cell((2, 2), &q, 0),
            Some((2, 2)),
            "the overlay-allowed attempt keeps the ore cell"
        );
        let rejecting = NearbySearchOptions {
            reject_any_overlay: true,
        };
        let found = find_nearby_passable_cell_with_options((2, 2), &q, rejecting, 0)
            .expect("clear ground exists on the next ring");
        assert_ne!(
            found,
            (2, 2),
            "the overlay-rejecting attempt must walk off the ore cell"
        );
    }

    #[test]
    fn find_nearby_height_gate_drops_candidates_more_than_one_level_from_seed() {

        let mut terrain = flat_terrain(5, 5);
        let walls = crate::sim::overlay_grid::test_wall_overlays(&mut terrain, &[(2, 2)]);
        terrain.cells_mut_for_test()[5 + 2].level = 3;
        terrain.cells_mut_for_test()[2 * 5 + 1].level = 1;
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);
        q.overlay_grid = Some(&walls);

        let without_gate: Vec<(i32, i32)> =
            collect_candidates((2, 2), &q, NearbySearchOptions::default())
                .into_iter()
                .map(|c| c.cell)
                .collect();
        assert!(without_gate.contains(&(2, 1)));
        assert!(without_gate.contains(&(1, 2)));

        q.check_height = true;
        let with_gate: Vec<(i32, i32)> =
            collect_candidates((2, 2), &q, NearbySearchOptions::default())
                .into_iter()
                .map(|c| c.cell)
                .collect();
        assert!(
            !with_gate.contains(&(2, 1)),
            "a candidate three levels from the seed must be rejected"
        );
        assert!(
            with_gate.contains(&(1, 2)),
            "a candidate one level from the seed must survive"
        );
    }

    #[test]
    fn find_nearby_selection_is_bit_identical_across_runs() {

        let terrain = flat_terrain(11, 11);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let q = base_query(&terrain, &path_grid);
        let run = |seed: (i32, i32)| -> Vec<Option<(u16, u16)>> {
            (0..40u32)
                .map(|f| find_nearby_passable_cell(seed, &q, f))
                .collect()
        };
        assert_eq!(run((5, 5)), run((5, 5)));
    }

    #[test]
    fn find_nearby_occupancy_rejects_a_footprint_corner_off_the_diamond() {
        use crate::sim::cell_rect::PlayfieldBounds;

        let bounds = PlayfieldBounds {
            base: 10,
            off_fc: 2,
            off_100: 1,
            off_104: 10,
            off_108: 6,
        };
        let terrain = flat_terrain(30, 30);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);
        q.footprint = NearbyFootprint::new(2, 2);
        q.radius_cap = 1;
        q.playfield_bounds = Some(bounds);

        assert_eq!(find_nearby_passable_cell((13, 12), &q, 0), Some((13, 12)));
        q.check_occupancy = true;
        assert_eq!(find_nearby_passable_cell((13, 12), &q, 0), None);
        q.check_occupancy = false;
        q.playfield_bounds = None;
        assert_eq!(
            find_nearby_passable_cell((13, 12), &q, 0),
            None,
            "missing bounds must not approximate MapClass with a rectangle"
        );
    }

    fn track_blocked_but(width: u16, height: u16, open: &[(u16, u16)]) -> ResolvedTerrainGrid {
        let mut terrain = flat_terrain(width, height);
        for cell in terrain.cells_mut_for_test() {
            cell.ground_walk_blocked = true;
            cell.base_ground_walk_blocked = true;
            cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
            cell.base_speed_costs.track =
                Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
        }
        for &(x, y) in open {
            let cell = terrain.cell_mut_for_test(x, y).expect("open cell");
            cell.ground_walk_blocked = false;
            cell.base_ground_walk_blocked = false;
            cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
            cell.base_speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        }
        terrain
    }

    #[test]
    fn find_nearby_radius_cap_bounds_the_rings_searched() {
        let terrain = track_blocked_but(40, 40, &[(8, 8)]);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);
        for (size, found) in [((20, 20), Some((8, 8))), ((6, 6), None), ((-10, 10), None)] {
            q.radius_cap = map_owned_radius_cap(size.0, size.1);
            assert_eq!(
                find_nearby_passable_cell((20, 20), &q, 0),
                found,
                "{size:?}"
            );
        }
    }

    #[test]
    fn find_nearby_anchor_gate_skips_an_earlier_off_diamond_candidate() {

        let terrain = track_blocked_but(40, 40, &[(7, 2), (7, 6)]);
        let path_grid = PathGrid::from_resolved_terrain(&terrain);
        let mut q = base_query(&terrain, &path_grid);
        q.playfield_bounds = Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 10,
            off_fc: 2,
            off_100: 1,
            off_104: 10,
            off_108: 6,
        });
        assert_eq!(find_nearby_passable_cell((9, 4), &q, 0), Some((7, 6)));
        q.playfield_bounds = Some(covering_bounds());
        assert_eq!(
            find_nearby_passable_cell((9, 4), &q, 0),
            Some((7, 2)),
            "without the gate, ring order puts (7,2) first"
        );
    }
}
