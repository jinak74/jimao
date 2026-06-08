use std::collections::BTreeMap;

use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::phobos_airburst::{AffectedVeterancy, PhobosAirburstGlobals};
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::combat::inviso_scatter::{RandomDirectionSnap, random_direction_coord};
use crate::sim::combat::veterancy::VeterancyRank;
use crate::sim::intern::InternedId;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectilePayload, ProjectileTarget, ProjectileVelocity,
};
use crate::sim::world::Simulation;
use crate::util::direction_tables::{facing16_from_delta, native_atan2_f32};
use crate::util::lepton::{LEPTONS_PER_CELL_I32, LEPTONS_PER_LEVEL, lepton_to_cell};
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53 as X};
use crate::util::retail_trig::TrigTable;

use super::{FiredBullet, admit_fired_bullet};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::spawn_anim_at_world;
#[cfg(feature = "phobos")]
use crate::sim::attach_effect::weapon_attach_effects_allow;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_grid;
use crate::sim::world::cell_has_bridge_head;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::native_cell_content;

const DROP_FLAT_SPEED_FACTOR: f64 = -2.44921270764e-16;
const TAU: f64 = std::f64::consts::TAU;

pub(super) fn emit(world: &mut Simulation, rules: &RuleSet, detonation: &ProjectileDetonation) {

    let Some(parent) = world.projectiles.get(detonation.projectile_id) else {
        return;
    };
    let parent_position = parent.position();
    let parent_retained_house = parent.phobos_firer_house();
    let parent_payload = parent.payload();
    let Some(parent_type_id) = parent_payload.projectile_type() else {
        return;
    };
    let Some(parent_type) = world.interner.projectile_type(parent_type_id, rules) else {
        return;
    };
    if !(parent_type.airburst || parent_type.splits()) {
        return;
    }
    let Some(weapon_name) = parent_type.airburst_weapon.as_deref() else {
        return;
    };
    let Some(weapon) = rules.weapon(weapon_name) else {
        return;
    };
    let Some(child_type_name) = weapon.projectile.as_deref() else {
        return;
    };
    let Some(child_type) = rules.weapon_projectile(weapon) else {
        return;
    };
    let Some(warhead_name) = weapon.warhead.as_deref() else {
        return;
    };
    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return;
    };
    let warhead_id = world.interner.intern(warhead_name);
    let child_type_id = world.interner.intern(child_type_name);
    let ext = &parent_type.phobos_airburst;
    let globals = &rules.phobos_airburst;

    let current = world.projectiles.current_detonation(*detonation);
    let source_id = current.source_id;
    let source_owner = world
        .substrate
        .entities
        .get(source_id)
        .map(|source| source.owner())
        .or(parent_retained_house);
    let owner_house = source_owner
        .filter(|house| {
            !world
                .houses
                .get(house)
                .is_some_and(|state| state.is_defeated())
        })
        .or_else(|| neutral_house(&world.interner, &world.houses));
    let Some(owner_house) = owner_house else {
        return;
    };

    let coords_target = if ext.around_target() {
        target_get_coords(
            &world.substrate.entities,
            &world.substrate.voxel_anims,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
            &world.shared_cell_dummy,
            current.target,
        )
        .unwrap_or(parent_position)
    } else {
        parent_position
    };
    let original_target = current.target;
    let center = (
        lepton_to_cell(coords_target.x) as i16,
        lepton_to_cell(coords_target.y) as i16,
    );
    let terrain = world.resolved_terrain.as_ref();
    let allow_repeat = ext.allow_repeat_targets(globals);
    let use_weapon_targeting = ext.use_weapon_targeting(globals);
    let mut cluster_count = parent_type.cluster;
    let mut targets: Vec<ProjectileTarget> = Vec::new();

    if !ext.splits {

        let cells = airburst_cells(terrain, center, ext.airburst_spread);
        if ext.airburst_use_cluster(globals) {
            targets = if ext.airburst_random_clusters {
                select_random_clusters(&mut world.scenario_rng, &cells, cluster_count)
            } else {
                select_even_clusters(&cells, cluster_count)
            };
        } else {
            cluster_count = cells.len() as i32;
            targets = cells;
        }
    } else {
        let cell_spread =
            f64::from(ext.splits_targeting_distance) / f64::from(LEPTONS_PER_CELL_I32);
        let technos = cell_spread_technos(
            &world.substrate.occupancy,
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &world.session,
            world.resolved_terrain.as_ref(),
            rules,
            coords_target,
            cell_spread,
            ext.targeting_distance_cylindrical(globals),
        );
        for techno_id in technos {
            let Some(techno) = world.substrate.entities.get(techno_id) else {
                continue;
            };

            if !techno.in_playfield()
                || !techno.lifecycle.cell_marked()
                || !techno.lifecycle.object_alive()
                || techno.health.current() <= 0
                || techno.in_limbo()
                || techno.sinking.is_active()
            {
                continue;
            }
            if !ext.retarget_self && techno_id == source_id {
                continue;
            }
            if splits_projectile_check(
                &world.substrate.entities,
                &world.interner,
                world.resolved_terrain.as_ref(),
                rules,
                parent_type.aa,
                child_type,
                techno_id,
                use_weapon_targeting,
            ) && allowed_splits_target(
                &world.substrate.occupancy,
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                &world.house_alliances,
                &world.houses,
                world.resolved_terrain.as_ref(),
                rules,
                source_id,
                owner_house,
                weapon,
                warhead,
                techno_id,
                use_weapon_targeting,
            ) {
                targets.push(ProjectileTarget::Entity(techno_id));
            }
        }

        let range = ext.splits_target_cell_range;
        if range >= 0 && (!allow_repeat || targets.is_empty()) {
            while targets.len() < cluster_count.max(0) as usize {
                let low = range.saturating_neg();
                let dx = world.scenario_rng.next_range_i32_inclusive(low, range);
                let dy = world.scenario_rng.next_range_i32_inclusive(low, range);
                let rx = center.0.wrapping_add(dx as i16) as u16;
                let ry = center.1.wrapping_add(dy as i16) as u16;
                targets.push(ProjectileTarget::looked_up_cell(
                    world.resolved_terrain.as_ref(),
                    rx,
                    ry,
                ));
            }
        }
    }

    let parent_airburst = parent_type.airburst;
    let retarget_accuracy = ext.retarget_accuracy;
    let retarget_self_probability = ext.retarget_self_probability;
    let mut damage = weapon.damage;
    if ext.apply_firepower_mult(globals) {
        damage = X::ftol_i32_low_masked(X::mul(
            X::load_i32(damage),
            X::load_f64(parent_payload.firepower_multiplier())
                .expect("captured firepower multiplier is finite"),
        ));
    }
    let weapon_id = world.interner.intern(&weapon.id);
    let context = ChildContext {
        weapon,
        weapon_id,
        child_type,
        child_type_id,
        warhead_id,
        damage,
        source_id,
        owner_house,
        parent_position,
        parent_airburst,
        parent_firepower: parent_payload.firepower_multiplier(),
        ext,
        globals,
    };
    let target_dir = target_direction(
        world.resolved_terrain.as_ref(),
        parent_position,
        coords_target,
    );

    let mut cycled_target_index = 0usize;
    if allow_repeat {

        cycled_target_index = if targets.is_empty() {
            let _ = world.scenario_rng.next_range_i32_inclusive(0, -1);
            0
        } else {
            world
                .scenario_rng
                .next_range_i32_inclusive(0, targets.len() as i32 - 1) as usize
        };
    }
    let mut radial_fire_counter = 0i32;
    for index in 0..cluster_count.max(0) as usize {
        let mut target = original_target;
        if !ext.splits {
            target = targets
                .get(index)
                .copied()
                .unwrap_or(ProjectileTarget::None);
        } else if matches!(target, ProjectileTarget::None)
            || retarget_accuracy < world.scenario_rng.random_double()
        {
            if targets.is_empty() {

                continue;
            }
            let mut target_index = if allow_repeat {
                cycled_target_index
            } else {
                world
                    .scenario_rng
                    .next_range_i32_inclusive(0, targets.len() as i32 - 1) as usize
            };
            target = targets[target_index];
            if source_id != 0
                && target == ProjectileTarget::Entity(source_id)
                && world.scenario_rng.random_double() > retarget_self_probability
            {
                if allow_repeat {
                    cycled_target_index = (cycled_target_index + 1) % targets.len();
                    target_index = cycled_target_index;
                } else {
                    target_index = world
                        .scenario_rng
                        .next_range_i32_inclusive(0, targets.len() as i32 - 1)
                        as usize;
                }
                target = targets[target_index];
            }
            if allow_repeat {
                cycled_target_index = (cycled_target_index + 1) % targets.len();
            } else {
                targets.remove(target_index);
            }
        }
        if target == ProjectileTarget::None {
            continue;
        }
        spawn_child(
            world,
            rules,
            &context,
            target,
            target_dir,
            &mut radial_fire_counter,
        );
    }
}

struct ChildContext<'a> {
    weapon: &'a WeaponType,
    weapon_id: InternedId,
    child_type: &'a crate::rules::projectile_type::ProjectileType,
    child_type_id: InternedId,
    warhead_id: InternedId,
    damage: i32,
    source_id: u64,
    owner_house: InternedId,
    parent_position: ProjectileCoord,
    parent_airburst: bool,
    parent_firepower: NativeF64Bits,
    ext: &'a crate::rules::phobos_airburst::PhobosAirburstType,
    globals: &'a PhobosAirburstGlobals,
}

fn spawn_child(
    world: &mut Simulation,
    rules: &RuleSet,
    context: &ChildContext<'_>,
    target: ProjectileTarget,
    target_dir: u16,
    radial_fire_counter: &mut i32,
) {
    let Some(target_coords) = target_coord(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.terrain_objects,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        target,
    ) else {
        return;
    };
    let mut origin = context.parent_position;
    if context.parent_airburst && context.ext.airburst_target_as_source {
        origin = target_coords;
        if context.ext.skip_height(context.globals) {
            origin.z = context.parent_position.z;
        }
    }
    let scatter_min = context.ext.airburst_weapon_source_scatter_min;
    let scatter_max = context.ext.airburst_weapon_source_scatter_max;
    if scatter_min > 0 || scatter_max > 0 {
        let distance = world
            .scenario_rng
            .next_range_i32_inclusive(scatter_min, scatter_max);
        let (x, y) = random_direction_coord(
            cell_grid(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.resolved_terrain.as_ref(),
            ),
            &mut world.scenario_rng,
            origin.x,
            origin.y,
            distance,
            RandomDirectionSnap::Preserve,
        );
        origin.x = x;
        origin.y = y;
    }

    let mut velocity = simulated_velocity(
        &mut world.scenario_rng,
        rules,
        context.child_type,
        context.weapon,
        origin,
        target_coords,
        context.ext.head_to_target(context.globals),
    );
    let radial_segments = context.ext.airburst_weapon_radial_fire_segments;
    if radial_segments > 0 {
        velocity = radial_fire_warp(velocity, radial_segments, *radial_fire_counter, target_dir);
        *radial_fire_counter = (*radial_fire_counter + 1) % radial_segments;
    }

    let native_unique_id = next_native_runtime_id(&mut world.native_unique_ids);
    let bullet_id = world.substrate.allocate_stable_id();
    let payload = ProjectilePayload::new(
        context.damage,
        context.warhead_id,
        Some(context.child_type_id),
        context.weapon.bright,
    )
    .with_installed_weapon(Some(context.weapon_id))
    .with_firepower_multiplier(context.parent_firepower);

    let Some(bullet) = FiredBullet::launched(
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        rules,
        native_unique_id,
        context.source_id,
        target,
        payload,
        context.weapon.speed,
        origin,
        velocity,
    ) else {
        return;
    };
    admit_fired_bullet(world, rules, context.weapon, bullet_id, bullet);

    world
        .projectiles
        .set_phobos_firer_house(bullet_id, Some(context.owner_house));

    if context.child_type.firers_palette {
        world
            .projectiles
            .set_firer_house(bullet_id, Some(context.owner_house));
    }
    admit_firing_effects(
        world.object_placement_scope_depth(),
        &mut world.substrate,
        &mut world.interner,
        &mut world.terrain_objects,
        &world.ore_growth_config,
        &mut world.ore_growth_state,
        &world.session,
        &mut world.scenario_rng,
        &mut world.main_rng,
        &mut world.native_unique_ids,
        &mut world.lifecycle_outputs,
        &mut world.lifecycle_test_events,
        &world.receiver_fixture,
        &mut world.sound_events,
        &mut world.projectiles,
        &mut world.waves,
        &world.effect_anims,
        &mut world.resolved_terrain,
        &world.shared_cell_dummy,
        &mut world.overlay_grid,
        &mut world.smudge_grid,
        &mut world.dirty_cells,
        &mut world.alpha_shapes,
        rules,
        context,
        origin,
        target,
        target_coords,
        velocity,
    );
}

fn simulated_velocity(
    rng: &mut crate::sim::rng::SimRng,
    rules: &RuleSet,
    child_type: &crate::rules::projectile_type::ProjectileType,
    weapon: &WeaponType,
    origin: ProjectileCoord,
    target: ProjectileCoord,
    head_to_target: bool,
) -> ProjectileVelocity {
    if child_type.arcing {
        let gravity = f64::from_bits(
            crate::sim::projectile::projectile_gravity(
                rules.general.gravity,
                child_type.gravity(),
                child_type.floater,
            )
            .bits(),
        );
        let dx = f64::from(target.x.wrapping_sub(origin.x));
        let dy = f64::from(target.y.wrapping_sub(origin.y));
        let dz = f64::from(target.z.wrapping_sub(origin.z));
        let horizontal_distance = (dx * dx + dy * dy).sqrt();
        let lobber = weapon.lobber || (horizontal_distance as i32) < dz as i32;
        let speed_multiplier = if lobber {
            0.45
        } else if dz > 0.0 {
            0.68
        } else {
            1.0
        };
        let speed = speed_multiplier * (horizontal_distance * gravity * 1.2).sqrt();
        let (x, y, z) = if horizontal_distance < 1e-10 || speed < 1e-10 {
            (0.0, 0.0, speed)
        } else {
            let multiplier = speed / horizontal_distance;
            (
                dx * multiplier,
                dy * multiplier,
                dz * multiplier + (gravity * horizontal_distance) / (2.0 * speed),
            )
        };
        return make_velocity(x, y, z);
    }

    let speed = f64::from(weapon.speed);
    if head_to_target {
        let dx = f64::from(target.x.wrapping_sub(origin.x));
        let dy = f64::from(target.y.wrapping_sub(origin.y));
        let dz = f64::from(target.z.wrapping_sub(origin.z));
        let length = (dx * dx + dy * dy + dz * dz).sqrt();
        if length > 0.0 {
            return make_velocity(
                dx / length * speed,
                dy / length * speed,
                dz / length * speed,
            );
        }
        return make_velocity(0.0, 0.0, 0.0);
    }

    let direction = rng.next_range_i32_inclusive(0, 31);
    let angle = f64::from(direction - 8) * (-TAU / 32.0);
    let (sin, cos) = trig(angle);
    let flat_speed = DROP_FLAT_SPEED_FACTOR * speed;
    make_velocity(cos * flat_speed, sin * flat_speed, -speed)
}

fn make_velocity(x: f64, y: f64, z: f64) -> ProjectileVelocity {
    ProjectileVelocity::from_native([x, y, z].map(|axis| NativeF64Bits::from_bits(axis.to_bits())))
}

fn radial_fire_warp(
    velocity: ProjectileVelocity,
    segments: i32,
    index: i32,
    direction: u16,
) -> ProjectileVelocity {
    if segments <= 0 {
        return velocity;
    }
    let [x, y, z] = velocity.native().map(|axis| f64::from_bits(axis.bits()));
    let speed_xy = (x * x + y * y).sqrt();
    if speed_xy <= 0.0 {
        return velocity;
    }

    let value = i32::from((direction >> 10).wrapping_add(1) >> 1);
    let base_angle = f64::from((value & 31) - 8) * (-TAU / 32.0);
    let offset = (std::f64::consts::PI / f64::from(segments)) * f64::from(index)
        - std::f64::consts::FRAC_PI_2;
    let (sin, cos) = trig(base_angle + offset);
    make_velocity(cos * speed_xy, -sin * speed_xy, z)
}

fn trig(angle: f64) -> (f64, f64) {
    let table = TrigTable::embedded();
    let radians = X::load_f64(NativeF64Bits::from_bits(angle.to_bits()))
        .expect("radial-fire angle is finite");
    let sin = X::store_f64(table.sin_from_table(radians)).expect("finite table sine");
    let cos = X::store_f64(table.cos_from_table(radians)).expect("finite table cosine");
    (f64::from_bits(sin.bits()), f64::from_bits(cos.bits()))
}

fn neutral_house(interner: &StringInterner, houses: &Houses) -> Option<InternedId> {
    let neutral = interner.get("Neutral")?;
    houses
        .in_order()
        .find(|house| house.house_type_id() == neutral)
        .map(|house| house.name())
}

fn airburst_cells(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    center: (i16, i16),
    radius: f64,
) -> Vec<ProjectileTarget> {
    let cells = (radius + 0.99).floor();
    if !cells.is_finite() || cells < 0.0 {
        return Vec::new();
    }

    let cells = cells.min(0x200 as f64) as i64;
    let range = cells * 2 + 1;
    let half = range / 2;
    let (width, height) = terrain.map_or((0x200, 0x200), |terrain| {
        (i64::from(terrain.width()), i64::from(terrain.height()))
    });
    let left = (i64::from(center.0) - half).max(0);
    let top = (i64::from(center.1) - half).max(0);
    let right = (i64::from(center.0) - half + range).min(width - 1);
    let bottom = (i64::from(center.1) - half + range).min(height - 1);
    if right < left || bottom < top {
        return Vec::new();
    }
    let radius_squared = radius * radius;
    let mut cells = Vec::new();
    for y in top..=bottom {
        for x in left..=right {
            let dx = (x - i64::from(center.0)) as f64;
            let dy = (y - i64::from(center.1)) as f64;
            if dx * dx + dy * dy > radius_squared {
                continue;
            }
            if let Some(target) = real_cell_target(terrain, x as i16, y as i16) {
                cells.push(target);
            }
        }
    }
    cells
}

fn real_cell_target(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rx: i16,
    ry: i16,
) -> Option<ProjectileTarget> {
    let Some(terrain) = terrain else {
        return Some(ProjectileTarget::Cell {
            rx: rx as u16,
            ry: ry as u16,
        });
    };
    match NativeCellQuery::canonical(terrain).lookup((rx, ry)) {
        crate::map::cell_index::NativeCellIdentity::Real(_) => Some(ProjectileTarget::Cell {
            rx: rx as u16,
            ry: ry as u16,
        }),
        crate::map::cell_index::NativeCellIdentity::Dummy => None,
    }
}

fn select_random_clusters(
    rng: &mut crate::sim::rng::SimRng,
    cells: &[ProjectileTarget],
    cluster_count: i32,
) -> Vec<ProjectileTarget> {
    let count = cluster_count.max(0) as usize;
    let mut selected = Vec::with_capacity(count);
    while selected.len() < count {
        let index = rng.next_range_i32_inclusive(0, cells.len() as i32) as usize;
        let target = cells.get(index).copied().unwrap_or(ProjectileTarget::None);
        if selected.len() > cells.len() || !selected.contains(&target) {
            selected.push(target);
        }
    }
    selected
}

fn select_even_clusters(cells: &[ProjectileTarget], cluster_count: i32) -> Vec<ProjectileTarget> {
    let count = cluster_count.max(0) as usize;
    if cells.is_empty() || count == 0 {
        return Vec::new();
    }
    if count == 1 {

        return vec![cells[0]];
    }
    let step = (cells.len() - 1) as f64 / (count - 1) as f64;
    (0..count)
        .map(|index| {
            let selected = (step * index as f64).round() as usize;
            cells[selected.min(cells.len() - 1)]
        })
        .collect()
}

fn cell_spread_technos(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    coords: ProjectileCoord,
    spread_cells: f64,
    ignore_height: bool,
) -> Vec<u64> {
    let mut found: BTreeMap<i32, u64> = BTreeMap::new();
    let spread_leptons = spread_cells * f64::from(LEPTONS_PER_CELL_I32);
    let spread_squared = spread_leptons * spread_leptons;
    let threshold = spread_leptons + LEPTONS_PER_LEVEL as f64;
    let threshold_squared = threshold * threshold;
    let center_cell = (
        lepton_to_cell(coords.x) as i16,
        lepton_to_cell(coords.y) as i16,
    );
    let range = (spread_cells + 0.99).max(0.0) as usize;
    let terrain = resolved_terrain;
    let cells = terrain.map(NativeCellQuery::canonical);

    for (dx, dy) in crate::sim::cell_rect::cell_spread_offsets(range) {
        let rx = center_cell.0.wrapping_add(dx);
        let ry = center_cell.1.wrapping_add(dy);
        let cell = match &cells {
            Some(cells) => match cells.lookup((rx, ry)) {
                crate::map::cell_index::NativeCellIdentity::Real(_) => true,
                crate::map::cell_index::NativeCellIdentity::Dummy => false,
            },
            None => true,
        };
        if !cell {
            continue;
        }
        let cell_center = crate::sim::projectile::cell_target_coord(terrain, rx as u16, ry as u16);
        let is_center = (rx, ry) == center_cell;
        let members: Vec<u64> = native_cell_content(
            occupancy,
            terrain_objects,
            resolved_terrain,
            (rx as u16, ry as u16),
        )
        .filter_map(|member| match member {
            crate::sim::occupancy::CellObjectMember::Entity(id) => Some(id),
            crate::sim::occupancy::CellObjectMember::Terrain(_) => None,
        })
        .collect();
        for id in members {
            let Some(entity) = entities.get(id) else {
                continue;
            };
            if entity.category() == crate::map::entities::EntityCategory::Structure {
                let Some(object) = interner.object_type(entity.type_ref(), rules) else {
                    continue;
                };
                if object.invisible_in_game {
                    continue;
                }
                let mut cell_center = cell_center;
                if ignore_height {
                    cell_center.z = coords.z;
                }
                let distance_squared = if is_center {
                    if coords.z.wrapping_sub(cell_center.z) > LEPTONS_PER_LEVEL as i32 {
                        cell_center.distance_from_squared(coords)
                    } else {
                        0.0
                    }
                } else {
                    cell_center.distance_from_squared(coords)
                };
                let limit = if is_center {
                    threshold_squared
                } else {
                    spread_squared
                };
                if distance_squared > limit {
                    continue;
                }
            } else {
                let location =
                    crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
                let location = ProjectileCoord::new(location.x, location.y, location.z);
                if location.distance_from_squared(coords) > spread_squared {
                    continue;
                }
            }

            found.entry(entity.native_unique_id()).or_insert(id);
        }
    }

    let center_on_map = match &cells {
        Some(cells) => matches!(
            cells.lookup(center_cell),
            crate::map::cell_index::NativeCellIdentity::Real(_)
        ),
        None => false,
    };
    let center_cell_ref = center_on_map.then(|| {
        crate::sim::cell_rect::get_cellclass_fallback(
            terrain,
            i32::from(center_cell.0),
            i32::from(center_cell.1),
        )
    });
    let tracked: Vec<u64> = match center_cell_ref {
        Some(cell_ref) if cell_ref.center_coordinate().is_some() => entities
            .airborne_in_query_order(
                &cell_ref,
                spread_cells as i32,
                (session.map_width(), session.map_height()),
            )
            .collect(),
        _ => Vec::new(),
    };
    for id in tracked {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        if !entity.lifecycle.object_alive()
            || !entity.lifecycle.cell_marked()
            || entity.health.current() <= 0
        {
            continue;
        }
        let mut location = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
        if ignore_height {
            location.z = coords.z;
        }
        let location = ProjectileCoord::new(location.x, location.y, location.z);
        let mut distance_squared = location.distance_from_squared(coords);
        if entity.category() == crate::map::entities::EntityCategory::Aircraft {
            distance_squared *= 0.25;
        }
        if distance_squared <= spread_squared {

            found.entry(entity.native_unique_id()).or_insert(id);
        }
    }

    found.into_values().collect()
}

fn target_get_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    target: ProjectileTarget,
) -> Option<ProjectileCoord> {
    let terrain = resolved_terrain;
    let cells = terrain.map(NativeCellQuery::canonical);
    let coord = match target {
        ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => {
            crate::sim::movement::ground_pose::target_get_coords(
                crate::sim::combat::TargetKind::Entity(id),
                entities,
                voxel_anims,
                terrain_objects,
                cells.as_ref(),
            )?
        }
        ProjectileTarget::Cell { rx, ry } => crate::sim::movement::ground_pose::target_get_coords(
            crate::sim::combat::TargetKind::Cell(rx, ry),
            entities,
            voxel_anims,
            terrain_objects,
            cells.as_ref(),
        )?,
        ProjectileTarget::DummyCell => {
            return Some(crate::sim::projectile::dummy_cell_ground_coord(
                &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
            ));
        }
        ProjectileTarget::None => return None,
    };
    Some(ProjectileCoord::new(coord.x, coord.y, coord.z))
}

fn target_coord(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    target: ProjectileTarget,
) -> Option<ProjectileCoord> {
    let terrain = resolved_terrain;
    let coord = match target {
        ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => {
            crate::sim::movement::ground_pose::target_get_target_coords(
                crate::sim::combat::TargetKind::Entity(id),
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
            )?
        }
        ProjectileTarget::Cell { rx, ry } => {
            crate::sim::movement::ground_pose::target_get_target_coords(
                crate::sim::combat::TargetKind::Cell(rx, ry),
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
            )?
        }
        ProjectileTarget::DummyCell => {
            return Some(crate::sim::projectile::dummy_cell_target_coord(
                &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
            ));
        }
        ProjectileTarget::None => return None,
    };
    Some(ProjectileCoord::new(coord.x, coord.y, coord.z))
}

fn target_direction(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    from: ProjectileCoord,
    coords: ProjectileCoord,
) -> u16 {
    let center = match resolved_terrain {
        Some(terrain) => {
            let rx = lepton_to_cell(coords.x) as i16;
            let ry = lepton_to_cell(coords.y) as i16;
            match NativeCellQuery::canonical(terrain).lookup((rx, ry)) {
                crate::map::cell_index::NativeCellIdentity::Real(_) => {
                    crate::sim::projectile::cell_target_coord(Some(terrain), rx as u16, ry as u16)
                }
                crate::map::cell_index::NativeCellIdentity::Dummy => {

                    return facing16_from_delta(0, 0);
                }
            }
        }
        None => coords,
    };
    facing16_from_delta(center.x.wrapping_sub(from.x), center.y.wrapping_sub(from.y))
}

fn splits_projectile_check(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    parent_aa: bool,
    child_type: &crate::rules::projectile_type::ProjectileType,
    target: u64,
    use_weapon_targeting: bool,
) -> bool {
    let in_air = entities.get(target).is_some_and(|entity| {
        crate::sim::movement::air_movement::is_high_flying(entity, terrain, Some((rules, interner)))
    });
    if !use_weapon_targeting {
        return parent_aa || !in_air;
    }
    if !child_type.aa && in_air {
        return false;
    }
    if child_type.aa && !in_air && child_type.phobos_airburst.aa_only {
        return false;
    }
    true
}

fn allowed_splits_target(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    source_id: u64,
    owner_house: InternedId,
    weapon: &WeaponType,
    warhead: &crate::rules::warhead_type::WarheadType,
    target: u64,
    use_weapon_targeting: bool,
) -> bool {
    let Some(entity) = entities.get(target) else {
        return false;
    };
    if !use_weapon_targeting {
        return crate::sim::shield::can_target_house(
            warhead,
            Some(owner_house),
            entity.owner(),
            interner,
            alliances,
            houses,
        );
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !object.legal_target {
        return false;
    }
    let armor = crate::sim::shield::warhead_armor_for_target(interner, rules, entity, warhead);
    if f64::from_bits(warhead.interaction(armor).multiplier().bits()) == 0.0 {
        return false;
    }
    if !crate::sim::combat::can_target_house(
        weapon.can_target_houses(),
        owner_house,
        entity.owner(),
        houses,
        &*alliances,
        interner,
    ) {
        return false;
    }

    let targeting = weapon.weapon_targeting();
    let land = resolved_terrain.and_then(|terrain| {
        terrain
            .cell(entity.position.rx(), entity.position.ry())
            .and_then(|cell| crate::rules::terrain_rules::LandType::from_index(cell.land_type))
    });

    let cell = (entity.position.rx(), entity.position.ry());
    let techno_content = matches!(
        native_cell_content(occupancy, terrain_objects, resolved_terrain, cell).next(),
        Some(crate::sim::occupancy::CellObjectMember::Entity(_))
    );
    if !super::crit::cell_eligible(
        land,
        targeting.can_target,
        Some(techno_content),
        cell_has_bridge_head(resolved_terrain, cell),
    ) || !super::crit::techno_eligible(entity.category(), targeting.can_target)
        || !super::health_in_threshold(
            entity.health.current(),
            object.strength,
            targeting.min_health,
            targeting.max_health,
        )
        || !veterancy_allowed(targeting.veterancy, entity.veterancy.rank_kind())
    {
        return false;
    }
    weapon_attach_effects_allow(
        interner,
        alliances,
        houses,
        weapon,
        Some(entity),
        entities.get(source_id),
        rules,
    )
}

fn veterancy_allowed(flags: AffectedVeterancy, rank: VeterancyRank) -> bool {
    if flags == AffectedVeterancy::ALL {
        return true;
    }
    let bit = match rank {
        VeterancyRank::Elite => AffectedVeterancy::ELITE,
        VeterancyRank::Veteran => AffectedVeterancy::VETERAN,
        VeterancyRank::Rookie => AffectedVeterancy::ROOKIE,
    };
    flags.contains(bit)
}

fn admit_firing_effects(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    main_rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    context: &ChildContext<'_>,
    origin: ProjectileCoord,
    target: ProjectileTarget,
    target_coords: ProjectileCoord,
    velocity: ProjectileVelocity,
) {
    if context.ext.use_firing_effects(context.globals) {
        firing_anim(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *resolved_terrain,
            shared_cell_dummy,
            &mut *overlay_grid,
            &mut *smudge_grid_slot,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            context.weapon,
            origin,
            velocity,
            context.owner_house,
        );
        firing_report(
            &substrate.entities,
            &mut *rng,
            receiver_fixture,
            &mut *sounds,
            rules,
            context.weapon,
            context.source_id,
            origin,
        );
    }

    let effect_to = if context.child_type.inviso && context.child_type.flak_scatter {
        origin
    } else {
        target_coords
    };
    if context.weapon.is_laser {
        super::laser::create_effect(
            session,
            &mut *lifecycle_outputs,
            Some(context.owner_house),
            origin,
            effect_to,
            context.weapon,
        );
    }
    if context.weapon.is_electric_bolt {
        super::electric_bolt::create_effect(
            substrate,
            &*interner,
            terrain_objects,
            main_rng,
            native_unique_ids_slot,
            lifecycle_outputs,
            lifecycle_test_events,
            projectiles,
            waves,
            effect_anims,
            resolved_terrain.as_ref(),
            shared_cell_dummy,
            smudge_grid_slot.as_ref(),
            alpha_shapes,
            session.binary_frame(),
            rules,
            origin,
            effect_to,
            context.weapon,
            None,
        );
    }
    if context.weapon.is_rad_beam {
        let mode = if rules
            .weapon_warhead(context.weapon)
            .is_some_and(|warhead| warhead.temporal)
        {
            super::radiation_beam::CopiedBeamMode::Chrono
        } else {
            super::radiation_beam::CopiedBeamMode::Radiation
        };
        let house = context
            .weapon
            .phobos_beam_is_house_color
            .then_some(context.owner_house);
        super::radiation_beam::create_endpoints(
            &mut *lifecycle_outputs,
            session.binary_frame(),
            rules,
            origin,
            effect_to,
            0,
            mode,
            house,
        );
    }
    if let Some(type_name) = context.weapon.attached_particle_system.as_deref()
        && let Some(type_id) = rules.ps_type_id_by_name(type_name)
    {
        let target_kind = match target {
            ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => {
                Some(crate::sim::combat::TargetKind::Entity(id))
            }
            ProjectileTarget::Cell { rx, ry } => Some(crate::sim::combat::TargetKind::Cell(rx, ry)),
            ProjectileTarget::DummyCell | ProjectileTarget::None => None,
        };
        let _ = spawn_particle_system(
            &mut *substrate,
            &*interner,
            &mut *terrain_objects,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            &mut *waves,
            resolved_terrain.as_ref(),
            smudge_grid_slot.as_ref(),
            &mut *alpha_shapes,
            type_id,
            glam::IVec3::new(origin.x, origin.y, origin.z),
            target_kind,
            (context.source_id != 0).then_some(context.source_id),
            glam::IVec3::new(effect_to.x, effect_to.y, effect_to.z),
            Some(context.owner_house),
            rules,
        );
    }
}

fn firing_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    weapon: &WeaponType,
    origin: ProjectileCoord,
    velocity: ProjectileVelocity,
    owner_house: InternedId,
) {
    let count = weapon.anim.len();
    if count == 0 {
        return;
    }
    let index = if count % 8 == 0 {
        let vx = f64::from_bits(velocity.x.bits());
        let vy = f64::from_bits(velocity.y.bits());
        let angle = f64::from_bits(
            X::store_f64(native_atan2_f32(
                NativeF32Bits::from_bits((vy as f32).to_bits()),
                NativeF32Bits::from_bits((vx as f32).to_bits()),
            ))
            .expect("finite velocity angle")
            .bits(),
        );
        let value = (angle / TAU + 1.5) * count as f64 - (count / 8) as f64 + 0.5;
        (value as i32).rem_euclid(count as i32) as usize
    } else {
        rng.next_range_i32_inclusive(0, count as i32 - 1) as usize
    };
    let Some(type_name) = weapon.anim.get(index) else {
        return;
    };
    let type_id = interner.intern(type_name);
    let coord = crate::sim::anim_class::AnimWorldCoord {
        x: origin.x,
        y: origin.y,
        z: origin.z,
    };
    let (rx, ry, sub_x, sub_y, level) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_id, rx, ry, sub_x, sub_y, level,
        )
    };
    if let Ok(anim) = spawn_anim_at_world(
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
        coord,
    ) {
        let _ = substrate.set_anim_owner_house(anim, owner_house);
    }
}

fn firing_report(
    entities: &EntityStore,
    rng: &mut crate::sim::rng::SimRng,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    rules: &RuleSet,
    weapon: &WeaponType,
    source_id: u64,
    origin: ProjectileCoord,
) {
    let count = weapon.report_count();
    if count <= 0 {
        return;
    }
    let sequence = entities.get(source_id).map_or_else(
        || rng.next_range_i32_inclusive(0, i32::MAX) as u16,
        |source| source.techno_ctor_random_word(),
    );
    let Some(report) = super::world_fire::per_shot_report(weapon, false, sequence) else {
        return;
    };
    if !super::world_receiver::sound_enabled_in(receiver_fixture) {
        return;
    }
    sounds.emit(crate::sim::world::SimSoundEvent::voc_at_world_coord(
        rules.sound_name(report),
        crate::sim::anim_class::AnimWorldCoord {
            x: origin.x,
            y: origin.y,
            z: origin.z,
        },
    ));
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "phobos_airburst_tests.rs"]
mod tests;
