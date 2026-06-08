use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::world::next_cell_object;
use serde::Deserialize;

#[derive(Deserialize)]
struct Input {
    name: String,
    marked: u8,
    on_bridge: u8,
    xyz: [i32; 3],
    cell_level: u8,
}
#[derive(Deserialize)]
struct Row {
    input: Input,
    height: i32,
    low_flying: u8,
    high_flying: u8,
    dummy_xy: [i16; 2],
}
#[derive(Deserialize)]
struct Corpus {
    rows: Vec<Row>,
}

#[test]
fn unmarked_object_flight_predicates_do_not_query_the_map() {

    let mut terrain = ResolvedTerrainGrid::from_cells(
        25,
        25,
        (0..25)
            .flat_map(|y| (0..25).map(move |x| test_flat_cell(x, y)))
            .collect(),
    );
    terrain.test_set_native_allocated_cells(&[]);
    let dummy = terrain.shared_cell_dummy();
    dummy.stamp_coord(111, -222);
    let mut entity = GameEntity::test_default(1, "FV", "Americans", 10, 20);
    entity.position.set_exact_z_leptons_for_test(Some(624));
    entity.lifecycle.set_cell_marked_for_test(false);
    assert!(!is_low_flying(&entity, Some(&terrain), None));
    assert!(!is_high_flying(&entity, Some(&terrain), None));
    assert_eq!(dummy.snapshot().coord, (111, -222));
}

#[test]
fn a_paratroopers_fall_moves_its_location_z_to_the_ground_or_deck() {
    use crate::sim::movement::parachute_descent::begin_parachute_descent;
    use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;

    for (on_bridge, floor) in [(false, 0), (true, BRIDGE_DECK_HEIGHT_LEPTONS)] {
        let mut sim = crate::sim::world::Simulation::new();
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(
            25,
            25,
            (0..25)
                .flat_map(|y| (0..25).map(move |x| test_flat_cell(x, y)))
                .collect(),
        ));
        let mut paratrooper = GameEntity::test_default(1, "E1", "Americans", 10, 10);
        paratrooper.lifecycle.set_in_limbo_for_test(false);
        paratrooper.lifecycle.set_cell_marked_for_test(true);
        paratrooper.set_on_bridge(on_bridge);
        paratrooper.set_attached_anim_flag(true);
        sim.substrate.entities.insert(paratrooper);
        assert!(begin_parachute_descent(
            &mut sim.substrate.entities,
            1,
            floor + 212
        ));
        fn entity(sim: &crate::sim::world::Simulation) -> &GameEntity {
            sim.substrate.entities.get(1).unwrap()
        }

        for _ in 0..3 {
            assert!(!sim.advance_fall(
                1,
                -3,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::FrameEffects::default(),
            ));
        }
        let t = sim.resolved_terrain.clone();
        assert_eq!(current_fly_height(entity(&sim), t.as_ref()), 209);
        assert!(is_high_flying(entity(&sim), t.as_ref(), None));
        assert!(!sim.advance_fall(
            1,
            -3,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::FrameEffects::default(),
        ));
        assert_eq!(current_fly_height(entity(&sim), t.as_ref()), 206);
        assert!(is_low_flying(entity(&sim), t.as_ref(), None));

        let mut frames = 4;
        while !sim.advance_fall(
            1,
            -3,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut crate::sim::world::FrameEffects::default(),
        ) {
            frames += 1;
            assert!(frames < 100, "the fall must ground");
        }
        let landed = entity(&sim);
        assert!(!landed.is_falling_down());
        assert_eq!(
            landed.position.exact_z_leptons(),
            Some(floor),
            "SetHeight(0)"
        );
        assert_eq!(current_fly_height(landed, t.as_ref()), 0);
    }
}

#[test]
fn a_falling_paratrooper_is_marked_again_at_the_head_of_its_cell() {
    use crate::map::entities::EntityCategory;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::movement::parachute_descent::begin_parachute_descent;
    use crate::sim::occupancy::CellObjectMember::Entity;

    let mut sim = crate::sim::world::Simulation::new();
    *sim.interner = crate::sim::intern::test_interner();
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(
        25,
        25,
        (0..25)
            .flat_map(|y| (0..25).map(move |x| test_flat_cell(x, y)))
            .collect(),
    ));
    for id in [1, 2] {
        let mut infantry = GameEntity::test_default(id, "E1", "Americans", 10, 10);
        infantry.set_category_for_test(EntityCategory::Infantry);
        infantry.lifecycle.set_in_limbo_for_test(false);
        infantry.lifecycle.set_cell_marked_for_test(false);
        infantry.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        infantry.position.set_exact_z_leptons_for_test(Some(0));
        sim.substrate.entities.insert(infantry);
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
    assert!(begin_parachute_descent(
        &mut sim.substrate.entities,
        1,
        1000
    ));
    let next = |sim: &crate::sim::world::Simulation, id| {
        next_cell_object(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            crate::sim::occupancy::CellObjectMember::Entity(id),
        )
    };
    assert_eq!(next(&sim, 2), Some(Entity(1)));

    assert!(!sim.advance_fall(
        1,
        -3,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(next(&sim, 1), Some(Entity(2)));
    let paratrooper = sim.substrate.entities.get(1).unwrap();
    assert!(paratrooper.lifecycle.cell_marked());
    assert!(paratrooper.is_falling_down());
}
