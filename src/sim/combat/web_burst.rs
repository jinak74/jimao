use super::*;
use crate::sim::particles::spawn::spawn_particle_in_system;
use crate::sim::particles::spawn::spawn_particle_system;

#[allow(clippy::too_many_arguments)]
pub(super) fn commit_web_burst(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    detonation: &ProjectileDetonation,
    warhead: &WarheadType,
    web: &crate::rules::warhead_type::WarheadWeb,
    out: &mut CombatEmit,
    pings: &mut Vec<UnderAttackEvent>,
) {
    use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};
    let radius = web.radius;
    let reach = radius.wrapping_mul(radius);
    let center = bullet_location(&world.projectiles, detonation).0;
    let (cx, cy) = (center.x / 256, center.y / 256);

    let z_band = 3 * GROUND_LEVEL_HEIGHT_LEPTONS;
    let particle_type = warhead
        .particle_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name));
    let (width, height) = world
        .resolved_terrain
        .as_ref()
        .map_or((u16::MAX, u16::MAX), |terrain| {
            (terrain.width(), terrain.height())
        });

    let rows = radius.wrapping_neg().max(-cy)..=radius.min(i32::from(height) - 1 - cy);
    for dy in rows {
        let columns = radius.wrapping_neg().max(-cx)..=radius.min(i32::from(width) - 1 - cx);
        for dx in columns {
            if dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy)) > reach {
                continue;
            }
            let (rx, ry) = ((cx + dx) as u16, (cy + dy) as u16);
            let mut coord = crate::sim::components::DriveCoord::cell(rx, ry, 0);
            let mut deck = false;
            if let Some(terrain) = world.resolved_terrain.as_ref() {
                let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                let Some(index) = terrain.native_fixed_cell_index(rx as i16, ry as i16) else {
                    continue;
                };
                let cell = crate::map::cell_index::NativeCellIdentity::Real(index);
                coord.z = crate::sim::movement::ground_pose::query_ground_height(&cells, coord)
                    .unwrap_or(0);
                if coord.z.wrapping_sub(detonation.impact.z).wrapping_abs() >= z_band {
                    deck = true;
                    if cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
                        coord.z = crate::sim::movement::ground_pose::deck_surface_z(
                            &cells, cell, coord.z,
                        );
                    }
                }
            } else if coord.z.wrapping_sub(detonation.impact.z).wrapping_abs() >= z_band {
                deck = true;
                coord.z += BRIDGE_DECK_HEIGHT_LEPTONS;
            }
            let point = glam::IVec3::new(coord.x, coord.y, coord.z);
            if let Some(type_id) = particle_type
                && let Some(system) = spawn_particle_system(
                    &mut world.substrate,
                    &world.interner,
                    &mut world.terrain_objects,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    world.resolved_terrain.as_ref(),
                    world.smudge_grid.as_ref(),
                    &mut world.alpha_shapes,
                    type_id,
                    point,
                    None,
                    None,
                    glam::IVec3::ZERO,
                    None,
                    rules,
                )
            {
                spawn_particle_in_system(
                    &mut world.substrate,
                    &mut world.scenario_rng,
                    &mut world.native_unique_ids,
                    world.resolved_terrain.as_ref(),
                    &mut world.alpha_shapes,
                    system,
                    point,
                    point,
                    rules,
                );
            }
            let layer = if deck {
                crate::sim::movement::locomotor::MovementLayer::Bridge
            } else {
                crate::sim::movement::locomotor::MovementLayer::Ground
            };
            let Some(occupants) = world.substrate.occupancy.get(rx, ry) else {
                continue;
            };
            for id in occupants.snapshot_layer(layer) {
                if world.substrate.entities.get(id).is_some_and(|object| {
                    object.is_object_alive()
                        && !object.lifecycle.in_limbo()
                        && object.health.current() > 0
                }) {
                    let hit = EntityDamageEvent::direct_receiver(
                        id,
                        0,
                        0,
                        RAD_NO_ATTACKER,
                        None,
                        detonation.payload.warhead,
                        ReceiverCallFlags {
                            ignore_defenses: false,
                            arg6: false,
                        },
                    );
                    let (death, _) = commit_receiver(
                        world,
                        run,
                        combat_aoe::AreaDamageReceiver::Entity(hit),
                        rules,
                        overlay_registry,
                        pings,
                    );
                    out.effects.append(death);
                }
            }
        }
    }
}
