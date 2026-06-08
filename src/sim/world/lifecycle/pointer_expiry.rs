use std::ops::ControlFlow;

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileTarget;
use crate::sim::world::expiry_listeners::{ExpiryListeners, ListenerStores};
use crate::sim::world::substrate::ObjectKind;
use crate::sim::world::{FrameEffects, Simulation};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{
    LifecycleOutput, NULL_TARGET_CELL_SENTINEL, PointerExpiryControl, TargetingSweepReceipt,
    UninitContext, object_get_coords_cell,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::airstrike::airstrike_detach_preserves_target;
use crate::sim::anim_class::AnimStore;
use crate::sim::intern::StringInterner;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::spawn_manager::SpawnManagerStore;
use crate::sim::temporal::temporal_pointer_expired;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::alpha_shape::AlphaShapes;
use crate::sim::world::disk_laser::detach_disk_lasers;
use crate::sim::world::lifecycle::object_placement_scope_active;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::spotlight::SpotlightStore;
use crate::sim::world::spotlight::spotlight_alive;
use crate::sim::world::spotlight::spotlight_object_coord;
use crate::sim::world::techno_ai::release_batched_scan_pick;

impl Simulation {

    pub(in crate::sim::world) fn entity_expiry_holds(
        listener: &GameEntity,
        listener_id: u64,
        spawn_managers: &SpawnManagerStore,
        mut name: impl FnMut(u64),
    ) -> bool {
        let _ = Self::entity_expiry_names(listener, listener_id, spawn_managers, |id| {
            name(id);
            ControlFlow::Continue(())
        });
        Self::entity_expiry_reaches_all(listener)
    }

    fn entity_expiry_names(
        listener: &GameEntity,
        listener_id: u64,
        spawn_managers: &SpawnManagerStore,
        mut name: impl FnMut(u64) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        listener.held_anims().try_for_each(&mut name)?;
        for target in [
            listener.attack_target.target(),
            listener.seldom.suspended_attack_target.target(),
            listener.archive_target(),
        ] {
            if let Some(TargetKind::Entity(id)) = target {
                name(id)?;
            }
        }
        listener
            .seldom
            .radio_contacts
            .iter_live()
            .try_for_each(&mut name)?;
        listener
            .building
            .tesla_charge
            .chargers()
            .iter()
            .copied()
            .try_for_each(&mut name)?;
        if let Some(cargo) = listener.passenger_role().cargo() {
            cargo.passengers().iter().copied().try_for_each(&mut name)?;
        }
        listener
            .passenger_role()
            .occupants()
            .ids()
            .iter()
            .copied()
            .try_for_each(&mut name)?;
        let navigation = &listener.navigation;
        navigation
            .suspended_nav_com()
            .iter()
            .chain(navigation.nav_com().iter())
            .chain(navigation.nav_queue().iter())
            .chain(navigation.nav_list().iter())
            .filter_map(|target| target.object_id())
            .try_for_each(&mut name)?;
        [
            listener.unit_follower(),
            listener.passenger_role().inside_transport_id(),
            listener.passenger_role().transporter(),
            listener.pending_entry(),
            listener.seldom.spawn_owner_id.owner(),
            listener.seldom.fire_particle_system.system(),
            listener.seldom.spark_particle_system.system(),
            listener.seldom.railgun_particle_system.system(),
            listener.seldom.damage_smoke_system_id.system(),
            listener.ammo().and_then(|ammo| ammo.dock()),
            listener
                .building
                .pending_c4_detonation
                .pending()
                .and_then(|pending| pending.source_entity_id()),
            listener.lift.target(),
            listener.lift.source(),
            listener.seldom.drop_credit.manipulated_by(),
            listener.building.building_light.light(),
            listener.building.natural_particle_system.system(),
            listener.building.destroy_smoke_particle_system.system(),
        ]
        .into_iter()
        .flatten()
        .try_for_each(&mut name)?;
        listener
            .seldom
            .mega_mission
            .referenced_ids()
            .try_for_each(&mut name)?;
        listener
            .distributed_fire_references()
            .try_for_each(&mut name)?;

        if let Some(manager) = spawn_managers.get(listener_id) {
            manager.expiry_names().try_for_each(&mut name)?;
        }

        if let Some(manager) = listener.spawn_manager() {
            manager.expiry_names().try_for_each(&mut name)?;
        }
        if let Some(manager) = listener.capture_manager() {
            manager.victims().try_for_each(&mut name)?;
        }
        listener
            .temporal
            .warp_target()
            .into_iter()
            .try_for_each(name)
    }

    fn entity_expiry_reaches_all(listener: &GameEntity) -> bool {
        listener.seldom.airstrike.owns_manager() || listener.parasite.eater().is_some()
    }

    pub(in crate::sim::world) fn entity_expiry_listener_acts(
        listener: &GameEntity,
        listener_id: u64,
        expired_id: u64,
        spawn_managers: &SpawnManagerStore,
    ) -> bool {
        listener_id == expired_id
            || Self::entity_expiry_reaches_all(listener)
            || Self::entity_expiry_names(listener, listener_id, spawn_managers, |id| {
                if id == expired_id {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
            .is_break()
    }
}

#[cfg(any(test, feature = "test-support"))]
fn rng_cursors(rng: &SimRng, main_rng: &SimRng, mapgen_rng: &SimRng) -> [(u8, i32, i32); 3] {
    [
        rng.logical_state(),
        main_rng.logical_state(),
        mapgen_rng.logical_state(),
    ]
    .map(|view| (view.disabled, view.index_a, view.index_b))
}

#[cfg(any(test, feature = "test-support"))]
fn removal_listener_order(
    anims: &AnimStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid_slot: &Option<SmudgeGrid>,
    entities: Vec<u64>,
) -> Vec<(u64, ObjectKind)> {
    let mut listeners = Vec::new();
    for kind in ObjectKind::ALL {
        match kind {
            ObjectKind::Entity => listeners.extend(entities.iter().map(|&id| (id, kind))),
            ObjectKind::Anim => {
                listeners.extend(anims.iter().map(|(&id, _)| (id, kind)));
            }
            ObjectKind::ParticleSystem => {
                listeners.extend(particle_systems.iter().map(|(&id, _)| (id, kind)))
            }
            ObjectKind::Projectile => {
                listeners.extend(projectiles.iter().map(|(&id, _)| (id, kind)));
            }
            ObjectKind::Wave => {
                listeners.extend(waves.iter().map(|(&id, _)| (id, kind)));
            }
            ObjectKind::Terrain => {
                listeners.extend(terrain_objects.objects().keys().map(|&id| (id, kind)));
            }
            ObjectKind::Smudge => {
                if let Some(grid) = smudge_grid_slot {
                    listeners.extend(grid.objects().map(|(id, _)| (id, kind)));
                }
            }

            ObjectKind::VoxelAnim | ObjectKind::Particle | ObjectKind::Spotlight => {}
        }
    }

    listeners.sort_by_key(|&(stable_id, _)| stable_id);
    debug_assert!(
        listeners.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "object stable ID exists in more than one represented store"
    );
    listeners
}

impl Simulation {

    pub(crate) fn stop_all_targeting_on_detach(
        &mut self,
        detach_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        self.stop_all_targeting_target(TargetKind::Entity(detach_id), rules, effects);
    }

    pub(crate) fn stop_all_targeting_cell(
        &mut self,
        rx: u16,
        ry: u16,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> TargetingSweepReceipt {
        self.stop_all_targeting_target(TargetKind::Cell(rx, ry), rules, effects)
    }

    fn stop_all_targeting_target(
        &mut self,
        target: TargetKind,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> TargetingSweepReceipt {

        if let TargetKind::Entity(target_id) = target {
            release_batched_scan_pick(&mut self.scan_batch, target_id);
        }
        #[cfg(any(test, feature = "test-support"))]
        let mut cell_detaches = Vec::new();
        let mut listeners = EntityStore::descending_ids(|_| true);
        while let Some(listener_id) = listeners.next(&self.substrate.entities) {
            if let TargetKind::Entity(target_id) = target
                && airstrike_detach_preserves_target(&self.substrate, listener_id, target_id)
            {
                continue;
            }
            if !listener_targets(
                &self.substrate.entities,
                self.resolved_terrain.as_ref(),
                listener_id,
                target,
            ) {
                continue;
            }

            let restored = self
                .mission_restore_represented(listener_id, rules, effects)
                .unwrap_or_else(|error| {
                    log::error!("detach sweep: listener {listener_id} kept its override: {error}");
                    false
                });

            if let Some(listener) = self.substrate.entities.get_mut(listener_id) {
                crate::sim::aircraft::restart_patrol_after_restore(listener);
            }

            let target_cleared = listener_targets(
                &self.substrate.entities,
                self.resolved_terrain.as_ref(),
                listener_id,
                target,
            );
            if target_cleared {
                self.assign_target_represented(listener_id, None, rules, effects)
                    .expect("detach sweep listener remains present for the target clear");
            }

            let _ = restored;
            #[cfg(any(test, feature = "test-support"))]
            if matches!(target, TargetKind::Cell(..)) {
                cell_detaches.push(crate::sim::combat::combat_aoe::CellTargetDetach {
                    listener_id,
                    restored,
                    cleared: target_cleared,
                });
            }
            #[cfg(any(test, feature = "test-support"))]
            if let TargetKind::Entity(detach_id) = target {
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::DetachTargetingSweepVisited {
                        detach_id,
                        listener_id,
                        restored,
                        target_cleared,
                    },
                );
            }
        }
        self.team_script_vm
            .detach_target(target.into(), self.resolved_terrain.as_ref());
        TargetingSweepReceipt {
            #[cfg(any(test, feature = "test-support"))]
            cell_detaches,
        }
    }
}

fn listener_targets(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    listener_id: u64,
    target: TargetKind,
) -> bool {
    entities
        .get(listener_id)
        .and_then(|listener| listener.attack_target.target())
        .is_some_and(|held| {

            if let (TargetKind::Cell(..), TargetKind::Cell(..), Some(terrain)) =
                (held, target, resolved_terrain)
            {
                held.cell_identity(terrain) == target.cell_identity(terrain)
            } else {
                held == target
            }
        })
}

impl Simulation {

    pub(crate) fn expire_infantry_bridge_hut_targets(
        &mut self,
        hut_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {

        let mut listeners =
            EntityStore::descending_ids(|category| category == EntityCategory::Infantry);
        while let Some(listener_id) = listeners.next(&self.substrate.entities) {
            let Some(hut) = self.substrate.entities.get(hut_id) else {
                return;
            };
            let facts = (
                object_get_coords_cell(hut),
                hut.lifecycle.object_alive,
                hut.health.current(),
                hut.mission.current().known() == Some(crate::sim::mission::MissionType::Selling),
                hut.owner(),
            );
            self.notify_entity_pointer_expired(
                listener_id,
                hut_id,
                facts.0,
                facts.1,
                facts.2,
                facts.3,
                Some(facts.4),
                PointerExpiryControl::DetachAll,
                rules,
                effects,
            );

            crate::sim::spawn_manager::notify_pointer_expired(
                self,
                listener_id,
                hut_id,
                rules,
                effects,
            );
        }
    }

    pub(crate) fn shorten_passive_scan_timer(&mut self, id: u64) -> bool {
        shorten_passive_scan_timer(
            &mut self.substrate.entities,
            *self.object_placement_scope_depth,
            &mut self.scenario_rng,
            self.session.binary_frame(),
            id,
        )
    }
}

pub(crate) fn shorten_passive_scan_timer(
    entities: &mut EntityStore,
    object_placement_scope_depth: u32,
    rng: &mut SimRng,
    binary_frame: u32,
    id: u64,
) -> bool {
    let now = binary_frame;
    if object_placement_scope_active(object_placement_scope_depth)
        || entities
            .get(id)
            .is_none_or(|entity| entity.passive_scan.timer().remaining(now) <= 10)
    {
        return false;
    }
    let delay = rng.next_range_u32_inclusive(4, 8);
    entities
        .get_mut(id)
        .expect("queried passive timer owner remains present")
        .passive_scan
        .arm_timer(now, delay);
    true
}

impl Simulation {

    pub(in crate::sim::world) fn notify_entity_pointer_expired(
        &mut self,
        listener_id: u64,
        expired_id: u64,

        expired_get_coords_cell: Option<(u16, u16)>,
        expired_object_alive: bool,
        expired_health: i32,
        expired_is_selling: bool,
        expired_owner: Option<InternedId>,
        control: PointerExpiryControl,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {

        if self
            .substrate
            .entities
            .get(listener_id)
            .is_some_and(|listener| listener.parachute_animation() == Some(expired_id))
        {
            self.substrate
                .entities
                .get_mut(listener_id)
                .unwrap()
                .parachute_animation_expired(expired_id);
        }
        let Some(listener) = self.substrate.entities.get(listener_id) else {
            return;
        };
        let current_target_matches = listener
            .attack_target
            .target()
            .is_some_and(|target| matches!(target, TargetKind::Entity(id) if id == expired_id));
        let listener_owner = listener.owner();
        let mission_is_suspended =
            listener.mission.suspended() != crate::sim::mission::MissionId::NONE;

        let drops_contact =
            control == PointerExpiryControl::Uninit && listener.has_live_contact_with(expired_id);

        let drops_passenger = control == PointerExpiryControl::Uninit
            && listener
                .passenger_role()
                .cargo()
                .is_some_and(|cargo| cargo.passengers().contains(&expired_id));

        let drops_spawn_owner = listener.seldom.spawn_owner_id.owner() == Some(expired_id);

        let allow_clear = match control {
            PointerExpiryControl::Uninit => true,
            PointerExpiryControl::DetachAll => {
                !self.substrate.entities.contains(expired_id)
                    || !expired_get_coords_cell.is_some_and(|(rx, ry)| {
                        self.fog.has_sensor_for_house(listener_owner, rx, ry)
                    })
            }
        };

        let same_owner_exempt =
            control == PointerExpiryControl::DetachAll && expired_owner == Some(listener_owner);
        let clears_current_target = current_target_matches && allow_clear && !same_owner_exempt;

        if clears_current_target {
            shorten_passive_scan_timer(
                &mut self.substrate.entities,
                *self.object_placement_scope_depth,
                &mut self.scenario_rng,
                self.session.binary_frame(),
                listener_id,
            );
        }
        if (drops_contact || drops_passenger || drops_spawn_owner)
            && let Some(listener) = self.substrate.entities.get_mut(listener_id)
        {

            if drops_contact {
                listener.clear_live_contact_with(expired_id);
            }

            if drops_passenger && let Some(cargo) = listener.passenger_role_mut().cargo_mut() {
                let _ = cargo.disembark(expired_id);
            }
            if drops_spawn_owner {
                listener.seldom.spawn_owner_id.forget();
            }
        }

        if clears_current_target {
            self.assign_target_represented(listener_id, None, rules, effects)
                .expect("expiry listener remains present");
            if mission_is_suspended {

                if let Err(error) = self.mission_restore_represented(listener_id, rules, effects) {
                    log::error!("expiry: listener {listener_id} kept its override: {error}");
                }

                if let Some(listener) = self.substrate.entities.get_mut(listener_id) {
                    crate::sim::aircraft::restart_patrol_after_restore(listener);
                }
            }
        }

        let Some(listener) = self.substrate.entities.get(listener_id) else {
            return;
        };

        let clear_suspended_target = allow_clear
            && matches!(
                listener.seldom.suspended_attack_target.target(),
                Some(TargetKind::Entity(id)) if id == expired_id
            );

        let clear_damage_smoke =
            listener.seldom.damage_smoke_system_id.system() == Some(expired_id);
        let clear_fire_system = listener.seldom.fire_particle_system.system() == Some(expired_id);
        let clear_spark_system = listener.seldom.spark_particle_system.system() == Some(expired_id);
        let clear_railgun_system =
            listener.seldom.railgun_particle_system.system() == Some(expired_id);

        let clear_natural_system =
            listener.building.natural_particle_system.system() == Some(expired_id);
        let clear_destroy_smoke =
            listener.building.destroy_smoke_particle_system.system() == Some(expired_id);

        let foot_receiver = matches!(
            listener.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        );
        let clear_archive_target = (control == PointerExpiryControl::Uninit || foot_receiver)
            && listener.archive_target() == Some(TargetKind::Entity(expired_id));

        let expired_nav = NavTargetRef::object(expired_id);
        let clear_suspended_nav_com = listener.navigation.suspended_nav_com() == Some(expired_nav);
        let current_nav_matches = listener.navigation.nav_com() == Some(expired_nav);
        let retain_capture_nav = current_nav_matches
            && listener.category() == EntityCategory::Infantry
            && listener.seldom.removal_facts.occupier()
            && listener.mission.current().known()
                == Some(crate::sim::mission::MissionType::Capture)
            && expired_object_alive
            && expired_health > 0
            && !expired_is_selling;

        let clear_nav_com = current_nav_matches && !retain_capture_nav && allow_clear;
        let prune_nav_queue = listener.navigation.nav_queue().contains(&expired_nav);

        let prune_nav_list = listener.navigation.nav_list().contains(&expired_nav);

        let clear_dock =
            control == PointerExpiryControl::Uninit && listener.pending_entry() == Some(expired_id);

        let clear_airfield = listener
            .ammo()
            .is_some_and(|ammo| ammo.dock() == Some(expired_id));

        let hull_gone = !expired_object_alive
            || expired_health == 0
            || object_placement_scope_active(*self.object_placement_scope_depth);
        let clear_transporter =
            hull_gone && listener.passenger_role().transporter() == Some(expired_id);
        let clear_passenger_role =
            hull_gone && listener.passenger_role().inside_transport_id() == Some(expired_id);
        let clear_c4_source = listener
            .building
            .pending_c4_detonation
            .pending()
            .as_ref()
            .is_some_and(|pending| pending.source_entity_id() == Some(expired_id));

        let expire_mega_pointer = listener.seldom.mega_mission.references(expired_id);

        let clear_tesla_charger = listener
            .building
            .tesla_charge
            .chargers()
            .contains(&expired_id);

        let clear_occupant = listener.category() == EntityCategory::Structure
            && object_placement_scope_active(*self.object_placement_scope_depth)
            && listener
                .passenger_role()
                .occupants()
                .ids()
                .contains(&expired_id);

        let clear_spotlight = listener.category() == EntityCategory::Structure
            && listener.building.building_light.light() == Some(expired_id);
        if !(clear_suspended_target
            || clear_fire_system
            || clear_spark_system
            || clear_railgun_system
            || clear_natural_system
            || clear_destroy_smoke
            || clear_damage_smoke
            || clear_archive_target
            || clear_suspended_nav_com
            || clear_nav_com
            || prune_nav_list
            || prune_nav_queue
            || clear_dock
            || clear_airfield
            || clear_transporter
            || clear_passenger_role
            || clear_c4_source
            || expire_mega_pointer
            || clear_tesla_charger
            || clear_spotlight
            || clear_occupant)
        {
            return;
        }

        let listener = self
            .substrate
            .entities
            .get_mut(listener_id)
            .expect("expiry listener read above");
        if clear_suspended_target {
            listener.seldom.suspended_attack_target.clear();
        }
        if clear_damage_smoke {
            listener.seldom.damage_smoke_system_id.forget();
        }
        if clear_fire_system {
            listener.seldom.fire_particle_system.forget();
        }
        if clear_spark_system {
            listener.seldom.spark_particle_system.forget();
        }
        if clear_railgun_system {
            listener.seldom.railgun_particle_system.forget();
        }
        if clear_natural_system {
            listener.building.natural_particle_system.forget();
        }
        if clear_destroy_smoke {
            listener.building.destroy_smoke_particle_system.forget();
        }
        if clear_archive_target {
            listener.set_archive_target(None);
        }
        if clear_suspended_nav_com {
            listener.navigation.clear_suspended_nav_com();
        }
        if clear_nav_com {
            listener.navigation.expire_nav_com();
        }
        if prune_nav_list {
            listener
                .navigation
                .retain_nav_list(|target| *target != expired_nav);
        }
        if prune_nav_queue {
            listener
                .navigation
                .retain_nav_queue(|target| *target != expired_nav);
        }
        if clear_dock {

            listener.pending_entry.expire(expired_id);
        }
        if clear_airfield {
            let note = listener.note_names();
            if let Some(ammo) = listener.ammo_mut() {
                ammo.set_dock(None, note);
            }
        }
        if clear_transporter {
            listener.passenger_role_mut().clear_transporter();
        }
        if clear_passenger_role {
            listener.passenger_role_mut().clear_carrier_relation();
        }
        if clear_c4_source {
            listener.building.pending_c4_detonation.forget_source();
        }
        if expire_mega_pointer {
            listener
                .seldom
                .mega_mission
                .pointer_expired(expired_id, expired_get_coords_cell);
        }
        if clear_tesla_charger {
            listener.building.tesla_charge.pointer_expired(expired_id);
        }
        if clear_spotlight {
            listener.building.building_light.take();
        }
        if clear_occupant {
            listener
                .passenger_role_mut()
                .occupants_mut()
                .remove_expired(expired_id);
        }
    }

    pub(crate) fn notify_pointer_expired(&mut self, expired_id: u64, context: UninitContext<'_>) {

        if !self.substrate.spotlights.contains_key(expired_id)
            && !self.substrate.entities.contains(expired_id)
            && !self.substrate.voxel_anims.contains_key(expired_id)
            && !self.substrate.particle_systems.contains_key(expired_id)
            && self
                .substrate
                .particle_systems
                .detached_particle(expired_id)
                .is_none()
            && !self.terrain_objects.objects().contains_key(&expired_id)
            && self.projectiles.get(expired_id).is_none()
            && self
                .smudge_grid
                .as_ref()
                .and_then(|grid| grid.object(expired_id))
                .is_none()
        {
            return;
        }

        #[cfg(any(test, feature = "test-support"))]
        if let Some(tree) = self.terrain_objects.objects().get(&expired_id) {
            self.trace_lifecycle_for_test(LifecycleTestEvent::TerrainExpiryBoundary {
                stable_id: expired_id,
                cell: tree.cell(),
                indexed: self.terrain_objects.cell_index().get(&tree.cell()) == Some(&expired_id),
                in_logic: tree.in_logic_vector(),
                live: tree.is_live(),
            });
        }

        Self::remove_build_const_from_owner(&self.substrate, &mut self.houses, expired_id);
        Self::remove_house_base_membership(&self.substrate, &mut self.houses, expired_id);

        self.clear_drain_links_on_expiry(expired_id, context.rules);
        self.broadcast_pointer_expired(expired_id, PointerExpiryControl::Uninit, context);
    }

    pub fn detach_all_pointer_expired(
        &mut self,
        expired_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        self.announce_detach_all(expired_id, UninitContext::new(rules).with_effects(effects));
    }

    pub(super) fn announce_detach_all(&mut self, expired_id: u64, context: UninitContext<'_>) {
        if self.substrate.entities.contains(expired_id) {
            self.broadcast_pointer_expired(expired_id, PointerExpiryControl::DetachAll, context);
        }
    }

    pub(crate) fn lose_projectile_targets(&mut self, target_id: u64, rules: &RuleSet) {
        lose_projectile_targets(
            &self.substrate.entities,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.interner,
            &self.terrain_objects,
            *self.object_placement_scope_depth,
            &mut self.projectiles,
            self.resolved_terrain.as_ref(),
            self.smudge_grid.as_ref(),
            target_id,
            rules,
        )
    }
}

pub(crate) fn lose_projectile_targets(
    entities: &EntityStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    object_placement_scope_depth: u32,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    target_id: u64,
    rules: &RuleSet,
) {
    if !projectiles
        .iter()
        .any(|(_, bullet)| bullet.target().object_id() == Some(target_id))
    {
        return;
    }

    let replacement = projectile_lost_target(
        entities,
        spotlights,
        particle_systems,
        interner,
        terrain_objects,
        object_placement_scope_depth,
        terrain,
        smudge_grid,
        target_id,
        UninitContext::new(rules),
    );
    projectiles.lose_targets(target_id, replacement);
}

fn projectile_lost_target(
    entities: &EntityStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    object_placement_scope_depth: u32,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    target_id: u64,
    context: UninitContext<'_>,
) -> ProjectileTarget {
    let entity = entities.get(target_id);

    if context.rules().npatch_fixes()
        && let Some(entity) = entity
        && entity.category() == crate::map::entities::EntityCategory::Aircraft
        && (entity.death.is_dying() || entity.ammo().is_some_and(|ammo| ammo.dock().is_some()))
    {
        return ProjectileTarget::None;
    }
    let xy = entity
        .map(crate::sim::movement::ground_pose::object_center_xy)
        .or_else(|| {
            particle_systems
                .get(target_id)
                .map(|system| [system.coords().x, system.coords().y])
        })
        .or_else(|| {
            terrain_objects.objects().get(&target_id).map(|tree| {
                let coord = tree.world_coord();
                [coord.x, coord.y]
            })
        })
        .or_else(|| {
            smudge_grid?
                .object(target_id)
                .map(|smudge| [smudge.location().x, smudge.location().y])
        })
        .or_else(|| spotlight_object_coord(spotlights, target_id).map(|[x, y, _]| [x, y]));
    let Some([x, y]) = xy else {
        return ProjectileTarget::None;
    };
    let (rx, ry) = (
        crate::util::lepton::lepton_to_cell_packed(x),
        crate::util::lepton::lepton_to_cell_packed(y),
    );
    let terrain = context.terrain().or(resolved_terrain);
    if object_placement_scope_active(object_placement_scope_depth)
        || entity.is_some_and(|entity| {
            crate::sim::movement::air_movement::is_high_flying(
                entity,
                terrain,
                Some((context.rules(), interner)),
            )
        })
        || terrain_objects
            .objects()
            .get(&target_id)
            .is_some_and(|tree| tree.is_in_air(terrain))
        || (rx, ry) == NULL_TARGET_CELL_SENTINEL
    {
        return ProjectileTarget::None;
    }

    ProjectileTarget::looked_up_cell(terrain, rx as u16, ry as u16)
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn notify_anim_pointer_expired(&mut self, expired_id: u64) {
        notify_anim_pointer_expired(
            &mut self.substrate,
            &mut self.projectiles,
            &mut self.expiry_listeners,
            &mut self.alpha_shapes,
            expired_id,
        )
    }
}

pub(crate) fn notify_anim_pointer_expired(
    substrate: &mut ObjectSubstrate,
    projectiles: &mut ProjectileStore,
    expiry_listeners: &mut ExpiryListeners,
    alpha_shapes: &mut AlphaShapes,
    expired_id: u64,
) {
    if !substrate.anims.contains_key(expired_id) {
        return;
    }

    alpha_shapes.anim_pointer_expired(expired_id);

    let holders = substrate.entities.take_anim_holders(expired_id);
    for owner in holders {
        if let Some(entity) = substrate.entities.get_mut(owner) {

            entity.parachute_animation_expired(expired_id);
            entity.emp_anim_pointer_expired(expired_id);

            if entity
                .attached_effect_anims()
                .any(|anim| anim == expired_id)
            {
                entity.attached_effect_anim_expired(expired_id);
            }
        }
        substrate.parasite_anim_pointer_expired(owner, expired_id);
    }
    let acting = expiry_listeners.projectiles_reached_by(&mut *projectiles, expired_id);
    if crate::sim::touch_log::live_read_check_enabled() {
        let expected: Vec<u64> = projectiles
            .iter()
            .filter(|(_, bullet)| bullet.expiry_names().contains(&Some(expired_id)))
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(
            acting, expected,
            "Anim expiry listeners diverged from a live read"
        );
    }
    for id in acting {

        projectiles
            .pointer_expired(id, expired_id, ProjectileTarget::None, false)
            .expect("indexed Bullet remains stored during Anim expiry");
    }
}

fn expiry_listener_index<'w>(
    entities: &'w mut EntityStore,
    anims: &'w mut AnimStore,
    particle_systems: &'w mut ParticleSystemStore,
    terrain_objects: &'w mut TerrainObjectStore,
    projectiles: &'w mut ProjectileStore,
    waves: &'w mut WaveStore,
    spawn_managers: &'w SpawnManagerStore,
    expiry_listeners: &'w mut ExpiryListeners,
) -> (&'w mut ExpiryListeners, ListenerStores<'w>) {
    (
        &mut *expiry_listeners,
        ListenerStores {
            entities: &mut *entities,
            anims: &mut *anims,
            particle_systems: &mut *particle_systems,
            projectiles: &mut *projectiles,
            waves: &mut *waves,
            terrain: &mut *terrain_objects,
            spawn_managers: &*spawn_managers,
        },
    )
}

impl Simulation {
    fn broadcast_pointer_expired(
        &mut self,
        expired_id: u64,
        control: PointerExpiryControl,
        mut context: UninitContext<'_>,
    ) {

        release_batched_scan_pick(&mut self.scan_batch, expired_id);

        self.alpha_shapes.pointer_expired(expired_id);

        self.substrate
            .particle_systems
            .expire_gas_cloud_system(expired_id);

        self.substrate
            .particle_systems
            .presented_pointer_expired(expired_id);

        let announce_to_bombs = !context.rules.ares() || control == PointerExpiryControl::Uninit;
        if announce_to_bombs {
            Self::bomb_planter_expired(&mut self.substrate, &mut self.bombs, expired_id);
        }

        let techno = self.substrate.entities.contains(expired_id);
        let team_object = techno || self.terrain_objects.objects().contains_key(&expired_id);
        let checked = crate::sim::touch_log::live_read_check_enabled();

        if team_object || checked {
            let named = self
                .team_script_vm
                .pointer_expired(expired_id, control == PointerExpiryControl::Uninit);
            debug_assert!(
                team_object || !named,
                "a team named {expired_id}, which is neither a Techno nor a Terrain object"
            );
        }
        if techno || checked {

            let mut named = self.production.factory_product_expired(expired_id);

            let slot_detach = (context.rules.phobos() || context.rules.ares())
                && control == PointerExpiryControl::Uninit;
            for house in self.houses.values_mut() {
                named |= house.forget_lost_building(expired_id);
                if slot_detach {
                    named |= house
                        .ai_production_mut()
                        .forget_parallel_factory(expired_id);
                }
            }
            debug_assert!(
                techno || !named,
                "a factory or a house named {expired_id}, which is no Techno"
            );
        }
        let Some((
            expired_target_cell,
            expired_object_alive,
            expired_health,
            expired_is_selling,
            expired_owner,
        )) = self
            .substrate
            .entities
            .get(expired_id)
            .map(|expired| {
                (
                    object_get_coords_cell(expired),
                    expired.lifecycle.object_alive,
                    expired.health.current(),
                    expired.mission.current().known()
                        == Some(crate::sim::mission::MissionType::Selling),
                    Some(expired.owner()),
                )
            })
            .or_else(|| {
                let [x, y, _] = spotlight_object_coord(&self.substrate.spotlights, expired_id)?;
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(y)).ok());

                Some((
                    cell,
                    spotlight_alive(&self.substrate.spotlights, expired_id)?,
                    255,
                    false,
                    None,
                ))
            })
            .or_else(|| {
                let piece = self.substrate.voxel_anims.get(expired_id)?;
                let location = piece.world_coord();
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(location.x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(location.y)).ok());

                Some((cell, piece.lifecycle().object_alive(), 255, false, None))
            })
            .or_else(|| {
                let system = self.substrate.particle_systems.get(expired_id)?;
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(system.coords().x))
                    .ok()
                    .zip(
                        u16::try_from(crate::util::lepton::lepton_to_cell(system.coords().y)).ok(),
                    );

                Some((cell, system.alive(), 255, false, None))
            })
            .or_else(|| {
                let (particle, alive) = self
                    .substrate
                    .particle_systems
                    .detached_particle(expired_id)?;
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(particle.coords().x))
                    .ok()
                    .zip(
                        u16::try_from(crate::util::lepton::lepton_to_cell(particle.coords().y))
                            .ok(),
                    );
                Some((cell, alive, 255, false, None))
            })
            .or_else(|| {
                let bullet = self.projectiles.get(expired_id)?;
                let point = bullet.position();
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(point.x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(point.y)).ok());
                Some((cell, true, bullet.payload().base_damage, false, None))
            })
            .or_else(|| {
                let tree = self.terrain_objects.objects().get(&expired_id)?;
                let coord = tree.world_coord();
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(coord.x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(coord.y)).ok());
                Some((cell, tree.object_alive(), tree.health(), false, None))
            })
            .or_else(|| {
                let smudge = self.smudge_grid.as_ref()?.object(expired_id)?;
                let location = smudge.location();
                let cell = u16::try_from(crate::util::lepton::lepton_to_cell(location.x))
                    .ok()
                    .zip(u16::try_from(crate::util::lepton::lepton_to_cell(location.y)).ok());
                Some((cell, smudge.object_alive(), smudge.health(), false, None))
            })
        else {
            return;
        };

        self.substrate.spotlights_pointer_expired(
            expired_id,
            control == PointerExpiryControl::Uninit,
            context.rules.ares(),
        );

        #[cfg(any(test, feature = "test-support"))]
        if let Some(smudge) = self
            .smudge_grid
            .as_ref()
            .and_then(|grid| grid.object(expired_id))
        {
            let location = smudge.location();
            self.trace_lifecycle_for_test(LifecycleTestEvent::SmudgeExpiryBoundary {
                stable_id: expired_id,
                native_id: smudge.native_unique_id(),
                native_cursor: self.native_unique_ids.as_ref().unwrap().current_raw(),
                object_alive: smudge.object_alive(),
                in_limbo: smudge.in_limbo(),
                health: smudge.health(),
                location: [location.x, location.y, location.z],
                pending: self.substrate.pending_delete.object_ids(),
                generic_objects: removal_listener_order(
                    &self.substrate.anims,
                    &self.substrate.particle_systems,
                    &self.terrain_objects,
                    &self.projectiles,
                    &self.waves,
                    &self.smudge_grid,
                    self.substrate.entities.keys_sorted(),
                )
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
                rng: [
                    self.scenario_rng.native_state_hex(),
                    self.main_rng.native_state_hex(),
                    self.mapgen_rng.native_state_hex(),
                ],
            });
        }

        let (index, stores) = expiry_listener_index(
            &mut self.substrate.entities,
            &mut self.substrate.anims,
            &mut self.substrate.particle_systems,
            &mut self.terrain_objects,
            &mut self.projectiles,
            &mut self.waves,
            &self.substrate.spawn_managers,
            &mut self.expiry_listeners,
        );
        let acting = index.reached_by(stores, expired_id);
        if crate::sim::touch_log::live_read_check_enabled() {
            let (_, stores) = expiry_listener_index(
                &mut self.substrate.entities,
                &mut self.substrate.anims,
                &mut self.substrate.particle_systems,
                &mut self.terrain_objects,
                &mut self.projectiles,
                &mut self.waves,
                &self.substrate.spawn_managers,
                &mut self.expiry_listeners,
            );
            assert_eq!(
                acting,
                ExpiryListeners::asked_of_every(&stores, expired_id),
                "the expiry listeners of {expired_id} diverged from a live read"
            );
        }

        let mut scalable_expiry_pending = control == PointerExpiryControl::Uninit
            && self
                .projectiles
                .get(expired_id)
                .and_then(|bullet| bullet.payload().projectile_type())
                .and_then(|type_id| self.interner.projectile_type(type_id, context.rules()))
                .is_some_and(|kind| kind.scalable)
            && self.projectiles.scalable_enrolled(expired_id);
        #[cfg(any(test, feature = "test-support"))]
        let listeners: Vec<(u64, ObjectKind, bool)> = {
            let found: std::collections::BTreeSet<u64> = acting.iter().map(|&(id, _)| id).collect();
            removal_listener_order(
                &self.substrate.anims,
                &self.substrate.particle_systems,
                &self.terrain_objects,
                &self.projectiles,
                &self.waves,
                &self.smudge_grid,
                self.substrate.entities.keys_sorted(),
            )
            .into_iter()
            .map(|(id, kind)| (id, kind, found.contains(&id)))
            .collect()
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let listeners: Vec<(u64, ObjectKind, bool)> = {
            let mut listeners: Vec<(u64, ObjectKind, bool)> = acting
                .into_iter()
                .map(|(id, kind)| (id, kind, true))
                .collect();
            if scalable_expiry_pending {
                listeners.extend(
                    self.projectiles
                        .iter()
                        .map(|(&id, _)| (id, ObjectKind::Projectile, false)),
                );

                listeners.sort_by_key(|&(id, ..)| id);
                listeners.dedup_by_key(|&mut (id, ..)| id);
            }
            listeners
        };
        for (listener_id, kind, found) in listeners {

            let mut entity_acts = false;
            let present = match kind {
                ObjectKind::Entity => {
                    self.substrate
                        .entities
                        .get(listener_id)
                        .is_some_and(|listener| {
                            entity_acts = Self::entity_expiry_listener_acts(
                                listener,
                                listener_id,
                                expired_id,
                                &self.substrate.spawn_managers,
                            );
                            true
                        })
                }
                ObjectKind::Anim => self.substrate.anims.contains_key(listener_id),
                ObjectKind::ParticleSystem => {
                    self.substrate.particle_systems.contains_key(listener_id)
                }
                ObjectKind::Projectile => self.projectiles.get(listener_id).is_some(),
                ObjectKind::Wave => self.waves.get(listener_id).is_some(),
                ObjectKind::Terrain => self.terrain_objects.get(listener_id).is_some(),
                ObjectKind::Smudge => self
                    .smudge_grid
                    .as_ref()
                    .and_then(|grid| grid.object(listener_id))
                    .is_some(),

                ObjectKind::VoxelAnim | ObjectKind::Particle | ObjectKind::Spotlight => false,
            };
            if !present {
                continue;
            }
            #[cfg(any(test, feature = "test-support"))]
            assert!(
                !entity_acts || found,
                "listener {listener_id} came to hold {expired_id} during its expiry broadcast; \
                 production builds leave it out"
            );

            #[cfg(any(test, feature = "test-support"))]
            if control == PointerExpiryControl::Uninit {
                let (target_alive, target_in_limbo) = self
                    .substrate
                    .entities
                    .get(expired_id)
                    .map(|target| (target.lifecycle.object_alive, target.lifecycle.in_limbo))
                    .or_else(|| {
                        self.substrate
                            .particle_systems
                            .get(expired_id)
                            .map(|system| (system.alive(), system.in_limbo()))
                    })
                    .or_else(|| {
                        self.substrate
                            .particle_systems
                            .detached_particle(expired_id)
                            .map(|(_, alive)| (alive, !alive))
                    })
                    .or_else(|| {
                        self.terrain_objects
                            .objects()
                            .get(&expired_id)
                            .map(|tree| (tree.object_alive(), !tree.is_live()))
                    })
                    .or_else(|| {
                        self.smudge_grid
                            .as_ref()?
                            .object(expired_id)
                            .map(|object| (object.object_alive(), object.in_limbo()))
                    })
                    .or_else(|| {
                        self.projectiles
                            .get(expired_id)
                            .map(|bullet| (true, !bullet.in_logic_vector()))
                    })
                    .or_else(|| {
                        spotlight_alive(&self.substrate.spotlights, expired_id)
                            .map(|alive| (alive, !alive))
                    })
                    .unwrap_or((false, true));
                trace_lifecycle_for_test(
                    &mut self.lifecycle_test_events,
                    LifecycleTestEvent::UninitRemovalListenerVisited {
                        expired_id,
                        listener_id,
                        target_alive,
                        target_in_limbo,
                    },
                );
            }

            if kind == ObjectKind::Entity {

                if !entity_acts && !cfg!(any(test, feature = "test-support")) {
                    continue;
                }
                #[cfg(any(test, feature = "test-support"))]
                let passed_over = (!entity_acts).then(|| {
                    (
                        self.substrate.entities.hand_outs(),
                        rng_cursors(&self.scenario_rng, &self.main_rng, &self.mapgen_rng),
                    )
                });
                self.notify_entity_pointer_expired(
                    listener_id,
                    expired_id,
                    expired_target_cell,
                    expired_object_alive,
                    expired_health,
                    expired_is_selling,
                    expired_owner,
                    control,
                    context.rules(),
                    context.effects(),
                );

                if !(context.rules.ares()
                    && control == PointerExpiryControl::DetachAll
                    && expired_id == listener_id)
                {
                    crate::sim::spawn_manager::notify_pointer_expired(
                        self,
                        listener_id,
                        expired_id,
                        context.rules(),
                        context.effects(),
                    );
                }

                if control == PointerExpiryControl::Uninit
                    && self
                        .substrate
                        .capture_manager(listener_id)
                        .is_some_and(|manager| manager.victims().any(|victim| victim == expired_id))
                {
                    self.substrate
                        .update_capture_manager(listener_id, |manager| {
                            manager.pointer_expired(expired_id);
                        });
                }

                temporal_pointer_expired(
                    &mut self.substrate,
                    &mut self.houses,
                    &mut self.power_states,
                    listener_id,
                    expired_id,
                    context.rules(),
                );
                self.apply_call_follow_ups(context.rules(), context.effects());
                self.airstrike_pointer_expired(
                    listener_id,
                    expired_id,
                    context.rules(),
                    context.effects(),
                );

                self.locomotor_link_pointer_expired(
                    listener_id,
                    expired_id,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );

                if let Some(entity) = self.substrate.entities.get_mut_if(listener_id, |entity| {
                    entity
                        .distributed_fire_references()
                        .any(|id| id == expired_id)
                }) {
                    entity.distributed_fire_pointer_expired(expired_id);
                }

                self.foot_parasite_pointer_expired(
                    listener_id,
                    expired_id,
                    control == PointerExpiryControl::Uninit,
                    context.rules(),
                    context.effects(),
                );

                if let Some(entity) = self.substrate.entities.get_mut_if(listener_id, |entity| {
                    entity.category() == EntityCategory::Unit
                        && entity.unit_follower() == Some(expired_id)
                }) {
                    entity.set_unit_follower(None);
                }
                #[cfg(any(test, feature = "test-support"))]
                if let Some(before) = passed_over {
                    assert_eq!(
                        before,
                        (
                            self.substrate.entities.hand_outs(),
                            rng_cursors(&self.scenario_rng, &self.main_rng, &self.mapgen_rng)
                        ),
                        "the expiry of {expired_id} changed listener {listener_id}, which \
                         entity_expiry_listener_acts passes over"
                    );
                }
            } else if kind == ObjectKind::Anim {
                let changed = self.anim_pointer_expired(listener_id, expired_id, context.rules());
                debug_assert!(
                    found || !changed,
                    "the expiry of {expired_id} changed anim {listener_id}, which the expiry \
                     index passes over"
                );
            } else if kind == ObjectKind::ParticleSystem {
                let changed = self
                    .substrate
                    .particle_systems
                    .pointer_expired(listener_id, expired_id);
                debug_assert!(
                    found || !changed,
                    "the expiry of {expired_id} changed particle system {listener_id}, which the \
                     expiry index passes over"
                );
            } else if kind == ObjectKind::Projectile {
                let target_matches = self
                    .projectiles
                    .get(listener_id)
                    .is_some_and(|projectile| projectile.target().object_id() == Some(expired_id));
                let projectile_replacement_target = if target_matches {
                    projectile_lost_target(
                        &self.substrate.entities,
                        &self.substrate.spotlights,
                        &self.substrate.particle_systems,
                        &self.interner,
                        &self.terrain_objects,
                        *self.object_placement_scope_depth,
                        self.resolved_terrain.as_ref(),
                        self.smudge_grid.as_ref(),
                        expired_id,
                        context.reborrow(),
                    )
                } else {
                    ProjectileTarget::None
                };
                let (changed, remaining) = self
                    .projectiles
                    .pointer_expired(
                        listener_id,
                        expired_id,
                        projectile_replacement_target,
                        scalable_expiry_pending,
                    )
                    .expect("present Bullet subscriber");
                scalable_expiry_pending = remaining;
                debug_assert!(
                    found || !changed,
                    "the expiry of {expired_id} changed bullet {listener_id}, which the expiry \
                     index passes over"
                );
                #[cfg(any(test, feature = "test-support"))]
                if let Some((source_id, target)) = self
                    .projectiles
                    .get(listener_id)
                    .map(|projectile| (projectile.source_id(), projectile.target()))
                {
                    self.trace_lifecycle_for_test(
                        LifecycleTestEvent::ProjectilePointerExpiredVisited {
                            expired_id,
                            projectile_id: listener_id,
                            expired_resolvable:
                                crate::sim::world::lifecycle::logic_objects::classify_object(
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
                                    expired_id,
                                )
                                .is_some(),
                            projectile_resolvable: true,
                            source_id,
                            target,
                        },
                    );
                }
            } else if kind == ObjectKind::Terrain {

                let changed = self.terrain_objects.pointer_expired(
                    listener_id,
                    expired_id,
                    control == PointerExpiryControl::Uninit,
                );
                debug_assert!(
                    found || !changed,
                    "Terrain expiry index missed listener {listener_id}"
                );
            } else if kind == ObjectKind::Wave {
                let (owner_cleared, target_cleared) = self
                    .waves
                    .pointer_expired(listener_id, expired_id)
                    .expect("Wave listener disappeared during expiry callback");
                debug_assert!(
                    found || !(owner_cleared || target_cleared),
                    "the expiry of {expired_id} changed wave {listener_id}, which the expiry \
                     index passes over"
                );
                if owner_cleared {

                    self.active_wave_links.unlink(expired_id, listener_id);
                }
            } else {

                debug_assert_eq!(
                    kind,
                    ObjectKind::Smudge,
                    "{listener_id} has no expiry callback"
                );
            }
        }

        self.kamikaze.remove(expired_id);

        detach_disk_lasers(
            &mut self.substrate.pending_delete,
            &mut self.disk_lasers,
            expired_id,
        );

        if expired_owner.is_some() {
            self.lifecycle_outputs
                .emit(LifecycleOutput::ObjectPointerExpired {
                    stable_id: expired_id,
                });
        }
    }
}
