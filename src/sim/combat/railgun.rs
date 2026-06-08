use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::combat::{DeathEffects, EntityDamageEvent, ReceiverCallFlags, TargetKind};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::world::cell_objects;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::native_x87::{NativeF32Bits, X87Chop53 as Fpu, X87Ordering, X87Value};

const STEP: NativeF32Bits = NativeF32Bits::from_bits(0x3ca7_2f05);

const STEPS: i32 = 50;

pub(crate) fn line_damage(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    death_effects: &mut DeathEffects,
    firer_id: u64,
    source: ProjectileCoord,
    target: TargetKind,
    weapon: &WeaponType,
) -> ProjectileCoord {

    let cells = world
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let Some(target_coord) = crate::sim::movement::ground_pose::target_get_coords(
        target,
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.terrain_objects,
        cells.as_ref(),
    ) else {

        return source;
    };
    let target_coord = ProjectileCoord::new(target_coord.x, target_coord.y, target_coord.z);
    let line = Line::new(source, target_coord);
    let radius = rules.combat_damage.railgun_damage_radius;

    let mut previous_cell = cell_of(source);
    let mut target_hit = false;
    let mut struck: Vec<u64> = Vec::new();
    for step in 0..STEPS {
        let t = Fpu::store_f32(Fpu::mul(Fpu::load_i32(step), load(STEP)))
            .expect("a step fraction is a finite float");
        let point = crate::util::native_coord::interpolate(
            [source.x, source.y, source.z],
            [target_coord.x, target_coord.y, target_coord.z],
            load(t),
        );
        let point = ProjectileCoord::new(point[0], point[1], point[2]);

        let cell = cell_of(point);
        if cell == previous_cell {
            continue;
        }
        previous_cell = cell;

        if let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) {

            let deck = world
                .resolved_terrain
                .as_ref()
                .and_then(|terrain| terrain.cell(rx, ry))
                .is_some_and(|cell| {
                    crate::sim::cell_kernel::selects_infantry_bridge_layer(
                        cell.bridge_facts.has_structural_bridge(),
                        cell.level,
                        point.z,
                    )
                });
            let layer = if deck {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            let members: Vec<CellObjectMember> = cell_objects(
                &world.substrate.occupancy,
                &world.terrain_objects,
                (rx, ry),
                layer,
            )
            .collect();
            for member in members {
                let id = match member {
                    CellObjectMember::Entity(id) => id,
                    CellObjectMember::Terrain(id) => {

                        target_hit |= target == TargetKind::Entity(id);
                        continue;
                    }
                };
                let Some(entity) = world.substrate.entities.get(id) else {
                    continue;
                };
                if id == firer_id || !entity.reachable_in_cell_list() {
                    continue;
                }
                let is_target = target == TargetKind::Entity(id);
                target_hit |= is_target;

                let distance = if entity.category() == EntityCategory::Structure {
                    LineDistance::Finite(Fpu::load_i32(0))
                } else {
                    let location =
                        crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                    line.distance([location.x, location.y, location.z])
                };
                let hit = distance.within(radius);
                if (hit || is_target) && !struck.contains(&id) {
                    struck.push(id);
                }
            }
        }

        let ground = crate::sim::projectile::projectile_ground_z(
            world.resolved_terrain.as_ref(),
            &effective_shared_cell_dummy(world.resolved_terrain.as_ref(), &world.shared_cell_dummy),
            point,
        );
        if ground > point.z {

            if !rules.ares()
                && let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1))
            {
                world.roll_cliff_collapse(
                    rx,
                    ry,
                    rules,
                    overlay_registry,
                    frame_effects,
                    death_effects,
                );
            }
            return point;
        }
    }

    if !target_hit
        && let TargetKind::Entity(id) = target
        && world.substrate.entities.contains(id)
        && !struck.contains(&id)
    {
        struck.push(id);
    }

    if let Some(warhead) = weapon.warhead.as_deref() {
        let warhead_ref = world.interner.intern(warhead);
        for id in struck {

            let house = if rules.ares() {
                world
                    .substrate
                    .entities
                    .get(firer_id)
                    .map(|firer| firer.owner())
            } else {
                None
            };
            let event = EntityDamageEvent::direct_receiver(
                id,
                weapon.ambient_damage,
                0,
                firer_id,
                house,
                warhead_ref,
                ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            );
            world
                .commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects)
                .retain_frame_notifications(death_effects);
        }
    }

    if let TargetKind::Cell(rx, ry) = target {
        world.roll_cliff_collapse(
            rx,
            ry,
            rules,
            overlay_registry,
            frame_effects,
            death_effects,
        );
    }
    target_coord
}

fn cell_of(coord: ProjectileCoord) -> (i16, i16) {
    ((coord.x / 256) as i16, (coord.y / 256) as i16)
}

fn load(value: NativeF32Bits) -> X87Value {
    Fpu::load_f32(value).expect("a stored float is finite")
}

fn store(value: X87Value) -> NativeF32Bits {
    Fpu::store_f32(value).expect("integer coordinate products fit a float")
}

struct Line {
    source: [NativeF32Bits; 3],
    direction: [NativeF32Bits; 3],
}

impl Line {
    fn new(source: ProjectileCoord, target: ProjectileCoord) -> Self {
        let source = [source.x, source.y, source.z].map(|axis| store(Fpu::load_i32(axis)));

        let direction = [
            store(Fpu::sub(Fpu::load_i32(target.x), load(source[0]))),
            store(Fpu::sub(
                load(store(Fpu::load_i32(target.y))),
                load(source[1]),
            )),
            store(Fpu::sub(
                load(store(Fpu::load_i32(target.z))),
                load(source[2]),
            )),
        ];
        Self { source, direction }
    }

    fn distance(&self, object: [i32; 3]) -> LineDistance {
        let [sx, sy, sz] = self.source.map(load);
        let [dx, dy, dz] = self.direction.map(load);
        let a = Fpu::sub(Fpu::load_i32(object[0]), sx);
        let b = Fpu::sub(load(store(Fpu::load_i32(object[1]))), sy);
        let c = Fpu::sub(load(store(Fpu::load_i32(object[2]))), sz);
        let nx = Fpu::sub(Fpu::mul(b, dz), Fpu::mul(c, dy));
        let ny = Fpu::sub(Fpu::mul(c, dx), Fpu::mul(dz, a));
        let nz = Fpu::sub(Fpu::mul(dy, a), Fpu::mul(b, dx));
        let mx = store(Fpu::sub(Fpu::mul(ny, dz), Fpu::mul(nz, dy)));
        let my = store(Fpu::sub(Fpu::mul(nz, dx), Fpu::mul(dz, nx)));
        let mz = Fpu::sub(Fpu::mul(nx, dy), Fpu::mul(ny, dx));
        let (mx, my) = (load(mx), load(my));
        let dot = store(Fpu::add(
            Fpu::add(Fpu::mul(mz, c), Fpu::mul(my, b)),
            Fpu::mul(mx, a),
        ));
        let mz = Fpu::load_f64(Fpu::store_f64(mz).expect("finite cross product"))
            .expect("finite cross product");
        let squared = Fpu::add(
            Fpu::add(Fpu::mul(mx, mx), Fpu::mul(mz, mz)),
            Fpu::mul(my, my),
        );
        let root = crate::util::native_x87::sqrt_approx_f32(squared)
            .expect("a finite sum of squares has a root");
        match Fpu::div(load(dot), load(root)) {
            Ok(quotient) if Fpu::compare(quotient, Fpu::load_i32(0)) == X87Ordering::Less => {
                LineDistance::Finite(Fpu::neg(quotient))
            }
            Ok(quotient) => LineDistance::Finite(quotient),

            Err(_) if dot.bits() & 0x7fff_ffff == 0 => LineDistance::Unordered,

            Err(_) => LineDistance::Infinite,
        }
    }
}

enum LineDistance {
    Finite(X87Value),
    Unordered,
    Infinite,
}

impl LineDistance {

    fn within(self, radius: i32) -> bool {
        match self {
            Self::Finite(distance) => {
                Fpu::compare(distance, Fpu::load_i32(radius)) == X87Ordering::Less
            }
            Self::Unordered => true,
            Self::Infinite => false,
        }
    }
}
