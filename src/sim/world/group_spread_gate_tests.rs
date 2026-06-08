use super::{spread_height, within_spread_band};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::world::Simulation;
use crate::sim::world::command_schedule::adjust_staged_megamission_destinations;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::command_schedule::take_frame_commands_for_test;
use crate::sim::world::common_raw_test_terrain_cell;
use crate::sim::world::planning::encode_plan_commit_record;
use crate::sim::world::planning::encode_planning_order_record;
use crate::sim::world::planning::planning_draw_graph;
use crate::sim::world::planning::publish_planning_commands;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::sim::world::world_commands::encode_megamission_record;

#[test]
fn only_a_cell_destination_has_a_spread_key() {
    let attack_move = |target, destination| Command::AttackMove {
        entity_id: 1,
        target,
        destination,
    };
    let move_to_cell = Command::Move {
        entity_id: 1,
        target_rx: 4,
        target_ry: 5,
    };
    assert_eq!(
        Simulation::formation_key(&move_to_cell),
        Some(((2, 0, 0, 5004), 4, 5))
    );
    assert_eq!(
        Simulation::formation_key(&attack_move(None, Some(TargetKind::Cell(4, 5)))),
        Some(((29, 0, 0, 5004), 4, 5))
    );
    for command in [
        Command::MoveToObject {
            entity_id: 1,
            target_id: 2,
        },
        attack_move(None, Some(TargetKind::Entity(2))),
        attack_move(Some(TargetKind::Entity(2)), None),
    ] {
        assert_eq!(Simulation::formation_key(&command), None, "{command:?}");
    }
}

#[test]
fn a_run_on_coordinates_no_cell_token_expresses_keeps_its_records() {
    use crate::sim::command::CommandEnvelope;
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    let records: Vec<_> = [(15, 15), (16, 15)]
        .into_iter()
        .map(|(x, y)| {
            let entity_id = sim
                .spawn_object_with_overlay_registry(
                    "PLANNER",
                    "Americans",
                    x,
                    y,
                    0,
                    &rules,
                    &registry,
                )
                .unwrap();
            let mut record = encode_megamission_record(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                owner,
                &Command::Move {
                    entity_id,
                    target_rx: 19,
                    target_ry: 17,
                },
            )
            .unwrap();
            record.payload_mut()[12..16].copy_from_slice(&(-65_518_493_i32).to_le_bytes());
            CommandEnvelope::synchronized(record, 0)
        })
        .collect();
    let mut run: Vec<_> = records
        .iter()
        .cloned()
        .map(super::QueuedCommand::from_envelope)
        .collect();
    let before = run.clone();
    adjust_staged_megamission_destinations(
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
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &mut run,
        &rules,
        None,
    );
    assert_eq!(run, before);

    sim.apply_due_commands(&records, &rules, 0, &mut Default::default());
    let grid = sim.path_grid.clone();
    for _ in 0..32 {
        sim.advance_tick(&[], Some(&rules), grid.as_deref(), Some(&registry), 67);
    }
}

#[test]
fn a_moving_member_takes_its_probe_ray_from_its_head() {
    use crate::sim::command::CommandEnvelope;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::track_process::TrackFamily;
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    let actors: Vec<_> = [(15, 15), (16, 15), (15, 16)]
        .into_iter()
        .map(|(x, y)| {
            sim.spawn_object_with_overlay_registry(
                "PLANNER",
                "Americans",
                x,
                y,
                0,
                &rules,
                &registry,
            )
            .unwrap()
        })
        .collect();
    let mut commands: Vec<_> = actors
        .iter()
        .map(|actor| {
            CommandEnvelope::new(
                owner,
                1,
                Command::Move {
                    entity_id: *actor,
                    target_rx: 19,
                    target_ry: 17,
                },
            )
        })
        .collect();
    let loco = sim
        .substrate
        .entities
        .get_mut(actors[2])
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap();
    assert!(loco.ensure_installed_track_state());
    assert!(loco.store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(16, 16, 0))));
    adjust_staged_megamission_destinations(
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
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &mut commands,
        &rules,
        None,
    );
    let destination = |command: &CommandEnvelope| match command.payload {
        Command::Move {
            target_rx,
            target_ry,
            ..
        } => (target_rx, target_ry),
        _ => unreachable!(),
    };
    assert_eq!(destination(&commands[1]), (20, 17));

    assert_eq!(destination(&commands[2]), (20, 18));
}

#[test]
fn planning_flags_use_the_production_group_destination_distributor() {
    use crate::sim::command::{CommandEnvelope, MegaMissionRecord};
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=PLANNER\n[PLANNER]\nStrength=100\nSpeed=8\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    let actors: Vec<_> = [(15, 15), (16, 15), (15, 16)]
        .into_iter()
        .map(|(x, y)| {
            sim.spawn_object_with_overlay_registry(
                "PLANNER",
                "Americans",
                x,
                y,
                0,
                &rules,
                &registry,
            )
            .unwrap()
        })
        .collect();
    let commands: Vec<_> = actors
        .iter()
        .map(|actor| {
            CommandEnvelope::new(
                owner,
                1,
                Command::Move {
                    entity_id: *actor,
                    target_rx: 19,
                    target_ry: 17,
                },
            )
        })
        .collect();
    let mut ordinary = commands.clone();
    adjust_staged_megamission_destinations(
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
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &mut ordinary,
        &rules,
        None,
    );
    assert!(
        ordinary
            .iter()
            .zip(&commands)
            .any(|(a, b)| a.payload != b.payload),
        "fixture must exercise actual destination redistribution"
    );

    let mut distinct: Vec<_> = commands[..2]
        .iter()
        .map(|command| {
            let record = encode_megamission_record(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                owner,
                &command.payload,
            )
            .unwrap();
            super::QueuedCommand::from_envelope(CommandEnvelope::synchronized(record, 1))
        })
        .collect();
    let record = distinct[1].record_mut().unwrap();
    let destination = i32::from_le_bytes(record.payload()[12..16].try_into().unwrap());
    record.payload_mut()[12..16].copy_from_slice(&(destination + 65536 * 1000).to_le_bytes());
    let before = distinct.clone();
    adjust_staged_megamission_destinations(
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
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &mut distinct,
        &rules,
        None,
    );
    assert_eq!(
        distinct, before,
        "raw destination identity, not projected geometry, owns the run"
    );
    for flag in [1, 2] {
        let mut planned: Vec<_> = commands
            .iter()
            .map(|command| {
                let mut record = encode_planning_order_record(
                    &sim.substrate.entities,
                    &sim.session,
                    &sim.houses,
                    owner,
                    &command.payload,
                    None,
                )
                .unwrap();
                record.payload_mut()[22] = flag;
                CommandEnvelope::new(owner, 1, Command::PlanningRecord { record })
            })
            .collect();
        adjust_staged_megamission_destinations(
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
            sim.zone_grid.as_ref(),
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            &mut planned,
            &rules,
            None,
        );
        for (actual, expected) in planned.iter().zip(&ordinary) {
            let Command::PlanningRecord { record } = &actual.payload else {
                unreachable!()
            };
            assert_eq!(record.payload()[22], flag);
            let (decoded, _) = MegaMissionRecord::decode_planned(record).unwrap();
            let Command::Move {
                target_rx,
                target_ry,
                ..
            } = expected.payload
            else {
                unreachable!()
            };
            assert_eq!(
                decoded.order,
                crate::sim::command::MegaMissionOrder::Move {
                    target_x: target_rx as i16,
                    target_y: target_ry as i16
                }
            );
        }
    }

    let records: Vec<_> = commands
        .iter()
        .map(|command| {
            CommandEnvelope::synchronized(
                encode_planning_order_record(
                    &sim.substrate.entities,
                    &sim.session,
                    &sim.houses,
                    owner,
                    &command.payload,
                    None,
                )
                .unwrap(),
                0,
            )
        })
        .collect();
    sim.apply_due_commands(
        &records,
        &rules,
        0,
        &mut crate::sim::world::FrameEffects::empty(),
    );
    let graph = planning_draw_graph(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        &sim.planning,
        owner,
        None,
        None,
    );
    assert_eq!(graph.nodes.len(), 1, "one click is one shared waypoint");
    assert_eq!(graph.nodes[0].members, actors);
    assert_eq!(
        graph.nodes[0].coord,
        crate::sim::components::DriveCoord::cell(19, 17, 0)
    );
    for (x, y) in [(20, 15), (18, 14)] {
        let batch: Vec<_> = actors
            .iter()
            .map(|&actor| {
                CommandEnvelope::synchronized(
                    encode_planning_order_record(
                        &sim.substrate.entities,
                        &sim.session,
                        &sim.houses,
                        owner,
                        &Command::Move {
                            entity_id: actor,
                            target_rx: x,
                            target_ry: y,
                        },
                        None,
                    )
                    .unwrap(),
                    0,
                )
            })
            .collect();
        sim.apply_due_commands(&batch, &rules, 0, &mut Default::default());
    }
    let graph = planning_draw_graph(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        &sim.planning,
        owner,
        None,
        None,
    );
    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.nodes[1].incoming.len(), 1);
    assert_eq!(graph.nodes[2].incoming.len(), 1);
    assert!(
        graph
            .actors
            .iter()
            .all(|actor| actor.connection.as_ref().unwrap().target == graph.nodes[0].coord)
    );

    sim.session.set_binary_frame_for_test(4);
    let commit = encode_plan_commit_record(&sim.session, &sim.houses, owner).unwrap();
    let command = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &commit,
        0,
    )
    .unwrap();
    assert!(sim.apply_command("Americans", &command.payload, Some(&rules)));

    publish_planning_commands(
        &sim.session,
        &mut sim.pending_commands,
        &sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        &mut sim.planning,
    );
    let due = take_frame_commands_for_test(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &mut sim.pending_commands,
        &mut sim.local_commands,
        &sim.dispatch_reserved_slots,
        &mut sim.frame_command_admissions,
        *sim.replaying_recorded_commands,
    );
    sim.session.set_binary_frame_for_test(5);
    sim.apply_due_commands(&due, &rules, 2, &mut Default::default());
    for actor in actors {
        let entity = sim.entities().get(actor).unwrap();
        assert_eq!(
            entity.navigation.nav_com_aux(),
            Some(crate::sim::components::NavTargetRef::cell(19, 17))
        );
        assert!(entity.navigation.nav_com().is_some());
    }
}
