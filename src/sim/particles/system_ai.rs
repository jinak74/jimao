use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::particle_system_type::ParticleSystemBehavesLike;
use crate::rules::particle_type::{ParticleBehavesLike, ParticleType};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::particles::ParticleSystem;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use thiserror::Error;

use super::spark::{
    SparkCollisionFacts, SparkKernelError, SparkMotionStep, begin_particle_tick,
    finish_particle_tick, gravity_as_stored_f32,
};
use super::spark_world::{SparkCollisionWorld, SparkWorldError};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::particles::ParticleSystemStore;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::projectile::ProjectileStore;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::smudge_grid::SmudgeGrid;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::wave::WaveStore;
use crate::sim::world::ObjectSubstrate;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::logic_objects::retire_particle;
use crate::sim::world::particle_rng;
use crate::sim::world::particle_stream;

#[derive(Debug, Error)]
pub(crate) enum SparkSystemTickError {
    #[error(transparent)]
    Kernel(#[from] SparkKernelError),
    #[error(transparent)]
    World(#[from] SparkWorldError),
    #[error(transparent)]
    Railgun(#[from] super::railgun::RailgunParticleError),
}

pub(super) fn state_advance_due(p: &super::Particle, max_ec: i32, advance: u8) -> bool {
    let numerator = p
        .native_unique_id()
        .wrapping_add(max_ec)
        .wrapping_sub(i32::from(p.lifetime_remaining as u16));
    let divisor = (p.native_unique_id() & 1) + i32::from(advance as i8);
    numerator.checked_rem(divisor) == Some(0)
}

pub(super) fn retire_refused(p: &mut super::Particle, error: &dyn std::fmt::Display) {
    log::warn!(
        "particles: particle {} retired, its tick was refused: {error}",
        p.native_unique_id()
    );
    p.marked_for_deletion = true;
}

pub(super) fn finish_lifetime(p: &mut super::Particle) {
    p.lifetime_remaining = p.lifetime_remaining.wrapping_sub(1);
    if p.lifetime_remaining == 0 {
        p.marked_for_deletion = true;
    }
}

pub(super) fn tick_particle(
    p: &mut super::Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    source_house: Option<InternedId>,
    owner: Option<u64>,
) {
    if let Err(error) =
        tick_particle_with_query(p, sim, rules, source_house, owner, |sim, rules, motion| {
            SparkCollisionWorld::new(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                rules,
            )?
            .query(motion)
        })
    {
        retire_refused(p, &error);
    }
}

fn tick_particle_with_query<F>(
    p: &mut super::Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    source_house: Option<InternedId>,
    owner: Option<u64>,
    mut query: F,
) -> Result<(), SparkSystemTickError>
where
    F: FnMut(
        &Simulation,
        &RuleSet,
        SparkMotionStep,
    ) -> Result<SparkCollisionFacts, SparkWorldError>,
{
    let pt = rules.particle_type(p.type_id);
    match pt.behaves_like {

        ParticleBehavesLike::Unknown => {}
        ParticleBehavesLike::Smoke => {

            let frame = sim.session.binary_frame();
            tick_smoke_particle(
                p,
                pt,
                frame,
                particle_stream(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            );
            return Ok(());
        }

        ParticleBehavesLike::Gas => super::gas::tick_particle(
            p,
            sim,
            rules,
            source_house,
            owner,
            crate::sim::world::UninitContext::new(rules),
        )?,
        ParticleBehavesLike::Fire => super::fire::tick_particle(
            p,
            sim,
            rules,
            owner,
            &mut super::fire::LiveFire(crate::sim::world::UninitContext::new(rules)),
        ),
        ParticleBehavesLike::Spark => {
            let motion = begin_particle_tick(p, gravity_as_stored_f32(rules.general.gravity)?)?;
            let collision = query(sim, rules, motion)?;
            finish_particle_tick(
                p,
                motion,
                collision,
                pt.color_speed,
                pt.color_list.len(),
                particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            )?;
            return Ok(());
        }
        ParticleBehavesLike::Railgun => {

            super::railgun::tick_particle(
                p,
                pt,
                particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            )?;
        }

        ParticleBehavesLike::Web => {
            super::web::tick_particle(
                p,
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &mut sim.interner,
                &sim.terrain_objects,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::empty());
        }
    }
    finish_lifetime(p);
    Ok(())
}

pub(super) fn tick_smoke_particle(
    p: &mut super::Particle,
    pt: &ParticleType,
    frame: u32,
    rng: &mut SimRng,
) {
    super::smoke::tick_particle(p, pt, frame, rng);
    finish_lifetime(p);
}

pub(super) fn move_dispatch(
    p: &mut super::Particle,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &RuleSet,
) {
    let frame = binary_frame;
    if !move_in_place(p, rules, frame, terrain) {
        super::fire::move_fire(p, terrain, shared_cell_dummy);
    }
}

pub(super) fn move_in_place(
    p: &mut super::Particle,
    rules: &RuleSet,
    frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let pt = rules.particle_type(p.type_id);
    let wind = rules.general.wind_direction();
    let moved = match pt.behaves_like {
        ParticleBehavesLike::Gas => super::gas::move_gas(p, pt, wind, frame, terrain),
        ParticleBehavesLike::Smoke => super::smoke::move_smoke(p, pt, wind, terrain),
        ParticleBehavesLike::Fire => return false,

        ParticleBehavesLike::Spark
        | ParticleBehavesLike::Railgun
        | ParticleBehavesLike::Web
        | ParticleBehavesLike::Unknown => Ok(()),
    };
    if let Err(error) = moved {
        retire_refused(p, &error);
    }
    true
}

pub(super) fn next_marked_child(
    particle_systems: &mut ParticleSystemStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &RuleSet,
    system: u64,
    index: &mut usize,
) -> Option<super::Particle> {
    let frame = binary_frame;
    while *index > 0 {
        let sys = particle_systems.get_mut(system)?;
        let terrain = resolved_terrain;
        while *index > 0
            && let Some(p) = sys.particles.get_mut(*index - 1)
        {
            if p.marked_for_deletion || !move_in_place(p, rules, frame, terrain) {
                break;
            }
            *index -= 1;
        }
        if *index == 0 {
            return None;
        }
        *index -= 1;
        let Some(mut p) = sys.particles.get(*index).cloned() else {
            continue;
        };
        if p.marked_for_deletion {
            return Some(p);
        }
        move_dispatch(
            &mut p,
            resolved_terrain,
            shared_cell_dummy,
            binary_frame,
            rules,
        );
        particle_systems.commit_particle_tick(system, *index, p);
    }
    None
}

pub(crate) fn tick_particle_system(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    mut context: crate::sim::world::UninitContext<'_>,
) -> bool {
    let Some(sys) = sim.particle_systems().get(id) else {
        return false;
    };
    let behavior = rules.particle_system_type(sys.type_id).behaves_like;
    let ares = sys.ares.is_some();

    if sys.owner_fire_link {
        apply_fire_link_release(&mut sim.substrate, id);
    }

    if ares {
        let mut sys = sim.substrate.particle_systems.take_for_tick(id).unwrap();
        super::ares_system::update(
            &mut sys,
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &mut sim.substrate.particle_systems,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.lifecycle_outputs,
            &mut sim.combat_light_requests,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rules,
        );
        sim.substrate.particle_systems.reinsert_after_tick(sys);
        finish_system_visit(&mut sim.substrate, id);
        sim.apply_call_follow_ups(rules, context.effects());
        return true;
    }

    if matches!(
        behavior,
        ParticleSystemBehavesLike::Gas | ParticleSystemBehavesLike::Web
    ) {

        super::gas::tick_system(sim, rules, id, context.reborrow());
    } else if behavior == ParticleSystemBehavesLike::Smoke {
        super::smoke::tick_system(sim, rules, id);
    } else if behavior == ParticleSystemBehavesLike::Fire {
        super::fire::tick_system(sim, rules, id, context.reborrow());
    } else {
        let mut sys = sim.substrate.particle_systems.take_for_tick(id).unwrap();
        tick_one_system(&mut sys, sim, rules);
        sim.substrate.particle_systems.reinsert_after_tick(sys);
    }
    finish_system_visit(&mut sim.substrate, id);
    sim.apply_call_follow_ups(rules, context.effects());
    true
}

pub(super) fn apply_fire_link_release(object_substrate: &mut ObjectSubstrate, id: u64) {
    let substrate = &mut *object_substrate;
    if let Some(sys) = substrate.particle_systems.get_mut(id) {
        sys.apply_fire_link_release(&substrate.entities);
    }
}

pub(super) fn finish_system_visit(object_substrate: &mut ObjectSubstrate, id: u64) {
    let substrate = &mut *object_substrate;
    let Some(sys) = substrate.particle_systems.get_mut(id) else {
        return;
    };
    sys.apply_fire_link_release(&substrate.entities);

    sys.lifetime = sys.lifetime.wrapping_sub(1);
    if sys.lifetime == 0 {
        sys.mark_done_spawning();
    }

    let retires = sys.done_spawning && sys.holds_no_particles();
    if retires {
        object_substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::Teardown(
                crate::sim::world::Teardown::RetireParticleSystem { id },
            ));
    }
}

#[cfg(test)]
pub fn tick_particle_systems(sim: &mut Simulation, rules: &RuleSet) {
    for id in sim.live_object_order_snapshot() {
        tick_particle_system(sim, rules, id, crate::sim::world::UninitContext::new(rules));
    }
}

fn tick_one_system(sys: &mut ParticleSystem, sim: &mut Simulation, rules: &RuleSet) {
    let behaves_like = rules.particle_system_type(sys.type_id).behaves_like;
    match behaves_like {

        ParticleSystemBehavesLike::Unknown => {}
        ParticleSystemBehavesLike::Smoke => unreachable!("Smoke retains its body during callbacks"),
        ParticleSystemBehavesLike::Gas | ParticleSystemBehavesLike::Web => {
            unreachable!("Gas and Web retain their body during callbacks")
        }
        ParticleSystemBehavesLike::Fire => unreachable!("Fire retains its body during callbacks"),
        ParticleSystemBehavesLike::Spark => tick_spark(sys, sim, rules),
        ParticleSystemBehavesLike::Railgun => super::railgun::tick_system(sys, sim, rules),
    }
}

fn tick_spark(sys: &mut ParticleSystem, sim: &mut Simulation, rules: &RuleSet) {
    if let Err(error) = super::spark_spawn::spark_spawn_pass(
        sys,
        &mut sim.substrate,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.combat_light_requests,
        sim.resolved_terrain.as_ref(),
        &mut sim.alpha_shapes,
        rules,
    ) {

        log::warn!(
            "particles: Spark system {} stops spawning, its burst was refused: {error}",
            sys.stable_id
        );
        sys.spark_spawn_frames = 0;
        sys.mark_done_spawning();
    }
    if let Err(error) = tick_spark_system_compat(sys, sim, rules) {
        log::warn!(
            "particles: Spark system {} particle pass failed: {error}",
            sys.stable_id
        );
    }
}

pub(crate) fn tick_spark_system_compat(
    sys: &mut ParticleSystem,
    sim: &mut Simulation,
    rules: &RuleSet,
) -> Result<(), SparkSystemTickError> {
    tick_spark_system_with_query(sys, sim, rules, |sim, rules, motion| {
        SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rules,
        )?
        .query(motion)
    })
}

fn tick_spark_system_with_query<F>(
    sys: &mut ParticleSystem,
    sim: &mut Simulation,
    rules: &RuleSet,
    mut query: F,
) -> Result<(), SparkSystemTickError>
where
    F: FnMut(
        &Simulation,
        &RuleSet,
        SparkMotionStep,
    ) -> Result<SparkCollisionFacts, SparkWorldError>,
{
    for particle in &mut sys.particles {

        if let Err(error) = tick_particle_with_query(
            particle,
            sim,
            rules,
            sys.owner_house,
            sys.owner_entity,
            &mut query,
        ) {
            log::warn!(
                "particles: Spark particle {} retired, its tick was refused: {error}",
                particle.stable_id()
            );
            particle.marked_for_deletion = true;
        }
    }

    for index in (0..sys.particles.len()).rev() {
        if sys.particles[index].marked_for_deletion {
            let particle = sys
                .remove_expired_child(sys.particles[index].stable_id())
                .expect("the current child is present");
            retire_particle(
                &mut sim.substrate.call_follow_ups,
                &mut sim.substrate.particle_systems,
                particle,
            );
            sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
    }
    Ok(())
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn particle_births_share_state_across_system_behaviors() {
        let root = "[ParticleSystems]\n0=S\n[S]\nBehavesLike=Spark\nHoldsWhat=P\n\
                    ParticleCap=2\nSparkSpawnFrames=1\nLifetime=20\n\
                    [Particles]\n0=P\n1=F\n2=U\n\
                    [P]\nBehavesLike=Railgun\nMaxEC=100\nColorList=(12,34,56)\n\
                    [F]\nBehavesLike=Fire\nMaxEC=100\nEndStateAI=7\nStartStateAI=2\n\
                    [U]\nName=Unknown\n";
        let rules = RuleSet::from_ini(&IniFile::from_str(root)).unwrap();
        let mut sim = Simulation::with_seed(29);
        let origin = IVec3::new(128, 128, 100);
        let system = crate::sim::particles::spawn::spawn_particle_system(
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
            rules.ps_type_id_by_name("S").unwrap(),
            origin,
            None,
            None,
            origin,
            None,
            &rules,
        )
        .unwrap();
        tick_particle_system(
            &mut sim,
            &rules,
            system,
            crate::sim::world::UninitContext::new(&rules),
        );
        let child = &sim.particle_systems().get(system).unwrap().particles()[0];
        assert_eq!(child.start_rgb(), [12, 34, 56]);
        assert!(child.lifetime_remaining() >= 99);
        assert_eq!(child.origin(), origin);
        assert_eq!(child.target(), origin);
        assert_ne!(child.color_accumulator(), NativeF64Bits::POSITIVE_ZERO);
        let saved_child: Particle =
            serde_json::from_slice(&serde_json::to_vec(child).unwrap()).unwrap();
        assert_eq!(saved_child.float_position(), child.float_position());
        assert_eq!(saved_child.color_accumulator(), child.color_accumulator());

        let mut layers =
            crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(root));
        layers.push(
            crate::rules::native_processing::RulesLayerKind::Scenario,
            IniFile::from_str("[S]\nLifetime=20\n"),
        );
        let unknown_system_rules = RuleSet::from_rules_layers(&layers).unwrap();
        let child_lifetime = child.lifetime_remaining();
        let old_lifetime = sim.particle_systems().get(system).unwrap().lifetime();
        let old_rng = sim.main_rng.logical_state();
        tick_particle_system(
            &mut sim,
            &unknown_system_rules,
            system,
            crate::sim::world::UninitContext::new(&unknown_system_rules),
        );
        let system = sim.particle_systems().get(system).unwrap();
        assert_eq!(system.lifetime(), old_lifetime - 1);
        assert_eq!(system.particles()[0].lifetime_remaining(), child_lifetime);
        assert_eq!(sim.main_rng.logical_state(), old_rng);

        let unknown_id = rules.p_type_id_by_name("U").unwrap();
        let mut unknown = Particle::new(
            unknown_id,
            origin,
            origin,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        let old_rng = sim.main_rng.logical_state();
        tick_particle(&mut unknown, &mut sim, &rules, None, None);
        assert!(unknown.marked_for_deletion());
        assert_eq!(unknown.coords(), origin);
        assert_eq!(unknown.draw_frame(rules.particle_type(unknown_id)), 0);
        assert_eq!(sim.main_rng.logical_state(), old_rng);

        let fire_id = rules.p_type_id_by_name("F").unwrap();
        let fire = Particle::new(
            fire_id,
            origin,
            IVec3::new(128, 1024, 100),
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        assert_eq!(fire.draw_frame(rules.particle_type(fire_id)), 9);
        let restored: Particle =
            serde_json::from_slice(&serde_json::to_vec(&fire).unwrap()).unwrap();
        assert_eq!(restored.draw_frame(rules.particle_type(fire_id)), 9);
        let mut signed_type = rules.particle_type(fire_id).clone();
        signed_type.end_state_ai = (-7_i8) as u8;
        assert_eq!(restored.draw_frame(&signed_type), -5);
    }

    #[test]
    fn smoke_host_stays_visible_when_gas_child_damage_creates_another_smoke_system() {
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
             [TARGET]\nStrength=100\nArmor=light\nDamageParticleSystems=DAMAGE\n\
             [ParticleSystems]\n0=HOST\n1=DAMAGE\n[HOST]\nBehavesLike=Smoke\nHoldsWhat=CLOUD\n\
             [DAMAGE]\nBehavesLike=Smoke\n[Particles]\n0=CLOUD\n\
             [CLOUD]\nBehavesLike=Gas\nMaxEC=100\nMaxDC=1\nDamage=60\nWarhead=HIT\n\
             StateAIAdvance=3\nEndStateAI=10\nDeleteOnStateLimit=no\n\
             [Warheads]\n0=HIT\n[HIT]\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        sim.session.set_binary_frame_for_test(1);
        let target = sim
            .spawn_object("TARGET", "Russians", 20, 20, 0, &rules)
            .unwrap();
        let host = crate::sim::particles::spawn::spawn_particle_system(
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
            rules.ps_type_id_by_name("HOST").unwrap(),
            IVec3::new(4608, 4608, 0),
            None,
            None,
            IVec3::ZERO,
            None,
            &rules,
        )
        .unwrap();
        let kind = rules.p_type_id_by_name("CLOUD").unwrap();
        let cloud = Particle::new(
            kind,
            IVec3::new(5248, 5248, 0),
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        let system = sim.substrate.particle_systems.get_mut(host).unwrap();
        system.done_spawning = true;
        system.particles.push(cloud);
        assert!(tick_particle_system(
            &mut sim,
            &rules,
            host,
            crate::sim::world::UninitContext::new(&rules),
        ));
        let target = sim.entities().get(target).unwrap();
        assert_eq!(target.health.current(), 40);
        assert!(target.seldom.damage_smoke_system_id.system().is_some());
        assert_eq!(sim.particle_systems().get(host).unwrap().particles.len(), 1);
    }

    #[test]
    fn gas_damage_to_a_tree_goes_through_the_warhead_verses() {
        use crate::sim::terrain_object::TerrainObjectState;
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [TerrainTypes]\n0=TREE01\n[TREE01]\nStrength=100\nArmor=wood\n\
             [ParticleSystems]\n0=HOST\n[HOST]\nBehavesLike=Gas\nHoldsWhat=CLOUD\n\
             [Particles]\n0=CLOUD\n\
             [CLOUD]\nBehavesLike=Gas\nMaxEC=100\nMaxDC=1\nDamage=60\nWarhead=WOODWH\n\
             StateAIAdvance=3\nEndStateAI=10\nDeleteOnStateLimit=no\n\
             [Warheads]\n0=WOODWH\n[WOODWH]\nWood=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,50%,100%,100%,100%,100%\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        sim.session.set_binary_frame_for_test(1);
        let tree = 700;
        let tree_ref = sim.interner.intern("TREE01");
        sim.terrain_objects
            .objects_mut_for_test()
            .insert(tree, TerrainObjectState::for_test(tree, tree_ref, 20, 20));
        sim.terrain_objects
            .cell_index_mut_for_test()
            .insert((20, 20), tree);
        let at = sim
            .terrain_objects
            .objects()
            .get(&tree)
            .unwrap()
            .world_coord();
        let host = crate::sim::particles::spawn::spawn_particle_system(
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
            rules.ps_type_id_by_name("HOST").unwrap(),
            IVec3::new(at.x, at.y, 0),
            None,
            None,
            IVec3::ZERO,
            None,
            &rules,
        )
        .unwrap();
        let kind = rules.p_type_id_by_name("CLOUD").unwrap();
        let cloud = Particle::new(
            kind,
            IVec3::new(at.x, at.y, at.z),
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
        );
        let system = sim.substrate.particle_systems.get_mut(host).unwrap();
        system.done_spawning = true;
        system.particles.push(cloud);
        assert!(tick_particle_system(
            &mut sim,
            &rules,
            host,
            crate::sim::world::UninitContext::new(&rules),
        ));
        assert_eq!(
            sim.terrain_objects.objects().get(&tree).unwrap().health(),
            70
        );
    }
    use crate::rules::ini_parser::IniFile;
    use crate::rules::particle_system_type::ParticleSystemTypeId;
    use crate::rules::particle_type::ParticleTypeId;
    use crate::sim::particles::{Particle, ParticleSystem};
    use crate::sim::rng::SimRng;
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
    use glam::IVec3;

    #[test]
    fn mixed_hosts_preserve_gas_source_house_for_allied_and_enemy_receivers() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);

            let behaviors: &[&str] = if ares_way {
                &["Fire"]
            } else {
                &["Smoke", "Fire", "Spark"]
            };
            for &behavior in behaviors {
                let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
                    "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
                 [TARGET]\nStrength=100\nArmor=light\n\
                 [ParticleSystems]\n0=HOST\n[HOST]\nBehavesLike={behavior}\n\
                 [Particles]\n0=CLOUD\n[CLOUD]\nBehavesLike=Gas\nMaxEC=100\n\
                 MaxDC=1\nDamage=5\nWarhead=PSYCH\nStateAIAdvance=3\n\
                 EndStateAI=10\nDeleteOnStateLimit=no\n[Warheads]\n0=PSYCH\n\
                 [PSYCH]\nPsychedelic=yes\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
                ));
                let rules = RuleSet::from_ini(&ini).unwrap();
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
                sim.session.set_binary_frame_for_test(1);
                let owner = sim.interner.intern("Americans");
                let host = crate::sim::particles::spawn::spawn_particle_system(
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
                    rules.ps_type_id_by_name("HOST").unwrap(),
                    IVec3::ZERO,
                    None,
                    None,
                    IVec3::ZERO,
                    Some(owner),
                    &rules,
                )
                .unwrap();
                sim.substrate
                    .particle_systems
                    .get_mut(host)
                    .unwrap()
                    .done_spawning = true;
                let mut targets = Vec::new();
                for (country, x) in [("Americans", 20), ("Russians", 24)] {
                    let target = sim
                        .spawn_object("TARGET", country, x, 20, 0, &rules)
                        .unwrap();
                    let kind = rules.p_type_id_by_name("CLOUD").unwrap();
                    let cloud = Particle::new(
                        kind,
                        IVec3::new(i32::from(x) * 256 + 128, 5248, 0),
                        IVec3::ZERO,
                        &rules,
                        &mut sim.substrate,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        sim.resolved_terrain.as_ref(),
                        &mut sim.alpha_shapes,
                    );
                    sim.substrate
                        .particle_systems
                        .get_mut(host)
                        .unwrap()
                        .particles
                        .push(cloud);
                    targets.push(target);
                }
                assert!(tick_particle_system(
                    &mut sim,
                    &rules,
                    host,
                    crate::sim::world::UninitContext::new(&rules),
                ));
                assert!(
                    !sim.entities().get(targets[0]).unwrap().berserk.is_active(),
                    "{behavior}: the source house protects its ally from Psychedelic"
                );
                assert!(
                    sim.entities().get(targets[1]).unwrap().berserk.is_active(),
                    "{behavior}: the enemy control must reach the same real damage receiver"
                );
            }
        }
    }

    fn build_rules(behaves_like: &str, lifetime: i32) -> RuleSet {
        let ini_text = format!(
            "[General]\nWindDirection=1\n[ParticleSystems]\n\
             1=Sys\n\
             [Sys]\n\
             BehavesLike={behaves_like}\nHoldsWhat=<none>\n\
             SpawnCutoff=13\n\
             Lifetime={lifetime}\n",
        );
        RuleSet::from_ini(&IniFile::from_str(&ini_text)).expect("rules parse")
    }

    fn fake_system(type_id: ParticleSystemTypeId, lifetime: i32) -> ParticleSystem {
        let mut system = ParticleSystem::test_fixture(0, type_id, IVec3::ZERO);
        system.lifetime = lifetime;
        system
    }

    fn insert_live_system(
        substrate: &mut ObjectSubstrate,
        terrain_objects: &mut TerrainObjectStore,
        lifecycle_test_events: &mut LifecycleTestEvents,
        projectiles: &mut ProjectileStore,
        waves: &mut WaveStore,
        smudge_grid: Option<&SmudgeGrid>,
        mut system: ParticleSystem,
    ) -> u64 {
        let stable_id = substrate.allocate_stable_id();
        system.stable_id = stable_id;
        substrate.particle_systems.insert(system);
        assert!(crate::sim::world::reveal_particle_system(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            &mut *waves,
            smudge_grid,
            stable_id
        ));
        stable_id
    }

    fn spark_rules(gravity: i32) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\nFixtureOnly=1\n[AudioVisual]\nGravity={gravity}\n\
             [Particles]\n1=SparkP\n\
             [SparkP]\nBehavesLike=Spark\nColorList=255,255,255,128,128,64\nColorSpeed=.13\n"
        ));
        RuleSet::from_ini(&ini).expect("Spark rules parse")
    }

    fn spark_particle(x: i32, lifetime: i16) -> Particle {
        let mut particle = Particle::test_fixture(ParticleTypeId(0), IVec3::new(x, 0, 100));
        particle.origin = IVec3::ZERO;
        particle.lifetime_remaining = lifetime;
        particle.start_rgb = [255; 3];
        particle
    }

    fn flat_facts() -> SparkCollisionFacts {
        SparkCollisionFacts {
            ground_z: 0,
            slope_matrix: Some(crate::map::voxel_slope::slope_matrix(0).unwrap()),
            bridge_z: None,
            accepted_building: false,
            wall_overlay_id: None,
        }
    }

    #[test]
    fn finite_lifetime_uses_common_deferred_finalizer() {
        let rules = build_rules("Smoke", 3);
        let mut sim = Simulation::new();
        let id = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), 1),
        );

        tick_particle_systems(&mut sim, &rules);

        assert!(sim.particle_systems().get(id).is_some());
        assert!(!sim.live_object_order_snapshot().contains(&id));
        assert_eq!(sim.substrate.pending_delete.object_ids(), vec![id]);

        sim.process_pending_delete();
        assert!(sim.particle_systems().get(id).is_none());
        assert!(sim.substrate.pending_delete.is_empty());
    }

    #[test]
    fn live_object_dispatch_ticks_particle_system_at_slot_and_preserves_compaction_skip() {
        let rules = build_rules("Smoke", 100);
        let mut sim = Simulation::new();
        let retiring = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), 1),
        );
        let successor = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), 3),
        );

        sim.object_ai_stage(Some(&rules));

        assert!(!sim.live_object_order_snapshot().contains(&retiring));
        assert_eq!(
            sim.particle_systems().get(successor).unwrap().lifetime,
            3,
            "removing the current live-vector slot shifts and skips its successor"
        );

        sim.object_ai_stage(Some(&rules));
        assert_eq!(
            sim.particle_systems().get(successor).unwrap().lifetime,
            2,
            "the surviving system runs on the next live-vector pass"
        );
    }

    #[test]
    fn infinite_lifetime_survives_when_empty() {
        let rules = build_rules("Smoke", -1);
        let mut sim = Simulation::new();
        insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), -1),
        );

        tick_particle_systems(&mut sim, &rules);
        assert_eq!(sim.particle_systems().len(), 1);
        assert_eq!(sim.live_object_order_snapshot().len(), 1);
    }

    #[test]
    fn gsi_05_13_lifetimeless_spark_system_retires_without_a_lifetime() {

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]
FixtureOnly=1
             [ParticleSystems]
1=SparkSys
             [SparkSys]
BehavesLike=Spark
ParticleCap=6
             SparkSpawnFrames=1
SpawnSparkPercentage=1
",
        ))
        .expect("lifetimeless spark rules parse");
        assert_eq!(
            rules.particle_system_type(ParticleSystemTypeId(0)).lifetime,
            -1,
            "the fixture must reproduce the stock missing-Lifetime default"
        );

        let mut sim = Simulation::with_seed(17);
        let mut system = fake_system(ParticleSystemTypeId(0), -1);
        system.spark_spawn_frames = 1;
        let id = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            system,
        );

        tick_particle_systems(&mut sim, &rules);

        assert!(
            sim.substrate.pending_delete.contains_object(&id),
            "a done-spawning, empty system retires even with Lifetime absent"
        );
    }

    #[test]
    fn spark_system_survives_a_tick_with_nothing_to_do() {

        let rules = build_rules("Spark", 100);
        let mut sim = Simulation::new();
        insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), 100),
        );
        tick_particle_systems(&mut sim, &rules);
        assert_eq!(sim.particle_systems().len(), 1, "Spark should survive");
    }

    #[test]
    fn compat_owner_ticks_forward_then_removes_backward() {
        let rules = spark_rules(0);
        let mut sim = Simulation::with_seed(123);
        let mut sys = fake_system(ParticleSystemTypeId(0), 100);
        sys.particles.push(spark_particle(11, 1));
        sys.particles.push(spark_particle(22, 2));
        let mut seen = Vec::new();

        tick_spark_system_with_query(&mut sys, &mut sim, &rules, |_, _, motion| {
            seen.push(motion.old_coords.x);
            Ok(flat_facts())
        })
        .unwrap();

        assert_eq!(seen, vec![11, 22]);
        assert_eq!(sys.particles.len(), 1);
        assert_eq!(sys.particles[0].coords.x, 22);
        assert_eq!(sys.particles[0].lifetime_remaining, 1);

        let mut expected_rng = SimRng::new(123);
        expected_rng.next_range_u32_inclusive(0, 0x7fff_fffe);
        expected_rng.next_range_u32_inclusive(0, 0x7fff_fffe);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected_rng.logical_view()
        );
    }

    #[test]
    fn refused_spark_query_retires_the_particle_without_a_draw() {
        let rules = spark_rules(6);
        let mut sim = Simulation::with_seed(456);
        let rng_before =
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario;
        let mut sys = fake_system(ParticleSystemTypeId(0), 100);
        sys.particles.push(spark_particle(11, 9));

        tick_spark_system_with_query(&mut sys, &mut sim, &rules, |_, _, _| {
            Err(SparkWorldError::MissingTerrain)
        })
        .unwrap();

        assert!(sys.particles.is_empty());
        assert_eq!(
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            rng_before
        );
    }

    fn smoke_host_rules(particle: &str) -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nFixtureOnly=1\n[AudioVisual]\nGravity=6\n\
             [ParticleSystems]\n1=Host\n[Host]\nBehavesLike=Smoke\n\
             [Particles]\n1=P\n[P]\n{particle}\n"
        )))
        .expect("host rules parse")
    }

    fn smoke_host_retires_with(rules: &RuleSet, particle: Particle) -> bool {
        let mut sim = Simulation::with_seed(456);
        let mut system = fake_system(ParticleSystemTypeId(0), -1);
        system.done_spawning = true;
        system.particles.push(particle);
        let id = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            system,
        );
        tick_particle_systems(&mut sim, rules);
        sim.substrate.pending_delete.contains_object(&id)
    }

    #[test]
    fn refused_spark_particle_in_a_smoke_system_is_retired() {
        let rules = smoke_host_rules("BehavesLike=Spark\nColorList=255,255,255\nColorSpeed=.13");
        assert!(smoke_host_retires_with(&rules, spark_particle(11, 9)));
    }

    #[test]
    fn zero_state_advance_cadence_does_not_stop_a_particle_ageing() {
        let rules = smoke_host_rules("BehavesLike=Smoke\nStateAIAdvance=0\nEndStateAI=10");
        let mut particle = Particle::test_fixture(ParticleTypeId(0), IVec3::new(0, 0, 100));
        particle.lifetime_remaining = 1;
        assert!(smoke_host_retires_with(&rules, particle));
    }

    #[test]
    fn smoke_host_runs_mixed_children_in_vector_order() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nWindDirection=1\n[AudioVisual]\nGravity=6\n\
             [ParticleSystems]\n0=Host\n[Host]\nBehavesLike=Smoke\n\
             [Particles]\n0=S\n1=R\n\
             [S]\nBehavesLike=Smoke\nMaxEC=80\nVelocity=9.0\nDeacc=.05\n\
             EndStateAI=20\nStateAIAdvance=4\nWindEffect=2\n\
             [R]\nBehavesLike=Railgun\nMaxEC=70\nVelocity=2.0\n\
             ColorList=(200,200,200),(150,150,150)\nColorSpeed=.03\n",
        ))
        .unwrap();
        let children = |sim: &mut Simulation| -> Vec<Particle> {
            ["S", "R", "S", "S", "R"]
                .iter()
                .enumerate()
                .map(|(n, name)| {
                    let kind = rules.p_type_id_by_name(name).unwrap();
                    let at = IVec3::new(1000 + 300 * n as i32, 2000, 50);
                    Particle::new(
                        kind,
                        at,
                        IVec3::new(4000, 2000, 50),
                        &rules,
                        &mut sim.substrate,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        sim.resolved_terrain.as_ref(),
                        &mut sim.alpha_shapes,
                    )
                })
                .collect()
        };
        let mut sim = Simulation::with_seed(31);
        let mut system = fake_system(ParticleSystemTypeId(0), -1);
        system.done_spawning = true;
        system.particles = children(&mut sim);
        let host = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.smudge_grid.as_ref(),
            system,
        );

        let mut alone = Simulation::with_seed(31);
        let mut expected = children(&mut alone);
        for frame in 1..=3 {
            sim.session.set_binary_frame_for_test(frame);
            alone.session.set_binary_frame_for_test(frame);
            tick_particle_system(
                &mut sim,
                &rules,
                host,
                crate::sim::world::UninitContext::new(&rules),
            );
            for p in &mut expected {
                tick_particle(p, &mut alone, &rules, None, None);
            }
            for p in expected.iter_mut().rev() {
                move_dispatch(
                    p,
                    alone.resolved_terrain.as_ref(),
                    &alone.shared_cell_dummy,
                    alone.session.binary_frame(),
                    &rules,
                );
            }
        }
        let held = sim.particle_systems().get(host).unwrap().particles();
        assert_eq!(held.len(), expected.len());
        assert_eq!(
            serde_json::to_value(held).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        assert_eq!(
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            crate::sim::world::rng_state(&alone.scenario_rng, &alone.main_rng, &alone.mapgen_rng)
                .scenario
        );
    }

    #[test]
    fn gsi_04_03_spark_shared_dummy_query_order_and_miss_continuation() {
        use super::super::spark_world::{SparkCellSelectionRole, SparkCollisionWorld};
        use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        use crate::map::resolved_terrain::ResolvedTerrainGrid;

        let rules = spark_rules(0);
        let mut sim = Simulation::with_seed(789);
        *sim.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(
            1,
            1,
            vec![super::super::spark_world::tests::terrain_cell(0, 0)],
        ));
        *sim.overlay_grid = None;
        sim.resolved_terrain
            .as_ref()
            .unwrap()
            .shared_cell_dummy()
            .set_bridge_flags_0x1180(BRIDGE_FLAG_STRUCTURAL);
        let mut sys = fake_system(ParticleSystemTypeId(0), 100);
        let mut particle = spark_particle(256, 2);
        particle.coords.z = 100;
        sys.particles.push(particle);

        let motion = SparkMotionStep {
            old_coords: IVec3::new(256, 0, 100),
            candidate_coords: IVec3::new(256, 0, 100),
            candidate_f32: [
                NativeF32Bits::from_bits(256.0f32.to_bits()),
                NativeF32Bits::POSITIVE_ZERO,
                NativeF32Bits::from_bits(100.0f32.to_bits()),
            ],
            persistent_velocity: [NativeF32Bits::POSITIVE_ZERO; 3],
            probe_velocity: [NativeF32Bits::POSITIVE_ZERO; 3],
        };
        let (facts, transcript) = SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap()
        .query_with_transcript(motion)
        .unwrap();
        assert_eq!(
            transcript,
            vec![
                (SparkCellSelectionRole::Ground, 256, 0),
                (SparkCellSelectionRole::Cell, 256, 0),
            ]
        );
        assert_eq!(
            facts.bridge_z,
            Some(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        );
        assert!(!facts.accepted_building);
        assert_eq!(facts.wall_overlay_id, None);
        assert!(facts.slope_matrix.is_none());

        tick_spark_system_compat(&mut sys, &mut sim, &rules).unwrap();

        assert_eq!(sys.particles.len(), 1);
        assert_eq!(sys.particles[0].coords, IVec3::new(256, 0, 100));
        assert_eq!(sys.particles[0].lifetime_remaining, 1);
        assert!(!sys.particles[0].marked_for_deletion);
        let mut expected_rng = SimRng::new(789);
        expected_rng.next_range_u32_inclusive(0, 0x7fff_fffe);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected_rng.logical_view()
        );
        assert_eq!(
            sim.resolved_terrain
                .as_ref()
                .unwrap()
                .shared_cell_dummy()
                .snapshot()
                .coord,
            (1, 0)
        );

        let mut collision_sim = Simulation::with_seed(790);
        *collision_sim.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(
            1,
            1,
            vec![super::super::spark_world::tests::terrain_cell(0, 0)],
        ));
        *collision_sim.overlay_grid = None;
        let mut collision_particle = spark_particle(256, 2);
        collision_particle.coords.z = -1;
        let motion = begin_particle_tick(
            &mut collision_particle,
            gravity_as_stored_f32(rules.general.gravity).unwrap(),
        )
        .unwrap();
        let facts = SparkCollisionWorld::new(
            &collision_sim.substrate.occupancy,
            &collision_sim.substrate.entities,
            &collision_sim.interner,
            collision_sim.resolved_terrain.as_ref(),
            collision_sim.overlay_grid.as_ref(),
            &rules,
        )
        .unwrap()
        .query(motion)
        .unwrap();
        assert!(
            facts.slope_matrix.is_some(),
            "a selected collision performs the final slope lookup"
        );
        let particle_type = rules.particle_type(collision_particle.type_id);
        finish_particle_tick(
            &mut collision_particle,
            motion,
            facts,
            particle_type.color_speed,
            particle_type.color_list.len(),
            crate::sim::world::particle_rng(
                &mut collision_sim.substrate.particle_systems,
                &mut collision_sim.scenario_rng,
            ),
        )
        .unwrap();
        assert!(collision_particle.marked_for_deletion);
        assert_eq!(collision_particle.coords, IVec3::new(256, 0, 0));
        assert_eq!(collision_particle.lifetime_remaining, 1);
        let mut expected_rng = SimRng::new(790);
        expected_rng.next_range_u32_inclusive(0, 0x7fff_fffe);
        assert_eq!(
            crate::sim::world::rng_views(
                &collision_sim.scenario_rng,
                &collision_sim.main_rng,
                &collision_sim.mapgen_rng
            )
            .scenario,
            expected_rng.logical_view()
        );
    }
}
