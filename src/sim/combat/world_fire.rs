use super::world_receiver::{
    ReceiverRun, callbacks_enabled, commit_area, commit_smudges, fog_enabled_in, sound_enabled_in,
};
#[cfg(test)]
use super::world_receiver::{commit_projectile_detonations_inline, radiation_enabled};
use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
#[cfg(feature = "phobos")]
use crate::sim::attach_effect::record_phobos_attach_firing;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::gattling::unit_fire_update_tail;
use crate::sim::deploy::packed_map_cell;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::limpet::limpet_fire_at;
use crate::sim::movement::foot_stop_driver;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::infantry_action::infantry_fire_refused_action;
use crate::sim::movement::scatter_target_cell_from;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::team_script_vm::leave_team;
use crate::sim::team_script_vm::team_fire_once_complete;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
#[cfg(all(test, tests_sim_combat_d_z))]
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::ares_prism_shot_damage_add;
use crate::sim::world::fog_viewers;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::human_player_client_set;
use crate::sim::world::note_disguise_blink_started;
use crate::sim::world::owner_is_human;
use crate::sim::world::reveal_area;
use crate::sim::world::sight_height_grid;
use crate::sim::world::sight_reveal_config;
use crate::sim::world::techno_ai_cloak::emit_configured_cloak_sound;
use crate::sim::world::{FrameEffects, Simulation};

#[path = "aircraft_release.rs"]
mod aircraft_release;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FireAtEffect {
    None,
    Laser,
    ElectricBolt,
    RadiationBeam,
    RadiationEruption,
    MagneticWave,
}

pub(crate) fn fire_at_effect(weapon: &crate::rules::weapon_type::WeaponType) -> FireAtEffect {
    if weapon.is_laser {
        FireAtEffect::Laser
    } else if weapon.is_electric_bolt {
        FireAtEffect::ElectricBolt
    } else if weapon.is_rad_beam {
        FireAtEffect::RadiationBeam
    } else if weapon.is_rad_eruption {
        FireAtEffect::RadiationEruption
    } else if weapon.is_mag_beam {
        FireAtEffect::MagneticWave
    } else {
        FireAtEffect::None
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FireReach {

    pub(super) code: Option<fire_error::FireError>,

    pub(super) infantry_fire_frame: bool,

    pub(super) hull_destination: Option<u16>,
}

pub(super) fn resolve_attacker_fire(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    snap: &AttackerSnapshot,
    fog_enabled: bool,
    binary_frame: u32,
    has_active_wave: bool,
    out: &mut CombatEmit,
    effects: &mut FrameEffects<'_>,
) -> FireReach {
    let mut reach = FireReach::default();
    if let Some(shot) = admit_attacker_fire(
        world,
        rules,
        snap,
        fog_enabled,
        binary_frame,
        has_active_wave,
        &mut reach,
        out,
        effects,
    ) {
        emit_admitted_fire(
            world,
            rules,
            shot,
            binary_frame,
            out,
            overlay_registry,
            effects,
        );
    }
    reach
}

pub(crate) fn per_shot_report(
    weapon: &crate::rules::weapon_type::WeaponType,
    is_gattling: bool,
    sequence: u16,
) -> Option<&str> {
    let count = weapon.report_count();
    if count <= 0 || is_gattling {
        return None;
    }
    weapon.report_item(usize::from(sequence) % count as usize)
}

fn admit_attacker_fire<'r>(
    world: &mut Simulation,
    rules: &'r RuleSet,
    snap: &AttackerSnapshot,
    fog_enabled: bool,
    binary_frame: u32,
    has_active_wave: bool,
    reach: &mut FireReach,
    out: &mut CombatEmit,
    effects: &mut FrameEffects<'_>,
) -> Option<AdmittedFire<'r>> {
    let sound_enabled = sound_enabled_in(&world.receiver_fixture);
    let delayed_building_slot = match snap.building_shot {
        Some(super::BuildingShot::Delayed { slot, .. }) => Some(slot),
        _ => None,
    };
    let mission_building_weapon = match snap.building_shot {
        Some(super::BuildingShot::Mission { weapon, .. }) => Some(weapon),
        _ => None,
    };
    let obj =
        match world
            .interner
            .object_type_in_category(snap.type_id, snap.category.into(), rules)
        {
            Some(o) => o,
            None => {
                if delayed_building_slot.is_none() {
                    out.remove_attack.push(snap.stable_id);
                }
                return None;
            }
        };

    if snap.category == EntityCategory::Unit
        && has_active_wave
        && combat_weapon::weapon_for_index(obj, snap.veterancy, 0)
            .and_then(|record| record.weapon(rules))
            .is_some_and(|weapon| weapon.is_sonic)
    {
        return None;
    }

    let target_data: Option<(u16, u16, SimFixed, SimFixed, i32, InternedId)> = match snap.target {
        TargetKind::Entity(target_id) => world
            .substrate
            .entities
            .get(target_id)
            .map(|t| {
                let (trx, try_, tsx, tsy) = target_coords(t);
                (trx, try_, tsx, tsy, t.health.current(), t.type_ref())
            })
            .or_else(|| {

                let target = world.terrain_objects.objects().get(&target_id)?;
                let (rx, ry, sx, sy) = resolve_target_coords(
                    &snap.target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.resolved_terrain.as_ref(),
                )?;
                Some((rx, ry, sx, sy, target.health(), target.type_ref()))
            }),
        TargetKind::Cell(..) => resolve_target_coords(
            &snap.target,
            &world.substrate.entities,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
        )
        .map(|(trx, try_, tsx, tsy)| (trx, try_, tsx, tsy, 1i32, snap.type_id)),
    };

    let (target_rx, target_ry, target_sub_x, target_sub_y, target_type_ref) = match target_data {
        Some((rx, ry, sx, sy, hp, type_ref)) if hp > 0 => (rx, ry, sx, sy, type_ref),
        _ => {
            if delayed_building_slot.is_some() {
                return None;
            }

            out.remove_attack.push(snap.stable_id);
            return None;
        }
    };

    let firer = world.substrate.entities.get(snap.stable_id)?;
    let is_garrison = snap.garrison.is_some();
    let (mut weapon_index, mut selected) = if let Some(saved_slot) = delayed_building_slot {
        let index = match saved_slot {
            WeaponSlot::Primary => 0,
            WeaponSlot::Secondary => 1,
        };
        let selected = combat_weapon::resolve_weapon_index(
            rules,
            firer,
            obj,
            index,
            &world.substrate.entities,
            &world.interner,
        )?;
        (selected.index, Some(selected))
    } else if let Some(weapon) = mission_building_weapon {
        (
            weapon,
            combat_weapon::resolve_weapon_index(
                rules,
                firer,
                obj,
                weapon,
                &world.substrate.entities,
                &world.interner,
            ),
        )
    } else {
        let Some((index, selected)) = combat_weapon::select_weapon_against(
            rules,
            firer,
            obj,
            &combat_weapon::attacker_facts(firer, obj),
            Some(&snap.target),
            &world.substrate.entities,
            &world.terrain_objects,
            world.overlay_grid.as_ref(),
            world.session.binary_frame(),
            &world.interner,
            world.resolved_terrain.as_ref(),
            fog_enabled.then_some(&world.house_alliances),
        ) else {
            out.remove_attack.push(snap.stable_id);
            return None;
        };
        (index, selected)
    };

    let infantry_fire = snap.category == EntityCategory::Infantry;

    let sequences = if infantry_fire {
        world
            .interner
            .animation_sequence_in_category(snap.type_id, snap.category.into(), rules)
    } else {
        None
    };
    let firing_at_entry = infantry_fire
        && world
            .substrate
            .entities
            .get(snap.stable_id)
            .is_some_and(|entity| entity.mission_leaf.foot_firing_sequence_latch() != 0);
    if firing_at_entry {
        let entity = world.substrate.entities.get(snap.stable_id)?;
        let prone = entity
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.is_prone());

        if entity.native_stage().value() != infantry_fire_frame(obj, sequences, weapon_index, prone)
        {
            return None;
        }
        reach.infantry_fire_frame = true;
    }

    let subject = |world: &Simulation,
                   answer: &mut dyn FnMut(&fire_error_world::FireSubject<'_>)| {
        if let Some(firer) = world.substrate.entities.get(snap.stable_id) {
            answer(&fire_error_world::FireSubject {
                occupancy: &world.substrate.occupancy,
                entities: &world.substrate.entities,
                voxel_anims: &world.substrate.voxel_anims,
                interner: &world.interner,
                terrain_objects: &world.terrain_objects,
                session: &world.session,
                alliances: &world.house_alliances,
                active_wave_links: &world.active_wave_links,
                houses: &world.houses,
                terrain: world.resolved_terrain.as_ref(),
                overlays: world.overlay_grid.as_ref(),
                power_states: &world.power_states,
                rules,
                fog: fog_enabled.then(|| world.fog.fire_view(&world.house_alliances)),
                firer,
                obj,
                target: Some(snap.target),
                weapon_index,
            });
        }
    };
    let code = if snap.category == EntityCategory::Structure {
        snap.building_shot?;
        fire_error::FireError::Ok
    } else {
        let mut code = None;
        subject(&*world, &mut |s| code = Some(s.fire_error(true)));
        code?
    };

    if snap.category == EntityCategory::Unit
        && let Some(web) = selected
            .as_ref()
            .and_then(|selected| selected.warhead.webby())
        && let TargetKind::Entity(target_id) = snap.target
        && world
            .substrate
            .entities
            .get(target_id)
            .is_some_and(|target| target.web_outlasts_quarter(binary_frame as i32, web.duration))
    {
        let _ = world.assign_target_represented(snap.stable_id, None, rules, effects);
        let _ = world.mission_queue_exact(
            snap.stable_id,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
            world.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        return None;
    }

    let direction = || {
        crate::sim::movement::turret::facing_toward_lepton(
            snap.pos_rx,
            snap.pos_ry,
            snap.sub_x,
            snap.sub_y,
            target_rx,
            target_ry,
            target_sub_x,
            target_sub_y,
        )
    };

    match snap.category {

        EntityCategory::Unit => match code {

            fire_error::FireError::Facing => {
                if let Some(barrel) = world
                    .substrate
                    .entities
                    .get_mut(snap.stable_id)
                    .and_then(|firer| firer.barrel_facing.as_mut())
                {

                    barrel.set(direction(), binary_frame);
                } else if snap.barrel_facing.is_none()
                    && world
                        .substrate
                        .entities
                        .get(snap.stable_id)
                        .is_some_and(|firer| {
                            firer.navigation.nav_com().is_none()
                                && crate::sim::movement::motion_query::is_moving(firer)
                                    != Some(true)
                        })
                {
                    reach.hull_destination = Some(direction());
                }
            }

            fire_error::FireError::Illegal => {
                if heal_weapon_drops_target(
                    &world.substrate.entities,
                    &world.interner,
                    rules,
                    selected.as_ref().map(|selected| selected.weapon),
                    snap.target,
                    EntityCategory::Unit,
                ) {
                    out.remove_attack.push(snap.stable_id);
                }
            }

            fire_error::FireError::Cloaked => {
                let mut in_range = false;
                subject(&*world, &mut |s| in_range = s.in_range());
                if in_range {
                    uncloak_to_fire(
                        &world.session,
                        &mut world.substrate,
                        &mut world.sound_events,
                        rules,
                        obj,
                        snap.stable_id,
                        sound_enabled,
                    );
                }
            }

            fire_error::FireError::Cant => {
                crate::sim::spawn_manager::clear_all_spawn_targets(
                    world,
                    snap.stable_id,
                    rules,
                    effects,
                );
            }
            _ => {}
        },
        EntityCategory::Infantry => {
            if firing_at_entry {
                if code != fire_error::FireError::Ok {
                    world
                        .substrate
                        .entities
                        .get_mut(snap.stable_id)?
                        .mission_leaf
                        .set_foot_firing_sequence(0);
                    infantry_fire_refused_action(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        world.object_placement_scope_depth(),
                        &mut world.substrate,
                        &mut world.interner,
                        &world.terrain_objects,
                        &world.session,
                        &world.debug_tools,
                        &mut world.scenario_rng,
                        &world.fog,
                        &world.house_alliances,
                        &mut world.lifecycle_test_events,
                        &mut world.sound_events,
                        &world.team_script_vm,
                        &world.houses,
                        world.zone_grid.as_ref(),
                        &world.path_grid,
                        &world.resolved_terrain,
                        &world.shared_cell_dummy,
                        world.overlay_grid.as_ref(),
                        &world.ares_firestorm,
                        &world.trigger_runtime,
                        snap.stable_id,
                        rules,
                    );
                    world.apply_call_follow_ups(rules, effects);
                }
            } else {
                match code {
                    fire_error::FireError::Illegal => {
                        if heal_weapon_drops_target(
                            &world.substrate.entities,
                            &world.interner,
                            rules,
                            selected.as_ref().map(|selected| selected.weapon),
                            snap.target,
                            EntityCategory::Infantry,
                        ) {
                            out.remove_attack.push(snap.stable_id);
                        }
                    }
                    fire_error::FireError::Cloaked => {

                        let mut in_range = !rules.ares();
                        if !in_range {
                            subject(&*world, &mut |s| in_range = s.in_range());
                        }
                        if in_range {
                            uncloak_to_fire(
                                &world.session,
                                &mut world.substrate,
                                &mut world.sound_events,
                                rules,
                                obj,
                                snap.stable_id,
                                sound_enabled,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }

        EntityCategory::Structure => {}

        EntityCategory::Aircraft => {}
    }
    reach.code = Some(code);
    if code != fire_error::FireError::Ok {
        return None;
    }
    if infantry_fire && !firing_at_entry {
        let actor = world.substrate.entities.get(snap.stable_id)?;
        let fire_fly =
            obj.jumpjet && crate::sim::movement::infantry_action::uses_jumpjet_locomotor(actor);
        let requested = if fire_fly {
            crate::sim::movement::infantry_action::DO_FIRE_FLY
        } else {
            infantry_fire_action(
                sequences,
                weapon_index,
                actor
                    .infantry
                    .as_ref()
                    .is_some_and(|infantry| infantry.is_prone()),
                actor.infantry_deploy_doing(),
            )
        };

        if !fire_fly
            && actor.airstrike_link().is_some()
            && actor
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| matches!(leaf.doing(), 40 | 41))
        {
            world
                .substrate
                .entities
                .get_mut(snap.stable_id)
                .unwrap()
                .set_native_stage_value(0);
        } else {
            let answer = infantry_do_action(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &world.session,
                &world.debug_tools,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &world.team_script_vm,
                &world.houses,
                world.zone_grid.as_ref(),
                &world.path_grid,
                &world.resolved_terrain,
                &world.shared_cell_dummy,
                world.overlay_grid.as_ref(),
                &world.ares_firestorm,
                &world.trigger_runtime,
                snap.stable_id,
                requested,
                false,
                rules,
            );
            world.apply_call_follow_ups(rules, effects);
            if let Err(cause) = answer {
                log::debug!("infantry {} firing Do_Action: {cause}", snap.stable_id);
            }
        }
        let actor = world.substrate.entities.get_mut(snap.stable_id)?;
        actor.mission_leaf.set_foot_firing_sequence(1);
        actor.body_facing.snap(direction(), binary_frame);
        let target_is_navcom = actor.navigation.nav_com() == Some(snap.target.into());
        if target_is_navcom {

            actor.navigation.stop_moving();
            let answer = foot_stop_driver(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &world.session,
                &world.debug_tools,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &world.team_script_vm,
                &world.houses,
                world.zone_grid.as_ref(),
                &world.path_grid,
                &world.resolved_terrain,
                &world.shared_cell_dummy,
                world.overlay_grid.as_ref(),
                &world.ares_firestorm,
                &world.trigger_runtime,
                snap.stable_id,
                rules,
            );
            world.apply_call_follow_ups(rules, effects);
            if let Err(cause) = answer {
                log::debug!("infantry {} firing Stop_Driver: {cause}", snap.stable_id);
            }
        }
        let actor = world.substrate.entities.get(snap.stable_id)?;
        let prone = actor
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.is_prone());
        if actor.native_stage().value() != infantry_fire_frame(obj, sequences, weapon_index, prone)
        {
            return None;
        }
        reach.infantry_fire_frame = true;

        let target = actor.attack_target.target();
        (weapon_index, selected) = combat_weapon::select_weapon_against(
            rules,
            actor,
            obj,
            &combat_weapon::attacker_facts(actor, obj),
            target.as_ref(),
            &world.substrate.entities,
            &world.terrain_objects,
            world.overlay_grid.as_ref(),
            world.session.binary_frame(),
            &world.interner,
            world.resolved_terrain.as_ref(),
            fog_enabled.then_some(&world.house_alliances),
        )?;
        let code = fire_error_world::FireSubject {
            occupancy: &world.substrate.occupancy,
            entities: &world.substrate.entities,
            voxel_anims: &world.substrate.voxel_anims,
            interner: &world.interner,
            terrain_objects: &world.terrain_objects,
            session: &world.session,
            alliances: &world.house_alliances,
            active_wave_links: &world.active_wave_links,
            houses: &world.houses,
            terrain: world.resolved_terrain.as_ref(),
            overlays: world.overlay_grid.as_ref(),
            power_states: &world.power_states,
            rules,
            fog: fog_enabled.then(|| world.fog.fire_view(&world.house_alliances)),
            firer: actor,
            obj,
            target,
            weapon_index,
        }
        .fire_error(true);
        reach.code = Some(code);
        if code != fire_error::FireError::Ok {
            world
                .substrate
                .entities
                .get_mut(snap.stable_id)?
                .mission_leaf
                .set_foot_firing_sequence(0);
            infantry_fire_refused_action(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &world.session,
                &world.debug_tools,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &world.team_script_vm,
                &world.houses,
                world.zone_grid.as_ref(),
                &world.path_grid,
                &world.resolved_terrain,
                &world.shared_cell_dummy,
                world.overlay_grid.as_ref(),
                &world.ares_firestorm,
                &world.trigger_runtime,
                snap.stable_id,
                rules,
            );
            world.apply_call_follow_ups(rules, effects);
            return None;
        }
    }

    let firing_snapshot;
    let snap = if infantry_fire {
        let actor = world.substrate.entities.get(snap.stable_id)?;
        firing_snapshot =
            build_attacker_snapshot(actor, actor.attack_target.target()?, snap.garrison);
        &firing_snapshot
    } else {
        snap
    };
    let selected = selected?;
    let (target_coords, target_type_ref) = if infantry_fire {
        match snap.target {
            TargetKind::Entity(id) => {
                let coords = resolve_target_coords(
                    &snap.target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.resolved_terrain.as_ref(),
                )?;
                let type_ref = world
                    .substrate
                    .entities
                    .get(id)
                    .map(|target| target.type_ref())
                    .or_else(|| {
                        world
                            .terrain_objects
                            .objects()
                            .get(&id)
                            .map(|target| target.type_ref())
                    })?;
                (coords, type_ref)
            }
            TargetKind::Cell(..) => (
                resolve_target_coords(
                    &snap.target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.resolved_terrain.as_ref(),
                )?,
                snap.type_id,
            ),
        }
    } else {
        (
            (target_rx, target_ry, target_sub_x, target_sub_y),
            target_type_ref,
        )
    };

    Some(AdmittedFire {
        snap: *snap,
        obj,
        selected,
        target_coords,
        target_type_ref,
        is_garrison,
    })
}

fn unit_reaches_fire_update(entities: &EntityStore, id: u64) -> bool {
    entities.get(id).is_some_and(|entity| {
        entity.category() == EntityCategory::Unit && entity.is_ai_alive() && !entity.is_warped_out()
    })
}

fn unit_fire_visit_admitted(entities: &EntityStore, id: u64) -> bool {
    unit_reaches_fire_update(entities, id)
        && entities.get(id).is_some_and(|actor| {
            !(actor.passenger_role().is_inside_transport()
                && !actor.passenger_role().in_open_transport())
        })
}

fn unit_fire_tail(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut crate::sim::rng::SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    fire_error: Option<fire_error::FireError>,
    fire_hull: Option<u16>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if unit_reaches_fire_update(&*entities, id) {
        unit_fire_update_tail(
            entities,
            interner,
            session,
            main_rng,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            id,
            fire_error.map_or(
                gattling::UnitFireOutcome::NoTarget,
                gattling::UnitFireOutcome::Code,
            ),
            rules,
            effects,
        );
    }
    if let Some(entity) = entities.get(id) {
        let binary_frame = session.binary_frame();
        let mut facing = UnitFacingUpdate::from_facing_update(
            id,
            crate::sim::movement::turret::facing_update(
                entity,
                &*entities,
                terrain_objects,
                terrain,
                rules,
                interner,
                binary_frame,
            ),
        );
        if fire_hull.is_some() {
            facing.hull_destination = fire_hull;
        }
        crate::sim::world::unit_post::apply_unit_facing(
            &mut *entities,
            std::slice::from_ref(&facing),
            rules,
            interner,
            binary_frame,
        );
    }
}

fn infantry_fire_without_target(entities: &mut EntityStore, id: u64) {
    if let Some(actor) = entities.get_mut_if(id, |actor| {
        actor.mission_leaf.foot_firing_sequence_latch() != 0
    }) {
        actor.mission_leaf.set_foot_firing_sequence(0);
    }
}

pub(crate) fn visit_without_target(
    entity_store: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut crate::sim::rng::SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    visit: &FireVisit,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let holds_target = |entities: &EntityStore, id: u64| {
        entities
            .get(id)
            .is_some_and(|actor| shot_target(actor, None).is_some())
    };
    match *visit {
        FireVisit::UnitTarget(id) => {
            if unit_fire_visit_admitted(&*entity_store, id) {
                if holds_target(&*entity_store, id) {
                    return false;
                }
                unit_fire_tail(
                    entity_store,
                    interner,
                    terrain_objects,
                    session,
                    main_rng,
                    fog,
                    alliances,
                    sounds,
                    houses,
                    terrain,
                    super_weapons,
                    id,
                    None,
                    None,
                    rules,
                    effects,
                );
            }
            true
        }
        FireVisit::InfantryTarget(id) => {
            if holds_target(&*entity_store, id) {
                return false;
            }
            infantry_fire_without_target(&mut *entity_store, id);
            true
        }
        FireVisit::Building { .. } | FireVisit::Direct { .. } | FireVisit::AircraftStrike(_) => {
            false
        }
    }
}

fn heal_weapon_drops_target(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    weapon: Option<&WeaponType>,
    target: TargetKind,
    class: EntityCategory,
) -> bool {
    if weapon.is_none_or(|weapon| weapon.damage.wrapping_add(weapon.ambient_damage) >= 0) {
        return false;
    }
    let TargetKind::Entity(id) = target else {
        return true;
    };

    let Some(target) = entities
        .get(id)
        .filter(|target| rules.ares() || target.category() == class)
    else {
        return true;
    };
    let strength = interner
        .object_type(target.type_ref(), rules)
        .map_or(0, |object| object.strength);

    if rules.ares() && class == EntityCategory::Infantry {
        return target.health.compare_ratio(strength, 1.0)
            != crate::util::native_x87::MaskedX87Ordering::Less;
    }
    target.health.is_full(strength)
}

pub(crate) fn start_uncloaking_to_fire(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    rules: &RuleSet,
    id: u64,
) {
    let sound_enabled = sound_enabled_in(receiver_fixture);
    let Some(obj) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
    else {
        return;
    };
    uncloak_to_fire(
        session,
        &mut *substrate,
        &mut *sounds,
        rules,
        obj,
        id,
        sound_enabled,
    );
}

fn uncloak_to_fire(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    obj: &ObjectType,
    id: u64,
    sound_enabled: bool,
) {
    let binary_frame = session.binary_frame();

    let start = substrate.update_cloak(id, |cloak| {
        cloak.start_uncloaking(
            binary_frame as i32,
            obj.cloaking_speed,
            obj.cloaking_stages(rules.general.cloaking_stages),
            false,
        )
    });
    if start.is_some_and(|result| result.play_sound) && sound_enabled {
        emit_configured_cloak_sound(substrate, sound_events, id, rules, Some(obj), true);
    }
}

pub(super) struct AdmittedFire<'a> {
    pub(super) snap: AttackerSnapshot,
    pub(super) obj: &'a ObjectType,
    pub(super) selected: combat_weapon::SelectedWeapon<'a>,
    pub(super) target_coords: (u16, u16, SimFixed, SimFixed),
    pub(super) target_type_ref: InternedId,
    pub(super) is_garrison: bool,
}

pub(super) fn object_get_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<ProjectileCoord> {
    let coord = crate::sim::movement::ground_pose::target_get_coords(
        TargetKind::Entity(id),
        entities,
        voxel_anims,
        terrain_objects,
        terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    )?;
    Some(ProjectileCoord::new(coord.x, coord.y, coord.z))
}

pub(super) fn retaliation_reaches(
    occupancy: &OccupancyGrid,
    entity_store: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    victim_id: u64,
    source_id: u64,
) -> bool {
    let entities = entity_store;
    let (Some(victim), Some(source)) = (entities.get(victim_id), entities.get(source_id)) else {
        return false;
    };
    let (Some(victim_type), Some(source_type)) = (
        interner.object_type(victim.type_ref(), rules),
        interner.object_type(source.type_ref(), rules),
    ) else {
        return false;
    };

    let in_range = super::fire_error_world::FireSubject {
        occupancy,
        entities: entity_store,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        fog: Some(fog.fire_view(alliances)),
        firer: victim,
        obj: victim_type,
        target: Some(TargetKind::Entity(source_id)),
        weapon_index: combat_targeting::retaliation_weapon_index(
            entity_store,
            interner,
            alliances,
            terrain,
            session.binary_frame(),
            rules,
            victim,
            victim_type,
            source,
            source_type,
        ),
    }
    .in_range();
    let human = owner_is_human(session, houses, victim.owner());
    if in_range || !human {
        return true;
    }
    let (Some(from), Some(to)) = (
        object_get_coords(
            entity_store,
            voxel_anims,
            terrain_objects,
            terrain,
            victim_id,
        ),
        object_get_coords(
            entity_store,
            voxel_anims,
            terrain_objects,
            terrain,
            source_id,
        ),
    ) else {
        return false;
    };
    let distance =
        crate::util::native_x87::distance_3d_leptons([to.x, to.y, to.z], [from.x, from.y, from.z]);

    2 * i64::from(distance) <= (2 * i64::from(victim_type.sight) + 1) * 256
}

struct FireAtLaunchSource {

    coord: ProjectileCoord,

    offset_y: i32,
}

fn fireat_launch_source(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    fire: &super::fire_coord::FireCoordinate,
    weapon: &crate::rules::weapon_type::WeaponType,
) -> FireAtLaunchSource {
    let dropping = rules
        .weapon_projectile(weapon)
        .is_some_and(|projectile| projectile.dropping);
    match object_get_coords(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        snap.stable_id,
    )
    .filter(|_| dropping)
    {
        Some(coord) => FireAtLaunchSource {
            coord,
            offset_y: fire.offset_y + (coord.y - fire.coord.y),
        },
        None => FireAtLaunchSource {
            coord: fire.coord,
            offset_y: fire.offset_y,
        },
    }
}

struct FireAtLaunchAim {

    aim: ProjectileCoord,

    speed: i32,
}

fn fireat_launch_aim(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &crate::rules::weapon_type::WeaponType,
    source: ProjectileCoord,
    target_coord: ProjectileCoord,
    tarcom: Option<TargetKind>,
) -> FireAtLaunchAim {
    use crate::sim::projectile::launch::{
        LaunchSpeedProjectile, fireat_launch_distance, weapon_launch_speed,
    };
    let speed_projectile = |weapon: &crate::rules::weapon_type::WeaponType| {
        rules
            .weapon_projectile(weapon)
            .map(|projectile| LaunchSpeedProjectile {
                rot: projectile.rot,
                floater: projectile.floater,
                gravity: projectile.gravity(),
            })
    };
    let speed = weapon_launch_speed(
        weapon.speed,
        speed_projectile(weapon),
        rules.general.gravity,
        fireat_launch_distance(source, target_coord, session.map_exceeds_original_size()),
    );
    FireAtLaunchAim {
        aim: super::aim_coord::led_target_coordinate(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            houses,
            terrain,
            session.binary_frame(),
            rules,
            snap.stable_id,
            tarcom,
        ),
        speed,
    }
}

fn fire_damage_stages(
    entities: &EntityStore,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    is_garrison: bool,
) -> damage::attacker::FireDamageStages {
    firepower_stages(
        entities.get(snap.stable_id),
        houses,
        rules,
        Some(obj),
        self::veterancy::rank_from_u16(snap.veterancy),
        is_garrison,
    )
}

fn firepower_stages(
    firer: Option<&crate::sim::game_entity::GameEntity>,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    obj: Option<&ObjectType>,
    rank: self::veterancy::VeterancyRank,
    is_garrison: bool,
) -> damage::attacker::FireDamageStages {
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
    let f32_bits = |value: f32| NativeF32Bits::from_bits(value.to_bits());
    let multipliers = &rules.garrison_rules;
    damage::attacker::FireDamageStages {
        house_firepower: firer
            .and_then(|firer| houses.get(&firer.owner()))
            .map_or(NativeF64Bits::ONE, |house| house.firepower_bias()),
        unit_firepower: firer.map_or(NativeF64Bits::ONE, |firer| firer.firepower_multiplier()),
        rank_firepower: obj
            .filter(|obj| {
                self::veterancy::has_weapon_ability(
                    rank,
                    obj,
                    crate::rules::object_type::Ability::Firepower,
                )
            })
            .map(|_| NativeF64Bits::from_bits(rules.general.veteran_combat.to_bits())),

        occupied: (!rules.ra2() && is_garrison)
            .then(|| f32_bits(multipliers.occupy_damage_multiplier)),

        bunkered: firer
            .filter(|firer| firer.category() != EntityCategory::Structure)
            .and_then(|firer| firer.bunker.link().installed_in())
            .map(|_| f32_bits(multipliers.bunker_damage_multiplier)),
        open_topped: firer
            .filter(|firer| firer.passenger_role().in_open_transport())
            .map(|_| f32_bits(multipliers.open_topped_damage_multiplier)),

        ae_firepower: firer.map_or(1.0, GameEntity::phobos_firepower_multiplier),
    }
}

#[cfg(test)]
fn fireat_damage(
    entities: &EntityStore,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    weapon: &crate::rules::weapon_type::WeaponType,
    is_garrison: bool,
) -> i32 {
    let stages = fire_damage_stages(entities, houses, rules, snap, obj, is_garrison);
    damage::attacker::fire_damage(weapon.damage, weapon.fire_damage_zeroed(), &stages)
}

#[cfg(feature = "phobos")]
pub(crate) fn phobos_firepower_multiplier(
    stages: &damage::attacker::FireDamageStages,
) -> crate::util::native_x87::NativeF64Bits {
    use crate::util::native_x87::MaskedX87Chop53 as X;
    let mut value = X::load_f64(stages.unit_firepower);
    value = X::mul(value, X::load_f64(stages.house_firepower));
    value = X::mul(
        value,
        X::load_f64(crate::util::native_x87::NativeF64Bits::from_bits(
            stages.ae_firepower.to_bits(),
        )),
    );
    if let Some(rank) = stages.rank_firepower {
        value = X::mul(value, X::load_f64(rank));
    }
    for multiplier in [stages.occupied, stages.bunkered, stages.open_topped]
        .into_iter()
        .flatten()
    {
        value = X::mul(value, X::load_f32(multiplier));
    }
    X::store_f64_masked_chop(value)
}

#[cfg(feature = "phobos")]
pub(crate) fn bullet_init_firepower_multiplier(
    interner: &crate::sim::intern::StringInterner,
    substrate: &crate::sim::world::ObjectSubstrate,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    source_id: u64,
) -> Option<crate::util::native_x87::NativeF64Bits> {
    let firer = substrate.entities.get(source_id)?;
    let object = interner.object_type(firer.type_ref(), rules);

    let occupied = firer.category() == EntityCategory::Structure
        && object.is_some_and(|object| {
            object.can_be_occupied && object.can_occupy_fire && object.max_number_occupants > 0
        });
    let stages = firepower_stages(
        Some(firer),
        houses,
        rules,
        object,
        firer.veterancy.rank_kind(),
        occupied,
    );
    Some(phobos_firepower_multiplier(&stages))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FireDisclosurePath {
    Shot,
    Spawner,
}

fn reveal_on_fire(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    firer_id: u64,
    target: TargetKind,
    enabled: bool,
    path: FireDisclosurePath,
) {

    let TargetKind::Entity(target_id) = target else {
        return;
    };
    let victim = if let Some(target) = entities.get(target_id) {
        Some(target.owner())
    } else if terrain_objects.objects().contains_key(&target_id) {

        None
    } else {
        return;
    };

    let admission = victim
        .filter(|_| enabled)
        .map(|victim| human_player_client_set(session, &*houses, reveal_viewers, victim));
    let admitted = admission.as_deref().unwrap_or_default();
    let clients;
    let viewers = match path {

        FireDisclosurePath::Spawner => {
            clients = fog_viewers(session, &*houses, reveal_viewers);
            &clients[..]
        }
        FireDisclosurePath::Shot if admitted.is_empty() => return,
        FireDisclosurePath::Shot => admitted,
    };
    let mut context = crate::sim::world::UninitContext::new(rules);
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let heights = sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);

    let uses_local_discovery = !session.execution_topology().is_lockstep()
        && session.rule_policy().uses_campaign_discovery();
    for &house in viewers {
        let Some(firer) = entities.get(firer_id) else {
            return;
        };

        let coord =
            crate::sim::movement::ground_pose::object_get_coords(firer, resolved_terrain.as_ref());
        let owned = firer.owner() == house;
        let discovered = !uses_local_discovery
            || (session.current_house() == Some(house)
                && firer.seldom.discovery.discovered_by_current_house());
        if owned || discovered {
            if owned && firer.category() == EntityCategory::Aircraft {
                continue;
            }

            let shrouded = match resolved_terrain.as_ref() {
                Some(terrain) => {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                    crate::sim::vision::coordinate_is_shrouded(&cells, coord, &|cell| {
                        Ok(match cell {
                            crate::map::cell_index::NativeCellIdentity::Real(index) => {
                                let cell = &terrain.cells()[index];
                                fog.is_cell_revealed(house, cell.rx, cell.ry)
                            }
                            crate::map::cell_index::NativeCellIdentity::Dummy => false,
                        })
                    })
                    .unwrap_or(false)
                }
                None => !fog.is_cell_revealed(house, firer.position.rx(), firer.position.ry()),
            };
            if !shrouded {
                continue;
            }
        }

        let origin = ((coord.x / 256) as u16, (coord.y / 256) as u16, coord.z);
        if admitted.contains(&house)
            && let Some(victim) = victim
            && crate::sim::vision::reveal_admits(alliances, victim, house, &config, interner)
        {
            let local_origin = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                resolved_terrain.as_ref(),
                dirty_cells,
                power_states,
                triggers,
                &[house],
                (origin.0, origin.1),
                origin.2,
                3,
                Some(&heights),
                false,
                &config,
                context.reborrow(),
                crate::sim::vision::MapRevealProjection::Fire,
                Some(house),
            );
            if let Some(local_origin) = local_origin {
                Simulation::refresh_sight_border(
                    &mut *fog,
                    resolved_terrain,
                    house,
                    local_origin,
                    6,
                    context.reborrow(),
                );
            }
        }

        Simulation::refresh_sight_border(
            &mut *fog,
            resolved_terrain,
            house,
            origin,
            4,
            context.reborrow(),
        );
    }
}

fn fireat_get_rof(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    rof_weapon: Option<&WeaponType>,
    next_index: i32,
) -> i32 {
    let live = substrate
        .entities
        .get(snap.stable_id)
        .map(|firer| firer.live_particles())
        .unwrap_or_default();
    snapshot_get_rof(
        scenario_rng,
        substrate,
        houses,
        rules,
        snap,
        obj,
        rof_weapon,
        live,
        next_index,
    )
}

pub(crate) fn snapshot_get_rof(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    rof_weapon: Option<&WeaponType>,
    live: super::rof::LiveParticles,
    burst_index: i32,
) -> i32 {
    let firer = substrate.entities.get(snap.stable_id);
    super::rof::get_rof(
        &super::rof::RofQuery {
            npatch: rules.npatch_fixes(),

            building_ammo: firer
                .filter(|entity| entity.category() == EntityCategory::Structure)
                .and_then(|entity| entity.ammo())
                .map(|ammo| ammo.current()),
            weapon: rof_weapon,
            live,
            burst_index,
            unit_burst_delays: (snap.category == EntityCategory::Unit).then_some(obj.burst_delays),
            house_rof: houses
                .get(&snap.owner)
                .map_or(crate::util::native_x87::NativeF64Bits::ONE, |house| {
                    house.rof_bias()
                }),

            ae_rof: firer.map_or(1.0, GameEntity::phobos_rof_multiplier),

            attached_rof: rules.ares().then(|| {
                firer.map_or(crate::util::native_x87::NativeF64Bits::ONE, |entity| {
                    entity.attached_rof_multiplier()
                })
            }),
            #[cfg(feature = "phobos")]
            rof_random_delay: Some(
                rof_weapon
                    .and_then(|weapon| weapon.rof_random_delay)
                    .unwrap_or(rules.general.rof_random_delay),
            ),
            rof_ability: self::veterancy::has_weapon_ability(
                self::veterancy::rank_from_u16(snap.veterancy),
                obj,
                crate::rules::object_type::Ability::Rof,
            ),
            veteran_rof: rules.general.veteran_rof,

            occupants: snap.garrison.as_ref().map(|gs| gs.occupant_count),
            bunkered: snap.category != EntityCategory::Structure
                && firer.is_some_and(|firer| {
                    matches!(
                        firer.bunker.link(),
                        crate::sim::docking::bunker_link::BunkerLink::Installed(_)
                    )
                }),
            occupy_rof_multiplier: rules.garrison_rules.occupy_rof_multiplier,
            bunker_rof_multiplier: rules.garrison_rules.bunker_rof_multiplier,
        },
        scenario_rng,
    )
}

fn fireat_attached_system(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    weapon: &WeaponType,
    snap: &AttackerSnapshot,
    launch: glam::IVec3,
) -> Option<u64> {
    let type_id = rules.ps_type_id_by_name(weapon.attached_particle_system.as_deref()?)?;
    spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        terrain,
        smudge_grid,
        alpha_shapes,
        type_id,
        launch,
        Some(snap.target),
        Some(snap.stable_id),
        glam::IVec3::ZERO,
        None,
        rules,
    )
}

pub(super) fn emit_admitted_fire(
    world: &mut Simulation,
    rules: &RuleSet,
    shot: AdmittedFire<'_>,
    binary_frame: u32,
    out: &mut CombatEmit,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Option<u64> {

    if shot.snap.category == EntityCategory::Infantry
        && let Some(actor) = world.substrate.entities.get_mut(shot.snap.stable_id)
    {
        actor.mission_leaf.set_foot_firing_sequence(0);
    }
    let AdmittedFire {
        snap,
        obj,
        selected,
        target_coords: (target_rx, target_ry, target_sub_x, target_sub_y),
        target_type_ref,
        is_garrison,
    } = shot;
    let snap = &snap;
    let weapon = selected.weapon;

    if let TargetKind::Entity(id) = snap.target {
        let in_limbo = world
            .substrate
            .entities
            .get(id)
            .map(|target| target.lifecycle.in_limbo())
            .or_else(|| {
                world
                    .terrain_objects
                    .objects()
                    .get(&id)
                    .map(|target| !target.is_live())
            })
            .unwrap_or(true);
        if in_limbo {
            return None;
        }
    }

    #[cfg(feature = "phobos")]
    record_phobos_attach_firing(&mut world.substrate.entities, snap.stable_id, rules);

    if let TargetKind::Entity(target) = snap.target
        && limpet_fire_at(
            world.playfield_bounds(),
            world.playfield_size_height(),
            world.object_placement_scope_depth(),
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &mut world.substrate.discovery_follow_ups,
            &mut world.substrate.call_follow_ups,
            &world.interner,
            &world.session,
            &mut world.fog,
            &world.house_alliances,
            &mut world.sound_events,
            &mut world.houses,
            &world.reveal_viewers,
            &world.path_grid,
            world.resolved_terrain.as_ref(),
            &mut world.dirty_cells,
            &mut world.power_states,
            &world.trigger_runtime,
            rules,
            snap.stable_id,
            target,
            weapon,
            effects,
        )
    {
        world.apply_call_follow_ups(rules, effects);
        return None;
    }
    if weapon.suicide {

        let c4 = world.interner.intern(&rules.bridge_warheads.c4_name);
        let event = EntityDamageEvent::direct_receiver(
            snap.stable_id,
            obj.strength,
            0,
            RAD_NO_ATTACKER,
            None,
            c4,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        world
            .commit_direct_damage_receiver(rules, overlay_registry, event, effects)
            .retain_frame_notifications(&mut out.effects);
        return None;
    }
    if weapon.is_sonic && world.active_wave_id(snap.stable_id).is_some() {
        return None;
    }

    if world
        .substrate
        .entities
        .get(snap.stable_id)
        .is_some_and(|firer| {
            (weapon.use_fire_particles && firer.seldom.fire_particle_system.system().is_some())
                || (weapon.is_railgun && firer.seldom.railgun_particle_system.system().is_some())
                || (weapon.use_spark_particles
                    && firer.seldom.spark_particle_system.system().is_some())
        })
    {
        return None;
    }

    if weapon.spawner {
        let alive = world
            .substrate
            .entities
            .get(snap.stable_id)
            .and_then(|e| e.spawn_manager())
            .map(|m| m.count_alive_spawns())
            .unwrap_or(0);
        if alive > 0 {
            out.spawn_target_updates.push((snap.stable_id, snap.target));
        }

        reveal_on_fire(
            world.playfield_bounds(),
            world.playfield_size_height(),
            world.object_placement_scope_depth(),
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &mut world.substrate.discovery_follow_ups,
            &world.interner,
            &mut world.terrain_objects,
            &world.session,
            &mut world.fog,
            &world.house_alliances,
            &mut world.houses,
            &world.reveal_viewers,
            &world.path_grid,
            &world.resolved_terrain,
            &mut world.dirty_cells,
            &mut world.power_states,
            &world.trigger_runtime,
            rules,
            snap.stable_id,
            snap.target,
            weapon.reveal_on_fire,
            FireDisclosurePath::Spawner,
        );
        return None;
    }

    if weapon.drain_weapon {
        if let TargetKind::Entity(target_id) = snap.target
            && world
                .interner
                .object_type(target_type_ref, rules)
                .is_some_and(|target_obj| target_obj.drainable)
        {
            out.drain_links.push((snap.stable_id, target_id));
        }
        return None;
    }

    let area_fire_cell = (weapon.area_fire && combat_weapon::is_not_spray_attack(obj))
        .then(|| {
            object_get_coords(
                &world.substrate.entities,
                &world.substrate.voxel_anims,
                &world.terrain_objects,
                world.resolved_terrain.as_ref(),
                snap.stable_id,
            )
        })
        .flatten()
        .and_then(|coord| packed_map_cell(world.resolved_terrain.as_ref(), coord.x, coord.y));

    let entry_target = snap.target;
    let area_fire_snap;
    let (snap, (target_rx, target_ry, target_sub_x, target_sub_y)) = match area_fire_cell {
        Some((rx, ry)) => {
            area_fire_snap = AttackerSnapshot {
                target: TargetKind::Cell(rx, ry),
                ..*snap
            };
            (&area_fire_snap, cell_center_coords(rx, ry))
        }
        None => (snap, (target_rx, target_ry, target_sub_x, target_sub_y)),
    };

    let burst = world
        .substrate
        .entities
        .get(snap.stable_id)
        .map(|entity| entity.seldom.weapon_burst)
        .unwrap_or_default();

    let burst_index = (burst.index() & 1) as u8;
    let tarcom = fireat_tarcom(&world.substrate.entities, snap);

    let fire = super::fire_coord::fire_coordinate(
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        world.resolved_terrain.as_ref(),
        world.session.binary_frame(),
        rules,
        &super::fire_coord::FireSource {
            tar_com: tarcom,
            ..super::fire_coord::FireSource::from(snap)
        },
        obj,
        selected.index,
        burst_index,
        crate::rules::flh::Flh::default(),
    );
    let launch_source = fireat_launch_source(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.terrain_objects,
        world.resolved_terrain.as_ref(),
        rules,
        snap,
        &fire,
        weapon,
    );

    let prism_support_count = world
        .substrate
        .entities
        .get(snap.stable_id)
        .map_or(0, |entity| entity.building.prism_support_count.count());
    let warhead = selected.warhead;
    let damage_stages = fire_damage_stages(
        &world.substrate.entities,
        &world.houses,
        rules,
        snap,
        obj,
        is_garrison,
    );
    let base_damage =
        damage::attacker::fire_damage(weapon.damage, weapon.fire_damage_zeroed(), &damage_stages);

    if weapon.disk_laser {
        let disk_id = world.construct_disk_laser();
        let rof_weapon = world
            .substrate
            .entities
            .get(snap.stable_id)
            .and_then(|firer| {
                combat_weapon::get_weapon(
                    firer,
                    obj,
                    selected.index,
                    &world.substrate.entities,
                    rules,
                    &world.interner,
                )
            });
        let rof = fireat_get_rof(
            &mut world.scenario_rng,
            &world.substrate,
            &world.houses,
            rules,
            snap,
            obj,
            rof_weapon,
            burst.next_index(),
        );
        if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id) {
            entity.rearm_after_fire(binary_frame as i32, rof);
            entity
                .seldom
                .weapon_burst
                .complete_shot(weapon.burst.max(1));
        }
        let weapon_id = world.interner.intern(selected.weapon_id);
        world.fire_disk_laser(
            disk_id,
            Some(snap.stable_id),
            Some(snap.target),
            Some(weapon_id),
            base_damage,
        );
        return None;
    }
    let ProjectileDelivery {
        collision,
        ballistic,
        vertical,
        launch_scatter_is_flak,
        guidance,
        ..
    } = classify_projectile_delivery(weapon, rules);

    let bullet_id = world.substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut world.native_unique_ids);
    fireat_estimate_debit(
        &mut world.substrate.entities,
        &world.interner,
        &world.session,
        &world.houses,
        rules,
        snap.stable_id,
        tarcom,
        obj,
        weapon,
    );

    let launched_weapon = {
        let impact_world_z_leptons = attack_world_z_leptons(
            snap.target,
            &world.substrate.entities,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
        );
        let origin_world_z_leptons = fire.source_z;
        let impact = ProjectileCoord::new(
            i32::from(target_rx) * 256 + target_sub_x.to_num::<i32>(),
            i32::from(target_ry) * 256 + target_sub_y.to_num::<i32>(),
            impact_world_z_leptons,
        );
        let target = snap
            .target
            .projectile_target(&world.terrain_objects, world.resolved_terrain.as_ref());

        let launch_geometry = fireat_launch_aim(
            &world.substrate.entities,
            &world.substrate.voxel_anims,
            &world.interner,
            &world.terrain_objects,
            &world.session,
            &world.houses,
            world.resolved_terrain.as_ref(),
            rules,
            snap,
            weapon,
            launch_source.coord,

            match area_fire_cell {
                Some((rx, ry)) => crate::sim::projectile::cell_ground_coord(
                    world.resolved_terrain.as_ref(),
                    rx,
                    ry,
                ),
                None => super::fire_coord::effect_target_coordinate(
                    &world.substrate.entities,
                    &world.interner,
                    &world.terrain_objects,
                    world.resolved_terrain.as_ref(),
                    &world.shared_cell_dummy,
                    rules,
                    snap.target
                        .projectile_target(&world.terrain_objects, world.resolved_terrain.as_ref()),
                )
                .unwrap_or(impact),
            },
            tarcom,
        );
        let origin = launch_source.coord;
        let projectile_type = rules.weapon_projectile(weapon);

        let frozen_target_position = impact;
        let aim = launch_geometry.aim;
        let delta = ProjectileCoord::new(aim.x - origin.x, aim.y - origin.y, aim.z - origin.z);
        let delta = match launch_scatter_is_flak {
            Some(flak) => {

                let range = world.substrate.entities.get(snap.stable_id).map_or(
                    weapon.range_leptons,
                    |firer| {
                        combat_weapon::weapon_range(
                            firer,
                            obj,
                            selected.index,
                            &world.substrate.entities,
                            rules,
                            &world.interner,
                        )
                    },
                );
                let bounds = crate::sim::projectile::launch::fireat_scatter_bounds(
                    flak,
                    rules.combat_damage.ballistic_scatter,
                );

                let bounds = if rules.ares() {
                    projectile_type.map_or(bounds, |kind| {
                        kind.bullet_type_ext
                            .launch_scatter_bounds(flak, rules.combat_damage.ballistic_scatter)
                    })
                } else {
                    bounds
                };
                crate::sim::projectile::launch::fireat_launch_scatter(
                    delta,
                    bounds,
                    range,
                    flak,
                    &mut world.scenario_rng,
                )
            }
            None => delta,
        };
        use crate::sim::projectile::launch::{
            FireAtLaunch, FireAtLaunchResult, fireat_launch, high_arc_root,
        };
        let raw_source = ProjectileCoord::new(
            i32::from(snap.pos_rx) * 256 + snap.sub_x.to_num::<i32>(),
            i32::from(snap.pos_ry) * 256 + snap.sub_y.to_num::<i32>(),
            origin_world_z_leptons,
        );

        let current_target = tarcom;
        let target_location = |target: TargetKind| -> Option<ProjectileCoord> {
            match target {
                TargetKind::Entity(id) => object_get_coords(
                    &world.substrate.entities,
                    &world.substrate.voxel_anims,
                    &world.terrain_objects,
                    world.resolved_terrain.as_ref(),
                    id,
                ),
                TargetKind::Cell(rx, ry) => {
                    use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};
                    let cell = get_cellclass_fallback(
                        world.resolved_terrain.as_ref(),
                        i32::from(rx),
                        i32::from(ry),
                    );
                    let (x, y, level, slope) = match cell {
                        CellRef::Real(cell) => (
                            i32::from(cell.rx as i16),
                            i32::from(cell.ry as i16),
                            cell.level,
                            cell.slope_type,
                        ),
                        CellRef::Dummy { cell } => {
                            let cell = cell.snapshot();
                            (
                                cell.coord.0,
                                cell.coord.1,
                                cell.level as u8,
                                cell.slope_type,
                            )
                        }
                    };
                    let x = x * 256 + 128;
                    let y = y * 256 + 128;
                    Some(ProjectileCoord::new(
                        x,
                        y,
                        crate::util::lepton::ground_height_leptons(level, slope, x, y)
                            .expect("native target cell slope"),
                    ))
                }
            }
        };
        let flh_origin_z = fire.coord.z;

        let body_heading = world
            .substrate
            .entities
            .get(snap.stable_id)
            .map_or(snap.hull_facing.current(binary_frame), |source| {
                source.body_facing_current(binary_frame)
            });
        let directed_heading = projectile_type
            .filter(|projectile| projectile.dropping || projectile.rot != 0)
            .map(|_| {
                let source = world.substrate.entities.get(snap.stable_id);
                match snap.category {
                    EntityCategory::Unit if obj.has_turret => source
                        .and_then(|source| source.barrel_facing.as_ref())
                        .map_or(0, |facing| facing.current(binary_frame)),
                    EntityCategory::Unit | EntityCategory::Infantry => body_heading,
                    EntityCategory::Aircraft => source
                        .and_then(|source| source.barrel_facing.as_ref())
                        .map_or(0, |facing| facing.current(binary_frame)),

                    EntityCategory::Structure => fire.aim_facing16,
                }
            });
        let current_target_coord = (ballistic && !weapon.lobber)
            .then(|| current_target.and_then(target_location))
            .flatten();

        let pivot_z = if snap.category == EntityCategory::Infantry {
            flh_origin_z
        } else {
            raw_source.z
        };
        let voxel = projectile_type.is_some_and(|projectile| projectile.voxel);
        let building_pitch_height = (!ballistic && !voxel && delta.z.wrapping_abs() > 200)
            .then_some(current_target)
            .flatten()
            .and_then(|target| match target {
                TargetKind::Entity(id) => world.substrate.entities.get(id),
                TargetKind::Cell(_, _) => None,
            })
            .filter(|target| target.category() == EntityCategory::Structure)
            .and_then(|target| world.interner.object_type(target.type_ref(), rules))
            .map(|target_type| {
                rules
                    .building_launch_height(target_type)
                    .wrapping_mul(200)
                    .wrapping_sub(pivot_z)
            });
        let voxel_downward = (!ballistic && voxel).then(|| {
            target_location(snap.target)
                .expect("live native FireAt target")
                .z
                < raw_source.z
        });

        let radial_index = world
            .substrate
            .entities
            .get_mut(snap.stable_id)
            .map_or(0, |source| {
                source
                    .seldom
                    .weapon_burst
                    .take_radial_index(obj.radial_fire_segments)
            });
        let launch = fireat_launch(FireAtLaunch {
            radial_segments: obj.radial_fire_segments,
            radial_index,
            body_heading,
            delta,
            speed: launch_geometry.speed,
            vertical: vertical.is_some(),
            homing: guidance.is_some(),
            heading: directed_heading,
            arcing: ballistic,
            gravity: crate::sim::projectile::projectile_gravity(
                rules.general.gravity,
                collision.gravity(),
                collision.floater,
            ),
            high_root: high_arc_root(weapon.lobber, raw_source, current_target_coord),
            voxel_downward,
            building_pitch_height,
        });

        if let Some(FireAtLaunchResult {
            velocity,
            speed: launch_speed,
            ..
        }) = launch
        {

            let damage_multiplier = match snap.building_shot {
                Some(super::BuildingShot::Delayed { .. }) => {
                    world.substrate.take_support_bonus(snap.stable_id, rules)
                }
                _ => ProjectilePayload::UNSCALED,
            };

            let base_damage = match snap.building_shot {
                Some(super::BuildingShot::Delayed { .. }) if rules.ares() => base_damage
                    .wrapping_add(ares_prism_shot_damage_add(
                        &world.substrate.entities,
                        &world.interner,
                        snap.stable_id,
                        rules,
                    )),
                _ => base_damage,
            };

            let warhead_id = world.interner.intern(&warhead.id);
            let projectile_id = projectile_type.map(|kind| world.interner.intern(&kind.id));
            let weapon_id = world.interner.intern(selected.weapon_id);
            let payload =
                ProjectilePayload::new(base_damage, warhead_id, projectile_id, weapon.bright)
                    .with_installed_weapon(Some(weapon_id))
                    .with_damage_multiplier(damage_multiplier);

            let payload = if rules.ares_form() {
                payload.with_ares_range(
                    projectile_type
                        .filter(|kind| kind.ranged)
                        .map(|_| weapon.ares_projectile_range),
                )
            } else {
                payload
            };
            #[cfg(feature = "phobos")]
            let payload =
                payload.with_firepower_multiplier(phobos_firepower_multiplier(&damage_stages));

            let bullet = super::FiredBullet {
                native_unique_id,
                source_id: snap.stable_id,
                target,
                target_position: frozen_target_position,
                payload,
                max_speed: weapon.speed,
                origin,
                velocity,

                speed: if guidance.is_some() {
                    crate::sim::projectile::projectile_velocity_magnitude(velocity)
                        .clamp(0.0, f64::from(u16::MAX)) as u16
                } else {
                    launch_speed.clamp(0, i32::from(u16::MAX)) as u16
                },
                target_on_bridge: super::projectile_delivery::target_on_bridge(
                    &world.substrate.entities,
                    entry_target
                        .projectile_target(&world.terrain_objects, world.resolved_terrain.as_ref()),
                ),
                ares_nuke_sw: None,
            };
            super::admit_techno_fired_bullet(world, rules, weapon, bullet_id, bullet)
                .then_some(weapon_id)
        } else {
            None
        }
    };

    let Some(weapon_id) = launched_weapon else {
        fireat_tail(world, rules, snap, weapon, None, effects);
        return None;
    };

    let sequence = world
        .substrate
        .entities
        .get(snap.stable_id)
        .map_or(0, |firer| firer.techno_ctor_random_word());
    let report_sound_id = per_shot_report(weapon, obj.is_gattling, sequence)
        .map(|report| world.interner.intern(report));
    let in_open_transport = world
        .substrate
        .entities
        .get(snap.stable_id)
        .is_some_and(|firer| firer.passenger_role().in_open_transport());
    #[cfg(any(test, feature = "test-support"))]
    let facing = (snap.hull_facing.current(binary_frame) >> 8) as u8;
    out.fire_events.push(SimFireEvent {
        attacker_id: snap.stable_id,
        #[cfg(any(test, feature = "test-support"))]
        weapon_slot: selected.slot,
        weapon_id,
        #[cfg(any(test, feature = "test-support"))]
        facing,
        #[cfg(any(test, feature = "test-support"))]
        origin_snapshot: FireOriginSnapshot { facing },
        target: snap.target,
        report_sound_id,

        fire_coord: launch_source.coord,
        fire_offset_y: launch_source.offset_y,
        muzzle_anim: super::fire_coord::muzzle_anim_name(
            weapon,
            fire.aim_facing16,
            snap.garrison.is_some(),
            in_open_transport,
            rules.ares(),
            rules.ra2(),
        )
        .map(|name| world.interner.intern(name)),
        occupied_building: snap.garrison.is_some(),
        firer_category: snap.category,
    });

    if is_garrison && let Some(building) = world.substrate.entities.get_mut(snap.stable_id) {
        building
            .passenger_role_mut()
            .occupants_mut()
            .advance_fire_index();
    }

    if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id) {
        let has_turret = if entity.category() == EntityCategory::Structure {
            entity
                .building_upgrades()
                .has_turret(obj, rules, &world.interner)
        } else {
            obj.has_turret
        };
        entity.fire_voxel_recoil(has_turret);
    }

    let launch = glam::IVec3::new(
        launch_source.coord.x,
        launch_source.coord.y,
        launch_source.coord.z,
    );
    if weapon.use_fire_particles
        && world
            .substrate
            .entities
            .get(snap.stable_id)
            .is_some_and(|firer| firer.seldom.fire_particle_system.system().is_none())
    {
        let system = fireat_attached_system(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            world.resolved_terrain.as_ref(),
            world.smudge_grid.as_ref(),
            &mut world.alpha_shapes,
            rules,
            weapon,
            snap,
            launch,
        );
        if let Some(system) = system {
            world
                .substrate
                .particle_systems
                .link_to_owner_fire_slot(system);
        }
        if let Some(firer) = world.substrate.entities.get_mut(snap.stable_id) {
            let note = firer.note_names();
            firer.seldom.fire_particle_system.bind(system, note);
        }
    }

    if weapon.use_spark_particles
        && world
            .substrate
            .entities
            .get(snap.stable_id)
            .is_some_and(|firer| firer.seldom.spark_particle_system.system().is_none())
    {
        let system = fireat_attached_system(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            world.resolved_terrain.as_ref(),
            world.smudge_grid.as_ref(),
            &mut world.alpha_shapes,
            rules,
            weapon,
            snap,
            launch,
        );
        if let Some(firer) = world.substrate.entities.get_mut(snap.stable_id) {
            let note = firer.note_names();
            firer.seldom.spark_particle_system.bind(system, note);
        }
    }

    let detached = rules.ares() && weapon.ares_visuals.is_detached_railgun;
    if detached
        || weapon.is_railgun
            && world
                .substrate
                .entities
                .get(snap.stable_id)
                .is_some_and(|firer| firer.seldom.railgun_particle_system.system().is_none())
    {
        let end = super::railgun::line_damage(
            world,
            rules,
            overlay_registry,
            effects,
            &mut out.effects,
            snap.stable_id,
            launch_source.coord,
            snap.target,
            weapon,
        );
        let system = weapon
            .attached_particle_system
            .as_deref()
            .and_then(|name| rules.ps_type_id_by_name(name))
            .and_then(|type_id| {
                spawn_particle_system(
                    &mut world.substrate,
                    &world.interner,
                    &mut world.terrain_objects,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    world.resolved_terrain.as_ref(),
                    world.smudge_grid.as_ref(),
                    &mut world.alpha_shapes,
                    type_id,
                    glam::IVec3::new(
                        launch_source.coord.x,
                        launch_source.coord.y,
                        launch_source.coord.z,
                    ),
                    None,
                    Some(snap.stable_id),
                    glam::IVec3::new(end.x, end.y, end.z),
                    None,
                    rules,
                )
            });
        if !detached && let Some(firer) = world.substrate.entities.get_mut(snap.stable_id) {
            let note = firer.note_names();
            firer.seldom.railgun_particle_system.bind(system, note);
        }
    }

    let rof_weapon = world
        .substrate
        .entities
        .get(snap.stable_id)
        .and_then(|firer| {
            combat_weapon::get_weapon(
                firer,
                obj,
                selected.index,
                &world.substrate.entities,
                rules,
                &world.interner,
            )
        });

    let next_index = burst.next_index();

    let rof = fireat_get_rof(
        &mut world.scenario_rng,
        &world.substrate,
        &world.houses,
        rules,
        snap,
        obj,
        rof_weapon,
        next_index,
    );

    if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id) {
        let rearm = if rules.ares() {
            ares_berserk_rearm_frames(
                rof,
                entity.berserk.is_active().then(|| {
                    obj.techno_combat()
                        .combat()
                        .berserk_rof_multiplier(rules.ares_techno_combat().berserk_rof_multiplier())
                }),
            )
        } else {
            fireat_rearm_frames(rof, entity.berserk.is_active())
        };
        entity.rearm_after_fire(binary_frame as i32, rearm);
        entity
            .seldom
            .weapon_burst
            .complete_shot(weapon.burst.max(1));
        entity.last_fire_frame.record(binary_frame);
    }

    if let Some(report_id) = report_sound_id
        && sound_enabled_in(&world.receiver_fixture)
    {
        world.sound_events.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(world.interner.resolve(report_id)),
            crate::sim::anim_class::AnimWorldCoord {
                x: launch_source.coord.x,
                y: launch_source.coord.y,
                z: launch_source.coord.z,
            },
        ));
        effects.flush_sound(|| world.client_world(), rules);
    }

    if let Some(event) = out.fire_events.last() {
        crate::sim::world::damage_consequences::admit_muzzle_anim(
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
            &mut world.sound_events,
            &mut world.projectiles,
            &mut world.waves,
            &world.effect_anims,
            &mut world.resolved_terrain,
            &world.shared_cell_dummy,
            &mut world.overlay_grid,
            &mut world.smudge_grid,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            rules,
            event,
        );

        if weapon.is_sonic && callbacks_enabled(&world.receiver_fixture) {
            world.commit_fired_wave(rules, event, 0, selected.index);
        }
    }

    super::laser::fired(
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        &world.session,
        &mut world.lifecycle_outputs,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        rules,
        snap.stable_id,
        snap.target,
        selected.index,
        weapon,
        prism_support_count,
    );
    super::electric_bolt::fired(
        &mut world.substrate,
        &world.interner,
        &mut world.terrain_objects,
        &mut world.main_rng,
        &mut world.native_unique_ids,
        &world.house_alliances,
        &mut world.lifecycle_outputs,
        &mut world.lifecycle_test_events,
        &mut world.projectiles,
        &mut world.waves,
        &world.effect_anims,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        world.overlay_grid.as_ref(),
        world.smudge_grid.as_ref(),
        &mut world.alpha_shapes,
        world.session.binary_frame(),
        rules,
        snap.stable_id,
        snap.target,
        weapon,
    );
    super::radiation_beam::fired(
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        &mut world.lifecycle_outputs,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        world.session.binary_frame(),
        rules,
        snap.stable_id,
        snap.target,
        weapon,
        selected.index,
    );
    super::radiation_beam::erupted(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.terrain_objects,
        &mut world.main_rng,
        &mut world.lifecycle_outputs,
        world.resolved_terrain.as_ref(),
        world.session.binary_frame(),
        rules,
        snap.stable_id,
        weapon,
    );

    if fire_at_effect(weapon) == FireAtEffect::MagneticWave
        && world.active_wave_id(snap.stable_id).is_none()
        && callbacks_enabled(&world.receiver_fixture)
        && let Some(event) = out.fire_events.last()
    {
        world.commit_fired_wave(rules, event, 3, selected.index);
    }

    if rules.ares()
        && fire_at_effect(weapon) == FireAtEffect::None
        && let Some(wave_type) = weapon.ares_visuals.laser_wave_type()
        && callbacks_enabled(&world.receiver_fixture)
        && let Some(event) = out.fire_events.last()
    {
        world.commit_fired_wave(rules, event, wave_type, selected.index);
    }

    if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id)
        && entity.category() != EntityCategory::Aircraft
        && let Some(ammo) = entity.ammo_mut()
    {
        ammo.decrease_by(weapon.ammo_cost());
    }

    reveal_on_fire(
        world.playfield_bounds(),
        world.playfield_size_height(),
        world.object_placement_scope_depth(),
        &world.substrate.occupancy,
        &mut world.substrate.entities,
        &mut world.substrate.discovery_follow_ups,
        &world.interner,
        &mut world.terrain_objects,
        &world.session,
        &mut world.fog,
        &world.house_alliances,
        &mut world.houses,
        &world.reveal_viewers,
        &world.path_grid,
        &world.resolved_terrain,
        &mut world.dirty_cells,
        &mut world.power_states,
        &world.trigger_runtime,
        rules,
        snap.stable_id,
        snap.target,
        weapon.reveal_on_fire,
        FireDisclosurePath::Shot,
    );

    fireat_tail(world, rules, snap, weapon, Some(bullet_id), effects);

    if rules.ares()
        && snap.category == EntityCategory::Infantry
        && weapon.ammo_cost() > 0
        && let Some(entity) = world.substrate.entities.get_mut(snap.stable_id)
        && !entity.lifecycle.in_limbo()
        && let Some(live_type) = world.interner.object_type(entity.type_ref(), rules)
        && live_type.ammo > 0
        && entity
            .ammo()
            .is_some_and(|ammo| ammo.current() < live_type.ammo)
    {

        entity.start_reloading_ammo(live_type, binary_frame as i32);
    }

    if snap.category == EntityCategory::Infantry
        && let Some(entity) = world.substrate.entities.get_mut(snap.stable_id)
        && let Some(live_type) = world.interner.object_type(entity.type_ref(), rules)
        && crate::sim::infantry::apply_empty_magazine_panic(live_type, entity)
        && matches!(
            entity.mission.effective().known(),
            Some(crate::sim::mission::MissionType::Attack | crate::sim::mission::MissionType::Hunt)
        )
    {

        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        );
    }
    if snap.category == EntityCategory::Unit {

        if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id)
            && let Some(live_type) = world.interner.object_type(entity.type_ref(), rules)
            && if rules.ares() {

                weapon.ammo_cost() > 0
            } else {
                live_type.ammo > 0
                    && entity
                        .ammo()
                        .is_some_and(|ammo| ammo.current() < live_type.ammo)
                    && !live_type.manual_reload
            }
        {
            entity.start_reloading_ammo(live_type, binary_frame as i32);
        }
        let frames = world
            .interner
            .object_type(snap.type_id, rules)
            .and_then(|object| rules.unit_shp_read_state_of(object))
            .map_or(0, |layout| layout.firing_frames());
        if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id) {
            crate::sim::animation::commit_unit_firing_counter(entity, frames);
        }
        if let Some(kind) = world
            .projectiles
            .get(bullet_id)
            .and_then(|bullet| bullet.payload().projectile_type())
            .and_then(|type_id| world.interner.projectile_type(type_id, rules))
        {
            world.projectiles.init_scalable(bullet_id, kind);
        }
    }

    if snap.category == EntityCategory::Unit
        && obj.disguise_when_still
        && let Some(disguise) = world
            .substrate
            .entities
            .get_mut(snap.stable_id)
            .and_then(|entity| entity.seldom.disguise.as_mut())
    {
        disguise.start_fire_blink(binary_frame, weapon.disguise_fake_blink_time);
        note_disguise_blink_started(&mut world.scan_batch);
    }

    Some(bullet_id)
}

fn fireat_tail(
    world: &mut Simulation,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
    bullet: Option<u64>,
    effects: &mut FrameEffects<'_>,
) {
    if weapon.limbo_launch {
        world.parasite_limbo_launch(snap.stable_id, snap.target, weapon, bullet, rules, effects);
    }

    let distributed = world
        .substrate
        .entities
        .get(snap.stable_id)
        .is_some_and(|entity| {
            world
                .interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|kind| kind.distributed_fire)
                && (entity.category() == EntityCategory::Structure
                    || entity.mission.current().known()
                        != Some(crate::sim::mission::MissionType::Attack))
        });
    if distributed {
        world
            .substrate
            .entities
            .get_mut(snap.stable_id)
            .unwrap()
            .remember_distributed_fire_target(snap.target);
        world
            .assign_target_represented(snap.stable_id, None, rules, effects)
            .expect("DistributedFire firer retains its concrete target receiver");
    }
    if weapon.fire_once {

        if snap.category != EntityCategory::Structure {
            team_fire_once_complete(
                world.playfield_bounds(),
                &world.substrate.occupancy,
                &mut world.substrate.entities,
                &mut world.substrate.call_follow_ups,
                &world.substrate.voxel_anims,
                &world.interner,
                &world.terrain_objects,
                &world.session,
                &world.house_alliances,
                &mut world.team_script_vm,
                &world.houses,
                world.resolved_terrain.as_ref(),
                world.overlay_grid.as_ref(),
                snap.stable_id,
                rules,
            );
            world.apply_call_follow_ups(rules, effects);
        }
        world
            .assign_target_represented(snap.stable_id, None, rules, effects)
            .expect("FireOnce firer retains its concrete target receiver");
    }
}

fn shot_target(
    entity: &crate::sim::game_entity::GameEntity,
    building_shot: Option<super::BuildingShot>,
) -> Option<TargetKind> {
    match building_shot {
        Some(shot) => Some(shot.target()),
        None => entity.attack_target.target(),
    }
}

fn fireat_tarcom(entities: &EntityStore, snap: &AttackerSnapshot) -> Option<TargetKind> {
    entities
        .get(snap.stable_id)
        .and_then(|firer| firer.attack_target.target())
}

fn fireat_estimate_debit(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    firer_id: u64,
    tarcom: Option<TargetKind>,
    obj: &ObjectType,
    weapon: &WeaponType,
) {
    let Some(firer) = entities.get(firer_id) else {
        return;
    };
    let foot = matches!(
        firer.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    );
    let marked = foot
        && crate::sim::movement::motion_query::is_moving(firer).unwrap_or(false)
        && !obj.jumpjet;
    let inaccurate = rules
        .weapon_projectile(weapon)
        .is_some_and(|projectile| projectile.inaccurate);
    let Some(TargetKind::Entity(target_id)) = tarcom else {
        return;
    };
    if marked || inaccurate {
        return;
    }
    let estimate = estimated_damage_on(
        &*entities, interner, session, houses, rules, firer_id, target_id, weapon,
    );
    if let Some(target) = entities.get_mut(target_id) {
        target.estimated_health.debit(estimate);
    }
}

pub(crate) fn fireat_rearm_frames(get_rof: i32, berserk: bool) -> i32 {
    if berserk { get_rof / 2 } else { get_rof }
}

pub(crate) fn ares_berserk_rearm_frames(
    get_rof: i32,
    multiplier: Option<crate::util::native_x87::NativeF64Bits>,
) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X;
    multiplier.map_or(get_rof, |multiplier| {
        X::ftol_i32_low_masked(X::mul(X::load_i32(get_rof), X::load_f64(multiplier)))
    })
}

fn commit_fire_bookkeeping(
    world: &mut Simulation,
    rules: &RuleSet,
    emit: &mut CombatEmit,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let spawn_target_updates = std::mem::take(&mut emit.spawn_target_updates);
    let drain_links = std::mem::take(&mut emit.drain_links);

    for &(parent_id, target) in &spawn_target_updates {
        let note = world
            .substrate
            .entities
            .get_mut(parent_id)
            .map(|parent| parent.note_names());
        if let Some(note) = note {
            world.substrate.update_spawn_manager(parent_id, |manager| {
                manager.queue_target(Some(target), note);
            });
        }
    }

    for &(drainer_id, victim_id) in &drain_links {

        if crate::sim::credit_income::install_drain_link(
            &mut world.substrate,
            &world.houses,
            &mut world.power_states,
            drainer_id,
            victim_id,
            rules.ares_form(),
        ) {
            world.free_all_captures(victim_id, rules, overlay_registry, effects);
            crate::sim::credit_income::attach_drain_anim(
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
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                drainer_id,
                rules,
            );
            leave_team(
                world.object_placement_scope_depth(),
                &mut world.substrate.entities,
                &mut world.substrate.call_follow_ups,
                &world.session,
                &mut world.team_script_vm,
                &world.houses,
                &mut world.trigger_runtime,
                drainer_id,
                true,
            );
            world.apply_call_follow_ups(rules, effects);
        }
        let target_changed = world
            .substrate
            .entities
            .get(drainer_id)
            .is_some_and(|drainer| drainer.attack_target.target() != None);
        if let Some(drainer) = world.substrate.entities.get_mut(drainer_id) {
            represented_assign_target(drainer, None, rules.ares_form(), rules.npatch_fixes());
        }
        if target_changed {
            world.substrate.clear_spawn_manager_target(drainer_id);
        }
    }
}

struct FireCommitBoundary {
    damage_start: usize,
    explosion_start: usize,
    smudge_start: usize,
    #[cfg(any(test, feature = "test-support"))]
    fire_event_start: usize,
}

impl FireCommitBoundary {
    fn capture(emit: &CombatEmit) -> Self {
        Self {
            damage_start: emit.damage_events.len(),
            explosion_start: emit.effects.explosion_effects.len(),
            smudge_start: emit.effects.smudge_spawn_requests.len(),
            #[cfg(any(test, feature = "test-support"))]
            fire_event_start: emit.fire_events.len(),
        }
    }

    fn commit(
        self,
        world: &mut Simulation,
        run: &mut ReceiverRun,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        emit: &mut CombatEmit,
        under_attack_events: &mut Vec<UnderAttackEvent>,
    ) {

        let emitted = emit.damage_events.len() != self.damage_start
            || emit.effects.explosion_effects.len() != self.explosion_start
            || emit.effects.smudge_spawn_requests.len() != self.smudge_start
            || !emit.spawn_target_updates.is_empty()
            || !emit.drain_links.is_empty();
        #[cfg(any(test, feature = "test-support"))]
        let emitted = emitted || emit.fire_events.len() != self.fire_event_start;
        if !emitted {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        let fire_event_start = self.fire_event_start;
        let Self {
            damage_start,
            explosion_start,
            smudge_start,
            ..
        } = self;
        let outer_explosion_effects = emit.effects.explosion_effects.split_off(explosion_start);
        let outer_anim_requests = emit.effects.smudge_spawn_requests.split_off(smudge_start);
        let inline_death = commit_area(
            world,
            run,
            &emit.damage_events[damage_start..],
            rules,
            overlay_registry,
            under_attack_events,
        );
        emit.effects.append(inline_death);
        emit.effects
            .explosion_effects
            .extend(outer_explosion_effects);
        commit_smudges(
            world,
            rules,
            overlay_registry,
            outer_anim_requests,
            &mut emit.effects.smudge_spawn_requests,
        );
        commit_fire_bookkeeping(world, rules, emit, overlay_registry, run.effects());
        #[cfg(any(test, feature = "test-support"))]
        for event in &emit.fire_events[fire_event_start..] {
            world.trace_lifecycle_for_test(
                crate::sim::world::LifecycleTestEvent::CombatFireEffectsCommitted {
                    attacker_id: event.attacker_id,
                    scenario_rng_state: world.scenario_rng.state(),
                },
            );
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct LastFireFrame {
    frame: i64,
}

impl Default for LastFireFrame {

    fn default() -> Self {
        Self { frame: -100 }
    }
}

impl LastFireFrame {

    pub const fn frame(self) -> i64 {
        self.frame
    }

    fn record(&mut self, frame: u32) {
        self.frame = i64::from(frame);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, frame: i64) {
        self.frame = frame;
    }
}

pub enum FireVisit {

    Building { id: u64, shot: super::BuildingShot },

    UnitTarget(u64),

    InfantryTarget(u64),

    Direct {
        id: u64,
        target: TargetKind,
        weapon_index: i32,
    },

    AircraftStrike(u64),
}

fn infantry_fire_tail(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(actor) = entities.get(id) else {
        return;
    };
    let Some(target) = actor
        .attack_target
        .target()
        .filter(|&target| target_present(Some(target), entities, terrain_objects))
    else {
        return;
    };
    let slow = interner
        .object_type(actor.type_ref(), rules)
        .and_then(|obj| combat_weapon::get_weapon(actor, obj, 0, entities, rules, interner))
        .is_some_and(|weapon| weapon.speed < rules.combat_damage.incoming);
    if !slow {
        return;
    }
    scatter_target_cell_from(
        occupancy,
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        houses,
        resolved_terrain,
        id,
        target,
        rules,
    );
}

pub(crate) fn visit_fire(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    visit: FireVisit,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    emit: &mut CombatEmit,
    pings: &mut Vec<UnderAttackEvent>,
) {
    if let FireVisit::AircraftStrike(id) = visit {

        aircraft_release::visit(world, run, rules, id, emit, pings);
        return;
    }
    let boundary = FireCommitBoundary::capture(emit);
    let remove_start = emit.remove_attack.len();
    let mut unit_tail = None;
    let mut infantry_tail = None;
    let fog_enabled = fog_enabled_in(&world.receiver_fixture);
    match visit {
        FireVisit::Building { id, shot } => {
            let snapshot = world.substrate.entities.get(id).map(|actor| {
                let garrison = world
                    .interner
                    .object_type(actor.type_ref(), rules)
                    .filter(|obj| combat_weapon::is_occupied(actor, obj))
                    .map(|_| GarrisonSnapshot {
                        fire_index: actor.passenger_role().occupants().fire_index(),
                        occupant_count: actor.passenger_role().occupants().count(),
                    });
                AttackerSnapshot {
                    building_shot: Some(shot),
                    ..build_attacker_snapshot(actor, shot.target(), garrison)
                }
            });
            if let Some(snapshot) = snapshot {
                resolve_attacker_fire(
                    world,
                    rules,
                    overlay_registry,
                    &snapshot,
                    fog_enabled,
                    world.session.binary_frame(),
                    world.active_wave_id(id).is_some(),
                    emit,
                    run.effects(),
                );
            }
        }

        FireVisit::UnitTarget(id) => {
            if let Some(actor) = world.substrate.entities.get(id)
                && let Some(target) = shot_target(actor, None)
            {
                let snap = build_attacker_snapshot(actor, target, None);
                let reach = resolve_attacker_fire(
                    world,
                    rules,
                    overlay_registry,
                    &snap,
                    fog_enabled,
                    world.session.binary_frame(),
                    world.active_wave_id(id).is_some(),
                    emit,
                    run.effects(),
                );
                unit_tail = Some((id, reach.code, reach.hull_destination));
            }
        }

        FireVisit::InfantryTarget(id) => {
            if let Some(actor) = world.substrate.entities.get(id)
                && let Some(target) = shot_target(actor, None)
            {
                let snap = build_attacker_snapshot(actor, target, None);
                let reach = resolve_attacker_fire(
                    world,
                    rules,
                    overlay_registry,
                    &snap,
                    fog_enabled,
                    world.session.binary_frame(),
                    world.active_wave_id(id).is_some(),
                    emit,
                    run.effects(),
                );
                infantry_tail = reach.infantry_fire_frame.then_some(id);
            }
        }
        FireVisit::Direct {
            id,
            target,
            weapon_index,
        } => {

            let shot = world.substrate.entities.get(id).and_then(|actor| {
                let obj = world.interner.object_type(actor.type_ref(), rules)?;
                let selected = combat_weapon::resolve_weapon_index(
                    rules,
                    actor,
                    obj,
                    weapon_index,
                    &world.substrate.entities,
                    &world.interner,
                )?;
                let coords = resolve_target_coords(
                    &target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.resolved_terrain.as_ref(),
                )?;
                let type_ref = match target {
                    TargetKind::Entity(target) => world
                        .substrate
                        .entities
                        .get(target)
                        .map(|target| target.type_ref())
                        .or_else(|| {
                            world
                                .terrain_objects
                                .objects()
                                .get(&target)
                                .map(|target| target.type_ref())
                        })?,
                    TargetKind::Cell(..) => actor.type_ref(),
                };
                Some(AdmittedFire {
                    snap: build_attacker_snapshot(actor, target, None),
                    obj,
                    selected,
                    target_coords: coords,
                    target_type_ref: type_ref,
                    is_garrison: false,
                })
            });
            if let Some(shot) = shot {
                emit_admitted_fire(
                    world,
                    rules,
                    shot,
                    world.session.binary_frame(),
                    emit,
                    overlay_registry,
                    run.effects(),
                );
            }
        }

        FireVisit::AircraftStrike(_) => {}
    }
    boundary.commit(world, run, rules, overlay_registry, emit, pings);
    for removed in emit.remove_attack.drain(remove_start..) {
        world
            .assign_target_represented(removed, None, rules, &mut FrameEffects::default())
            .expect("FireAt target receiver remains retained");
    }
    if let Some(id) = infantry_tail {
        infantry_fire_tail(
            &world.substrate.occupancy,
            &world.substrate.entities,
            &mut world.substrate.call_follow_ups,
            &world.substrate.voxel_anims,
            &world.interner,
            &world.terrain_objects,
            &world.houses,
            &world.resolved_terrain,
            id,
            rules,
        );
        world.apply_call_follow_ups(rules, run.effects());
    }
    if let Some((id, fire_error, fire_hull)) = unit_tail {
        unit_fire_tail(
            &mut world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &world.session,
            &mut world.main_rng,
            &world.fog,
            &world.house_alliances,
            &mut world.sound_events,
            &world.houses,
            world.resolved_terrain.as_ref(),
            &world.super_weapons,
            id,
            fire_error,
            fire_hull,
            rules,
            run.effects(),
        );
    }
}

#[cfg(test)]
pub(crate) fn tick_combat(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    tick_ms: u32,
    live_order: &[u64],
    fire_suppressed: &BTreeSet<u64>,
    projectile_detonations: &[ProjectileDetonation],
) -> CombatTickResult {
    let sound_enabled = sound_enabled_in(&world.receiver_fixture);
    let binary_frame = world.session.binary_frame();

    if tick_ms == 0 {
        return CombatTickResult {
            fixture_anims: Vec::new(),
            projectile_spawns: Vec::new(),
            consequences: crate::sim::world::damage_consequences::DamageConsequences::ordinary(
                DeathEffects::default(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
        };
    }

    let mut emit = CombatEmit::default();
    let mut under_attack_events = Vec::new();
    commit_projectile_detonations_inline(
        world,
        run,
        rules,
        overlay_registry,
        projectile_detonations,
        &mut emit,
        &mut under_attack_events,
    );

    let live_index: std::collections::HashMap<u64, usize> = live_order
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();
    let mut visits: Vec<u64> = Vec::new();
    if world.receiver_fixture.is_some() {
        visits.extend(
            world
                .substrate
                .entities
                .iter_sorted()
                .filter(|&(id, actor)| {
                    !fire_suppressed.contains(&id)
                        && matches!(
                            actor.category(),
                            EntityCategory::Unit | EntityCategory::Infantry
                        )
                        && actor.is_ai_alive()
                        && !actor.lifecycle.in_limbo()
                })
                .map(|(id, _)| id),
        );
    }
    visits.sort_by_key(|&id| (live_index.get(&id).copied().unwrap_or(usize::MAX), id));
    for id in visits {
        let actor = world.substrate.entities.get_mut(id).unwrap();
        let visit = if actor.category() == EntityCategory::Unit {
            FireVisit::UnitTarget(id)
        } else {
            if actor.mission_leaf.as_infantry().is_none() {
                actor.mission_leaf = crate::sim::mission::MissionLeafState::for_entity_category(
                    EntityCategory::Infantry,
                );
            }
            FireVisit::InfantryTarget(id)
        };

        if visit_without_target(
            &mut world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &world.session,
            &mut world.main_rng,
            &world.fog,
            &world.house_alliances,
            &mut world.sound_events,
            &world.houses,
            world.resolved_terrain.as_ref(),
            &world.super_weapons,
            &visit,
            rules,
            run.effects(),
        ) {
            debug_assert!(emit.spawn_target_updates.is_empty() && emit.drain_links.is_empty());
            continue;
        }
        visit_fire(
            world,
            run,
            visit,
            rules,
            overlay_registry,
            &mut emit,
            &mut under_attack_events,
        );
    }

    let CombatEmit {
        mut effects,
        damage_events,
        mut remove_attack,
        fire_events,
        spawn_target_updates: _,
        drain_links: _,
    } = emit;

    if radiation_enabled(&world.receiver_fixture) {
        for det in effects.rad_detonations.drain(..) {
            world.radiation.apply_detonation(
                det,
                binary_frame,
                &world.session.theater(),
                rules,
                world.resolved_terrain.as_ref(),
                &mut crate::sim::light_sources::LightingSources::default(),
            );
        }
    }

    remove_attack.sort_unstable();
    remove_attack.dedup();
    for &attacker_id in &remove_attack {
        let _ =
            world.assign_target_represented(attacker_id, None, rules, &mut FrameEffects::default());
    }

    if sound_enabled {
        let sink = &mut world.sound_events;
        for (die_id, world) in effects.death_sounds.drain(..) {
            sink.emit(SimSoundEvent::EntityDied {
                die_sound_id: die_id,
                world,
            });
        }
    }

    if !damage_events.is_empty() {
        log::trace!(
            "Combat tick: {} shots fired, {} entities destroyed",
            damage_events.len(),
            run.handled_deaths.len(),
        );
    }

    CombatTickResult {
        fixture_anims: Vec::new(),
        projectile_spawns: Vec::new(),
        consequences: crate::sim::world::damage_consequences::DamageConsequences::ordinary(
            effects,
            under_attack_events,
            run.navigation_changed_cells.clone(),
            fire_events,
        ),
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "house_firepower_tests.rs"]
mod house_firepower_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
mod reveal_on_fire_tests {
    use super::*;
    use crate::rules::rule_policy::RulePolicy;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;

    fn world() -> (Simulation, RuleSet) {
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        sim.fog.set_width_for_test(32);
        sim.fog.set_height_for_test(32);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        for (name, human) in [("Americans", true), ("Soviet", false)] {
            let id = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(id, 0, None, human, 0, 10));
        }
        for (id, owner, rx) in [(1, "Soviet", 10), (2, "Americans", 12)] {
            let mut entity = GameEntity::test_default(id, "MTNK", owner, rx, 10);
            entity.set_owner_for_test(sim.interner.intern(owner));
            entity.set_type_ref_for_test(sim.interner.intern("MTNK"));
            sim.substrate.entities.insert(entity);
        }
        (sim, rules)
    }

    fn revealed(
        interner: &crate::sim::intern::StringInterner,
        fog: &FogState,
        house: &str,
        rx: u16,
        ry: u16,
    ) -> bool {
        fog.is_cell_revealed(interner.get(house).unwrap(), rx, ry)
    }

    #[test]
    fn a_shot_from_shroud_reveals_the_firer_to_its_human_victim() {
        let (mut sim, rules) = world();
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            1,
            TargetKind::Entity(2),
            true,
            FireDisclosurePath::Shot,
        );
        assert!(revealed(&sim.interner, &sim.fog, "Americans", 10, 10));
        assert!(
            revealed(&sim.interner, &sim.fog, "Americans", 10, 13),
            "radius 3"
        );
        assert!(!revealed(&sim.interner, &sim.fog, "Americans", 10, 14));
        assert!(
            !revealed(&sim.interner, &sim.fog, "Soviet", 10, 10),
            "the firer's map is untouched"
        );
    }

    fn campaign_world(ally_reveal: bool) -> (Simulation, RuleSet) {
        let (mut sim, mut rules) = world();
        rules.general.ally_reveal = ally_reveal;
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Campaign);
        let americans = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(americans));
        let alliance = sim.interner.intern("Alliance");
        let mut house = HouseState::new(alliance, 0, None, false, 0, 10);
        house.set_player_control_for_test(true);
        sim.houses.register(house);
        sim.house_alliances_mut_for_test()
            .insert("ALLIANCE".into(), ["AMERICANS".to_string()].into());
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .set_owner_for_test(alliance);
        (sim, rules)
    }

    #[test]
    fn a_shot_at_a_player_controlled_ally_reveals_the_firer_on_the_players_map() {
        for path in [FireDisclosurePath::Shot, FireDisclosurePath::Spawner] {
            let (mut sim, rules) = campaign_world(true);
            reveal_on_fire(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &mut sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                &rules,
                1,
                TargetKind::Entity(2),
                true,
                path,
            );
            assert!(
                revealed(&sim.interner, &sim.fog, "Americans", 10, 10),
                "AllyReveal=yes"
            );

            let (mut sim, rules) = campaign_world(false);
            reveal_on_fire(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &mut sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                &rules,
                1,
                TargetKind::Entity(2),
                true,
                path,
            );
            assert!(
                !revealed(&sim.interner, &sim.fog, "Americans", 10, 10),
                "AllyReveal=no"
            );
        }
    }

    #[test]
    fn fire_disclosure_under_a_gap_remaps_previously_explored_ground() {
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("Hills.mmx")
        else {
            return;
        };
        let rules = retail.rules;
        let mut sim = Simulation::with_seed(0x143);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        sim.fog.set_width_for_test(32);
        sim.fog.set_height_for_test(32);
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        for (index, name, human) in [(0, "Americans", true), (1, "French", false)] {
            let owner = sim.interner.intern(name);
            sim.houses.register(HouseState::new(
                owner,
                index,
                Some(owner),
                human,
                10_000,
                10,
            ));
        }
        let viewer = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(viewer));
        let firer = sim
            .spawn_object("GTGCAN", "French", 20, 10, 0, &rules)
            .unwrap();
        let target = sim
            .spawn_object("E1", "Americans", 10, 13, 0, &rules)
            .unwrap();
        assert!(crate::sim::world::map_cell_in_bounds(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            (10, 13)
        ));
        sim.spawn_object("GAPOWR", "French", 24, 16, 0, &rules)
            .unwrap();
        let scout = sim
            .spawn_object("AMCV", "Americans", 18, 10, 0, &rules)
            .unwrap();
        let context = crate::sim::world::UninitContext::new(&rules);
        crate::sim::world::update_object_sight_with_context(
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
            scout,
            0,
            None,
            context,
        );
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            sim.entities().get(firer).unwrap(),
            sim.resolved_terrain.as_ref(),
        );
        let cell = ((coord.x / 256) as u16, (coord.y / 256) as u16);
        let index = usize::from(cell.1) * 32 + usize::from(cell.0);
        assert!(sim.fog.is_cell_revealed(viewer, cell.0, cell.1));
        sim.uninit_with_rules(scout, &rules);
        let gap = sim
            .spawn_object("GAGAP", "French", 20, 14, 0, &rules)
            .unwrap();
        crate::sim::power_system::tick_power_states(
            &mut sim.power_states,
            &mut sim.substrate.entities,
            &rules,
            &sim.interner,
            sim.session.binary_frame(),
        );
        sim.visit_building_operational(gap, &rules, None, &mut FrameEffects::default());
        assert!(!sim.fog.is_cell_revealed(viewer, cell.0, cell.1));
        assert_eq!(
            sim.fog.by_owner()[&viewer].ground_flags_raw()[index] & 0x18,
            0
        );
        assert!(!sim.fog.by_owner()[&viewer].shroud_knowledge_raw()[index].pending());
        let rng = crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);

        let enabled = rules.weapon("GrandCannonWeapon").unwrap().reveal_on_fire;
        assert!(enabled);
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            firer,
            TargetKind::Entity(target),
            enabled,
            FireDisclosurePath::Shot,
        );

        assert!(sim.fog.is_cell_revealed(viewer, cell.0, cell.1));
        assert_eq!(
            sim.fog.by_owner()[&viewer].ground_flags_raw()[index] & 0x18,
            0x18
        );
        assert!(sim.fog.by_owner()[&viewer].shroud_knowledge_raw()[index].pending());
        assert_eq!(
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
            rng
        );
    }

    #[test]
    fn no_reveal_for_a_computer_victim_or_cell_target() {
        let (mut sim, rules) = world();
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            2,
            TargetKind::Entity(1),
            true,
            FireDisclosurePath::Shot,
        );
        assert!(
            !revealed(&sim.interner, &sim.fog, "Soviet", 12, 10),
            "a computer victim"
        );

        let (mut sim, rules) = world();
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            1,
            TargetKind::Cell(12, 10),
            true,
            FireDisclosurePath::Shot,
        );
        assert!(
            !revealed(&sim.interner, &sim.fog, "Americans", 10, 10),
            "a cell target"
        );
    }

    #[test]
    fn a_mapped_but_undiscovered_firer_reveals_its_surroundings_under_local_discovery_policy() {
        let local_discovery = RulePolicy::stock_multiplayer().with_uses_campaign_discovery(true);
        for (mode, policy, reveals) in [
            (
                ScenarioGameMode::Campaign,
                RulePolicy::stock_campaign(),
                true,
            ),
            (
                ScenarioGameMode::Skirmish,
                RulePolicy::stock_multiplayer(),
                false,
            ),
            (ScenarioGameMode::Skirmish, local_discovery, true),
            (ScenarioGameMode::Lan, local_discovery, false),
        ] {
            let (mut sim, rules) = world();
            let viewer = sim.interner.get("Americans").unwrap();
            sim.session.install_admission(mode, None, policy);
            sim.session.set_current_house_for_test(Some(viewer));
            crate::sim::vision::reveal_radius(&mut sim.fog, viewer, 10, 10, 1);
            assert!(!revealed(&sim.interner, &sim.fog, "Americans", 10, 12));
            reveal_on_fire(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &mut sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                &rules,
                1,
                TargetKind::Entity(2),
                true,
                FireDisclosurePath::Shot,
            );
            assert_eq!(
                revealed(&sim.interner, &sim.fog, "Americans", 10, 12),
                reveals,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn spawner_border_survives_disabled_leaf_but_shot_border_does_not() {
        for path in [FireDisclosurePath::Shot, FireDisclosurePath::Spawner] {
            let (mut sim, rules) = world();
            let viewer = sim.interner.get("Americans").unwrap();

            crate::sim::vision::reveal_radius(&mut sim.fog, viewer, 10, 12, 1);
            assert!(!revealed(&sim.interner, &sim.fog, "Americans", 10, 10));
            assert_eq!(
                sim.fog.by_owner()[&viewer]
                    .map_cell_edge_cache_for_test((10, 11))
                    .0[0],
                -2
            );
            reveal_on_fire(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &mut sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                &rules,
                1,
                TargetKind::Entity(2),
                false,
                path,
            );
            assert!(
                !revealed(&sim.interner, &sim.fog, "Americans", 10, 10),
                "disabled leaf"
            );
            let frame = sim.fog.by_owner()[&viewer]
                .map_cell_edge_cache_for_test((10, 11))
                .0[0];
            assert_eq!(frame != -2, path == FireDisclosurePath::Spawner);
        }
    }

    #[test]
    fn spawner_computer_victim_still_refreshes_the_current_clients_border() {
        let (mut sim, rules) = world();
        let viewer = sim.interner.get("Americans").unwrap();
        let computer = sim.interner.get("Soviet").unwrap();
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .set_owner_for_test(computer);
        crate::sim::vision::reveal_radius(&mut sim.fog, viewer, 10, 12, 1);
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            1,
            TargetKind::Entity(2),
            true,
            FireDisclosurePath::Spawner,
        );
        assert!(
            !revealed(&sim.interner, &sim.fog, "Americans", 10, 10),
            "no human victim leaf"
        );
        assert_ne!(
            sim.fog.by_owner()[&viewer]
                .map_cell_edge_cache_for_test((10, 11))
                .0[0],
            -2
        );
        assert!(
            !sim.fog.by_owner().contains_key(&computer),
            "no computer client projection"
        );
    }

    #[test]
    fn terrain_object_target_keeps_the_spawner_border_without_a_victim_house() {
        let (mut sim, rules) = world();
        let viewer = sim.interner.get("Americans").unwrap();
        let tree = sim.interner.intern("TREE01");
        let ini = crate::rules::ini_parser::IniFile::from_str("[TREE01]\nStrength=100\n");
        let ty = crate::rules::terrain_object_type::TerrainObjectType::from_ini_section(
            "TREE01",
            ini.section("TREE01").unwrap(),
        );
        sim.terrain_objects.objects_mut_for_test().insert(
            3,
            crate::sim::terrain_object::TerrainObjectState::new(
                3,
                tree,
                (12, 10),
                &ty,
                false,
                None,
            ),
        );
        crate::sim::vision::reveal_radius(&mut sim.fog, viewer, 10, 12, 1);
        reveal_on_fire(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.discovery_follow_ups,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            1,
            TargetKind::Entity(3),
            true,
            FireDisclosurePath::Spawner,
        );
        assert!(!revealed(&sim.interner, &sim.fog, "Americans", 10, 10));
        assert_ne!(
            sim.fog.by_owner()[&viewer]
                .map_cell_edge_cache_for_test((10, 11))
                .0[0],
            -2
        );
    }

    #[test]
    fn mapped_source_and_owned_aircraft_skip_the_complete_spawner_tail() {
        for aircraft in [false, true] {
            let (mut sim, rules) = world();
            let viewer = sim.interner.get("Americans").unwrap();
            let cell = if aircraft { (10, 11) } else { (10, 10) };

            sim.fog
                .by_owner_mut_for_test()
                .get_or_insert_with(viewer, || crate::sim::vision::OwnerVisibility::new(32, 32))
                .mark_visible(cell.0, cell.1);
            if aircraft {
                let firer = sim.substrate.entities.get_mut(1).unwrap();
                firer.set_owner_for_test(viewer);
                firer.set_category_for_test(EntityCategory::Aircraft);
            }
            reveal_on_fire(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &mut sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                &rules,
                1,
                TargetKind::Entity(2),
                true,
                FireDisclosurePath::Spawner,
            );
            assert_eq!(
                sim.fog.by_owner()[&viewer]
                    .map_cell_edge_cache_for_test(cell)
                    .0[0],
                -2
            );
        }
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "fire_once_tests.rs"]
mod fire_once_tests;

fn infantry_fire_action(
    sequences: Option<&SequenceSet>,
    weapon_index: i32,
    is_prone: bool,
    deploying: bool,
) -> i32 {
    if deploying {
        return 29;
    }
    let has = |action| {
        sequences
            .and_then(|set| set.infantry_action(action))
            .is_some_and(|record| record.frames_per_facing != 0)
    };
    if weapon_index != 0 {
        if is_prone && has(41) {
            return 41;
        }
        if has(40) {
            return 40;
        }
    }
    if is_prone { 8 } else { 4 }
}

fn infantry_fire_frame(
    obj: &ObjectType,
    sequences: Option<&SequenceSet>,
    weapon_index: i32,
    is_prone: bool,
) -> i32 {
    let mut frame = if is_prone {
        obj.fire_prone_frame
    } else {
        obj.fire_up_frame
    };
    if weapon_index != 0 {
        let action = if is_prone { 41 } else { 40 };
        if sequences
            .and_then(|set| set.infantry_action(action))
            .is_some_and(|record| record.frames_per_facing != 0)
        {
            frame = if is_prone {
                obj.secondary_prone_frame
            } else {
                obj.secondary_fire_frame
            };
        }
    }
    frame
}

pub(crate) fn estimated_damage_on(
    entity_store: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    attacker_id: u64,
    target_id: u64,
    weapon: &crate::rules::weapon_type::WeaponType,
) -> i32 {
    use crate::rules::object_type::Ability;
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
    let entities = entity_store;
    let (Some(attacker), Some(target)) = (entities.get(attacker_id), entities.get(target_id))
    else {
        return 0;
    };
    let Some(attacker_obj) = interner.object_type(attacker.type_ref(), rules) else {
        return 0;
    };
    let target_obj = interner.object_type(target.type_ref(), rules);

    let house_type_armor = houses.get(&target.owner()).map_or(1.0, |house| {
        rules.country_armor_mult_for_type(interner.resolve(house.house_type_id()), attacker_obj)
    });
    let rank_firepower = super::veterancy::has_weapon_ability(
        attacker.veterancy.rank_kind(),
        attacker_obj,
        Ability::Firepower,
    )
    .then(|| NativeF64Bits::from_bits(rules.general.veteran_combat.to_bits()));
    let rank_armor = target_obj
        .is_some_and(|object| {
            super::veterancy::has_weapon_ability(
                target.veterancy.rank_kind(),
                object,
                Ability::Stronger,
            )
        })
        .then(|| NativeF64Bits::from_bits(rules.general.veteran_armor.to_bits()));
    let warhead = rules.weapon_warhead(weapon);
    damage::estimate::estimated_damage(&damage::estimate::EstimateInputs {
        damage: weapon.damage,
        zeroed: weapon.is_sonic || weapon.use_fire_particles,
        stages: damage::attacker::FireDamageStages {
            house_firepower: houses
                .get(&attacker.owner())
                .map_or(NativeF64Bits::ONE, |house| house.firepower_bias()),
            unit_firepower: attacker.firepower_multiplier(),
            rank_firepower,
            occupied: None,
            bunkered: None,
            open_topped: None,
            ae_firepower: attacker.phobos_firepower_multiplier(),
        },
        divisors: damage::DefenceDivisors {
            house_type_armor: NativeF32Bits::from_bits(house_type_armor.to_bits()),
            unit_armor: attacker.armor_multiplier(),

            ae_armor: target.phobos_armor_multiplier(),
            rank_armor,
        },
        warhead: warhead.map(|warhead| damage::kernel::DamageWarhead {
            cell_spread: warhead.cell_spread_f64,
            percent_at_max: warhead.percent_at_max_f64,
            armor_multiplier: warhead
                .interaction(
                    target_obj.map_or(crate::rules::armor::ArmorId::NONE, |object| {
                        object.armor_id()
                    }),
                )
                .multiplier(),
        }),
        scenario_no_damage: session.no_damage(),
        max_damage: rules.combat_damage.max_damage,
    })
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "welding_native_tests.rs"]
mod welding_native_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
mod ares_heal_drop_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn ares_healer_keeps_any_damaged_techno_target() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=MEDIC\n[AircraftTypes]\n[BuildingTypes]\n\
             [VehicleTypes]\n0=MTNK\n\n\
             [MEDIC]\nStrength=125\nPrimary=Mend\n\n\
             [MTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             Strength=300\nArmor=heavy\nSpeed=6\nSight=10\n\n\
             [Mend]\nDamage=-50\nROF=50\nRange=6\nWarhead=AP\n\n\
             [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
        ))
        .expect("healer rules parse");
        let mut world = Simulation::new();
        crate::sim::world::intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        let tank = world
            .spawn_object("MTNK", "Americans", 5, 5, 0, &rules)
            .expect("a vehicle target");
        let mend = rules.weapon("Mend");
        let drops = |world: &Simulation| {
            heal_weapon_drops_target(
                &world.substrate.entities,
                &world.interner,
                &rules,
                mend,
                TargetKind::Entity(tank),
                EntityCategory::Infantry,
            )
        };
        let health = |world: &mut Simulation, value| {
            world
                .substrate
                .entities
                .get_mut(tank)
                .unwrap()
                .health
                .set_for_test(value)
        };
        health(&mut world, 100);
        assert!(!drops(&world), "a damaged vehicle stays the target");
        health(&mut world, 300);
        assert!(drops(&world), "a healthy one goes");
    }
}
