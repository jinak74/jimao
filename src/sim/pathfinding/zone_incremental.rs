use super::PathGrid;
use super::zone_build::hierarchy::{
    LocalHierarchyPatchResult, build_zone_hierarchy_with_query, patch_zone_hierarchy_with_query,
};
use super::zone_build::projected_zone_record_index;
use super::zone_map::{ZONE_INVALID, ZoneGrid, ZoneId};
use crate::map::resolved_terrain::{ResolvedTerrainGrid, zone_class};

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
mod native_repair_tests {
    include!("base_zone_repair_native_tests.rs");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PackedZoneCoord(u32);

impl PackedZoneCoord {
    pub(crate) const fn new(x: i16, y: i16) -> Self {
        Self((x as u16 as u32) | ((y as u16 as u32) << 16))
    }

    pub(crate) const fn unpack(self) -> (i16, i16) {
        (self.0 as u16 as i16, (self.0 >> 16) as u16 as i16)
    }
}

pub(crate) trait ZoneBatchHost {
    type Error;
    fn admitted(&mut self, coord: (i16, i16)) -> Result<bool, Self::Error>;
    fn clear_fine_zone(&mut self, coord: (i16, i16)) -> Result<(), Self::Error>;
    fn recalc_at(&mut self, coord: (i16, i16)) -> Result<(), Self::Error>;
    fn fine_zone(&self, coord: (i16, i16)) -> Result<ZoneId, Self::Error>;
    fn patch_hierarchy(&mut self, coord: (i16, i16)) -> Result<(), Self::Error>;
}

pub(crate) fn recalculate_zone_batch<H: ZoneBatchHost>(
    host: &mut H,
    cells: &[(i16, i16)],
) -> Result<(), H::Error> {
    for &coord in cells.iter().rev() {
        if host.admitted(coord)? {
            host.clear_fine_zone(coord)?;
            host.recalc_at(coord)?;
        }
    }
    for &coord in cells.iter().rev() {
        if host.admitted(coord)? && host.fine_zone(coord)? == ZONE_INVALID {
            host.patch_hierarchy(coord)?;
        }
    }
    Ok(())
}

pub(crate) fn recalculate_zone_rectangle<H: ZoneBatchHost>(
    host: &mut H,
    [x, y, width, height]: [i32; 4],
) -> Result<(), H::Error> {
    let mut cells = Vec::new();
    for x in x..x.wrapping_add(width) {
        for y in y..y.wrapping_add(height) {
            cells.push((x as i16, y as i16));
        }
    }
    recalculate_zone_batch(host, &cells)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZoneRepairKind {
    AssignOrphaned,

    MergeAdjacent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZoneRepairOutcome {
    OutsideNoOp,
    SentinelNoOp,
    Adopted { cluster: ZoneId },
    FullRebuild,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BaseRepairDecision {
    OutsideNoOp,
    SentinelNoOp,
    Adopt(ZoneId),
    FullRebuild,
}

pub(crate) fn repair_zone_cell(
    zone_grid: &mut ZoneGrid,
    packed_coord: PackedZoneCoord,
    kind: ZoneRepairKind,
    path_grid: &PathGrid,
    bounds: Option<crate::map::playfield::PlayfieldBounds>,
    resolved_terrain: &ResolvedTerrainGrid,
    bridge_records: &[crate::sim::bridge_state::BridgeEndpointRecord],
) -> ZoneRepairOutcome {
    let coord = packed_coord.unpack();
    let width = zone_grid.width();
    let height = zone_grid.height();

    let base = zone_grid.base_topology();
    let index = projected_zone_record_index(width, height, base.native_bridge_source_size, coord);
    let decision = if let Some(index) = index {
        decide_base_zone_repair(
            base,
            index,
            (index % usize::from(width)) as i32,
            (index / usize::from(width)) as i32,
            width,
            height,
            kind,
        )
    } else if base.native_bridge_source_size.is_some() {
        BaseRepairDecision::SentinelNoOp
    } else {
        BaseRepairDecision::OutsideNoOp
    };

    let outcome = match decision {
        BaseRepairDecision::OutsideNoOp => ZoneRepairOutcome::OutsideNoOp,
        BaseRepairDecision::SentinelNoOp => ZoneRepairOutcome::SentinelNoOp,
        BaseRepairDecision::Adopt(cluster) => {
            let index = index.expect("only a represented retained cell can adopt");
            zone_grid.base_topology_mut().zone_ids[index] = cluster;
            zone_grid.project_adopted_base_cell(index);
            ZoneRepairOutcome::Adopted { cluster }
        }
        BaseRepairDecision::FullRebuild => {
            zone_grid.rebuild_base_connectivity_preserving_hierarchy(
                path_grid,
                resolved_terrain,
                bridge_records,
            );
            ZoneRepairOutcome::FullRebuild
        }
    };

    repair_zone_hierarchy_around_cell(zone_grid, coord, bounds, resolved_terrain, bridge_records);
    outcome
}

pub(crate) fn repair_zone_hierarchy_around_cell(
    zone_grid: &mut ZoneGrid,
    coord: (i16, i16),
    bounds: Option<crate::map::playfield::PlayfieldBounds>,
    resolved_terrain: &ResolvedTerrainGrid,
    bridge_records: &[crate::sim::bridge_state::BridgeEndpointRecord],
) {
    let (width, height) = (zone_grid.width(), zone_grid.height());
    let (base, hierarchy) = zone_grid.base_and_hierarchy_mut();

    let patch_result = patch_zone_hierarchy_with_query(
        hierarchy,
        base,
        resolved_terrain,
        bridge_records,
        coord,
        width,
        height,
        &mut |x, y| {
            crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (x, y),
                bounds,
                Some(resolved_terrain),
            )
        },
    );
    if patch_result == LocalHierarchyPatchResult::NeedsFullRebuild {
        let base = zone_grid.base_topology_mut().clone();
        zone_grid.replace_hierarchy(build_zone_hierarchy_with_query(
            &base,
            Some(resolved_terrain),
            bridge_records,
            width,
            height,
            &mut |x, y| {
                crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (x, y),
                    bounds,
                    Some(resolved_terrain),
                )
            },
        ));
    }
}

fn decide_base_zone_repair(
    base: &super::zone_build::BaseZoneTopology,
    target_index: usize,
    x: i32,
    y: i32,
    width: u16,
    height: u16,
    kind: ZoneRepairKind,
) -> BaseRepairDecision {
    let target_type = base.movement_classes[target_index];
    if target_type == zone_class::OUTSIDE {
        return BaseRepairDecision::SentinelNoOp;
    }

    let neighbors: [(u8, ZoneId); 8] = std::array::from_fn(|neighbor_index| {
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[neighbor_index];
        let (nx, ny) = if let Some(size) = base.native_bridge_source_size {

            let side = size.0.wrapping_add(size.1).wrapping_add(1);
            let Some(count) = side
                .checked_mul(side)
                .filter(|&count| side > 0 && count > 0)
            else {
                return (zone_class::OUTSIDE, ZONE_INVALID);
            };
            let native = y
                .wrapping_mul(side)
                .wrapping_add(x)
                .wrapping_add(dy.wrapping_mul(side))
                .wrapping_add(dx);
            if !(0..count).contains(&native) {
                return (zone_class::OUTSIDE, ZONE_INVALID);
            }
            (native % side, native / side)
        } else {
            (x + dx, y + dy)
        };
        if nx < 0 || ny < 0 || nx >= i32::from(width) || ny >= i32::from(height) {
            return (zone_class::OUTSIDE, ZONE_INVALID);
        }
        let index = ny as usize * width as usize + nx as usize;
        (
            base.movement_classes[index],
            base.zone_ids.get(index).copied().unwrap_or(ZONE_INVALID),
        )
    });

    let candidate = neighbors.iter().find(|&&(neighbor_type, _)| match kind {
        ZoneRepairKind::AssignOrphaned => neighbor_type == zone_class::GROUND,
        ZoneRepairKind::MergeAdjacent => neighbor_type == target_type,
    });
    let Some(&(_, candidate_cluster)) = candidate else {
        return BaseRepairDecision::FullRebuild;
    };

    let row0 = &base.raw_zone_ids_by_row[0];

    let mapped = |cluster: ZoneId| {
        row0.get(cluster as usize)
            .copied()
            .unwrap_or(super::zone_map::raw_zone_invalid(
                crate::map::cell_index::CellGrid::for_extent(width, height),
            ))
    };
    let mut previous_cluster = ZONE_INVALID;
    let mut transitions = 0u8;
    for &(neighbor_type, cluster) in &neighbors {
        if mapped(cluster) != mapped(previous_cluster) && neighbor_type != zone_class::OUTSIDE {
            transitions += 1;
            previous_cluster = cluster;
        }
    }
    if transitions >= 4
        || (kind == ZoneRepairKind::AssignOrphaned && target_type != zone_class::GROUND)
    {
        BaseRepairDecision::FullRebuild
    } else {
        BaseRepairDecision::Adopt(candidate_cluster)
    }
}
