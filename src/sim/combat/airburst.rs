use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::projectile::{ProjectileDetonation, ProjectilePayload, ProjectileTarget};
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;

#[cfg_attr(
    feature = "phobos",
    expect(dead_code, reason = "Phobos owns Airburst=")
)]
pub(super) fn emit(world: &mut Simulation, rules: &RuleSet, detonation: &ProjectileDetonation) {
    if rules.ares() {
        ares_emit(world, rules, detonation);
    } else {
        stock_emit(world, rules, detonation);
    }
}

#[cfg_attr(
    feature = "phobos",
    expect(dead_code, reason = "Phobos owns Airburst=")
)]
fn stock_emit(world: &mut Simulation, rules: &RuleSet, detonation: &ProjectileDetonation) {
    if crate::rules::PHOBOS_ENABLED {
        return;
    }

    let Some(parent) = world.projectiles.get(detonation.projectile_id) else {
        return;
    };
    let location = parent.position();
    let Some(kind) = parent
        .payload()
        .projectile_type()
        .and_then(|id| world.interner.projectile_type(id, rules))
        .filter(|kind| kind.airburst)
    else {
        return;
    };
    let Some(weapon) = kind
        .airburst_weapon
        .as_deref()
        .and_then(|id| rules.weapon(id))
    else {
        return;
    };
    let Some(child) = rules.weapon_projectile(weapon) else {
        return;
    };
    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return;
    };
    let Some(terrain) = world.resolved_terrain.as_ref() else {
        return;
    };
    let center = NativeCellQuery::canonical(terrain).lookup_world(location.x, location.y);
    for direction in 0..9 {
        let target = {
            let cells = NativeCellQuery::canonical(world.resolved_terrain.as_ref().unwrap());
            let cell = cells.neighbor(center, direction);
            match cell {
                NativeCellIdentity::Real(_) => {
                    let (x, y) = cells.coord(cell);
                    ProjectileTarget::Cell {
                        rx: x as u16,
                        ry: y as u16,
                    }
                }
                NativeCellIdentity::Dummy => ProjectileTarget::DummyCell,
            }
        };

        let live = world.projectiles.current_detonation(*detonation);
        let native_unique_id = next_native_runtime_id(&mut world.native_unique_ids);
        let bullet_id = world.substrate.allocate_stable_id();
        let payload = ProjectilePayload::new(
            weapon.damage,
            world.interner.intern(&warhead.id),
            Some(world.interner.intern(&child.id)),
            false,
        );

        let velocity = crate::sim::projectile::launch::airburst_launch_velocity(
            weapon.speed,
            &mut world.scenario_rng,
        );
        if let Some(bullet) = super::FiredBullet::launched(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
            &world.shared_cell_dummy,
            rules,
            native_unique_id,
            live.source_id,
            target,
            payload,
            50,
            location,
            velocity,
        ) {
            super::admit_fired_bullet(world, rules, weapon, bullet_id, bullet);
        }
    }
}

#[cfg_attr(
    feature = "phobos",
    expect(dead_code, reason = "Phobos owns Airburst=")
)]
fn ares_emit(world: &mut Simulation, rules: &RuleSet, detonation: &ProjectileDetonation) {
    let Some(parent) = world.projectiles.get(detonation.projectile_id) else {
        return;
    };
    let location = parent.position();
    let Some(kind) = parent
        .payload()
        .projectile_type()
        .and_then(|id| world.interner.projectile_type(id, rules))
        .filter(|kind| kind.airburst_arm())
    else {
        return;
    };
    let Some(weapon) = kind
        .airburst_weapon
        .as_deref()
        .and_then(|id| rules.weapon(id))
    else {
        return;
    };
    let Some(child) = weapon
        .projectile
        .as_deref()
        .and_then(|id| rules.projectile(id))
    else {
        return;
    };
    let Some(warhead) = weapon.warhead.as_deref().and_then(|id| rules.warhead(id)) else {
        return;
    };
    let ext = &kind.bullet_type_ext;
    let splits = ext.splits;

    let live = world.projectiles.current_detonation(*detonation);
    let firer = live.source_id;
    let firer_house = world
        .substrate
        .entities
        .get(firer)
        .map(|entity| entity.owner());
    let destination = if ext.around_target.unwrap_or(splits) {
        target_get_coords(
            &world.substrate.entities,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
            live.target,
        )
        .unwrap_or(location)
    } else {
        location
    };
    let center = (destination.x / 256, destination.y / 256);

    let mut targets = Vec::new();
    let cluster = if !splits {
        targets = cell_range(
            world.resolved_terrain.as_ref(),
            center,
            f64::from_bits(ext.airburst_spread.bits()),
        );
        targets.len()
    } else {
        let defaults = crate::rules::ares_warhead::AresWarheadRules::default();
        let affects = warhead.ares_rules().unwrap_or(&defaults);
        let terrain = world.resolved_terrain.as_ref();
        for candidate in world.substrate.entities.values_sorted() {
            if !candidate.in_playfield()
                || !candidate.lifecycle.cell_marked()
                || candidate.health.current() <= 0
                || (!ext.retarget_self && candidate.stable_id() == firer)
            {
                continue;
            }
            let allied = firer_house.is_some_and(|house| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(&world.house_alliances),
                    &world.interner,
                    house,
                    candidate.owner(),
                )
            });
            if !affects.can_affect_house(
                firer_house.is_some(),
                firer_house == Some(candidate.owner()),
                allied,
                warhead.affects_allies,
            ) {
                continue;
            }
            let at = crate::sim::movement::ground_pose::object_get_coords(candidate, terrain);
            let (dx, dy, dz) = (
                i64::from(destination.x) - i64::from(at.x),
                i64::from(destination.y) - i64::from(at.y),
                i64::from(destination.z) - i64::from(at.z),
            );

            if dx * dx + dy * dy + dz * dz >= 1280 * 1280 {
                continue;
            }
            if child.aa
                || !crate::sim::movement::air_movement::is_high_flying(
                    candidate,
                    terrain,
                    Some((rules, &world.interner)),
                )
            {
                targets.push(ProjectileTarget::Entity(candidate.stable_id()));
            }
        }
        let cluster = usize::try_from(kind.cluster).unwrap_or(0);
        while targets.len() < cluster {
            let x = world.scenario_rng.next_range_i32_inclusive(-3, 3);
            let y = world.scenario_rng.next_range_i32_inclusive(-3, 3);
            let cell = (
                (center.0 as i16).wrapping_add(x as i16),
                (center.1 as i16).wrapping_add(y as i16),
            );
            targets.push(
                map_cell_target(world.resolved_terrain.as_ref(), cell)
                    .unwrap_or(ProjectileTarget::DummyCell),
            );
        }
        cluster
    };

    for index in 0..cluster {
        let target = if !splits {
            targets[index]
        } else {
            let accuracy = f64::from_bits(ext.retarget_accuracy.bits());
            if live.target != ProjectileTarget::None
                && accuracy >= world.scenario_rng.random_double()
            {
                live.target
            } else {
                let last = targets.len() as i32 - 1;
                let mut pick = world.scenario_rng.next_range_i32_inclusive(0, last) as usize;
                if targets[pick] == ProjectileTarget::Entity(firer)
                    && world.scenario_rng.random_double() > 0.5
                {
                    pick = world.scenario_rng.next_range_i32_inclusive(0, last) as usize;
                }
                targets.swap_remove(pick)
            }
        };
        if target != ProjectileTarget::None {
            spawn_ares_child(
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                world.resolved_terrain.as_ref(),
                &world.shared_cell_dummy,
                rules,
                weapon,
                child,
                warhead,
                firer,
                target,
                location,
            );

            world.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::empty());
        }
    }
}

#[cfg_attr(
    feature = "phobos",
    expect(dead_code, reason = "Phobos owns Airburst=")
)]
fn spawn_ares_child(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    weapon: &crate::rules::weapon_type::WeaponType,
    child: &crate::rules::projectile_type::ProjectileType,
    warhead: &crate::rules::warhead_type::WarheadType,
    firer: u64,
    target: ProjectileTarget,
    location: crate::sim::projectile::ProjectileCoord,
) {
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    let bullet_id = substrate.allocate_stable_id();
    let payload = ProjectilePayload::new(
        weapon.damage,
        interner.intern(&warhead.id),
        Some(interner.intern(&child.id)),
        weapon.bright,
    );

    let payload = if rules.ares_form() {
        payload.with_ares_range(child.ranged.then_some(weapon.ares_projectile_range))
    } else {
        payload
    };

    let velocity =
        crate::sim::projectile::launch::ares_airburst_launch_velocity(weapon.speed, &mut *rng);
    if let Some(bullet) = super::FiredBullet::launched(
        &substrate.entities,
        &*interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        native_unique_id,
        firer,
        target,
        payload,
        weapon.speed,
        location,
        velocity,
    ) {

        substrate
            .call_follow_ups
            .admit_bullet(interner, weapon, bullet_id, bullet);
    }
}

#[cfg_attr(
    feature = "phobos",
    expect(dead_code, reason = "Phobos owns Airburst=")
)]
fn target_get_coords(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: ProjectileTarget,
) -> Option<crate::sim::projectile::ProjectileCoord> {
    let terrain = resolved_terrain;
    match target {
        ProjectileTarget::Entity(id) => {
            let at =
                crate::sim::movement::ground_pose::object_get_coords(entities.get(id)?, terrain);
            Some(crate::sim::projectile::ProjectileCoord::new(
                at.x, at.y, at.z,
            ))
        }
        ProjectileTarget::Cell { rx, ry } => {
            Some(crate::sim::projectile::cell_ground_coord(terrain, rx, ry))
        }
        ProjectileTarget::Terrain(id) => Some(terrain_objects.objects().get(&id)?.world_coord()),
        ProjectileTarget::DummyCell | ProjectileTarget::None => None,
    }
}

#[cfg_attr(
    feature = "phobos",
    expect(dead_code, reason = "Phobos owns Airburst=")
)]
fn cell_range(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    center: (i32, i32),
    radius: f64,
) -> Vec<ProjectileTarget> {
    let half = (radius + 0.99).floor();
    if !half.is_finite() || half < 0.0 {
        return Vec::new();
    }
    let half = half.min(f64::from(0x200)) as i32;
    let range = half * 2 + 1;
    let (width, height) = resolved_terrain.map_or((0x200, 0x200), |terrain| {
        (i32::from(terrain.width()), i32::from(terrain.height()))
    });
    let left = (center.0 - half).max(0);
    let top = (center.1 - half).max(0);
    let right = (center.0 - half + range).min(width - 1);
    let bottom = (center.1 - half + range).min(height - 1);
    let radius_squared = radius * radius;
    let mut cells = Vec::new();
    for y in top..=bottom {
        for x in left..=right {
            let (dx, dy) = (f64::from(x - center.0), f64::from(y - center.1));
            if dx * dx + dy * dy > radius_squared {
                continue;
            }
            if let Some(target) = map_cell_target(resolved_terrain, (x as i16, y as i16)) {
                cells.push(target);
            }
        }
    }
    cells
}

#[cfg_attr(
    feature = "phobos",
    expect(dead_code, reason = "Phobos owns Airburst=")
)]
fn map_cell_target(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
) -> Option<ProjectileTarget> {
    let Some(terrain) = resolved_terrain else {
        return Some(ProjectileTarget::Cell {
            rx: cell.0 as u16,
            ry: cell.1 as u16,
        });
    };
    match NativeCellQuery::canonical(terrain).lookup(cell) {
        NativeCellIdentity::Real(_) => Some(ProjectileTarget::Cell {
            rx: cell.0 as u16,
            ry: cell.1 as u16,
        }),
        NativeCellIdentity::Dummy => None,
    }
}

#[cfg(all(test, tests_sim_combat_a_c))]
#[path = "airburst_tests.rs"]
mod tests;
