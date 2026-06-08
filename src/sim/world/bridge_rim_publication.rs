use super::*;
use crate::map::bridge_rim_tiles::HighBridgeRimTiles;
use crate::sim::bridge_state::rim::{self, HighBridgeRimHost, RimBounds, RimCell, RimCoord};
use crate::sim::world::sim_map_services::map_size_diamond;

pub(super) fn update(publication: &mut LivePublication<'_>, input: RimCoord, family: Family) {
    let Some(tiles) = super::super::family_rim_tiles(publication.terrain(), family) else {

        return;
    };
    let bounds = match family {
        Family::High => {
            let Some((width, height)) = map_size_diamond(
                publication.sim.playfield_bounds(),
                publication.sim.playfield_size_height(),
            ) else {
                return;
            };
            RimBounds::Diamond { width, height }
        }
        Family::Low => RimBounds::Rect(NativeStartBounds::from_session(
            publication.sim.session(),
            publication.terrain(),
        )),
    };
    rim::update_adjacent(
        &mut LiveRim {
            publication,
            tiles,
            bounds,
        },
        input,
    );
}

struct LiveRim<'a, 'world> {
    publication: &'a mut LivePublication<'world>,
    tiles: HighBridgeRimTiles,
    bounds: RimBounds,
}

impl HighBridgeRimHost for LiveRim<'_, '_> {
    type Cell = Cell;

    fn tiles(&self) -> HighBridgeRimTiles {
        self.tiles
    }
    fn bounds(&self) -> RimBounds {
        self.bounds
    }
    fn cell(&mut self, coord: RimCoord) -> Cell {
        self.publication.lookup(coord)
    }
    fn read(&self, cell: Cell) -> RimCell {
        let terrain = self.publication.terrain();
        RimCell {
            coord: self.publication.coord(cell),
            flags: self.publication.flags(cell),
            tile: terrain.native_cell_tile_index(cell),
            subtile: terrain.native_cell_sub_tile(cell),
            anchor: terrain
                .native_cell_anchor(cell)
                .map(|anchor| terrain.native_cell_coord(anchor)),
        }
    }
    fn allocated(&self, coord: RimCoord) -> bool {
        self.publication
            .terrain()
            .native_fixed_cell_index(coord.0, coord.1)
            .is_some()
    }
    fn clear_group(&mut self, cell: Cell, direction: u8) {
        publication::set_bridge_direction(self.publication, cell, direction, false);
    }
    fn clear_overlay_and_mark_radar(&mut self, cell: Cell) {
        self.publication.write_state(cell, 0);
        self.publication.clear_overlay(cell);
        self.publication.radar(cell);
    }
    fn notify_span(&mut self, first: RimCoord, end: RimCoord) {
        rim::notify_span_cells(self, first, end);
    }
    fn notify_cell(&mut self, cell: Cell) {
        let publication = &mut *self.publication;
        publication.sim.dispatch_bridge_cell_tag_event(
            cell,
            publication.rules,
            Some(publication.rules.overlay_registry()),
            &mut publication.frame_effects,
        );
    }

    fn mark_span(&mut self, _start: RimCoord, _end: RimCoord) {}
    fn reset_span_marks(&mut self) {}
    fn mark_screen(&mut self) {}
}
