use super::{FrameEffects, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::rng::SimRng;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::object_entry::mover_can_enter;

impl Simulation {
    pub(crate) fn chronoshift_house_to(
        &mut self,
        house: InternedId,
        target: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        if target == (0, 0) {
            return Ok(());
        }

        let offsets = &crate::sim::combat::cell_spread::sweep(11)[..=350];
        let mut offset = 0;
        let mut index = self.substrate.entities.foot_registry_len();
        while index != 0 {
            index -= 1;
            let Some(id) = self.substrate.entities.foot_registry_at(index) else {
                continue;
            };
            let Some(actor) = self.substrate.entities.get(id) else {
                continue;
            };

            if actor.owner() != house
                || !matches!(
                    actor.category(),
                    EntityCategory::Unit | EntityCategory::Infantry
                )
                || actor.passenger_role().transporter().is_some()
            {
                continue;
            }
            let infantry = actor.category() == EntityCategory::Infantry;
            let cell = loop {
                let Some(&(dx, dy)) = offsets.get(offset) else {
                    return Ok(());
                };
                let cell = (target.0.wrapping_add(dx), target.1.wrapping_add(dy));
                if mover_can_enter(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.fog,
                    &self.house_alliances,
                    &self.team_script_vm,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    id,
                    cell,
                    InfantryEntryArgs::REPAIR,
                    EntryQueryMode::CheckLocomotor,
                    rules,
                )? == 0
                {
                    break cell;
                }
                offset += 1;
            };
            let coord = chrono_warp_coord(
                &self.substrate,
                &self.interner,
                &mut self.scenario_rng,
                &self.resolved_terrain,
                cell,
                infantry,
                rules,
            )?;
            if self.foot_chrono_warp_to(id, coord, rules, registry, effects)? {
                offset += 1;
                if offset == offsets.len() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn chrono_warp_coord(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    rng: &mut SimRng,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    cell: (i16, i16),
    infantry: bool,
    rules: &RuleSet,
) -> Result<DriveCoord, String> {
    let terrain = resolved_terrain
        .as_ref()
        .ok_or("Chronoshift needs map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let identity = cells.lookup(cell);

    let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(identity, &cells);
    let mut coord = DriveCoord { x, y, z: 0 };
    coord.z = crate::sim::movement::ground_pose::query_ground_height(&cells, coord)?;
    if infantry {

        coord = crate::sim::world::Simulation::place_infantry_spot_in_cell(
            interner,
            &mut *rng,
            substrate,
            resolved_terrain,
            rules,
            identity,
            coord,
        )?
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    }
    Ok(coord)
}
