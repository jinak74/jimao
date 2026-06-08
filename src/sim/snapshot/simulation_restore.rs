use std::collections::BTreeSet;

use super::object_references::{
    RestoredObjectIndex, restore_object_references, validate_passenger_size_tables,
};
use super::{SnapshotMapRestoreOutput, SnapshotRestoreError, SnapshotTerrainAssetPreparation};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::ares_firestorm_restore_zone_classes;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::factory_owners::validate_factory_country_references;
use crate::sim::game_entity::validate_attached_stats_after_restore;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::unit_delivery::UnitDeliveryState;
use crate::sim::superweapon::validate_paid_super_weapon_selections;
use crate::sim::superweapon::validate_paid_super_weapon_selections_for_load;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::validate_restored_trigger_runtime;
use crate::sim::world::Simulation;
use crate::sim::world::map_size_diamond;
use crate::sim::world::rebuild_logic_membership;
use crate::sim::world::validate_restored_spotlights;

pub(super) fn restore_object_timers_after_player_load(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    binary_frame: u32,
) {
    let frame = binary_frame as i32;
    for id in substrate.entities.keys_sorted() {

        if let Some(entity) = substrate.entities.get_mut(id) {
            entity
                .mission_leaf
                .reconstruct_building_repair_progress_after_player_load(frame);
        }
        substrate.update_capture_manager(id, |manager| manager.restart_timers_after_load(frame));
        substrate.update_spawn_manager(id, |manager| manager.restart_timers_after_load(frame));
        substrate.update_slave_manager(id, |manager| manager.restart_timer_after_load(frame));
    }
}

pub(crate) fn validate_ares_state_for_load(
    entities: &EntityStore,
    super_weapons: &SuperWeapons,
    unit_deliveries: &UnitDeliveryState,
    ares: bool,
) -> Result<(), SnapshotRestoreError> {
    for (_, entity) in entities.iter_sorted() {
        entity
            .validate_ares_compatibility(ares)
            .map_err(SnapshotRestoreError::InvalidUnitDelivery)?;
    }
    unit_deliveries
        .validate_ares_compatibility(ares)
        .map_err(SnapshotRestoreError::InvalidUnitDelivery)?;
    validate_paid_super_weapon_selections_for_load(super_weapons, ares)
        .map_err(SnapshotRestoreError::InvalidPaidSuperWeaponSelection)?;
    Ok(())
}

impl Simulation {

    pub(super) fn validate_saved_interned_ids(&self) -> Result<(), SnapshotRestoreError> {
        let check = |registry, object_id, field, id: crate::sim::intern::InternedId| {
            self.interner
                .try_resolve(id)
                .map(drop)
                .ok_or(SnapshotRestoreError::UnknownInternedId {
                    registry,
                    object_id,
                    field,
                    id: id.index(),
                })
        };
        for (object_id, entity) in self.substrate.entities.iter_sorted() {
            check("object", object_id, "type", entity.type_ref())?;
            check("object", object_id, "owner", entity.owner())?;
        }
        for (&key, house) in &*self.houses {
            let object_id = u64::from(key.index());
            check("House", object_id, "key", key)?;
            check("House", object_id, "type", house.house_type_id())?;
        }
        for (&bullet_id, bullet) in self.projectiles.iter() {
            let payload = bullet.payload();
            check("bullet", bullet_id, "warhead", payload.warhead)?;
            if let Some(projectile_type) = payload.projectile_type() {
                check("bullet", bullet_id, "projectile type", projectile_type)?;
            }
            if let Some(weapon) = payload.installed_weapon() {
                check("bullet", bullet_id, "weapon", weapon)?;
            }
        }
        super::saved_ids::check_saved_interned_ids(self, self.interner.len())?;
        Ok(())
    }

    pub fn retains_snapshot_continuation(&self) -> bool {
        retains_snapshot_continuation(&self.session)
    }
}

pub fn retains_snapshot_continuation(session: &ScenarioSession) -> bool {
    !session.has_stock_rule_policy() || session.has_custom_control_grants()
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn restore_after_snapshot_load(&mut self) -> Result<(), SnapshotRestoreError> {
        self.restore_snapshot_references(retains_snapshot_continuation(&self.session))
    }

    pub(crate) fn restore_snapshot_references(
        &mut self,
        retain_continuation: bool,
    ) -> Result<(), SnapshotRestoreError> {

        for (_, entity) in self.substrate.entities.iter_sorted() {
            if !entity.seldom.type_facts.foundation().valid() {
                return Err(SnapshotRestoreError::InvalidFoundation {
                    object_id: entity.stable_id(),
                });
            }
        }
        validate_paid_super_weapon_selections(&self.houses, &self.super_weapons)
            .map_err(SnapshotRestoreError::InvalidPaidSuperWeaponSelection)?;
        self.super_weapons
            .validate_ares_launch_history()
            .map_err(SnapshotRestoreError::InvalidSuperWeaponLaunchHistory)?;
        self.unit_deliveries
            .validate(&self.interner, &self.houses)
            .map_err(SnapshotRestoreError::InvalidUnitDelivery)?;
        validate_restored_spotlights(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.spotlights,
        )
        .map_err(
            |(object_id, reason)| SnapshotRestoreError::InvalidSpotlightState { object_id, reason },
        )?;
        self.projectiles
            .validate_scalable_runtime(&self.interner)
            .map_err(SnapshotRestoreError::InvalidScalableProjectileRuntime)?;
        self.radiation
            .validate_site_order()
            .map_err(SnapshotRestoreError::InvalidRadiationSiteOrder)?;
        self.validate_planning_references()
            .map_err(|reason| SnapshotRestoreError::InvalidPlanningReferences { reason })?;
        self.team_script_vm
            .validate_restored_task_forces()
            .map_err(|reason| SnapshotRestoreError::InvalidTeamState { reason })?;
        if let Some(owner) = self.session.current_house()
            && !self.houses.contains_key(&owner)
        {
            return Err(SnapshotRestoreError::InvalidCurrentHouse { owner });
        }
        if self.session.outcome_request().is_some() && self.session.current_house().is_none() {
            return Err(SnapshotRestoreError::InvalidFrameContinuation {
                reason: "scenario result request has no current House",
            });
        }
        self.validate_frame_continuation_for_restore()
            .map_err(|reason| SnapshotRestoreError::InvalidFrameContinuation { reason })?;
        if self
            .session
            .observer_houses()
            .iter()
            .any(|observer| !self.houses.contains_key(observer))
        {
            return Err(SnapshotRestoreError::InvalidMultiplayerSession {
                reason: "observer House is absent",
            });
        }
        if self.session.execution_topology().is_lockstep()
            && self.session.network_max_ahead_frames().is_none()
            && !self.session.uses_jol_frames()
        {
            return Err(SnapshotRestoreError::InvalidMultiplayerSession {
                reason: "network timing is absent",
            });
        }
        if self.session.execution_topology().is_lockstep()
            && self.session.rule_policy().counts_player_control_as_human()
        {
            return Err(SnapshotRestoreError::InvalidMultiplayerSession {
                reason: "lockstep rules cannot read a local PlayerControl flag",
            });
        }
        self.session
            .validate_restored_control_grants(&self.houses)?;
        let scenario_names_admitted = self
            .houses
            .values()
            .any(|house| house.native_scenario_name().is_some());

        for (object_id, entity) in self.substrate.entities.iter_sorted() {
            if entity.category() == crate::map::entities::EntityCategory::Infantry
                && entity.death.is_dying()
                && entity.lifecycle.object_alive()
            {
                return Err(SnapshotRestoreError::InvalidInfantryDyingMark { object_id });
            }
        }
        for (&owner, house) in &*self.houses {
            house.validate_scenario_name().map_err(|reason| {
                SnapshotRestoreError::InvalidHouseScenarioName { owner, reason }
            })?;
            if scenario_names_admitted && house.native_scenario_name().is_none() {
                return Err(SnapshotRestoreError::InvalidHouseScenarioName {
                    owner,
                    reason: "admitted scenario requires a name for every registered House",
                });
            }
            house.validate_production_history().map_err(|reason| {
                SnapshotRestoreError::InvalidHouseProductionHistory { owner, reason }
            })?;
            if house.is_to_die() && (house.has_won() || house.has_lost()) {
                return Err(SnapshotRestoreError::InvalidHouseOutcomeState {
                    owner,
                    reason: "Flag_To_Die conflicts with a terminal result",
                });
            }

            if house.has_won() && house.has_lost() {
                return Err(SnapshotRestoreError::InvalidHouseOutcomeState {
                    owner,
                    reason: "Won and Lost flags conflict",
                });
            }
        }

        let (index, identities) = RestoredObjectIndex::build(self)?;
        let seen_logic = self
            .substrate
            .validate_restored_counters_and_logic(index.highest_id, &identities)?;
        let pending_delete_ids = self
            .substrate
            .pending_delete
            .object_tickets()
            .collect::<BTreeSet<_>>();
        for (object_id, _, alive, in_limbo) in self.substrate.particle_systems.detached_particles()
        {
            if seen_logic.contains(&object_id)
                || (in_limbo && self.display_layers().layer_of(object_id).is_some())
                || (!alive && !in_limbo)
            {
                return Err(SnapshotRestoreError::InvalidDetachedParticleState {
                    object_id,
                    reason: "detached body remains in Logic, limbo body remains in Display, or dead body is not in limbo",
                });
            }
            if !alive && !pending_delete_ids.contains(&object_id) {
                return Err(SnapshotRestoreError::MissingDeferredDeleteIdentity {
                    registry: "ParticleSystemStore.detached",
                    object_id,
                });
            }
        }
        for ticket in self.substrate.pending_delete.retained_tickets() {
            use crate::sim::world::DeferredDeleteTicket;
            let (registry, identity, resolves) = match ticket {
                DeferredDeleteTicket::Object(id) => ("Object", id, identities.contains_key(&id)),
                DeferredDeleteTicket::Overlay(id) => {
                    ("Overlay", id, self.load_objects.has_overlay(id))
                }
                DeferredDeleteTicket::DiskLaser(id) => ("DiskLaser", id, self.has_disk_laser(id)),
                DeferredDeleteTicket::Tag(id) => {
                    ("Tag", id as u64, self.trigger_runtime.has_live_tag(id))
                }
                DeferredDeleteTicket::Trigger(id) => (
                    "Trigger",
                    id as u64,
                    self.trigger_runtime.has_live_trigger(id),
                ),
            };
            if !resolves {
                return Err(SnapshotRestoreError::UnresolvedDeferredDeleteTicket {
                    registry,
                    identity,
                });
            }
        }
        if let Some(grid) = &*self.smudge_grid {
            for (object_id, object) in grid.objects() {
                if object.object_alive() || !object.in_limbo() {
                    return Err(SnapshotRestoreError::InvalidSmudgeLifetime { object_id });
                }
                if seen_logic.contains(&object_id) {
                    return Err(SnapshotRestoreError::InactiveLogicIdentity {
                        registry: "SmudgeGrid",
                        object_id,
                    });
                }
                if !pending_delete_ids.contains(&object_id) {
                    return Err(SnapshotRestoreError::MissingDeferredDeleteIdentity {
                        registry: "SmudgeGrid",
                        object_id,
                    });
                }
            }
        }
        let cell_grid = crate::sim::world::cell_grid(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.resolved_terrain.as_ref(),
        );
        self.terrain_objects.configure_cell_grid(cell_grid);
        self.houses.configure_cell_grid(cell_grid);
        self.terrain_objects
            .validate_membership()
            .map_err(|reason| SnapshotRestoreError::InvalidCellMembership { reason })?;
        for terrain in self.terrain_objects.objects().values() {
            let in_logic = seen_logic.contains(&terrain.stable_id());
            let pending_delete = pending_delete_ids.contains(&terrain.stable_id());
            if !terrain.is_live() && in_logic {
                return Err(SnapshotRestoreError::InactiveLogicIdentity {
                    registry: "TerrainObjectStore",
                    object_id: terrain.stable_id(),
                });
            }
            if terrain.object_alive() && pending_delete {
                return Err(SnapshotRestoreError::DeferredDeleteLogicIdentity {
                    registry: "TerrainObjectStore",
                    object_id: terrain.stable_id(),
                });
            }

            if !terrain.object_alive() && !pending_delete {
                return Err(SnapshotRestoreError::MissingDeferredDeleteIdentity {
                    registry: "TerrainObjectStore",
                    object_id: terrain.stable_id(),
                });
            }
        }
        for (&object_id, _) in self.projectiles.iter() {
            let in_logic = seen_logic.contains(&object_id);
            let pending_delete = pending_delete_ids.contains(&object_id);
            if !in_logic && !pending_delete {
                return Err(SnapshotRestoreError::MissingRequiredLogicIdentity {
                    registry: "ProjectileStore",
                    object_id,
                });
            }
            if in_logic && pending_delete {
                return Err(SnapshotRestoreError::DeferredDeleteLogicIdentity {
                    registry: "ProjectileStore",
                    object_id,
                });
            }
        }
        for (&object_id, _) in self.waves.iter() {
            let in_logic = seen_logic.contains(&object_id);
            let pending_delete = pending_delete_ids.contains(&object_id);
            if !in_logic && !pending_delete {
                return Err(SnapshotRestoreError::MissingRequiredLogicIdentity {
                    registry: "WaveStore",
                    object_id,
                });
            }
            if in_logic && pending_delete {
                return Err(SnapshotRestoreError::DeferredDeleteLogicIdentity {
                    registry: "WaveStore",
                    object_id,
                });
            }
        }

        validate_passenger_size_tables(&self.substrate.entities)?;

        if !retain_continuation {

            for entity in self.substrate.entities.values_mut() {
                entity.clear_distributed_fire_after_load();
            }
        }
        restore_object_references(self, &identities)?;

        let frame = self.session.binary_frame();
        if !retain_continuation {
            self.projectiles.restart_arm_timers_after_load(frame as i32);
            self.projectiles.restore_scalable_after_load();

            self.radiation.restart_timers_after_load(frame);
            for id in self.substrate.entities.keys_sorted() {

                self.substrate.restore_move_sound_state_after_load(id);

                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.parasite.restart_timers_after_load(frame);
                }
            }
        }
        rebuild_logic_membership(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.projectiles,
            &mut self.waves,
            self.smudge_grid.as_ref(),
        );
        self.substrate.rebuild_building_anim_slot_indices();
        Self::rebuild_bomb_carriers(&self.substrate, &mut self.bombs);
        self.substrate.rebuild_capture_managers();
        self.substrate.rebuild_spawn_managers();
        self.substrate.rebuild_slave_managers();
        self.substrate.rebuild_cloaks();
        self.substrate.rebuild_miners();
        if !retain_continuation {

            self.kamikaze.restart_after_load(frame);
        }
        self.substrate
            .occupancy
            .restore_memberships(&self.substrate.entities)
            .map_err(|reason| SnapshotRestoreError::InvalidCellMembership { reason })?;
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn restore_map_authority_after_snapshot_load(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        prepare_terrain_assets: Option<&mut SnapshotTerrainAssetPreparation<'_>>,
    ) -> Result<SnapshotMapRestoreOutput, SnapshotRestoreError> {
        self.restore_map_authority_after_load(
            rules,
            overlay_registry,
            prepare_terrain_assets,
            None,
            retains_snapshot_continuation(&self.session),
            false,
        )
    }

    pub(crate) fn restore_map_authority_after_user_load(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        prepare_terrain_assets: Option<&mut SnapshotTerrainAssetPreparation<'_>>,
        saved_land: crate::map::resolved_terrain::SavedCellLandValues,
        retain_continuation: bool,
        exact_resume: bool,
    ) -> Result<SnapshotMapRestoreOutput, SnapshotRestoreError> {
        self.restore_map_authority_after_load(
            rules,
            overlay_registry,
            prepare_terrain_assets,
            Some(saved_land),
            retain_continuation,
            exact_resume,
        )
    }

    fn restore_map_authority_after_load(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        prepare_terrain_assets: Option<&mut SnapshotTerrainAssetPreparation<'_>>,
        saved_land: Option<crate::map::resolved_terrain::SavedCellLandValues>,
        retain_continuation: bool,
        exact_resume: bool,
    ) -> Result<SnapshotMapRestoreOutput, SnapshotRestoreError> {
        self.validate_type_tech_levels(rules)?;
        for (id, name, _) in self.voxel_type_damage_identity_entries() {
            if rules.voxel_anim_type_id_by_name(name) != Some(id)
                || rules.voxel_anim_type(id).name != name
            {
                return Err(SnapshotRestoreError::InvalidVoxelTypeDamage);
            }
        }
        for (&object_id, debris) in self.substrate.voxel_anims.iter() {
            if debris.type_id().0 as usize >= rules.voxel_anim_type_count() {
                return Err(SnapshotRestoreError::InvalidVoxelAnimType { object_id });
            }
        }

        if let Some(grid) = self.resolved_terrain.as_ref() {
            for &(x, y) in self.terrain_objects.cell_index().keys() {
                if grid.native_fixed_cell_index(x as i16, y as i16).is_none() {
                    return Err(SnapshotRestoreError::InvalidCellMembership {
                        reason: format!("Terrain Cell ({x}, {y}) has no native allocation"),
                    });
                }
            }
        }
        for terrain in self.terrain_objects.objects().values() {
            if !terrain.is_live() {
                continue;
            }

            let type_name = self.interner.try_resolve(terrain.type_ref());
            let terrain_type = type_name
                .and_then(|name| rules.terrain_object_type_case_insensitive(name))
                .ok_or_else(|| SnapshotRestoreError::MissingTerrainType {
                    object_id: terrain.stable_id(),
                    type_name: type_name
                        .map_or_else(|| format!("#{}", terrain.type_ref().index()), str::to_owned),
                })?;

            terrain_type.occupied_cell_offsets().map_err(|error| {
                SnapshotRestoreError::InvalidCellMembership {
                    reason: error.to_string(),
                }
            })?;
            if !terrain.in_logic_vector()
                && terrain.joins_logic_on_unlimbo(
                    terrain_type,
                    self.session.rule_policy(),
                    rules.ares_form(),
                )
            {
                return Err(SnapshotRestoreError::MissingRequiredLogicIdentity {
                    registry: "TerrainObjectStore",
                    object_id: terrain.stable_id(),
                });
            }
        }
        let ares = rules.ares_form();
        if ares {
            validate_attached_stats_after_restore(
                &self.substrate.entities,
                &self.substrate.pending_delete,
                &self.interner,
                rules,
            )
            .map_err(|(object_id, reason)| {
                SnapshotRestoreError::InvalidAttachedStatsState { object_id, reason }
            })?;
            validate_factory_country_references(&self.substrate.entities, &self.houses, rules)
                .map_err(|reason| SnapshotRestoreError::InvalidFactoryCountry { reason })?;
        }
        self.validate_disk_lasers_after_restore(rules)
            .map_err(
                |(object_id, reason)| SnapshotRestoreError::InvalidDiskLaserState {
                    object_id,
                    reason,
                },
            )?;
        let (overlay_width, overlay_height, overlay_cell_count, retained_wall_count) = self
            .overlay_grid
            .as_ref()
            .map(|grid| {
                (
                    grid.width(),
                    grid.height(),
                    grid.cell_storage_len(),
                    grid.retained_neighbor_count_storage_len(),
                )
            })
            .ok_or(SnapshotRestoreError::MissingMapAuthorityComponent {
                component: "OverlayGrid",
            })?;
        let expected_overlay_cell_count = overlay_width as usize * overlay_height as usize;
        if overlay_cell_count != expected_overlay_cell_count {
            return Err(SnapshotRestoreError::MapAuthorityCellStorageMismatch {
                expected: expected_overlay_cell_count,
                found: overlay_cell_count,
            });
        }

        if retained_wall_count != expected_overlay_cell_count {
            return Err(SnapshotRestoreError::RetainedWallNeighborStorageMismatch {
                expected: expected_overlay_cell_count,
                found: retained_wall_count,
            });
        }
        let (terrain_width, terrain_height) = self
            .resolved_terrain
            .as_ref()
            .map(|terrain| (terrain.width(), terrain.height()))
            .ok_or(SnapshotRestoreError::MissingMapAuthorityComponent {
                component: "ResolvedTerrainGrid",
            })?;
        if (overlay_width, overlay_height) != (terrain_width, terrain_height) {
            return Err(SnapshotRestoreError::MapAuthorityDimensionMismatch {
                overlay_width,
                overlay_height,
                terrain_width,
                terrain_height,
            });
        }

        if let Some(saved_land) = saved_land.as_ref() {

            let zones = self.zone_grid.as_ref().ok_or(
                SnapshotRestoreError::MissingMapAuthorityComponent {
                    component: "ZoneGrid",
                },
            )?;
            if !zones.is_native_load_pending() {
                return Err(SnapshotRestoreError::NavigationAuthorityPublicationFailed);
            }

            if !retain_continuation && !rules.ares() {
                self.reset_crates_after_user_load(saved_land)?;
            }
        }

        self.dynamic_terrain_cells
            .apply_to(
                self.resolved_terrain
                    .as_mut()
                    .expect("validated terrain cache"),
            )
            .map_err(|(rx, ry)| SnapshotRestoreError::DynamicTerrainCellMissing { rx, ry })?;

        if let Some(prepare_terrain_assets) = prepare_terrain_assets {
            let (size_width, _) =
                map_size_diamond(self.playfield_bounds(), self.playfield_size_height()).ok_or(
                    SnapshotRestoreError::MissingMapAuthorityComponent {
                        component: "Map Size",
                    },
                )?;
            prepare_terrain_assets(
                self.resolved_terrain
                    .as_mut()
                    .expect("validated terrain cache"),
                &mut self.main_rng,
                size_width,
            )
            .map_err(|reason| SnapshotRestoreError::TerrainAssetPreparationFailed { reason })?;
        }

        if !self
            .resolved_terrain
            .as_mut()
            .expect("validated terrain cache")
            .restore_real_cell_bridge_flags_0x1180(&self.real_cell_bridge_flags_0x1180)
        {
            return Err(SnapshotRestoreError::RealCellBridgeFlagAuthorityMismatch);
        }

        if let Some(bounds) = self.playfield_bounds() {
            let _ = self
                .resolved_terrain
                .as_mut()
                .expect("validated terrain cache")
                .recalc_playfield_attributes(bounds);
        }

        {
            let overlay_grid = self.overlay_grid.as_mut().expect("validated overlay cache");
            let resolved_terrain = self
                .resolved_terrain
                .as_mut()
                .expect("validated terrain cache");
            for ry in 0..overlay_height {
                for rx in 0..overlay_width {
                    let _ = crate::sim::overlay_grid::recalc_overlay_passability(
                        overlay_grid,
                        resolved_terrain,
                        overlay_registry,
                        rx,
                        ry,
                    );
                }
            }
        }

        if let Some(saved_land) = saved_land {
            self.resolved_terrain
                .as_mut()
                .expect("validated terrain cache")
                .restore_user_loaded_land(&saved_land, exact_resume)
                .map_err(|error| SnapshotRestoreError::InvalidSavedCellLand(error.to_string()))?;
        }

        if ares {
            ares_firestorm_restore_zone_classes(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &mut self.resolved_terrain,
                &self.ares_firestorm,
                rules,
            );
        }
        if !self.rebuild_dynamic_navigation(rules) {
            return Err(SnapshotRestoreError::NavigationAuthorityPublicationFailed);
        }

        let occupied_overlays = self
            .overlay_grid
            .as_ref()
            .expect("validated overlay cache")
            .occupied_entries();
        let native_tiberium_stats = if retain_continuation {
            crate::sim::ore_growth::NativeTiberiumRebuildStats::default()
        } else {
            rebuild_native_tiberium_queues_after_snapshot_load(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                rules,
                overlay_registry,
            )?
        };

        validate_restored_trigger_runtime(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.substrate.pending_delete,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            &self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.smudge_grid.as_ref(),
            &self.trigger_runtime,
            rules.ares_form(),
        )
        .map_err(|reason| SnapshotRestoreError::InvalidTriggerRuntime { reason })?;
        Ok(SnapshotMapRestoreOutput {
            occupied_overlays,
            native_tiberium_stats,
        })
    }
}

fn rebuild_native_tiberium_queues_after_snapshot_load(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> Result<crate::sim::ore_growth::NativeTiberiumRebuildStats, SnapshotRestoreError> {
    let overlay_grid = overlays.ok_or(SnapshotRestoreError::MissingMapAuthorityComponent {
        component: "OverlayGrid",
    })?;
    let resolved_terrain = terrain.ok_or(SnapshotRestoreError::MissingMapAuthorityComponent {
        component: "ResolvedTerrainGrid",
    })?;
    let mut source_object_cells: BTreeSet<(u16, u16)> =
        terrain_objects.cell_index().keys().copied().collect();
    source_object_cells.extend(
        occupancy.occupied_cells_on_layer(crate::sim::movement::locomotor::MovementLayer::Ground),
    );

    let grows = ore_growth_config.grows();
    let spreads = ore_growth_config.spreads();
    let current_frame = binary_frame;

    let mut native_rect = ore_growth_state.native_rect();
    if native_rect == (0, 0)
        && let (Some(bounds), Some(height)) = (playfield_bounds, playfield_size_height)
    {
        native_rect = (
            u16::try_from(bounds.base).unwrap_or(0),
            u16::try_from(height).unwrap_or(0),
        );
    }
    Ok(
        ore_growth_state.rebuild_native_tiberium_queues_from_overlays(
            overlay_grid,
            overlay_registry,
            &rules.tiberium_types,
            Some(resolved_terrain),
            &source_object_cells,
            grows,
            spreads,
            current_frame,
            native_rect,
        )?,
    )
}
