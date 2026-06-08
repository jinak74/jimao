use super::ground_pose;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::deploy::infantry_pending_deploy_stop_callback;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::movement::mech::mech_set_head;
use crate::sim::movement::track_host::leave_crate_pickup;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::path_grid_snapshot;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::trace_lifecycle_for_test;
use crate::sim::{
    components::DriveCoord,
    intern::InternedId,
    occupancy::{RawCellKey, RawCellOccupationGrid, infantry_raw_occupation_mask},
    pathfinding::PathGrid,
};
use crate::util::fixed_math::SimFixed;

pub(crate) fn selected_head(
    input: DriveCoord,
    slot: u8,
    input_ground_z: i32,
    bridge: bool,
) -> DriveCoord {
    head_at_surface(
        input,
        slot,
        ground_pose::z_at_height(input_ground_z, 0, bridge),
    )
}

fn head_at_surface(input: DriveCoord, slot: u8, z: i32) -> DriveCoord {
    let (x, y) = crate::util::lepton::subcell_offset(slot);
    DriveCoord {
        x: (input.x & !255).wrapping_add(x),
        y: (input.y & !255).wrapping_add(y),
        z,
    }
}

pub(crate) fn raw_at(
    raw: &mut RawCellOccupationGrid,
    owner: InternedId,
    coord: DriveCoord,
    put: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    fallback: Option<&PathGrid>,
) {
    let cell = ((coord.x / 256) as u16, (coord.y / 256) as u16);

    let identity = terrain.map(|t| t.native_cell_identity((cell.0 as i16, cell.1 as i16)));
    let key = terrain
        .zip(identity)
        .map_or(RawCellKey::Real(cell.0, cell.1), |(t, c)| {
            RawCellKey::from_native(t, c)
        });
    let deck_surface =
        ground_pose::ground_surface_z_at([coord.x, coord.y], true, terrain, fallback)
            .unwrap_or_else(|| ground_pose::z_at_height(coord.z, 0, true));
    let structural = terrain.zip(identity).map_or_else(
        || {
            fallback
                .and_then(|g| g.cell(cell.0, cell.1))
                .is_some_and(|c| c.bridge_deck_level_if_any().is_some())
        },
        |(t, c)| t.native_cell_flags(c) & 0x100 != 0,
    );
    let deck = coord.z >= deck_surface && (!put || structural);
    let mask = infantry_raw_occupation_mask(
        SimFixed::from_num(coord.x % 256),
        SimFixed::from_num(coord.y % 256),
    );
    let layer = if deck {
        super::locomotor::MovementLayer::Bridge
    } else {
        super::locomotor::MovementLayer::Ground
    };
    raw.write_occupant(key, layer, mask, Some(owner), put);
}

pub(super) fn finish_fresh_head(
    entity: &mut crate::sim::game_entity::GameEntity,
    native_frame: u32,
) -> bool {
    let Some(loco) = entity.locomotor.as_mut() else {
        return false;
    };
    let mech = loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech;
    if !mech && loco.active_kind() != crate::rules::locomotor_type::LocomotorKind::Walk {
        return false;
    }
    let Some(head) = loco.step_head() else {
        return false;
    };
    loco.begin_walk_motion();
    if entity.lifecycle.object_alive() {
        let current = super::ground_pose::position_world_coord(&entity.position);
        let facing = crate::util::direction_tables::facing16_from_delta(
            head.x.wrapping_sub(current.x),
            head.y.wrapping_sub(current.y),
        );
        if mech {

            super::drive_do_turn(entity, facing, native_frame);
            if entity.body_facing.is_rotating(native_frame) {
                return true;
            }
        } else {
            super::locomotor_turn::walk_do_turn(entity, facing, native_frame);
        }
        entity
            .foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ONE);

        entity.navigation.path_runtime_mut().clear_scold_latch();
    }
    true
}

pub(crate) fn release_walk_occupation_before_foot_limbo(
    raw_occupation: &mut crate::sim::occupancy::RawCellOccupationGrid,
    entities: &crate::sim::entity_store::EntityStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let Some((owner, coord)) = entities.get(id).and_then(|e| {
        if e.lifecycle.in_limbo() {
            return None;
        }
        let loco = e.locomotor.as_ref()?;
        if loco.active_kind() != crate::rules::locomotor_type::LocomotorKind::Walk {
            return None;
        }
        Some((
            e.owner(),
            loco.step_head()
                .unwrap_or_else(|| super::ground_pose::position_world_coord(&e.position)),
        ))
    }) else {
        return;
    };
    raw_at(
        &mut *raw_occupation,
        owner,
        coord,
        false,
        terrain,
        path_grid,
    );
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        crate::sim::world::LifecycleTestEvent::RawOccupationCleared,
    );
}

pub(crate) fn walk_find_sub_cell_dest(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    request: Option<DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Result<bool, String> {
    if substrate
        .entities
        .get(id)
        .and_then(|a| a.locomotor.as_ref())
        .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech)
    {
        return mech_set_head(
            playfield_bounds,
            playfield_size_height,
            substrate,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            id,
            request,
            rules,
            registry,
        );
    }
    let grid = path_grid_snapshot(path_grid_slot);
    let selection = select_step_head_at(
        &mut substrate.entities,
        id,
        &substrate.occupancy,
        &mut substrate.raw_cell_occupation,
        resolved_terrain.as_ref(),
        grid.as_deref(),
        rules,
        interner,
        &mut *rng,
        request,
    );
    if let StepHead::Done(answer) = selection {
        return Ok(answer);
    }
    let head = substrate
        .entities
        .get(id)
        .and_then(|actor| actor.locomotor.as_ref())
        .and_then(|loco| loco.step_head())
        .ok_or("Walk head vanished before its crate question")?;

    leave_crate_pickup(
        playfield_bounds,
        playfield_size_height,
        &mut substrate.call_follow_ups,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        overlays,
        id,
        super::foot_path::coord_cell(head),
        registry,
    );
    Ok(commit_walk_head(
        &substrate.entities,
        id,
        &mut substrate.raw_cell_occupation,
        resolved_terrain.as_ref(),
        grid.as_deref(),
    ))
}

pub(crate) fn foot_force_immediate_destination(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    coord: Option<DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Result<(), String> {
    if let Some(loco) = substrate
        .entities
        .get_mut_if(id, |actor| {
            actor.locomotor.as_ref().is_some_and(|loco| {
                loco.active_kind() == crate::rules::locomotor_type::LocomotorKind::Mech
            })
        })
        .and_then(|actor| actor.locomotor.as_mut())
    {
        loco.set_step_head(coord.filter(|c| *c != super::foot_coordinate::NULL_COORD));
        return Ok(());
    }
    let Some(was_moving) = substrate
        .entities
        .get(id)
        .and_then(|actor| actor.locomotor.as_ref())
        .and_then(|loco| loco.walk_is_moving())
    else {
        return Ok(());
    };
    walk_find_sub_cell_dest(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        &*interner,
        &mut *rng,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        id,
        coord,
        rules,
        registry,
    )?;
    let Some(loco) = substrate
        .entities
        .get_mut(id)
        .and_then(|actor| actor.locomotor.as_mut())
    else {
        return Ok(());
    };
    if loco.step_head().is_none() && loco.walk_destination().is_none() {

        loco.set_walk_destination(None);
        if was_moving {
            infantry_pending_deploy_stop_callback(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                &mut *interner,
                terrain_objects,
                session,
                debug_tools,
                &mut *rng,
                fog,
                alliances,
                &mut *lifecycle_test_events,
                &mut *sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                triggers,
                id,
                rules,
            )?;
        }
    }
    Ok(())
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn slave_priority_reserves_head_through_live_master_occupation_without_rng() {
        use super::super::locomotor::{LocomotorState, MovementLayer};
        use crate::map::entities::EntityCategory;
        use crate::rules::{ini_parser::IniFile, locomotor_type::LocomotorKind, ruleset::RuleSet};
        use crate::sim::{
            entity_store::EntityStore,
            game_entity::GameEntity,
            intern::StringInterner,
            occupancy::{CellListInsertion, OccupancyGrid},
            slave_manager::SlaveManager,
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=MASTER\n[MASTER]\nFoundation=1x1\n[InfantryTypes]\n0=SLAV\n",
        ))
        .unwrap();
        let mut interner = StringInterner::new();
        let owner = interner.intern("Owner");
        let mut entities = EntityStore::new();
        let mut master = GameEntity::test_default_of_category(
            1,
            "MASTER",
            "Owner",
            4,
            4,
            EntityCategory::Structure,
        );
        master.set_owner_for_test(owner);
        master.set_type_ref_for_test(interner.intern("MASTER"));
        let slav = interner.intern("SLAV");

        master.install_slave_manager(Box::new(SlaveManager::new(slav, [None; 0], 0, 0, 0)));
        entities.insert(master);
        let mut slave = GameEntity::test_default(2, "SLAV", "Owner", 3, 4);
        slave.set_owner_for_test(owner);
        slave.set_type_ref_for_test(interner.intern("SLAV"));
        slave.set_category_for_test(EntityCategory::Infantry);
        slave.position.set_sub_x_for_test(SimFixed::from_num(192));
        slave.position.set_sub_y_for_test(SimFixed::from_num(64));
        slave.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        slave
            .navigation
            .set_path_replay_for_test(crate::sim::components::FootPathQueue::for_test(
                vec![2],
                0,
                Some((3, 4)),
            ));
        *slave.seldom.slave = crate::sim::slave_manager::SlaveLink::for_test(Some(1), Vec::new());
        let current = super::super::ground_pose::position_world_coord(&slave.position);
        entities.insert(slave);
        let terrain = ResolvedTerrainGrid::from_cells(
            8,
            8,
            (0..8)
                .flat_map(|y| {
                    (0..8).map(move |x| {
                        crate::sim::world::common_raw_test_terrain_cell(x, y, 0, false)
                    })
                })
                .collect(),
        );
        let mut occupancy = OccupancyGrid::default();
        occupancy.add(
            4,
            4,
            1,
            MovementLayer::Ground,
            None,
            CellListInsertion::AppendBuilding,
        );
        let mut raw = RawCellOccupationGrid::default();
        raw.mark_ground(4, 4, 0x40);
        raw_at(&mut raw, owner, current, true, Some(&terrain), None);
        let mut rng = crate::sim::rng::SimRng::new(31);
        let rng_before = rng.logical_state();
        assert!(!prepare_step_head(
            &mut entities,
            2,
            &occupancy,
            &mut raw,
            Some(&terrain),
            None,
            Some(&rules),
            &interner,
            &mut rng
        ));
        assert_eq!(
            raw.ground_bits(3, 4) & 0x1c,
            4,
            "failed selection restores the cleared current slot"
        );
        entities
            .get_mut(1)
            .unwrap()
            .install_slave_manager(Box::new(SlaveManager::new(slav, [Some(2)], 0, 0, 0)));
        assert!(prepare_step_head(
            &mut entities,
            2,
            &occupancy,
            &mut raw,
            Some(&terrain),
            None,
            Some(&rules),
            &interner,
            &mut rng
        ));
        assert_eq!(
            entities
                .get(2)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .step_head(),
            Some(DriveCoord {
                x: 4 * 256 + 192,
                y: 4 * 256 + 64,
                z: 0
            })
        );
        assert_eq!(raw.ground_bits(3, 4) & 0x1c, 0);
        assert_eq!(raw.ground_infantry_owner(3, 4), None);
        assert_eq!(raw.ground_bits(4, 4), 0x44);
        assert_eq!(raw.ground_infantry_owner(4, 4), Some(owner));
        assert_eq!(
            rng.logical_state(),
            rng_before,
            "priority skips placement RNG"
        );
    }

    fn coord(v: &serde_json::Value) -> DriveCoord {
        DriveCoord {
            x: v[0].as_i64().unwrap() as i32,
            y: v[1].as_i64().unwrap() as i32,
            z: v[2].as_i64().unwrap() as i32,
        }
    }

    fn assert_native_rng(rng: &crate::sim::rng::SimRng, hex: &str) {
        let bytes: Vec<u8> = hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        let word = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        let view = rng.logical_view();
        assert_eq!(view.disabled, bytes[0]);

        assert_eq!(view.index_a, word(4) as i32);
        assert_eq!(view.index_b, word(8) as i32);
        let expected: Vec<u32> = (0..250).map(|i| word(12 + i * 4)).collect();
        assert_eq!(view.words, expected.as_slice());
    }

    #[test]
    fn releasing_last_walk_slot_clears_only_its_plane_owner() {
        let mut raw = RawCellOccupationGrid::default();
        let owner = InternedId::from_index(1);
        let other = InternedId::from_index(2);
        let coord = DriveCoord {
            x: 3 * 256 + 192,
            y: 4 * 256 + 64,
            z: 0,
        };
        raw_at(&mut raw, owner, coord, true, None, None);
        raw.mark_ground_infantry(3, 4, 8, other);
        raw.mark_deck_infantry(3, 4, 4, owner);
        raw_at(&mut raw, owner, coord, false, None, None);
        assert_eq!(raw.ground_bits(3, 4), 8);
        assert_eq!(raw.ground_infantry_owner(3, 4), Some(other));
        raw_at(
            &mut raw,
            other,
            DriveCoord {
                x: 3 * 256 + 64,
                y: 4 * 256 + 192,
                z: 0,
            },
            false,
            None,
            None,
        );
        assert_eq!(raw.ground_infantry_owner(3, 4), None);
        assert_eq!(raw.deck_bits(3, 4), 4);
    }

    #[test]
    fn a_force_refused_its_spot_drops_the_held_head() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSpeed=4\n\
                 Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_flat_ground_grid(16),
        );
        let id = sim
            .spawn_object("E1", "Americans", 6, 5, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .set_step_head(Some(DriveCoord {
                x: 7 * 256 + 64,
                y: 5 * 256 + 64,
                z: 0,
            }));
        sim.substrate.raw_cell_occupation.mark_ground(7, 5, 0x20);
        foot_force_immediate_destination(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &sim.team_script_vm,
            &sim.houses,
            sim.zone_grid.as_ref(),
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            &sim.trigger_runtime,
            id,
            Some(DriveCoord::cell(7, 5, 0)),
            &rules,
            None,
        )
        .unwrap();
        let actor = sim.substrate.entities.get(id).unwrap();
        assert_eq!(actor.locomotor.as_ref().unwrap().step_head(), None);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn prepare_step_head(
    entities: &mut crate::sim::entity_store::EntityStore,
    id: u64,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    raw: &mut RawCellOccupationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
) -> bool {
    use crate::rules::locomotor_type::LocomotorKind;
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(loco) = entity.locomotor.as_ref() else {
        return true;
    };
    if loco.active_kind() != LocomotorKind::Walk || loco.step_head().is_some() {
        return true;
    }
    let Some(&direction) = entity
        .navigation
        .path_replay()
        .remaining_directions()
        .first()
    else {
        return true;
    };
    let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[usize::from(direction & 7)];
    let current = super::ground_pose::position_world_coord(&entity.position);
    let input = DriveCoord {
        x: current.x.wrapping_add(dx * 256),
        y: current.y.wrapping_add(dy * 256),
        z: current.z,
    };
    prepare_step_head_at(
        entities, id, occupancy, raw, terrain, grid, rules, interner, rng, input,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepHead {

    Pending,

    Done(bool),
}

pub(super) fn select_step_head_at(
    entities: &mut crate::sim::entity_store::EntityStore,
    id: u64,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    raw: &mut RawCellOccupationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    input: Option<DriveCoord>,
) -> StepHead {
    use super::locomotor::MovementLayer;
    use crate::map::entities::EntityCategory;
    use crate::rules::locomotor_type::LocomotorKind;
    let Some(entity) = entities.get(id) else {
        return StepHead::Done(false);
    };
    let Some(loco) = entity.locomotor.as_ref() else {
        return StepHead::Done(true);
    };
    if loco.active_kind() != LocomotorKind::Walk {
        return StepHead::Done(true);
    }
    let owner = entity.owner();
    let current = super::ground_pose::position_world_coord(&entity.position);

    raw_at(
        raw,
        owner,
        loco.step_head().unwrap_or(current),
        false,
        terrain,
        grid,
    );
    let Some(input) = input else {
        if let Some(loco) = entities.get_mut(id).and_then(|e| e.locomotor.as_mut()) {
            loco.set_step_head(None);
        }
        return StepHead::Done(commit_walk_head(entities, id, raw, terrain, grid));
    };
    let next = ((input.x / 256) as u16, (input.y / 256) as u16);
    let mut priority = false;

    if [7, 8, 9, 11, 25].contains(&entity.mission.current().raw()) {
        let target = match entity.navigation.nav_com() {
            Some(crate::sim::components::NavTargetRef::Object { id }) => entities.get(id),
            _ => None,
        };
        if let Some(target) = target {
            priority = match target.category() {
                EntityCategory::Unit | EntityCategory::Aircraft => {
                    let c = super::ground_pose::position_world_coord(&target.position);
                    ((c.x / 256) as i16, (c.y / 256) as i16)
                        == ((input.x / 256) as i16, (input.y / 256) as i16)
                }
                EntityCategory::Structure => {
                    let cell = terrain.map_or(next, |t| {
                        let cell = t
                            .native_cell_identity(((input.x / 256) as i16, (input.y / 256) as i16));
                        let c = t.native_cell_coord(cell);
                        (c.0 as u16, c.1 as u16)
                    });
                    occupancy.first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
                        == Some(target.stable_id())
                }
                EntityCategory::Infantry => false,
            };
        }
    }

    if let Some(terrain) = terrain {
        let query = crate::sim::slave_deposit::SlaveDepositQuery {
            entities,
            occupancy,
            terrain,
            rules,
            interner,
        };
        let slave_priority = query.walk_priority(id, input);
        priority |= slave_priority;
    }

    let (structural, raw_key, corrected_deck) = terrain.map_or_else(
        || {
            (
                grid.and_then(|g| g.cell(next.0, next.1))
                    .is_some_and(|c| c.bridge_structural),
                RawCellKey::Real(next.0, next.1),
                None,
            )
        },
        |t| {
            let selected = t.native_cell_identity(((input.x / 256) as i16, (input.y / 256) as i16));
            (
                t.native_cell_flags(selected) & 0x100 != 0,
                RawCellKey::from_native(t, selected),
                ground_pose::corrected_deck_z(t, selected),
            )
        },
    );
    let sample_ground = || {
        ground_pose::ground_surface_z_at([input.x, input.y], false, terrain, grid)
            .unwrap_or(current.z)
    };
    let bridge = structural && {
        let ground = sample_ground();
        if let Some(deck) = corrected_deck {

            match current.z.abs_diff(deck).cmp(&current.z.abs_diff(ground)) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Equal => entity.on_bridge(),
                std::cmp::Ordering::Greater => false,
            }
        } else {
            current.z > ground.wrapping_add(312)
        }
    };
    let layer = if bridge {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let gate = super::bump_crush::GroundGate::Live {
        occupancy,
        entities,
        rules,
        interner,
    };

    let Some(slot) = super::bump_crush::place_infantry_in_native_cell(
        raw, raw_key, layer, input, priority, gate, rng,
    ) else {
        if let Some(loco) = entities.get_mut(id).and_then(|e| e.locomotor.as_mut()) {
            loco.set_step_head(None);
        }
        raw_at(raw, owner, current, true, terrain, grid);
        return StepHead::Done(false);
    };
    let head = if let Some(deck) = corrected_deck.filter(|_| bridge) {
        head_at_surface(input, slot, deck)
    } else {
        selected_head(input, slot, sample_ground(), bridge)
    };
    let Some(loco) = entities.get_mut(id).and_then(|e| e.locomotor.as_mut()) else {
        return StepHead::Done(false);
    };
    loco.set_step_head(Some(head));
    StepHead::Pending
}

pub(super) fn commit_walk_head(
    entities: &crate::sim::entity_store::EntityStore,
    id: u64,
    raw: &mut RawCellOccupationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let owner = entity.owner();
    match entity.locomotor.as_ref().and_then(|loco| loco.step_head()) {
        Some(head) => {
            raw_at(raw, owner, head, true, terrain, grid);
            true
        }
        None => {
            let current = super::ground_pose::position_world_coord(&entity.position);
            raw_at(raw, owner, current, true, terrain, grid);
            false
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn prepare_step_head_at(
    entities: &mut crate::sim::entity_store::EntityStore,
    id: u64,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    raw: &mut RawCellOccupationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    grid: Option<&PathGrid>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    input: DriveCoord,
) -> bool {
    match select_step_head_at(
        entities,
        id,
        occupancy,
        raw,
        terrain,
        grid,
        rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
        interner,
        rng,
        Some(input),
    ) {
        StepHead::Pending => commit_walk_head(entities, id, raw, terrain, grid),
        StepHead::Done(answer) => answer,
    }
}
