use super::*;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::world::begin_ship_sinking;

pub(crate) fn handle_death(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    dead_entities: &[u64],
    damage_events: &[EntityDamageEvent],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    building_contacts: Option<&[u64]>,
) -> DeathEffects {
    debug_assert!(
        dead_entities.len() <= 1,
        "ReceiveDamage enters one concrete fatal postlude at a time"
    );

    let mut death_sounds: Vec<(SoundName, crate::sim::anim_class::AnimWorldCoord)> = Vec::new();
    let mut explosion_effects: Vec<ExplosionEffect> = Vec::new();
    let mut voxel_debris: Vec<crate::sim::voxel_anim::VoxelDebrisSpawn> = Vec::new();
    let mut under_attack_events: Vec<UnderAttackEvent> = Vec::new();
    let mut structure_destroyed: bool = false;

    let mut blast_effects = DeathEffects::default();

    let mut plans: Vec<(u64, super::super::death_plan::DeathPlan)> = Vec::new();
    for &dead_id in dead_entities {

        if !run.handled_deaths.contains(&dead_id) {
            run.handled_deaths.push(dead_id);
        }
        let Some(plan) = super::super::death_plan::death_plan(world, rules, dead_id, damage_events)
        else {
            continue;
        };
        plans.push((dead_id, plan));
        let dead_info = world.substrate.entities.get(dead_id).map(|e| {
            if e.category() == EntityCategory::Structure {
                structure_destroyed = true;
            }
            let location = crate::sim::movement::ground_pose::object_location(
                e,
                world.resolved_terrain.as_ref(),
            );
            (e.type_ref(), location, e.owner(), e.category())
        });

        if let Some((type_id, location, owner, _category)) = dead_info {

            #[cfg(feature = "phobos")]
            if callbacks_enabled(&world.receiver_fixture) {
                world.apply_attach_effect_death_weapons(
                    dead_id,
                    rules,
                    overlay_registry,
                    run.effects(),
                );
            }

            if callbacks_enabled(&world.receiver_fixture) {
                let killer = damage_events
                    .iter()
                    .rfind(|event| event.target_id == dead_id)
                    .map(|event| event.attacker_id)
                    .filter(|&attacker| attacker != RAD_NO_ATTACKER);
                world.free_slaves(
                    dead_id,
                    killer,
                    None,
                    rules,
                    overlay_registry,
                    run.effects(),
                );
            }

            if callbacks_enabled(&world.receiver_fixture) {
                world.free_all_captures(dead_id, rules, overlay_registry, run.effects());
            }
            if let Some(obj) = world.interner.object_type(type_id, rules) {

                let voice = if house_is_human_player(&world.session, &world.houses, owner) {
                    obj.voice_die.as_slice()
                } else {
                    &[]
                };

                let killing_combat = if rules.ares() {
                    damage_events
                        .iter()
                        .rfind(|event| event.target_id == dead_id)
                        .and_then(|event| world.interner.warhead_type(event.warhead_ref, rules))
                        .and_then(WarheadType::ares_combat)
                } else {
                    None
                };

                let overrides: [Option<Option<&str>>; 2] = [
                    killing_combat.and_then(|combat| combat.voice_die_override()),
                    killing_combat.and_then(|combat| combat.die_sound_override()),
                ];
                for (choices, sound_override) in [voice, obj.die_sounds.as_slice()]
                    .into_iter()
                    .zip(overrides)
                {
                    if let Some(sound) =
                        select_death_sound(choices, &mut world.main_rng).and_then(|sound| {
                            match sound_override {
                                Some(cue) => cue,
                                None => Some(sound),
                            }
                        })
                    {
                        let sound = rules.sound_name(sound);
                        if callbacks_enabled(&world.receiver_fixture) {
                            if sound_enabled_in(&world.receiver_fixture) {
                                world.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                                    sound,
                                    location.into(),
                                ));
                                run.effects().flush_sound(|| world.client_world(), rules);
                            }
                        } else {
                            death_sounds.push((sound, location.into()));
                        }
                    }
                }

                #[cfg(test)]
                if !callbacks_enabled(&world.receiver_fixture)
                    && _category == EntityCategory::Structure
                    && obj.die_sounds.is_empty()
                    && let Some(sound) = rules
                        .general
                        .building_die_sound
                        .as_deref()
                        .filter(|name| !name.is_empty())
                {
                    death_sounds.push((rules.sound_name(sound), location.into()));
                }

                if rules.ares() && callbacks_enabled(&world.receiver_fixture) {
                    world.ares_spill_tiberium(dead_id, rules);
                }

                if callbacks_enabled(&world.receiver_fixture) {
                    world.stun(
                        dead_id,
                        crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
                    );
                }

                if plan.tiberium_remains && callbacks_enabled(&world.receiver_fixture) {
                    world.ares_tiberium_remains(dead_id, rules);
                }

                if let Some(dead) = world.substrate.entities.get_mut(dead_id) {
                    dead.release_fire_particle_system();
                }

                let center = world
                    .substrate
                    .entities
                    .get(dead_id)
                    .map_or((0, 0), |entity| {
                        let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
                        (x, y)
                    });

                if plan.debris {
                    throw_debris_for_death(
                        world.object_placement_scope_depth(),
                        &mut world.substrate,
                        &mut world.interner,
                        &mut world.terrain_objects,
                        &world.ore_growth_config,
                        &mut world.ore_growth_state,
                        &world.session,
                        &mut world.scenario_rng,
                        &mut world.native_unique_ids,
                        &mut world.lifecycle_test_events,
                        &world.receiver_fixture,
                        &mut world.sound_events,
                        &mut world.projectiles,
                        &mut world.waves,
                        &mut world.houses,
                        &world.effect_anims,
                        &mut world.resolved_terrain,
                        &world.shared_cell_dummy,
                        &mut world.overlay_grid,
                        &mut world.smudge_grid,
                        &mut world.dirty_cells,
                        &mut world.alpha_shapes,
                        obj,
                        rules,
                        owner,
                        glam::IVec3::new(center.0, center.1, location.z),
                        &mut voxel_debris,
                        &mut explosion_effects,
                    );
                }

                let explodes = plan.explode;
                if explodes && callbacks_enabled(&world.receiver_fixture) {
                    let attacker =
                        killing_attacker(&world.substrate.entities, damage_events, dead_id);
                    world.kill_passengers(
                        dead_id,
                        attacker,
                        crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
                    );
                }

                if explodes
                    && plan.death_weapon
                    && let Some(detonation) = super::super::death_weapon_detonation(
                        &mut world.interner,
                        &world.substrate,
                        &world.resolved_terrain,
                        dead_id,
                        rules,
                    )
                {
                    let commit =
                        commit_projectiles(world, run, &[detonation], rules, overlay_registry);
                    under_attack_events.extend(commit.under_attack_events);
                    blast_effects.append(commit.effects);
                }
            }

            #[cfg(feature = "phobos")]
            if callbacks_enabled(&world.receiver_fixture)
                && let Some(attacker_id) =
                    killing_attacker(&world.substrate.entities, damage_events, dead_id)
            {
                world.apply_attach_effect_revenge_weapons(
                    dead_id,
                    attacker_id,
                    rules,
                    overlay_registry,
                    run.effects(),
                );
            }

            if let Some(effects) = world.bomb_detonate_in_run(
                run,
                dead_id,
                rules,
                overlay_registry,
                &mut under_attack_events,
            ) {
                blast_effects.append(effects);
            }
        }
    }

    let mut effects = DeathEffects {
        structure_destroyed,
        explosion_effects,
        voxel_debris,
        death_sounds,
        under_attack_events,
        ..DeathEffects::default()
    };
    effects.append(blast_effects);

    for &dead_id in dead_entities {

        let Some(entity) = world.substrate.entities.get(dead_id) else {
            continue;
        };
        let Some(&(_, plan)) = plans.iter().find(|(id, _)| *id == dead_id) else {
            continue;
        };
        let category = entity.category();
        if category == EntityCategory::Structure && !entity.lifecycle.object_alive() {
            continue;
        }
        let bunker_occupant = entity.bunker.occupant();

        if callbacks_enabled(&world.receiver_fixture)
            && let Some(contacts) = building_contacts
            && category == EntityCategory::Structure
        {

            let contacts = match bunker_occupant {
                Some(tank) => {
                    let mut saved = contacts.to_vec();
                    if let Some(index) = saved.iter().position(|&id| id == tank) {
                        saved.remove(index);
                    }
                    crate::sim::docking::bunker_link::release_sell_destroy(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        &mut world.substrate,
                        &world.interner,
                        &world.terrain_objects,
                        &world.house_alliances,
                        &mut world.lifecycle_test_events,
                        &world.houses,
                        &world.path_grid,
                        &world.resolved_terrain,
                        &world.shared_cell_dummy,
                        world.overlay_grid.as_ref(),
                        &world.ares_tunnels,
                        world.session.binary_frame(),
                        dead_id,
                        rules,
                    );
                    world.apply_call_follow_ups(rules, run.effects());
                    std::borrow::Cow::Owned(saved)
                }
                None => std::borrow::Cow::Borrowed(contacts),
            };

            if rules.ares() {
                world
                    .substrate
                    .ares_prism_remove_from_network(dead_id, true);
            }
            let (nested, pings) =
                world.building_now_dead_contacts(dead_id, &contacts, rules, overlay_registry, run);
            effects.append(nested);
            effects.under_attack_events.extend(pings);
        }
        finish_concrete_death(
            world,
            dead_id,
            plan,
            run.selected_units.contains(&dead_id),
            damage_events,
            rules,
            overlay_registry,
            &mut effects,
            run.effects(),
        );
    }

    effects
}

fn finish_concrete_death(
    world: &mut Simulation,
    dead_id: u64,
    plan: super::super::death_plan::DeathPlan,
    selected_by_player: bool,
    damage_events: &[EntityDamageEvent],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut DeathEffects,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = world.substrate.entities.get(dead_id) else {
        return;
    };
    let category = entity.category();
    let (type_id, owner, rx, ry, has_animation) = (
        entity.type_ref(),
        entity.owner(),
        entity.position.rx(),
        entity.position.ry(),
        entity.animation.is_some(),
    );
    let mut concrete_smudge_plans = Vec::new();

    let ares_form = rules.ares_form();
    let unit_lost_suppressed = !plan.announce;

    let deferred_death = defer_unit_death(
        &mut world.substrate.entities,
        &world.interner,
        dead_id,
        rules,
    );
    if let Some(obj) = world
        .interner
        .object_type(type_id, rules)
        .filter(|_| deferred_death != Some(false))
    {

        if !unit_lost_suppressed
            && let Some(event) =
                death_announcement_event(obj, type_id, category, rx, ry, owner, ares_form)
        {
            effects.unit_lost_events.push(event);
        }
    }

    let killing_warhead = damage_events
        .iter()
        .rfind(|event| event.target_id == dead_id)
        .and_then(|event| {
            world
                .interner
                .warhead_type(event.warhead_ref, rules)
                .map(|wh| (wh, event.damage))
        });

    let ignore_defenses = !plan.survivors;

    let prevent_crew_escape = !plan.crew;

    if category == EntityCategory::Structure {

        if callbacks_enabled(&world.receiver_fixture) {
            world.apply_fatal_lifecycle_stage(
                rules,
                FatalLifecycleStage::BeforeBuildingDestruction,
                dead_id,
                category,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            );
        }
        concrete_smudge_plans.push(ConcreteDeathSmudgePlan::Building);
    }

    match category {

        EntityCategory::Unit if deferred_death.is_some() => {}
        EntityCategory::Unit => {
            if unit_sinks_on_death(
                &world.substrate.entities,
                &world.interner,
                world.resolved_terrain.as_ref(),
                rules,
                dead_id,
            ) {
                begin_ship_sinking(
                    &mut world.substrate.entities,
                    &mut world.substrate.call_follow_ups,
                    dead_id,
                );
                world.apply_call_follow_ups(rules, frame_effects);
            } else if !unit_dropped_bomb_water_splash(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &world.receiver_fixture,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.houses,
                &world.effect_anims,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                dead_id,
                &mut effects.explosion_effects,
            ) {
                world.unit_death_explosion(
                    rules,
                    dead_id,
                    &mut effects.explosion_effects,
                    overlay_registry,
                    frame_effects,
                );
            }
        }
        EntityCategory::Aircraft => aircraft_death_explosion(
            world.object_placement_scope_depth(),
            &mut world.substrate,
            &mut world.interner,
            &mut world.terrain_objects,
            &world.ore_growth_config,
            &mut world.ore_growth_state,
            &world.session,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &world.receiver_fixture,
            &mut world.sound_events,
            &mut world.projectiles,
            &mut world.waves,
            &mut world.houses,
            &world.effect_anims,
            &mut world.resolved_terrain,
            &world.shared_cell_dummy,
            &mut world.overlay_grid,
            &mut world.smudge_grid,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            rules,
            dead_id,
            &mut effects.explosion_effects,
        ),
        _ => {}
    }

    let crashable = category == EntityCategory::Unit
        && world
            .object_type(type_id, rules)
            .is_some_and(|object| object.crashable);
    if category == EntityCategory::Unit && callbacks_enabled(&world.receiver_fixture) {
        foot_mark_remove(
            world.playfield_bounds(),
            &mut world.substrate,
            &world.interner,
            &mut world.lifecycle_test_events,
            &mut world.zone_grid,
            &mut world.path_grid,
            &world.structure_navigation_cells,
            &mut world.resolved_terrain,
            &mut world.overlay_grid,
            dead_id,
            rules,
            overlay_registry,
        );
        let dying = crate::sim::crew_survival::DyingTransport {
            attacker: killing_attacker(&world.substrate.entities, damage_events, dead_id),
            ignore_defenses,
            selected_by_player,
        };
        if rules.ares() {
            world.release_ares_vehicle_survivors(
                rules,
                overlay_registry,
                dead_id,
                dying,
                frame_effects,
            );
        } else {
            world.release_dying_unit_passengers(
                rules,
                overlay_registry,
                dead_id,
                dying,
                frame_effects,
            );
            world.spawn_vehicle_crew(
                rules,
                overlay_registry,
                dead_id,
                prevent_crew_escape,
                selected_by_player,
                frame_effects,
            );
        }
        world.drop_unit_cargo_crate(dead_id, rules, overlay_registry);
    }

    let inf_death = plan.inf_death;
    if category == EntityCategory::Infantry {

        Simulation::remove_slave(&world.session, &mut world.substrate, dead_id);

        if let Some(transporter) = world
            .substrate
            .entities
            .get(dead_id)
            .and_then(|entity| entity.passenger_role().transporter())
        {
            remove_gunner(
                &mut world.substrate,
                &world.interner,
                &world.session,
                &mut world.scenario_rng,
                &mut world.houses,
                &mut world.power_states,
                rules,
                transporter,
                Some(dead_id),
            );
        }

        let anim_house = killing_attacker(&world.substrate.entities, damage_events, dead_id)
            .and_then(|attacker| world.substrate.entities.get(attacker))
            .map(|attacker| attacker.owner())
            .or_else(|| {
                damage_events
                    .iter()
                    .rfind(|event| event.target_id == dead_id)
                    .and_then(|event| event.source_house)
            });
        let inf_death_anim = if rules.ares() {
            killing_warhead
                .as_ref()
                .and_then(|(wh, _)| wh.ares_combat())
                .and_then(|combat| combat.inf_death_anim())
        } else {
            None
        };
        let postlude = world.begin_infantry_receiver_death(
            dead_id,
            inf_death,
            anim_house,
            inf_death_anim,
            rules,
            frame_effects,
        );
        concrete_smudge_plans.push(ConcreteDeathSmudgePlan::Infantry(postlude));
        effects.despawned_ids.push(dead_id);
    } else if has_animation
        && deferred_death.is_none()
        && !world
            .substrate
            .entities
            .get(dead_id)
            .is_some_and(|entity| entity.sinking.is_active())
    {

        if let Some(entity) = world.substrate.entities.get_mut(dead_id) {
            entity.death.begin();
            if let (Some(sequence), Some(anim)) = (
                crate::sim::world::InfantryDeathSequence::for_inf_death(inf_death),
                entity.animation.as_mut(),
            ) {
                anim.switch_to(sequence.animation());
            }
        }

        world.release_object_sight_with_context(
            dead_id,
            crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
        );

        effects.despawned_ids.push(dead_id);
    } else if category == EntityCategory::Aircraft && callbacks_enabled(&world.receiver_fixture) {
        if rules.ares() {

            let selected = world
                .substrate
                .entities
                .get(dead_id)
                .is_some_and(|aircraft| {
                    aircraft.seldom.selection.is_selected()
                        && owner_is_human(&world.session, &world.houses, aircraft.owner())
                });
            let dying = crate::sim::crew_survival::DyingTransport {
                attacker: killing_attacker(&world.substrate.entities, damage_events, dead_id),
                ignore_defenses,
                selected_by_player: selected,
            };
            world.release_ares_vehicle_survivors(
                rules,
                overlay_registry,
                dead_id,
                dying,
                frame_effects,
            );
        }
        let may_crash = !rules.ares()
            || world
                .substrate
                .entities
                .get(dead_id)
                .and_then(|aircraft| entity_object_type(&world.interner, aircraft, rules))
                .is_none_or(|object| object.aircraft_crashable_override() != Some(false));

        if !may_crash
            || !world.foot_crash(
                dead_id,
                killing_attacker(&world.substrate.entities, damage_events, dead_id),
                rules,
                frame_effects,
            )
        {

            world.uninit_with_context(
                dead_id,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            );
        }

        effects.despawned_ids.push(dead_id);
    } else if crashable
        && callbacks_enabled(&world.receiver_fixture)
        && world.foot_crash(dead_id, None, rules, frame_effects)
    {

        effects.despawned_ids.push(dead_id);
    } else if category == EntityCategory::Unit
        && !crashable
        && world
            .substrate
            .entities
            .get(dead_id)
            .is_some_and(|entity| entity.sinking.is_active())
    {

        effects.despawned_ids.push(dead_id);
    } else {

        if category != EntityCategory::Structure {
            effects.immediate_uninit_ids.push(dead_id);
        }
        effects.despawned_ids.push(dead_id);
    }

    for plan in concrete_smudge_plans {
        match plan {
            ConcreteDeathSmudgePlan::Infantry(postlude) => {
                let uninit = callbacks_enabled(&world.receiver_fixture).then(|| {
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects)
                });
                postlude.commit(world, rules, effects, uninit);
            }
            ConcreteDeathSmudgePlan::Building => {

                let deferred = &mut effects.smudge_spawn_requests;
                world.building_destruction_effects(
                    rules,
                    dead_id,
                    ignore_defenses,
                    &mut effects.explosion_effects,
                    |world, request| {
                        commit_smudges(world, rules, overlay_registry, vec![request], deferred);
                    },
                    frame_effects,
                );
                if callbacks_enabled(&world.receiver_fixture) {

                    if rules.ares() {
                        world.ares_destroy_into_rubble(
                            dead_id,
                            rules,
                            overlay_registry,
                            frame_effects,
                        );
                    }
                    let deferred = &mut effects.smudge_spawn_requests;
                    world.spawn_building_survivors(
                        rules,
                        overlay_registry,
                        dead_id,
                        |world, (cell_rx, cell_ry)| {
                            commit_smudges(
                                world,
                                rules,
                                overlay_registry,
                                vec![SmudgeSpawnRequest::BuildingSurvivor { cell_rx, cell_ry }],
                                deferred,
                            );
                        },
                        frame_effects,
                    );

                    let attacker =
                        killing_attacker(&world.substrate.entities, damage_events, dead_id);
                    world.kill_passengers(
                        dead_id,
                        attacker,
                        crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                    );

                    if rules.ares() {
                        world.ares_kick_out_of_rubble(
                            dead_id,
                            rules,
                            overlay_registry,
                            frame_effects,
                        );
                    }
                }

                if ares_form {
                    let attacker =
                        killing_attacker(&world.substrate.entities, damage_events, dead_id);
                    building_death_announcement(
                        &world.substrate.entities,
                        &world.substrate.voxel_anims,
                        &mut world.interner,
                        &world.terrain_objects,
                        &world.session,
                        &mut world.trigger_effects,
                        &mut world.sound_events,
                        &world.houses,
                        world.resolved_terrain.as_ref(),
                        dead_id,
                        attacker.is_some(),
                        unit_lost_suppressed,
                        rules,
                    );
                }
            }
        }
    }

    let frame = world.session.binary_frame() as i32;
    if category == EntityCategory::Structure
        && world
            .substrate
            .entities
            .get(dead_id)
            .is_some_and(|building| building.building.pending_c4_detonation.has_time_left(frame))
    {
        effects.immediate_uninit_ids.push(dead_id);
    }
}
