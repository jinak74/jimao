use super::GameEntity;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::AnimStore;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
#[cfg(test)]
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
#[cfg(test)]
use crate::sim::overlay_grid::OverlayGrid;
#[cfg(test)]
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::SlaveManager;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(test)]
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
#[cfg(test)]
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;
pub(crate) use receiver::ares_cell_spread_items;
pub(crate) use receiver::ares_cell_spread_technos;
pub(crate) use receiver::copy_ares_emp_to_undeployed;
pub(crate) use receiver::recover_ares_emp_foot_mission;
pub(crate) use receiver::update_ares_emp_operability;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct EmpState {
    remaining: i32,
    sparkle: Option<u64>,
    last_mission: i32,
}
impl Default for EmpState {
    fn default() -> Self {

        Self {
            remaining: 0,
            sparkle: None,
            last_mission: -1,
        }
    }
}
impl GameEntity {

    pub fn emp_remaining(&self) -> i32 {
        self.emp.remaining
    }

    pub fn is_under_emp(&self) -> bool {
        Self::under_emp(
            self.emp.remaining,
            (self.category() == crate::map::entities::EntityCategory::Unit)
                .then_some(self.unit_death_counter.get()),
        )
    }

    pub fn is_immobilized(&self, frame: i32) -> bool {
        self.is_under_emp() || self.is_webbed(frame)
    }

    pub(crate) fn under_emp(emp_remaining: i32, unit_death_counter: Option<i32>) -> bool {
        emp_remaining > 0 || unit_death_counter.is_some_and(|counter| counter != -1)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_emp_remaining_for_test(&mut self, remaining: i32) {
        self.emp.remaining = remaining;
    }
    pub(crate) fn emp_sparkle(&self) -> Option<u64> {
        self.emp.sparkle
    }

    pub(in crate::sim) fn hold_emp_sparkle(
        &mut self,
        anim: u64,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) {
        self.emp.sparkle = Some(anim);
    }
    pub(crate) fn emp_anim_pointer_expired(&mut self, expired: u64) {
        if self.emp.sparkle == Some(expired) {
            self.emp.sparkle = None;
        }
    }

    pub(crate) fn emp_last_mission(&self) -> i32 {
        self.emp.last_mission
    }

    pub(crate) fn remember_emp_last_mission(&mut self, raw: i32) {
        self.emp.last_mission = raw;
    }

    pub(crate) fn ares_deactivation_advisable(&self) -> bool {
        receiver::advisable(self)
    }
    pub(crate) fn hash_emp_state<H: Hasher>(&self, hasher: &mut H) {
        if self.emp != EmpState::default() {
            b"techno-emp-v1".hash(hasher);
            self.emp.hash(hasher);
        }
    }
}

mod receiver {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::{object_type::ObjectType, ruleset::RuleSet, warhead_type::WarheadType};
    use crate::sim::{
        anim_class::AnimWorldCoord,
        components::AnimClassSpawnDescriptor,
        mission::MissionType,
        world::{FrameEffects, Simulation},
    };
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum EmpDelivery {
        Rejected,
        Applied,

        Unsupported,
    }

    fn capped_duration(old: i32, delta: i32, cap: i32) -> i32 {
        crate::sim::timer::ares_capped_duration(old, delta, cap).max(0)
    }
    fn duration_delta(duration: i32, modifier: NativeF64Bits) -> i32 {
        X87::fistp_i32_masked(X87::mul(
            X87::load_i32(duration),
            X87::load_f64(if duration > 0 {
                modifier
            } else {
                NativeF64Bits::ONE
            }),
        ))
    }
    pub(super) fn advisable(entity: &GameEntity) -> bool {

        !matches!(
            entity.mission.effective().known(),
            Some(MissionType::Unload | MissionType::Selling | MissionType::Construction)
        )
    }
    impl GameEntity {

        pub(crate) fn ares_emp_immune(&self, object: &ObjectType, rules: &RuleSet) -> bool {
            let Some(kind) = object.emp_rules() else {
                return true;
            };
            let default_immune = match self.category() {
                EntityCategory::Infantry => !object.cyborg,

                EntityCategory::Unit | EntityCategory::Aircraft => object.organic,
                EntityCategory::Structure => !building_emp_prone(object, rules),
            };
            kind.immune().unwrap_or(default_immune)
                || object
                    .promotion_abilities()
                    .is_some_and(|abilities| abilities.emp_immune(self.veterancy.rank()))
        }
    }

    fn building_emp_prone(object: &crate::rules::object_type::ObjectType, rules: &RuleSet) -> bool {
        let super_weapon = |name: Option<&str>| {
            name.and_then(|name| rules.super_weapon_index(name))
                .is_some()
        };
        !object.invisible_in_game
            && ((object.powered && object.power_drain() > 0)
                || object.radar
                || super_weapon(object.super_weapon.as_deref())
                || super_weapon(object.super_weapon2.as_deref())
                || object.undeploys_into.is_some()
                || object.powers_unit.is_some()
                || object.sensors
                || object.laser_fence_post
                || object.gap_generator)
    }

    fn visit_emp_cells(center: (i16, i16), radius: i32, mut visit: impl FnMut((i16, i16))) {
        visit(center);
        for ring in 1..=radius {
            let (mut x, mut y) = (-1i32, -ring);
            let (mut advance, mut mirror_advance) = (true, true);
            loop {
                visit((
                    center.0.wrapping_add(x as i16),
                    center.1.wrapping_add(y as i16),
                ));
                if x == 1 && y == ring {
                    break;
                }
                if advance {
                    x += 1;
                    advance = x == 0;
                } else if x < 0 {
                    x = -x;
                    advance = mirror_advance;
                } else {
                    y += 1;
                    let magnitude = y.abs();
                    x = -2 * (ring - magnitude) - 1;
                    let edge = x + magnitude;
                    advance = edge >= 0;
                    if edge < 0 {
                        x = if edge == -1 {
                            x + 1
                        } else {
                            -ring + magnitude / 2
                        };
                    }
                    mirror_advance = advance;
                }
            }
        }
    }

    fn emp_ground_in_range(
        impact: crate::sim::projectile::ProjectileCoord,
        coord: [i32; 3],
        spread: f64,
    ) -> bool {
        let delta = [
            coord[0].wrapping_sub(impact.x),
            coord[1].wrapping_sub(impact.y),
            coord[2].wrapping_sub(impact.z),
        ];
        let cutoff = spread * 256.0;
        if cutoff < 0.0 || cutoff.is_nan() {
            return false;
        }
        let square = delta.map(|value| {
            let value = f64::from(value);
            value * value
        });
        square[0] + square[1] + square[2] <= cutoff * cutoff
    }
    impl Simulation {

        pub(crate) fn apply_ares_emp_detonation(
            &mut self,
            impact: crate::sim::projectile::ProjectileCoord,
            source: Option<u64>,
            warhead: &WarheadType,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) {
            if !warhead.ares_rules().is_some_and(|emp| emp.duration() != 0) {
                return;
            }
            for target in ares_cell_spread_items(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                impact,
                warhead.cell_spread_f64,
                rules,
            ) {
                let result = self.deliver_ares_emp(target, source, warhead, rules, effects);
                if result == EmpDelivery::Unsupported {
                    log::debug!("Ares EMP victim {target} requires a later dependency chain");
                }
            }
        }
    }

    pub(crate) fn ares_cell_spread_items(
        occupancy: &OccupancyGrid,
        entity_store: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        impact: crate::sim::projectile::ProjectileCoord,
        spread: f64,
        rules: &RuleSet,
    ) -> Vec<u64> {
        use crate::sim::movement::{air_movement, ground_pose};
        let range = X87::fistp_i32_masked(X87::add(
            X87::load_f64(NativeF64Bits::from_bits(spread.to_bits())),
            X87::load_f64(NativeF64Bits::from_bits(0.99f64.to_bits())),
        )) as u32;
        let cells = resolved_terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let center = crate::sim::movement::coord_cell(crate::sim::components::DriveCoord {
            x: impact.x,
            y: impact.y,
            z: impact.z,
        });
        let terrain = resolved_terrain;
        let keep = |occupant: u64| -> Option<(i32, u64)> {
            let entity = entity_store.get(occupant)?;
            if entity.category() == EntityCategory::Structure
                && interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|kind| kind.invisible_in_game)
            {
                return None;
            }
            let coord = ground_pose::target_get_coords(
                crate::sim::combat::TargetKind::Entity(occupant),
                entity_store,
                voxel_anims,
                terrain_objects,
                cells.as_ref(),
            )?;

            let reach = if entity.category() == EntityCategory::Aircraft
                && air_movement::is_high_flying(entity, terrain, Some((rules, interner)))
            {
                spread * 2.0
            } else {
                spread
            };
            emp_ground_in_range(impact, [coord.x, coord.y, coord.z], reach)
                .then(|| (entity.native_unique_id(), occupant))
        };
        let mut candidates = Vec::new();
        ares_cell_spread_technos(occupancy, resolved_terrain, center, range, |occupant| {
            candidates.extend(keep(occupant));
        });

        let entities = entity_store;
        for index in 0..entities.foot_registry_len() {
            let Some(foot) = entities.foot_registry_at(index) else {
                continue;
            };
            let Some(entity) = entities.get(foot) else {
                continue;
            };
            let location = ground_pose::object_location(entity, terrain);
            if emp_ground_in_range(impact, [location.x, location.y, location.z], spread)
                && air_movement::current_fly_height(entity, terrain) > 0
            {
                candidates.extend(keep(foot));
            }
        }

        candidates.sort_by_key(|(uid, _)| *uid);
        candidates.dedup_by_key(|(uid, _)| *uid);
        candidates.into_iter().map(|(_, id)| id).collect()
    }

    pub(crate) fn ares_cell_spread_technos(
        occupancy_grid: &OccupancyGrid,
        terrain: Option<&ResolvedTerrainGrid>,
        center: (i16, i16),
        range: u32,
        mut visit: impl FnMut(u64),
    ) {
        use crate::map::{cell_index::NativeCellIdentity, resolved_terrain::NativeCellQuery};
        use crate::sim::movement::locomotor::MovementLayer;
        let cells = terrain.map(NativeCellQuery::canonical);
        visit_emp_cells(center, range.min(256) as i32, |requested| {
            let (rx, ry, layer) = if let Some(cells) = cells.as_ref() {

                let Some(index) = cells
                    .terrain()
                    .native_fixed_cell_index(requested.0, requested.1)
                else {
                    return;
                };
                let cell = NativeCellIdentity::Real(index);
                let (x, y) = cells.coord(cell);
                (
                    x as u16,
                    y as u16,
                    if cells.flags(cell) & 0x100 != 0 {
                        MovementLayer::Bridge
                    } else {
                        MovementLayer::Ground
                    },
                )
            } else {
                (
                    requested.0 as u16,
                    requested.1 as u16,
                    MovementLayer::Ground,
                )
            };
            if let Some(occupancy) = occupancy_grid.get(rx, ry) {
                for occupant in occupancy.iter_layer(layer) {
                    visit(occupant.entity_id);
                }
            }
        });
    }

    impl Simulation {

        fn deliver_ares_emp(
            &mut self,
            target: u64,
            source: Option<u64>,
            warhead: &WarheadType,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) -> EmpDelivery {
            let Some(settings) = warhead
                .ares_rules()
                .filter(|settings| settings.duration() != 0)
            else {
                return EmpDelivery::Rejected;
            };
            let Some(victim) = self.substrate.entities.get(target) else {
                return EmpDelivery::Rejected;
            };
            let Some(object) = self.interner.object_type(victim.type_ref(), rules) else {
                return EmpDelivery::Rejected;
            };
            let Some(kind) = object.emp_rules() else {
                return EmpDelivery::Rejected;
            };
            let source_owner = source
                .and_then(|source| self.substrate.entities.get(source))
                .map(|source| source.owner());
            let allied = source_owner.is_some_and(|owner| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(&self.house_alliances),
                    &self.interner,
                    owner,
                    victim.owner(),
                )
            });
            if !settings.can_affect_house(
                source_owner.is_some(),
                source_owner == Some(victim.owner()),
                allied,
                warhead.affects_allies,
            )

                || (victim.bunker.link().installed_in().is_some() && !warhead.penetrates_bunker)
                || victim.is_warped_out()
                || crate::sim::superweapon::invulnerability::is_invulnerable(
                    victim.invulnerability.as_ref(),
                    self.session.binary_frame(),
                )
                || victim.lifecycle.in_limbo()
                || !victim.lifecycle.object_alive()
            {
                return EmpDelivery::Rejected;
            }

            if victim.ares_emp_immune(object, rules) {
                return EmpDelivery::Rejected;
            }
            if source_owner == Some(victim.owner()) && object.type_immune {

                let elite = victim.veterancy.rank() >= 200;
                if (0..crate::rules::object_type::WEAPON_SLOT_COUNT).any(|index| {
                    (if elite {
                        object.elite_weapon_at(index)
                    } else {
                        object.weapon_at(index)
                    })
                    .and_then(|name| rules.weapon(name))
                    .and_then(|weapon| rules.weapon_warhead(weapon))
                    .and_then(|wh| wh.ares_rules())
                    .is_some_and(|emp| emp.duration() != 0)
                }) {
                    return EmpDelivery::Rejected;
                }
            }
            let verses = f64::from_bits(warhead.interaction(object.armor_id()).multiplier().bits());
            if verses.abs() < 0.001 {
                return EmpDelivery::Rejected;
            }

            if victim.category() != EntityCategory::Structure && victim.locomotor.is_none() {
                return EmpDelivery::Unsupported;
            }
            if crate::sim::production::unit_in_contact_war_factory(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                target,
                rules,
            ) {
                return EmpDelivery::Rejected;
            }
            let delta = duration_delta(settings.duration(), kind.modifier());
            let threshold = kind.threshold();
            let old = victim.emp.remaining;
            let remaining = capped_duration(old, delta, settings.cap());

            let first_activation = old <= 0 && remaining > 0;
            let sparkle_name = settings
                .sparkles()
                .or_else(|| {
                    if first_activation {
                        kind.sparkles().unwrap_or_else(|| rules.emp_sparkles())
                    } else {
                        None
                    }
                })
                .map(str::to_owned);
            self.substrate
                .entities
                .get_mut(target)
                .expect("live EMP target")
                .emp
                .remaining = remaining;
            if old > 0 && remaining == 0 {
                self.disable_ares_emp(target, rules, effects);

                let mut context =
                    crate::sim::world::UninitContext::new(rules).with_effects(effects);
                self.dispatch_object_tag_event(
                    target,
                    65,
                    Some(target),
                    source,
                    context.reborrow(),
                );
                if self
                    .substrate
                    .entities
                    .get(target)
                    .is_some_and(|entity| entity.lifecycle.object_alive())
                {
                    self.dispatch_object_tag_event(target, 64, Some(target), None, context);
                }
            } else if old <= 0 && remaining > 0 {
                let died = self.enable_ares_emp(target, source, rules, effects);

                let mut context =
                    crate::sim::world::UninitContext::new(rules).with_effects(effects);
                if self
                    .substrate
                    .entities
                    .get(target)
                    .is_some_and(|entity| entity.lifecycle.object_alive())
                {
                    self.dispatch_object_tag_event(
                        target,
                        63,
                        Some(target),
                        source,
                        context.reborrow(),
                    );
                    if self
                        .substrate
                        .entities
                        .get(target)
                        .is_some_and(|entity| entity.lifecycle.object_alive())
                    {
                        self.dispatch_object_tag_event(target, 62, Some(target), None, context);
                    }
                }

                if died {
                    crate::sim::powered_by::ares_techno_destroy(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        target,
                        source,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    return EmpDelivery::Applied;
                }
            } else if old == remaining {
                return EmpDelivery::Applied;
            }
            if remaining > 0
                && ares_emp_threshold_exceeded(
                    &self.substrate.entities,
                    &self.interner,
                    self.resolved_terrain.as_ref(),
                    target,
                    threshold,
                    rules,
                )
            {
                crate::sim::powered_by::ares_techno_destroy(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    target,
                    source,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                return EmpDelivery::Applied;
            }
            if first_activation || settings.sparkles().is_some() {
                ares_emp_sparkle(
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
                    target,
                    sparkle_name.as_deref(),
                    rules,
                );
            }
            EmpDelivery::Applied
        }
    }

    fn ares_emp_threshold_exceeded(
        entities: &EntityStore,
        interner: &StringInterner,
        terrain: Option<&ResolvedTerrainGrid>,
        target: u64,
        threshold: i32,
        rules: &RuleSet,
    ) -> bool {
        let Some(entity) = entities.get(target) else {
            return false;
        };

        if threshold == 0 || threshold.wrapping_abs() >= entity.emp.remaining {
            return false;
        }
        threshold > 0
            || (crate::sim::movement::air_movement::is_high_flying(
                entity,
                terrain,
                Some((rules, interner)),
            ) && entity.parachute_animation().is_none()
                && !entity.crash.is_crashing()
                && (!entity.category().is_foot()
                    || (!entity.lift.may_end() && !entity.lift.swap_active())))
    }

    impl Simulation {

        fn enable_ares_emp(
            &mut self,
            target: u64,
            source: Option<u64>,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) -> bool {
            let Some(entity) = self.substrate.entities.get(target) else {
                return false;
            };
            let category = entity.category();
            let building = category == EntityCategory::Structure;

            if category == EntityCategory::Aircraft
                && crate::sim::movement::air_movement::current_fly_height(
                    entity,
                    self.resolved_terrain.as_ref(),
                ) > 0
                && !entity.lift.may_end()
                && !entity.lift.swap_active()
            {
                return true;
            }
            if building {

                let owner = self.substrate.entities.get(target).unwrap().owner();
                if let Some(house) = self.houses.get_mut(&owner) {
                    house.request_tech_recheck();
                }
                Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, false);
                crate::sim::building_art::set_building_stuff_enabled(
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.lighting_sources,
                    &self.houses,
                    &self.resolved_terrain,
                    &self.power_states,
                    target,
                    false,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);

                if ares_emp_radar_provider(&self.substrate.entities, &self.interner, target, rules)
                {
                    self.power_states.house_mut(owner).recheck_radar();
                }
            }
            if let Some(entity) = self.substrate.entities.get_mut(target) {
                entity.emp.last_mission = entity.mission.current().raw();
            }

            Self::temporal_release_if_warping(
                &mut self.substrate,
                &mut self.houses,
                &mut self.power_states,
                target,
                rules.ares_form(),
            );
            if self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.lift.target().is_some())
            {
                self.release_locomotor(
                    target,
                    true,
                    rules,
                    Some(rules.overlay_registry()),
                    effects,
                );
            }
            if category.is_foot() {
                crate::sim::team_script_vm::leave_team(
                    self.object_placement_scope_depth(),
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.session,
                    &mut self.team_script_vm,
                    &self.houses,
                    &mut self.trigger_runtime,
                    target,
                    false,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            if self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| !entity.deactivated.is_offline() && advisable(entity))
            {
                self.ares_deactivate_with_reselection(target, rules, effects);
            }

            if self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.capture_manager().is_some())
            {
                self.free_all_captures(target, rules, Some(rules.overlay_registry()), effects);
            }
            crate::sim::powered_by::ares_update_spawn_manager(
                &mut self.substrate,
                &mut self.interner,
                self.session.binary_frame(),
                target,
                source,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            self.substrate
                .update_slave_manager(target, SlaveManager::suspend_work);
            announce_ares_emp_attack(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.super_weapons,
                target,
                rules,
                effects,
            );

            self.apply_call_follow_ups(rules, effects);
            false
        }
    }

    fn announce_ares_emp_attack(
        entities: &EntityStore,
        call_follow_ups: &mut CallFollowUps,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        fog: &FogState,
        alliances: &crate::sim::house_diplomacy::HouseAlliances,
        sounds: &mut FrameChannel<SimSoundEvent>,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        super_weapons: &SuperWeapons,
        target: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::combat::{UnderAttackEvent, UnderAttackLine};
        let Some(entity) = entities.get(target) else {
            return;
        };
        if !houses
            .get(&entity.owner())
            .is_some_and(|house| house.is_human())
        {
            return;
        }
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            return;
        };
        let line = match entity.category() {
            EntityCategory::Structure if object.resource_gatherer => UnderAttackLine::OreMiner,
            EntityCategory::Structure
                if !object.insignificant
                    && object.base_normal
                    && !object.is_1x1_with_undeploy() =>
            {
                UnderAttackLine::House { allies: false }
            }
            EntityCategory::Unit if object.harvester || object.resource_gatherer => {
                UnderAttackLine::OreMiner
            }
            _ => return,
        };

        let (rx, ry) = if line == UnderAttackLine::OreMiner {
            (entity.position.rx(), entity.position.ry())
        } else {
            let Some((rx, ry, _, _)) = crate::sim::combat::resolve_target_coords(
                &crate::sim::combat::TargetKind::Entity(target),
                entities,
                terrain_objects,
                terrain,
            ) else {
                return;
            };
            (rx, ry)
        };
        let event = UnderAttackEvent {
            rx,
            ry,
            owner: entity.owner(),
            victim_type: entity.type_ref(),

            own_alert: true,
            line,
        };
        if line == UnderAttackLine::OreMiner {
            crate::sim::world::submit_under_attack_warning(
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
        } else {
            crate::sim::world::notify_house_under_attack(
                entities,
                call_follow_ups,
                interner,
                session,
                fog,
                alliances,
                sounds,
                houses,
                terrain,
                super_weapons,
                event,
                rules,
                effects,
            );
        }
    }

    impl Simulation {
        fn disable_ares_emp(
            &mut self,
            target: u64,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) {
            let building = self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.category() == EntityCategory::Structure);
            let operational = !building
                || crate::sim::world::building_operational_state(
                    &self.substrate.entities,
                    &self.interner,
                    &self.power_states,
                    self.session.binary_frame(),
                    target,
                    rules,
                ) == Some(true);
            if building {

                let owner = self.substrate.entities.get(target).unwrap().owner();
                if let Some(house) = self.houses.get_mut(&owner) {
                    house.request_tech_recheck();
                }
                Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, false);

                let fence_post = self
                    .substrate
                    .entities
                    .get(target)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.laser_fence_post);
                if operational || fence_post {
                    crate::sim::building_art::set_building_stuff_enabled(
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &mut self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_outputs,
                        &mut self.lighting_sources,
                        &self.houses,
                        &self.resolved_terrain,
                        &self.power_states,
                        target,
                        true,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                }

                if ares_emp_radar_provider(&self.substrate.entities, &self.interner, target, rules)
                {
                    self.power_states.house_mut(owner).recheck_radar();
                }
            }
            if operational
                && self
                    .substrate
                    .entities
                    .get(target)
                    .is_some_and(|entity| entity.deactivated.is_offline())
            {
                let focus = building.then(|| {
                    self.substrate
                        .entities
                        .get(target)
                        .unwrap()
                        .archive_target()
                });
                self.techno_reactivate(target, rules, effects);
                if let Some(focus) = focus {
                    self.substrate
                        .entities
                        .get_mut(target)
                        .unwrap()
                        .set_archive_target(focus);
                }
            }

            crate::sim::powered_by::ares_update_spawn_manager(
                &mut self.substrate,
                &mut self.interner,
                self.session.binary_frame(),
                target,
                None,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            let frame = self.session.binary_frame() as i32;
            self.substrate
                .update_slave_manager(target, |manager| manager.resume_work(frame));
            retire_ares_emp_sparkle(
                &mut self.substrate.entities,
                &mut self.substrate.anims,
                target,
            );
            recover_ares_emp_foot_mission(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                self.resolved_terrain.as_ref(),
                target,
                rules
                    .ares_emp_ai_recover_mission()
                    .unwrap_or(MissionType::Hunt),
                rules,
            );
        }
    }

    fn ares_emp_radar_provider(
        entities: &EntityStore,
        interner: &StringInterner,
        target: u64,
        rules: &RuleSet,
    ) -> bool {
        entities
            .get(target)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.radar || object.spy_sat)
    }

    pub(crate) fn update_ares_emp_operability(
        entities: &EntityStore,
        call_follow_ups: &mut CallFollowUps,
        interner: &StringInterner,
        power_states: &crate::sim::power_system::PowerStates,
        binary_frame: u32,
        target: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = entities.get(target) else {
            return;
        };
        if entity.category() != EntityCategory::Structure
            || !entity.deactivated.is_offline()
            || entity.emp_remaining() > 0
            || crate::sim::world::building_operational_state(
                entities,
                interner,
                power_states,
                binary_frame,
                target,
                rules,
            ) != Some(true)
        {
            return;
        }
        let house = entity.owner();
        call_follow_ups.push(crate::sim::world::CallFollowUp::Reactivate { id: target });
        call_follow_ups.push(crate::sim::world::CallFollowUp::TechRecheck { house });
    }

    pub(crate) fn recover_ares_emp_foot_mission(
        occupancy: &OccupancyGrid,
        entities: &mut EntityStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        target: u64,
        ai_mission: MissionType,
        rules: &RuleSet,
    ) {
        use crate::sim::mission::MissionId;
        let Some(entity) = entities.get(target) else {
            return;
        };

        if !entity.category().is_foot() {
            return;
        }
        let (mission, commence) = if entity.driver_killed() {
            (MissionId::from_known(MissionType::Harmless), 1)
        } else if entity.category() == EntityCategory::Unit
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.harvester || object.resource_gatherer)
        {

            let saved = MissionId::from_raw(entity.emp_last_mission());
            if saved.known() == Some(MissionType::Guard) {
                (MissionId::from_known(MissionType::Enter), 1)
            } else {
                (saved, 1)
            }
        } else if !crate::sim::world::owner_is_human(session, houses, entity.owner()) {
            (MissionId::from_known(ai_mission), 0)
        } else {
            return;
        };
        let _ = crate::sim::mission::authority::mission_queue_exact(
            occupancy,
            entities,
            interner,
            houses,
            terrain,
            session.binary_frame(),
            target,
            mission,
            commence,
            session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
    }

    impl Simulation {

        pub(crate) fn tick_ares_emp(
            &mut self,
            target: u64,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) {
            let Some(entity) = self.substrate.entities.get_mut(target) else {
                return;
            };
            if entity.emp.remaining == 0 {
                return;
            }
            entity.emp.remaining = entity.emp.remaining.wrapping_sub(1);
            let remaining = entity.emp.remaining;
            let delayed = !entity.deactivated.is_offline() && advisable(entity);
            if remaining == 0 {
                self.disable_ares_emp(target, rules, effects);
            } else if delayed {

                entity.emp.last_mission = entity.mission.current().raw();
                self.techno_deactivate(target, rules, effects);
            }
        }
    }

    fn ares_emp_sparkle(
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
        resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
        smudge_grid_slot: &mut Option<SmudgeGrid>,
        dirty_cells: &mut DirtyCells,
        alpha_shapes: &mut AlphaShapes,
        target: u64,
        name: Option<&str>,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(target) else {
            return;
        };

        if entity.emp.remaining <= 0 {
            retire_ares_emp_sparkle(&mut substrate.entities, &mut substrate.anims, target);
            return;
        }
        if entity.emp.sparkle.is_some() {
            return;
        }
        let Some(name) = name else {
            return;
        };
        let building = entity.category() == EntityCategory::Structure;
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let world = AnimWorldCoord {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        };
        let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
        let name = interner.intern(name);

        let descriptor = AnimClassSpawnDescriptor {
            draw_flags: 0x600,
            ..AnimClassSpawnDescriptor::new(name, rx, ry, sub_x, sub_y, z)
        };
        if let Ok(anim) = crate::sim::anim_class::spawn_anim_at_world(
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
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            descriptor,
            world,
        ) {
            crate::sim::anim_class::set_anim_owner_object(
                &mut *substrate,
                &*interner,
                &mut *terrain_objects,
                resolved_terrain.as_ref(),
                anim,
                Some(target),
                rules,
            );

            if building {
                substrate.set_anim_z_adjust(anim, -1024);
            }
            substrate.entities.hold_emp_sparkle(target, anim);
        }
    }

    pub(crate) fn copy_ares_emp_to_undeployed(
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
        resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
        smudge_grid_slot: &mut Option<SmudgeGrid>,
        dirty_cells: &mut DirtyCells,
        alpha_shapes: &mut AlphaShapes,
        building: u64,
        unit: u64,
        rules: &RuleSet,
    ) {
        let Some(source) = substrate.entities.get(building) else {
            return;
        };
        let remaining = source.emp.remaining;
        let source_default = interner
            .object_type(source.type_ref(), rules)
            .and_then(|object| object.emp_rules())
            .and_then(|kind| kind.sparkles())
            .unwrap_or_else(|| rules.emp_sparkles());
        let specific = source
            .emp
            .sparkle
            .and_then(|anim| substrate.anims.get(anim))
            .map(|anim| interner.resolve(anim.type_id()).to_owned())
            .filter(|held| {
                source_default.is_none_or(|default| !default.eq_ignore_ascii_case(held))
            });
        let Some(target) = substrate.entities.get_mut(unit) else {
            return;
        };
        target.emp.remaining = remaining;

        let name = specific.or_else(|| {
            interner
                .object_type(target.type_ref(), rules)
                .and_then(|object| object.emp_rules())
                .and_then(|kind| kind.sparkles())
                .unwrap_or_else(|| rules.emp_sparkles())
                .map(str::to_owned)
        });
        ares_emp_sparkle(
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
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            unit,
            name.as_deref(),
            rules,
        );
    }

    fn retire_ares_emp_sparkle(entities: &mut EntityStore, anims: &mut AnimStore, target: u64) {
        let anim = entities
            .get_mut(target)
            .and_then(|entity| entity.emp.sparkle.take());
        if let Some(anim) = anim.and_then(|id| anims.get_mut(id)) {
            anim.end_loops();
        }
    }

    #[cfg(all(test, tests_sim_c_g))]
    mod tests {
        use super::*;
        use crate::rules::ini_parser::IniFile;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellListInsertion;
        use crate::sim::projectile::ProjectileCoord;
        fn int(value: &serde_json::Value) -> i32 {
            value.as_i64().unwrap() as i32
        }
        fn rules(extra: &str) -> RuleSet {
            let ini = IniFile::from_str(
                "[VehicleTypes]\n0=TANK\n[Warheads]\n0=EMPWH\n[Animations]\n0=SPARK\n[TANK]\nStrength=400\nArmor=heavy\nSpeed=6\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n[EMPWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nEMP.Duration=2\nEMP.Cap=2\nEMP.Sparkles=SPARK\n",
            );
            let art = IniFile::from_str("[SPARK]\nImage=SPARK\nLoopCount=-1\nRate=1\nEnd=4\n");
            let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini);
            if !extra.is_empty() {

                layers.push(
                    crate::rules::native_processing::RulesLayerKind::Scenario,
                    IniFile::from_str(&format!("[EMPWH]\n{extra}")),
                );
            }
            let processed = layers.process_with_fixed_art(&art).unwrap();
            let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
            let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);

            registry.bind_anim_frame_count_for_test("SPARK", 4);
            rules.install_art_data(registry);
            rules
        }
        fn install_emp_trigger_chain(
            session: &ScenarioSession,
            triggers: &mut TriggerRuntime,
            source_house: i32,
            repeat: i32,
        ) {
            let map = crate::map::map_file::MapFile::from_bytes(
                format!(
                    "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
                     [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
                     [Basic]\nNewINIFormat=4\n\
                     [Triggers]\nE62=Neutral,E63,E62,0,1,1,1,0\n\
                     E63=Neutral,E64,E63,0,1,1,1,0\nE64=Neutral,E65,E64,0,1,1,1,0\n\
                     E65=Neutral,<none>,E65,0,1,1,1,0\n\
                     [Events]\nE62=1,62,0,0\nE63=1,63,0,{source_house}\n\
                     E64=1,64,0,0\nE65=1,65,0,{source_house}\n\
                     [Actions]\nE62=1,56,0,0,0,0,0,0,A\nE63=1,56,0,1,0,0,0,0,A\n\
                     E64=1,56,0,2,0,0,0,0,A\nE65=1,56,0,3,0,0,0,0,A\n\
                     [Tags]\nEMP={repeat},EMP,E62\n"
                )
                .as_bytes(),
            )
            .unwrap();
            crate::sim::trigger_runtime::initialize_trigger_definitions(
                session,
                triggers,
                &map,
                &Default::default(),
                None,
                None,
                None,
            );
        }
        fn tagged_emp_scene(
            source_house_delta: i32,
            repeat: i32,
        ) -> (Simulation, RuleSet, u64, u64) {
            let rules = rules("");
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let target = sim
                .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("TANK", "Russians", 12, 10, 0, 0, &rules)
                .unwrap();
            let source_house = crate::sim::world::base_reservation_house_index(
                &sim.houses,
                sim.entities().get(source).unwrap().owner(),
            )
            .unwrap();
            install_emp_trigger_chain(
                &sim.session,
                &mut sim.trigger_runtime,
                source_house + source_house_delta,
                repeat,
            );
            crate::sim::trigger_runtime::attach_object_trigger_tag(
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.trigger_runtime,
                target,
                Some("EMP"),
            );
            (sim, rules, target, source)
        }
        fn emp_event_kinds(triggers: &TriggerRuntime) -> Vec<i32> {
            crate::sim::trigger_runtime::tag_dispatch_trace_for_test(triggers)
                .iter()
                .map(|(_, kind)| *kind)
                .collect()
        }

        #[test]
        fn ares_emp_reselection_raises_selected_twice_offline_only() {
            use crate::sim::command::Command;
            use crate::sim::scenario_session::ScenarioGameMode::{Lan, Skirmish};

            let _ares = crate::rules::ares_switch::read_ares_way(true);
            for (mode, expected) in [(Skirmish, &[33, 33, 63, 62][..]), (Lan, &[63, 62][..])] {
                let (mut sim, rules, target, source) = tagged_emp_scene(0, 2);
                sim.session.set_game_mode(mode);
                sim.session
                    .set_current_house_for_test(sim.interner.get("Americans"));
                let select = Command::Select {
                    entity_ids: vec![target],
                    additive: false,
                };
                assert!(sim.apply_command("Americans", &select, Some(&rules)));
                assert_eq!(
                    sim.deliver_ares_emp(
                        target,
                        Some(source),
                        rules.warhead("EMPWH").unwrap(),
                        &rules,
                        &mut FrameEffects::empty(),
                    ),
                    EmpDelivery::Applied,
                );
                let victim = sim.entities().get(target).unwrap();
                assert!(victim.deactivated.is_offline() && victim.seldom.selection.is_selected());
                assert_eq!(emp_event_kinds(&sim.trigger_runtime), expected);
            }
        }

        #[test]
        fn ares_emp_tagged_delivery_orders_events_and_natural_expiry_does_not_emit_them() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            let (mut sim, rules, target, source) = tagged_emp_scene(0, 2);
            let wh = rules.warhead("EMPWH").unwrap();
            sim.deliver_ares_emp(target, Some(source), wh, &rules, &mut FrameEffects::empty());
            assert_eq!(emp_event_kinds(&sim.trigger_runtime), [63, 62]);
            assert!(crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                0
            ));
            assert!(crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                1
            ));
            assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                2
            ));
            assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                3
            ));
            crate::sim::trigger_runtime::clear_tag_dispatch_trace_for_test(
                &mut sim.trigger_runtime,
            );
            sim.deliver_ares_emp(target, Some(source), wh, &rules, &mut FrameEffects::empty());
            assert!(
                emp_event_kinds(&sim.trigger_runtime).is_empty(),
                "capped repeat is not a transition"
            );
            sim.tick_ares_emp(target, &rules, &mut FrameEffects::empty());
            sim.tick_ares_emp(target, &rules, &mut FrameEffects::empty());
            assert!(
                emp_event_kinds(&sim.trigger_runtime).is_empty(),
                "timer expiry has no removal events"
            );
            sim.deliver_ares_emp(target, Some(source), wh, &rules, &mut FrameEffects::empty());
            crate::sim::trigger_runtime::clear_tag_dispatch_trace_for_test(
                &mut sim.trigger_runtime,
            );
            let healing = self::rules("EMP.Duration=-3\nEMP.Cap=-1\n");
            sim.deliver_ares_emp(
                target,
                Some(source),
                healing.warhead("EMPWH").unwrap(),
                &healing,
                &mut FrameEffects::empty(),
            );
            assert_eq!(emp_event_kinds(&sim.trigger_runtime), [65, 64]);
            assert!(crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                2
            ));
            assert!(crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                3
            ));
        }

        #[test]
        fn ares_emp_tag_event_house_filter_uses_raw_source_index_and_requires_source() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            for (delta, source_present) in [(10, true), (0, false)] {
                let (mut sim, rules, target, source) = tagged_emp_scene(delta, 2);
                sim.deliver_ares_emp(
                    target,
                    source_present.then_some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty(),
                );
                assert_eq!(emp_event_kinds(&sim.trigger_runtime), [63, 62]);
                assert!(crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                    &sim.trigger_runtime,
                    0
                ));
                assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                    &sim.trigger_runtime,
                    1
                ));
                let healing = self::rules("EMP.Duration=-3\nEMP.Cap=-1\n");
                sim.deliver_ares_emp(
                    target,
                    source_present.then_some(source),
                    healing.warhead("EMPWH").unwrap(),
                    &healing,
                    &mut FrameEffects::empty(),
                );
                assert!(crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                    &sim.trigger_runtime,
                    2
                ));
                assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                    &sim.trigger_runtime,
                    3
                ));
            }
        }

        #[test]
        fn ares_emp_tag_predicates_require_matching_kind_actor_and_live_counter() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            let (mut sim, rules, target, source) = tagged_emp_scene(0, 2);
            let mut context = crate::sim::world::UninitContext::new(&rules);
            for kind in [62, 63] {
                sim.dispatch_object_tag_event(
                    target,
                    kind,
                    Some(target),
                    Some(source),
                    context.reborrow(),
                );
            }
            assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                0
            ));
            assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                1
            ));

            for kind in [64, 65] {
                sim.dispatch_object_tag_event(target, kind, None, Some(source), context.reborrow());
            }
            assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                2
            ));
            assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                3
            ));
            sim.deliver_ares_emp(
                target,
                Some(source),
                rules.warhead("EMPWH").unwrap(),
                &rules,
                &mut FrameEffects::empty(),
            );
            for kind in [64, 65] {
                sim.dispatch_object_tag_event(
                    target,
                    kind,
                    Some(target),
                    Some(source),
                    context.reborrow(),
                );
            }
            assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                2
            ));
            assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                &sim.trigger_runtime,
                3
            ));
        }

        #[test]
        fn ares_emp_first_tag_event_detachment_suppresses_the_generic_raise() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            for healing in [false, true] {
                let (mut sim, rules, target, source) = tagged_emp_scene(0, 0);
                if healing {
                    crate::sim::trigger_runtime::attach_object_trigger_tag(
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.trigger_runtime,
                        target,
                        None,
                    );
                    sim.deliver_ares_emp(
                        target,
                        Some(source),
                        rules.warhead("EMPWH").unwrap(),
                        &rules,
                        &mut FrameEffects::empty(),
                    );
                    crate::sim::trigger_runtime::attach_object_trigger_tag(
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.trigger_runtime,
                        target,
                        Some("EMP"),
                    );
                }
                let rules = if healing {
                    self::rules("EMP.Duration=-3\nEMP.Cap=-1\n")
                } else {
                    rules
                };
                sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty(),
                );
                let (specific, specific_flag, generic_flag) =
                    if healing { (65, 3, 2) } else { (63, 1, 0) };
                assert_eq!(emp_event_kinds(&sim.trigger_runtime), [specific]);
                assert!(crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                    &sim.trigger_runtime,
                    specific_flag
                ));
                assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                    &sim.trigger_runtime,
                    generic_flag
                ));
                assert!(!crate::sim::trigger_runtime::object_has_trigger_tag(
                    &sim.trigger_runtime,
                    target
                ));
            }
        }

        #[test]
        fn ares_emp_first_tag_event_can_kill_the_victim_before_generic_raise() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            for healing in [false, true] {
                let (mut sim, _, target, source) = tagged_emp_scene(0, 2);
                crate::sim::trigger_runtime::attach_object_trigger_tag(
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.trigger_runtime,
                    target,
                    None,
                );
                if healing {
                    let initial = rules("");
                    sim.deliver_ares_emp(
                        target,
                        Some(source),
                        initial.warhead("EMPWH").unwrap(),
                        &initial,
                        &mut FrameEffects::empty(),
                    );
                }
                let rules = rules(&format!(
                    "EMP.Duration={}\nEMP.Cap=-1\n[Warheads]\n1=C4\n[C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[CombatDamage]\nC4Warhead=C4\n",
                    if healing { -3 } else { 2 }
                ));
                assert_eq!(rules.bridge_warheads.c4_name, "C4");
                let source_house = crate::sim::world::base_reservation_house_index(
                    &sim.houses,
                    sim.entities().get(source).unwrap().owner(),
                )
                .unwrap();
                let (specific, generic) = if healing { (65, 64) } else { (63, 62) };
                let map = crate::map::map_file::MapFile::from_bytes(
                    format!(
                        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
                     [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
                     [Basic]\nNewINIFormat=4\n\
                     [Triggers]\nKILL=Neutral,GENERIC,KILL,0,1,1,1,0\n\
                     GENERIC=Neutral,<none>,GENERIC,0,1,1,1,0\n\
                     [Events]\nKILL=1,{specific},0,{source_house}\nGENERIC=1,{generic},0,0\n\
                     [Actions]\nKILL=1,32,0,0,0,0,0,0,A\nGENERIC=1,56,0,0,0,0,0,0,A\n\
                     [Tags]\nEMP=2,EMP,KILL\n"
                    )
                    .as_bytes(),
                )
                .unwrap();
                crate::sim::trigger_runtime::initialize_trigger_definitions(
                    &sim.session,
                    &mut sim.trigger_runtime,
                    &map,
                    &Default::default(),
                    None,
                    None,
                    None,
                );
                crate::sim::trigger_runtime::attach_object_trigger_tag(
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.trigger_runtime,
                    target,
                    Some("EMP"),
                );
                sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty(),
                );
                assert!(
                    sim.entities()
                        .get(target)
                        .is_none_or(|entity| !entity.lifecycle.object_alive()),
                    "the configured C4 callback must kill its actor, healing={healing}"
                );
                assert!(!crate::sim::trigger_runtime::trigger_local_is_set_for_test(
                    &sim.trigger_runtime,
                    0
                ));
                assert!(!emp_event_kinds(&sim.trigger_runtime).contains(&generic));
            }
        }
        fn building_scene(extra: &str) -> (Simulation, RuleSet, u64, u64, u64) {
            let ini = crate::sim::arena_fixture::clear_ground_ini(
                "[VehicleTypes]\n0=EMITTER\n[BuildingTypes]\n0=TOWER\n[Warheads]\n0=EMPWH\n1=HURT\n[Animations]\n0=SPARK\n1=ELECTRO\n2=TOWER_B\n[General]\nEMPulseSparkles=SPARK\nPrismType=TOWER\n[EMITTER]\nStrength=400\nArmor=heavy\nSpeed=6\nPrimary=PULSE\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n[TOWER]\nImage=TOWERART\nStrength=1000\nArmor=steel\nPowered=yes\nPower=-75\nPrimary=BEAM\nCanPassiveAquire=no\nHasStupidGuardMode=no\n[PULSE]\nDamage=1\nROF=1\nRange=9.5\nSpeed=100\nProjectile=INVIS\nWarhead=EMPWH\n[BEAM]\nDamage=20\nROF=1\nRange=10\nSpeed=100\nProjectile=INVIS\nWarhead=HURT\n[INVIS]\nAirburst=yes\nInviso=yes\nAG=yes\nAA=no\n[EMPWH]\nCellSpread=.7\nVerses=0%,0%,0%,0%,0%,0%,3%,3%,3%,0%,0%\nEMP.Duration=5\nEMP.Cap=10\nAffectsAllies=yes\n[HURT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            );
            let art = IniFile::from_str(
                "[TOWERART]\nFoundation=1x1\nDelayedFireDelay=1\nActiveAnim=TOWER_B\nActiveAnimPowered=yes\n[TOWER_B]\nLoopCount=-1\nRate=1\nEnd=100\n[SPARK]\nLoopCount=-1\nRate=1\nEnd=4\n",
            );
            let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini);
            if !extra.is_empty() {
                layers.push(
                    crate::rules::native_processing::RulesLayerKind::Scenario,
                    IniFile::from_str(&format!("[TOWER]\n{extra}")),
                );
            }
            let processed = layers.process_with_fixed_art(&art).unwrap();
            let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
            let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
            for name in ["SPARK", "TOWER_B"] {
                registry
                    .bind_anim_frame_count_for_test(name, if name == "TOWER_B" { 100 } else { 4 });
            }
            rules.install_art_data(registry);
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            let target = sim
                .spawn_object("TOWER", "Russians", 10, 10, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object("EMITTER", "Americans", 12, 10, 0, &rules)
                .unwrap();
            sim.resolve_type_handles(&rules);
            let owner = sim.entities().get(target).unwrap().owner();
            let power = sim
                .power_states
                .map_mut_for_test()
                .entry(owner)
                .or_default();
            power.set_total_output_for_test(100);
            power.set_total_drain_for_test(75);
            let slot = crate::sim::building_art::set_building_anim_slot(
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
                target,
                3,
                false,
                false,
                0,
                &rules,
            )
            .unwrap();
            sim.visit_building_operational(target, &rules, None, &mut FrameEffects::empty());
            sim.substrate
                .entities
                .get_mut(target)
                .unwrap()
                .mission
                .set_current_for_test(
                    crate::sim::mission::MissionId::from_known(MissionType::Guard),
                    0,
                );
            (sim, rules, target, source, slot)
        }

        fn tower_fire_error(
            occupancy: &OccupancyGrid,
            entities: &EntityStore,
            voxel_anims: &VoxelAnimStore,
            interner: &StringInterner,
            terrain_objects: &TerrainObjectStore,
            session: &ScenarioSession,
            alliances: &HouseAlliances,
            active_wave_links: &ActiveWaveLinks,
            houses: &Houses,
            terrain: Option<&ResolvedTerrainGrid>,
            overlays: Option<&OverlayGrid>,
            power_states: &PowerStates,
            rules: &RuleSet,
            tower: u64,
            target: u64,
        ) -> crate::sim::combat::fire_error::FireError {
            let firer = entities.get(tower).unwrap();
            crate::sim::combat::fire_error_world::FireSubject {
                occupancy,
                entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                alliances,
                active_wave_links,
                houses,
                terrain,
                overlays,
                power_states,
                rules,
                fog: None,
                firer,
                obj: rules.object("TOWER").unwrap(),
                target: Some(crate::sim::combat::TargetKind::Entity(target)),
                weapon_index: 0,
            }
            .fire_error(false)
        }

        #[test]
        fn ares_emp_building_parent_bullet_actual_ai_fire_and_power_recovery() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::{
                combat::{TargetKind, fire_error::FireError, world_fire::FireVisit},
                world::ObjectAiCtx,
            };
            let (mut sim, rules, target, source, slot) = building_scene("ImmuneToEMP=no\n");
            let owner = sim.entities().get(target).unwrap().owner();
            assert_eq!(
                tower_fire_error(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    &sim.power_states,
                    &rules,
                    target,
                    source
                ),
                FireError::Ok
            );
            let focus = Some(TargetKind::Entity(source));
            sim.substrate
                .entities
                .get_mut(target)
                .unwrap()
                .set_archive_target(focus);

            sim.commit_fire_visit(
                FireVisit::Direct {
                    id: source,
                    target: TargetKind::Entity(target),
                    weapon_index: 0,
                },
                &rules,
                None,
                &mut FrameEffects::empty(),
            );
            let bullets: Vec<_> = sim.projectiles.iter().map(|(&id, _)| id).collect();
            assert_eq!(bullets.len(), 1);
            let emp_bullet = bullets[0];
            for bullet in bullets {
                sim.object_ai_visit_one(bullet, Some(&rules), &mut ObjectAiCtx::default());
            }
            assert_eq!(sim.entities().get(target).unwrap().emp_remaining(), 5);
            assert_eq!(
                crate::sim::world::building_operational_state(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.power_states,
                    sim.session.binary_frame(),
                    target,
                    &rules
                ),
                Some(false)
            );
            assert_eq!(
                tower_fire_error(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    &sim.power_states,
                    &rules,
                    target,
                    source
                ),
                FireError::Cant
            );
            assert!(sim.entities().get(target).unwrap().building_online());
            assert!(
                !sim.entities()
                    .get(target)
                    .unwrap()
                    .building_art
                    .stuff_enabled()
            );
            assert!(sim.anim(slot).unwrap().runtime().paused);
            let sparkle = sim.entities().get(target).unwrap().emp_sparkle().unwrap();

            sim.power_states
                .map_mut_for_test()
                .get_mut(&owner)
                .unwrap()
                .set_total_output_for_test(0);
            for remaining in (0..5).rev() {
                assert!(sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default()));
                assert_eq!(
                    sim.entities().get(target).unwrap().emp_remaining(),
                    remaining
                );
            }
            assert!(sim.entities().get(target).unwrap().deactivated.is_offline());
            assert_eq!(sim.entities().get(target).unwrap().archive_target(), focus);
            assert_eq!(
                sim.entities().get(target).unwrap().mission.queued().raw(),
                -1,
                "AI Building is not Foot Hunt recovery"
            );
            assert!(sim.entities().get(target).unwrap().emp_sparkle().is_none());
            assert_eq!(sim.anim(sparkle).unwrap().runtime().loop_remaining, 0);
            sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
            assert!(sim.entities().get(target).unwrap().deactivated.is_offline());
            sim.power_states
                .map_mut_for_test()
                .get_mut(&owner)
                .unwrap()
                .set_total_output_for_test(100);

            sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
            assert!(!sim.entities().get(target).unwrap().deactivated.is_offline());
            assert!(
                !sim.entities()
                    .get(target)
                    .unwrap()
                    .building_art
                    .stuff_enabled()
            );
            assert!(!sim.anim(slot).unwrap().runtime().paused);
            assert_eq!(
                sim.entities().get(target).unwrap().archive_target(),
                None,
                "delayed shared Guard clears Focus"
            );
            assert_eq!(
                tower_fire_error(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    &sim.power_states,
                    &rules,
                    target,
                    source
                ),
                FireError::Ok
            );

            sim.assign_target_represented(
                target,
                Some(TargetKind::Entity(source)),
                &rules,
                &mut FrameEffects::empty(),
            )
            .unwrap();
            sim.substrate
                .mission_assign_exact(
                    target,
                    crate::sim::mission::MissionId::from_known(MissionType::Attack),
                    sim.session.binary_frame(),
                )
                .unwrap();
            let health = sim.entities().get(source).unwrap().health.current();
            sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());

            assert!(
                sim.projectiles
                    .get(emp_bullet)
                    .is_some_and(|bullet| !bullet.in_logic_vector())
            );
            let bullets: Vec<_> = sim
                .projectiles
                .iter()
                .filter(|(_, bullet)| bullet.in_logic_vector())
                .map(|(&id, _)| id)
                .collect();
            assert!(
                !bullets.is_empty(),
                "restored real tower Mission_Attack emits a Bullet"
            );
            for bullet in bullets {
                sim.object_ai_visit_one(bullet, Some(&rules), &mut ObjectAiCtx::default());
            }
            assert!(sim.entities().get(source).unwrap().health.current() < health);
            assert_eq!(sim.entities().get(target).unwrap().emp_remaining(), 0);
            sim.notify_anim_pointer_expired(sparkle);
            assert!(sim.entities().get(target).unwrap().emp_sparkle().is_none());
        }

        #[test]
        fn ares_emp_ai_drive_hit_and_actual_visits_queue_recovery_after_sparkle() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::{mission::MissionId, world::ObjectAiCtx};
            let rules = rules("[CombatDamage]\nEMPAIRecoverMission=Area Guard\n");
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let target = sim
                .spawn_object_at_height("TANK", "Russians", 10, 10, 0, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("TANK", "Americans", 12, 10, 0, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(target)
                .unwrap()
                .mission
                .set_current_for_test(MissionId::from_raw(5), 0);
            assert_eq!(
                sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty()
                ),
                EmpDelivery::Applied
            );
            let sparkle = sim
                .substrate
                .entities
                .get(target)
                .unwrap()
                .emp_sparkle()
                .unwrap();
            assert!(
                sim.substrate
                    .entities
                    .get(target)
                    .unwrap()
                    .deactivated
                    .is_offline()
            );
            assert!(sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default()));
            assert_eq!(
                sim.substrate.entities.get(target).unwrap().emp_remaining(),
                1
            );
            assert!(sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default()));
            let victim = sim.substrate.entities.get(target).unwrap();
            assert_eq!(victim.emp_remaining(), 0);
            assert!(!victim.deactivated.is_offline());
            assert_eq!(
                victim.mission.current().raw(),
                5,
                "queue(false) must not Commence"
            );
            assert_eq!(victim.mission.queued().raw(), 11);
            assert!(victim.emp_sparkle().is_none());
            assert_eq!(
                sim.substrate
                    .anims
                    .get(sparkle)
                    .unwrap()
                    .runtime()
                    .loop_remaining,
                0
            );
        }
        #[test]
        fn ares_emp_ai_mcv_cannot_deploy_until_expiry_then_recovers_through_hunt() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::{
                base_plan::BasePlanNode, house_state::HouseAiActivationLatches, world::ObjectAiCtx,
            };
            let (mut sim, rules, target, source) = mcv_emp_scene();
            let owner = sim.substrate.entities.get(target).unwrap().owner();
            let house = sim.houses.get_mut(&owner).unwrap();
            house.set_is_human_for_test(false);
            house.set_ai_activation_for_test(HouseAiActivationLatches {
                auto_base_building: true,
                ..house.ai_activation()
            });

            house.base_plan_mut().set_nodes_for_test(vec![BasePlanNode {
                type_or_control: 0,
                packed_cell: 0,
                filled: true,
                retry_count: 0,
            }]);
            assert!(crate::sim::deploy::can_deploy_slash_unload(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                target,
                &rules
            ));
            assert_eq!(
                sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty()
                ),
                EmpDelivery::Applied
            );
            let sparkle = sim
                .substrate
                .entities
                .get(target)
                .unwrap()
                .emp_sparkle()
                .unwrap();
            for frame in 1..=3 {
                assert!(!crate::sim::deploy::can_deploy_slash_unload(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    target,
                    &rules
                ));
                sim.session.set_binary_frame_for_test(frame);
                assert!(sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default()));
                assert!(
                    sim.substrate
                        .entities
                        .get(target)
                        .is_some_and(|entity| entity.lifecycle.object_alive()),
                    "MCV converted during EMP visit{frame}"
                );
                assert!(
                    !sim.substrate
                        .entities
                        .values()
                        .any(|entity| sim.interner.resolve(entity.type_ref()) == "YARD")
                );
            }
            let mcv = sim.substrate.entities.get(target).unwrap();
            assert_eq!(mcv.emp_remaining(), 0);
            assert!(!mcv.deactivated.is_offline());
            assert!(mcv.emp_sparkle().is_none());
            assert_eq!(
                mcv.mission.queued().raw(),
                15,
                "native default AI recovery is queued Hunt"
            );
            assert_eq!(
                sim.substrate
                    .anims
                    .get(sparkle)
                    .unwrap()
                    .runtime()
                    .loop_remaining,
                0
            );
            assert!(crate::sim::deploy::can_deploy_slash_unload(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                target,
                &rules
            ));
            for frame in 4..=20 {
                sim.session.set_binary_frame_for_test(frame);
                sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
                if sim
                    .substrate
                    .entities
                    .get(target)
                    .is_none_or(|entity| !entity.lifecycle.object_alive())
                {
                    break;
                }
            }
            assert!(
                sim.substrate
                    .entities
                    .values()
                    .any(|entity| entity.owner() == owner
                        && sim.interner.resolve(entity.type_ref()) == "YARD"
                        && entity.lifecycle.object_alive()),
                "ordinary recovered AI Hunt must reach the shared MCV conversion owner"
            );
        }
        fn mcv_emp_scene() -> (Simulation, RuleSet, u64, u64) {
            use crate::rules::{art_data::ArtRegistry, native_processing::RulesLayerStack};
            let ini = IniFile::from_str(
                "[VehicleTypes]\n0=MCV\n1=SOURCE\n[BuildingTypes]\n0=YARD\n[Warheads]\n0=EMPWH\n[Animations]\n0=SPARK\n[AI]\nBuildConst=YARD\n[MCV]\nStrength=1000\nArmor=heavy\nSpeed=5\nROT=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nDeploysInto=YARD\n[SOURCE]\nStrength=400\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n[YARD]\nStrength=1000\nConstructionYard=yes\nDeployFacing=4\n[EMPWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nEMP.Duration=3\nEMP.Cap=3\nEMP.Sparkles=SPARK\n[Clear]\nBuildable=yes\n[Hunt]\nRate=0.016\n[Guard]\nRate=0.016\n[Unload]\nRate=0.016\n",
            );
            let art =
                IniFile::from_str("[YARD]\nFoundation=4x3\n[SPARK]\nLoopCount=-1\nRate=1\nEnd=4\n");
            let mut rules = RuleSet::from_processed_rules(
                &RulesLayerStack::new(ini)
                    .process_with_fixed_art(&art)
                    .unwrap(),
            )
            .unwrap();
            let mut art = ArtRegistry::from_ini(&art);
            art.bind_anim_frame_count_for_test("SPARK", 4);
            rules.install_art_data(art);
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let target = sim
                .spawn_object_at_height("MCV", "Americans", 20, 22, 128, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("SOURCE", "Russians", 5, 5, 0, 0, &rules)
                .unwrap();
            (sim, rules, target, source)
        }
        #[test]
        fn ares_emp_mcv_shared_admission_and_pending_unload_respect_emp() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::{
                mission::{MissionId, authority::LiveReadyInputProvider},
                world::ObjectAiCtx,
            };
            let (mut sim, rules, target, source) = mcv_emp_scene();

            crate::sim::mission::authority::mission_queue_exact(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                target,
                MissionId::from_known(MissionType::Unload),
                1,
                0,
                &LiveReadyInputProvider { rules: &rules },
            )
            .unwrap();
            assert_eq!(
                sim.substrate
                    .entities
                    .get(target)
                    .unwrap()
                    .mission
                    .current()
                    .known(),
                Some(MissionType::Unload)
            );
            assert_eq!(
                sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty()
                ),
                EmpDelivery::Applied
            );
            assert!(!crate::sim::deploy::can_deploy_slash_unload(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                target,
                &rules
            ));
            sim.session.set_binary_frame_for_test(1);
            assert!(sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default()));
            let mcv = sim
                .substrate
                .entities
                .get(target)
                .expect("pending Unload must not convert during EMP");
            assert!(mcv.lifecycle.object_alive());
            assert_eq!(mcv.emp_remaining(), 2);
            assert!(
                !sim.substrate
                    .entities
                    .values()
                    .any(|entity| sim.interner.resolve(entity.type_ref()) == "YARD")
            );
        }
        #[test]
        fn ares_emp_power_center_return_cannot_reactivate_an_emp_victim() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            let rules = rules(
                "[TANK]\nPoweredUnit=yes\n[BuildingTypes]\n0=CENTER\n[CENTER]\nStrength=400\nPowersUnit=TANK\n[Clear]\nBuildable=yes\n",
            );
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let target = sim
                .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("TANK", "Russians", 12, 10, 0, 0, &rules)
                .unwrap();
            let center = sim
                .spawn_object_at_height("CENTER", "Americans", 16, 16, 0, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .get_mut(target)
                .unwrap()
                .seldom
                .selection
                .select();
            assert_eq!(
                sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty()
                ),
                EmpDelivery::Applied
            );
            let owner = sim.substrate.entities.get(target).unwrap().owner();
            assert!(!crate::sim::powered_unit::has_powered_center(
                &sim.houses,
                owner
            ));
            sim.powered_center_edge(center, true, &rules, &mut FrameEffects::empty());
            assert!(crate::sim::powered_unit::has_powered_center(
                &sim.houses,
                owner
            ));
            let victim = sim.substrate.entities.get(target).unwrap();
            assert!(
                victim.deactivated.is_offline(),
                "House50E010 must pass the shared EMP veto"
            );
            assert!(victim.seldom.selection.is_selected());
            assert_eq!(victim.emp_remaining(), 2);
            sim.tick_ares_emp(target, &rules, &mut FrameEffects::empty());
            assert!(
                sim.substrate
                    .entities
                    .get(target)
                    .unwrap()
                    .deactivated
                    .is_offline()
            );
            sim.tick_ares_emp(target, &rules, &mut FrameEffects::empty());
            assert!(
                !sim.substrate
                    .entities
                    .get(target)
                    .unwrap()
                    .deactivated
                    .is_offline()
            );
        }
        fn air_rules(extra: &str) -> RuleSet {
            let ini = IniFile::from_str(&format!(
                "[VehicleTypes]\n0=TANK\n1=JJ\n[AircraftTypes]\n0=JET\n\
                 [Warheads]\n0=EMPWH\n1=Super\n[CombatDamage]\nC4Warhead=Super\n\
                 [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 [TANK]\nStrength=400\nArmor=heavy\nSpeed=6\n\
                 Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
                 [JET]\nStrength=200\nArmor=light\nSpeed=12\n\
                 Locomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Fly\n\
                 [JJ]\nStrength=200\nArmor=light\nSpeed=6\nJumpJet=yes\n\
                 Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\nMovementZone=Fly\n{extra}\
                 [EMPWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 EMP.Duration=2\nEMP.Cap=2\n"
            ));
            let layers = crate::rules::native_processing::RulesLayerStack::new(ini);
            let processed = layers
                .process_with_fixed_art(&IniFile::from_str(""))
                .unwrap();
            RuleSet::from_processed_rules(&processed).unwrap()
        }
        fn raise(
            entities: &mut EntityStore,
            terrain: Option<&ResolvedTerrainGrid>,
            id: u64,
            height: i32,
        ) {
            let ground = crate::sim::movement::ground_pose::object_location(
                entities.get(id).unwrap(),
                terrain,
            )
            .z;
            entities
                .get_mut(id)
                .unwrap()
                .position
                .set_exact_z_leptons_for_test(Some(ground + height));
        }
        fn destroyed(entities: &EntityStore, id: u64) -> bool {
            entities
                .get(id)
                .is_none_or(|entity| entity.health.current() == 0)
        }

        #[test]
        fn ares_emp_flying_aircraft_crash_and_airborne_jumpjet_threshold() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            for (extra, jumpjet_dies) in [("", true), ("EMP.Threshold=0\n", false)] {
                let rules = air_rules(extra);
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
                crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
                sim.resolve_type_handles(&rules);
                let jet = sim
                    .spawn_object_at_height("JET", "Americans", 10, 10, 0, 0, &rules)
                    .unwrap();
                let jumpjet = sim
                    .spawn_object_at_height("JJ", "Americans", 14, 10, 0, 0, &rules)
                    .unwrap();
                let source = sim
                    .spawn_object_at_height("TANK", "Russians", 20, 10, 0, 0, &rules)
                    .unwrap();
                for id in [jet, jumpjet] {
                    raise(
                        &mut sim.substrate.entities,
                        sim.resolved_terrain.as_ref(),
                        id,
                        600,
                    );
                }
                let wh = rules.warhead("EMPWH").unwrap();
                assert_eq!(
                    sim.deliver_ares_emp(jet, Some(source), wh, &rules, &mut FrameEffects::empty()),
                    EmpDelivery::Applied
                );
                assert!(destroyed(&sim.substrate.entities, jet), "{extra}");
                assert_eq!(
                    sim.deliver_ares_emp(
                        jumpjet,
                        Some(source),
                        wh,
                        &rules,
                        &mut FrameEffects::empty()
                    ),
                    EmpDelivery::Applied
                );
                assert_eq!(
                    destroyed(&sim.substrate.entities, jumpjet),
                    jumpjet_dies,
                    "{extra}"
                );
                if !jumpjet_dies {
                    let victim = sim.substrate.entities.get(jumpjet).unwrap();
                    assert_eq!(victim.emp_remaining(), 2);
                    assert!(victim.deactivated.is_offline());
                }
            }
        }

        #[test]
        fn ares_emp_spawner_loses_flying_rockets_and_holds_timers_until_expiry() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::spawn_manager::{SpawnManagerState, SpawnSlot, SpawnSlotState};
            use crate::sim::timer::CdTimer;
            let rules = air_rules("");
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let spawner = sim
                .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
                .unwrap();
            let rocket = sim
                .spawn_object_at_height("TANK", "Americans", 16, 16, 0, 0, &rules)
                .unwrap();
            let child = sim
                .spawn_object_at_height("TANK", "Americans", 18, 16, 0, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("TANK", "Russians", 12, 10, 0, 0, &rules)
                .unwrap();
            sim.session.set_binary_frame_for_test(100);
            let spawn_type = sim.interner.intern("TANK");
            let mut manager = SpawnManagerState::for_test(
                spawn_type,
                vec![
                    SpawnSlot::for_test(
                        Some(rocket),
                        SpawnSlotState::InFlight,
                        CdTimer::default(),
                        true,
                    ),
                    SpawnSlot::for_test(
                        Some(child),
                        SpawnSlotState::InFlight,
                        CdTimer::default(),
                        false,
                    ),
                ],
            );
            manager.set_update_timer_for_test(CdTimer::started(90, 30));
            sim.substrate
                .entities
                .get_mut(spawner)
                .unwrap()
                .install_spawn_manager(Box::new(manager));
            let wh = rules.warhead("EMPWH").unwrap();
            assert_eq!(
                sim.deliver_ares_emp(
                    spawner,
                    Some(source),
                    wh,
                    &rules,
                    &mut FrameEffects::empty()
                ),
                EmpDelivery::Applied
            );
            assert!(destroyed(&sim.substrate.entities, rocket));
            assert!(!destroyed(&sim.substrate.entities, child));
            let timer = |sim: &Simulation| {
                let manager = sim
                    .substrate
                    .entities
                    .get(spawner)
                    .unwrap()
                    .spawn_manager()
                    .unwrap();
                let update = manager.update_timer();
                (update.start_frame(), update.duration())
            };
            assert_eq!(timer(&sim), (-1, 20));
            sim.session.set_binary_frame_for_test(105);
            sim.tick_ares_emp(spawner, &rules, &mut FrameEffects::empty());
            assert_eq!(timer(&sim), (-1, 20));
            sim.tick_ares_emp(spawner, &rules, &mut FrameEffects::empty());
            assert_eq!(
                sim.substrate.entities.get(spawner).unwrap().emp_remaining(),
                0
            );
            assert_eq!(timer(&sim), (105, 20));
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "emp_victim_tests.rs"]
mod victim_tests;

#[cfg(all(test, tests_sim_c_g))]
#[path = "emp_building_tests.rs"]
mod building_tests;
