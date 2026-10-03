use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::ground_pose;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::pathfinding::zone_map::ZoneQueryCell;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HarvesterKey {

    LongScan,

    ShortScan,

    ScanCorrection,

    TooFarDistance,

    KickDelay,
}

pub(crate) fn harvester_value(
    object: Option<&crate::rules::object_type::ObjectType>,
    key: HarvesterKey,
    rules_value: i32,
) -> i32 {

    if let Some(object) = object {
        let ext = object.techno_combat().tiberium();
        return match key {
            HarvesterKey::LongScan => ext.harvester_long_scan(rules_value),
            HarvesterKey::ShortScan => ext.harvester_short_scan(rules_value),
            HarvesterKey::ScanCorrection => ext.harvester_scan_correction(rules_value),
            HarvesterKey::TooFarDistance => ext.harvester_too_far_distance(rules_value),
            HarvesterKey::KickDelay => ext.harvester_kick_delay(rules_value),
        };
    }
    rules_value
}

pub(crate) fn scan_cells(leptons: i32) -> i32 {
    leptons.wrapping_add((leptons >> 31) & 0xFF) >> 8
}

pub(crate) fn cell_is_tiberium_land(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
) -> bool {
    if let Some(terrain) = resolved_terrain {
        return terrain
            .cell(cell.0, cell.1)
            .is_some_and(|cell| cell.land_type == LandType::Tiberium.as_index());
    }
    let overlay = overlays
        .filter(|grid| cell.0 < grid.width() && cell.1 < grid.height())
        .and_then(|grid| grid.cell(cell.0, cell.1).overlay_id);
    overlay
        .zip(overlay_registry)
        .and_then(|(id, registry)| registry.flags(id))
        .is_some_and(|flags| flags.land == LandType::Tiberium)
}

fn tiberium_value(
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
) -> Result<i32, TiberiumImageError> {
    match (overlays, overlay_registry) {
        (Some(grid), Some(registry)) => Ok(crate::sim::tiberium::tiberium_cell_view(
            grid,
            registry,
            &rules.tiberium_types,
            cell,
        )?
        .map_or(0, |view| view.nominal_value)),
        _ => Ok(0),
    }
}

pub(crate) fn search_for_tiberium_and_move(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    range: i32,
    frame_effects: &mut FrameEffects<'_>,
) -> Result<bool, TiberiumImageError> {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return Ok(false);
    };
    if entity.navigation.nav_com().is_some() {
        return Ok(false);
    }
    let own = (entity.position.rx(), entity.position.ry());
    let Some(cell) = scan_for_tiberium(sim, rules, overlay_registry, id, range)? else {
        return Ok(false);
    };
    if cell == own {
        return Ok(true);
    }
    super::miner_system::assign_miner_cell_destination(sim, rules, id, cell, frame_effects);
    Ok(false)
}

pub(crate) fn scan_for_tiberium(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    range: i32,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return Ok(None);
    };
    let native = if entity.category() == crate::map::entities::EntityCategory::Structure {
        techno_scan_for_tiberium(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rules,
            overlay_registry,
            id,
            range,
        )?
    } else {
        foot_scan_for_tiberium(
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
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            rules,
            overlay_registry,
            id,
            range,
        )?
    };

    Ok(native)
}

fn foot_scan_for_tiberium(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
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
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    range: i32,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    let Some(entity) = entities.get(id) else {
        return Ok(None);
    };
    let own = (entity.position.rx(), entity.position.ry());
    if cell_is_tiberium_land(terrain, overlays, overlay_registry, own) {
        return Ok(Some(own));
    }
    let checks_player_shroud = session.uses_local_player_shroud();
    best_in_rings(
        terrain,
        overlays,
        own,
        range,
        |resolved_terrain, overlays, candidate| {
            let Some(cell) = is_cell_harvestable(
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
                resolved_terrain,
                overlays,
                ares_firestorm,
                rules,
                id,
                candidate,
                checks_player_shroud,
            ) else {
                return Ok(None);
            };
            Ok(Some((
                cell,
                tiberium_value(overlays, rules, overlay_registry, cell)?,
            )))
        },
    )
}

fn techno_scan_for_tiberium(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    range: i32,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    let Some((x, y, _, _)) = crate::sim::combat::resolve_target_coords(
        &crate::sim::combat::TargetKind::Entity(id),
        entities,
        terrain_objects,
        terrain,
    ) else {
        return Ok(None);
    };
    let own = (x, y);
    if cell_is_tiberium_land(terrain, overlays, overlay_registry, own) {
        return Ok(Some(own));
    }
    best_in_rings(
        terrain,
        overlays,
        own,
        range,
        |resolved_terrain, overlays, (cx, cy)| {
            let (Ok(cx), Ok(cy)) = (u16::try_from(cx), u16::try_from(cy)) else {
                return Ok(None);
            };
            let cell = (cx, cy);
            if !cell_is_tiberium_land(resolved_terrain, overlays, overlay_registry, cell) {
                return Ok(None);
            }
            Ok(Some((
                cell,
                tiberium_value(overlays, rules, overlay_registry, cell)?,
            )))
        },
    )
}

fn best_in_rings(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    own: (u16, u16),
    range: i32,
    mut value_at: impl FnMut(
        Option<&ResolvedTerrainGrid>,
        Option<&OverlayGrid>,
        (i32, i32),
    ) -> Result<Option<((u16, u16), i32)>, TiberiumImageError>,
) -> Result<Option<(u16, u16)>, TiberiumImageError> {
    let (x, y) = (i32::from(own.0), i32::from(own.1));
    let mut best_value = -1;
    let mut best = None;

    let range = if range > i32::from(crate::map::cell_index::MAX_CELL_SIDE) {
        let (width, height) = resolved_terrain.map_or_else(
            || overlays.map_or((0, 0), |grid| (grid.width(), grid.height())),
            |terrain| (terrain.width(), terrain.height()),
        );
        range.min(crate::map::cell_index::square_rings_covering_rect(
            (x, y),
            [0, 0, i32::from(width), i32::from(height)],
        ))
    } else {
        range
    };
    for r in 1..range {
        for i in -r..=r {
            let edge = [
                (x + i, y - r),
                (x + i, y + r),
                (x - r, y + i),
                (x + r, y + i),
            ];

            for (slot, candidate) in edge.into_iter().enumerate() {
                let repeated_corner = (i == -r && slot == 2) || (i == r && slot != 1);
                if repeated_corner {
                    continue;
                }
                let Some((cell, value)) = value_at(resolved_terrain, overlays, candidate)? else {
                    continue;
                };
                if value > best_value {
                    best_value = value;
                    best = Some(cell);
                }
            }
        }
        if best_value != -1 {
            break;
        }
    }
    Ok(best)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HarvestReach {
    pub(crate) source: (i32, i32),
    pub(crate) movement_zone: Option<MovementZone>,
    pub(crate) source_on_bridge: bool,
}

impl HarvestReach {

    pub(crate) fn reaches(
        &self,
        playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        zone_grid: Option<&ZoneGrid>,
        cells: &NativeCellQuery,
        destination: (i16, i16),
    ) -> Option<bool> {
        let bounds = playfield_bounds?;
        zone_grid?.can_reach_native(
            cells,
            ZoneQueryCell::Copied((self.source.0 as i16, self.source.1 as i16)),
            ZoneQueryCell::Copied(destination),
            self.movement_zone.unwrap_or(MovementZone::Invalid),
            self.source_on_bridge,
            false,
            false,
            bounds,
            (bounds.base, playfield_size_height?),
        )
    }
}

pub(crate) fn harvest_reach(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
) -> Option<HarvestReach> {
    let entity = entities.get(id)?;

    let cell = crate::util::lepton::lepton_to_cell_packed;
    let navigation = foot_navigation_coordinate(entities, terrain, id).ok()?;
    let source = (i32::from(cell(navigation.x)), i32::from(cell(navigation.y)));
    let cells = NativeCellQuery::canonical(terrain?);

    let current = ground_pose::position_world_coord(&entity.position);
    let in_tube = entity.active_tube().is_some();
    let source_on_bridge = ground_pose::navigation_should_be_on_bridge(
        &cells,
        if in_tube { current } else { navigation },
        current,
        entity.on_bridge(),
        in_tube,
    )
    .ok()?;
    Some(HarvestReach {
        source,
        movement_zone: interner
            .object_type(entity.type_ref(), rules)
            .map(|object| object.movement_zone)
            .filter(|&zone| zone != MovementZone::Invalid),
        source_on_bridge,
    })
}

fn is_cell_harvestable(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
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
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    id: u64,
    candidate: (i32, i32),
    checks_player_shroud: bool,
) -> Option<(u16, u16)> {
    let terrain = resolved_terrain;
    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        candidate,
        playfield_bounds,
        terrain,
    ) {
        return None;
    }

    if checks_player_shroud
        && entities.get(id)?.seldom.discovery.owned_by_current_house()
        && let Some(viewer) = session.current_house()
    {
        let cells = NativeCellQuery::canonical(terrain?);
        let centre = crate::sim::cell_kernel::cell_center(
            crate::sim::cell_kernel::CellCoordinate {
                x: i32::from(candidate.0 as i16),
                y: i32::from(candidate.1 as i16),
            },
            0,
        );
        let mut point = crate::sim::components::DriveCoord {
            x: centre.x,
            y: centre.y,
            z: 0,
        };
        point.z = ground_pose::query_ground_height(&cells, point).ok()?;
        if crate::sim::vision::point_is_shrouded(fog, &cells, viewer, point) {
            return None;
        }
    }
    let reach = harvest_reach(entities, interner, resolved_terrain, rules, id)?;
    let cells = NativeCellQuery::canonical(resolved_terrain?);
    if !reach.reaches(
        playfield_bounds,
        playfield_size_height,
        zone_grid,
        &cells,
        (candidate.0 as i16, candidate.1 as i16),
    )? {
        return None;
    }

    let packed = (candidate.0 as i16, candidate.1 as i16);
    let native_cell = cells.lookup(packed);
    if cells.land_type(native_cell) != LandType::Tiberium.as_index() as i32 {
        return None;
    }
    let cell = (packed.0 as u16, packed.1 as u16);
    let code = foot_can_enter(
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
        native_cell,
        crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        rules,
    )
    .ok()?;
    (code == 0).then_some(cell)
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

}
