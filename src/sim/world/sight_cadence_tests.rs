use super::*;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_diplomacy::make_enemy;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::FrameEffects;
use crate::sim::world::command_schedule::take_due_commands;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_map_services::set_input_delay_ticks;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_playfield_size_height_for_test;

fn retail_arena() -> Option<(Simulation, RuleSet, PathGrid)> {
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    let mut sim = Simulation::new();
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let owner = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    sim.session.set_current_house_for_test(Some(owner));
    Some((sim, rules, grid))
}

#[test]
fn retail_harrier_flight_refreshes_sight_edges_and_retains_height_across_save() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 128);
    let owner = sim.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 64,
        ..crate::sim::arena_fixture::OPEN_PLAYFIELD
    }));
    set_playfield_size_height_for_test(&mut sim.playfield_size_height, Some(64));
    set_input_delay_ticks(&mut sim.input_delay_ticks, 0);
    for (kind, house, cell) in [
        ("GAPOWR", "Americans", (40, 48)),
        ("NAPOWR", "Russians", (90, 80)),
    ] {
        sim.spawn_object(kind, house, cell.0, cell.1, 0, &rules)
            .expect("stock power plants keep both skirmish houses alive");
    }
    let grid = sim.path_grid.clone();
    sim.advance_tick(&[], Some(&rules), grid.as_deref(), None, 33);
    let plane = sim
        .spawn_object("ORCA", "Americans", 50, 64, 0, &rules)
        .expect("a stock Harrier on open ground");
    let mut commands = vec![CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Move {
            entity_id: plane,
            target_rx: 100,
            target_ry: 64,
        },
    )];
    let mut previous_height = 0;
    let mut saw_changed_height = false;
    let mut saved_at_cruise = false;
    let mut repaired_ground_edge = false;
    for _ in 0..1200 {
        let entity = sim.entities().get(plane).expect("the Harrier stays alive");
        let timer = entity.seldom.sight_refresh_timers.timer(owner);
        let height = crate::sim::movement::air_movement::current_fly_height(
            entity,
            sim.resolved_terrain.as_ref(),
        );
        let before_ground = {
            let view = &sim.fog.by_owner_mut_for_test()[&owner];
            (0..128u16)
                .flat_map(|y| {
                    (0..128u16).map(move |x| view.map_cell_edge_cache_for_test((x, y)).0[0])
                })
                .collect::<Vec<_>>()
        };
        let grid = sim.path_grid.clone();
        let ((), trace) = trace_reveal_calls(|| {
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
        });
        commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        if sim
            .entities()
            .get(plane)
            .unwrap()
            .seldom
            .sight_refresh_timers
            .timer(owner)
            == timer
        {
            continue;
        }
        assert!(height > 0, "the periodic high-flight refresh ran");
        let radius = sim.fog.source_sight(plane, owner).unwrap().radius;
        assert_eq!(radius, 8, "stock Harrier sight at this flight level");
        let inner = if previous_height == height { 5 } else { 0 };
        previous_height = height;
        assert_eq!(
            trace.border_scans.len(),
            1,
            "the Foot sight suffix must run"
        );
        let (origin, outer) = trace.border_scans[0];
        assert_eq!(outer, 11);
        let expected = vision::sight_border_cells(origin, outer, inner);
        assert_eq!(expected.len(), if inner == 0 { 369 } else { 308 });
        assert_eq!(trace.border_receivers, expected);
        assert_eq!(trace.walks.len(), 2);
        let walked: std::collections::BTreeSet<_> = trace.walks.iter().flatten().copied().collect();
        repaired_ground_edge |= trace.edge_visits == 0
            && expected
                .iter()
                .zip(&trace.border_ground_after)
                .any(|(cell, after)| {
                    !walked.contains(cell)
                        && before_ground[usize::from(cell.1) * 128 + usize::from(cell.0)] != *after
                });
        saw_changed_height |= inner == 0;
        if height == rules.general.flight_level && !saved_at_cruise {
            let retained = sim
                .entities()
                .get(plane)
                .unwrap()
                .seldom
                .sight_refresh_timers
                .clone();
            let bytes =
                crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "foot-flight-height", 0);
            sim = crate::sim::snapshot::GameSnapshot::load(&bytes)
                .unwrap()
                .sim;
            sim.restore_after_snapshot_load().unwrap();
            assert_eq!(
                sim.entities()
                    .get(plane)
                    .unwrap()
                    .seldom
                    .sight_refresh_timers,
                retained
            );
            saved_at_cruise = true;
        } else if saved_at_cruise && inner == 5 {
            assert!(saw_changed_height);
            assert!(
                repaired_ground_edge,
                "the border stored an edge outside both reveal walks"
            );
            return;
        }
    }
    panic!("the real Move flight must reach a stable-height refresh after save/load");
}

#[test]
fn aircraft_uncached_ground_sight_uses_one_cell_radius_without_replacing_its_source() {
    for (kind, sight, resize) in [
        ("ORCA", 8, false),
        ("SPYP", 0, false),
        ("ORCA", 8, true),
        ("SPYP", 0, true),
    ] {
        let Some((mut sim, rules, _)) = retail_arena() else {
            return;
        };
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        *sim.fog = vision::FogState::new(32, 32);
        assert_eq!(rules.object(kind).unwrap().sight, sight);
        let owner = sim.intern("Americans");
        let id = sim
            .spawn_object(kind, "Americans", 16, 16, 0, &rules)
            .unwrap();
        let entity = sim.entities().get(id).unwrap();
        assert_eq!(entity.category(), EntityCategory::Aircraft);
        assert_eq!(
            crate::sim::movement::air_movement::current_fly_height(
                entity,
                sim.resolved_terrain.as_ref()
            ),
            0
        );
        assert!(entity.seldom.discovery.discovered_by_current_house());
        assert!(
            sim.substrate
                .display
                .members(super::super::display_layers::DisplayLayer::GROUND)
                .contains(&id)
        );

        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .in_playfield
            .store(false);
        let held = sim.fog.sight_admissions_for_test().clone();
        let rng = sim.scenario_rng.native_state_hex();
        let ((), trace) = trace_reveal_calls(|| {
            if resize {
                assert!(sim.change_visible_map_area([2, 2, 16, 12], UninitContext::new(&rules)));
                assert!(sim.entities().get(id).unwrap().in_playfield());
            } else {
                grow_shroud(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.display,
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.discovery_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &sim.house_alliances,
                    &mut sim.houses,
                    &mut sim.reveal_viewers,
                    &sim.path_grid,
                    &sim.resolved_terrain,
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    UninitContext::new(&rules),
                );
            }
        });

        let cells = vec![
            (16, 16),
            (17, 15),
            (16, 15),
            (15, 15),
            (15, 16),
            (17, 16),
            (15, 17),
            (16, 17),
            (17, 17),
        ];
        assert_eq!(
            trace.walks,
            [cells.clone(), cells],
            "{kind}, resize={resize}"
        );
        assert!(
            trace.border_receivers.is_empty(),
            "Aircraft See has no567DA0"
        );
        assert!(sim.fog.is_ground_unshrouded(owner, 17, 17));
        assert_eq!(sim.fog.sight_admissions_for_test(), &held);
        assert_eq!(sim.scenario_rng.native_state_hex(), rng);
    }
}

#[test]
fn aircraft_uncached_airborne_sight_uses_raw_type_range_and_skips_zero() {
    for (kind, sight) in [("ORCA", 8), ("SPYP", 0)] {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 1, 128);
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        let owner = sim.intern("Americans");
        sim.session.set_current_house_for_test(Some(owner));
        sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 50,
            ..crate::sim::arena_fixture::OPEN_PLAYFIELD
        }));
        set_playfield_size_height_for_test(&mut sim.playfield_size_height, Some(50));
        *sim.fog = vision::FogState::new(128, 128);
        let id = sim
            .spawn_object(kind, "Americans", 75, 50, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .put_z(4000);
        assert_eq!(rules.object(kind).unwrap().sight, sight);
        assert!(!sim.session.game_options().fog_of_war);
        let held = sim.fog.sight_admissions_for_test().clone();
        let ((), trace) = trace_reveal_calls(|| {
            reveal_uncached_object_sight(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &mut sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                false,
                false,
                None,
                UninitContext::new(&rules),
            );
        });
        if sight == 0 {
            assert!(trace.walks.is_empty());
        } else {
            assert_eq!(trace.walks.len(), 2);
            assert_eq!(trace.walks[0], trace.walks[1]);

            assert_eq!(trace.walks[0][0], (56, 31));
            assert_eq!(trace.walks[0].len(), 205);
            assert!(trace.walks[0].contains(&(64, 31)));
            assert!(
                !trace.walks[0].contains(&(65, 31)),
                "no elevation-added ninth ring"
            );
        }
        assert!(trace.border_receivers.is_empty());
        assert_eq!(sim.fog.sight_admissions_for_test(), &held);
    }
}

#[test]
fn aircraft_uncached_sight_rereads_its_location_between_map_passes() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let id = sim
        .spawn_object("ORCA", "Americans", 16, 16, 0, &rules)
        .unwrap();

    *sim.fog = vision::FogState::new(32, 32);
    let rng = sim.scenario_rng.native_state_hex();
    let ((), trace) = trace_reveal_calls(|| {
        with_first_cell_receiver(
            move |entities, _| {
                let entity = entities.get_mut(id).unwrap();
                entity.position.set_rx_for_test(20);
                entity.position.put_z(416);
                entity.seldom.sight.set_vision_range_for_test(10);
            },
            || {
                reveal_uncached_object_sight(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.discovery_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &sim.house_alliances,
                    &mut sim.houses,
                    &mut sim.reveal_viewers,
                    &sim.path_grid,
                    &sim.resolved_terrain,
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    id,
                    false,
                    false,
                    None,
                    UninitContext::new(&rules),
                )
            },
        )
    });
    assert_eq!(trace.walks.len(), 2);
    assert_eq!(trace.walks[0][0], (16, 16));
    assert_eq!(trace.walks[1][0], (18, 14));
    assert_eq!(trace.walks[0].len(), 9);
    assert_eq!(
        trace.walks[1].len(),
        9,
        "radius1 was retained before the callback"
    );
    assert!(trace.border_receivers.is_empty());
    assert!(sim.fog.sight_admissions_for_test().is_empty());
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
}

#[test]
fn aircraft_uncached_sight_rereads_owner_before_the_second_house_admission() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let other = add_computer_house(&mut sim, "Russians");
    let id = sim
        .spawn_object("ORCA", "Americans", 16, 16, 0, &rules)
        .unwrap();
    *sim.fog = vision::FogState::new(32, 32);
    let ((), trace) = trace_reveal_calls(|| {
        with_first_cell_receiver(
            move |entities, _| entities.change_owner(id, other),
            || {
                reveal_uncached_object_sight(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.discovery_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &sim.house_alliances,
                    &mut sim.houses,
                    &mut sim.reveal_viewers,
                    &sim.path_grid,
                    &sim.resolved_terrain,
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    id,
                    false,
                    false,
                    None,
                    UninitContext::new(&rules),
                )
            },
        )
    });
    assert_eq!(trace.walks.len(), 2);
    assert_eq!(
        trace.notifications.len(),
        9,
        "the nonallied second owner cannot notify the player"
    );
    assert_eq!(sim.entities().get(id).unwrap().owner(), other);
    assert!(sim.fog.sight_admissions_for_test().is_empty());
}

fn sight_origin(sim: &Simulation, id: u64) -> (u16, u16) {
    let owner = sim.substrate.entities.get(id).unwrap().owner();
    let admission = &sim.fog.sight_admissions_for_test()[&(id, owner)];
    (admission.origin.0, admission.origin.1)
}

#[test]
fn a_movers_sight_moves_at_each_cell_arrival() {
    for kind in ["MTNK", "E1"] {
        let Some((mut sim, rules, grid)) = retail_arena() else {
            return;
        };
        let id = sim
            .spawn_object(kind, "Americans", 10, 10, 0, &rules)
            .unwrap();
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let order = CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::Move {
                entity_id: id,
                target_rx: 13,
                target_ry: 10,
            },
        );
        let _ = sim.advance_tick(&[order], Some(&rules), Some(&grid), None, 67);
        let mut origins = vec![sight_origin(&sim, id)];
        let mut trailed = false;
        for _ in 0..400 {
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            let entity = sim.substrate.entities.get(id).unwrap();
            let origin = sight_origin(&sim, id);
            trailed |= origin != (entity.position.rx(), entity.position.ry());
            if origins.last() != Some(&origin) {
                origins.push(origin);
            }
        }
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            (entity.position.rx(), entity.position.ry()),
            (13, 10),
            "{kind}: precondition, it arrived"
        );
        assert!(trailed, "{kind}: its sight trails it into each next cell");
        assert_eq!(
            origins,
            [(10, 10), (11, 10), (12, 10), (13, 10)],
            "{kind}: one reveal per arrival"
        );
    }
}

#[test]
fn source_release_retains_its_cached_geometry_until_teardown() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    *sim.fog = vision::FogState::new(32, 32);
    let owner = sim.intern("Americans");
    let id = sim
        .spawn_object("AMCV", "Americans", 16, 16, 0, &rules)
        .unwrap();
    let held = sim.fog.sight_admissions_for_test()[&(id, owner)].clone();
    assert!(held.latched);
    sim.techno_limbo_with_rules(id, &rules);
    let cache = sim.fog.sight_admissions_for_test()[&(id, owner)].clone();
    assert!(!cache.latched);
    assert_eq!((cache.origin, cache.radius), (held.origin, held.radius));
    assert!(
        cache.cells.is_empty(),
        "inactive cache retains no active footprint index"
    );
    let config = sight_reveal_config(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.houses,
        &rules,
    );
    refresh_sight_sources(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &config,
        &rules,
    );
    assert_eq!(sim.fog.sight_admissions_for_test()[&(id, owner)], cache);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "inactive-sight-cache", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;

    let hash = restored.state_hash();
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(
        restored.fog.sight_admissions_for_test()[&(id, owner)],
        cache
    );
    assert_eq!(restored.state_hash(), hash);

    restored
        .fog
        .sight_admissions_mut_for_test()
        .get_mut(&(id, owner))
        .unwrap()
        .radius += 1;
    assert_ne!(restored.state_hash(), hash);
    let pending_cache = restored.fog.sight_admissions_for_test()[&(id, owner)].clone();
    restored.uninit_with_rules(id, &rules);

    assert!(restored.entities().get(id).is_some());
    assert!(restored.substrate.pending_delete.contains_object(&id));
    assert_eq!(
        restored.fog.sight_admissions_for_test()[&(id, owner)],
        pending_cache
    );

    restored.process_pending_delete_with(
        &rules,
        &mut FrameEffects::default(),
        1,
        restored.session.started(),
    );
    assert!(restored.entities().get(id).is_none());
    assert!(!restored.substrate.pending_delete.contains_object(&id));
    assert!(
        !restored
            .fog
            .sight_admissions_for_test()
            .keys()
            .any(|key| key.0 == id)
    );
}

#[test]
fn exact_zero_sight_gate_differs_from_empty_walk_and_override() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=ZERO\n1=NEGATIVE\n[ZERO]\nStrength=100\nSight=0\nSpeed=0\n\
         [NEGATIVE]\nStrength=100\nSight=-1\nSpeed=0\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    *sim.fog = vision::FogState::new(32, 32);
    let owner = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let zero = sim
        .spawn_object("ZERO", "Americans", 16, 16, 0, &rules)
        .unwrap();
    assert!(!sim.fog.sight_is_latched(zero, owner));
    assert!(!sim.fog.is_cell_revealed(owner, 16, 16));
    let negative = sim
        .spawn_object("NEGATIVE", "Americans", 24, 24, 0, &rules)
        .unwrap();
    let admission = &sim.fog.sight_admissions_for_test()[&(negative, owner)];
    assert!(admission.latched);
    assert_eq!(admission.radius, -1);
    assert!(admission.cells.is_empty());
    sim.refresh_object_sight(
        zero,
        &rules,
        3,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(sim.fog.sight_is_latched(zero, owner));
    assert_eq!(
        sim.fog.sight_admissions_for_test()[&(zero, owner)].radius,
        3
    );
    assert!(sim.fog.is_cell_revealed(owner, 16, 16));
    let held = sim.fog.sight_admissions_for_test()[&(zero, owner)].clone();
    let config = sight_reveal_config(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.houses,
        &rules,
    );
    refresh_sight_sources(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &config,
        &rules,
    );
    assert_eq!(
        sim.fog.sight_admissions_for_test()[&(zero, owner)],
        held,
        "rawSight0 override remains active across projection frames"
    );
}

#[test]
fn a_source_release_after_its_unlimbo_walk_is_not_resurrected_by_the_next_frame() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    *sim.fog = vision::FogState::new(32, 32);
    let owner = sim.intern("Americans");
    let id = sim
        .spawn_object("AMCV", "Americans", 16, 16, 0, &rules)
        .unwrap();
    sim.techno_limbo_with_rules(id, &rules);

    *sim.fog = vision::FogState::new(32, 32);
    with_first_cell_receiver(
        move |_, fog| {
            let source = fog.sight_admissions_for_test()[&(id, owner)].clone();
            assert!(
                source.latched,
                "full source metadata precedes the first receiver"
            );
            assert!(source.cells.len() > 1);
            let later = source.cells[1];
            assert!(
                !fog.is_ground_open(owner, later.0, later.1),
                "metadata must not publish later Cell ground early"
            );
        },
        || {
            sim.reveal_entity_with_context(id, UninitContext::new(&rules));
            assert!(!sim.substrate.entities.get(id).unwrap().lifecycle.in_limbo());
        },
    );
    let source = sim.fog.sight_admissions_for_test()[&(id, owner)].clone();
    release_object_sight_with_context(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        UninitContext::new(&rules),
    );
    let released = &sim.fog.sight_admissions_for_test()[&(id, owner)];
    assert!(!released.latched);
    assert_eq!(
        (released.origin, released.radius),
        (source.origin, source.radius)
    );
    assert!(!sim.fog.sight_is_latched(id, owner));
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .lifecycle
            .object_alive()
    );
    let cache = sim.fog.sight_admissions_for_test()[&(id, owner)].clone();
    let before = sim.fog.by_owner()[&owner].shroud_knowledge_raw().to_vec();
    let config = sight_reveal_config(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.houses,
        &rules,
    );
    refresh_sight_sources(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &config,
        &rules,
    );
    assert_eq!(sim.fog.sight_admissions_for_test()[&(id, owner)], cache);
    assert!(!sim.fog.sight_is_latched(id, owner));
    assert_eq!(sim.fog.by_owner()[&owner].shroud_knowledge_raw(), before);
}

#[test]
fn unlimbo_keeps_its_single_alive_admission_across_sight_callbacks() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    *sim.fog = vision::FogState::new(32, 32);
    let owner = sim.intern("Americans");
    let id = sim
        .spawn_object("AMCV", "Americans", 16, 16, 0, &rules)
        .unwrap();
    let type_id = sim.substrate.entities.get(id).unwrap().type_ref();
    let category = crate::map::entities::EntityCategory::Unit;
    sim.techno_limbo_with_rules(id, &rules);
    let before = sim.houses[&owner]
        .tracking()
        .active_count(category, type_id);
    *sim.fog = vision::FogState::new(32, 32);
    with_first_cell_receiver(
        move |entities, _| {
            entities
                .get_mut(id)
                .unwrap()
                .lifecycle
                .set_object_alive_for_test(false);
        },
        || {
            sim.reveal_entity_with_context(
                id,
                UninitContext::new(&rules).with_unlimbo_facing(Some(37)),
            );
        },
    );
    let source = sim.substrate.entities.get(id).unwrap();
    assert!(!source.lifecycle.object_alive());
    assert_eq!(
        sim.houses[&owner]
            .tracking()
            .active_count(category, type_id),
        before + 1,
        "6F6D8F Added_To_Game follows the pre-callback alive admission"
    );
    assert_eq!(
        source.body_facing_current(sim.session.binary_frame()),
        u16::from(37_u8) << 8,
        "6F6DAA facing belongs to the same admitted suffix"
    );
}

fn retail_goldst_initial_scenario() -> crate::headless_scenario::HeadlessScenario {
    use crate::skirmish_launch::{
        AiDifficulty, LaunchCountry, LaunchStartPosition, SkirmishLaunchOptions,
    };
    let retail = std::path::PathBuf::from(
        std::env::var("RA2_DIR").expect("RA2_DIR names the retail install"),
    );
    let mut session = crate::headless_scenario::battle_session(
        "GoldSt.mmx",
        &[(LaunchCountry::France, AiDifficulty::Easy)],
    );
    session.local_player_mut().name = "JIM-OBSERVER".to_owned();
    session.local_slot_mut().country = LaunchCountry::America;
    session.local_slot_mut().start_position = LaunchStartPosition::Position(3);
    session.opponents[0].start_position = LaunchStartPosition::Position(0);
    session.options = SkirmishLaunchOptions {
        starting_credits: 10_000,
        unit_count: 0,
        tech_level: 10,
        game_speed: 1,
        default_ai_difficulty: 0,
        short_game: false,
        bases: true,
        bridges_destroyable: true,
        super_weapons: true,
        build_off_ally: true,
        crates: true,
        mcv_redeploy: true,
        fog_of_war: false,
        shroud: true,
        tiberium_grows: true,
        multi_engineer: false,
        harvester_truce: false,
        no_harvester_auto_attack: false,
        ally_change_allowed: true,
        bans: Default::default(),
        teams: None,
        auto_balance: false,
        queue: Vec::new(),
        host_rules: Default::default(),
    };
    let scenario =
        crate::headless_scenario::load_session(&retail, "GoldSt.mmx", 0x1234_5678, session)
            .expect("ordinary GoldSt Battle load");
    scenario
}

#[test]
fn a_source_event_keeps_one_notification_admission_across_logical_planes() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    let owner = sim.intern("Americans");
    let ally = sim.intern("Alliance");
    assert!(
        owner < ally,
        "the fixture visits the original player plane first"
    );

    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            ally, 0, None, true, 0, 10,
        ));

    sim.house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("ALLIANCE".into());
    *sim.fog = vision::FogState::new(32, 32);
    let id = sim
        .spawn_object("AMCV", "Americans", 16, 16, 0, &rules)
        .unwrap();
    sim.techno_limbo_with_rules(id, &rules);
    *sim.fog = vision::FogState::new(32, 32);
    let ((), calls) = trace_reveal_calls(|| {
        sim.reveal_entity_with_context(id, UninitContext::new(&rules));
    });
    let source = &sim.fog.sight_admissions_for_test()[&(id, owner)];
    assert!(source.cells.len() > 1);
    assert_eq!(
        calls.notifications.len(),
        source.cells.len(),
        "one native admitted walk; the later projected ally is not a second callback walk",
    );
    assert!(sim.fog.sight_is_latched(id, ally));
    assert!(sim.fog.is_cell_revealed(owner, 16, 16));
    assert!(sim.fog.is_cell_revealed(ally, 16, 16));
}

#[test]
fn an_infantry_corpse_keeps_its_sight_until_its_uninit() {
    let art = crate::rules::ini_parser::IniFile::from_str(
        &crate::rules::retail_ini_fixture::GI_ART_EXCERPT.replace("Die1=134,15,0", "Die1=134,3,0"),
    );
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [E1]\nImage=GI\nStrength=100\nSpeed=4\nSight=5\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    *sim.fog = vision::FogState::new(32, 32);
    let owner = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let id = sim
        .spawn_object("E1", "Americans", 16, 16, 0, &rules)
        .unwrap();
    assert!(sim.fog.sight_is_latched(id, owner));
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .health
        .set_for_test(0);
    sim.begin_infantry_death_sequence(id, crate::sim::world::InfantryDeathSequence::Die1, &rules);
    let mut visits = 0;
    while sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|corpse| corpse.lifecycle.object_alive())
    {
        assert!(
            sim.fog.sight_is_latched(id, owner),
            "visit {visits}: the corpse holds its sight"
        );
        sim.advance_tick(&[], Some(&rules), None, None, 100);
        visits += 1;
        assert!(visits < 10, "the three-frame Die1 ends");
    }
    assert!(visits > 1, "the corpse took visits");
    assert!(!sim.fog.sight_is_latched(id, owner));
}

fn add_computer_house(sim: &mut Simulation, name: &str) -> crate::sim::intern::InternedId {
    let id = sim.intern(name);
    let side = sim.houses.order().len() as u8;
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            id, side, None, false, 0, 10,
        ));
    id
}

#[test]
fn a_reveal_before_navigation_publication_tests_the_cell_heights() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    *sim.fog = vision::FogState::new(32, 32);
    let owner = sim.intern("Americans");
    let id = sim
        .spawn_object("MTNK", "Americans", 12, 16, 0, &rules)
        .unwrap();
    let flat = sim.fog.sight_admission(id, owner).unwrap().cells.clone();
    sim.techno_limbo_with_rules(id, &rules);

    let terrain = sim.resolved_terrain.as_mut().unwrap();
    for y in 0..32 {
        terrain.cell_mut_for_test(15, y).unwrap().level = 8;
    }
    *sim.path_grid = None;
    sim.reveal_entity_with_context(id, UninitContext::new(&rules));
    assert!(!sim.substrate.entities.get(id).unwrap().lifecycle.in_limbo());
    let early = sim.fog.sight_admission(id, owner).unwrap().cells.clone();
    assert_ne!(early, flat, "the cliff hides cells before publication");
    let grid = PathGrid::from_resolved_terrain(sim.resolved_terrain.as_ref().unwrap());
    install_fixture_path_grid(&mut sim.path_grid, Some(&grid));
    sim.refresh_object_sight(
        id,
        &rules,
        0,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.fog.sight_admission(id, owner).unwrap().cells,
        early,
        "the same cells after publication"
    );
    sim.techno_limbo_with_rules(id, &rules);
    let config = sight_reveal_config(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.houses,
        &rules,
    );
    refresh_sight_sources(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &config,
        &rules,
    );
    for y in 0..32 {
        for x in 0..32 {
            assert!(!sim.fog.is_cell_visible(owner, x, y), "({x}, {y})");
        }
    }
}

#[test]
fn an_owner_change_moves_the_sight_to_the_new_owner_within_the_call() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    *sim.fog = vision::FogState::new(32, 32);
    let americans = sim.intern("Americans");
    let russians = add_computer_house(&mut sim, "Russians");
    let id = sim
        .spawn_object("MTNK", "Americans", 16, 16, 0, &rules)
        .unwrap();
    assert!(sim.fog.sight_is_latched(id, americans));
    sim.change_owner_with_rules(id, russians, &rules, None, &mut FrameEffects::default());
    assert!(!sim.fog.sight_is_latched(id, americans), "0x0070172F");
    assert!(!sim.fog.is_cell_visible(americans, 16, 16));

    assert!(!sim.fog.sight_is_latched(id, russians));
    assert!(!sim.fog.by_owner().contains_key(&russians));
}

#[test]
fn an_alliance_moves_the_allys_building_sight_within_the_call() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    *sim.fog = vision::FogState::new(32, 32);
    let americans = sim.intern("Americans");
    let russians = add_computer_house(&mut sim, "Russians");

    add_computer_house(&mut sim, "Confederation");
    let standing = sim
        .spawn_object("NAPOWR", "Russians", 22, 8, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("MTNK", "Russians", 8, 22, 0, &rules)
        .unwrap();

    sim.refresh_object_sight(
        tank,
        &rules,
        7,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let tank_source = sim
        .fog
        .source_sight(tank, americans)
        .expect("the American logical client ran UpdateReveal before its map gate");
    assert_eq!(tank_source.radius, 7);
    assert!(
        !sim.fog.by_owner().contains_key(&russians),
        "a computer house has no map (0x00567AB0..0x00567B12)"
    );
    assert!(!sim.fog.sight_is_latched(standing, americans));
    let american_source = sim
        .fog
        .source_sight(standing, americans)
        .expect("the American logical client ran UpdateReveal before its map gate");
    assert!(american_source.latched);
    assert!(sim.fog.sight_admission(standing, americans).is_none());
    let owner_origin = american_source.origin;

    sim.make_ally(
        russians,
        americans,
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    assert_eq!(
        sim.fog.source_sight(standing, americans),
        Some(american_source),
        "MakeAlly cannot reopen a source already latched for that client"
    );
    assert!(
        sim.fog.sight_admission(standing, americans).is_none(),
        "UpdateReveal @0x0070AF50 returns at +0x250 before RevealArea"
    );
    assert!(
        !sim.fog
            .is_cell_visible(americans, owner_origin.0, owner_origin.1)
    );

    assert!(!sim.fog.sight_is_latched(tank, americans));
    let config = sight_reveal_config(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.houses,
        &rules,
    );
    refresh_sight_sources(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &config,
        &rules,
    );
    assert!(
        !sim.fog.sight_is_latched(tank, americans),
        "the frame pass reveals nothing"
    );
    assert_eq!(
        sim.fog.source_sight(tank, americans),
        Some(tank_source),
        "the frame pass keeps the last reveal's source"
    );

    let plant = sim
        .spawn_object("NAPOWR", "Russians", 22, 22, 0, &rules)
        .unwrap();
    let origin = sim.fog.sight_admission(plant, americans).unwrap().origin;
    assert!(sim.fog.sight_is_latched(plant, americans));
    assert!(sim.fog.is_cell_visible(americans, origin.0, origin.1));

    let ((), release_trace) = trace_reveal_calls(|| {
        make_enemy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.fog,
            &mut sim.house_alliances,
            &mut sim.sound_events,
            &sim.projectiles,
            &sim.team_script_vm,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            russians,
            americans,
            &rules,
            &mut FrameEffects::default(),
            false,
        );
    });
    assert!(
        release_trace
            .walks
            .iter()
            .any(|cells| cells.contains(&(owner_origin.0, owner_origin.1))),
        "the latched American source releases its cached area even without an American contribution receipt"
    );
    assert!(!sim.fog.source_sight_is_latched(standing, americans));
    assert!(
        !sim.fog.sight_is_latched(plant, americans),
        "0x004F9FD8's release precedes the bit write"
    );
    assert!(!sim.fog.is_cell_visible(americans, origin.0, origin.1));

    sim.make_ally(
        russians,
        americans,
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    assert!(
        sim.fog.sight_is_latched(plant, americans),
        "0x004ADDE4 passes UpdateReveal's latch test"
    );
    assert!(sim.fog.is_cell_visible(americans, origin.0, origin.1));
    assert!(!sim.fog.sight_is_latched(tank, americans));
}

#[test]
fn an_ex_ally_keeps_a_mobile_footprint_after_its_next_cell_arrival() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    assert!(rules.general.allies_allowed);
    assert!(rules.general.ally_reveal);
    let mut sim = Simulation::new();
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let americans = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            americans, 0, None, true, 0, 10,
        ));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session.set_current_house_for_test(Some(americans));
    *sim.fog = vision::FogState::new(32, 32);
    let russians = add_computer_house(&mut sim, "Russians");
    add_computer_house(&mut sim, "Confederation");

    let tank = sim
        .spawn_object("MTNK", "Russians", 10, 10, 0, &rules)
        .unwrap();
    sim.make_ally(
        russians,
        americans,
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    let arrive = |sim: &mut Simulation| {
        let entity = sim.substrate.entities.get_mut(tank).unwrap();
        entity
            .position
            .set_rx_for_test(entity.position.rx().saturating_add(1));
        sim.per_cell_process(
            tank,
            crate::sim::movement::PerCellReason::Arrival,
            &rules,
            None,
            &mut FrameEffects::default(),
        )
        .unwrap();
    };
    let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    arrive(&mut sim);
    let old_sight = sim
        .fog
        .sight_admission(tank, americans)
        .expect("the allied mobile's arrival reveals to the human map")
        .clone();
    let old_cell = (old_sight.origin.0, old_sight.origin.1);
    assert!(sim.fog.source_sight_is_latched(tank, americans));
    assert!(sim.fog.is_cell_visible(americans, old_cell.0, old_cell.1));

    make_enemy(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.sound_events,
        &sim.projectiles,
        &sim.team_script_vm,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.path_grid,
        &sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        russians,
        americans,
        &rules,
        &mut FrameEffects::default(),
        false,
    );
    assert!(
        sim.fog.is_cell_visible(americans, old_cell.0, old_cell.1),
        "MakeEnemy's mobile arm leaves the prior map footprint"
    );
    assert!(sim.fog.source_sight_is_latched(tank, americans));

    let owner_plane = &sim.fog.by_owner()[&americans];
    let old_index =
        usize::from(old_cell.1) * usize::from(sim.fog.width()) + usize::from(old_cell.0);
    let old_allied_sources = owner_plane.shroud_knowledge_raw()[old_index].allied_sources();
    assert!(old_allied_sources > 0);

    arrive(&mut sim);
    assert!(sim.fog.source_sight_is_latched(tank, americans));
    assert!(
        sim.fog.sight_admission(tank, americans).is_none(),
        "the rejected release retires its contribution index while the next UpdateReveal still latches"
    );
    assert!(
        sim.fog.is_cell_visible(americans, old_cell.0, old_cell.1),
        "native ReReveal's rejected former-ally area walk leaves old sight counted"
    );
    let config = sight_reveal_config(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.houses,
        &rules,
    );
    refresh_sight_sources(
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        &config,
        &rules,
    );
    assert!(sim.fog.is_cell_visible(americans, old_cell.0, old_cell.1));
    assert_eq!(
        sim.fog.by_owner()[&americans].shroud_knowledge_raw()[old_index].allied_sources(),
        old_allied_sources,
        "the abandoned map contribution survives frame rebuilds without another source count"
    );
}

#[test]
fn a_tank_promoted_into_the_playfield_reveals_at_its_next_arrival() {
    let Some((mut sim, rules, grid)) = retail_arena() else {
        return;
    };
    *sim.fog = vision::FogState::new(32, 32);
    let owner = sim.intern("Americans");
    let id = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .unwrap();

    release_object_sight_with_context(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.discovery_follow_ups,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        UninitContext::new(&rules),
    );
    sim.fog.forget_sight_source(id);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .set_in_playfield(false);
    let order = CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: id,
            target_rx: 13,
            target_ry: 10,
        },
    );
    let _ = sim.advance_tick(&[order], Some(&rules), Some(&grid), None, 67);
    let (mut promoted_at, mut sight_at) = (None, None);
    for _ in 0..400 {
        let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        let entity = sim.substrate.entities.get(id).unwrap();
        if entity.in_playfield() && promoted_at.is_none() {
            promoted_at = Some((entity.position.rx(), entity.position.ry()));
        }
        if sim.fog.sight_is_latched(id, owner) {
            sight_at = Some(sight_origin(&sim, id));
            break;
        }
    }
    assert_eq!(promoted_at, Some((11, 10)), "promoted at its first arrival");
    assert_eq!(sight_at, Some((12, 10)), "its sight opens at the next one");
}

#[test]
fn an_infantry_arrival_refreshes_its_sight_border() {
    let Some((mut sim, rules, grid)) = retail_arena() else {
        return;
    };
    let man = sim
        .spawn_object("E1", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    let ((), trace) = trace_reveal_calls(|| {
        sim.per_cell_process(
            man,
            crate::sim::movement::PerCellReason::Arrival,
            &rules,
            None,
            &mut FrameEffects::default(),
        )
        .unwrap();
    });

    let owner = sim.substrate.entities.get(man).unwrap().owner();
    let radius = sim.fog.sight_admission(man, owner).unwrap().radius;
    assert!(radius > 0);
    let z = crate::sim::movement::ground_pose::object_world_z_leptons(
        sim.substrate.entities.get(man).unwrap(),
        sim.resolved_terrain.as_ref(),
    );
    let border = vision::sight_border_cells((12, 12, z), radius + 3, 0);
    assert!(!border.is_empty());
    assert_eq!(trace.border_receivers, border);
}

#[test]
fn make_ally_refreshes_own_sight_after_admission_and_skips_a_refused_repeat() {
    let Some((mut sim, rules, _)) = retail_arena() else {
        return;
    };
    *sim.fog = vision::FogState::new(32, 32);
    let player = sim.intern("Americans");
    let other = add_computer_house(&mut sim, "Russians");
    add_computer_house(&mut sim, "Confederation");
    let id = sim
        .spawn_object("MTNK", "Americans", 8, 22, 0, &rules)
        .unwrap();
    assert!(
        sim.entities()
            .get(id)
            .unwrap()
            .seldom
            .discovery
            .discovered_by_current_house()
    );
    sim.refresh_object_sight(
        id,
        &rules,
        7,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let before = sim.fog.sight_admission(id, player).unwrap().clone();
    assert_eq!(before.radius, 7);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .position
        .set_rx_for_test(9);
    sim.make_ally(
        other,
        player,
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    let refreshed = sim.fog.sight_admission(id, player).unwrap().clone();
    assert_eq!((refreshed.origin.0, refreshed.origin.1), (9, 22));
    assert_eq!(refreshed.radius, rules.object("MTNK").unwrap().sight);
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .position
        .set_rx_for_test(10);

    sim.make_ally(
        other,
        player,
        &rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    assert_eq!(sim.fog.sight_admission(id, player), Some(&refreshed));
}
