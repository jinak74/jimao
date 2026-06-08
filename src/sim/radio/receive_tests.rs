use crate::map::entities::EntityCategory;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::radio::{
    RadioMessage, RadioPayload, RadioResponse, RadioTestEvent, broadcast, clear_test_trace,
    take_test_trace, transmit,
};
use crate::sim::world::Simulation;

fn spawn_refinery(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    sid: u64,
    owner: &str,
    capacity: usize,
) {
    let owner_id = interner.intern(owner);
    let type_id = interner.intern("GAREFN");
    let mut ge = GameEntity::new_at_frame_zero_for_test(
        sid,
        10,
        10,
        0,
        0,
        owner_id,
        Health::new(900),
        type_id,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    ge.seldom.radio_contacts.set_capacity(capacity);
    entities.insert(ge);
}

fn spawn_miner(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    sid: u64,
    owner: &str,
) {
    let owner_id = interner.intern(owner);
    let type_id = interner.intern("HARV");
    let ge = GameEntity::new_at_frame_zero_for_test(
        sid,
        12,
        12,
        0,
        0,
        owner_id,
        Health::new(200),
        type_id,
        EntityCategory::Unit,
        0,
        5,
        true,
    );
    entities.insert(ge);
}

fn spawn_bunker(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    sid: u64,
    owner: &str,
) {
    use crate::sim::docking::bunker_install::BunkerRuntime;
    let owner_id = interner.intern(owner);
    let type_id = interner.intern("NATBNK");
    let mut ge = GameEntity::new_at_frame_zero_for_test(
        sid,
        10,
        10,
        0,
        0,
        owner_id,
        Health::new(1000),
        type_id,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    ge.building.bunker_runtime = Some(BunkerRuntime::idle());
    entities.insert(ge);
}

#[test]
fn ares_passengers_by_size_no_counts_heads() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n0=RIDER\n[VehicleTypes]\n0=BYSIZE\n1=BYHEAD\n\
             [RIDER]\nSize=3\n\
             [BYSIZE]\nPassengers=4\nSizeLimit=3\n\
             [BYHEAD]\nPassengers=4\nSizeLimit=3\nPassengers.BySize=no\n",
        ))
        .unwrap();
    let rider = rules.object("RIDER").unwrap();
    for (transport, room) in [("BYSIZE", false), ("BYHEAD", true)] {
        let object = rules.object(transport).unwrap();
        let mut hull = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            crate::sim::intern::InternedId::default(),
            Health::new(100),
            crate::sim::intern::InternedId::default(),
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        let cargo = hull.passenger_role_mut_for_test().ensure_hold();
        cargo.set_passengers_for_test(vec![2, 3]);
        cargo.set_passenger_sizes_for_test(vec![3.0, 3.0]);
        assert_eq!(
            super::transport_has_room(&hull, object, rider, rules.ares_form()),
            room,
            "{transport}"
        );
    }
}

fn hello(sim: &mut Simulation, sender: u64, target: u64) -> RadioResponse {
    transmit(
        sim,
        sender,
        target,
        RadioMessage::Hello,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    )
}

fn can_enter(
    sim: &mut Simulation,
    sender: u64,
    target: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> RadioResponse {
    transmit(
        sim,
        sender,
        target,
        RadioMessage::CanEnter,
        RadioPayload::default(),
        rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
}

fn bunker_rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n1=NOGUN\n\n[InfantryTypes]\n\n[AircraftTypes]\n\n\
         [BuildingTypes]\n0=NATBNK\n\n\
         [TANK]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\nPrimary=120mm\n\n\
         [NOGUN]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\n\n\
         [NATBNK]\nStrength=1000\nArmor=heavy\nBunker=yes\n",
    ))
    .expect("rules parse")
}

fn spawn_tank(
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    sid: u64,
    owner: &str,
    type_name: &str,
) {
    spawn_miner(entities, interner, sid, owner);
    let tank = interner.intern(type_name);
    entities.get_mut(sid).unwrap().set_type_ref_for_test(tank);
}

fn infantry_output_link(weapons_factory: bool) -> (Simulation, crate::rules::ruleset::RuleSet) {
    use crate::rules::ini_parser::IniFile;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\n\
         [BuildingTypes]\n0=GAPILE\n[GAPILE]\nStrength=500\n\
         WeaponsFactory={weapons_factory}\nHospital=no\n"
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        3,
    );
    let type_ref = sim.intern("GAPILE");
    let building = sim.substrate.entities.get_mut(2).unwrap();
    building.set_type_ref_for_test(type_ref);
    building.lifecycle.set_in_limbo_for_test(false);
    building.lifecycle.set_cell_marked_for_test(true);
    let owner = sim.intern("Americans");
    let type_ref = sim.intern("E1");
    let mut infantry = GameEntity::new_at_frame_zero_for_test(
        1,
        15,
        16,
        0,
        128,
        owner,
        Health::new(125),
        type_ref,
        EntityCategory::Infantry,
        0,
        5,
        false,
    );
    infantry.lifecycle.set_in_limbo_for_test(false);
    infantry.lifecycle.set_cell_marked_for_test(true);
    infantry.seldom.radio_contacts.set_capacity(3);
    sim.substrate.entities.insert(infantry);
    assert_eq!(hello(&mut sim, 1, 2), RadioResponse::Roger);
    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::Tether,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        RadioResponse::Roger
    );
    crate::sim::radio::take_transmit_log();
    clear_test_trace();
    (sim, rules)
}

#[test]
fn barracks_output_hello_then_nine_replays_native_reciprocal_tether() {
    let (mut sim, rules) = infantry_output_link(false);

    assert_eq!(
        transmit(
            &mut sim,
            2,
            1,
            RadioMessage::Break,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        RadioResponse::Roger
    );
    for id in [1, 2] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert!(entity.seldom.radio_contacts.is_empty());
        assert_eq!(entity.seldom.tether.partner(), None);
    }
    crate::sim::radio::take_transmit_log();
    clear_test_trace();
    let rng = crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert_eq!(
        transmit(
            &mut sim,
            2,
            1,
            RadioMessage::Hello,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        RadioResponse::Roger
    );
    assert_eq!(
        transmit(
            &mut sim,
            2,
            1,
            RadioMessage::TetherBack,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        RadioResponse::Roger
    );
    let actual = crate::sim::radio::take_transmit_log()
        .into_iter()
        .map(|row| (row.sender_sid, row.msg, row.target_sid, row.reply))
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        vec![
            (2, 2, 1, Some(1)),
            (2, 9, 1, Some(1)),
            (1, 24, 2, Some(1)),
            (2, 24, 1, Some(1)),
            (1, 24, 2, Some(0)),
        ]
    );
    for (id, peer) in [(1, 2), (2, 1)] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.radio_contacts.len(), 1);
        assert!(entity.has_live_contact_with(peer));
        assert_eq!(entity.seldom.tether.partner(), Some(peer));
    }
    assert_eq!(
        crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

#[test]
fn infantry_output_clearance_replays_native_nested_release_and_preserves_other_links() {
    let (mut sim, rules) = infantry_output_link(false);
    for id in [1, 2] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(2, 99);
    }
    let rng_before =
        crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);

    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::RequestClearance,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        RadioResponse::Roger
    );

    let actual = crate::sim::radio::take_transmit_log()
        .into_iter()
        .map(|event| (event.sender_sid, event.msg, event.target_sid, event.reply))
        .collect::<Vec<_>>();

    assert_eq!(
        actual,
        vec![
            (1, 8, 2, Some(1)),
            (2, 25, 1, Some(1)),
            (1, 25, 2, Some(1)),
            (2, 25, 1, Some(0)),
            (2, 3, 1, Some(1)),
        ]
    );
    for id in [1, 2] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.tether.partner(), None);
        assert_eq!(entity.seldom.radio_contacts.slot(0), None);
        assert_eq!(entity.seldom.radio_contacts.slot(1), None);
        assert_eq!(entity.seldom.radio_contacts.slot(2), Some(99));
    }
    assert_eq!(
        crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng_before
    );
}

#[test]
fn a_weapons_factory_clearance_releases_before_its_literal_0x17_reply() {
    let (mut sim, rules) = infantry_output_link(true);
    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::RequestClearance,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        RadioResponse::Queued
    );
    let log = crate::sim::radio::take_transmit_log();
    assert_eq!(log[0].reply, Some(0x17));
    assert_eq!(log.len(), 5);
    for id in [1, 2] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.tether.partner(), None);
        assert!(entity.seldom.radio_contacts.is_empty());
    }
}

#[test]
fn dirty_gapile_mark_refresh_acknowledges_without_a_second_presence_transaction() {
    let (mut sim, rules) = infantry_output_link(false);
    let before = serde_json::to_value(sim.substrate.entities.get(2).unwrap()).unwrap();
    let rng_before =
        crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let lifecycle_before = sim.lifecycle_test_events_for_test().to_vec();
    assert!(!Simulation::mark_entity_refresh(&sim.substrate, 2));
    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::AnimStop,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        RadioResponse::Roger
    );
    assert_eq!(
        serde_json::to_value(sim.substrate.entities.get(2).unwrap()).unwrap(),
        before
    );
    assert_eq!(
        crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng_before
    );
    assert_eq!(sim.lifecycle_test_events_for_test(), lifecycle_before);
    assert_eq!(
        take_test_trace(),
        vec![RadioTestEvent::ObjectMarkRefresh {
            receiver_sid: 2,
            sender_sid: Some(1),
            sender_cell_marked: Some(true),
            sender_cell_listed: Some(false),
            accepted: false,
        }]
    );
    let log = crate::sim::radio::take_transmit_log();
    assert_eq!(log.len(), 1);
    assert_eq!((log[0].msg, log[0].reply), (13, Some(1)));
}

#[test]
fn weapons_factory_mark_refresh_bypasses_the_object_receiver() {
    let (mut sim, rules) = infantry_output_link(true);
    assert_eq!(
        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::AnimStop,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        RadioResponse::Roger
    );
    assert!(take_test_trace().is_empty());
}

#[test]
fn bunker_can_load_runs_the_common_gates_then_its_bunker_arm() {
    use crate::sim::mission::{MissionId, MissionType};
    let rules = bunker_rules();
    let mut sim = Simulation::new();
    spawn_bunker(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
    );
    spawn_tank(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
        "TANK",
    );
    spawn_tank(
        &mut sim.substrate.entities,
        &mut sim.interner,
        3,
        "Soviets",
        "TANK",
    );
    spawn_tank(
        &mut sim.substrate.entities,
        &mut sim.interner,
        4,
        "Americans",
        "NOGUN",
    );
    spawn_tank(
        &mut sim.substrate.entities,
        &mut sim.interner,
        5,
        "Americans",
        "TANK",
    );

    assert_eq!(can_enter(&mut sim, 1, 2, &rules), RadioResponse::Roger);

    assert_eq!(can_enter(&mut sim, 3, 2, &rules), RadioResponse::None);

    for mission in [MissionType::Construction, MissionType::Selling] {
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .mission
            .set_current_for_test(MissionId::from_known(mission), 0);
        assert_eq!(
            can_enter(&mut sim, 1, 2, &rules),
            RadioResponse::Negatory,
            "{mission:?}"
        );
    }
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    assert_eq!(can_enter(&mut sim, 1, 2, &rules), RadioResponse::Roger);

    assert_eq!(can_enter(&mut sim, 4, 2, &rules), RadioResponse::Negatory);

    assert_eq!(hello(&mut sim, 5, 2), RadioResponse::Roger);
    assert_eq!(can_enter(&mut sim, 1, 2, &rules), RadioResponse::Negatory);
    transmit(
        &mut sim,
        5,
        2,
        RadioMessage::Break,
        RadioPayload::default(),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(can_enter(&mut sim, 1, 2, &rules), RadioResponse::Roger);
}

#[test]
fn bunker_docking_rechecks_eligibility_only_for_an_existing_contact() {
    let rules = bunker_rules();
    let mut sim = Simulation::new();
    spawn_bunker(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
    );
    spawn_tank(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
        "NOGUN",
    );
    let docking = |sim: &mut Simulation| {
        transmit(
            sim,
            1,
            2,
            RadioMessage::CanDock,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
    };
    assert_eq!(docking(&mut sim), RadioResponse::Roger);
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        Some(2)
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        Some(1)
    );
    assert_eq!(docking(&mut sim), RadioResponse::Negatory);
}

#[test]
fn bunker_dock_now_queues_repair_unless_selling() {
    use crate::sim::docking::bunker_install::BunkerState;
    use crate::sim::mission::{MissionId, MissionType};
    let rules = bunker_rules();
    let dock_now = |sim: &mut Simulation| {
        transmit(
            sim,
            1,
            2,
            RadioMessage::DockNow,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
    };
    let runtime = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .building
            .bunker_runtime
            .unwrap()
    };
    let mut sim = Simulation::new();
    spawn_bunker(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
    );
    spawn_tank(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
        "TANK",
    );

    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::Selling), 0);
    assert_eq!(dock_now(&mut sim), RadioResponse::Negatory);
    assert_eq!(runtime(&sim).state(), BunkerState::Idle);
    assert_eq!(
        sim.substrate.entities.get(2).unwrap().mission.queued(),
        MissionId::NONE
    );

    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    assert_eq!(dock_now(&mut sim), RadioResponse::Roger);
    let bunker = sim.substrate.entities.get(2).unwrap();
    assert_eq!(
        bunker.mission.queued(),
        MissionId::from_known(MissionType::Repair)
    );
    assert_eq!(bunker.building_ready_latch(), 1);
    assert_eq!(runtime(&sim).state(), BunkerState::Idle);
    assert!(bunker.seldom.radio_contacts.is_empty());
}

#[test]
fn refinery_full_second_hello_is_negatory_no_evict() {
    let mut sim = Simulation::new();
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        3,
        "Americans",
    );

    assert_eq!(hello(&mut sim, 1, 2), RadioResponse::Roger);

    assert_eq!(hello(&mut sim, 3, 2), RadioResponse::Negatory);

    let refinery = sim.substrate.entities.get(2).expect("refinery");
    assert!(refinery.seldom.radio_contacts.contains(1));
    assert!(!refinery.seldom.radio_contacts.contains(3));
}

#[test]
fn ares_dock_unload_facing_reads_the_linked_dock() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
        &crate::rules::ini_parser::IniFile::from_str(
            "[BuildingTypes]\n0=GAREFN\n[GAREFN]\nStrength=900\n",
        ),
        &crate::rules::ini_parser::IniFile::from_str("[GAREFN]\nDockUnloadFacing=16\n"),
    )
    .unwrap();
    let mut sim = Simulation::new();
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    assert_eq!(
        super::dock_unload_facing(&sim.substrate.entities, &sim.interner, 1, &rules),
        0x4000
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(2);
    assert_eq!(
        super::dock_unload_facing(&sim.substrate.entities, &sim.interner, 1, &rules),
        0x8000
    );
}

#[test]
fn enemy_hello_is_negatory() {
    let mut sim = Simulation::new();
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    spawn_miner(&mut sim.substrate.entities, &mut sim.interner, 1, "Soviets");

    assert_eq!(hello(&mut sim, 1, 2), RadioResponse::Negatory);
    assert!(
        !sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(1)
    );
}

#[test]
fn airport_bound_aircraft_stays_untethered_when_it_lands() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=ORCA\n[BuildingTypes]\n0=GAAIRC\n\
         [ORCA]\nAirportBound=yes\n[GAAIRC]\nHelipad=yes\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_type_ref_for_test(sim.interner.intern("GAAIRC"));
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    {
        let plane = sim.substrate.entities.get_mut(1).unwrap();
        plane.set_category_for_test(EntityCategory::Aircraft);
        plane.set_type_ref_for_test(sim.interner.intern("ORCA"));
    }
    for (id, partner) in [(1, 2), (2, 1)] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, partner);
    }

    crate::sim::radio::broadcast(
        &mut sim,
        1,
        RadioMessage::Tether,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .tether
            .partner(),
        None
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .tether
            .partner(),
        Some(1)
    );
}

fn docking_fixture(health: i32) -> (Simulation, crate::rules::ruleset::RuleSet) {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=ORCA\n[BuildingTypes]\n0=GAAIRC\n\
         [ORCA]\nAirportBound=yes\nAmmo=1\nPrimary=Maverick\n\
         [GAAIRC]\nHelipad=yes\nNumberOfDocks=4\nStrength=600\n\
         [Maverick]\nDamage=40\nRange=6\nROF=20\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    {
        let dock = sim.substrate.entities.get_mut(2).unwrap();
        dock.set_type_ref_for_test(sim.interner.intern("GAAIRC"));
        dock.position.set_rx_for_test(10);
        dock.position.set_ry_for_test(10);
    }
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    {
        let plane = sim.substrate.entities.get_mut(1).unwrap();
        plane.set_category_for_test(EntityCategory::Aircraft);
        plane.set_type_ref_for_test(sim.interner.intern("ORCA"));
        plane.position.set_rx_for_test(30);
        plane.position.set_ry_for_test(30);
        plane.seldom.radio_contacts.set_capacity(1);
        plane.health.set_for_test(health);
        plane.mission.set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Enter),
            0,
        );
    }
    (sim, rules)
}

#[test]
fn dead_aircraft_does_not_send_docking() {
    use crate::sim::world::FrameEffects;
    let (mut sim, rules) = docking_fixture(0);
    let mut effects = FrameEffects::default();
    crate::sim::radio::take_transmit_log();
    let _ = sim.assign_aircraft_destination(
        1,
        Some(crate::sim::components::NavTargetRef::object(2)),
        &rules,
        &mut effects,
    );
    let sent: Vec<u8> = crate::sim::radio::take_transmit_log()
        .into_iter()
        .map(|record| record.msg)
        .collect();
    assert!(
        !sent.contains(&0x0E),
        "a dead aircraft sent DOCKING: {sent:?}"
    );
}

#[test]
fn live_aircraft_opens_the_dock_handshake() {
    use crate::sim::world::FrameEffects;
    let (mut sim, rules) = docking_fixture(200);
    let mut effects = FrameEffects::default();
    crate::sim::radio::take_transmit_log();
    let _ = sim.assign_aircraft_destination(
        1,
        Some(crate::sim::components::NavTargetRef::object(2)),
        &rules,
        &mut effects,
    );
    let sent: Vec<u8> = crate::sim::radio::take_transmit_log()
        .into_iter()
        .map(|record| record.msg)
        .collect();
    assert!(
        sent.contains(&0x0E),
        "a live aircraft did not send DOCKING: {sent:?}"
    );
}

#[test]
fn lifecycle_authority_limbo_break_uses_sparse_slot_order() {
    let mut sim = Simulation::new();
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        3,
        "Americans",
        1,
    );
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        4,
        "Americans",
        1,
    );

    let sender = sim.substrate.entities.get_mut(1).unwrap();
    sender.seldom.radio_contacts.set_capacity(4);
    assert_eq!(sender.seldom.radio_contacts.insert(2), Some(0));
    assert_eq!(sender.seldom.radio_contacts.insert(3), Some(1));
    assert_eq!(sender.seldom.radio_contacts.insert(4), Some(2));
    assert_eq!(sender.seldom.radio_contacts.remove(3), Some(1));
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(1);
    sim.substrate
        .entities
        .get_mut(4)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(1);

    clear_test_trace();
    broadcast(
        &mut sim,
        1,
        RadioMessage::Break,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    let trace = take_test_trace();

    let reads = trace
        .iter()
        .filter_map(|event| match event {
            RadioTestEvent::BroadcastSlotRead {
                slot, target_sid, ..
            } => Some((*slot, *target_sid)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        reads,
        vec![(0, Some(2)), (1, None), (2, Some(4)), (3, None)]
    );

    let targets = trace
        .iter()
        .filter_map(|event| match event {
            RadioTestEvent::SenderBreakCleared { target_sid, .. } => Some(*target_sid),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(targets, vec![2, 4]);
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .radio_contacts
            .is_empty()
    );
}

#[test]
fn lifecycle_authority_break_sender_is_clear_before_receiver_effect() {
    let mut sim = Simulation::new();
    spawn_refinery(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
        1,
    );
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    assert_eq!(hello(&mut sim, 1, 2), RadioResponse::Roger);
    transmit(
        &mut sim,
        1,
        2,
        RadioMessage::Tether,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );

    clear_test_trace();
    transmit(
        &mut sim,
        1,
        2,
        RadioMessage::Break,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert_eq!(
        take_test_trace(),
        vec![
            RadioTestEvent::SenderBreakCleared {
                sender_sid: 1,
                target_sid: 2,
            },
            RadioTestEvent::ReceiverClassEffect {
                receiver_sid: 2,
                sender_sid: 1,
            },
            RadioTestEvent::ReceiverCommonCleared {
                receiver_sid: 2,
                sender_sid: 1,
            },
        ]
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .tether
            .partner(),
        None
    );
    assert!(
        !sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .radio_contacts
            .contains(1)
    );
}

#[test]
fn lifecycle_authority_break_clears_non_structure_receiver_contact() {
    for category in [
        EntityCategory::Unit,
        EntityCategory::Infantry,
        EntityCategory::Aircraft,
    ] {
        let mut sim = Simulation::new();
        spawn_miner(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
        );
        spawn_miner(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .set_category_for_test(category);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(2);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(1);

        transmit(
            &mut sim,
            1,
            2,
            RadioMessage::Break,
            RadioPayload::default(),
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert!(
            !sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .radio_contacts
                .contains(2)
        );
        assert!(
            !sim.substrate
                .entities
                .get(2)
                .unwrap()
                .seldom
                .radio_contacts
                .contains(1)
        );
    }
}

#[test]
fn lifecycle_authority_stale_break_contact_is_idempotent() {
    let mut sim = Simulation::new();
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        1,
        "Americans",
    );
    spawn_miner(
        &mut sim.substrate.entities,
        &mut sim.interner,
        2,
        "Americans",
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(2);

    transmit(
        &mut sim,
        1,
        2,
        RadioMessage::Break,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );
    transmit(
        &mut sim,
        1,
        2,
        RadioMessage::Break,
        RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .radio_contacts
            .is_empty()
    );
    assert!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .radio_contacts
            .is_empty()
    );
}

#[test]
fn an_aircraft_with_passengers_answers_the_enter_query() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    let mut ini = IniFile::from_str(
        "[AircraftTypes]\n0=SHAD\n[SHAD]\nStrength=200\nPassengers=5\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSize=1\n",
    );
    let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
    let mut sim = Simulation::with_seed(31);
    let own = sim.intern("Americans");
    let plane_type = sim.intern("SHAD");
    let mut plane = GameEntity::new_at_frame_zero_for_test(
        1,
        10,
        10,
        128,
        128,
        own,
        Health::new(200),
        plane_type,
        EntityCategory::Aircraft,
        0,
        5,
        false,
    );
    plane.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(5, 0.0)));
    sim.substrate.entities.insert(plane);
    let gi_type = sim.intern("E1");
    sim.substrate
        .entities
        .insert(GameEntity::new_at_frame_zero_for_test(
            2,
            11,
            10,
            128,
            128,
            own,
            Health::new(100),
            gi_type,
            EntityCategory::Infantry,
            0,
            5,
            false,
        ));

    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            2,
            &rules
        ),
        RadioResponse::Roger
    );
    assert!(crate::sim::passenger::can_enter_transport(
        sim.playfield_bounds(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        &rules,
        2,
        1
    ));
    assert_eq!(
        super::receive_radio(
            &mut sim,
            1,
            None,
            RadioMessage::CanEnter,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        RadioResponse::None
    );
    let foreign = sim.intern("Russians");
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_owner_for_test(foreign);
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            2,
            &rules
        ),
        RadioResponse::None
    );
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_owner_for_test(own);

    ini.merge(&IniFile::from_str("[SHAD]\nPassengers=-1\n"));
    let negative = RuleSet::from_ini(&ini).unwrap();
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            2,
            &negative
        ),
        RadioResponse::Negatory
    );
    ini.merge(&IniFile::from_str("[SHAD]\nPassengers=0\n"));
    let zero = RuleSet::from_ini(&ini).unwrap();
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            2,
            &zero
        ),
        RadioResponse::None
    );
}

#[test]
fn retail_fly_aircraft_take_no_radio_passengers() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    assert!(!rules.aircraft_ids.is_empty());
    for name in &rules.aircraft_ids {
        let object = rules.object(name).unwrap();
        assert!(!object.carryall, "{name}");
        assert_eq!(object.passengers, 0, "{name}");
    }
}

#[test]
fn an_aircraft_transport_answers_can_load_by_count() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=SHAD\n[SHAD]\nStrength=200\nPassengers=2\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSize=1\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    let own = sim.intern("Americans");
    let enemy = sim.intern("Russians");
    let plane_type = sim.intern("SHAD");
    let mut plane = GameEntity::new_at_frame_zero_for_test(
        1,
        10,
        10,
        128,
        128,
        own,
        Health::new(200),
        plane_type,
        EntityCategory::Aircraft,
        0,
        5,
        false,
    );
    plane.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(2, 0.0)));
    sim.substrate.entities.insert(plane);
    let gi_type = sim.intern("E1");
    for (id, owner) in [(2, own), (3, enemy)] {
        sim.substrate
            .entities
            .insert(GameEntity::new_at_frame_zero_for_test(
                id,
                11,
                10,
                128,
                128,
                owner,
                Health::new(100),
                gi_type,
                EntityCategory::Infantry,
                0,
                5,
                false,
            ));
    }

    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            2,
            &rules
        ),
        RadioResponse::Roger
    );
    assert!(crate::sim::passenger::can_enter_transport(
        sim.playfield_bounds(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        &rules,
        2,
        1
    ));
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            3,
            &rules
        ),
        RadioResponse::None
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap()
        .set_passengers_for_test(vec![90, 91]);
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            2,
            &rules
        ),
        RadioResponse::Negatory
    );
}

#[test]
fn ares_aircraft_transport_refuses_a_disallowed_passenger() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=SHAD\n[SHAD]\nStrength=200\nPassengers=2\n\
         Passengers.Disallowed=E2\n\
         [InfantryTypes]\n0=E1\n1=E2\n[E1]\nStrength=100\n[E2]\nStrength=100\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    let own = sim.intern("Americans");
    let plane_type = sim.intern("SHAD");
    let mut plane = GameEntity::new_at_frame_zero_for_test(
        1,
        10,
        10,
        128,
        128,
        own,
        Health::new(200),
        plane_type,
        EntityCategory::Aircraft,
        0,
        5,
        false,
    );
    plane.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(2, 0.0)));
    sim.substrate.entities.insert(plane);
    for (id, name) in [(2, "E1"), (3, "E2")] {
        let gi_type = sim.intern(name);
        sim.substrate
            .entities
            .insert(GameEntity::new_at_frame_zero_for_test(
                id,
                11,
                10,
                128,
                128,
                own,
                Health::new(100),
                gi_type,
                EntityCategory::Infantry,
                0,
                5,
                false,
            ));
    }
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            2,
            &rules
        ),
        RadioResponse::Roger
    );
    assert_eq!(
        super::can_load_query(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            &sim.ares_tunnels,
            1,
            3,
            &rules
        ),
        RadioResponse::Negatory
    );
}
