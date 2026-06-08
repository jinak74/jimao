use super::tick_aircraft_missions;
use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::ammo::TechnoAmmo;
use crate::sim::combat::TargetKind;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;
use crate::sim::mission::leaf::MissionLeafState;
use crate::sim::mission::{MissionCom, MissionId};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::Simulation;
use crate::sim::world::object_ai_post_movement_promote_one;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_next_stable_object_id_for_test;
use serde_json::Value;

fn fixture(input: &Value) -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=150\nSpeed=8\nAmmo=2\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();

    let mut sim = Simulation::with_seed(0);
    let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 10, 10);
    entity.set_category_for_test(EntityCategory::Aircraft);
    entity.mission_leaf =
        MissionLeafState::aircraft_raw_for_test(u8::from(input["latch_6d2"].as_bool().unwrap()), 1);
    entity.mission = MissionCom::at_frame(0);
    let mut ammo = TechnoAmmo::new(2);
    ammo.set_current_for_test(input["ammo"].as_i64().unwrap() as i32);
    if input["pending"].as_bool().unwrap() {
        ammo.begin_release();
    }
    entity.install_ammo_for_test(Some(ammo));
    entity.locomotor = Some(LocomotorState::from_object_type(
        rules.object("ORCA").unwrap(),
        0,
    ));

    let raw = input["mission"].as_i64().unwrap_or(1) as i32;
    entity
        .mission
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_raw(raw),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
    sim.substrate.entities.insert(entity);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 2);
    *sim.interner = test_interner();
    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.smudge_grid.as_ref(),
        vec![1],
    );
    (sim, rules)
}

fn assert_native(sim: &Simulation, row: &Value) {
    let entity = sim.substrate.entities.get(1).unwrap();
    let ammo = entity.ammo().unwrap();
    assert_eq!(
        ammo.current(),
        row["ammo"].as_i64().unwrap() as i32,
        "{row}"
    );
    assert_eq!(
        ammo.release_pending(),
        row["pending"].as_bool().unwrap(),
        "{row}"
    );
    assert_eq!(
        entity.mission_leaf.as_aircraft().unwrap().action_latch() != 0,
        row["latch_6d2"].as_bool().unwrap(),
        "{row}"
    );
}

#[test]
fn aircraft_queued_order_debit_observes_successful_and_blocked_commence() {
    for action in [false, true] {
        let input = serde_json::json!({"ammo":2,"pending":true,"latch_6d2":action});
        let (mut sim, rules) = fixture(&input);
        sim.mission_queue_exact(
            1,
            MissionId::from_raw(2),
            0,
            0,
            &crate::sim::mission::authority::LiveReadyInputProvider {
                rules: crate::rules::ruleset::RuleSet::empty_for_test(),
            },
        )
        .unwrap();
        object_ai_post_movement_promote_one(
            &mut sim.substrate,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            &rules,
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        let ammo = entity.ammo().unwrap();
        assert_eq!(entity.mission.current().raw(), if action { 1 } else { 2 });
        assert_eq!(ammo.current(), if action { 2 } else { 1 });
        assert_eq!(ammo.release_pending(), action);
    }
}

#[test]
fn aircraft_pending_charge_is_hashed_and_init_does_not_clear_it() {
    let input = serde_json::json!({"ammo":2,"pending":false,"latch_6d2":true});
    let (mut sim, rules) = fixture(&input);
    let before = sim.state_hash();
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.ammo_mut().unwrap().begin_release();
    assert_ne!(before, sim.state_hash());
    tick_aircraft_missions(&mut sim, &rules);
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(entity.ammo().unwrap().release_pending());
    assert_eq!(entity.ammo().unwrap().current(), 2);
    assert_eq!(entity.mission_leaf.as_aircraft().unwrap().action_latch(), 0);
}

#[test]
fn failed_strike_fire_error_releases_nothing() {
    let input = serde_json::json!({"ammo":1,"pending":false,"latch_6d2":false});
    let (mut sim, rules) = fixture(&input);
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.mission.set_handler_state(4);
    entity
        .attack_target
        .set_for_test(Some(TargetKind::Cell(10, 9)));
    tick_aircraft_missions(&mut sim, &rules);
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(entity.ammo().unwrap().current(), 1);
    assert!(!entity.ammo().unwrap().release_pending());
    assert_eq!(crate::sim::aircraft::attack_state(entity), Some(5));
    assert!(entity.attack_target.target().is_some());
}
