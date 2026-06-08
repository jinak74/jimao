use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::{FrameEffects, ObjectAiCtx};

fn latch(sim: &crate::sim::world::Simulation, id: u64) -> u8 {
    let plane = sim.substrate.entities.get(id).unwrap();
    plane.mission_leaf.as_aircraft().unwrap().action_latch()
}

fn two_hornets() -> (
    crate::sim::world::Simulation,
    crate::rules::ruleset::RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    u64,
    u64,
) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules("");
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let house = sim.interner.intern(name);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house,
                index as i32,
                None,
                index == 0,
                0,
                10,
            ));
    }
    let mut spawn = |owner: &str, rx: u16| {
        sim.spawn_object_with_overlay_registry("HORNET", owner, rx, 15, 0, &rules, &registry)
            .unwrap()
    };
    let plane = spawn("Americans", 15);
    let other = spawn("Russians", 18);
    (sim, rules, registry, plane, other)
}

#[test]
fn a_latch_left_by_a_restore_clears_at_the_next_ai_head() {
    let (mut sim, rules, registry, plane, attacker) = two_hornets();
    sim.substrate
        .mission_assign_exact(plane, MissionId::from_known(MissionType::Guard), 0)
        .unwrap();
    sim.substrate.mission_commence_exact(plane, 0).unwrap();

    assert!(sim.override_mission_on_damage_response(
        plane,
        attacker,
        &rules,
        &mut FrameEffects::default(),
    ));

    let entity = sim.substrate.entities.get_mut(plane).unwrap();
    assert_eq!(
        entity.mission.current(),
        MissionId::from_known(MissionType::Attack)
    );
    entity.mission_leaf.set_aircraft_action_latch(true);
    sim.mission_restore_represented(plane, &rules, &mut FrameEffects::default())
        .unwrap();
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(
        entity.mission.current(),
        MissionId::from_known(MissionType::Guard)
    );
    assert_eq!(latch(&sim, plane), 1, "Restore leaves the latch");
    assert!(!mission_ready_to_commence(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        plane,
        &rules
    ));

    let mut ctx = ObjectAiCtx {
        overlay_registry: Some(&registry),
        ..ObjectAiCtx::default()
    };
    sim.object_ai_visit_one(plane, Some(&rules), &mut ctx);
    assert_eq!(latch(&sim, plane), 0, "the AI head clears it");
    assert!(mission_ready_to_commence(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        plane,
        &rules
    ));
}

#[test]
fn the_ai_head_keeps_the_latch_only_on_the_tables_four_missions() {
    let kept = [1, 27, 30, 31];
    for raw in -2..=33 {
        let mut plane = crate::sim::game_entity::GameEntity::test_default_of_category(
            1,
            "ORCA",
            "Americans",
            0,
            0,
            EntityCategory::Aircraft,
        );
        plane.mission_leaf =
            crate::sim::mission::leaf::MissionLeafState::aircraft_raw_for_test(1, 1);
        plane
            .mission
            .set_current_for_test(MissionId::from_raw(raw), 0);
        super::ai_head_latch_clear(&mut plane);
        assert_eq!(
            plane.mission_leaf.as_aircraft().unwrap().action_latch(),
            u8::from(kept.contains(&raw)),
            "+0xAC {raw}"
        );
    }
}

#[test]
fn the_detach_sweep_restarts_a_restored_aircraft_patrol() {
    let (mut sim, rules, _registry, plane, target) = two_hornets();
    let entity = sim.substrate.entities.get_mut(plane).unwrap();
    entity
        .mission
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_known(MissionType::Attack),
            suspended: MissionId::from_known(MissionType::Patrol),
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 6,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
    entity.mission_leaf.set_aircraft_action_latch(true);
    entity
        .attack_target
        .set_for_test(Some(TargetKind::Entity(target)));

    sim.stop_all_targeting_on_detach(target, &rules, &mut FrameEffects::default());
    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(
        entity.mission.current(),
        MissionId::from_known(MissionType::Patrol)
    );
    assert_eq!(entity.mission.handler_state(), 0);
    assert_eq!(latch(&sim, plane), 0);
}
