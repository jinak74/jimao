use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::native_x87::distance_3d_leptons;

const AT_AIRFIELD_LEPTONS: i32 = 0x100;

pub(crate) fn aircraft_find_nearest_friendly_airfield(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> (i16, i16) {
    let terrain = resolved_terrain;
    let entity = entities
        .get(id)
        .expect("Find_Nearest_Friendly_Airfield owner");
    let owner = entity.owner();
    let own = ground_pose::object_get_coords(entity, terrain);
    let own_cell = map_coords(entity);
    let distance = |other: &crate::sim::game_entity::GameEntity| {
        let coords = ground_pose::object_get_coords(other, terrain);
        distance_3d_leptons([own.x, own.y, own.z], [coords.x, coords.y, coords.z])
    };
    let docks = interner
        .object_type(entity.type_ref(), rules)
        .map_or(&[][..], |object| object.dock.as_slice());
    let mut best = None;
    if let Some(first) = docks.first() {
        let buildings = houses
            .get(&owner)
            .map_or(&[][..], |house| house.base_projection().buildings());
        for &building in buildings {
            let Some(building) = entities.get(building) else {
                continue;
            };
            if building.lifecycle.in_limbo() {
                continue;
            }
            let mut d = distance(building);
            if interner
                .resolve(building.type_ref())
                .eq_ignore_ascii_case(first)
            {
                d /= 4;
            }
            if best.is_some_and(|(best, _)| d >= best) {
                continue;
            }
            if let Some(cell) = airfield_search(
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
                map_coords(building),
                3,
            ) {
                best = Some((d, cell));
            }
        }
        match best {
            Some((d, _)) if d < AT_AIRFIELD_LEPTONS => {
                return airfield_search(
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
                    own_cell,
                    1,
                )
                .unwrap_or((0, 0));
            }
            Some((_, cell)) => return cell,
            None => {}
        }
    }
    for other in entities.values() {
        if other.stable_id() == id || other.lifecycle.in_limbo() || other.owner() != owner {
            continue;
        }
        let d = distance(other);
        if best.is_some_and(|(best, _)| d >= best) {
            continue;
        }
        if let Some(cell) = airfield_search(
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
            map_coords(other),
            1,
        ) {
            best = Some((d, cell));
        }
    }
    best.map_or(own_cell, |(_, cell)| cell)
}

pub(crate) fn aircraft_nearest_friendly_airfield_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> crate::sim::components::NavTargetRef {
    let cell = aircraft_find_nearest_friendly_airfield(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        id,
        rules,
    );
    let (x, y) = terrain.map_or(cell, |t| t.native_cell_coord(t.native_cell_identity(cell)));
    crate::sim::components::NavTargetRef::cell(x as u16, y as u16)
}

pub(crate) fn aircraft_find_docking_bay(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let entity = substrate.entities.get(id)?;
    let airport_bound = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.airport_bound);
    let cached = entity.ammo().and_then(|ammo| ammo.dock());
    if airport_bound && let Some(cached) = cached {
        if crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            cached,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::default(),
            rules,
        ) == crate::sim::radio::RadioResponse::Roger
        {
            return Some(cached);
        }
        substrate.set_aircraft_dock(id, None);
    }
    let type_ref = substrate.entities.get(id)?.type_ref();
    let dock_types = &interner.object_type(type_ref, rules)?.dock;
    let dock = crate::sim::miner::miner_system::find_docking_bay(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        production,
        terrain_objects,
        session,
        alliances,
        lifecycle_test_events,
        houses,
        zone_grid,
        terrain,
        ares_tunnels,
        rules,
        id,
        dock_types,
        false,
        false,
    );
    substrate.set_aircraft_dock(id, dock);
    dock
}

fn airfield_search(
    playfield_bounds: Option<PlayfieldBounds>,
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
    seed: (i16, i16),
    size: i32,
) -> Option<(i16, i16)> {
    let terrain = resolved_terrain?;
    let zone = zone_grid.and_then(|zones| {
        zones.get_zone_id_native(
            terrain,
            (seed.0 as u16, seed.1 as u16),
            MovementZone::Normal,
            false,
        )
    });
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
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Foot,
                required_zone_id: zone,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::new(size, size),
        ),
    )
    .filter(|cell| *cell != (0, 0))
    .map(|(x, y)| (x as i16, y as i16))
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn set_aircraft_dock(&mut self, id: u64, dock: Option<u64>) {
        if let Some(entity) = self.entities.get_mut(id) {
            let note = entity.note_names();
            if let Some(ammo) = entity.ammo_mut() {
                ammo.set_dock(dock, note);
            }
        }
    }
}

fn map_coords(entity: &crate::sim::game_entity::GameEntity) -> (i16, i16) {
    crate::sim::movement::coord_cell(ground_pose::position_world_coord(&entity.position))
}
