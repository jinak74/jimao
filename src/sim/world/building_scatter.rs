use super::{FrameAdvanceError, Simulation};
use crate::map::cell_index::NativeCellIdentity;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::{ScatterFlags, locomotor::MovementLayer};
use crate::sim::world::FrameEffects;

fn building_scatter_error(
    binary_frame: u32,
    tick: u64,
    id: u64,
    cause: String,
) -> FrameAdvanceError {
    FrameAdvanceError::new(tick, binary_frame, id, cause)
}

impl Simulation {
    pub(crate) fn scatter_building_infantry(
        &mut self,
        building: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        let mut index = 0;
        let mut changed = false;

        while let Some(id) = self.substrate.entities.infantry_registry_at(index) {
            index += 1;
            let coord = foot_navigation_coordinate(
                &self.substrate.entities,
                self.resolved_terrain.as_ref(),
                id,
            )
            .map_err(|cause| {
                building_scatter_error(self.session.binary_frame(), self.session.tick(), id, cause)
            })?;
            let terrain = self.resolved_terrain.as_ref().ok_or_else(|| {
                building_scatter_error(
                    self.session.binary_frame(),
                    self.session.tick(),
                    id,
                    "Building coordinate requires live map cells".into(),
                )
            })?;

            let cell =
                terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16));
            let first_building = match cell {
                NativeCellIdentity::Real(_) => {
                    let xy = terrain.native_cell_coord(cell);
                    self.substrate.occupancy.first_building_on_layer(
                        xy.0 as u16,
                        xy.1 as u16,
                        MovementLayer::Ground,
                    )
                }
                NativeCellIdentity::Dummy => None,
            };
            let e = self
                .substrate
                .entities
                .get(id)
                .expect("query does not remove listener");
            if !e.lifecycle.object_alive() || first_building != Some(building) {
                continue;
            }
            if e.navigation
                .nav_com()
                .is_some_and(|target| target != NavTargetRef::object(building))
            {
                continue;
            }
            changed |= self
                .scatter(
                    id,
                    None,
                    ScatterFlags::new(true, true),
                    rules,
                    registry,
                    frame_effects,
                )
                .map_err(|cause| {
                    building_scatter_error(
                        self.session.binary_frame(),
                        self.session.tick(),
                        id,
                        cause,
                    )
                })?;
        }
        Ok(changed)
    }
}
