use super::super::zone_hierarchy::{ZoneEdgeRecord, ZoneHierarchy, ZoneLevelGraph, ZoneRecord};
use super::super::zone_map::{ZoneGrid, ZoneId};
use super::*;
use crate::map::bridge_facts::{
    BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION,
};
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::movement::foot_path_zone_precheck;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::sim::world::foot_can_enter;
use crate::sim::world::infantry_can_enter;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;

fn gsi_04_12_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
    let speed_costs = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    let cells = (0..height)
        .flat_map(|ry| {
            (0..width).map(move |rx| ResolvedTerrainCell {
                tileset_index: None,
                land_type: LandType::Clear.as_index(),
                speed_costs,
                zone_type: zone_class::GROUND,
                base_land_type: LandType::Clear.as_index(),
                base_speed_costs: speed_costs,
                ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
            })
        })
        .collect();
    let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
    terrain.test_set_high_bridge_set_starts(Some(100), None);
    terrain
}

fn rectangular_spawn_bounds(span: i32) -> PlayfieldBounds {
    PlayfieldBounds {
        base: 0,
        off_fc: -span,
        off_100: -span,
        off_104: span * 2,
        off_108: span * 2,
    }
}

fn crosses_detour_bridge_deck(route: &[(u16, u16)]) -> bool {
    route.iter().any(|&(x, y)| y == 2 && (2..=4).contains(&x))
}

fn linear_level0_hierarchy(zones: Vec<ZoneId>, edges: &[(ZoneId, ZoneId)]) -> ZoneHierarchy {
    let width = zones.len() as u16;
    level0_hierarchy(zones, width, 1, edges)
}

fn level0_hierarchy(
    zones: Vec<ZoneId>,
    width: u16,
    height: u16,
    edges: &[(ZoneId, ZoneId)],
) -> ZoneHierarchy {
    debug_assert_eq!(zones.len(), width as usize * height as usize);
    let zone_count = zones.iter().copied().max().unwrap_or(0);
    let mut level2 = ZoneLevelGraph::new(1);
    level2.set_record(ZoneRecord::new(1, 0, 0));

    let mut level1 = ZoneLevelGraph::new(1);
    level1.set_record(ZoneRecord::new(1, 1, 0));

    let mut level0 = ZoneLevelGraph::new(zone_count).with_cell_zone_ids(zones, width, height);
    for zone in 1..=zone_count {
        level0.set_record(ZoneRecord::new(zone, 1, 0));
    }
    for &(a, b) in edges {
        level0.push_edge(a, ZoneEdgeRecord::new(b, 0));
        level0.push_edge(b, ZoneEdgeRecord::new(a, 0));
    }

    ZoneHierarchy::new(level0, level1, level2)
}

#[test]
fn wrapper_rejection_precedes_the_marker_transaction() {
    struct MarkerBoundary;
    impl super::super::SearchFootEntry for MarkerBoundary {
        fn classify(&self, _: super::super::SearchEntryQuery) -> Result<u8, String> {
            panic!("the marker boundary must precede cell expansion")
        }
        fn finishing_threat_coefficient(
            &self,
        ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
            Ok(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO)
        }
        fn prepare_search_markers(&self) -> Result<Option<(u8, &SearchMarkerOverlay)>, String> {
            Err("reached429C1A".into())
        }
    }

    let grid = PathGrid::new(3, 1);
    let mut zones = ZoneGrid::following_path_grid(&grid);
    zones.set_hierarchy(linear_level0_hierarchy(vec![1, 2, 3], &[(1, 2), (2, 3)]));
    let counts = BlockerNeighborCounts::new(3, 1);
    for equal in [false, true] {
        let entry = NativePathEntry {
            raw_equal: Some(equal),
            goal_bridge: false,
            hierarchy_start: (0, 0),
            hierarchy_goal: (2, 0),
            endpoints_in_playfield: true,
        };
        let result = find_layered_path_after_entry(
            &grid,
            (0, 0),
            MovementLayer::Ground,
            (2, 0),
            &entry,
            Some(&zones),
            MovementZone::Normal,
            Some(MovementZone::Normal),
            None,
            None,
            MoverSearchFacts {
                foot_entry: &MarkerBoundary,
                urgency: 2,
            },
            Some(&counts),
            None,
        );
        assert_eq!(
            result.unwrap_err(),
            if equal {
                PathSearchFailure::CellEntryUnavailable("reached429C1A".into())
            } else {
                PathSearchFailure::NativeEntryRejected
            }
        );
    }
}

fn caller_count_bridge_detour(
    mz: MovementZone,
    reverse: bool,
) -> (PathGrid, ZoneGrid, ResolvedTerrainGrid) {
    let mut path = PathGrid::new(6, 4);
    let mut terrain = gsi_04_12_terrain(6, 4);
    for y in 0..4 {
        for x in 0..6 {
            let open = (y == 0 && x >= 1) || (y == 1 && (x == 1 || x == 5)) || (y == 2 && x >= 1);
            path.set_blocked(x, y, !open);
            if open {
                path.set_cell_for_test(x, y, 4, false, false);
                terrain.cell_mut_for_test(x, y).unwrap().level = 4;
            }
        }
    }
    for x in 2..=4 {
        path.set_cell_for_test(x, 2, 0, true, true);
        let cell = terrain.cell_mut_for_test(x, 2).unwrap();
        cell.level = 0;

        cell.bridge_facts.raw_flags =
            BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DIRECTION_ZERO | BRIDGE_FLAG_TRANSITION;
        cell.has_bridge_deck = true;
        cell.bridge_walkable = true;
        cell.bridge_transition = true;
        cell.bridge_deck_level = 4;
    }

    let mut zones = ZoneGrid::build_with_native_bridge_geometry(
        &path,
        &terrain,
        &[BridgeEndpointRecord {
            endpoint_a: (1, 2),
            endpoint_b: (5, 2),
            active: true,
            bridge_kind: BridgeRecordKind::High,
        }],
        6,
        4,
        Some((6, 4)),
    );
    let mut labels = vec![3; 24];
    for (x, y) in [(1, 0), (5, 0), (5, 1), (5, 2), (1, 2)] {
        labels[y * 6 + x] = 1;
    }
    zones.set_hierarchy(level0_hierarchy(labels, 6, 4, &[]));
    let (start, goal) = if reverse {
        ((5, 0), (1, 0))
    } else {
        ((1, 0), (5, 0))
    };
    let native_start = zones
        .get_zone_id_native(&terrain, start, mz, false)
        .expect("caller fixture retains native topology");
    assert!(
        (2..u32::from(u16::MAX)).contains(&native_start),
        "the native precheck must use a valid ground row, not equal invalid labels"
    );
    assert_eq!(
        zones.get_zone_id_native(&terrain, goal, mz, false),
        Some(native_start),
        "the top-row shortcut connects the native source and destination"
    );
    assert_eq!(
        zones.get_zone_id_native(&terrain, (3, 2), mz, true),
        Some(native_start),
        "the bridge deck resolves through the same reachable ground component"
    );
    let route = |counts: Option<&BlockerNeighborCounts>| {
        find_layered_path_zoned_marker(
            &path,
            start,
            MovementLayer::Ground,
            goal,
            Some(&zones),
            mz,
            Some(mz),
            Some(&terrain),
            None,
            counts,
            true,
            None,
        )
    };
    let ordinary = route(None).expect("no-count route must take the available shortcut");
    assert!(
        ordinary
            .iter()
            .all(|step| step.ry == 0 && step.layer == MovementLayer::Ground)
    );

    let zero_counts = BlockerNeighborCounts::new(6, 4);
    let hierarchy = zones.hierarchy_for(mz).expect("the fixture hierarchy");
    let level0 = hierarchy.level(0).expect("its level 0");
    let ZonePrecheckOutcome::Passed(precheck) = zone_precheck_flat(
        hierarchy,
        level0.zone_at(start.0, start.1),
        level0.zone_at(goal.0, goal.1),
        mz,
        &ZonePrecheckExclusions::default(),
        None,
    )
    .expect("the precheck reads the fixture hierarchy") else {
        panic!("both endpoints are zone 1");
    };
    let corridor = find_layered_path_marker(
        &path,
        start,
        MovementLayer::Ground,
        goal,
        Some((
            HierarchyGate {
                level0_zones: level0,
                marked_level0: precheck.marked(0),
                blocker_neighbor_counts: &zero_counts,
                level0_route: precheck.route(0),
            },
            &mut RouteProgress {
                index: 0,
                cell: start,
            },
        )),
        Some(&terrain),
        None,
        MoverSearchFacts {
            urgency: 0,
            foot_entry: &super::super::WalkableEntry::new(&path),
        },
    );
    assert_eq!(
        corridor,
        Err(PathSearchFailure::CellSearchExhausted),
        "zero counts cannot enter the unmarked ground approach"
    );

    assert_eq!(route(Some(&zero_counts)), Some(ordinary));
    let mut live_counts = BlockerNeighborCounts::new(6, 4);
    live_counts.add_single_cell_neighbor_source(0, 2);
    let marked = route(Some(&live_counts)).expect("neighbor escape admits marked bridge detour");
    assert!(
        marked
            .iter()
            .any(|step| step.layer == MovementLayer::Bridge)
    );

    let marked_cells: Vec<_> = marked.iter().map(|step| (step.rx, step.ry)).collect();
    assert!(crosses_detour_bridge_deck(&marked_cells));
    assert!(
        marked
            .iter()
            .filter(|step| crosses_detour_bridge_deck(&[(step.rx, step.ry)]))
            .all(|step| step.layer == MovementLayer::Bridge)
    );
    (path, zones, terrain)
}

#[test]
fn gsi_04_12_interaction_order_entry_threads_exact_blocker_counts() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=ENGINEER\n\n\
         [VehicleTypes]\n0=BLOCK\n\n\
         [BuildingTypes]\n0=TARGET\n\n\
         [ENGINEER]\nStrength=75\nSpeed=4\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Infantry\nEngineer=yes\n\n\
         [BLOCK]\nStrength=300\nSpeed=4\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\n\
         [TARGET]\nStrength=500\nCapturable=yes\n",
    ), &IniFile::from_str("[TARGET]\nFoundation=1x1\n"))
    .expect("interaction-order rules should parse");

    let (path_grid, zone_grid, terrain) = caller_count_bridge_detour(MovementZone::Infantry, false);

    let mut sim = Simulation::new();

    sim.set_playfield_bounds_for_test(Some(PlayfieldBounds {
        base: 6,
        ..rectangular_spawn_bounds(6)
    }));
    sim.set_playfield_size_height_for_test(Some(4));
    sim.install_resolved_terrain_for_new_map(terrain);
    *sim.zone_grid = Some(zone_grid.into());
    let engineer_id = sim
        .spawn_object("ENGINEER", "Americans", 1, 0, 0, &rules)
        .expect("engineer should spawn");
    let target_id = sim
        .spawn_object("TARGET", "Russians", 5, 0, 0, &rules)
        .expect("capture target should spawn");
    sim.spawn_object("BLOCK", "Russians", 0, 2, 0, &rules)
        .expect("dynamic blocker should spawn");

    install_fixture_path_grid(&mut sim.path_grid, Some(&path_grid));
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::CaptureBuilding {
            engineer_id,
            target_building_id: target_id,
        },
        Some(&rules),
    ));

    let engineer = sim.substrate.entities.get(engineer_id).unwrap();
    assert_eq!(
        engineer.navigation.nav_com(),
        Some(NavTargetRef::object(target_id))
    );
    assert!(
        crate::sim::movement::motion_query::is_moving(&engineer) == Some(true),
        "accepted Capture request"
    );
    assert_eq!(
        engineer.locomotor.as_ref().unwrap().walk_destination_cell(),
        Some((5, 0))
    );
    assert!(
        engineer
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty(),
        "Walk searches during Process, after order admission"
    );

    assert_eq!(
        engineer.mission.queued().known(),
        Some(crate::sim::mission::MissionType::Capture)
    );

    sim.mission_host_promote(engineer_id, sim.session.binary_frame(), &rules);
    assert_eq!(
        sim.substrate
            .entities
            .get(engineer_id)
            .unwrap()
            .mission
            .current()
            .known(),
        Some(crate::sim::mission::MissionType::Capture)
    );

    *sim.path_grid = Some(std::sync::Arc::new(path_grid));
    let target_cell = sim
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity((5, 0));
    assert_eq!(
        infantry_can_enter(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            engineer_id,
            target_cell,
            crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
            &rules,
        )
        .expect("Capture target admission uses the live Building NavCom"),
        crate::sim::movement::infantry_entry::InfantryEntryClass::Clear
    );

    let destination = sim
        .substrate
        .entities
        .get(engineer_id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .walk_destination()
        .unwrap();
    assert!(
        foot_path_zone_precheck(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.team_script_vm,
            sim.zone_grid.as_ref(),
            sim.resolved_terrain.as_ref(),
            engineer_id,
            destination,
            &rules
        )
        .expect("native source and destination row query"),
        "the live Foot precheck admits the supplied map/zone inputs"
    );

    for (previous, candidate, direction) in [
        ((1, 0), (1, 1), 4),
        ((1, 2), (2, 2), 2),
        ((2, 2), (3, 2), 2),
        ((3, 2), (4, 2), 2),
        ((4, 2), (5, 2), 2),
        ((5, 1), (5, 0), 0),
    ] {
        let terrain = sim.resolved_terrain.as_ref().unwrap();
        assert_eq!(
            foot_can_enter(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                engineer_id,
                terrain.native_cell_identity(candidate),
                crate::sim::movement::infantry_entry::InfantryEntryArgs {
                    direction,
                    height: 4,
                    previous_cell: Some(terrain.native_cell_identity(previous)),
                },
                &rules,
            )
            .expect("live Capture corridor admission"),
            0,
            "physical corridor {previous:?} -> {candidate:?}"
        );
    }

    sim.process_ground_locomotor_for_test(engineer_id, Some(&rules), None, None)
        .expect("Capture Process retains the fixture's native map inputs");

    let engineer = sim.substrate.entities.get(engineer_id).unwrap();
    assert_eq!(
        engineer.navigation.nav_com(),
        Some(NavTargetRef::object(target_id))
    );

    let route = engineer.navigation.path_replay();
    assert_eq!(route.reference_cell(), Some((1, 0)));
    assert_eq!(
        route
            .remaining_cells_from((engineer.position.rx() as i16, engineer.position.ry() as i16))
            .last()
            .copied(),
        Some((5, 0)),
        "Capture must retain the admitted building Cell as its path goal"
    );
}

#[test]
fn water_rows_reject_split_labels_before_the_cell_astar() {
    let terrain = super::super::zone_map_tests::terrain_from_zone_classes(
        3,
        1,
        &[zone_class::WATER, zone_class::GROUND, zone_class::WATER],
        &[0; 3],
    );
    let grid = PathGrid::from_resolved_terrain(&terrain);
    let zones =
        ZoneGrid::build_with_native_bridge_geometry(&grid, &terrain, &[], 3, 1, Some((3, 1)));
    let counts = BlockerNeighborCounts::new(3, 1);
    let search = |mz| {
        find_layered_path_zoned_marker_detailed(
            &grid,
            (0, 0),
            MovementLayer::Ground,
            (2, 0),
            Some(&zones),
            mz,
            Some(mz),
            Some(&terrain),
            None,
            Some(&counts),
            MoverSearchFacts {
                urgency: 0,
                foot_entry: &super::super::WalkableEntry::new(&grid),
            },
            true,
            None,
        )
        .map(|path| path.len())
    };
    for mz in [MovementZone::Water, MovementZone::WaterBeach] {
        let label = |cell| {
            zones
                .get_zone_id_native(&terrain, cell, mz, false)
                .expect("raw label")
        };
        assert_ne!(
            label((0, 0)),
            label((2, 0)),
            "{mz:?}: land splits the water"
        );
        assert_eq!(
            search(mz),
            Err(PathSearchFailure::NativeEntryRejected),
            "{mz:?}: 0x0042CB22 refuses before the cell A*"
        );
    }
    assert_eq!(
        search(MovementZone::Fly),
        Ok(3),
        "the Fly row joins the water and searches"
    );
}
