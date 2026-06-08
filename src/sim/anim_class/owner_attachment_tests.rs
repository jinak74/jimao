use super::*;

#[test]
fn an_owned_anim_leaves_display_as_construct_then_attach_does() {
    let rules = runtime_rules("[A]\nLayer=Ground\n", &[("A", 10)]);
    let coord = AnimWorldCoord {
        x: 2816,
        y: 2944,
        z: 0,
    };
    let scene = || {
        let mut sim = Simulation::with_seed(0);
        let house = sim.interner.intern("HOUSE");
        let unit = sim.interner.intern("UNIT");
        let ids: Vec<u64> = [(10, 10), (14, 3), (6, 9), (12, 12), (8, 15)]
            .into_iter()
            .map(|(rx, ry)| {
                let id = sim.substrate.allocate_stable_id();
                sim.substrate
                    .entities
                    .insert(GameEntity::new_at_frame_zero_for_test(
                        id,
                        rx,
                        ry,
                        0,
                        0,
                        house,
                        Health::new(100),
                        unit,
                        EntityCategory::Unit,
                        0,
                        5,
                        false,
                    ));
                resubmit_entity_display_for_test(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.resolved_terrain,
                    id,
                );
                id
            })
            .collect();
        let type_id = sim.interner.intern("A");
        (sim, ids[3], type_id)
    };
    let layers = |sim: &Simulation| -> Vec<Vec<u64>> {
        (0..5)
            .map(|index| {
                let layer = crate::sim::world::display_layers::DisplayLayer::from_index(index);
                sim.substrate.display.members(layer.unwrap()).to_vec()
            })
            .collect()
    };

    let (mut native, owner, type_id) = scene();
    let id = spawn_anim_at_world(
        native.object_placement_scope_depth(),
        &mut native.substrate,
        &mut native.interner,
        &mut native.terrain_objects,
        &native.ore_growth_config,
        &mut native.ore_growth_state,
        &native.session,
        &mut native.scenario_rng,
        &mut native.native_unique_ids,
        &mut native.lifecycle_test_events,
        &mut native.sound_events,
        &mut native.projectiles,
        &mut native.waves,
        &mut native.resolved_terrain,
        &native.shared_cell_dummy,
        &mut native.overlay_grid,
        &mut native.smudge_grid,
        &mut native.dirty_cells,
        &mut native.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
        coord,
    )
    .unwrap();
    assert!(set_anim_owner_object(
        &mut native.substrate,
        &native.interner,
        &mut native.terrain_objects,
        native.resolved_terrain.as_ref(),
        id,
        Some(owner),
        &rules
    ));
    let (mut sim, _, _) = scene();
    let descriptor = AnimClassSpawnDescriptor {
        owner: Some(owner),
        ..runtime_descriptor(type_id, 0)
    };
    assert_eq!(
        spawn_anim_at_world(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            descriptor,
            coord
        )
        .unwrap(),
        id
    );
    assert_eq!(sim.anim(id).unwrap().owner_entity, Some(owner));
    assert_eq!(
        sim.anim(id).unwrap().world_coord,
        native.anim(id).unwrap().world_coord
    );
    assert!(sim.anim(id).unwrap().display.marked_on_map);
    assert_eq!(layers(&sim), layers(&native));

    assert!(set_anim_owner_object(
        &mut native.substrate,
        &native.interner,
        &mut native.terrain_objects,
        native.resolved_terrain.as_ref(),
        id,
        None,
        &rules
    ));
    destroy_anim(
        native.object_placement_scope_depth(),
        &mut native.substrate,
        &mut native.interner,
        &native.building_upgrade_art_names,
        &mut native.terrain_objects,
        &native.ore_growth_config,
        &mut native.ore_growth_state,
        &native.session,
        &mut native.scenario_rng,
        &mut native.native_unique_ids,
        &mut native.fog,
        &mut native.lifecycle_test_events,
        &mut native.sound_events,
        &mut native.projectiles,
        &mut native.waves,
        &mut native.expiry_listeners,
        &mut native.resolved_terrain,
        &native.shared_cell_dummy,
        &mut native.overlay_grid,
        &mut native.smudge_grid,
        &mut native.dirty_cells,
        &native.power_states,
        &mut native.alpha_shapes,
        id,
        &rules,
    );
    destroy_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        &rules,
    );
    assert_eq!(
        sim.anim(id).unwrap().world_coord,
        native.anim(id).unwrap().world_coord
    );
    assert_eq!(sim.anim(id).unwrap().owner_entity, None);
    assert_eq!(layers(&sim), layers(&native));
    assert_eq!(sim.substrate.display.layer_of(id), None);
}

#[test]
fn deployment_attachment_expiry_clears_only_the_matching_pointer() {
    for detach_with_coords in [false, true] {
        let rules = runtime_rules("[DEPLOY]\nEnd=3\n", &[("DEPLOY", 3)]);
        let mut sim = Simulation::new();
        let owner_id = 100;
        let owner = sim.interner.intern("Americans");
        let type_ref = sim.interner.intern("UNIT");
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            owner_id,
            10,
            10,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        entity.set_unit_simple_deploy_for_test(false, true, false);
        sim.substrate.entities.insert(entity);
        let type_id = sim.interner.intern("DEPLOY");
        let other = spawn_anim_object(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            runtime_descriptor(type_id, 0),
        )
        .unwrap();
        let retained = spawn_anim_object(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            runtime_descriptor(type_id, 0),
        )
        .unwrap();
        for id in [other, retained] {
            set_anim_owner_object(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                id,
                Some(owner_id),
                &rules,
            );
        }
        sim.substrate
            .entities
            .get_mut(owner_id)
            .unwrap()
            .retain_deploy_anim(retained);
        for (id, expected) in [(other, Some(retained)), (retained, None)] {
            if detach_with_coords {
                assert_eq!(
                    detach_anim_from_owner(
                        &mut sim.substrate,
                        &sim.interner,
                        &mut sim.terrain_objects,
                        sim.resolved_terrain.as_ref(),
                        id,
                        &rules
                    ),
                    Some(owner_id)
                );
            } else {
                assert!(anim_pointer_expired(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.building_upgrade_art_names,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.expiry_listeners,
                    &mut sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    &mut sim.overlay_grid,
                    &mut sim.smudge_grid,
                    &mut sim.dirty_cells,
                    &sim.power_states,
                    &mut sim.alpha_shapes,
                    id,
                    owner_id,
                    &rules
                ));
            }
            assert_eq!(sim.anim(id).unwrap().owner_entity, None);
            let entity = sim.substrate.entities.get(owner_id).unwrap();
            assert_eq!(entity.deploy_anim(), expected);
            assert!(entity.unit_deploying());
            assert!(!entity.is_fully_deployed());
        }
    }
}

#[test]
fn attached_animation_transfer_and_expiry_preserve_shared_owner_state() {
    let rules = runtime_rules("[A]\nEnd=3\n", &[("A", 3)]);
    let mut sim = Simulation::new();
    *sim.interner = crate::sim::intern::test_interner();
    for owner in [100, 101] {
        sim.substrate
            .entities
            .insert(GameEntity::test_default(owner, "UNIT", "Americans", 10, 10));
    }
    let type_id = sim.interner.intern("A");
    let first = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
    )
    .unwrap();
    let second = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
    )
    .unwrap();
    for anim in [first, second] {
        assert!(set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            anim,
            Some(100),
            &rules
        ));
    }

    sim.substrate
        .anims
        .get_mut(second)
        .unwrap()
        .runtime
        .inactive = true;
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        first,
        Some(101),
        &rules
    ));
    assert!(sim.substrate.entities.get(100).unwrap().is_parachuted());
    assert!(sim.substrate.entities.get(101).unwrap().is_parachuted());

    scalar_delete_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        sim.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        second,
    );
    assert!(sim.anim(second).is_none());
    assert!(!sim.substrate.entities.get(100).unwrap().is_parachuted());
    sim.substrate
        .entities
        .hold_parachute_animation(101, first)
        .unwrap();
    assert!(anim_pointer_expired(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        first,
        101,
        &rules
    ));
    assert_eq!(sim.anim(first).unwrap().owner_entity, None);
    let owner = sim.substrate.entities.get(101).unwrap();
    assert_eq!(
        owner.parachute_animation(),
        None,
        "owner+60 ran before unlink"
    );
    assert!(owner.is_parachuted(), "PointerExpired retains Object+84");
    scalar_delete_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        sim.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        first,
    );
    assert!(sim.anim(first).is_none());
    assert!(
        sim.substrate.entities.get(101).unwrap().is_parachuted(),
        "a later destructor cannot reconstruct the already-cleared owner"
    );

    let cap = rules.general.parachute_max_fall_rate;
    let owner = sim.substrate.entities.get_mut(101).unwrap();
    owner.set_fall_rate_for_test(cap);
    let bytes = serde_json::to_vec(owner).unwrap();
    let mut restored: GameEntity = serde_json::from_slice(&bytes).unwrap();
    restored.lifecycle.set_in_limbo_for_test(false);
    restored.lifecycle.set_cell_marked_for_test(false);
    restored.position.put_z(512);
    restored.begin_bomb_fall();
    *sim.substrate.entities.get_mut(101).unwrap() = restored;
    sim.object_ai_fall(101, &rules, None, &mut FrameEffects::default())
        .unwrap();
    let owner = sim.substrate.entities.get(101).unwrap();
    assert!(owner.is_parachuted());
    assert_eq!(owner.parachute_animation(), None);
    assert_eq!(
        owner.fall_rate(),
        cap,
        "restored raw flag still selects canopy cap"
    );
}

#[test]
fn the_last_anim_naming_an_owner_releases_it_through_writes_loads_and_removals() {
    let rules = runtime_rules("[A]\nEnd=3\n", &[("A", 3)]);
    let mut sim = Simulation::new();
    *sim.interner = crate::sim::intern::test_interner();
    for owner in [100, 101] {
        sim.substrate
            .entities
            .insert(GameEntity::test_default(owner, "UNIT", "Americans", 10, 10));
    }
    let type_id = sim.interner.intern("A");
    let [a, b, c] = [0; 3].map(|_| {
        spawn_anim_object(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            runtime_descriptor(type_id, 0),
        )
        .unwrap()
    });
    for (anim, owner) in [(a, 100), (b, 100), (c, 101)] {
        assert!(set_anim_owner_object(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            anim,
            Some(owner),
            &rules
        ));
    }
    let parachuted =
        |sim: &Simulation, owner| sim.substrate.entities.get(owner).unwrap().is_parachuted();
    *sim.substrate.anims = crate::util::save_codec::deserialize(
        &crate::util::save_codec::serialize(&sim.substrate.anims).unwrap(),
    )
    .unwrap();
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        a,
        Some(101),
        &rules
    ));
    assert!(parachuted(&sim, 100), "the loaded b still names 100");

    assert_eq!(sim.substrate.release_anim_owner_reference(b), Some(100));
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        c,
        Some(100),
        &rules
    ));
    assert!(parachuted(&sim, 101), "a still names 101");
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        c,
        None,
        &rules
    ));
    assert!(!parachuted(&sim, 100), "c was the last Anim naming 100");
    assert!(set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        b,
        Some(101),
        &rules
    ));
    assert!(sim.substrate.anims.remove(b).is_some());
    scalar_delete_anim(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.fog,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        sim.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        a,
    );
    assert!(
        !parachuted(&sim, 101),
        "a was the last stored Anim naming 101"
    );
}

#[test]
fn deployment_attachment_retirement_without_rules_keeps_absolute_sound_position() {
    let rules = runtime_rules("[DEPLOY]\nEnd=3\nStopSound=DeployDone\n", &[("DEPLOY", 3)]);
    let mut sim = Simulation::new();
    let owner_id = 100;
    let mut entity = GameEntity::test_default(owner_id, "UNIT", "Americans", 10, 10);
    entity.set_owner_for_test(sim.interner.intern("Americans"));
    entity.set_type_ref_for_test(sim.interner.intern("UNIT"));
    sim.substrate.entities.insert(entity);
    let type_id = sim.interner.intern("DEPLOY");
    let id = spawn_anim_object(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        runtime_descriptor(type_id, 0),
    )
    .unwrap();
    set_anim_owner_object(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        id,
        Some(owner_id),
        &rules,
    );
    let entity = sim.substrate.entities.get_mut(owner_id).unwrap();
    entity.retain_deploy_anim(id);
    entity.position.set_rx_for_test(entity.position.rx() + 1);
    let absolute = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.resolved_terrain.as_ref(),
        id,
    )
    .unwrap();
    assert_ne!(sim.anim(id).unwrap().world_coord, absolute);

    destroy_anim_with_context(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        id,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );

    let anim = sim.anim(id).unwrap();
    assert_eq!(anim.world_coord, absolute);
    assert_eq!(anim.owner_entity, None);
    assert_eq!(
        sim.substrate.entities.get(owner_id).unwrap().deploy_anim(),
        None
    );
    assert!(sim.substrate.pending_delete.contains_object(&id));
    assert!(sim.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::AnimationStopped { anim_id, world, .. }
            if *anim_id == id && *world == absolute
    )));
}

#[test]
fn combat_anim_shadow_endpoint_retires_in_runtime_and_survives_restore() {
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::TickLane;

    fn run(restore: bool) -> Vec<u64> {

        let rules = runtime_rules(
            "[TWLT036]\nStart=16\nLoopStart=0\nLoopEnd=32\nEnd=31\nShadow=yes\nRate=900\nNormalized=no\n\n\
             [NEIGHBOR]\nEnd=64\nLoopCount=-1\nRate=900\nNormalized=no\n",
            &[("TWLT036", 64), ("NEIGHBOR", 64)],
        );

        let mut sim = Simulation::with_seed(0);
        sim.session
            .set_map_name_for_test("anim-boundary".to_string());
        let explosion_type = sim.interner.intern("TWLT036");
        let neighbor_type = sim.interner.intern("NEIGHBOR");
        let explosion = spawn_combat_explosion_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &sim.effect_anims,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            explosion_type,
            7,
            9,
            crate::util::fixed_math::SIM_ZERO,
            crate::util::fixed_math::SIM_ZERO,
            0,
            0,
        )
        .unwrap();
        let neighbor = spawn_combat_explosion_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &sim.effect_anims,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            neighbor_type,
            7,
            9,
            crate::util::fixed_math::SIM_ZERO,
            crate::util::fixed_math::SIM_ZERO,
            0,
            0,
        )
        .unwrap();
        assert_eq!(sim.live_object_order_snapshot(), vec![explosion, neighbor]);
        assert_eq!(sim.anim(explosion).unwrap().runtime.rate_reload, 1);
        let mut resources = SimResources::empty();
        resources.rules = rules;
        let mut runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(resources),
        };
        let mut hashes = Vec::new();
        for frame in 0..=17 {
            assert_eq!(runtime.simulation.session.binary_frame(), frame);
            if restore && frame == 8 {
                assert_eq!(
                    rng_state(
                        &runtime.simulation.scenario_rng,
                        &runtime.simulation.main_rng,
                        &runtime.simulation.mapgen_rng
                    )
                    .scenario,
                    Simulation::with_seed(0).rng_state().scenario,
                    "endpoint fixture has consumed no Scenario RNG"
                );
                let before = runtime.simulation.state_hash();
                let rules_hash = runtime.resources.rules.simulation_config_hash();
                let bytes = GameSnapshot::save_validated(
                    &runtime.simulation,
                    0x1234,
                    rules_hash,
                    "Anim boundary fixture",
                    0,
                );
                let mut restored =
                    GameSnapshot::load_validated(&bytes, 0x1234, rules_hash, "anim-boundary")
                        .expect("valid live Anim snapshot")
                        .sim;
                restored
                    .restore_after_snapshot_load()
                    .expect("live Anim references restore");
                retain_process_state_for_load(
                    &mut restored.substrate.raw_cell_occupation,
                    &mut restored.session,
                    &mut restored.main_rng,
                    &mut restored.mapgen_rng,
                    &mut restored.resolved_terrain,
                    &mut restored.shared_cell_dummy,
                    crate::sim::world::SnapshotProcessState::Live(&runtime.simulation),
                );
                assert_eq!(
                    rng_state(
                        &restored.scenario_rng,
                        &restored.main_rng,
                        &restored.mapgen_rng
                    ),
                    rng_state(
                        &runtime.simulation.scenario_rng,
                        &runtime.simulation.main_rng,
                        &runtime.simulation.mapgen_rng
                    )
                );
                runtime.replace_simulation(restored);
                assert_eq!(runtime.simulation.state_hash(), before);
            }
            let output = runtime
                .advance_frame(
                    &[],
                    67,
                    TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("fixture frame must complete");
            assert!(output.tick.frame_committed);
            if frame < 16 {
                assert_eq!(
                    runtime
                        .simulation
                        .anim(explosion)
                        .unwrap()
                        .runtime
                        .current_frame,
                    frame as i32
                );
                assert_eq!(
                    runtime.simulation.live_object_order_snapshot(),
                    vec![explosion, neighbor]
                );
            } else {

                assert!(runtime.simulation.anim(explosion).is_none());
                assert_eq!(
                    runtime.simulation.live_object_order_snapshot(),
                    vec![neighbor]
                );
            }
            let neighbor_stage = if frame < 16 { frame } else { frame - 1 };
            assert_eq!(
                runtime
                    .simulation
                    .anim(neighbor)
                    .unwrap()
                    .runtime
                    .current_frame,
                neighbor_stage as i32
            );
            hashes.push(runtime.simulation.state_hash());
        }
        hashes
    }
    assert_eq!(run(false), run(true));
}
