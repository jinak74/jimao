use glam::IVec3;
use thiserror::Error;

use super::{Particle, ParticleSystem};
use crate::rules::particle_type::ParticleType;
use crate::rules::ruleset::RuleSet;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::rng::SimRng;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::particle_rng;
use crate::sim::world::unlimbo_particle_alpha_shape;
use crate::util::native_random::RANDOM_RANGED_UNIT_SCALE;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, NativeX87Error, X87Chop53, X87Ordering, X87Value, sqrt_approx_f32,
};

const MAX_RANDOM_RANGED_SAMPLE: u32 = 0x7fff_fffe;

const FACING_STEP_DOWN_THRESHOLD: NativeF64Bits = NativeF64Bits::from_bits(0x3fd3_3333_3333_3333);

const FACING_STEP_UP_THRESHOLD: NativeF64Bits = NativeF64Bits::from_bits(0x3fe3_3333_3333_3333);

const FACING_MIN: i32 = 0x11;

const FACING_MAX: i32 = 0x29;

const FACING_STEP: i32 = 3;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum SparkSpawnError {
    #[error("spark spawn x87 evaluation failed: {0}")]
    X87(#[from] NativeX87Error),
    #[error(transparent)]
    World(#[from] super::spark_world::SparkWorldError),
}

pub(super) fn spark_spawn_pass(
    sys: &mut ParticleSystem,
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    combat_light_requests: &mut FrameChannel<crate::sim::combat::CombatLightRequest>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
) -> Result<(), SparkSpawnError> {
    if sys.spark_spawn_frames <= 0 {
        return Ok(());
    }

    let pst = rules.particle_system_type(sys.type_id);
    let particle_cap = pst.particle_cap;
    let holds_what = pst.holds_what;
    let spawn_spark_percentage = pst.spawn_spark_percentage;
    let spawn_direction = pst.spawn_direction;
    let system_coords = sys.coords;

    let bursts = if sys.spark_spawn_frames == 1 {
        true
    } else {
        let scaled = scaled_unit_draw(particle_rng(&mut substrate.particle_systems, &mut *rng))?;
        matches!(
            X87Chop53::compare(scaled, X87Chop53::load_f64(spawn_spark_percentage)?),
            X87Ordering::Less | X87Ordering::Equal
        )
    };

    if bursts {

        let half = particle_cap / 2;
        let burst = if half == 0 {
            0
        } else if half < 0 {
            particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32();
            0
        } else {

            crate::sim::rng::abs_before_modulo(
                particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32(),
                half,
            ) + half
        };

        if let Some(particle_type_id) = holds_what {
            let particle_type = rules.particle_type(particle_type_id);

            for _ in 0..3 {
                particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32();
            }

            for _ in 0..burst {

                let particle = construct_spark_particle(
                    substrate,
                    rng,
                    native_unique_ids_slot,
                    terrain,
                    alpha_shapes,
                    rules,
                    particle_type_id,
                    system_coords,
                )?;
                sys.particles.push(particle);
                let particle = sys
                    .particles
                    .last_mut()
                    .expect("the particle was just pushed");

                let velocity_x = signed_modulo(
                    particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32() as i32,
                    particle_type.x_velocity,
                );
                let velocity_y = signed_modulo(
                    particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32() as i32,
                    particle_type.y_velocity,
                );

                let velocity_z = crate::sim::rng::abs_before_modulo(
                    particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32(),
                    particle_type.z_velocity_range,
                )
                .wrapping_add(particle_type.min_z_velocity);

                let mut vx = X87Chop53::store_f32(X87Chop53::load_i32(velocity_x))?;
                let mut vy = X87Chop53::store_f32(X87Chop53::load_i32(velocity_y))?;
                let mut vz = X87Chop53::store_f32(X87Chop53::load_i32(velocity_z))?;

                let original_magnitude = magnitude(vx, vy, vz)?;

                vx = add_f32(vx, spawn_direction[0])?;
                vy = add_f32(vy, spawn_direction[1])?;
                vz = add_f32(vz, spawn_direction[2])?;

                let renormalise_by = magnitude(vx, vy, vz)?;
                if X87Chop53::compare(
                    X87Chop53::load_f32(renormalise_by)?,
                    X87Chop53::load_f64(NativeF64Bits::POSITIVE_ZERO)?,
                ) != X87Ordering::Equal
                {
                    let divisor = X87Chop53::load_f32(renormalise_by)?;
                    vx = X87Chop53::store_f32(X87Chop53::div(X87Chop53::load_f32(vx)?, divisor)?)?;
                    vy = X87Chop53::store_f32(X87Chop53::div(X87Chop53::load_f32(vy)?, divisor)?)?;
                    vz = X87Chop53::store_f32(X87Chop53::div(X87Chop53::load_f32(vz)?, divisor)?)?;
                }
                let scale = X87Chop53::load_f32(original_magnitude)?;
                vx = X87Chop53::store_f32(X87Chop53::mul(scale, X87Chop53::load_f32(vx)?))?;
                vy = X87Chop53::store_f32(X87Chop53::mul(scale, X87Chop53::load_f32(vy)?))?;
                vz = X87Chop53::store_f32(X87Chop53::mul(scale, X87Chop53::load_f32(vz)?))?;

                particle.direction = [vx, vy, vz];
            }
        }

        if sys.spark_spawn_frames == pst.spark_spawn_frames as i32
            && pst.light_size > 0
            && !pst.one_frame_light
        {
            combat_light_requests.emit(crate::sim::combat::CombatLightRequest::Spark {
                coord: crate::sim::projectile::ProjectileCoord::new(
                    sys.coords.x,
                    sys.coords.y,
                    sys.coords.z,
                ),
                base_size: pst.light_size,
            });
        }
    }

    sys.spark_spawn_frames = sys.spark_spawn_frames.wrapping_sub(1);
    if sys.spark_spawn_frames <= 0 {
        sys.done_spawning = true;
    }

    let facing_sample = scaled_unit_draw(particle_rng(&mut substrate.particle_systems, &mut *rng))?;
    let facing = i32::from(sys.facing);
    let stepped = if X87Chop53::compare(
        facing_sample,
        X87Chop53::load_f64(FACING_STEP_DOWN_THRESHOLD)?,
    ) == X87Ordering::Less
    {
        Some((facing - FACING_STEP).max(FACING_MIN))
    } else if X87Chop53::compare(
        facing_sample,
        X87Chop53::load_f64(FACING_STEP_UP_THRESHOLD)?,
    ) == X87Ordering::Less
    {
        Some((facing + FACING_STEP).min(FACING_MAX))
    } else {

        None
    };
    if let Some(next) = stepped {
        sys.facing = next as u8;
    }

    Ok(())
}

fn construct_spark_particle(
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    particle_type_id: crate::rules::particle_type::ParticleTypeId,
    system_coords: IVec3,
) -> Result<Particle, SparkSpawnError> {
    construct_spark_particle_with_ground(
        substrate,
        rng,
        native_unique_ids_slot,
        resolved_terrain,
        alpha_shapes,
        rules,
        particle_type_id,
        system_coords,
        |terrain, x, y| {
            Ok(super::spark_world::constructor_ground_height(
                terrain, x, y,
            )?)
        },
    )
}

fn construct_spark_particle_with_ground<F>(
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    particle_type_id: crate::rules::particle_type::ParticleTypeId,
    system_coords: IVec3,
    mut ground_height: F,
) -> Result<Particle, SparkSpawnError>
where
    F: FnMut(
        Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        i32,
        i32,
    ) -> Result<Option<i32>, SparkSpawnError>,
{

    let particle = Particle::new_with_ground(
        particle_type_id,
        system_coords,
        system_coords,
        rules.particle_type(particle_type_id),
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        &mut ground_height,
    )?;

    Simulation::reveal_particle(&mut *substrate, particle.stable_id());
    unlimbo_particle_alpha_shape(&mut *alpha_shapes, &particle, rules);
    Ok(particle)
}

pub(super) fn constructor_start_color(
    particle_systems: &mut ParticleSystemStore,
    rng: &mut SimRng,
    particle_type: &ParticleType,
) -> Result<[u8; 3], NativeX87Error> {
    if particle_type.color_list.is_empty() {
        return Ok([0, 0, 0]);
    }
    if particle_type.start_color_1 == [0, 0, 0] && particle_type.start_color_2 == [0, 0, 0] {
        return Ok(particle_type.color_list[0]);
    }
    let sample =
        particle_rng(particle_systems, rng).next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);

    let fraction = X87Chop53::store_f32(X87Chop53::mul(
        X87Chop53::load_i32(sample as i32),
        X87Chop53::load_f64(RANDOM_RANGED_UNIT_SCALE)?,
    ))?;
    crate::util::native_color::interpolate_rgb8(
        particle_type.start_color_1,
        particle_type.start_color_2,
        fraction,
    )
}

pub(super) fn magnitude(
    x: NativeF32Bits,
    y: NativeF32Bits,
    z: NativeF32Bits,
) -> Result<NativeF32Bits, NativeX87Error> {
    let x = X87Chop53::load_f32(x)?;
    let y = X87Chop53::load_f32(y)?;
    let z = X87Chop53::load_f32(z)?;
    let sum = X87Chop53::add(
        X87Chop53::add(X87Chop53::mul(x, x), X87Chop53::mul(y, y)),
        X87Chop53::mul(z, z),
    );
    sqrt_approx_f32(sum)
}

fn add_f32(value: NativeF32Bits, addend: NativeF32Bits) -> Result<NativeF32Bits, SparkSpawnError> {
    Ok(X87Chop53::store_f32(X87Chop53::add(
        X87Chop53::load_f32(addend)?,
        X87Chop53::load_f32(value)?,
    ))?)
}

fn scaled_unit_draw(rng: &mut SimRng) -> Result<X87Value, SparkSpawnError> {
    let sample = rng.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
    Ok(X87Chop53::mul(
        X87Chop53::load_i32(sample as i32),
        X87Chop53::load_f64(RANDOM_RANGED_UNIT_SCALE)?,
    ))
}

fn signed_modulo(raw: i32, divisor: i32) -> i32 {
    if divisor == 0 { 0 } else { raw % divisor }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::super::floor_constructor_coords_with;
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::particle_system_type::ParticleSystemTypeId;
    use crate::sim::rng::SimRng;

    fn spark_rules(spawn_frames: u32, cap: i32, percentage: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\nFixtureOnly=1\n\
             [ParticleSystems]\n1=SparkSys\n\
             [SparkSys]\nBehavesLike=Spark\nHoldsWhat=Spark\n\
             ParticleCap={cap}\nSparkSpawnFrames={spawn_frames}\n\
             SpawnSparkPercentage={percentage}\nLifetime=200\n\
             [Particles]\n1=Spark\n\
             [Spark]\nBehavesLike=Spark\nMaxEC=500\n\
             XVelocity=10\nYVelocity=10\nMinZVelocity=40\nZVelocityRange=15\n\
             ColorList=(255,255,255),(200,200,80),(200,10,10),(0,0,0)\nColorSpeed=.13\n"
        ));
        RuleSet::from_ini(&ini).expect("Spark rules parse")
    }

    fn spark_system(spawn_frames: i32) -> ParticleSystem {
        let mut system =
            ParticleSystem::test_fixture(1, ParticleSystemTypeId(0), IVec3::new(2048, 2048, 0));
        system.lifetime = 200;
        system.spark_spawn_frames = spawn_frames;
        system
    }

    #[test]
    fn gsi_04_03_particle_constructor_clamps_at_or_below_level_two_104_floor() {
        let rules = spark_rules(1, 2, "1");
        let particle_type_id = crate::rules::particle_type::ParticleTypeId(0);
        let mut cell = super::super::spark_world::tests::terrain_cell(0, 0);
        cell.level = 2;
        let mut sim = super::super::spark_world::tests::one_cell_sim(cell);

        for (input_z, expected_z) in [(207, 208), (208, 208), (209, 209)] {
            let particle = construct_spark_particle(
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                sim.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                &rules,
                particle_type_id,
                IVec3::new(128, 128, input_z),
            )
            .expect("finite stock-shaped Spark construction");
            assert_eq!(particle.coords.z, expected_z, "input Z {input_z}");
        }
    }

    #[test]
    fn gsi_04_03_constructor_ground_query_is_conditional_and_repeated() {
        let mut calls = Vec::new();
        let mut samples = [Some(104), Some(208)].into_iter();
        let floored = floor_constructor_coords_with(IVec3::new(7, 9, 100), |x, y| {
            calls.push((x, y));
            Ok::<_, ()>(samples.next().unwrap())
        })
        .unwrap();
        assert_eq!(calls, vec![(7, 9), (7, 9)]);
        assert_eq!(
            floored.z, 208,
            "the conditional second lookup owns the assigned floor"
        );

        calls.clear();
        let untouched = floor_constructor_coords_with(IVec3::new(7, 9, 105), |x, y| {
            calls.push((x, y));
            Ok::<_, ()>(Some(104))
        })
        .unwrap();
        assert_eq!(calls, vec![(7, 9)]);
        assert_eq!(untouched.z, 105);
    }

    #[test]
    fn gsi_04_03_constructor_takes_the_second_ground_lookup_and_draws_lifetime_and_color() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nFixtureOnly=1\n\
             [Particles]\n1=Spark\n\
             [Spark]\nBehavesLike=Spark\nMaxEC=500\n\
             ColorList=255,255,255,0,0,0\n\
             StartColor1=255,128,0\nStartColor2=128,64,32\n",
        ))
        .unwrap();
        let particle_type_id = crate::rules::particle_type::ParticleTypeId(0);
        let particle_type = rules.particle_type(particle_type_id).clone();
        assert_eq!(particle_type.color_list.len(), 2);
        assert_ne!(particle_type.start_color_1, [0, 0, 0]);
        let mut sim = Simulation::with_seed(900);
        let mut expected = SimRng::new(900);
        expected.next_raw_abs_modulo(particle_type.max_ec as u32);
        let mut ground_calls = 0;

        let particle = construct_spark_particle_with_ground(
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
            particle_type_id,
            IVec3::new(7, 9, 100),
            |_, x, y| {
                ground_calls += 1;
                assert_eq!((x, y), (7, 9));
                Ok(Some(if ground_calls == 1 { 104 } else { 208 }))
            },
        )
        .unwrap();

        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        assert_eq!(ground_calls, 2);
        assert_eq!(particle.coords.z, 208);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected.logical_view()
        );
    }

    #[test]
    fn gsi_04_03_constructor_miss_uses_dummy_nonzero_slope_off_center() {
        let rules = spark_rules(1, 2, "1");
        let particle_type_id = crate::rules::particle_type::ParticleTypeId(0);
        let mut sim = super::super::spark_world::tests::one_cell_sim(
            super::super::spark_world::tests::terrain_cell(0, 0),
        );
        let terrain = sim.resolved_terrain.as_ref().unwrap();
        terrain.test_set_dummy_cell_level_slope(2, 1);

        let particle = construct_spark_particle(
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
            particle_type_id,
            IVec3::new(320, 192, 0),
        )
        .unwrap();

        assert_eq!(
            particle.coords.z, 234,
            "level 2 plus slope 1 at local (64,192) uses the exact 104-lepton Cell domain"
        );
        assert_ne!(particle.coords.z, 208, "the nonzero slope must be observed");
        assert_eq!(
            sim.resolved_terrain
                .as_ref()
                .unwrap()
                .shared_cell_dummy()
                .snapshot()
                .coord,
            (1, 0)
        );
    }

    #[test]
    fn gsi_05_13_spawn_frames_one_bursts_and_takes_no_gate_draw() {

        let rules = spark_rules(1, 6, "1");
        let mut sim = Simulation::with_seed(4242);
        let mut sys = spark_system(1);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        let spawned = sys.particles.len();
        assert!(
            (3..=5).contains(&spawned),
            "cap 6 gives a burst of 3..=5, got {spawned}"
        );

        let mut expected = SimRng::new(4242);
        expected.next_u32();
        for _ in 0..3 {
            expected.next_u32();
        }
        for _ in 0..spawned {
            for _ in 0..4 {
                expected.next_u32();
            }
        }
        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected.logical_view()
        );

        assert_eq!(sys.spark_spawn_frames, 0);
        assert!(sys.done_spawning);
    }

    #[test]
    fn gsi_05_13_refused_burst_still_counts_down_and_walks_the_facing() {

        let rules = spark_rules(20, 15, "0");
        let mut sim = Simulation::with_seed(99);
        let mut sys = spark_system(20);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        assert!(sys.particles.is_empty(), "the gate refused the burst");
        assert_eq!(sys.spark_spawn_frames, 19, "the countdown still ran");
        assert!(!sys.done_spawning);

        let mut expected = SimRng::new(99);
        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected.logical_view(),
            "one gate draw and one facing draw, and nothing else"
        );
    }

    #[test]
    fn gsi_05_13_facing_walk_clamps_at_both_ends() {

        let rules = spark_rules(1, 2, "1");
        for seed in 0..40u64 {
            let mut sim = Simulation::with_seed(seed);
            let mut sys = spark_system(1);
            sys.facing = FACING_MIN as u8;
            spark_spawn_pass(
                &mut sys,
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.combat_light_requests,
                sim.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                &rules,
            )
            .expect("spark spawn");
            assert!(
                (FACING_MIN..=FACING_MAX).contains(&i32::from(sys.facing)),
                "facing left its range from the floor at seed {seed}"
            );

            let mut sim = Simulation::with_seed(seed);
            let mut sys = spark_system(1);
            sys.facing = FACING_MAX as u8;
            spark_spawn_pass(
                &mut sys,
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.combat_light_requests,
                sim.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                &rules,
            )
            .expect("spark spawn");
            assert!(
                (FACING_MIN..=FACING_MAX).contains(&i32::from(sys.facing)),
                "facing left its range from the ceiling at seed {seed}"
            );
        }
    }

    #[test]
    fn gsi_05_13_finished_system_spawns_nothing_and_consumes_no_draw() {

        let rules = spark_rules(1, 6, "1");
        let mut sim = Simulation::with_seed(5);
        let mut sys = spark_system(0);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        assert!(sys.particles.is_empty());
        assert_eq!(sys.facing, 0x1D, "no facing draw is taken");
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            SimRng::new(5).logical_view(),
            "a finished system consumes no RNG at all"
        );
    }

    #[test]
    fn a_negative_particle_cap_takes_the_burst_draw_and_spawns_nothing() {
        let rules = spark_rules(1, -4, "1");
        let mut sim = Simulation::with_seed(4242);
        let mut sys = spark_system(1);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        assert!(sys.particles.is_empty());
        let mut expected = SimRng::new(4242);
        for _ in 0..4 {
            expected.next_u32();
        }
        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected.logical_view()
        );
    }

    #[test]
    fn an_int_min_burst_draw_keeps_its_sign() {
        let rules = spark_rules(1, 6, "1");
        let mut sim = Simulation::with_seed(1);
        *sim.scenario_rng = SimRng::with_next_draws_for_test(&[0x8000_0000]);
        let mut sys = spark_system(1);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        assert_eq!(sys.particles.len(), 1);
    }

    #[test]
    fn gsi_05_13_burst_can_exceed_the_particle_cap_across_ticks() {

        let rules = spark_rules(20, 15, "1");
        let mut sim = Simulation::with_seed(31);
        let mut sys = spark_system(20);

        for _ in 0..5 {
            spark_spawn_pass(
                &mut sys,
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.combat_light_requests,
                sim.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                &rules,
            )
            .expect("spark spawn");
        }

        assert!(
            sys.particles.len() > 15,
            "five bursts of 7..=13 must pass ParticleCap=15, got {}",
            sys.particles.len()
        );
    }
}
