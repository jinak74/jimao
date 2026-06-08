use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::components::{DriveCoord, TrackProgress};
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::PerCellReason;
use crate::sim::movement::facing_class::FacingClass;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::pathfinding::PathGrid;
use crate::sim::snapshot::GameSnapshot;
use crate::util::save_codec;
use serde_json::{Value, json};

fn integer(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("signed corpus integer")).unwrap()
}

fn bit(value: &Value) -> bool {
    match integer(value) {
        0 => false,
        1 => true,
        other => panic!("non-boolean native byte {other}"),
    }
}

fn family(input: &Value) -> LocomotorKind {
    match input["family"].as_str().unwrap() {
        "drive" => LocomotorKind::Drive,
        "ship" => LocomotorKind::Ship,
        other => panic!("unexpected native family {other}"),
    }
}

fn retained(entity: &GameEntity, kind: LocomotorKind) -> (bool, bool, TrackProgress) {
    match kind {
        LocomotorKind::Drive => {
            let state = entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .unwrap();
            (state.track_valid(), state.turn_latched(), state.track())
        }
        LocomotorKind::Ship => {
            let state = entity
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .unwrap();
            (state.track_valid(), state.turn_latched(), state.track())
        }
        _ => unreachable!(),
    }
}

fn set_retained(
    entity: &mut GameEntity,
    kind: LocomotorKind,
    valid: bool,
    latch: bool,
    track: TrackProgress,
) {
    match kind {
        LocomotorKind::Drive => {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.store_track_valid(
                crate::sim::movement::track_process::TrackFamily::Drive,
                valid
            ));
            assert!(state.store_track_turn_latched(
                crate::sim::movement::track_process::TrackFamily::Drive,
                latch
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Drive,
                track
            ));
        }
        LocomotorKind::Ship => {
            let state = entity.locomotor.as_mut().unwrap();
            assert!(state.store_track_valid(
                crate::sim::movement::track_process::TrackFamily::Ship,
                valid
            ));
            assert!(state.store_track_turn_latched(
                crate::sim::movement::track_process::TrackFamily::Ship,
                latch
            ));
            assert!(state.store_track_progress(
                crate::sim::movement::track_process::TrackFamily::Ship,
                track
            ));
        }
        _ => unreachable!(),
    }
}

fn fixture(kind: LocomotorKind) -> Simulation {
    let mut sim = Simulation::with_seed(0);
    let mut entity = GameEntity::test_default(1, "TURN", "Americans", 8, 8);
    entity.set_type_ref_for_test(sim.intern("TURN"));
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.lifecycle.set_object_alive_for_test(true);
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(true);
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    match kind {
        LocomotorKind::Drive => assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(DriveLocomotionRuntime::default()))
        ),
        LocomotorKind::Ship => assert!(
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .install_ship_state_for_test(Some(ShipLocomotionRuntime::default()))
        ),
        _ => unreachable!(),
    }
    sim.substrate.entities.insert(entity);
    *sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
    sim
}

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TURN\n[TURN]\nTurret=yes\nSpeed=0\nAccelerates=no\n",
    ))
    .unwrap()
}

fn event<'a>(case: &'a Value, name: &str) -> Option<&'a Value> {
    case["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["event"] == name)
}

fn setup_turn(sim: &mut Simulation, kind: LocomotorKind, live: bool, latch: bool, active: bool) {
    sim.session
        .set_binary_frame_for_test(if live { 101 } else { 132 });
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    let mut facing = FacingClass::new(0, 1);
    facing.set(0x2000, 100);
    assert_eq!(facing.is_rotating(sim.session.binary_frame()), live);
    entity.body_facing = facing;
    set_retained(
        entity,
        kind,
        active,
        latch,
        TrackProgress::for_test(
            if active { 0 } else { -1 },
            0,
            false,
            if active { 0 } else { 4 },
        ),
    );
    if active {
        let head = Some(DriveCoord {
            x: 8 * 256 + 128,
            y: 7 * 256 + 128,
            z: 0,
        });
        match kind {
            LocomotorKind::Drive => assert!(entity.locomotor.as_mut().unwrap().store_track_head(
                crate::sim::movement::track_process::TrackFamily::Drive,
                head
            )),
            LocomotorKind::Ship => assert!(
                entity
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .store_track_head(crate::sim::movement::track_process::TrackFamily::Ship, head)
            ),
            _ => unreachable!(),
        }
    }
}

#[test]
fn actual_ground_process_samples_disagreement_and_active_tracks_bypass_it() {
    let rules = rules();
    let grid = PathGrid::new(20, 20);
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for live in [false, true] {
            for active in [false, true] {
                let mut sim = fixture(kind);
                setup_turn(&mut sim, kind, live, !live, active);
                let position = super::super::ground_pose::position_world_coord(
                    &sim.substrate.entities.get(1).unwrap().position,
                );
                let stats = sim
                    .process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
                    .unwrap();
                let entity = sim.substrate.entities.get(1).unwrap();
                let (valid, latch, track) = retained(entity, kind);
                assert_eq!(
                    latch,
                    if active { !live } else { live },
                    "{kind:?} live={live} active={active}"
                );
                assert_eq!(valid, active);
                assert_eq!(
                    super::super::ground_pose::position_world_coord(&entity.position),
                    position
                );
                assert_eq!(track.residual(), if active { 0 } else { 4 });
                assert_eq!(track.cursor(), 0);
                assert_eq!(stats.movers_total, u32::from(active));
            }
        }
    }
}

#[test]
fn actual_turn_completion_reason_zero_does_not_promote_queued_mission() {
    let rules = rules();
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut sim = fixture(kind);
        setup_turn(&mut sim, kind, false, true, false);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .mission
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(MissionType::Move),
                suspended: MissionId::NONE,
                queued: MissionId::from_known(MissionType::Unload),
                movement_bypass_latch: 0,
                handler_state: 4,
                mission_start_frame: 3,
                ai_counter: 11,
                dispatch_timer: MissionDispatchTimer::from_raw(3, 90),
            });
        let before = sim.substrate.entities.get(1).unwrap().mission.clone();
        sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
            .unwrap();
        assert!(!retained(sim.substrate.entities.get(1).unwrap(), kind).1);
        assert_eq!(sim.substrate.entities.get(1).unwrap().mission, before);

        sim.unit_per_cell_process(
            1,
            PerCellReason::Arrival,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let mission = sim.substrate.entities.get(1).unwrap().mission.clone();
        assert_eq!(mission.current().known(), Some(MissionType::Unload));
        assert_eq!(mission.queued(), MissionId::NONE);
        assert_eq!(mission.handler_state(), 0);
        assert_eq!(mission.ai_counter(), 0);
    }
}

#[test]
fn actual_process_exact_destination_bypasses_sampler_for_guard_but_not_move() {
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for mission in [MissionType::Guard, MissionType::Move] {
            let mut sim = fixture(kind);
            setup_turn(&mut sim, kind, true, false, false);
            let entity = sim.substrate.entities.get_mut(1).unwrap();
            let destination = Some(super::super::ground_pose::position_world_coord(
                &entity.position,
            ));
            match kind {
                LocomotorKind::Drive => {
                    assert!(entity.locomotor.as_mut().unwrap().store_track_destination(
                        crate::sim::movement::track_process::TrackFamily::Drive,
                        destination
                    ))
                }
                LocomotorKind::Ship => {
                    assert!(entity.locomotor.as_mut().unwrap().store_track_destination(
                        crate::sim::movement::track_process::TrackFamily::Ship,
                        destination
                    ))
                }
                _ => unreachable!(),
            }
            entity.mission.apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(mission),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::from_raw(0, 0),
            });
            sim.process_ground_locomotor_for_test(1, None, None, None)
                .unwrap();
            assert_eq!(
                retained(sim.substrate.entities.get(1).unwrap(), kind).1,
                mission == MissionType::Move,
                "{kind:?} {mission:?}"
            );
        }
    }
}

#[test]
fn both_family_latches_survive_serde_snapshot_and_change_current_hash() {
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut sim = fixture(kind);
        setup_turn(&mut sim, kind, false, false, false);
        let unlatched_hash = sim.state_hash();
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        let (valid, _, track) = retained(entity, kind);
        set_retained(entity, kind, valid, true, track);
        match kind {
            LocomotorKind::Drive => {
                let state = entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .unwrap();
                let restored: DriveLocomotionRuntime =
                    save_codec::deserialize(&save_codec::serialize(state).unwrap()).unwrap();
                assert_eq!(&restored, state);
            }
            LocomotorKind::Ship => {
                let state = entity
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_ship_runtime())
                    .and_then(|r| r.retained())
                    .unwrap();
                let restored: ShipLocomotionRuntime =
                    save_codec::deserialize(&save_codec::serialize(state).unwrap()).unwrap();
                assert_eq!(&restored, state);
            }
            _ => unreachable!(),
        }
        let latched_hash = sim.state_hash();
        assert_ne!(
            latched_hash, unlatched_hash,
            "{kind:?} latch is deterministic state"
        );
        let bytes = GameSnapshot::save(&sim, 1, 2, "turn latch", 3);
        let restored = GameSnapshot::load(&bytes).unwrap().sim;
        let before = sim.substrate.entities.get(1).unwrap();
        let after = restored.substrate.entities.get(1).unwrap();
        assert_eq!(
            after
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .cloned(),
            before
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .cloned()
        );
        assert_eq!(
            after
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .cloned(),
            before
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_ship_runtime())
                .and_then(|r| r.retained())
                .cloned()
        );
        assert_eq!(after.body_facing, before.body_facing);
        assert_eq!(restored.state_hash(), latched_hash);
    }
}

#[test]
fn actual_entry_turn_gate_precedes_speed_and_points_for_both_families() {
    use crate::util::fixed_math::SimFixed;
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for turret in [false, true] {
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[VehicleTypes]\n0=TURN\n[TURN]\nTurret={}\nSpeed=6\nAccelerates=no\n",
                if turret { "yes" } else { "no" }
            )))
            .unwrap();
            let mut sim = fixture(kind);
            setup_turn(&mut sim, kind, false, true, true);
            let entity = sim.substrate.entities.get_mut(1).unwrap();
            entity.mover_facts.set_drive_accelerates_for_test(false);
            entity.foot_speed.set_speed_fraction(SimFixed::lit("0.25"));
            let (valid, latch, mut track) = retained(entity, kind);
            track.set_residual(17);
            set_retained(entity, kind, valid, latch, track);
            match kind {
                LocomotorKind::Drive => {
                    assert!(
                        entity
                            .locomotor
                            .as_mut()
                            .unwrap()
                            .store_track_target_fraction(
                                crate::sim::movement::track_process::TrackFamily::Drive,
                                SimFixed::ONE
                            )
                    )
                }
                LocomotorKind::Ship => {
                    assert!(
                        entity
                            .locomotor
                            .as_mut()
                            .unwrap()
                            .store_track_target_fraction(
                                crate::sim::movement::track_process::TrackFamily::Ship,
                                SimFixed::ONE
                            )
                    )
                }
                _ => unreachable!(),
            }
            let before = super::super::ground_pose::position_world_coord(&entity.position);
            sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
                .unwrap();
            let entity = sim.substrate.entities.get(1).unwrap();
            let (_, latch, track) = retained(entity, kind);
            assert!(
                latch,
                "active Process must not sample the expired live timer"
            );
            if turret {
                assert_eq!(entity.foot_speed.applied_fraction(), SimFixed::ONE);
                assert!(track.cursor() > 0, "admitted prefix must reach paid points");
            } else {
                assert_eq!(entity.foot_speed.applied_fraction(), SimFixed::lit("0.25"));
                assert_eq!((track.cursor(), track.residual()), (0, 0));
                assert_eq!(
                    super::super::ground_pose::position_world_coord(&entity.position),
                    before
                );
            }
        }
    }
}

#[test]
fn live_rotation_returns_before_fresh_selection_with_a_queued_path_and_no_display_target() {
    use crate::sim::components::FootPathQueue;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TURN\n[TURN]\nSpeed=6\nAccelerates=no\n",
    ))
    .unwrap();
    let grid = PathGrid::new(20, 20);
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let mut sim = fixture(kind);
        setup_turn(&mut sim, kind, true, false, false);
        let cells = (0..20)
            .flat_map(|ry| {
                (0..20).map(move |rx| {
                    let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
                    if (rx, ry) == (8, 8) {
                        cell.slope_type = 5;
                    }
                    cell
                })
            })
            .collect();
        *sim.resolved_terrain =
            Some(crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(20, 20, cells));
        assert_eq!(
            sim.resolved_terrain
                .as_ref()
                .unwrap()
                .cell(8, 8)
                .unwrap()
                .slope_type,
            5
        );
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .active_slope_transition_mut()
            .unwrap()
            .snap(2, 100);
        entity.mover_facts.set_drive_accelerates_for_test(false);
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(8, 7)));
        entity
            .navigation
            .set_path_replay_for_test(FootPathQueue::for_test(vec![0, 0], 0, Some((8, 8))));
        let before_position = super::super::ground_pose::position_world_coord(&entity.position);
        let before_facing = serde_json::to_value(entity.body_facing).unwrap();
        let before_queue = entity.navigation.path_replay().clone();
        let before_track = retained(entity, kind).2;
        let stats = sim
            .process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            stats.movers_total, 0,
            "{kind:?}: no movement preparation during live turn"
        );
        assert_eq!(
            super::super::ground_pose::position_world_coord(&entity.position),
            before_position
        );
        assert_eq!(
            serde_json::to_value(entity.body_facing).unwrap(),
            before_facing
        );
        assert_eq!(entity.navigation.path_replay().clone(), before_queue);
        assert_eq!(retained(entity, kind), (false, true, before_track));
        assert_eq!(
            super::super::slope_transition::state_for_entity(entity)
                .unwrap()
                .hash_fields(),
            (2, 5, 101, 3),
            "{kind:?}: slope prelude must run before the live-turn return"
        );
        sim.session.set_binary_frame_for_test(102);
        sim.process_ground_locomotor_for_test(1, Some(&rules), Some(&grid), None)
            .unwrap();
        let slope = super::super::slope_transition::state_for_entity(
            sim.substrate.entities.get(1).unwrap(),
        )
        .unwrap();
        assert_eq!(slope.hash_fields(), (2, 5, 101, 3));
        assert_eq!(
            slope.remaining(102),
            2,
            "equal slope must not restart its timer"
        );
    }
}

#[test]
fn actual_turn_and_arrival_crush_use_binary_frame_for_both_shield_kinds() {
    use crate::map::entities::EntityCategory;
    use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
    use crate::util::fixed_math::SimFixed;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TURN\n[TURN]\nSpeed=6\nAccelerates=no\n[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nCrushable=yes\n",
    )).unwrap();
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        for reason in [PerCellReason::TurnComplete, PerCellReason::Arrival] {
            for shield in [InvulnKind::IronCurtain, InvulnKind::ForceShield] {
                for (tick, frame) in [(0, 100), (100, 130)] {
                    let mut sim = fixture(kind);
                    sim.session.set_tick_for_test(tick);
                    sim.session.set_binary_frame_for_test(frame);
                    let crusher = sim.substrate.entities.get_mut(1).unwrap();
                    crusher.mover_facts.set_regular_crusher_for_test(true);
                    crusher.mover_facts.set_drive_accelerates_for_test(false);
                    let position = crusher.position;
                    let current = super::super::ground_pose::position_world_coord(&position);
                    let arrival = reason == PerCellReason::Arrival;
                    set_retained(crusher, kind, arrival, !arrival, {
                        let mut value = TrackProgress::default();
                        value.set_turn_index(if arrival { 0 } else { -1 });
                        value.set_cursor(if arrival {
                            super::super::drive_track::raw_track_points(1).len() as i32
                        } else {
                            0
                        });
                        value
                    });
                    if arrival {
                        match kind {
                            LocomotorKind::Drive => {
                                let state = crusher.locomotor.as_mut().unwrap();
                                assert!(state.store_track_head(
                                    crate::sim::movement::track_process::TrackFamily::Drive,
                                    Some(current)
                                ));
                                assert!(state.store_track_target_fraction(
                                    crate::sim::movement::track_process::TrackFamily::Drive,
                                    SimFixed::ONE
                                ));
                            }
                            LocomotorKind::Ship => {
                                let state = crusher.locomotor.as_mut().unwrap();
                                assert!(state.store_track_head(
                                    crate::sim::movement::track_process::TrackFamily::Ship,
                                    Some(current)
                                ));
                                assert!(state.store_track_target_fraction(
                                    crate::sim::movement::track_process::TrackFamily::Ship,
                                    SimFixed::ONE
                                ));
                            }
                            _ => unreachable!(),
                        }
                    }
                    for (id, age) in [(2, 10), (3, 40)] {
                        let mut victim = GameEntity::test_default(id, "E1", "Soviets", 8, 8);
                        victim.set_type_ref_for_test(sim.intern("E1"));
                        victim.set_owner_for_test(sim.intern("Soviets"));
                        victim.set_category_for_test(EntityCategory::Infantry);
                        victim.mission_leaf =
                            crate::sim::mission::leaf::MissionLeafState::for_entity_category(
                                EntityCategory::Infantry,
                            );
                        victim.set_is_voxel_for_test(false);
                        victim.set_sub_cell(Some(0));
                        victim.position = position;
                        victim.seldom.crushable_facts.set_crushable_for_test(true);
                        victim.lifecycle.set_object_alive_for_test(true);
                        victim.lifecycle.set_in_limbo_for_test(false);
                        victim.lifecycle.set_cell_marked_for_test(true);
                        victim.invulnerability = Some(InvulnerabilityState::new(
                            crate::sim::timer::CdTimer::started((frame - age) as i32, 30),
                            shield,
                        ));
                        sim.substrate.entities.insert(victim);
                    }
                    *sim.substrate.occupancy =
                        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
                    sim.process_ground_locomotor_for_test(1, Some(&rules), None, None)
                        .unwrap();
                    let context =
                        format!("{kind:?} {reason:?} {shield:?} tick={tick} frame={frame}");
                    assert!(
                        sim.substrate
                            .entities
                            .get(2)
                            .unwrap()
                            .lifecycle
                            .object_alive(),
                        "protected: {context}"
                    );
                    assert!(
                        !sim.substrate
                            .entities
                            .get(3)
                            .unwrap()
                            .lifecycle
                            .object_alive(),
                        "expired: {context}"
                    );
                    assert!(
                        !sim.substrate.pending_delete.contains_object(&2),
                        "{context}"
                    );
                    assert!(
                        sim.substrate.pending_delete.contains_object(&3),
                        "{context}"
                    );
                }
            }
        }
    }
}
