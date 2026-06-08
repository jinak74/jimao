use super::*;
use crate::map::entities::{EntityCategory, MapEntity};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::mission::{MissionId, MissionType};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::movement::current_speed_for_test;
use crate::sim::replay::{ReplayHeader, ReplayLog, ReplayRunner};
use crate::sim::world::sim_frame_upkeep::hash_state_every;

fn slice6_rules() -> RuleSet {

    let ini: IniFile = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n\n\
         [VehicleTypes]\n0=MTNK\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n0=GACNST\n\n\
         [E1]\nImage=GI\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=M60\n\n\
         [MTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\n\n\
         [GACNST]\nStrength=1000\nArmor=wood\nFoundation=4x3\n\n\
         [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\n\
         [SA]\nVerses=100%,100%,100%,90%,70%,25%,100%,25%,25%,0%,0%\n\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
    );

    let art = IniFile::from_str(crate::rules::retail_ini_fixture::GI_ART_EXCERPT);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn cmd_envelope(
    sim: &Simulation,
    owner: &str,
    execute_tick: u64,
    payload: Command,
) -> CommandEnvelope {
    let owner_id = sim
        .interner
        .get(owner)
        .unwrap_or_else(|| panic!("owner '{owner}' not interned"));
    CommandEnvelope::new(owner_id, execute_tick, payload)
}

fn unit(owner: &str, type_id: &str, cx: u16, cy: u16, cat: EntityCategory) -> MapEntity {
    MapEntity {
        owner: owner.to_string(),
        type_id: type_id.to_string(),
        health: 256,
        cell_x: cx,
        cell_y: cy,
        facing: 64,
        category: cat,
        sub_cell: 0,
        veterancy: Some(0),
        high: false,
        mission: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
        trigger_tag: None,
    }
}

fn slice6_baseline_hash(ares: bool) -> u64 {
    if ares {
        0x949A_7C55_B2F8_4F0B
    } else {

        0x3A0E_D950_8413_8E77
    }
}

#[test]
fn replay_hash_stable_through_slice6() {
    let rules = slice6_rules();
    let mut sim = Simulation::new();
    hash_state_every(&mut sim.state_hash_interval, std::num::NonZeroU64::MIN);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let grid = (*path_grid_snapshot(&sim.path_grid).unwrap()).clone();

    let mut diagnostic = super::global_parity_harness_tests::replay_diagnostic_file("slice6");
    let mut seed = || {
        sim.spawn_from_map(
            &[
                unit("Americans", "MTNK", 3, 3, EntityCategory::Unit),
                unit("Soviet", "MTNK", 25, 3, EntityCategory::Unit),
                unit("Americans", "E1", 5, 5, EntityCategory::Infantry),
            ],
            Some(&rules),
        )
    };
    let (_, seed_draws) = if diagnostic.is_some() {
        crate::sim::rng::trace_draws(seed)
    } else {
        (seed(), Vec::new())
    };
    super::global_parity_harness_tests::record_replay_diagnostic(
        &mut diagnostic,
        &sim,
        None,
        &[],
        &seed_draws,
    );

    let script: &[(u64, Command)] = &[
        (
            1,
            Command::Move {
                entity_id: 1,
                target_rx: 10,
                target_ry: 10,
            },
        ),
        (
            3,
            Command::AttackMove {
                entity_id: 1,
                target: None,
                destination: Some(crate::sim::combat::TargetKind::Cell(15, 3)),
            },
        ),
        (
            5,
            Command::ForceAttackCell {
                attacker_id: 1,
                target_rx: 18,
                target_ry: 3,
            },
        ),
        (
            7,
            Command::Attack {
                attacker_id: 1,
                target_id: 2,
            },
        ),
        (
            9,
            Command::Attack {
                attacker_id: 3,
                target_id: 2,
            },
        ),
        (11, Command::Stop { entity_id: 1 }),
    ];

    let mut log = ReplayLog::new(ReplayHeader {
        version: 1,
        pixel_conversion_bounds: sim.session.pixel_conversion_bounds(),
        tick_hz: 15,
        seed: sim.session.seed(),
        map_name: "slice6_retask".to_string(),
        rules_hash: rules.simulation_config_hash(),
    });
    let mut stopped_head = None;

    let mut paid_head = None;
    let mut paid_coord = None;
    for tick in 0..16u64 {
        let due: Vec<CommandEnvelope> = script
            .iter()
            .filter(|(t, _)| *t == tick + 1)
            .map(|(t, c)| cmd_envelope(&sim, "Americans", *t, c.clone()))
            .collect();
        let mut advance = || sim.advance_tick(&due, Some(&rules), Some(&grid), None, 67);
        let (result, draws) = if diagnostic.is_some() {
            crate::sim::rng::trace_draws(advance)
        } else {
            (advance(), Vec::new())
        };
        super::global_parity_harness_tests::record_replay_diagnostic(
            &mut diagnostic,
            &sim,
            Some(&result),
            &due,
            &draws,
        );
        assert!(result.frame_committed, "retask frame {tick} must commit");
        assert_eq!(
            result.executed_commands,
            due.len(),
            "scripted envelope at {tick} must be consumed"
        );
        log.record_tick(tick, due, result.state_hash);
        if tick >= 11 {
            let infantry = sim.substrate.entities.get(3).unwrap();
            let coord = crate::sim::movement::ground_pose::position_world_coord(&infantry.position);
            let head = infantry.locomotor.as_ref().unwrap().step_head().unwrap();
            if let Some(first) = paid_head {
                assert_eq!(head, first, "a paid Walk retains its admitted head");
            } else {
                paid_head = Some(head);
            }
            if let Some(previous) = paid_coord {
                assert_ne!(coord, previous, "each paid visit moves toward its head");
                let distance = |position: crate::sim::components::DriveCoord| {
                    let dx = i64::from(position.x) - i64::from(head.x);
                    let dy = i64::from(position.y) - i64::from(head.y);
                    dx * dx + dy * dy
                };
                assert!(distance(coord) < distance(previous));
            }
            paid_coord = Some(coord);
            assert_eq!(
                current_speed_for_test(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    3,
                    &rules
                ),
                10
            );
        }

        if tick >= 10 {

            let gi = sim.substrate.entities.get(3).unwrap();
            let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) =
                gi.navigation.nav_com()
            else {
                panic!("the GI approaches a cell: {:?}", gi.navigation.nav_com());
            };
            let aim = crate::sim::movement::ground_pose::position_world_coord(
                &sim.substrate.entities.get(2).unwrap().position,
            );
            let dx = i64::from(rx) * 256 + 128 - i64::from(aim.x);
            let dy = i64::from(ry) * 256 + 128 - i64::from(aim.y);
            assert!(
                dx * dx + dy * dy <= 1280 * 1280,
                "({rx}, {ry}) beyond the fixture's M60 Range=5"
            );

            let tank = sim.substrate.entities.get(1).expect("retasked tank lives");
            assert_eq!(
                tank.mission.current(),
                MissionId::from_known(MissionType::Move)
            );
            assert_eq!(
                tank.mission.queued(),
                MissionId::from_known(MissionType::Attack)
            );
            assert_eq!(tank.mission.mission_start_frame(), 1);
            assert_eq!(tank.mission.movement_bypass_latch(), 0);
            assert!(
                !mission_ready_to_commence(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    1,
                    &rules
                ),
                "the queued Attack waits for the drive to stop"
            );
            let drive = tank
                .locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .expect("Drive owner");
            if tick == 10 {
                stopped_head = drive.head_to();
                assert!(
                    stopped_head.is_some(),
                    "Stop must exercise an already committed segment"
                );
            }
            assert!(
                tank.navigation.nav_com().is_none(),
                "Stop clears owner NavCom"
            );
            assert!(
                drive.destination().is_none(),
                "Stop clears the class destination"
            );
            assert!(
                drive.head_to().is_none() || drive.head_to() == stopped_head,
                "Stop must not select a new head from abandoned orders"
            );

            assert!(
                tank.navigation
                    .path_replay()
                    .remaining_directions()
                    .is_empty(),
                "Stop clears the live path head"
            );
            assert!(
                tank.attack_target.target().is_none(),
                "Stop retires the previous attack"
            );
        }
    }

    let mut replay = Simulation::new();
    crate::sim::arena_fixture::supply_native_map(&mut replay);
    replay.spawn_from_map(
        &[
            unit("Americans", "MTNK", 3, 3, EntityCategory::Unit),
            unit("Soviet", "MTNK", 25, 3, EntityCategory::Unit),
            unit("Americans", "E1", 5, 5, EntityCategory::Infantry),
        ],
        Some(&rules),
    );
    let replayed = ReplayRunner::run_fixture_with_overlay_registry(
        &mut replay,
        &log,
        Some(&rules),
        Some(&grid),
        None,
        67,
    );
    assert_eq!(replayed.len(), log.ticks.len());
    for (frame, (actual, recorded)) in replayed.iter().zip(&log.ticks).enumerate() {
        assert_eq!(*actual, recorded.state_hash, "retask replay frame {frame}");
    }
    assert_eq!(
        replay.scenario_rng.logical_state(),
        sim.scenario_rng.logical_state()
    );
    assert_eq!(
        replay.main_rng.logical_state(),
        sim.main_rng.logical_state()
    );
    assert_eq!(
        replay.mapgen_rng.logical_state(),
        sim.mapgen_rng.logical_state()
    );
    for (id, health) in [(1, 300), (2, 300), (3, 125)] {
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .expect("actor lives")
                .health
                .current(),
            health,
            "retask window must not turn into a combat/death fixture"
        );
    }
    super::global_parity_harness_tests::print_replay_summary("slice6", &sim);
    assert_eq!(
        [1, 2, 3].map(|id| sim.substrate.entities.get(id).unwrap().mission.ai_counter()),
        [15, 16, 7],
        "the tank's Move counts every visit since frame 1; Unit/Infantry Commence precedes the Techno counter increment"
    );

    assert_eq!(
        (
            sim.scenario_rng.state(),
            sim.main_rng.state(),
            sim.mapgen_rng.state()
        ),
        (
            0x650C_CCE5_32C8_9F6E,
            0x4CB6_FE1C_CB45_47FF,
            0x1CE8_1848_7043_6163
        ),
        "absolute stream pins supplement per-frame replay equality"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(3)
            .unwrap()
            .body_facing
            .rot_per_frame(),
        0x7F00
    );
    assert_eq!(
        sim.state_hash(),
        slice6_baseline_hash(rules.ares()),
        "scripted-retask state drifted: establish the changed behavior, RNG producer, or hash composition before updating"
    );
}
