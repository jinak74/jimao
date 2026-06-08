use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;

fn infantry() -> GameEntity {
    let mut e = GameEntity::test_default(1, "E1", "Allies", 5, 5);
    e.set_category_for_test(EntityCategory::Infantry);
    e.mission_leaf =
        crate::sim::mission::leaf::MissionLeafState::for_entity_category(EntityCategory::Infantry);
    e
}

fn set_mission(entity: &mut GameEntity, mission: MissionType) {
    entity
        .mission
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_known(mission),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
}

fn sim_with(entity: GameEntity) -> Simulation {
    let mut sim = Simulation::new();
    sim.substrate.entities.insert(entity);
    *sim.interner = crate::sim::intern::test_interner();
    sim
}

#[test]
fn armed_teleport_destination_requires_the_current_cell_inputs() {
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=CLEG\n[CLEG]\nSpeed=5\nMovementZone=Infantry\n\
         Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    let id = sim
        .construct_object_limbo_at_height(
            "CLEG",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    actor.lifecycle.set_in_limbo_for_test(false);
    set_mission(actor, MissionType::Guard);
    assert!(
        actor.infantry.is_some(),
        "fixture must reach the Infantry setter"
    );
    actor.install_teleport_state_for_test(Some(TeleportState::for_test(
        TeleportPhase::Relocate,
        12,
        10,
        16,
    )));
    assert_eq!(super::super::motion_query::is_moving(actor), Some(true));
    let before = serde_json::to_value(&*actor).unwrap();
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(sim.resolved_terrain.is_none());
    assert!(
        !infantry_destination_inputs_available(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            id,
            NavTargetRef::cell(13, 10),
            &rules,
            None,
        ),
        "armed Teleport must require its physical current Cell"
    );
    assert_eq!(
        serde_json::to_value(sim.substrate.entities.get(id).unwrap()).unwrap(),
        before
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

#[test]
fn deploy_doing_head_refuses_a_human_owner_without_both_flags() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nSpeed=4\nFraidycat=yes\n",
    ))
    .unwrap();
    let doing = *DEPLOY_DOINGS.start() + 1;
    assert_eq!(
        crate::rules::infantry_sequence::scatter_allowed_by_doing(doing),
        Some(true)
    );
    for human in [false, true] {
        for flags in [
            ScatterFlags::new(false, false),
            ScatterFlags::new(true, false),
        ] {
            let mut man = infantry();
            man.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
            man.mission_leaf.set_infantry_doing_verified(doing).unwrap();
            let owner = man.owner();
            let mut sim = sim_with(man);
            sim.houses
                .register(HouseState::new(owner, 0, None, human, 0, 10));
            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
            );
            let admitted = sim.infantry_scatter_admitted(1, flags, &rules).unwrap();
            assert_eq!(admitted, !human, "human={human} flags={flags:?}");
        }
    }
}

#[test]
fn scatter_order_whose_body_fails_is_refused() {
    let mut man = infantry();
    man.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
    man.lifecycle.set_object_alive_for_test(true);
    man.lifecycle.set_in_limbo_for_test(false);
    let mut sim = sim_with(man);
    let rng = sim.scenario_rng.native_state_hex();
    let applied = sim.apply_command(
        "Allies",
        &crate::sim::command::Command::Scatter { entity_id: 1 },
        None,
    );
    assert!(!applied);
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
}

#[test]
fn infantry_can_order_its_authored_ground_locomotors() {
    for clsid in [
        "{55D141B8-DB94-11D1-AC98-006008055BB5}",
        "{4A582742-9839-11D1-B709-00A024DDAFD1}",
        "{4A582741-9839-11D1-B709-00A024DDAFD1}",
        "{2BEA74E1-7CCA-11D3-BE14-00104B62A16C}",
    ] {
        let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            &format!(
                "[InfantryTypes]\n0=GI\n[GI]\nStrength=100\nSpeed=4\nSpeedType=Foot\nMovementZone=Infantry\nLocomotor={clsid}\n"
            ),
        );
        let id = sim
            .spawn_object("GI", "Americans", 15, 15, 0, &rules)
            .unwrap();
        let requested = NavTargetRef::cell(15, 21);
        assert!(
            sim.assign_infantry_destination(
                id,
                requested,
                &rules,
                Some(&registry),
                &mut FrameEffects::default()
            )
            .unwrap(),
            "{clsid}"
        );
        let actor = sim.entities().get(id).unwrap();
        assert_eq!(actor.navigation.nav_com(), Some(requested));
        assert_eq!(super::super::motion_query::is_moving(actor), Some(true));
    }
}
