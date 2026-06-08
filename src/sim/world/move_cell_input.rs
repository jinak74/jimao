use super::{ControlProjection, Simulation};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::{CellCoordinate, cell_center};
use crate::sim::cell_rect::{
    BurrowingContents, PlayfieldBounds, cell_is_in_playfield_height_aware_in_query,
};
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::{
    NearbyFootprint, NearbyQuery, PassabilityArgs, find_nearby_passable_cell, map_owned_radius_cap,
};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_current_coordinate;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::ground_pose;
use crate::sim::movement::ground_pose::query_ground_height as query_ground;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::pathfinding::zone_map::{ZoneGrid, ZoneQueryCell};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::object_entry::building_can_enter;
use crate::sim::world::object_entry::mover_can_enter;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::world_commands::local_takes_rally_point_with;
use crate::sim::world::world_orders::control_projection;
use crate::sim::world::world_orders::local_techno_controllable_with;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveAction {

    None,

    Move,

    NoMove,

    Harvest,

    EnterTunnel,
}

impl MoveAction {
    pub(crate) const fn native(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Move => 1,
            Self::NoMove => 2,
            Self::Harvest => 6,
            Self::EnterTunnel => 0x23,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellActionQuery {

    pub mouse_over: bool,

    pub shift: bool,
}

impl Simulation {

    pub fn cell_move_action(
        &self,
        viewer: InternedId,
        id: u64,
        cell: (u16, u16),
        query: CellActionQuery,
        rules: &RuleSet,
    ) -> Result<MoveAction, String> {
        cell_move_action(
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
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            viewer,
            id,
            cell,
            query,
            rules,
        )
    }
}

pub fn cell_move_action(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    viewer: InternedId,
    id: u64,
    cell: (u16, u16),
    query: CellActionQuery,
    rules: &RuleSet,
) -> Result<MoveAction, String> {
    cell_move_action_with(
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
        &control_projection(session, houses),
        viewer,
        id,
        cell,
        query,
        rules,
    )
}

impl Simulation {
    pub fn cell_move_action_with(
        &self,
        control: &ControlProjection<'_>,
        viewer: InternedId,
        id: u64,
        cell: (u16, u16),
        query: CellActionQuery,
        rules: &RuleSet,
    ) -> Result<MoveAction, String> {
        cell_move_action_with(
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
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            control,
            viewer,
            id,
            cell,
            query,
            rules,
        )
    }
}

pub fn cell_move_action_with(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    control: &ControlProjection<'_>,
    viewer: InternedId,
    id: u64,
    cell: (u16, u16),
    query: CellActionQuery,
    rules: &RuleSet,
) -> Result<MoveAction, String> {
    let entity = entities.get(id).ok_or("What_Action receiver disappeared")?;

    if rules.ares() && entity.deactivated.is_offline() {
        return Ok(MoveAction::None);
    }
    if entity.category() == EntityCategory::Structure {
        return building_cell_move_action(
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
            control,
            viewer,
            id,
            cell,
            query,
            rules,
        );
    }
    if !control.can_order(entity.owner()) {
        return Ok(MoveAction::None);
    }
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("What_Action receiver lacks its type")?;
    let terrain = resolved_terrain.ok_or("What_Action needs map cells")?;
    let cells = NativeCellQuery::isolated(terrain);
    let clicked = (cell.0 as i16, cell.1 as i16);
    let in_playfield = cell_is_in_playfield_height_aware_in_query(
        (i32::from(clicked.0), i32::from(clicked.1)),
        playfield_bounds,
        Some(terrain),
        Some(&cells),
    );
    let controllable =
        local_techno_controllable_with(entities, interner, session, houses, control, id, rules);
    let mut action = if entity.berserk.is_active()
        || entity.is_warped_out()
        || entity.is_warping_in()
        || !controllable
    {
        MoveAction::None
    } else {
        crate::sim::world::Simulation::techno_cell_move_rungs(
            object,
            in_playfield,
            query,
            rules,
            || {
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
                    resolved_terrain,
                    overlays,
                    ares_firestorm,
                    id,
                    clicked,
                    InfantryEntryArgs::REPAIR,
                    EntryQueryMode::CheckLocomotor,
                    rules,
                )
            },
        )?
    };
    let shroud_action = if action == MoveAction::None {
        None
    } else {
        foot_cell_shroud_rung(fog, &cells, viewer, object, clicked, in_playfield)?
    };
    let shrouded = shroud_action.is_some();
    if let Some(shroud_action) = shroud_action {
        action = shroud_action;
    }
    match entity.category() {

        EntityCategory::Unit if action == MoveAction::Move => {
            if !shrouded && unit_harvests_land(object, cells.land_type(cells.lookup(clicked))) {
                action = MoveAction::Harvest;
            } else if cells.is_tube_cell(cells.lookup(clicked)) {

                action = MoveAction::EnterTunnel;
            } else if entity.is_deployed() {
                action = MoveAction::None;
            }
        }
        EntityCategory::Infantry => {
            if object.jumpjet && matches!(action, MoveAction::Move | MoveAction::NoMove) {
                let cell = cells.lookup(clicked);
                if cells.is_near_tube_northwest(cell) || cells.is_at_tube_entrance(cell) {

                    action = MoveAction::None;
                }
            }
            if action == MoveAction::Move {
                if object.deployer && entity.infantry_deploy_doing() {
                    action = MoveAction::NoMove;
                } else if cells.is_tube_cell(cells.lookup(clicked)) {
                    action = MoveAction::EnterTunnel;
                }
            }
            if action == MoveAction::None && !object.jumpjet && controllable {
                action = MoveAction::NoMove;
            }
        }
        _ => {}
    }
    Ok(action)
}

impl Simulation {

    fn techno_cell_move_rungs(
        object: &crate::rules::object_type::ObjectType,
        in_playfield: bool,
        query: CellActionQuery,
        rules: &RuleSet,
        can_enter: impl FnOnce() -> Result<u8, String>,
    ) -> Result<MoveAction, String> {
        if !in_playfield {
            return Ok(MoveAction::NoMove);
        }
        if query.shift || query.mouse_over || can_enter()? <= 1 {
            return Ok(MoveAction::Move);
        }
        let gatherer = object.category == crate::rules::object_type::ObjectCategory::Building
            && object
                .undeploys_into
                .as_deref()
                .and_then(|unit| rules.object(unit))
                .is_some_and(|unit| unit.resource_gatherer);
        Ok(if gatherer {
            MoveAction::Move
        } else {
            MoveAction::NoMove
        })
    }
}

fn building_cell_move_action(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    control: &ControlProjection<'_>,
    viewer: InternedId,
    id: u64,
    cell: (u16, u16),
    query: CellActionQuery,
    rules: &RuleSet,
) -> Result<MoveAction, String> {
    if !local_takes_rally_point_with(
        entities, interner, session, houses, control, id, viewer, rules,
    ) {
        return Ok(MoveAction::None);
    }
    let entity = entities.get(id).ok_or("What_Action receiver disappeared")?;
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("What_Action receiver lacks its type")?;
    if object.has_rally_line() {
        return Ok(MoveAction::Move);
    }
    let terrain = resolved_terrain.ok_or("What_Action needs map cells")?;
    let cells = NativeCellQuery::isolated(terrain);
    let clicked = (cell.0 as i16, cell.1 as i16);
    let in_playfield = cell_is_in_playfield_height_aware_in_query(
        (i32::from(clicked.0), i32::from(clicked.1)),
        playfield_bounds,
        Some(terrain),
        Some(&cells),
    );
    let query = CellActionQuery {
        mouse_over: false,
        ..query
    };
    crate::sim::world::Simulation::techno_cell_move_rungs(
        object,
        in_playfield,
        query,
        rules,
        || {
            building_can_enter(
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
                clicked,
                rules,
            )
        },
    )
}

impl Simulation {

    pub fn building_object_move_action(
        &self,
        id: u64,
        target: u64,
        rules: &RuleSet,
    ) -> Result<MoveAction, String> {
        building_object_move_action(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            self.zone_grid.as_ref(),
            self.resolved_terrain.as_ref(),
            id,
            target,
            rules,
        )
    }
}

pub fn building_object_move_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    target: u64,
    rules: &RuleSet,
) -> Result<MoveAction, String> {
    use crate::rules::object_type::FactoryType;
    let entity = entities.get(id).ok_or("What_Action receiver disappeared")?;
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("What_Action receiver lacks its type")?;
    if !matches!(
        object.factory_type(),
        Some(FactoryType::InfantryType | FactoryType::UnitType)
    ) {
        return Ok(MoveAction::Move);
    }
    let terrain = resolved_terrain.ok_or("What_Action needs map cells")?;
    let cells = NativeCellQuery::isolated(terrain);
    let coords = ground_pose::target_get_coords(
        TargetKind::Entity(target),
        entities,
        voxel_anims,
        terrain_objects,
        Some(&cells),
    )
    .ok_or("What_Action target disappeared")?;

    let cell = (
        crate::util::lepton::lepton_to_cell_packed(coords.x),
        crate::util::lepton::lepton_to_cell_packed(coords.y),
    );
    let centre = DriveCoord {
        x: i32::from(cell.0) * 256 + 0x80,
        y: i32::from(cell.1) * 256 + 0x80,
        z: 0,
    };
    let mut action = MoveAction::Move;
    if !building_in_same_zone_as_coords(
        playfield_bounds,
        playfield_size_height,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        zone_grid,
        resolved_terrain,
        &cells,
        id,
        centre,
        rules,
    )? {
        action = MoveAction::NoMove;
    }
    let looked = cells.lookup(cell);
    if cells.flags(looked) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL == 0
        && terrain.native_cell_zone_type(looked) != crate::map::resolved_terrain::zone_class::GROUND
    {
        return Ok(MoveAction::NoMove);
    }
    Ok(action)
}

fn building_in_same_zone_as_coords(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    cells: &NativeCellQuery<'_>,
    id: u64,
    coord: DriveCoord,
    rules: &RuleSet,
) -> Result<bool, String> {
    let entity = entities
        .get(id)
        .ok_or("IsInSameZoneAsCoords receiver disappeared")?;
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("IsInSameZoneAsCoords receiver lacks its type")?;
    let cell = crate::util::lepton::lepton_to_cell_packed;
    let destination = (cell(coord.x), cell(coord.y));
    let navigation = navigation_target_coordinate(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        terrain,
        NavTargetRef::Object { id },
        None,
        rules,
    )?;
    let source = (cell(navigation.x), cell(navigation.y));
    let destination_bridge = cells.flags(cells.lookup(destination))
        & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
        != 0;
    let source_bridge = ground_pose::navigation_should_be_on_bridge(
        cells,
        navigation,
        ground_pose::object_location(entity, terrain),
        entity.on_bridge(),
        false,
    )?;
    let (Some(zones), Some(bounds), Some(height)) =
        (zone_grid, playfield_bounds, playfield_size_height)
    else {
        return Err("IsInSameZoneAsCoords needs native zone topology".into());
    };
    zones
        .can_reach_native(
            cells,
            ZoneQueryCell::Copied(source),
            ZoneQueryCell::Copied(destination),
            object.movement_zone,
            source_bridge,
            destination_bridge,
            false,
            bounds,
            (bounds.base, height),
        )
        .ok_or_else(|| "IsInSameZoneAsCoords lacks native zone topology".into())
}

impl Simulation {

    pub fn clamped_click_cell(&self, cell: (u16, u16)) -> (u16, u16) {
        clamped_click_cell(
            self.playfield_bounds(),
            self.resolved_terrain.as_ref(),
            cell,
        )
    }
}

pub fn clamped_click_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> (u16, u16) {
    let (Some(bounds), Some(terrain)) = (playfield_bounds, resolved_terrain) else {
        return cell;
    };
    let cells = NativeCellQuery::isolated(terrain);
    let (x, y) = crate::sim::cell_rect::clamp_cell_to_playfield(
        (i32::from(cell.0 as i16), i32::from(cell.1 as i16)),
        bounds,
        Some(terrain),
        Some(&cells),
    );
    (x as u16, y as u16)
}

impl Simulation {

    pub fn cell_attack_rung_admits(
        &self,
        id: u64,
        cell: (u16, u16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> bool {
        cell_attack_rung_admits(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            cell,
            rules,
            registry,
        )
    }
}

pub fn cell_attack_rung_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    id: u64,
    cell: (u16, u16),
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    cell_attack_rung_admits_with(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        &control_projection(session, houses),
        id,
        cell,
        rules,
        registry,
    )
}

impl Simulation {
    pub fn cell_attack_rung_admits_with(
        &self,
        control: &ControlProjection<'_>,
        id: u64,
        cell: (u16, u16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> bool {
        cell_attack_rung_admits_with(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            control,
            id,
            cell,
            rules,
            registry,
        )
    }
}

pub fn cell_attack_rung_admits_with(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    control: &ControlProjection<'_>,
    id: u64,
    cell: (u16, u16),
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.berserk.is_active()
        || entity.is_warped_out()
        || entity.is_warping_in()
        || !control.can_order(entity.owner())
    {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let Some(weapon) = crate::sim::combat::combat_weapon::current_weapon(
        entity, object, entities, rules, interner,
    ) else {
        return false;
    };
    let warhead = rules.weapon_warhead(weapon);
    let overlay_cell = overlays.map(|grid| grid.cell(cell.0, cell.1));
    let overlay = overlay_cell
        .and_then(|cell| cell.overlay_id)
        .and_then(|overlay_id| registry?.flags(overlay_id));
    let cliff = resolved_terrain
        .is_some_and(|terrain| terrain.is_destroyable_cliff(cell.0, cell.1))
        && !warhead.is_some_and(|warhead| warhead.fire);
    let attack_rung = match overlay {
        _ if !(overlay.is_some_and(|overlay| overlay.legal_target) || cliff) => false,
        None => true,
        Some(overlay) => {
            let enemy_owned = overlay_cell
                .and_then(|cell| cell.wall_owner)
                .is_some_and(|owner| !alliances.is_allied(interner, owner, entity.owner()));
            enemy_owned
                && overlay.wall
                && warhead
                    .is_some_and(|warhead| warhead.wall || (warhead.wood && overlay.armor_is_wood))
        }
    };
    attack_rung
        || fires_at_terrain(
            entities,
            interner,
            terrain_objects,
            alliances,
            resolved_terrain,
            overlays,
            binary_frame,
            id,
            &TargetKind::Cell(cell.0, cell.1),
            rules,
            registry,
        )
}

impl Simulation {

    pub fn fires_at_terrain(
        &self,
        id: u64,
        target: &TargetKind,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> bool {
        fires_at_terrain(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            target,
            rules,
            registry,
        )
    }
}

pub fn fires_at_terrain(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    id: u64,
    target: &TargetKind,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    use crate::sim::combat::combat_weapon;

    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let cells = terrain.map(NativeCellQuery::isolated);

    let Some(weapon) = combat_weapon::select_weapon_index_against_in_query(
        rules,
        entity,
        object,
        &combat_weapon::attacker_facts(entity, object),
        Some(target),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells.as_ref(),
        Some(alliances),
    )
    .and_then(|index| combat_weapon::get_weapon(entity, object, index, entities, rules, interner)) else {
        return false;
    };
    let terrain_fire = weapon.terrain_fire;
    match *target {
        TargetKind::Entity(target_id) if terrain_objects.get(target_id).is_some() => {
            rules.general.tree_targeting || terrain_fire
        }
        _ if !terrain_fire => false,
        TargetKind::Cell(x, y) => overlays
            .and_then(|grid| grid.cell(x, y).overlay_id)
            .and_then(|overlay_id| registry?.flags(overlay_id))
            .is_some_and(|overlay| overlay.is_a_rock),

        TargetKind::Entity(target_id) => entities.get(target_id).is_some_and(|target| {
            target
                .seldom
                .disguise
                .as_ref()
                .is_some_and(|disguise| disguise.is_disguised())
                && target
                    .disguise_house(true, Some(entity.owner()), false)
                    .is_none()
        }),
    }
}

impl Simulation {

    pub fn clicked_cell_is_shrouded(
        &self,
        viewer: InternedId,
        cell: (u16, u16),
    ) -> Result<bool, String> {
        clicked_cell_is_shrouded(&self.fog, self.resolved_terrain.as_ref(), viewer, cell)
    }
}

pub fn clicked_cell_is_shrouded(
    fog: &crate::sim::vision::FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    viewer: InternedId,
    cell: (u16, u16),
) -> Result<bool, String> {
    let terrain = resolved_terrain.ok_or("IsShrouded needs map cells")?;
    clicked_cell_shrouded(
        fog,
        &NativeCellQuery::isolated(terrain),
        viewer,
        (cell.0 as i16, cell.1 as i16),
    )
}

impl Simulation {

    pub fn foot_cell_shroud_action(
        &self,
        viewer: InternedId,
        id: u64,
        cell: (u16, u16),
        rules: &RuleSet,
    ) -> Option<MoveAction> {
        foot_cell_shroud_action(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &self.fog,
            self.resolved_terrain.as_ref(),
            viewer,
            id,
            cell,
            rules,
        )
    }
}

pub fn foot_cell_shroud_action(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    fog: &crate::sim::vision::FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    viewer: InternedId,
    id: u64,
    cell: (u16, u16),
    rules: &RuleSet,
) -> Option<MoveAction> {
    let entity = entities.get(id)?;
    if entity.category() == EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    let terrain = resolved_terrain?;
    let cells = NativeCellQuery::isolated(terrain);
    let clicked = (cell.0 as i16, cell.1 as i16);
    let in_playfield = cell_is_in_playfield_height_aware_in_query(
        (i32::from(clicked.0), i32::from(clicked.1)),
        playfield_bounds,
        Some(terrain),
        Some(&cells),
    );
    foot_cell_shroud_rung(fog, &cells, viewer, object, clicked, in_playfield)
        .ok()
        .flatten()
}

impl Simulation {

    pub fn cell_click_destination(
        &self,
        viewer: InternedId,
        id: u64,
        clicked: (u16, u16),
        shift: bool,
        rules: &RuleSet,
    ) -> Result<Option<(u16, u16)>, String> {
        cell_click_destination(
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
            viewer,
            id,
            clicked,
            shift,
            rules,
        )
    }
}

pub fn cell_click_destination(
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
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    viewer: InternedId,
    id: u64,
    clicked: (u16, u16),
    shift: bool,
    rules: &RuleSet,
) -> Result<Option<(u16, u16)>, String> {
    cell_click_destination_with(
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
        &control_projection(session, houses),
        viewer,
        id,
        clicked,
        shift,
        rules,
    )
}

impl Simulation {
    pub fn cell_click_destination_with(
        &self,
        control: &ControlProjection<'_>,
        viewer: InternedId,
        id: u64,
        clicked: (u16, u16),
        shift: bool,
        rules: &RuleSet,
    ) -> Result<Option<(u16, u16)>, String> {
        cell_click_destination_with(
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
            control,
            viewer,
            id,
            clicked,
            shift,
            rules,
        )
    }
}

pub fn cell_click_destination_with(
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
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    control: &ControlProjection<'_>,
    viewer: InternedId,
    id: u64,
    clicked: (u16, u16),
    shift: bool,
    rules: &RuleSet,
) -> Result<Option<(u16, u16)>, String> {
    let action = cell_move_action_with(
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
        control,
        viewer,
        id,
        clicked,
        CellActionQuery {
            mouse_over: false,
            shift,
        },
        rules,
    )?;
    let entity = entities.get(id).ok_or("Cell click receiver disappeared")?;
    let refused = match action {
        MoveAction::None | MoveAction::Harvest => true,
        MoveAction::EnterTunnel => {

            let Some(terrain) = resolved_terrain else {
                return Ok(None);
            };
            let cells = NativeCellQuery::isolated(terrain);
            let Some(tube) =
                terrain.tube_for_native_cell(cells.lookup((clicked.0 as i16, clicked.1 as i16)))
            else {
                return Ok(None);
            };
            let exit = cells.lookup((tube.exit.0 as i16, tube.exit.1 as i16));
            let Some(reverse) = terrain.tube_for_native_cell(exit) else {
                return Ok(None);
            };
            let direction = (reverse.direction.wrapping_sub(4) & 7) as usize;
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
            return Ok(Some((
                tube.exit.0.wrapping_add_signed(dx as i16),
                tube.exit.1.wrapping_add_signed(dy as i16),
            )));
        }
        MoveAction::NoMove => match entity.category() {
            EntityCategory::Unit => entity.is_fully_deployed(),
            EntityCategory::Infantry => entity.infantry_deploy_doing(),
            EntityCategory::Aircraft | EntityCategory::Structure => false,
        },
        MoveAction::Move => false,
    };
    if refused {
        return Ok(None);
    }
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("Cell click receiver lacks its type")?;
    let map = click_map(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        terrain_objects,
        zone_grid,
        resolved_terrain,
        overlays,
        session.binary_frame(),
    )?;
    let terrain = map.cells.terrain();
    resolve_foot_cell_click(
        &map,
        &FootCellClick {
            clicked: (clicked.0 as i16, clicked.1 as i16),
            action: action.native(),
            move_to_shroud: object.move_to_shroud,
            teleporter: object.teleporter,
            mover: click_mover(entities, resolved_terrain, id, object)?,
        },
        |cell| {
            Ok(crate::sim::vision::cell_ground_mapped(
                fog, terrain, viewer, cell,
            ))
        },
    )
}

#[cfg(any(test, feature = "test-support"))]
pub fn cell_click_flashes_move(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    viewer: InternedId,
    id: u64,
    clicked: (u16, u16),
    shift: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    cell_click_flashes_move_with(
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
        &control_projection(session, houses),
        viewer,
        id,
        clicked,
        shift,
        rules,
    )
}

impl Simulation {
    pub fn cell_click_flashes_move_with(
        &self,
        control: &ControlProjection<'_>,
        viewer: InternedId,
        id: u64,
        clicked: (u16, u16),
        shift: bool,
        rules: &RuleSet,
    ) -> Result<bool, String> {
        cell_click_flashes_move_with(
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
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            control,
            viewer,
            id,
            clicked,
            shift,
            rules,
        )
    }
}

pub fn cell_click_flashes_move_with(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    control: &ControlProjection<'_>,
    viewer: InternedId,
    id: u64,
    clicked: (u16, u16),
    shift: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    let action = cell_move_action_with(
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
        control,
        viewer,
        id,
        clicked,
        CellActionQuery {
            mouse_over: false,
            shift,
        },
        rules,
    )?;
    Ok(action == MoveAction::Move)
}

impl Simulation {

    pub fn foot_object_shroud_action(
        &self,
        viewer: InternedId,
        id: u64,
        target: u64,
        rules: &RuleSet,
    ) -> Option<MoveAction> {
        foot_object_shroud_action(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            self.resolved_terrain.as_ref(),
            viewer,
            id,
            target,
            rules,
        )
    }
}

pub fn foot_object_shroud_action(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &crate::sim::vision::FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    viewer: InternedId,
    id: u64,
    target: u64,
    rules: &RuleSet,
) -> Option<MoveAction> {
    let entity = entities.get(id)?;
    if entity.category() == EntityCategory::Structure
        || session.game_mode() != crate::sim::scenario_session::ScenarioGameMode::Campaign
    {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    let cells = NativeCellQuery::isolated(terrain?);
    let coords = ground_pose::target_get_coords(
        TargetKind::Entity(target),
        entities,
        voxel_anims,
        terrain_objects,
        Some(&cells),
    )?;
    let point = grounded_coordinate(&cells, coords.x, coords.y).ok()?;
    crate::sim::vision::point_is_shrouded(fog, &cells, viewer, point).then_some(
        if object.move_to_shroud {
            MoveAction::Move
        } else {
            MoveAction::NoMove
        },
    )
}

impl Simulation {

    pub fn foot_object_class_action(
        &self,
        viewer: InternedId,
        id: u64,
        target: u64,
        action: MoveAction,
        rules: &RuleSet,
    ) -> MoveAction {
        foot_object_class_action(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            viewer,
            id,
            target,
            action,
            rules,
        )
    }
}

pub fn foot_object_class_action(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    viewer: InternedId,
    id: u64,
    target: u64,
    action: MoveAction,
    rules: &RuleSet,
) -> MoveAction {
    foot_object_class_action_with(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        voxel_anims,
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
        &control_projection(session, houses),
        viewer,
        id,
        target,
        action,
        rules,
    )
}

impl Simulation {
    pub fn foot_object_class_action_with(
        &self,
        control: &ControlProjection<'_>,
        viewer: InternedId,
        id: u64,
        target: u64,
        action: MoveAction,
        rules: &RuleSet,
    ) -> MoveAction {
        foot_object_class_action_with(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            control,
            viewer,
            id,
            target,
            action,
            rules,
        )
    }
}

pub fn foot_object_class_action_with(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    control: &ControlProjection<'_>,
    viewer: InternedId,
    id: u64,
    target: u64,
    action: MoveAction,
    rules: &RuleSet,
) -> MoveAction {
    let Some(entity) = entities.get(id) else {
        return action;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return action;
    };
    if entity.category() == EntityCategory::Aircraft {
        return aircraft_object_class_action(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            voxel_anims,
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
            control,
            viewer,
            id,
            target,
            action,
            rules,
        );
    }
    let human = control.can_order(entity.owner());
    let action = match (entity.category(), action) {

        (EntityCategory::Infantry, MoveAction::Move)
            if human && object.deployer && entity.infantry_deploy_doing() =>
        {
            return MoveAction::NoMove;
        }
        (EntityCategory::Unit, MoveAction::Move)
            if human && object.is_simple_deployer && entity.is_fully_deployed() =>
        {
            MoveAction::NoMove
        }
        (EntityCategory::Unit | EntityCategory::Infantry, MoveAction::None)
            if human
                && local_techno_controllable_with(
                    entities, interner, session, houses, control, id, rules,
                ) =>
        {
            MoveAction::NoMove
        }
        _ => action,
    };

    if matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && action == MoveAction::NoMove
        && worn_as_terrain(entities, interner, viewer, target, rules)
    {
        MoveAction::Move
    } else {
        action
    }
}

fn worn_as_terrain(
    entities: &EntityStore,
    interner: &StringInterner,
    viewer: InternedId,
    target: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(target).is_some_and(|target| {
        target
            .seldom
            .disguise
            .as_ref()
            .filter(|disguise| disguise.is_disguised())
            .and_then(|disguise| disguise.type_id())
            .is_some_and(|worn| {
                rules
                    .terrain_object_type_case_insensitive(interner.resolve(worn))
                    .is_some()
            })
            && target.disguise_house(true, Some(viewer), false).is_none()
    })
}

fn aircraft_object_class_action(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    control: &ControlProjection<'_>,
    viewer: InternedId,
    id: u64,
    target: u64,
    action: MoveAction,
    rules: &RuleSet,
) -> MoveAction {
    let action = if action == MoveAction::None {
        let Some(cell) =
            object_coords_cell(entities, voxel_anims, terrain_objects, terrain, target)
        else {
            return action;
        };
        let query = CellActionQuery {
            mouse_over: false,
            shift: false,
        };
        cell_move_action_with(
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
            control,
            viewer,
            id,
            cell,
            query,
            rules,
        )
        .unwrap_or(MoveAction::None)
    } else {
        action
    };
    if action == MoveAction::NoMove && worn_as_terrain(entities, interner, viewer, target, rules) {
        MoveAction::Move
    } else {
        action
    }
}

impl Simulation {

    pub fn object_coords_cell(&self, target: u64) -> Option<(u16, u16)> {
        object_coords_cell(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            target,
        )
    }
}

pub fn object_coords_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: u64,
) -> Option<(u16, u16)> {
    let cells = terrain.map(NativeCellQuery::canonical);
    let coords = ground_pose::target_get_coords(
        TargetKind::Entity(target),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )?;
    Some(((coords.x / 256) as u16, (coords.y / 256) as u16))
}

#[cfg(any(test, feature = "test-support"))]
pub fn object_move_click(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    viewer: InternedId,
    id: u64,
    target: u64,
    action: MoveAction,
    force_move_key: bool,
    rules: &RuleSet,
) -> Result<Option<TargetKind>, String> {
    object_move_click_with(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        voxel_anims,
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
        &control_projection(session, houses),
        viewer,
        id,
        target,
        action,
        force_move_key,
        rules,
    )
}

impl Simulation {
    pub fn object_move_click_with(
        &self,
        control: &ControlProjection<'_>,
        viewer: InternedId,
        id: u64,
        target: u64,
        action: MoveAction,
        force_move_key: bool,
        rules: &RuleSet,
    ) -> Result<Option<TargetKind>, String> {
        object_move_click_with(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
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
            control,
            viewer,
            id,
            target,
            action,
            force_move_key,
            rules,
        )
    }
}

pub fn object_move_click_with(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    control: &ControlProjection<'_>,
    viewer: InternedId,
    id: u64,
    target: u64,
    action: MoveAction,
    force_move_key: bool,
    rules: &RuleSet,
) -> Result<Option<TargetKind>, String> {
    let entity = entities.get(id).ok_or("Move click receiver disappeared")?;
    if entity.category() == EntityCategory::Structure {
        return Err("a building answers ClickedAction through its own class".into());
    }
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("Move click receiver lacks its type")?;
    let action = foot_object_class_action_with(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        voxel_anims,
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
        control,
        viewer,
        id,
        target,
        action,
        rules,
    );
    let refused = match action {

        MoveAction::None | MoveAction::Harvest | MoveAction::EnterTunnel => true,
        MoveAction::NoMove => match entity.category() {
            EntityCategory::Aircraft => true,
            EntityCategory::Unit => target == id,
            EntityCategory::Infantry | EntityCategory::Structure => false,
        },
        MoveAction::Move => false,
    };
    if refused || entity.berserk.is_active() {
        return Ok(None);
    }
    let map = click_map(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        terrain_objects,
        zone_grid,
        resolved_terrain,
        overlays,
        session.binary_frame(),
    )?;
    let terrain = map.cells.terrain();
    let open = |cell| {
        Ok(crate::sim::vision::cell_ground_mapped(
            fog, terrain, viewer, cell,
        ))
    };

    let coords = ground_pose::target_get_coords(
        TargetKind::Entity(target),
        entities,
        voxel_anims,
        terrain_objects,
        Some(&map.cells),
    )
    .ok_or("Move click target disappeared")?;
    if action == MoveAction::NoMove
        && crate::sim::vision::coordinate_is_shrouded(&map.cells, coords, &open)?
        && !object.move_to_shroud
    {
        return Ok(None);
    }
    if !local_techno_controllable_with(entities, interner, session, houses, control, id, rules) {
        return Ok(None);
    }
    let raised = DriveCoord {
        z: coords.z.max(query_ground(&map.cells, coords)?),
        ..coords
    };

    if ((object.movement_zone == MovementZone::Subterranean
        && !rules.general.allow_shrouded_subterannean_moves())
        || entity.category() == EntityCategory::Aircraft)
        && crate::sim::vision::coordinate_is_shrouded(&map.cells, raised, &open)?
    {
        return Ok(None);
    }
    let navigation = crate::sim::movement::nav_target_coordinate(
        NavTargetRef::object(target),
        None,
        entities,
        voxel_anims,
        terrain_objects,
        Some(terrain),
        Some((rules, interner)),
    )?;
    let click = FootObjectClick {
        target: ((navigation.x / 256) as i16, (navigation.y / 256) as i16),
        no_move: action == MoveAction::NoMove,
        infantry: entity.category() == EntityCategory::Infantry,
        force_move_key,
        mover: click_mover(entities, resolved_terrain, id, object)?,
    };
    Ok(Some(match resolve_foot_object_click(&map, &click, open)? {
        Some((x, y)) => TargetKind::Cell(x, y),
        None => TargetKind::Entity(target),
    }))
}

fn click_map<'w>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &'w OccupancyGrid,
    raw_occupation: &'w RawCellOccupationGrid,
    terrain_objects: &'w TerrainObjectStore,
    zone_grid: Option<&'w ZoneGrid>,
    resolved_terrain: Option<&'w ResolvedTerrainGrid>,
    overlays: Option<&'w crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
) -> Result<ClickMap<'w>, String> {
    let terrain = resolved_terrain.ok_or("Move click needs map cells")?;
    let zones = zone_grid.ok_or("Move click needs zones")?;
    let bounds = playfield_bounds.ok_or("Move click needs the playfield")?;
    let size = map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("Move click needs the map Size")?;

    let cells = NativeCellQuery::isolated(terrain);
    if cells.dummy().raw_flags() & 3 != 0 {
        return Err("input Dummy visibility outside the constructor-derived domain".into());
    }
    Ok(ClickMap {
        cells,
        zones,
        raw: raw_occupation,
        overlays,
        burrowing_contents: Some(BurrowingContents {
            occupancy,
            terrain_objects: terrain_objects.cell_index(),
        }),
        bounds,
        size,
        frame: binary_frame,
    })
}

fn click_mover(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    object: &crate::rules::object_type::ObjectType,
) -> Result<ClickMover, String> {
    let entity = entities.get(id).ok_or("Move click receiver disappeared")?;
    Ok(ClickMover {
        current: foot_current_coordinate(entities, id)?,
        coordinate: foot_navigation_coordinate(entities, terrain, id)?,
        marked: entity.lifecycle.cell_marked(),
        on_bridge: entity.on_bridge(),
        in_tube: entity.active_tube().is_some(),
        special_type: object.movement_zone == MovementZone::Subterranean
            || entity.category() == EntityCategory::Aircraft
            || (entity.category() == EntityCategory::Infantry && object.jumpjet),
        movement_zone: object.movement_zone,
        speed_type: object.speed_type,
    })
}

struct ClickMover {

    current: DriveCoord,

    coordinate: DriveCoord,
    marked: bool,
    on_bridge: bool,
    in_tube: bool,

    special_type: bool,
    movement_zone: MovementZone,
    speed_type: SpeedType,
}

impl ClickMover {

    fn in_air(&self, cells: &NativeCellQuery<'_>) -> bool {
        use crate::sim::movement::air_movement::{object_flight_predicate, object_height_in_query};
        object_flight_predicate(
            self.marked,
            || object_height_in_query(self.current, self.on_bridge, Some(cells)),
            true,
        )
    }

    fn requires_burrowable(&self, cells: &NativeCellQuery<'_>) -> bool {
        self.movement_zone == MovementZone::Subterranean
            && crate::sim::movement::air_movement::object_height_in_query(
                self.current,
                self.on_bridge,
                Some(cells),
            ) < 0
    }
}

struct ClickMap<'a> {
    cells: NativeCellQuery<'a>,
    zones: &'a ZoneGrid,
    raw: &'a RawCellOccupationGrid,

    overlays: Option<&'a crate::sim::overlay_grid::OverlayGrid>,

    burrowing_contents: Option<BurrowingContents<'a>>,
    bounds: PlayfieldBounds,
    size: (i32, i32),
    frame: u32,
}

impl ClickMap<'_> {

    fn in_playfield(&self, cell: (i16, i16)) -> bool {
        cell_is_in_playfield_height_aware_in_query(
            (i32::from(cell.0), i32::from(cell.1)),
            Some(self.bounds),
            Some(self.cells.terrain()),
            Some(&self.cells),
        )
    }

    fn source(&self, mover: &ClickMover) -> NativeCellIdentity {
        self.cells
            .lookup_world(mover.coordinate.x, mover.coordinate.y)
    }

    fn source_bridge(&self, mover: &ClickMover) -> Result<bool, String> {
        ground_pose::navigation_should_be_on_bridge(
            &self.cells,
            mover.coordinate,
            mover.current,
            mover.on_bridge,
            mover.in_tube,
        )
    }

    fn bridge(&self, cell: (i16, i16)) -> bool {
        self.cells.flags(self.cells.lookup(cell)) & 0x100 != 0
    }

    fn reaches(
        &self,
        source: NativeCellIdentity,
        source_bridge: bool,
        target: (i16, i16),
        movement_zone: MovementZone,
    ) -> Result<bool, String> {
        let bridge = self.bridge(target);
        self.zones
            .can_reach_native(
                &self.cells,
                ZoneQueryCell::Retained(source),
                ZoneQueryCell::Copied(target),
                movement_zone,
                source_bridge,
                bridge,
                false,
                self.bounds,
                self.size,
            )
            .ok_or_else(|| "input lacks native zone topology".into())
    }

    fn nearby(
        &self,
        target: (i16, i16),
        speed_type: SpeedType,
        movement_zone: MovementZone,
        zone_source: Option<(NativeCellIdentity, bool)>,
        require_burrowable: bool,
    ) -> Result<Option<(u16, u16)>, String> {
        let bridge = self.bridge(target);
        let required_zone = zone_source
            .map(|(source, source_bridge)| {
                let p = self.cells.coord(source);

                self.zones
                    .get_zone_id_native_in_query(
                        self.cells.terrain(),
                        (p.0 as u16, p.1 as u16),
                        movement_zone,
                        source_bridge,
                        Some(&self.cells),
                    )
                    .ok_or("input FNPC source lacks native zone topology")
            })
            .transpose()?;
        Ok(find_nearby_passable_cell(
            (i32::from(target.0), i32::from(target.1)),
            &NearbyQuery {
                native_cells: Some(&self.cells),
                raw_occupation: Some(self.raw),
                passability: PassabilityArgs {
                    speed_type,
                    required_zone_id: required_zone,
                    movement_zone,
                    bridge_aware_zone: bridge,
                },
                footprint: NearbyFootprint::SINGLE,
                allow_bridge_cells: true,
                check_height: true,
                require_burrowable,
                burrowing_contents: self.burrowing_contents,
                check_occupancy: false,
                radius_cap: map_owned_radius_cap(self.size.0, self.size.1),
                target_cell: None,
                path_grid: None,
                resolved_terrain: Some(self.cells.terrain()),
                overlay_grid: self.overlays,
                occupancy: None,
                entities: None,
                zone_grid: Some(self.zones),
                playfield_bounds: Some(self.bounds),
            },
            self.frame,
        )
        .filter(|cell| *cell != (0, 0)))
    }
}

struct FootCellClick {
    clicked: (i16, i16),
    action: u32,
    move_to_shroud: bool,
    teleporter: bool,
    mover: ClickMover,
}

fn clicked_cell_shrouded(
    fog: &crate::sim::vision::FogState,
    cells: &NativeCellQuery<'_>,
    viewer: InternedId,
    clicked: (i16, i16),
) -> Result<bool, String> {
    Ok(crate::sim::vision::point_is_shrouded(
        fog,
        cells,
        viewer,
        clicked_coordinate(cells, clicked)?,
    ))
}

fn foot_cell_shroud_rung(
    fog: &crate::sim::vision::FogState,
    cells: &NativeCellQuery<'_>,
    viewer: InternedId,
    object: &crate::rules::object_type::ObjectType,
    clicked: (i16, i16),
    in_playfield: bool,
) -> Result<Option<MoveAction>, String> {
    Ok(
        clicked_cell_shrouded(fog, cells, viewer, clicked)?.then_some(
            if object.move_to_shroud && in_playfield {
                MoveAction::Move
            } else {
                MoveAction::NoMove
            },
        ),
    )
}

fn unit_harvests_land(object: &crate::rules::object_type::ObjectType, land: i32) -> bool {
    let land_is = |land_type: LandType| land == i32::from(land_type.as_index());
    (land_is(LandType::Tiberium)
        && (object.harvester || (object.resource_gatherer && object.resource_destination)))
        || (land_is(LandType::Weeds) && object.weeder)
}

fn clicked_coordinate(
    cells: &NativeCellQuery<'_>,
    clicked: (i16, i16),
) -> Result<DriveCoord, String> {
    let centre = cell_center(
        CellCoordinate {
            x: i32::from(clicked.0),
            y: i32::from(clicked.1),
        },
        0,
    );
    grounded_coordinate(cells, centre.x, centre.y)
}

fn grounded_coordinate(cells: &NativeCellQuery<'_>, x: i32, y: i32) -> Result<DriveCoord, String> {
    let mut point = DriveCoord { x, y, z: 0 };
    point.z = query_ground(cells, point)?;

    let cell = cells.lookup_world(point.x, point.y);
    if cells.flags(cell) & 0x100 != 0 {
        point.z = ground_pose::deck_surface_z(cells, cell, point.z);
    }
    Ok(point)
}

fn resolve_foot_cell_click(
    map: &ClickMap<'_>,
    click: &FootCellClick,
    open: impl Fn(NativeCellIdentity) -> Result<bool, String>,
) -> Result<Option<(u16, u16)>, String> {
    let cells = &map.cells;
    let in_playfield = map.in_playfield(click.clicked);
    let point = clicked_coordinate(cells, click.clicked)?;
    if !click.move_to_shroud && crate::sim::vision::coordinate_is_shrouded(cells, point, &open)? {
        return Ok(None);
    }
    let source = map.source(&click.mover);
    let in_air = click.mover.in_air(cells);

    let movement_zone = match click.mover.movement_zone {
        MovementZone::Subterranean => MovementZone::Normal,
        zone => zone,
    };
    let special = in_air || click.mover.special_type;
    let source_bridge = map.source_bridge(&click.mover)?;
    let point = clicked_coordinate(cells, click.clicked)?;
    let shrouded = crate::sim::vision::coordinate_is_shrouded(cells, point, &open)?;
    let unrestricted = special && click.action == 2;
    let clicked =
        (click.clicked != (0, 0)).then_some((click.clicked.0 as u16, click.clicked.1 as u16));
    if !unrestricted && in_playfield && !shrouded {
        if special || (click.teleporter && click.action != 2) {
            return Ok(clicked);
        }
        if map.reaches(source, source_bridge, click.clicked, movement_zone)? {
            return Ok(clicked);
        }
    }
    map.nearby(
        click.clicked,
        click.mover.speed_type,
        movement_zone,
        (!unrestricted).then_some((source, source_bridge)),
        unrestricted && click.mover.requires_burrowable(cells),
    )
}

struct FootObjectClick {

    target: (i16, i16),

    no_move: bool,
    infantry: bool,

    force_move_key: bool,
    mover: ClickMover,
}

fn resolve_foot_object_click(
    map: &ClickMap<'_>,
    click: &FootObjectClick,
    open: impl Fn(NativeCellIdentity) -> Result<bool, String>,
) -> Result<Option<(u16, u16)>, String> {
    let cells = &map.cells;
    let in_playfield = map.in_playfield(click.target);
    let source = map.source(&click.mover);

    let movement_zone = match click.mover.movement_zone {
        MovementZone::Subterranean => MovementZone::Normal,
        MovementZone::Fly => MovementZone::Infantry,
        zone => zone,
    };
    let special = click.mover.in_air(cells) || click.mover.special_type;
    let source_bridge = map.source_bridge(&click.mover)?;

    let point = cell_center(
        CellCoordinate {
            x: i32::from(click.target.0),
            y: i32::from(click.target.1),
        },
        0,
    );
    let mut centre = DriveCoord {
        x: point.x,
        y: point.y,
        z: 0,
    };
    centre.z = query_ground(cells, centre)?;
    let shrouded = crate::sim::vision::coordinate_is_shrouded(cells, centre, &open)?;
    let own_zone = Some((source, source_bridge));
    let nearby = |zone_source, require_burrowable| {
        map.nearby(
            click.target,
            click.mover.speed_type,
            movement_zone,
            zone_source,
            require_burrowable,
        )
    };
    if special && click.no_move {
        return nearby(None, click.mover.requires_burrowable(cells));
    }
    if !in_playfield {
        return nearby(own_zone, false);
    }
    if special {
        return Ok(None);
    }
    if shrouded
        || click.no_move
        || (click.force_move_key && click.infantry)
        || !map.reaches(source, source_bridge, click.target, movement_zone)?
    {
        return nearby(own_zone, false);
    }
    Ok(None)
}

#[cfg(any(test, feature = "test-support"))]
#[path = "move_cell_input_tests.rs"]
mod tests;
