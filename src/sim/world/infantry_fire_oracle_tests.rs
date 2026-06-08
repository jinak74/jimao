use super::foot_mission_oracle_tests::{
    SuppliedFootFixture, assert_rng,
    signed, xyz,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::combat::fire_error_world::FireSubject;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::projectile::ProjectileTarget;
use crate::sim::stage::StageClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::display_layers::DisplayLayer;
use crate::sim::world::lifecycle::PointerExpiryControl;
use crate::sim::world::{ObjectAiCtx, Simulation};
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};
use std::collections::BTreeMap;



fn assert_source(fixture: &SuppliedFootFixture, expected: &Value, name: &str) {
    let actor = fixture.sim.substrate.entities.get(fixture.actor).unwrap();
    let leaf = actor.mission_leaf.as_infantry().unwrap();
    let stage = actor.native_stage();
    let words = &expected["stage_timer_words"];
    let position = position_world_coord(&actor.position);
    assert_eq!(
        [position.x, position.y, position.z],
        xyz(&expected["position"]),
        "{name}: physical source XYZ"
    );
    assert_eq!(
        actor.on_bridge(),
        expected["on_bridge"] != 0,
        "{name}: source layer"
    );
    assert_eq!(
        actor.infantry.as_ref().unwrap().is_prone(),
        expected["prone_6db"] != 0,
        "{name}: prone"
    );
    assert_eq!(leaf.doing(), signed(&expected["doing"]), "{name}: Doing");
    assert_eq!(
        actor.mission_leaf.foot_firing_sequence_latch(),
        signed(&expected["firing_68d"]) as u8,
        "{name}: raw Foot68D"
    );
    assert_eq!(stage.value(), signed(&expected["frame_f8"]), "{name}: F8");
    let serialized = serde_json::to_value(stage).unwrap();
    assert_eq!(
        serialized["changed"], expected["stage_changed_fc"],
        "{name}: FC"
    );
    assert_eq!(serialized["increment"], words[4], "{name}: increment");
    assert_eq!(
        (
            stage.timer().start_frame(),
            stage.timer().duration(),
            stage.rate()
        ),
        (signed(&words[0]), signed(&words[2]), signed(&words[3])),
        "{name}: shared signed Stage clock"
    );

    assert_eq!(
        actor.mission.current().raw(),
        signed(&expected["mission"]),
        "{name}: mission"
    );
    assert_eq!(
        actor.mission.queued().raw(),
        signed(&expected["queued"]),
        "{name}: queue"
    );
    assert_eq!(
        actor.mission.handler_state(),
        signed(&expected["status"]) as u32,
        "{name}: status"
    );
    assert_eq!(
        actor.mission.ai_counter(),
        signed(&expected["mission_visit"]) as u32,
        "{name}: visits"
    );
    assert_eq!(
        (
            actor.mission.dispatch_timer().start_frame(),
            actor.mission.dispatch_timer().delay()
        ),
        (
            signed(&expected["dispatch_timer_words"][0]),
            signed(&expected["dispatch_timer_words"][2])
        ),
        "{name}: dispatch clock"
    );
    assert_eq!(
        actor.attack_target.target(),
        fixture.target(&expected["target"]),
        "{name}: target"
    );
    assert_eq!(
        actor.archive_target(),
        fixture.target(&expected["archive"]),
        "{name}: archive"
    );
    assert_eq!(
        actor.navigation.nav_com(),
        fixture.nav(&expected["nav"]),
        "{name}: NavCom"
    );
    assert_eq!(
        actor.body_facing_current(fixture.sim.session.binary_frame()),
        signed(&expected["body_facing_words"][0]) as u16,
        "{name}: primary facing"
    );
    assert_eq!(
        actor.body_facing.destination(),
        signed(&expected["body_facing_words"][0]) as u16,
        "{name}: desired primary facing"
    );
    assert_eq!(
        (
            actor.seldom.rearm_timer.start_frame(),
            actor.seldom.rearm_timer.duration()
        ),
        (
            signed(&expected["rearm_timer_words"][0]),
            signed(&expected["rearm_timer_words"][2])
        ),
        "{name}: rearm"
    );
    assert_eq!(
        (
            actor.passive_scan.timer().start_frame() as i32,
            actor.passive_scan.timer().duration() as i32
        ),
        (
            signed(&expected["targeting_timer_words"][0]),
            signed(&expected["targeting_timer_words"][2])
        ),
        "{name}: passive targeting"
    );
    assert_eq!(
        actor.health.current(),
        signed(&expected["health"]),
        "{name}: HP"
    );
    assert_eq!(
        actor.lifecycle.in_limbo(),
        expected["limbo"] != 0,
        "{name}: limbo"
    );
    assert_eq!(
        actor.lifecycle.object_alive(),
        expected["alive"] != 0,
        "{name}: alive"
    );
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(actor),
        Some(expected["walk_moving"] != 0),
        "{name}: actual Walk IsMoving"
    );
}

fn command_attack(fixture: &mut SuppliedFootFixture, case: &Value, rules: &RuleSet) {
    let target = fixture.target(&case["input"]["target"]);
    fixture
        .sim
        .assign_target_represented(
            fixture.actor,
            target,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let queue = &case["input"]["attack_queue"];
    fixture
        .sim
        .mission_queue_exact(
            fixture.actor,
            MissionId::from_raw(signed(&queue[0])),
            signed(&queue[1]),
            fixture.sim.session.binary_frame(),
            &LiveReadyInputProvider { rules },
        )
        .unwrap();
    assert_source(
        fixture,
        &case["command"]["after"],
        case["input"]["name"].as_str().unwrap(),
    );
}

fn recorded_fire_error(fixture: &SuppliedFootFixture, case: &Value, rules: &RuleSet) -> i32 {
    let actor = fixture.sim.substrate.entities.get(fixture.actor).unwrap();
    FireSubject {
        occupancy: &fixture.sim.substrate.occupancy,
        entities: &fixture.sim.substrate.entities,
        voxel_anims: &fixture.sim.substrate.voxel_anims,
        interner: &fixture.sim.interner,
        terrain_objects: &fixture.sim.terrain_objects,
        session: &fixture.sim.session,
        alliances: &fixture.sim.house_alliances,
        active_wave_links: &fixture.sim.active_wave_links,
        houses: &fixture.sim.houses,
        terrain: fixture.sim.resolved_terrain.as_ref(),
        overlays: fixture.sim.overlay_grid.as_ref(),
        power_states: &fixture.sim.power_states,
        rules,
        fog: None,
        firer: actor,
        obj: fixture
            .sim
            .interner
            .object_type(actor.type_ref(), rules)
            .unwrap(),
        target: fixture.target(&case["input"]["target"]),
        weapon_index: 0,
    }
    .fire_error(true) as i32
}

fn source_ai_visit(sim: &mut Simulation, actor: u64, rules: &RuleSet) {
    sim.advance_live_object_turn(actor, rules, &mut ObjectAiCtx::default())
        .unwrap();
}


fn set_recorded_position(actor: &mut GameEntity, position: &Value) {
    let position = xyz(position);
    actor.position.set_rx_for_test((position[0] / 256) as u16);
    actor.position.set_ry_for_test((position[1] / 256) as u16);
    actor
        .position
        .set_sub_x_for_test(SimFixed::from_num(position[0] % 256));
    actor
        .position
        .set_sub_y_for_test(SimFixed::from_num(position[1] % 256));
    actor
        .position
        .set_exact_z_leptons_for_test(Some(position[2]));
}


fn emission_object_ids(fixture: &SuppliedFootFixture, case: &Value) -> BTreeMap<String, u64> {
    let mut ids = case["original_actor_prefix"]["actors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pointer| {
            (
                pointer.as_str().unwrap().to_owned(),
                fixture.id(pointer).unwrap(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut next = ids.len() as u64 + 1;
    for event in case["events"].as_array().unwrap() {
        if event["kind"] == "bullet_ctor" || event["kind"] == "anim_ctor" {
            assert!(
                ids.insert(event["this"].as_str().unwrap().to_owned(), next)
                    .is_none()
            );
            next += 1;
        }
    }
    ids
}

fn recorded_ids(ids: &BTreeMap<String, u64>, list: &Value) -> Vec<u64> {
    let pointers = list["actors"].as_array().unwrap();
    assert_eq!(pointers.len() as u64, list["count"].as_u64().unwrap());
    pointers
        .iter()
        .map(|pointer| ids[pointer.as_str().unwrap()])
        .collect()
}

fn assert_memberships(sim: &Simulation, expected: &Value, ids: &BTreeMap<String, u64>, name: &str) {
    assert_eq!(
        sim.logic_order(),
        recorded_ids(ids, &expected["logic"]),
        "{name}: ordered live Logic"
    );
    assert_eq!(
        sim.substrate.pending_delete.object_ids(),
        recorded_ids(ids, &expected["deferred"]),
        "{name}: ordered deferred finalization"
    );
    assert_eq!(
        sim.substrate
            .anims
            .iter()
            .map(|(&id, _)| id)
            .collect::<Vec<_>>(),
        recorded_ids(ids, &expected["anims"]),
        "{name}: physical Anim vector"
    );
    assert_eq!(
        sim.projectiles
            .iter()
            .map(|(&id, _)| id)
            .collect::<Vec<_>>(),
        recorded_ids(ids, &expected["bullets"]),
        "{name}: physical Bullet vector"
    );
    for (index, layer) in expected["display"].as_array().unwrap().iter().enumerate() {
        let layer_id = DisplayLayer::from_index(index as u8).unwrap();
        let mut members = sim.display_layers().members(layer_id).to_vec();
        let mut native = recorded_ids(ids, layer);

        if layer_id == DisplayLayer::GROUND {
            members.sort_unstable();
            native.sort_unstable();
        }
        assert_eq!(members, native, "{name}: Display layer{index}");
    }
}

fn assert_target(fixture: &SuppliedFootFixture, expected: &Value, name: &str) {
    let id = fixture.id(&expected["pointer"]).unwrap();
    let target = fixture.sim.substrate.entities.get(id).unwrap();
    let position = position_world_coord(&target.position);
    assert_eq!(
        [position.x, position.y, position.z],
        xyz(&expected["position"]),
        "{name}: target XYZ"
    );
    assert_eq!(
        target.health.current(),
        signed(&expected["health"]),
        "{name}: MTNK damage"
    );
    assert_eq!(
        target.mission.current().raw(),
        signed(&expected["mission"]),
        "{name}: MTNK mission"
    );
    assert_eq!(
        target.mission.queued().raw(),
        signed(&expected["queued"]),
        "{name}: MTNK queue"
    );
    assert_eq!(
        target.attack_target.target(),
        fixture.target(&expected["target"]),
        "{name}: synchronous MTNK retaliation target"
    );
    assert_eq!(
        target.on_bridge(),
        expected["on_bridge"] != 0,
        "{name}: target layer"
    );
    assert_eq!(
        target.lifecycle.object_alive(),
        expected["alive"] != 0,
        "{name}: target alive"
    );
    assert_eq!(
        target.lifecycle.in_limbo(),
        expected["limbo"] != 0,
        "{name}: target limbo"
    );
}

fn assert_emission_boundary(
    fixture: &SuppliedFootFixture,
    expected: &Value,
    ids: &BTreeMap<String, u64>,
    name: &str,
) {
    assert_source(fixture, &expected["source"], name);
    assert_target(fixture, &expected["target"], name);
    assert_memberships(&fixture.sim, &expected["memberships"], ids, name);
}

fn assert_fired_bullet(
    fixture: &SuppliedFootFixture,
    event: &Value,
    ids: &BTreeMap<String, u64>,
    name: &str,
) {
    let expected = &event["bullet_after"];
    let bullet = fixture
        .sim
        .projectiles
        .get(ids[expected["pointer"].as_str().unwrap()])
        .unwrap();
    assert_eq!(
        [
            bullet.position().x,
            bullet.position().y,
            bullet.position().z
        ],
        xyz(&expected["position"]),
        "{name}: native Bullet launch XYZ"
    );
    assert_eq!(
        bullet.source_id(),
        fixture.id(&expected["owner"]).unwrap(),
        "{name}: Bullet owner"
    );
    assert_eq!(
        bullet.target(),
        ProjectileTarget::Entity(fixture.id(&expected["target"]).unwrap()),
        "{name}: Bullet target"
    );
    assert_eq!(
        bullet.payload().base_damage,
        signed(&expected["damage"]),
        "{name}: M60 raw damage"
    );
    assert_eq!(
        fixture
            .sim
            .interner
            .resolve(bullet.payload().installed_weapon().unwrap()),
        expected["weapon"]["name"].as_str().unwrap(),
        "{name}: weapon identity"
    );
    assert_eq!(
        fixture.sim.interner.resolve(bullet.payload().warhead),
        expected["warhead"]["name"].as_str().unwrap(),
        "{name}: warhead identity"
    );
    assert_eq!(
        bullet.in_logic_vector(),
        expected["logic_registered"] != 0,
        "{name}: Bullet Logic flag"
    );
    for (actual, expected) in bullet
        .velocity()
        .native()
        .iter()
        .zip(expected["velocity_f64_bits"].as_array().unwrap())
    {
        let bits = u64::from_str_radix(expected.as_str().unwrap(), 16)
            .unwrap()
            .swap_bytes();
        assert_eq!(actual.bits(), bits, "{name}: original Bullet velocity bits");
    }
}

fn assert_recorded_anim_states(
    fixture: &SuppliedFootFixture,
    case: &Value,
    ids: &BTreeMap<String, u64>,
    memberships: &Value,
    event_end: usize,
    name: &str,
) {
    let events = case["events"].as_array().unwrap();
    for pointer in memberships["anims"]["actors"].as_array().unwrap() {
        let constructor = events
            .iter()
            .find(|event| event["kind"] == "anim_ctor" && event["this"] == *pointer)
            .unwrap();
        let latest = events[..event_end]
            .iter()
            .rev()
            .find(|event| event["kind"] == "anim_ai" && event["this"] == *pointer);
        let context = format!(
            "{name}: {} {} id {} original AI frame {}",
            constructor["name"].as_str().unwrap(),
            pointer.as_str().unwrap(),
            ids[pointer.as_str().unwrap()],
            latest.map_or_else(
                || "not visited".to_owned(),
                |event| event["frame"].to_string()
            )
        );

        let expected = if let Some(event) = latest {
            &event["anim_after"]
        } else {
            &events
                .iter()
                .find(|event| event["kind"] == "anim_ai" && event["this"] == *pointer)
                .unwrap()["anim_before"]
        };
        let anim = fixture
            .sim
            .substrate
            .anims
            .get(ids[pointer.as_str().unwrap()])
            .unwrap();
        assert_eq!(
            fixture.sim.interner.resolve(anim.type_id()),
            constructor["name"].as_str().unwrap(),
            "{name}: Anim type"
        );
        assert_eq!(
            [
                anim.world_coord().x,
                anim.world_coord().y,
                anim.world_coord().z
            ],
            xyz(&expected["location"]),
            "{name}: retained Anim XYZ"
        );
        assert_eq!(
            anim.draw_flags(),
            expected["draw_flags"].as_u64().unwrap() as u32,
            "{name}: Anim draw flags"
        );
        assert_eq!(
            anim.z_adjust(),
            signed(&expected["z_adjust"]),
            "{name}: Anim z adjust"
        );
        let owner = events[..event_end]
            .iter()
            .rev()
            .find(|event| event["kind"] == "anim_attach" && event["this"] == *pointer)
            .and_then(|event| {
                let raw = event["args"][0].as_u64().unwrap();
                (raw != 0).then(|| fixture.id(&json!(format!("0x{raw:x}"))).unwrap())
            });
        assert_eq!(anim.owner_entity(), owner, "{name}: Anim attachment");
        let expected = &expected["runtime"];
        let runtime = &anim.runtime();
        for (actual, key) in [
            (runtime.current_frame, "current_frame"),
            (runtime.frame_step, "frame_step"),
            (i32::from(runtime.delay_remaining), "delay_remaining"),
            (i32::from(runtime.rate_reload), "rate_reload"),
            (i32::from(runtime.loop_remaining), "loop_remaining"),
        ] {
            assert_eq!(actual, signed(&expected[key]), "{name}: Anim {key}");
        }
        for (actual, key) in [
            (runtime.first_ai_guard, "first_ai_guard"),
            (runtime.constructor_reverse, "constructor_reverse"),
            (runtime.inactive, "inactive"),
            (runtime.paused, "paused"),
        ] {
            assert_eq!(actual, expected[key] != 0, "{context}: Anim {key}");
        }
        assert_eq!(
            [
                runtime.frame_timer.start_frame(),
                runtime.frame_timer.duration()
            ],
            [
                signed(&expected["frame_timer"][0]),
                signed(&expected["frame_timer"][1])
            ],
            "{name}: original Anim clock"
        );
    }
}
