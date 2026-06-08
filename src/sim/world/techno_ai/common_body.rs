use super::FrameEffects;
use super::ObjectAiCtx;
use super::ObjectAiOutcome;
use super::ObjectSubstrate;
use super::Simulation;
use super::dispatch_foot_mission;
use super::passive_acquire_step;
use super::target_scan;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::destroy_anim;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::bounty::flush_bounty_display;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::update_ares_attach_effects;
use crate::sim::game_entity::update_ares_emp_operability;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::movement::foot_is_in_same_zone_as;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::HiddenOccupationGrid;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::update_damage_spark_after_ai;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::update_ares_operator_operability;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar_jammer::update_ares_radar_jammer;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::shared_owned_by_current_house;
use crate::sim::world::lifecycle::update_techno_discovery_from_shroud;
use crate::sim::world::object_sound::object_ai_sounds;
use crate::sim::world::sim_frame_upkeep::record_unit_voice_visit;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::turret_rotate_sound::visit_turret_rotate_sound;
use crate::sim::world::world_orders::house_is_human_player;

fn veterancy_promotion_step(
    interner: &mut StringInterner,
    substrate: &mut ObjectSubstrate,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    id: u64,
    rules: &RuleSet,
) -> Option<crate::sim::combat::veterancy::Promotion> {
    let entity = substrate
        .entities
        .get_mut_if(id, |entity| entity.veterancy.rank_changed())?;
    let promotion = entity
        .veterancy
        .sample_promotion(&mut entity.flashing, rules.general.elite_flash_timer)?;
    let owner = entity.owner();

    let type_id = entity.type_ref();
    let world = crate::sim::movement::ground_pose::object_location(entity, terrain).into();
    let sound = match promotion {
        crate::sim::combat::veterancy::Promotion::Elite => {
            rules.general.upgrade_elite_sound.as_deref()
        }
        crate::sim::combat::veterancy::Promotion::Veteran => {
            rules.general.upgrade_veteran_sound.as_deref()
        }
    };
    let sound_id = sound.map(|name| interner.intern(name));
    sound_events.emit(super::SimSoundEvent::UnitPromoted {
        owner,
        sound_id,
        type_id,
        world,
        eva: None,
    });
    Some(promotion)
}

pub(super) fn house_self_heal_step(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    house_heal_arm(
        interner,
        session,
        substrate,
        houses,
        resolved_terrain,
        id,
        rules,
        false,
    );
    house_heal_arm(
        interner,
        session,
        substrate,
        houses,
        resolved_terrain,
        id,
        rules,
        true,
    );
}

fn house_heal_arm(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    infantry: bool,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let strength = object.strength;
    let Some(count) = house_heal_count(
        houses,
        entity,
        object,
        session.binary_frame(),
        rules,
        infantry,
    ) else {
        return;
    };
    let amount = if infantry {
        rules.general.self_heal_infantry_amount
    } else {
        rules.general.self_heal_unit_amount
    };
    let step = amount.wrapping_mul(count);
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    let missing = strength.wrapping_sub(entity.health.current());
    let heal = if step < missing { step } else { missing };
    entity.health.heal(heal);

    if !infantry {
        Simulation::retire_damage_smoke_after_self_heal(
            interner,
            substrate,
            resolved_terrain,
            id,
            rules,
        );
    }
}

fn house_heal_count(
    houses: &Houses,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
    frame: u32,
    rules: &RuleSet,
    infantry: bool,
) -> Option<i32> {
    let unit = entity.category() == EntityCategory::Unit;
    let admitted = if infantry {
        entity.category() == EntityCategory::Infantry || (unit && object.organic)
    } else {
        unit && !object.organic
    };
    let health = entity.health.current();
    if !admitted || health >= object.strength || health == 0 {
        return None;
    }
    if !house_heal_arm_frame(frame, rules, infantry) {
        return None;
    }
    let count = houses.get(&entity.owner()).map_or(0, |house| {
        if infantry {
            house.self_heal_infantry()
        } else {
            house.self_heal_units()
        }
    });
    (count > 0).then_some(count)
}

fn house_heal_arm_frame(frame: u32, rules: &RuleSet, infantry: bool) -> bool {
    let interval = if infantry {
        rules.general.self_heal_infantry_frames
    } else {
        rules.general.self_heal_unit_frames
    };

    (frame as i32).checked_rem(interval) == Some(0)
}

pub(in crate::sim::world) fn house_heal_frame(frame: u32, rules: &RuleSet) -> bool {
    house_heal_arm_frame(frame, rules, false) || house_heal_arm_frame(frame, rules, true)
}

pub(in crate::sim::world) fn house_heals(
    houses: &Houses,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
    frame: u32,
    rules: &RuleSet,
) -> bool {
    [false, true]
        .into_iter()
        .any(|infantry| house_heal_count(houses, entity, object, frame, rules, infantry).is_some())
}

pub(super) fn self_heal_step(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };

    let Some(object) = interner
        .try_resolve(entity.type_ref())
        .and_then(|_| interner.object_type(entity.type_ref(), rules))
    else {
        return;
    };

    let amount = if rules.ares() {
        crate::sim::combat::veterancy::ares_self_heal_amount(
            entity,
            object,
            session.binary_frame() as i32,
            rules.general.repair_rate_minutes,
        )
    } else {
        use crate::sim::combat::veterancy;

        i32::from(
            veterancy::holds_self_heal(entity, object)
                && veterancy::self_heal_eligible(
                    entity,
                    object,
                    session.binary_frame(),
                    veterancy::self_heal_interval_frames(rules.general.repair_rate_minutes),
                ),
        )
    };
    if amount == 0 {
        return;
    }
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.health.heal(amount);
    }
    Simulation::retire_damage_smoke_after_self_heal(
        interner,
        substrate,
        resolved_terrain,
        id,
        rules,
    );
}

pub(super) fn drop_airborne_target_step(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(crate::sim::combat::TargetKind::Entity(target_id)) = entities
        .get(id)
        .and_then(|entity| entity.attack_target.target())
    else {
        return false;
    };
    if !entities.get(target_id).is_some_and(|target| {
        crate::sim::movement::air_movement::is_high_flying(target, terrain, Some((rules, interner)))
    }) {
        return false;
    }
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        false,
    );
    true
}

pub(super) fn drop_unsensed_cloaked_target_step(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(crate::sim::combat::TargetKind::Entity(target_id)) = entity.attack_target.target()
    else {
        return;
    };
    let owner = entity.owner();
    let Some(target) = entities.get(target_id) else {
        return;
    };
    if !target.cloak().is_some_and(|cloak| cloak.is_fully_cloaked()) {
        return;
    }
    let target_cell = (target.position.rx(), target.position.ry());
    if alliances.is_allied(interner, owner, target.owner()) {
        return;
    }
    if fog.has_sensor_for_house(owner, target_cell.0, target_cell.1) {
        return;
    }
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        false,
    );
}

pub(super) fn mission_counter_step(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> bool {
    sim.substrate.entities.count_mission_ai_visit(id);

    if rules.ares() {
        sim.update_alpha_shape(id, crate::sim::world::substrate::ObjectKind::Entity, rules);
    }

    object_ai_sounds(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &sim.object_custom_sounds,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.super_weapons,
        id,
        rules,
        &mut ctx.effects,
    );

    if sim.quiet(id) {
        return true;
    }
    match sim.object_ai_fall(id, rules, ctx.overlay_registry, &mut ctx.effects) {
        Ok((landed, changed)) => {
            outcome.landed |= landed;
            outcome.bridge_state_changed |= changed;
        }
        Err(error) => {
            outcome.frame_error = Some(error);
            return false;
        }
    }
    true
}

pub(crate) fn ai_alive(substrate: &ObjectSubstrate, id: u64) -> bool {
    substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.is_object_alive())
}

pub(super) fn techno_common_steps(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    turret_rotate_sample: Option<bool>,
) -> bool {

    if rules.ares() {
        let hook_type = sim
            .substrate
            .entities
            .get(id)
            .map(|entity| entity.type_ref());
        sim.update_ares_surface_conversion(id, rules, effects);
        if let Some(object) =
            hook_type.and_then(|type_ref| sim.interner.object_type(type_ref, rules))
            && let Some(entity) = sim.substrate.entities.get_mut(id)
        {
            entity.update_passenger_turret(object);
        }

        if !sim.update_ares_powered_by(id, rules, effects) || !ai_alive(&sim.substrate, id) {
            return false;
        }

        update_ares_attach_effects(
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
            rules,
        );
    }

    #[cfg(feature = "phobos")]
    sim.update_phobos_attach_effects_with(id, rules, effects, overlay_registry);
    if rules.ares() {
        update_ares_operator_operability(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);

        update_ares_emp_operability(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);

        sim.stop_ares_deactivated_unit_driving(id, rules, effects);
        sim.apply_call_follow_ups(rules, effects);
        update_ares_radar_jammer(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.house_alliances,
            sim.resolved_terrain.as_ref(),
            &mut sim.power_states,
            sim.session.binary_frame(),
            id,
            rules,
        );
        sim.update_ares_driver_killed_mission(id, rules, effects);

        flush_bounty_display(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            id,
            rules,
            effects,
            false,
        );
    }

    if let Some(entity) = sim.substrate.entities.get(id)
        && sim
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.is_gattling)
    {
        effects.update_looping_sound(
            || sim.client_world(),
            rules,
            crate::sim::combat::gattling::gattling_sound_owner(id),
            Simulation::movement_sound_world(entity),
        );
    }
    iron_tint_step(&sim.session, &mut sim.scenario_rng, &mut sim.substrate, id);

    record_unit_voice_visit(&sim.unit_voice_visit_interest, &mut sim.sound_events, id);
    berserk_step(
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);

    let quiet = sim.quiet(id);

    if let Some(sample) = turret_rotate_sample {
        visit_turret_rotate_sound(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            id,
            sample,
            rules,
            effects,
        );

        if let Some(entity) = sim.substrate.entities.get(id)
            && sim
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.has_turret)
        {
            effects.update_looping_sound(
                || sim.client_world(),
                rules,
                super::turret_rotate_sound::turret_rotate_sound_owner(id),
                Simulation::movement_sound_world(entity),
            );
        }
    }
    if rules.ares() {

        sim.update_ares_veterancy(id, false, true, rules, effects);
    } else if !quiet {
        veterancy_promotion_step(
            &mut sim.interner,
            &mut sim.substrate,
            sim.resolved_terrain.as_ref(),
            &mut sim.sound_events,
            id,
            rules,
        );
    }
    if !quiet {
        crate::sim::credit_income::drain_common_step(sim, id, rules);
    }

    let rocking_type = sim
        .substrate
        .entities
        .get(id)
        .filter(|_| !quiet)
        .and_then(|entity| {
            let object = sim.interner.type_handle(entity.type_ref(), rules)?;
            rules
                .object_has_loaded_voxel(object)
                .then(|| rules.object_by_handle(object))
        });
    if let Some(object) = rocking_type {
        let needs_self_damage = sim
            .substrate
            .entities
            .get_mut_if(id, crate::sim::rocking::updates)
            .is_some_and(|entity| {
                crate::sim::rocking::update(
                    entity,
                    object,
                    rules.general.fallback_coefficient,
                    sim.session.binary_frame(),
                )
            });
        if needs_self_damage {

            let c4 = sim.interner.intern(&rules.bridge_warheads.c4_name);
            let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                object.strength,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                c4,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            );
            sim.commit_direct_damage_receiver(rules, overlay_registry, event, effects);
        }
        if !ai_alive(&sim.substrate, id) {
            return false;
        }
    }
    behind_indicator_step(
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
        &sim.house_alliances,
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
        rules,
    );
    allied_target_drop_step(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);
    illegal_target_drop_step(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);

    if !sim.quiet(id)
        && let Some(entity) = sim
            .substrate
            .entities
            .get_mut_if(id, GameEntity::voxel_recoil_moves)
    {
        entity.update_voxel_recoil();
    }
    charge_turret_step(&sim.interner, &sim.session, &mut sim.substrate, id, rules);

    let frame = sim.session.binary_frame();
    if !sim.quiet(id)
        && let Some(entity) = sim
            .substrate
            .entities
            .get_mut_if(id, |entity| entity.door_advances(frame))
    {
        entity.advance_door(frame);
    }
    true
}

pub(super) fn berserk_step(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get_mut_if(id, |entity| entity.berserk.is_active()) else {
        return;
    };
    if !entity.berserk.count_down() {
        return;
    }
    let owner = entity.owner();
    let _ = crate::sim::mission::authority::leave_target_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        false,
    );
    let mission = if houses.get(&owner).is_some_and(|house| house.is_human()) {
        MissionType::Guard
    } else {
        MissionType::Hunt
    };
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission,
        commence: false,
    });
}

pub(super) fn iron_tint_step(
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &mut ObjectSubstrate,
    id: u64,
) {
    let frame = session.binary_frame() as i32;

    let building = substrate.entities.category_of(id) == Some(EntityCategory::Structure);
    let airstrike_active = building && substrate.airstrike_tint_active(id);

    if !substrate.entities.is_quiet(id)
        && let Some(curtain) = substrate
            .entities
            .get_mut_if(id, |entity| {
                entity
                    .invulnerability
                    .as_ref()
                    .is_some_and(|curtain| curtain.updates(frame))
            })
            .and_then(|entity| entity.invulnerability.as_mut())
    {
        curtain.update_tint(frame, scenario_rng);
    }
    if building
        && let Some(entity) = substrate
            .entities
            .get_mut_if(id, |entity| entity.airstrike_tint.updates(airstrike_active))
    {
        entity
            .airstrike_tint
            .update_tint(frame, airstrike_active, scenario_rng);
    }
}

fn charge_turret_step(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    id: u64,
    rules: &RuleSet,
) {
    let Some(object) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .filter(|object| GameEntity::charges_turret(object))
    else {
        return;
    };
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.update_charge_turret(session.binary_frame() as i32, object);
    }
}

pub(super) fn illegal_target_drop_step(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    use crate::sim::combat::{TargetKind, fire_error::FireError};
    if !illegal_target_drop_frame(session.binary_frame()) {
        return;
    }
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(target) = entity.attack_target.target() else {
        return;
    };

    if matches!(target, TargetKind::Entity(_))
        && crate::sim::combat::resolve_target_coords(&target, entities, terrain_objects, terrain)
            .is_none()
    {
        return;
    }
    if matches!(entity.mission.current().raw(), 8 | 0x11) {
        return;
    }
    let weapon = target_scan::select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
    );

    if rules.ares()
        && entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Aircraft)
    {
        return;
    }
    let code = target_scan::fire_error_at(
        occupancy,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        id,
        Some(target),
        weapon,
        false,
    );
    if matches!(code, FireError::Illegal | FireError::Cant) {

        leave_target_represented(
            entities,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            id,
            None,
            rules,
            true,
        )
        .expect("the queried target-drop receiver remains present");
    }
}

pub(in crate::sim::world) fn illegal_target_drop_frame(frame: u32) -> bool {
    frame.is_multiple_of(16)
}

pub(super) fn target_reach_step(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    use crate::sim::combat::TargetKind;
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let Some(target) = entity.attack_target.target() else {
        return;
    };
    if !target_reach_asks(&sim.team_script_vm, id, entity) {
        return;
    }

    if matches!(target, TargetKind::Entity(_))
        && crate::sim::combat::resolve_target_coords(
            &target,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
        )
        .is_none()
    {
        return;
    }
    let rider = entity.passenger_role().in_open_transport();

    let reachable = match foot_is_in_same_zone_as(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.team_script_vm,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        id,
        target,
        rules,
    ) {
        Ok(reachable) => reachable,
        Err(cause) => {
            log::debug!("object {id} cannot ask IsInSameZoneAs: {cause}");
            true
        }
    };
    if reachable && !rider {
        return;
    }
    sim.approach_target(id, rules, overlay_registry, effects);
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    if entity.navigation.nav_com().is_some() {
        return;
    }
    let Some(target) = entity.attack_target.target() else {
        return;
    };
    let weapon = target_scan::select_weapon(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        rules,
        id,
        Some(target),
    );
    if target_scan::can_fire_at(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        rules,
        id,
        target,
        weapon,
    ) {
        return;
    }
    let _ = sim.assign_target_represented(id, None, rules, effects);
}

pub(in crate::sim::world) fn target_reach_asks(
    teams: &TeamScriptVm,
    id: u64,
    entity: &GameEntity,
) -> bool {
    matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && teams.team_of(id).is_none()
        && entity.navigation.nav_com().is_none()
}

pub(super) fn allied_target_drop_step(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) {
    if !allied_target_drops(
        playfield_bounds,
        entities,
        interner,
        type_tech_levels,
        session,
        alliances,
        houses,
        terrain,
        id,
        rules,
    ) {
        return;
    }

    leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        true,
    )
    .expect("the queried allied-target receiver remains present");
}

pub(in crate::sim::world) fn allied_target_drops(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let Some(entity) = entities.get(id) else {
        return false;
    };

    let Some(target) = entity.attack_target.target() else {
        return false;
    };
    let house = combat_weapon::controlled_transport_house(entities, rules, interner, entity)
        .unwrap_or(entity.owner());
    if owner_is_human(session, houses, house) {
        return false;
    }
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };

    let target = match target {
        TargetKind::Entity(target_id) => entities.get(target_id),
        _ => None,
    };
    let allied = target.is_some_and(|target| {
        combat_weapon::is_ally_by_object(Some(alliances), interner, house, target.owner())
    });

    let drops = if rules.ares() {
        allied != (combat_weapon::weapon_damage_value(entity, obj, entities, rules, interner) < 0)
    } else {
        allied
    };
    if !drops {
        return false;
    }
    let target_obj = target.and_then(|target| interner.object_type(target.type_ref(), rules));
    if target.is_some() && target_obj.is_none() {
        return false;
    }
    let infantry = entity.category() == EntityCategory::Infantry;
    let target_building = target
        .and_then(|target| target_obj.map(|target_obj| (target, target_obj)))
        .filter(|(target, _)| target.category() == EntityCategory::Structure);
    let occupiable = infantry
        && target_building.is_some_and(|(target, target_obj)| {
            crate::sim::passenger::can_dock_occupier_garrison(
                entity,
                target,
                obj,
                target_obj,
                target.passenger_role().occupants(),
                rules,
                playfield_bounds,
                interner,
                type_tech_levels,
                alliances,
                houses,
                terrain,
            )
        });
    let engineer = infantry && obj.engineer;
    let overpowers = target_building.is_some_and(|(_, target_obj)| target_obj.overpowerable)
        && target_scan::weapon_at_index(entities, interner, rules, id, 1)
            .and_then(|weapon| rules.weapon_warhead(weapon))
            .is_some_and(|warhead| warhead.electric_assault);
    !(engineer || overpowers || occupiable || entity.berserk.is_active())
}

#[cold]
fn update_attached_managers<'sim>(
    sim: &'sim mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> Option<&'sim GameEntity> {
    outcome.bridge_state_changed |=
        sim.bomb_fuse_step(id, rules, ctx.overlay_registry, &mut ctx.effects);
    if let Err(error) = sim.slave_manager_ai(id, rules, ctx.overlay_registry, &mut ctx.effects) {
        outcome.frame_error = Some(super::FrameAdvanceError::new(
            sim.session.tick(),
            sim.session.binary_frame(),
            id,
            error.to_string(),
        ));
        return None;
    }
    sim.capture_manager_update(id, rules, ctx.overlay_registry, &mut ctx.effects);
    sim.substrate.entities.get(id)
}

pub(super) fn techno_after_acquisition(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> bool {

    let Some((mut entity, quiet)) = sim.substrate.entities.get_and_quiet(id) else {
        return false;
    };
    if !quiet {
        if entity.bomb().is_some()
            || entity.slave_manager().is_some()
            || entity.capture_manager().is_some()
        {
            let Some(updated) = update_attached_managers(sim, id, rules, ctx, outcome) else {
                return false;
            };
            entity = updated;
        }
        if !entity.is_object_alive() {
            return false;
        }
    }

    let heals = if rules.ares() {
        !entity.crash.is_crashing() && !entity.sinking.is_active()
    } else {
        !quiet
    };
    if heals {
        self_heal_step(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &sim.resolved_terrain,
            id,
            rules,
        );
        house_self_heal_step(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &sim.houses,
            &sim.resolved_terrain,
            id,
            rules,
        );
    }
    if !quiet {
        super::techno_ai_cloak::tick_stock_cloak_producer(
            sim,
            id,
            rules,
            ctx.overlay_registry,
            &mut ctx.effects,
        );

        crate::sim::spawn_manager::spawn_manager_ai(sim, rules, id, &mut ctx.effects);
        super::techno_ai_cloak::cloak_field_ai_step(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_outputs,
            &sim.houses,
            id,
            ctx.overlay_registry,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    }
    healer_target_drop_step(sim, id, rules);
    true
}

pub(in crate::sim::world) fn behind_indicator_coord(
    hidden_occupation: &HiddenOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
) -> Option<crate::sim::anim_class::AnimWorldCoord> {

    if !object.can_be_hidden
        || entity.category() == EntityCategory::Aircraft
        || hidden_occupation.entry_count() == 0
    {
        return None;
    }
    anim_owner_coords(entities, terrain_objects, terrain, id)
}

pub(in crate::sim::world) fn behind_indicator_cell(
    coord: crate::sim::anim_class::AnimWorldCoord,
) -> Option<(u16, u16)> {
    u16::try_from(coord.x / 256)
        .ok()
        .zip(u16::try_from(coord.y / 256).ok())
}

pub(super) fn behind_indicator_step(
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    use crate::sim::components::AnimClassSpawnDescriptor;
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let coord = behind_indicator_coord(
        &substrate.hidden_occupation,
        &substrate.entities,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        id,
        entity,
        object,
    );
    let hidden = coord
        .and_then(behind_indicator_cell)
        .is_some_and(|(rx, ry)| substrate.cell_hides_objects(rx, ry));
    if !hidden {

        if !substrate.entities.is_quiet(id)
            && let Some(anim) = substrate
                .entities
                .get_mut_if(id, |entity| entity.behind_anim().is_some())
                .and_then(|entity| entity.take_behind_anim())
        {
            destroy_anim(
                object_placement_scope_depth,
                substrate,
                interner,
                building_upgrade_art_names,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                fog,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                expiry_listeners,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                power_states,
                alpha_shapes,
                anim,
                rules,
            );
        }
        return;
    }
    if screen_visual_character(&*interner, session, &*fog, alliances, entity, rules) != 0
        || entity.behind_anim().is_some()
    {
        return;
    }
    let (Some(name), Some(coord)) = (rules.general.behind.as_deref(), coord) else {
        return;
    };
    let type_name = interner.intern(name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        owner: Some(id),
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
    };
    if let Ok(anim) = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        coord,
    ) && let Some(entity) = substrate.entities.get_mut(id)
    {
        entity.retain_behind_anim(anim);
    }
}

fn screen_visual_character(
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    entity: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
) -> u8 {
    screen_visual_character_for(
        interner,
        session,
        fog,
        alliances,
        entity,
        rules,
        session.current_house(),
        shared_owned_by_current_house(session, entity),
    )
}

fn screen_visual_character_for(
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    entity: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
    viewer: Option<crate::sim::intern::InternedId>,
    owned_by_viewer: bool,
) -> u8 {
    use crate::sim::combat::combat_weapon::is_ally_by_object;
    let owner = entity.owner();
    let allied = |a, b| is_ally_by_object(Some(alliances), interner, a, b);
    let object = interner.object_type(entity.type_ref(), rules);
    let invisible = object.is_some_and(|object| {
        object.invisible
            || entity.category() == EntityCategory::Structure && object.invisible_in_game
    });
    entity.visual_character(
        object.map_or(rules.general.cloaking_stages, |object| {
            object.cloaking_stages(rules.general.cloaking_stages)
        }),
        invisible,
        owned_by_viewer,
        crate::sim::cloak_disguise::VisualCharacterQuery::screen(
            true,
            viewer.is_some(),
            viewer.is_some_and(|viewer| fog.senses_object_for_house(viewer, entity)),
            viewer.is_some_and(|viewer| allied(viewer, owner) && allied(owner, viewer)),
            !session.game_mode_nonzero(),
            false,
        ),
    )
}


pub(super) fn healer_target_drop_step(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let healer = |sim: &Simulation| {
        sim.substrate.entities.get(id).is_some_and(|entity| {
            sim.interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|kind| {
                    combat_damage_heals(&sim.substrate.entities, &sim.interner, entity, kind, rules)
                })
        })
    };
    let target = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(id)
            .and_then(|entity| entity.attack_target.target())
    };
    let allied = |sim: &Simulation, current: TargetKind| {
        let (Some(entity), TargetKind::Entity(target_id)) =
            (sim.substrate.entities.get(id), current)
        else {
            return false;
        };
        sim.substrate.entities.get(target_id).is_some_and(|object| {
            combat_weapon::is_ally_by_object(
                Some(&sim.house_alliances),
                &sim.interner,
                entity.owner(),
                object.owner(),
            )
        })
    };
    let drop = |sim: &mut Simulation| {
        sim.assign_target_represented(id, None, rules, &mut FrameEffects::default())
            .expect("the queried healer receiver remains present");
    };
    let Some(owner) = sim.substrate.entities.get(id).map(|entity| entity.owner()) else {
        return;
    };
    if !sim.session.game_mode_nonzero()
        && !house_is_human_player(&sim.session, &sim.houses, owner)
        && let Some(current) = target(sim)
        && !allied(sim, current)
        && healer(sim)
    {
        drop(sim);
    }
    if let Some(current) = target(sim)
        && sim.session.game_mode_nonzero()
        && owner_is_human(&sim.session, &sim.houses, owner)
        && healer(sim)
        && !allied(sim, current)
    {
        drop(sim);
    }
    let Some(TargetKind::Entity(target_id)) = target(sim) else {
        return;
    };
    let Some(aircraft) = sim
        .substrate
        .entities
        .get(target_id)
        .filter(|object| object.category() == EntityCategory::Aircraft)
    else {
        return;
    };
    let unit = sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.category() == EntityCategory::Unit);
    if !unit || !healer(sim) {
        return;
    }
    let airborne = crate::sim::movement::air_movement::current_fly_height(
        aircraft,
        sim.resolved_terrain.as_ref(),
    ) > 0;
    let padded = sim
        .substrate
        .occupancy
        .first_building_on_layer(
            aircraft.position.rx(),
            aircraft.position.ry(),
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .is_some();
    if airborne || padded {
        drop(sim);
    }
}

pub(in crate::sim::world) fn combat_damage_heals(
    entities: &EntityStore,
    interner: &StringInterner,
    entity: &GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    crate::sim::combat::combat_weapon::weapon_damage_value(
        entity, object, entities, rules, interner,
    ) < 0
}

pub(super) fn techno_common_post(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {

    stage_step(&mut sim.substrate.entities, sim.session.binary_frame(), id);
    flash_step(&mut sim.substrate, id, sim.session.binary_frame());

    update_damage_spark_after_ai(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.resolved_terrain,
        sim.smudge_grid.as_ref(),
        &mut sim.alpha_shapes,
        id,
        rules,
    );

    update_techno_discovery_from_shroud(
        &mut sim.substrate.entities,
        &sim.session,
        &sim.fog,
        sim.resolved_terrain.as_ref(),
        id,
    );

    if rules.ares() {
        sim.tick_ares_emp(id, rules, effects);
    }
}

pub(in crate::sim::world) fn stage_step(entities: &mut EntityStore, binary_frame: u32, id: u64) {
    let now = binary_frame as i32;
    if !entities.is_quiet(id)
        && let Some(entity) = entities.get_mut_if(id, |entity| {
            entity.category() != EntityCategory::Structure && entity.native_stage().advances(now)
        })
    {
        entity.tick_native_stage(now);
    }
}

fn flash_step(substrate: &mut ObjectSubstrate, id: u64, frame: u32) {
    if !ai_alive(substrate, id) {
        return;
    }
    let Some(entity) = substrate
        .entities
        .get_mut_if(id, |entity| entity.flashing.counting())
    else {
        return;
    };
    let was_flashed = entity.flashing.flashed();
    let flipped = entity.flashing.tick() && entity.flashing.flashed() != was_flashed;
    if flipped && entity.category() == EntityCategory::Structure {
        substrate.relight_building_anims(id, frame);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BracketReach {

    DiedInPre,

    Dispatched,
}

pub(super) fn unit_techno_bracket(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> BracketReach {
    if !techno_common_steps(sim, id, rules, ctx.overlay_registry, &mut ctx.effects, None) {
        return BracketReach::DiedInPre;
    }

    if !ai_alive(&sim.substrate, id) {
        return BracketReach::DiedInPre;
    }

    clear_passive_target_off_mission(sim, id, rules);
    if !mission_counter_step(sim, id, rules, ctx, outcome) {
        return BracketReach::Dispatched;
    }

    match dispatch_foot_mission(sim, id, rules, ctx) {
        Ok(changed) => outcome.bridge_state_changed |= changed,
        Err(error) => {
            outcome.frame_error = Some(super::FrameAdvanceError::new(
                sim.session.tick(),
                sim.session.binary_frame(),
                id,
                error.to_string(),
            ));
            return BracketReach::Dispatched;
        }
    }

    passive_acquire_step(sim, id, rules, ctx);

    if !techno_after_acquisition(sim, id, rules, ctx, outcome) {
        return BracketReach::Dispatched;
    }
    target_reach_step(sim, id, rules, ctx.overlay_registry, &mut ctx.effects);
    techno_common_post(sim, id, rules, &mut ctx.effects);
    BracketReach::Dispatched
}

const PASSIVE_TARGET_CLEAR_MISSIONS: [MissionType; 12] = [
    MissionType::Sleep,
    MissionType::Enter,
    MissionType::Stop,
    MissionType::Ambush,
    MissionType::Unload,
    MissionType::Construction,
    MissionType::Selling,
    MissionType::Repair,
    MissionType::Missile,
    MissionType::Harmless,
    MissionType::Open,
    MissionType::Deliberate,
];

pub(super) fn clear_passive_target_off_mission(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    if !sim
        .substrate
        .entities
        .get(id)
        .is_some_and(off_mission_clear_drops)
    {
        return;
    }
    let _ = sim.assign_target_represented(id, None, rules, &mut FrameEffects::default());
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.passive_scan.clear_acquired();
    }
}

pub(in crate::sim::world) fn off_mission_clear_drops(entity: &GameEntity) -> bool {
    entity.attack_target.target().is_some()
        && entity.passive_scan.acquired()
        && PASSIVE_TARGET_CLEAR_MISSIONS.contains(&entity.passive_acquire_mission())
}
