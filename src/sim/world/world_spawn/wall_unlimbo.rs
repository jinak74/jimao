use super::{RevealOutcome, RevealPosition, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::overlay_mark::{
    MarkCrateImages, OverlayMarkOutcome, OverlayMarkRequest, mark_overlay,
};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::{overlay_types::OverlayTypeRegistry, ruleset::RuleSet};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::{ground_pose, infantry_entry::InfantryEntryArgs};
use crate::sim::occupancy::CellObjectMember;
use crate::sim::overlay_mark_host::SimulationMarkHost;
use crate::sim::world::lifecycle::RevealFailure;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::shroud_refresh::fog_viewers;
use crate::sim::world::shroud_refresh::sight_height_grid;
use crate::sim::world::shroud_refresh::sight_reveal_config;
use crate::sim::world::{FrameEffects, UninitContext};

impl Simulation {

    pub(super) fn unlimbo_constructed_wall(
        &mut self,
        id: u64,
        requested: RevealPosition,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        game_active: bool,
    ) -> Option<RevealOutcome> {
        let entity = self.substrate.entities.get(id)?;
        if entity.category() != EntityCategory::Structure {
            return None;
        }
        if !self.object_type(entity.type_ref(), rules)?.wall {
            self.clear_site_before_building_unlimbo(
                id,
                requested,
                rules,
                registry,
                effects,
                game_active,
            );
            return None;
        }
        let rejected = Some(RevealOutcome::Failed(RevealFailure::RejectedEarly));
        let Some(registry) = registry else {
            return rejected;
        };
        let coord = ground_pose::position_world_coord(&requested);
        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return rejected;
        };
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup_world(coord.x, coord.y);

        if !matches!(
            super::super::object_entry::classify_object(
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
                rules,
                CellObjectMember::Entity(id),
                cell,
                InfantryEntryArgs::REPAIR,
            ),
            Ok(0)
        ) {
            return rejected;
        }
        let (rx, ry) = cells.coord(cell);
        let (Ok(rx), Ok(ry)) = (u16::try_from(rx), u16::try_from(ry)) else {
            return rejected;
        };
        if self.substrate.entities.get(id).is_none_or(|entity| {
            self.object_type(entity.type_ref(), rules)
                .and_then(|ty| crate::sim::production::linked_wall_overlay_id(ty, registry))
                .is_none()
        }) {
            return rejected;
        }
        self.sell_owned_walls_before_building_unlimbo(id, (rx, ry), rules, registry, effects);
        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return rejected;
        };
        let cells = NativeCellQuery::canonical(terrain);

        if !matches!(
            super::super::object_entry::classify_object(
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
                rules,
                CellObjectMember::Entity(id),
                cells.lookup_world(coord.x, coord.y),
                InfantryEntryArgs::REPAIR,
            ),
            Ok(0)
        ) {
            return rejected;
        }
        let Some(overlay_id) = self.substrate.entities.get(id).and_then(|entity| {
            crate::sim::production::linked_wall_overlay_id(
                self.object_type(entity.type_ref(), rules)?,
                registry,
            )
        }) else {
            return rejected;
        };
        if !self
            .overlay_grid
            .as_ref()
            .is_some_and(|grid| rx < grid.width() && ry < grid.height())
        {
            return rejected;
        }

        let stable_id = self.substrate.allocate_stable_id();
        let handle = self
            .load_objects
            .construct_overlay(stable_id, (rx, ry), || {
                crate::sim::native_identity::NativeUniqueIdCursor::assign_runtime(
                    &mut self.native_unique_ids,
                )
            })
            .expect("wall Overlay constructor joins its existing registries");
        if self.terrain_objects.cell_index().contains_key(&(rx, ry))
            || (!object_placement_scope_active(*self.object_placement_scope_depth)
                && !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(rx), i32::from(ry)),
                    *self.playfield_bounds,
                    self.resolved_terrain.as_ref(),
                ))
        {
            self.load_objects
                .finish_unrevealed_survivor(handle)
                .expect("early Overlay refusal retains its constructor");
            return rejected;
        }
        let dirty = self
            .load_objects
            .begin_mark(handle, Some([coord.x, coord.y, coord.z]))
            .expect("wall Overlay enters Mark once");
        self.dirty_cells.mark_tactical(dirty);

        let flags = registry
            .flags(overlay_id)
            .expect("linked wall Overlay has a registered type");
        let request = OverlayMarkRequest {
            overlay_id,
            flags,
            cell: (rx as i16, ry as i16),
            location: [coord.x, coord.y, coord.z],
            registry,
            tiberium_types: Some(&rules.tiberium_types),
            crate_images: MarkCrateImages::resolve(&rules.crate_rules, registry),
        };
        let outcome = match mark_overlay(
            &mut SimulationMarkHost::new(
                self,
                rules,
                registry,
                crate::sim::overlay_mark_host::OverlayRecalc::Immediate,
            ),
            &request,
        ) {
            Ok(outcome) => outcome,
            Err(error) => {

                log::error!("Overlay reveal failed: {error}");
                self.load_objects
                    .finish_common(handle, &mut self.substrate.pending_delete)
                    .expect("failed Mark retires its transient Overlay");
                return Some(RevealOutcome::Failed(RevealFailure::MarkFailed));
            }
        };
        match outcome {
            OverlayMarkOutcome::SlopeRefused => {
                self.load_objects
                    .finish_slope_survivor(handle)
                    .expect("slope refusal retains the live Overlay");
                return Some(RevealOutcome::Failed(RevealFailure::MarkFailed));
            }
            OverlayMarkOutcome::WallRefused => {
                self.load_objects
                    .finish_wall_reject(handle, &mut self.substrate.pending_delete)
                    .expect("Track-refused Overlay joins the shared deferred queue");
                return Some(RevealOutcome::Failed(RevealFailure::MarkFailed));
            }
            OverlayMarkOutcome::Marked => self
                .load_objects
                .finish_common(handle, &mut self.substrate.pending_delete)
                .expect("successful wall Overlay queues before its Building"),
        }

        let owner = self
            .substrate
            .entities
            .get(id)
            .expect("pending wall constructor retained")
            .owner();
        self.overlay_grid
            .as_mut()
            .unwrap()
            .set_wall_owner(rx, ry, owner);
        crate::sim::radio::transmit_object_message_to_contact(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        let mut context = UninitContext::new(rules).with_effects(effects);

        for final_pass in [false, true] {
            let entity = self
                .substrate
                .entities
                .get(id)
                .expect("wall retained through sight");
            let owner = entity.owner();
            let radius = self
                .object_type(entity.type_ref(), rules)
                .unwrap()
                .sight
                .clamp(0, i32::from(u16::MAX)) as u16;
            let config = sight_reveal_config(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.houses,
                rules,
            );
            let heights = sight_height_grid(
                &self.fog,
                &self.path_grid,
                self.resolved_terrain.as_ref(),
                &config,
            );
            let clients = fog_viewers(&self.session, &self.houses, &self.reveal_viewers);
            let viewers = self.reveal_viewers.direct(
                self.house_alliances.as_map(),
                owner,
                &config,
                &self.interner,
                &clients,
            );
            let _ = self.reveal_area(
                &viewers,
                (rx, ry),
                coord.z,
                radius,
                Some(&heights),
                final_pass,
                &config,
                context.reborrow(),
                crate::sim::vision::MapRevealProjection::Transient,
                self.session.current_house(),
            );
        }
        self.uninit_with_context(id, context);
        Some(RevealOutcome::Consumed)
    }

    fn clear_site_before_building_unlimbo(
        &mut self,
        id: u64,
        requested: RevealPosition,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        game_active: bool,
    ) {
        let Some((owner, ty)) =
            self.substrate.entities.get(id).and_then(|entity| {
                Some((entity.owner(), self.object_type(entity.type_ref(), rules)?))
            })
        else {
            return;
        };
        let gates = &rules.general.building_types;
        let wall_tower = gates
            .wall_tower
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id));
        if !(wall_tower || ty.to_overlay.is_some() || ty.gate || ty.laser_fence_post) {
            return;
        }
        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return;
        };
        let cells = NativeCellQuery::canonical(terrain);
        let coord = ground_pose::position_world_coord(&requested);
        let cell = cells.lookup_world(coord.x, coord.y);
        if !matches!(
            super::super::object_entry::classify_object(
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
                rules,
                CellObjectMember::Entity(id),
                cell,
                InfantryEntryArgs::REPAIR,
            ),
            Ok(0)
        ) {
            return;
        }
        let (rx, ry) = cells.coord(cell);
        let (Ok(rx), Ok(ry)) = (u16::try_from(rx), u16::try_from(ry)) else {
            return;
        };
        if let Some(registry) = registry {
            self.sell_owned_walls_before_building_unlimbo(id, (rx, ry), rules, registry, effects);
        }
        if !(ty.laser_fence_post && game_active) {
            return;
        }
        let own_fence = self
            .substrate
            .occupancy
            .first_building_on_layer(rx, ry, MovementLayer::Ground)
            .filter(|&other| {
                self.substrate.entities.get(other).is_some_and(|other| {
                    other.owner() == owner
                        && self
                            .object_type(other.type_ref(), rules)
                            .is_some_and(|other| other.laser_fence)
                })
            });
        if let Some(fence) = own_fence {
            self.uninit_with_context(fence, UninitContext::new(rules).with_effects(effects));
        }
    }

    fn sell_owned_walls_before_building_unlimbo(
        &mut self,
        id: u64,
        (rx, ry): (u16, u16),
        rules: &RuleSet,
        registry: &OverlayTypeRegistry,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::build_site::{OVERLAY_GASAND, OVERLAY_GAWALL, OVERLAY_NAWALL};
        const TOWER_WALLS: &[Option<u8>] = &[Some(OVERLAY_GASAND), Some(OVERLAY_GAWALL)];
        const GATE_WALLS: &[Option<u8>] = &[
            Some(OVERLAY_GASAND),
            Some(OVERLAY_GAWALL),
            Some(OVERLAY_NAWALL),
        ];
        let Some((owner, ty)) =
            self.substrate.entities.get(id).and_then(|entity| {
                Some((entity.owner(), self.object_type(entity.type_ref(), rules)?))
            })
        else {
            return;
        };
        let wall_tower = rules
            .general
            .building_types
            .wall_tower
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id));
        let to_overlay = [ty
            .to_overlay
            .as_deref()
            .and_then(|name| registry.id_for_name(name))];
        let (offsets, sold, any_wall) = if wall_tower {
            (vec![(0, 0)], TOWER_WALLS, false)
        } else if to_overlay[0].is_some() {
            (vec![(0, 0)], to_overlay.as_slice(), false)
        } else if ty.gate {
            (
                ty.foundation.cell_offsets().collect(),
                GATE_WALLS,
                rules.ares_form(),
            )
        } else {
            return;
        };
        for (dx, dy) in offsets {
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(rx) + i32::from(dx)),
                u16::try_from(i32::from(ry) + i32::from(dy)),
            ) else {
                continue;
            };

            let owned = self.overlay_grid.as_ref().is_some_and(|grid| {
                let cell = grid.cell(x, y);
                cell.wall_owner == Some(owner)
                    && if any_wall {
                        cell.overlay_id
                            .and_then(|id| registry.flags(id))
                            .is_some_and(|flags| flags.wall)
                    } else {
                        sold.contains(&cell.overlay_id)
                    }
            });
            if owned {

                self.sell_wall_at_cell(
                    owner.into(),
                    None,
                    x as i16,
                    y as i16,
                    true,
                    rules,
                    registry,
                    effects,
                );
            }
        }
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "wall_unlimbo_tests.rs"]
mod tests;
