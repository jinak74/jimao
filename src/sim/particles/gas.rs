use super::Particle;
use super::spark::{SparkMotionStep, resolve_collision};
use super::spark_world::{SparkCollisionWorld, SparkWorldError, constructor_ground_height};
use super::system_ai::SparkSystemTickError;
use super::wind::{GAS_WIND_DX, GAS_WIND_DY};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::particle_type::{ParticleBehavesLike, ParticleType, ParticleTypeId};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{
    EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, TerrainDamageEvent,
};
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_objects;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::logic_objects::retire_particle;
use crate::sim::world::particle_rng;
use crate::sim::world::{Simulation, UninitContext};
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits, adjust_for_z_standard};
use glam::IVec3;

pub(crate) fn initialize_gas_cloud_system(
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
    rules: &RuleSet,
) -> Option<u64> {
    if let Some(id) = substrate.particle_systems.gas_cloud_system {
        return Some(id);
    }
    let kind = rules.ps_type_id_by_name("GasCloudSys")?;
    let id = spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        terrain,
        smudge_grid,
        alpha_shapes,
        kind,
        IVec3::new(0xA80, 0xA80, 0),
        None,
        None,
        IVec3::ZERO,
        None,
        rules,
    )?;
    substrate.particle_systems.gas_cloud_system = Some(id);
    Some(id)
}

pub(crate) fn spawn_gas_particle(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    kind: ParticleTypeId,
    coords: IVec3,
    rules: &RuleSet,
) -> Option<u64> {
    let system = initialize_gas_cloud_system(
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
        rules,
    )?;
    let particle = Particle::new(
        kind,
        coords,
        IVec3::ZERO,
        rules,
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        alpha_shapes,
    );
    let id = particle.stable_id();
    substrate
        .particle_systems
        .get_mut(system)?
        .particles
        .push(particle);
    Some(id)
}

pub(super) fn tick_system(
    sim: &mut Simulation,
    rules: &RuleSet,
    system: u64,
    mut context: UninitContext<'_>,
) {
    let Some(sys) = sim.particle_systems().get(system) else {
        return;
    };
    let (owner_house, owner_entity) = (sys.owner_house, sys.owner_entity);
    let Some(walk) = sim
        .substrate
        .particle_systems
        .take_reverse_walk(system, |_| true)
    else {
        return;
    };
    for &(index, id) in &walk {
        let Some(mut p) = sim.particle_systems().particle_for_tick(system, index, id) else {
            continue;
        };
        match rules.particle_type(p.type_id).behaves_like {
            ParticleBehavesLike::Gas => {
                if let Err(error) = tick_particle(
                    &mut p,
                    sim,
                    rules,
                    owner_house,
                    owner_entity,
                    context.reborrow(),
                ) {
                    super::system_ai::retire_refused(&mut p, &error);
                }
                super::system_ai::finish_lifetime(&mut p);
            }

            ParticleBehavesLike::Web => {
                super::web::tick_particle(
                    &mut p,
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &mut sim.interner,
                    &sim.terrain_objects,
                    rules,
                );
                sim.apply_call_follow_ups(rules, context.effects());
                super::system_ai::finish_lifetime(&mut p);
            }
            _ => super::system_ai::tick_particle(&mut p, sim, rules, owner_house, owner_entity),
        }
        sim.substrate
            .particle_systems
            .commit_particle_tick(system, index, p);
    }
    sim.substrate.particle_systems.return_walk(walk);

    let Some(count) = sim
        .particle_systems()
        .get(system)
        .map(|sys| sys.particles.len())
    else {
        return;
    };
    let mut index = count;
    while let Some(p) = super::system_ai::next_marked_child(
        &mut sim.substrate.particle_systems,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.session.binary_frame(),
        rules,
        system,
        &mut index,
    ) {
        let pt = rules.particle_type(p.type_id);
        if let Some(next) = pt.next_particle {
            let coords = offset(p.coords, pt.next_particle_offset);
            let mut child = Particle::new(
                next,
                coords,
                IVec3::ZERO,
                rules,
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                sim.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
            );

            child.velocity = p.velocity;
            [child.drift_x, child.drift_y, child.drift_z] = [p.drift_x, p.drift_y, p.drift_z];
            sim.substrate
                .particle_systems
                .get_mut(system)
                .unwrap()
                .particles
                .push(child);
        }
        let parent = sim
            .substrate
            .particle_systems
            .get_mut(system)
            .and_then(|sys| sys.remove_expired_child(p.stable_id()));
        if let Some(parent) = parent {
            retire_particle(
                &mut sim.substrate.call_follow_ups,
                &mut sim.substrate.particle_systems,
                parent,
            );
            sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
    }
}

pub(super) fn tick_particle(
    p: &mut Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_house: Option<InternedId>,
    owner: Option<u64>,
    context: UninitContext<'_>,
) -> Result<(), SparkSystemTickError> {
    if sim.session.binary_frame() & 1 == 0 {

        let mut draw = |divisor| {
            crate::sim::rng::abs_before_modulo(
                particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng).next_u32(),
                divisor,
            )
        };
        if draw(8) == 0 {
            let x_axis = draw(2) == 0;
            let delta = draw(3) - 1;
            if x_axis {
                p.drift_x = p.drift_x.wrapping_add(delta);
            } else {
                p.drift_y = p.drift_y.wrapping_add(delta);
            }
            p.drift_x = p.drift_x.clamp(-2, 2);
            p.drift_y = p.drift_y.clamp(-2, 2);
        }
        p.motion = [
            NativeF32Bits::POSITIVE_ZERO,
            NativeF32Bits::POSITIVE_ZERO,
            X87::store_f32_masked_chop(X87::sub(
                X87::load_i32(-2),
                X87::load_i32(rules.general.gravity),
            )),
        ];
        if sim.resolved_terrain.is_some() {
            let old = p
                .coords
                .to_array()
                .map(|n| X87::store_f32_masked_chop(X87::load_i32(n)));
            let candidate_f32 = std::array::from_fn(|i| {
                X87::store_f32_masked_chop(X87::add(
                    X87::load_f32(old[i]),
                    X87::load_f32(p.motion[i]),
                ))
            });
            let to_i32 = |bits| X87::ftol_i32_low_masked(X87::load_f32(bits));
            let motion = SparkMotionStep {
                old_coords: IVec3::from_array(old.map(to_i32)),
                candidate_coords: IVec3::from_array(candidate_f32.map(to_i32)),
                candidate_f32,
                persistent_velocity: p.motion,
                probe_velocity: p.motion,
            };
            let facts = SparkCollisionWorld::new(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                rules,
            )?
            .query(motion)?;
            let collision = resolve_collision(motion, facts)?;
            if let Some(vector) = collision.transient_reflection {
                p.motion = vector;
            }
        }
        let height = p
            .coords
            .z
            .wrapping_sub(ground(sim.resolved_terrain.as_ref(), p.coords)?);
        p.drift_z = if height > 5 {
            p.drift_z.wrapping_sub(1).max(-5)
        } else {
            p.drift_z.max(0)
        };
    }
    let pt = rules.particle_type(p.type_id);
    p.damage_counter = p.damage_counter.wrapping_sub(1);
    if p.damage_counter == 0 && pt.damage != 0 {
        p.damage_counter = pt.max_dc as i16;
        apply_damage(p, sim, rules, owner_house, owner, context);
    }
    if super::system_ai::state_advance_due(p, pt.max_ec, pt.state_ai_advance) {
        p.animation_state = p.animation_state.wrapping_add(1);
    }
    if p.animation_state == pt.end_state_ai {
        if pt.delete_on_state_limit {
            p.marked_for_deletion = true;
        } else {
            p.animation_state = 0;
        }
    }
    Ok(())
}

fn apply_damage(
    p: &Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_house: Option<InternedId>,
    owner: Option<u64>,
    mut context: UninitContext<'_>,
) {
    let pt = rules.particle_type(p.type_id);

    let Some(warhead) = pt.warhead.as_deref() else {
        return;
    };
    let warhead = sim.interner.intern(warhead);

    let cell = ((p.coords.x >> 8) as u16, (p.coords.y >> 8) as u16);
    let ares = rules.ares_form();
    if ares {
        let range = f64::from_bits(pt.ares_damage_range.bits());
        if range > 0.0 {
            damage_in_range(p, sim, rules, owner_house, warhead, range, context);
            return;
        }
    }
    let mut current = cell_objects(
        &sim.substrate.occupancy,
        &sim.terrain_objects,
        cell,
        MovementLayer::Ground,
    )
    .next();
    while let Some(member) = current {

        let next = {
            let mut members = cell_objects(
                &sim.substrate.occupancy,
                &sim.terrain_objects,
                cell,
                MovementLayer::Ground,
            );
            members.find(|candidate| *candidate == member);
            members.next()
        };
        let coords = match member {
            CellObjectMember::Entity(id) => sim
                .entities()
                .get(id)
                .filter(|e| e.lifecycle.object_alive() && e.health.current() > 0)
                .map(|e| crate::sim::movement::ground_pose::position_world_coord(&e.position)),
            CellObjectMember::Terrain(id) => sim
                .terrain_objects
                .objects()
                .get(&id)
                .filter(|e| e.is_live() && e.health() > 0)
                .map(|e| {
                    let c = e.world_coord();
                    crate::sim::components::DriveCoord {
                        x: c.x,
                        y: c.y,
                        z: c.z,
                    }
                }),
        };
        if let Some(coords) = coords {
            let distance = adjust_for_z_standard(
                p.coords
                    .x
                    .wrapping_sub(coords.x)
                    .wrapping_abs()
                    .wrapping_add(p.coords.y.wrapping_sub(coords.y).wrapping_abs()),
            );

            let (attacker, owner_house) = match owner
                .filter(|_| ares)
                .and_then(|id| sim.entities().get(id).map(|techno| (id, techno.owner())))
            {
                Some((id, house)) => (id, Some(house)),
                None => (RAD_NO_ATTACKER, owner_house),
            };
            match member {
                CellObjectMember::Entity(id) => {
                    sim.commit_direct_damage_receiver(
                        rules,
                        context.registry(),
                        EntityDamageEvent::direct_receiver(
                            id,
                            pt.damage,
                            distance,
                            attacker,
                            owner_house,
                            warhead,
                            ReceiverCallFlags {
                                ignore_defenses: false,
                                arg6: false,
                            },
                        ),
                        context.effects(),
                    );
                }
                CellObjectMember::Terrain(id) => {

                    sim.commit_direct_terrain_damage_receiver(
                        rules,
                        context.registry(),
                        TerrainDamageEvent {
                            damage_writeback: None,
                            stable_id: id,
                            rx: cell.0,
                            ry: cell.1,
                            damage: pt.damage,
                            distance_leptons: distance,
                            warhead_ref: warhead,
                            near_center_ic_isolation_eligible: false,
                        },

                        false,
                        context.effects(),
                    );
                }
            }
        }
        current = next;
    }
}

fn damage_in_range(
    p: &Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_house: Option<InternedId>,
    warhead: InternedId,
    range: f64,
    mut context: UninitContext<'_>,
) {
    let pt = rules.particle_type(p.type_id);
    let leptons = range * 256.0;
    let range_sq = leptons * leptons;
    let spread = libm::ceil(range) as i32;
    let center = (p.coords.x >> 8, p.coords.y >> 8);
    let location = |sim: &Simulation, member: CellObjectMember| match member {
        CellObjectMember::Entity(id) => sim.entities().get(id).map(|e| {
            let c = crate::sim::movement::ground_pose::position_world_coord(&e.position);
            IVec3::new(c.x, c.y, c.z)
        }),
        CellObjectMember::Terrain(id) => sim.terrain_objects.objects().get(&id).map(|e| {
            let c = e.world_coord();
            IVec3::new(c.x, c.y, c.z)
        }),
    };

    let mut items = [(CellObjectMember::Entity(0), (0u16, 0u16)); 0x100];
    let mut count = 0;
    for (dx, dy) in crate::sim::cell_rect::cell_spread_offsets(spread.max(0) as usize) {
        let (Ok(rx), Ok(ry)) = (
            u16::try_from(center.0 + i32::from(dx)),
            u16::try_from(center.1 + i32::from(dy)),
        ) else {
            continue;
        };
        if sim
            .resolved_terrain
            .as_ref()
            .is_none_or(|terrain| terrain.cell(rx, ry).is_none())
        {
            continue;
        }

        for member in cell_objects(
            &sim.substrate.occupancy,
            &sim.terrain_objects,
            (rx, ry),
            MovementLayer::Ground,
        ) {
            let Some(at) = location(sim, member) else {
                continue;
            };
            let delta = |a: i32, b: i32| f64::from(a.wrapping_sub(b));
            let (dx, dy, dz) = (
                delta(at.x, p.coords.x),
                delta(at.y, p.coords.y),
                delta(at.z, p.coords.z),
            );
            if dz * dz + dx * dx + dy * dy <= range_sq
                && count < items.len()
                && !items[..count].iter().any(|(item, _)| *item == member)
            {
                items[count] = (member, (rx, ry));
                count += 1;
            }
        }
    }
    for &(member, cell) in &items[..count] {
        let alive = match member {
            CellObjectMember::Entity(id) => sim
                .entities()
                .get(id)
                .is_some_and(|e| e.lifecycle.object_alive() && e.health.current() > 0),
            CellObjectMember::Terrain(id) => sim
                .terrain_objects
                .objects()
                .get(&id)
                .is_some_and(|e| e.is_live() && e.health() > 0),
        };
        let Some(at) = location(sim, member).filter(|_| alive) else {
            continue;
        };
        let distance = adjust_for_z_standard(
            p.coords
                .y
                .wrapping_sub(at.y)
                .wrapping_abs()
                .wrapping_add(p.coords.x.wrapping_sub(at.x).wrapping_abs()),
        );
        match member {
            CellObjectMember::Entity(id) => {
                sim.commit_direct_damage_receiver(
                    rules,
                    context.registry(),
                    EntityDamageEvent::direct_receiver(
                        id,
                        pt.damage,
                        distance,
                        RAD_NO_ATTACKER,
                        owner_house,
                        warhead,
                        ReceiverCallFlags {
                            ignore_defenses: false,
                            arg6: false,
                        },
                    ),
                    context.effects(),
                );
            }
            CellObjectMember::Terrain(id) => {
                sim.commit_direct_terrain_damage_receiver(
                    rules,
                    context.registry(),
                    TerrainDamageEvent {
                        damage_writeback: None,
                        stable_id: id,
                        rx: cell.0,
                        ry: cell.1,
                        damage: pt.damage,
                        distance_leptons: distance,
                        warhead_ref: warhead,
                        near_center_ic_isolation_eligible: false,
                    },

                    false,
                    context.effects(),
                );
            }
        }
    }
}

fn ground(terrain: Option<&ResolvedTerrainGrid>, coords: IVec3) -> Result<i32, SparkWorldError> {
    Ok(constructor_ground_height(terrain, coords.x, coords.y)?.unwrap_or(0))
}

pub(super) fn move_gas(
    p: &mut Particle,
    pt: &ParticleType,
    wind: i32,
    frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Result<(), SparkWorldError> {
    let frame = frame as i32;
    let mut coords = p.coords;

    let wind = usize::try_from(wind)
        .ok()
        .filter(|&i| i < GAS_WIND_DX.len());
    if pt.wind_effect > 0
        && frame.checked_rem(10 / pt.wind_effect) == Some(0)
        && let Some(wind) = wind
    {
        coords.x = coords.x.wrapping_add(GAS_WIND_DX[wind]);
        coords.y = coords.y.wrapping_add(GAS_WIND_DY[wind]);
    }
    if frame & 1 != 0 {
        coords.x = X87::ftol_i32_low_masked(X87::add(
            X87::load_i32(coords.x),
            X87::load_f32(p.motion[0]),
        ));
        coords.y = X87::ftol_i32_low_masked(X87::add(
            X87::load_i32(coords.y),
            X87::load_f32(p.motion[1]),
        ));
        let floor = ground(terrain, coords)?.wrapping_add(5);
        if coords.z > floor {
            coords.z = coords.z.wrapping_sub(coords.z.wrapping_sub(floor).min(2));
        }
        coords = offset(coords, IVec3::new(p.drift_x, p.drift_y, p.drift_z));
        coords.z = coords.z.max(ground(terrain, coords)?.wrapping_add(5));
    }
    p.coords = coords;
    Ok(())
}

fn offset(coords: IVec3, delta: IVec3) -> IVec3 {
    IVec3::new(
        coords.x.wrapping_add(delta.x),
        coords.y.wrapping_add(delta.y),
        coords.z.wrapping_add(delta.z),
    )
}
