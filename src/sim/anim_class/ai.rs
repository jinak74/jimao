use super::spawn::{anim_random_rate, effective_bounds};
use super::{
    AnimConstructorInput, AnimDrawRuntime, AnimId, AnimObject, AnimOccupationOperation, AnimRemap,
    AnimSpawnError, AnimWorldCoord, TRAILER_DRAW_FLAGS,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::overlay_types::TiberiumImageError;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimFollowUp;
use crate::sim::anim_class::flaming_guy::anim_flaming_guy_ai;
use crate::sim::anim_class::lifecycle::anim_absolute_coord;
use crate::sim::anim_class::lifecycle::destroy_anim;
use crate::sim::anim_class::spawn::anim_cell_overlay_fields;
use crate::sim::anim_class::spawn::anim_cell_tiberium_value;
use crate::sim::anim_class::spawn::effect_anim_constructor;
use crate::sim::anim_class::spawn::spawn_anim_at_world_with_constructor;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::retain_anim_cell_light;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::particles::gas::spawn_gas_particle;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectKind;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::civilian_side_house;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::place_smudge_request;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

enum VisitAction<'a> {
    None,
    Destroy,
    MakeInfantry,
    Next(&'a str),
}

const MAKE_INFANTRY_UNLIMBO_FACING: u8 = 0x60;

#[derive(Clone, Copy)]
struct AnimGates {

    location: AnimWorldCoord,
    bouncing: bool,
    inactive: bool,
    first_ai_guard: bool,
    delay_remaining: i32,

    paused: bool,
    rate_reload: u16,
    frame_timer: CdTimer,
}

impl AnimGates {
    fn of(anim: &AnimObject) -> Self {
        Self {
            location: anim.world_coord,
            bouncing: anim.bounce.is_some(),
            inactive: anim.runtime.inactive,
            first_ai_guard: anim.runtime.first_ai_guard,
            delay_remaining: anim.runtime.delay_remaining,
            paused: anim.runtime.paused || anim.runtime.temporal_paused,
            rate_reload: anim.runtime.rate_reload,
            frame_timer: anim.runtime.frame_timer,
        }
    }
}

impl Simulation {
    pub fn visit_anim(
        &mut self,
        id: AnimId,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, RuntimeOverlayError> {

        let Some(anim) = self.anim(id) else {
            return Ok(false);
        };
        let type_id = anim.type_id;
        let mut gates = AnimGates::of(anim);

        let Some(config_handle) = self.interner.anim_type_config_handle(type_id, rules) else {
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
            return Ok(false);
        };
        let config = rules.art().anim_config(config_handle);

        if rules.ares() && !config.is_flaming_guy {
            self.update_alpha_shape(id, ObjectKind::Anim, rules);
        }

        if config.is_flaming_guy {
            anim_flaming_guy_ai(
                self.playfield_bounds(),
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
                &config,
                rules,
                overlay_registry,
            );
            let Some(reread) = self.anim(id).map(AnimGates::of) else {
                return Ok(false);
            };
            gates = reread;
        }

        let location = gates.location;

        if config.hide_if_no_ore
            && let Some(overlay_registry) = overlay_registry
        {
            let value = anim_cell_tiberium_value(
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                location,
                rules,
                overlay_registry,
            )?;

            #[cfg(feature = "phobos")]
            let hidden = value <= config.hide_if_no_ore_threshold.wrapping_abs();
            #[cfg(not(feature = "phobos"))]
            let hidden = value == 0;
            self.substrate.set_anim_hidden(id, hidden);
        }

        if config.make_infantry != -1 {
            Self::apply_make_infantry_raw_occupation(
                &mut self.substrate,
                &self.resolved_terrain,
                location,
                AnimOccupationOperation::Mark,
            );
        }

        if gates.bouncing {
            if let Some(bridge_state_changed) =
                self.anim_bounce_step(id, &config, rules, overlay_registry, frame_effects)?
            {
                return Ok(bridge_state_changed);
            }
            let Some(reread) = self.anim(id).map(AnimGates::of) else {
                return Ok(false);
            };
            gates = reread;
        }

        if let Some(trailer_name) = config.trailer_anim.as_deref()
            && !gates.inactive
            && trailer_cadence_matches(
                u64::from(self.session.binary_frame()),
                config.trailer_seperation,
                rules.ares(),
            )
            && !self.substrate.pending_delete.contains_object(&id)
            && rules.art().anim_runtime_config(trailer_name).is_some()
        {

            let Some(world_coord) = anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.resolved_terrain.as_ref(),
                id,
            ) else {
                return Ok(false);
            };

            let trailer_type = self.interner.intern(trailer_name);
            let descriptor = AnimClassSpawnDescriptor {
                type_name: trailer_type,
                rx: 0,
                ry: 0,
                sub_x: crate::util::fixed_math::SIM_ZERO,
                sub_y: crate::util::fixed_math::SIM_ZERO,
                z: 0,
                delay: 1,
                loop_count: 1,
                draw_flags: TRAILER_DRAW_FLAGS,
                z_adjust: 0,
                reverse: false,
                use_cell_drawer: false,
                terrain_attached: false,
                draw_runtime: AnimDrawRuntime::default(),
                owner: None,
            };

            let constructor =
                effect_anim_constructor(&self.interner, &self.effect_anims, rules, trailer_type);
            match spawn_anim_at_world_with_constructor(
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
                descriptor,
                world_coord,
                constructor,
            ) {
                Ok(_) => {}
                Err(error) => log::warn!("trailer animation not spawned: {error}"),
            }
            let Some(reread) = self.anim(id).map(AnimGates::of) else {
                return Ok(false);
            };
            gates = reread;
        }

        if self.interner.is_drop_zone_anim(config_handle, rules)
            && anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.resolved_terrain.as_ref(),
                id,
            )
            .is_some_and(|world| {
                Self::map_coord_cell(&self.resolved_terrain, world.x, world.y)
                    .and_then(|(x, y)| {
                        self.substrate.occupancy.first_building_on_layer(
                            x,
                            y,
                            crate::sim::movement::locomotor::MovementLayer::Ground,
                        )
                    })
                    .is_some()
            })
        {
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.inactive = true;
                gates.inactive = true;
            }
        }

        if gates.inactive {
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
            return Ok(false);
        }
        if gates.first_ai_guard {
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.first_ai_guard = false;
            }
            return Ok(false);
        }

        if gates.delay_remaining != 0 {
            let Some(anim) = self.substrate.anims.get_mut(id) else {
                return Ok(false);
            };
            anim.runtime.delay_remaining = anim.runtime.delay_remaining.wrapping_sub(1);
            if anim.runtime.delay_remaining == 0 {
                anim_start(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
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
                    self.session.binary_frame(),
                    id,
                    &config,
                    rules,
                    overlay_registry,
                );
            }
            return Ok(false);
        }

        let current_frame = self.session.binary_frame() as i32;

        let waits =
            gates.paused || gates.rate_reload == 0 || !gates.frame_timer.expired(current_frame);

        if waits && !config.is_animated_tiberium {
            return Ok(false);
        }

        if self.substrate.pending_delete.contains_object(&id) {
            return Ok(false);
        }

        if config.is_animated_tiberium {
            let Some(mut location) = anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.resolved_terrain.as_ref(),
                id,
            ) else {
                return Ok(false);
            };
            location.x = location.x.wrapping_sub(384);
            location.y = location.y.wrapping_sub(384);
            let (overlay, _) = anim_cell_overlay_fields(
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                location,
            );
            let matches = if let Some(overlay) = overlay {
                let registry = overlay_registry.unwrap_or_else(|| rules.overlay_registry());
                registry
                    .flags(overlay)
                    .ok_or(TiberiumImageError::MissingOverlay(i32::from(overlay)))?
                    .cell_anim
                    .as_deref()

                    .is_some_and(|name| name.eq_ignore_ascii_case(self.interner.resolve(type_id)))
            } else {
                false
            };
            if !matches && let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.inactive = true;
            }
        }
        let mut action = VisitAction::None;
        let mut random_loop_delay = None;
        if waits {
            return Ok(false);
        }
        let Some(anim) = self.substrate.anims.get_mut(id) else {
            return Ok(false);
        };
        anim.runtime
            .frame_timer
            .start(current_frame, i32::from(anim.runtime.rate_reload));
        anim.runtime.current_frame = anim
            .runtime
            .current_frame
            .wrapping_add(anim.runtime.frame_step);

        let mut bridge_state_changed = false;
        let boundary = if !deals_frame_damage(config, anim) && !reaches_middle(config, anim) {
            advance_anim_boundary(anim, config)
        } else {
            bridge_state_changed =
                self.anim_frame_damage(id, config, rules, overlay_registry, frame_effects);

            if self.anim(id).is_none() || self.substrate.pending_delete.contains_object(&id) {
                return Ok(bridge_state_changed);
            }
            let middle = self
                .anim(id)
                .is_some_and(|anim| reaches_middle(config, anim));
            if middle {
                anim_middle(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    self.session.binary_frame(),
                    id,
                    config,
                    rules,
                    overlay_registry,
                );
            }
            let Some(anim) = self.substrate.anims.get_mut(id) else {
                return Ok(bridge_state_changed);
            };
            advance_anim_boundary(anim, config)
        };
        match boundary {
            AnimBoundary::Continue | AnimBoundary::Bounce => return Ok(bridge_state_changed),
            AnimBoundary::Loop => {
                random_loop_delay = config.random_loop_delay;
            }
            AnimBoundary::Complete => {
                action = if let Some(next) = config.next.as_deref() {
                    VisitAction::Next(next)
                } else if config.make_infantry != -1 {
                    VisitAction::MakeInfantry
                } else {
                    VisitAction::Destroy
                };
            }
        }

        if let Some((low, high)) = random_loop_delay {
            let delay = self.scenario_rng.next_range_i32_inclusive(low, high);
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.delay_remaining = delay;
            }
        }
        match action {
            VisitAction::None => {}
            VisitAction::Destroy => {
                if let Some(anim) = self.substrate.anims.get_mut(id) {
                    anim.completed = true;
                }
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
            VisitAction::MakeInfantry => {
                if self.anim_make_infantry(
                    id,
                    config.make_infantry,
                    rules,
                    overlay_registry,
                    frame_effects,
                ) {
                    if let Some(anim) = self.substrate.anims.get_mut(id) {
                        anim.completed = true;
                    }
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
            }
            VisitAction::Next(next) => {
                switch_anim_type(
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
                    next,
                    rules,
                    overlay_registry,
                );
            }
        }
        Ok(bridge_state_changed)
    }

    fn anim_frame_damage(
        &mut self,
        id: AnimId,
        config: &AnimTypeRuntimeConfig,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let ares = rules.ares_form();
        let Some(anim) = self.anim(id) else {
            return false;
        };
        if !deals_frame_damage(config, anim) {
            return false;
        }
        let damage = f64::from_bits(config.damage.bits());

        let terrain_owner = anim.owner_terrain.is_some();

        let source_house = if ares {
            anim.owner_house.or_else(|| {
                anim.owner_entity
                    .and_then(|owner| self.substrate.entities.get(owner))
                    .map(|owner| owner.owner())
            })
        } else {
            None
        };
        let no_effects = anim.no_effects;
        let type_id = anim.type_id;
        let accumulator = f64::from_bits(anim.damage_accumulator.bits());

        let store = |sim: &mut Self, value: f64| {
            let bits = if value.is_nan() {
                0x7ff8_0000_0000_0000
            } else {
                value.to_bits()
            };
            sim.substrate.anims.get_mut(id).unwrap().damage_accumulator =
                NativeF64Bits::from_bits(bits);
        };

        let whole = if ares {
            let multiplier = if terrain_owner { 5 } else { 1 };
            let delay = config.ares_damage_delay;
            let delayed = delay >= 1 && !(damage < 1.0);
            let counted = if delayed {
                accumulator + 1.0
            } else {
                f64::from(multiplier) * damage + accumulator
            };
            store(self, counted);
            let short = if delayed {
                counted < f64::from(delay)
            } else {
                counted < 1.0
            };
            if short {
                return false;
            }
            let whole = if delayed {
                ares_truncate(damage).wrapping_mul(multiplier)
            } else {
                ares_truncate(counted)
            };
            if whole < 1 || no_effects {
                return false;
            }
            store(
                self,
                if delayed {
                    0.0
                } else {
                    counted - f64::from(whole)
                },
            );

            if let Some(weapon) = config
                .ares_weapon
                .as_deref()
                .and_then(|name| rules.weapon(name))
            {
                return self.ares_anim_weapon_detonation(
                    id,
                    weapon,
                    whole,
                    rules,
                    overlay_registry,
                    effects,
                );
            }
            whole
        } else {
            let increment = if terrain_owner { damage * 5.0 } else { damage };
            let accumulated = accumulator + increment;
            store(self, accumulated);
            if !(accumulated >= 1.0) || no_effects {
                return false;
            }

            let whole = X87Chop53::ftol_f64_low_masked(accumulated);
            store(self, accumulated - f64::from(whole));
            whole
        };

        let warhead_name = if self.interner.resolve(type_id) == "INVISO" {
            Some(rules.bridge_warheads.c4_name.as_str())
        } else {
            rules.combat_damage.flame_damage2()
        };

        let warhead_name = if ares {
            config.warhead.as_deref().or(warhead_name)
        } else {
            warhead_name
        };
        let Some((name, warhead)) =
            warhead_name.and_then(|name| rules.warhead(name).map(|warhead| (name, warhead)))
        else {
            return false;
        };
        let Some(coord) = anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.resolved_terrain.as_ref(),
            id,
        ) else {
            return false;
        };
        let warhead_ref = self.interner.intern(name);
        crate::sim::combat::world_receiver::apply_area_damage(
            self,
            rules,
            overlay_registry,
            crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z),
            whole,
            warhead,
            true,
            (
                crate::sim::combat::RAD_NO_ATTACKER,
                source_house,
                warhead_ref,
            ),
            effects,
        )
        .bridge_state_changed
    }

    fn ares_anim_weapon_detonation(
        &mut self,
        id: AnimId,
        weapon: &crate::rules::weapon_type::WeaponType,
        damage: i32,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let (Some(warhead), Some(coord)) = (
            weapon.warhead.as_deref(),
            anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.resolved_terrain.as_ref(),
                id,
            ),
        ) else {
            return false;
        };
        let impact = crate::sim::projectile::ProjectileCoord::new(coord.x, coord.y, coord.z);
        let (rx, ry) = (coord.x.div_euclid(256), coord.y.div_euclid(256));
        let target = match (u16::try_from(rx), u16::try_from(ry)) {
            (Ok(rx), Ok(ry)) => crate::sim::projectile::ProjectileTarget::looked_up_cell(
                self.resolved_terrain.as_ref(),
                rx,
                ry,
            ),
            _ => crate::sim::projectile::ProjectileTarget::DummyCell,
        };
        let payload = crate::sim::projectile::ProjectilePayload::new(
            damage,
            self.interner.intern(warhead),
            weapon
                .projectile
                .as_deref()
                .map(|id| self.interner.intern(id)),
            weapon.bright,
        )
        .with_installed_weapon(Some(self.interner.intern(&weapon.id)));
        let detonation = crate::sim::projectile::ProjectileDetonation {
            projectile_id: id,
            source_id: crate::sim::combat::RAD_NO_ATTACKER,
            target,
            impact,
            payload,
            reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
        };
        self.commit_logic_projectile_detonations(rules, overlay_registry, &[detonation], effects)
    }

    pub(crate) fn anim_make_infantry(
        &mut self,
        id: AnimId,
        make_infantry: i32,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((location, owner)) = self
            .anim(id)
            .map(|anim| (anim.world_coord, anim.owner_house))
        else {
            return true;
        };
        Self::apply_make_infantry_raw_occupation(
            &mut self.substrate,
            &self.resolved_terrain,
            location,
            AnimOccupationOperation::Clear,
        );
        let kinds = &rules.general.anim_to_infantry;
        if i64::from(make_infantry) > kinds.len() as i64 {
            return true;
        }
        let Some(kind) = usize::try_from(make_infantry)
            .ok()
            .and_then(|index| kinds.get(index))
        else {
            return true;
        };
        let defeated = |sim: &Self, house: InternedId| {
            sim.houses
                .get(&house)
                .is_some_and(|state| state.is_defeated())
        };
        let owner = if owner.is_none_or(|house| defeated(self, house)) {
            match civilian_side_house(&self.interner, &self.houses, rules) {
                Some(civilian) => {
                    self.substrate.set_anim_owner_house(id, civilian);
                    Some(civilian)
                }
                None => owner,
            }
        } else {
            owner
        };
        let Some(owner) = owner else {
            return true;
        };
        let (rx, ry, _, _, _) = location.to_cell_sub_z();

        let Some(object) =
            rules.object_in_category(crate::rules::object_type::ObjectCategory::Infantry, kind)
        else {
            return true;
        };
        let Some(infantry) = self.construct_resolved_object_limbo_at_height(
            object,
            owner,
            rx,
            ry,
            0,
            0,
            rules,
            frame_effects,
        ) else {
            log::debug!("MakeInfantry anim {id}: [{kind}] did not construct");
            return true;
        };
        let placed = self.reveal_constructed_object_at_coord_with_overlay_context(
            infantry,
            crate::sim::components::DriveCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            MAKE_INFANTRY_UNLIMBO_FACING,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            frame_effects,
        );
        if placed.is_none() {

            if rules.ares_form() {
                self.uninit_with_context(
                    infantry,
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                );
                return true;
            }

            if rules.npatch_fixes() {
                self.discard_constructed_limbo(infantry, rules, frame_effects);
            }
            if let Some(anim) = self.substrate.anims.get_mut(id) {
                anim.runtime.current_frame = anim.runtime.current_frame.wrapping_sub(1);
            }
            return false;
        }
        let at = anim_absolute_coord(
            &self.substrate.entities,
            &self.substrate.anims,
            self.resolved_terrain.as_ref(),
            id,
        )
        .unwrap_or(location);
        let lift = self.resolved_terrain.as_ref().is_some_and(|terrain| {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let cell = cells.lookup_world(at.x, at.y);
            let crate::map::cell_index::NativeCellIdentity::Real(_) = cell else {
                return false;
            };
            let (cell_x, cell_y) = cells.coord(cell);
            cells.flags(cell) & 0x100 != 0
                && location.z
                    > crate::sim::projectile::cell_ground_coord(
                        Some(terrain),
                        cell_x as u16,
                        cell_y as u16,
                    )
                    .z
        });
        if lift {
            foot_mark_remove(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &mut self.lifecycle_test_events,
                &mut self.zone_grid,
                &mut self.path_grid,
                &self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                infantry,
                rules,
                overlay_registry,
            );
            if let Some(entity) = self.substrate.entities.get_mut(infantry) {
                entity.on_bridge.store(true);
            }
            foot_mark_put(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.zone_grid,
                &mut self.path_grid,
                &self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                infantry,
                rules,
                overlay_registry,
            );
        }
        let human = self
            .houses
            .get(&owner)
            .is_some_and(|house| house.is_human());
        if !human && let Some(entity) = self.substrate.entities.get_mut(infantry) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Hunt),
            );
        }
        true
    }

    fn choose_anim_rate(
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        config: &AnimTypeRuntimeConfig,
    ) -> u16 {
        let drawn = anim_random_rate(config, scenario_rng);
        Self::anim_rate(session, config, drawn)
    }

    pub(super) fn anim_rate(
        session: &ScenarioSession,
        config: &AnimTypeRuntimeConfig,
        random_rate: Option<u16>,
    ) -> u16 {
        let delay = random_rate.unwrap_or(config.rate_logic_frames);
        if config.normalized {
            session.game_options().normalized_anim_delay(delay)
        } else {
            delay
        }
    }
}

pub(super) fn anim_start(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    id: AnimId,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let sound_name = substrate.anims.get(id).and_then(|anim| {
        (!anim.no_effects())
            .then(|| config.start_sound.as_deref())
            .flatten()
            .map(|name| rules.sound_name(name))
    });
    if let Some(sound_name) = sound_name
        && let Some(world) = anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        )
    {
        if let Some(anim) = substrate.anims.get_mut(id) {
            anim.start_sound_active = true;
        }
        sounds.emit(SimSoundEvent::AnimationStarted {
            anim_id: id,
            sound_id: sound_name,
            world,
        });
    } else if substrate
        .anims
        .get(id)
        .is_some_and(|anim| anim.start_sound_active)
    {

        if let Some(world) = anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        ) {
            sounds.emit(SimSoundEvent::AnimationStopped {
                anim_id: id,
                stop_sound_id: None,
                world,
            });
        }
        substrate
            .anims
            .get_mut(id)
            .expect("restarting animation remains present")
            .start_sound_active = false;
    }
    if middle_frame(config).is_none() {
        anim_middle(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            waves,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            binary_frame,
            id,
            config,
            rules,
            overlay_registry,
        );
    }

    let Some(type_id) = substrate
        .anims
        .get(id)
        .filter(|anim| !anim.no_effects())
        .map(|anim| anim.type_id())
    else {
        return;
    };
    if !interner
        .anim_type_config(type_id, rules)
        .is_some_and(|config| config.tiberium_chain_reaction)
    {
        return;
    }
    let (Some(coord), Some(location)) = (
        anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        ),
        substrate.anims.get(id).map(|anim| anim.world_coord),
    ) else {
        return;
    };

    substrate
        .anims
        .push_follow_up(AnimFollowUp::ChainReaction { coord, location });
}

impl Simulation {

    pub(super) fn apply_chain_reaction(
        &mut self,
        coord: AnimWorldCoord,
        location: AnimWorldCoord,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), AnimSpawnError> {
        let ares = rules.ares_form();
        let registry = rules.overlay_registry();
        let cell = {
            let Some(terrain) = self.resolved_terrain.as_ref() else {
                return Ok(());
            };
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            match crate::sim::movement::ground_pose::query_object_cell(
                &cells,
                crate::sim::components::DriveCoord {
                    x: coord.x,
                    y: coord.y,
                    z: coord.z,
                },
            ) {
                receiver @ crate::map::cell_index::NativeCellIdentity::Real(_) => {
                    let (x, y) = cells.coord(receiver);
                    (x as u16, y as u16)
                }
                crate::map::cell_index::NativeCellIdentity::Dummy => {
                    if cells.dummy().overlay_fields().0.is_some_and(|overlay| {
                        registry.flags(overlay).is_some_and(|flags| flags.tiberium)
                    }) {
                        log::warn!(
                            "Anim.Start mineral-bearing shared Dummy mutation is unsupported"
                        );
                    }
                    return Ok(());
                }
            }
        };
        let resource = self
            .overlay_grid
            .as_ref()
            .filter(|grid| cell.0 < grid.width() && cell.1 < grid.height())
            .map(|grid| {
                crate::sim::tiberium::tiberium_cell_view(
                    grid,
                    registry,
                    &rules.tiberium_types,
                    cell,
                )
            })
            .transpose()?
            .flatten();
        let Some(resource) = resource else {
            return Ok(());
        };

        let mineral = rules
            .tiberium_types
            .get(resource.tiberium_type)
            .expect("resolved mineral type");
        Self::reduce_tiberium_at_with_native_context(
            &self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &self.substrate,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.dirty_cells,
            cell,
            i32::from(resource.overlay_data) + 1,
            rules,
            Some(registry),
        )?;

        self.publish_recalculated_cells(rules, &[cell]);
        let debris = mineral.debris();
        let throw_debris = if ares {

            !debris.is_empty()
                && self.scenario_rng.next_range_i32_inclusive(0, 99)
                    < mineral.ares().debris_chance()
        } else {

            !debris.is_empty() && self.scenario_rng.next_raw_abs_modulo(3) == 0
        };
        if throw_debris {
            let mut child_coord = coord;
            child_coord.z = child_coord.z.wrapping_add(10);
            let selected = self
                .scenario_rng
                .next_range_u32_inclusive(0, (debris.len() - 1) as u32)
                as usize;
            let (rx, ry, sub_x, sub_y, level) = child_coord.to_cell_sub_z();
            let type_name = self.interner.intern(&debris[selected]);
            let descriptor = AnimClassSpawnDescriptor {
                draw_flags: 0x600,
                ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, level)
            };
            match spawn_anim_at_world_with_constructor(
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
                descriptor,
                child_coord,
                AnimConstructorInput::Runtime,
            ) {
                Ok(child) => {

                    if let Ok(entry) = u8::try_from(mineral.color_scheme() / 2) {
                        self.substrate.anims.set_anim_remap(
                            child,
                            AnimRemap::ColorScheme(crate::rules::house_colors::HouseColorIndex(
                                entry,
                            )),
                        );
                    }
                    retain_anim_cell_light(&mut self.lighting_sources, child, Some(cell));
                }
                Err(error) => {
                    log::warn!("Anim.Start mineral Debris failed to construct: {error}")
                }
            }
        }

        let (warhead_name, damage) = if ares {
            (
                mineral
                    .ares()
                    .explosion_warhead(Some(rules.bridge_warheads.c4_name.as_str())),
                mineral
                    .ares()
                    .explosion_damage(rules.combat_damage.tiberium_explosion_damage),
            )
        } else {
            (
                Some(rules.bridge_warheads.c4_name.as_str()),
                rules.combat_damage.tiberium_explosion_damage,
            )
        };
        let raw = location;
        if let Some(warhead_name) = warhead_name
            && let Some(warhead) = rules.warhead(warhead_name)
        {
            let warhead_ref = self.interner.intern(warhead_name);
            crate::sim::combat::world_receiver::apply_area_damage(
                self,
                rules,
                Some(registry),
                crate::sim::projectile::ProjectileCoord::new(raw.x, raw.y, raw.z),
                damage,
                warhead,
                false,
                (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
                frame_effects,
            );
        }

        if let (Some(grid), Some(terrain)) =
            (self.overlay_grid.as_mut(), self.resolved_terrain.as_mut())
        {
            grid.recalculate_runtime_cell(terrain, registry, cell);
        }
        self.publish_cell_and_assign_orphaned_zone(rules, cell, None);
        Ok(())
    }
}

fn anim_middle(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    id: AnimId,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    if let Some(kind) = config
        .spawns_particle
        .as_deref()
        .and_then(|name| rules.p_type_id_by_name(name))
        && let Some(coord) = substrate.anims.get(id).map(|anim| anim.world_coord)
    {
        let spread = rules.ares_form() && config.ares_spawns_particle_range != [0, 0];
        if spread {
            ares_spawn_particles_around(
                substrate,
                interner,
                terrain_objects,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                projectiles,
                waves,
                resolved_terrain.as_ref(),
                shared_cell_dummy,
                smudge_grid_slot.as_ref(),
                alpha_shapes,
                id,
                kind,
                config,
                rules,
            );
        } else {
            for _ in 0..config.num_particles {
                spawn_gas_particle(
                    substrate,
                    interner,
                    terrain_objects,
                    rng,
                    native_unique_ids_slot,
                    lifecycle_test_events,
                    projectiles,
                    waves,
                    resolved_terrain.as_ref(),
                    smudge_grid_slot.as_ref(),
                    alpha_shapes,
                    kind,
                    glam::IVec3::new(coord.x, coord.y, coord.z),
                    rules,
                );
            }
        }
    }
    if !(config.scorch || config.crater) {
        return;
    }
    let (Some(stored), Some(coord)) = (
        substrate.anims.get(id).map(|anim| anim.world_coord),
        anim_absolute_coord(
            &substrate.entities,
            &substrate.anims,
            resolved_terrain.as_ref(),
            id,
        ),
    ) else {
        return;
    };
    let stored = crate::sim::projectile::ProjectileCoord::new(stored.x, stored.y, stored.z);
    let ground = crate::sim::projectile::projectile_ground_z(
        resolved_terrain.as_ref(),
        &effective_shared_cell_dummy(resolved_terrain.as_ref(), shared_cell_dummy),
        stored,
    );
    if stored.z.wrapping_sub(ground) >= ANIM_MIDDLE_MAX_HEIGHT {
        return;
    }

    let (width, height) = substrate
        .anims
        .get(id)
        .and_then(|anim| rules.art().get(interner.resolve(anim.type_id)))
        .map_or((30, 30), |entry| {
            (i32::from(entry.frame_width), i32::from(entry.frame_height))
        });
    let marks = crate::sim::combat::smudge_dispatch::AnimMiddleMarks {
        scorch: config.scorch,
        crater: config.crater,
        force_big_craters: config.force_big_craters,
        width,
        height,
    };
    let coord = crate::sim::smudge_grid::SimCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    };

    if let Some(smudge) = place_smudge_request(
        object_placement_scope_depth,
        &mut substrate.next_stable_object_id,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        &*terrain_objects,
        ore_growth_config,
        ore_growth_state,
        rng,
        native_unique_ids_slot,
        resolved_terrain,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        binary_frame,
        rules,
        overlay_registry,
        crate::sim::combat::SmudgeSpawnRequest::AnimMiddle { coord, marks },
    ) {
        substrate
            .anims
            .push_follow_up(AnimFollowUp::RetireSmudge(smudge));
    }
}

fn ares_spawn_particles_around(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    id: AnimId,
    kind: crate::rules::particle_type::ParticleTypeId,
    config: &AnimTypeRuntimeConfig,
    rules: &RuleSet,
) {
    use crate::util::native_x87::NativeF64Bits as Bits;
    let Some(coord) = anim_absolute_coord(&substrate.entities, &substrate.anims, terrain, id)
    else {
        return;
    };
    let floor = |terrain: Option<&ResolvedTerrainGrid>,
                 shared_cell_dummy: &SharedCellDummy,
                 x: i32,
                 y: i32,
                 z: i32| {
        crate::sim::projectile::projectile_ground_z(
            terrain,
            &effective_shared_cell_dummy(terrain, shared_cell_dummy),
            crate::sim::projectile::ProjectileCoord::new(x, y, z),
        )
    };
    let height = coord
        .z
        .wrapping_sub(floor(terrain, shared_cell_dummy, coord.x, coord.y, coord.z));
    let load = |value: f64| {
        X87Chop53::load_f64(Bits::from_bits(value.to_bits())).expect("finite constant")
    };
    let store = |value| f64::from_bits(X87Chop53::store_f64(value).map_or(0, Bits::bits));
    let count = config.num_particles;
    let step =
        X87Chop53::div(load(6.283185307179586), X87Chop53::load_i32(count)).map_or(0.0, store);
    let [minimum, maximum] = config.ares_spawns_particle_range;
    let mut angle = 0.0;
    for _ in 0..count {
        let distance = rng
            .next_range_i32_inclusive(minimum, maximum)
            .wrapping_abs();
        let value = rng.next_range_i32_inclusive(1, 0x7FFF_FFFF);
        let radians = store(X87Chop53::add(
            X87Chop53::mul(
                X87Chop53::mul(X87Chop53::load_i32(value), load(4.656612873077393e-10)),
                load(step),
            ),
            load(angle),
        ));
        let (cos, sin) = (libm::cos(radians), libm::sin(radians));
        let along = |trig: f64| {
            ares_truncate_x87(X87Chop53::mul(X87Chop53::load_i32(distance), load(trig)))
        };
        let x = along(cos).wrapping_add(coord.x);
        let y = coord.y.wrapping_sub(along(sin));
        let z = floor(terrain, shared_cell_dummy, x, y, coord.z).wrapping_add(height);
        spawn_gas_particle(
            substrate,
            interner,
            terrain_objects,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            waves,
            terrain,
            smudge_grid,
            alpha_shapes,
            kind,
            glam::IVec3::new(x, y, z),
            rules,
        );
        angle = store(X87Chop53::add(load(angle), load(step)));
    }
}

pub(super) fn switch_anim_type(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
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
    id: AnimId,
    next: &str,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {

    let Some(config) = rules.art().anim_runtime_config(next) else {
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
            id,
            rules,
        );
        return;
    };
    let Some((effective_end, effective_loop_end)) = effective_bounds(config) else {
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
            id,
            rules,
        );
        return;
    };
    let type_id = interner.intern(next);
    let rate_reload = Simulation::choose_anim_rate(session, &mut *rng, config);
    let frame_timer = CdTimer::started(session.binary_frame() as i32, i32::from(rate_reload));
    let stop_sound_id = config
        .stop_sound
        .as_deref()
        .map(|sound| interner.intern(sound));

    substrate.anims.note_look(id);
    if let Some(anim) = substrate.anims.get_mut(id) {
        anim.type_id = type_id;
        anim.damage_accumulator = NativeF64Bits::POSITIVE_ZERO;
        anim.effective_end = effective_end;
        anim.effective_loop_end = effective_loop_end;
        anim.stop_sound_id = stop_sound_id;

        anim.runtime.current_frame = config.start;
        anim.runtime.delay_remaining = 0;
        anim.runtime.rate_reload = rate_reload;
        anim.runtime.frame_timer = frame_timer;
        anim.runtime.loop_remaining = native_loop_remaining(config.loop_count, 1);
        anim.runtime.first_ai_guard = false;
        anim.runtime.inactive = false;
    }
    anim_start(
        object_placement_scope_depth,
        substrate,
        &*interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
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
        session.binary_frame(),
        id,
        config,
        rules,
        overlay_registry,
    );
}

fn deals_frame_damage(config: &AnimTypeRuntimeConfig, anim: &AnimObject) -> bool {
    f64::from_bits(config.damage.bits()) > 0.0 && anim.bounce.is_none()
}

fn reaches_middle(config: &AnimTypeRuntimeConfig, anim: &AnimObject) -> bool {
    middle_frame(config)
        .is_some_and(|middle| config.start.wrapping_add(anim.runtime.current_frame) == middle)
        && anim.bounce.is_none()
}

pub(crate) const ANIM_MIDDLE_MAX_HEIGHT: i32 = 30;

pub(super) fn middle_frame(config: &AnimTypeRuntimeConfig) -> Option<i32> {

    if !config.art_body_read {
        return None;
    }
    config
        .middle_frame
        .or_else(|| config.raw_shp_frame_count.map(|raw| raw / 2))
        .filter(|&middle| middle != 0)
}

pub(super) fn native_loop_remaining(loop_count: i32, constructor_loop: i32) -> u8 {

    let constructor_factor = if constructor_loop > 1 {
        constructor_loop as u8
    } else {
        1
    };
    (loop_count as u8).wrapping_mul(constructor_factor).max(1)
}

fn ares_truncate(value: f64) -> i32 {
    X87Chop53::load_f64(NativeF64Bits::from_bits(value.to_bits()))
        .map_or(i32::MIN, ares_truncate_x87)
}

fn ares_truncate_x87(value: crate::util::native_x87::X87Value) -> i32 {
    X87Chop53::ftol_i64(value)
        .ok()
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or(i32::MIN)
}

pub(super) fn trailer_cadence_matches(binary_frame: u64, separation: i32, ares: bool) -> bool {
    if ares && separation < 1 {
        return false;
    }
    separation == 1 || (separation != 0 && (binary_frame as i32).wrapping_rem(separation) == 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AnimBoundary {
    Continue,
    Bounce,
    Loop,
    Complete,
}

pub(super) fn advance_anim_boundary(
    anim: &mut AnimObject,
    config: &AnimTypeRuntimeConfig,
) -> AnimBoundary {
    let stage = anim.runtime.current_frame;
    let last_loop = anim.runtime.loop_remaining <= 1;
    let loop_end = anim.effective_loop_end.wrapping_sub(config.start);

    if config.ping_pong
        && if last_loop {
            stage >= anim.effective_end || stage == 0
        } else {
            stage >= loop_end || stage == config.start
        }
    {
        anim.runtime.frame_step = anim.runtime.frame_step.wrapping_neg();
        return AnimBoundary::Bounce;
    }

    let reverse = config.reverse || anim.runtime.constructor_reverse;
    let upper_end = if last_loop {
        anim.effective_end
    } else {
        loop_end
    };

    if !(stage >= upper_end
        || (config.shadow && !reverse && stage >= loop_end)
        || (reverse && stage <= 0))
    {
        return AnimBoundary::Continue;
    }
    if anim.runtime.loop_remaining != 0 && anim.runtime.loop_remaining != u8::MAX {
        anim.runtime.loop_remaining -= 1;
    }
    if anim.runtime.loop_remaining == 0 {
        return AnimBoundary::Complete;
    }

    anim.runtime.current_frame = if reverse {
        anim.effective_loop_end
    } else {
        config.loop_start.wrapping_sub(config.start)
    };
    AnimBoundary::Loop
}
