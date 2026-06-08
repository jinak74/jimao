mod aircraft_guard;
mod building_missile;
mod building_missions;
mod building_retaliation;
mod common_body;
mod foot_patrol;
pub(crate) use building_missions::AresPrismForwarding;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use building_missions::PendingBuildingFire;
pub(crate) use building_missions::PrismSupport;
pub(crate) use building_missions::queue_and_commence;
pub use building_missions::{BuildingDelayedFire, DelayedFire};
#[cfg(test)]
pub(crate) use common_body::BracketReach;
pub(crate) use common_body::ai_alive;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::allied_target_drop_step;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::behind_indicator_step;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::berserk_step;
use common_body::clear_passive_target_off_mission;
use common_body::drop_airborne_target_step;
use common_body::drop_unsensed_cloaked_target_step;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::healer_target_drop_step;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::house_self_heal_step;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::illegal_target_drop_step;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::iron_tint_step;
use common_body::mission_counter_step;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::self_heal_step;
use common_body::target_reach_step;
use common_body::techno_after_acquisition;
use common_body::techno_common_post;
use common_body::techno_common_steps;
use common_body::unit_techno_bracket;
pub(super) use common_body::{
    allied_target_drops, behind_indicator_cell, behind_indicator_coord, combat_damage_heals,
    house_heal_frame, house_heals, illegal_target_drop_frame, off_mission_clear_drops, stage_step,
    target_reach_asks,
};
pub(crate) use foot_patrol::PatrolPost;
mod mission_handlers;
mod scan_batch;
mod target_scan;
pub(crate) use mission_handlers::dispatch_foot_mission;
pub(crate) use mission_handlers::enter_idle_mode;
pub(crate) use mission_handlers::foot_enter_idle_mode_selection;
pub(crate) use mission_handlers::techno_unlimbo_idle_mode;
#[cfg(any(test, feature = "test-support"))]
use mission_handlers::*;
pub(crate) use scan_batch::ScanBatch;
pub(crate) use target_scan::PassiveScan;
pub(crate) use target_scan::direct_greatest_threat;
pub(super) use target_scan::passive_block_acts;
pub(crate) use target_scan::passive_target_acquire;
pub(crate) use target_scan::scan as retaliate_and_scan;
pub(crate) use target_scan::{can_fire_at, weapon_at_index};

use target_scan::{can_acquire_target, passive_acquire_step};

use super::{FrameAdvanceError, techno_ai_cloak, turret_rotate_sound};
use super::{FrameEffects, ObjectKind, ObjectSubstrate, Simulation, bounce_terrain};
use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
#[cfg(test)]
use crate::sim::mission::MissionType;
use crate::sim::world::SimSoundEvent;

#[derive(Default)]
pub(crate) struct ObjectAiCtx<'a> {
    pub(crate) effects: super::FrameEffects<'a>,
    pub(crate) overlay_registry: Option<&'a OverlayTypeRegistry>,
}

impl ObjectAiCtx<'_> {

    pub(crate) fn reborrow(&mut self) -> ObjectAiCtx<'_> {
        ObjectAiCtx {
            effects: self.effects.reborrow(),
            overlay_registry: self.overlay_registry,
        }
    }
}

#[derive(Default)]
pub(super) struct ObjectAiOutcome {
    #[cfg(any(test, feature = "test-support"))]
    pub(super) visited: bool,
    pub(super) bridge_state_changed: bool,
    pub(super) destroyed_structure: bool,
    ownership_changed: bool,
    pub(super) landed: bool,
    pub(super) frame_error: Option<super::FrameAdvanceError>,
}

impl ObjectAiOutcome {
    pub(super) fn visited() -> Self {
        Self {
            #[cfg(any(test, feature = "test-support"))]
            visited: true,
            ..Default::default()
        }
    }

    pub(super) fn ownership_changed(&self) -> bool {
        self.ownership_changed
    }
}

impl Simulation {

    pub fn active_wave_id(&self, owner_id: u64) -> Option<u64> {
        self.active_wave_links.wave_of(owner_id)
    }
}

pub(crate) fn wave_update_context(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    wave: &crate::sim::wave::Wave,
    rules: &RuleSet,
) -> crate::sim::wave::WaveUpdateContext {
    use crate::sim::combat::TargetKind;
    use crate::sim::projectile::ProjectileCoord;
    let ares_weapon = if rules.ares() {
        ares_wave_weapon(interner, wave, rules)
    } else {
        None
    };

    let flh_index = |entity: &crate::sim::game_entity::GameEntity| {
        ares_weapon.map_or(0, |_| i32::from(entity.ares_wave_weapon_slot()))
    };

    let owner = wave.owner_id().and_then(|owner_id| entities.get(owner_id));

    let owner_position = owner.map(|entity| {
        let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
        ProjectileCoord::new(location.x, location.y, location.z)
    });
    let owner_current_target = owner.and_then(|entity| entity.attack_target.target());
    let owner_fire_coordinate = owner.and_then(|entity| {
        let object = interner.object_type(entity.type_ref(), rules)?;

        let burst_index = (entity.seldom.weapon_burst.index() & 1) as u8;
        Some(
            crate::sim::combat::fire_coord::fire_coordinate(
                entities,
                interner,
                terrain_objects,
                terrain,
                session.binary_frame(),
                rules,
                &crate::sim::combat::fire_coord::FireSource::of_entity(entity),
                object,
                flh_index(entity),
                burst_index,
                crate::rules::flh::Flh::default(),
            )
            .coord,
        )
    });

    let target_position = match wave.target_ref() {
        Some(target @ TargetKind::Entity(_)) => {
            crate::sim::movement::ground_pose::target_get_target_coords(
                target,
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
            )
            .map(|coords| ProjectileCoord::new(coords.x, coords.y, coords.z))
        }
        Some(TargetKind::Cell(rx, ry)) => Some(wave_cell_target_position(
            terrain,
            shared_cell_dummy,
            rx,
            ry,
        )),
        None => None,
    };
    let target_is_unit = match wave.target_ref() {
        Some(TargetKind::Entity(id)) => entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Unit),
        _ => false,
    };
    let ares = ares_weapon.map(|weapon| {
        use crate::rules::ares_weapon::WaveReverseTarget;
        let target_class = match wave.target_ref() {
            Some(TargetKind::Entity(id)) => {
                entities.get(id).map(|entity| match entity.category() {
                    EntityCategory::Unit => WaveReverseTarget::Vehicle,
                    EntityCategory::Aircraft => WaveReverseTarget::Aircraft,
                    EntityCategory::Structure => WaveReverseTarget::Building,
                    EntityCategory::Infantry => WaveReverseTarget::Infantry,
                })
            }
            _ => None,
        };
        let in_range = match (owner, wave.target_ref(), target_position) {
            (Some(entity), Some(target), Some(target_position)) => {
                if wave.wave_type() == 3 {
                    target_scan::can_fire_at(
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
                        entity.stable_id(),
                        target,
                        i32::from(entity.ares_wave_weapon_slot()),
                    )
                } else {

                    crate::sim::movement::ground_pose::target_get_coords(
                        TargetKind::Entity(entity.stable_id()),
                        entities,
                        voxel_anims,
                        terrain_objects,
                        terrain
                            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                            .as_ref(),
                    )
                    .is_some_and(|owner| {
                        let squared = [
                            owner.x - target_position.x,
                            owner.y - target_position.y,
                            owner.z - target_position.z,
                        ]
                        .map(|axis| i64::from(axis).pow(2))
                        .iter()
                        .sum::<i64>();
                        let range = i64::from(weapon.range_leptons);
                        range >= 0 && 2 * range * range >= squared
                    })
                }
            }
            _ => false,
        };
        crate::sim::wave::AresWaveTracking {
            in_range,
            reversed: weapon
                .ares_visuals
                .wave_reversed_against(target_class.unwrap_or(WaveReverseTarget::Other)),
        }
    });

    let magnetic_range_leptons = (rules.npatch_fixes() && wave.wave_type() == 3)
        .then(|| {
            let entity = owner?;
            let object = interner.object_type(entity.type_ref(), rules)?;
            crate::sim::combat::combat_weapon::get_weapon(
                entity, object, 0, entities, rules, interner,
            )
            .map(|weapon| weapon.range_leptons)
        })
        .flatten();
    crate::sim::wave::WaveUpdateContext {
        owner_position,
        owner_fire_coordinate,
        owner_current_target,
        target_position,
        target_is_unit,
        magnetic_range_leptons,
        ares,
    }
}

impl Simulation {

    pub fn ares_wave_weapon<'r>(
        &self,
        wave: &crate::sim::wave::Wave,
        rules: &'r RuleSet,
    ) -> Option<&'r crate::rules::weapon_type::WeaponType> {
        ares_wave_weapon(&self.interner, wave, rules)
    }
}

pub fn ares_wave_weapon<'r>(
    interner: &StringInterner,
    wave: &crate::sim::wave::Wave,
    rules: &'r RuleSet,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    rules.weapon(interner.resolve(wave.ares_weapon()?))
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn object_ai_stage(&mut self, rules: Option<&RuleSet>) {
        self.object_ai_stage_with(rules, &mut ObjectAiCtx::default());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn object_ai_post_movement_promote(&mut self, rules: &RuleSet) {
        let now = self.session.binary_frame();
        self.for_each_live_object(|sim, id| {
            if sim.substrate.anims.contains_key(id) {
                return;
            }
            let Some(entity) = sim.substrate.entities.get(id) else {
                return;
            };
            if entity.death.is_dying() {
                return;
            }
            if !matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            ) {
                return;
            }
            mission_host_promote(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                now,
                rules,
            );
            sim.substrate.aircraft_ammo_after_commence(id);
        });
    }
}

pub(crate) fn object_ai_post_movement_promote_one(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if entity.death.is_dying()
        || !matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        )
    {
        return;
    }
    mission_host_promote(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        binary_frame,
        rules,
    );
    substrate.aircraft_ammo_after_commence(id);
}

pub(crate) fn anim_bounce_update(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    body: &mut crate::sim::bounce::BounceState,
    rules: &RuleSet,
) -> crate::sim::bounce::BounceOutcome {
    let terrain = bounce_terrain::ResolvedBounceTerrain {
        occupancy,
        entities,
        interner,
        terrain: resolved_terrain,
        overlays,
        rules,
    };
    body.update(&terrain).unwrap_or_else(|error| {
        log::warn!("bouncing anim left the verified x87 domain: {error}");
        crate::sim::bounce::BounceOutcome::Stopped
    })
}

pub(crate) fn bounce_cell_is_water(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    coord: glam::IVec3,
    rules: &RuleSet,
) -> bool {
    use crate::sim::bounce::BounceTerrain;
    bounce_terrain::ResolvedBounceTerrain {
        occupancy,
        entities,
        interner,
        terrain,
        overlays,
        rules,
    }
    .is_water(coord)
}

impl Simulation {

    fn visit_logic_bullet(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {
        let mut outcome = ObjectAiOutcome::visited();

        if rules.ares() {
            update_alpha_shape(
                &self.substrate.entities,
                &self.substrate.anims,
                &self.substrate.voxel_anims,
                &self.substrate.particle_systems,
                &self.interner,
                &self.terrain_objects,
                &self.projectiles,
                self.resolved_terrain.as_ref(),
                &self.power_states,
                &mut self.alpha_shapes,
                self.session.binary_frame(),
                id,
                ObjectKind::Projectile,
                rules,
            );
        }

        if rules.ares()
            && let Some(bullet) = self.projectiles.get(id)
            && let Some(anim) = bullet.awaited_anim().filter(|_| bullet.awaiting_anim())
            && self
                .interner
                .warhead_type(bullet.payload().warhead, rules)
                .and_then(|warhead| warhead.ares_rules())
                .is_some_and(|ares| ares.combat().pre_impact_anim_moves())
            && let Some(at) = anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.resolved_terrain.as_ref(),
                anim,
            )
        {
            let target = crate::sim::projectile::ProjectileTarget::looked_up_cell(
                self.resolved_terrain.as_ref(),
                (at.x / 256) as u16,
                (at.y / 256) as u16,
            );
            self.projectiles.follow_awaited_anim(
                id,
                crate::sim::projectile::ProjectileCoord::new(at.x, at.y, at.z),
                target,
            );
        }
        let head = self
            .projectiles
            .begin_ai_visit(id)
            .expect("live Bullet has an AI prefix");

        let projectile_type = self
            .projectiles
            .get(id)
            .and_then(|projectile| projectile.payload().projectile_type())
            .and_then(|type_id| self.interner.projectile_type(type_id, rules));
        let trailer = projectile_type.and_then(|kind| {
            self.projectiles
                .trailer(&head, kind, self.session.binary_frame())
        });
        if let Some((name, position)) = trailer {
            spawn_named_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                name,
                crate::sim::anim_class::AnimWorldCoord {
                    x: position.x,
                    y: position.y,
                    z: position.z,
                },
                1,
                0x600,
                0,
            );
        }

        let projectile = self
            .projectiles
            .get(id)
            .expect("Bullet remains registered across its Trailer constructor");

        let source_is_jumpjet = self
            .substrate
            .entities
            .get(projectile.source_id())
            .is_some_and(|source| {
                self.object_type(source.type_ref(), rules)
                    .is_some_and(|kind| kind.jumpjet)
            });

        let target_is_aircraft = match projectile.target() {
            crate::sim::projectile::ProjectileTarget::Entity(target) => {
                self.substrate.entities.get(target).is_some_and(|entity| {
                    entity.category() == crate::map::entities::EntityCategory::Aircraft
                })
            }
            _ => false,
        };
        let binary_frame = self.session.binary_frame();
        let shared_cell_dummy =
            effective_shared_cell_dummy(self.resolved_terrain.as_ref(), &self.shared_cell_dummy);
        let terrain = self.resolved_terrain.as_ref();
        let overlay_grid = self.overlay_grid.as_ref();
        let occupancy = &self.substrate.occupancy;
        let entities = &self.substrate.entities;
        let interner = &self.interner;
        let house_alliances = &self.house_alliances;
        let collision_world = super::projectile_collision::ProjectileCollisionWorld {
            terrain,
            dummy: &shared_cell_dummy,
            occupancy,
            entities,
            terrain_objects: self.terrain_objects.objects(),
            interner,
            alliances: house_alliances,
            overlays: overlay_grid,
            rules,
            map_size: map_size_diamond(self.playfield_bounds(), self.playfield_size_height()),
            ares_firestorm: &self.ares_firestorm,
        };
        let nuke_ball_type = || crate::sim::superweapon::nuke::nuke_ball_type(rules);
        let ares_ball = |warhead, nuke_sw| {
            crate::sim::superweapon::nuke::ares_nuke_ball(rules, interner, warhead, nuke_sw)
        };
        let nuke = Some(crate::sim::projectile::NukeImpactContext::new(
            interner,
            &nuke_ball_type,
        ));
        let nuke = if rules.ares() {
            nuke.map(|nuke| nuke.with_ares(&ares_ball))
        } else {
            nuke
        };
        let result = self
            .projectiles
            .advance_after_head(
                head,
                binary_frame,
                |target, query| collision_world.target_coordinate(target, query),
                terrain,
                &shared_cell_dummy,
                rules.general.gravity,
                source_is_jumpjet,
                target_is_aircraft,
                rules.general.safety_altitude,
                projectile_type.is_some_and(|kind| kind.degenerates),
                |projectile, candidate, phase| {
                    collision_world.collide(projectile, candidate, phase)
                },
                nuke.as_ref(),
            )
            .expect("projectile remained present for its Logic slot");
        let terminal = !result.expired.is_empty() || !result.detonations.is_empty();
        if rules.ares() && result.ares_firestormed {
            ares_burn_flying_bullet(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                rules,
            );
        }

        for &impact in result.nuke_impacts() {
            crate::sim::superweapon::nuke::impact(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &mut self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.lighting_sources,
                &mut self.projectiles,
                &mut self.waves,
                &self.houses,
                &self.effect_anims,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.lightning_storm,
                &self.psychic_dominator,
                &mut self.alpha_shapes,
                rules,
                impact,
            );
        }
        outcome.bridge_state_changed |= self.commit_logic_projectile_detonations(
            rules,
            ctx.overlay_registry,
            &result.detonations,
            &mut ctx.effects,
        );
        if terminal {
            let retired = self.retire_non_entity_object(
                id,
                super::UninitContext::new(rules).with_effects(&mut ctx.effects),
            );
            debug_assert!(retired);
        }
        outcome
    }

    fn visit_logic_wave(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {

        if rules.ares()
            && let Some(request) = ares_wave_weapon(
                &self.interner,
                self.waves.get(id).expect("represented Wave"),
                rules,
            )
            .filter(|weapon| weapon.ambient_damage != 0)
            .and_then(|_| self.waves.ares_damage_request(id))
        {
            self.commit_logic_wave_damage_request(
                rules,
                ctx.overlay_registry,
                &request,
                &mut ctx.effects,
            );
            self.waves.return_damage_cells(request);
        }
        let context = wave_update_context(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.power_states,
            self.waves.get(id).expect("represented Wave"),
            rules,
        );

        let held_by_this_wave = rules
            .npatch_fixes()
            .then(|| {
                let wave = self.waves.get(id)?;
                let owner = wave.owner_id()?;
                self.substrate
                    .entities
                    .get(owner)
                    .and_then(|entity| entity.lift.target())
                    .map(|target| (owner, target))
            })
            .flatten();
        let beam_was_active = self
            .waves
            .get(id)
            .is_some_and(|wave| wave.active_geometry());
        let terrain = self.resolved_terrain.as_ref();
        let (request, result) = self
            .waves
            .advance_one(id, context, terrain)
            .expect("wave remained present for its Logic slot");

        let beam_gone = result.uninitialized
            || (beam_was_active
                && self
                    .waves
                    .get(id)
                    .is_some_and(|wave| !wave.active_geometry()));
        if beam_gone {
            if let Some((owner, target)) = held_by_this_wave
                && self
                    .substrate
                    .entities
                    .get(owner)
                    .is_some_and(|entity| entity.lift.target() == Some(target))
            {
                self.release_locomotor(owner, true, rules, ctx.overlay_registry, &mut ctx.effects);
            }
        }

        if result.uninitialized {
            self.active_wave_links.clear_wave(id);
        }
        if let Some(request) = request {
            self.commit_logic_wave_damage_request(
                rules,
                ctx.overlay_registry,
                &request,
                &mut ctx.effects,
            );
            self.waves.return_damage_cells(request);
        }
        if !result.alive {
            let retired = self.retire_non_entity_object(
                id,
                super::UninitContext::new(rules).with_effects(&mut ctx.effects),
            );
            debug_assert!(retired);
        }
        ObjectAiOutcome::visited()
    }

    pub(super) fn object_ai_visit_one_with_effects(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {
        let mut outcome = ObjectAiOutcome::visited();
        let kind = classify_object(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.smudge_grid.as_ref(),
            id,
        );

        let _area = {
            use crate::sim::frame_profile::{area, phase};
            match kind {
                Some(ObjectKind::Projectile | ObjectKind::Wave) => Some(area(phase::BULLETS)),
                Some(
                    ObjectKind::Anim
                    | ObjectKind::VoxelAnim
                    | ObjectKind::Spotlight
                    | ObjectKind::ParticleSystem,
                ) => Some(area(phase::EFFECTS)),
                _ => None,
            }
        };
        match kind {
            Some(ObjectKind::Entity) => {}
            Some(ObjectKind::Anim) => {
                match self.visit_anim(id, rules, ctx.overlay_registry, &mut ctx.effects) {
                    Ok(changed) => outcome.bridge_state_changed = changed,
                    Err(error) => {
                        outcome.frame_error = Some(super::FrameAdvanceError::new(
                            self.session.tick(),
                            self.session.binary_frame(),
                            id,
                            error.to_string(),
                        ))
                    }
                }
                return outcome;
            }
            Some(ObjectKind::Spotlight) => {
                self.visit_spotlight(
                    id,
                    rules,
                    super::UninitContext::new(rules).with_effects(&mut ctx.effects),
                );
                return outcome;
            }
            Some(ObjectKind::VoxelAnim) => {
                match self.visit_voxel_anim(id, rules, &mut ctx.effects) {
                    Ok(changed) => outcome.bridge_state_changed = changed,
                    Err(error) => {
                        outcome.frame_error = Some(super::FrameAdvanceError::new(
                            self.session.tick(),
                            self.session.binary_frame(),
                            id,
                            error.to_string(),
                        ))
                    }
                }
                return outcome;
            }
            Some(ObjectKind::ParticleSystem) => {
                crate::sim::particles::system_ai::tick_particle_system(
                    self,
                    rules,
                    id,
                    super::UninitContext::new(rules).with_effects(&mut ctx.effects),
                );
                return outcome;
            }
            Some(ObjectKind::Terrain) => {

                if rules.ares() {
                    update_alpha_shape(
                        &self.substrate.entities,
                        &self.substrate.anims,
                        &self.substrate.voxel_anims,
                        &self.substrate.particle_systems,
                        &self.interner,
                        &self.terrain_objects,
                        &self.projectiles,
                        self.resolved_terrain.as_ref(),
                        &self.power_states,
                        &mut self.alpha_shapes,
                        self.session.binary_frame(),
                        id,
                        ObjectKind::Terrain,
                        rules,
                    );
                }
                object_ai_sounds(
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.object_custom_sounds,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    id,
                    rules,
                    &mut ctx.effects,
                );
                if let Err(error) = crate::sim::terrain_spawn::tick_terrain_object_ai(
                    self,
                    id,
                    rules,
                    ctx.overlay_registry,
                ) {
                    outcome.frame_error = Some(super::FrameAdvanceError::new(
                        self.session.tick(),
                        self.session.binary_frame(),
                        id,
                        error.to_string(),
                    ));
                }
                return outcome;
            }
            Some(ObjectKind::Projectile) => return self.visit_logic_bullet(id, rules, ctx),
            Some(ObjectKind::Wave) => return self.visit_logic_wave(id, rules, ctx),

            Some(ObjectKind::Smudge | ObjectKind::Particle) | None => {
                return ObjectAiOutcome::default();
            }
        }

        self.visit_building_operational(id, rules, ctx.overlay_registry, &mut ctx.effects);

        #[cfg(feature = "phobos")]
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
            && let Some(receipt) = crate::sim::combat::world_receiver::apply_building_radiation(
                self,
                rules,
                id,
                ctx.overlay_registry,
                &mut ctx.effects,
            )
        {
            outcome.bridge_state_changed |= receipt.bridge_state_changed;
            outcome.destroyed_structure |= receipt.structure_destroyed;
        }

        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        {
            deactivated_unit_sparks(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                self.session.binary_frame(),
                id,
                rules,
            );

            if !self.quiet(id) {
                crate::sim::credit_income::drain_unit_ai_step(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.building_upgrade_art_names,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &self.houses,
                    &mut self.expiry_listeners,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &mut self.alpha_shapes,
                    id,
                    rules,
                );
            }
        }
        let Some((entity, quiet)) = self.substrate.entities.get_and_quiet(id) else {
            return ObjectAiOutcome::default();
        };

        if !entity.lifecycle.object_alive() {
            return outcome;
        }

        if entity.death.is_dying() {
            let sequence_set = self.interner.animation_sequence(entity.type_ref(), rules);
            let finished = crate::sim::animation::tick_dying_animation(
                self.substrate
                    .entities
                    .get_mut(id)
                    .expect("dying object remained present"),
                sequence_set,
                self.session.game_options(),
                self.session.binary_frame(),
            );
            if finished {
                self.uninit_with_context(
                    id,
                    super::UninitContext::new(rules).with_effects(&mut ctx.effects),
                );
            }
            return outcome;
        }

        if matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        ) && !quiet
            && entity.active_tube().is_some()
        {
            return outcome;
        }

        let category = entity.category();
        techno_ai_shell(self, id, category, quiet, rules, ctx, &mut outcome);
        outcome
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn object_ai_visit_one(
        &mut self,
        id: u64,
        rules: Option<&RuleSet>,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> bool {
        self.object_ai_visit_one_with_effects(
            id,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            ctx,
        )
        .visited
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn object_ai_stage_with(
        &mut self,
        rules: Option<&RuleSet>,
        ctx: &mut ObjectAiCtx<'_>,
    ) {
        let visited = self.object_ai_walk(cfg!(debug_assertions), rules, ctx);

        #[cfg(debug_assertions)]
        debug_assert_eq!(
            visited
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            visited.len(),
            "object_ai_stage visited one live object more than once",
        );

        #[cfg(not(debug_assertions))]
        let _ = visited;
    }

    #[cfg(any(test, feature = "test-support"))]
    fn object_ai_walk(
        &mut self,
        record: bool,
        rules: Option<&RuleSet>,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> Vec<u64> {
        let mut visited: Vec<u64> = Vec::new();
        self.for_each_live_object(|sim, id| {
            if sim.object_ai_visit_one(id, rules, ctx) && record {
                visited.push(id);
            }
        });
        visited
    }
}

impl crate::sim::world::ObjectSubstrate {

    fn aircraft_ammo_after_commence(&mut self, id: u64) {
        if let Some(ammo) = self
            .entities
            .get_mut_if(id, |entity| {
                entity.category() == EntityCategory::Aircraft && entity.mission.current().raw() != 1
            })
            .and_then(GameEntity::ammo_mut)
        {
            ammo.consume_release(false);
        }
    }
}

fn techno_ai_shell(
    sim: &mut Simulation,
    id: u64,
    category: EntityCategory,
    quiet: bool,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {

    if category == EntityCategory::Aircraft
        && let Some(entity) = sim.substrate.entities.get_mut(id)
    {
        crate::sim::aircraft::ai_head_latch_clear(entity);
    }

    let mut turret_rotate_sample = false;
    if category == EntityCategory::Structure {
        update_building_damage_fire(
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
        turret_rotate_sample = sample_building_turret_rotation(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            id,
            rules,
        );
    }

    let temporal_frozen =
        !quiet && sim.temporal_ai_prologue(id, rules, ctx, &mut outcome.bridge_state_changed);
    if temporal_frozen {
        return;
    }

    if category == EntityCategory::Unit
        && sim.unit_death_count(id, rules, ctx.overlay_registry, &mut ctx.effects)
    {
        return;
    }

    if category == EntityCategory::Unit
        && let Some(entity) = sim
            .substrate
            .entities
            .get_mut_if(id, |entity| entity.unit_firing_counter.counting())
    {
        crate::sim::animation::tick_unit_firing_counter(entity);
    }

    if matches!(category, EntityCategory::Unit | EntityCategory::Infantry) {

        if category == EntityCategory::Unit {
            crate::sim::mcv_deploy::ai_queue_hunt(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                id,
                rules,
            );
        }
        sim.mission_host_promote(id, sim.session.binary_frame(), rules);
    }

    if category == EntityCategory::Infantry {
        sim.substrate.infantry_health_reset(id);
    }

    #[cfg(feature = "phobos")]
    {

        crate::sim::shield::tick(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            id,
            rules,
        );
        sim.apply_mind_control_range_limit(id, rules, ctx.overlay_registry, &mut ctx.effects);
    }

    let frame = sim.session.binary_frame();
    if let Some(entity) = sim.substrate.entities.get_mut_if(id, |entity| {
        entity
            .estimated_health
            .recovers(entity.health.current(), frame)
    }) {
        entity
            .estimated_health
            .recover(entity.health.current(), frame);
    }
    match category {
        EntityCategory::Unit => {
            unit_techno_bracket(sim, id, rules, ctx, outcome);
        }

        EntityCategory::Infantry => {
            if !techno_common_steps(sim, id, rules, ctx.overlay_registry, &mut ctx.effects, None) {
                return;
            }
            clear_passive_target_off_mission(sim, id, rules);
            if !mission_counter_step(sim, id, rules, ctx, outcome) {
                return;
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
                    return;
                }
            }
            passive_acquire_step(sim, id, rules, ctx);
            if !techno_after_acquisition(sim, id, rules, ctx, outcome) {
                return;
            }
            target_reach_step(sim, id, rules, ctx.overlay_registry, &mut ctx.effects);
            techno_common_post(sim, id, rules, &mut ctx.effects);
        }
        EntityCategory::Structure => {

            crate::sim::credit_income::produce_cash_step(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.houses,
                &sim.power_states,
                sim.session.binary_frame(),
                id,
                rules,
            );

            update_depot_raise_anim(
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
            update_building_absorb_anim(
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
            update_building_storage_anims(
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
                &sim.houses,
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

            sim.substrate
                .relight_building_anims(id, sim.session.binary_frame());
            building_missions::update_animation(sim, id, rules);

            building_missions::ready_commence(&sim.session, &mut sim.substrate, id, true);
            if !techno_common_steps(
                sim,
                id,
                rules,
                ctx.overlay_registry,
                &mut ctx.effects,
                Some(turret_rotate_sample),
            ) {
                return;
            }

            clear_passive_target_off_mission(sim, id, rules);
            if !mission_counter_step(sim, id, rules, ctx, outcome) {
                return;
            }
            building_missions::dispatch(sim, id, rules, ctx, &mut outcome.bridge_state_changed);
            if sim
                .substrate
                .entities
                .get(id)
                .is_none_or(|entity| entity.death.is_dying())
            {
                return;
            }
            passive_acquire_step(sim, id, rules, ctx);
            if !techno_after_acquisition(sim, id, rules, ctx, outcome) {
                return;
            }

            techno_common_post(sim, id, rules, &mut ctx.effects);

            if rules.ares() && ai_alive(&sim.substrate, id) {
                update_ares_sensor_array(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &mut sim.lifecycle_outputs,
                    &sim.houses,
                    &sim.power_states,
                    id,
                    rules,
                    ctx.overlay_registry,
                );
                sim.apply_call_follow_ups(rules, &mut ctx.effects);
            }
            building_missions::gattling_idle(
                &sim.interner,
                &sim.session,
                &mut sim.substrate,
                id,
                rules,
            );

            building_missions::ready_commence(&sim.session, &mut sim.substrate, id, false);
            building_missions::apply_queued_body(&sim.session, &mut sim.substrate, id);

            Simulation::sample_building_health_for_house_update(
                &mut sim.substrate,
                &sim.houses,
                &mut sim.power_states,
                id,
            );

            if sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.health.current() == 0)
            {
                clear_building_damage_fire_slots(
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
                let ready = sim.substrate.entities.get(id).is_some_and(|entity| {
                    entity
                        .building
                        .pending_c4_detonation
                        .pending()
                        .is_none_or(|pending| {
                            pending.timer().remaining(sim.session.binary_frame() as i32) == 0
                        })
                });
                if ready {
                    let mut context =
                        super::UninitContext::new(rules).with_effects(&mut ctx.effects);
                    sim.techno_limbo_with_context(id, context.reborrow());

                    sim.spawn_building_survivors(
                        rules,
                        ctx.overlay_registry,
                        id,
                        |sim, (cell_rx, cell_ry)| {
                            super::commit_smudge_request_inline(
                                sim.object_placement_scope_depth(),
                                &mut sim.substrate.next_stable_object_id,
                                &sim.substrate.occupancy,
                                &sim.substrate.raw_cell_occupation,
                                &sim.substrate.entities,
                                &mut sim.substrate.call_follow_ups,
                                &sim.terrain_objects,
                                &sim.ore_growth_config,
                                &mut sim.ore_growth_state,
                                &mut sim.scenario_rng,
                                &mut sim.native_unique_ids,
                                &mut sim.resolved_terrain,
                                &mut sim.overlay_grid,
                                &mut sim.smudge_grid,
                                &mut sim.dirty_cells,
                                sim.session.binary_frame(),
                                rules,
                                ctx.overlay_registry,
                                crate::sim::combat::SmudgeSpawnRequest::BuildingSurvivor {
                                    cell_rx,
                                    cell_ry,
                                },
                            );
                            sim.apply_call_follow_ups(rules, &mut super::FrameEffects::default());
                        },
                        context.effects(),
                    );
                    sim.apply_fatal_lifecycle_stage(
                        rules,
                        crate::sim::combat::FatalLifecycleStage::AfterDeathEffects,
                        id,
                        EntityCategory::Structure,
                        context,
                    );
                }
                return;
            }

            building_missions::process_delayed_fire(
                sim,
                id,
                rules,
                ctx,
                &mut outcome.bridge_state_changed,
            );
            Simulation::update_tesla_charge(
                &sim.interner,
                &mut sim.substrate,
                &sim.power_states,
                id,
                rules,
            );

            if sim.substrate.entities.get(id).is_some_and(|entity| {
                entity.lifecycle.object_alive()
                    && entity.health.current() != 0
                    && !entity.is_warped_out()
                    && !entity.is_warping_in()
            }) {
                outcome.ownership_changed |=
                    crate::sim::passenger::reconcile_civilian_garrison_owner_for_building(
                        sim,
                        rules,
                        ctx.overlay_registry,
                        id,
                        &mut ctx.effects,
                    );
            }
            crate::sim::production::update_repair_and_power(
                sim,
                rules,
                id,
                ctx.overlay_registry,
                &mut ctx.effects,
            );

            let has_factory = sim
                .substrate
                .entities
                .get(id)
                .and_then(|entity| sim.object_type(entity.type_ref(), rules))
                .is_some_and(|ty| ty.has_factory());
            if has_factory {
                crate::sim::production::factory_ai(
                    sim,
                    rules,
                    id,
                    ctx.overlay_registry,
                    &mut ctx.effects,
                );
            }

            outcome.bridge_state_changed |= sim.tick_pending_building_detonation(
                id,
                rules,
                ctx.overlay_registry,
                &mut ctx.effects,
            );

            if rules.ares()
                && sim.substrate.entities.get(id).is_some_and(|entity| {
                    sim.object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.building_type_ext().firestorm_wall)
                })
            {
                sim.ares_update_firewall(id, false, rules, ctx.overlay_registry, &mut ctx.effects);
            }

            building_missions::range_drop(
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
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
        }

        EntityCategory::Aircraft => {

            let dropped = !rules.ares()
                && drop_airborne_target_step(
                    &sim.substrate.entities,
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
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            if !dropped {
                drop_unsensed_cloaked_target_step(
                    &sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    id,
                    rules,
                );
                sim.apply_call_follow_ups(rules, &mut ctx.effects);
            }
            if !techno_common_steps(sim, id, rules, ctx.overlay_registry, &mut ctx.effects, None) {
                return;
            }
            clear_passive_target_off_mission(sim, id, rules);
            if !mission_counter_step(sim, id, rules, ctx, outcome) {
                return;
            }

            if let Some(receipt) = crate::sim::aircraft::dispatch_mission(sim, id, rules, ctx) {
                outcome.bridge_state_changed |= receipt.bridge_state_changed;
                outcome.destroyed_structure |= receipt.structure_destroyed;
            }
            passive_acquire_step(sim, id, rules, ctx);
            if !techno_after_acquisition(sim, id, rules, ctx, outcome) {
                return;
            }
            techno_common_post(sim, id, rules, &mut ctx.effects);
        }
    }
}

#[cfg(all(test, tests_sim_world_techno))]
mod tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai_selfheal_tests.rs"]
mod selfheal_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai_selfheal_oracle_tests.rs"]
mod selfheal_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/signed_health_tests.rs"]
mod signed_health_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/ares_self_heal_tests.rs"]
mod ares_self_heal_tests;

#[cfg(test)]
#[path = "techno_ai/bridge_target_layer_tests.rs"]
mod bridge_target_layer_tests;

#[cfg(test)]
#[path = "techno_ai/bridge_engineer_entry_tests.rs"]
mod bridge_engineer_entry_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/bridge_low_repair_tests.rs"]
mod bridge_low_repair_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/mirage_disguise_tests.rs"]
mod mirage_disguise_tests;

#[cfg(any(test, feature = "test-support"))]
use super::bridge_test_evidence;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::anim_class::clear_building_damage_fire_slots;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::anim_class::update_building_damage_fire;
use crate::sim::ares_firestorm::ares_burn_flying_bullet;
use crate::sim::building_art::update_building_absorb_anim;
use crate::sim::building_art::update_building_storage_anims;
use crate::sim::building_art::update_depot_raise_anim;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_host_promote;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::deactivated_unit_sparks;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::update_ares_sensor_array;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::alpha_shape::update_alpha_shape;
use crate::sim::world::lifecycle::classify_object;
use crate::sim::world::object_sound::object_ai_sounds;
use crate::sim::world::sim_combat_commit::wave_cell_target_position;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::turret_rotate_sound::sample_building_turret_rotation;
pub(crate) use building_missions::ares_prism_breaks_support;
pub(crate) use building_missions::ares_prism_change_owner;
pub(crate) use building_missions::ares_prism_shot_damage_add;
pub(crate) use building_missions::building_admits_target;
pub(crate) use building_retaliation::building_c4_alarm;
pub(crate) use building_retaliation::building_hit_retaliation;
#[cfg(test)]
pub(crate) use mission_handlers::infantry_idle_guard_pick_for_test;
pub(crate) use scan_batch::answer_batched_direct_scans;
#[cfg(test)]
pub(crate) use scan_batch::batch_target_scans;
pub(in crate::sim::world) use scan_batch::batched_scan_objects;
pub(in crate::sim::world) use scan_batch::batched_scans;
#[cfg(test)]
pub(crate) use scan_batch::batched_scans_used;
pub(crate) use scan_batch::finish_batched_scans;
pub(in crate::sim::world) use scan_batch::install_scan_answers;
pub(crate) use scan_batch::note_disguise_blink_started;
pub(in crate::sim::world) use scan_batch::release_batched_scan_pick;
pub(crate) use target_scan::greatest_threat_represented;
pub(crate) use target_scan::selected_weapon_fire_error;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/promotion_sound_tests.rs"]
mod promotion_sound_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/surface_conversion_tests.rs"]
mod surface_conversion_tests;
