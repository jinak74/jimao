use std::collections::BTreeSet;
use std::sync::Arc;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;

fn marked_structure_movement_cells<'a>(
    entity: &'a GameEntity,
    interner: &StringInterner,
    rules: &'a RuleSet,
) -> impl Iterator<Item = (u16, u16)> + 'a {
    let marked = entity.category() == EntityCategory::Structure && entity.lifecycle.cell_marked();
    marked
        .then(|| {
            let object_type = interner.object_type(entity.type_ref(), rules);
            let foundation = object_type
                .map(|object| &object.foundation)
                .unwrap_or_else(|| entity.seldom.type_facts.foundation());
            let has_bib = object_type.is_some_and(|object| object.bib);
            crate::sim::production::building_movement_blocking_cells(
                (entity.position.rx(), entity.position.ry()),
                foundation,
                has_bib,
            )
        })
        .into_iter()
        .flatten()
}

pub(super) fn structure_movement_cells<'a>(
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    rules: &'a RuleSet,
    terrain: &'a ResolvedTerrainGrid,
) -> impl Iterator<Item = (u16, u16)> + 'a {
    entities
        .values_of_category(EntityCategory::Structure)
        .flat_map(move |entity| marked_structure_movement_cells(entity, interner, rules))
        .filter_map(move |coord| terrain.allocated_cell_coord(coord))
}

pub(super) fn structure_blocked_among(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    terrain: Option<&ResolvedTerrainGrid>,
    cells: &[(u16, u16)],
) -> BTreeSet<(u16, u16)> {
    let Some(terrain) = terrain else {
        return BTreeSet::new();
    };
    let requested: BTreeSet<_> = cells
        .iter()
        .filter_map(|&coord| terrain.allocated_cell_coord(coord))
        .collect();
    if requested.is_empty() {
        return requested;
    }
    structure_movement_cells(entities, interner, rules, terrain)
        .filter(|cell| requested.contains(cell))
        .collect()
}

pub(super) struct NavigationCaches<'a> {
    pub(super) zones: &'a mut Option<ZoneGrid>,
    pub(super) path: &'a mut Option<Arc<PathGrid>>,

    pub(super) overlays: Option<&'a OverlayGrid>,

    pub(super) playfield_bounds: Option<crate::map::playfield::PlayfieldBounds>,
}

impl NavigationCaches<'_> {

    pub(super) fn publish_recalculated_cell_with_presence(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        coord: (u16, u16),
        structure_blocked: bool,
    ) -> Result<(), String> {
        let cell = terrain
            .cell(coord.0, coord.1)
            .ok_or("Recalc cell is outside terrain")?;

        if self
            .zones
            .as_ref()
            .is_some_and(|zones| !zones.base_cell_attributes_current(terrain, coord.0, coord.1))
            && let Some(zones) = self.zones.as_mut()
        {
            zones.refresh_base_cell_attributes_at(terrain, coord.0, coord.1);
        }
        if let Some(path) = self.path.as_ref() {
            if path.width() != terrain.width() || path.height() != terrain.height() {
                return Err("path dimensions differ from terrain".into());
            }
            let overlays = self.overlays;
            if !path.resolved_cell_is_current(cell, overlays, structure_blocked)
                && !self.path.as_mut().is_some_and(|path| {
                    Arc::make_mut(path).refresh_resolved_cell(cell, overlays, structure_blocked)
                })
            {
                return Err("current path cell could not be published".into());
            }
        }
        Ok(())
    }

    pub(super) fn rebuild_dynamic(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        bridges: Option<&BridgeRuntimeState>,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
    ) -> Result<BTreeSet<(u16, u16)>, String> {
        let mut grid = PathGrid::from_resolved_terrain_with_bridges(terrain, self.overlays);

        let structure_cells: BTreeSet<_> =
            structure_movement_cells(entities, interner, rules, terrain).collect();
        for &(x, y) in &structure_cells {
            grid.block_structure_cell(x, y);
        }

        if let Some(zones) = self.zones.as_mut()
            && zones.is_native_load_pending()
        {
            zones.finish_native_load(
                &grid,
                terrain,
                bridges
                    .map(BridgeRuntimeState::endpoint_records)
                    .unwrap_or(&[]),
                self.playfield_bounds,
            )?;
            *self.path = Some(Arc::new(grid));
        } else {
            self.rebuild_zones(Arc::new(grid), terrain, bridges);
        }
        Ok(structure_cells)
    }

    pub(super) fn publish_recalculated_cell(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        coord: (u16, u16),
    ) -> Result<(), String> {

        let blocked =
            structure_movement_cells(entities, interner, rules, terrain).any(|cell| cell == coord);
        self.publish_recalculated_cell_with_presence(terrain, coord, blocked)
    }

    pub(super) fn publish_current_path_cell(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        coord: (u16, u16),
    ) -> Result<(), String> {
        let cell = terrain
            .cell(coord.0, coord.1)
            .ok_or("path cell is outside terrain")?;

        if let Some(path) = self.path.as_mut() {
            if path.width() != terrain.width() || path.height() != terrain.height() {
                return Err("path dimensions differ from terrain".into());
            }
            let structure_blocked = structure_movement_cells(entities, interner, rules, terrain)
                .any(|marked| marked == coord);
            if !Arc::make_mut(path).refresh_resolved_cell(cell, self.overlays, structure_blocked) {
                return Err("current path cell could not be published".into());
            }
        }
        Ok(())
    }

    pub(super) fn rebuild_zones(
        &mut self,
        path_grid: Arc<PathGrid>,
        terrain: &ResolvedTerrainGrid,
        bridges: Option<&BridgeRuntimeState>,
    ) {
        let records = bridges
            .map(BridgeRuntimeState::endpoint_records)
            .unwrap_or(&[]);
        let geometry = bridges.and_then(BridgeRuntimeState::native_zone_source_size);
        if self
            .zones
            .as_ref()
            .is_some_and(|zones| !zones.bridge_inputs_match(records, geometry))
        {
            self.rebuild_zones_full(path_grid, terrain, bridges);
            return;
        }

        if let (Some(prev), Some(zones)) = (self.path.as_deref(), self.zones.as_ref())
            && prev
                .diff_cells(&path_grid)
                .is_some_and(|changed| changed.is_empty())
            && zones.movement_classes_match(terrain)
        {

            *self.path = Some(path_grid);
            return;
        }
        self.rebuild_zones_full(path_grid, terrain, bridges);
    }

    pub(super) fn rebuild_zones_full(
        &mut self,
        path_grid: Arc<PathGrid>,
        terrain: &ResolvedTerrainGrid,
        bridges: Option<&BridgeRuntimeState>,
    ) {
        *self.zones = Some(
            ZoneGrid::build_with_native_map_context(
                &path_grid,
                terrain,
                bridges
                    .map(BridgeRuntimeState::endpoint_records)
                    .unwrap_or(&[]),
                bridges.and_then(BridgeRuntimeState::native_zone_source_size),
                self.playfield_bounds,
            )
            .into(),
        );
        *self.path = Some(path_grid);
    }
}
