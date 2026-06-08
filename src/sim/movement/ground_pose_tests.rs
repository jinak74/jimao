use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::world::Simulation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::next_cell_object;
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO, SimFixed};

#[test]
fn retained_cell_virtuals_read_dummy_without_relooking_up_its_live_coordinate() {
    let mut sim = Simulation::new();
    let mut terrain = terrain();
    let allocated: Vec<_> = (0..8)
        .flat_map(|y| (0..8).map(move |x| (x, y)))
        .filter(|&cell| cell != (0, 0))
        .collect();
    terrain.test_set_native_allocated_cells(&allocated);
    terrain.cell_mut_for_test(3, 3).unwrap().level = 5;
    terrain.test_set_dummy_cell_level_slope(2, 0);

    terrain.shared_cell_dummy().stamp_coord(3, 3);
    sim.install_resolved_terrain_for_new_map(terrain);
    let terrain = sim.resolved_terrain.as_ref().unwrap();
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let expected = DriveCoord {
        x: 896,
        y: 896,
        z: 208,
    };
    assert_eq!(
        super::navcom::nav_target_coordinate(
            crate::sim::components::NavTargetRef::cell(0, 0),
            None,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            Some(terrain),
            None,
        )
        .unwrap(),
        expected,
    );
    assert_eq!(
        super::ground_pose::target_get_coords(
            crate::sim::combat::TargetKind::Cell(0, 0),
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            Some(&cells)
        ),
        Some(expected),
    );
    assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (3, 3));

    assert_eq!(super::navcom::target_cell_coord(0, 0, Some(&cells)).x, 128);
    assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (0, 0));
}

fn terrain() -> ResolvedTerrainGrid {
    ResolvedTerrainGrid::from_cells(
        8,
        8,
        (0..8)
            .flat_map(|y| (0..8).map(move |x| cell(x, y)))
            .collect(),
    )
}

fn mover(sim: &mut Simulation, kind: LocomotorKind) -> GameEntity {
    let mut entity = GameEntity::test_default(1, "MOVER", "Americans", 3, 3);
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_type_ref_for_test(sim.intern("MOVER"));
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    entity.body_facing.snap(0x0000, 0);
    entity.position.set_exact_z_leptons_for_test(Some(731));
    match kind {
        LocomotorKind::Drive => {
            entity.foot_speed.set_speed_fraction(SIM_ONE);
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_drive_state_for_test(Some(
                        DriveLocomotionRuntime::default()
                            .with_target_speed_fraction_for_test(SIM_ONE)
                    ))
            )
        }
        LocomotorKind::Ship => {
            entity.foot_speed.set_speed_fraction(SIM_ONE);
            assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_ship_state_for_test(Some(
                        ShipLocomotionRuntime::default()
                            .with_target_speed_fraction_for_test(SIM_ONE)
                    ))
            )
        }
        LocomotorKind::Walk => {
            entity.set_category_for_test(EntityCategory::Infantry);
            entity.set_is_voxel_for_test(false);
            entity.set_sub_cell(Some(0));

            entity
                .locomotor
                .as_mut()
                .unwrap()
                .set_walk_destination(Some(DriveCoord::cell(3, 1, 0)));
            entity.navigation.set_path_replay_for_test(
                crate::sim::components::FootPathQueue::for_test(vec![0, 0], 0, Some((3, 3))),
            );
        }
        _ => unreachable!(),
    }
    entity
}

fn set_track_budget(entity: &mut GameEntity, budget: i32) {
    let fraction = (SimFixed::from_num(budget) + SimFixed::lit("0.5")) / SimFixed::from_num(10);
    entity.foot_speed.set_speed_fraction(fraction);
    assert_eq!(
        crate::sim::movement::owner_current_speed(entity, None, 1.0, &Default::default()),
        budget
    );
    let loco = entity.locomotor.as_mut().unwrap();
    let family =
        crate::sim::movement::track_process::TrackFamily::from_kind(loco.active_kind()).unwrap();
    assert!(loco.ensure_installed_track_state());
    assert!(loco.store_track_target_fraction(family, fraction));
}

fn seed_track(entity: &mut GameEntity, kind: LocomotorKind, cursor: i32, head: DriveCoord) {
    let track = crate::sim::components::TrackProgress::for_test(0, cursor, false, 0);
    match kind {
        LocomotorKind::Drive => {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.ensure_installed_track_state());
            assert!(state.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Drive,
                Some(head)
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Drive,
                track
            ));
            assert!(state.store_track_valid(
                crate::sim::movement::track_process::TrackFamily::Drive,
                true
            ));
        }
        LocomotorKind::Ship => {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.ensure_installed_track_state());
            assert!(state.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Ship,
                Some(head)
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Ship,
                track
            ));
            assert!(
                state.store_track_valid(
                    crate::sim::movement::track_process::TrackFamily::Ship,
                    true
                )
            );
        }
        _ => unreachable!(),
    }
}

fn track(entity: &GameEntity) -> crate::sim::components::TrackProgress {
    match entity.locomotor.as_ref().unwrap().active_kind() {
        LocomotorKind::Drive => entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track(),
        LocomotorKind::Ship => entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .track(),
        _ => unreachable!(),
    }
}

fn insert(sim: &mut Simulation, mut entity: GameEntity) {

    entity.lifecycle.set_object_alive_for_test(true);
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(true);
    sim.substrate.occupancy.add(
        entity.position.rx(),
        entity.position.ry(),
        1,
        if entity.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
        entity.sub_cell(),
        crate::sim::occupancy::CellListInsertion::from_category(entity.category()),
    );
    sim.substrate.entities.insert(entity);
}

fn mover_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MOVER\n[MOVER]\nSpeed=4\nPassive=yes\n",
    ))
    .unwrap()
}

fn walk_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=MOVER\n[MOVER]\nSpeed=4\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap()
}

fn walk_tick(sim: &mut Simulation, terrain: &ResolvedTerrainGrid, grid: &PathGrid, frame: u32) {
    let rules = walk_rules();
    let (width, height) = (terrain.width(), terrain.height());
    *sim.resolved_terrain = Some(terrain.clone());
    *sim.zone_grid = Some(
        crate::sim::pathfinding::zone_map::ZoneGrid::build_with_native_bridge_geometry(
            grid,
            terrain,
            &[],
            width,
            height,
            Some((i32::from(width), i32::from(height))),
        )
        .into(),
    );
    crate::sim::arena_fixture::supply_native_map(sim);
    install_fixture_path_grid(&mut sim.path_grid, Some(grid));
    sim.session.set_tick_for_test(u64::from(frame));
    sim.session.set_binary_frame_for_test(frame);
    sim.process_ground_locomotor_stats_for_test(1, Some(&rules), None)
        .expect("Walk fixture reaches the production object turn");
}

fn tick(sim: &mut Simulation, terrain: &ResolvedTerrainGrid, grid: &PathGrid, frame: u32) {
    tick_with_rules(sim, terrain, grid, frame, None);
}

fn tick_with_rules(
    sim: &mut Simulation,
    terrain: &ResolvedTerrainGrid,
    grid: &PathGrid,
    frame: u32,
    rules: Option<&RuleSet>,
) {
    *sim.resolved_terrain = Some(terrain.clone());
    install_fixture_path_grid(&mut sim.path_grid, Some(grid));
    sim.session.set_tick_for_test(u64::from(frame));
    sim.session.set_binary_frame_for_test(frame);
    sim.process_ground_locomotor_stats_for_test(1, rules, None)
        .expect("fixture reached an unsupported production movement receiver");
}

#[test]
fn drive_ship_paid_points_sample_before_residual_xy_and_no_paid_point_retains_raw_z() {
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut terrain = terrain();
        terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 2;
        let grid = PathGrid::from_resolved_terrain(&terrain);
        let mut sim = Simulation::with_seed(3);
        let mut entity = mover(&mut sim, kind);
        set_track_budget(&mut entity, 4);
        seed_track(&mut entity, kind, 1, DriveCoord::cell(3, 2, 731));

        entity.position.set_sub_y_for_test(SimFixed::from_num(117));
        insert(&mut sim, entity);
        let rng_before = sim.scenario_rng.state();

        tick(&mut sim, &terrain, &grid, 0);
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(track(entity).cursor(), 1, "{kind:?}");
        assert_eq!(entity.position.sub_y().to_num::<i32>(), 111, "{kind:?}");
        assert_eq!(entity.position.exact_z_leptons(), Some(731), "{kind:?}");

        tick(&mut sim, &terrain, &grid, 1);
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(track(entity).cursor(), 2, "{kind:?}");
        assert_eq!(entity.position.sub_y().to_num::<i32>(), 105, "{kind:?}");
        let paid_z = crate::util::lepton::ground_height_leptons(0, 2, 896, 874).unwrap();
        let final_xy_z = crate::util::lepton::ground_height_leptons(0, 2, 896, 873).unwrap();
        assert_eq!(entity.position.exact_z_leptons(), Some(paid_z), "{kind:?}");

        assert_eq!(
            sim.scenario_rng.state(),
            rng_before,
            "height updates draw no RNG"
        );
        assert_ne!(
            paid_z, final_xy_z,
            "fixture distinguishes paid and residual samples"
        );
    }
}

#[test]
fn residual_bridge_crossing_preserves_z_and_projects_the_layer_from_on_bridge() {
    for leaving in [false, true] {
        let mut terrain = terrain();
        let mut grid = PathGrid::from_resolved_terrain(&terrain);
        for (y, bridge) in [(3, leaving), (2, !leaving), (1, !leaving)] {
            let level = if bridge { 0 } else { 4 };
            let cell = terrain.cell_mut_for_test(3, y).unwrap();
            cell.level = level;
            cell.bridge_facts.raw_flags = if bridge {
                crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
            } else {
                0
            };
            grid.set_bridge_cell_decoupled_for_test(3, y, level, bridge, bridge, 4, false);
        }
        let mut sim = Simulation::with_seed(3);
        let mut entity = mover(&mut sim, LocomotorKind::Drive);
        entity.set_on_bridge(leaving);
        entity.position.set_z_for_test(4);
        entity.position.set_sub_y_for_test(SimFixed::from_num(7));
        let start_layer = if leaving {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let end_layer = if leaving {
            MovementLayer::Ground
        } else {
            MovementLayer::Bridge
        };
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .set_layer_for_test(start_layer);
        set_track_budget(&mut entity, 7);

        super::navcom::set_destination_internal_cell(&mut entity, (3, 1), Some(&terrain), 0);
        assert_eq!(
            entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .unwrap()
                .destination(),
            Some(DriveCoord::cell(3, 1, 416))
        );

        seed_track(
            &mut entity,
            LocomotorKind::Drive,
            11,
            DriveCoord::cell(3, 2, 731),
        );
        insert(&mut sim, entity);

        tick(&mut sim, &terrain, &grid, 0);
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (3, 2));

        assert_eq!(entity.position.sub_y().to_num::<i32>(), 253);
        assert_eq!(entity.position.exact_z_leptons(), Some(731));
        assert_eq!(entity.on_bridge(), !leaving);
        assert_eq!(
            entity.locomotor.as_ref().unwrap().layer(),
            end_layer,
            "the layer is the OnBridge projection written at the crossing"
        );
        assert_eq!(
            track(entity).cursor(),
            11,
            "residual relinking does not pay a point"
        );
        assert_eq!(sim.substrate.occupancy.count_on_layer(3, 3, start_layer), 0);
        assert_eq!(sim.substrate.occupancy.count_on_layer(3, 2, end_layer), 1);
        let relinked_generation = sim.substrate.occupancy.generation();

        set_track_budget(sim.substrate.entities.get_mut(1).unwrap(), 2);
        tick(&mut sim, &terrain, &grid, 1);
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(entity.position.exact_z_leptons(), Some(416));
        assert_eq!(
            sim.substrate.occupancy.generation(),
            relinked_generation,
            "no duplicate cell entry at paid point"
        );
        assert_eq!(entity.locomotor.as_ref().unwrap().layer(), end_layer);
        set_track_budget(sim.substrate.entities.get_mut(1).unwrap(), 7);
        tick(&mut sim, &terrain, &grid, 2);
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(track(entity).cursor(), 13);
        assert_eq!(entity.position.exact_z_leptons(), Some(416));
    }
}

#[test]
fn walking_subcell_motion_refreshes_exact_ramp_height() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 2;
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut sim = Simulation::with_seed(3);
    let entity = mover(&mut sim, LocomotorKind::Walk);
    let before = ground_pose::position_world_coord(&entity.position);
    insert(&mut sim, entity);

    walk_tick(&mut sim, &terrain, &grid, 0);
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(ground_pose::position_world_coord(&entity.position), before);
    assert!(entity.locomotor.as_ref().unwrap().step_head().is_some());
    for frame in 1..4 {
        walk_tick(&mut sim, &terrain, &grid, frame);
        let entity = sim.substrate.entities.get(1).unwrap();
        let xy = ground_pose::position_world_xy(&entity.position);
        let expected = crate::util::lepton::ground_height_leptons(0, 2, xy[0], xy[1]).unwrap();
        assert_eq!(entity.position.exact_z_leptons(), Some(expected));
        assert_ne!(entity.position.exact_z_leptons(), Some(731));
    }
}

#[test]
fn moving_ramp_snapshot_continues_residual_bridge_crossing_through_paid_points() {
    use crate::sim::snapshot::GameSnapshot;

    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut terrain = terrain();
        terrain.cell_mut_for_test(3, 3).unwrap().level = 4;
        terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 2;
        terrain.cell_mut_for_test(3, 2).unwrap().slope_type = 2;
        let mut grid = PathGrid::from_resolved_terrain(&terrain);
        grid.set_bridge_cell_decoupled_for_test(3, 2, 0, true, true, 4, true);
        let mut sim = Simulation::with_seed(71);
        assert_eq!(sim.substrate.allocate_stable_id(), 1);
        sim.rebuild_caches_after_load(
            terrain.clone(),
            Default::default(),
            &crate::sim::runtime::SimResources::empty().rules,
        );
        let mut entity = mover(&mut sim, kind);
        entity.position.set_z_for_test(4);
        entity.position.set_sub_y_for_test(SimFixed::from_num(7));
        entity
            .position
            .set_exact_z_leptons_for_test(ground_pose::ground_surface_z_at(
                ground_pose::position_world_xy(&entity.position),
                false,
                Some(&terrain),
                Some(&grid),
            ));
        let prior_paid_z = entity.position.exact_z_leptons();
        set_track_budget(&mut entity, 7);
        seed_track(&mut entity, kind, 11, DriveCoord::cell(3, 2, 731));
        insert(&mut sim, entity);
        tick(&mut sim, &terrain, &grid, 0);
        sim.session.set_tick_for_test(1);
        sim.session.set_binary_frame_for_test(1);
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            (entity.position.rx(), entity.position.ry()),
            (3, 2),
            "{kind:?}"
        );
        assert!(entity.on_bridge(), "{kind:?}");
        assert_eq!(entity.position.exact_z_leptons(), prior_paid_z, "{kind:?}");
        assert_ne!(
            entity.position.exact_z_leptons(),
            ground_pose::ground_surface_z_at(
                ground_pose::position_world_xy(&entity.position),
                true,
                Some(&terrain),
                Some(&grid)
            ),
            "snapshot must capture the native residual height lag: {kind:?}"
        );
        assert_eq!(
            (
                track(entity).cursor(),
                track(entity).residual(),
                ground_pose::position_world_xy(&entity.position)[1] / 256
            ),
            (11, 7, 2)
        );

        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = GameSnapshot::save(&sim, 0, 0, "moving-ramp-residual", 0);
        let mut restored = GameSnapshot::load(&bytes)
            .expect("moving ramp snapshot")
            .sim;

        *restored.main_rng = (*sim.main_rng).clone();
        *restored.mapgen_rng = (*sim.mapgen_rng).clone();
        restored
            .restore_after_snapshot_load()
            .expect("moving ramp identities and occupation");
        restored.rebuild_caches_after_load(
            terrain.clone(),
            Default::default(),
            &crate::sim::runtime::SimResources::empty().rules,
        );
        assert_eq!(
            restored.state_hash(),
            sim.state_hash(),
            "restored residual state: {kind:?}"
        );
        assert_eq!(
            restored
                .substrate
                .occupancy
                .count_on_layer(3, 2, MovementLayer::Bridge),
            1
        );
        let restored_terrain = (*restored.resolved_terrain)
            .clone()
            .expect("restored terrain cache");

        for frame in 1..=3 {
            tick(&mut sim, &terrain, &grid, frame);
            tick(&mut restored, &restored_terrain, &grid, frame);
            sim.session.set_tick_for_test(u64::from(frame) + 1);
            sim.session.set_binary_frame_for_test(frame + 1);
            restored.session.set_tick_for_test(sim.session.tick());
            restored
                .session
                .set_binary_frame_for_test(sim.session.binary_frame());
            let original = sim.substrate.entities.get(1).unwrap();
            let loaded = restored.substrate.entities.get(1).unwrap();
            let pose = |entity: &GameEntity| {
                (
                    entity.position.rx(),
                    entity.position.ry(),
                    entity.position.sub_x(),
                    entity.position.sub_y(),
                    entity.position.z(),
                    entity.position.exact_z_leptons(),
                    entity.on_bridge(),
                    entity.navigation.path_replay().clone(),
                )
            };
            assert_eq!(
                pose(loaded),
                pose(original),
                "paid continuation {kind:?}, frame {frame}"
            );
            assert!(loaded.on_bridge());
            assert_eq!(track(loaded).cursor(), 11 + frame as i32);
            assert_ne!(
                loaded.position.exact_z_leptons(),
                prior_paid_z,
                "the first actual paid point must replace the saved height lag"
            );
            assert_eq!(
                restored.state_hash(),
                sim.state_hash(),
                "whole-world paid continuation {kind:?}, frame {frame}"
            );
        }
    }
}

#[test]
fn drive_ship_crossing_stores_the_entered_cell_level() {
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut terrain = terrain();
        terrain.cell_mut_for_test(3, 2).unwrap().level = 5;
        let grid = PathGrid::from_resolved_terrain(&terrain);
        let mut sim = Simulation::with_seed(71);
        let mut entity = mover(&mut sim, kind);
        entity.position.set_z_for_test(0);
        entity.position.set_sub_y_for_test(SimFixed::from_num(7));
        set_track_budget(&mut entity, 7);
        seed_track(&mut entity, kind, 11, DriveCoord::cell(3, 2, 731));
        insert(&mut sim, entity);
        tick(&mut sim, &terrain, &grid, 0);
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            (entity.position.rx(), entity.position.ry()),
            (3, 2),
            "{kind:?}"
        );
        assert!(!entity.on_bridge(), "{kind:?}");
        assert_eq!(entity.position.z(), 5, "{kind:?}");
    }
}

#[test]
fn walking_bridge_entry_commits_new_surface_and_object_list_plane() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(3, 3).unwrap().level = 4;
    terrain.cell_mut_for_test(3, 2).unwrap().slope_type = 2;

    terrain
        .cell_mut_for_test(3, 2)
        .unwrap()
        .bridge_facts
        .raw_flags |= 0x100;
    let mut grid = PathGrid::from_resolved_terrain(&terrain);
    grid.set_bridge_cell_decoupled_for_test(3, 2, 0, true, true, 4, true);
    let mut sim = Simulation::new();
    let mut entity = mover(&mut sim, LocomotorKind::Walk);
    entity.position.set_z_for_test(4);
    entity.position.set_sub_y_for_test(SimFixed::from_num(2));

    entity
        .locomotor
        .as_mut()
        .unwrap()
        .set_step_head(Some(DriveCoord {
            x: 3 * 256 + 128,
            y: 2 * 256 + 128,
            z: 4 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        }));
    insert(&mut sim, entity);
    walk_tick(&mut sim, &terrain, &grid, 1);
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!((entity.position.rx(), entity.position.ry()), (3, 2));
    assert!(entity.on_bridge());

    assert_eq!(
        entity.locomotor.as_ref().unwrap().layer(),
        MovementLayer::Bridge
    );
    let xy = ground_pose::position_world_xy(&entity.position);
    assert_eq!(
        entity.position.exact_z_leptons(),
        Some(crate::util::lepton::ground_height_leptons(0, 2, xy[0], xy[1]).unwrap() + 416)
    );
    assert_eq!(
        sim.substrate
            .occupancy
            .count_on_layer(3, 3, MovementLayer::Ground),
        0
    );
    assert_eq!(
        sim.substrate
            .occupancy
            .count_on_layer(3, 2, MovementLayer::Bridge),
        1
    );
}

#[test]
fn fresh_walk_refusal_preserves_xyz_before_head_selection() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 2;
    terrain.cell_mut_for_test(3, 2).unwrap().level = 2;
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut sim = Simulation::new();
    let mut entity = mover(&mut sim, LocomotorKind::Walk);
    entity.position.set_sub_y_for_test(SimFixed::from_num(2));
    insert(&mut sim, entity);
    let mut blocker = GameEntity::test_default(2, "BLOCKER", "Americans", 3, 2);
    blocker.set_owner_for_test(sim.intern("Americans"));
    blocker.set_type_ref_for_test(sim.intern("BLOCKER"));

    blocker
        .navigation
        .set_path_replay_for_test(crate::sim::movement::fixture_path_replay(&[(3, 2), (4, 2)]));
    sim.substrate.occupancy.add(
        3,
        2,
        2,
        MovementLayer::Ground,
        None,
        crate::sim::occupancy::CellListInsertion::from_category(blocker.category()),
    );
    sim.substrate.entities.insert(blocker);
    walk_tick(&mut sim, &terrain, &grid, 0);
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!((entity.position.rx(), entity.position.ry()), (3, 3));
    assert!(
        crate::sim::movement::motion_query::is_moving(&entity) == Some(true),
        "waiting refusal must not run arrival finalizer"
    );
    assert_eq!(
        (entity.position.sub_x(), entity.position.sub_y()),
        (SimFixed::from_num(128), SimFixed::from_num(2)),
        "75B690 admission precedes paid SetCoords; a refusal does not take a provisional step"
    );
    assert_eq!(entity.position.exact_z_leptons(), Some(731));

    assert_eq!(
        sim.substrate
            .occupancy
            .count_on_layer(3, 3, MovementLayer::Ground),
        1
    );
}

#[test]
fn terminal_drive_snap_updates_ramp_height_with_stashed_teleport_owner() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 2;
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut sim = Simulation::new();
    let mut entity = mover(&mut sim, LocomotorKind::Drive);
    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Teleport);
    assert!(loco.begin_piggyback(LocomotorKind::Drive, 0));
    entity.locomotor = Some(loco);
    set_track_budget(&mut entity, 8);
    seed_track(
        &mut entity,
        LocomotorKind::Drive,
        23,
        DriveCoord::cell(3, 3, 731),
    );
    entity.position.set_sub_y_for_test(SimFixed::from_num(131));
    insert(&mut sim, entity);
    tick(&mut sim, &terrain, &grid, 0);
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(crate::sim::movement::motion_query::is_moving(&entity) != Some(true));
    assert!(super::track_head::committed_track_head(entity).is_none());
    assert_eq!(
        (entity.position.sub_x(), entity.position.sub_y()),
        (SimFixed::from_num(128), SimFixed::from_num(128))
    );
    assert_eq!(entity.position.exact_z_leptons(), Some(52));
    assert_eq!(
        entity.locomotor.as_ref().unwrap().effective_kind(),
        LocomotorKind::Teleport
    );
}

#[test]
fn terminal_centre_height_commits_before_next_process_turn_without_finalizer() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 2;
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut sim = Simulation::new();
    let mut entity = mover(&mut sim, LocomotorKind::Drive);
    seed_track(
        &mut entity,
        LocomotorKind::Drive,
        23,
        DriveCoord::cell(3, 3, 731),
    );
    entity.position.set_sub_y_for_test(SimFixed::from_num(131));
    super::navcom::set_destination_internal_cell(&mut entity, (4, 3), Some(&terrain), 0);
    entity
        .navigation
        .path_replay_mut()
        .install((3, 3), &[(3, 3), (4, 3)], 1);
    insert(&mut sim, entity);
    tick_with_rules(&mut sim, &terrain, &grid, 0, Some(&mover_rules()));
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(
        crate::sim::movement::motion_query::is_moving(&entity) == Some(true),
        "unfinished route must not run finalizer"
    );
    assert!(super::track_head::committed_track_head(entity).is_none());

    assert_eq!(entity.body_facing.destination(), 0x4000);
    assert_eq!(entity.position.sub_y(), SimFixed::from_num(128));

    assert_eq!(entity.position.exact_z_leptons(), Some(52));
    tick_with_rules(&mut sim, &terrain, &grid, 1, Some(&mover_rules()));
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(entity.body_facing.destination(), 0x4000);
    assert_eq!(entity.position.exact_z_leptons(), Some(52));
    assert!(crate::sim::movement::motion_query::is_moving(&entity) == Some(true));
}

#[test]
fn surface_query_uses_live_fixed_slot_alias_and_stamps_nonzero_shared_dummy() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(0, 2).unwrap().level = 3;
    assert_eq!(
        ground_pose::ground_surface_z_at([512 * 256, 256], false, Some(&terrain), None),
        Some(312)
    );
    let dummy = terrain.shared_cell_dummy();
    dummy.set_level_slope(2, 1);
    dummy.stamp_coord(9, 9);
    assert_eq!(
        ground_pose::ground_surface_z_at(
            [500 * 256 + 128, 501 * 256 + 128],
            true,
            Some(&terrain),
            None
        ),
        Some(676)
    );
    assert_eq!(dummy.snapshot().coord, (500, 501));
}

#[test]
fn idle_drive_keeps_supplied_raw_height() {
    let terrain = terrain();
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut sim = Simulation::new();
    let mut entity = mover(&mut sim, LocomotorKind::Drive);

    entity.position.set_exact_z_leptons_for_test(Some(-347));
    insert(&mut sim, entity);
    tick(&mut sim, &terrain, &grid, 0);
    let position = &sim.substrate.entities.get(1).unwrap().position;
    assert_eq!(position.exact_z_leptons(), Some(-347));
}

#[test]
fn set_height_samples_terrain_then_path_grid_then_the_dummy_ground() {
    use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
    let mut terrain = terrain();
    terrain.cell_mut_for_test(3, 3).unwrap().level = 2;
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut position = GameEntity::test_default(1, "MOVER", "Americans", 3, 3).position;
    position.set_z_for_test(1);
    position.set_height(true, 10, Some(&terrain), None);
    assert_eq!(
        position.exact_z_leptons(),
        Some(208 + BRIDGE_DECK_HEIGHT_LEPTONS + 10)
    );
    position.set_height(false, 10, None, Some(&grid));
    assert_eq!(position.exact_z_leptons(), Some(208 + 10));
    position.set_height(true, 10, None, None);
    assert_eq!(
        position.exact_z_leptons(),
        Some(BRIDGE_DECK_HEIGHT_LEPTONS + 10)
    );
    terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 21;
    position.set_height(false, 0, Some(&terrain), None);
    assert_eq!(
        position.exact_z_leptons(),
        Some(BRIDGE_DECK_HEIGHT_LEPTONS + 10)
    );
}

#[test]
fn forced_track_terminal_samples_full_head_xy_before_relink() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(3, 4).unwrap().slope_type = 7;
    terrain.cell_mut_for_test(3, 4).unwrap().level = 2;
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let mut sim = Simulation::new();
    let entity = mover(&mut sim, LocomotorKind::Drive);
    insert(&mut sim, entity);
    *sim.resolved_terrain = Some(terrain.clone());
    assert!(force_track(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.path_grid,
        &sim.resolved_terrain,
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        1,
        0x47,
        DriveCoord {
            x: 3 * 256,
            y: 4 * 256,
            z: -347
        },
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None,
    ));
    if sim.path_grid.is_none() {
        *sim.path_grid = Some(std::sync::Arc::new(grid.clone()));
    }
    for frame in 0..64 {
        sim.session.set_binary_frame_for_test(frame);
        sim.run_track_points(
            super::track_process::TrackInvocation {
                entity_id: 1,
                family: super::track_process::TrackFamily::Drive,
                active_gate: false,
                retry: false,
            },
            128,
            None,
            None,
        );
        if super::track_head::committed_track_head(sim.substrate.entities.get(1).unwrap()).is_none()
        {
            break;
        }
    }
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(super::track_head::committed_track_head(entity).is_none());
    assert_eq!((entity.position.rx(), entity.position.ry()), (3, 4));
    assert_eq!(
        (entity.position.sub_x(), entity.position.sub_y()),
        (SIM_ZERO, SIM_ZERO)
    );
    let expected = crate::util::lepton::ground_height_leptons(2, 7, 3 * 256, 4 * 256).unwrap();
    assert_eq!(entity.position.exact_z_leptons(), Some(expected));
    assert!(!sim.substrate.occupancy.contains_entity(3, 3, 1));
    assert!(sim.substrate.occupancy.contains_entity(3, 4, 1));
}

#[test]
fn ordinary_drive_ship_command_keeps_subcell_origin_through_terminal_cleanup() {
    let rules = mover_rules();
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for (sub_x, sub_y, facing, destination) in [
            (85, 153, 0u8, (3, 2)),
            (0, 153, 64, (4, 3)),
            (85, 0, 128, (3, 4)),
        ] {
            let mut sim = Simulation::new();
            let grid = crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
            let mut entity = mover(&mut sim, kind);
            entity
                .position
                .set_sub_x_for_test(SimFixed::from_num(sub_x));
            entity
                .position
                .set_sub_y_for_test(SimFixed::from_num(sub_y));
            entity.body_facing.snap(u16::from(facing) << 8, 0);
            insert(&mut sim, entity);
            assert!(sim.set_unit_destination(
                1,
                crate::sim::components::NavTargetRef::cell(destination.0, destination.1),
                &rules,
                true,
                &mut crate::sim::world::FrameEffects::default(),
            ));
            for frame in 0..128 {
                sim.session.set_binary_frame_for_test(frame);
                sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
                    .unwrap();
                if crate::sim::movement::motion_query::is_moving(
                    sim.substrate.entities.get(1).unwrap(),
                ) != Some(true)
                {
                    break;
                }
            }
            let entity = sim.substrate.entities.get(1).unwrap();
            assert!(
                crate::sim::movement::motion_query::is_moving(&entity) != Some(true),
                "{kind:?} must arrive"
            );
            assert_eq!(
                ground_pose::position_world_xy(&entity.position),
                [
                    i32::from(destination.0) * 256 + sub_x,
                    i32::from(destination.1) * 256 + sub_y
                ],
                "{kind:?}"
            );
            assert!(super::track_head::committed_track_head(entity).is_none());
            assert_eq!(
                entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .and_then(|d| d.head_to()),
                None
            );
            assert_eq!(
                entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_ship_runtime())
                    .and_then(|r| r.retained())
                    .and_then(|s| s.head_to()),
                None
            );
        }
    }
}

fn cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    crate::map::resolved_terrain::ResolvedTerrainCell {

        speed_costs: crate::rules::terrain_rules::SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..Default::default()
        },
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

fn chained_mover(sim: &mut Simulation, kind: LocomotorKind) -> (GameEntity, DriveCoord) {
    let mut entity = mover(sim, kind);
    entity.position.set_sub_x_for_test(SimFixed::from_num(85));
    entity.position.set_sub_y_for_test(SimFixed::from_num(153));
    let path = vec![(3, 3), (3, 2), (4, 1), (5, 1)];

    let turn = drive_track::fresh_turn_index(0, 1);
    assert_ne!(
        drive_track::TURN_TRACKS[turn].flags & drive_track::TURN_TRACK_TURNS_FLAG,
        0
    );
    let offset = super::track_head::offset_head;
    let current = super::ground_pose::position_world_coord(&entity.position);
    let head = offset(offset(current, (turn / 8) as u8), (turn % 8) as u8);
    super::track_head::accept_fresh_progress(entity.locomotor.as_mut().unwrap(), turn);
    let mut replay = crate::sim::components::FootPathQueue::default();
    replay.install((3, 3), &path, 1);
    replay.accept((4, 1), 2);
    entity.navigation.set_path_replay_for_test(replay);
    match kind {
        LocomotorKind::Drive => {
            let d = entity.locomotor.as_mut().unwrap();
            assert!(d.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Drive,
                Some(head)
            ));
        }
        LocomotorKind::Ship => {
            let s = entity.locomotor.as_mut().unwrap();
            assert!(s.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Ship,
                Some(head)
            ));
        }
        _ => unreachable!(),
    }
    (entity, head)
}

#[test]
fn admitted_tick_chain_uses_remaining_queue_and_retains_old_head_z() {

    let rules = mover_rules();
    let terrain = terrain();
    let grid = PathGrid::from_resolved_terrain(&terrain);
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut sim = Simulation::new();
        let (entity, head) = chained_mover(&mut sim, kind);
        insert(&mut sim, entity);
        let expected = super::track_head::offset_head(head, 2);
        let mut chained = false;
        for frame in 0..128 {
            tick_with_rules(&mut sim, &terrain, &grid, frame, Some(&rules));
            let entity = sim.substrate.entities.get(1).unwrap();
            let (stored, queue) = match kind {
                LocomotorKind::Drive => {
                    let d = entity
                        .locomotor
                        .as_ref()
                        .and_then(|l| l.selected_drive_runtime())
                        .and_then(|r| r.retained())
                        .unwrap();
                    (d.head_to(), entity.navigation.path_replay())
                }
                LocomotorKind::Ship => {
                    let s = entity
                        .locomotor
                        .as_ref()
                        .and_then(|l| l.selected_ship_runtime())
                        .and_then(|r| r.retained())
                        .unwrap();
                    (s.head_to(), entity.navigation.path_replay())
                }
                _ => unreachable!(),
            };
            if stored == Some(expected) {
                assert_eq!(queue.cursor(), 3);
                assert_eq!(queue.reference_cell(), Some((4, 1)));
                assert_eq!(
                    super::track_head::committed_track_head(entity),
                    Some(expected)
                );
                assert!(track(entity).cursor() > 0);
                assert_ne!(entity.position.exact_z_leptons(), Some(expected.z));
                chained = true;
                break;
            }
        }
        assert!(
            chained,
            "{kind:?} must chain from retained head rather than changed Foot Z"
        );
    }
}

#[test]
fn destination_cell_height_keeps_receiver_before_structural_lookup() {
    let mut terrain = terrain();
    terrain.cell_mut_for_test(0, 0).unwrap().level = 7;
    terrain.test_set_dummy_cell_level_slope(-3, 0);
    let real = terrain.native_cell_identity((0, 0));
    terrain.write_native_cell_flags(real, 0x100);
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 3, 3);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    super::navcom::set_destination_internal_cell(
        &mut entity,
        (u16::MAX, u16::MAX),
        Some(&terrain),
        0,
    );

    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination(),
        Some(crate::sim::components::DriveCoord {
            x: -128,
            y: -128,
            z: 105
        })
    );
    assert_eq!(terrain.shared_cell_dummy().snapshot().coord, (-1, -1));
}

#[test]
fn getcoords_xy_is_the_location_or_a_buildings_foundation_centre() {
    let mut entity = GameEntity::test_default(1, "BLDG", "Enemy", 10, 20);
    entity.position.set_sub_x_for_test(SimFixed::from_num(200));
    entity.position.set_sub_y_for_test(SimFixed::from_num(33));
    let raw = [10 * 256 + 200, 20 * 256 + 33];
    assert_eq!(
        ground_pose::object_center_xy(&entity),
        raw,
        "mobile GetCoords is raw"
    );
    entity.set_category_for_test(crate::map::entities::EntityCategory::Structure);
    for (foundation, expected) in [
        ("1x1", raw),
        ("2x2", [raw[0] + 128, raw[1] + 128]),
        ("4x3", [raw[0] + 384, raw[1] + 256]),
        ("", raw),
        ("not-a-native-foundation", raw),
    ] {
        entity
            .seldom
            .type_facts
            .set_foundation_for_test(foundation.to_string().into());
        assert_eq!(
            ground_pose::object_center_xy(&entity),
            expected,
            "foundation {foundation:?}"
        );
    }
}

#[test]
fn a_building_on_a_ramp_is_targeted_at_its_floor() {
    let mut sim = Simulation::new();
    let mut terrain = terrain();

    let cell = terrain.cell_mut_for_test(2, 2).unwrap();
    cell.level = 5;
    cell.slope_type = 1;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=TEST\n[TEST]\nFoundation=1x1\n",
    ))
    .unwrap();
    *sim.resolved_terrain = Some(terrain);
    let mut building = GameEntity::test_default_of_category(
        1,
        "TEST",
        "Americans",
        2,
        2,
        crate::map::entities::EntityCategory::Structure,
    );
    building.set_owner_for_test(sim.intern("Americans"));
    building.set_type_ref_for_test(sim.intern("TEST"));
    let (sub_x, sub_y) = (building.position.sub_x(), building.position.sub_y());
    sim.substrate.entities.insert(building);
    assert!(matches!(
        sim.try_reveal_entity(
            1,
            crate::sim::world::RevealRequest {
                position: crate::sim::world::RevealPosition::new(2, 2, 5, None, sub_x, sub_y),
                placement: crate::sim::world::PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            },
        ),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    let coord = super::navcom::nav_target_coordinate(
        crate::sim::components::NavTargetRef::Object { id: 1 },
        None,
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        Some((&rules, &sim.interner)),
    )
    .unwrap();
    assert_eq!(
        coord,
        DriveCoord {
            x: 640,
            y: 640,
            z: 572
        }
    );
}

fn two_marked_units() -> Simulation {
    let mut sim = Simulation::new();
    *sim.interner = crate::sim::intern::test_interner();
    for id in [1, 2] {
        let mut entity = GameEntity::test_default(id, "ACTOR", "Americans", 4, 4);
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.lifecycle.set_cell_marked_for_test(false);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
        entity.position.set_exact_z_leptons_for_test(Some(0));
        sim.substrate.entities.insert(entity);
        assert!(foot_mark_put(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            id,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None
        ));
    }
    sim
}

fn next_in_cell(sim: &Simulation, id: u64) -> Option<crate::sim::occupancy::CellObjectMember> {
    next_cell_object(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        crate::sim::occupancy::CellObjectMember::Entity(id),
    )
}

#[test]
fn set_height_on_a_marked_object_re_marks_it_at_the_head_of_its_cell() {
    use crate::sim::occupancy::CellObjectMember::Entity;
    let mut sim = two_marked_units();
    assert_eq!(next_in_cell(&sim, 2), Some(Entity(1)));
    sim.set_object_height(
        1,
        30,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(next_in_cell(&sim, 1), Some(Entity(2)));
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(entity.lifecycle.cell_marked());
    assert_eq!(entity.position.exact_z_leptons(), Some(30));
}

#[test]
fn set_height_on_an_unmarked_object_writes_z_without_marking_it() {
    use crate::sim::occupancy::CellObjectMember::Entity;
    let mut sim = two_marked_units();
    Simulation::set_object_height_unmarked(&mut sim.substrate, &sim.resolved_terrain, 1, 30);
    assert_eq!(next_in_cell(&sim, 2), Some(Entity(1)));
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .position
            .exact_z_leptons(),
        Some(30)
    );

    assert!(sim.foot_mark_remove_for_test(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    sim.set_object_height(
        1,
        60,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(!entity.lifecycle.cell_marked());
    assert_eq!(entity.position.exact_z_leptons(), Some(60));
    assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
}

#[test]
fn a_location_keeps_its_cell_and_reads_back_unchanged() {
    use super::ground_pose::position_world_xy;
    let mut position = GameEntity::test_default(1, "ACTOR", "Americans", 0, 0).position;
    let alias = (16 + 65536) * 256 + 192;
    for (world, cell, sub) in [
        (0, 0, 0),
        (255, 0, 255),
        (256, 1, 0),
        (511 * 256 + 255, 511, 255),
        (-1, 0, -1),
        (-256, 0, -256),
        (-32768, 0, -32768),
        (alias, 65535, alias - 65535 * 256),
    ] {
        position.put_world_xy([world, world]);
        assert_eq!([position.rx(), position.ry()], [cell, cell], "{world}");
        assert_eq!(position.sub_x(), SimFixed::from_num(sub), "{world}");
        assert_eq!(position_world_xy(&position), [world, world]);
    }
}

#[test]
fn foot_set_location_always_writes_but_moves_riders_only_on_a_change() {
    use super::ground_pose::{foot_set_location, position_world_coord};
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=BFRT\n[BFRT]\nOpenTopped=yes\nPassengers=5\n",
    ))
    .expect("rules");
    let mut entities = crate::sim::entity_store::EntityStore::new();
    let mut transport = GameEntity::test_default(1, "BFRT", "Americans", 1, 0);

    transport
        .position
        .set_sub_x_for_test(SimFixed::from_num(300));
    transport
        .position
        .set_sub_y_for_test(SimFixed::from_num(128));
    transport.position.set_exact_z_leptons_for_test(Some(0));
    let mut cargo = PassengerCargo::new(5, 2.0);
    cargo.board_forced_chain(&[(2, 1.0)]);
    transport.set_passenger_role_for_test(PassengerRole::transport(cargo));
    let mut rider = GameEntity::test_default(2, "E1", "Americans", 3, 0);
    rider.set_passenger_role_for_test(PassengerRole::inside_for_test(1, true));
    entities.insert(transport);
    entities.insert(rider);
    let interner = crate::sim::intern::test_interner();

    let staged = DriveCoord {
        x: 556,
        y: 128,
        z: 0,
    };
    foot_set_location(&mut entities, 1, staged, &rules, &interner);
    let transport = &entities.get(1).unwrap().position;
    assert_eq!(
        (transport.rx(), transport.sub_x()),
        (2, SimFixed::from_num(44))
    );
    assert_eq!(
        entities.get(2).unwrap().position.rx(),
        3,
        "no change, no tail"
    );

    let moved = DriveCoord { x: 600, ..staged };
    foot_set_location(&mut entities, 1, moved, &rules, &interner);
    let [transport, rider] =
        [1, 2].map(|id| position_world_coord(&entities.get(id).unwrap().position));
    assert_eq!(transport, moved);
    assert_eq!(rider, moved, "the rider took the changed Location");

    let lowered = DriveCoord { z: -5, ..moved };
    foot_set_location(&mut entities, 1, lowered, &rules, &interner);
    let [transport, rider] =
        [1, 2].map(|id| position_world_coord(&entities.get(id).unwrap().position));
    assert_eq!(transport, lowered);
    assert_eq!(rider, lowered, "the rider took the Z-only Location change");
}
