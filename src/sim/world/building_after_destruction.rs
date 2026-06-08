use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use std::collections::BTreeSet;

use crate::sim::intern::InternedId;

use super::{FrameEffects, Simulation};
use crate::sim::world::sim_navigation_rebuild::publish_cell_and_assign_orphaned_zone;

impl Simulation {

    pub(crate) fn building_after_destruction(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        type_id: InternedId,
        origin: (u16, u16),
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(registry) = registry else {
            return;
        };
        let Some(object) = self.interner.object_type(type_id, rules) else {
            return;
        };
        if rules.building_rubble_art(&object.id).is_some() {
            self.leave_building_rubble(
                rules,
                registry,
                type_id,
                &object.foundation,
                origin,
                effects,
            );
        }
        if object.crate_beneath {
            let powerup = object
                .crate_beneath_is_money
                .then_some(crate::rules::powerups::POWERUP_MONEY as u8);
            if let Err(error) = crate::sim::crates::place_crate(
                self,
                rules,
                registry,
                (origin.0 as i16, origin.1 as i16),
                powerup,
            ) {
                log::error!("CrateBeneath placement failed: {error}");
            }
        }
    }

    fn leave_building_rubble(
        &mut self,
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        type_id: InternedId,
        foundation: &crate::rules::foundation::Foundation,
        origin: (u16, u16),
        effects: &mut FrameEffects<'_>,
    ) {
        let cells: Vec<_> =
            crate::sim::crew_survival::foundation_cells(origin.0, origin.1, foundation).collect();

        let navigation_installed = self.path_grid.is_some() || self.zone_grid.is_some();
        let blocked = if navigation_installed {
            super::navigation::structure_blocked_among(
                &self.substrate.entities,
                &self.interner,
                rules,
                self.resolved_terrain.as_ref(),
                &cells,
            )
        } else {
            BTreeSet::new()
        };
        for cell in cells {
            self.dirty_cells.mark_radar([cell]);
            self.dirty_cells.mark_tactical(cell);
            let (Some(grid), Some(terrain)) =
                (self.overlay_grid.as_mut(), self.resolved_terrain.as_mut())
            else {
                break;
            };
            if !grid.write_rubble_fields(terrain, registry, cell.0, cell.1) {
                continue;
            }
            grid.recalculate_runtime_cell(terrain, registry, cell);
            if navigation_installed {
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
                    cell,
                    Some(&blocked),
                );
            }
            self.stop_all_targeting_cell(cell.0, cell.1, rules, effects);
        }
        if let Some(grid) = self.overlay_grid.as_mut() {
            grid.set_rubble_building_type(origin.0, origin.1, type_id);
        }
    }
}
