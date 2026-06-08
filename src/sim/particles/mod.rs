use crate::rules::particle_system_type::ParticleSystemTypeId;
use crate::rules::particle_type::{ParticleBehavesLike, ParticleType, ParticleTypeId};
use crate::sim::intern::InternedId;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::spawn::next_particle_identity;
use crate::sim::particles::spawn::presentation_order_of;
use crate::sim::rng::SimRng;
use crate::sim::touch_log::{TouchLogs, Touched};
use crate::sim::world::AlphaShapes;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::particle_rng;
use crate::sim::world::unlimbo_particle_alpha_shape;
use crate::util::forked::Forked;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub mod ares_system;
pub mod fire;
pub mod gas;
pub mod railgun;
pub mod smoke;
pub mod spark;
pub mod spark_spawn;
pub mod spark_world;
pub mod spawn;
pub mod system_ai;
pub mod web;
pub mod wind;

#[cfg(all(test, tests_sim_p_s))]
mod ares_gas_tests;
#[cfg(all(test, tests_sim_p_s))]
mod fire_native_tests;
#[cfg(all(test, tests_sim_p_s))]
mod gas_native_tests;
#[cfg(all(test, tests_sim_p_s))]
mod native_fixture;
#[cfg(all(test, tests_sim_p_s))]
mod native_identity_tests;

#[cfg(all(test, tests_sim_p_s))]
mod railgun_native_tests;
#[cfg(all(test, tests_sim_p_s))]
mod virus_tests;

const PRESENTED_ID_BASE: u64 = 1 << 55;

pub fn is_presented_particle_id(id: u64) -> bool {
    (PRESENTED_ID_BASE..1 << 56).contains(&id)
}

const PRESENTED_RNG_SEED: u64 = 0x5EED;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParticleSystem {
    stable_id: u64,

    native_unique_id: i32,

    #[serde(skip)]
    in_logic_vector: bool,
    type_id: ParticleSystemTypeId,
    #[serde(with = "ivec3_serde")]
    coords: IVec3,

    #[serde(with = "ivec3_serde")]
    offset: IVec3,
    particles: Vec<Particle>,

    spawn_timer: NativeF32Bits,
    lifetime: i32,
    spark_spawn_frames: i32,
    facing: u8,

    target_ref: Option<crate::sim::combat::TargetKind>,
    owner_entity: Option<u64>,
    #[serde(with = "ivec3_serde")]
    target_coords: IVec3,

    owner_house: Option<InternedId>,

    done_spawning: bool,

    #[serde(default)]
    owner_fire_link: bool,
    alive: bool,
    in_limbo: bool,

    #[serde(default)]
    ares: Option<Box<ares_system::AresParticleSystemExt>>,

    #[serde(skip)]
    presentation_order: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Particle {

    stable_id: u64,

    native_unique_id: i32,
    type_id: ParticleTypeId,
    #[serde(with = "ivec3_serde")]
    coords: IVec3,
    #[serde(with = "ivec3_serde")]
    origin: IVec3,

    #[serde(with = "ivec3_serde")]
    target: IVec3,

    float_position: [NativeF32Bits; 3],

    start_rgb: [u8; 3],
    color_index: i32,
    color_accumulator: NativeF64Bits,

    direction: [NativeF32Bits; 3],

    motion: [NativeF32Bits; 3],

    velocity: NativeF32Bits,
    lifetime_remaining: i16,
    damage_counter: i16,
    state_ai_advance: u8,
    animation_state: u8,
    translucency: u8,
    marked_for_deletion: bool,

    drift_x: i32,
    drift_y: i32,
    drift_z: i32,

    prev_delta: [i32; 3],

    #[serde(skip)]
    presentation_order: u64,
}

impl Particle {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_stable_id_for_test(&mut self, value: u64) {
        self.stable_id = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_damage_counter_for_test(&mut self, value: i16) {
        self.damage_counter = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_ai_advance_for_test(&mut self, value: u8) {
        self.state_ai_advance = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drift_x_for_test(&mut self, value: i32) {
        self.drift_x = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drift_y_for_test(&mut self, value: i32) {
        self.drift_y = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drift_z_for_test(&mut self, value: i32) {
        self.drift_z = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn direction_mut_for_test(&mut self) -> &mut [NativeF32Bits; 3] {
        &mut self.direction
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn motion_mut_for_test(&mut self) -> &mut [NativeF32Bits; 3] {
        &mut self.motion
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn prev_delta_mut_for_test(&mut self) -> &mut [i32; 3] {
        &mut self.prev_delta
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lifetime_remaining_for_test(&mut self, value: i16) {
        self.lifetime_remaining = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_origin_for_test(&mut self, value: IVec3) {
        self.origin = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_color_for_test(&mut self, rgb: [u8; 3], index: i32, accumulator: NativeF64Bits) {
        self.start_rgb = rgb;
        self.color_index = index;
        self.color_accumulator = accumulator;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn float_position_mut_for_test(&mut self) -> &mut [NativeF32Bits; 3] {
        &mut self.float_position
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_for_test(&mut self, target: IVec3) {
        self.target = target;
    }

    pub const fn type_id(&self) -> ParticleTypeId {
        self.type_id
    }

    pub const fn coords(&self) -> IVec3 {
        self.coords
    }

    pub const fn origin(&self) -> IVec3 {
        self.origin
    }

    pub const fn direction(&self) -> [NativeF32Bits; 3] {
        self.direction
    }

    pub const fn motion(&self) -> [NativeF32Bits; 3] {
        self.motion
    }

    pub const fn lifetime_remaining(&self) -> i16 {
        self.lifetime_remaining
    }

    pub const fn damage_counter(&self) -> i16 {
        self.damage_counter
    }

    pub const fn state_ai_advance(&self) -> u8 {
        self.state_ai_advance
    }

    pub const fn animation_state(&self) -> u8 {
        self.animation_state
    }

    pub const fn translucency(&self) -> u8 {
        self.translucency
    }

    pub const fn marked_for_deletion(&self) -> bool {
        self.marked_for_deletion
    }

    pub const fn drift_x(&self) -> i32 {
        self.drift_x
    }

    pub const fn drift_y(&self) -> i32 {
        self.drift_y
    }

    pub const fn drift_z(&self) -> i32 {
        self.drift_z
    }

    pub const fn target(&self) -> IVec3 {
        self.target
    }
    pub const fn float_position(&self) -> [NativeF32Bits; 3] {
        self.float_position
    }
    pub const fn start_rgb(&self) -> [u8; 3] {
        self.start_rgb
    }
    pub const fn color_index(&self) -> i32 {
        self.color_index
    }
    pub const fn color_accumulator(&self) -> NativeF64Bits {
        self.color_accumulator
    }

    pub fn draw_frame(&self, kind: &ParticleType) -> i32 {
        let state = i32::from(self.animation_state as i8);
        match kind.behaves_like {

            ParticleBehavesLike::Gas | ParticleBehavesLike::Smoke | ParticleBehavesLike::Web => {
                state
            }
            ParticleBehavesLike::Fire => {
                let project = |point: IVec3| {
                    let (x, y) = crate::util::lepton::project_absolute_lepton_xy(point.x, point.y);
                    (
                        x,
                        y.wrapping_sub(crate::util::native_x87::adjust_for_z_standard(point.z)),
                    )
                };
                let octant = crate::util::direction::direction_from_projected(
                    project(self.origin),
                    project(self.target),
                );
                state + (octant & 3) * i32::from(kind.end_state_ai as i8)
            }
            ParticleBehavesLike::Unknown
            | ParticleBehavesLike::Spark
            | ParticleBehavesLike::Railgun => 0,
        }
    }

    pub const fn prev_delta(&self) -> [i32; 3] {
        self.prev_delta
    }

    pub fn stable_id(&self) -> u64 {
        self.stable_id
    }

    pub const fn presentation_order(&self) -> u64 {
        self.presentation_order
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_velocity_for_test(&mut self, velocity: NativeF32Bits) {
        self.velocity = velocity;
    }

    pub fn velocity(&self) -> NativeF32Bits {
        self.velocity
    }

    pub fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    pub(super) fn new(
        type_id: ParticleTypeId,
        coords: IVec3,
        target: IVec3,
        rules: &crate::rules::ruleset::RuleSet,
        substrate: &mut ObjectSubstrate,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        alpha_shapes: &mut AlphaShapes,
    ) -> Self {
        let pt = rules.particle_type(type_id);
        let particle = Self::new_with_ground(
            type_id,
            coords,
            target,
            pt,
            substrate,
            rng,
            native_unique_ids_slot,
            resolved_terrain,
            |terrain, x, y| spark_world::constructor_ground_height(terrain, x, y),
        )
        .expect("particle construction requires supported ground facts");
        Simulation::reveal_particle(&mut *substrate, particle.stable_id);
        unlimbo_particle_alpha_shape(&mut *alpha_shapes, &particle, rules);
        particle
    }

    pub(super) fn new_with_ground<E, F>(
        type_id: ParticleTypeId,
        coords: IVec3,
        target: IVec3,
        pt: &ParticleType,
        substrate: &mut ObjectSubstrate,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        mut ground: F,
    ) -> Result<Self, E>
    where
        F: FnMut(
            Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
            i32,
            i32,
        ) -> Result<Option<i32>, E>,
    {
        let (native_unique_id, stable_id) =
            next_particle_identity(&mut *substrate, &mut *native_unique_ids_slot);
        let divisor = if pt.behaves_like == ParticleBehavesLike::Railgun {
            10
        } else {
            pt.max_ec as u32
        };

        let velocity = if pt.behaves_like == ParticleBehavesLike::Smoke {
            let delta =
                particle_rng(&mut substrate.particle_systems, &mut *rng).next_raw_modulo_signed(2);
            crate::util::native_x87::MaskedX87Chop53::store_f32_masked_chop(
                crate::util::native_x87::MaskedX87Chop53::add(
                    crate::util::native_x87::MaskedX87Chop53::load_f32(pt.velocity),
                    crate::util::native_x87::MaskedX87Chop53::load_i32(delta),
                ),
            )
        } else {
            pt.velocity
        };

        let lifetime_extra = if divisor == 0 {
            log::warn!("particle type {type_id:?} has MaxEC=0: no lifetime draw");
            0
        } else {
            particle_rng(&mut substrate.particle_systems, &mut *rng).next_raw_abs_modulo(divisor)
                as i16
        };
        let lifetime_remaining = (pt.max_ec as i16).wrapping_add(lifetime_extra);
        let location = floor_constructor_coords_with(coords, |x, y| ground(terrain, x, y))?;
        let direction = spawn::native_velocity(coords, target);
        let advance = spawn::spawn_state_ai_advance(pt, coords, target, direction, velocity);
        let start_rgb =
            spark_spawn::constructor_start_color(&mut substrate.particle_systems, &mut *rng, pt)
                .expect("a ranged draw scales to a finite colour fraction");
        let particle = Particle {
            stable_id,
            native_unique_id,
            type_id,
            coords: location,
            origin: coords,
            target,
            float_position: coords.to_array().map(|axis| {
                use crate::util::native_x87::MaskedX87Chop53 as Fpu;
                Fpu::store_f32_masked_chop(Fpu::load_i32(axis))
            }),
            start_rgb,
            color_index: 0,
            color_accumulator: NativeF64Bits::POSITIVE_ZERO,
            direction,
            motion: [
                NativeF32Bits::POSITIVE_ZERO,
                NativeF32Bits::POSITIVE_ZERO,
                NativeF32Bits::from_bits(0xbf80_0000),
            ],
            velocity,
            lifetime_remaining,
            damage_counter: pt.max_dc as i16,
            state_ai_advance: advance,
            animation_state: pt.start_state_ai,
            translucency: pt.translucency,
            marked_for_deletion: false,
            drift_x: 0,
            drift_y: 0,
            drift_z: 0,
            prev_delta: [0; 3],
            presentation_order: presentation_order_of(&substrate.display, stable_id),
        };
        Ok(particle)
    }
}

impl ParticleSystem {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_coords_for_test(&mut self, value: IVec3) {
        self.coords = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_done_spawning_for_test(&mut self, value: bool) {
        self.done_spawning = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_facing_for_test(&mut self, value: u8) {
        self.facing = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_logic_vector_for_test(&mut self, value: bool) {
        self.in_logic_vector = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lifetime_for_test(&mut self, value: i32) {
        self.lifetime = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_offset_for_test(&mut self, value: IVec3) {
        self.offset = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owner_entity_for_test(&mut self, value: Option<u64>) {
        self.owner_entity = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owner_house_for_test(&mut self, value: Option<InternedId>) {
        self.owner_house = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_particles_for_test(&mut self, value: Vec<Particle>) {
        self.particles = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spark_spawn_frames_for_test(&mut self, value: i32) {
        self.spark_spawn_frames = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_stable_id_for_test(&mut self, value: u64) {
        self.stable_id = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_coords_for_test(&mut self, value: IVec3) {
        self.target_coords = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_ref_for_test(&mut self, value: Option<crate::sim::combat::TargetKind>) {
        self.target_ref = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn particles_mut_for_test(&mut self) -> &mut Vec<Particle> {
        &mut self.particles
    }

    pub(crate) fn mark_logic_membership(&mut self, member: bool) {
        self.in_logic_vector = member;
    }

    pub(crate) fn override_lifetime(&mut self, lifetime: i32) {
        self.lifetime = lifetime;
    }

    pub(crate) fn slow_spawning_at_yellow(&mut self) {
        use crate::util::native_x87::MaskedX87Chop53 as X87;
        const ONE_AND_A_HALF: NativeF32Bits = NativeF32Bits::from_bits(0x3FC0_0000);
        self.spawn_timer = X87::store_f32_masked_chop(X87::mul(
            X87::load_f32(self.spawn_timer),
            X87::load_f32(ONE_AND_A_HALF),
        ));
    }

    pub const fn stable_id(&self) -> u64 {
        self.stable_id
    }

    pub const fn presentation_order(&self) -> u64 {
        self.presentation_order
    }

    pub const fn in_logic_vector(&self) -> bool {
        self.in_logic_vector
    }

    pub const fn type_id(&self) -> ParticleSystemTypeId {
        self.type_id
    }

    pub const fn coords(&self) -> IVec3 {
        self.coords
    }

    pub const fn offset(&self) -> IVec3 {
        self.offset
    }

    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    pub fn ares(&self) -> Option<&ares_system::AresParticleSystemExt> {
        self.ares.as_deref()
    }

    pub(crate) fn holds_no_particles(&self) -> bool {
        if self.ares.as_ref().is_some_and(|ext| !ext.is_empty()) {
            return false;
        }
        self.particles.is_empty()
    }

    pub const fn lifetime(&self) -> i32 {
        self.lifetime
    }

    pub const fn spark_spawn_frames(&self) -> i32 {
        self.spark_spawn_frames
    }

    pub const fn facing(&self) -> u8 {
        self.facing
    }

    pub const fn target_ref(&self) -> Option<crate::sim::combat::TargetKind> {
        self.target_ref
    }

    pub const fn owner_entity(&self) -> Option<u64> {
        self.owner_entity
    }

    pub const fn target_coords(&self) -> IVec3 {
        self.target_coords
    }

    pub const fn owner_house(&self) -> Option<InternedId> {
        self.owner_house
    }

    pub const fn done_spawning(&self) -> bool {
        self.done_spawning
    }

    pub(crate) fn mark_done_spawning(&mut self) {
        self.done_spawning = true;
    }

    pub const fn owner_fire_link(&self) -> bool {
        self.owner_fire_link
    }

    pub(crate) fn apply_fire_link_release(
        &mut self,
        entities: &crate::sim::entity_store::EntityStore,
    ) {
        if !self.owner_fire_link {
            return;
        }
        let held = self
            .owner_entity
            .and_then(|owner| entities.get(owner))
            .is_some_and(|owner| {
                owner.seldom.fire_particle_system.system() == Some(self.stable_id)
            });
        if !held {
            self.owner_fire_link = false;
            self.done_spawning = true;
        }
    }

    fn named_objects(&self) -> [Option<u64>; 2] {
        [
            match self.target_ref {
                Some(crate::sim::combat::TargetKind::Entity(id)) => Some(id),
                _ => None,
            },
            self.owner_entity,
        ]
    }

    pub(crate) fn expiry_names(&self) -> impl Iterator<Item = Option<u64>> + '_ {
        self.named_objects().into_iter().chain(
            self.particles
                .iter()
                .map(|particle| Some(particle.stable_id())),
        )
    }

    pub(crate) fn remove_expired_child(&mut self, expired: u64) -> Option<Particle> {
        let index = self
            .particles
            .iter()
            .position(|particle| particle.stable_id() == expired)?;
        Some(self.particles.remove(index))
    }

    pub fn alive(&self) -> bool {
        self.alive
    }
    pub fn in_limbo(&self) -> bool {
        self.in_limbo
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_spawn_timer_for_test(&mut self, value: NativeF32Bits) {
        self.spawn_timer = value;
    }

    pub fn spawn_timer(&self) -> NativeF32Bits {
        self.spawn_timer
    }

    pub fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_fixture(
        stable_id: u64,
        type_id: ParticleSystemTypeId,
        coords: IVec3,
    ) -> Self {
        Self {
            stable_id,
            native_unique_id: 0,
            in_logic_vector: false,
            type_id,
            coords,
            offset: IVec3::ZERO,
            particles: Vec::new(),
            spawn_timer: NativeF32Bits::ONE,
            lifetime: -1,
            spark_spawn_frames: 0,
            facing: 0x1D,
            target_ref: None,
            owner_entity: None,
            target_coords: IVec3::ZERO,
            owner_house: None,
            done_spawning: false,
            owner_fire_link: false,
            alive: true,
            in_limbo: false,
            ares: None,
            presentation_order: 0,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Particle {

    pub(crate) fn test_fixture(type_id: ParticleTypeId, coords: IVec3) -> Self {
        Self {
            stable_id: 0,
            native_unique_id: 0,
            type_id,
            coords,
            origin: coords,
            target: coords,
            float_position: coords.to_array().map(|axis| {
                use crate::util::native_x87::MaskedX87Chop53 as Fpu;
                Fpu::store_f32_masked_chop(Fpu::load_i32(axis))
            }),
            start_rgb: [0; 3],
            color_index: 0,
            color_accumulator: NativeF64Bits::POSITIVE_ZERO,
            direction: [NativeF32Bits::POSITIVE_ZERO; 3],
            motion: [NativeF32Bits::POSITIVE_ZERO; 3],
            velocity: NativeF32Bits::POSITIVE_ZERO,
            lifetime_remaining: 0,
            damage_counter: 0,
            state_ai_advance: 0,
            animation_state: 0,
            translucency: 0,
            marked_for_deletion: false,
            drift_x: 0,
            drift_y: 0,
            drift_z: 0,
            prev_delta: [0; 3],
            presentation_order: 0,
        }
    }
}

pub(super) fn floor_constructor_coords_with<E, F>(
    system_coords: IVec3,
    mut ground_height: F,
) -> Result<IVec3, E>
where
    F: FnMut(i32, i32) -> Result<Option<i32>, E>,
{
    let first_ground = ground_height(system_coords.x, system_coords.y)?;
    let z = if first_ground.is_some_and(|ground| system_coords.z <= ground) {
        ground_height(system_coords.x, system_coords.y)?.unwrap_or(system_coords.z)
    } else {
        system_coords.z
    };
    Ok(IVec3::new(system_coords.x, system_coords.y, z))
}

mod ivec3_serde {
    use glam::IVec3;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S>(value: &IVec3, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        [value.x, value.y, value.z].serialize(serializer)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<IVec3, D::Error>
    where
        D: Deserializer<'de>,
    {
        let [x, y, z] = <[i32; 3]>::deserialize(deserializer)?;
        Ok(IVec3::new(x, y, z))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParticleSystemStore {
    systems: BTreeMap<u64, ParticleSystem>,

    gas_cloud_system: Option<u64>,

    detached_particles: BTreeMap<u64, DetachedParticle>,

    #[serde(skip)]
    touched: TouchLogs<{ ParticleTouchReader::COUNT }>,

    #[serde(skip)]
    walk_scratch: Vec<(usize, u64)>,

    #[serde(skip)]
    presented: PresentedSystems,
}

#[derive(Debug, Clone)]
struct PresentedSystems {
    systems: BTreeMap<u64, ParticleSystem>,

    next_id: u64,

    next_unique_id: i32,

    rng: Forked<SimRng>,

    damage_smoke: BTreeMap<u64, u64>,

    damage_smoke_owners: BTreeMap<u64, u64>,

    names: BTreeSet<(u64, u64)>,

    running: bool,

    walk: Vec<u64>,
}

impl Default for PresentedSystems {
    fn default() -> Self {
        Self {
            systems: BTreeMap::new(),
            next_id: PRESENTED_ID_BASE,
            next_unique_id: 1,
            rng: Forked::new(SimRng::new(PRESENTED_RNG_SEED)),
            damage_smoke: BTreeMap::new(),
            damage_smoke_owners: BTreeMap::new(),
            names: BTreeSet::new(),
            running: false,
            walk: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ParticleTouchReader {

    ExpiryListeners = 0,
}

impl ParticleTouchReader {
    const COUNT: usize = 1;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DetachedParticle {
    body: Particle,
    object_alive: bool,

    in_limbo: bool,
}

impl DetachedParticle {

    fn draws(&self) -> bool {
        self.object_alive && !self.in_limbo
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayParticlePlace {

    InSystem { system: u64, index: usize },

    Detached,
}

impl ParticleSystemStore {
    pub(crate) fn gas_cloud_system(&self) -> Option<u64> {
        self.gas_cloud_system
    }

    pub(crate) fn expire_gas_cloud_system(&mut self, expired_id: u64) {
        if self.gas_cloud_system == Some(expired_id) {
            self.gas_cloud_system = None;
        }
    }
    #[cfg(test)]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn pointer_expired(&mut self, listener: u64, expired: u64) -> bool {
        let Some(sys) = self.get_mut(listener) else {
            return false;
        };
        let detached = sys.remove_expired_child(expired);
        let mut changed = detached.is_some();
        if sys.target_ref == Some(crate::sim::combat::TargetKind::Entity(expired)) {
            sys.target_ref = None;
            changed = true;
        }
        if sys.owner_entity == Some(expired) {
            sys.owner_entity = None;
            sys.done_spawning = true;
            changed = true;
        }
        if let Some(particle) = detached {

            self.retain_detached_particle(particle);
        }
        changed
    }

    pub(crate) fn enter_limbo(&mut self, id: u64) {
        if let Some(sys) = self.get_mut(id) {
            sys.alive = false;
            sys.in_limbo = true;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&u64, &ParticleSystem)> + '_ {
        self.systems.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&u64, &mut ParticleSystem)> + '_ {
        self.touched.note_all();
        self.systems.iter_mut()
    }

    pub fn display_particles(&self) -> impl Iterator<Item = (Option<&ParticleSystem>, &Particle)> {
        self.systems
            .values()
            .flat_map(|system| {
                system
                    .particles
                    .iter()
                    .map(move |particle| (Some(system), particle))
            })
            .chain(
                self.detached_particles
                    .values()
                    .filter(|particle| particle.draws())
                    .map(|particle| (None, &particle.body)),
            )
    }

    pub fn display_particle_places(
        &self,
    ) -> impl Iterator<Item = (u64, DisplayParticlePlace)> + '_ {
        self.systems
            .iter()
            .flat_map(|(&system, body)| {
                body.particles
                    .iter()
                    .enumerate()
                    .map(move |(index, particle)| {
                        (
                            particle.stable_id,
                            DisplayParticlePlace::InSystem { system, index },
                        )
                    })
            })
            .chain(
                self.detached_particles
                    .iter()
                    .filter(|(_, particle)| particle.draws())
                    .map(|(&id, _)| (id, DisplayParticlePlace::Detached)),
            )
    }

    pub fn presented_systems(&self) -> impl Iterator<Item = (u64, &ParticleSystem)> + '_ {
        self.presented
            .systems
            .iter()
            .map(|(&id, system)| (id, system))
    }

    pub(crate) fn presented_systems_mut(&mut self) -> impl Iterator<Item = &mut ParticleSystem> {
        self.presented.systems.values_mut()
    }

    pub fn presented_particle_places(
        &self,
    ) -> impl Iterator<Item = (u64, DisplayParticlePlace)> + '_ {
        self.presented.systems.iter().flat_map(|(&system, body)| {
            body.particles
                .iter()
                .enumerate()
                .map(move |(index, particle)| {
                    (
                        particle.stable_id,
                        DisplayParticlePlace::InSystem { system, index },
                    )
                })
        })
    }

    pub fn display_particle_at(
        &self,
        id: u64,
        place: DisplayParticlePlace,
    ) -> Option<(Option<&ParticleSystem>, &Particle)> {
        match place {
            DisplayParticlePlace::InSystem { system, index } => {
                let system = self.get(system)?;
                let particle = system
                    .particles
                    .get(index)
                    .filter(|particle| particle.stable_id == id)?;
                Some((Some(system), particle))
            }
            DisplayParticlePlace::Detached => self
                .detached_particles
                .get(&id)
                .filter(|particle| particle.draws())
                .map(|particle| (None, &particle.body)),
        }
    }

    pub fn get(&self, id: u64) -> Option<&ParticleSystem> {
        if is_presented_particle_id(id) {
            return self.presented.systems.get(&id);
        }
        self.systems.get(&id)
    }

    pub(crate) fn presenting(&self) -> bool {
        self.presented.running
    }

    pub(crate) fn set_presenting(&mut self, running: bool) -> bool {
        std::mem::replace(&mut self.presented.running, running)
    }

    pub(crate) fn presented_rng(&mut self) -> &mut SimRng {
        &mut self.presented.rng
    }

    pub(crate) fn next_presented_identity(&mut self) -> (i32, u64) {
        let presented = &mut self.presented;
        let unique_id = presented.next_unique_id;
        presented.next_unique_id = unique_id.wrapping_add(1);
        let id = presented.next_id;
        presented.next_id += 1;
        (unique_id, id)
    }

    pub(crate) fn system_and_rng_mut<'a>(
        &'a mut self,
        id: u64,
        scenario: &'a mut SimRng,
    ) -> Option<(&'a mut ParticleSystem, &'a mut SimRng)> {
        let Self {
            systems,
            touched,
            presented,
            ..
        } = self;
        let rng = if presented.running {
            &mut presented.rng
        } else {
            scenario
        };
        let system = if is_presented_particle_id(id) {
            presented.systems.get_mut(&id)?
        } else {
            let stored = systems.len();
            let system = systems.get_mut(&id)?;
            touched.note(id, stored);
            system
        };
        Some((system, rng))
    }

    pub(crate) fn take_presented_walk(&mut self) -> Vec<u64> {
        let mut walk = std::mem::take(&mut self.presented.walk);
        walk.extend(self.presented.systems.keys());
        walk
    }

    pub(crate) fn return_presented_walk(&mut self, mut walk: Vec<u64>) {
        walk.clear();
        self.presented.walk = walk;
    }

    pub(crate) fn retire_presented(&mut self, id: u64) {
        let presented = &mut self.presented;
        let Some(system) = presented.systems.remove(&id) else {
            return;
        };
        for object in system.named_objects().into_iter().flatten() {
            presented.names.remove(&(object, id));
        }

        if let Some(owner) = presented.damage_smoke_owners.remove(&id) {
            presented.damage_smoke.remove(&owner);
        }
    }

    pub(crate) fn presented_pointer_expired(&mut self, expired: u64) {
        while let Some(&(object, system)) = self.presented.names.range((expired, 0)..).next()
            && object == expired
        {
            self.presented.names.remove(&(object, system));
            self.pointer_expired(system, expired);
        }
    }

    pub(crate) fn presented_damage_smoke(&self, owner: u64) -> Option<u64> {
        self.presented.damage_smoke.get(&owner).copied()
    }

    pub(crate) fn link_presented_damage_smoke(&mut self, owner: u64, system: u64) {
        self.presented.damage_smoke.insert(owner, system);
        self.presented.damage_smoke_owners.insert(system, owner);
    }

    pub(crate) fn link_to_owner_fire_slot(&mut self, id: u64) {
        if let Some(system) = self.get_mut(id) {
            system.owner_fire_link = true;
        }
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut ParticleSystem> {
        if is_presented_particle_id(id) {
            return self.presented.systems.get_mut(&id);
        }
        let stored = self.systems.len();
        let sys = self.systems.get_mut(&id)?;
        self.touched.note(id, stored);
        Some(sys)
    }

    pub(crate) fn retain_detached_particle(&mut self, particle: Particle) -> u64 {
        let id = particle.stable_id();
        assert!(
            self.detached_particles
                .insert(
                    id,
                    DetachedParticle {
                        body: particle,
                        object_alive: true,
                        in_limbo: false,
                    },
                )
                .is_none(),
            "particle {id} detached twice"
        );
        id
    }

    pub(crate) fn finish_particle_retirement(&mut self, id: u64) {
        self.detached_particles
            .get_mut(&id)
            .expect("UnInit retains the particle through its callbacks")
            .object_alive = false;
    }

    pub(crate) fn detached_particle_lifecycle(&self, id: u64) -> Option<(bool, bool)> {
        self.detached_particles
            .get(&id)
            .map(|particle| (particle.object_alive, particle.in_limbo))
    }

    pub(crate) fn enter_particle_limbo(&mut self, id: u64) {
        self.detached_particles
            .get_mut(&id)
            .expect("Particle Limbo retains its body")
            .in_limbo = true;
    }

    pub(crate) fn detached_particle(&self, id: u64) -> Option<(&Particle, bool)> {
        self.detached_particles
            .get(&id)
            .map(|retired| (&retired.body, retired.object_alive))
    }

    pub(crate) fn all_particles(&self) -> impl Iterator<Item = &Particle> {
        self.detached_particles
            .values()
            .map(|retired| &retired.body)
            .chain(
                self.systems
                    .values()
                    .flat_map(|system| system.particles.iter()),
            )
    }

    pub(crate) fn particle(&self, id: u64) -> Option<&Particle> {
        self.detached_particles
            .get(&id)
            .map(|retired| &retired.body)
            .or_else(|| {
                self.systems
                    .values()
                    .flat_map(|system| system.particles.iter())
                    .find(|particle| particle.stable_id == id)
            })
    }

    pub(crate) fn detached_particles(
        &self,
    ) -> impl ExactSizeIterator<Item = (u64, &Particle, bool, bool)> {
        self.detached_particles
            .iter()
            .map(|(&id, retired)| (id, &retired.body, retired.object_alive, retired.in_limbo))
    }

    pub(crate) fn finalize_particle(&mut self, id: u64) -> Option<Particle> {
        self.detached_particles
            .remove(&id)
            .map(|retired| retired.body)
    }

    pub(crate) fn insert(&mut self, sys: ParticleSystem) -> u64 {
        let id = sys.stable_id;
        if is_presented_particle_id(id) {
            let names = sys.named_objects().into_iter().flatten();
            self.presented
                .names
                .extend(names.map(|object| (object, id)));
        }
        self.put(sys)
    }

    fn put(&mut self, sys: ParticleSystem) -> u64 {
        let id = sys.stable_id;
        debug_assert_ne!(id, 0, "particle system requires an assigned stable id");
        if is_presented_particle_id(id) {
            self.presented.systems.insert(id, sys);
            return id;
        }
        self.touched.note(id, self.systems.len());
        self.systems.insert(id, sys);
        id
    }

    pub(crate) fn take_reverse_walk(
        &mut self,
        system: u64,
        keep: impl Fn(&Particle) -> bool,
    ) -> Option<Vec<(usize, u64)>> {
        let particles = &self.systems.get(&system)?.particles;
        let mut walk = std::mem::take(&mut self.walk_scratch);
        walk.extend(
            particles
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, p)| keep(p))
                .map(|(index, p)| (index, p.stable_id())),
        );
        Some(walk)
    }

    pub(crate) fn return_walk(&mut self, mut walk: Vec<(usize, u64)>) {
        walk.clear();
        if walk.capacity() > self.walk_scratch.capacity() {
            self.walk_scratch = walk;
        }
    }

    pub(crate) fn particle_for_tick(&self, system: u64, index: usize, id: u64) -> Option<Particle> {
        let particles = &self.get(system)?.particles;
        particles
            .get(index)
            .filter(|p| p.stable_id() == id)
            .or_else(|| particles.iter().find(|p| p.stable_id() == id))
            .cloned()
    }

    pub(crate) fn commit_particle_tick(&mut self, system: u64, index: usize, updated: Particle) {
        if let Some(sys) = self.get_mut(system) {
            let slot = if sys
                .particles
                .get(index)
                .is_some_and(|p| p.stable_id() == updated.stable_id())
            {
                Some(index)
            } else {
                sys.particles
                    .iter()
                    .position(|p| p.stable_id() == updated.stable_id())
            };
            if let Some(slot) = slot {
                sys.particles[slot] = updated;
            }
        }
    }

    pub(crate) fn take_for_tick(&mut self, id: u64) -> Option<ParticleSystem> {
        self.remove(id)
    }

    pub(crate) fn reinsert_after_tick(&mut self, sys: ParticleSystem) {
        debug_assert!(
            sys.stable_id > 0,
            "reinsert requires a previously-assigned stable_id"
        );
        self.put(sys);
    }

    pub(crate) fn finalize_remove(&mut self, id: u64) -> Option<ParticleSystem> {
        debug_assert_ne!(
            self.gas_cloud_system,
            Some(id),
            "a system's expiry is announced before its removal"
        );
        self.remove(id)
    }

    fn remove(&mut self, id: u64) -> Option<ParticleSystem> {
        if is_presented_particle_id(id) {
            return self.presented.systems.remove(&id);
        }
        let removed = self.systems.remove(&id);
        if removed.is_some() {
            self.touched.note(id, self.systems.len());
        }
        removed
    }

    pub(crate) fn take_touched(&mut self, reader: ParticleTouchReader) -> Touched {
        self.touched.take(reader as usize)
    }

    pub(crate) fn contains_key(&self, id: u64) -> bool {
        self.systems.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.systems.len()
    }

    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }
}

impl Simulation {

    pub fn particle_systems(&self) -> &ParticleSystemStore {
        &self.substrate.particle_systems
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    fn fake_system(stable_id: u64) -> ParticleSystem {
        ParticleSystem::test_fixture(stable_id, ParticleSystemTypeId(0), IVec3::ZERO)
    }

    #[test]
    fn zero_max_ec_constructs_without_a_lifetime_draw() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=GasP\n[GasP]\nBehavesLike=Gas\nMaxEC=0\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        let rng_before = sim.scenario_rng.logical_state();
        let particle = Particle::new(
            ParticleTypeId(0),
            IVec3::ZERO,
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        assert_eq!(particle.lifetime_remaining(), 0);
        assert_eq!(sim.scenario_rng.logical_state(), rng_before);
    }

    #[test]
    fn presentation_particles_draw_only_their_own_stream() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=Puff\n[Puff]\nBehavesLike=Smoke\nMaxEC=80\n\
                 [ParticleSystems]\n0=PuffSys\n1=PuffSparks\n\
                 [PuffSys]\nBehavesLike=Smoke\nHoldsWhat=Puff\nSpawnFrames=1\n\
                 [PuffSparks]\nBehavesLike=Spark\nHoldsWhat=Puff\nParticleCap=6\n\
                 SparkSpawnFrames=1\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        crate::sim::anim_class::present_effect_anims(&mut sim.effect_anims);
        for name in ["PuffSys", "PuffSparks"] {
            crate::sim::particles::spawn::spawn_effect_particle_system(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.effect_anims,
                sim.resolved_terrain.as_ref(),
                &sim.shared_cell_dummy,
                sim.smudge_grid.as_ref(),
                &mut sim.alpha_shapes,
                rules.ps_type_id_by_name(name).unwrap(),
                IVec3::new(0x880, 0x880, 0),
                None,
                None,
                IVec3::ZERO,
                None,
                &rules,
            );
        }
        let scenario = sim.scenario_rng.logical_state();

        for frame in [1, 3] {
            sim.session.set_binary_frame_for_test(frame);
            sim.advance_presented_particle_systems(&rules);
        }
        let held: Vec<_> = sim
            .particle_systems()
            .presented_systems()
            .map(|(_, system)| system.particles().len())
            .collect();
        assert!(held.len() == 2 && !held.contains(&0), "{held:?}");
        assert_eq!(sim.scenario_rng.logical_state(), scenario);
    }

    #[test]
    fn an_int_min_gas_drift_draw_drifts_the_other_way() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=GasP\n[GasP]\nBehavesLike=Gas\nMaxEC=0\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        let mut particle = Particle::new(
            ParticleTypeId(0),
            IVec3::new(0x800, 0x800, 0),
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        *sim.scenario_rng = crate::sim::rng::SimRng::with_next_draws_for_test(&[0, 0, 0x8000_0000]);
        sim.session.set_binary_frame_for_test(0);

        let _ = gas::tick_particle(
            &mut particle,
            &mut sim,
            &rules,
            None,
            None,
            crate::sim::world::UninitContext::new(&rules),
        );

        assert_eq!((particle.drift_x, particle.drift_y), (-2, 0));
    }

    #[test]
    fn a_retired_gas_cloud_lets_go_before_its_removal() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Particles]\n0=GasP\n[GasP]\nBehavesLike=Gas\nMaxEC=0\n\
                 [ParticleSystems]\n0=GasCloudSys\n\
                 [GasCloudSys]\nBehavesLike=Gas\nHoldsWhat=GasP\n",
            ))
            .expect("particle rules");
        let mut sim = Simulation::with_seed(7);
        let first = crate::sim::particles::gas::initialize_gas_cloud_system(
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
            &rules,
        )
        .unwrap();
        sim.substrate
            .particle_systems
            .get_mut(first)
            .unwrap()
            .done_spawning = true;

        sim.retire_particle_system(first, crate::sim::world::UninitContext::new(&rules));

        assert!(
            sim.particle_systems().contains_key(first),
            "not drained yet"
        );
        assert_eq!(sim.particle_systems().gas_cloud_system(), None);
    }

    #[test]
    fn serde_roundtrip_preserves_authoritative_system_state() {
        let mut store = ParticleSystemStore::new();
        let mut system = fake_system(23);
        system.in_logic_vector = true;
        system.coords = IVec3::new(-17, 29, 43);
        system.target_coords = IVec3::new(101, -202, 303);
        system.particles.push({
            let mut particle = Particle::test_fixture(ParticleTypeId(4), IVec3::new(1, 2, 3));
            particle.origin = IVec3::new(7, 8, 9);
            particle.direction = [NativeF32Bits::from_bits(0x3f80_0000); 3];
            particle.velocity = NativeF32Bits::from_bits(0x4000_0000);
            particle.lifetime_remaining = 31;
            particle.damage_counter = 5;
            particle.state_ai_advance = 2;
            particle.animation_state = 3;
            particle.translucency = 4;
            particle.drift_x = -1;
            particle.drift_y = 2;
            particle.drift_z = -3;
            particle.prev_delta = [4; 3];
            particle.stable_id = 24;
            particle.native_unique_id = -25;
            particle
        });
        store.insert(system);

        let bytes = crate::util::save_codec::serialize(&store).expect("serialize particle systems");
        let restored: ParticleSystemStore =
            crate::util::save_codec::deserialize(&bytes).expect("deserialize particle systems");
        let restored = restored.get(23).expect("system survives roundtrip");

        assert_eq!(restored.coords, IVec3::new(-17, 29, 43));
        assert!(!restored.in_logic_vector);
        assert_eq!(restored.target_coords, IVec3::new(101, -202, 303));
        assert_eq!(restored.particles.len(), 1);
        assert_eq!(restored.particles[0].origin, IVec3::new(7, 8, 9));
        assert_eq!(restored.particles[0].stable_id(), 24);
        assert_eq!(restored.particles[0].native_unique_id(), -25);
        assert_eq!(restored.particles[0].velocity().bits(), 0x4000_0000);
    }
}
