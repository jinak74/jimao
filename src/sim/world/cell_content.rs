use super::Simulation;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayCell;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::sim_map_services::cell_grid;
use crate::sim::world::sim_navigation_rebuild::publish_cell_and_assign_orphaned_zone;

impl Simulation {

    pub(crate) fn remove_exploding_overlay(
        &mut self,
        cell: NativeCellIdentity,
        rules: &crate::rules::ruleset::RuleSet,
        registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        effects: &mut super::FrameEffects<'_>,
    ) -> bool {
        if !cell_overlay(
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            cell,
        )
        .overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.explodes)
        {
            return false;
        }
        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return false;
        };
        let (x, y) = terrain.native_cell_coord(cell);
        let coord = (x as u16, y as u16);

        self.dirty_cells.mark_cell(coord);
        match cell {
            NativeCellIdentity::Real(_) => {
                let (Some(grid), Some(terrain)) =
                    (self.overlay_grid.as_mut(), self.resolved_terrain.as_mut())
                else {
                    return false;
                };
                grid.clear_literal_overlay_identity(coord.0, coord.1);
                grid.recalculate_runtime_cell(terrain, registry, coord);
            }
            NativeCellIdentity::Dummy => {

                terrain.shared_cell_dummy().write_overlay_identity(-1);
            }
        }
        publish_cell_and_assign_orphaned_zone(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            self.resolved_terrain.as_ref(),
            self.bridge_state.as_ref(),
            self.overlay_grid.as_ref(),
            rules,
            coord,
            None,
        );
        self.stop_all_targeting_cell(coord.0, coord.1, rules, effects);
        true
    }
}

pub(crate) fn cell_overlay(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    cell: NativeCellIdentity,
) -> OverlayCell {
    let Some(terrain) = resolved_terrain else {
        return OverlayCell::default();
    };
    match cell {
        NativeCellIdentity::Real(index) => {
            let c = &terrain.cells()[index];
            overlays.map_or_else(OverlayCell::default, |grid| *grid.cell(c.rx, c.ry))
        }
        NativeCellIdentity::Dummy => {
            let (identity, state) = terrain.shared_cell_dummy().overlay_identity_state();
            OverlayCell {
                overlay_id: u8::try_from(identity).ok(),
                overlay_data: state,
                wall_owner: None,
                rubble_building_type: None,
            }
        }
    }
}

impl Simulation {
    pub fn cell_objects(
        &self,
        cell: (u16, u16),
        layer: MovementLayer,
    ) -> impl Iterator<Item = CellObjectMember> + '_ {
        cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            cell,
            layer,
        )
    }
}

pub fn cell_objects<'w>(
    occupancy: &'w OccupancyGrid,
    terrain_objects: &'w TerrainObjectStore,
    cell: (u16, u16),
    layer: MovementLayer,
) -> impl Iterator<Item = CellObjectMember> + 'w {
    occupancy.cell_objects(cell.0, cell.1, layer, terrain_objects.members_at(cell))
}

pub(crate) fn native_cell_content<'w>(
    occupancy: &'w OccupancyGrid,
    terrain_objects: &'w TerrainObjectStore,
    terrain: Option<&'w ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> impl Iterator<Item = CellObjectMember> + 'w {
    let layer = if cell_has_bridge_head(terrain, cell) {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    cell_objects(occupancy, terrain_objects, cell, layer)
}

pub(crate) fn cell_has_bridge_head(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        crate::sim::cell_rect::get_cellclass_fallback(
            Some(terrain),
            i32::from(cell.0),
            i32::from(cell.1),
        )
        .bridge_flags_0x1180()
            & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
            != 0
    })
}

impl Simulation {

    pub fn first_ground_cell_object(&self, cell: (u16, u16)) -> Option<CellObjectMember> {
        first_ground_cell_object(&self.substrate.occupancy, &self.terrain_objects, cell)
    }
}

pub fn first_ground_cell_object(
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    cell: (u16, u16),
) -> Option<CellObjectMember> {
    cell_objects(occupancy, terrain_objects, cell, MovementLayer::Ground).next()
}

pub(crate) fn cell_object_list_location(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    object: CellObjectMember,
) -> Option<((u16, u16), MovementLayer)> {
    match object {
        CellObjectMember::Entity(id) => {
            let entity = entities.get(id)?;
            let cell = (entity.position.rx(), entity.position.ry());

            let layer = occupancy.listed_layer(cell.0, cell.1, id)?;
            entity.lifecycle.cell_marked().then_some((cell, layer))
        }
        CellObjectMember::Terrain(id) => {
            let terrain = terrain_objects.objects().get(&id)?;
            if !terrain.is_live() {
                return None;
            }

            let (x, y) = terrain.cell();
            let cell = cell_grid(playfield_bounds, playfield_size_height, resolved_terrain)
                .canonical_coord(i32::from(x), i32::from(y))?;
            Some((cell, MovementLayer::Ground))
        }
    }
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn next_cell_object(&self, object: CellObjectMember) -> Option<CellObjectMember> {
        next_cell_object(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            object,
        )
    }
}

pub(crate) fn next_cell_object(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    object: CellObjectMember,
) -> Option<CellObjectMember> {
    if let CellObjectMember::Terrain(id) = object {

        if let Some(next) = terrain_objects.next_in_cell(id) {
            return Some(CellObjectMember::Terrain(next));
        }
    }
    let (cell, layer) = cell_object_list_location(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        entities,
        terrain_objects,
        terrain,
        object,
    )?;
    if matches!(object, CellObjectMember::Terrain(_)) {

        return occupancy
            .first_building_on_layer(cell.0, cell.1, layer)
            .map(CellObjectMember::Entity);
    }
    let mut members = cell_objects(occupancy, terrain_objects, cell, layer);
    members.find(|candidate| *candidate == object)?;
    members.next()
}
