use super::{
    BuildQueueState, ProductionCategory, build_options_for_owner, cancel_production_for_owner,
    credits_for_owner, dispatch_production_changes_for_tests, enqueue_by_type,
    queue_view_for_owner, ready_buildings_for_owner, suspend_production,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::pathfinding::PathGrid;
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
use crate::sim::world::{SimSoundEvent, Simulation};

use super::tests::{
    arm_build_via, basic_infantry_rules, basic_multi_queue_rules, build_catalog_rules,
    production_modifier_rules, spawn_structure, water_terrain,
};
use crate::sim::world::cost_of;
use crate::sim::world::encode_place_mobile_record;
use crate::sim::world::encode_place_record;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::intern_rule_type_ids;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::owned_object_counts;
use crate::sim::world::rng_state;

fn factory_constructor_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=E1\n1=E2\n\
         [VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=GAPILE\n1=GAWEAP\n\
         [E1]\nCost=200\nStrength=100\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
         [E2]\nCost=300\nStrength=125\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
         [MTNK]\nCost=700\nStrength=300\nSpeed=6\nTechLevel=1\nOwner=Americans\n\
         [GAPILE]\nOwner=Americans\nFactory=InfantryType\n\
         [GAWEAP]\nOwner=Americans\nFactory=UnitType\n",
    ))
    .expect("factory constructor rules")
}

fn busy_factory_exit_world() -> Option<(Simulation, RuleSet, InternedId)> {
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    let mut sim = Simulation::with_seed(0x4444_B300);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    for (id, cell) in [(1, (6, 6)), (2, (10, 20)), (3, (20, 10))] {
        spawn_structure(&mut sim, &rules, id, "Americans", "GAWEAP", cell.0, cell.1);
    }
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![1, 3, 2]);
    sim.production.set_primary_factory_for_test(1);
    busy_factory_exit_mission(&mut sim, 1, crate::sim::mission::MissionType::Unload);
    for (id, archive) in [(1, (8, 8)), (2, (12, 24)), (3, (24, 14))] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_archive_target(Some(crate::sim::combat::TargetKind::Cell(
                archive.0, archive.1,
            )));
    }
    Some((sim, rules, owner))
}

fn busy_factory_exit_mission(
    sim: &mut Simulation,
    building: u64,
    mission: crate::sim::mission::MissionType,
) {
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .mission
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: crate::sim::mission::MissionId::from_known(mission),
            suspended: crate::sim::mission::MissionId::NONE,
            queued: crate::sim::mission::MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
}

fn busy_factory_exit_product(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    attached: bool,
) -> u64 {
    if !attached {
        arm_build_via(
            sim,
            rules,
            "Americans",
            "MTNK",
            ProductionCategory::Vehicle,
            70,
        );
        assert!(
            sim.production
                .factories_mut()
                .test_arm_ready(owner, ProductionCategory::Vehicle)
        );
        return super::factory_lifecycle::active_entity_id(
            &sim.substrate.entities,
            &sim.production,
            owner,
            ProductionCategory::Vehicle,
        )
        .unwrap();
    }
    let type_id = sim.intern("MTNK");
    let cost = cost_of(
        &sim.interner,
        &sim.houses,
        owner,
        rules.object("MTNK").unwrap(),
        rules,
    );
    sim.production
        .factories_mut_for_test()
        .create_building_factory_for_test(1, owner, ProductionCategory::Vehicle, type_id, 70, cost);
    let product = super::factory_lifecycle::start_active_production(
        sim,
        rules,
        super::factory::FactoryHolder::Building(1),
        type_id,
        &mut crate::sim::world::FrameEffects::default(),
        false,
    )
    .unwrap();
    let factory = sim.production.factories_mut().test_first_mut().unwrap();
    factory.set_progress_for_test(super::PRODUCTION_STEPS);
    factory.set_balance_for_test(0);
    factory.set_suspended_for_test(true);
    product
}

fn busy_factory_exit_attempt(
    sim: &mut Simulation,
    rules: &RuleSet,
    _owner: InternedId,
    product: u64,
) -> Option<u64> {
    (super::production_queue::exit_produced_object(
        sim,
        rules,
        1,
        product,
        (0, 0),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ) == crate::sim::ai_base_building::BuildingExit::Placed)
        .then_some(product)
}

fn assert_busy_factory_exit_receiver(
    sim: &Simulation,
    rules: &RuleSet,
    product: u64,
    receiver: u64,
) {
    let producer = sim.substrate.entities.get(receiver).unwrap();
    let expected = crate::sim::movement::building_exit_coordinate(
        crate::sim::movement::ground_pose::position_world_coord(&producer.position),
        rules.object(sim.resolve(producer.type_ref())).unwrap(),
        || {
            crate::sim::movement::ground_pose::object_get_coords(
                producer,
                sim.resolved_terrain.as_ref(),
            )
        },
    );
    let placed = sim.substrate.entities.get(product).unwrap();
    assert_eq!(
        crate::sim::movement::ground_pose::position_world_coord(&placed.position),
        expected,
        "the existing coordinate owner uses the chosen receiver's supplied pose"
    );
    assert_eq!(placed.archive_target(), producer.archive_target());
    assert!(!placed.lifecycle.in_limbo());
    assert_eq!(
        producer.mission.queued().known(),
        Some(crate::sim::mission::MissionType::Unload)
    );
}

#[test]
fn busy_factory_exit_player_uses_house_order_without_moving_primary() {
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    assert_eq!(sim.houses[&owner].base_projection().buildings(), [1, 3, 2]);
    assert_eq!(
        sim.substrate
            .entities
            .values()
            .map(|entity| entity.stable_id())
            .collect::<Vec<_>>(),
        [1, 2, 3],
        "House order is deliberately different from storage/object order"
    );
    let product = busy_factory_exit_product(&mut sim, &rules, owner, false);
    let rng = sim.scenario_rng.logical_state();
    assert!(dispatch_production_changes_for_tests(&mut sim, &rules));
    assert_busy_factory_exit_receiver(&sim, &rules, product, 3);
    assert_eq!(sim.scenario_rng.logical_state(), rng);
    assert!(sim.production.is_primary_factory(1));
    assert!(sim.production.factories().is_empty());
    assert!(!sim.object_placement_scope_active());
}

#[test]
fn busy_factory_exit_skips_attached_different_type_and_non_guard_buildings() {
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    spawn_structure(&mut sim, &rules, 4, "Americans", "NAWEAP", 20, 20);
    spawn_structure(&mut sim, &rules, 5, "Americans", "GAWEAP", 24, 20);
    busy_factory_exit_mission(&mut sim, 3, crate::sim::mission::MissionType::Move);

    let guard = &mut sim.substrate.entities.get_mut(5).unwrap().mission;
    guard.apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
        current: crate::sim::mission::MissionId::NONE,
        suspended: crate::sim::mission::MissionId::NONE,
        queued: crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
    });
    let mtnk = sim.intern("MTNK");
    sim.production
        .factories_mut_for_test()
        .create_building_factory_for_test(2, owner, ProductionCategory::Vehicle, mtnk, 90, 700);
    let attached = sim.production.factories().building_factory(2).cloned();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![1, 2, 4, 3, 5]);
    let product = busy_factory_exit_product(&mut sim, &rules, owner, false);
    assert!(dispatch_production_changes_for_tests(&mut sim, &rules));
    assert_busy_factory_exit_receiver(&sim, &rules, product, 5);
    assert_eq!(
        sim.production.factories().building_factory(2),
        attached.as_ref(),
        "any non-null +524 excludes that candidate without changing its factory"
    );
    assert!(sim.production.factories().building_factory(5).is_none());
    assert!(sim.production.is_primary_factory(1));
}

#[test]
fn ares_busy_factory_exit_takes_another_type_that_can_build_the_product() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    spawn_structure(&mut sim, &rules, 4, "Americans", "NAWEAP", 20, 20);
    busy_factory_exit_mission(&mut sim, 4, crate::sim::mission::MissionType::Guard);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![1, 4, 3, 2]);
    let product = busy_factory_exit_product(&mut sim, &rules, owner, false);
    assert!(dispatch_production_changes_for_tests(&mut sim, &rules));
    assert_busy_factory_exit_receiver(&sim, &rules, product, 4);
}

#[test]
fn sentinel_place_success_keeps_the_indexed_empty_factory() {
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    let product = busy_factory_exit_product(&mut sim, &rules, owner, false);
    let mut selection =
        super::ProductionSelection::for_type(&rules, rules.object("MTNK").unwrap()).unwrap();
    selection.rtti = 1;
    let record = encode_place_record(&sim.session, &sim.houses, owner, selection, (0, 0)).unwrap();
    assert!(sim.apply_command(
        "Americans",
        &crate::sim::command::Command::SynchronizedRecord { record },
        Some(&rules)
    ));
    assert!(!sim.substrate.entities.get(product).unwrap().in_limbo());

    let factory = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Vehicle)
        .expect("indexed completion keeps the empty Factory");
    assert!(factory.object.is_none());
}

#[test]
fn sentinel_place_failed_exit_keeps_a_mismatched_paid_head() {
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![1]);
    let product = busy_factory_exit_product(&mut sim, &rules, owner, false);
    let credits = sim.houses[&owner].economy().credits();
    let selection =
        super::ProductionSelection::for_type(&rules, rules.object("HTNK").unwrap()).unwrap();
    let record = encode_place_record(&sim.session, &sim.houses, owner, selection, (0, 0)).unwrap();
    assert!(!sim.apply_command(
        "Americans",
        &crate::sim::command::Command::SynchronizedRecord { record },
        Some(&rules)
    ));

    assert_eq!(sim.houses[&owner].economy().credits(), credits);
    assert!(sim.substrate.entities.contains(product));
    assert_eq!(
        sim.production
            .factories()
            .view(owner, ProductionCategory::Vehicle)
            .unwrap()
            .complete_object()
            .unwrap()
            .entity_id,
        Some(product)
    );
}

#[test]
fn busy_factory_exit_restores_building_attachment_after_success() {
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    let product = busy_factory_exit_product(&mut sim, &rules, owner, true);
    let registry = sim.production.factories().clone();
    let credits = sim.houses[&owner].economy().credits();
    let next_id = sim.next_stable_object_id();
    assert_eq!(
        busy_factory_exit_attempt(&mut sim, &rules, owner, product),
        Some(product)
    );
    assert_busy_factory_exit_receiver(&sim, &rules, product, 3);
    assert_eq!(*sim.production.factories(), registry);
    assert!(sim.production.factories().building_factory(3).is_none());
    assert_eq!(sim.houses[&owner].economy().credits(), credits);
    assert_eq!(sim.next_stable_object_id(), next_id);
    assert!(sim.production.is_primary_factory(1));
    assert!(!sim.object_placement_scope_active());
}

#[test]
fn busy_factory_exit_attachment_owner_preserves_identity_and_rejects_occupied_target() {
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    let product = busy_factory_exit_product(&mut sim, &rules, owner, true);
    let mtnk = sim.intern("MTNK");
    let cost = cost_of(
        &sim.interner,
        &sim.houses,
        owner,
        rules.object("MTNK").unwrap(),
        &rules,
    );
    sim.production
        .factories_mut_for_test()
        .create_building_factory_for_test(3, owner, ProductionCategory::Vehicle, mtnk, 91, cost);
    let registry = sim.production.factories().clone();
    let source = sim.production.factories().building_factory(1).cloned();
    let credits = sim.houses[&owner].economy().credits();
    let next_id = sim.next_stable_object_id();
    for (from, to) in [(1, 3), (1, 1), (4, 2)] {
        assert!(
            !sim.production
                .edit_factories()
                .transfer_building_factory_attachment(from, to)
        );
        assert_eq!(*sim.production.factories(), registry);
    }
    assert!(
        sim.production
            .edit_factories()
            .transfer_building_factory_attachment(1, 2)
    );
    assert!(sim.production.factories().building_factory(1).is_none());
    assert_eq!(
        sim.production.factories().building_factory(2),
        source.as_ref(),
        "reattachment retains the existing Factory and its held object"
    );
    assert_eq!(source.unwrap().object().unwrap().entity_id, Some(product));
    assert!(
        sim.production
            .edit_factories()
            .transfer_building_factory_attachment(2, 1)
    );
    assert_eq!(*sim.production.factories(), registry);
    assert_eq!(sim.houses[&owner].economy().credits(), credits);
    assert_eq!(sim.next_stable_object_id(), next_id);
}

#[test]
fn busy_factory_exit_failed_chosen_receiver_returns_once_and_restores_attachment() {
    for attached in [false, true] {
        let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
            return;
        };
        let product = busy_factory_exit_product(&mut sim, &rules, owner, attached);

        sim.substrate
            .entities
            .get_mut(product)
            .unwrap()
            .lifecycle
            .set_cell_marked_for_test(true);
        let registry = sim.production.factories().clone();
        let credits = sim.houses[&owner].economy().credits();
        let next_id = sim.next_stable_object_id();
        let rng = (
            sim.main_rng.logical_state(),
            sim.scenario_rng.logical_state(),
            sim.mapgen_rng.logical_state(),
        );
        assert_eq!(
            busy_factory_exit_attempt(&mut sim, &rules, owner, product),
            None
        );
        let held = sim.substrate.entities.get(product).unwrap();
        assert!(held.lifecycle.in_limbo());
        assert_eq!(
            held.archive_target(),
            sim.substrate.entities.get(3).unwrap().archive_target(),
            "the first eligible receiver copies its archive before failing; no later receiver runs"
        );
        assert_eq!(*sim.production.factories(), registry);
        assert!(sim.production.factories().building_factory(3).is_none());
        assert_eq!(sim.houses[&owner].economy().credits(), credits);
        assert_eq!(sim.next_stable_object_id(), next_id);
        assert_eq!(
            (
                sim.main_rng.logical_state(),
                sim.scenario_rng.logical_state(),
                sim.mapgen_rng.logical_state()
            ),
            rng
        );
        assert!(!sim.object_placement_scope_active());
    }
}

#[test]
fn busy_factory_exit_without_an_alternate_refunds_player_product_and_promotes_queue() {
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![1]);
    let product = busy_factory_exit_product(&mut sim, &rules, owner, false);
    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "MTNK",
        ProductionCategory::Vehicle,
        71,
    );
    let credits = sim.houses[&owner].economy().credits();
    let refund = cost_of(
        &sim.interner,
        &sim.houses,
        owner,
        rules.object("MTNK").unwrap(),
        &rules,
    );
    assert!(!dispatch_production_changes_for_tests(&mut sim, &rules));

    assert!(!sim.substrate.entities.contains(product));
    assert_eq!(sim.houses[&owner].economy().credits(), credits + refund);
    let factory = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Vehicle)
        .unwrap();
    assert_eq!(factory.progress, 0);
    assert!(factory.queue.is_empty());
    let successor = factory.object.unwrap().entity_id.unwrap();
    assert!(successor > product);
    assert!(
        sim.substrate
            .entities
            .get(successor)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert!(sim.production.factories().building_factory(1).is_none());
}

#[test]
fn human_mobile_completion_retains_identity_until_next_frame_place() {
    let rules = factory_constructor_rules();
    let mut sim = Simulation::with_seed(0xFAC7_0002);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 14, 14);
    let owner = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(owner));
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E2",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let held = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap()
        .object
        .unwrap()
        .entity_id
        .unwrap();

    let completed_frame = (0..10_000)
        .find(|&frame| {
            sim.session.set_binary_frame_for_test(frame);
            sim.session.set_tick_for_test(u64::from(frame));
            super::publish_production_changes_for_tests(&mut sim, &rules, owner);
            super::step_factories(
                &mut sim.production,
                &sim.session,
                &sim.debug_tools,
                &mut sim.houses,
            );

            sim.production
                .factories()
                .view(owner, ProductionCategory::Infantry)
                .is_some_and(|factory| factory.complete_object().is_some())
        })
        .expect("the paid native step ladder completes");
    assert!(sim.pending_command_snapshot().is_empty());
    let session = &mut *sim.session;
    session.set_tick_for_test(session.tick() + 1);
    session.set_binary_frame_for_test(session.binary_frame().wrapping_add(1));
    super::publish_production_changes_for_tests(&mut sim, &rules, owner);
    let entity = sim.substrate.entities.get(held).unwrap();
    assert!(
        entity.lifecycle.in_limbo(),
        "Strip emits PLACE before Unlimbo"
    );
    assert!(!entity.seldom.in_logic_vector.is_member());
    let factory = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap();
    assert_eq!(factory.object.unwrap().entity_id, Some(held));
    assert_eq!(factory.queue.len(), 1, "StartNextQueued follows PLACE");
    let pending = sim.pending_command_snapshot();
    assert_eq!(pending.len(), 1);

    assert_eq!(pending[0].execute_tick, u64::from(completed_frame) + 1);
    super::publish_production_changes_for_tests(&mut sim, &rules, owner);
    assert_eq!(sim.pending_command_snapshot().len(), 1);
}

fn ready_infantry_prefix_world(
    rules: &RuleSet,
) -> (Simulation, InternedId, crate::sim::command::CommandEnvelope) {
    let mut sim = Simulation::with_seed(0xFAC7_0003);
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 14, 14);
    let owner = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(owner));
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(owner, ProductionCategory::Infantry)
    );

    let future = crate::sim::command::CommandEnvelope::new(
        owner,
        9,
        crate::sim::command::Command::Stop { entity_id: 999 },
    );
    sim.queue_command(future.clone());
    (sim, owner, future)
}

#[test]
fn completion_prefix_records_one_place_and_playback_consumes_its_copy() {
    let rules = factory_constructor_rules();
    let (mut live, owner, future) = ready_infantry_prefix_world(&rules);
    let held = live
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap()
        .object
        .unwrap()
        .entity_id
        .unwrap();
    let rally = crate::sim::command::CommandEnvelope::new(
        owner,
        1,
        crate::sim::command::Command::SetRally {
            rx: 20,
            ry: 20,
            producer_ids: vec![1],
        },
    );
    let visits = live.production.factories().strip_visits_for_test(owner);
    let expected_place = encode_place_mobile_record(
        &live.interner,
        &live.production,
        &live.session,
        &live.houses,
        owner,
        ProductionCategory::Infantry,
        &rules,
    )
    .unwrap();
    let mut output = live
        .advance_app_frame(
            std::slice::from_ref(&rally),
            &rules,
            67,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default().with_production_strip(&visits),
        )
        .unwrap();
    let admitted = output.take_admitted_commands();
    assert_eq!(
        admitted,
        [
            future.clone(),
            rally,
            crate::sim::command::CommandEnvelope::synchronized(expected_place, 0)
        ]
    );
    assert!(
        !live
            .substrate
            .entities
            .get(held)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert_eq!(
        live.substrate.entities.get(held).unwrap().archive_target(),
        Some(crate::sim::combat::TargetKind::Cell(20, 20))
    );
    let next = live
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap();
    assert!(next.queue.is_empty());
    let successor = next.object.unwrap().entity_id.unwrap();
    assert!(
        live.substrate
            .entities
            .get(successor)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert_eq!(
        live.pending_command_snapshot(),
        std::slice::from_ref(&future)
    );

    let (mut replay, _, _) = ready_infantry_prefix_world(&rules);
    let due = replay.take_due_replay_commands(admitted.clone());
    let mut replay_output = replay
        .advance_app_frame(
            &due,
            &rules,
            67,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default().with_production_strip(&visits),
        )
        .unwrap();
    assert_eq!(replay_output.take_admitted_commands(), admitted);
    assert_eq!(replay_output.tick.state_hash, output.tick.state_hash);
    assert_eq!(replay.pending_command_snapshot(), [future]);
    assert_eq!(
        replay
            .production
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .unwrap()
            .object
            .unwrap()
            .entity_id,
        Some(successor)
    );
}

#[test]
fn full_local_outlist_drops_strip_place_and_replay_keeps_it_dropped() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{FrameEffects, TickLane};

    let rules = factory_constructor_rules();
    let (mut live, owner, future) = ready_infantry_prefix_world(&rules);
    let held = live
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap()
        .object
        .unwrap()
        .entity_id
        .unwrap();
    let free = live.available_local_command_slots();
    let stop = CommandEnvelope::new(owner, 0, Command::Stop { entity_id: 999 });
    assert!(live.issue_local_commands(std::iter::repeat_n(stop, free)));

    let due = live.take_due_commands();
    assert!(due.is_empty());
    assert!(!live.issue_local_command(CommandEnvelope::new(
        owner,
        0,
        Command::LiveGameSpeed { speed: 6 },
    )));

    let saved = crate::util::save_codec::serialize(&live).unwrap();
    let mut loaded: Simulation = crate::util::save_codec::deserialize(&saved).unwrap();
    assert_eq!(
        loaded.pending_command_snapshot(),
        live.pending_command_snapshot()
    );
    assert!(!loaded.issue_local_command(CommandEnvelope::new(
        owner,
        0,
        Command::LiveGameSpeed { speed: 6 },
    )));

    let visits = live.production.factories().strip_visits_for_test(owner);
    let clears = std::cell::Cell::new(0);
    let mut clear = |_| clears.set(clears.get() + 1);
    let mut before_logic = |_: &Simulation| {
        assert_eq!(
            clears.get(),
            1,
            "request clear precedes the save boundary even after rejected append"
        )
    };
    let mut output = live
        .advance_app_frame(
            &due,
            &rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default()
                .with_production_strip(&visits)
                .with_production_request_cleared(&mut clear)
                .with_before_logic(&mut before_logic),
        )
        .unwrap();
    let admitted = output.take_admitted_commands();
    assert_eq!(admitted.len(), free + 1);
    assert_eq!(admitted[0], future);
    assert!(
        admitted[1..]
            .iter()
            .all(|command| matches!(command.payload, Command::Stop { .. }))
    );
    assert!(
        live.substrate
            .entities
            .get(held)
            .unwrap()
            .lifecycle
            .in_limbo()
    );
    assert_eq!(live.pending_command_snapshot(), [future.clone()]);

    let recorded = serde_json::to_vec(&admitted).unwrap();
    let admitted: Vec<CommandEnvelope> = serde_json::from_slice(&recorded).unwrap();
    let (mut replay, _, _) = ready_infantry_prefix_world(&rules);
    let due = replay.take_due_replay_commands(admitted.clone());
    let mut replay_output = replay
        .advance_app_frame(
            &due,
            &rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default().with_production_strip(&visits),
        )
        .unwrap();
    assert_eq!(replay_output.take_admitted_commands(), admitted);
    assert_eq!(replay_output.tick.state_hash, output.tick.state_hash);
    assert!(
        replay
            .substrate
            .entities
            .get(held)
            .unwrap()
            .lifecycle
            .in_limbo()
    );

    for (sim, playback) in [(&mut live, false), (&mut replay, true)] {
        let due = if playback {
            sim.take_due_replay_commands([])
        } else {
            sim.take_due_commands()
        };
        let mut next = sim
            .advance_app_frame(
                &due,
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default().with_production_strip(&visits),
            )
            .unwrap();
        assert!(next.take_admitted_commands().is_empty());
        assert!(
            sim.substrate
                .entities
                .get(held)
                .unwrap()
                .lifecycle
                .in_limbo()
        );
        assert_eq!(sim.pending_command_snapshot(), [future.clone()]);
    }
}

#[test]
fn factory_constructor_start_cancel_and_promotion_own_scenario_words() {
    let seed = 0xFAC7_0001;
    let rules = factory_constructor_rules();
    let mut sim = Simulation::with_seed(seed);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "GAWEAP", 14, 10);

    let mut expected = SimRng::new(seed);
    let mtnk_word = (expected.next_u32() & 0xFFFF) as u16;
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "MTNK",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let vehicle = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Vehicle)
        .and_then(|view| view.object.cloned())
        .expect("vehicle constructed at StartProduction");
    let vehicle_id = vehicle.entity_id.expect("Factory+0x58 identity");
    let vehicle_entity = sim.substrate.entities.get(vehicle_id).unwrap();
    assert!(vehicle_entity.lifecycle.in_limbo());
    assert!(!vehicle_entity.lifecycle.cell_marked());
    assert!(!vehicle_entity.seldom.in_logic_vector.is_member());
    assert!(!vehicle_entity.in_playfield());
    assert_eq!(vehicle_entity.techno_ctor_random_word(), mtnk_word);

    let e1_word = (expected.next_u32() & 0xFFFF) as u16;
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let infantry = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .and_then(|view| view.object.cloned())
        .expect("infantry constructed at StartProduction");
    let e1_id = infantry.entity_id.expect("Factory+0x58 identity");
    let e1_entity = sim.substrate.entities.get(e1_id).unwrap();
    assert!(e1_entity.lifecycle.in_limbo());
    assert!(!e1_entity.lifecycle.cell_marked());
    assert!(!e1_entity.seldom.in_logic_vector.is_member());
    assert!(!e1_entity.in_playfield());
    assert_eq!(e1_entity.techno_ctor_random_word(), e1_word);

    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E2",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected.logical_state(),
        "a queued tail has not reached StartProduction and must not construct"
    );

    let e2_word = (expected.next_u32() & 0xFFFF) as u16;
    assert!(cancel_production_for_owner(
        &mut sim,
        &rules,
        "Americans",
        crate::sim::production::ProductionCancellation::Type {
            type_id: "E1".into(),
            naval: false
        },
        false,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert!(sim.substrate.entities.get(e1_id).is_none());
    let promoted = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .and_then(|view| view.object.cloned())
        .expect("E2 promoted through StartNextQueued");
    let e2_id = promoted.entity_id.expect("promoted Factory+0x58 identity");
    assert_eq!(promoted.type_id, sim.interner.get("E2").unwrap());
    assert_eq!(
        sim.substrate
            .entities
            .get(e2_id)
            .unwrap()
            .techno_ctor_random_word(),
        e2_word
    );
    assert!(sim.substrate.entities.get(vehicle_id).is_some());
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}

#[test]
fn a_house_builds_only_up_to_its_own_tech_level() {
    let mut sim = Simulation::new();
    let rules = build_catalog_rules();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let americans = sim.interner.intern("Americans");
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 10, 10);
    let e1 = sim.interner.intern("E1");

    for (house_tech_level, listed_enabled) in [(0, None), (1, Some(true))] {
        sim.houses
            .get_mut(&americans)
            .unwrap()
            .set_tech_level_for_test(house_tech_level);
        let options = build_options_for_owner(&sim, &rules, "Americans");
        assert_eq!(
            options
                .iter()
                .find(|option| option.type_id == e1)
                .map(|option| option.enabled),
            listed_enabled,
            "house TechLevel {house_tech_level}"
        );
    }
}

#[test]
fn build_catalog_exposes_sidebar_categories_and_required_houses() {
    let mut sim = Simulation::new();
    let rules = build_catalog_rules();

    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);

    for (side, name) in [(0, "Americans"), (0, "Alliance")] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                id, side, None, true, 50_000, 10,
            ));
    }
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "GAWEAP", 12, 10);
    spawn_structure(&mut sim, &rules, 3, "Americans", "GAAIRC", 14, 10);
    spawn_structure(&mut sim, &rules, 4, "Americans", "GACNST", 16, 10);
    spawn_structure(&mut sim, &rules, 5, "Alliance", "GAPILE", 20, 10);
    spawn_structure(&mut sim, &rules, 6, "Alliance", "GAWEAP", 22, 10);
    spawn_structure(&mut sim, &rules, 7, "Alliance", "GAAIRC", 24, 10);
    spawn_structure(&mut sim, &rules, 8, "Alliance", "GACNST", 26, 10);

    let americans = build_options_for_owner(&sim, &rules, "Americans");
    let alliance = build_options_for_owner(&sim, &rules, "Alliance");

    assert_eq!(
        americans
            .iter()
            .map(|opt| opt.queue_category)
            .collect::<Vec<_>>(),
        vec![
            ProductionCategory::Building,
            ProductionCategory::Building,
            ProductionCategory::Defense,
            ProductionCategory::Infantry,
            ProductionCategory::Vehicle,
            ProductionCategory::Vehicle,
            ProductionCategory::Aircraft,
        ]
    );
    assert!(
        americans
            .iter()
            .filter(|opt| {
                matches!(
                    opt.queue_category,
                    ProductionCategory::Infantry
                        | ProductionCategory::Vehicle
                        | ProductionCategory::Aircraft
                )
            })
            .all(|opt| opt.enabled)
    );

    assert!(
        alliance
            .iter()
            .find(|opt| opt.type_id == sim.interner.intern("GTUR"))
            .is_none(),
        "GTUR should be hidden for Alliance (RequiredHouses=Americans)"
    );

    let americans_yard = americans
        .iter()
        .find(|opt| opt.type_id == sim.interner.intern("GACNST"))
        .expect("construction yard should be listed");
    assert!(americans_yard.enabled);
    assert_eq!(americans_yard.reason, None);

    let americans_turret = americans
        .iter()
        .find(|opt| opt.type_id == sim.interner.intern("GTUR"))
        .expect("defense should be listed for Americans");
    assert!(americans_turret.enabled);
    assert_eq!(americans_turret.reason, None);
}

#[test]
fn named_skirmish_owner_uses_country_for_build_permissions() {
    let mut sim = Simulation::new();
    let rules = build_catalog_rules();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);

    let owner_id = sim.interner.intern("Commander");
    let country_id = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner_id,
            0,
            Some(country_id),
            true,
            super::production_types::STARTING_CREDITS,
            10,
        ));
    spawn_structure(&mut sim, &rules, 1, "Commander", "GACNST", 10, 10);

    let options = build_options_for_owner(&sim, &rules, "Commander");
    let yard = options
        .iter()
        .find(|opt| opt.type_id == sim.interner.intern("GACNST"))
        .expect("country-matched owner should see Allied construction options");
    assert!(yard.enabled);

    let turret = options
        .iter()
        .find(|opt| opt.type_id == sim.interner.intern("GTUR"))
        .expect("RequiredHouses=Americans should match the house country");
    assert!(turret.enabled);
}

#[test]
fn build_time_inputs_read_owner_power_and_matching_factories() {
    let mut sim = Simulation::new();
    let rules = production_modifier_rules();

    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "GAPILE", 12, 10);
    spawn_structure(&mut sim, &rules, 3, "Americans", "GAWEAP", 14, 10);
    spawn_structure(&mut sim, &rules, 4, "Soviet", "NAHAND", 20, 20);
    spawn_structure(&mut sim, &rules, 5, "Soviet", "GAPOWR", 22, 20);
    crate::sim::power_system::tick_power_states(
        &mut sim.power_states,
        &mut sim.substrate.entities,
        &rules,
        &sim.interner,
        sim.session.binary_frame(),
    );

    let americans = sim.interner.intern("Americans");
    let soviet = sim.interner.intern("Soviet");
    let e1 = rules.object("E1").expect("E1");
    let mtnk = rules.object("MTNK").expect("MTNK");
    let inputs = |owner, obj| {
        super::factory::time_to_build_inputs(
            &sim.interner,
            &sim.houses,
            &sim.power_states,
            &rules,
            owner,
            obj,
        )
    };

    let americans_infantry = inputs(americans, e1);
    assert_eq!(
        (
            americans_infantry.power_output,
            americans_infantry.power_drain
        ),
        (0, 60)
    );
    assert_eq!(americans_infantry.factory_count, 2);
    assert_eq!(inputs(americans, mtnk).factory_count, 1);
    let soviet_infantry = inputs(soviet, e1);
    assert_eq!(
        (soviet_infantry.power_output, soviet_infantry.power_drain),
        (200, 20)
    );
    assert_eq!(soviet_infantry.factory_count, 1);
    assert!(!soviet_infantry.wall);
}

#[test]
fn wall_build_time_inputs_carry_the_wall_coefficient() {
    let mut sim = Simulation::new();
    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=Soviet\n[General]\n\
             BuildSpeed=1.0\n\
             MultipleFactory=0.8\n\
             WallBuildSpeedCoefficient=0.5\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             0=GACNST\n\
             1=NACNST\n\
             2=GAWALL\n\
             [GACNST]\n\
             Factory=BuildingType\n\
             Owner=Americans\n\
             [NACNST]\n\
             Factory=BuildingType\n\
             Owner=Americans\n\
             [GAWALL]\n\
             Name=Wall\n\
             Cost=1000\n\
             Strength=100\n\
             Armor=wood\n\
             TechLevel=1\n\
             Owner=Americans\n\
             Wall=yes\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("wall rules should parse");

    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "NACNST", 12, 10);

    let americans = sim.interner.intern("Americans");
    let wall = rules.object("GAWALL").expect("wall should exist");
    let inputs = super::factory::time_to_build_inputs(
        &sim.interner,
        &sim.houses,
        &sim.power_states,
        &rules,
        americans,
        wall,
    );
    assert!(inputs.wall);
    assert_eq!(inputs.factory_count, 2);
    assert_eq!(
        inputs.wall_coefficient,
        crate::util::native_x87::NativeF64Bits::HALF
    );
    let tower = rules.object("GACNST").expect("GACNST");
    assert!(
        !super::factory::time_to_build_inputs(
            &sim.interner,
            &sim.houses,
            &sim.power_states,
            &rules,
            americans,
            tower
        )
        .wall
    );
}

#[test]
fn forbidden_houses_leave_americans_one_airforce_command() {
    let mut sim = Simulation::new();
    let ini = IniFile::from_str(
        "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=Soviet\n[InfantryTypes]\n\
         [VehicleTypes]\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         0=GACNST\n\
         1=GAAIRC\n\
         2=AMRADR\n\
         [GACNST]\n\
         Name=Construction Yard\n\
         Cost=3000\n\
         Strength=1000\n\
         Armor=wood\n\
         TechLevel=1\n\
         Owner=Americans,Alliance\n\
         Image=GACNST\n\
         Factory=BuildingType\n\
         [GAAIRC]\n\
         Name=Airforce Command\n\
         Cost=1000\n\
         Strength=600\n\
         Armor=wood\n\
         TechLevel=1\n\
         Owner=Americans,Alliance,British,French,Germans,Koreans\n\
         ForbiddenHouses=Americans\n\
         Image=GAAIRC\n\
         BuildCat=Tech\n\
         [AMRADR]\n\
         Name=Airforce Command\n\
         Cost=1000\n\
         Strength=600\n\
         Armor=wood\n\
         TechLevel=1\n\
         Owner=Americans,Alliance,British,French,Germans,Koreans\n\
         RequiredHouses=Americans\n\
         Image=GAAIRC\n\
         BuildCat=Tech\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("rules should parse");
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);

    let americans_id = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            americans_id,
            0,
            None,
            true,
            50_000,
            10,
        ));
    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);

    let americans = build_options_for_owner(&sim, &rules, "Americans");
    let airforce: Vec<_> = americans
        .iter()
        .filter(|opt| {
            rules
                .object(sim.interner.resolve(opt.type_id))
                .and_then(|obj| obj.name.as_deref())
                == Some("Airforce Command")
        })
        .collect();

    assert_eq!(
        airforce.len(),
        1,
        "sidebar should only show one Airforce Command"
    );
    assert_eq!(airforce[0].type_id, sim.interner.intern("AMRADR"));
}

#[test]
fn published_completions_dispatch_each_owners_next_frame_place() {
    let mut sim = Simulation::new();
    super::tests::install_infantry_delivery_fixture_map(&mut sim);
    let rules = basic_infantry_rules();

    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Soviet", "NAHAND", 20, 20);

    let americans_id = sim.interner.intern("Americans");
    let soviet_id = sim.interner.intern("Soviet");

    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "E1",
        ProductionCategory::Infantry,
        0,
    );
    arm_build_via(
        &mut sim,
        &rules,
        "Soviet",
        "E1",
        ProductionCategory::Infantry,
        1,
    );

    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(americans_id, ProductionCategory::Infantry)
    );
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(soviet_id, ProductionCategory::Infantry)
    );

    let spawned = dispatch_production_changes_for_tests(&mut sim, &rules);
    assert!(spawned, "At least one queue completion should spawn");
    assert!(
        sim.production.factories().is_empty(),
        "Completed owner factories should be pruned"
    );

    let americans = sim
        .substrate
        .entities
        .values()
        .filter(|e| {
            sim.interner
                .resolve(e.owner())
                .eq_ignore_ascii_case("Americans")
                && sim
                    .interner
                    .resolve(e.type_ref())
                    .eq_ignore_ascii_case("E1")
        })
        .count();
    let soviet = sim
        .substrate
        .entities
        .values()
        .filter(|e| {
            sim.interner
                .resolve(e.owner())
                .eq_ignore_ascii_case("Soviet")
                && sim
                    .interner
                    .resolve(e.type_ref())
                    .eq_ignore_ascii_case("E1")
        })
        .count();
    assert_eq!(americans, 1);
    assert_eq!(soviet, 1);
}

fn install_exit_map_size(sim: &mut Simulation) {
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 16,
        off_fc: -64,
        off_100: -64,
        off_104: 128,
        off_108: 128,
    }));
    sim.set_playfield_size_height_for_test(Some(32));
}

#[test]
fn blocked_vehicle_delivery_refunds_disposes_and_promotes_next_item() {
    let mut sim = Simulation::new();
    let rules = super::lifecycle_tests::manager_rules();
    let terrain = water_terrain(32, 32);
    let grid = PathGrid::from_resolved_terrain(&terrain);
    install_fixture_path_grid(&mut sim.path_grid, Some(&grid));
    install_exit_map_size(&mut sim);
    *sim.resolved_terrain = Some(terrain);

    spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 10, 10);
    super::house_for_test(&mut sim.interner, &mut sim.houses, "Americans")
        .economy_mut()
        .set_credits_for_test(1000);

    let americans_id = sim.interner.intern("Americans");

    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "MTNK",
        ProductionCategory::Vehicle,
        1,
    );
    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "MTNK",
        ProductionCategory::Vehicle,
        2,
    );

    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(americans_id, ProductionCategory::Vehicle)
    );

    let held = super::lifecycle_tests::held_id(&sim, americans_id, ProductionCategory::Vehicle);
    let children = super::lifecycle_tests::children(&sim, held);
    assert_eq!(children.len(), 3);
    let owned = owned_object_counts(&sim.substrate.entities, americans_id).1;
    let mut expected = sim.scenario_rng.clone();
    let main = sim.main_rng.logical_state();
    let mapgen = sim.mapgen_rng.logical_state();

    assert!(!dispatch_production_changes_for_tests(&mut sim, &rules));
    assert_eq!(credits_for_owner(&sim, "Americans"), 1700);
    for id in std::iter::once(held).chain(children) {
        assert!(!sim.substrate.entities.contains(id));
    }
    let successor =
        super::lifecycle_tests::held_id(&sim, americans_id, ProductionCategory::Vehicle);
    assert!(successor > held);
    let factory = sim
        .production
        .factories()
        .view(americans_id, ProductionCategory::Vehicle)
        .unwrap();
    assert_eq!(factory.progress, 0);
    assert!(factory.queue.is_empty());
    let object = sim.substrate.entities.get(successor).unwrap();
    assert!(object.lifecycle.in_limbo() && !object.lifecycle.cell_marked());
    super::lifecycle_tests::assert_constructor_words(&sim, successor, &mut expected);
    assert_eq!(sim.main_rng.logical_state(), main);
    assert_eq!(sim.mapgen_rng.logical_state(), mapgen);
    assert_eq!(
        owned_object_counts(&sim.substrate.entities, americans_id).1,
        owned
    );
    let projected = queue_view_for_owner(&sim, &rules, "Americans");
    assert_eq!(projected.len(), 1);
    assert_eq!(projected[0].state, BuildQueueState::Building);
    assert_eq!(projected[0].progress, 0);
    let allocated = sim.next_stable_object_id();
    for _ in 0..3 {
        assert!(!dispatch_production_changes_for_tests(&mut sim, &rules));
    }
    assert_eq!(
        super::lifecycle_tests::held_id(&sim, americans_id, ProductionCategory::Vehicle),
        successor
    );
    assert_eq!(sim.next_stable_object_id(), allocated);
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    assert_eq!(credits_for_owner(&sim, "Americans"), 1700);
}

#[test]
fn failed_vehicle_exit_promotes_a_fresh_identity_that_can_deliver_after_cells_clear() {
    let mut sim = Simulation::new();
    let rules = super::lifecycle_tests::manager_rules();
    let mut terrain = water_terrain(32, 32);
    let blocked_grid = PathGrid::from_resolved_terrain(&terrain);
    install_fixture_path_grid(&mut sim.path_grid, Some(&blocked_grid));
    install_exit_map_size(&mut sim);
    *sim.resolved_terrain = Some(terrain.clone());

    spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 10, 10);

    let americans_id = sim.interner.intern("Americans");
    super::house_for_test(&mut sim.interner, &mut sim.houses, "Americans")
        .economy_mut()
        .set_credits_for_test(50_000);

    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "MTNK",
        ProductionCategory::Vehicle,
        1,
    );
    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "MTNK",
        ProductionCategory::Vehicle,
        2,
    );

    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(americans_id, ProductionCategory::Vehicle)
    );

    let refused = super::lifecycle_tests::held_id(&sim, americans_id, ProductionCategory::Vehicle);
    let children = super::lifecycle_tests::children(&sim, refused);
    assert_eq!(children.len(), 3);
    let owned = owned_object_counts(&sim.substrate.entities, americans_id).1;
    let mut expected = sim.scenario_rng.clone();
    assert!(!dispatch_production_changes_for_tests(&mut sim, &rules));
    for id in std::iter::once(refused).chain(children) {
        assert!(!sim.substrate.entities.contains(id));
    }
    let successor =
        super::lifecycle_tests::held_id(&sim, americans_id, ProductionCategory::Vehicle);
    assert!(successor > refused);
    super::lifecycle_tests::assert_constructor_words(&sim, successor, &mut expected);
    assert_eq!(
        owned_object_counts(&sim.substrate.entities, americans_id).1,
        owned
    );
    let factory = sim
        .production
        .factories()
        .view(americans_id, ProductionCategory::Vehicle)
        .unwrap();
    assert_eq!(factory.progress, 0);
    assert!(factory.queue.is_empty());
    assert_eq!(credits_for_owner(&sim, "Americans"), 50_700);
    for cell in terrain.cells_mut_for_test() {
        cell.land_type = crate::rules::terrain_rules::LandType::Clear.as_index();
        cell.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        cell.speed_costs.wheel = Some(crate::util::native_x87::NativeF32Bits::ONE);
        cell.zone_type = crate::map::resolved_terrain::zone_class::GROUND;
    }
    let clear_grid = PathGrid::from_resolved_terrain(&terrain);
    *sim.resolved_terrain = Some(terrain);
    *sim.path_grid = Some(std::sync::Arc::new(clear_grid));

    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(americans_id, ProductionCategory::Vehicle)
    );
    assert!(dispatch_production_changes_for_tests(&mut sim, &rules));
    let delivered = sim.substrate.entities.get(successor).unwrap();
    assert!(!delivered.lifecycle.in_limbo() && delivered.lifecycle.cell_marked());
    assert_eq!(super::lifecycle_tests::children(&sim, successor).len(), 3);
    assert!(!sim.substrate.entities.contains(refused));
    assert_eq!(
        owned_object_counts(&sim.substrate.entities, americans_id).1,
        owned
    );
    assert!(
        sim.production
            .factories()
            .view(americans_id, ProductionCategory::Vehicle)
            .is_none_or(|factory| factory.object.is_none())
    );
    assert!(queue_view_for_owner(&sim, &rules, "Americans").is_empty());
}

#[test]
fn paused_category_projection_and_factory_charge_remain_independent() {
    let mut sim = Simulation::new();
    let rules = basic_multi_queue_rules();

    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "GAWEAP", 14, 10);

    let americans_id = sim.interner.intern("Americans");
    super::house_for_test(&mut sim.interner, &mut sim.houses, "Americans")
        .economy_mut()
        .set_credits_for_test(50_000);

    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "E1",
        ProductionCategory::Infantry,
        0,
    );
    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "MTNK",
        ProductionCategory::Vehicle,
        1,
    );

    let paused = suspend_production(
        &sim.interner,
        &mut sim.production,
        &sim.session,
        "Americans",
        ProductionCategory::Infantry,
    );
    assert!(paused);

    for _ in 0..40 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }

    let view = queue_view_for_owner(&sim, &rules, "Americans");
    let infantry = view
        .iter()
        .find(|q| q.queue_category == ProductionCategory::Infantry)
        .expect("infantry factory should remain");
    let vehicle = view
        .iter()
        .find(|q| q.queue_category == ProductionCategory::Vehicle)
        .expect("vehicle factory should remain");

    assert_eq!(infantry.state, BuildQueueState::Paused);
    assert_eq!(vehicle.state, BuildQueueState::Building);
    let infantry = sim
        .production
        .factories()
        .view(americans_id, ProductionCategory::Infantry)
        .unwrap();
    let vehicle = sim
        .production
        .factories()
        .view(americans_id, ProductionCategory::Vehicle)
        .unwrap();
    assert_eq!(infantry.progress, 0);
    assert!(vehicle.progress > 0);
}

#[test]
fn cancel_by_type_removes_ready_building_and_refunds() {
    use super::cancel_production_for_owner;

    let mut sim = Simulation::new();
    let rules = build_catalog_rules();

    spawn_structure(&mut sim, &rules, 1, "Americans", "GACNST", 10, 10);

    super::house_for_test(&mut sim.interner, &mut sim.houses, "Americans")
        .economy_mut()
        .set_credits_for_test(5000);

    let americans_id = sim.interner.intern("Americans");
    arm_build_via(
        &mut sim,
        &rules,
        "Americans",
        "GAREFN",
        ProductionCategory::Building,
        0,
    );

    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(americans_id, ProductionCategory::Building)
    );
    assert!(!dispatch_production_changes_for_tests(&mut sim, &rules));
    assert_eq!(
        ready_buildings_for_owner(&sim.interner, &sim.production, &rules, "Americans").len(),
        1
    );

    let before_credits = credits_for_owner(&sim, "Americans");

    let cancelled = cancel_production_for_owner(
        &mut sim,
        &rules,
        "Americans",
        crate::sim::production::ProductionCancellation::Type {
            type_id: "GAREFN".into(),
            naval: false,
        },
        false,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(cancelled, "should cancel ready building");

    assert!(
        ready_buildings_for_owner(&sim.interner, &sim.production, &rules, "Americans").is_empty(),
        "no building waits for placement after the cancel"
    );
    assert!(
        sim.production
            .factories()
            .view(americans_id, ProductionCategory::Building)
            .is_none()
    );

    let after_credits = credits_for_owner(&sim, "Americans");
    let refund = rules.object("GAREFN").map(|o| o.cost).unwrap_or(0);
    assert!(refund > 0, "GAREFN should have a cost");
    assert_eq!(after_credits, before_credits + refund);
}

fn hold_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=Soviet\n[General]\nMaximumQueuedObjects=2\n\
         [InfantryTypes]\n\
         [VehicleTypes]\n0=MTNK\n1=AMCV\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=GAWEAP\n\
         [MTNK]\nCost=700\nStrength=300\nSpeed=6\nTechLevel=1\nOwner=Americans\n\
         [AMCV]\nCost=3000\nStrength=1000\nSpeed=4\nTechLevel=1\nOwner=Americans\nBuildLimit=1\n\
         [GAWEAP]\nOwner=Americans\nFactory=UnitType\n",
    ))
    .expect("hold rules")
}

fn hold_world() -> (Simulation, RuleSet, InternedId) {
    let rules = hold_rules();
    let mut sim = Simulation::new();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 10, 10);
    super::house_for_test(&mut sim.interner, &mut sim.houses, "Americans")
        .economy_mut()
        .set_credits_for_test(50_000);
    let owner = sim.interner.intern("Americans");
    (sim, rules, owner)
}

#[test]
fn only_a_busy_airfield_refuses_its_type() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n[InfantryTypes]\n[VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n0=ORCA\n[BuildingTypes]\n0=GAWEAP\n1=GAAIRC\n\
         [MTNK]\nCost=700\nStrength=300\nSpeed=6\nTechLevel=1\nOwner=Americans\n\
         [ORCA]\nCost=1200\nStrength=150\nSpeed=14\nTechLevel=1\nOwner=Americans\n\
         [GAWEAP]\nOwner=Americans\nFactory=UnitType\n\
         [GAAIRC]\nOwner=Americans\nFactory=AircraftType\n",
    ))
    .expect("radio gate rules");
    let mut sim = Simulation::new();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 10, 10);
    spawn_structure(&mut sim, &rules, 2, "Americans", "GAAIRC", 20, 20);
    super::house_for_test(&mut sim.interner, &mut sim.houses, "Americans")
        .economy_mut()
        .set_credits_for_test(50_000);
    for (building, contact) in [(1, 901), (2, 902)] {
        let contacts = &mut sim
            .substrate
            .entities
            .get_mut(building)
            .unwrap()
            .seldom
            .radio_contacts;
        contacts.set_capacity(1);
        contacts.insert(contact);
    }
    let owner = sim.interner.intern("Americans");
    let factory = |sim: &Simulation, name: &str, skip_gate: bool| {
        super::find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &rules,
            owner,
            rules.object(name).unwrap(),
            skip_gate,
            true,
            true,
        )
    };
    assert_eq!(factory(&sim, "MTNK", false), Some(1));
    assert_eq!(factory(&sim, "ORCA", false), None);
    assert_eq!(factory(&sim, "ORCA", true), Some(2));
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "MTNK",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
}

#[test]
fn completed_same_type_produce_preserves_the_factory_at_build_limit() {
    let (mut sim, rules, owner) = hold_world();
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "AMCV",
            &mut Default::default(),
            false
        )
        .is_ok()
    );
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(owner, ProductionCategory::Vehicle)
    );
    let before = sim
        .production
        .factories_mut()
        .test_factory_mut(owner, ProductionCategory::Vehicle)
        .unwrap()
        .clone();
    let next_order = sim.production.next_enqueue_order();
    let wallet = sim.houses[&owner].economy().clone();
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    sim.session.set_binary_frame_for_test(300);
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "AMCV",
            &mut Default::default(),
            false
        )
        .is_ok()
    );
    assert_eq!(
        *sim.production
            .factories_mut()
            .test_factory_mut(owner, ProductionCategory::Vehicle)
            .unwrap(),
        before
    );
    assert_eq!(sim.production.next_enqueue_order(), next_order);
    assert_eq!(*sim.houses[&owner].economy(), wallet);
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
    assert_eq!(
        queue_view_for_owner(&sim, &rules, "Americans")[0].state,
        BuildQueueState::Done
    );
}

#[test]
fn a_held_build_at_its_build_limit_resumes_on_produce() {
    let (mut sim, rules, owner) = hold_world();
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "AMCV",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(suspend_production(
        &sim.interner,
        &mut sim.production,
        &sim.session,
        "Americans",
        ProductionCategory::Vehicle
    ));

    assert!(!suspend_production(
        &sim.interner,
        &mut sim.production,
        &sim.session,
        "Americans",
        ProductionCategory::Vehicle
    ));
    assert_eq!(
        queue_view_for_owner(&sim, &rules, "Americans")[0].state,
        BuildQueueState::Paused
    );
    let option = super::production_tech::build_option_for_owner(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        &rules,
        sim.interner.get("Americans"),
        "AMCV",
    )
    .expect("the type stays listed");
    assert_eq!(
        option.reason,
        Some(super::BuildDisabledReason::AtBuildLimit)
    );

    sim.session.set_binary_frame_for_test(300);
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "AMCV",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let factory = sim
        .production
        .factories_mut()
        .test_factory_mut(owner, ProductionCategory::Vehicle)
        .unwrap();
    assert!(!factory.suspended());
    assert!(factory.step_rate_frames() > 0);
    assert_eq!(
        *factory.step_timer(),
        CdTimer::started(300, i32::from(factory.step_rate_frames()))
    );
    assert!(factory.queue().is_empty(), "a resume queues nothing");
    assert_eq!(
        queue_view_for_owner(&sim, &rules, "Americans")[0].state,
        BuildQueueState::Building
    );

    assert!(
        !enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "AMCV",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(sim.sound_events.iter().any(|event| {
        matches!(event, SimSoundEvent::ProductionRefused { owner: refused } if *refused == owner)
    }));
}

#[test]
fn a_produce_past_the_queue_cap_is_refused_with_a_scold() {
    let (mut sim, rules, owner) = hold_world();
    assert_eq!(rules.general.maximum_queued_objects, 2);
    let refusals = |sim: &Simulation| {
        sim.sound_events
            .iter()
            .filter(|event| {
                matches!(event, SimSoundEvent::ProductionRefused { owner: refused } if *refused == owner)
            })
            .count()
    };
    for _ in 0..3 {
        assert!(
            enqueue_by_type(
                &mut sim,
                &rules,
                "Americans",
                "MTNK",
                &mut crate::sim::world::FrameEffects::default(),
                false,
            )
            .is_ok()
        );
    }
    assert_eq!(refusals(&sim), 0);
    assert!(
        !enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "MTNK",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert_eq!(refusals(&sim), 1);
    let factory = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Vehicle)
        .unwrap();
    assert_eq!(factory.queue.len(), 2);
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_producer_without_weapons_factory_takes_the_generic_exit_arm() {
    use super::production_spawn::{ExitArm, exit_arm};
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::MissionType;

    let Some((ini, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let ini = ini.without_entry_for_test("GAWEAP", "WeaponsFactory");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    let gaweap = rules.object("GAWEAP").unwrap();
    assert_eq!(exit_arm(gaweap), ExitArm::Generic);
    let (width, height) = gaweap.foundation.dimensions();
    for human in [true, false] {
        let mut sim = Simulation::with_seed(0x4446_3800);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, human, 50_000, 10);
        house.set_base_center_for_test(Some((20, 20)));
        sim.houses.register(house);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 12, 12);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .set_archive_target(Some(TargetKind::Cell(24, 24)));
        arm_build_via(
            &mut sim,
            &rules,
            "Americans",
            "MTNK",
            ProductionCategory::Vehicle,
            70,
        );
        assert!(
            sim.production
                .factories_mut()
                .test_arm_ready(owner, ProductionCategory::Vehicle)
        );
        let product = super::factory_lifecycle::active_entity_id(
            &sim.substrate.entities,
            &sim.production,
            owner,
            ProductionCategory::Vehicle,
        )
        .unwrap();
        let dock = crate::sim::docking::building_dock::building_dock_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            1,
            product,
            (0, 0),
            &rules,
        )
        .expect("a free dock Cell");
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        assert_eq!(
            super::production_queue::exit_produced_object(
                &mut sim,
                &rules,
                1,
                product,
                (0, 0),
                None,
                &mut crate::sim::world::FrameEffects::default(),
            ),
            crate::sim::ai_base_building::BuildingExit::Placed,
            "human {human}"
        );
        let unit = sim.substrate.entities.get(product).unwrap();
        assert!(!unit.lifecycle.in_limbo());
        let at = (unit.position.rx(), unit.position.ry());
        assert!(
            (12..12 + width).contains(&at.0) && (12..12 + height).contains(&at.1),
            "{at:?} lies inside the producer"
        );
        assert_eq!(
            unit.navigation.nav_com(),
            Some(NavTargetRef::cell(dock.0, dock.1))
        );
        assert!(!unit.has_live_contact_with(1));
        assert_eq!(unit.seldom.tether.partner(), None);
        if human {
            assert_eq!(unit.mission.queued().known(), Some(MissionType::Move));
            assert_eq!(unit.archive_target(), None);
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng
            );
        } else {
            assert_eq!(unit.mission.queued().known(), Some(MissionType::AreaGuard));
            assert!(
                matches!(unit.archive_target(), Some(TargetKind::Cell(..))),
                "{:?}",
                unit.archive_target()
            );
            assert_ne!(
                unit.archive_target(),
                Some(TargetKind::Cell(24, 24)),
                "the post, not the producer's rally"
            );
            assert_ne!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng,
                "House500200 draws its post"
            );
        }
    }
}

#[test]
fn a_computer_barracks_sends_its_infantry_to_a_listed_post() {
    use super::production_spawn::{ExitArm, exit_arm};
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::MissionType;

    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    assert_eq!(exit_arm(rules.object("GAPILE").unwrap()), ExitArm::Infantry);
    let low_iq = rules.general.iq_guard_area - 1;
    let skirmish_iq = rules.general.max_iq_levels;
    assert!(skirmish_iq >= rules.general.iq_guard_area);
    let mut final_rng = Vec::new();
    for (human, iq) in [(true, 0), (false, low_iq), (false, skirmish_iq)] {
        let context = format!("human {human}, IQ {iq}");
        let mut sim = Simulation::with_seed(0x4444_D110);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, human, 50_000, 10);
        house.set_base_center_for_test(Some((20, 20)));
        house.set_current_iq_for_test(iq);
        sim.houses.register(house);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 12, 12);
        arm_build_via(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            ProductionCategory::Infantry,
            70,
        );
        assert!(
            sim.production
                .factories_mut()
                .test_arm_ready(owner, ProductionCategory::Infantry)
        );
        let product = super::factory_lifecycle::active_entity_id(
            &sim.substrate.entities,
            &sim.production,
            owner,
            ProductionCategory::Infantry,
        )
        .unwrap();
        assert_eq!(
            super::production_queue::exit_produced_object(
                &mut sim,
                &rules,
                1,
                product,
                (0, 0),
                None,
                &mut crate::sim::world::FrameEffects::default(),
            ),
            crate::sim::ai_base_building::BuildingExit::Placed,
            "{context}"
        );
        final_rng.push(rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng));
        let e1 = sim.substrate.entities.get(product).unwrap();
        if human {
            assert_eq!(e1.navigation.nav_list(), [], "{context}");
            assert_eq!(e1.navigation.nav_com(), None, "{context}");
            assert_eq!(e1.archive_target(), None, "{context}");
        } else if iq == low_iq {
            assert_eq!(e1.navigation.nav_list(), [], "{context}");
            let post = e1.navigation.nav_com().expect("sent to its post");
            assert!(matches!(post, NavTargetRef::Cell { .. }), "{post:?}");
            assert_eq!(e1.archive_target(), Some(TargetKind::from(post)));
            assert_eq!(e1.mission.queued().known(), Some(MissionType::Move));
        } else {
            let mission = e1.mission.current().known();
            assert_eq!(mission, Some(MissionType::AreaGuard), "{context}");
            assert_eq!(e1.navigation.nav_com(), None, "{context}");
            let &[post] = e1.navigation.nav_list() else {
                panic!("{context}: one post listed");
            };
            assert!(matches!(post, NavTargetRef::Cell { .. }), "{post:?}");
            assert_eq!(e1.archive_target(), Some(TargetKind::from(post)));
            crate::sim::world::dispatch_foot_mission(
                &mut sim,
                product,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
            )
            .unwrap();
            let e1 = sim.substrate.entities.get(product).unwrap();
            assert_eq!(e1.navigation.nav_com(), Some(post), "{context}");
            assert_eq!(e1.navigation.nav_list(), [], "{context}");
            assert_eq!(e1.archive_target(), Some(TargetKind::from(post)));
        }
    }
    assert_ne!(final_rng[0], final_rng[1], "House500200 draws the post");
}

#[test]
fn local_strip_raw_place_preserves_remote_change_and_shared_hash() {
    use crate::sim::command::PlaceRecord;
    use crate::sim::world::FrameEffects;
    let rules = factory_constructor_rules();
    let (mut sim, owner, _) = ready_infantry_prefix_world(&rules);
    spawn_structure(&mut sim, &rules, 9, "Russians", "GAPILE", 28, 28);
    let remote = sim.interner.get("Russians").unwrap();
    arm_build_via(
        &mut sim,
        &rules,
        "Russians",
        "E1",
        ProductionCategory::Infantry,
        99,
    );
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(remote, ProductionCategory::Infantry)
    );
    let hash = sim.state_hash();
    super::publish_production_changes(&mut sim, &rules, &mut FrameEffects::default());
    assert!(
        sim.network_command_queues()
            .local_records()
            .unwrap()
            .is_empty(),
        "no inferred local strip"
    );
    let mut local = sim.production.factories().strip_visits_for_test(owner)[0];
    local.type_id = sim.interner.get("E2").unwrap();
    let mut stale = local;
    stale.construction_order = stale.construction_order.wrapping_add(1);
    let visits = [stale, local, local];
    let cleared = std::cell::RefCell::new(Vec::new());
    let mut clear = |id| cleared.borrow_mut().push(id);
    super::publish_production_changes(
        &mut sim,
        &rules,
        &mut FrameEffects::default()
            .with_production_strip(&visits)
            .with_production_request_cleared(&mut clear),
    );
    assert_eq!(*cleared.borrow(), [local.type_id]);
    let raw = sim.network_command_queues().local_records().unwrap()[0].clone();
    let place = PlaceRecord::decode(&raw).unwrap();
    assert_eq!(
        (
            place.house_id,
            place.frame,
            place.rtti,
            place.type_index,
            place.naval,
            (place.x, place.y)
        ),
        (0, 0, 15, -1, 0, (0, 0))
    );
    assert_eq!(sim.network_command_queues().local_len(), 1);
    assert_eq!(
        sim.state_hash(),
        hash,
        "local notification latches are not shared gameplay state"
    );
    sim.session.set_current_house_for_test(Some(remote));
    let remote_visits = sim.production.factories().strip_visits_for_test(remote);
    super::publish_production_changes(
        &mut sim,
        &rules,
        &mut FrameEffects::default().with_production_strip(&remote_visits),
    );
    let records = sim
        .network_command_queues()
        .local_records()
        .unwrap()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        records.len(),
        2,
        "the remote change was untouched by local publication"
    );
    assert_eq!(PlaceRecord::decode(&records[1]).unwrap().house_id, 1);
    assert_eq!(sim.state_hash(), hash);
}
