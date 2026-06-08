use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::command::Command;
use crate::sim::components::DriveCoord;
use crate::sim::movement;
use crate::sim::movement::DriveLocomotionRuntime;
use crate::sim::movement::locomotion::LocomotorRuntimePayload;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::track_host::force_track;
use crate::sim::movement::track_process::TrackFamily;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

fn fixture() -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=CMIN\n[CMIN]\nStrength=400\nSpeed=4\n\
         Harvester=yes\nTeleporter=yes\nMovementZone=Normal\n\
         Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n0=GAREFN\n[GAREFN]\nStrength=900\nDockUnload=yes\n",
    ))
    .expect("CMIN fixture rules");
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    let type_id = sim.interner.intern("CMIN");
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        1,
        8,
        8,
        0,
        0,
        owner,
        Health::new(400),
        type_id,
        EntityCategory::Unit,
        0,
        5,
        true,
    );
    entity.locomotor = Some(LocomotorState::from_object_type(
        rules.object("CMIN").expect("CMIN type"),
        0,
    ));
    entity.lifecycle.set_in_limbo_for_test(false);
    sim.substrate.entities.insert(entity);
    (sim, rules)
}

fn replay_fixture() -> crate::sim::components::FootPathQueue {
    crate::sim::components::FootPathQueue::for_test(vec![2, 8, 7], 1, Some((-17, 301)))
}

fn supply_drive_state(entity: &mut GameEntity) {
    entity.navigation.set_path_replay_for_test(replay_fixture());
    entity.foot_speed.set_speed_fraction(SimFixed::lit("0.5"));
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()

                    .with_head_to_for_test(Some(DriveCoord::cell(8, 8, 731)))
                    .with_track_for_test({
                        let mut value = crate::sim::components::TrackProgress::default();
                        value.set_turn_index(1);
                        value.set_cursor(3);
                        value.set_residual(971);
                        value
                    })
            ))
    );
}

fn activate_drive(entity: &mut GameEntity) {
    assert!(begin_drive_for_teleporter(entity, 19));
    supply_drive_state(entity);
}

fn owned_state(entity: &GameEntity) -> serde_json::Value {
    serde_json::to_value((
        &entity.locomotor,
        entity.navigation.path_replay(),
        &entity.foot_speed,
    ))
    .expect("serialized complete locomotor and Foot state")
}

fn assert_retired(entity: &GameEntity) {
    let locomotor = entity.locomotor.as_ref().expect("restored locomotor");
    assert_eq!(locomotor.active_kind(), LocomotorKind::Teleport);
    assert!(locomotor.piggyback().is_none());
    assert!(!locomotor.has_track_state(TrackFamily::Drive));
}

fn destination(sim: &mut Simulation, rules: &RuleSet, dock_contact: bool) -> bool {
    if dock_contact {
        let owner = sim.interner.intern("Americans");
        let type_id = sim.interner.intern("GAREFN");
        sim.substrate
            .entities
            .insert(GameEntity::new_at_frame_zero_for_test(
                2,
                3,
                3,
                0,
                0,
                owner,
                Health::new(900),
                type_id,
                EntityCategory::Structure,
                0,
                5,
                false,
            ));
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 2);
    }
    sim.set_unit_destination(
        1,
        crate::sim::components::NavTargetRef::cell(12, 8),
        rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    )
}

#[test]
fn dock_pad_destination_retires_drive_before_teleport_move_to() {
    let (mut sim, rules) = fixture();
    activate_drive(sim.substrate.entities.get_mut(1).unwrap());

    crate::sim::arena_fixture::supply_native_map(&mut sim);

    assert!(destination(&mut sim, &rules, true));

    let entity = sim.substrate.entities.get(1).unwrap();
    assert_retired(entity);
    assert!(entity.teleport_state().is_some());
}

#[test]
fn foot_ai_restore_retires_same_drive_fields_as_direct_destination() {
    let (mut sim, _) = fixture();
    activate_drive(sim.substrate.entities.get_mut(1).unwrap());

    assert!(try_end_piggyback(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        1,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));
    assert_retired(sim.substrate.entities.get(1).unwrap());
    assert!(!try_end_piggyback(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        1,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));
}

#[test]
fn refused_restore_keeps_live_head_and_forced_segment() {
    for forced in [false, true] {
        let (mut sim, rules) = fixture();
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        activate_drive(entity);

        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_head(TrackFamily::Drive, Some(DriveCoord::cell(9, 8, 731)));
        if forced {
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
                DriveCoord::cell(9, 8, 731),
                crate::rules::ruleset::RuleSet::empty_for_test(),
                None
            ));
        }

        assert!(destination(&mut sim, &rules, true));
        assert!(!try_end_piggyback(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            crate::rules::ruleset::RuleSet::empty_for_test()
        ));
        let entity = sim.substrate.entities.get(1).unwrap();
        let locomotor = entity.locomotor.as_ref().unwrap();
        assert_eq!(locomotor.active_kind(), LocomotorKind::Drive);
        assert!(locomotor.piggyback().is_some());
        let loco = entity.locomotor.as_ref().unwrap();
        assert_eq!(
            loco.track_head(TrackFamily::Drive),
            Some(DriveCoord::cell(9, 8, 731))
        );
        assert_eq!(
            loco.track_destination(TrackFamily::Drive),
            None,
            "Stop_Moving, no Move_To"
        );
        assert_eq!(
            entity.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::cell(12, 8))
        );
        assert!(entity.seldom.setter_force_reassign.is_raised());
        assert_eq!(
            entity.mission.current(),
            crate::sim::mission::MissionId::NONE
        );
        assert_eq!(
            entity.mission.queued(),
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter)
        );
        assert!(entity.teleport_state().is_none());
    }
}

#[test]
fn out_of_contact_destination_installs_fresh_drive_without_previous_instance_state() {
    let (mut sim, rules) = fixture();
    let entity = sim.substrate.entities.get_mut(1).unwrap();

    activate_drive(entity);
    let loco = entity.locomotor.as_mut().unwrap();
    let mut track = loco.track_progress(TrackFamily::Drive).unwrap();
    track.set_turn_index(0x47);
    loco.store_track_progress(TrackFamily::Drive, track);
    assert!(try_end_piggyback(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        1,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));

    assert!(destination(&mut sim, &rules, false));

    let entity = sim.substrate.entities.get(1).unwrap();
    let locomotor = entity.locomotor.as_ref().unwrap();
    assert_eq!(locomotor.active_kind(), LocomotorKind::Drive);
    assert_eq!(locomotor.effective_kind(), LocomotorKind::Teleport);
    assert!(crate::sim::movement::motion_query::is_moving(&entity) == Some(true));
    assert_eq!(
        locomotor
            .track_progress(TrackFamily::Drive)
            .unwrap()
            .residual(),
        0
    );
    assert_eq!(entity.foot_speed.applied_fraction(), SimFixed::lit("0.5"));
}

#[test]
fn reusing_active_drive_keeps_complete_instance_including_forced_track() {
    let (mut sim, _) = fixture();
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    activate_drive(entity);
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
        DriveCoord::cell(9, 8, 731),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    let before = owned_state(entity);

    assert!(begin_drive_for_teleporter(entity, 900));
    assert_eq!(owned_state(entity), before);
}

fn chain(entity: &GameEntity) -> Vec<LocomotorKind> {
    let mut kinds = Vec::new();
    let mut at = entity.locomotor.as_ref();
    while let Some(locomotor) = at {
        kinds.push(locomotor.active_kind());
        at = locomotor.piggyback().as_deref();
    }
    kinds
}

#[test]
fn teleporter_drive_ends_what_may_end_and_begins_over_the_rest() {
    use LocomotorKind::{Drive, Teleport};
    for mid_warp in [false, true] {
        let (mut sim, _) = fixture();
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        activate_drive(entity);
        let driving = entity.locomotor.clone();
        let locomotor = entity.locomotor.as_mut().unwrap();
        assert!(locomotor.begin_piggyback(Teleport, 20));
        if mid_warp {
            let warp = movement::teleport_movement::ChronoWarp::new(DriveCoord::cell(12, 8, 0), 20);
            let locomotor = entity.locomotor.as_mut().unwrap();
            locomotor.teleport_runtime_mut().unwrap().arm_chrono(warp);
        }
        let warp_teleport = entity.locomotor.clone();

        assert!(begin_drive_for_teleporter(entity, 21));
        let locomotor = entity.locomotor.as_ref().unwrap();
        if mid_warp {
            assert_eq!(chain(entity), [Drive, Teleport, Drive, Teleport]);
            assert_eq!(locomotor.piggyback().as_deref(), warp_teleport.as_ref());
        } else {
            assert_eq!(chain(entity), [Drive, Drive, Teleport]);
            assert_eq!(locomotor.piggyback().as_deref(), driving.as_ref());
        }
    }
}

#[test]
fn refused_installation_and_absent_stash_preserve_instance_and_foot_state() {
    for state in [
        None,
        Some(LocomotorState::for_test_kind(LocomotorKind::Drive)),
    ] {
        let (mut sim, _) = fixture();
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.locomotor = state;
        if entity.locomotor.is_some() {
            supply_drive_state(entity);
        } else {
            entity.navigation.set_path_replay_for_test(replay_fixture());
            entity.foot_speed.set_speed_fraction(SimFixed::lit("0.5"));
        }
        let before = owned_state(entity);

        assert!(!begin_drive_for_teleporter(entity, 37));
        assert!(!try_end_piggyback(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            crate::rules::ruleset::RuleSet::empty_for_test()
        ));
        assert!(!end_admitted_piggyback(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            crate::rules::ruleset::RuleSet::empty_for_test()
        ));
        assert_eq!(owned_state(sim.substrate.entities.get(1).unwrap()), before);
    }
}

#[test]
fn stop_command_leaves_the_drive_to_the_foot_ai_tail() {
    let (mut sim, rules) = fixture();
    activate_drive(sim.substrate.entities.get_mut(1).unwrap());
    assert!(sim.apply_command("Americans", &Command::Stop { entity_id: 1 }, Some(&rules)));
    let locomotor = sim.substrate.entities.get(1).unwrap().locomotor.as_ref();
    assert_eq!(locomotor.unwrap().active_kind(), LocomotorKind::Drive);

    sim.process_ground_locomotor_stats_for_test(1, Some(&rules), None)
        .expect("object pass");
    assert_retired(sim.substrate.entities.get(1).unwrap());
}

#[test]
fn refused_miner_order_leaves_teleport_payload_untouched() {
    for retired_drive in [false, true] {
        let (mut sim, rules) = fixture();
        if retired_drive {
            activate_drive(sim.substrate.entities.get_mut(1).unwrap());
            assert!(try_end_piggyback(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                1,
                crate::rules::ruleset::RuleSet::empty_for_test()
            ));
        }
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        let mut path_runtime = crate::sim::components::FootPathRuntime::at_frame(0);
        path_runtime.set_movement_timer_for_test(crate::sim::timer::CdTimer::from_raw(-1, -7));
        path_runtime
            .set_blocked_timer_for_test(crate::sim::timer::CdTimer::from_raw(i32::MAX - 2, 31));
        path_runtime.set_path_blocked_for_test(true);
        path_runtime.set_retries_left_for_test(u32::MAX);
        entity.navigation.set_path_runtime_for_test(path_runtime);
        entity.death.set_dying_for_test(true);
        let before = owned_state(entity);
        let mut grid = PathGrid::test_all_blocked(16, 16);
        grid.set_blocked(8, 8, false);
        grid.set_blocked(12, 8, false);
        *sim.path_grid = Some(std::sync::Arc::new(grid));

        crate::sim::miner::miner_system::assign_miner_cell_destination(
            &mut sim,
            &rules,
            1,
            (12, 8),
            &mut crate::sim::world::FrameEffects::default(),
        );

        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(owned_state(entity), before);
        assert_eq!(entity.navigation.path_runtime().clone(), path_runtime);
        assert!(matches!(
            entity.locomotor.as_ref().unwrap().runtime_payload(),
            LocomotorRuntimePayload::Teleport(_)
        ));
        assert!(crate::sim::movement::motion_query::is_moving(&entity) != Some(true));
    }
}

#[test]
fn foot_queue_survives_drive_retirement_construction_and_reuse() {
    let (mut sim, _) = fixture();
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    activate_drive(entity);
    assert!(entity.foot_speed.accept_speed_crate(
        crate::util::native_x87::NativeF64Bits::from_bits(1.2_f64.to_bits())
    ));
    let queue = entity.navigation.path_replay().clone();
    let speed = entity.foot_speed.clone();
    assert!(try_end_piggyback(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        1,
        crate::rules::ruleset::RuleSet::empty_for_test()
    ));
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    assert_retired(entity);
    assert_eq!(entity.navigation.path_replay().clone(), queue);
    assert_eq!(entity.foot_speed, speed);
    assert!(begin_drive_for_teleporter(entity, 51));
    assert_eq!(entity.navigation.path_replay().clone(), queue);
    assert_eq!(entity.foot_speed, speed);
    assert!(begin_drive_for_teleporter(entity, 52));
    assert_eq!(entity.navigation.path_replay().clone(), queue);
    assert_eq!(entity.foot_speed, speed);
}

#[test]
fn foot_speed_without_class_payload_roundtrips_and_hashes_each_field() {
    let (mut sim, _) = fixture();

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let mut expected = crate::sim::components::FootSpeedState::default();
    expected.set_speed_fraction(SimFixed::lit("0.625"));
    assert!(
        expected.accept_speed_crate(crate::util::native_x87::NativeF64Bits::from_bits(
            1.2_f64.to_bits()
        ))
    );
    sim.substrate.entities.get_mut(1).unwrap().foot_speed = expected.clone();
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "foot_speed", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    let entity = loaded.substrate.entities.get(1).unwrap();
    assert!(
        !entity
            .locomotor
            .as_ref()
            .unwrap()
            .has_track_state(TrackFamily::Drive)
    );
    assert!(
        !entity
            .locomotor
            .as_ref()
            .unwrap()
            .has_track_state(TrackFamily::Ship)
    );
    assert_eq!(entity.foot_speed, expected);
    assert_eq!(loaded.state_hash(), sim.state_hash());
    let original = loaded.state_hash();
    for field in 0..2 {
        let speed = &mut loaded.substrate.entities.get_mut(1).unwrap().foot_speed;
        *speed = expected.clone();
        if field == 0 {
            speed.set_speed_fraction(speed.applied_fraction() + SimFixed::lit("0.125"));
        } else {
            *speed = Default::default();
            speed.set_speed_fraction(expected.applied_fraction());
            assert!(
                speed.accept_speed_crate(crate::util::native_x87::NativeF64Bits::from_bits(
                    1.3_f64.to_bits()
                ))
            );
        }
        assert_ne!(loaded.state_hash(), original, "Foot speed field {field}");
    }
}

#[test]
fn foot_stop_preserves_queue() {
    let (mut sim, _) = fixture();
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    activate_drive(entity);
    entity
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(12, 8)));
    entity.navigation.stop_moving();
    assert_eq!(entity.navigation.path_replay().clone(), replay_fixture());
}

#[test]
fn foot_queue_without_class_payload_roundtrips_and_hashes_each_field() {
    let (mut sim, _) = fixture();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .navigation
        .set_path_replay_for_test(replay_fixture());
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "foot_queue", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    let entity = loaded.substrate.entities.get(1).unwrap();
    assert!(
        !entity
            .locomotor
            .as_ref()
            .unwrap()
            .has_track_state(TrackFamily::Drive)
    );
    assert!(
        !entity
            .locomotor
            .as_ref()
            .unwrap()
            .has_track_state(TrackFamily::Ship)
    );
    assert_eq!(entity.navigation.path_replay().clone(), replay_fixture());
    let original_hash = loaded.state_hash();
    for field in 0..3 {
        let queue = loaded
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .navigation
            .path_replay_mut();
        *queue = replay_fixture();
        match field {
            0 => queue.set_direction_for_test(1, 6),
            1 => queue.set_cursor_for_test(2),
            _ => queue.set_reference_cell_for_test(Some((-18, 301))),
        }
        assert_ne!(
            loaded.state_hash(),
            original_hash,
            "Foot queue field {field}"
        );
    }
}

#[test]
fn drive_end_uses_native_gates_and_preserves_owner_state() {
    for denied in [0, 1, 2, 3] {
        let (mut sim, _) = fixture();
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        activate_drive(entity);
        match denied {
            1 => {
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .store_drive_end_permission(false);
            }
            2 => entity.lift.set_swap_active_for_test(true),
            3 => {
                entity.locomotor.as_mut().unwrap().store_track_destination(
                    TrackFamily::Drive,
                    Some(DriveCoord { x: 0, y: 0, z: 1 }),
                );
            }
            _ => {}
        }
        let before = owned_state(entity);
        let speed = entity.foot_speed.clone();
        assert_eq!(
            try_end_piggyback(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                1,
                crate::rules::ruleset::RuleSet::empty_for_test()
            ),
            denied == 0
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(entity.foot_speed, speed);
        if denied != 0 {
            assert_eq!(owned_state(entity), before);
        } else {
            assert_retired(entity);
        }
    }
}

#[test]
fn drive_end_denial_flags_survive_save_and_block_generic_restore() {
    use crate::sim::snapshot::GameSnapshot;
    for permission in [false, true] {
        let (mut sim, _) = fixture();

        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        activate_drive(entity);
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_drive_end_permission(permission);
        entity.lift.set_swap_active_for_test(permission);
        let bytes = GameSnapshot::save(&sim, 0, 0, "drive_end_gate", 0);
        let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
        assert_eq!(loaded.state_hash(), sim.state_hash());
        assert!(!try_end_piggyback(
            &loaded.substrate.occupancy,
            &mut loaded.substrate.entities,
            &loaded.interner,
            &loaded.houses,
            loaded.resolved_terrain.as_ref(),
            loaded.session.binary_frame(),
            1,
            crate::rules::ruleset::RuleSet::empty_for_test()
        ));
        let before = loaded.state_hash();
        let entity = loaded.substrate.entities.get_mut(1).unwrap();
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_drive_end_permission(true);
        entity.lift.set_swap_active_for_test(false);
        assert_ne!(loaded.state_hash(), before);
        assert!(try_end_piggyback(
            &loaded.substrate.occupancy,
            &mut loaded.substrate.entities,
            &loaded.interner,
            &loaded.houses,
            loaded.resolved_terrain.as_ref(),
            loaded.session.binary_frame(),
            1,
            crate::rules::ruleset::RuleSet::empty_for_test()
        ));
    }
}

fn non_accelerating_prefix() -> super::super::drive_locomotion::TrackSpeedPrefix {
    super::super::drive_locomotion::TrackSpeedPrefix {
        accelerates: false,
        unit_passive: false,
        selector: 0,
        raw_type_speed: 1,
        accel: NativeF64Bits::POSITIVE_ZERO,
        decel: NativeF64Bits::POSITIVE_ZERO,
        slowdown_distance: 0,
        sinking: false,
        crush_slowdown: false,
    }
}
