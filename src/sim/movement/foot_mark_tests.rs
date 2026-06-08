use super::*;
use crate::rules::jumpjet_params::JumpjetParams;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::world::next_cell_object;
use crate::sim::world::rng_state;
use crate::util::fixed_math::SimFixed;

fn actor(id: u64, category: EntityCategory, kind: LocomotorKind) -> GameEntity {
    let mut entity = GameEntity::test_default(id, "ACTOR", "Americans", 4, 4);
    entity.set_category_for_test(category);
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(false);
    entity.set_foot_occupation_enabled(true);
    entity.locomotor = Some(LocomotorState::for_test_kind(kind));
    entity.position.set_exact_z_leptons_for_test(Some(0));
    entity
}

fn fixture(category: EntityCategory, kind: LocomotorKind) -> Simulation {
    let mut sim = Simulation::new();
    sim.substrate.entities.insert(actor(1, category, kind));
    *sim.interner = crate::sim::intern::test_interner();
    sim
}

fn tethered_infantry() -> Simulation {
    use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
    let mut sim = fixture(EntityCategory::Infantry, LocomotorKind::Walk);
    let mut building = GameEntity::test_default_of_category(
        2,
        "GAPILE",
        "Americans",
        4,
        4,
        EntityCategory::Structure,
    );
    building.set_type_ref_for_test(sim.intern("GAPILE"));
    building.lifecycle.set_in_limbo_for_test(false);
    building.lifecycle.set_cell_marked_for_test(true);
    sim.substrate.entities.insert(building);
    sim.substrate.occupancy.add(
        4,
        4,
        2,
        MovementLayer::Ground,
        None,
        CellListInsertion::from_category(EntityCategory::Structure),
    );
    sim.substrate.raw_cell_occupation.mark_ground(4, 4, 0x80);
    for message in [RadioMessage::Hello, RadioMessage::Tether] {
        assert_eq!(
            radio::transmit(
                &mut sim,
                1,
                2,
                message,
                RadioPayload::default(),
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::FrameEffects::default()
            ),
            RadioResponse::Roger
        );
    }
    radio::take_transmit_log();
    radio::clear_test_trace();
    sim
}

#[test]
fn a_tethered_foot_marks_before_radio13_and_changes_its_list_after_the_receiver() {
    use crate::sim::radio::{self, RadioTestEvent};
    let mut sim = tethered_infantry();
    let rng_before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);

    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert_eq!(
        radio::take_test_trace(),
        vec![RadioTestEvent::ObjectMarkRefresh {
            receiver_sid: 2,
            sender_sid: Some(1),
            sender_cell_marked: Some(true),
            sender_cell_listed: Some(false),
            accepted: false,
        }]
    );
    assert!(sim.substrate.occupancy.contains_entity(4, 4, 1));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0x80);

    assert!(sim.foot_mark_remove_for_test(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert_eq!(
        radio::take_test_trace(),
        vec![RadioTestEvent::ObjectMarkRefresh {
            receiver_sid: 2,
            sender_sid: Some(1),
            sender_cell_marked: Some(false),
            sender_cell_listed: Some(true),
            accepted: false,
        }]
    );
    assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
    assert!(sim.substrate.occupancy.contains_entity(4, 4, 2));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0x80);
    let log = radio::take_transmit_log();
    assert_eq!(log.len(), 2);
    assert!(log.iter().all(|event| {
        (event.sender_sid, event.msg, event.target_sid, event.reply) == (1, 13, 2, Some(1))
    }));
    for (id, contact) in [(1, 2), (2, 1)] {
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.seldom.radio_contacts.slot(0), Some(contact));
        assert_eq!(entity.seldom.tether.partner(), Some(contact));
    }
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng_before
    );
}

#[test]
fn foot_mark_refresh_is_immediate_and_does_not_reenter_techno_mark() {
    use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
    for (limbo, marked) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut sim = tethered_infantry();
        let actor = sim.substrate.entities.get_mut(1).unwrap();
        actor.lifecycle.set_in_limbo_for_test(limbo);
        actor.lifecycle.set_cell_marked_for_test(marked);
        let before = serde_json::to_value(sim.substrate.entities.get(1).unwrap()).unwrap();
        let rng_before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        assert!(crate::sim::world::Simulation::mark_entity_refresh(
            &sim.substrate,
            1
        ));
        assert_eq!(
            radio::transmit(
                &mut sim,
                2,
                1,
                RadioMessage::AnimStop,
                RadioPayload::default(),
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::FrameEffects::default(),
            ),
            RadioResponse::Roger
        );
        assert_eq!(
            serde_json::to_value(sim.substrate.entities.get(1).unwrap()).unwrap(),
            before
        );
        assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
        assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0x80);
        assert_eq!(radio::take_transmit_log().len(), 1);
        assert_eq!(
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng_before
        );
    }
}

#[test]
fn a_refused_mark_and_a_null_first_contact_do_not_emit_radio13() {
    use crate::sim::radio;
    let mut sim = tethered_infantry();
    assert!(!sim.foot_mark_remove_for_test(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .lifecycle
        .set_in_limbo_for_test(true);
    assert!(!foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert!(radio::take_transmit_log().is_empty());

    let actor = sim.substrate.entities.get_mut(1).unwrap();
    actor.lifecycle.set_in_limbo_for_test(false);
    actor.seldom.radio_contacts.set_capacity(2);
    assert_eq!(actor.seldom.radio_contacts.remove(2), Some(0));
    actor.seldom.radio_contacts.set_slot(1, 2);
    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert!(radio::take_transmit_log().is_empty());
    assert!(radio::take_test_trace().is_empty());
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(1),
        Some(2)
    );
}

fn cruising_jumpjet() -> Simulation {
    let mut sim = fixture(EntityCategory::Unit, LocomotorKind::Jumpjet);
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    let locomotor = entity.locomotor.as_mut().unwrap();
    locomotor
        .jumpjet_runtime_mut()
        .expect("jumpjet runtime")
        .link(&JumpjetParams {
            turn_rate: 4,
            speed: SimFixed::from_num(14),
            climb: 5.0,
            crash: 5.0,
            height: 500,
            accel: 2.0,
            wobbles: 0.15,
            deviation: 40,
            no_wobbles: false,
        });
    entity.position.set_exact_z_leptons_for_test(Some(500));
    sim
}

#[test]
fn mark_writes_the_unit_and_aircraft_raw_bits_and_never_an_infantrymans() {
    for (category, kind, expected_bits) in [
        (EntityCategory::Unit, LocomotorKind::Drive, 0x20),
        (EntityCategory::Aircraft, LocomotorKind::Fly, 0x40),
        (EntityCategory::Infantry, LocomotorKind::Walk, 0x00),
    ] {
        let mut sim = fixture(category, kind);
        foot_mark_put(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            1,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
        );
        assert!(sim.substrate.occupancy.contains_entity(4, 4, 1));
        assert_eq!(
            sim.substrate.raw_cell_occupation.ground_bits(4, 4),
            expected_bits,
            "{category:?}"
        );
        foot_mark_put(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            1,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
        );
        assert_eq!(
            sim.substrate
                .occupancy
                .count_on_layer(4, 4, MovementLayer::Ground),
            1
        );
        sim.foot_mark_remove_for_test(1, crate::rules::ruleset::RuleSet::empty_for_test(), None);
        assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
        assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0);
        assert!(
            !sim.substrate
                .entities
                .get(1)
                .unwrap()
                .lifecycle
                .cell_marked()
        );
    }
}

#[test]
fn an_airborne_fly_object_is_marked_without_joining_its_cell() {
    let mut sim = fixture(EntityCategory::Aircraft, LocomotorKind::Fly);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(600));
    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .lifecycle
            .cell_marked()
    );
    assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0);
    assert!(sim.foot_mark_remove_for_test(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert!(
        !sim.substrate
            .entities
            .get(1)
            .unwrap()
            .lifecycle
            .cell_marked()
    );
}

#[test]
fn a_cruising_jumpjet_clears_the_deck_bit_on_remove_and_joins_nothing_on_put() {
    let mut sim = cruising_jumpjet();

    *sim.path_grid = Some(std::sync::Arc::new(crate::sim::pathfinding::PathGrid::new(
        8, 8,
    )));
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .lifecycle
        .set_cell_marked_for_test(true);
    sim.substrate.raw_cell_occupation.mark_ground(4, 4, 0x20);
    sim.substrate.raw_cell_occupation.mark_deck(4, 4, 0x20);
    assert!(sim.foot_mark_remove_for_test(
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(4, 4), 0);
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0x20);

    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .lifecycle
            .cell_marked()
    );
    assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
    assert_eq!(sim.substrate.raw_cell_occupation.deck_bits(4, 4), 0);
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0x20);
}

#[test]
fn a_limbo_object_is_refused() {
    let mut sim = fixture(EntityCategory::Unit, LocomotorKind::Drive);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .lifecycle
        .set_in_limbo_for_test(true);
    assert!(!foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert!(
        !sim.substrate
            .entities
            .get(1)
            .unwrap()
            .lifecycle
            .cell_marked()
    );
    assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
}

#[test]
fn a_location_outside_the_map_is_marked_without_a_cell() {
    let mut sim = fixture(EntityCategory::Unit, LocomotorKind::Drive);
    let cells = (0..4)
        .flat_map(|y| {
            (0..4).map(move |x| crate::sim::world::common_raw_test_terrain_cell(x, y, 0, false))
        })
        .collect();
    *sim.resolved_terrain =
        Some(crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(4, 4, cells));
    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .lifecycle
            .cell_marked()
    );
    assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0);
}

#[test]
fn a_list_walk_passes_through_a_listed_landed_jumpjet() {
    use crate::sim::occupancy::CellObjectMember;
    let mut sim = fixture(EntityCategory::Unit, LocomotorKind::Drive);
    for (id, kind) in [(2, LocomotorKind::Jumpjet), (3, LocomotorKind::Drive)] {
        sim.substrate
            .entities
            .insert(actor(id, EntityCategory::Unit, kind));
    }
    for id in 1..=3 {
        assert!(foot_mark_put(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.overlay_grid,
            &mut sim.power_states,
            &sim.trigger_runtime,
            id,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None
        ));
    }
    assert!(sim.substrate.occupancy.contains_entity(4, 4, 2));
    let next = |sim: &Simulation, id| {
        next_cell_object(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            CellObjectMember::Entity(id),
        )
    };
    assert_eq!(next(&sim, 3), Some(CellObjectMember::Entity(2)));
    assert_eq!(next(&sim, 2), Some(CellObjectMember::Entity(1)));
}

#[test]
fn a_listed_landed_jumpjet_units_mark_writes_its_vehicle_bit() {
    let mut sim = fixture(EntityCategory::Unit, LocomotorKind::Jumpjet);
    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        None
    ));
    assert!(sim.substrate.occupancy.contains_entity(4, 4, 1));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), 0x20);
}

#[test]
fn the_query_pair_puts_back_the_mark_it_dropped() {
    let mut sim = fixture(EntityCategory::Unit, LocomotorKind::Drive);
    let rules = crate::rules::ruleset::RuleSet::empty_for_test();
    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        &rules,
        None
    ));
    let listed = sim.substrate.occupancy.contains_entity(4, 4, 1);
    let bits = sim.substrate.raw_cell_occupation.ground_bits(4, 4);
    assert!(listed && bits != 0);
    let before = sim.state_hash();
    let marked = foot_mark_query_lift(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        1,
        &rules,
        None,
    );
    let answer = sim.substrate.occupancy.contains_entity(4, 4, 1);
    foot_mark_query_restore(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        &rules,
        None,
        marked,
    );
    assert!(!answer, "the question is asked with the mark dropped");
    assert_eq!(
        sim.state_hash(),
        before,
        "the pair leaves the marked world as it found it"
    );
    assert!(sim.substrate.occupancy.contains_entity(4, 4, 1));
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(4, 4), bits);
}

#[test]
fn the_query_pair_of_an_unmarkable_object_changes_nothing() {
    let mut sim = fixture(EntityCategory::Unit, LocomotorKind::Drive);
    let rules = crate::rules::ruleset::RuleSet::empty_for_test();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .lifecycle
        .set_in_limbo_for_test(true);
    let marked = foot_mark_query_lift(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        1,
        &rules,
        None,
    );
    assert!(!marked);
    foot_mark_query_restore(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        1,
        &rules,
        None,
        marked,
    );
    assert!(!sim.substrate.occupancy.contains_entity(4, 4, 1));
}
