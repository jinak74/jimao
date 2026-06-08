use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::ObjectAiCtx;

fn one_hornet() -> (
    crate::sim::world::Simulation,
    crate::rules::ruleset::RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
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
    let plane = sim
        .spawn_object_with_overlay_registry("HORNET", "Americans", 15, 15, 0, &rules, &registry)
        .unwrap();
    (sim, rules, registry, plane)
}

#[test]
fn an_aircraft_mission_runs_its_foot_handler_and_rearms_the_timer() {
    for mission in [
        MissionType::Capture,
        MissionType::Sabotage,
        MissionType::Eaten,
        MissionType::Rescue,
    ] {
        let (mut sim, rules, registry, plane) = one_hornet();
        let entity = sim.substrate.entities.get_mut(plane).unwrap();

        let initial_state = u32::from(mission == MissionType::Rescue);
        entity
            .mission
            .set_current_for_test(MissionId::from_known(mission), initial_state);
        assert!(entity.mission_handler_due(0));

        let mut ctx = ObjectAiCtx {
            overlay_registry: Some(&registry),
            ..ObjectAiCtx::default()
        };
        assert!(super::dispatch_mission(&mut sim, plane, &rules, &mut ctx).is_none());

        let entity = sim.substrate.entities.get(plane).unwrap();
        assert!(
            !entity.mission_handler_due(0),
            "{mission:?} must write the dispatch epilogue"
        );
        if mission == MissionType::Rescue {

            assert_eq!(
                entity.mission.current(),
                MissionId::from_known(MissionType::AreaGuard),
                "Rescue hands the aircraft to Area Guard"
            );
        }
    }
}

#[test]
fn an_aircraft_on_rescue_runs_the_body_and_gets_no_home_cell() {
    let (mut sim, rules, registry, plane) = one_hornet();
    let entity = sim.substrate.entities.get_mut(plane).unwrap();
    entity
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::Rescue), 0);
    assert!(entity.mission_handler_due(0));

    let mut ctx = ObjectAiCtx {
        overlay_registry: Some(&registry),
        ..ObjectAiCtx::default()
    };
    assert!(super::dispatch_mission(&mut sim, plane, &rules, &mut ctx).is_none());

    let entity = sim.substrate.entities.get(plane).unwrap();
    assert_eq!(
        entity.mission.handler_state(),
        1,
        "the shared body runs and takes the house-return arm"
    );
    assert_eq!(
        entity.navigation.nav_com(),
        None,
        "the aircraft has no house home cell"
    );
}
