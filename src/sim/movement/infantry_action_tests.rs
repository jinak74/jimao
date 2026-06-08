use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::world::rng_state;
use serde_json::Value;

#[test]
fn do_action_refuses_unchanged_and_uninterruptible_actions() {

    assert!(!do_action_admits(0, 0, false));
    assert!(do_action_admits(-1, 0, false));

    assert!(do_action_admits(3, 0, false));
    assert!(!do_action_admits(11, 0, false));
    assert!(do_action_admits(11, 0, true));
    assert!(!do_action_admits(11, 11, true));
}

fn rocketeer_rules(hover: &str) -> RuleSet {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=JUMPJET\n1=WALKJET\n\
         [JUMPJET]\nStrength=125\nJumpJet=yes\nBalloonHover=yes\nCrashable=yes\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\nSpeedType=Hover\n\
         MovementZone=Fly\nJumpjetSpeed=30\nJumpjetClimb=20\nJumpjetCrash=25\n\
         JumpjetHeight=500\nJumpjetNoWobbles=yes\n\
         [WALKJET]\nStrength=125\nImage=JUMPJET\nBalloonHover=yes\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\nSpeedType=Hover\n\
         MovementZone=Fly\nJumpjetSpeed=30\nJumpjetHeight=500\n",
    );
    let art = IniFile::from_str(&format!(
        "[JUMPJET]\nSequence=RocketeerSequence\n\
         [RocketeerSequence]\nReady=0,1,1\nGuard=0,1,1\nProne=86,1,6\nWalk=8,6,6\n\
         FireUp=164,6,6\nDown=260,2,2\nCrawl=86,6,6\nUp=276,2,2\nFireProne=212,6,6\n\
         Idle1=56,15,0,S\nIdle2=71,15,0,E\nDie1=134,15,0\nDie2=149,15,0\nDie3=0,0,0\n\
         Die4=0,0,0\nDie5=0,0,0\nFly=292,6,6\nHover={hover}\nFireFly=370,6,6\n\
         Tumble=340,15,0\nAirDeathStart=340,8,0\nAirDeathFalling=348,1,0\n\
         AirDeathFinish=349,6,0\nParadrop=418,1,0\nCheer=419,8,0,E\nPanic=8,6,6\n"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn rocketeer(input: &Value) -> (Simulation, RuleSet, u64) {
    let hover_start = input["hover_start"].as_i64().unwrap_or(292);
    let rules = rocketeer_rules(&format!("{hover_start},6,6"));
    let mut sim = Simulation::with_seed(0);

    sim.session.set_binary_frame_for_test(1000);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    sim.session.game_options_mut_for_test().game_speed =
        input["game_speed"].as_i64().unwrap_or(1) as i32;
    let type_id = if input["jumpjet"].as_bool().unwrap_or(true) {
        "JUMPJET"
    } else {
        "WALKJET"
    };
    let id = sim
        .construct_object_limbo_at_height(
            type_id,
            "Americans",
            10,
            10,
            64,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("rocketeer");
    let height = input["height"].as_i64().unwrap_or(500) as i32;
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.lifecycle.set_in_limbo_for_test(false);

    entity.lifecycle.set_cell_marked_for_test(true);
    entity
        .health
        .set_for_test(input["health"].as_i64().unwrap_or(125) as _);
    entity.set_on_bridge(input["on_bridge"].as_bool().unwrap_or(false));
    entity.position.set_exact_z_leptons_for_test(Some(height));
    entity
        .mission_leaf
        .set_infantry_doing_verified(input["doing"].as_i64().unwrap_or(-1) as i32)
        .unwrap();
    entity
        .foot_speed
        .set_speed_fraction_native_bits(input["fraction"].as_f64().unwrap_or(0.0).to_bits());
    entity
        .mission_leaf
        .set_foot_firing_sequence(u8::from(input["firing"].as_bool().unwrap_or(false)));
    if entity.locomotor.is_none() {
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::from_object_type(
                rules.object(type_id).unwrap(),
                0,
            ),
        );
    }

    entity.install_native_stage_fixture(crate::sim::stage::StageClass::from_native_fixture(
        input["stage"].as_i64().unwrap_or(0) as i32,
        0,
        crate::sim::timer::CdTimer::from_raw(17, 91),
        92,
        1,
    ));
    let locomotor = entity.locomotor.as_mut().expect("Jumpjet locomotor");
    let runtime = locomotor.jumpjet_runtime_mut().expect("Jumpjet runtime");
    *runtime = runtime
        .clone()
        .with_phase_for_test(input["owner"]["phase"].as_i64().unwrap_or(2) as i32)
        .with_moving_for_test(input["owner"]["moving"].as_bool().unwrap_or(true));
    (sim, rules, id)
}

fn assert_stage(sim: &Simulation, id: u64, output: &Value, name: &str) {
    let entity = sim.substrate.entities.get(id).unwrap();
    let stage = entity.native_stage();
    let expected: Vec<i32> = output["timer"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(
        stage.value(),
        output["stage"].as_i64().unwrap() as i32,
        "{name}: stage"
    );
    assert_eq!(
        [
            stage.timer().start_frame(),
            stage.timer().duration(),
            stage.rate()
        ],
        expected.as_slice(),
        "{name}: retained stage timer and rate"
    );
}

fn doing(sim: &Simulation, id: u64) -> i32 {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .mission_leaf
        .as_infantry()
        .unwrap()
        .doing()
}

#[test]
fn a_native_speed_fraction_retains_bits_below_its_thresholds() {
    let mut speed = crate::sim::components::FootSpeedState::default();
    let mut set = |bits: u64| {
        speed.set_speed_fraction_native_bits(bits);
        speed.native_applied_fraction().bits()
    };

    let tenth = 0x3FB9_9999_9999_9999;
    let eight_tenths = 0x3FE9_9999_9999_9999;
    assert!(f64::from_bits(tenth) < 0.1 && f64::from_bits(eight_tenths) < 0.8);
    assert_eq!(set(tenth), tenth);
    assert_eq!(set(eight_tenths), eight_tenths);

    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(1, "JUMPJET", "Americans", 0, 0);
    entity.foot_speed.set_speed_fraction_native_bits(tenth);
    assert!(!entity.foot_speed.above_tenth());
    entity
        .foot_speed
        .set_speed_fraction_native_bits(eight_tenths);
    assert!(!entity.foot_speed.above_eight_tenths());
    entity
        .foot_speed
        .set_speed_fraction_native_bits((4.0f64 / 30.0).to_bits());
    assert!(entity.foot_speed.above_tenth());
    entity
        .foot_speed
        .set_speed_fraction_native_bits((26.0f64 / 30.0).to_bits());
    assert!(entity.foot_speed.above_eight_tenths());
}

fn walk_consumer(input: &Value) -> (Simulation, RuleSet, u64) {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Infantry\n",
    );
    let mut text = String::from("[E1]\nSequence=SuppliedSequence\n[SuppliedSequence]\n");
    for name in crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES {
        text.push_str(&format!("{name}=0,6,0\n"));
    }
    let art = IniFile::from_str(&text);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut sim = Simulation::with_seed(0);
    sim.session.set_binary_frame_for_test(100);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    let id = sim
        .construct_object_limbo_at_height(
            "E1",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("infantryman");
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.health.set_for_test(100);
    entity
        .infantry
        .as_mut()
        .unwrap()
        .set_is_prone_for_test(input["prone"] == true);
    entity
        .mission_leaf
        .set_infantry_doing_verified(input["current"].as_i64().unwrap() as i32)
        .unwrap();
    entity.install_native_stage_fixture(crate::sim::stage::StageClass::from_native_fixture(
        7,
        0,
        crate::sim::timer::CdTimer::from_raw(17, 91),
        92,
        0,
    ));
    if input["motion"] == true {
        let locomotor = entity.locomotor.as_mut().expect("Walk locomotor");
        locomotor.set_step_head(Some(crate::sim::components::DriveCoord {
            x: 2880,
            y: 2624,
            z: 0,
        }));
        locomotor.begin_walk_motion();
    }
    (sim, rules, id)
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_full_slaves_remap_walk_before_fear_and_keep_the_action_clock_on_refusal() {
    use crate::sim::miner::{CargoBale, ResourceType};
    use crate::sim::slave_manager::SlaveLink;
    use crate::sim::world::FrameEffects;
    let Some((ini, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    assert_eq!(rules.object("SLAV").unwrap().storage, 4);
    let bank = rules.animation_sequence("SLAV").unwrap();
    assert_eq!(bank.infantry_action(3).unwrap().start_frame, 8);
    assert_eq!(bank.infantry_action(39).unwrap().start_frame, 228);
    for (kind, owner, amount, fear, current, request, expected, accepted) in [
        ("SLAV", true, 0, 0, 0, 3, 3, true),
        ("SLAV", true, 3, 0, 0, 3, 3, true),
        ("SLAV", true, 4, 0, 0, 3, 39, true),
        ("SLAV", true, 5, 0, 0, 3, 3, true),
        ("SLAV", false, 4, 0, 0, 3, 3, true),
        ("E1", true, 4, 0, 0, 3, 3, true),
        ("SLAV", true, 4, 200, 0, 3, 39, true),
        ("SLAV", false, 4, 200, 0, 3, 37, true),
        ("SLAV", true, 4, 0, 39, 3, 39, false),
        ("SLAV", true, 4, 0, 0, 0, 0, false),
    ] {
        let mut sim = Simulation::with_seed(6);
        let id = sim
            .construct_object_limbo_at_height(
                kind,
                "YuriCountry",
                10,
                10,
                0,
                0,
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        *actor.seldom.slave = SlaveLink::for_test(
            owner.then_some(123),
            vec![
                CargoBale {
                    tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
                    resource_type: ResourceType::Ore,
                    value: 25,
                };
                amount
            ],
        );
        actor
            .infantry
            .as_mut()
            .unwrap()
            .set_fear_level_for_test(fear);
        actor
            .mission_leaf
            .set_infantry_doing_verified(current)
            .unwrap();
        let old_stage = actor.native_stage().clone();
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        assert_eq!(
            infantry_do_action(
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
                request,
                false,
                &rules
            )
            .unwrap(),
            accepted,
            "{kind}, owner={owner}, cargo={amount}, fear={fear}, current={current}, request={request}"
        );
        assert_eq!(doing(&sim, id), expected);
        if !accepted {
            assert_eq!(sim.entities().get(id).unwrap().native_stage(), &old_stage);
        }
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_slave_shovel_completion_follows_the_effective_mission() {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};
    use crate::sim::world::FrameEffects;
    let Some((ini, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let shovel = rules
        .animation_sequence("SLAV")
        .unwrap()
        .infantry_action(38)
        .unwrap()
        .frames_per_facing;
    let harvest = MissionId::from_raw(10);
    let guard = MissionId::from_raw(5);
    for (current, queued, expected) in [
        (harvest, MissionId::NONE, 38),
        (MissionId::NONE, harvest, 38),
        (guard, harvest, 0),
        (MissionId::NONE, MissionId::NONE, 0),
    ] {
        let mut sim = Simulation::with_seed(6);
        let id = sim
            .construct_object_limbo_at_height(
                "SLAV",
                "YuriCountry",
                10,
                10,
                0,
                0,
                &rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let actor = sim.substrate.entities.get_mut(id).unwrap();
        actor.mission.apply_test_fixture(MissionTestFixture {
            current,
            suspended: MissionId::NONE,
            queued,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        actor.mission_leaf.set_infantry_doing_verified(38).unwrap();
        actor.install_native_stage_fixture(crate::sim::stage::StageClass::from_native_fixture(
            shovel,
            0,
            crate::sim::timer::CdTimer::from_raw(17, 91),
            92,
            1,
        ));
        assert!(!sim.infantry_sequencer(id, &rules, &mut FrameEffects::default()));
        assert_eq!(
            doing(&sim, id),
            expected,
            "current {current:?}, queued {queued:?}"
        );
        if expected == 38 {
            assert_eq!(
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .native_stage()
                    .value(),
                shovel,
                "refused re-request keeps the stage: current {current:?}, queued {queued:?}"
            );
        }
    }
}
