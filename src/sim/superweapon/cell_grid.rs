use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};
use crate::sim::entity_store::EntityStore;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
#[cfg(all(test, tests_sim_superweapon))]
use crate::sim::world::Simulation;
use crate::sim::world::effective_shared_cell_dummy;

pub(super) fn native_cells_3x3(rx: u16, ry: u16) -> impl Iterator<Item = (i16, i16)> {
    const OFFSETS: [(i16, i16); 9] = [
        (0, 0),
        (1, 0),
        (1, -1),
        (0, -1),
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ];
    OFFSETS
        .into_iter()
        .map(move |(dx, dy)| ((rx as i16).wrapping_add(dx), (ry as i16).wrapping_add(dy)))
}

pub(crate) fn selected_cell_list(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    x: i16,
    y: i16,
) -> Option<((u16, u16), MovementLayer)> {
    match get_cellclass_fallback(terrain, i32::from(x), i32::from(y)) {
        CellRef::Real(cell) => Some((
            (cell.rx, cell.ry),
            if cell.bridge_facts.raw_flags & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            },
        )),
        CellRef::Dummy { .. } => {
            if terrain.is_none() {
                effective_shared_cell_dummy(terrain, shared_cell_dummy)
                    .stamp_coord(i32::from(x), i32::from(y));
            }
            None
        }
    }
}

pub(super) fn cell_has_bridge_flag(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    x: i16,
    y: i16,
) -> bool {
    get_cellclass_fallback(terrain, i32::from(x), i32::from(y)).bridge_flags_0x1180()
        & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
        != 0
}

pub(super) fn bridge_adjusted_z(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    x: i16,
    y: i16,
    z: i32,
) -> i32 {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::movement::ground_pose::deck_surface_z;

    let Some(terrain) = resolved_terrain else {
        return if cell_has_bridge_flag(resolved_terrain, x, y) {
            z.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        } else {
            z
        };
    };
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup((x, y));
    if cells.flags(cell) & BRIDGE_FLAG_STRUCTURAL != 0 {
        deck_surface_z(&cells, cell, z)
    } else {
        z
    }
}

pub(super) fn live_successor(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    current: u64,
    visited_cell: (u16, u16),
    visited_layer: MovementLayer,
) -> Option<u64> {
    if let Some(cell) = occupancy.get(visited_cell.0, visited_cell.1)
        && cell
            .iter_layer(visited_layer)
            .any(|member| member.entity_id == current)
    {
        return cell.next_on_layer(visited_layer, current);
    }
    let object = entities.get(current)?;
    let cell = occupancy.get(object.position.rx(), object.position.ry())?;

    let layer = cell
        .occupants
        .iter()
        .find(|member| member.entity_id == current)?
        .layer;
    cell.next_on_layer(layer, current)
}

#[cfg(all(test, tests_sim_superweapon))]
mod tests {
    use super::*;

    #[test]
    fn an_off_map_cell_reads_the_dummys_live_bridge_flag() {
        let mut sim = Simulation::new();
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
                1,
                1,
                vec![crate::map::resolved_terrain::test_flat_cell(0, 0)],
            ),
        );
        assert!(!cell_has_bridge_flag(sim.resolved_terrain.as_ref(), 5, 5));
        crate::sim::world::effective_shared_cell_dummy(
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
        )
        .test_set_retained_bridge_flags(crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL);
        assert!(cell_has_bridge_flag(sim.resolved_terrain.as_ref(), 5, 5));
        assert!(!cell_has_bridge_flag(sim.resolved_terrain.as_ref(), 0, 0));
    }
}
