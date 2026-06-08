use super::{Particle, ParticleSystem};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::particle_system_type::{ParticleSystemBehavesLike, ParticleSystemTypeId};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::effect_anims_presented;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::particle_rng;
use crate::sim::world::reveal_particle_system;
use crate::sim::world::unlimbo_alpha_shape;
#[cfg(any(test, feature = "test-support"))]
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, NativeX87Error, X87Chop53, X87Ordering, sqrt_approx_f32,
};
use glam::IVec3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct AttachedParticleSystem {
    system: Option<u64>,
}

impl crate::util::sparse::SparseDefault for AttachedParticleSystem {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<AttachedParticleSystem> =
            std::sync::LazyLock::new(AttachedParticleSystem::default);
        &DEFAULT
    }
}

impl AttachedParticleSystem {
    pub(crate) const fn system(self) -> Option<u64> {
        self.system
    }

    pub(crate) fn bind(&mut self, system: Option<u64>, _: crate::sim::game_entity::NameNote) {
        self.system = system;
    }

    pub(crate) fn forget(&mut self) {
        self.system = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, system: Option<u64>) {
        self.bind(system, crate::sim::game_entity::NameNote::fixture());
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DamageSmoke {
    system: Option<u64>,
}

impl crate::util::sparse::SparseDefault for DamageSmoke {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<DamageSmoke> =
            std::sync::LazyLock::new(DamageSmoke::default);
        &DEFAULT
    }
}

impl DamageSmoke {

    pub(crate) const fn system(self) -> Option<u64> {
        self.system
    }

    pub(crate) fn forget(&mut self) {
        self.system = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, system: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.system = system;
    }
}

pub(crate) fn damage_sparks_admit(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {

    let sparks = if rules.ares_form() {
        object
            .techno_combat()
            .damage()
            .damage_sparks(object.emits_damage_spark())
    } else {
        object.emits_damage_spark()
    };
    sparks && health_below(entity, object, rules.general.condition_yellow)
}

fn health_below(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    threshold: f64,
) -> bool {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering};
    matches!(
        X87::compare(
            entity.health.ratio(object.strength),
            X87::load_f64(NativeF64Bits::from_bits(threshold.to_bits()))
        ),
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
    )
}

pub(crate) fn spawn_particle_in_system(
    substrate: &mut ObjectSubstrate,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    system_id: u64,
    coords: IVec3,
    target_coords: IVec3,
    rules: &RuleSet,
) -> bool {
    let Some(mut system) = substrate.particle_systems.take_for_tick(system_id) else {
        return false;
    };
    let spawned = spawn_particle(
        &mut system,
        coords,
        target_coords,
        rules,
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        alpha_shapes,
    );
    substrate.particle_systems.reinsert_after_tick(system);
    spawned
}

pub(crate) fn update_damage_spark_after_ai(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !damage_sparks_admit(entity, object, rules)
        || Simulation::damage_particle_owner_height(resolved_terrain, entity) <= -10
        || entity.seldom.spark_particle_system.system().is_some()
    {
        return;
    }

    let spark_systems = || {
        object
            .damage_particle_systems
            .iter()
            .filter_map(|name| rules.ps_type_id_by_name(name))
            .filter(|&type_id| {
                rules.particle_system_type(type_id).behaves_like == ParticleSystemBehavesLike::Spark
            })
    };
    let count = spark_systems().count();
    if count == 0 {
        return;
    }
    let threshold = if health_below(entity, object, rules.general.condition_red) {
        rules.general.condition_red_spark_threshold
    } else {
        rules.general.condition_yellow_spark_threshold
    };
    let offset = damage_particle_offset(object);
    let origin =
        crate::sim::movement::ground_pose::object_get_coords(entity, resolved_terrain.as_ref());
    let coords = IVec3::new(
        origin.x.wrapping_add(offset.x),
        origin.y.wrapping_add(offset.y),
        origin.z.wrapping_add(offset.z),
    );

    if rng.next_range_u32_inclusive(0, 0x7fff_fffe) >= threshold {
        return;
    }
    let selected = rng.next_range_u32_inclusive(0, count as u32 - 1);

    let Some(selected) = spark_systems().nth(selected as usize) else {
        return;
    };

    let system = spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        resolved_terrain.as_ref(),
        smudge_grid,
        alpha_shapes,
        selected,
        coords,
        None,
        Some(id),
        IVec3::ZERO,
        None,
        rules,
    );
    if let Some(entity) = substrate.entities.get_mut(id) {
        let note = entity.note_names();
        entity.seldom.spark_particle_system.bind(system, note);
    }
}

impl Simulation {

    pub(crate) fn retire_damage_smoke_after_heal(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        stable_id: u64,
        rules: &RuleSet,
    ) {
        let above = substrate.entities.get(stable_id).is_some_and(|entity| {
            interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| {
                    entity
                        .health
                        .compare_ratio(object.strength, rules.general.condition_yellow)
                        == crate::util::native_x87::MaskedX87Ordering::Greater
                })
        });
        if above {
            substrate.retire_attached_damage_smoke(stable_id);
        }
    }

    pub(crate) fn retire_damage_smoke_after_self_heal(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        stable_id: u64,
        rules: &RuleSet,
    ) {
        let retire = substrate.entities.get(stable_id).is_some_and(|entity| {
            let Some(object) = interner.object_type(entity.type_ref(), rules) else {
                return false;
            };
            if entity
                .health
                .compare_ratio(object.strength, rules.general.condition_yellow)
                == crate::util::native_x87::MaskedX87Ordering::Greater
            {
                return true;
            }
            Self::damage_particle_owner_height(resolved_terrain, entity) < -10
        });
        if retire {
            substrate.retire_attached_damage_smoke(stable_id);
        }
    }

    fn damage_particle_owner_height(
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        entity: &crate::sim::game_entity::GameEntity,
    ) -> i32 {
        crate::sim::movement::air_movement::current_fly_height(entity, resolved_terrain.as_ref())
    }

    pub fn spawn_particle_system(
        &mut self,
        type_id: ParticleSystemTypeId,
        coords: IVec3,
        target: Option<crate::sim::combat::TargetKind>,
        owner_entity: Option<u64>,
        target_coords: IVec3,
        owner_house: Option<InternedId>,
        rules: &RuleSet,
    ) -> Option<u64> {
        spawn_particle_system(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.resolved_terrain.as_ref(),
            self.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            type_id,
            coords,
            target,
            owner_entity,
            target_coords,
            owner_house,
            rules,
        )
    }
}

pub(crate) fn spawn_particle_system(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    type_id: ParticleSystemTypeId,
    coords: IVec3,
    target: Option<crate::sim::combat::TargetKind>,
    owner_entity: Option<u64>,
    target_coords: IVec3,
    owner_house: Option<InternedId>,
    rules: &RuleSet,
) -> Option<u64> {
    let pst = rules.particle_system_type(type_id);

    let (native_unique_id, stable_id) =
        next_particle_identity(&mut *substrate, &mut *native_unique_ids_slot);

    let target_coords = target.map_or(Some(target_coords), |target| {
        crate::sim::movement::ground_pose::target_get_target_coords(
            target,
            &substrate.entities,
            &substrate.voxel_anims,
            &*terrain_objects,
            terrain,
        )
        .map(|coord| IVec3::new(coord.x, coord.y, coord.z))
    })?;

    let target_ref = owner_entity.map_or(target, |owner| {
        substrate
            .entities
            .get(owner)
            .and_then(|owner| owner.attack_target.target())
    });

    let offset = owner_entity
        .and_then(|id| {
            crate::sim::movement::ground_pose::target_get_coords(
                crate::sim::combat::TargetKind::Entity(id),
                &substrate.entities,
                &substrate.voxel_anims,
                &*terrain_objects,
                terrain
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            )
        })
        .map_or(IVec3::ZERO, |origin| {
            IVec3::new(
                coords.x.wrapping_sub(origin.x),
                coords.y.wrapping_sub(origin.y),
                coords.z.wrapping_sub(origin.z),
            )
        });
    let sys = ParticleSystem {
        stable_id,
        native_unique_id,
        in_logic_vector: false,
        type_id,
        coords,
        offset,
        particles: Vec::new(),
        spawn_timer: X87Chop53::store_f32(X87Chop53::load_i32(pst.spawn_frames))
            .expect("signed SpawnFrames fits stored binary32"),
        lifetime: pst.lifetime,
        spark_spawn_frames: pst.spark_spawn_frames as i32,
        facing: 0x1D,
        target_ref,
        owner_entity,
        target_coords,
        owner_house,
        done_spawning: false,
        owner_fire_link: false,
        alive: true,
        in_limbo: false,

        ares: rules
            .ares()
            .then(|| super::ares_system::AresParticleSystemExt::for_system(pst, rules))
            .flatten()
            .map(Box::new),
        presentation_order: presentation_order_of(&substrate.display, stable_id),
    };
    debug_assert!(
        !substrate.entities.contains(stable_id)
            && !substrate.anims.contains_key(stable_id)
            && substrate.particle_systems.get(stable_id).is_none(),
        "shared object id {stable_id} collided before particle-system insertion"
    );
    substrate.particle_systems.insert(sys);

    reveal_particle_system(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *lifecycle_test_events,
        &mut *projectiles,
        &mut *waves,
        smudge_grid,
        stable_id,
    );

    unlimbo_alpha_shape(
        &substrate.entities,
        &substrate.anims,
        &substrate.voxel_anims,
        &substrate.particle_systems,
        interner,
        &*terrain_objects,
        &*projectiles,
        terrain,
        &mut *alpha_shapes,
        stable_id,
        crate::sim::world::ObjectKind::ParticleSystem,
        rules,
    );
    Some(stable_id)
}

impl Simulation {

    pub fn spawn_effect_particle_system(
        &mut self,
        type_id: ParticleSystemTypeId,
        coords: IVec3,
        target: Option<crate::sim::combat::TargetKind>,
        owner_entity: Option<u64>,
        target_coords: IVec3,
        owner_house: Option<InternedId>,
        rules: &RuleSet,
    ) {
        spawn_effect_particle_system(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            &self.effect_anims,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            self.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            type_id,
            coords,
            target,
            owner_entity,
            target_coords,
            owner_house,
            rules,
        )
    }
}

pub(crate) fn spawn_effect_particle_system(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    type_id: ParticleSystemTypeId,
    coords: IVec3,
    target: Option<crate::sim::combat::TargetKind>,
    owner_entity: Option<u64>,
    target_coords: IVec3,
    owner_house: Option<InternedId>,
    rules: &RuleSet,
) {
    if effect_anims_presented(effect_anims) && rules.particle_system_presentation_only(type_id) {
        let presentation =
            begin_presenting_particles(&mut substrate.particle_systems, terrain, shared_cell_dummy);
        spawn_particle_system(
            &mut *substrate,
            interner,
            &mut *terrain_objects,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            &mut *waves,
            terrain,
            smudge_grid,
            &mut *alpha_shapes,
            type_id,
            coords,
            target,
            owner_entity,
            target_coords,
            owner_house,
            rules,
        );
        end_presenting_particles(&mut substrate.particle_systems, presentation);
    } else {
        spawn_particle_system(
            &mut *substrate,
            interner,
            &mut *terrain_objects,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            &mut *waves,
            terrain,
            smudge_grid,
            &mut *alpha_shapes,
            type_id,
            coords,
            target,
            owner_entity,
            target_coords,
            owner_house,
            rules,
        );
    }
}

pub(crate) fn begin_presenting_particles(
    particle_systems: &mut ParticleSystemStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
) -> ParticlePresentation {
    let dummy = effective_shared_cell_dummy(terrain, shared_cell_dummy);
    let outer = particle_systems.set_presenting(true);
    ParticlePresentation {
        outer,
        dummy: dummy.detach(),
    }
}

pub(crate) fn end_presenting_particles(
    particle_systems: &mut ParticleSystemStore,
    presentation: ParticlePresentation,
) {
    let ParticlePresentation { outer, dummy } = presentation;
    drop(dummy);
    particle_systems.set_presenting(outer);
}

#[must_use = "end it with end_presenting_particles"]
pub(crate) struct ParticlePresentation {

    outer: bool,
    dummy: crate::map::resolved_terrain::DetachedRun,
}

pub(crate) fn next_particle_identity(
    substrate: &mut ObjectSubstrate,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
) -> (i32, u64) {
    if substrate.particle_systems.presenting() {
        return substrate.particle_systems.next_presented_identity();
    }
    (
        next_native_runtime_id(native_unique_ids_slot),
        substrate.allocate_stable_id(),
    )
}

pub(crate) fn presentation_order_of(display: &DisplayLayers, id: u64) -> u64 {
    if super::is_presented_particle_id(id) {
        display.unshared_order()
    } else {
        0
    }
}

impl Simulation {

    pub(crate) fn advance_presented_particle_systems(&mut self, rules: &RuleSet) {
        let walk = self.substrate.particle_systems.take_presented_walk();
        if !walk.is_empty() {
            let presentation = begin_presenting_particles(
                &mut self.substrate.particle_systems,
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
            );
            for &id in &walk {
                super::system_ai::tick_particle_system(
                    self,
                    rules,
                    id,
                    crate::sim::world::UninitContext::new(rules),
                );
            }
            end_presenting_particles(&mut self.substrate.particle_systems, presentation);
        }
        self.substrate.particle_systems.return_presented_walk(walk);
    }
}

pub(crate) fn trigger_create_particle_system_at_waypoint(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    index: i32,
    waypoint: i32,
    rules: &RuleSet,
) -> bool {
    let Some(type_id) = rules.particle_system_type_id_by_index(index) else {

        return false;
    };
    let Some(cell) = session.waypoint_cell(waypoint) else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let center = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(cell.0),
            y: i32::from(cell.1),
        },
        0,
    );
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let Ok(z) = crate::sim::movement::ground_pose::query_ground_height(
        &cells,
        crate::sim::components::DriveCoord {
            x: center.x,
            y: center.y,
            z: 0,
        },
    ) else {
        return false;
    };
    spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        resolved_terrain,
        smudge_grid,
        alpha_shapes,
        type_id,
        IVec3::new(center.x, center.y, z),
        None,
        None,
        IVec3::ZERO,
        None,
        rules,
    );
    true
}

impl Simulation {

    pub(crate) fn trigger_mark_particle_systems_done_at_waypoint(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        waypoint: i32,
    ) -> bool {
        let Some(cell) = session.waypoint_cell(waypoint) else {
            return false;
        };
        let mark = |system: &mut ParticleSystem| {
            let at = (
                crate::util::lepton::lepton_to_cell_packed(system.coords.x),
                crate::util::lepton::lepton_to_cell_packed(system.coords.y),
            );
            if system.alive() && at == cell {
                system.mark_done_spawning();
            }
        };
        let systems = &mut substrate.particle_systems;
        systems.iter_mut().for_each(|(_, system)| mark(system));
        systems.presented_systems_mut().for_each(mark);
        true
    }

    #[cfg(test)]
    pub(crate) fn maintain_damage_smoke_after_receive(
        &mut self,
        stable_id: u64,
        state: crate::sim::combat::damage::DamageState,
        rules: &RuleSet,
    ) {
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
        )
    }
}

pub(crate) fn maintain_damage_smoke_after_receive(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    effect_anims: &EffectAnims,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    state: crate::sim::combat::damage::DamageState,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(stable_id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let above_yellow = entity
        .health
        .compare_ratio(object.strength, rules.general.condition_yellow)
        == crate::util::native_x87::MaskedX87Ordering::Greater;

    let smoking = entity.seldom.damage_smoke_system_id.system().is_some()
        || substrate
            .particle_systems
            .presented_damage_smoke(stable_id)
            .is_some();

    if above_yellow {
        substrate.retire_attached_damage_smoke(stable_id);
        return;
    }

    if smoking
        || !matches!(
            state,
            crate::sim::combat::damage::DamageState::Yellow
                | crate::sim::combat::damage::DamageState::Red
        )
    {
        return;
    }

    let Some((coords, owner_entity, system_types)) =
        substrate.entities.get(stable_id).and_then(|entity| {
            let object = interner.object_type(entity.type_ref(), rules)?;
            let offset = damage_particle_offset(object);
            let raw = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let coords = IVec3::new(
                raw.x.wrapping_add(offset.x),
                raw.y.wrapping_add(offset.y),
                raw.z.wrapping_add(offset.z),
            );
            let smoke = smoke_types_last_first(&object.damage_particle_systems, rules);
            Some((coords, stable_id, smoke))
        })
    else {
        return;
    };
    if system_types.is_empty() {
        return;
    }

    if substrate.entities.get(stable_id).is_none_or(|entity| {
        Simulation::damage_particle_owner_height(resolved_terrain, entity) <= -10
    }) {
        return;
    }

    if effect_anims_presented(effect_anims)
        && system_types
            .iter()
            .all(|&kind| rules.particle_system_presentation_only(kind))
    {
        let presentation = begin_presenting_particles(
            &mut substrate.particle_systems,
            resolved_terrain.as_ref(),
            shared_cell_dummy,
        );
        let selected = particle_rng(&mut substrate.particle_systems, &mut *rng)
            .next_range_u32_inclusive(0, system_types.len().saturating_sub(1) as u32)
            as usize;
        if let Some(system) = spawn_particle_system(
            &mut *substrate,
            interner,
            &mut *terrain_objects,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            &mut *waves,
            resolved_terrain.as_ref(),
            smudge_grid,
            &mut *alpha_shapes,
            system_types[selected],
            coords,
            None,
            Some(owner_entity),
            IVec3::ZERO,
            None,
            rules,
        ) {
            substrate
                .particle_systems
                .link_presented_damage_smoke(owner_entity, system);
        }
        end_presenting_particles(&mut substrate.particle_systems, presentation);
        return;
    }
    let selected =
        rng.next_range_u32_inclusive(0, system_types.len().saturating_sub(1) as u32) as usize;
    let Some(system_id) = spawn_particle_system(
        &mut *substrate,
        interner,
        &mut *terrain_objects,
        &mut *native_unique_ids_slot,
        &mut *lifecycle_test_events,
        &mut *projectiles,
        &mut *waves,
        resolved_terrain.as_ref(),
        smudge_grid,
        &mut *alpha_shapes,
        system_types[selected],
        coords,
        None,
        Some(owner_entity),
        IVec3::ZERO,
        None,
        rules,
    ) else {
        return;
    };
    if let Some(entity) = substrate.entities.get_mut(stable_id) {

        let _ = entity.note_names();
        entity.seldom.damage_smoke_system_id.system = Some(system_id);
    }
}

pub(crate) fn construct_natural_particle_system(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    building_id: u64,
    rules: &RuleSet,
) {
    let Some((type_id, coords, cell)) = substrate.entities.get(building_id).and_then(|entity| {
        let object = interner.object_type(entity.type_ref(), rules)?;
        let type_id = rules.ps_type_id_by_name(object.natural_particle_system.as_deref()?)?;
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let offset = object.natural_particle_location;
        let coords = IVec3::new(
            location.x.wrapping_add(offset.x),
            location.y.wrapping_add(offset.y),
            location.z.wrapping_add(offset.z),
        );

        let cell = Simulation::map_coord_cell(resolved_terrain, location.x, location.y)
            .map(|(x, y)| crate::sim::combat::TargetKind::Cell(x, y));
        Some((type_id, coords, cell))
    }) else {
        return;
    };
    let system = spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        resolved_terrain.as_ref(),
        smudge_grid,
        alpha_shapes,
        type_id,
        coords,
        cell,
        None,
        IVec3::ZERO,
        None,
        rules,
    );
    if let Some(entity) = substrate.entities.get_mut(building_id) {
        let note = entity.note_names();
        entity.building.natural_particle_system.bind(system, note);
    }
}

pub(crate) fn delete_natural_particle_system(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    building_id: u64,
) {
    let Some(system) = entities
        .get(building_id)
        .and_then(|entity| entity.building.natural_particle_system.system())
    else {
        return;
    };
    call_follow_ups.push(crate::sim::world::CallFollowUp::Teardown(
        crate::sim::world::Teardown::DeleteParticleSystem { id: system },
    ));
    if let Some(entity) = entities.get_mut(building_id) {
        entity.building.natural_particle_system.forget();
    }
}

pub(crate) fn construct_destroy_smoke(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    building_id: u64,
    rules: &RuleSet,
) {
    let Some((coords, system_types)) = substrate.entities.get(building_id).and_then(|entity| {
        let object = interner.object_type(entity.type_ref(), rules)?;
        let smoke = smoke_types_last_first(&object.destroy_particle_systems, rules);
        if entity
            .building
            .destroy_smoke_particle_system
            .system()
            .is_some()
            || smoke.is_empty()
            || Simulation::damage_particle_owner_height(resolved_terrain, entity) <= -10
        {
            return None;
        }
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let offset = object.destroy_smoke_offset;
        let coords = IVec3::new(
            location.x.wrapping_add(offset.x),
            location.y.wrapping_add(offset.y),
            location.z.wrapping_add(offset.z),
        );
        Some((coords, smoke))
    }) else {
        return;
    };
    let pick = rng.next_range_u32_inclusive(0, system_types.len() as u32 - 1) as usize;
    let system = spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        resolved_terrain.as_ref(),
        smudge_grid,
        alpha_shapes,
        system_types[pick],
        coords,
        None,
        Some(building_id),
        IVec3::ZERO,
        None,
        rules,
    );
    if let Some(entity) = substrate.entities.get_mut(building_id) {
        let note = entity.note_names();
        entity
            .building
            .destroy_smoke_particle_system
            .bind(system, note);
    }
}

fn smoke_types_last_first(names: &[String], rules: &RuleSet) -> Vec<ParticleSystemTypeId> {
    names
        .iter()
        .rev()
        .filter_map(|name| rules.ps_type_id_by_name(name))
        .filter(|&id| {
            rules.particle_system_type(id).behaves_like == ParticleSystemBehavesLike::Smoke
        })
        .collect()
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn retire_attached_damage_smoke(&mut self, stable_id: u64) {
        let system_id = self
            .entities
            .get(stable_id)
            .and_then(|entity| entity.seldom.damage_smoke_system_id.system())
            .or_else(|| self.particle_systems.presented_damage_smoke(stable_id));
        if let Some(system_id) = system_id
            && let Some(system) = self.particle_systems.get_mut(system_id)
        {
            system.mark_done_spawning();
        }
    }
}

fn damage_particle_offset(object: &crate::rules::object_type::ObjectType) -> IVec3 {
    let offset = object.damage_smoke_offset;
    if !object.dam_smk_off_scrn_rel {
        return offset;
    }

    let (iso_x, iso_y) =
        crate::util::pixel_conversion::PixelConversionBounds::isometric_pixel_to_leptons(
            offset.x, offset.y,
        );
    let z_times_ten = offset.z.wrapping_mul(10);

    let magnitude = damage_particle_height(z_times_ten).unwrap_or(0);
    let vertical = if offset.z >= 0 { -magnitude } else { magnitude };

    IVec3::new(
        iso_x.wrapping_sub(z_times_ten),
        iso_y.wrapping_sub(z_times_ten),
        vertical,
    )
}

fn damage_particle_height(z_times_ten: i32) -> Result<i32, NativeX87Error> {
    let z = X87Chop53::load_i32(z_times_ten);
    let squared_twice = X87Chop53::add(X87Chop53::mul(z, z), X87Chop53::mul(z, z));
    let root = X87Chop53::load_f32(sqrt_approx_f32(squared_twice)?)?;
    let scale = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3FE2_8F5C_28F5_C28F))?;
    Ok(X87Chop53::ftol_i64(X87Chop53::mul(root, scale))? as i32)
}

pub(super) fn spawn_particle(
    sys: &mut ParticleSystem,
    coords: IVec3,
    target_coords: IVec3,
    rules: &RuleSet,
    substrate: &mut ObjectSubstrate,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
) -> bool {

    if sys.ares.is_some() {
        return false;
    }
    let pst = rules.particle_system_type(sys.type_id);
    let Some(pt_id) = pst.holds_what else {
        return false;
    };
    let particle = Particle::new(
        pt_id,
        coords,
        target_coords,
        rules,
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        alpha_shapes,
    );
    sys.particles.push(particle);
    true
}

pub(super) fn native_velocity(source: IVec3, target: IVec3) -> [NativeF32Bits; 3] {
    let velocity = [
        target.x.wrapping_sub(source.x),
        target.y.wrapping_sub(source.y),
        target.z.wrapping_sub(source.z),
    ]
    .map(|delta| {
        X87Chop53::store_f32(X87Chop53::load_i32(delta))
            .expect("a coordinate difference is a finite binary32")
    });
    let [x, y, z] = velocity
        .map(|component| X87Chop53::load_f32(component).expect("a stored binary32 is finite"));
    let squared = X87Chop53::add(
        X87Chop53::add(X87Chop53::mul(x, x), X87Chop53::mul(y, y)),
        X87Chop53::mul(z, z),
    );
    let length = sqrt_approx_f32(squared).expect("a sum of binary32 squares is finite");
    if length.bits() == 0 {
        return velocity;
    }
    let length = X87Chop53::load_f32(length).expect("Sqrt_Approx returns a finite binary32");
    [x, y, z].map(|component| {
        X87Chop53::div(component, length)
            .and_then(X87Chop53::store_f32)
            .expect("a component over a nonzero length is a finite binary32")
    })
}

pub(super) fn spawn_state_ai_advance(
    pt: &crate::rules::particle_type::ParticleType,
    source: IVec3,
    target: IVec3,
    velocity: [NativeF32Bits; 3],
    speed: NativeF32Bits,
) -> u8 {

    const NO_STEP_TICKS: NativeF32Bits = NativeF32Bits::from_bits(0x461C_3C00);
    if !pt.normalized {
        return pt.state_ai_advance;
    }
    use crate::util::native_x87::MaskedX87Chop53 as Masked;

    let speed = Masked::load_f32(speed);
    let step =
        |component| Masked::ftol_i32_low_masked(Masked::mul(Masked::load_f32(component), speed));
    let load = |bits| X87Chop53::load_f32(bits).expect("a stored whole-number tick is finite");
    let [step_x, step_y] = [
        step(velocity[0]).wrapping_abs(),
        step(velocity[1]).wrapping_abs(),
    ];
    let ticks = |from: i32, to: i32, step: i32| {
        let step = X87Chop53::store_f32(X87Chop53::load_i32(step))
            .expect("a whole step is a finite binary32");
        X87Chop53::div(
            X87Chop53::load_i32(from.wrapping_sub(to).wrapping_abs()),
            load(step),
        )
        .expect("an axis counts only with a step")
    };

    let mut best = if step_x > 0 {
        ticks(source.x, target.x, step_x)
    } else {
        load(NO_STEP_TICKS)
    };
    if step_y > 0 {
        let y_ticks = X87Chop53::store_f32(ticks(source.y, target.y, step_y))
            .expect("whole-lepton ticks are a finite binary32");
        if X87Chop53::compare(best, load(y_ticks)) != X87Ordering::Less {
            best = load(y_ticks);
        }
    }
    let divisor = X87Chop53::load_i32(i32::from(pt.final_damage_state as i8) + 1);
    let one = X87Chop53::load_f64(NativeF64Bits::ONE).expect("1.0 is finite");
    let advance = X87Chop53::div(best, divisor).map_or(0, |per_state| {
        X87Chop53::ftol_i32_low_masked(X87Chop53::add(per_state, one))
    });
    advance as u8
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::{AttachedParticleSystem, DamageSmoke};
    use crate::sim::rng::SimRng;
    use crate::util::sparse::Sparse;

    #[test]
    fn sparse_particle_links_avoid_default_storage_and_roundtrip() {
        let mut spark = Sparse::<AttachedParticleSystem>::default();
        assert!(!spark.is_stored());
        assert_eq!(
            crate::util::save_codec::serialize(&spark).unwrap(),
            crate::util::save_codec::serialize(&AttachedParticleSystem::default()).unwrap()
        );
        spark.bind(Some(7), crate::sim::game_entity::NameNote::fixture());
        assert!(spark.is_stored());
        let bytes = crate::util::save_codec::serialize(&spark).unwrap();
        let loaded: Sparse<AttachedParticleSystem> =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(*loaded, *spark);
        assert_eq!(loaded.system(), Some(7));
        assert_eq!(
            crate::util::save_codec::layout::describe::<Sparse<AttachedParticleSystem>>().unwrap(),
            crate::util::save_codec::layout::describe::<AttachedParticleSystem>().unwrap()
        );

        let mut smoke = Sparse::<DamageSmoke>::default();
        assert!(!smoke.is_stored());
        assert_eq!(
            crate::util::save_codec::serialize(&smoke).unwrap(),
            crate::util::save_codec::serialize(&DamageSmoke::default()).unwrap()
        );
        smoke.set_for_test(Some(9));
        let bytes = crate::util::save_codec::serialize(&smoke).unwrap();
        let loaded: Sparse<DamageSmoke> = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(*loaded, *smoke);
        assert_eq!(loaded.system(), Some(9));
        assert_eq!(
            crate::util::save_codec::layout::describe::<Sparse<DamageSmoke>>().unwrap(),
            crate::util::save_codec::layout::describe::<DamageSmoke>().unwrap()
        );
    }

    #[test]
    fn ares_damage_sparks_admits_a_vehicle_to_the_spark_producer() {
        use crate::sim::game_entity::GameEntity;
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=SPARKY\n1=PLAIN\n\
             [SPARKY]\nStrength=100\nDamageSparks=yes\nDamageParticleSystems=Sys\n\
             [PLAIN]\nStrength=100\nDamageParticleSystems=Sys\n\
             [Particles]\n0=Spk\n[ParticleSystems]\n0=Sys\n\
             [Spk]\nBehavesLike=Spark\nMaxEC=10\n[Sys]\nBehavesLike=Spark\nHoldsWhat=Spk\n",
        ))
        .unwrap();
        let draws = |name: &str| {
            let mut sim = Simulation::new();
            let id = sim.substrate.allocate_stable_id();
            let mut entity = GameEntity::test_default(id, name, "A", 3, 3);
            entity.set_type_ref_for_test(sim.interner.intern(name));
            entity.set_owner_for_test(sim.interner.intern("A"));
            entity.health.set_for_test(20);
            sim.substrate.entities.insert(entity);
            let before = sim.scenario_rng.logical_state();
            update_damage_spark_after_ai(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.resolved_terrain,
                sim.smudge_grid.as_ref(),
                &mut sim.alpha_shapes,
                id,
                &rules,
            );
            sim.scenario_rng.logical_state() != before
        };
        assert!(draws("SPARKY"));
        assert!(!draws("PLAIN"));
    }

    #[test]
    fn a_damaged_vehicle_picks_among_its_spark_systems_only() {
        use crate::sim::game_entity::GameEntity;
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nConditionRedSparkingProbability=1.0\n\
             [VehicleTypes]\n0=SPARKY\n\
             [SPARKY]\nStrength=100\nDamageSparks=yes\n\
             DamageParticleSystems=Smk,Missing,SparkA,SparkB\n\
             [Particles]\n0=Spk\n1=Puff\n[ParticleSystems]\n0=Smk\n1=SparkA\n2=SparkB\n\
             [Spk]\nBehavesLike=Spark\nMaxEC=10\n[Puff]\nBehavesLike=Smoke\nMaxEC=10\n\
             [Smk]\nBehavesLike=Smoke\nHoldsWhat=Puff\n\
             [SparkA]\nBehavesLike=Spark\nHoldsWhat=Spk\n\
             [SparkB]\nBehavesLike=Spark\nHoldsWhat=Spk\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let id = sim.substrate.allocate_stable_id();
        let mut entity = GameEntity::test_default(id, "SPARKY", "A", 3, 3);
        entity.set_type_ref_for_test(sim.interner.intern("SPARKY"));
        entity.set_owner_for_test(sim.interner.intern("A"));
        entity.health.set_for_test(20);
        sim.substrate.entities.insert(entity);
        let mut expected = sim.scenario_rng.clone();
        let roll = expected.next_range_u32_inclusive(0, 0x7fff_fffe);
        assert!(roll < rules.general.condition_red_spark_threshold);
        let pick = ["SparkA", "SparkB"][expected.next_range_u32_inclusive(0, 1) as usize];
        update_damage_spark_after_ai(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.resolved_terrain,
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            id,
            &rules,
        );
        let system = sim.substrate.entities.get(id).unwrap();
        let system = system.seldom.spark_particle_system.system().unwrap();
        let system = sim.substrate.particle_systems.get(system).unwrap();
        assert_eq!(Some(system.type_id()), rules.ps_type_id_by_name(pick));
    }

    #[test]
    fn a_fire_particle_with_start_colors_takes_the_constructor_color_draw() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Particles]\n0=Flame\n[Flame]\nBehavesLike=Fire\nMaxEC=10\n\
             ColorList=(255,255,255),(200,200,80)\nStartColor1=255,128,0\nStartColor2=128,64,32\n",
        ))
        .unwrap();
        let kind = rules.p_type_id_by_name("Flame").unwrap();
        let mut sim = Simulation::new();
        let mut expected = sim.scenario_rng.clone();
        expected.next_raw_abs_modulo(10);
        expected.next_range_u32_inclusive(0, 0x7fff_fffe);
        super::Particle::new(
            kind,
            IVec3::new(256, 256, 0),
            IVec3::new(512, 256, 0),
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    }
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn screen_relative_damage_offset_scales_its_height() {
        use crate::rules::object_type::{ObjectCategory, ObjectType};
        let ini = IniFile::from_str("[X]\nDamageSmokeOffset=30,15,10\nDamSmkOffScrnRel=yes\n");
        let object =
            ObjectType::from_ini_section("X", ini.section("X").unwrap(), ObjectCategory::Vehicle);
        assert_eq!(damage_particle_offset(&object), IVec3::new(156, -100, -82));
    }

    #[test]
    fn an_infinite_normalized_velocity_has_no_axis_step() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Particles]\n1=FireStream\n\
             [FireStream]\nBehavesLike=Fire\nMaxEC=10\nVelocity=1e999\n\
             StateAIAdvance=6\nFinalDamageState=0\nNormalized=yes\n",
        ))
        .expect("rules parse");
        let pt = rules.particle_type(crate::rules::particle_type::ParticleTypeId(0));
        let source = IVec3::new(0, 0, 0);
        let target = IVec3::new(700, -300, 0);
        let advance = spawn_state_ai_advance(
            pt,
            source,
            target,
            native_velocity(source, target),
            pt.velocity,
        );
        assert_eq!(advance, 10_000u32 as u8);
    }

    fn build_rules(behaves_like: &str, particle_cap: u32) -> RuleSet {
        let ini_text = format!(
            "[Particles]\n\
             1=Smk\n\
             [ParticleSystems]\n\
             1=Sys\n\
             [Smk]\n\
             BehavesLike=Smoke\n\
             MaxEC=10\n\
             MaxDC=4\n\
             StartStateAI=0\n\
             EndStateAI=10\n\
             StateAIAdvance=4\n\
             Translucency=0\n\
             [Sys]\n\
             BehavesLike={behaves_like}\n\
             HoldsWhat=Smk\n\
             ParticleCap={particle_cap}\n\
             SpawnFrames=1\n\
             Lifetime=200\n",
        );
        let ini = IniFile::from_str(&ini_text);
        RuleSet::from_ini(&ini).expect("rules parse")
    }

    #[test]
    fn spawn_returns_some_for_smoke() {
        let rules = build_rules("Smoke", 50);
        let mut sim = Simulation::new();
        let prior_object_id = sim.substrate.allocate_stable_id();
        let id = spawn_particle_system(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.resolved_terrain.as_ref(),
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            ParticleSystemTypeId(0),
            IVec3::new(100, 100, 0),
            None,
            None,
            IVec3::ZERO,
            None,
            &rules,
        )
        .expect("smoke system spawns");
        assert_eq!(id, prior_object_id + 1);
        assert_eq!(sim.particle_systems().len(), 1);
        assert_eq!(sim.live_object_order_snapshot(), vec![id]);
        let sys = sim.particle_systems().get(id).unwrap();
        assert_eq!(sys.coords, IVec3::new(100, 100, 0));
        assert_eq!(sys.lifetime, 200);
        assert_eq!(sys.facing, 0x1D);
    }

    #[test]
    fn explicit_particle_birth_has_no_ai_particle_cap_gate() {
        let rules = build_rules("Smoke", 3);
        let mut sim = Simulation::new();
        let sys_id = spawn_particle_system(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.resolved_terrain.as_ref(),
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            ParticleSystemTypeId(0),
            IVec3::ZERO,
            None,
            None,
            IVec3::ZERO,
            None,
            &rules,
        )
        .unwrap();
        for _ in 0..4 {
            assert!(spawn_particle_in_system(
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                sim.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                sys_id,
                IVec3::ZERO,
                IVec3::ZERO,
                &rules
            ));
        }
        assert_eq!(
            sim.particle_systems().get(sys_id).unwrap().particles.len(),
            4
        );
    }

    #[test]
    fn lifetime_extra_uses_raw_abs_modulo_single_draw() {

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Particles]\n0=Gas\n[Gas]\nBehavesLike=Gas\nMaxEC=10\n\
             [ParticleSystems]\n0=Sys\n[Sys]\nBehavesLike=Gas\n\
             HoldsWhat=Gas\nParticleCap=50\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let sys_id = spawn_particle_system(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.resolved_terrain.as_ref(),
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            ParticleSystemTypeId(0),
            IVec3::ZERO,
            None,
            None,
            IVec3::ZERO,
            None,
            &rules,
        )
        .unwrap();
        *crate::sim::world::particle_rng(
            &mut sim.substrate.particle_systems,
            &mut sim.scenario_rng,
        ) = SimRng::new(1);
        let mut sys = sim
            .substrate
            .particle_systems
            .take_for_tick(sys_id)
            .unwrap();
        spawn_particle(
            &mut sys,
            IVec3::ZERO,
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        assert_eq!(sys.particles[0].lifetime_remaining, 11);

        let mut reference = SimRng::new(1);
        reference.next_u32();
        assert_eq!(
            crate::sim::world::particle_rng(
                &mut sim.substrate.particle_systems,
                &mut sim.scenario_rng
            )
            .state(),
            reference.state()
        );
    }

    #[test]
    fn spawn_particle_constructs_empty_named_type_when_holds_what_unset() {

        let ini_text = "[ParticleSystems]\n\
                        1=NoHold\n\
                        [NoHold]\n\
                        BehavesLike=Smoke\n\
                        ParticleCap=10\n";
        let ini = IniFile::from_str(ini_text);
        let rules = RuleSet::from_ini(&ini).expect("rules parse");
        let mut sim = Simulation::new();
        let sys_id = spawn_particle_system(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.resolved_terrain.as_ref(),
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            ParticleSystemTypeId(0),
            IVec3::ZERO,
            None,
            None,
            IVec3::ZERO,
            None,
            &rules,
        )
        .unwrap();
        *crate::sim::world::particle_rng(
            &mut sim.substrate.particle_systems,
            &mut sim.scenario_rng,
        ) = SimRng::new(1);
        let mut sys = sim
            .substrate
            .particle_systems
            .take_for_tick(sys_id)
            .unwrap();
        assert!(spawn_particle(
            &mut sys,
            IVec3::ZERO,
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes
        ));
        assert_eq!(sys.particles.len(), 1);
        let particle = &sys.particles[0];
        assert_eq!(rules.particle_type(particle.type_id()).name, "");
        assert_eq!(particle.lifetime_remaining(), 1);
    }
}
