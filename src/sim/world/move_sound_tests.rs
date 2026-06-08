use super::{MoveSoundState, SimSoundEvent, Simulation, TickLane};
use crate::map::entities::EntityCategory;
use crate::rules::move_sound_tests::{assert_binding};
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::rng::SimRng;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

fn actor_state(sim: &Simulation, id: u64) -> Value {
    let actor = sim.substrate.entities.get(id).unwrap();
    json!({
        "body_counter": actor.body_frame_counter.get(),
        "active_raw": u8::from(actor.move_sound.is_active()),
        "countdown": actor.move_sound.countdown(),
    })
}

fn expected_state(value: &Value) -> Value {
    json!({"body_counter": value["body_counter"],
        "active_raw": value["active_raw"], "countdown": value["countdown"]})
}

fn assert_rng(sim: &Simulation, expected: &Value, context: &str) {
    for (name, rng) in [
        ("main", sim.main_rng.native_state_hex()),
        ("scenario", sim.scenario_rng.native_state_hex()),
        ("mapgen", sim.mapgen_rng.native_state_hex()),
    ] {
        assert_eq!(
            rng,
            expected["rng"][name].as_str().unwrap(),
            "{context}: complete {name} continuation"
        );
    }
}

fn scene(input: &Value, before: &Value, rules: &RuleSet) -> (Simulation, u64) {
    let seed = input["seed"].as_u64().unwrap_or(31);
    let mut sim = Simulation::with_seed(seed);
    *sim.main_rng = SimRng::new(seed);
    *sim.scenario_rng = SimRng::new(seed);
    *sim.mapgen_rng = SimRng::new(seed);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let id = sim.substrate.allocate_stable_id();
    let xyz: Vec<_> = before["xyz"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    let mut actor = GameEntity::test_default(
        id,
        "SQD",
        "Americans",
        (xyz[0] / 256) as u16,
        (xyz[1] / 256) as u16,
    );
    actor.set_owner_for_test(owner);
    actor.set_type_ref_for_test(sim.interner.intern("SQD"));
    actor.set_category_for_test(EntityCategory::Unit);
    actor
        .position
        .set_sub_x_for_test(SimFixed::from_num(xyz[0] % 256));
    actor
        .position
        .set_sub_y_for_test(SimFixed::from_num(xyz[1] % 256));
    actor.position.set_z_for_test((xyz[2] / 104) as u8);
    actor.position.set_exact_z_leptons_for_test(Some(xyz[2]));
    actor
        .lifecycle
        .set_in_limbo_for_test(input["limbo"].as_u64().unwrap_or(0) != 0);
    actor
        .lifecycle
        .set_object_alive_for_test(input["alive"].as_u64().unwrap_or(1) != 0);
    actor.lifecycle.set_cell_marked_for_test(false);
    actor.locomotor = Some(LocomotorState::from_object_type(
        rules.object("SQD").unwrap(),
        0,
    ));
    actor
        .body_frame_counter
        .set_for_test(before["body_counter"].as_u64().unwrap() as u32);
    actor.move_sound = MoveSoundState::from_raw_for_test(
        before["active_raw"].as_u64().unwrap() != 0,
        before["countdown"].as_i64().unwrap() as i32,
    );
    actor.set_falling_down_for_test(input["falling"].as_u64().unwrap_or(0) != 0);
    actor
        .crash
        .set_crashing_for_test(input["crashing"].as_u64().unwrap_or(0) != 0);
    sim.substrate.entities.insert(actor);
    assert_eq!(actor_state(&sim, id), expected_state(before));
    assert_rng(&sim, before, "supplied seeded entry");
    (sim, id)
}


fn native_effects(step: &Value, coordinates: bool) -> Vec<Value> {
    step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| match event["kind"].as_str().unwrap() {
            "hard_stop" | "release" | "decay_stop" => Some(json!([event["kind"]])),
            "playback" if coordinates => Some(json!(["playback", event["name"], event["xyz"]])),
            "playback" => Some(json!(["playback", event["name"]])),
            _ => None,
        })
        .collect()
}

fn effects(rules: &RuleSet, id: u64, events: &[SimSoundEvent], coordinates: bool) -> Vec<Value> {
    events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::AnimationStopped {
                anim_id,
                stop_sound_id,
                ..
            } if *anim_id == id => {
                assert!(stop_sound_id.is_none());
                Some(json!(["hard_stop"]))
            }
            SimSoundEvent::AnimationStarted {
                anim_id,
                sound_id,
                world,
            } if *anim_id == id => Some(if coordinates {
                json!([
                    "playback",
                    sound_id.name_in(rules),
                    [world.x, world.y, world.z]
                ])
            } else {
                json!(["playback", sound_id.name_in(rules)])
            }),
            SimSoundEvent::ObjectSoundReleased { owner } if *owner == id => {
                Some(json!(["release"]))
            }
            SimSoundEvent::ObjectSoundDetached { owner } if *owner == id => {
                Some(json!(["decay_stop"]))
            }
            _ => None,
        })
        .collect()
}

fn visit(sim: &mut Simulation, rules: &RuleSet, id: u64, step: &Value, context: &str) {
    assert_eq!(
        actor_state(sim, id),
        expected_state(&step["before"]),
        "{context}: entry"
    );
    assert_rng(sim, &step["before"], context);
    sim.session
        .set_binary_frame_for_test(step["frame"].as_u64().unwrap() as u32);
    sim.sound_events.clear_for_test();
    let body_before = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .body_frame_counter
        .get();
    let object = rules.object("SQD").unwrap();
    let (_, draws) = crate::sim::rng::trace_draws(|| {
        let due = crate::sim::animation::foot_body_frame_due(
            sim.substrate.entities.get(id).unwrap(),
            crate::sim::movement::SpeedRules::new(rules, &sim.interner, &sim.houses),
            crate::sim::animation::FootBodyCadence {
                walk_rate: object.walk_rate,
                idle_rate: object.idle_rate,
            },
            object.hover_attack,
            object.deploy_to_land,
            0,
            None,
            sim.session.binary_frame(),
        );
        crate::sim::animation::tick_foot_body_frame_counter(
            sim.substrate.entities.get_mut(id).unwrap(),
            due,
        );
        Simulation::tick_move_sound_after_process(
            &sim.interner,
            &sim.session,
            &mut sim.main_rng,
            &mut sim.substrate,
            &mut sim.sound_events,
            &sim.houses,
            id,
            body_before,
            rules,
        );
    });
    assert_eq!(
        actor_state(sim, id),
        expected_state(&step["after"]),
        "{context}: tail"
    );
    assert_rng(sim, &step["after"], context);
    let native_draws: Vec<_> = step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "random_return")
        .map(|event| {
            assert_eq!(event["stream"], "main");
            event["raw"].clone()
        })
        .collect();
    assert_eq!(
        draws
            .iter()
            .map(|draw| draw["value"].clone())
            .collect::<Vec<_>>(),
        native_draws,
        "{context}: raw draw count/order"
    );
    let actual = effects(&rules, id, &sim.sound_events, true);
    assert_eq!(
        actual.len(),
        sim.sound_events.len(),
        "{context}: all sound effects represented"
    );
    assert_eq!(
        actual,
        native_effects(step, true),
        "{context}: ordered handle effects and location"
    );
}






#[test]
fn retail_yuri_idle_scatter_does_not_start_move_sound_until_the_next_foot_visit() {
    use std::cell::{Cell, RefCell};
    #[derive(Default)]
    struct LoopPhase {
        delivered: Cell<usize>,
        visits: RefCell<Vec<(u64, u32, crate::sim::anim_class::AnimWorldCoord, bool)>>,
    }
    impl super::SoundBoundary for LoopPhase {
        fn consume(&mut self, _: super::ClientWorld<'_>, _: &RuleSet, events: &[SimSoundEvent]) {
            self.delivered.set(events.len());
        }
        fn delivered(&self) -> usize {
            self.delivered.get()
        }
        fn update_looping_sound(
            &mut self,
            sim: super::ClientWorld<'_>,
            owner: u64,
            world: crate::sim::anim_class::AnimWorldCoord,
        ) {
            self.visits.borrow_mut().push((
                owner,
                sim.session().binary_frame(),
                world,
                sim.entities()
                    .get(owner)
                    .unwrap()
                    .navigation
                    .nav_com()
                    .is_some(),
            ));
        }
    }
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("Hills.mmx")
    else {
        return;
    };
    let rules = retail.rules;
    let kind = rules.object("YURIPR").unwrap();
    assert_eq!((kind.walk_rate, kind.idle_rate), (1, 0));
    assert_eq!(kind.move_sound.len(), 1);
    assert!(kind.move_sound[0].eq_ignore_ascii_case("YuriPrimeMoveLoop"));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    let owner = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(owner));
    let actor = sim
        .spawn_object("YURIPR", "Americans", 10, 10, 0, &rules)
        .unwrap();

    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(11, 11)
        .unwrap()
        .level = 4;
    sim.session.set_binary_frame_for_test(63);
    let main = sim.main_rng.native_state_hex();
    let scenario = sim.scenario_rng.native_state_hex();
    let before = Simulation::movement_sound_world(sim.substrate.entities.get(actor).unwrap());
    let mut phase = LoopPhase::default();
    let output = sim
        .advance_app_frame(
            &[],
            &rules,
            33,
            TickLane::Ordinary,
            &mut super::FrameEffects::for_sound(&mut phase),
        )
        .unwrap();
    let entity = sim.substrate.entities.get(actor).unwrap();
    assert!(
        entity.navigation.nav_com().is_some(),
        "idle Scatter admitted"
    );
    assert!(
        crate::sim::movement::motion_query::is_moving_now(
            entity,
            crate::sim::movement::SpeedRules::new(&rules, &sim.interner, &sim.houses),
            63,
        ),
        "the real synchronous Walk Process produced motion"
    );
    assert_ne!(sim.scenario_rng.native_state_hex(), scenario);
    assert_eq!(
        entity.mission_leaf.as_infantry().map(|leaf| leaf.doing()),
        Some(crate::sim::movement::infantry_action::DO_WALK),
        "the Scatter came before the same turn's Movement_Actions"
    );
    assert!(!entity.move_sound.is_active());
    assert_eq!(sim.main_rng.native_state_hex(), main);
    assert_eq!(
        phase.visits.borrow().as_slice(),
        [(actor, 63, before, false)],
        "750D40 runs before Scatter creates NavCom, not at the final frame position"
    );
    assert!(!output.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::AnimationStarted { anim_id, .. } if *anim_id == actor)));
    phase.delivered.set(0);
    let output = sim
        .advance_app_frame(
            &[],
            &rules,
            33,
            TickLane::Ordinary,
            &mut super::FrameEffects::for_sound(&mut phase),
        )
        .unwrap();
    assert!(
        sim.substrate
            .entities
            .get(actor)
            .unwrap()
            .move_sound
            .is_active()
    );
    assert_ne!(sim.main_rng.native_state_hex(), main);
    assert_eq!(phase.visits.borrow().len(), 2);
    assert!(output.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::AnimationStarted { anim_id, sound_id, .. }
            if *anim_id == actor && sound_id.name_in(&rules).eq_ignore_ascii_case("YuriPrimeMoveLoop"))));
}

fn assert_retail_idle_timeline(retail_dir: &std::path::Path, row: &Value) {
    let name = row["name"].as_str().unwrap();
    let steps = row["steps"].as_array().unwrap();
    let mut scene = crate::headless_scenario::load(retail_dir, "Hills.mmx", 31)
        .expect("production retail Hills/Battle load");
    assert_binding(
        &scene.runtime.resources.rules,
        &row["binding"],
        "paid Hills/Battle",
    );
    let runtime = &mut scene.runtime;
    let owner = runtime.simulation.session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let water: Vec<_> = runtime
        .simulation
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cells()
        .iter()
        .filter(|cell| cell.land_type == 2)
        .map(|cell| (cell.rx, cell.ry))
        .collect();
    let id = water
        .into_iter()
        .find_map(|(rx, ry)| {
            runtime.simulation.spawn_object_with_overlay_registry(
                "SQD",
                &owner_name,
                rx,
                ry,
                0,
                &runtime.resources.rules,
                runtime.resources.rules.overlay_registry(),
            )
        })
        .expect("ordinary SQD placement on physical retail water");
    let sim = &mut runtime.simulation;
    let actor = sim.substrate.entities.get(id).unwrap();
    assert_eq!(actor_state(sim, id), expected_state(&steps[0]["before"]));
    assert!(actor.navigation.nav_com().is_none());
    let position = actor.position;

    sim.session
        .set_binary_frame_for_test(steps[0]["frame"].as_u64().unwrap() as u32);
    *sim.main_rng =
        SimRng::from_native_state_hex_for_test(steps[0]["before"]["rng"]["main"].as_str().unwrap());
    for step in steps {
        let native_frame = step["frame"].as_u64().unwrap() as u32;
        assert_eq!(
            runtime.simulation.session.binary_frame(),
            native_frame,
            "{name}: original entry frame"
        );
        let output = runtime
            .advance_frame(
                &[],
                crate::headless_scenario::SIM_TICK_MS,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("paid ordinary production frame");
        assert!(output.tick.frame_committed);
        let sim = &runtime.simulation;

        assert_eq!(
            sim.session.binary_frame(),
            native_frame.wrapping_add(1),
            "{name}: completed boundary after original frame {native_frame}"
        );
        assert_eq!(
            actor_state(sim, id),
            expected_state(&step["after"]),
            "{name}: paid original frame {native_frame}"
        );
        assert_eq!(
            effects(&runtime.resources.rules, id, &output.sound_events, false),
            native_effects(step, false),
            "{name}: paid original frame {native_frame}: captured-before-Process counter reaches sound owner"
        );
        assert_eq!(
            sim.main_rng.native_state_hex(),
            step["after"]["rng"]["main"].as_str().unwrap()
        );
        let actor = sim.substrate.entities.get(id).unwrap();
        assert_eq!(actor.position.rx(), position.rx());
        assert_eq!(actor.position.ry(), position.ry());
        assert_eq!(actor.position.sub_x(), position.sub_x());
        assert_eq!(actor.position.sub_y(), position.sub_y());
        assert!(actor.navigation.nav_com().is_none());
    }
}
