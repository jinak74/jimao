use super::*;
use crate::map::cell_index::NativeCellIdentity as Cell;
use crate::sim::bridge_state::Phase;
use crate::sim::bridge_state::publication::{self, BridgePublicationHost, CellCoord};
use crate::sim::bridge_state::ramp_repair::Family;
use crate::sim::world::FrameEffects;

#[path = "bridge_rim_publication.rs"]
mod rim_publication;

#[path = "bridge_tile_publication.rs"]
mod tile_publication;

#[path = "bridge_constructor_publication.rs"]
mod constructor_publication;

#[path = "bridge_pavement_publication.rs"]
mod pavement_publication;

#[path = "bridge_zone_publication.rs"]
mod zone_publication;

#[path = "bridge_occupants.rs"]
mod occupants;

#[path = "bridge_ordinary_publication.rs"]
mod ordinary_publication;

pub(crate) use ordinary_publication::{damage_ordinary, repair_from_engineer};

use crate::sim::world::cell_content::cell_overlay;
#[cfg(test)]
pub(in crate::sim::world) use ordinary_publication::tests::{
    ready_engineer, ready_repair_fixture, repair_frame,
};

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "bridge_pavement_publication_tests.rs"]
mod pavement_tests;

#[cfg(test)]
#[path = "bridge_publication_tests.rs"]
mod tests;

pub(super) struct BodyResult {
    pub returned: bool,
    pub collapsed: bool,
}

impl BodyResult {
    fn no_change() -> Self {
        Self {
            returned: false,
            collapsed: false,
        }
    }
}

pub(super) fn run_state_machine(
    sim: &mut Simulation,
    rules: &RuleSet,
    input: CellCoord,
    family: Family,
    frame_effects: &mut FrameEffects<'_>,
) -> BodyResult {
    let terrain = sim
        .resolved_terrain
        .as_ref()
        .expect("bridge damage terrain");
    let selected = terrain.native_cell_identity(input);
    if terrain.native_cell_flags(selected) & BRIDGE_FLAG_STRUCTURAL == 0 {
        let mut host = LivePublication {
            sim,
            rules,
            collapsed: false,
            frame_effects: frame_effects.reborrow(),
        };
        let returned = publication::advance_bridgehead(&mut host, input, family);
        return BodyResult {
            returned,
            collapsed: host.collapsed,
        };
    }
    let anchor = if terrain.native_cell_flags(selected) & BRIDGE_FLAG_ANCHOR_SELF != 0 {
        selected
    } else {
        match terrain.native_cell_anchor(selected) {
            Some(anchor) => anchor,
            None => return BodyResult::no_change(),
        }
    };
    let overlay = cell_overlay(
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        anchor,
    )
    .overlay_id;

    let anchor_overlays = match family {
        Family::High => [0x18, 0x19],
        Family::Low => [0xed, 0xee],
    };
    if !overlay.is_some_and(|overlay| anchor_overlays.contains(&overlay)) {
        return BodyResult::no_change();
    }
    let mut host = LivePublication {
        sim,
        rules,
        collapsed: false,
        frame_effects: frame_effects.reborrow(),
    };
    let returned = publication::advance_body_at_anchor(&mut host, input, anchor, family);
    BodyResult {
        returned,
        collapsed: host.collapsed,
    }
}

pub(super) fn update_adjacent_bridges(
    sim: &mut Simulation,
    rules: &RuleSet,
    input: CellCoord,
    family: Family,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let mut host = LivePublication {
        sim,
        rules,
        collapsed: false,
        frame_effects: frame_effects.reborrow(),
    };
    rim_publication::update(&mut host, input, family);
    host.collapsed
}

struct LivePublication<'a> {
    sim: &'a mut Simulation,
    rules: &'a RuleSet,
    collapsed: bool,
    frame_effects: FrameEffects<'a>,
}

impl LivePublication<'_> {
    fn terrain(&self) -> &ResolvedTerrainGrid {
        self.sim
            .resolved_terrain
            .as_ref()
            .expect("live bridge terrain")
    }

    fn real_coord(&self, cell: Cell) -> Option<(u16, u16)> {
        match cell {
            Cell::Real(index) => {
                let cell = &self.terrain().cells()[index];
                Some((cell.rx, cell.ry))
            }
            Cell::Dummy => None,
        }
    }

    fn retain_real_write(&mut self, cell: Cell) {
        let Cell::Real(index) = cell else { return };
        let terrain = self.sim.resolved_terrain.as_ref().expect("live terrain");
        if !terrain.bridge_flag_authority_matches_shape(&self.sim.real_cell_bridge_flags_0x1180) {
            *self.sim.real_cell_bridge_flags_0x1180 =
                terrain.capture_real_cell_bridge_flags_0x1180();
        }
        let resolved = &terrain.cells()[index];
        self.sim
            .real_cell_bridge_flags_0x1180
            .set_allocated_cell(index, resolved.bridge_facts.raw_flags);
        self.sim.dynamic_terrain_cells.record(resolved);
    }
}

impl BridgePublicationHost for LivePublication<'_> {
    type Cell = Cell;

    fn lookup(&mut self, coord: CellCoord) -> Cell {
        self.terrain().native_cell_identity(coord)
    }
    fn coord(&self, cell: Cell) -> CellCoord {
        self.terrain().native_cell_coord(cell)
    }
    fn flags(&self, cell: Cell) -> u32 {
        self.terrain().native_cell_flags(cell)
    }
    fn state(&self, cell: Cell) -> u8 {
        cell_overlay(
            self.sim.resolved_terrain.as_ref(),
            self.sim.overlay_grid.as_ref(),
            cell,
        )
        .overlay_data
    }
    fn write_flags(&mut self, cell: Cell, flags: u32) {
        self.sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .write_native_cell_flags(cell, flags);
        self.retain_real_write(cell);
    }
    fn write_state(&mut self, cell: Cell, state: u8) {
        match self.real_coord(cell) {
            Some((x, y)) => {
                if let Some(grid) = self.sim.overlay_grid.as_mut() {
                    grid.write_literal_bridge_state(x, y, state);
                }
            }
            None => self
                .terrain()
                .shared_cell_dummy()
                .write_overlay_state(state),
        }
        self.retain_real_write(cell);
    }
    fn write_anchor(&mut self, cell: Cell, anchor: Option<Cell>) {
        self.sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .write_native_cell_anchor(cell, anchor);
        self.retain_real_write(cell);
    }
    fn clear_overlay(&mut self, cell: Cell) {
        match self.real_coord(cell) {
            Some((x, y)) => {
                if let Some(grid) = self.sim.overlay_grid.as_mut() {
                    grid.clear_literal_overlay_identity(x, y);
                }
            }
            None => self
                .terrain()
                .shared_cell_dummy()
                .write_overlay_identity(-1),
        }
        self.retain_real_write(cell);
    }
    fn corrected_deck_at(&self, (x, y): CellCoord) -> Option<i16> {
        let terrain = self.terrain();
        let index = terrain.native_fixed_cell_index(x, y)?;
        terrain.corrected_high_bridge_deck_at(Cell::Real(index))
    }
    fn fallout(&mut self, cell: Cell, corrected_deck_level: Option<i16>) {
        self.collapsed = true;
        let point = self.coord(cell);
        publish_bridge_cell_fallout(
            self.sim,
            self.rules,
            PendingBridgeCell {
                point,
                corrected_deck_level,
            },
            Some(self.rules.overlay_registry()),
            &mut self.frame_effects,
        );
    }
    fn radar(&mut self, cell: Cell) {
        let (x, y) = self.coord(cell);
        self.sim.dirty_cells.mark_radar([(x as u16, y as u16)]);
    }
    fn perpendicular(
        &mut self,
        input: CellCoord,
        axis: Axis,
        phase: Phase,
        direction: u8,
        family: Family,
    ) {
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[usize::from(direction & 7)];

        let target_coord = (
            input.0.wrapping_add(dx as i16),
            input.1.wrapping_add(dy as i16),
        );
        let target = self.lookup(target_coord);
        if self.flags(target) & BRIDGE_FLAG_ANCHOR_SELF != 0
            && let Some(next) =
                crate::sim::bridge_specs::apply_ramp_transition(self.state(target), axis, phase)
        {
            if next == 0 {
                self.perpendicular(target_coord, axis, phase, direction, family);
                publication::set_bridge_direction(
                    self,
                    target,
                    if axis == Axis::NS { 0 } else { 6 },
                    false,
                );
            }
            self.write_state(target, next);
            if next == 0 {
                self.clear_overlay(target);
                self.radar(target);
            }
        }
        if let Err(error) =
            self.perpendicular_tile_tail(target_coord, target, axis, phase, direction, family)
        {

            log::error!("bridge tile update at {target_coord:?} failed: {error}");
        }
    }
    fn rim(&mut self, coord: CellCoord, family: Family) {
        rim_publication::update(self, coord, family);
    }
    fn zones(&mut self, query: CellCoord) {
        let _ = invalidate_bridge_zones(
            &self.sim.resolved_terrain,
            &mut self.sim.bridge_state,
            query,
        );
        publish_bridge_navigation(
            self.sim.playfield_bounds(),
            &self.sim.substrate.entities,
            &self.sim.interner,
            &mut self.sim.zone_grid,
            &mut self.sim.path_grid,
            &mut self.sim.structure_navigation_cells,
            self.sim.resolved_terrain.as_ref(),
            self.sim.bridge_state.as_ref(),
            self.sim.overlay_grid.as_ref(),
            self.rules,
        );
    }
    fn tile(&self, cell: Cell) -> i32 {
        LivePublication::tile(self, cell)
    }
    fn subtile(&self, cell: Cell) -> u8 {
        LivePublication::subtile(self, cell)
    }
    fn level(&self, cell: Cell) -> i8 {
        LivePublication::level(self, cell)
    }
    fn flood(&mut self, coord: CellCoord, tile: i32, level: i32) {
        if let Err(error) = self.replace_tiles(coord, tile, level) {
            log::error!("bridge flood at {coord:?} failed: {error}");
        }
    }
    fn recalc_zones(&mut self, cells: &[CellCoord]) {
        if let Err(error) = self.recalculate_bridge_zones(cells) {
            log::error!("bridge zone batch at {:?} failed: {error}", cells.first());
        }
    }
    fn middles(&self, family: Family) -> Option<(i32, [i32; 2])> {
        super::family_rim_tiles(self.terrain(), family).map(|keys| (keys.base, keys.middle))
    }
}
