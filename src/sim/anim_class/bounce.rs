use super::{AnimId, AnimWorldCoord, bounce_spawn_count};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::lifecycle::anim_absolute_coord;
use crate::sim::anim_class::lifecycle::destroy_anim;
use crate::sim::anim_class::spawn::spawn_named_anim;
use crate::sim::bounce::{BounceOutcome, BounceState};
use crate::sim::movement::ground_pose::deck_surface_z;
use crate::sim::overlay_mark_host::{OverlayRecalc, RuntimeOverlayError};
use crate::sim::projectile::{ProjectileCoord, projectile_ground_z};
use crate::sim::world::anim_bounce_update;
use crate::sim::world::bounce_cell_is_water;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
use crate::util::native_x87::{NativeF64Bits, NativeX87Error, X87Chop53};

const BOUNCER_MAX_Z_VEL: NativeF64Bits = NativeF64Bits::from_bits(0x400c_0000_0000_0000);

pub(super) const BOUNCER_GRAVITY: NativeF64Bits = NativeF64Bits::from_bits(0x3ff6_6666_6000_0000);

const BOUNCER_Z_RANGE_BIAS: NativeF64Bits = NativeF64Bits::from_bits(0x3ff0_0000_0000_0000);

const BOUNCER_LAUNCH_LIFT_LEPTONS: i32 = 10;

const BOUNCE_CONTACT_DRAW_FLAGS: u32 = 0x600;
const BOUNCE_EXPIRE_DRAW_FLAGS: u32 = 0x2600;
const BOUNCE_EXPIRE_Z_ADJUST: i32 = -30;

const BOUNCE_SPLASH_LIFT_LEPTONS: i32 = 3;

pub(super) fn bouncer_launch(
    config: &AnimTypeRuntimeConfig,
    coord: AnimWorldCoord,
    rng: &mut crate::sim::rng::SimRng,
) -> Result<BounceState, NativeX87Error> {
    use crate::sim::rng::abs_before_modulo;

    let z_draw = rng.next_u32();
    let y_draw = rng.next_u32();
    let x_draw = rng.next_u32();
    let max_xy = X87Chop53::load_f64(config.max_xy_vel)?;
    let min_z = X87Chop53::load_f64(config.min_z_vel)?;
    let xy_divisor = X87Chop53::ftol_i64(X87Chop53::add(max_xy, max_xy))? as i32;
    let z_divisor = X87Chop53::ftol_i64(X87Chop53::add(
        X87Chop53::sub(X87Chop53::load_f64(BOUNCER_MAX_Z_VEL)?, min_z),
        X87Chop53::load_f64(BOUNCER_Z_RANGE_BIAS)?,
    ))? as i32;
    let velocity_z = X87Chop53::store_f32(X87Chop53::add(
        X87Chop53::load_i32(abs_before_modulo(z_draw, z_divisor)),
        min_z,
    ))?;
    let velocity_y = X87Chop53::store_f32(X87Chop53::sub(
        X87Chop53::load_i32(abs_before_modulo(y_draw, xy_divisor)),
        max_xy,
    ))?;
    let velocity_x = X87Chop53::store_f32(X87Chop53::sub(
        X87Chop53::load_i32(abs_before_modulo(x_draw, xy_divisor)),
        max_xy,
    ))?;
    BounceState::init(
        glam::IVec3::new(
            coord.x,
            coord.y,
            coord.z.wrapping_add(BOUNCER_LAUNCH_LIFT_LEPTONS),
        ),
        config.elasticity,
        BOUNCER_GRAVITY,
        NativeF64Bits::POSITIVE_ZERO,
        [velocity_x, velocity_y, velocity_z],
        NativeF64Bits::POSITIVE_ZERO,
        rng,
    )
}

pub(crate) fn bounce_landing_deck_z(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    position: glam::IVec3,
) -> i32 {
    let ground = projectile_ground_z(
        resolved_terrain,
        &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
        ProjectileCoord::new(position.x, position.y, position.z),
    );
    let Some(terrain) = resolved_terrain else {
        return ground.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS);
    };
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup_world(position.x, position.y);
    deck_surface_z(&cells, cell, ground)
}

impl Simulation {

    pub(super) fn anim_bounce_step(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<bool>, RuntimeOverlayError> {
        let Some(mut body) = self.anim(id).and_then(|anim| anim.bounce) else {
            return Ok(None);
        };
        let outcome = anim_bounce_update(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &mut body,
            rules,
        );
        if config.is_meteor
            && let Err(error) = body.compensate_meteor_gravity()
        {
            log::warn!("meteor anim left the verified x87 domain: {error}");
            destroy_anim(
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
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                id,
                rules,
            );
            return Ok(Some(false));
        }
        let position = body.position_leptons();
        let location = AnimWorldCoord {
            x: position.x,
            y: position.y,
            z: position.z,
        };

        let falling = outcome == BounceOutcome::Falling;
        if let Some(anim) = self.substrate.anims.get_mut(id) {
            anim.bounce = Some(body);
            if falling {
                anim.world_coord = location;
            }
        }
        if falling {
            return Ok(None);
        }
        let mut bridge_state_changed = false;
        if outcome == BounceOutcome::Bounced {
            bridge_state_changed |= self.anim_bounce_contact(
                id,
                config,
                rules,
                overlay_registry,
                position,
                frame_effects,
            );
        } else {

            destroy_anim(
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
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                id,
                rules,
            );
        }
        if let Some(anim) = self.substrate.anims.get_mut(id) {
            anim.world_coord = location;
        }
        bridge_state_changed |=
            self.anim_bounce_landing(config, rules, overlay_registry, position, frame_effects)?;
        destroy_anim(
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
            &mut self.expiry_listeners,
            &mut self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            id,
            rules,
        );
        Ok(Some(bridge_state_changed))
    }

    pub(super) fn anim_bounce_contact(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        _overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        position: glam::IVec3,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let coord = anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.resolved_terrain.as_ref(),
            id,
        );
        if let (Some(bounce_anim), Some(coord)) = (config.bounce_anim.as_deref(), coord) {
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
                bounce_anim,
                coord,
                0,
                BOUNCE_CONTACT_DRAW_FLAGS,
                0,
            );
        }

        if let (Some(sound), Some(coord)) = (config.bounce_sound.as_deref(), coord) {
            self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                rules.sound_name(sound),
                coord,
            ));
        }
        let damage = match X87Chop53::load_f64(config.damage).and_then(X87Chop53::ftol_i64) {
            Ok(damage) => damage as i32,
            Err(_) => return false,
        };

        if rules.ares() && (config.damage_radius < 0 || damage == 0 || config.warhead.is_none()) {
            return false;
        }
        let warhead_ref = config
            .warhead
            .as_deref()
            .map(|name| self.interner.intern(name));
        self.apply_bounce_contact_damage(
            position,
            config.damage_radius,
            crate::sim::world::BounceContactDamage::Anim(damage),
            warhead_ref,
            rules,
            frame_effects,
        )
    }

    pub(super) fn anim_bounce_landing(
        &mut self,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        position: glam::IVec3,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, RuntimeOverlayError> {
        let location = AnimWorldCoord {
            x: position.x,
            y: position.y,
            z: position.z,
        };
        let above_deck = position.z
            >= bounce_landing_deck_z(
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                position,
            );
        if bounce_cell_is_water(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            position,
            rules,
        ) && !above_deck
        {

            if !config.is_meteor {
                let wake = &rules.general.wake.name;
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
                    wake,
                    location,
                    0,
                    BOUNCE_CONTACT_DRAW_FLAGS,
                    0,
                );
            }
            let splash = if config.is_meteor {
                rules.combat_damage.splash_list.last()
            } else {
                rules.combat_damage.splash_list.first()
            };
            if let Some(splash) = splash {
                let splash_coord = AnimWorldCoord {
                    z: location.z.wrapping_add(BOUNCE_SPLASH_LIFT_LEPTONS),
                    ..location
                };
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
                    splash,
                    splash_coord,
                    0,
                    BOUNCE_CONTACT_DRAW_FLAGS,
                    0,
                );
            }
            return Ok(false);
        }

        let mut bridge_state_changed = false;
        if let Some(expire) = config.expire_anim.as_deref() {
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
                expire,
                location,
                0,
                BOUNCE_EXPIRE_DRAW_FLAGS,
                BOUNCE_EXPIRE_Z_ADJUST,
            );
            if let (Some(warhead_name), Ok(damage)) = (
                config.warhead.as_deref(),
                X87Chop53::load_f64(config.damage).and_then(X87Chop53::ftol_i64),
            ) && let Some(warhead) = rules.warhead(warhead_name)
            {
                let damage = damage as i32;
                let warhead_ref = self.interner.intern(warhead_name);
                let impact = crate::sim::projectile::ProjectileCoord::new(
                    position.x, position.y, position.z,
                );
                bridge_state_changed = crate::sim::combat::world_receiver::apply_area_damage(
                    self,
                    rules,
                    overlay_registry,
                    impact,
                    damage,
                    warhead,
                    true,
                    (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
                    frame_effects,
                )
                .bridge_state_changed;
                self.combat_light_requests
                    .emit(crate::sim::combat::CombatLightRequest::Impact {
                        target_id: None,
                        damage,
                        warhead_ref,
                        coord: impact,
                        force_create: false,
                        flags: 0,
                    });
            }
        }

        if let Some(sound) = config.expire_sound.as_deref() {
            self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                rules.sound_name(sound),
                location,
            ));
        }

        if let Some(child) = config.spawns.as_deref().filter(|_| config.spawn_count > 0) {
            let first = self
                .scenario_rng
                .next_range_i32_inclusive(0, config.spawn_count);
            let second = self
                .scenario_rng
                .next_range_i32_inclusive(0, config.spawn_count);
            let count = bounce_spawn_count(true, config.spawn_count, first, second);
            for _ in 0..count {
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
                    child,
                    location,
                    0,
                    BOUNCE_CONTACT_DRAW_FLAGS,
                    0,
                );
            }
        }

        if config.is_meteor && !above_deck {
            self.dig_meteor_craters(position, rules, frame_effects);
        }
        if config.is_tiberium && !above_deck {
            self.anim_landing_tiberium(config, rules, overlay_registry, position)?;
        }
        Ok(bridge_state_changed)
    }

    fn anim_landing_tiberium(
        &mut self,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        position: glam::IVec3,
    ) -> Result<(), RuntimeOverlayError> {
        use crate::sim::tiberium::{NewTiberiumAdmission, TiberiumPlacementObjectContext};
        let Some(registry) = registry else {
            return Ok(());
        };
        let radius = config.tiberium_spread_radius;
        let first = radius.wrapping_neg();
        if first > radius {
            return Ok(());
        }
        for x in first..=radius {
            for y in first..=radius {
                if crate::util::native_x87::sqrt_approx_length([x, y]) > radius {
                    continue;
                }
                let (dx, dy) = crate::sim::tiberium::ADJACENT_OFFSETS[(x & 7) as usize];
                let cell = (
                    (position.x / 256).wrapping_add(dx) as u16,
                    (position.y / 256).wrapping_add(dy) as u16,
                );
                let admitted = {
                    let (Some(terrain), Some(grid)) =
                        (self.resolved_terrain.as_ref(), self.overlay_grid.as_ref())
                    else {
                        return Ok(());
                    };
                    let objects = TiberiumPlacementObjectContext::new(
                        &self.substrate.entities,
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        rules,
                        &self.interner,
                        self.terrain_objects.cell_index(),
                    );
                    crate::sim::tiberium::admit_new_tiberium_target(
                        grid,
                        self.terrain_objects.spawning_cells(),
                        NewTiberiumAdmission::runtime(terrain, objects),
                        cell,
                    )
                };
                let Some(cell) = admitted else {
                    continue;
                };
                let Some(base) = config
                    .tiberium_spawn_type
                    .as_deref()
                    .and_then(|name| registry.id_for_name(name))
                else {
                    continue;
                };
                let variant = self.scenario_rng.next_range_i32_inclusive(0, 3);
                if let Ok(selected) = u8::try_from(i32::from(base).wrapping_add(variant)) {
                    crate::sim::crates::construct_runtime_overlay(
                        self,
                        &rules.crate_rules,
                        rules,
                        registry,
                        cell,
                        selected,
                        OverlayRecalc::Immediate,
                    )?;
                }

                let density = self.scenario_rng.next_range_i32_inclusive(0, 2) as u8;
                if let Some(grid) = self.overlay_grid.as_mut() {

                    grid.write_cell_data(cell.0, cell.1, density);
                }
                self.dirty_cells.mark_tactical_once(cell);

            }
        }
        Ok(())
    }
}
