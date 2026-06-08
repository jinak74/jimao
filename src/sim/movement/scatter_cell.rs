use super::infantry_entry::InfantryEntryArgs;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;

#[derive(Clone, Copy, Debug)]
pub(super) enum OctantJitter {
    Infantry = 2,
    Unit = 1,
}

pub(super) fn source_start_direction(
    current: (i32, i32),
    source: (i32, i32),
    jitter: OctantJitter,
    rng: &mut crate::sim::rng::SimRng,
) -> i32 {
    let away = crate::util::direction_tables::facing16_between(
        [source.0, source.1],
        [current.0, current.1],
    );
    octant_start(away, jitter, rng)
}

pub(super) fn null_start_direction(
    current: (i32, i32),
    facing: u16,
    rng: &mut crate::sim::rng::SimRng,
) -> i32 {
    let within = [current.0 & 0xFF, current.1 & 0xFF];
    let heading = if within == [0x80, 0x80] {
        facing
    } else {
        crate::util::direction_tables::facing16_between([0x80, 0x80], within)
    };
    octant_start(heading, OctantJitter::Infantry, rng)
}

fn octant_start(heading: u16, jitter: OctantJitter, rng: &mut crate::sim::rng::SimRng) -> i32 {
    let jitter = jitter as i32;
    let octant = i32::from(crate::util::direction_tables::dir_from_facing16(heading));
    rng.next_range_u32_inclusive(0, 2 * jitter as u32) as i32 - jitter + octant
}

pub(super) fn select_neighbor<E>(
    seed: (i16, i16),
    start_direction: i32,
    mut inspect: impl FnMut((i16, i16), i32) -> Result<Option<bool>, E>,
) -> Result<Option<(i16, i16)>, E> {
    let mut fallback = (0, 0);
    for offset in 0..8 {
        let direction = (start_direction + offset) & 7;
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction as usize];
        let candidate = (
            seed.0.wrapping_add(dx as i16),
            seed.1.wrapping_add(dy as i16),
        );
        let Some(preferred) = inspect(candidate, direction)? else {
            continue;
        };
        if fallback == (0, 0) {
            fallback = candidate;
        }
        if preferred {
            return Ok((candidate != (0, 0))
                .then_some(candidate)
                .or((fallback != (0, 0)).then_some(fallback)));
        }
    }
    Ok((fallback != (0, 0)).then_some(fallback))
}

pub(super) fn preferred_surface(terrain: &ResolvedTerrainGrid, candidate: (i16, i16)) -> bool {
    let cells = NativeCellQuery::canonical(terrain);
    let coord = (i32::from(candidate.0), i32::from(candidate.1));
    if crate::sim::find_nearby_cell::project_world_coordinate_with_terrain(
        coord.0 * 256 + 128,
        coord.1 * 256 + 128,
        Some(terrain),
        |x, y| cells.projection_view(x, y),
    ) != coord
    {
        return false;
    }
    let cell = cells.lookup(candidate);
    cells.flags(cell) & 0x100 == 0
}

pub(super) fn foot_scatter_neighbor(
    playfield_bounds: Option<PlayfieldBounds>,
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
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    start: i32,
    rules: &RuleSet,
) -> Result<Option<(u16, u16)>, String> {
    let Some(foot) = entities.get(id) else {
        return Ok(None);
    };
    let current = super::foot_coordinate::current_coordinate(foot);
    let Some(terrain) = resolved_terrain else {
        return Ok(None);
    };
    let Some(bounds) = playfield_bounds else {
        return Ok(None);
    };
    let navigation = super::foot_coordinate::navigation_coordinate(foot, Some(terrain))?;
    let seed = ((navigation.x / 256) as i16, (navigation.y / 256) as i16);
    let on_bridge = foot.on_bridge();
    let destination = select_neighbor(seed, start, |candidate, direction| {
        let cells = NativeCellQuery::canonical(terrain);

        let cell = cells.lookup(candidate);
        if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(candidate.0), i32::from(candidate.1)),
            Some(bounds),
            Some(terrain),
        ) {
            return Ok(None);
        }
        let height = super::ground_pose::query_object_cell_height(&cells, current, on_bridge);
        let args = InfantryEntryArgs {
            direction,
            height,
            previous_cell: None,
        };
        if foot_can_enter(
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
            cell,
            args,
            rules,
        )? != 0
        {
            return Ok(None);
        }
        Ok::<_, String>(Some(preferred_surface(terrain, candidate)))
    })?;
    Ok(destination.map(|destination| (destination.0 as u16, destination.1 as u16)))
}

#[cfg(all(test, tests_sim_movement))]
#[path = "scatter_cell_tests.rs"]
mod tests;
