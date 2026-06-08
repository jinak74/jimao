#[cfg(test)]
use std::collections::BTreeSet;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::passenger;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::radar::RadarEventRequest;
use crate::sim::radar::RadarEventType;
use crate::sim::scenario_session::ScenarioSession;
use crate::util::fixed_math::SimFixed;

use super::AresUnitLostLine;
use super::FrameChannel;
use super::FrameEffects;
#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::SimFireEvent;
use super::SimSoundEvent;
use super::Simulation;
use super::SimulationWallRuntimeHost;
use super::UninitContext;
use super::damage_consequences;
#[cfg(any(test, feature = "test-support"))]
use super::techno_ai;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::ares_tiberium::overlay_chain_reacts;
use crate::sim::entity_store::EntityStore;
use crate::sim::light_sources::publish_cell_lighting_levels;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::particles::spawn::maintain_damage_smoke_after_receive;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::client_world;
use crate::sim::world::damage_consequences::commit_work_pending;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use crate::sim::world::sim_object_admission::admit_wave;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::techno_ai::wave_update_context;

impl Simulation {

    #[cfg(test)]
    pub(crate) fn terrain_cell_level(&self, rx: u16, ry: u16) -> Option<u8> {
        terrain_cell_level(self.resolved_terrain.as_ref(), rx, ry)
    }
}

pub(crate) fn terrain_cell_level(
    terrain: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> Option<u8> {
    Some(terrain?.cell(rx, ry)?.level)
}

pub(super) fn wave_cell_target_position(
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rx: u16,
    ry: u16,
) -> ProjectileCoord {
    wave_cell_target_position_in(terrain, shared_cell_dummy, terrain, rx, ry)
}

fn wave_cell_target_position_in(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    terrain: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> ProjectileCoord {
    use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};

    match get_cellclass_fallback(terrain, i32::from(rx), i32::from(ry)) {
        CellRef::Real(cell) => crate::sim::projectile::cell_target_coord(terrain, cell.rx, cell.ry),
        CellRef::Dummy { cell } => {
            let live_dummy = if terrain.is_some() {
                cell
            } else {

                let coord = cell.snapshot().coord;
                let live_dummy = effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy);
                live_dummy.stamp_coord(coord.0, coord.1);
                live_dummy
            };
            crate::sim::projectile::dummy_cell_target_coord(&live_dummy)
        }
    }
}

impl Simulation {
    pub fn apply_fatal_lifecycle_stage(
        &mut self,
        rules: &RuleSet,
        stage: crate::sim::combat::FatalLifecycleStage,
        stable_id: u64,
        category: EntityCategory,
        mut uninit_context: UninitContext<'_>,
    ) {
        match stage {
            crate::sim::combat::FatalLifecycleStage::MaintainDamageSmoke { state } => {
                maintain_damage_smoke_after_receive(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &self.effect_anims,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    stable_id,
                    state,
                    rules,
                );
            }
            crate::sim::combat::FatalLifecycleStage::BeforeBuildingDestruction => {

                if category != EntityCategory::Structure {
                    return;
                }

                let object = self
                    .substrate
                    .entities
                    .get(stable_id)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules));
                if object.is_some_and(|object| object.can_be_occupied) {
                    passenger::garrison_eject::sell_building_occupants(
                        self,
                        rules,
                        stable_id,
                        passenger::garrison_eject::GarrisonEjectMode::Release,
                        uninit_context.effects(),
                    );
                }

                self.lighting_sources
                    .set_building_light_active(stable_id, false);
            }
            crate::sim::combat::FatalLifecycleStage::AfterDeathEffects => {
                if !matches!(category, EntityCategory::Unit | EntityCategory::Structure) {
                    return;
                }

                if self
                    .substrate
                    .entities
                    .get(stable_id)
                    .is_some_and(|entity| {
                        if self
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|object| object.crashable)
                        {
                            entity.crash.is_crashing()
                        } else {
                            entity.sinking.is_active()
                        }
                    })
                {
                    return;
                }

                let destroyed_building = (category == EntityCategory::Structure)
                    .then(|| self.substrate.entities.get(stable_id))
                    .flatten()
                    .map(|building| {
                        (
                            building.type_ref(),
                            (building.position.rx(), building.position.ry()),
                        )
                    });
                self.uninit_with_context(stable_id, uninit_context.reborrow());
                if let Some((type_id, origin)) = destroyed_building {
                    self.building_after_destruction(
                        rules,
                        uninit_context.registry(),
                        type_id,
                        origin,
                        uninit_context.effects(),
                    );
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn tick_combat_with_fatal_lifecycle(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        tick_ms: u32,
        logic_order: &[u64],
        fire_suppressed: &BTreeSet<u64>,
        projectile_detonations: &[crate::sim::projectile::ProjectileDetonation],
        frame_effects: &mut FrameEffects<'_>,
    ) -> crate::sim::combat::CombatTickResult {
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut result = crate::sim::combat::world_fire::tick_combat(
            self,
            &mut run,
            rules,
            overlay_registry,
            tick_ms,
            logic_order,
            fire_suppressed,
            projectile_detonations,
        );
        result.consequences.finish_navigation(run.finish());
        result
    }

    pub fn commit_fire_visit(
        &mut self,
        visit: crate::sim::combat::world_fire::FireVisit,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::FIRING);
        #[cfg(test)]
        if let crate::sim::combat::world_fire::FireVisit::Building { id, shot } = &visit
            && crate::sim::combat::receiver_fixture::substitute_building_fire(
                &self.session,
                &mut self.substrate,
                *id,
                *shot,
                rules,
            )
        {
            return damage_consequences::DamageCommitReceipt {
                area_result: None,
                structure_destroyed: false,
                bridge_state_changed: false,
            };
        }
        #[cfg(test)]
        let observed_direct = match &visit {
            crate::sim::combat::world_fire::FireVisit::Direct { id, .. } => Some(*id),
            crate::sim::combat::world_fire::FireVisit::Building { id, .. } => Some(*id),
            _ => None,
        };
        #[cfg(test)]
        if let Some(id) = observed_direct {
            crate::sim::combat::receiver_fixture::observe_fire_visit(self, id, "entry");
        }

        if crate::sim::combat::world_fire::visit_without_target(
            &mut self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &mut self.main_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            &visit,
            rules,
            frame_effects,
        ) {
            return self.commit_no_fire(rules, frame_effects);
        }
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut emit = crate::sim::combat::CombatEmit::default();
        let mut pings = Vec::new();
        crate::sim::combat::world_fire::visit_fire(
            self,
            &mut run,
            visit,
            rules,
            overlay_registry,
            &mut emit,
            &mut pings,
        );
        let crate::sim::combat::CombatEmit {
            effects,
            fire_events,

            damage_events: _,
            remove_attack: _,
            spawn_target_updates: _,
            drain_links: _,
        } = emit;
        let receipt = damage_consequences::DamageConsequences::live_fire(
            effects,
            pings,
            run.finish(),
            fire_events,
        )
        .commit(self, rules, frame_effects);
        #[cfg(test)]
        if let Some(id) = observed_direct {
            crate::sim::combat::receiver_fixture::observe_fire_visit(self, id, "return");
        }
        receipt
    }

    pub(crate) fn commit_no_fire(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {

        if !commit_work_pending(self.overlay_grid.as_ref(), self.smudge_grid.as_ref()) {
            return damage_consequences::DamageCommitReceipt::default();
        }
        damage_consequences::DamageConsequences::live_fire(
            Default::default(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .commit(self, rules, frame_effects)
    }

    pub(crate) fn commit_logic_projectile_detonations(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        detonations: &[crate::sim::projectile::ProjectileDetonation],
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if detonations.is_empty() {
            return false;
        }
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let commit = crate::sim::combat::world_receiver::commit_projectiles(
            self,
            &mut run,
            detonations,
            rules,
            overlay_registry,
        );
        let terrain_navigation_changed_cells = run.finish();

        #[cfg(test)]
        if let Some(fixture) = self.receiver_fixture.as_mut() {
            let changed = commit.effects.bridge_state_changed;
            fixture
                .tail_effects
                .push((commit.effects, commit.under_attack_events));
            return changed;
        }
        self.absorb_noncombat_damage_effects(
            rules,
            commit.effects,
            commit.under_attack_events,
            terrain_navigation_changed_cells,
            frame_effects,
        )
        .bridge_state_changed
    }

    pub(crate) fn commit_fired_wave(
        &mut self,
        rules: &RuleSet,
        event: &SimFireEvent,
        wave_type: u8,
        weapon_index: i32,
    ) {
        if let Some(wave) = prepare_fired_wave(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            rules,
            event,
            wave_type,
        ) {

            if rules.ares()
                && let Some(owner) = self.substrate.entities.get_mut(event.attacker_id)
            {
                owner.record_ares_wave_weapon_slot(weapon_index as u8);
            }
            self.admit_fired_wave(event.attacker_id, wave, rules);
        }
    }
}

pub(super) fn prepare_fired_wave(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    event: &SimFireEvent,
    wave_type: u8,
) -> Option<crate::sim::wave::Wave> {

    debug_assert!(matches!(wave_type, 0 | 3) || (rules.ares() && wave_type < 3));
    let target = match event.target {

        crate::sim::combat::TargetKind::Entity(_) => {
            crate::sim::combat::fire_coord::effect_target_coordinate(
                entities,
                interner,
                terrain_objects,
                terrain,
                shared_cell_dummy,
                rules,
                event.target.projectile_target(terrain_objects, terrain),
            )?
        }
        crate::sim::combat::TargetKind::Cell(rx, ry) => {
            wave_cell_target_position(terrain, shared_cell_dummy, rx, ry)
        }
    };
    let wave = if rules.ares() {

        crate::sim::wave::Wave::new_owned(
            wave_type,
            event.attacker_id,
            event.target,
            event.fire_coord,
            target,
        )
        .with_ares_weapon(event.weapon_id)
    } else {

        crate::sim::wave::Wave::new_owned(
            wave_type,
            event.attacker_id,
            event.target,
            target,
            event.fire_coord,
        )
    };
    Some(wave)
}

impl Simulation {

    pub(super) fn admit_fired_wave(
        &mut self,
        attacker_id: u64,
        mut wave: crate::sim::wave::Wave,
        rules: &RuleSet,
    ) {
        let stable_id = self.substrate.allocate_stable_id();
        if !wave.constructor_distance_is_live(self.session.map_exceeds_original_size()) {

            self.waves.spawn(stable_id, wave);
            self.active_wave_links.link(attacker_id, stable_id);
            let retired = self.retire_non_entity_object(stable_id, UninitContext::new(rules));
            debug_assert!(retired);
            return;
        }

        next_native_runtime_id(&mut self.native_unique_ids);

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
            &wave,
            rules,
        );
        let terminal = wave.initialize(context, self.resolved_terrain.as_ref());
        admit_wave(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.smudge_grid.as_ref(),
            stable_id,
            wave,
        );
        self.active_wave_links.link(attacker_id, stable_id);
        if terminal {
            let retired = self.retire_non_entity_object(stable_id, UninitContext::new(rules));
            debug_assert!(retired);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn visit_combat_tail(
        &mut self,
        first_tail_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut bridge_state_changed = false;
        let mut index = 0;
        while index < self.substrate.logic.len() {
            let stable_id = self.substrate.logic.as_slice()[index];
            if stable_id >= first_tail_id && !self.substrate.entities.contains(stable_id) {
                bridge_state_changed |= self
                    .object_ai_visit_one_with_effects(
                        stable_id,
                        rules,
                        &mut techno_ai::ObjectAiCtx {
                            effects: frame_effects.reborrow(),
                            overlay_registry,
                            ..techno_ai::ObjectAiCtx::default()
                        },
                    )
                    .bridge_state_changed;
            }
            index += 1;
        }
        bridge_state_changed
    }

    pub(super) fn commit_logic_wave_damage_request(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        request: &crate::sim::wave::WaveDamageRequest,
        frame_effects: &mut FrameEffects<'_>,
    ) {

        if self
            .waves
            .get(request.wave_id)
            .and_then(|wave| wave.owner_id())
            != Some(request.firer_id)
        {
            return;
        }

        use crate::sim::occupancy::CellObjectMember as CellObject;

        fn current_order(
            occupancy: &crate::sim::occupancy::OccupancyGrid,
            terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
            rx: u16,
            ry: u16,
            layer: MovementLayer,
        ) -> Vec<CellObject> {
            occupancy
                .cell_objects(rx, ry, layer, terrain_objects.members_at((rx, ry)))
                .collect()
        }

        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);

        let mut effects = crate::sim::combat::DeathEffects::default();
        let mut under_attack_events = Vec::new();

        {
            for recorded in &request.recorded_cells {
                let cell = recorded.current_cell(self.resolved_terrain.as_ref());

                let Some(firer) = self
                    .waves
                    .get(request.wave_id)
                    .and_then(|wave| wave.owner_id())
                    .and_then(|id| self.substrate.entities.get(id))
                else {
                    break;
                };
                let Some(object_type) = self.interner.object_type(firer.type_ref(), rules) else {
                    break;
                };

                let weapon_name = match request.ares_weapon {
                    Some(weapon) => Some(self.interner.resolve(weapon)),
                    None => crate::sim::combat::combat_weapon::primary_for_tier(
                        object_type,
                        firer.veterancy.rank(),
                    ),
                };
                let Some(weapon) = weapon_name.and_then(|name| rules.weapon(name)) else {
                    break;
                };
                let raw_ambient_damage = weapon.ambient_damage;
                let Some(warhead_name) = weapon.warhead.as_deref() else {
                    break;
                };
                let warhead_ref = self.interner.intern(warhead_name);
                let mut shared_damage = raw_ambient_damage;

                if !cell.real {
                    continue;
                }
                let (Ok(rx), Ok(ry)) = (u16::try_from(cell.rx), u16::try_from(cell.ry)) else {
                    continue;
                };
                let layer = if crate::sim::cell_kernel::selects_infantry_bridge_layer(
                    cell.structural_bridge,
                    cell.level as u8,
                    request.wave_z,
                ) {
                    MovementLayer::Bridge
                } else {
                    MovementLayer::Ground
                };

                let mut current = current_order(
                    &self.substrate.occupancy,
                    &self.terrain_objects,
                    rx,
                    ry,
                    layer,
                )
                .first()
                .copied();
                while let Some(receiver_object) = current {

                    let firer = self
                        .waves
                        .get(request.wave_id)
                        .and_then(|wave| wave.owner_id());
                    let receiver = match receiver_object {
                        CellObject::Entity(id)
                            if Some(id) != firer
                                && self
                                    .substrate
                                    .entities
                                    .get(id)
                                    .is_some_and(|actor| actor.is_live_on_map()) =>
                        {
                            let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                                id,
                                shared_damage,
                                0,
                                firer.unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
                                None,
                                warhead_ref,
                                crate::sim::combat::ReceiverCallFlags {
                                    ignore_defenses: false,
                                    arg6: false,
                                },
                            );
                            Some(crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(
                                event,
                            ))
                        }
                        CellObject::Terrain(id)
                            if self
                                .terrain_objects
                                .get(id)
                                .is_some_and(|tree| tree.is_live() && tree.health() > 0) =>
                        {
                            Some(crate::sim::combat::combat_aoe::AreaDamageReceiver::Terrain(
                                crate::sim::combat::TerrainDamageEvent {
                                    stable_id: id,
                                    rx,
                                    ry,
                                    damage: shared_damage,
                                    distance_leptons: 0,
                                    warhead_ref,
                                    near_center_ic_isolation_eligible: false,
                                    damage_writeback: None,
                                },
                            ))
                        }
                        _ => None,
                    };
                    if let Some(receiver) = receiver {
                        #[cfg(any(test, feature = "test-support"))]
                        self.trace_lifecycle_for_test(
                            LifecycleTestEvent::WaveDamageReceiverSelected {
                                wave_id: request.wave_id,
                                target_id: match receiver_object {
                                    CellObject::Entity(id) | CellObject::Terrain(id) => id,
                                },
                                scenario_rng_state: self.scenario_rng.state(),
                            },
                        );
                        let (nested, damage) = crate::sim::combat::world_receiver::commit_receiver(
                            self,
                            &mut run,
                            receiver,
                            rules,
                            overlay_registry,
                            &mut under_attack_events,
                        );
                        shared_damage = damage;
                        effects.append(nested);
                    }

                    let order = current_order(
                        &self.substrate.occupancy,
                        &self.terrain_objects,
                        rx,
                        ry,
                        layer,
                    );
                    current = order
                        .iter()
                        .position(|&item| item == receiver_object)
                        .and_then(|index| order.get(index + 1).copied());
                }

                if rules.ares()
                    && overlay_chain_reacts(self.overlay_grid.as_ref(), (rx, ry), overlay_registry)
                {
                    self.ares_cell_chain_react((rx, ry), rules, overlay_registry, run.effects());
                }
                if let (Some(grid), Some(registry)) = (self.overlay_grid.as_mut(), overlay_registry)
                    && let Some(overlay_id) = grid.cell(rx, ry).overlay_id
                    && let Some(flags) = registry.flags(overlay_id)
                {
                    let _chain_reaction_no_op = flags.chain_reaction;

                    if flags.wall
                        && (!rules.ares()
                            || rules
                                .warhead(warhead_name)
                                .is_some_and(|warhead| warhead.wall))
                    {
                        let _wall = {
                            let mut host = SimulationWallRuntimeHost {
                                dirty_cells: &mut self.dirty_cells,
                                zone_grid: &mut self.zone_grid,
                                path_grid: &mut self.path_grid,
                                bridge_state: self.bridge_state.as_ref(),
                                playfield_bounds: *self.playfield_bounds,
                            };
                            crate::sim::overlay_grid::damage_wall_overlay_with_runtime_host(
                                grid,
                                registry,
                                self.resolved_terrain.as_mut(),
                                crate::sim::overlay_grid::WallPointerTarget::Real(rx, ry),
                                raw_ambient_damage,
                                &mut self.scenario_rng,
                                Some(&mut host),
                            )
                        };
                        #[cfg(any(test, feature = "test-support"))]
                        effects.wall_mutations.extend(_wall.mutations);
                    }
                }

                self.roll_cliff_collapse(
                    rx,
                    ry,
                    rules,
                    overlay_registry,
                    run.effects(),
                    &mut effects,
                );
            }
        }

        let terrain_navigation_changed_cells = run.finish();
        if let Some(terrain) = self.resolved_terrain.as_ref() {
            *self.real_cell_bridge_flags_0x1180 = terrain.capture_real_cell_bridge_flags_0x1180();
        }
        self.absorb_noncombat_damage_effects(
            rules,
            effects,
            under_attack_events,
            terrain_navigation_changed_cells,
            frame_effects,
        );
    }

    pub(crate) fn roll_cliff_collapse(
        &mut self,
        rx: u16,
        ry: u16,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        #[cfg_attr(
            not(any(test, feature = "test-support")),
            allow(
                unused_variables,
                reason = "only the test-support receiver records into it"
            )
        )]
        effects: &mut crate::sim::combat::DeathEffects,
    ) {
        let destroyable_cliff = self
            .resolved_terrain
            .as_ref()
            .is_some_and(|terrain| terrain.is_destroyable_cliff(rx, ry));
        if destroyable_cliff {
            let chance_draw = self.scenario_rng.next_range_u32_inclusive(0, 99) as i32;
            if chance_draw < rules.combat_damage.collapse_chance
                && let Some(mutation) = self.resolved_terrain.as_mut().and_then(|terrain| {
                    terrain.collapse_destroyable_cliff_terrain(
                        rx,
                        ry,
                        overlay_registry.and_then(|registry| registry.cliff_back_rock()),
                        |cell_x, cell_y| {
                            if let Some(grid) = self.overlay_grid.as_mut() {
                                let _ = grid.clear_overlay(cell_x, cell_y);
                            }
                            if let Some(grid) = self.smudge_grid.as_mut() {
                                let _ = grid.clear_cell_slot(cell_x, cell_y);
                            }
                        },
                    )
                })
            {

                publish_cell_lighting_levels(
                    &mut self.lighting_sources,
                    self.resolved_terrain.as_ref(),
                    mutation
                        .original_footprint
                        .iter()
                        .chain(&mutation.changed_cells)
                        .copied(),
                );

                rebuild_dynamic_navigation(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &mut self.structure_navigation_cells,
                    self.resolved_terrain.as_ref(),
                    self.bridge_state.as_ref(),
                    self.overlay_grid.as_ref(),
                    rules,
                );

                for &coord in &mutation.original_footprint {

                    let _receipt =
                        self.stop_all_targeting_cell(coord.0, coord.1, rules, frame_effects);
                    #[cfg(any(test, feature = "test-support"))]
                    effects.cell_target_detaches.extend(_receipt.cell_detaches);
                    self.dirty_cells.mark_radar([coord]);
                }
                for &coord in &mutation.original_footprint {
                    self.dirty_cells.mark_tactical_once(coord);
                }

                let anim_types = crate::rules::effect_asset_catalog::CLIFF_COLLAPSE_ANIMS
                    .map(|name| self.interner.intern(name));
                for &(cell_x, cell_y) in &mutation.animation_cells {
                    for _ in 0..2 {
                        let type_index = self.scenario_rng.next_range_u32_inclusive(0, 2) as usize;

                        let jitter_y = self.scenario_rng.next_range_u32_inclusive(0, 16) as i32 - 8;
                        let jitter_x =
                            self.scenario_rng.next_range_u32_inclusive(0, 24) as i32 - 12;
                        let level = self
                            .resolved_terrain
                            .as_ref()
                            .expect("collapse terrain retained")
                            .collapse_animation_level(cell_x, cell_y);
                        let delay = self.scenario_rng.next_range_u32_inclusive(0, 2) as u16;
                        let world_coord = crate::sim::anim_class::AnimWorldCoord {
                            x: i32::from(cell_x)
                                .wrapping_mul(256)
                                .wrapping_add(128)
                                .wrapping_add(jitter_x),
                            y: i32::from(cell_y)
                                .wrapping_mul(256)
                                .wrapping_add(128)
                                .wrapping_add(jitter_y),
                            z: i32::from(level).wrapping_mul(104),
                        };
                        let mut descriptor = crate::sim::components::AnimClassSpawnDescriptor::new(
                            anim_types[type_index],
                            cell_x as u16,
                            cell_y as u16,
                            SimFixed::from_num(128 + jitter_x),
                            SimFixed::from_num(128 + jitter_y),
                            level as u8,
                        );
                        descriptor.delay = delay;
                        descriptor.loop_count = 1;
                        descriptor.draw_flags = 0x600;
                        descriptor.z_adjust = 0;
                        descriptor.reverse = false;

                        let _ = spawn_anim_at_world(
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
                        );
                    }
                }

                let terrain = self
                    .resolved_terrain
                    .as_ref()
                    .expect("collapse terrain retained");
                for &(cell_x, cell_y) in &mutation.changed_cells {
                    if let Some(cell) = terrain.cell(cell_x, cell_y) {
                        self.dynamic_terrain_cells.record(cell);
                    }
                }
            }
        }
    }

    pub(crate) fn commit_direct_damage_receiver(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        event: crate::sim::combat::EntityDamageEvent,
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut under_attack_events = Vec::new();
        let effects = crate::sim::combat::world_receiver::commit_entities(
            self,
            &mut run,
            std::slice::from_ref(&event),
            Some(false),
            rules,
            overlay_registry,
            &mut under_attack_events,
        );
        let terrain_navigation_changed_cells = run.finish();
        self.absorb_noncombat_damage_effects(
            rules,
            effects,
            under_attack_events,
            terrain_navigation_changed_cells,
            frame_effects,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn receive_own_health_c4(&mut self, id: u64, rules: &RuleSet) {
        receive_own_health_c4(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            id,
            rules,
        )
    }
}

pub fn receive_own_health_c4(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    let Some(health) = entities.get(id).map(|e| e.health.current()) else {
        return;
    };
    let warhead = interner.intern(&rules.bridge_warheads.c4_name);

    call_follow_ups.damage(super::DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            health,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        ),
    ));
}

impl Simulation {

    pub(crate) fn commit_direct_terrain_damage_receiver(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        event: crate::sim::combat::TerrainDamageEvent,
        ignore_defenses: bool,
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut under_attack_events = Vec::new();
        let (effects, _) = crate::sim::combat::world_receiver::commit_terrain(
            self,
            &mut run,
            event,
            ignore_defenses,
            rules,
            overlay_registry,
            &mut under_attack_events,
        );
        let terrain_navigation_changed_cells = run.finish();
        self.absorb_noncombat_damage_effects(
            rules,
            effects,
            under_attack_events,
            terrain_navigation_changed_cells,
            frame_effects,
        )
    }

    pub(crate) fn commit_noncombat_aoe_hits(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        hits: &[crate::sim::combat::EntityDamageEvent],
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let receivers = hits
            .iter()
            .copied()
            .map(crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity)
            .collect::<Vec<_>>();
        self.commit_noncombat_aoe_receivers(rules, overlay_registry, &receivers, frame_effects);
    }

    pub(crate) fn commit_noncombat_aoe_receivers(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        receivers: &[crate::sim::combat::combat_aoe::AreaDamageReceiver],
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {
        let mut run =
            crate::sim::combat::world_receiver::ReceiverRun::default().with_effects(frame_effects);
        let mut under_attack_events = Vec::new();
        let (effects, area_result) = crate::sim::combat::world_receiver::commit_area_with_dispatch(
            self,
            &mut run,
            receivers,
            rules,
            overlay_registry,
            &mut under_attack_events,
        );
        let terrain_navigation_changed_cells = run.finish();
        let mut receipt = self.absorb_noncombat_damage_effects(
            rules,
            effects,
            under_attack_events,
            terrain_navigation_changed_cells,
            frame_effects,
        );
        receipt.area_result = Some(area_result);
        receipt
    }

    pub(crate) fn absorb_noncombat_damage_effects(
        &mut self,
        rules: &RuleSet,
        effects: crate::sim::combat::DeathEffects,
        under_attack_events: Vec<crate::sim::combat::UnderAttackEvent>,
        terrain_navigation_changed_cells: Vec<(u16, u16)>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> damage_consequences::DamageCommitReceipt {
        damage_consequences::DamageConsequences::immediate(
            effects,
            under_attack_events,
            terrain_navigation_changed_cells,
        )
        .commit(self, rules, frame_effects)
    }
}

pub(crate) fn notify_house_under_attack(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    event: crate::sim::combat::UnderAttackEvent,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    submit_under_attack_warning(
        entities,
        interner,
        session,
        fog,
        alliances,
        &mut *sounds,
        houses,
        terrain,
        super_weapons,
        event,
        rules,
        effects,
    );
    call_follow_ups.tag(crate::sim::trigger_runtime::TagNote::HouseAttacked(
        event.owner,
    ));
}

pub(crate) fn submit_under_attack_warning(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    event: crate::sim::combat::UnderAttackEvent,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    crate::sim::world::Simulation::dispatch_under_attack_events(
        interner,
        session,
        alliances,
        &mut *sounds,
        houses,
        &[event],
        rules,
    );

    let building_warning = matches!(
        event.line,
        crate::sim::combat::UnderAttackLine::House { .. }
    );
    if building_warning || session.current_house() == Some(event.owner) {
        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

impl Simulation {

    pub(crate) fn dispatch_under_attack_events(
        interner: &StringInterner,
        session: &ScenarioSession,
        house_alliances: &HouseAlliances,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        houses: &Houses,
        events: &[crate::sim::combat::UnderAttackEvent],
        rules: &RuleSet,
    ) {
        let game_mode_nonzero = session.game_mode_nonzero();
        for event in events {
            let Some(object) = interner.object_type(event.victim_type, rules) else {
                continue;
            };

            let (miner, allies) = match event.line {
                crate::sim::combat::UnderAttackLine::OreMiner => (true, false),
                crate::sim::combat::UnderAttackLine::House { allies } => (
                    object.undeploys_into.is_some() && object.resource_gatherer,
                    allies,
                ),
            };
            let event_type = if miner {
                RadarEventType::HarvesterUnderAttack
            } else {
                RadarEventType::BaseUnderAttack
            };
            if event.own_alert {
                sound_events.emit(SimSoundEvent::UnderAttack {
                    rx: event.rx,
                    ry: event.ry,
                    owner: event.owner,
                    miner,
                    radar: RadarEventRequest::new(event_type, event.rx, event.ry),
                });
            }
            if !allies {
                continue;
            }
            let victim_passive = houses
                .get(&event.owner)
                .is_some_and(|house| house.multiplay_passive());
            if game_mode_nonzero && victim_passive {
                continue;
            }
            let listeners: Vec<InternedId> = houses
                .order()
                .iter()
                .copied()
                .filter(|&listener| {
                    listener != event.owner
                        && houses.get(&listener).is_some_and(|house| house.is_human())
                        && house_alliances.is_allied(interner, event.owner, listener)
                })
                .collect();
            for listener in listeners {
                sound_events.emit(SimSoundEvent::AllyUnderAttack {
                    owner: listener,
                    radar: RadarEventRequest::new(
                        RadarEventType::AllyUnderAttack,
                        event.rx,
                        event.ry,
                    ),
                });
            }
        }
    }
}

pub(crate) fn dispatch_unit_lost_events(
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    events: &[crate::sim::combat::UnitLostEvent],
) {
    for event in events {
        if !owner_is_human(session, houses, event.owner) {
            continue;
        }

        let ares = event.ares.as_ref().map(|ares| AresUnitLostLine {
            eva: interner.intern(&ares.eva),
            radar_event: ares.radar_event,
        });
        sounds.emit(SimSoundEvent::UnitLost {
            owner: event.owner,
            radar: RadarEventRequest::new(RadarEventType::UnitLost, event.rx, event.ry),
            type_id: event.type_id,
            ares,
        });
    }
}
