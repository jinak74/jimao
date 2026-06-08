use super::Simulation;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::components::DriveCoord;
use crate::sim::movement::ground_pose::{deck_surface_z, query_ground_height};
use crate::sim::scenario_session::ScenarioSession;

impl Simulation {

    #[cfg(test)]
    pub(crate) fn trigger_waypoint_ground_coord(&self, index: i32) -> Option<[i32; 3]> {
        trigger_waypoint_ground_coord(&self.session, self.resolved_terrain.as_ref(), index)
    }
}

pub(crate) fn trigger_waypoint_ground_coord(
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    index: i32,
) -> Option<[i32; 3]> {
    trigger_cell_ground_coord(terrain, session.waypoint_cell(index)?)
}

pub(crate) fn trigger_cell_ground_coord(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> Option<[i32; 3]> {
    let terrain = resolved_terrain?;
    let cells = NativeCellQuery::canonical(terrain);
    let center = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(cell.0),
            y: i32::from(cell.1),
        },
        0,
    );
    let (x, y) = (center.x, center.y);
    let z = query_ground_height(&cells, DriveCoord { x, y, z: 0 })
        .expect("authored camera ground query requires a valid native slope");
    Some([x, y, z])
}

pub(crate) fn trigger_waypoint_coord(
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    index: i32,
) -> Option<[i32; 3]> {
    trigger_cell_coord(terrain, session.waypoint_cell(index)?)
}

impl Simulation {

    pub fn trigger_cell_coord(&self, cell: (i16, i16)) -> Option<[i32; 3]> {
        trigger_cell_coord(self.resolved_terrain.as_ref(), cell)
    }
}

pub fn trigger_cell_coord(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> Option<[i32; 3]> {
    let [x, y, mut z] = trigger_cell_ground_coord(terrain, cell)?;
    let cells = NativeCellQuery::canonical(terrain?);
    let first = cells.lookup(cell);
    if cells.flags(first) & 0x100 != 0 || cells.flags(cells.lookup(cell)) & 0x400 != 0 {
        z = deck_surface_z(&cells, first, z);
    }
    Some([x, y, z])
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn trigger_waypoint_location(&self, index: i32) -> Option<[i32; 3]> {
        trigger_waypoint_location(&self.session, self.resolved_terrain.as_ref(), index)
    }
}

pub(crate) fn trigger_waypoint_location(
    session: &ScenarioSession,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    index: i32,
) -> Option<[i32; 3]> {
    let cell = session.waypoint_cell(index)?;
    let terrain = resolved_terrain?;
    let cells = NativeCellQuery::canonical(terrain);
    let identity = cells.lookup(cell);
    let (x, y, z) = crate::sim::cell_kernel::native_cell_own_coords(identity, &cells)?;
    let z = if cells.flags(identity) & 0x500 != 0 {
        deck_surface_z(&cells, identity, z as i32)
    } else {
        z as i32
    };
    Some([x as i32, y as i32, z])
}
