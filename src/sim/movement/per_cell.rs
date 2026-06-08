use super::ground_pose::position_world_coord;
use super::locomotor::MovementLayer;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::aircraft_may_leave_map;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::ares_tunnel::ares_tunnel_type;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::spatial_threat_at_per_cell;
use crate::sim::houses::Houses;
use crate::sim::hunter_seeker::ares_hunter_seeker_parting_strike;
use crate::sim::intern::StringInterner;
use crate::sim::lifecycle_request::{LifecycleRequest, UninitReason};
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::foot_range_stop::foot_per_cell_range_stop;
use crate::sim::movement::infantry_scatter::set_infantry_null_destination;
use crate::sim::movement::locomotion::power::locomotor_power_off;
use crate::sim::movement::scatter::scatter_cell_objects;
use crate::sim::movement::track_host::track_survives;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::track_path::set_unit_null_destination;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::powered_unit_arrival;
use crate::sim::radio::{self, RadioMessage, RadioPayload};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::begin_slave_hunt;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::member_team_is_moving_outside_playfield;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::visceroid::ares_visceroid_merge;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::apply_wall_damage;
use crate::sim::world::cell_overlay;
use crate::sim::world::client_world;
use crate::sim::world::deselect_over_player_shroud;
use crate::sim::world::each_represented_player_map;
use crate::sim::world::entity_object_type;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_return_cell;
use crate::sim::world::lifecycle::drop_as_bomb;
use crate::sim::world::lifecycle::leave_techno_discovery;
use crate::sim::world::promote_entity_playfield_membership_after_move;
use crate::sim::world::refresh_object_sight;
use crate::sim::world::refresh_object_sight_border;
use crate::sim::world::represented_player_maps;
use crate::sim::world::techno_discovered_by_viewer;
use crate::sim::world::world_orders::house_is_human_player;
use crate::sim::world::{
    FrameAdvanceError, FrameEffects, SimSoundEvent, Simulation, UninitContext,
};

fn nav_com_is(entity: &crate::sim::game_entity::GameEntity, object: u64) -> bool {
    entity.navigation.nav_com() == Some(NavTargetRef::object(object))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PerCellReason {

    TurnComplete,

    Arrival,
}

fn foot_is_leaving_map(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if !entity.in_playfield()
        || teams.team_for_member(id).is_some()
            && !member_team_is_moving_outside_playfield(
                playfield_bounds,
                session,
                teams,
                terrain,
                id,
            )
    {
        return false;
    }
    let is_train = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.is_train);
    let Some(destination) = entity.navigation.nav_com().filter(|_| is_train) else {
        return true;
    };
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    super::ground_pose::target_get_coords(
        destination.into(),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )
    .is_none_or(|coord| {
        !crate::sim::cell_rect::cell_is_in_playfield_leptons(
            (coord.x, coord.y, coord.z),
            playfield_bounds,
            terrain,
        )
    })
}

impl Simulation {

    pub(crate) fn per_cell_process(
        &mut self,
        id: u64,
        reason: PerCellReason,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        match self
            .substrate
            .entities
            .get(id)
            .map(|entity| entity.category())
        {
            Some(EntityCategory::Unit) => {
                self.unit_per_cell_process(id, reason, rules, registry, effects);
                Ok(false)
            }
            Some(EntityCategory::Infantry) => {
                self.infantry_per_cell_process(id, reason, rules, registry, effects)
            }
            Some(_) => {
                self.foot_per_cell_process(id, reason, rules, registry, effects);
                Ok(false)
            }
            None => Ok(false),
        }
    }

    pub(crate) fn unit_dock_now(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {

        let object_dock = self.substrate.entities.get(id).and_then(|unit| {
            if !matches!(unit.mission.effective().known(), Some(MissionType::Enter | MissionType::Patrol)) {
                return None;
            }
            let contact = unit.seldom.radio_contacts.slot(0)?;
            let building = self.substrate.entities.get(contact)?;
            if building.category() != EntityCategory::Structure { return None; }
            let at = super::ground_pose::object_get_coords(unit, self.resolved_terrain.as_ref());
            let cell = ((at.x /256) as u16, (at.y /256) as u16);
            let dock = super::building_dock_cell(&self.substrate.entities, contact, Some(id),
                self.resolved_terrain.as_ref(), rules, &self.interner)?;
            if cell != dock { return None; }
            let restore = self.object_type(building.type_ref(), rules).is_some_and(|object| object.unit_repair)

                && unit.locomotor.as_ref().is_some_and(|locomotor| locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Hover)
                && unit.navigation.nav_com().is_none();
            let aimed = unit.navigation.nav_com() == Some(NavTargetRef::object(contact));
            (restore || aimed).then_some((contact, restore))
        });
        if let Some((contact, restore)) = object_dock {
            if restore && let Some(unit) = self.substrate.entities.get_mut(id) {

                let note = unit.note_names();
                unit.navigation.store_nav_com(
                    Some(crate::sim::components::NavTargetRef::object(contact)),
                    note,
                );
            }
            self.foot_per_cell_process(id, PerCellReason::Arrival, rules, registry, effects);
            crate::sim::radio::transmit_to_contact(
                self,
                id,
                crate::sim::radio::RadioMessage::DockNow,
                rules,
                effects,
            );

            locomotor_power_off(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.scenario_rng,
                &mut self.lifecycle_test_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                &self.resolved_terrain,
                self.overlay_grid.as_ref(),
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            return true;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if entity.seldom.tether.partner().is_none()
            || entity.mission.effective()
                != crate::sim::mission::MissionId::from_known(MissionType::Enter)
        {
            return false;
        }
        let Some(contact) = entity.seldom.radio_contacts.slot(0) else {
            return false;
        };
        let (x, y) = (entity.position.rx(), entity.position.ry());
        let north = self.substrate.occupancy.first_building_on_layer(
            x,
            (y as i16).wrapping_sub(1) as u16,
            MovementLayer::Ground,
        );
        if north != Some(contact) {
            return false;
        }
        let reply = radio::transmit(
            self,
            id,
            contact,
            RadioMessage::DockNow,
            RadioPayload::default(),
            rules,
            effects,
        );

        if reply != crate::sim::radio::RadioResponse::Roger {
            let _ = self.scatter(
                id,
                None,
                super::scatter::ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            );
        }
        false
    }

    fn unit_per_cell_own_cell_refusal(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(terrain) = self.resolved_terrain.as_ref() else {
            return false;
        };
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let location = super::ground_pose::object_location(entity, Some(terrain));
        if super::motion_query::is_moving(entity) != Some(false) {
            return false;
        }
        let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
            .lookup_world(location.x, location.y);
        let refused = foot_can_enter(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            cell,
            crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
            rules,
        ) == Ok(7);
        if !refused
            || entity.on_bridge()
                && crate::sim::cell_rect::get_cellclass_fallback_leptons(
                    Some(terrain),
                    location.x,
                    location.y,
                )
                .bridge_flags_0x1180()
                    & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                    != 0
            || entity.sinking.is_active()
        {
            return false;
        }
        if entity.mission.current() == MissionId::from_known(MissionType::Enter) {
            let _ = self.scatter(
                id,
                None,
                super::scatter::ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            );
            return false;
        }
        let strength = entity.health.current();
        let center = super::ground_pose::object_get_coords(entity, Some(terrain));
        let Some(warhead) = rules.warhead(&rules.bridge_warheads.c4_name) else {
            return true;
        };
        let warhead_ref = self.interner.intern(&warhead.id);
        let at = crate::sim::projectile::ProjectileCoord::new(location.x, location.y, location.z);
        let land = crate::sim::combat::detonation_anim::land_at(
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            at,
        );
        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut self.interner,
            &mut self.scenario_rng,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            &self.lightning_storm,
            rules,
            warhead,
            strength,
            land,
            at,
            at,
            false,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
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
                &mut self.houses,
                &self.effect_anims,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                effect,
            );
        }
        self.combat_light_requests
            .emit(crate::sim::combat::CombatLightRequest::Impact {
                target_id: None,
                damage: strength,
                warhead_ref,
                coord: crate::sim::projectile::ProjectileCoord::new(center.x, center.y, center.z),
                force_create: false,
                flags: 0,
            });
        self.commit_direct_damage_receiver(
            rules,
            registry,
            crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                strength,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead_ref,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            ),
            effects,
        );
        true
    }

    pub(super) fn unit_per_cell_process(
        &mut self,
        id: u64,
        reason: PerCellReason,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {

        let entry_cell = self
            .substrate
            .entities
            .get(id)
            .map(|entity| super::foot_path::coord_cell(position_world_coord(&entity.position)));

        crate::sim::mcv_deploy::per_cell_process(self, id, rules, registry, effects);
        if !track_survives(&self.substrate.entities, id) {
            return;
        }
        let ares = rules.ares_form();

        if reason == PerCellReason::Arrival {

            if ares
                && ares_visceroid_merge(
                    &mut self.substrate,
                    &mut self.interner,
                    &self.house_alliances,
                    &mut self.houses,
                    self.resolved_terrain.as_ref(),
                    id,
                    rules,
                )
            {
                self.apply_call_follow_ups(rules, effects);
                return;
            }

            powered_unit_arrival(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.houses,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);

            if self.foot_per_cell_eaten(id, rules, registry, effects) {
                return;
            }
            if self.unit_per_cell_absorber(id, rules, registry, effects) {
                return;
            }

            if self.unit_dock_now(id, rules, registry, effects) {
                return;
            }

            if self.unit_per_cell_transport(id, rules, registry, effects) {
                return;
            }
            self.unit_per_cell_factory_clearance(id, rules, registry, effects);
        }

        if reason == PerCellReason::Arrival && per_cell_owner_alive(&self.substrate.entities, id) {
            refresh_object_sight(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &self.reveal_viewers,
                &self.path_grid,
                self.resolved_terrain.as_ref(),
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                rules,
                0,
                effects,
            );
            refresh_object_sight_border(
                &self.substrate.entities,
                &self.session,
                &mut self.fog,
                &self.houses,
                &self.reveal_viewers,
                &self.resolved_terrain,
                id,
                UninitContext::new(rules),
            );
        }

        let promote =
            reason == PerCellReason::Arrival
                && self.substrate.entities.get(id).is_some_and(|entity| {
                    !entity.miner().is_some_and(|miner| miner.unload_active())
                });
        if promote {
            self.mission_host_promote(id, self.session.binary_frame(), rules);
        }

        if reason == PerCellReason::Arrival {
            self.unit_arrival_ice(id, rules, registry, effects);
        }

        if reason == PerCellReason::Arrival {
            crate::sim::miner::per_cell_release_dock_contact(
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.ares_tunnels,
                self.session.binary_frame(),
                rules,
                id,
            );
        }

        if reason == PerCellReason::Arrival
            && self.unit_per_cell_own_cell_refusal(id, rules, registry, effects)
        {
            return;
        }

        if let (Some(cell), Some(registry)) = (entry_cell, registry) {
            unit_per_cell_overlay_crush(
                self.playfield_bounds(),
                &mut self.substrate.entities,
                &self.interner,
                &self.session,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.resolved_terrain,
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                &mut self.dirty_cells,
                &self.super_weapons,
                id,
                cell,
                rules,
                registry,
                effects,
            );
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let at = (entity.position.rx(), entity.position.ry());

        let layer = if entity.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let mut cursor = self
            .substrate
            .occupancy
            .get(at.0, at.1)
            .and_then(|list| list.first_on_layer(layer));
        let mut crushed_unit = false;
        while let Some(victim) = cursor {

            cursor = self
                .substrate
                .occupancy
                .get(at.0, at.1)
                .and_then(|list| list.next_on_layer(layer, victim));
            if victim == id {
                continue;
            }
            let Some(crusher) = self.substrate.entities.get(id) else {
                return;
            };
            let coord = position_world_coord(&crusher.position);

            let crusher_location =
                super::ground_pose::object_location(crusher, self.resolved_terrain.as_ref());
            let capability = super::bump_crush::CrushCapability::new(
                crusher.mover_facts.regular_crusher(),
                crusher.mover_facts.omni_crusher(),
            );
            if !super::bump_crush::crushes(
                victim,
                &self.substrate.entities,
                id,
                &self.house_alliances,
                &self.interner,
                (coord.x, coord.y),
                capability,
                self.session.binary_frame(),
            ) {
                continue;
            }

            if ares {
                ares_crush_damage(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    id,
                    victim,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            if let Some(entity) = self.substrate.entities.get(victim) {
                super::bump_crush::emit_crush_kill_sounds_at(
                    entity,
                    crusher_location,
                    rules,
                    &mut self.interner,
                    &mut self.sound_events,
                );
            }

            if self
                .substrate
                .entities
                .get(victim)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit)
            {
                crushed_unit = true;
                self.unit_death_explosion(rules, victim, &mut Vec::new(), registry, effects);
            }
            self.free_all_captures(victim, rules, registry, effects);


            self.record_the_kill(
                victim,
                crate::sim::combat::KillSource::Techno(Some(id)),
                crate::sim::combat::KillCallback::Terminal,
                UninitContext::new(rules).with_effects(effects),
            );
            self.apply_lifecycle_request(
                LifecycleRequest::Uninit {
                    stable_id: victim,
                    reason: UninitReason::Crush,
                },
                rules,
                effects,
            );
        }

        if crushed_unit && let Some(crusher) = self.substrate.entities.get_mut(id) {
            crusher.rocking_mut().tilt_after_unit_crush();
        }

        if per_cell_owner_alive(&self.substrate.entities, id) {
            self.foot_per_cell_process(id, reason, rules, registry, effects);
        }
    }
}

fn ares_crush_damage(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    crusher: u64,
    victim: u64,
    rules: &RuleSet,
) {
    use crate::sim::combat::veterancy::VeterancyRank;
    let Some(entity) = entities.get(victim) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let rank = match entity.veterancy.rank_kind() {
        VeterancyRank::Rookie => 0,
        VeterancyRank::Veteran => 1,
        VeterancyRank::Elite => 2,
    };
    let (damage, warhead) = object.techno_combat().combat().crush_damage(rank);
    let warhead = warhead.unwrap_or(Some(rules.bridge_warheads.c4_name.as_str()));
    let Some(warhead) = warhead.filter(|name| !name.is_empty() && damage != 0) else {
        return;
    };
    let warhead_ref = interner.intern(warhead);
    let receiver = crate::sim::combat::EntityDamageEvent::direct_receiver(
        crusher,
        damage,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        warhead_ref,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    call_follow_ups.damage(DamageNote::Object(receiver));
}

fn unit_per_cell_overlay_crush(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    super_weapons: &SuperWeapons,
    id: u64,
    entry_cell: (i16, i16),
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    effects: &mut FrameEffects<'_>,
) {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::overlay_grid::WallPointerTarget;

    let Some(terrain) = resolved_terrain.as_ref() else {
        return;
    };
    let cell = terrain.native_cell_identity(entry_cell);
    let Some(actor) = entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return;
    };
    if !crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), object) {
        return;
    }
    let Some(flags) = cell_overlay(resolved_terrain.as_ref(), overlay_grid.as_ref(), cell)
        .overlay_id
        .and_then(|id| registry.flags(id))
    else {
        return;
    };
    if !(flags.crushable || (flags.wall && object.movement_zone == MovementZone::CrusherAll)) {
        return;
    }
    let target = match cell {
        NativeCellIdentity::Real(index) => {
            let c = &terrain.cells()[index];
            WallPointerTarget::Real(c.rx, c.ry)
        }
        NativeCellIdentity::Dummy => WallPointerTarget::SharedDummy,
    };
    if let Some(sound) = flags.crush_sound.as_ref() {
        sounds.emit(crate::sim::world::SimSoundEvent::wall_crushed(
            rules.sound_name(sound),
            &actor.position,
        ));

        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    resolved_terrain.as_ref(),
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
    apply_wall_damage(
        playfield_bounds,
        &mut *rng,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        &mut *resolved_terrain,
        bridge_state,
        &mut *overlay_grid,
        &mut *dirty_cells,
        target,
        -1,
        registry,
    );
    if let Some(actor) = entities.get_mut(id) {
        actor.rocking_mut().recoil_after_overlay_crush();

        actor.foot_speed.clear_crush_slowdown();
    }
}

impl Simulation {

    fn unit_per_cell_factory_clearance(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(unit) = self.substrate.entities.get(id) else {
            return;
        };
        if unit.seldom.tether.partner().is_none() {
            return;
        }
        let nav_com = unit.navigation.nav_com();
        let nav_techno = match nav_com {
            Some(NavTargetRef::Object { id }) => {
                crate::sim::radio::as_techno(&self.substrate.entities, id)
            }
            _ => None,
        };
        let mission = unit.mission.effective().known();
        if mission == Some(MissionType::Enter)
            && (nav_techno.is_none() || nav_techno == unit.seldom.radio_contacts.slot(0))
        {
            return;
        }
        if mission == Some(MissionType::Unload) {
            return;
        }
        let position = position_world_coord(&unit.position);

        let cell = (
            (position.x / 256) as i16 as u16,
            (position.y / 256) as i16 as u16,
        );
        let at_destination =
            nav_com.is_none() || nav_com == Some(NavTargetRef::cell(cell.0, cell.1));

        let building =
            self.substrate
                .occupancy
                .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground);
        if building.is_some() && !at_destination {
            return;
        }

        let contact = unit.seldom.radio_contacts.slot(0);
        if !at_destination
            && contact.is_some_and(|contact| self.is_weapons_factory(contact, rules))
            && self.substrate.occupancy.first_building_on_layer(
                cell.0,
                cell.1,
                MovementLayer::Ground,
            ) == contact
        {
            return;
        }
        let reply = crate::sim::radio::transmit_to_contact(
            self,
            id,
            crate::sim::radio::RadioMessage::RequestClearance,
            rules,
            effects,
        );
        if reply != crate::sim::radio::RadioResponse::Queued {

            if reply != crate::sim::radio::RadioResponse::Negatory
                && let Some(unit) = self.substrate.entities.get(id)
                && self
                    .object_type(unit.type_ref(), rules)
                    .is_some_and(|object| object.harvester || object.weeder)
            {
                if let Some(archive) = unit.archive_target() {

                    let _ = self.mission_queue_exact(
                        id,
                        MissionId::from_known(MissionType::Harvest),
                        0,
                        self.session.binary_frame(),
                        &LiveReadyInputProvider { rules },
                    );
                    self.set_unit_destination(
                        id,
                        NavTargetRef::from(archive),
                        rules,
                        true,
                        effects,
                    );
                    if let Some(unit) = self.substrate.entities.get_mut(id) {
                        unit.set_archive_target(None);
                    }
                } else if unit.navigation.nav_com().is_none() {

                    let _ = self.scatter(
                        id,
                        None,
                        super::scatter::ScatterFlags::new(true, false),
                        rules,
                        registry,
                        effects,
                    );
                }
            }
            unit_per_cell_building_scatter(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                id,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        }
        let Some(unit) = self.substrate.entities.get(id) else {
            return;
        };
        let nav_com = unit.navigation.nav_com();
        if nav_com.is_some() && nav_com != Some(NavTargetRef::cell(cell.0, cell.1)) {

            if let Some(NavTargetRef::Object { id: target }) = nav_com
                && let Some(target) = crate::sim::radio::as_techno(&self.substrate.entities, target)
            {
                crate::sim::radio::transmit(
                    self,
                    id,
                    target,
                    crate::sim::radio::RadioMessage::CanDock,
                    crate::sim::radio::RadioPayload::default(),
                    rules,
                    effects,
                );
            }
            unit_per_cell_building_scatter(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                id,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        }
        let Some(object) = self.object_type(unit.type_ref(), rules) else {
            return;
        };
        if object.harvester || object.weeder {

            let _ = self.mission_queue_exact(
                id,
                MissionId::from_known(MissionType::Harvest),
                1,
                self.session.binary_frame(),
                &LiveReadyInputProvider { rules },
            );
        } else if unit.slave_manager().is_some() {

            begin_slave_hunt(&mut self.substrate, id);
            self.apply_call_follow_ups(rules, effects);
        } else {

            let Some(human) = self
                .houses
                .get(&unit.owner())
                .map(|house| house.is_controlled_by_human(self.session.rule_policy()))
            else {
                return;
            };
            if !human && contact.is_some_and(|contact| self.is_weapons_factory(contact, rules)) {
                let owner = unit.owner();
                unit_factory_post(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.scenario_rng,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    id,
                    owner,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            } else if let Some(archive) = unit.archive_target().filter(|archive| {
                Some(*archive) != nav_com.map(crate::sim::combat::TargetKind::from)
            }) {
                self.set_unit_destination(id, NavTargetRef::from(archive), rules, true, effects);
            } else {
                if let Some(unit) = self.substrate.entities.get_mut(id) {
                    unit.navigation.stop_moving();
                }

                let _ = self.scatter(
                    id,
                    None,
                    super::scatter::ScatterFlags::new(true, false),
                    rules,
                    registry,
                    effects,
                );
            }
        }
        unit_per_cell_building_scatter(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            id,
        );
        self.apply_call_follow_ups(rules, effects);
    }
}

fn unit_per_cell_building_scatter(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
) {
    let Some(unit) = entities.get(id) else {
        return;
    };
    let position = position_world_coord(&unit.position);
    let cell = (
        (position.x / 256) as i16 as u16,
        (position.y / 256) as i16 as u16,
    );
    let on_building = occupancy
        .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
        .is_some();
    if on_building
        && unit.navigation.nav_com().is_none()
        && unit.navigation.nav_list().is_empty()
        && unit.navigation.nav_queue().is_empty()
    {
        call_follow_ups.scatter(id, None, super::scatter::ScatterFlags::new(true, true));
    }
}

fn unit_factory_post(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    let Some(post) = house_return_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &*entities,
        terrain_objects,
        &mut *rng,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        owner,
        id,
    ) else {
        if let Some(unit) = entities.get_mut(id) {
            unit.set_archive_target(None);
        }
        return;
    };
    let now = binary_frame;
    let readiness = LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        occupancy,
        &mut *entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(MissionType::Move),
        0,
        now,
        &readiness,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::UnitDestination {
        id,
        target: NavTargetRef::cell(post.0, post.1),
        clear_queue: true,
    });
    call_follow_ups.push(crate::sim::world::CallFollowUp::Commence { id });
    call_follow_ups.push(crate::sim::world::CallFollowUp::ArchiveTarget {
        id,
        target: Some(crate::sim::combat::TargetKind::Cell(post.0, post.1)),
    });
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission: MissionType::AreaGuard,
        commence: false,
    });
}

impl Simulation {

    fn infantry_per_cell_process(
        &mut self,
        id: u64,
        reason: PerCellReason,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {

        let entry_cell = self.substrate.entities.get(id).map(|entity| {
            let at = position_world_coord(&entity.position);
            ((at.x / 256) as i16 as u16, (at.y / 256) as i16 as u16)
        });
        if rules.ares_form() && reason == PerCellReason::Arrival {

            let capture_target = self.substrate.entities.get(id).and_then(|actor| {
                if actor.mission.current().known() != Some(MissionType::Capture) {
                    return None;
                }
                let NavTargetRef::Object { id: target } = actor.navigation.nav_com()? else {
                    return None;
                };
                let layer = if actor.on_bridge() {
                    MovementLayer::Bridge
                } else {
                    MovementLayer::Ground
                };
                let candidate = enter_candidate(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    entry_cell?,
                    layer,
                    true,
                )?;
                if candidate != target {
                    return None;
                }
                let entity = self.substrate.entities.get(candidate)?;
                if entity.category() == EntityCategory::Structure
                    && !entity_object_type(&self.interner, entity, rules)
                        .is_some_and(|ty| ty.is_1x1_with_undeploy())
                {
                    return None;
                }
                Some(target)
            });
            if let Some(target) = capture_target {
                let outcome = self
                    .ares_capture_vehicle(id, target, rules, registry, effects)
                    .map_err(|cause| {
                        FrameAdvanceError::new(
                            self.session.tick(),
                            self.session.binary_frame(),
                            id,
                            cause,
                        )
                    })?;
                if outcome.consumed {

                    let mut context = UninitContext::new(rules).with_effects(effects);
                    self.dispatch_object_tag_event(id, 48, Some(id), None, context.reborrow());
                    self.uninit_with_context(id, context);
                }
                return Ok(outcome.bridge_state_changed);
            }
        }
        if reason == PerCellReason::Arrival
            && self.infantry_per_cell_occupy(id, rules, registry, effects)?
        {
            return Ok(false);
        }
        if reason == PerCellReason::Arrival
            && self.foot_per_cell_eaten(id, rules, registry, effects)
        {
            return Ok(false);
        }
        let entry = if reason == PerCellReason::Arrival {
            self.infantry_per_cell_building_entry(id, rules, registry, effects)?
        } else {
            Default::default()
        };
        if !entry.return_before_foot {

            if reason == PerCellReason::Arrival
                && let Some(changed) = self.infantry_per_cell_enter(id, rules, registry, effects)?
            {
                return Ok(entry.bridge_state_changed || changed);
            }

            let c4 = if reason == PerCellReason::Arrival {
                self.infantry_per_cell_c4(id, rules, registry, effects)?
            } else {
                Default::default()
            };
            let bridge_state_changed = entry.bridge_state_changed || c4.bridge_state_changed;
            if c4.returns {
                return Ok(bridge_state_changed);
            }

            if reason == PerCellReason::Arrival
                && self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.seldom.tether.partner().is_some())
            {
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
                    RadioMessage::RequestClearance,
                    rules,
                );

                if let Some(event) = self.substrate.entities.get(id).and_then(|actor| {
                    let object = self.object_type(actor.type_ref(), rules)?;
                    Some(SimSoundEvent::voc_at_location(
                        rules.sound_name(object.voice_comment.get(1)?),
                        actor,
                        self.resolved_terrain.as_ref(),
                    ))
                }) {
                    self.sound_events.emit(event);
                    effects.flush_sound(|| self.client_world(), rules);
                }
                if let Some(cell) = entry_cell {
                    infantry_full_cell_scatter(
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        id,
                        cell,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                }
            }
            if reason == PerCellReason::Arrival {
                infantry_per_cell_idle_commence(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    self.session.binary_frame(),
                    id,
                );
                self.apply_call_follow_ups(rules, effects);
            }

            if reason == PerCellReason::Arrival
                && per_cell_owner_alive(&self.substrate.entities, id)
            {
                refresh_object_sight(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.houses,
                    &self.reveal_viewers,
                    &self.path_grid,
                    self.resolved_terrain.as_ref(),
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    id,
                    rules,
                    0,
                    effects,
                );
                refresh_object_sight_border(
                    &self.substrate.entities,
                    &self.session,
                    &mut self.fog,
                    &self.houses,
                    &self.reveal_viewers,
                    &self.resolved_terrain,
                    id,
                    UninitContext::new(rules),
                );
            }
            if reason == PerCellReason::Arrival
                && infantry_arrival_drowns(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    self.resolved_terrain.as_ref(),
                    id,
                    rules,
                )
            {
                self.apply_call_follow_ups(rules, effects);
                return Ok(bridge_state_changed);
            }
            if per_cell_owner_alive(&self.substrate.entities, id) {
                self.foot_per_cell_process(id, reason, rules, registry, effects);
            }
            return Ok(bridge_state_changed);
        }
        Ok(entry.bridge_state_changed)
    }
}

fn infantry_full_cell_scatter(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell: (u16, u16),
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let layer = if entity.on_bridge() {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let key = resolved_terrain.map_or(
        crate::sim::occupancy::RawCellKey::Real(cell.0, cell.1),
        |terrain| {
            crate::sim::occupancy::RawCellKey::from_native(
                terrain,
                terrain.native_cell_identity((cell.0 as i16, cell.1 as i16)),
            )
        },
    );
    if raw_occupation.bits_at(key, layer) & 0x1C != 0x1C {
        return;
    }
    scatter_cell_objects(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        cell,
        layer,
        None,
        super::ScatterFlags::new(true, true),
        rules,
    );
}

fn infantry_per_cell_idle_commence(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    binary_frame: u32,
    id: u64,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let idle = entity.mission.queued() == MissionId::NONE
        && entity.navigation.nav_com().is_none()
        && entity.attack_target.target().is_none()
        && entity.seldom.radio_contacts.is_empty();
    if idle {
        call_follow_ups.idle(id);
        call_follow_ups.push(crate::sim::world::CallFollowUp::Commence { id });
    } else {
        let _ = crate::sim::mission::authority::commence_entity_mission(entity, binary_frame);
    }
}

fn enter_candidate(
    occupancy_grid: &OccupancyGrid,
    entity_store: &EntityStore,
    (rx, ry): (u16, u16),
    layer: MovementLayer,
    vehicle_thief: bool,
) -> Option<u64> {
    let occupancy = occupancy_grid;
    let entities = entity_store;
    let building = || occupancy.first_building_on_layer(rx, ry, MovementLayer::Ground);
    let aircraft =
        || occupancy.first_category_on_layer(rx, ry, layer, EntityCategory::Aircraft, entities);
    let unit = || occupancy.first_category_on_layer(rx, ry, layer, EntityCategory::Unit, entities);
    if vehicle_thief {
        unit().or_else(aircraft).or_else(building)
    } else {
        building().or_else(aircraft).or_else(unit)
    }
}

impl Simulation {

    fn infantry_per_cell_enter(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<Option<bool>, FrameAdvanceError> {
        use crate::sim::passenger::{BoardingArm, board_passenger};
        use crate::sim::radio::RadioResponse;
        let Some(infantry) = self.substrate.entities.get(id) else {
            return Ok(None);
        };
        if infantry.mission.effective() != MissionId::from_known(MissionType::Enter) {
            return Ok(None);
        }
        let vehicle_thief = self
            .object_type(infantry.type_ref(), rules)
            .is_some_and(|object| object.vehicle_thief);
        let layer = if infantry.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let cell = (infantry.position.rx(), infantry.position.ry());
        let Some(candidate) = enter_candidate(
            &self.substrate.occupancy,
            &self.substrate.entities,
            cell,
            layer,
            vehicle_thief,
        ) else {
            return Ok(None);
        };
        let nav_cell = match infantry.navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => Some((rx, ry)),
            _ => None,
        };
        let targeted = matches!(
            infantry.attack_target.target(),
            Some(crate::sim::combat::TargetKind::Entity(target)) if target == candidate
        );
        if !nav_com_is(infantry, candidate)
            && !targeted
            && nav_cell.and_then(|cell| {
                enter_candidate(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    cell,
                    MovementLayer::Bridge,
                    vehicle_thief,
                )
            }) != Some(candidate)
        {
            return Ok(None);
        }
        let context = UninitContext::new(rules).with_effects(effects);
        self.dispatch_object_tag_event(candidate, 1, Some(id), None, context);
        let (Some(infantry), Some(carrier)) = (
            self.substrate.entities.get(id),
            self.substrate.entities.get(candidate),
        ) else {
            return Ok(None);
        };
        let cell = (infantry.position.rx(), infantry.position.ry());
        if carrier.category() == EntityCategory::Structure {
            if self.substrate.occupancy.first_building_on_layer(
                cell.0,
                cell.1,
                MovementLayer::Ground,
            ) != Some(candidate)
                || radio::transmit_to_contact(self, id, RadioMessage::DockNow, rules, effects)
                    != RadioResponse::Roger
            {
                return Ok(None);
            }

            if rules.ares_form()
                && let Some(tunnel) =
                    ares_tunnel_type(&self.substrate.entities, &self.interner, candidate, rules)
            {
                let house = self
                    .substrate
                    .entities
                    .get(candidate)
                    .map(|building| building.owner());
                if let Some(house) = house
                    && self.ares_can_enter_tunnel(
                        id, candidate, house, tunnel, rules, registry, effects,
                    )
                {
                    return Ok(Some(false));
                }
                return self.infantry_per_cell_enter_refused(id, rules, registry, effects);
            }
            board_passenger(
                self,
                rules,
                id,
                candidate,
                BoardingArm::InfantryBuilding,
                registry,
                effects,
            );
            return Ok(Some(false));
        }
        if (carrier.position.rx(), carrier.position.ry()) != cell
            || !nav_com_is(infantry, candidate)
        {
            return Ok(None);
        }
        if radio::transmit(
            self,
            id,
            candidate,
            RadioMessage::CanEnter,
            RadioPayload::default(),
            rules,
            effects,
        ) == RadioResponse::Roger
        {
            board_passenger(
                self,
                rules,
                id,
                candidate,
                BoardingArm::InfantryTransport,
                registry,
                effects,
            );
            return Ok(Some(false));
        }
        self.infantry_per_cell_enter_refused(id, rules, registry, effects)
    }

    fn infantry_per_cell_enter_refused(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<Option<bool>, FrameAdvanceError> {
        assign_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                MissionId::from_known(MissionType::Guard),
            );
        }
        let changed = self
            .infantry_scatter_null(
                id,
                super::ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            )
            .map_err(|cause| FrameAdvanceError {
                tick: self.session.tick(),
                binary_frame: self.session.binary_frame(),
                entity_id: id,
                cause,
            })?;
        Ok(Some(changed))
    }

    fn unit_per_cell_absorber(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(unit) = self.substrate.entities.get(id) else {
            return false;
        };
        let Some(building) = self.substrate.occupancy.first_building_on_layer(
            unit.position.rx(),
            unit.position.ry(),
            MovementLayer::Ground,
        ) else {
            return false;
        };

        if rules.ares_form()
            && let Some(tunnel) =
                ares_tunnel_type(&self.substrate.entities, &self.interner, building, rules)
            && unit.mission.effective() == MissionId::from_known(MissionType::Enter)
            && nav_com_is(unit, building)
        {
            let house = unit.owner();
            if !self.ares_can_enter_tunnel(id, building, house, tunnel, rules, registry, effects) {
                self.unit_per_cell_enter_refused(id, rules, registry, effects);
            }
            return true;
        }
        if !self
            .substrate
            .entities
            .get(building)
            .and_then(|building| self.object_type(building.type_ref(), rules))
            .is_some_and(|object| object.unit_absorb)
            || unit.mission.effective() != MissionId::from_known(MissionType::Enter)
            || !nav_com_is(unit, building)
        {
            return false;
        }
        self.unit_per_cell_board(
            id,
            building,
            crate::sim::passenger::BoardingArm::UnitAbsorber,
            rules,
            registry,
            effects,
        );
        true
    }

    fn unit_per_cell_transport(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(unit) = self.substrate.entities.get(id) else {
            return false;
        };
        let cell = (unit.position.rx(), unit.position.ry());
        let layer = if unit.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let mut candidate = enter_candidate(
            &self.substrate.occupancy,
            &self.substrate.entities,
            cell,
            layer,
            false,
        );
        if candidate == Some(id) {

            candidate = self
                .substrate
                .occupancy
                .get(cell.0, cell.1)
                .and_then(|list| list.next_on_layer(layer, id));
        }
        if unit.mission.effective() != MissionId::from_known(MissionType::Enter) {
            return false;
        }
        let Some(transport) = candidate
            .filter(|&candidate| candidate != id)
            .and_then(|candidate| self.substrate.entities.get(candidate))
        else {
            return false;
        };
        if (transport.position.rx(), transport.position.ry()) != cell
            || !unit.seldom.radio_contacts.contains(transport.stable_id())
            || self
                .object_type(transport.type_ref(), rules)
                .is_none_or(|object| object.passengers <= 0)
        {
            return false;
        }
        let transport = transport.stable_id();
        self.unit_per_cell_board(
            id,
            transport,
            crate::sim::passenger::BoardingArm::UnitTransport,
            rules,
            registry,
            effects,
        );
        true
    }

    fn unit_per_cell_board(
        &mut self,
        id: u64,
        carrier: u64,
        arm: crate::sim::passenger::BoardingArm,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if crate::sim::radio::transmit_object_message(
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
            carrier,
            RadioMessage::CanEnter,
            RadioPayload::default(),
            rules,
        ) == crate::sim::radio::RadioResponse::Roger
        {
            crate::sim::passenger::board_passenger(
                self, rules, id, carrier, arm, registry, effects,
            );
        } else {
            self.unit_per_cell_enter_refused(id, rules, registry, effects);
        }
    }

    fn unit_per_cell_enter_refused(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        assign_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                MissionId::from_known(MissionType::Guard),
            );
        }
        let _ = self.scatter(
            id,
            None,
            super::ScatterFlags::new(true, true),
            rules,
            registry,
            effects,
        );
    }

    fn infantry_per_cell_occupy(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        let Some(infantry) = self.substrate.entities.get(id) else {
            return Ok(false);
        };
        if infantry.mission.effective().known() != Some(MissionType::Capture)
            || !self
                .object_type(infantry.type_ref(), rules)
                .is_some_and(|object| object.occupier || object.assaulter)
        {
            return Ok(false);
        }
        let Some(building) = infantry
            .navigation
            .nav_com()
            .and_then(NavTargetRef::object_id)
            .filter(|&building| {
                self.substrate
                    .entities
                    .get(building)
                    .is_some_and(|entity| entity.category() == EntityCategory::Structure)
            })
        else {
            return Ok(false);
        };
        let (rx, ry) = (infantry.position.rx(), infantry.position.ry());
        if self
            .substrate
            .occupancy
            .first_building_on_layer(rx, ry, MovementLayer::Ground)
            != Some(building)
        {
            return Ok(false);
        }
        if crate::sim::passenger::building_can_be_occupied_by(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &self.type_tech_levels,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            rules,
            building,
            id,
        ) {
            let context = UninitContext::new(rules).with_effects(effects);
            self.dispatch_object_tag_event(building, 1, Some(id), None, context);
            crate::sim::passenger::add_garrison_occupant(
                self, rules, id, building, registry, effects,
            )?;
            return Ok(true);
        }
        self.turn_away_from_building(id, building, rules, registry, effects)?;
        Ok(true)
    }
}

fn infantry_arrival_drowns(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::rules::terrain_rules::LandType;

    if !per_cell_owner_alive(entities, id) {
        return false;
    }
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if super::motion_query::is_moving(entity) == Some(true)
        || interner
            .object_type(entity.type_ref(), rules)
            .is_none_or(|object| {
                crate::sim::combat::veterancy::holds_c4(entity.veterancy.rank_kind(), object)
            })
    {
        return false;
    }
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let at = position_world_coord(&entity.position);
    let cell = cells.lookup_world(at.x, at.y);
    let land = cells.land_type(cell);
    if (land != LandType::Water as i32 && land != LandType::Rock as i32)
        || (entity.on_bridge() && cells.flags(cell) & 0x100 != 0)
    {
        return false;
    }
    let damage = entity.health.current();
    let warhead = interner.intern(&rules.bridge_warheads.c4_name);
    call_follow_ups.damage(DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            damage,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
    ));
    true
}

fn per_cell_owner_alive(entities: &EntityStore, id: u64) -> bool {
    entities
        .get(id)
        .is_some_and(|entity| entity.lifecycle.object_alive())
}

impl Simulation {

    pub(super) fn foot_per_cell_process(
        &mut self,
        id: u64,
        reason: PerCellReason,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if reason != PerCellReason::Arrival {
            return;
        }

        let ares = rules.ares_form();
        if ares && self.ares_foot_tiberium_damage(id, rules, registry, effects) {
            return;
        }
        self.refresh_unit_sensor_at_per_cell(id, rules, registry);

        spatial_threat_at_per_cell(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &mut self.houses,
            self.resolved_terrain.as_ref(),
            id,
            rules,
        );
        Self::foot_neighbors_at_per_cell(
            &mut self.substrate,
            &self.resolved_terrain,
            &mut self.overlay_grid,
            id,
        );
        crate::sim::world::techno_ai_cloak::uncloak_on_sensor_neighbour_after_cell_entry(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &mut self.sound_events,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        );
        per_cell_range_stop(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);
        self.dispatch_foot_cell_tag_events(
            id,
            crate::sim::world::UninitContext::new(rules).with_effects(effects),
        );

        let deck_gone = self.substrate.entities.get(id).is_some_and(|entity| {
            entity.on_bridge()
                && self.resolved_terrain.as_ref().is_some_and(|terrain| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                    let at = position_world_coord(&entity.position);
                    cells.flags(cells.lookup_world(at.x, at.y)) & 0x100 == 0
                })
        });
        if deck_gone {
            drop_as_bomb(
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
                id,
                crate::sim::world::UninitContext::new(rules).with_effects(effects),
            );
        }

        if !per_cell_owner_alive(&self.substrate.entities, id) {
            return;
        }

        let cell = self
            .substrate
            .entities
            .get(id)
            .map(|entity| super::foot_path::coord_cell(position_world_coord(&entity.position)));

        if let (Some((x, y)), Some(bounds)) = (cell, self.playfield_bounds())
            && !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(x), i32::from(y)),
                Some(bounds),
                self.resolved_terrain.as_ref(),
            )
            && self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| match entity.category() {
                    EntityCategory::Aircraft => aircraft_may_leave_map(
                        self.playfield_bounds(),
                        &self.substrate.entities,
                        &self.terrain_objects,
                        &self.session,
                        &self.team_script_vm,
                        self.resolved_terrain.as_ref(),
                        id,
                    ),
                    EntityCategory::Unit | EntityCategory::Infantry => foot_is_leaving_map(
                        self.playfield_bounds(),
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.team_script_vm,
                        self.resolved_terrain.as_ref(),
                        id,
                        rules,
                    ),
                    EntityCategory::Structure => false,
                })
        {

            if ares {
                ares_hunter_seeker_parting_strike(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            self.uninit_with_context(id, UninitContext::new(rules).with_effects(effects));
            return;
        }

        deselect_over_player_shroud(
            &mut self.substrate.entities,
            &self.session,
            &self.fog,
            &mut self.lifecycle_outputs,
            self.resolved_terrain.as_ref(),
            id,
            |_, session, _, _, _, owner| house_is_human_player(session, &self.houses, owner),
        );

        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            id,
            rules.ares_form(),
        );
        let cell = self
            .substrate
            .entities
            .get(id)
            .map(|entity| (entity.position.rx(), entity.position.ry()));

        crate::sim::world::techno_ai_cloak::sensor_reevaluate_stock_cloak(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            &self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            id,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);

        self.dispatch_object_tag_event(
            id,
            34,
            Some(id),
            None,
            UninitContext::new(rules).with_effects(effects),
        );
        promote_entity_playfield_membership_after_move(
            self.playfield_bounds(),
            &mut self.substrate.entities,
            self.resolved_terrain.as_ref(),
            id,
        );
        if let Some(cell) = cell {
            discover_on_open_ground_after_cell_entry(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.houses,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                cell,
                UninitContext::new(rules).with_effects(effects),
            );
        }
    }
}

fn discover_on_open_ground_after_cell_entry(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &crate::sim::vision::FogState,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    (rx, ry): (u16, u16),
    context: UninitContext<'_>,
) {

    let due = |entities: &EntityStore,
               session: &ScenarioSession,
               fog: &crate::sim::vision::FogState,
               houses: &Houses,
               viewer| {
        !techno_discovered_by_viewer(entities, session, houses, id, viewer)
            && fog.is_ground_open(viewer, rx, ry)
    };

    if !each_represented_player_map(session, &*houses)
        .any(|viewer| due(&*entities, session, fog, &*houses, viewer))
    {
        return;
    }
    for viewer in represented_player_maps(session, &*houses) {
        if due(&*entities, session, fog, &*houses, viewer) {
            leave_techno_discovery(
                object_placement_scope_depth,
                entities,
                discovery_follow_ups,
                interner,
                session,
                houses,
                power_states,
                triggers,
                id,
                viewer,
                context.rules(),
                0,
            );
        }
    }
}

fn per_cell_range_stop(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(category) = substrate.entities.get(id).map(|entity| entity.category()) else {
        return;
    };
    if !foot_per_cell_range_stop(
        &substrate.occupancy,
        &substrate.entities,
        &*interner,
        terrain_objects,
        alliances,
        resolved_terrain.as_ref(),
        overlays,
        session.binary_frame(),
        id,
        rules,
        registry,
    ) {
        return;
    }
    match category {
        EntityCategory::Unit => {
            set_unit_null_destination(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                session,
                debug_tools,
                rng,
                fog,
                alliances,
                lifecycle_test_events,
                sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                ares_tunnels,
                triggers,
                id,
                rules,
            );
        }
        EntityCategory::Infantry => {

            set_infantry_null_destination(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                &mut *interner,
                terrain_objects,
                session,
                debug_tools,
                &mut *rng,
                fog,
                alliances,
                &mut *lifecycle_test_events,
                &mut *sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                triggers,
                id,
                rules,
            );
        }
        _ => {}
    }
    if let Some(entity) = substrate.entities.get_mut(id) {

        entity.navigation.path_replay_mut().clear_live_head();
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "per_cell_exit_tests.rs"]
mod exit_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "per_cell_crush_tests.rs"]
mod crush_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "per_cell_infantry_tail_tests.rs"]
mod infantry_tail_tests;

#[cfg(all(test, tests_sim_movement))]
mod discovery_tests {
    use super::*;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;

    #[test]
    fn an_enemy_arriving_on_open_ground_is_discovered_by_the_current_house() {
        let mut sim = Simulation::new();
        let player = sim.interner.intern("Americans");
        let enemy = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(player, 0, None, true, 0, 10));
        sim.houses
            .register(HouseState::new(enemy, 1, None, false, 0, 10));
        *sim.fog = crate::sim::vision::FogState::new(32, 32);
        let type_ref = sim.interner.intern("TEST");
        sim.substrate
            .entities
            .insert(GameEntity::new_at_frame_zero_for_test(
                1,
                5,
                5,
                0,
                0,
                enemy,
                Health::new(100),
                type_ref,
                EntityCategory::Unit,
                0,
                5,
                true,
            ));
        let arrive = |sim: &mut Simulation| {
            sim.foot_per_cell_process(
                1,
                PerCellReason::Arrival,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                None,
                &mut FrameEffects::default(),
            );
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .discovery
                .discovered_by_current_house()
        };
        sim.fog.set_ground_bits_for_test(player, 5, 5, 0x18);
        assert!(!arrive(&mut sim), "no current house");
        sim.session.set_current_house_for_test(Some(player));
        sim.fog.set_ground_bits_for_test(player, 5, 5, 0x08);
        assert!(!arrive(&mut sim), "visible but not open");
        sim.fog.set_ground_bits_for_test(player, 5, 5, 0x18);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .lifecycle
            .set_object_alive_for_test(false);
        assert!(!arrive(&mut sim), "a dead object skips the tail");
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .lifecycle
            .set_object_alive_for_test(true);
        assert!(arrive(&mut sim));
    }
}
