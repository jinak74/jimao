use std::collections::BTreeMap;

use glam::IVec3;
use serde::{Deserialize, Serialize};

use crate::rules::particle_system_type::ParticleSystemTypeId;
use crate::rules::voxel_anim_type::{VoxelAnimType, VoxelAnimTypeId};
use crate::sim::bounce::BounceState;
use crate::sim::intern::InternedId;
use crate::sim::rng::{SimRng, abs_before_modulo};
use crate::sim::world::ObjectLifecycle;
use crate::util::native_x87::{NativeF64Bits, NativeX87Error, X87Chop53};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoxelAnimObject {
    stable_id: u64,

    native_unique_id: i32,
    type_id: VoxelAnimTypeId,

    duration: i32,

    marked_for_deletion: bool,

    owner_house: Option<InternedId>,

    location: [i32; 3],

    lifecycle: ObjectLifecycle,

    bounce: BounceState,

    attached_system: Option<u64>,

    #[serde(skip)]
    in_logic_vector: bool,
}

impl VoxelAnimObject {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_duration_for_test(&mut self, value: i32) {
        self.duration = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bounce_for_test(&mut self, value: BounceState) {
        self.bounce = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_location_for_test(&mut self, value: IVec3) {
        self.location = value.to_array();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_logic_vector_for_test(&mut self, value: bool) {
        self.in_logic_vector = value;
    }

    pub(crate) fn mark_logic_membership(&mut self, member: bool) {
        self.in_logic_vector = member;
    }

    pub const fn stable_id(&self) -> u64 {
        self.stable_id
    }

    pub const fn type_id(&self) -> VoxelAnimTypeId {
        self.type_id
    }

    pub const fn duration(&self) -> i32 {
        self.duration
    }

    pub const fn marked_for_deletion(&self) -> bool {
        self.marked_for_deletion
    }

    pub const fn owner_house(&self) -> Option<InternedId> {
        self.owner_house
    }

    pub const fn bounce(&self) -> BounceState {
        self.bounce
    }

    pub const fn in_logic_vector(&self) -> bool {
        self.in_logic_vector
    }

    pub const fn lifecycle(&self) -> ObjectLifecycle {
        self.lifecycle
    }

    pub(crate) const fn attached_system(&self) -> Option<u64> {
        self.attached_system
    }

    pub(crate) fn bind_attached_system(&mut self, system: Option<u64>) {
        self.attached_system = system;
    }

    pub(crate) fn lifecycle_mut(&mut self) -> &mut ObjectLifecycle {
        &mut self.lifecycle
    }

    pub const fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    pub fn world_coord(&self) -> IVec3 {
        IVec3::from_array(self.location)
    }

    pub(crate) fn begin_ai_visit(&mut self) -> VoxelAnimAiStep {
        if self.marked_for_deletion {
            return VoxelAnimAiStep::Delete;
        }
        if self.duration != 0 {
            self.duration = self.duration.wrapping_sub(1);
        }
        if self.duration > 0 {
            VoxelAnimAiStep::Flight
        } else {
            VoxelAnimAiStep::Expire
        }
    }

    pub(crate) fn replace_bounce(&mut self, body: BounceState) {
        self.bounce = body;
    }

    pub(crate) fn stop_flight(&mut self) {
        self.duration = 0;
    }

    pub(crate) fn finish_flight(&mut self) {
        self.location = self.bounce.position_leptons().to_array();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoxelAnimAiStep {
    Flight,
    Expire,
    Delete,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct VoxelTypeDamage {

    changed: BTreeMap<VoxelAnimTypeId, (String, i32)>,
}

impl VoxelTypeDamage {
    pub(crate) fn get(&self, type_id: VoxelAnimTypeId, baseline: i32) -> i32 {
        self.changed
            .get(&type_id)
            .map_or(baseline, |(_, value)| *value)
    }

    pub(crate) fn set(&mut self, type_id: VoxelAnimTypeId, name: &str, value: i32, baseline: i32) {
        if value == baseline {
            self.changed.remove(&type_id);
        } else {
            self.changed
                .entry(type_id)
                .and_modify(|(stored_name, stored_value)| {
                    assert_eq!(
                        stored_name.as_str(),
                        name,
                        "Voxel type identity changed without rebinding"
                    );
                    *stored_value = value;
                })
                .or_insert_with(|| (name.to_owned(), value));
        }
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (VoxelAnimTypeId, i32)> + '_ {
        self.changed.iter().map(|(&id, (_, value))| (id, *value))
    }

    pub(crate) fn identity_entries(
        &self,
    ) -> impl Iterator<Item = (VoxelAnimTypeId, &str, i32)> + '_ {
        self.changed
            .iter()
            .map(|(&id, (name, value))| (id, name.as_str(), *value))
    }

    pub(crate) fn take(&mut self) -> Vec<(String, i32)> {
        std::mem::take(&mut self.changed).into_values().collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VoxelAnimStore(BTreeMap<u64, VoxelAnimObject>);

impl VoxelAnimStore {
    pub fn iter(&self) -> impl Iterator<Item = (&u64, &VoxelAnimObject)> + '_ {
        self.0.iter()
    }

    pub fn get(&self, id: u64) -> Option<&VoxelAnimObject> {
        self.0.get(&id)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut VoxelAnimObject> + '_ {
        self.0.values_mut()
    }

    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut VoxelAnimObject> {
        self.0.get_mut(&id)
    }

    pub fn contains_key(&self, id: u64) -> bool {
        self.0.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn insert(&mut self, object: VoxelAnimObject) -> u64 {
        let id = object.stable_id;
        debug_assert_ne!(id, 0, "voxel anim requires an assigned stable id");
        self.0.insert(id, object);
        id
    }

    pub(crate) fn remove(&mut self, id: u64) -> Option<VoxelAnimObject> {
        self.0.remove(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn ids(&self) -> Vec<u64> {
        self.0.keys().copied().collect()
    }
}

impl crate::sim::world::Simulation {

    pub fn voxel_anims(&self) -> &VoxelAnimStore {
        &self.substrate.voxel_anims
    }
}

const LAUNCH_Z_OFFSET_LEPTONS: i32 = 10;

const INCLUSIVE_RANGE_BIAS: NativeF64Bits = NativeF64Bits::from_bits(0x3ff0_0000_0000_0000);

const DEBRIS_GRAVITY: NativeF64Bits = NativeF64Bits::from_bits(0x3ff6_6666_6000_0000);

pub fn spawn_debris_piece(
    stable_id: u64,
    native_unique_id: i32,
    type_id: VoxelAnimTypeId,
    voxel_anim_type: &VoxelAnimType,
    owner_house: Option<InternedId>,
    origin: IVec3,
    rng: &mut SimRng,
) -> Result<VoxelAnimObject, NativeX87Error> {
    if voxel_anim_type.is_meteor {
        let launch = crate::sim::bounce::meteor_launch(
            origin,
            voxel_anim_type.duration,
            voxel_anim_type.min_z_vel,
            voxel_anim_type.max_xy_vel,
            rng,
        )?;
        let spin = spin_angle(voxel_anim_type, rng.next_u32())?;
        let bounce = BounceState::init(
            launch.start,
            voxel_anim_type.elasticity,
            DEBRIS_GRAVITY,
            NativeF64Bits::POSITIVE_ZERO,
            launch.velocity,
            spin,
            rng,
        )?;
        return Ok(VoxelAnimObject {
            stable_id,
            native_unique_id,
            type_id,
            duration: launch.duration,
            marked_for_deletion: false,
            owner_house,
            location: launch.start.to_array(),
            lifecycle: ObjectLifecycle::default(),
            bounce,
            attached_system: None,
            in_logic_vector: false,
        });
    }

    let start = IVec3::new(
        origin.x,
        origin.y,
        origin.z.wrapping_add(LAUNCH_Z_OFFSET_LEPTONS),
    );

    let angular_draw = rng.next_u32();
    let z_draw = rng.next_u32();
    let y_draw = rng.next_u32();
    let x_draw = rng.next_u32();

    let max_xy = X87Chop53::load_f64(voxel_anim_type.max_xy_vel)?;
    let xy_divisor = X87Chop53::ftol_i64(X87Chop53::add(max_xy, max_xy))? as i32;
    let bias = X87Chop53::load_f64(INCLUSIVE_RANGE_BIAS)?;

    let velocity_y = X87Chop53::store_f32(X87Chop53::sub(
        X87Chop53::load_i32(abs_before_modulo(y_draw, xy_divisor)),
        X87Chop53::load_f64(voxel_anim_type.max_xy_vel)?,
    ))?;
    let z_divisor = X87Chop53::ftol_i64(X87Chop53::add(
        X87Chop53::sub(
            X87Chop53::load_f64(voxel_anim_type.max_z_vel)?,
            X87Chop53::load_f64(voxel_anim_type.min_z_vel)?,
        ),
        bias,
    ))? as i32;
    let velocity_z = X87Chop53::store_f32(X87Chop53::add(
        X87Chop53::load_i32(abs_before_modulo(z_draw, z_divisor)),
        X87Chop53::load_f64(voxel_anim_type.min_z_vel)?,
    ))?;
    let velocity_x = X87Chop53::store_f32(X87Chop53::sub(
        X87Chop53::load_i32(abs_before_modulo(x_draw, xy_divisor)),
        X87Chop53::load_f64(voxel_anim_type.max_xy_vel)?,
    ))?;
    let rotation_angle_per_tick = spin_angle(voxel_anim_type, angular_draw)?;

    let bounce = BounceState::init(
        start,
        voxel_anim_type.elasticity,
        DEBRIS_GRAVITY,
        NativeF64Bits::POSITIVE_ZERO,
        [velocity_x, velocity_y, velocity_z],
        rotation_angle_per_tick,
        rng,
    )?;

    Ok(VoxelAnimObject {
        stable_id,
        native_unique_id,
        type_id,
        duration: voxel_anim_type.duration,
        marked_for_deletion: false,
        owner_house,
        location: origin.to_array(),
        lifecycle: ObjectLifecycle::default(),
        bounce,
        attached_system: None,
        in_logic_vector: false,
    })
}

fn spin_angle(voxel_anim_type: &VoxelAnimType, draw: u32) -> Result<NativeF64Bits, NativeX87Error> {
    let divisor = X87Chop53::ftol_i64(X87Chop53::add(
        X87Chop53::sub(
            X87Chop53::load_f64(voxel_anim_type.max_angular_velocity)?,
            X87Chop53::load_f64(voxel_anim_type.min_angular_velocity)?,
        ),
        X87Chop53::load_f64(INCLUSIVE_RANGE_BIAS)?,
    ))? as i32;
    X87Chop53::store_f64(X87Chop53::add(
        X87Chop53::load_i32(abs_before_modulo(draw, divisor)),
        X87Chop53::load_f64(voxel_anim_type.min_angular_velocity)?,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShpDebrisSource {

    TypeDebrisAnims,

    RulesMetallicDebris,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VoxelDebrisSpawn {

    pub object: VoxelAnimObject,

    pub attached_system: Option<(ParticleSystemTypeId, IVec3)>,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShpDebrisSpawn {

    pub index: usize,
    pub source: ShpDebrisSource,
}

pub trait ShpDebrisHost {
    fn rng(&mut self) -> &mut SimRng;
    fn construct_anim(
        &mut self,
        source: ShpDebrisSource,
        index: usize,
    ) -> Result<(), NativeX87Error>;
}

pub trait VoxelDebrisHost: ShpDebrisHost {
    fn voxel_origin(&self) -> IVec3;
    fn construct_voxel(
        &mut self,
        type_id: VoxelAnimTypeId,
        owner_house: Option<InternedId>,
        origin: IVec3,
    ) -> Result<(), NativeX87Error>;
}

pub(crate) fn debris_budget(minimum: i32, maximum: i32, rng: &mut SimRng) -> i32 {
    if maximum <= 0 {
        return 0;
    }
    rng.next_range_i32_inclusive(minimum, maximum - 1)
}

pub(crate) fn throw_shp_debris(
    pieces: i32,
    source: ShpDebrisSource,
    list_count: usize,
    host: &mut impl ShpDebrisHost,
) -> Result<(), NativeX87Error> {
    for _ in 0..pieces.max(0) {
        let index = host
            .rng()
            .next_range_i32_inclusive(0, list_count as i32 - 1) as usize;
        host.construct_anim(source, index)?;
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeathDebris {
    pub voxels: Vec<VoxelDebrisSpawn>,
    pub anims: Vec<ShpDebrisSpawn>,
}

#[cfg(any(test, feature = "test-support"))]
impl DeathDebris {
    pub fn is_empty(&self) -> bool {
        self.voxels.is_empty() && self.anims.is_empty()
    }
}

pub struct DebrisTypeData<'a> {

    pub max_debris: i32,

    pub min_debris: i32,

    pub debris_types: &'a [Option<VoxelAnimTypeId>],

    pub debris_maximums: &'a [i32],

    pub debris_anim_count: usize,

    pub metallic_debris_count: usize,
}

const DEBRIS_LOOP_ITERATION_CEILING: u32 = 4096;

pub(crate) fn throw_typed_debris(
    mut budget: i32,
    types: &[Option<VoxelAnimTypeId>],
    maximums: &[i32],
    owner_house: Option<InternedId>,
    host: &mut impl VoxelDebrisHost,
) -> Result<i32, NativeX87Error> {
    if !types.is_empty() && budget > 0 {
        let mut well_formed = true;
        let mut can_drain = false;
        for (index, entry) in types.iter().enumerate() {
            well_formed &= entry.is_some();
            match maximums.get(index).copied() {
                Some(maximum) if (0..i32::MAX).contains(&maximum) => {
                    can_drain |= maximum > 0;
                }
                _ => well_formed = false,
            }
        }
        let bounded_recovery = !well_formed || !can_drain;
        let mut index = 0usize;
        let mut iterations = 0u32;
        loop {

            let maximum = maximums.get(index).copied().unwrap_or(0);

            let divisor = maximum.saturating_add(1).max(1);
            let mut count = abs_before_modulo(host.rng().next_u32(), divisor);
            if count >= budget {
                count = budget;
            }
            if count > 0
                && let Some(type_id) = types[index]
            {
                for _ in 0..count {
                    let origin = host.voxel_origin();
                    host.construct_voxel(type_id, owner_house, origin)?;
                }
            }
            budget = budget.wrapping_sub(count);
            index += 1;
            if index >= types.len() {
                index = 0;
            }
            if budget <= 0 {
                break;
            }
            if bounded_recovery {
                iterations += 1;
                if iterations >= DEBRIS_LOOP_ITERATION_CEILING {
                    break;
                }
            }
        }
    }

    Ok(budget)
}

pub fn throw_death_debris(
    data: &DebrisTypeData<'_>,
    owner_house: Option<InternedId>,
    host: &mut impl VoxelDebrisHost,
) -> Result<(), NativeX87Error> {

    let mut budget = debris_budget(data.min_debris, data.max_debris, host.rng());

    budget = throw_typed_debris(
        budget,
        data.debris_types,
        data.debris_maximums,
        owner_house,
        host,
    )?;

    if data.debris_anim_count > 0 {
        throw_shp_debris(
            budget,
            ShpDebrisSource::TypeDebrisAnims,
            data.debris_anim_count,
            host,
        )?;
    } else if data.debris_types.is_empty() {

        throw_shp_debris(
            budget,
            ShpDebrisSource::RulesMetallicDebris,
            data.metallic_debris_count,
            host,
        )?;
    }

    Ok(())
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;
    use crate::rules::voxel_anim_type::VoxelAnimType;
    use crate::sim::bounce::{BounceOutcome, BounceTerrain};
    use crate::sim::rng::SimRng;

    fn tire() -> VoxelAnimType {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[TIRE]\nElasticity=0.8\nMinAngularVelocity=12.0\nMaxAngularVelocity=24.0\n\
             MinZVel=28.0\nMaxZVel=32.0\nMaxXYVel=10.0\nDuration=150\n",
        );
        VoxelAnimType::from_ini_section("TIRE", ini.section("TIRE").unwrap())
    }

    fn data<'a>(
        max_debris: i32,
        min_debris: i32,
        debris_types: &'a [Option<VoxelAnimTypeId>],
        debris_maximums: &'a [i32],
        debris_anim_count: usize,
        metallic_debris_count: usize,
    ) -> DebrisTypeData<'a> {
        DebrisTypeData {
            max_debris,
            min_debris,
            debris_types,
            debris_maximums,
            debris_anim_count,
            metallic_debris_count,
        }
    }

    #[test]
    fn native_identity_changes_world_hash_without_advancing_the_cursor() {
        let mut sim = crate::sim::world::Simulation::new();
        let mut deferred = Vec::new();
        crate::sim::world::emit_debris_voxel(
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
            VoxelAnimTypeId(0),
            &tire(),
            None,
            IVec3::new(1280, 2560, 0),
            true,
            &mut deferred,
            &crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .expect("in domain");
        assert!(deferred.is_empty());
        let id = *sim.voxel_anims().iter().next().unwrap().0;
        let original_id = sim.voxel_anims().get(id).unwrap().native_unique_id();
        let cursor =
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref());
        let before = sim.state_hash();
        sim.substrate
            .voxel_anims
            .get_mut(id)
            .unwrap()
            .native_unique_id = 99;
        assert_eq!(
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref()),
            cursor
        );
        assert_ne!(sim.state_hash(), before);
        sim.substrate
            .voxel_anims
            .get_mut(id)
            .unwrap()
            .native_unique_id = original_id;
        assert_eq!(
            crate::sim::native_identity::native_identity_cursor(sim.native_unique_ids.as_ref()),
            cursor
        );
        assert_eq!(sim.state_hash(), before);
    }

    struct NumericDebrisHost<'a> {
        rng: &'a mut SimRng,
        voxel_type: VoxelAnimType,
        receipt: DeathDebris,
        next_id: u64,
    }

    impl ShpDebrisHost for NumericDebrisHost<'_> {
        fn rng(&mut self) -> &mut SimRng {
            self.rng
        }
        fn construct_anim(
            &mut self,
            source: ShpDebrisSource,
            index: usize,
        ) -> Result<(), NativeX87Error> {
            self.receipt.anims.push(ShpDebrisSpawn { index, source });
            Ok(())
        }
    }

    impl VoxelDebrisHost for NumericDebrisHost<'_> {
        fn voxel_origin(&self) -> IVec3 {
            IVec3::new(1280, 2560, 0)
        }
        fn construct_voxel(
            &mut self,
            type_id: VoxelAnimTypeId,
            owner_house: Option<InternedId>,
            origin: IVec3,
        ) -> Result<(), NativeX87Error> {
            self.next_id += 1;

            let object = spawn_debris_piece(
                self.next_id,
                self.next_id as i32,
                type_id,
                &self.voxel_type,
                owner_house,
                origin,
                self.rng,
            )?;
            self.receipt.voxels.push(VoxelDebrisSpawn {
                object,
                attached_system: None,
            });
            Ok(())
        }
    }

    fn throw(input: &DebrisTypeData<'_>, rng: &mut SimRng) -> DeathDebris {
        let mut host = NumericDebrisHost {
            rng,
            voxel_type: tire(),
            receipt: DeathDebris::default(),
            next_id: 0,
        };
        throw_death_debris(input, None, &mut host)
            .expect("the debris block stays inside the verified x87 domain");
        host.receipt
    }

    #[test]
    fn gsi_05_14_no_debris_without_a_positive_maxdebris_and_no_draw_taken() {

        let types = [Some(VoxelAnimTypeId(0))];
        let input = data(0, 0, &types, &[3], 6, 20);
        let mut rng = SimRng::new(11);
        assert!(throw(&input, &mut rng).is_empty());
        assert_eq!(rng.logical_view(), SimRng::new(11).logical_view());
    }

    #[test]
    fn gsi_05_14_an_empty_metallic_debris_list_still_spends_the_budget_in_draws() {

        let input = data(5, 4, &[], &[], 0, 0);
        let mut rng = SimRng::new(5);
        let thrown = throw(&input, &mut rng);
        assert!(
            thrown.voxels.is_empty(),
            "no DebrisTypes= means no voxel pieces"
        );

        let mut expected = SimRng::new(5);
        for _ in 0..4 {
            let _ = expected.next_range_i32_inclusive(0, -1);
        }
        assert_eq!(
            rng.logical_view(),
            expected.logical_view(),
            "an empty MetallicDebris list must still spend the budget in draws"
        );
        assert_eq!(thrown.anims.len(), 4);
        assert!(
            thrown
                .anims
                .iter()
                .all(|row| row.source == ShpDebrisSource::RulesMetallicDebris)
        );
    }

    #[test]
    fn gsi_05_14_the_voxel_budget_drains_and_the_type_index_wraps() {

        let types = [Some(VoxelAnimTypeId(0)), Some(VoxelAnimTypeId(0))];
        for seed in 0..64u64 {
            let input = data(7, 6, &types, &[5, 5], 0, 20);
            let mut rng = SimRng::new(seed);
            let thrown = throw(&input, &mut rng);
            assert_eq!(
                thrown.voxels.len(),
                6,
                "seed {seed}: the pool drains to exactly the budget"
            );
            assert!(
                thrown.anims.is_empty(),
                "a type that lists DebrisTypes= spends the whole budget and never reaches the SHP arms"
            );
        }
    }

    #[test]
    fn gsi_05_14_each_voxel_piece_costs_exactly_seven_draws() {

        let types = [Some(VoxelAnimTypeId(0))];
        let input = data(4, 3, &types, &[9], 0, 20);
        let mut rng = SimRng::new(2024);
        let thrown = throw(&input, &mut rng);
        assert_eq!(thrown.voxels.len(), 3);

        let mut expected = SimRng::new(2024);
        let mut spawned = 0;
        while spawned < 3 {
            let count = (expected.next_raw_abs_modulo(10) as i32).min(3 - spawned);
            for _ in 0..count {
                for _ in 0..4 {
                    expected.next_u32();
                }
                for _ in 0..3 {
                    expected.next_range_u32_inclusive(0, (0xFFFF - -0xFFFF) as u32);
                }
            }
            spawned += count;
        }
        assert_eq!(rng.logical_view(), expected.logical_view());
    }

    #[test]
    fn gsi_05_14_debris_anims_win_over_the_rules_metallic_list() {

        let input = data(9, 7, &[], &[], 6, 20);
        let mut rng = SimRng::new(31);
        let thrown = throw(&input, &mut rng);
        assert!(!thrown.anims.is_empty());
        assert!(
            thrown
                .anims
                .iter()
                .all(|row| row.source == ShpDebrisSource::TypeDebrisAnims && row.index < 6)
        );
    }

    #[test]
    fn gsi_05_14_a_type_with_debris_anims_but_debris_types_throws_no_shp() {

        let types = [Some(VoxelAnimTypeId(0))];
        let input = data(6, 5, &types, &[4], 6, 20);
        let mut rng = SimRng::new(77);
        let thrown = throw(&input, &mut rng);
        assert_eq!(thrown.voxels.len(), 5);
        assert!(thrown.anims.is_empty());
    }

    #[test]
    fn gsi_05_14_launch_velocity_pairs_each_draw_with_the_axis_native_pairs() {

        let voxel_type = tire();
        let mut rng = SimRng::new(9);
        let mut expected = SimRng::new(9);
        let (d1, d2, d3, d4) = (
            expected.next_u32(),
            expected.next_u32(),
            expected.next_u32(),
            expected.next_u32(),
        );
        let piece = spawn_debris_piece(
            7,
            0,
            VoxelAnimTypeId(0),
            &voxel_type,
            None,
            IVec3::new(0, 0, 0),
            &mut rng,
        )
        .expect("in domain");
        let velocity = piece.bounce.velocity_f32();

        assert_eq!(velocity[0], ((d4 as i32) % 20).abs() as f32 - 10.0);
        assert_eq!(velocity[1], ((d3 as i32) % 20).abs() as f32 - 10.0);
        assert_eq!(velocity[2], ((d2 as i32) % 5).abs() as f32 + 28.0);

        let _ = d1;
        let at_min = BounceState::init(
            IVec3::new(0, 0, LAUNCH_Z_OFFSET_LEPTONS),
            voxel_type.elasticity,
            DEBRIS_GRAVITY,
            NativeF64Bits::POSITIVE_ZERO,
            piece.bounce.velocity(),
            voxel_type.min_angular_velocity,
            &mut expected,
        )
        .expect("in domain");
        assert_eq!(piece.bounce, at_min);
        assert_eq!(rng.logical_view(), expected.logical_view());
        assert_eq!(piece.duration, 150);
        assert_eq!(piece.stable_id, 7);
    }

    #[test]
    fn gsi_05_14_the_launch_point_is_ten_leptons_above_the_wreck() {

        let mut rng = SimRng::new(4);
        let piece = spawn_debris_piece(
            1,
            0,
            VoxelAnimTypeId(0),
            &tire(),
            None,
            IVec3::new(1280, 2560, 96),
            &mut rng,
        )
        .expect("in domain");

        assert_eq!(piece.world_coord(), IVec3::new(1280, 2560, 96));
        assert_eq!(
            piece.bounce().position_leptons(),
            IVec3::new(1280, 2560, 106)
        );
    }

    struct FlatGround;

    impl BounceTerrain for FlatGround {
        type Cell = IVec3;
        fn select_cell(&self, coord: IVec3) -> IVec3 {
            coord
        }
        fn ground_height_leptons(&self, _coord: IVec3) -> i32 {
            0
        }
        fn selected_is_bridge(&self, _coord: &IVec3) -> bool {
            false
        }
        fn cell_height_level(&self, _coord: IVec3) -> i32 {
            0
        }
        fn ramp(&self, _coord: IVec3) -> u8 {
            0
        }
        fn cliff_face_direction(&self, _coord: IVec3, _previous: IVec3) -> Option<u8> {
            None
        }
        fn has_bounce_surface(&self, _coord: &IVec3) -> bool {
            false
        }
        fn is_water(&self, _coord: IVec3) -> bool {
            false
        }
    }

    #[test]
    fn gsi_05_14_a_tire_flies_bounces_and_comes_to_rest_inside_its_duration() {

        let mut rng = SimRng::new(1234);
        let piece = spawn_debris_piece(
            1,
            0,
            VoxelAnimTypeId(0),
            &tire(),
            None,
            IVec3::new(1280, 2560, 0),
            &mut rng,
        )
        .expect("in domain");
        let ground = FlatGround;
        let mut body = piece.bounce();
        let mut peak = body.position_leptons().z;
        let mut bounces = 0;
        let mut ticks_alive = 0;
        for _ in 0..150 {
            ticks_alive += 1;
            match body.update(&ground).expect("in domain") {
                BounceOutcome::Falling => {}
                BounceOutcome::Bounced => bounces += 1,
                BounceOutcome::Stopped => break,
            }
            peak = peak.max(body.position_leptons().z);
        }
        assert!(peak > 100, "the tire should climb, peaked at {peak}");
        assert!(
            bounces > 0,
            "the tire should settle rather than fly forever"
        );
        assert!(
            ticks_alive < 150,
            "it settled after {ticks_alive} ticks, inside its Duration"
        );
    }

    #[test]
    fn gsi_05_14_a_marked_piece_deletes_before_the_duration_decrement() {

        let mut rng = SimRng::new(3);
        let mut piece = spawn_debris_piece(
            1,
            0,
            VoxelAnimTypeId(0),
            &tire(),
            None,
            IVec3::ZERO,
            &mut rng,
        )
        .expect("in domain");
        piece.marked_for_deletion = true;
        assert_eq!(piece.begin_ai_visit(), VoxelAnimAiStep::Delete);
        assert_eq!(piece.duration, 150, "the decrement sits below the gate");
    }
}
