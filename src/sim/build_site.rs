use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_upgrades::can_install_building_upgrade;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::debug_flags_for;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::unit_mark_up_raw_cleared;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::locomotor_owner::locomotor_occupation_cleared;
use crate::sim::movement::scatter_cell_contacts;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::occupancy::{CellObjectMember, RawCellKey};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::cell_objects;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::map_cell_in_bounds;

const FLAG_HIGH_BRIDGE: u32 = 0x100;

const FLAG_BRIDGE_BODY: u32 = 0x400;

const OCCUPATION_INFANTRY_OR_VEHICLE: u8 = 0x3F;

pub(crate) const OVERLAY_GASAND: u8 = 0;
pub(crate) const OVERLAY_GAWALL: u8 = 2;
pub(crate) const OVERLAY_NAWALL: u8 = 0x1A;

const OVERLAY_LASER_FENCE: u8 = 0x7E;

const WALL_DAMAGED_DATA: u8 = 0x10;

pub(crate) fn building_speed_type(ty: &ObjectType) -> Option<SpeedType> {
    ty.water_bound.then_some(SpeedType::Float)
}

pub struct LiftedUnit {
    id: u64,

    ground_cells: Vec<(u16, u16)>,
}

impl LiftedUnit {
    pub fn read(
        substrate: &ObjectSubstrate,
        path_grid: Option<&PathGrid>,
        terrain: Option<&ResolvedTerrainGrid>,
        id: u64,
    ) -> Self {
        let ground_cells = unit_mark_up_raw_cleared(&substrate.entities, path_grid, terrain, id)
            .into_iter()
            .chain(locomotor_occupation_cleared(
                substrate, path_grid, terrain, id,
            ))
            .filter(|&(_, layer)| layer != MovementLayer::Bridge)
            .map(|(at, _)| at)
            .collect();
        Self { id, ground_cells }
    }

    fn clears_ground(&self, cell: (u16, u16)) -> bool {
        self.ground_cells.contains(&cell)
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn can_place_building_at_for_test(
        &self,
        rules: &RuleSet,
        ty: &ObjectType,
        origin: (i16, i16),
    ) -> bool {
        can_place_building_at(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            rules,
            Some(rules.overlay_registry()),
            ty,
            origin,
            None,
            None,
            None,
        )
    }
}

pub(crate) fn can_place_building_at(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    ty: &ObjectType,
    origin: (i16, i16),
    house: Option<InternedId>,
    native_cells: Option<&NativeCellQuery<'_>>,
    lifted: Option<&LiftedUnit>,
) -> bool {
    if ty.place_anywhere {
        return true;
    }
    if origin == (0, 0) {
        return false;
    }
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let canonical = NativeCellQuery::canonical(terrain);
    let cells = native_cells.unwrap_or(&canonical);
    let speed = building_speed_type(ty);
    let mut refused = false;
    let mut admitted = false;
    for (dx, dy) in ty.foundation.cell_offsets() {
        let cell = cells.lookup((origin.0.wrapping_add(dx), origin.1.wrapping_add(dy)));
        if is_clear_to_build(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            resolved_terrain,
            overlays,
            rules,
            registry,
            cell,
            speed,
            Some(ty),
            house,
            Some(cells),
            lifted,
        ) {
            admitted = true;
        } else {
            refused = true;
        }
    }
    if resolved_to_tile(terrain, ty) {
        admitted
    } else {
        !refused
    }
}

pub(crate) fn is_clear_to_build(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    cell: NativeCellIdentity,
    speed: Option<SpeedType>,
    ty: Option<&ObjectType>,
    house: Option<InternedId>,
    native_cells: Option<&NativeCellQuery<'_>>,
    lifted: Option<&LiftedUnit>,
) -> bool {
    #[cfg(not(feature = "debug-tools"))]
    let _ = session;
    #[cfg(not(feature = "debug-tools"))]
    let _ = houses;
    #[cfg(not(feature = "debug-tools"))]
    let _ = debug_tools;

    if object_placement_scope_active(object_placement_scope_depth) {
        return true;
    }
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let canonical = NativeCellQuery::canonical(terrain);
    let cells = native_cells.unwrap_or(&canonical);
    if let Some(ty) = ty
        && !objects_admit(
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            rules,
            terrain,
            cell,
            ty,
            house,
            lifted,
        )
    {
        return false;
    }
    if !crate::sim::cell_rect::retained_cell_is_in_playfield(cell, playfield_bounds, cells) {
        return false;
    }

    #[cfg(feature = "debug-tools")]
    if ty.is_some()
        && house.is_some_and(|house| {
            debug_flags_for(session, debug_tools, houses, house).build_anywhere
        })
    {
        return true;
    }
    let flags = cells.flags(cell);
    let slope = cells.ground_fields(cell).1;
    if let NativeCellIdentity::Real(index) = cell {
        let (rx, ry) = (terrain.cells()[index].rx, terrain.cells()[index].ry);
        if let Some(overlay) = overlays.map(|grid| *grid.cell(rx, ry))
            && let Some(overlay_id) = overlay.overlay_id
        {
            return overlay_admits(
                rules,
                registry,
                overlay_id,
                overlay.overlay_data,
                overlay.wall_owner,
                ty,
                house,
                flags,
                slope,
            );
        }
    }

    let land = cells.land_type(cell) as u8;
    let semantics = rules.terrain_rules.semantics_for_land_type(land);
    match speed {
        None => {
            if flags & (FLAG_HIGH_BRIDGE | FLAG_BRIDGE_BODY) != 0 || slope != 0 {
                return false;
            }
            if ty.is_some_and(|ty| ty.naval) {

                terrain.native_cell_is_water_set_tile(cell)
            } else {
                semantics.is_some_and(|land| land.buildable)
            }
        }

        Some(speed) => semantics.is_some_and(|land| {
            land.cost_for_speed_type(speed)
                .is_none_or(|cost| !cost.is_zero())
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flush {

    Clear,

    Scattered,

    Blocked,
}

pub(crate) fn flush_for_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    ty: &ObjectType,
    origin: (i16, i16),
    house: InternedId,
) -> Flush {
    if origin == (0, 0) {
        return Flush::Clear;
    }
    let wall_tower = rules
        .general
        .building_types
        .wall_tower
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id));
    let mut scattered = false;
    for (dx, dy) in ty.foundation.cell_offsets() {
        let cell = (origin.0.wrapping_add(dx), origin.1.wrapping_add(dy));
        if !map_cell_in_bounds(playfield_bounds, playfield_size_height, cell) {
            continue;
        }
        let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
            continue;
        };
        let overlay = overlays.and_then(|grid| grid.cell(rx, ry).overlay_id);
        if overlay.is_some_and(|overlay| !(wall_tower && overlay == OVERLAY_GAWALL)) {
            return Flush::Blocked;
        }
        let Some(first) =
            cell_objects(occupancy, terrain_objects, (rx, ry), MovementLayer::Ground).next()
        else {
            continue;
        };
        let CellObjectMember::Entity(id) = first else {
            return Flush::Blocked;
        };
        let Some(object) = entities.get(id) else {
            continue;
        };
        let allied = alliances.is_allied(interner, object.owner(), house);
        if object.category() == EntityCategory::Structure {

            if can_install_building_upgrade(entities, interner, id, ty, house, rules) {
                continue;
            }
            return Flush::Blocked;
        }
        if !allied {
            return Flush::Blocked;
        }
        scattered = true;
        let own_cell =
            crate::sim::components::NavTargetRef::cell(object.position.rx(), object.position.ry());
        if object
            .navigation
            .nav_com()
            .is_some_and(|nav_com| nav_com != own_cell)
        {
            continue;
        }
        scatter_cell_contacts(
            occupancy,
            entities,
            &mut *call_follow_ups,
            interner,
            houses,
            cell,
            false,
            true,
            rules,
        );
    }
    if scattered {
        Flush::Scattered
    } else {
        Flush::Clear
    }
}

fn objects_admit(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: &RuleSet,
    terrain: &ResolvedTerrainGrid,
    cell: NativeCellIdentity,
    ty: &ObjectType,
    house: Option<InternedId>,
    lifted: Option<&LiftedUnit>,
) -> bool {
    let lifted_id = lifted.map(|lifted| lifted.id);
    let members: Vec<CellObjectMember> = match cell {
        NativeCellIdentity::Real(index) => {
            let cell = &terrain.cells()[index];
            cell_objects(
                occupancy,
                terrain_objects,
                (cell.rx, cell.ry),
                MovementLayer::Ground,
            )
            .filter(|member| Some(*member) != lifted_id.map(CellObjectMember::Entity))
            .collect()
        }

        NativeCellIdentity::Dummy => Vec::new(),
    };
    let lifted_bits = match (lifted, cell) {
        (Some(lifted), NativeCellIdentity::Real(index))
            if lifted.clears_ground((terrain.cells()[index].rx, terrain.cells()[index].ry)) =>
        {
            crate::sim::occupancy::VEHICLE_OCCUPATION_BIT
        }
        _ => 0,
    };
    let category = |member: &CellObjectMember| match *member {
        CellObjectMember::Entity(id) => entities.get(id).map(|e| e.category()),
        CellObjectMember::Terrain(_) => None,
    };
    let is_terrain = |member: &CellObjectMember| matches!(member, CellObjectMember::Terrain(_));
    let occupation_clear = || {
        let key = RawCellKey::from_native(terrain, cell);
        raw_occupation.bits_at(key, MovementLayer::Ground)
            & !lifted_bits
            & OCCUPATION_INFANTRY_OR_VEHICLE
            == 0
    };
    if ty.laser_fence {

        !members
            .iter()
            .any(|member| category(member) == Some(EntityCategory::Structure) || is_terrain(member))
    } else if ty.laser_fence_post || ty.gate {

        let aircraft = members
            .iter()
            .find(|member| category(member) == Some(EntityCategory::Aircraft))
            .copied();
        let blocker = aircraft
            .or_else(|| {
                let NativeCellIdentity::Real(index) = cell else {
                    return None;
                };
                let cell = &terrain.cells()[index];
                nearest_cell_object(
                    occupancy,
                    entities,
                    (cell.rx, cell.ry),
                    MovementLayer::Ground,
                    lifted_id,
                )
                .map(CellObjectMember::Entity)
            })
            .or_else(|| members.iter().find(|member| is_terrain(member)).copied());
        match blocker {
            None => occupation_clear(),
            Some(CellObjectMember::Entity(id)) => {
                entities.get(id).is_some_and(|e| {
                    e.category() == EntityCategory::Structure
                        && interner
                            .object_type(e.type_ref(), rules)
                            .is_some_and(|blocker| blocker.laser_fence)
                        && Some(e.owner()) == house
                }) && occupation_clear()
            }
            Some(CellObjectMember::Terrain(_)) => false,
        }
    } else if resolved_to_tile(terrain, ty) {

        let tile = terrain.native_cell_tile_index(cell);
        terrain.tile_allows_morph_placement(tile) == Ok(true)
            && !members
                .iter()
                .any(|member| category(member) == Some(EntityCategory::Structure))
    } else {

        members.is_empty() && occupation_clear()
    }
}

fn overlay_admits(
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    overlay_id: u8,
    overlay_data: u8,
    wall_owner: Option<InternedId>,
    ty: Option<&ObjectType>,
    house: Option<InternedId>,
    flags: u32,
    slope: u8,
) -> bool {
    let ares = rules.ares_form();
    if ares
        && ares_gate_on_wall(
            rules,
            registry,
            overlay_id,
            overlay_data,
            wall_owner,
            ty,
            house,
        )
    {
        return true;
    }
    let Some(ty) = ty else {
        return false;
    };
    if !ares {
        let damaged = || own_damaged_wall(registry, ty, overlay_id, overlay_data);
        let gates = &rules.general.building_types;
        if matches!(overlay_id, OVERLAY_GASAND | OVERLAY_GAWALL)
            && (damaged() || gates.stands_on_gdi_wall(&ty.id))
            && wall_owner == house
        {
            return true;
        }
        if overlay_id == OVERLAY_NAWALL
            && (damaged() || gates.stands_on_nod_wall(&ty.id))
            && wall_owner == house
        {
            return true;
        }
    }

    if ty.laser_fence
        && (overlay_id == OVERLAY_LASER_FENCE
            || registry.is_some_and(|registry| {
                match registry.tiberium_type_for_overlay(&rules.tiberium_types, overlay_id) {
                    Ok(class) => class.is_some(),
                    Err(error) => {

                        log::warn!("Cannot admit LaserFence over overlay {overlay_id}: {error}");
                        false
                    }
                }
            }))
    {
        return flags & (FLAG_HIGH_BRIDGE | FLAG_BRIDGE_BODY) == 0 && slope == 0;
    }
    false
}

fn own_damaged_wall(
    registry: Option<&OverlayTypeRegistry>,
    ty: &ObjectType,
    overlay_id: u8,
    overlay_data: u8,
) -> bool {
    overlay_data >= WALL_DAMAGED_DATA
        && ty
            .to_overlay
            .as_deref()
            .and_then(|name| registry?.id_for_name(name))
            == Some(overlay_id)
}

fn ares_gate_on_wall(
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    overlay_id: u8,
    overlay_data: u8,
    wall_owner: Option<InternedId>,
    ty: Option<&ObjectType>,
    house: Option<InternedId>,
) -> bool {
    if house != wall_owner {
        return false;
    }
    if let Some(ty) = ty {
        let wall = registry
            .and_then(|registry| registry.flags(overlay_id))
            .is_some_and(|flags| flags.wall);
        if (ty.gate && wall) || own_damaged_wall(registry, ty, overlay_id, overlay_data) {
            return true;
        }
    }
    let is = |name: &Option<String>| match (name.as_deref(), ty) {
        (None, None) => true,
        (Some(name), Some(ty)) => name.eq_ignore_ascii_case(&ty.id),
        _ => false,
    };
    let types = &rules.general.building_types;
    match overlay_id {
        OVERLAY_GASAND | OVERLAY_GAWALL => {
            [&types.wall_tower, &types.gdi_gate_one, &types.gdi_gate_two]
                .into_iter()
                .any(is)
        }
        OVERLAY_NAWALL => [&types.nod_gate_one, &types.nod_gate_two]
            .into_iter()
            .any(is),
        _ => false,
    }
}

pub(crate) fn resolved_to_tile(terrain: &ResolvedTerrainGrid, ty: &ObjectType) -> bool {
    ty.to_tile.as_deref().is_some_and(|name| {
        terrain
            .resolve_registered_tile_name(name)
            .ok()
            .flatten()
            .is_some()
    })
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "build_site_tests.rs"]
mod tests;
