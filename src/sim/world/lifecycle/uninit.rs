use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::world::substrate::{DeferredDeleteTicket, ObjectKind};
use crate::sim::world::{CallFollowUps, FrameEffects, Simulation};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{LifecycleOutput, UninitContext};
use crate::rules::sound_ini::SoundReference;
use crate::sim::anim_class::AnimStore;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::clear_all_building_anim_slots;
use crate::sim::entity_store::EntityStore;
#[cfg(feature = "phobos")]
use crate::sim::house_tracking::phobos_tracking_begin_uninit;
#[cfg(feature = "phobos")]
use crate::sim::house_tracking::phobos_tracking_end_uninit;
use crate::sim::houses::Houses;
use crate::sim::light_sources::LightingSources;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::passenger::pop_cargo_head;
use crate::sim::production::ProductionState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::leave_team;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::delete_live_tag;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::DeferredDeleteQueue;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::LogicVector;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::alpha_shape::delete_alpha_shape;
use crate::sim::world::alpha_shape::delete_anim_alpha_shape;
use crate::sim::world::disk_laser::destroy_disk_laser;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::PhobosLimboControl;
use crate::sim::world::lifecycle::detach::run_represented_uninit_pre_hook;
use crate::sim::world::lifecycle::logic_objects::classify_object;
use crate::sim::world::lifecycle::logic_objects::conceal_anim;
use crate::sim::world::lifecycle::logic_objects::conceal_particle_system;
use crate::sim::world::lifecycle::logic_objects::unregister_logic_object;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::lifecycle::pointer_expiry::notify_anim_pointer_expired;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::object_sound::drop_object_custom_sound;
use crate::sim::world::planning::destroy_planning_token;
use crate::sim::world::spotlight::SpotlightStore;
use crate::sim::world::spotlight::finish_spotlight_retirement;
use crate::sim::world::spotlight::spotlight_alive;
use crate::sim::world::world_spawn::entity_object_type;

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn uninit(&mut self, stable_id: u64) {
        self.uninit_with_context(stable_id, UninitContext::default());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn uninit_with_rules(&mut self, stable_id: u64, rules: &RuleSet) {
        self.uninit_with_context(stable_id, UninitContext::new(rules));
    }

    pub fn uninit_with_context(&mut self, stable_id: u64, mut context: UninitContext<'_>) {
        if classify_object(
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
            stable_id,
        ) == Some(ObjectKind::Terrain)
        {
            self.retire_non_entity_object(stable_id, context);
            return;
        }
        let Some(kind) = classify_uninit_kind(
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
            stable_id,
        ) else {
            return;
        };
        if kind == ObjectKind::Entity {
            self.run_entity_uninit_pre_hook(stable_id, &mut context);
        }

        Self::bomb_defuse(
            &mut self.substrate,
            &mut self.bombs,
            &mut self.sound_events,
            stable_id,
        );
        self.notify_pointer_expired(stable_id, context.reborrow());
        self.finish_uninit_kind(stable_id, kind, context);
        queue_uninit_delete(
            &mut self.substrate.phobos_limbo_control,
            &mut self.substrate.pending_delete,
            &mut self.lifecycle_test_events,
            stable_id,
            kind,
        );
    }
}

fn classify_uninit_kind(
    logic: &LogicVector,
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &crate::sim::world::SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> Option<ObjectKind> {
    match classify_object(
        logic,
        entities,
        anims,
        voxel_anims,
        spotlights,
        particle_systems,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    ) {
        Some(
            kind @ (ObjectKind::Entity
            | ObjectKind::Spotlight
            | ObjectKind::Smudge
            | ObjectKind::VoxelAnim),
        ) => Some(kind),
        Some(ObjectKind::Particle) if particle_systems.detached_particle(stable_id).is_some() => {
            Some(ObjectKind::Particle)
        }

        Some(
            ObjectKind::Particle
            | ObjectKind::Anim
            | ObjectKind::ParticleSystem
            | ObjectKind::Terrain
            | ObjectKind::Projectile
            | ObjectKind::Wave,
        )
        | None => None,
    }
}

impl Simulation {
    fn run_entity_uninit_pre_hook(&mut self, stable_id: u64, context: &mut UninitContext<'_>) {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };

        let foot = matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        );
        if foot && entity.capture_manager().is_some() {
            self.free_all_captures(
                stable_id,
                context.rules(),
                context.registry(),
                context.effects(),
            );
        }

        if foot
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.lift.target().is_some())
        {
            self.release_locomotor(
                stable_id,
                true,
                context.rules(),
                context.registry(),
                context.effects(),
            );
        }

        if foot {
            leave_team(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                stable_id,
                false,
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
        }

        run_represented_uninit_pre_hook(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            stable_id,
        );
        #[cfg(feature = "phobos")]
        phobos_tracking_begin_uninit(
            &self.substrate.entities,
            &mut self.substrate.phobos_limbo_control,
            &mut self.houses,
            stable_id,
        );

        self.kill_passengers(stable_id, None, context.reborrow());

        #[cfg(any(test, feature = "test-support"))]
        {
            let (object_alive, cell_marked) = self
                .substrate
                .entities
                .get(stable_id)
                .map(|entity| (entity.lifecycle.object_alive, entity.lifecycle.cell_marked))
                .unwrap_or((false, false));
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::UninitRemovalNotifyBoundary {
                    stable_id,
                    object_alive,
                    cell_marked,
                    resolvable: self.substrate.entities.contains(stable_id),
                },
            );
        }
    }

    fn finish_uninit_kind(&mut self, stable_id: u64, kind: ObjectKind, context: UninitContext<'_>) {
        match kind {
            ObjectKind::Spotlight => {
                self.notify_pointer_expired(stable_id, context);
                finish_spotlight_retirement(
                    &mut self.substrate,
                    &mut self.terrain_objects,
                    &mut self.projectiles,
                    &mut self.waves,
                    self.smudge_grid.as_ref(),
                    stable_id,
                );
            }
            ObjectKind::Smudge => {

                self.notify_pointer_expired(stable_id, context);
                self.smudge_grid.as_mut().unwrap().finish_uninit(stable_id);
            }
            ObjectKind::Particle => {
                let _ = self.object_conceal_with_context(stable_id, context);
                self.substrate
                    .particle_systems
                    .finish_particle_retirement(stable_id);
            }
            ObjectKind::VoxelAnim => {

                let _ = self.object_conceal_with_context(stable_id, context);
                if let Some(piece) = self.substrate.voxel_anims.get_mut(stable_id) {
                    piece.lifecycle_mut().object_alive = false;
                }
            }
            ObjectKind::Entity => {
                let _ = self.techno_limbo_with_context(stable_id, context);
                if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                    entity.lifecycle.object_alive = false;
                    entity.death.begin();
                }
            }
            ObjectKind::Anim
            | ObjectKind::ParticleSystem
            | ObjectKind::Terrain
            | ObjectKind::Projectile
            | ObjectKind::Wave => unreachable!("{kind:?} {stable_id} never reaches UnInit"),
        }
    }
}

fn queue_uninit_delete(
    phobos_limbo_control: &mut PhobosLimboControl,
    pending_delete: &mut DeferredDeleteQueue,
    lifecycle_test_events: &mut LifecycleTestEvents,
    stable_id: u64,
    _kind: ObjectKind,
) {
    #[cfg(not(feature = "phobos"))]
    let _ = phobos_limbo_control;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::UninitAliveCleared { stable_id },
    );

    pending_delete.queue_object(stable_id);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::PendingDeleteQueued { stable_id },
    );
    #[cfg(feature = "phobos")]
    if _kind == ObjectKind::Entity {
        phobos_tracking_end_uninit(&mut *phobos_limbo_control);
    }
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn despawn_entity(&mut self, stable_id: u64) {
        self.uninit(stable_id);
    }

    pub(crate) fn retire_particle_system(&mut self, stable_id: u64, context: UninitContext<'_>) {
        let ready = self
            .substrate
            .particle_systems
            .get(stable_id)
            .is_some_and(|system| {
                system.alive() && system.done_spawning() && system.particles().is_empty()
            });
        if !ready {
            return;
        }
        if crate::sim::particles::is_presented_particle_id(stable_id) {
            self.substrate.particle_systems.retire_presented(stable_id);
            return;
        }

        if !self
            .substrate
            .particle_systems
            .get(stable_id)
            .unwrap()
            .in_limbo()
        {
            self.notify_pointer_expired(stable_id, context);
            conceal_particle_system(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.projectiles,
                &mut self.waves,
                self.smudge_grid.as_ref(),
                stable_id,
            );
        }
        self.substrate.particle_systems.enter_limbo(stable_id);
        self.substrate.pending_delete.queue_object(stable_id);
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::PendingDeleteQueued { stable_id },
        );
    }

    pub(crate) fn delete_particle_system_now(
        &mut self,
        stable_id: u64,
        context: UninitContext<'_>,
    ) {
        if !self.substrate.particle_systems.contains_key(stable_id) {
            return;
        }
        self.substrate.pending_delete.remove_object(stable_id);

        self.finalize_and_remove_common(stable_id, context, 1);
    }
}

fn pending_object_is_ready(
    logic: &LogicVector,
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    let Some(kind) = classify_object(
        logic,
        entities,
        anims,
        voxel_anims,
        spotlights,
        particle_systems,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    ) else {
        return true;
    };
    match kind {
        ObjectKind::Spotlight => spotlight_alive(spotlights, stable_id) == Some(false),
        ObjectKind::Smudge => smudge_grid
            .and_then(|grid| grid.object(stable_id))
            .is_some_and(|smudge| !smudge.object_alive()),
        ObjectKind::Entity => entities
            .get(stable_id)
            .is_some_and(|entity| !entity.lifecycle.object_alive),

        ObjectKind::Anim => anims
            .get(stable_id)
            .is_some_and(|anim| !anim.in_logic_vector()),

        ObjectKind::ParticleSystem => particle_systems
            .get(stable_id)
            .is_some_and(|system| system.done_spawning() && system.particles().is_empty()),

        ObjectKind::Particle => particle_systems
            .detached_particle(stable_id)
            .is_some_and(|(_, alive)| !alive),
        ObjectKind::Terrain => terrain_objects
            .objects()
            .get(&stable_id)
            .is_some_and(|terrain| !terrain.object_alive() && !terrain.in_logic_vector()),
        ObjectKind::Projectile => projectiles
            .get(stable_id)
            .is_some_and(|projectile| !projectile.in_logic_vector()),
        ObjectKind::Wave => waves
            .get(stable_id)
            .is_some_and(|wave| !wave.in_logic_vector()),

        ObjectKind::VoxelAnim => voxel_anims
            .get(stable_id)
            .is_some_and(|piece| !piece.lifecycle().object_alive()),
    }
}

impl Simulation {

    pub(crate) fn scalar_delete_building_cargo(
        &mut self,
        building_id: u64,
        mut context: UninitContext<'_>,
        game_state: i32,
    ) {
        if object_placement_scope_active(*self.object_placement_scope_depth) {
            return;
        }

        while let Some(passenger) = pop_cargo_head(&mut self.substrate.entities, building_id) {
            if self.substrate.entities.contains(passenger) {
                self.finalize_and_remove_common(passenger, context.reborrow(), game_state);
            }
        }
    }

    pub(in crate::sim::world) fn finalize_and_remove_common(
        &mut self,
        stable_id: u64,
        mut context: UninitContext<'_>,
        game_state: i32,
    ) {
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
            stable_id,
        );
        if kind == Some(ObjectKind::Spotlight) {
            self.destroy_spotlight(stable_id, context);
            return;
        }
        let (foot, infantry) =
            self.run_common_destructor_pre_tracking(stable_id, &mut context, game_state, kind);
        self.run_building_destructor_hooks(stable_id, &mut context, game_state);
        self.run_common_destructor_tracking_and_class_teardown(
            stable_id,
            &mut context,
            game_state,
            foot,
            infantry,
        );
        self.run_common_destructor_shared_teardown(stable_id, &mut context, kind);
        let removed = remove_finalized_object(
            &mut self.substrate,
            &mut self.production,
            &mut self.terrain_objects,
            &mut self.lifecycle_outputs,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.active_wave_links,
            &mut self.smudge_grid,
            &mut self.alpha_shapes,
            stable_id,
            &mut context,
            kind,
        );
        finish_common_object_removal(
            &mut self.lifecycle_test_events,
            &mut self.alpha_shapes,
            stable_id,
            &context,
            kind,
            removed,
        );
    }

    fn run_common_destructor_pre_tracking(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
        kind: Option<ObjectKind>,
    ) -> (bool, bool) {
        self.destroy_spotlight_for_parent(stable_id, context.reborrow());
        let (foot, infantry) = if kind == Some(ObjectKind::Entity) {
            self.run_entity_destructor_pre_tracking(stable_id, context, game_state)
        } else {
            (false, false)
        };
        self.run_non_entity_destructor_expiry(stable_id, context, game_state, kind);
        (foot, infantry)
    }

    fn run_entity_destructor_pre_tracking(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
    ) -> (bool, bool) {
        let foot = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() != EntityCategory::Structure);
        let infantry = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Infantry);

        let rules = context.rules();
        if (game_state as u8) != 0
            && let Some(owner) = self.substrate.entities.get(stable_id).and_then(|entity| {
                matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                )
                .then(|| entity_object_type(&self.interner, entity, rules))
                .flatten()
                .filter(|object| {
                    crate::sim::production::can_build(
                        &self.substrate.entities,
                        &self.interner,
                        &self.type_tech_levels,
                        &self.production,
                        &self.session,
                        &self.debug_tools,
                        &self.houses,
                        &self.trigger_runtime,
                        rules,
                        entity.owner(),
                        object,
                        false,
                        false,
                    ) == crate::sim::production::CanBuild::AtLimit
                })
                .map(|_| entity.owner())
            })
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }

        if (game_state as u8) != 0
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Aircraft)
        {
            self.kill_passengers(stable_id, None, context.reborrow());
        }
        if foot && (game_state as u8) != 0 {

            let rules = context.rules();
            if context.rules.ares()
                && let Some(owner) = self.substrate.entities.get(stable_id).and_then(|entity| {
                    rules
                        .is_ares_prerequisite_alternate(
                            entity.category().into(),
                            self.interner.resolve(entity.type_ref()),
                        )
                        .then_some(entity.owner())
                })
            {
                self.houses.request_house_tech_tree_recheck(owner);
            }
            leave_team(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                stable_id,
                false,
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
        }

        if infantry && (game_state as u8) != 0 {
            Self::remove_slave(&self.session, &mut self.substrate, stable_id);
        }
        (foot, infantry)
    }

    fn run_non_entity_destructor_expiry(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
        kind: Option<ObjectKind>,
    ) {
        if kind == Some(ObjectKind::ParticleSystem) {

            self.notify_pointer_expired(stable_id, context.reborrow());
            conceal_particle_system(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.projectiles,
                &mut self.waves,
                self.smudge_grid.as_ref(),
                stable_id,
            );
        }
        if kind == Some(ObjectKind::Particle) {

            self.notify_pointer_expired(stable_id, context.reborrow());
        }
        if kind == Some(ObjectKind::VoxelAnim) {

            self.notify_pointer_expired(stable_id, context.reborrow());
            if (game_state as u8) != 0 {
                self.object_conceal_with_context(stable_id, context.reborrow());
            }
        }
        if kind == Some(ObjectKind::Smudge) {

            self.notify_pointer_expired(stable_id, context.reborrow());
        }
        if kind == Some(ObjectKind::Terrain) {

            self.notify_pointer_expired(stable_id, context.reborrow());

            if (game_state as u8) != 0 {
                self.limbo_terrain_with_context(stable_id, context.reborrow());
            }
        }
        if kind == Some(ObjectKind::Projectile) {

            self.notify_pointer_expired(stable_id, context.reborrow());
        }
    }

    fn run_building_destructor_hooks(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
    ) {
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {

            self.sound_events
                .emit(super::SimSoundEvent::ObjectSoundReleased { owner: stable_id });

            self.notify_pointer_expired(stable_id, context.reborrow());

            self.techno_limbo_with_context(stable_id, context.reborrow());

            clear_all_building_anim_slots(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.fog,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                self.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                stable_id,
            );
            self.clear_building_damage_fire_slots(stable_id, context.rules());

            crate::sim::superweapon::recheck_owned_supers_on_building_destruction(
                self,
                context.rules(),
                stable_id,
                context.effects(),
                (game_state as u8) != 0,
            );

            Self::invalidate_unsampled_building_power(
                &self.substrate,
                &self.houses,
                &mut self.power_states,
                stable_id,
                (game_state as u8) != 0,
            );
        }
    }

    fn run_common_destructor_tracking_and_class_teardown(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
        foot: bool,
        infantry: bool,
    ) {
        unregister_techno_tracking(&mut self.substrate, &mut self.houses, stable_id, game_state);
        self.run_infantry_aircraft_destructor_limbo(stable_id, context, game_state, infantry);
        Self::delete_building_factory_at_destruction(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.production,
            stable_id,
            game_state,
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
        self.run_unit_destructor_class_teardown(stable_id, context, game_state);
        self.finish_foot_destructor_expiry(stable_id, context, foot, infantry);
    }
}

fn unregister_techno_tracking(
    substrate: &mut ObjectSubstrate,
    houses: &mut Houses,
    stable_id: u64,
    game_state: i32,
) {

    if (game_state as u8) != 0 {
        HouseTracking::unregister_object(&mut *substrate, &mut *houses, stable_id);
    }
}

impl Simulation {
    fn run_infantry_aircraft_destructor_limbo(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
        infantry: bool,
    ) {

        let aircraft = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Aircraft);
        if (infantry || aircraft) && (game_state as u8) != 0 {
            self.techno_limbo_with_context(stable_id, context.reborrow());
        }
    }

    fn delete_building_factory_at_destruction(
        entities: &EntityStore,
        call_follow_ups: &mut CallFollowUps,
        production: &ProductionState,
        stable_id: u64,
        game_state: i32,
    ) {

        if entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {
            crate::sim::production::delete_building_factory(
                call_follow_ups,
                production,
                stable_id,
                (game_state as u8) != 0,
            );
        }
    }

    fn run_unit_destructor_class_teardown(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
    ) {

        if (game_state as u8) != 0
            && !object_placement_scope_active(*self.object_placement_scope_depth)
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        {
            while let Some(passenger) = pop_cargo_head(&mut self.substrate.entities, stable_id) {
                if self.substrate.entities.contains(passenger) {
                    self.finalize_and_remove_common(passenger, context.reborrow(), game_state);
                }
            }
        }

        if (game_state as u8) != 0
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        {
            self.techno_limbo_with_context(stable_id, context.reborrow());
        }
    }

    fn finish_foot_destructor_expiry(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        foot: bool,
        infantry: bool,
    ) {
        if foot {

            self.notify_pointer_expired(stable_id, context.reborrow());
        }

        if infantry && let Some(entity) = self.substrate.entities.get_mut(stable_id) {
            entity.lifecycle.object_alive = false;
        }
    }

    fn run_common_destructor_shared_teardown(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        kind: Option<ObjectKind>,
    ) {
        self.release_common_destructor_runtime_state(stable_id, context);
        if kind == Some(ObjectKind::Entity) {
            self.release_entity_destructor_assets(stable_id, context);
        }
        release_object_registrations(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.fog,
            &mut self.lighting_sources,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.object_custom_sounds,
            &mut self.expiry_listeners,
            self.smudge_grid.as_ref(),
            &mut self.ares_tunnels,
            &mut self.alpha_shapes,
            &mut self.trigger_runtime,
            stable_id,
            context,
            kind,
        );
    }

    fn release_common_destructor_runtime_state(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
    ) {

        Self::bomb_defuse(
            &mut self.substrate,
            &mut self.bombs,
            &mut self.sound_events,
            stable_id,
        );
        self.team_script_vm.object_deleted(stable_id);
        Self::release_house_base_tracking(&self.substrate, &mut self.houses, stable_id);

        self.substrate.clear_foot_air_slot_at_destruction(stable_id);

        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() != EntityCategory::Structure)
        {
            self.sound_events
                .emit(super::SimSoundEvent::ObjectSoundReleased { owner: stable_id });
        }

        self.reset_parasite_grapple(stable_id, context.rules());

        Self::release_building_working_sound(
            &self.interner,
            &self.substrate,
            &mut self.sound_events,
            stable_id,
            context.rules(),
        );
        if context.rules.ares() {
            self.destroy_ares_attach_effects(stable_id, context.rules());
        }
    }

    fn release_entity_destructor_assets(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
    ) {

        destroy_planning_token(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.planning,
            stable_id,
        );
        self.free_slaves(
            stable_id,
            None,
            None,
            context.rules(),
            context.registry(),
            context.effects(),
        );

        self.sound_events
            .emit(super::SimSoundEvent::UnitVoiceDestroyed { owner: stable_id });

        if let Some(anim) = self
            .substrate
            .entities
            .get_mut(stable_id)
            .and_then(|entity| entity.take_behind_anim())
        {
            self.destroy_anim_with_context(anim, context.rules());
        }
        if let Some(anim) = self
            .substrate
            .entities
            .get_mut(stable_id)
            .and_then(|entity| entity.take_deploy_anim())
        {
            self.destroy_anim_with_context(anim, context.rules());
        }
    }
}

fn release_object_registrations(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    object_custom_sounds: &mut std::collections::BTreeMap<u64, SoundReference>,
    expiry_listeners: &mut ExpiryListeners,
    smudge_grid: Option<&SmudgeGrid>,
    ares_tunnels: &mut AresTunnels,
    alpha_shapes: &mut AlphaShapes,
    triggers: &mut TriggerRuntime,
    stable_id: u64,
    context: &mut UninitContext<'_>,
    kind: Option<ObjectKind>,
) {
    lighting_sources.destroy_building_light(stable_id);
    if kind == Some(ObjectKind::Anim) {
        notify_anim_pointer_expired(
            &mut *substrate,
            &mut *projectiles,
            &mut *expiry_listeners,
            &mut *alpha_shapes,
            stable_id,
        );
        substrate.clear_damage_fire_anim_reference(stable_id);
        substrate.release_last_anim_owner_flag(stable_id);
        substrate.release_anim_owner_reference(stable_id);
        substrate.clear_building_anim_reference(stable_id);
        conceal_anim(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *projectiles,
            &mut *waves,
            smudge_grid,
            stable_id,
        );
    }

    triggers.finalize_object_trigger_tag_attachment(stable_id);


    substrate.display.remove(stable_id);
    fog.forget_sight_source(stable_id);

    fog.forget_fogged_live_object(stable_id);
    drop_object_custom_sound(&mut *object_custom_sounds, stable_id);

    if context.rules.ares() && kind == Some(ObjectKind::Entity) {
        ares_tunnels.forget(stable_id);
    }

    unregister_logic_object(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *projectiles,
        &mut *waves,
        smudge_grid,
        stable_id,
    );
}

fn remove_finalized_object(
    substrate: &mut ObjectSubstrate,
    production: &mut ProductionState,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    active_wave_links: &mut ActiveWaveLinks,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    context: &mut UninitContext<'_>,
    kind: Option<ObjectKind>,
) -> bool {
    match kind {
        Some(ObjectKind::Entity) => {
            substrate.remove_capture_manager(stable_id);
            substrate.remove_spawn_manager(stable_id);
            substrate.remove_slave_manager(stable_id);
            substrate.remove_cloak(stable_id);
            substrate.remove_miner(stable_id);
            let entity = substrate.entities.remove(stable_id);
            if entity
                .as_ref()
                .is_some_and(|entity| entity.category() == EntityCategory::Structure)
            {

                production.clear_primary_factory(stable_id);
            }
            entity.is_some()
        }
        Some(ObjectKind::Anim) => substrate.anims.remove(stable_id).is_some(),
        Some(ObjectKind::ParticleSystem) => {
            let system = substrate.particle_systems.finalize_remove(stable_id);
            if let Some(system) = system.as_ref() {

                for particle in system.particles() {
                    let id = particle.stable_id();
                    substrate.conceal_particle(id);

                    alpha_shapes.pointer_expired(id);
                    delete_alpha_shape(&mut *alpha_shapes, id, context.rules());
                }
            }
            system.is_some()
        }
        Some(ObjectKind::Particle) => substrate
            .particle_systems
            .finalize_particle(stable_id)
            .is_some(),
        Some(ObjectKind::Terrain) => terrain_objects.remove(stable_id).is_some(),
        Some(ObjectKind::Projectile) => {
            let removed = projectiles.remove(stable_id).is_some();
            if removed {
                lifecycle_outputs.emit(LifecycleOutput::LineTrailDetached { stable_id });
            }
            removed
        }
        Some(ObjectKind::Wave) => {
            let wave = waves.remove(stable_id);
            if let Some(wave) = wave.as_ref()
                && let Some(owner_id) = wave.owner_id()
            {
                active_wave_links.unlink(owner_id, stable_id);
            }
            wave.is_some()
        }
        Some(ObjectKind::Smudge) => smudge_grid_slot
            .as_mut()
            .and_then(|grid| grid.finalize_remove(stable_id))
            .is_some(),
        Some(ObjectKind::VoxelAnim) => substrate.voxel_anims.remove(stable_id).is_some(),

        Some(ObjectKind::Spotlight) => false,

        None => false,
    }
}

fn finish_common_object_removal(
    lifecycle_test_events: &mut LifecycleTestEvents,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    context: &UninitContext<'_>,
    kind: Option<ObjectKind>,
    removed: bool,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;

    if removed {
        delete_alpha_shape(&mut *alpha_shapes, stable_id, context.rules());
    }
    debug_assert!(
        removed || kind.is_none(),
        "{kind:?} {stable_id} left no store at its destructor"
    );
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::FinalizedCommon { stable_id },
    );
}

impl Simulation {

    pub fn object_is_pending_delete(&self, stable_id: u64) -> bool {
        object_is_pending_delete(&self.substrate.pending_delete, stable_id)
    }
}

pub fn object_is_pending_delete(pending_delete: &DeferredDeleteQueue, stable_id: u64) -> bool {
    pending_delete.contains_object(&stable_id)
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn process_pending_delete(&mut self) {
        self.process_pending_delete_with(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut FrameEffects::default(),
            1,
            self.session.started(),
        );
    }

    pub fn process_pending_delete_with(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::PendingDeleteDrainStarted,
        );
        let mut index = 0;
        while let Some(ticket) = self.substrate.pending_delete.ticket(index) {
            if !pending_ticket_is_ready(
                &self.substrate.logic,
                &self.substrate.entities,
                &self.substrate.anims,
                &self.substrate.voxel_anims,
                &self.substrate.spotlights,
                &self.substrate.particle_systems,
                &self.terrain_objects,
                &self.load_objects,
                &self.projectiles,
                &self.waves,
                self.smudge_grid.as_ref(),
                ticket,
            ) {
                index += 1;
                continue;
            }

            self.substrate.pending_delete.remove(ticket);
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::DeferredDeleteSelected { ticket },
            );
            self.dispatch_pending_delete(ticket, rules, effects, game_state, started);
        }
        finish_pending_delete_drain(
            &mut self.substrate.anims,
            &mut self.substrate.pending_delete,
            &mut self.alpha_shapes,
        );
    }
}

fn pending_ticket_is_ready(
    logic: &LogicVector,
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &crate::sim::world::SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    load_objects: &LoadObjectLifecycle,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    ticket: DeferredDeleteTicket,
) -> bool {
    match ticket {
        DeferredDeleteTicket::Object(id) => pending_object_is_ready(
            logic,
            entities,
            anims,
            voxel_anims,
            spotlights,
            particle_systems,
            terrain_objects,
            projectiles,
            waves,
            smudge_grid,
            id,
        ),
        DeferredDeleteTicket::Overlay(id) => load_objects.queued_overlay_is_ready(id),

        DeferredDeleteTicket::Tag(_)
        | DeferredDeleteTicket::Trigger(_)
        | DeferredDeleteTicket::DiskLaser(_) => true,
    }
}

impl Simulation {
    fn dispatch_pending_delete(
        &mut self,
        ticket: DeferredDeleteTicket,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
    ) {
        match ticket {
            DeferredDeleteTicket::Object(id) => {
                self.finalize_and_remove_common(
                    id,
                    UninitContext::new(rules).with_effects(effects),
                    game_state,
                );
            }
            DeferredDeleteTicket::Overlay(id) => self.load_objects.destroy_queued_overlay(id),
            DeferredDeleteTicket::Tag(id) => delete_live_tag(
                &mut self.substrate.pending_delete,
                &self.interner,
                &mut self.houses,
                &mut self.trigger_runtime,
                self.session.binary_frame(),
                id,
                rules,
                game_state,
                started,
            ),
            DeferredDeleteTicket::Trigger(id) => self.trigger_runtime.delete_live_trigger(id),
            DeferredDeleteTicket::DiskLaser(id) => destroy_disk_laser(&mut self.disk_lasers, id),
        }
    }
}

fn finish_pending_delete_drain(
    anims: &mut AnimStore,
    pending_delete: &mut DeferredDeleteQueue,
    alpha_shapes: &mut AlphaShapes,
) {
    pending_delete.finish_drain();
    for anim in anims.drain_local_deletes() {
        delete_anim_alpha_shape(&mut *alpha_shapes, anim);
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn flush_pending_delete(&mut self) {
        self.process_pending_delete();
    }
}
