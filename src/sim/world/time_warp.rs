use super::{FrameEffects, Simulation, UninitContext};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeAllocatedCellCursor;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::movement::{ground_pose, locomotor::MovementLayer};
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::shroud_refresh::next_allocated_map_cell;
use crate::sim::world::shroud_refresh::reset_allocated_map_cell_cursor;

impl Simulation {

    pub(crate) fn trigger_clear_all_smudges(&mut self, rules: &RuleSet) -> bool {
        trigger_clear_all_smudges(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.resolved_terrain.as_ref(),
            &mut self.native_allocated_cell_cursor,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            rules,
        )
    }
}

pub(crate) fn trigger_clear_all_smudges(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
) -> bool {
    if resolved_terrain.is_none()
        || !reset_allocated_map_cell_cursor(
            playfield_bounds,
            playfield_size_height,
            native_allocated_cell_cursor_slot,
        )
    {
        return false;
    }
    let context = UninitContext::new(rules);
    while let Some(source) = next_allocated_map_cell(
        playfield_bounds,
        playfield_size_height,
        resolved_terrain,
        native_allocated_cell_cursor_slot,
        &context,
    ) {
        if let (Some(grid), Some(terrain)) = (smudge_grid_slot.as_mut(), resolved_terrain)
            && grid
                .clear_footprint_identity_at(
                    (source.0 as i16, source.1 as i16),
                    &rules.smudge_types,
                    terrain,
                    |identity, at, changed| {
                        if changed
                            && matches!(
                                identity,
                                crate::map::cell_index::NativeCellIdentity::Real(_)
                            )
                        {
                            dirty_cells.mark_cell((at.0 as u16, at.1 as u16));
                        }
                    },
                )
                .is_none()
        {
            log::debug!("Map588AC0 source has an unavailable SmudgeType");
            crate::sim::world::Simulation::flush_smudge_dirty(
                &mut *smudge_grid_slot,
                &mut *dirty_cells,
            );
            return false;
        }
    }
    crate::sim::world::Simulation::flush_smudge_dirty(&mut *smudge_grid_slot, &mut *dirty_cells);
    true
}

impl Simulation {

    pub(crate) fn retain_initial_house_technos(substrate: &ObjectSubstrate, houses: &mut Houses) {
        for house_index in (0..houses.order().len()).rev() {
            let owner = houses.order()[house_index];
            for index in (0..substrate.entities.techno_registry_len()).rev() {
                let Some(id) = substrate.entities.techno_registry_at(index) else {
                    continue;
                };
                let Some(entity) = substrate.entities.get(id) else {
                    continue;
                };
                if entity.owner() != owner {
                    continue;
                }

                let [x, y] = ground_pose::position_world_xy(&entity.position);
                let record = (
                    entity.type_ref(),
                    (
                        crate::util::lepton::lepton_to_cell_packed(x),
                        crate::util::lepton::lepton_to_cell_packed(y),
                    ),
                );
                if let Some(house) = houses.get_mut(&owner) {
                    house.retain_initial_techno(record.0, record.1);
                }
            }
        }
    }

    pub(crate) fn restore_initial_house_technos(
        &mut self,
        owner: InternedId,
        recreate_all: bool,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(house) = self.houses.get(&owner) else {
            return false;
        };
        let count = house.initial_techno_record_count();
        for index in (0..count).rev() {
            let Some((type_id, at)) = self
                .houses
                .get(&owner)
                .and_then(|house| house.initial_techno_record(index))
            else {
                continue;
            };
            let Some(object) = self.interner.object_type(type_id, rules) else {
                log::debug!("Initial-Techno record has an unavailable Type");
                return false;
            };

            let category = object.category;
            if !recreate_all && category != ObjectCategory::Building {
                continue;
            }
            let strength = object.strength;
            if !recreate_all {
                let Some(terrain) = self.resolved_terrain.as_ref() else {
                    return false;
                };
                let cell = NativeCellQuery::canonical(terrain).lookup(at);
                let resident = match cell {
                    NativeCellIdentity::Real(_) => {
                        let (x, y) = terrain.native_cell_coord(cell);
                        self.substrate.occupancy.first_building_on_layer(
                            x as u16,
                            y as u16,
                            MovementLayer::Ground,
                        )
                    }

                    NativeCellIdentity::Dummy => None,
                };
                if let Some(id) = resident.filter(|&id| {
                    self.substrate.entities.get(id).is_some_and(|entity| {
                        entity.type_ref() == type_id && entity.owner() == owner
                    })
                }) {
                    let Some(c4) = rules.warhead(&rules.bridge_warheads.c4_name) else {
                        return false;
                    };
                    let warhead_id = self.interner.intern(&c4.id);
                    self.commit_direct_damage_receiver(
                        rules,
                        overlay_registry,
                        EntityDamageEvent::direct_receiver(
                            id,
                            strength.wrapping_neg(),
                            0,
                            0,
                            None,
                            warhead_id,
                            ReceiverCallFlags {
                                ignore_defenses: false,
                                arg6: false,
                            },
                        ),
                        frame_effects,
                    );
                    continue;
                }
            }

            let Some(created) = self.construct_object_limbo_at_height(
                type_id,
                owner,
                0,
                0,
                0,
                0,
                rules,
                frame_effects,
            ) else {
                return false;
            };

            let coord = self.resolved_terrain.as_ref().and_then(|terrain| {
                let cells = NativeCellQuery::canonical(terrain);
                crate::sim::cell_kernel::native_cell_own_coords(cells.lookup(at), &cells).map(
                    |(x, y, z)| DriveCoord {
                        x: x as i32,
                        y: y as i32,
                        z: z as i32,
                    },
                )
            });
            let Some(coord) = coord else {
                self.uninit_with_context(
                    created,
                    UninitContext::new(rules).with_effects(frame_effects),
                );
                return false;
            };

            let placed = if category == ObjectCategory::Building {
                self.place_building_with_cleared_foundation(
                    created,
                    coord,
                    0,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
            } else {
                self.place_foot_with_cleared_cell(
                    created,
                    coord,
                    0,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
            };
            if placed.is_none() {
                self.uninit_with_context(
                    created,
                    UninitContext::new(rules).with_effects(frame_effects),
                );
            }
        }
        true
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::sim::snapshot::GameSnapshot;

    #[test]
    fn initial_records_keep_raw_cell_reverse_order_duplicates_and_saved_history() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=NANRCT\n[NANRCT]\nStrength=1000\nFoundation=4x4\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Confederation");
        let foreign = sim.interner.intern("British");
        for (id, name) in [(owner, "Confederation"), (foreign, "British")] {
            sim.houses
                .register(HouseState::new(id, 0, Some(id), false, 0, 0));
            assert_eq!(sim.interner.resolve(id), name);
        }
        for (cell, name) in [
            (10, "Confederation"),
            (11, "British"),
            (12, "Confederation"),
        ] {
            let id = sim
                .construct_object_limbo_at_height(
                    "NANRCT",
                    name,
                    0,
                    0,
                    0,
                    0,
                    &rules,
                    &mut FrameEffects::default(),
                )
                .unwrap();
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .position
                .put_location(DriveCoord {
                    x: cell * 256 + 128,
                    y: cell * 256 + 128,
                    z: 0,
                });
        }
        let type_id = sim.interner.get("NANRCT").unwrap();
        let rng = sim.scenario_rng.native_state_hex();
        Simulation::retain_initial_house_technos(&sim.substrate, &mut sim.houses);

        let expected = [(type_id, (12, 12)), (type_id, (10, 10))];
        let house = sim.houses.get(&owner).unwrap();
        assert_eq!(house.initial_techno_record_count(), expected.len());
        for (index, record) in expected.into_iter().enumerate() {
            assert_eq!(house.initial_techno_record(index), Some(record));
        }
        let before_append = sim.state_hash();
        Simulation::retain_initial_house_technos(&sim.substrate, &mut sim.houses);
        assert_ne!(sim.state_hash(), before_append);
        assert_eq!(sim.scenario_rng.native_state_hex(), rng);
        let bytes = GameSnapshot::save(&sim, 0, 0, "initial-Techno-history", 0);
        let restored = GameSnapshot::load(&bytes).unwrap().sim;
        let house = restored.houses.get(&owner).unwrap();
        assert_eq!(house.initial_techno_record_count(), 4);
        for index in 0..4 {
            assert_eq!(
                house.initial_techno_record(index),
                Some(expected[index % 2])
            );
        }
    }
}
