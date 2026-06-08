use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::movement::air_movement::current_fly_height;
use crate::sim::rocking::RockingState;
use crate::sim::world::FrameEffects;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

use super::{Simulation, UninitContext};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::combat::destruction_effects::admit_death_anim;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::leave_team;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::logic_objects::destroy_unfired_projectile;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::lifecycle::unmark_entity_remove;
use crate::sim::world::sim_map_services::map_cell_in_bounds;
use crate::sim::world::sim_object_admission::construct_projectile;

const SIDEWAYS_SPREAD: NativeF64Bits = NativeF64Bits::from_bits(0x3fc3_3333_3333_3333);

const SPIN_TENTH: NativeF64Bits = NativeF64Bits::from_bits(0x3fb9_9999_9999_999a);

fn spin_rate(draw: i32, spread: NativeF64Bits, floor: Option<NativeF64Bits>) -> SimFixed {
    let unit = X87Chop53::mul(
        X87Chop53::load_i32(draw),
        X87Chop53::load_f64(crate::util::native_random::RANDOM_RANGED_UNIT_SCALE)
            .expect("the RandomRanged unit scale is a finite constant"),
    );
    let mut value = X87Chop53::mul(
        unit,
        X87Chop53::load_f64(spread).expect("the spin spread is a finite constant"),
    );
    if let Some(floor) = floor {
        value = X87Chop53::add(
            value,
            X87Chop53::load_f64(floor).expect("the spin floor is a finite constant"),
        );
    }
    let stored = X87Chop53::store_f32(value).expect("a spin rate is a finite f32");
    SimFixed::from_num(f32::from_bits(stored.bits()))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrashLatch {
    crashing: bool,
    seen: bool,
}

impl CrashLatch {

    pub const fn is_crashing(self) -> bool {
        self.crashing
    }

    pub const fn seen(self) -> bool {
        self.seen
    }

    pub(crate) fn raise(&mut self) {
        self.crashing = true;
    }

    pub(crate) fn lower(&mut self) {
        self.crashing = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_crashing_for_test(&mut self, crashing: bool) {
        self.crashing = crashing;
    }
}

impl Simulation {

    pub(crate) fn foot_crash(
        &mut self,
        id: u64,
        attacker: Option<u64>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if current_fly_height(entity, self.resolved_terrain.as_ref()) <= 0 {
            return false;
        }
        if entity.health.current() > 0 {
            let mut context = UninitContext::new(rules).with_effects(frame_effects);
            if attacker.is_some() {
                self.dispatch_object_tag_event(id, 38, Some(id), None, context.reborrow());
            }
            if self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.is_object_alive())
            {
                self.dispatch_object_tag_event(id, 41, Some(id), None, context.reborrow());
            }
            if attacker.is_some()
                && self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.is_object_alive())
            {
                self.dispatch_object_tag_event(id, 41, Some(id), attacker, context.reborrow());
            }
            if self
                .substrate
                .entities
                .get(id)
                .is_none_or(|entity| !entity.is_object_alive())
            {
                return true;
            }

            self.record_the_kill(
                id,
                crate::sim::combat::KillSource::Techno(attacker),
                crate::sim::combat::KillCallback::Terminal,
                context,
            );
            if self
                .substrate
                .entities
                .get(id)
                .is_none_or(|entity| !entity.is_object_alive())
            {
                return true;
            }
            if let Some(entity) = self.substrate.entities.get_mut(id)
                && !entity.lift.swap_active()
            {
                entity.health.set(0);
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.crash.raise();
        }
        crate::sim::radio::transmit_object_message_to_contact(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
        self.stun(id, UninitContext::new(rules).with_effects(frame_effects));
        self.kill_passengers(
            id,
            attacker,
            UninitContext::new(rules).with_effects(frame_effects),
        );

        let crash_spin = if rules.ares() {
            self.substrate
                .entities
                .get(id)
                .and_then(|entity| self.object_type(entity.type_ref(), rules))
                .is_none_or(|object| object.techno_combat().movement().crash_spin())
        } else {
            true
        };
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() != EntityCategory::Infantry)
            && crash_spin
            && !object_placement_scope_active(*self.object_placement_scope_depth)
        {
            let sideways = self.scenario_rng.next_range_i32_inclusive(0, 0x7FFF_FFFE);
            let sign = self.scenario_rng.next_range_i32_inclusive(0, 1);
            let forwards = self.scenario_rng.next_range_i32_inclusive(0, 0x7FFF_FFFE);
            let mut vel_sideways = spin_rate(sideways, SIDEWAYS_SPREAD, Some(SPIN_TENTH));
            if sign == 0 {
                vel_sideways = -vel_sideways;
            }
            let vel_forwards = spin_rate(forwards, SPIN_TENTH, None);
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                RockingState::spin_for_crash(&mut entity.rocking, vel_sideways, vel_forwards);
            }
        }
        self.detach_all_pointer_expired(id, rules, frame_effects);
        true
    }

    pub(super) fn fly_crash_fall(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let terrain = self.resolved_terrain.as_ref();
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if entity.health.current() != 0 || current_fly_height(entity, terrain) == 0 {
            return false;
        }
        let location = crate::sim::movement::ground_pose::object_location(entity, terrain);

        let cell = ((location.x / 256) as i16, (location.y / 256) as i16);
        let placed =
            map_cell_in_bounds(self.playfield_bounds(), self.playfield_size_height(), cell);
        let Some(runtime) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|entity| entity.locomotor.as_mut())
            .and_then(|locomotor| locomotor.fly_runtime_mut())
        else {
            return false;
        };
        let counter = runtime.advance_fall(true);
        if placed {
            let mut context = UninitContext::new(rules).with_effects(frame_effects);
            self.substrate.display.remove(id);
            unmark_entity_remove(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &mut self.lifecycle_test_events,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.structure_navigation_cells,
                &mut self.resolved_terrain,
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                id,
                context.reborrow(),
            );
            let dropped = crate::sim::components::DriveCoord {
                z: location.z.wrapping_sub(counter),
                ..location
            };
            crate::sim::movement::ground_pose::foot_set_location(
                &mut self.substrate.entities,
                id,
                dropped,
                rules,
                &self.interner,
            );
            self.mark_entity_put(id, context);
            Self::submit_entity_display(
                &self.interner,
                &mut self.substrate,
                &self.resolved_terrain,
                id,
                rules,
                None,
            );
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        current_fly_height(entity, self.resolved_terrain.as_ref()) <= 0
    }

    pub(crate) fn fly_crash_impact(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self.substrate.entities.contains(id) {
            return false;
        }
        self.substrate.aircraft_tracker_remove(id);
        set_object_height(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            0,
            rules,
            frame_effects,
        );
        let bridge_state_changed =
            self.fire_death_weapon(id, rules, overlay_registry, frame_effects);
        Self::play_crash_impact_sound(
            &self.interner,
            &self.substrate,
            &mut self.sound_events,
            &self.resolved_terrain,
            id,
            rules,
        );
        self.uninit_with_context(id, UninitContext::new(rules).with_effects(frame_effects));
        bridge_state_changed
    }

    pub(crate) fn jumpjet_crash_impact(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let category = entity.category();
        debug_assert!(matches!(
            category,
            EntityCategory::Unit | EntityCategory::Aircraft
        ));
        let lifted = entity.lift.swap_active();
        let (crashable, balloon_hover) = self
            .object_type(entity.type_ref(), rules)
            .map_or((false, false), |object| {
                (object.crashable, object.balloon_hover)
            });
        self.substrate.aircraft_tracker_remove(id);
        let bridge_state_changed = if category == EntityCategory::Aircraft {
            if lifted {
                self.falling_damage(
                    id,
                    &rules.bridge_warheads.c4_name,
                    rules,
                    overlay_registry,
                    frame_effects,
                )
            } else {
                false
            }
        } else if crashable {
            set_object_height(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.building_upgrade_art_names,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.structure_navigation_cells,
                &mut self.resolved_terrain,
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                0,
                rules,
                frame_effects,
            );
            let bridge_state_changed = if balloon_hover || rules.npatch_fixes() {
                self.fire_death_weapon(id, rules, overlay_registry, frame_effects)
            } else {
                self.unit_death_explosion(
                    rules,
                    id,
                    &mut Vec::new(),
                    overlay_registry,
                    frame_effects,
                );
                false
            };
            self.uninit_with_context(id, UninitContext::new(rules).with_effects(frame_effects));
            bridge_state_changed
        } else if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.lift.swap_active())
        {
            self.falling_damage(
                id,
                &rules.bridge_warheads.crush_name,
                rules,
                overlay_registry,
                frame_effects,
            )
        } else {

            false
        };

        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.seldom.drop_credit.forget();
        }
        bridge_state_changed
    }

    fn falling_damage(
        &mut self,
        id: u64,
        ground_warhead: &str,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53, NativeF32Bits};
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let combat = &rules.combat_damage;
        let base = if combat.current_strength_damage {
            entity.health.current()
        } else {
            self.object_type(entity.type_ref(), rules)
                .map_or(0, |object| object.strength)
        };
        let damage = MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::mul(
            MaskedX87Chop53::load_i32(base),
            MaskedX87Chop53::load_f32(NativeF32Bits::from_bits(
                combat.falling_damage_multiplier.to_bits(),
            )),
        ))
        .max(0);
        let attacker = entity.seldom.drop_credit.manipulated_by().unwrap_or(id);
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            self.resolved_terrain.as_ref(),
        );
        let height = crate::sim::movement::air_movement::current_fly_height(
            entity,
            self.resolved_terrain.as_ref(),
        );
        let weapon = combat
            .death_weapon
            .as_deref()
            .and_then(|weapon| rules.weapon(weapon));
        let ground_warhead = self.interner.intern(ground_warhead);
        let c4 = self.interner.intern(&rules.bridge_warheads.c4_name);
        let mut bridge_state_changed = false;
        for (index, (warhead, z)) in [
            (ground_warhead, coords.z.wrapping_sub(height)),
            (c4, coords.z),
        ]
        .into_iter()
        .enumerate()
        {
            if index == 1 {
                self.record_manipulated_kill(
                    id,
                    id,
                    UninitContext::new(rules).with_effects(effects),
                );
            }
            if let Some(weapon) = weapon {
                let payload = crate::sim::projectile::ProjectilePayload::new(
                    damage,
                    warhead,
                    weapon
                        .projectile
                        .as_deref()
                        .map(|kind| self.interner.intern(kind)),
                    true,
                );

                let bullet_id = construct_projectile(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &self.houses,
                    self.session.binary_frame(),
                    attacker,
                    crate::sim::projectile::ProjectileTarget::Entity(id),
                    payload,
                    rules,
                );
                let bullet = self
                    .projectiles
                    .get(bullet_id)
                    .expect("constructed falling Bullet");
                let detonation = crate::sim::projectile::ProjectileDetonation {
                    projectile_id: bullet_id,
                    source_id: bullet.source_id(),
                    target: bullet.target(),
                    impact: crate::sim::projectile::ProjectileCoord::new(coords.x, coords.y, z),
                    payload: bullet.payload(),
                    reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
                };
                bridge_state_changed |= self.commit_logic_projectile_detonations(
                    rules,
                    registry,
                    &[detonation],
                    effects,
                );

                destroy_unfired_projectile(
                    &self.substrate.display,
                    &mut self.substrate.call_follow_ups,
                    &mut self.substrate.pending_delete,
                    &self.projectiles,
                    bullet_id,
                );
                self.apply_call_follow_ups(rules, effects);
            }
        }
        if self.substrate.entities.contains(id) {
            self.uninit_with_context(id, UninitContext::new(rules).with_effects(effects));
        }
        bridge_state_changed
    }

    fn fire_death_weapon(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        crate::sim::combat::death_weapon_detonation(
            &mut self.interner,
            &self.substrate,
            &self.resolved_terrain,
            id,
            rules,
        )
        .is_some_and(|detonation| {
            self.commit_logic_projectile_detonations(
                rules,
                overlay_registry,
                &[detonation],
                frame_effects,
            )
        })
    }

    fn play_crash_impact_sound(
        interner: &StringInterner,
        substrate: &ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let water = resolved_terrain
            .as_ref()
            .and_then(|terrain| terrain.cell(entity.position.rx(), entity.position.ry()))
            .is_some_and(|cell| {
                cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
            });
        let object = interner.object_type(entity.type_ref(), rules);
        let sound = if water {
            object
                .and_then(|object| object.impact_water_sound.as_deref())
                .or(rules.general.impact_water_sound.as_deref())
        } else {
            object
                .and_then(|object| object.impact_land_sound.as_deref())
                .or(rules.general.impact_land_sound.as_deref())
        };
        if let Some(sound_id) = sound {
            let event = super::SimSoundEvent::voc_at(rules.sound_name(sound_id), &entity.position);
            sound_events.emit(event);
        }
    }

    pub(crate) fn crash_edge_sounds(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        session: &ScenarioSession,
        houses: &Houses,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        if entity.crash.crashing == entity.crash.seen {
            return;
        }
        if entity.crash.crashing {

            sound_events.emit(super::SimSoundEvent::ObjectSoundReleased { owner: id });
            let entity = substrate.entities.get(id).expect("checked above");
            let owner = entity.owner();
            let object = interner.object_type(entity.type_ref(), rules);
            let voice = object.and_then(|object| object.voice_crashing.as_deref());
            let crashing_sound = object.and_then(|object| object.crashing_sound.as_deref());

            let magnetron_drop =
                rules.npatch_fixes() && entity.seldom.drop_credit.being_manipulated();
            if let Some(voice) = voice
                && Simulation::is_human_player(session, houses, owner)
                && !magnetron_drop
            {
                sound_events.emit(super::SimSoundEvent::voc_at(
                    rules.sound_name(voice),
                    &entity.position,
                ));
            }
            if let Some(sound) = crashing_sound
                && !magnetron_drop
            {
                let world = Self::movement_sound_world(entity);
                sound_events.emit(super::SimSoundEvent::AnimationStarted {
                    anim_id: id,
                    sound_id: rules.sound_name(sound),
                    world,
                });
            }
        }
        if let Some(entity) = substrate.entities.get_mut(id) {

            if !entity.crash.crashing && !entity.move_sound.is_active() {
                sound_events.emit(super::SimSoundEvent::ObjectSoundReleased { owner: id });
            }
            entity.crash.seen = entity.crash.crashing;
        }
    }
}

pub(crate) fn aircraft_crash_smoke(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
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
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    use crate::util::native_x87::MaskedX87Ordering::{Less, Unordered};
    let terrain = resolved_terrain.as_ref();
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };

    if entity.category() != EntityCategory::Aircraft || !entity.lifecycle.object_alive() {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };

    let red = match entity
        .health
        .compare_ratio(object.strength, rules.general.condition_red)
    {
        Less => true,
        Unordered => !rules.ares(),
        _ => false,
    };
    if !red || current_fly_height(entity, terrain) <= 0 {
        return;
    }

    let (anim, threshold) = if rules.ares() {
        let Some(smoke) = object
            .techno_combat()
            .damage()
            .smoke(entity.health.current() > 0)
        else {
            return;
        };
        smoke
    } else {
        (

            crate::rules::effect_asset_catalog::AIRCRAFT_SMOKE_ANIM,
            if entity.health.current() != 0 { 10 } else { 80 },
        )
    };
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    if rng.next_range_i32_inclusive(0, 99) >= threshold {
        return;
    }
    let type_id = interner.intern(anim);
    admit_death_anim(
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        type_id,
        crate::sim::combat::destruction_effects::DeathAnimSpawn::at(
            crate::sim::anim_class::AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            0,
        ),
    );
}

impl Simulation {

    pub(crate) fn kill_passengers(
        &mut self,
        transport: u64,
        attacker: Option<u64>,
        context: UninitContext<'_>,
    ) {
        self.kill_cargo_passengers(transport, attacker, true, context);
    }

    pub(crate) fn ares_kill_cargo(&mut self, transport: u64, context: UninitContext<'_>) {
        self.kill_cargo_passengers(transport, None, false, context);
    }

    fn kill_cargo_passengers(
        &mut self,
        transport: u64,
        attacker: Option<u64>,
        nested_by_self: bool,
        mut context: UninitContext<'_>,
    ) {
        loop {
            let Some(passenger) = self
                .substrate
                .entities
                .get_mut(transport)
                .and_then(|entity| entity.passenger_role_mut().cargo_mut())
                .and_then(|cargo| cargo.unload_first())
                .map(|(passenger, _size)| passenger)
            else {
                return;
            };

            leave_team(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                passenger,
                false,
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
            if let Some(entity) = self.substrate.entities.get_mut(passenger)
                && entity.passenger_role().inside_transport_id() == Some(transport)
            {
                entity.passenger_role_mut().clear_carrier_relation();
            }
            let nested = if nested_by_self {
                Some(passenger)
            } else {
                attacker
            };
            self.kill_cargo_passengers(passenger, nested, nested_by_self, context.reborrow());
            self.record_kill_and_uninit(passenger, attacker, context.reborrow());
        }
    }

    pub(crate) fn record_kill_and_uninit(
        &mut self,
        victim: u64,
        attacker: Option<u64>,
        mut context: UninitContext<'_>,
    ) {
        self.record_the_kill(
            victim,
            crate::sim::combat::KillSource::Techno(attacker),
            crate::sim::combat::KillCallback::Terminal,
            context.reborrow(),
        );
        self.uninit_with_context(victim, context);
    }
}
