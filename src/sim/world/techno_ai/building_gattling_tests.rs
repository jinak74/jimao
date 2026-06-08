use std::collections::BTreeMap;

use serde_json::Value;

use super::tests::{CODES, FRAME, aim_at, fixture, mission_of};
use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::gattling::{GattlingState, gattling_sound_owner};
use crate::sim::combat::receiver_fixture::with_building_fire_stub;
use crate::sim::combat::veterancy::RANK_ELITE_U16;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::rng::SimRng;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;

const ROF: [i32; 6] = [16, 16, 16, 8, 16, 4];

#[test]
fn retail_gattling_updates_its_loop_position_before_guard_releases_it() {
    use crate::sim::anim_class::AnimWorldCoord;
    use crate::sim::world::{ClientWorld, FrameEffects, SoundBoundary, TickLane};
    use std::cell::{Cell, RefCell};

    struct Heard {
        owner: u64,
        delivered: Cell<usize>,
        calls: RefCell<Vec<(&'static str, Option<AnimWorldCoord>)>>,
    }
    impl SoundBoundary for Heard {
        fn consume(&mut self, _: ClientWorld<'_>, _: &RuleSet, events: &[SimSoundEvent]) {
            for event in &events[self.delivered.get()..] {
                if matches!(event, SimSoundEvent::GattlingLoopRelease { owner } if *owner == self.owner)
                {
                    self.calls.borrow_mut().push(("release", None));
                }
            }
            self.delivered.set(events.len());
        }
        fn delivered(&self) -> usize {
            self.delivered.get()
        }
        fn update_looping_sound(&mut self, _: ClientWorld<'_>, owner: u64, world: AnimWorldCoord) {
            if owner == self.owner {
                self.calls.borrow_mut().push(("position", Some(world)));
            }
        }
    }

    let Some(mut retail) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    let roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&retail.rules);
    retail
        .rules
        .bind_anim_class_assets(&roots, &assets, theater.extension, "TEMPERATE");
    retail
        .rules
        .bind_effect_assets(&assets, theater.extension, "TEMPERATE");
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6f9ea8);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let cannon = sim
        .spawn_object("YAGGUN", "Americans", 12, 12, 0, &rules)
        .unwrap();
    sim.spawn_object("GAPOWR", "Americans", 4, 4, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 16, 12, 0, &rules)
        .unwrap();

    crate::sim::arena_fixture::discover(&mut sim, target);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: cannon,
            target_id: target
        },
        Some(&rules)
    ));
    let started = (0..120).any(|_| {
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::empty(),
            )
            .unwrap();
        output.sound_events.iter().any(|event| {
            matches!(event,
            SimSoundEvent::GattlingLoop { owner, sound_id, .. }
            if *owner == gattling_sound_owner(cannon) && sound_id.name_in(&rules) == "GattlingGunAttackLoop1")
        })
    });
    assert!(
        started,
        "the stock cannon starts its report through its real Attack visit"
    );
    assert!(sim.entities().get(cannon).unwrap().gattling.report_latch());
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop { entity_id: cannon },
        Some(&rules)
    ));
    let world = Simulation::movement_sound_world(sim.entities().get(cannon).unwrap());
    let mut heard = Heard {
        owner: gattling_sound_owner(cannon),
        delivered: Cell::new(0),
        calls: RefCell::new(Vec::new()),
    };
    let released = (0..60).any(|_| {
        heard.delivered.set(0);
        heard.calls.borrow_mut().clear();
        sim.advance_app_frame(
            &[],
            &rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::for_sound(&mut heard),
        )
        .unwrap();
        heard
            .calls
            .borrow()
            .iter()
            .any(|(kind, _)| *kind == "release")
    });
    assert!(
        released,
        "the ordinary no-target path reaches Guard's release"
    );
    assert_eq!(
        heard.calls.borrow().as_slice(),
        [("position", Some(world)), ("release", None)]
    );
}

fn rules(delay: i64, rate_down: i64, reports: bool) -> RuleSet {
    let stages = format!(
        "IsGattling=yes\nWeaponStages=3\nStage1=200\nStage2=400\nStage3=600\n\
         EliteStage1=100\nEliteStage2=200\nEliteStage3=300\nRateUp=1\nRateDown={rate_down}\n"
    );
    let base = "Strength=1000\nArmor=concrete\nFoundation=1x1\nCanPassiveAquire=no\n\
                HasStupidGuardMode=no\n";
    let mut weapons = String::from("TurretCount=1\nWeaponCount=6\n");
    let mut weapon_types = String::new();
    for (slot, rof) in ROF.iter().enumerate() {
        weapons += &format!(
            "Weapon{}=W{slot}\nEliteWeapon{}=E{slot}\n",
            slot + 1,
            slot + 1
        );
        for (name, report) in [
            (format!("W{slot}"), format!("R{slot}")),
            (format!("E{slot}"), format!("RE{slot}")),
        ] {
            weapon_types +=
                &format!("[{name}]\nDamage=1\nROF={rof}\nRange=6\nProjectile=Shell\nWarhead=AP\n");
            if reports {
                weapon_types += &format!("Report={report}\n");
            }
        }
    }
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nGuardAreaTargetingDelay={delay}\n\
         [Guard]\nRate=.030\nAARate=.016\n\
         [Sticky]\nRate=.016\nAARate=.016\n\
         [Attack]\nRate=.016\nAARate=.016\n\
         [Area Guard]\nRate=0\nAARate=0\n\
         [BuildingTypes]\n0=GAT\n1=GATEMP\n2=GATHUT\n3=PLAIN\n4=SHED\n\
         [GAT]\n{base}{stages}{weapons}\
         [GATEMP]\n{base}{stages}{weapons}EMPulseCannon=yes\n\
         [GATHUT]\n{base}{stages}\
         [PLAIN]\n{base}Primary=W0\n\
         [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n\
         {weapon_types}\
         [Shell]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .unwrap()
}

fn row_rules(input: &Value) -> RuleSet {
    rules(
        input["delay"].as_i64().unwrap_or(36),
        input["table"]["rate_down"].as_i64().unwrap_or(50),
        input["report_count"] != 0,
    )
}

fn kind(input: &Value) -> &'static str {
    let flag = |key: &str| input[key].as_bool();
    if flag("gattling") == Some(false) {
        "PLAIN"
    } else if flag("armed") == Some(false) {
        "GATHUT"
    } else if flag("emp_cannon") == Some(true) {
        "GATEMP"
    } else {
        "GAT"
    }
}

fn prepare(sim: &mut Simulation, id: u64, input: &Value) {
    let state = &input["state"];
    let int = |key: &str, default: i64| state[key].as_i64().unwrap_or(default);
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: mission_of(input["mission"].as_str().unwrap_or("guard")),
        suspended: MissionId::NONE,
        queued: mission_of(input["queued"].as_str().unwrap_or("none")),
        movement_bypass_latch: 0,
        handler_state: input["status"].as_u64().unwrap_or(0) as u32,
        mission_start_frame: FRAME,
        ai_counter: int("counter", 0) as u32,
        dispatch_timer: MissionDispatchTimer::from_raw(FRAME as i32, 0),
    });
    entity.mission_leaf.set_building_ready_latch(0);
    entity.gattling = GattlingState::from_fields(
        int("stage", 0) as i32,
        int("value", 0) as i32,
        int("latch", 0) == 1,
    );
    if state["veterancy"].as_f64().unwrap_or(0.0) >= 2.0 {
        entity.veterancy.set_rank_for_test(RANK_ELITE_U16);
    }
    entity
        .last_fire_frame
        .set_for_test(int("last_fire_frame", -100));
    entity
        .turret_anim_frame
        .set_for_test(int("turret_count", 0) as i32);
}

#[derive(Debug, PartialEq, Eq)]
enum Sound {
    Loop(String),
    Stop,
    Release,
}

fn report_name(index: u64) -> String {
    if index <= 6 {
        format!("R{}", index - 1)
    } else {
        format!("RE{}", index - 7)
    }
}

fn expected_sounds(events: &[Value], stage_up: bool) -> Vec<Sound> {
    let mut sounds = Vec::new();
    for event in events {
        match event[0].as_str().unwrap() {
            "stage_call" if event[1] == "increase" && stage_up => sounds.push(Sound::Stop),
            "play_at" => {
                sounds.push(Sound::Stop);
                sounds.push(Sound::Loop(report_name(event[1].as_u64().unwrap())));
            }
            "release" => sounds.push(Sound::Release),
            _ => {}
        }
    }
    sounds
}

fn sounds(sim: &Simulation, rules: &RuleSet, id: u64) -> Vec<Sound> {
    let owner = gattling_sound_owner(id);
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::GattlingLoop {
                owner: o, sound_id, ..
            } if *o == owner => Some(Sound::Loop(sound_id.name_in(rules).to_string())),
            SimSoundEvent::GattlingLoopStop { owner: o } if *o == owner => Some(Sound::Stop),
            SimSoundEvent::GattlingLoopRelease { owner: o } if *o == owner => Some(Sound::Release),
            _ => None,
        })
        .collect()
}

fn count(events: &[Value], name: &str, stream: Option<&str>) -> usize {
    events
        .iter()
        .filter(|event| event[0] == name && stream.is_none_or(|stream| event[1] == stream))
        .count()
}

fn with_draws(sim: &mut Simulation, row: &Value, call: impl FnOnce(&mut Simulation) -> i32) -> i32 {
    let name = &row["input"]["name"];
    let events = row["events"].as_array().unwrap();
    let mut main = sim.main_rng.clone();
    for _ in 0..count(events, "rng", Some("main")) {
        main.next_u32();
    }
    let mut scenario = sim.scenario_rng.clone();
    for _ in 0..count(events, "rng", Some("scenario_ranged")) {
        scenario.next_range_u32_inclusive(0, 2);
    }
    let returns = call(sim);
    assert_eq!(
        sim.main_rng.logical_state(),
        main.logical_state(),
        "{name} g_MainRng draws"
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        scenario.logical_state(),
        "{name} Scenario draws"
    );
    returns
}

fn assert_gattling(sim: &Simulation, rules: &RuleSet, id: u64, row: &Value, stage_before: i32) {
    let name = &row["input"]["name"];
    let native = &row["gattling"];
    let entity = sim.substrate.entities.get(id).unwrap();
    let stage = entity.gattling.stage();
    assert_eq!(
        i64::from(stage),
        native["stage"].as_i64().unwrap(),
        "{name} stage"
    );
    assert_eq!(
        i64::from(entity.gattling.value()),
        native["value"].as_i64().unwrap(),
        "{name} value"
    );
    assert_eq!(
        entity.gattling.report_latch(),
        native["latch"] == 1,
        "{name} latch"
    );
    assert_eq!(
        i64::from(entity.mission.ai_counter()),
        native["counter"].as_i64().unwrap(),
        "{name} +0xC4"
    );
    assert_eq!(
        i64::from(entity.turret_anim_frame.frame()),
        native["turret_count"].as_i64().unwrap(),
        "{name} +0x148"
    );
    assert_eq!(
        sounds(sim, rules, id),
        expected_sounds(row["events"].as_array().unwrap(), stage > stage_before),
        "{name} loop"
    );
}

fn state_is_elite(input: &Value) -> bool {
    input["state"]["veterancy"].as_f64().unwrap_or(0.0) >= 2.0
}

fn weapon_name(slot: u64, elite: bool) -> String {
    format!("{}{slot}", if elite { 'E' } else { 'W' })
}

fn live_shot(sim: &Simulation, building: u64) -> Option<(String, TargetKind)> {
    sim.fire_events
        .iter()
        .find(|event| event.attacker_id == building)
        .map(|event| {
            (
                sim.interner.resolve(event.weapon_id).to_owned(),
                event.target,
            )
        })
}

#[test]
fn building_fire_finishes_before_the_mission_returns() {
    let rules = rules(36, 50, true);
    let (mut sim, building, target) = fixture(&rules, "GAT", (8, 5));
    aim_at(&mut sim, building, target);
    let (aimed, weapon) = attack_prelude(&mut sim, building, &rules).unwrap();
    attack_arm(
        &mut sim,
        building,
        &rules,
        aimed,
        weapon,
        FireError::Ok,
        &mut ObjectAiCtx::default(),
        &mut false,
    );
    assert!(
        sim.substrate
            .entities
            .get(building)
            .unwrap()
            .seldom
            .rearm_timer
            .remaining(FRAME as i32)
            > 0,
        "FireAt must rearm before returning to the mission, not after Logic"
    );
    assert_eq!(
        sim.fire_events
            .iter()
            .filter(|event| event.attacker_id == building)
            .count(),
        1
    );
}

enum Event {
    Acquire,
    Lose,

    Override,

    OutOfRange,
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_gattling_cannon_spins_up_and_winds_down() {
    use super::tests::{retail_distance, retail_dustbowl_defence, retail_frame};
    let (mut scenario, cannon, truck, (x, y)) =
        retail_dustbowl_defence("YAGGUN", "Russians", "Americans", "AMCV", 2);
    {
        let rules = &scenario.runtime.resources.rules;
        let obj = rules.object("YAGGUN").unwrap();
        let table = &obj.gattling_stages;
        assert!(obj.is_gattling);
        assert_eq!(
            (1..=3)
                .map(|stage| table.threshold(stage, false))
                .collect::<Vec<_>>(),
            [200, 400, 600]
        );
        assert_eq!((table.rate_up(), table.rate_down()), (1, 50));
    }
    let ground = ["AGGattling", "AGGattling2", "AGGattling3"];
    let owner = gattling_sound_owner(cannon);
    let state = |scenario: &crate::headless_scenario::HeadlessScenario| {
        let entity = scenario.sim().substrate.entities.get(cannon).unwrap();
        (
            entity.mission.current().known(),
            entity.attack_target.target().is_some(),
            entity.gattling.stage(),
            entity.gattling.value(),
        )
    };
    let loops = |output: &crate::sim::world::SimFrameOutput, rules: &RuleSet| {
        output
            .sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::GattlingLoop {
                    owner: o, sound_id, ..
                } if *o == owner => Some(Sound::Loop(sound_id.name_in(rules).to_string())),
                SimSoundEvent::GattlingLoopStop { owner: o } if *o == owner => Some(Sound::Stop),
                SimSoundEvent::GattlingLoopRelease { owner: o } if *o == owner => {
                    Some(Sound::Release)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let mut sounds = Vec::new();
    let mut stage_ups = Vec::new();
    let mut shots = [0_usize; 3];
    let mut attacking = 0;
    for frame in 0..700_u32 {
        let (_, _, stage_before, _) = state(&scenario);
        let output = retail_frame(&mut scenario, Vec::new());
        let (mission, _, stage, value) = state(&scenario);
        if mission == Some(MissionType::Attack) {

            attacking += 1;
            if value < 600 {
                assert!(
                    (1..=2).contains(&(attacking - value)),
                    "frame {frame}: value {value} after {attacking} frames in Attack"
                );
            }
        }
        if stage != stage_before {
            assert_eq!(stage, stage_before + 1, "frame {frame}");
            let threshold = [200, 400][stage_before as usize];
            assert!(
                (threshold + 1..=threshold + 3).contains(&value),
                "frame {frame}: stage {stage} at value {value}"
            );
            stage_ups.push(frame);
        }
        for event in output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == cannon)
        {
            assert_eq!(event.target, TargetKind::Entity(truck));
            assert_eq!(
                event.report_sound_id, None,
                "frame {frame}: per-shot report"
            );
            assert_eq!(
                scenario.sim().interner.resolve(event.weapon_id),
                ground[stage_before as usize],
                "frame {frame}: the stage's ground weapon"
            );
            shots[stage_before as usize] += 1;
        }
        sounds.extend(loops(&output, &scenario.runtime.resources.rules));
    }
    println!("YAGGUN: stage-ups at {stage_ups:?}, shots per stage {shots:?}");
    assert_eq!(stage_ups.len(), 2, "two stage-ups");
    assert!(shots.iter().all(|&count| count > 0), "{shots:?}");
    assert_eq!(
        sounds
            .into_iter()
            .skip_while(|sound| *sound == Sound::Release)
            .collect::<Vec<_>>(),
        [
            Sound::Stop,
            Sound::Loop("GattlingGunAttackLoop1".to_string()),
            Sound::Stop,
            Sound::Stop,
            Sound::Loop("GattlingGunAttackLoop2".to_string()),
            Sound::Stop,
            Sound::Stop,
            Sound::Loop("GattlingGunAttackLoop3".to_string()),
        ]
    );

    let enemy_house = scenario.sim().interner.get("Americans").unwrap();
    let tick = scenario.sim().session.tick();
    let order = retail_frame(
        &mut scenario,
        vec![CommandEnvelope::new(
            enemy_house,
            tick + 1,
            Command::Move {
                entity_id: truck,
                target_rx: x + 17,
                target_ry: y,
            },
        )],
    );
    let mut sounds = loops(&order, &scenario.runtime.resources.rules);
    let dropped = (0..600_u32)
        .find(|_| {
            let output = retail_frame(&mut scenario, Vec::new());
            sounds.extend(loops(&output, &scenario.runtime.resources.rules));
            !state(&scenario).1
        })
        .expect("the cannon drops the MCV");
    println!(
        "YAGGUN: dropped the MCV {dropped} frames after the order, {} leptons out",
        retail_distance(&scenario, cannon, truck)
    );
    let wound_down = (0..60_u32).find(|_| {
        let output = retail_frame(&mut scenario, Vec::new());
        sounds.extend(loops(&output, &scenario.runtime.resources.rules));
        let (mission, _, stage, value) = state(&scenario);
        mission == Some(MissionType::Guard) && (stage, value) == (0, 0)
    });
    assert!(wound_down.is_some(), "stage and value back to 0 on Guard");
    assert!(!sounds.is_empty(), "the no-target path reaches Release");
    assert!(
        sounds.iter().all(|sound| *sound == Sound::Release),
        "wind-down only releases"
    );
}
