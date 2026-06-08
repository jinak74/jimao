use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::mark_entity_put_leaving_discovery;
use crate::sim::world::lifecycle::unmark_entity_remove;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::{
    BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS, ground_height_leptons,
};

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Position {

    rx: u16,

    ry: u16,

    z: u8,

    #[serde(default)]
    exact_z_leptons: Option<i32>,

    sub_x: SimFixed,

    sub_y: SimFixed,
}

impl Position {

    pub const fn new(
        rx: u16,
        ry: u16,
        z: u8,
        exact_z_leptons: Option<i32>,
        sub_x: SimFixed,
        sub_y: SimFixed,
    ) -> Self {
        Self {
            rx,
            ry,
            z,
            exact_z_leptons,
            sub_x,
            sub_y,
        }
    }

    pub const fn rx(&self) -> u16 {
        self.rx
    }

    pub const fn ry(&self) -> u16 {
        self.ry
    }

    pub const fn z(&self) -> u8 {
        self.z
    }

    pub const fn exact_z_leptons(&self) -> Option<i32> {
        self.exact_z_leptons
    }

    pub const fn sub_x(&self) -> SimFixed {
        self.sub_x
    }

    pub const fn sub_y(&self) -> SimFixed {
        self.sub_y
    }

    pub fn put_location(&mut self, coord: DriveCoord) {
        self.put_world_xy([coord.x, coord.y]);
        self.put_z(coord.z);
    }

    pub(crate) fn put_world_xy(&mut self, xy: [i32; 2]) {
        let [x, y] = xy;
        let cell_x = crate::util::lepton::lepton_to_cell(x).clamp(0, i32::from(u16::MAX));
        let cell_y = crate::util::lepton::lepton_to_cell(y).clamp(0, i32::from(u16::MAX));
        self.rx = cell_x as u16;
        self.ry = cell_y as u16;
        self.sub_x = SimFixed::from_num(x.wrapping_sub(cell_x * 256));
        self.sub_y = SimFixed::from_num(y.wrapping_sub(cell_y * 256));
    }

    pub(crate) fn put_cell_offset(&mut self, sub_x: SimFixed, sub_y: SimFixed) {
        self.sub_x = sub_x;
        self.sub_y = sub_y;
    }

    pub(crate) fn put_z(&mut self, z: i32) {
        self.exact_z_leptons = Some(z);
    }

    pub(crate) fn set_height(
        &mut self,
        on_bridge: bool,
        height: i32,
        terrain: Option<&ResolvedTerrainGrid>,
        path_grid: Option<&PathGrid>,
    ) {
        let world_xy = position_world_xy(self);
        if on_bridge && let Some(deck) = corrected_deck_z_at_xy(world_xy, terrain) {
            self.put_z(deck.wrapping_add(height));
            return;
        }
        let ground = ground_at(world_xy, terrain, path_grid).unwrap_or(Ok(0));
        if let Some(ground) = supported_ground(ground, world_xy) {
            self.put_z(z_at_height(ground, height, on_bridge));
        }
    }

    pub(crate) fn store_cell_level(&mut self, cell_level: u8, on_bridge: bool) {
        self.z = super::movement_bridge::stored_level(cell_level, on_bridge);
    }

    pub(crate) fn store_cell_level_on_deck(
        &mut self,
        cell_level: u8,
        on_bridge: bool,
        deck: Option<i16>,
    ) {
        match deck.filter(|_| on_bridge) {
            Some(deck) => self.store_cell_level(deck as u8, false),
            None => self.store_cell_level(cell_level, on_bridge),
        }
    }

    pub(crate) fn put_location_with_level(&mut self, coord: DriveCoord) {
        self.put_location(coord);
        self.z = (coord.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS) as u8;
    }

    pub(crate) fn at_location_with_level(mut self, coord: DriveCoord) -> Self {
        self.put_location_with_level(coord);
        self
    }

    pub(crate) fn copy_level_from(&mut self, owner: &Position) {
        self.z = owner.z;
    }

    pub(crate) fn copy_from(&mut self, other: Position) {
        *self = other;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rx_for_test(&mut self, rx: u16) {
        self.rx = rx;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ry_for_test(&mut self, ry: u16) {
        self.ry = ry;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_z_for_test(&mut self, z: u8) {
        self.z = z;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_exact_z_leptons_for_test(&mut self, exact_z_leptons: Option<i32>) {
        self.exact_z_leptons = exact_z_leptons;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sub_x_for_test(&mut self, sub_x: SimFixed) {
        self.sub_x = sub_x;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sub_y_for_test(&mut self, sub_y: SimFixed) {
        self.sub_y = sub_y;
    }
}

pub(crate) fn object_navigation_cell(
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<(i16, i16), String> {
    let cell = object_navigation_cell_identity(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        resolved_terrain,
        id,
        rules,
    )?;
    let terrain = resolved_terrain.ok_or("Object navigation-cell query requires the native map")?;
    Ok(terrain.native_cell_coord(cell))
}

pub(crate) fn object_navigation_cell_identity(
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<NativeCellIdentity, String> {
    let coordinate = navigation_target_coordinate(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        resolved_terrain,
        crate::sim::components::NavTargetRef::object(id),
        None,
        rules,
    )?;
    let terrain = resolved_terrain.ok_or("Object navigation-cell query requires the native map")?;
    Ok(navigation_cell_lookup(
        coordinate,
        &NativeCellQuery::canonical(terrain),
    ))
}

pub(crate) fn set_object_z(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    z: i32,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let marked = substrate
        .entities
        .get(id)
        .expect("SetZ owner exists")
        .lifecycle
        .cell_marked();
    if marked {
        foot_mark_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            id,
            rules,
            registry,
        );
    }
    substrate.entities.get_mut(id).unwrap().position.put_z(z);
    if marked {
        foot_mark_put(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            rules,
            registry,
        );
    }
}

pub fn query_ground_height(cells: &NativeCellQuery<'_>, point: DriveCoord) -> Result<i32, String> {
    let cell = cells.lookup_world(point.x, point.y);
    ground_height_in_cell(cells, cell, point)
}

fn ground_height_in_cell(
    cells: &NativeCellQuery<'_>,
    cell: NativeCellIdentity,
    point: DriveCoord,
) -> Result<i32, String> {
    let (level, slope) = cells.ground_fields(cell);
    ground_height_leptons(level, slope, point.x, point.y)
        .map_err(|error| format!("native ground query: {error:?}"))
}

pub fn query_surface_z(
    cells: &NativeCellQuery<'_>,
    point: DriveCoord,
    on_bridge: bool,
) -> Result<i32, String> {
    let cell = cells.lookup_world(point.x, point.y);
    if on_bridge && let Some(deck) = corrected_deck_z(cells.terrain(), cell) {
        return Ok(deck);
    }
    let ground = ground_height_in_cell(cells, cell, point)?;
    Ok(z_at_height(ground, 0, on_bridge))
}

pub(crate) fn deck_surface_z(
    cells: &NativeCellQuery<'_>,
    cell: NativeCellIdentity,
    ground: i32,
) -> i32 {
    corrected_deck_z(cells.terrain(), cell).unwrap_or_else(|| z_at_height(ground, 0, true))
}

pub fn query_object_cell(cells: &NativeCellQuery<'_>, physical: DriveCoord) -> NativeCellIdentity {
    let _ = cells.lookup_world(physical.x, physical.y);
    cells.lookup_world(physical.x, physical.y)
}

pub(crate) fn query_object_cell_height(
    cells: &NativeCellQuery<'_>,
    physical: DriveCoord,
    on_bridge: bool,
) -> i32 {
    let cell = query_object_cell(cells, physical);
    if on_bridge && let Some(deck) = cells.terrain().corrected_high_bridge_deck_at(cell) {
        return i32::from(deck);
    }
    i32::from(cells.ground_fields(cell).0 as i8) + if on_bridge { 4 } else { 0 }
}

pub(crate) fn terrain_projection_differs(cells: &NativeCellQuery<'_>, [x, y]: [i32; 2]) -> bool {
    let cell = (
        i32::from(crate::util::lepton::lepton_to_cell_packed(x)),
        i32::from(crate::util::lepton::lepton_to_cell_packed(y)),
    );
    crate::sim::find_nearby_cell::project_world_coordinate_with_terrain(
        x,
        y,
        Some(cells.terrain()),
        |cx, cy| cells.projection_view(cx, cy),
    ) != cell
}

pub(crate) fn event_hidden_flat_cell(
    entities: &crate::sim::entity_store::EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> bool {
    let (Some(terrain), Some(actor)) = (resolved_terrain, entities.get(id)) else {
        return false;
    };
    if actor.on_bridge() {
        return false;
    }
    let cells = NativeCellQuery::canonical(terrain);
    let [x, y] = position_world_xy(&actor.position);
    cells.ground_fields(cells.lookup_world(x, y)).1 == 0
        && terrain_projection_differs(&cells, [x, y])
}

pub(crate) fn navigation_should_be_on_bridge(
    cells: &NativeCellQuery<'_>,
    navigation: DriveCoord,
    current: DriveCoord,
    on_bridge: bool,
    in_tube: bool,
) -> Result<bool, String> {
    if in_tube {
        return Ok(false);
    }
    let head_cell = cells.lookup_world(navigation.x, navigation.y);
    let head_ground = ground_height_in_cell(cells, head_cell, navigation)?;
    let current_cell = cells.lookup_world(current.x, current.y);
    let current_ground = ground_height_in_cell(cells, current_cell, current)?;
    if !on_bridge && current_ground.wrapping_sub(head_ground) > 3 * GROUND_LEVEL_HEIGHT_LEPTONS {
        return Ok(cells.flags(cells.lookup_world(navigation.x, navigation.y)) & 0x100 != 0);
    }
    if on_bridge && head_ground.wrapping_sub(current_ground) > 3 * GROUND_LEVEL_HEIGHT_LEPTONS {

        return Ok(adjacent_matching_bridge_decks(
            cells,
            current_cell,
            head_cell,
        ));
    }
    Ok(on_bridge)
}

fn adjacent_matching_bridge_decks(
    cells: &NativeCellQuery<'_>,
    current: NativeCellIdentity,
    head: NativeCellIdentity,
) -> bool {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;

    let terrain = cells.terrain();
    let current_deck = terrain.corrected_high_bridge_deck_at(current);
    let head_deck = terrain.corrected_high_bridge_deck_at(head);
    if current_deck.is_none() && head_deck.is_none() {
        return false;
    }
    if !matches!(
        (current, head),
        (NativeCellIdentity::Real(_), NativeCellIdentity::Real(_))
    ) || cells.flags(current) & BRIDGE_FLAG_STRUCTURAL == 0
        || cells.flags(head) & BRIDGE_FLAG_STRUCTURAL == 0
    {
        return false;
    }
    let (x, y) = cells.coord(current);
    let (hx, hy) = cells.coord(head);
    let stock_deck = |cell| {
        i16::from(cells.ground_fields(cell).0 as i8)
            + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16
    };
    x.abs_diff(hx).max(y.abs_diff(hy)) == 1
        && current_deck.unwrap_or_else(|| stock_deck(current))
            == head_deck.unwrap_or_else(|| stock_deck(head))
}

pub fn position_world_xy(position: &Position) -> [i32; 2] {
    [
        i32::from(position.rx())
            .wrapping_mul(256)
            .wrapping_add(position.sub_x().to_num::<i32>()),
        i32::from(position.ry())
            .wrapping_mul(256)
            .wrapping_add(position.sub_y().to_num::<i32>()),
    ]
}

pub(crate) fn foot_set_location(
    entities: &mut crate::sim::entity_store::EntityStore,
    id: u64,
    coord: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let changed = position_world_coord(&entity.position) != coord;
    entity.position.put_location(coord);
    if changed {

        if rules.ares_form()
            && let Some(eater) = entities.get(id).and_then(|victim| victim.parasite.eater())
        {
            foot_set_location(entities, eater, coord, rules, interner);
        }
        crate::sim::passenger::open_topped_riders_follow(entities, id, rules, interner);
    }
}

pub fn position_world_coord(position: &Position) -> DriveCoord {
    let [x, y] = position_world_xy(position);
    DriveCoord {
        x,
        y,
        z: position.exact_z_leptons().unwrap_or_else(|| {
            i32::from(position.z() as i8) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
        }),
    }
}

pub fn object_world_z_leptons(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> i32 {
    entity
        .position
        .exact_z_leptons()
        .unwrap_or_else(|| object_ground_z_leptons(entity, terrain))
}

pub(crate) fn object_ground_z_leptons(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> i32 {
    let [x, y] = position_world_xy(&entity.position);
    if entity.on_bridge()
        && let Some(deck) = corrected_deck_z_at_xy([x, y], terrain)
    {
        return deck;
    }
    terrain
        .and_then(|terrain| terrain.cell(entity.position.rx(), entity.position.ry()))
        .and_then(|cell| ground_height_leptons(cell.level, cell.slope_type, x, y).ok())
        .map(|ground| {
            ground.wrapping_add(if entity.on_bridge() {
                BRIDGE_DECK_HEIGHT_LEPTONS
            } else {
                0
            })
        })
        .unwrap_or_else(|| i32::from(entity.position.z() as i8) * GROUND_LEVEL_HEIGHT_LEPTONS)
}

pub fn building_render_order_parts(
    mut location: DriveCoord,
    turret_anim_is_voxel: bool,
    gate: bool,
) -> (DriveCoord, i32) {
    location.x = location.x.wrapping_sub(128);
    location.y = location.y.wrapping_sub(128);
    (
        location,
        i32::from(turret_anim_is_voxel) * 32 - i32::from(gate) * 16,
    )
}

fn foundation_center_xy(
    location: [i32; 2],
    foundation: &crate::rules::foundation::Foundation,
) -> [i32; 2] {
    let (width, height) = foundation.dimensions();
    [
        location[0].wrapping_add(i32::from(width).wrapping_mul(128).wrapping_sub(128)),
        location[1].wrapping_add(i32::from(height).wrapping_mul(128).wrapping_sub(128)),
    ]
}

pub fn object_center_xy(entity: &crate::sim::game_entity::GameEntity) -> [i32; 2] {
    let location = position_world_xy(&entity.position);
    if entity.category() == crate::map::entities::EntityCategory::Structure {
        foundation_center_xy(location, entity.seldom.type_facts.foundation())
    } else {
        location
    }
}

pub fn object_location(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> DriveCoord {
    let [x, y] = position_world_xy(&entity.position);
    DriveCoord {
        x,
        y,
        z: object_world_z_leptons(entity, terrain),
    }
}

pub fn object_get_coords(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
) -> DriveCoord {
    let [x, y] = object_center_xy(entity);
    DriveCoord {
        x,
        y,
        z: object_world_z_leptons(entity, terrain),
    }
}

pub(crate) fn physical_cell_target(
    entities: &crate::sim::entity_store::EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<crate::sim::combat::TargetKind> {
    let actor = entities.get(id)?;
    let coord = position_world_coord(&actor.position);
    let cell = resolved_terrain.map_or(
        ((coord.x / 256) as i16, (coord.y / 256) as i16),
        |terrain| {
            let query = NativeCellQuery::canonical(terrain);
            terrain.native_cell_coord(query.lookup_world(coord.x, coord.y))
        },
    );
    Some(crate::sim::combat::TargetKind::Cell(
        cell.0 as u16,
        cell.1 as u16,
    ))
}

pub(crate) fn object_target_coords(
    entity: &crate::sim::game_entity::GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
    object_type: Option<&crate::rules::object_type::ObjectType>,
) -> DriveCoord {
    let mut coord = object_get_coords(entity, terrain);
    if entity.category() == crate::map::entities::EntityCategory::Structure
        && let Some(kind) = object_type
    {
        let [x, y, z] = kind.target_coord_offset();
        coord.x = coord.x.wrapping_add(x);
        coord.y = coord.y.wrapping_add(y);
        coord.z = coord.z.wrapping_add(z);
    }
    coord
}

pub fn target_get_coords(
    target: crate::sim::combat::TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    cells: Option<&NativeCellQuery<'_>>,
) -> Option<DriveCoord> {
    match target {
        crate::sim::combat::TargetKind::Cell(rx, ry) => {
            Some(super::navcom::retained_cell_coord(rx, ry, cells))
        }
        crate::sim::combat::TargetKind::Entity(id) => {
            if let Some(entity) = entities.get(id) {
                Some(object_get_coords(
                    entity,
                    cells.map(NativeCellQuery::terrain),
                ))
            } else {

                if let Some(terrain) = terrain_objects.objects().get(&id) {
                    let coord = terrain.world_coord();
                    return Some(DriveCoord {
                        x: coord.x,
                        y: coord.y,
                        z: coord.z,
                    });
                }
                let coord = voxel_anims.get(id)?.world_coord();
                Some(DriveCoord {
                    x: coord.x,
                    y: coord.y,
                    z: coord.z,
                })
            }
        }
    }
}

pub(crate) fn target_get_target_coords(
    target: crate::sim::combat::TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<DriveCoord> {
    match target {
        crate::sim::combat::TargetKind::Cell(..) => {
            target.cell_target_coord(terrain).map(|coord| DriveCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            })
        }
        crate::sim::combat::TargetKind::Entity(_) => target_get_coords(
            target,
            entities,
            voxel_anims,
            terrain_objects,
            terrain.map(NativeCellQuery::canonical).as_ref(),
        ),
    }
}

pub(crate) fn current_destination_coords(
    entity: &crate::sim::game_entity::GameEntity,
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<DriveCoord> {
    use crate::sim::{combat::TargetKind, mission::MissionType};
    let attacking = entity.mission.effective().known() == Some(MissionType::Attack);
    let target = if attacking {
        entity.attack_target.target()
    } else if entity.category() != crate::map::entities::EntityCategory::Structure {
        entity
            .navigation
            .nav_com_aux()
            .or(entity.navigation.nav_com())
            .map(TargetKind::from)
    } else {
        None
    };
    target.map_or_else(
        || Some(position_world_coord(&entity.position)),
        |target| target_get_target_coords(target, entities, voxel_anims, terrain_objects, terrain),
    )
}

pub(crate) fn object_distance_to(
    entities: &crate::sim::entity_store::EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    target: crate::sim::combat::TargetKind,
) -> Option<i32> {
    let cells = terrain.map(NativeCellQuery::canonical);
    let coords = |target| {
        target_get_coords(
            target,
            entities,
            voxel_anims,
            terrain_objects,
            cells.as_ref(),
        )
    };
    let from = coords(crate::sim::combat::TargetKind::Entity(id))?;
    let to = coords(target)?;
    let foundation = match target {
        crate::sim::combat::TargetKind::Entity(target) => entities
            .get(target)
            .filter(|entity| entity.category() == crate::map::entities::EntityCategory::Structure)
            .map(|building| {
                let (width, height) = building.seldom.type_facts.foundation().dimensions();
                (i32::from(width), i32::from(height))
            }),
        crate::sim::combat::TargetKind::Cell(..) => None,
    };
    Some(crate::util::native_x87::object_distance(
        [from.x, from.y, from.z],
        [to.x, to.y, to.z],
        foundation,
    ))
}

fn ground_at(
    world_xy: [i32; 2],
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> Option<Result<i32, String>> {
    if let Some(terrain) = terrain {
        let point = DriveCoord {
            x: world_xy[0],
            y: world_xy[1],
            z: 0,
        };
        return Some(query_ground_height(
            &NativeCellQuery::canonical(terrain),
            point,
        ));
    }
    let rx = (world_xy[0] / 256) as i16;
    let ry = (world_xy[1] / 256) as i16;
    let cell = path_grid?.cell(rx as u16, ry as u16)?;
    Some(
        ground_height_leptons(cell.ground_level, cell.slope_type, world_xy[0], world_xy[1])
            .map_err(|error| format!("{error:?}")),
    )
}

fn supported_ground(ground: Result<i32, String>, world_xy: [i32; 2]) -> Option<i32> {
    ground
        .inspect_err(|error| log::warn!("ground pose at {world_xy:?}: {error}; retaining raw Z"))
        .ok()
}

pub(crate) fn ground_surface_z_at(
    world_xy: [i32; 2],
    on_bridge: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> Option<i32> {
    if on_bridge && let Some(deck) = corrected_deck_z_at_xy(world_xy, terrain) {
        return Some(deck);
    }
    let ground = supported_ground(ground_at(world_xy, terrain, path_grid)?, world_xy)?;
    Some(z_at_height(ground, 0, on_bridge))
}

fn corrected_deck_z_at_xy(
    world_xy: [i32; 2],
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<i32> {
    let [x, y] = world_xy;
    let packed = crate::util::lepton::lepton_to_cell_packed;
    let terrain = terrain?;
    let index = terrain.native_fixed_cell_index(packed(x), packed(y))?;
    corrected_deck_z(terrain, NativeCellIdentity::Real(index))
}

pub fn corrected_deck_z(terrain: &ResolvedTerrainGrid, cell: NativeCellIdentity) -> Option<i32> {
    terrain
        .corrected_high_bridge_deck_at(cell)
        .map(|level| i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS)
}

pub(crate) fn z_at_height(ground: i32, height: i32, on_bridge: bool) -> i32 {
    ground.wrapping_add(height).wrapping_add(if on_bridge {
        BRIDGE_DECK_HEIGHT_LEPTONS
    } else {
        0
    })
}

pub fn height_at_z(z: i32, ground: i32, on_bridge: bool) -> i32 {
    z.wrapping_sub(ground).wrapping_sub(if on_bridge {
        BRIDGE_DECK_HEIGHT_LEPTONS
    } else {
        0
    })
}

impl Simulation {

    pub fn foot_set_location_marked(
        &mut self,
        id: u64,
        coord: DriveCoord,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) {
        foot_set_location_marked(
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
            coord,
            rules,
            registry,
        )
    }
}

pub(crate) fn foot_set_location_marked(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    coord: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let marked = substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.lifecycle.cell_marked());
    if marked {
        foot_mark_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            id,
            rules,
            registry,
        );
    }
    foot_set_location(&mut substrate.entities, id, coord, rules, interner);
    if marked {
        foot_mark_put(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            rules,
            registry,
        );
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_object_height(
        &mut self,
        id: u64,
        height: i32,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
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
        )
    }
}

pub(crate) fn set_object_height(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    height: i32,
    rules: &crate::rules::ruleset::RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);
    let marked = substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.lifecycle.cell_marked());
    if marked {
        unmark_entity_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            session,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            &mut *structure_navigation_cells,
            &mut *resolved_terrain,
            bridge_state,
            &mut *overlay_grid,
            id,
            context.reborrow(),
        );
    }
    Simulation::set_object_height_unmarked(&mut *substrate, &*resolved_terrain, id, height);
    if marked {
        mark_entity_put_leaving_discovery(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            bridge_state,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            triggers,
            id,
            context,
        );
    }
}

impl Simulation {

    pub(crate) fn set_object_height_unmarked(
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        height: i32,
    ) {
        let Some(entity) = substrate.entities.get_mut(id) else {
            return;
        };
        let on_bridge = entity.on_bridge();
        entity
            .position
            .set_height(on_bridge, height, resolved_terrain.as_ref(), None);
    }
}

pub fn entity_navigation_cell_identity(
    entity: &crate::sim::game_entity::GameEntity,
    cells: &NativeCellQuery<'_>,
    rules: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Result<NativeCellIdentity, String> {
    let coordinate = super::navcom::object_navigation_coordinate(
        entity,
        None,
        Some(cells.terrain()),
        rules,
        || Err("a null requester has no coordinate".into()),
    )?;
    Ok(navigation_cell_lookup(coordinate, cells))
}

fn navigation_cell_lookup(
    coordinate: DriveCoord,
    cells: &NativeCellQuery<'_>,
) -> NativeCellIdentity {
    cells.lookup(((coordinate.x / 256) as i16, (coordinate.y / 256) as i16))
}
