#[cfg(all(test, tests_sim_world_a_b))]
use super::Simulation;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::combat_weapon;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::{ground_pose, target_cell_coord};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "aircraft_fire_location_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "aircraft_approach_tests.rs"]
mod approach_tests;

pub(super) struct LandingCellClaims {
    occupied: CellSet,

    reserved: Vec<usize>,
    reserved_dummy: bool,
    reserved_cells: CellSet,
}

pub(super) struct AircraftNavClaims {

    cells: Vec<NativeCellIdentity>,

    objects: Vec<u64>,
}

impl AircraftNavClaims {

    pub(super) fn holds(&self, object: Option<u64>, cell: NativeCellIdentity) -> bool {
        match object {
            Some(object) => self.objects.binary_search(&object).is_ok(),
            None => self.cells.binary_search(&cell).is_ok(),
        }
    }
}

enum CellSet {
    Bitmap {
        min: (i32, i32),
        width: usize,
        height: usize,
        bits: Vec<u64>,
    },
    Sorted(Vec<(i16, i16)>),
}

impl CellSet {

    const MOST_BITMAP_CELLS: usize = 1 << 22;

    fn new(mut cells: Vec<(i16, i16)>) -> Self {
        let span = cells
            .iter()
            .fold(None::<(i32, i32, i32, i32)>, |span, &(x, y)| {
                let (x, y) = (i32::from(x), i32::from(y));
                Some(span.map_or((x, y, x, y), |(min_x, min_y, max_x, max_y)| {
                    (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
                }))
            });
        let Some((min_x, min_y, max_x, max_y)) = span else {
            return Self::Sorted(cells);
        };
        let width = (max_x - min_x + 1) as usize;
        let height = (max_y - min_y + 1) as usize;
        if width * height > Self::MOST_BITMAP_CELLS {
            cells.sort_unstable();
            cells.dedup();
            return Self::Sorted(cells);
        }
        let mut bits = vec![0u64; (width * height).div_ceil(64)];
        for (x, y) in cells {
            let index = (i32::from(y) - min_y) as usize * width + (i32::from(x) - min_x) as usize;
            bits[index / 64] |= 1 << (index % 64);
        }
        Self::Bitmap {
            min: (min_x, min_y),
            width,
            height,
            bits,
        }
    }

    fn contains(&self, cell: (i16, i16)) -> bool {
        match self {
            Self::Bitmap {
                min,
                width,
                height,
                bits,
            } => {
                let (dx, dy) = (i32::from(cell.0) - min.0, i32::from(cell.1) - min.1);
                if dx < 0 || dy < 0 || dx as usize >= *width || dy as usize >= *height {
                    return false;
                }
                let index = dy as usize * width + dx as usize;
                bits[index / 64] >> (index % 64) & 1 != 0
            }
            Self::Sorted(cells) => cells.binary_search(&cell).is_ok(),
        }
    }
}

pub(super) fn fire_location_center(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    target: NavTargetRef,
) -> Option<DriveCoord> {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    match target {
        NavTargetRef::Cell { rx, ry } => Some(target_cell_coord(rx, ry, cells.as_ref())),
        NavTargetRef::Object { id } => ground_pose::target_get_coords(
            crate::sim::combat::TargetKind::Entity(id),
            entities,
            voxel_anims,
            terrain_objects,
            cells.as_ref(),
        ),
    }
}

pub(crate) fn aircraft_find_fire_location(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    target: Option<NavTargetRef>,
    rules: &RuleSet,
) -> Option<NavTargetRef> {
    let target = target?;
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    if combat_weapon::aircraft_strafes(rules, object, entity.veterancy.rank()) {
        return Some(target);
    }
    let range = combat_weapon::weapon_range(entity, object, 0, entities, rules, interner);
    let center = fire_location_center(entities, voxel_anims, terrain_objects, terrain, target)?;
    let destination = match target {
        NavTargetRef::Cell { .. } => None,
        NavTargetRef::Object { id } => entities
            .get(id)
            .filter(|e| {
                matches!(
                    e.category(),
                    EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                )
            })
            .and_then(|e| e.navigation.nav_com()),
    };
    let reference = destination
        .and_then(|d| fire_location_center(entities, voxel_anims, terrain_objects, terrain, d))
        .filter(|c| *c != (DriveCoord { x: 0, y: 0, z: 0 }))
        .unwrap_or_else(|| ground_pose::object_get_coords(entity, terrain));
    let check_shroud = session.uses_local_player_shroud() && !entity.is_mission_only();
    let mut claims = None;
    let mut radius = range.wrapping_sub(256);
    while radius > 256 {
        let mut best: Option<((i16, i16), i32)> = None;
        let mut previous = None;
        for direction in 0..16 {
            let xy = crate::util::native_trig::facing_step_world_xy(
                [center.x, center.y],
                direction << 12,
                radius,
            );
            let cell = ((xy[0] / 256) as i16, (xy[1] / 256) as i16);
            if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(cell.0), i32::from(cell.1)),
                playfield_bounds,
                terrain,
            ) {
                continue;
            }
            if check_shroud {
                let resolved =
                    terrain.map_or(cell, |t| t.native_cell_coord(t.native_cell_identity(cell)));
                if !session.current_house().is_some_and(|viewer| {
                    fog.is_ground_open(viewer, resolved.0 as u16, resolved.1 as u16)
                }) {
                    continue;
                }
            }
            if !aircraft_cell_free_for_landing(
                playfield_bounds,
                occupancy,
                entities,
                interner,
                terrain,
                id,
                cell,
                true,
                rules,
                &mut claims,
            ) {
                continue;
            }
            let distance = crate::util::native_x87::distance_3d_leptons(
                [xy[0], xy[1], 0],
                [reference.x, reference.y, 0],
            );
            if best.is_none_or(|(_, old)| distance < old) {
                previous = best.map(|(cell, _)| cell);
                best = Some((cell, distance));
            }
        }
        if let Some((best, _)) = best {
            let selected = if rng.next_range_i32_inclusive(0, 99) < 50 {
                best
            } else {
                previous.unwrap_or(best)
            };
            let resolved = terrain.map_or(selected, |t| {
                t.native_cell_coord(t.native_cell_identity(selected))
            });
            return Some(NavTargetRef::cell(resolved.0 as u16, resolved.1 as u16));
        }
        radius -= 256;
    }
    None
}

pub(super) fn aircraft_cell_free_for_landing(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    cell: (i16, i16),
    include_self: bool,
    rules: &RuleSet,
    claims: &mut Option<LandingCellClaims>,
) -> bool {
    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (i32::from(cell.0), i32::from(cell.1)),
        playfield_bounds,
        terrain,
    ) {
        return true;
    }
    let entity = entities.get(id).unwrap();
    let object = interner.object_type(entity.type_ref(), rules).unwrap();
    if object.spawned {
        let resolved = terrain.map_or(cell, |t| t.native_cell_coord(t.native_cell_identity(cell)));
        if nearest_cell_object(
            occupancy,
            entities,
            (resolved.0 as u16, resolved.1 as u16),
            crate::sim::movement::locomotor::MovementLayer::Ground,
            None,
        )
        .and_then(|other| entities.get(other))
        .is_some_and(|other| {
            other.spawn_manager().is_some()
                || interner
                    .object_type(other.type_ref(), rules)
                    .is_some_and(|object| object.spawned)
        }) {
            return true;
        }
    }
    if object.airport_bound {
        return true;
    }
    let skip = if object.carryall {
        match entity.navigation.nav_com() {
            Some(NavTargetRef::Object { id }) => entities
                .get(id)
                .filter(|e| e.category() == EntityCategory::Unit)
                .map(|e| e.stable_id()),
            _ => None,
        }
    } else {
        None
    };
    let identity = terrain.map(|t| t.native_cell_identity(cell));
    let own = (!include_self).then_some(id);
    let claims = claims.get_or_insert_with(|| landing_cell_claims(entities, terrain, skip, own));
    if claims.occupied.contains(cell) {
        return false;
    }
    match identity {
        Some(NativeCellIdentity::Real(index)) => claims.reserved.binary_search(&index).is_err(),
        Some(NativeCellIdentity::Dummy) => !claims.reserved_dummy,
        None => !claims.reserved_cells.contains(cell),
    }
}

fn landing_cell_claims(
    entities: &EntityStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    carried: Option<u64>,
    own: Option<u64>,
) -> LandingCellClaims {
    let terrain = resolved_terrain;
    let mut occupied = Vec::new();

    let mut reserved: Vec<usize> = Vec::new();
    let mut reserved_dummy = false;
    let mut reserved_cells = Vec::new();
    for category in [
        EntityCategory::Unit,
        EntityCategory::Infantry,
        EntityCategory::Aircraft,
    ] {
        for other in entities.values_of_category(category) {
            if carried == Some(other.stable_id())
                || own == Some(other.stable_id())
                || !other.lifecycle.cell_marked()
                || other.lifecycle.in_limbo()
            {
                continue;
            }
            let coord = ground_pose::position_world_coord(&other.position);
            occupied.push(((coord.x / 256) as i16, (coord.y / 256) as i16));
            if let Some(NavTargetRef::Cell { rx, ry }) = other.navigation.nav_com() {
                match terrain {
                    Some(t) => match t.native_fixed_cell_index(rx as i16, ry as i16) {
                        Some(index) => reserved.push(index),
                        None => reserved_dummy = true,
                    },
                    None => reserved_cells.push((rx as i16, ry as i16)),
                }
            }
        }
    }
    reserved.sort_unstable();
    reserved.dedup();
    LandingCellClaims {
        occupied: CellSet::new(occupied),
        reserved,
        reserved_dummy,
        reserved_cells: CellSet::new(reserved_cells),
    }
}

pub(super) fn aircraft_nav_claims(
    entities: &EntityStore,
    id: u64,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
) -> AircraftNavClaims {
    let mut cells = Vec::new();
    let mut objects = Vec::new();
    for other in entities.values_of_category(EntityCategory::Aircraft) {
        if other.stable_id() == id || !other.lifecycle.object_alive() || other.lifecycle.in_limbo()
        {
            continue;
        }
        match other.navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => {

                let reserved = terrain
                    .native_fixed_cell_index(rx as i16, ry as i16)
                    .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real);
                cells.push(reserved);
            }
            Some(NavTargetRef::Object { id }) => objects.push(id),
            None => {}
        }
    }
    cells.sort_unstable();
    cells.dedup();
    objects.sort_unstable();
    objects.dedup();
    AircraftNavClaims { cells, objects }
}
