use std::cell::RefCell;

use super::super::passability::is_passable_for_zone;
use super::super::zone_hierarchy::{
    ZoneHierarchy, ZoneLevelGraph, ZonePrecheckExclusions, ZonePrecheckResult,
};
use super::super::zone_map::{ZONE_INVALID, ZoneGrid, ZoneId};
use super::super::{SearchEntryCandidate, SearchEntryQuery, SearchFootEntry};
use super::PathSearchFailure;
use super::native_path_entry::live_mode_one;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::MovementZone;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::util::direction::DIRECTION_DELTAS;

pub(super) struct RetryInputs<'a> {
    pub(super) zone_grid: &'a ZoneGrid,
    pub(super) hierarchy: &'a ZoneHierarchy,
    pub(super) terrain: &'a ResolvedTerrainGrid,
    pub(super) bounds: Option<PlayfieldBounds>,

    pub(super) movement_zone: MovementZone,
    pub(super) foot_entry: &'a dyn SearchFootEntry,
}

impl RetryInputs<'_> {

    fn zone_at(&self, level: usize, (x, y): (i16, i16)) -> Result<ZoneId, PathSearchFailure> {
        self.zone_grid
            .hierarchy_zone_at_native(level, (x as u16, y as u16))
            .ok_or(PathSearchFailure::MissingHierarchyCell)
    }

    fn level(&self, level: usize) -> Result<&ZoneLevelGraph, PathSearchFailure> {
        self.hierarchy
            .level(level)
            .ok_or(PathSearchFailure::MissingHierarchyCell)
    }
}

pub(super) fn update_hierarchical_edges(
    inputs: &RetryInputs<'_>,
    routes: &ZonePrecheckResult,
    cell: (u16, u16),
    exclusions: &mut ZonePrecheckExclusions,
) -> Result<bool, PathSearchFailure> {
    let cell = (cell.0 as i16, cell.1 as i16);
    let mut hierarchy_usable = true;
    for (level, route) in routes.routes().into_iter().enumerate() {
        let zone = inputs.zone_at(level, cell)?;
        match flood_fill_reachable_zones(inputs, cell, level, zone, exclusions)? {
            ZoneFlood::Unreached => {}

            ZoneFlood::Split => {
                hierarchy_usable &=
                    invalidate_zone_edge(inputs.level(level)?, route, zone, level, exclusions);
            }
        }
    }
    Ok(hierarchy_usable)
}

#[derive(Debug, PartialEq, Eq)]
enum ZoneFlood {

    Split,

    Unreached,
}

struct ZoneFloodScratch {
    stack: Vec<NativeCellIdentity>,
    reached: Vec<ZoneId>,
}

impl ZoneFloodScratch {
    fn clear(&mut self) {
        self.stack.clear();
        self.reached.clear();
    }
}

thread_local! {
    static ZONE_FLOOD_SCRATCH: RefCell<ZoneFloodScratch> = RefCell::new(ZoneFloodScratch {
        stack: Vec::new(),
        reached: Vec::new(),
    });
}

fn flood_fill_reachable_zones(
    inputs: &RetryInputs<'_>,
    start: (i16, i16),
    level: usize,
    zone: ZoneId,
    exclusions: &mut ZonePrecheckExclusions,
) -> Result<ZoneFlood, PathSearchFailure> {
    ZONE_FLOOD_SCRATCH.with(|cell| {
        if let Ok(mut scratch) = cell.try_borrow_mut() {
            flood_fill_reachable_zones_in(inputs, start, level, zone, exclusions, &mut scratch)
        } else {
            let mut scratch = ZoneFloodScratch {
                stack: Vec::new(),
                reached: Vec::new(),
            };
            flood_fill_reachable_zones_in(inputs, start, level, zone, exclusions, &mut scratch)
        }
    })
}

fn flood_fill_reachable_zones_in(
    inputs: &RetryInputs<'_>,
    start: (i16, i16),
    level: usize,
    zone: ZoneId,
    exclusions: &mut ZonePrecheckExclusions,
    scratch: &mut ZoneFloodScratch,
) -> Result<ZoneFlood, PathSearchFailure> {
    let terrain = inputs.terrain;
    let side: i16 = 1 << (level + 1);
    let mask = side - 1;
    let slot = |(x, y): (i16, i16)| ((x & mask) as usize, (y & mask) as usize);
    let mut visited = [[false; 8]; 8];
    let (x, y) = slot(start);
    visited[x][y] = true;

    scratch.clear();
    scratch.stack.push(terrain.native_cell_identity(start));

    let mut last_reached = ZONE_INVALID;
    while let Some(cell) = scratch.stack.pop() {
        for (direction, &(dx, dy)) in DIRECTION_DELTAS.iter().enumerate() {
            let (x, y) = terrain.native_cell_coord(cell);
            let neighbor = terrain
                .native_cell_identity((x.wrapping_add(dx as i16), y.wrapping_add(dy as i16)));
            let coord = terrain.native_cell_coord(neighbor);
            let neighbor_zone = inputs.zone_at(level, coord)?;
            let code = inputs
                .foot_entry
                .classify(SearchEntryQuery {
                    from: None,
                    candidate: SearchEntryCandidate::CopiedCoord((coord.0 as u16, coord.1 as u16)),
                    direction: direction as i32,
                    path_height: i32::from(terrain.native_cell_ground_fields(neighbor).0 as i8),
                })
                .map_err(PathSearchFailure::CellEntryUnavailable)?;

            let zone_type = terrain.native_cell_zone_type(neighbor);
            if code != 0 && is_passable_for_zone(zone_type, inputs.movement_zone) {
                continue;
            }
            if neighbor_zone == zone {
                let (x, y) = slot(coord);
                if !visited[x][y] {
                    visited[x][y] = true;
                    scratch.stack.push(neighbor);
                }
            } else if neighbor_zone != last_reached && neighbor_zone != ZONE_INVALID {
                last_reached = neighbor_zone;
                if !scratch.reached.contains(&neighbor_zone) {
                    scratch.reached.push(neighbor_zone);
                }
            }
        }
    }

    let probe = (
        start.0.wrapping_add(start.0 & mask),
        start.1.wrapping_add(start.1 & mask),
    );
    let side = side as usize;
    let unmarked = visited[..side]
        .iter()
        .any(|row| row[..side].contains(&false));
    if live_mode_one(
        &NativeCellQuery::canonical(terrain),
        inputs.bounds,
        (probe.0 as u16, probe.1 as u16),
    ) && inputs.zone_at(level, probe)? == zone
        && unmarked
    {
        return Ok(ZoneFlood::Split);
    }

    for edge in inputs.level(level)?.edges(zone) {
        if !scratch.reached.contains(&edge.neighbor) {
            exclusions.insert(level, zone, edge.neighbor);
        }
    }
    Ok(ZoneFlood::Unreached)
}

fn invalidate_zone_edge(
    graph: &ZoneLevelGraph,
    route: &[ZoneId],
    zone: ZoneId,
    level: usize,
    exclusions: &mut ZonePrecheckExclusions,
) -> bool {
    if route.len() < 2 {
        return false;
    }
    let Some(index) = route.iter().position(|&route_zone| route_zone == zone) else {
        return false;
    };
    let (from, to) = if index == route.len() - 1 {
        (route[index - 1], route[index])
    } else {
        (route[index], route[index + 1])
    };
    exclusions.insert(level, from, to);

    for beside_to in graph.edges(to).iter().rev() {
        let beside = beside_to.neighbor;
        if beside == from {
            continue;
        }
        for beside_from in graph.edges(from).iter().rev() {
            if beside_from.neighbor == beside {
                exclusions.insert(level, from, beside);
            }
        }
    }
    true
}

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
#[path = "precheck_retry_tests.rs"]
mod precheck_retry_tests;
