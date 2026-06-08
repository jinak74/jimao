use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::spawn_combat_explosion_anim;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::publish_global_lighting;
use crate::sim::mission::MissionType;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileNukeImpact;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::launch_nuke_payload_at_cell;
use crate::sim::world::{SimSoundEvent, Simulation};

pub(crate) fn impact(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    impact: ProjectileNukeImpact,
) {
    let Some(location) = projectiles
        .get(impact.projectile_id())
        .map(|bullet| bullet.position())
    else {
        return;
    };
    let frame = session.binary_frame() as i32;
    let cell = |leptons: i32| (leptons / 256) as i16 as u16;
    let radar = RadarEventRequest::new(
        RadarEventType::ImpactSilent,
        cell(location.x),
        cell(location.y),
    );

    if rules.ares_form()
        && let Some(ball) = impact.ares()
    {
        if ball.radar {
            sounds.emit(SimSoundEvent::RadarEvent { radar });
        }
        if let Some(duration) = ball.flash {
            session.lighting_mut().start_nuke_flash_for(frame, duration);

            {
                let light = ball
                    .nuke_sw
                    .and_then(|sw| rules.super_weapon_metadata(interner.resolve(sw)))
                    .map(|metadata| metadata.launch().lighting());
                session.lighting_mut().select_ares(
                    crate::sim::scenario_session::ScenarioLightingProfile::Nuke,
                    light,
                );
            }
            publish_global_lighting(
                &*session,
                &mut *lighting_sources,
                lightning_storm,
                psychic_dominator,
                crate::sim::light_sources::PaletteUpdate::from_scenario(session.lighting()),
            );
        }
        let anim = projectiles
            .get(impact.projectile_id())
            .and_then(|bullet| interner.warhead_type(bullet.payload().warhead, rules))
            .and_then(|warhead| warhead.ares_rules())
            .and_then(|ares| ares.combat().pre_impact_anim())
            .map(str::to_owned);
        if let Some(anim) = anim.filter(|_| impact.waits()) {
            let anim = interner.intern(&anim);
            await_impact_anim(
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                &*session,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                houses,
                effect_anims,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                impact,
                anim,
                location,
            );
        }
        return;
    }
    session.lighting_mut().start_nuke_flash(frame);

    publish_global_lighting(
        &*session,
        &mut *lighting_sources,
        lightning_storm,
        psychic_dominator,
        crate::sim::light_sources::PaletteUpdate::from_scenario(session.lighting()),
    );
    sounds.emit(SimSoundEvent::RadarEvent { radar });
    if !impact.waits() {
        return;
    }
    let nuke_ball = interner.intern(crate::rules::effect_asset_catalog::NUKE_BALL_ANIM);
    await_impact_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        &*session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        impact,
        nuke_ball,
        location,
    );
}

fn await_impact_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    impact: ProjectileNukeImpact,
    nuke_ball: InternedId,
    location: crate::sim::projectile::ProjectileCoord,
) {
    let fx = crate::sim::combat::detonation_anim::placed_effect(nuke_ball, location);
    let anim = spawn_combat_explosion_anim(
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
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        fx.shp_name,
        fx.rx,
        fx.ry,
        fx.sub_x,
        fx.sub_y,
        fx.z,
        fx.world_z,
    );
    projectiles.await_anim(impact.projectile_id(), anim);
}

pub(crate) fn ares_nuke_ball(
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    warhead: InternedId,
    nuke_sw: Option<InternedId>,
) -> crate::sim::projectile::AresNukeBall {
    let warhead = interner.warhead_type(warhead, rules);
    let combat = warhead
        .and_then(|warhead| warhead.ares_rules())
        .map(|ares| ares.combat());
    let nuke_maker = warhead.is_some_and(|warhead| warhead.nuke_maker);
    let metadata = nuke_sw
        .filter(|_| !nuke_maker)
        .and_then(|sw| rules.super_weapon_metadata(interner.resolve(sw)));
    let sw_bullet = metadata.is_some();
    let (allow_flash, flash_default) = match metadata {
        Some(metadata) => (metadata.launch().lighting().enabled(), 30),
        None => (true, 0),
    };
    let duration = combat
        .and_then(|combat| combat.nuke_flash_duration())
        .unwrap_or(flash_default);
    crate::sim::projectile::AresNukeBall {
        sw_bullet,
        radar: metadata.is_some_and(|metadata| metadata.launch().radar_event()),
        flash: (allow_flash && duration > 0).then_some(duration),
        pre_impact_anim: combat.is_some_and(|combat| combat.pre_impact_anim().is_some()),
        nuke_sw: nuke_sw.filter(|_| sw_bullet),
    }
}

pub(crate) fn nuke_ball_type(rules: &RuleSet) -> bool {
    rules
        .anim_type_names
        .contains(crate::rules::effect_asset_catalog::NUKE_BALL_ANIM)
}

pub(super) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> bool {
    if !super::is_charged(&sim.super_weapons, owner, sw_type_id) {
        return false;
    }
    let one_time = sim
        .super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&sw_type_id))
        .is_some_and(|instance| instance.is_active && instance.one_time);
    let strike = if one_time {

        let strike = launch_nuke_payload_at_cell(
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
            rules,
            (cell.0 as i16, cell.1 as i16),
            None,
            Some(owner),
        );

        sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::empty());
        strike
    } else {
        launch_from_silo(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.super_weapons,
            sim.session.binary_frame(),
            rules,
            owner,
            sw_type_id,
            sw,
            cell,
        )
    };
    if let Some(coordinate) = strike {
        let activation = Some(SimSoundEvent::SuperWeaponActivation {
            sw_type: sw_type_id,
            world: coordinate.into(),
        });
        let siren = rules
            .general
            .dig_sound
            .as_deref()
            .map(|sound_id| SimSoundEvent::VocAtCoord {
                sound_id: rules.sound_name(sound_id),
                coordinate,
                flags: 0,
            });

        let cues = if one_time {
            [activation, siren]
        } else {
            [siren, activation]
        };
        sim.sound_events.emit_all(cues.into_iter().flatten());
    }

    if strike.is_some() || !one_time {
        sim.sound_events.emit(SimSoundEvent::NuclearLaunchFinished {
            owner,
            sw_type: sw_type_id,
        });
    }
    if let Some(coordinate) = strike {
        sim.sound_events.emit(SimSoundEvent::SuperWeaponLaunched {
            owner,
            sw_type: sw_type_id,
            world: coordinate.into(),
        });
    }
    sim.houses.request_house_tech_tree_recheck(owner);
    strike.is_some()
}

fn launch_from_silo(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> Option<DriveCoord> {
    let index = rules.super_weapon_index(&sw.id)?;
    let fires = |object: &ObjectType| {
        object.nuke_silo
            && [&object.super_weapon, &object.super_weapon2]
                .into_iter()
                .any(|name| {
                    name.as_deref()
                        .and_then(|name| rules.super_weapon_index(name))
                        == Some(index)
                })
    };
    let ids = rules.type_array_ids(ObjectCategory::Building);
    let (silo_type, silo_object) = (0..ids.len())
        .find_map(|slot| {
            rules
                .building_type_at(slot as i32)
                .filter(|object| fires(object))
                .map(|object| (slot, object))
        })
        .and_then(|(slot, object)| Some((interner.get(&ids[slot])?, object)))?;

    let per_building = silo_object.super_weapon_per_building;
    let silo = if per_building {
        find_charged_silo(
            &substrate.entities,
            &*houses,
            super_weapons,
            binary_frame,
            owner,
            sw_type_id,
            silo_type,
        )
        .or_else(|| find_idle_silo(&substrate.entities, &*houses, owner, silo_type))
        .or_else(|| find_building_of_type(&substrate.entities, &*houses, owner, silo_type))
    } else {
        find_building_of_type(&substrate.entities, &*houses, owner, silo_type)
    }?;
    crate::sim::world::queue_and_commence(
        substrate,
        interner,
        &*houses,
        terrain,
        binary_frame,
        silo,
        MissionType::Missile,
        rules,
    );
    if let Some(house) = houses.get_mut(&owner) {
        house.set_nuke_target(cell);
    }
    if let Some(entity) = substrate.entities.get_mut(silo) {
        entity
            .mission_leaf
            .set_building_firing_super_weapon(sw.kind.native_index());
        if per_building {
            entity.mission_leaf.set_building_own_nuke_target(cell);
        }
    }

    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    Some(crate::sim::movement::target_cell_coord(
        cell.0,
        cell.1,
        cells.as_ref(),
    ))
}

fn find_building_of_type(
    entities: &EntityStore,
    houses: &Houses,
    owner: InternedId,
    type_id: InternedId,
) -> Option<u64> {
    let house = houses.get(&owner)?;
    if house
        .tracking()
        .owned_count(EntityCategory::Structure, type_id)
        <= 0
    {
        return None;
    }
    house
        .base_projection()
        .buildings()
        .iter()
        .copied()
        .find(|&id| {
            entities.get(id).is_some_and(|building| {
                !building.lifecycle.in_limbo() && building.type_ref() == type_id
            })
        })
}

pub(super) fn find_charged_silo(
    entities: &EntityStore,
    houses: &Houses,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    owner: InternedId,
    sw_type: InternedId,
    type_id: InternedId,
) -> Option<u64> {
    let instance = super_weapons.get(&owner)?.get(&sw_type)?;
    let idle = |id: u64| {
        entities.get(id).is_some_and(|building| {
            !building.lifecycle.in_limbo()
                && building.type_ref() == type_id
                && building.mission.current().known() != Some(MissionType::Missile)
        })
    };
    if let Some(holder) = instance.charge_owner()
        && idle(holder)
    {
        return Some(holder);
    }
    let frame = binary_frame as i32;
    houses
        .get(&owner)?
        .base_projection()
        .buildings()
        .iter()
        .copied()
        .filter(|&id| idle(id))
        .min_by_key(|&id| {
            (
                instance
                    .building_charge_remaining(id, frame)
                    .unwrap_or(i32::MAX),
                id,
            )
        })
}

pub(super) fn find_idle_silo(
    entities: &EntityStore,
    houses: &Houses,
    owner: InternedId,
    type_id: InternedId,
) -> Option<u64> {
    let house = houses.get(&owner)?;
    house
        .base_projection()
        .buildings()
        .iter()
        .copied()
        .find(|&id| {
            entities.get(id).is_some_and(|building| {
                !building.lifecycle.in_limbo()
                    && building.type_ref() == type_id
                    && building.mission.current().known() != Some(MissionType::Missile)
            })
        })
}

pub(crate) fn ares_payload_hit<'r>(
    rules: &'r RuleSet,
    sw: &SuperWeaponType,
) -> Option<(
    &'r crate::rules::weapon_type::WeaponType,
    Option<&'r crate::rules::warhead_type::WarheadType>,
    i32,
)> {
    let launch = rules.super_weapon_metadata(&sw.id)?.launch();
    let payload = rules.weapon(launch.nuke().payload.as_deref()?)?;
    let warhead = launch
        .warhead()
        .flatten()
        .or(payload.warhead.as_deref())
        .and_then(|name| rules.warhead(name));
    let damage = launch
        .damage()
        .filter(|&damage| damage >= 0)
        .unwrap_or(payload.damage);
    Some((payload, warhead, damage))
}

pub(super) fn ares_launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> bool {
    if !super::is_charged(&sim.super_weapons, owner, sw_type_id) {
        return false;
    }
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return false;
    };
    let nuke = metadata.launch().nuke();
    let [x, y, z] = super::deck_coords(sim.resolved_terrain.as_ref(), cell);
    let target = crate::sim::components::DriveCoord { x, y, z };
    let one_time_grant = sim
        .super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&sw_type_id))
        .is_some_and(|instance| instance.is_active && instance.one_time);
    let mut fired = false;
    if !one_time_grant && nuke.silo_launch {
        let range = metadata.targeting().range();
        let silo = super::targeting::launch_sites(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.power_states,
            &sim.super_weapons,
            rules,
            owner,
            sw,
        )
        .into_iter()
        .find(|(id, site)| {
            sim.substrate
                .entities
                .get(*id)
                .and_then(|building| sim.object_type(building.type_ref(), rules))
                .is_some_and(|object| object.nuke_silo)
                && site.admits((i32::from(cell.0), i32::from(cell.1)), range)
        })
        .map(|(id, _)| id);
        if let (Some(silo), Some(index)) = (silo, rules.super_weapon_index(&sw.id)) {
            if let Some(entity) = sim.substrate.entities.get_mut(silo) {
                entity
                    .mission_leaf
                    .set_building_firing_super_weapon(index as i32);
            }
            crate::sim::world::queue_and_commence(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                silo,
                MissionType::Missile,
                rules,
            );
            if let Some(house) = sim.houses.get_mut(&owner) {
                house.set_nuke_target(cell);
            }
            fired = true;
        }
    }
    if !fired && let Some((weapon, warhead, damage)) = ares_payload_hit(rules, sw) {
        fired = drop_payload(sim, rules, owner, sw_type_id, weapon, warhead, damage, cell);
    }
    if !fired {
        return false;
    }
    if metadata.launch().radar_event() {
        sim.sound_events.emit(SimSoundEvent::AresAlliedRadarEvent {
            owner,
            radar: RadarEventRequest::new(RadarEventType::ImpactSilent, cell.0, cell.1),
        });
    }
    let sound = match &sw.presentation.activation_sound {
        Some(sound) => sound.as_deref(),
        None => rules.general.dig_sound.as_deref(),
    };
    if let Some(sound_id) = sound {
        sim.sound_events.emit(SimSoundEvent::VocAtCoord {
            sound_id: rules.sound_name(sound_id),
            coordinate: target,
            flags: 0,
        });
    }
    sim.houses.request_house_tech_tree_recheck(owner);
    true
}

fn drop_payload(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    weapon: &crate::rules::weapon_type::WeaponType,
    warhead: Option<&crate::rules::warhead_type::WarheadType>,
    damage: i32,
    cell: (u16, u16),
) -> bool {
    use crate::sim::projectile::{ProjectileCoord, ProjectilePayload, ProjectileTarget};
    let Some(projectile) = weapon
        .projectile
        .as_deref()
        .and_then(|name| rules.projectile(name))
    else {

        return false;
    };
    let Some(warhead) = warhead else {

        return false;
    };
    let target = ProjectileTarget::looked_up_cell(sim.resolved_terrain.as_ref(), cell.0, cell.1);
    let payload = ProjectilePayload::new(
        damage,
        sim.interner.intern(&warhead.id),
        Some(sim.interner.intern(&projectile.id)),
        weapon.bright,
    )
    .with_installed_weapon(Some(sim.interner.intern(&weapon.id)));
    let bullet_id = sim.substrate.allocate_stable_id();
    let native_id = next_native_runtime_id(&mut sim.native_unique_ids);
    if let Some(psi_warning) = rules
        .super_weapon_metadata(sim.interner.resolve(sw_type_id))
        .and_then(|metadata| metadata.launch().nuke().psi_warning.clone())
    {

        let at = crate::sim::projectile::cell_ground_coord(
            sim.resolved_terrain.as_ref(),
            cell.0,
            cell.1,
        );
        sim.spawn_bullet_warning(
            rules,
            &psi_warning,
            crate::sim::anim_class::AnimWorldCoord {
                x: at.x,
                y: at.y,
                z: at.z,
            },
            bullet_id,
            owner,
        );
    }
    let [x, y, z] = super::deck_coords(sim.resolved_terrain.as_ref(), cell);
    let (origin, velocity) = if projectile.vertical {
        (
            ProjectileCoord::new(x, y, z.wrapping_add(20000)),
            crate::sim::projectile::ProjectileVelocity::new(0, 0, -100),
        )
    } else {
        (
            ProjectileCoord::new(x, y, z),
            crate::sim::projectile::ProjectileVelocity::new(0, 100, 0),
        )
    };
    let Some(bullet) = crate::sim::combat::FiredBullet::launched(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        rules,
        native_id,
        crate::sim::combat::RAD_NO_ATTACKER,
        target,
        payload,
        weapon.speed,
        origin,
        velocity,
    ) else {
        return false;
    };

    let bullet = bullet.with_ares_nuke_sw(Some(sw_type_id));
    crate::sim::combat::admit_fired_bullet(sim, rules, weapon, bullet_id, bullet);
    true
}
