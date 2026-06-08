use crate::map::entities::EntityCategory;
use crate::rules::object_type::Ability;
use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::BuildingFadeEdge;
use crate::sim::combat::TargetKind;
use crate::sim::combat::veterancy::{has_weapon_ability, rank_from_u16};
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::util::direction::DIRECTION_DELTAS;

use super::{FrameEffects, Simulation, UninitContext};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::in_range::techno_can_fire_at_target;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::construct_natural_particle_system;
use crate::sim::particles::spawn::delete_natural_particle_system;
use crate::sim::power_system::PowerStates;
use crate::sim::production::production_spawn::is_weapons_factory;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::shared_owned_by_current_house;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::world_commands::object_deselect;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SensorCloakReevaluation {
    pub(crate) cloak_transitioned: bool,
    pub(crate) reassigned_targeters: Vec<u64>,
}

pub(crate) fn restart_cloak_progress_after_player_load(
    substrate: &mut ObjectSubstrate,
    binary_frame: u32,
) {
    let frame = binary_frame as i32;
    for id in substrate.entities.keys_sorted() {
        substrate.update_cloak(id, |cloak| cloak.restart_progress_after_player_load(frame));
    }
}

fn has_stealth_ability(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> bool {
    entity.cloak_ability_active(crate::sim::cloak_disguise::type_seeds_stealth(
        entity.category(),
        object,
        ares,
    )) || entity.phobos_cloakable()
}

pub(crate) fn ares_foot_is_cloakable(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> Option<bool> {
    Some(
        has_stealth_ability(entity, object, ares)
            && !(object.cloak_stop && crate::sim::movement::motion_query::is_moving(entity)?),
    )
}

fn stock_cloak_tick_facts(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<crate::sim::cloak_disguise::CloakTickFacts> {
    let entity = entities.get(id)?;

    if !matches!(
        entity.category(),
        EntityCategory::Unit
            | EntityCategory::Infantry
            | EntityCategory::Aircraft
            | EntityCategory::Structure
    ) || entity.cloak().is_none()
    {
        return None;
    }
    let is_building = entity.category() == EntityCategory::Structure;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let rank_cloak = has_weapon_ability(entity.veterancy.rank_kind(), object, Ability::Cloak);
    let intrinsic_cloak = has_stealth_ability(entity, object, rules.ares());

    let chrono_active = entity.is_warped_out() || entity.is_warping_in();

    let is_cloakable = if rules.ares() {
        if is_building {
            intrinsic_cloak
        } else {
            ares_foot_is_cloakable(entity, object, rules.ares())?
        }
    } else {
        intrinsic_cloak
            && !(object.cloak_stop
                && !is_building
                && crate::sim::movement::motion_query::is_moving_now(
                    entity,
                    crate::sim::movement::SpeedRules::new(rules, interner, houses),
                    session.binary_frame(),
                ))
    };

    let emp_active = entity.is_immobilized(session.binary_frame() as i32);
    let paralyzed = entity.parasite.is_paralyzed(session.binary_frame());

    let active_cloak = if rules.ares() {

        (is_cloakable || rank_cloak)
            && !entity.deactivated.is_offline()
            && !entity.driver_killed()
            && ares_self_cloak_condition_holds(
                entities,
                interner,
                power_states,
                session.binary_frame(),
                id,
                object,
                rules,
            )
    } else {
        is_cloakable || intrinsic_cloak || rank_cloak
    };

    let sonar_active = rules.ares()
        && entity.seldom.ares.sonar_timer.start_frame() != -1
        && entity
            .seldom
            .ares
            .sonar_timer
            .remaining(session.binary_frame() as i32)
            > 0;
    let ares_admission = !rules.ares()
        || (object.cloak_allowed()
            && entity.parachute_animation().is_none()
            && !emp_active
            && !paralyzed
            && !chrono_active
            && !sonar_active);
    let state_zero_head_allows = if rules.ares() {
        ares_admission && active_cloak
    } else {
        is_cloakable && !emp_active && !paralyzed && !chrono_active || rank_cloak
    };

    let destination_is_weapons_factory = entity
        .seldom
        .radio_contacts
        .slot(0)
        .is_some_and(|contact| is_weapons_factory(entities, interner, contact, rules));
    let current_frame = session.binary_frame() as i32;
    let cloak_state = entity.cloak().map_or(0, |cloak| cloak.state());
    let cloak_progress = entity.cloak().map_or(0, |cloak| cloak.depth());

    let cloaked_by_own_house = owner_cloak_field_bit(
        fog,
        houses,
        entity.owner(),
        entity.position.rx(),
        entity.position.ry(),
    );

    let cloaked_by_own_house = if rules.ares() {
        cloaked_by_own_house
            && crate::sim::movement::air_movement::current_fly_height(entity, terrain)
                <= rules
                    .ares_cloak_power()
                    .cloak_height(rules.general.hover_height)
    } else {
        cloaked_by_own_house
    };

    let can_auto_cloak = ares_admission && (active_cloak || cloaked_by_own_house)

        && cloak_state != 2

        && (!rules.ares() || entity.cloak().is_some_and(|cloak| cloak.recloak_delay().expired(current_frame)))
        && entity.seldom.rearm_timer.timer().expired(current_frame)

        && !entity.attack_target.target().is_some_and(|target| {
            techno_can_fire_at_target(occupancy, entities, interner, terrain_objects, alliances, terrain, overlays, session.binary_frame(), id, target, rules, registry)
        })

        && (is_building || cloak_progress == 0)

        && entity
            .cloak()
            .is_some_and(|cloak| cloak.recloak_delay().expired(current_frame))

        && !(entity.lift.source().is_some() && entity.lift.swap_active())

        && (rules.ares()
            || crate::sim::movement::air_movement::current_fly_height(entity, terrain) < 1)

        && !entity.phobos_force_decloak();

    let should_uncloak = if rules.ares() {
        !ares_admission || !(active_cloak || cloaked_by_own_house)
    } else {
        if ((is_cloakable || intrinsic_cloak) && !emp_active && !paralyzed && !chrono_active)
            || rank_cloak
        {
            false
        } else {
            !cloaked_by_own_house
        }
    };

    let should_uncloak = should_uncloak || entity.phobos_force_decloak();
    Some(crate::sim::cloak_disguise::CloakTickFacts::new(
        current_frame,

        state_zero_head_allows && !destination_is_weapons_factory,
        can_auto_cloak,
        should_uncloak,
        health_strictly_above_condition_red(
            entity.health,
            object.strength,
            rules.general.condition_red,
        ),
        object.cloaking_speed,
        rules.general.cloak_delay_frames,
        object.cloaking_stages(rules.general.cloaking_stages),
        object.invisible || (is_building && object.invisible_in_game),
        shared_owned_by_current_house(session, entity),
        is_building,
    ))
}

fn enemy_sensor_by_foundation(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::map::resolved_terrain::NativeCellQuery;
    let Some(building) = entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let owner = building.owner();
    let (width, height) = crate::sim::ai_base_site::foundation_size(object);
    let (rx, ry) = (building.position.rx() as i16, building.position.ry() as i16);
    let query = NativeCellQuery::canonical(terrain);
    for dx in -1..=width {
        for dy in -1..=height {
            let cell = query.lookup((rx.wrapping_add(dx as i16), ry.wrapping_add(dy as i16)));

            if matches!(cell, NativeCellIdentity::Dummy) {
                continue;
            }
            let (x, y) = query.coord(cell);
            let (x, y) = (x as u16, y as u16);
            let found =
                match nearest_cell_object(occupancy, entities, (x, y), MovementLayer::Ground, None)
                {
                    Some(nearest) if nearest == id => occupancy.first_category_on_layer(
                        x,
                        y,
                        MovementLayer::Ground,
                        EntityCategory::Infantry,
                        entities,
                    ),
                    found => found,
                };
            let senses = found
                .and_then(|other| entities.get(other))
                .filter(|other| other.owner() != owner)
                .and_then(|other| interner.object_type(other.type_ref(), rules))
                .is_some_and(|other| other.sensors);
            if senses {
                return true;
            }
        }
    }
    false
}

fn tick_building_cloak(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some((edge, state)) = sim
        .substrate
        .update_cloak(id, |cloak| (cloak.step_building_fade(), cloak.state()))
    else {
        return;
    };

    match edge {

        Some(BuildingFadeEdge::Cloaked) => {
            delete_natural_particle_system(
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                id,
            );
            sim.apply_call_follow_ups(rules, effects);
        }

        Some(BuildingFadeEdge::Uncloaked)
            if sim.substrate.entities.get(id).is_some_and(|entity| {
                entity.building.natural_particle_system.system().is_none()
                    && sim
                        .interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.natural_particle_location != glam::IVec3::ZERO)
            }) =>
        {
            construct_natural_particle_system(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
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
        }
        _ => {}
    }
    if !matches!(state, 0 | 2) {
        return;
    }
    let Some(facts) = stock_cloak_tick_facts(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        id,
        rules,
        registry,
    ) else {
        return;
    };
    let now = facts.current_frame;
    if state == 2 {

        if !facts.should_uncloak
            && !enemy_sensor_by_foundation(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                id,
                rules,
            )
        {
            return;
        }
        let start = sim.substrate.update_cloak(id, |cloak| {
            cloak.start_uncloaking(now, facts.cloaking_speed, facts.cloaking_stages(), false)
        });
        if start.is_some_and(|start| start.play_sound) {
            emit_cloak_transition_sound(
                &sim.substrate,
                &sim.interner,
                &mut sim.sound_events,
                id,
                rules,
                true,
            );
        }
        return;
    }

    if !facts.can_auto_cloak
        || enemy_sensor_by_foundation(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            id,
            rules,
        )
    {
        return;
    }
    let start = sim.substrate.update_cloak(id, |cloak| {
        cloak.start_cloaking(now, facts.cloaking_speed, false)
    });
    if start.is_some_and(|start| start.transitioned) {
        start_cloaking_detach(sim, id, rules, effects);
    }
    if start.is_some_and(|start| start.play_sound) {
        emit_cloak_transition_sound(
            &sim.substrate,
            &sim.interner,
            &mut sim.sound_events,
            id,
            rules,
            false,
        );
    }
}

fn owner_cloak_field_bit(
    fog: &FogState,
    houses: &Houses,
    owner: InternedId,
    rx: u16,
    ry: u16,
) -> bool {
    houses
        .index_of(owner)
        .and_then(|index| u8::try_from(index).ok())
        .is_some_and(|index| fog.is_cloaked_by_house(index, rx, ry))
}

fn sensor_targeters_in_native_dispatch_order(
    entities: &EntityStore,
    fog: &FogState,
    cloaker_id: u64,
) -> Vec<u64> {
    let Some(cloaker) = entities.get(cloaker_id) else {
        return Vec::new();
    };
    let cloaker_owner = cloaker.owner();
    let cloaker_cell = (cloaker.position.rx(), cloaker.position.ry());

    entities
        .iter_sorted()
        .filter_map(|(targeter_id, targeter)| {
            let targets_cloaker = targeter
                .attack_target
                .target()
                .is_some_and(|target| target == TargetKind::Entity(cloaker_id));
            let admitted = targeter.owner() == cloaker_owner
                || fog.has_sensor_for_house(targeter.owner(), cloaker_cell.0, cloaker_cell.1);
            (targets_cloaker && admitted).then_some(targeter_id)
        })
        .collect()
}

pub(crate) fn sensor_reevaluate_stock_cloak(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let Some((owner, cell, fully_cloaked)) = entities.get(id).and_then(|entity| {
        Some((
            entity.owner(),
            super::lifecycle::object_get_coords_cell(entity)?,
            entity.cloak().is_some_and(|cloak| cloak.state() == 2),
        ))
    }) else {
        return;
    };
    let player = session.current_house();
    if fully_cloaked
        && player.is_some_and(|player| player != owner)
        && !sensor_visible_to_player(&*entities, session, fog, id)
    {
        object_deselect(&mut *entities, &mut *lifecycle_outputs, id);
    }

    if owner_cloak_field_bit(fog, houses, owner, cell.0, cell.1) {
        call_follow_ups.push(super::CallFollowUp::CloakFieldEntry {
            id,
            registry: registry.is_some(),
        });
    }
}

pub(super) fn cloak_field_entry(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> SensorCloakReevaluation {
    let Some((owner, cell)) = sim.substrate.entities.get(id).and_then(|entity| {
        Some((
            entity.owner(),
            super::lifecycle::object_get_coords_cell(entity)?,
        ))
    }) else {
        return SensorCloakReevaluation::default();
    };
    if !owner_cloak_field_bit(&sim.fog, &sim.houses, owner, cell.0, cell.1) {
        return SensorCloakReevaluation::default();
    }
    let Some(facts) = stock_cloak_tick_facts(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        id,
        rules,
        registry,
    ) else {
        return SensorCloakReevaluation::default();
    };
    if !facts.can_auto_cloak {
        return SensorCloakReevaluation::default();
    }

    let reassigned_targeters =
        sensor_targeters_in_native_dispatch_order(&sim.substrate.entities, &sim.fog, id);
    let start = sim.substrate.update_cloak(id, |cloak| {

        cloak.start_cloaking(facts.current_frame, facts.cloaking_speed, false)
    });
    if start.is_some_and(|start| start.transitioned) {
        start_cloaking_detach(sim, id, rules, &mut FrameEffects::default());
    }
    if start.is_some_and(|start| start.play_sound) {
        emit_cloak_transition_sound(
            &sim.substrate,
            &sim.interner,
            &mut sim.sound_events,
            id,
            rules,
            false,
        );
    }
    for &targeter_id in &reassigned_targeters {
        let _ = sim.assign_target_represented(
            targeter_id,
            Some(TargetKind::Entity(id)),
            rules,
            &mut FrameEffects::default(),
        );
    }
    SensorCloakReevaluation {
        cloak_transitioned: start.is_some_and(|start| start.transitioned),
        reassigned_targeters,
    }
}

pub(crate) fn sensor_visible_to_player(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    id: u64,
) -> bool {
    let Some(player) = session.current_house() else {
        return false;
    };
    entities
        .get(id)
        .and_then(super::lifecycle::object_get_coords_cell)
        .is_some_and(|(rx, ry)| fog.has_sensor_for_house(player, rx, ry))
}

pub(super) fn cloak_field_ai_step(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {

    let Some((owner, cell, state)) = entities.get(id).and_then(|entity| {
        Some((
            entity.owner(),
            super::lifecycle::object_get_coords_cell(entity)?,
            entity.cloak()?.state(),
        ))
    }) else {
        return;
    };
    let in_field = || owner_cloak_field_bit(fog, houses, owner, cell.0, cell.1);
    if (state == 0 && in_field()) || (state == 2 && !in_field()) {
        sensor_reevaluate_stock_cloak(
            entities,
            call_follow_ups,
            session,
            fog,
            lifecycle_outputs,
            houses,
            id,
            registry,
        );
    }
}

fn start_cloaking_detach(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    sim.detach_all(id, false, UninitContext::new(rules).with_effects(effects));
    let player = sim.session.current_house();
    if sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| player != Some(entity.owner()))
    {
        object_deselect(&mut sim.substrate.entities, &mut sim.lifecycle_outputs, id);
    }
}

pub(crate) fn uncloak_on_sensor_neighbour_after_cell_entry(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(mover) = substrate.entities.get(id) else {
        return false;
    };
    if !mover.cloak().is_some_and(|cloak| cloak.is_fully_cloaked()) {
        return false;
    }
    let owner = mover.owner();
    let (rx, ry) = (
        i32::from(mover.position.rx()),
        i32::from(mover.position.ry()),
    );

    let mut triggered = false;
    for (dx, dy) in DIRECTION_DELTAS {
        let (nx, ny) = (rx + dx, ry + dy);
        if nx < 0 || ny < 0 {
            continue;
        }
        let (nx, ny) = (nx as u16, ny as u16);

        if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(nx), i32::from(ny)),
            playfield_bounds,
            terrain,
        ) {
            continue;
        }
        let Some(nearest) = nearest_cell_object(
            &substrate.occupancy,
            &substrate.entities,
            (nx, ny),
            MovementLayer::Ground,
            None,
        ) else {
            continue;
        };
        let Some(other) = substrate.entities.get(nearest) else {
            continue;
        };
        if crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            other.owner(),
            owner,
        ) {
            continue;
        }
        let detects = interner
            .object_type(other.type_ref(), rules)
            .is_some_and(|object| object.sensors);
        if !detects {
            continue;
        }
        triggered = true;
        break;
    }
    if !triggered {
        return false;
    }
    let (cloaking_speed, cloaking_stages) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map_or((1, rules.general.cloaking_stages), |object| {
            (
                object.cloaking_speed,
                object.cloaking_stages(rules.general.cloaking_stages),
            )
        });
    let now = binary_frame as i32;
    let surfaced = substrate.update_cloak(id, |cloak| {

        cloak.start_uncloaking(now, cloaking_speed, cloaking_stages, false)
    });
    if surfaced.is_some_and(|result| result.play_sound) {
        emit_cloak_transition_sound(&*substrate, interner, sounds, id, rules, true);
    }
    surfaced.is_some_and(|result| result.transitioned)
}

pub(crate) fn emit_configured_cloak_sound(
    substrate: &ObjectSubstrate,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    id: u64,
    rules: &RuleSet,
    object: Option<&crate::rules::object_type::ObjectType>,
    decloak: bool,
) {
    let general = rules.general.cloak_sound.as_deref();
    let general = if rules.ares() {
        let fallback = if decloak {
            rules
                .general
                .ares_decloak_sound
                .as_ref()
                .map_or(general, |cue| cue.as_deref())
        } else {
            general
        };
        object
            .and_then(|object| object.cloak_sound_override(decloak))
            .unwrap_or(fallback)
    } else {
        general
    };
    let Some(sound_name) = general else {
        return;
    };
    let Some(position) = substrate.entities.get(id).map(|entity| entity.position) else {
        return;
    };
    sound_events.emit(crate::sim::world::SimSoundEvent::cloak_sound(
        rules.sound_name(sound_name),
        &position,
    ));
}

fn health_strictly_above_condition_red(
    health: crate::sim::combat::Health,
    strength: i32,
    condition_red: f64,
) -> bool {
    health.compare_ratio(strength, condition_red)
        == crate::util::native_x87::MaskedX87Ordering::Greater
}

pub(crate) fn cloak_producer_ticks(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> bool {
    entity.cloak_ability_active(crate::sim::cloak_disguise::type_seeds_stealth(
        entity.category(),
        object,
        ares,
    )) || has_weapon_ability(
        rank_from_u16(entity.veterancy.rank()),
        object,
        Ability::Cloak,
    ) || entity.cloak().is_some_and(|cloak| cloak.state() != 0)
        || entity.phobos_cloakable()
}

pub(super) fn tick_stock_cloak_producer(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let category = entity.category();
    if !matches!(
        category,
        EntityCategory::Unit
            | EntityCategory::Infantry
            | EntityCategory::Aircraft
            | EntityCategory::Structure
    ) {
        return;
    }
    let Some(object) = sim.interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !cloak_producer_ticks(entity, object, rules.ares()) {
        return;
    }

    let frame = sim.session.binary_frame() as i32;
    sim.substrate.install_cloak_if_absent(id, frame);
    if category == EntityCategory::Structure {
        tick_building_cloak(sim, id, rules, registry, effects);
        return;
    }

    let Some(facts) = stock_cloak_tick_facts(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        id,
        rules,
        registry,
    ) else {
        return;
    };
    let result = sim
        .substrate
        .update_cloak(id, |cloak| cloak.tick(facts, &mut sim.scenario_rng));
    if result.is_some_and(|result| result.began_cloaking) {
        start_cloaking_detach(sim, id, rules, effects);
    }

    if result.is_some_and(|result| result.completed_cloak) {

        let retained =
            sensor_targeters_in_native_dispatch_order(&sim.substrate.entities, &sim.fog, id);
        sim.detach_all(id, false, UninitContext::new(rules).with_effects(effects));
        for targeter_id in retained {
            let _ = sim.assign_target_represented(
                targeter_id,
                Some(TargetKind::Entity(id)),
                rules,
                effects,
            );
        }

        let owner = sim
            .substrate
            .entities
            .get(id)
            .filter(|entity| entity.category() == EntityCategory::Unit)
            .map(|entity| entity.owner());
        if owner.is_some_and(|owner| !owner_is_human(&sim.session, &sim.houses, owner)) {
            sim.scatter(
                id,
                None,
                crate::sim::movement::ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            )
            .unwrap_or_else(|cause| panic!("cloak completion Scatter: {cause}"));
        }
    }
    if let Some(result) = result.filter(|result| result.play_cloak_sound) {

        emit_cloak_transition_sound(
            &sim.substrate,
            &sim.interner,
            &mut sim.sound_events,
            id,
            rules,
            !result.began_cloaking,
        );
    }
}

fn emit_cloak_transition_sound(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    id: u64,
    rules: &RuleSet,
    decloak: bool,
) {
    let object = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules));
    emit_configured_cloak_sound(substrate, &mut *sounds, id, rules, object, decloak);
}

fn ares_self_cloak_condition_holds(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    if rules.ares() {
        let Some(entity) = entities.get(id) else {
            return false;
        };
        match entity.category() {
            EntityCategory::Structure if object.cloak_power().cloak_powered() => {
                building_operational_state(
                    entities,
                    interner,
                    power_states,
                    binary_frame,
                    id,
                    rules,
                ) == Some(true)
            }
            EntityCategory::Infantry if object.cloak_power().cloak_deployed() => {
                object.deployer && entity.infantry_deploy_doing()
            }
            _ => true,
        }
    } else {
        true
    }
}

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai_cloak_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai_cloak_ares_tests.rs"]
mod ares_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_cloak_range_tests.rs"]
mod range_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_cloak_range_oracle_tests.rs"]
mod range_oracle_tests;
