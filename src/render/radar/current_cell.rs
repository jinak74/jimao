use std::collections::HashMap;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::runtime::SimRuntime;

use super::helpers::{
    OverlayClassification, current_cell_radar_source, minimap_overlay_datum,
    radar_colors_for_tmp_metadata,
};

#[derive(Clone, Copy)]
pub(crate) struct CurrentRadarCellAuthority<'a> {
    resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    overlay_grid: Option<&'a OverlayGrid>,
    rules: Option<&'a RuleSet>,
}

impl<'a> CurrentRadarCellAuthority<'a> {
    pub(crate) fn new(
        resolved_terrain: Option<&'a ResolvedTerrainGrid>,
        overlay_grid: Option<&'a OverlayGrid>,
        rules: Option<&'a RuleSet>,
    ) -> Self {
        Self {
            resolved_terrain,
            overlay_grid,
            rules,
        }
    }

    pub(crate) fn resolved_terrain(&self) -> Option<&'a ResolvedTerrainGrid> {
        self.resolved_terrain
    }

    pub(crate) fn from_runtime(runtime: &'a SimRuntime) -> Self {
        Self::new(
            runtime.simulation.resolved_terrain(),
            runtime.simulation.overlay_grid(),
            Some(&runtime.resources.rules),
        )
    }

    pub(crate) fn tile_radar_colors(
        self,
        rx: u16,
        ry: u16,
        terrain_brightness: f32,
    ) -> Option<([u8; 3], [u8; 3])> {
        let metadata = self.resolved_terrain?.current_tile_radar_metadata(rx, ry)?;
        Some(radar_colors_for_tmp_metadata(
            metadata.left,
            metadata.right,
            metadata.valid,
            terrain_brightness,
        ))
    }

    pub(super) fn source(
        self,
        rx: u16,
        ry: u16,
        structural_bridge_color: [u8; 3],
        overlay_radar_colors: &HashMap<(u8, u8), [u8; 3]>,
    ) -> Option<([u8; 3], OverlayClassification)> {
        let terrain_object_present = self
            .resolved_terrain
            .and_then(|terrain| terrain.cell(rx, ry))
            .is_some_and(|cell| cell.terrain_object_occupation.is_some());
        let resolved_cell = self
            .resolved_terrain
            .and_then(|terrain| terrain.cell(rx, ry));

        let structural_bridge_present =
            resolved_cell.is_some_and(|cell| cell.bridge_facts.has_structural_bridge());

        let high_walker = resolved_cell.is_some_and(|cell| {
            cell.bridge_facts.family != crate::map::bridge_facts::BridgeStampFamily::None
                && cell.bridge_facts.raw_flags
                    & (crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                        | crate::map::bridge_facts::BRIDGE_FLAG_DESTROYED_OR_RAMP)
                    != 0
        });

        let overlay = self.overlay_grid.and_then(|grid| {
            let cell = grid.cell(rx, ry);
            let data = if high_walker { 0 } else { cell.overlay_data };
            cell.overlay_id.map(|overlay_id| {
                minimap_overlay_datum(
                    rx,
                    ry,
                    overlay_id,
                    data,
                    self.rules.map(RuleSet::overlay_registry),
                    self.rules,
                )
            })
        });
        current_cell_radar_source(
            terrain_object_present,
            structural_bridge_present,
            overlay,
            structural_bridge_color,
            overlay_radar_colors,
        )
    }
}

#[cfg(all(test, tests_render_a_r))]
#[path = "current_cell_tests.rs"]
mod tests;

#[cfg(all(test, tests_render_a_r))]
#[path = "current_cell_damage_pipeline_tests.rs"]
mod damage_pipeline_tests;
