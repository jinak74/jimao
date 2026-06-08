use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
#[cfg(not(feature = "phobos"))]
use crate::sim::radiation::RadiationState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
#[cfg(not(feature = "phobos"))]
use crate::sim::world::gated::ReceiverFixture;

pub(crate) fn apply_foot_radiation(
    world: &mut Simulation,
    rules: &RuleSet,
    stable_id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Option<crate::sim::world::damage_consequences::DamageCommitReceipt> {
    if !radiation_enabled(&world.receiver_fixture) {
        return None;
    }
    if !radiation_delay_admits(world.session.binary_frame(), rules) {
        return None;
    }
    let entity = world.substrate.entities.get(stable_id)?;

    let rad_immune = rules.ares()
        && world
            .interner
            .object_type(entity.type_ref(), rules)
            .and_then(|object| object.promotion_abilities())
            .is_some_and(|abilities| abilities.rad_immune(entity.veterancy.raw()));
    if !matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    ) || !entity.lifecycle.object_alive()
        || rad_immune
        || entity.mover_facts.immune_to_radiation()
        || crate::sim::movement::air_movement::is_high_flying(
            entity,
            world.resolved_terrain.as_ref(),
            Some((rules, &world.interner)),
        )
        || entity.lifecycle.in_limbo()
    {
        return None;
    }
    let cell = foot_radiation_cell(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.terrain_objects,
        world.resolved_terrain.as_ref(),
        stable_id,
    )?;
    #[cfg(not(feature = "phobos"))]
    {
        let crate::sim::cell_rect::CellRef::Real(cell) = cell else {
            return None;
        };

        let level = cell_radiation_level(&world.radiation, rules, cell);
        if level <= 0 {
            return None;
        }
        let warhead = rules.radiation_site_warhead()?;

        let warhead_id = world.interner.intern(&warhead.id);
        let receiver = EntityDamageEvent::direct_receiver(
            stable_id,
            scale_rad_level(level, rules.radiation.level_factor),
            0,
            RAD_NO_ATTACKER,
            None,
            warhead_id,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: true,
            },
        );
        return Some(world.commit_direct_damage_receiver(
            rules,
            overlay_registry,
            receiver,
            effects,
        ));
    }
    #[cfg(feature = "phobos")]
    {

        let mut groups: Vec<(
            Option<String>,
            crate::rules::phobos_radiation::EffectiveRadiation<'_>,
            Vec<((u16, u16), f64)>,
        )> = Vec::new();
        if let crate::sim::cell_rect::CellRef::Real(cell) = cell {
            for (site_center, level) in world.radiation.cell_site_levels((cell.rx, cell.ry)) {
                if !(level > 0.0) {
                    continue;
                }
                let Some(site) = world.radiation.site_at(site_center) else {
                    continue;
                };
                let effective =
                    crate::rules::phobos_radiation::effective_radiation(rules, site.rad_type());
                if rules.warhead(effective.site_warhead).is_none() {
                    continue;
                }
                #[cfg(feature = "phobos")]
                {
                    if !rules.radiation.use_global_rad_application_delay
                        && (effective.application_delay <= 0
                            || !world
                                .session
                                .binary_frame()
                                .is_multiple_of(effective.application_delay as u32))
                    {
                        continue;
                    }
                }
                let bound = site.rad_type().map(str::to_owned);
                if let Some(group) = groups
                    .iter_mut()
                    .find(|(name, _, _)| name.as_deref() == bound.as_deref())
                {
                    group.2.push((site_center, level));
                } else {
                    groups.push((bound, effective, vec![(site_center, level)]));
                }
            }
        }

        let mut last_receipt = None;
        'groups: for (_, effective, mut sites) in groups {

            sites.sort_by(|left, right| {
                right
                    .1
                    .partial_cmp(&left.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut level_sum = 0_i32;
            for (site_center, level) in sites {
                let remain = effective.level_max - level_sum;
                let (level, damage) = rad_damage(level, remain, effective.level_factor);
                let Some(warhead) = rules.warhead(effective.site_warhead) else {
                    continue;
                };
                let warhead_id = world.interner.intern(&warhead.id);

                let (attacker, source_house) =
                    world
                        .radiation
                        .site_at(site_center)
                        .map_or((RAD_NO_ATTACKER, None), |site| {
                            (
                                site.invoker().unwrap_or(RAD_NO_ATTACKER),
                                site.firing_house(),
                            )
                        });

                #[cfg(feature = "phobos")]
                let detonate = effective.site_warhead_detonate;
                #[cfg(not(feature = "phobos"))]
                let detonate = false;
                if detonate {
                    let Some(coord) = object_get_coords(
                        &world.substrate.entities,
                        &world.substrate.voxel_anims,
                        &world.terrain_objects,
                        world.resolved_terrain.as_ref(),
                        stable_id,
                    ) else {
                        continue;
                    };
                    let impact = ProjectileCoord::new(coord.x, coord.y, coord.z);
                    let receipt = apply_area_damage(
                        world,
                        rules,
                        overlay_registry,
                        impact,
                        damage,
                        warhead,
                        true,
                        (attacker, source_house, warhead_id),
                        effects,
                    );
                    #[cfg(not(feature = "phobos"))]
                    let _ = receipt;
                    #[cfg(feature = "phobos")]
                    if effective.site_warhead_detonate_full {

                        let ignore_units = warhead
                            .phobos_anim
                            .conventional_ignore_units(&rules.phobos_warhead_anim);
                        let land = crate::sim::combat::detonation_anim::bullet_land(
                            &world.substrate.occupancy,
                            &world.substrate.entities,
                            &world.interner,
                            &world.terrain_objects,
                            world.resolved_terrain.as_ref(),
                            &world.shared_cell_dummy,
                            rules,
                            impact,
                            false,
                            receipt.area_result == AreaDamageResult::ReceiverDispatched,
                            ignore_units,
                        );
                        let selection = crate::sim::combat::detonation_anim::select_with_context(
                            &mut world.interner,
                            &mut world.scenario_rng,
                            world.resolved_terrain.as_ref(),
                            &world.shared_cell_dummy,
                            &world.lightning_storm,
                            rules,
                            warhead,
                            damage,
                            land,
                            impact,
                            receipt.crit_active,
                        );
                        if receipt.area_result == AreaDamageResult::IronCurtain {
                            if !rules.general.weapon_nullify_anim.is_empty() {
                                let type_id =
                                    world.interner.intern(&rules.general.weapon_nullify_anim);
                                let effect = crate::sim::combat::detonation_anim::placed_effect(
                                    type_id, impact,
                                );
                                crate::sim::world::damage_consequences::admit_explosion_effect(
                                    world.object_placement_scope_depth(),
                                    &mut world.substrate,
                                    &mut world.interner,
                                    &mut world.terrain_objects,
                                    &world.ore_growth_config,
                                    &mut world.ore_growth_state,
                                    &world.session,
                                    &mut world.scenario_rng,
                                    &mut world.native_unique_ids,
                                    &mut world.lifecycle_test_events,
                                    &mut world.sound_events,
                                    &mut world.projectiles,
                                    &mut world.waves,
                                    &mut world.houses,
                                    &world.effect_anims,
                                    &mut world.resolved_terrain,
                                    &world.shared_cell_dummy,
                                    &mut world.overlay_grid,
                                    &mut world.smudge_grid,
                                    &mut world.dirty_cells,
                                    &mut world.alpha_shapes,
                                    rules,
                                    effect,
                                );
                            }
                        } else if let Some(selection) = selection {
                            for effect in crate::sim::combat::detonation_anim::bullet_effects(
                                world.playfield_bounds(),
                                world.playfield_size_height(),
                                &mut world.substrate.entities,
                                &mut world.interner,
                                &mut world.scenario_rng,
                                &mut world.warhead_anim_runtime,
                                &mut world.houses,
                                world.resolved_terrain.as_ref(),
                                &world.shared_cell_dummy,
                                rules,
                                warhead,
                                warhead_id,
                                selection,
                                false,
                                impact,
                                attacker,
                                receipt.crit_active,
                                source_house,
                            ) {
                                crate::sim::world::damage_consequences::admit_explosion_effect(
                                    world.object_placement_scope_depth(),
                                    &mut world.substrate,
                                    &mut world.interner,
                                    &mut world.terrain_objects,
                                    &world.ore_growth_config,
                                    &mut world.ore_growth_state,
                                    &world.session,
                                    &mut world.scenario_rng,
                                    &mut world.native_unique_ids,
                                    &mut world.lifecycle_test_events,
                                    &mut world.sound_events,
                                    &mut world.projectiles,
                                    &mut world.waves,
                                    &mut world.houses,
                                    &world.effect_anims,
                                    &mut world.resolved_terrain,
                                    &world.shared_cell_dummy,
                                    &mut world.overlay_grid,
                                    &mut world.smudge_grid,
                                    &mut world.dirty_cells,
                                    &mut world.alpha_shapes,
                                    rules,
                                    effect,
                                );
                            }
                        }
                    }
                } else {
                    let receiver = EntityDamageEvent::direct_receiver(
                        stable_id,
                        damage,
                        0,
                        attacker,
                        source_house,
                        warhead_id,
                        ReceiverCallFlags {
                            ignore_defenses: false,
                            arg6: true,
                        },
                    );

                    last_receipt = Some(world.commit_direct_damage_receiver(
                        rules,
                        overlay_registry,
                        receiver,
                        effects,
                    ));
                }
                if !world
                    .substrate
                    .entities
                    .get(stable_id)
                    .is_some_and(|entity| entity.lifecycle.object_alive())
                {
                    break 'groups;
                }
                if level >= remain {
                    break;
                }
                level_sum += level;
            }
        }
        last_receipt
    }
}

#[cfg(feature = "phobos")]
fn rad_damage(level: f64, remain: i32, factor: f64) -> (i32, i32) {
    let level = crate::sim::radiation::clamp_level(level, remain);
    (level, scale_rad_level(level, factor))
}

fn scale_rad_level(level: i32, factor: f64) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
    X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(level),
        X87::load_f64(NativeF64Bits::from_bits(factor.to_bits())),
    ))
}

#[cfg(feature = "phobos")]
pub(crate) fn apply_building_radiation(
    world: &mut Simulation,
    rules: &RuleSet,
    stable_id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Option<crate::sim::world::damage_consequences::DamageCommitReceipt> {
    if !radiation_enabled(&world.receiver_fixture) {
        return None;
    }
    let (origin, foundation, exempt) = {
        let entity = world.substrate.entities.get(stable_id)?;
        if entity.category() != EntityCategory::Structure
            || !entity.lifecycle.object_alive()
            || entity.lifecycle.in_limbo()
            || entity.is_warped_out()
            || entity.ai_frozen()
        {
            return None;
        }
        let object = world.object_type(entity.type_ref(), rules)?;
        (
            (entity.position.rx(), entity.position.ry()),
            &object.foundation,
            object.immune_to_radiation,
        )
    };
    if exempt {
        return None;
    }
    let frame = world.session.binary_frame();

    if rules.radiation.use_global_rad_application_delay {
        let delay = rules.radiation.application_delay_building;
        if delay <= 0 || !frame.is_multiple_of(delay as u32) {
            return None;
        }
    }
    let mut last_receipt = None;
    'cells: for cell in crate::sim::crew_survival::foundation_cells(origin.0, origin.1, foundation)
    {
        let mut groups: Vec<(
            Option<String>,
            crate::rules::phobos_radiation::EffectiveRadiation<'_>,
            Vec<((u16, u16), f64)>,
        )> = Vec::new();
        for (site_center, level) in world.radiation.cell_site_levels(cell) {
            if !(level > 0.0) {
                continue;
            }
            let Some(site) = world.radiation.site_at(site_center) else {
                continue;
            };
            let effective =
                crate::rules::phobos_radiation::effective_radiation(rules, site.rad_type());
            if rules.warhead(effective.site_warhead).is_none() {
                continue;
            }
            if !rules.radiation.use_global_rad_application_delay {
                let delay = effective.application_delay_building;
                if delay <= 0 || !frame.is_multiple_of(delay as u32) {
                    continue;
                }
            }
            let bound = site.rad_type().map(str::to_owned);
            if let Some(group) = groups
                .iter_mut()
                .find(|(name, _, _)| name.as_deref() == bound.as_deref())
            {
                group.2.push((site_center, level));
            } else {
                groups.push((bound, effective, vec![(site_center, level)]));
            }
        }
        for (_, effective, mut sites) in groups {

            sites.sort_by(|left, right| {
                right
                    .1
                    .partial_cmp(&left.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut level_sum = 0_i32;
            for (_, level) in sites {
                let remain = effective.level_max - level_sum;
                let (level, damage) = rad_damage(level, remain, effective.level_factor);
                let Some(warhead) = rules.warhead(effective.site_warhead) else {
                    continue;
                };
                let warhead_id = world.interner.intern(&warhead.id);
                let receiver = EntityDamageEvent::direct_receiver(
                    stable_id,
                    damage,
                    0,
                    RAD_NO_ATTACKER,
                    None,
                    warhead_id,
                    ReceiverCallFlags {
                        ignore_defenses: false,
                        arg6: true,
                    },
                );
                last_receipt = Some(world.commit_direct_damage_receiver(
                    rules,
                    overlay_registry,
                    receiver,
                    effects,
                ));
                if !world
                    .substrate
                    .entities
                    .get(stable_id)
                    .is_some_and(|entity| entity.lifecycle.object_alive())
                {
                    break 'cells;
                }
                if level >= remain {
                    break;
                }
                level_sum += level;
            }
        }
    }
    last_receipt
}

fn radiation_delay_admits(binary_frame: u32, rules: &RuleSet) -> bool {
    let shared = binary_frame.is_multiple_of(rules.radiation.application_delay as u32);
    #[cfg(feature = "phobos")]
    return !rules.radiation.use_global_rad_application_delay || shared;
    #[cfg(not(feature = "phobos"))]
    shared
}

fn foot_radiation_cell<'w>(
    entities: &'w EntityStore,
    voxel_anims: &'w VoxelAnimStore,
    terrain_objects: &'w TerrainObjectStore,
    terrain: Option<&'w ResolvedTerrainGrid>,
    stable_id: u64,
) -> Option<crate::sim::cell_rect::CellRef<'w>> {
    let coord = object_get_coords(entities, voxel_anims, terrain_objects, terrain, stable_id)?;
    Some(crate::sim::cell_rect::get_cellclass_fallback(
        terrain,
        coord.x / 256,
        coord.y / 256,
    ))
}

#[cfg(not(feature = "phobos"))]
fn cell_radiation_level(
    radiation: &RadiationState,
    rules: &RuleSet,
    cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
) -> i32 {
    radiation.damaging_level((cell.rx, cell.ry), rules.radiation.level_max)
}

#[cfg(not(feature = "phobos"))]
pub(crate) fn radiation_reaches_foot(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    receiver_fixture: &ReceiverFixture,
    terrain: Option<&ResolvedTerrainGrid>,
    radiation: &crate::sim::radiation::RadiationState,
    binary_frame: u32,
    rules: &RuleSet,
    stable_id: u64,
) -> bool {
    radiation_enabled(receiver_fixture)
        && radiation_delay_admits(binary_frame, rules)
        && matches!(
            foot_radiation_cell(entities, voxel_anims, terrain_objects, terrain, stable_id),
            Some(crate::sim::cell_rect::CellRef::Real(cell))
                if cell_radiation_level(radiation, rules, cell) > 0
        )
}
