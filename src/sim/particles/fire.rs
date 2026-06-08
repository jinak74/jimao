use super::Particle;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::particle_type::{ParticleBehavesLike, ParticleType, ParticleTypeId};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{
    EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, TerrainDamageEvent,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_objects;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::lifecycle::logic_objects::retire_particle;
use crate::sim::world::particle_rng;
use crate::sim::world::{Simulation, UninitContext};
use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF32Bits, NativeF64Bits, X87Chop53,
    X87Ordering, X87Value, sqrt_approx_f32, sqrt_approx_length,
};
use crate::util::retail_trig::TrigTable;
use glam::IVec3;

const JITTER_STEP: NativeF64Bits = NativeF64Bits::from_bits(0x3f94_7ae1_47ae_147b);

const RADIANS_PER_STEP: NativeF64Bits = NativeF64Bits::from_bits(0xbf19_222d_989f_5e57);

const NEAR: NativeF32Bits = NativeF32Bits::from_bits(0x4348_0000);

const THREE: NativeF32Bits = NativeF32Bits::from_bits(0x4040_0000);

const OCTANT_X: [i32; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
const OCTANT_Y: [i32; 8] = [0, 1, 1, 1, 0, -1, -1, -1];

const INSERT_RANGE: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OwnerFacts {

    pub alive: bool,

    pub sweep: Option<OwnerSweep>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OwnerSweep {

    pub target: IVec3,

    pub location: IVec3,

    pub facing: u16,

    pub flh: IVec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FireHit {
    pub receiver: CellObjectMember,
    pub cell: (u16, u16),
    pub damage: i32,
    pub distance: i32,
    pub warhead: InternedId,

    pub attacker: Option<u64>,
}

pub(super) trait FireWorld {
    fn owner(
        &mut self,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        terrain: Option<&ResolvedTerrainGrid>,
        binary_frame: u32,
        rules: &RuleSet,
        owner: Option<u64>,
    ) -> Option<OwnerFacts>;
    fn receive_damage(&mut self, sim: &mut Simulation, rules: &RuleSet, hit: FireHit);
}

pub(super) struct LiveFire<'a>(pub UninitContext<'a>);

impl FireWorld for LiveFire<'_> {
    fn owner(
        &mut self,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        binary_frame: u32,
        rules: &RuleSet,
        owner: Option<u64>,
    ) -> Option<OwnerFacts> {
        use crate::sim::combat::fire_coord::{FireSource, fire_coordinate};
        use crate::sim::movement::ground_pose::{object_location, target_get_coords};

        let entity = entities.get(owner?)?;
        let alive = entity.is_object_alive();
        let frame = binary_frame;
        let terrain = resolved_terrain;

        let sweep = entity
            .attack_target
            .target()
            .filter(|&target| {
                alive
                    && crate::sim::combat::target_present(Some(target), entities, terrain_objects)
                    && entity.body_facing.is_rotating(frame)
            })
            .and_then(|target| {
                let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                let target = target_get_coords(
                    target,
                    entities,
                    voxel_anims,
                    terrain_objects,
                    cells.as_ref(),
                )?;
                let location = object_location(entity, terrain);
                let flh = fire_coordinate(
                    entities,
                    interner,
                    terrain_objects,
                    resolved_terrain,
                    binary_frame,
                    rules,
                    &FireSource::of_entity(entity),
                    interner.object_type(entity.type_ref(), rules)?,
                    0,
                    (entity.seldom.weapon_burst.index() & 1) as u8,
                    crate::rules::flh::Flh::default(),
                )
                .coord;
                Some(OwnerSweep {
                    target: IVec3::new(target.x, target.y, target.z),
                    location: IVec3::new(location.x, location.y, location.z),
                    facing: entity.body_facing.current(frame),
                    flh: IVec3::new(flh.x, flh.y, flh.z),
                })
            });
        Some(OwnerFacts { alive, sweep })
    }

    fn receive_damage(&mut self, sim: &mut Simulation, rules: &RuleSet, hit: FireHit) {
        let flags = ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        };
        let (attacker, house) = if rules.ares_form() {
            hit.attacker
                .and_then(|id| {
                    sim.substrate
                        .entities
                        .get(id)
                        .map(|techno| (id, techno.owner()))
                })
                .map_or((RAD_NO_ATTACKER, None), |(id, house)| (id, Some(house)))
        } else {
            (RAD_NO_ATTACKER, None)
        };
        match hit.receiver {
            CellObjectMember::Entity(id) => {
                sim.commit_direct_damage_receiver(
                    rules,
                    self.0.registry(),
                    EntityDamageEvent::direct_receiver(
                        id,
                        hit.damage,
                        hit.distance,
                        attacker,
                        house,
                        hit.warhead,
                        flags,
                    ),
                    self.0.effects(),
                );
            }
            CellObjectMember::Terrain(id) => {
                sim.commit_direct_terrain_damage_receiver(
                    rules,
                    self.0.registry(),
                    TerrainDamageEvent {
                        damage_writeback: None,
                        stable_id: id,
                        rx: hit.cell.0,
                        ry: hit.cell.1,
                        damage: hit.damage,
                        distance_leptons: hit.distance,
                        warhead_ref: hit.warhead,
                        near_center_ic_isolation_eligible: false,
                    },
                    false,
                    self.0.effects(),
                );
            }
        }
    }
}

pub(super) fn tick_system(
    sim: &mut Simulation,
    rules: &RuleSet,
    system: u64,
    context: UninitContext<'_>,
) {
    tick_system_with(sim, rules, system, &mut LiveFire(context));
}

pub(super) fn tick_system_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    system: u64,
    world: &mut dyn FireWorld,
) {
    let Some(sys) = sim.particle_systems().get(system) else {
        return;
    };
    let (owner, owner_house) = (sys.owner_entity, sys.owner_house);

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
        if rules.particle_type(p.type_id).behaves_like == ParticleBehavesLike::Fire {
            tick_particle(&mut p, sim, rules, owner, world);
            super::system_ai::finish_lifetime(&mut p);
        } else {
            super::system_ai::tick_particle(&mut p, sim, rules, owner_house, owner);
        }
        super::system_ai::move_dispatch(
            &mut p,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.session.binary_frame(),
            rules,
        );
        sim.substrate
            .particle_systems
            .commit_particle_tick(system, index, p);
    }
    sim.substrate.particle_systems.return_walk(walk);

    let Some(marked) = sim
        .substrate
        .particle_systems
        .take_reverse_walk(system, |p| p.marked_for_deletion)
    else {
        return;
    };
    for &(_, id) in &marked {
        let particle = sim
            .substrate
            .particle_systems
            .get_mut(system)
            .and_then(|sys| sys.remove_expired_child(id));
        if let Some(particle) = particle {
            retire_particle(
                &mut sim.substrate.call_follow_ups,
                &mut sim.substrate.particle_systems,
                particle,
            );
            sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
    }
    sim.substrate.particle_systems.return_walk(marked);

    let facts = world.owner(
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        rules,
        owner,
    );
    let Some(sys) = sim.substrate.particle_systems.get_mut(system) else {
        return;
    };
    let mut swept = false;
    match facts {
        Some(OwnerFacts { alive: true, sweep }) => {
            if let Some(sweep) = sweep {

                sys.target_coords = sweep_target(sweep);
                sys.coords = sweep.flh;
                swept = true;
            }
        }

        _ => sys.mark_done_spawning(),
    }
    sys.apply_fire_link_release(&sim.substrate.entities);

    if sys.done_spawning {
        return;
    }
    let pst = rules.particle_system_type(sys.type_id);
    let frame = sim.session.binary_frame() as i32;

    let due = |divisor: i32| frame.checked_rem(divisor) == Some(0);
    if !due(pst.spawn_frames) && !(due(3) && swept) {
        return;
    }
    let (location, target) = (sys.coords, sys.target_coords);

    let from = IVec3::new(location.x, location.y, location.z.wrapping_add(1));
    let to = wobble_target(
        frame,
        location,
        target,
        sim.session.map_exceeds_original_size(),
    );
    spawn_with_insert(
        &mut sim.substrate,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        sim.resolved_terrain.as_ref(),
        &mut sim.alpha_shapes,
        rules,
        system,
        pst.holds_what,
        from,
        to,
    );
}

fn sweep_target(sweep: OwnerSweep) -> IVec3 {
    let [lx, ly, lz] = sweep.location.to_array();
    let distance = sqrt_approx_length([
        sweep.target.x.wrapping_sub(lx),
        sweep.target.y.wrapping_sub(ly),
        sweep.target.z.wrapping_sub(lz),
    ]);

    let angle = X87Chop53::mul(
        X87Chop53::load_i32(i32::from(sweep.facing as i16) - 0x3fff),
        X87Chop53::load_f64(RADIANS_PER_STEP).expect("a finite constant"),
    );
    let trig = TrigTable::embedded();
    let distance = X87Chop53::load_i32(distance);

    let y = X87Chop53::ftol_i32_low_masked(X87Chop53::sub(
        X87Chop53::load_i32(ly),
        X87Chop53::mul(trig.sin_from_table(angle), distance),
    ));
    let x = X87Chop53::ftol_i32_low_masked(X87Chop53::add(
        X87Chop53::mul(trig.cos_from_table(angle), distance),
        X87Chop53::load_i32(lx),
    ));
    IVec3::new(x, y, lz)
}

pub(super) fn wobble_target(
    frame: i32,
    location: IVec3,
    target: IVec3,
    jim_only_map: bool,
) -> IVec3 {
    let phase = usize::try_from(frame % 500).expect("the frame counter is not negative");
    let squared = crate::util::native_coord::squared_xyz_leptons_for_map(
        [location.x, location.y, location.z],
        [target.x, target.y, target.z],
        jim_only_map,
    );
    let squared = if jim_only_map {
        X87Chop53::load_f64(NativeF64Bits::from_bits((squared as f64).to_bits()))
            .expect("a JIM-only particle offset is finite")
    } else {
        X87Chop53::load_i32(squared as i32)
    };
    let root = sqrt_approx_f32(squared).expect("a map-bounded particle offset is finite");
    let near = X87Chop53::compare(load(root), load(NEAR)) == X87Ordering::Less;
    let wave = i32::from(crate::sim::wave::sonic_wave_table()[phase]).wrapping_mul(12);
    let step = X87Chop53::ftol_i32_low_masked(
        X87Chop53::div(
            X87Chop53::load_i32(wave),
            X87Chop53::mul(X87Chop53::load_i32(if near { 3 } else { 1 }), load(THREE)),
        )
        .expect("the divisor is 3 or 9"),
    );
    let octant = crate::util::direction::direction_from_projected(
        (location.x, location.y),
        (target.x, target.y),
    ) as usize;
    IVec3::new(
        target.x.wrapping_add(OCTANT_X[octant].wrapping_mul(step)),
        target.y.wrapping_add(OCTANT_Y[octant].wrapping_mul(step)),
        target.z,
    )
}

fn load(bits: NativeF32Bits) -> X87Value {
    X87Chop53::load_f32(bits).expect("a stored float is finite")
}

fn spawn_with_insert(
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    system: u64,
    kind: Option<ParticleTypeId>,
    from: IVec3,
    to: IVec3,
) {

    let Some(kind) = kind else {
        return;
    };
    let Some(count) = substrate
        .particle_systems
        .get(system)
        .map(|sys| sys.particles.len() + 1)
    else {
        return;
    };
    let particle = Particle::new(
        kind,
        from,
        to,
        rules,
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        alpha_shapes,
    );
    let back = particle_rng(&mut substrate.particle_systems, &mut *rng)
        .next_raw_abs_modulo(INSERT_RANGE.min(count) as u32) as usize;
    if let Some(sys) = substrate.particle_systems.get_mut(system) {
        sys.particles.insert(count - 1 - back, particle);
    }
}

pub(super) fn tick_particle(
    p: &mut Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: Option<u64>,
    world: &mut dyn FireWorld,
) {
    let pt = rules.particle_type(p.type_id);

    if !has_speed(p.velocity) {
        p.velocity = NativeF32Bits::POSITIVE_ZERO;
        p.marked_for_deletion = true;
        return;
    }

    let raw = particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng)
        .next_raw_modulo_signed(10)
        .wrapping_sub(5);
    let jitter = X87::add(
        X87::mul(X87::load_i32(raw), X87::load_f64(JITTER_STEP)),
        X87::load_f64(NativeF64Bits::ONE),
    );
    let speed = X87::load_f32(p.velocity);
    let [x, y, z] = p
        .direction
        .map(|axis| X87::mul(jitter, X87::load_f32(axis)));
    let through_float = |value| X87::load_f32(X87::store_f32_masked_chop(value));
    p.prev_delta = [
        X87::ftol_i32_low_masked(X87::mul(through_float(x), speed)),
        X87::ftol_i32_low_masked(X87::mul(through_float(y), speed)),
        X87::ftol_i32_low_masked(X87::mul(z, speed)),
    ];

    if (p.animation_state as i8) < (pt.end_state_ai as i8) {
        if super::system_ai::state_advance_due(p, pt.max_ec, p.state_ai_advance) {
            p.animation_state = p.animation_state.wrapping_add(1);

            let state = i32::from(p.animation_state as i8);
            if state == i32::from(pt.translucent_25_state) {
                p.translucency = 25;
            }
            if state == i32::from(pt.translucent_50_state) {
                p.translucency = 50;
            }
        }
        if p.animation_state == pt.end_state_ai && pt.delete_on_state_limit {
            p.marked_for_deletion = true;
            return;
        }
    }

    p.velocity =
        X87::store_f32_masked_chop(X87::sub(X87::load_f32(p.velocity), X87::load_f32(pt.deacc)));
    p.damage_counter = p.damage_counter.wrapping_sub(1);
    if p.damage_counter != 0
        || pt.damage == 0
        || (p.animation_state as i8) > (pt.final_damage_state as i8)
    {
        return;
    }
    p.damage_counter = pt.max_dc as i16;
    damage_cell(p, pt, sim, rules, owner, world);
}

fn damage_cell(
    p: &Particle,
    pt: &ParticleType,
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: Option<u64>,
    world: &mut dyn FireWorld,
) {

    let Some(warhead) = pt.warhead.as_deref() else {
        return;
    };
    let warhead = sim.interner.intern(warhead);
    let coords = p.coords;

    let (Ok(rx), Ok(ry)) = (
        u16::try_from((coords.x / 256) as i16),
        u16::try_from((coords.y / 256) as i16),
    ) else {
        return;
    };
    let cell = (rx, ry);
    let deck = sim
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(rx, ry))
        .is_some_and(|cell| {
            crate::sim::cell_kernel::selects_infantry_bridge_layer(
                cell.bridge_facts.has_structural_bridge(),
                cell.level,
                coords.z,
            )
        });
    let layer = if deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let mut current =
        cell_objects(&sim.substrate.occupancy, &sim.terrain_objects, cell, layer).next();
    while let Some(member) = current {
        let terrain = sim.resolved_terrain.as_ref();
        let receiver = match member {
            CellObjectMember::Entity(id) => sim.substrate.entities.get(id).map(|entity| {
                let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
                (
                    [location.x, location.y, location.z],
                    entity.health.current() > 0 && entity.is_object_alive() && Some(id) != owner,
                )
            }),
            CellObjectMember::Terrain(id) => sim.terrain_objects.objects().get(&id).map(|object| {
                let location = object.world_coord();
                (
                    [location.x, location.y, location.z],
                    object.health() > 0 && object.is_live(),
                )
            }),
        };
        if let Some((location, true)) = receiver {

            let distance = sqrt_approx_length([
                coords.x.wrapping_sub(location[0]),
                coords.z.wrapping_sub(location[2]),
                coords.y.wrapping_sub(location[1]),
            ]);
            world.receive_damage(
                sim,
                rules,
                FireHit {
                    receiver: member,
                    cell,

                    damage: pt.damage,
                    distance: distance / 10,
                    warhead,
                    attacker: owner,
                },
            );
        }

        current = {
            let mut members =
                cell_objects(&sim.substrate.occupancy, &sim.terrain_objects, cell, layer);
            members
                .find(|candidate| *candidate == member)
                .and_then(|_| members.next())
        };
    }
}

pub(super) fn move_fire(
    p: &mut Particle,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
) {
    if !has_speed(p.velocity) {
        return;
    }
    let old = p.coords;
    let new = IVec3::new(
        old.x.wrapping_add(p.prev_delta[0]),
        old.y.wrapping_add(p.prev_delta[1]),
        old.z.wrapping_add(p.prev_delta[2]),
    );
    let dummy = effective_shared_cell_dummy(terrain, shared_cell_dummy);
    let ground = |at: IVec3| {
        crate::sim::projectile::projectile_ground_z(
            terrain,
            &dummy,
            crate::sim::projectile::ProjectileCoord::new(at.x, at.y, at.z),
        )
    };
    if ground(new) > ground(old) {
        p.marked_for_deletion = true;
    }
    p.coords = new;
}

fn has_speed(velocity: NativeF32Bits) -> bool {
    X87::compare(X87::load_f32(velocity), X87::load_i32(0)) == MaskedX87Ordering::Greater
}
