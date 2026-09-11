use glam::IVec3;

use super::{FrameEffects, SimSoundEvent, Simulation, UninitContext};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::voxel_anim_type::VoxelAnimTypeId;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::bounce_landing_deck_z;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::bounce::BounceOutcome;
use crate::sim::combat::{
    CombatLightRequest, DamageWriteback, EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags,
    TerrainDamageEvent, world_receiver,
};
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{object_center_xy, position_world_xy};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimAiStep;
use crate::sim::voxel_anim::VoxelTypeDamage;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::cell_content::next_cell_object;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::sim_map_services::publish_tiberium_cells;
use crate::sim::world::sim_object_admission::emit_debris_voxel;
use crate::sim::world::techno_ai::bounce_cell_is_water;
use crate::sim::world::trigger_camera::trigger_waypoint_coord;

#[derive(Clone, Copy)]
pub(crate) enum BounceContactDamage {
    Anim(i32),

    VoxelType(VoxelAnimTypeId),

    AresVoxel(i32),
}

impl Simulation {

    pub fn voxel_type_damage(&self, type_id: VoxelAnimTypeId, rules: &RuleSet) -> i32 {
        voxel_type_damage(&self.voxel_type_damage, type_id, rules)
    }
}

pub fn voxel_type_damage(
    voxel_type_damage: &VoxelTypeDamage,
    type_id: VoxelAnimTypeId,
    rules: &RuleSet,
) -> i32 {
    voxel_type_damage.get(type_id, rules.voxel_anim_type(type_id).damage)
}

pub(crate) fn write_voxel_type_damage(
    voxel_type_damage: &mut VoxelTypeDamage,
    type_id: VoxelAnimTypeId,
    value: i32,
    rules: &RuleSet,
) {
    let kind = rules.voxel_anim_type(type_id);
    voxel_type_damage.set(type_id, &kind.name, value, kind.damage);
}

impl Simulation {

    pub fn voxel_type_damage_entries(&self) -> impl Iterator<Item = (VoxelAnimTypeId, i32)> + '_ {
        self.voxel_type_damage.entries()
    }

    pub fn voxel_type_damage_identity_entries(
        &self,
    ) -> impl Iterator<Item = (VoxelAnimTypeId, &str, i32)> + '_ {
        self.voxel_type_damage.identity_entries()
    }

    pub fn retire_voxel_type_damage(&mut self) -> Vec<(String, i32)> {
        self.voxel_type_damage.take()
    }
}

pub(crate) fn trigger_play_voxel_anim_at_waypoint(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_index: i32,
    waypoint: i32,
) -> bool {
    let Some(type_id) = u32::try_from(type_index)
        .ok()
        .filter(|&index| (index as usize) < rules.voxel_anim_type_count())
        .map(VoxelAnimTypeId)
    else {
        return false;
    };
    let Some([x, y, z]) = trigger_waypoint_coord(session, resolved_terrain.as_ref(), waypoint)
    else {
        return false;
    };
    if let Err(error) = emit_debris_voxel(
        substrate,
        interner,
        terrain_objects,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        resolved_terrain,
        smudge_grid,
        alpha_shapes,
        type_id,
        rules.voxel_anim_type(type_id),
        None,
        IVec3::new(x, y, z),
        true,
        &mut Vec::new(),
        rules,
    ) {
        log::warn!("trigger voxel anim {type_index} left the supported launch domain: {error}");
    }
    true
}

impl Simulation {

    pub fn visit_voxel_anim(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, RuntimeOverlayError> {
        let Some(debris) = self.substrate.voxel_anims.get_mut(id) else {
            return Ok(false);
        };
        if !debris.lifecycle().object_alive() {
            return Ok(false);
        }
        let step = debris.begin_ai_visit();
        let type_id = debris.type_id();
        let mut context = UninitContext::new(rules).with_effects(effects);
        match step {
            VoxelAnimAiStep::Delete => {
                self.uninit_with_context(id, context);
                return Ok(false);
            }
            VoxelAnimAiStep::Expire => {

                let changed = self.voxel_anim_expiry(id, rules, context.effects());
                self.uninit_with_context(id, context);
                return Ok(changed);
            }
            VoxelAnimAiStep::Flight => {}
        }

        let mut body = self.substrate.voxel_anims.get(id).unwrap().bounce();
        let outcome = {
            let terrain = super::bounce_terrain::ResolvedBounceTerrain {
                occupancy: &self.substrate.occupancy,
                entities: &self.substrate.entities,
                interner: &self.interner,
                terrain: self.resolved_terrain.as_ref(),
                overlays: self.overlay_grid.as_ref(),
                rules,
            };
            body.update(&terrain)
        };

        let outcome = outcome.and_then(|outcome| {
            if rules.voxel_anim_type(type_id).is_meteor {
                body.compensate_meteor_gravity()?;
            }
            Ok(outcome)
        });
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                log::warn!("voxel debris {id} left the supported bounce domain: {error}");
                self.uninit_with_context(id, context);
                return Ok(false);
            }
        };
        self.substrate
            .voxel_anims
            .get_mut(id)
            .unwrap()
            .replace_bounce(body);

        let mut changed = false;
        match outcome {
            BounceOutcome::Falling => {}
            BounceOutcome::Stopped => {
                self.substrate
                    .voxel_anims
                    .get_mut(id)
                    .unwrap()
                    .stop_flight();
            }
            BounceOutcome::Bounced => {
                let old_location = self.substrate.voxel_anims.get(id).unwrap().world_coord();

                if bounce_cell_is_water(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.interner,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    old_location,
                    rules,
                ) {
                    self.substrate
                        .voxel_anims
                        .get_mut(id)
                        .unwrap()
                        .stop_flight();
                } else {
                    let kind = rules.voxel_anim_type(type_id);
                    if let Some(name) = kind.bounce_anim.as_deref() {
                        spawn_named_anim(
                            self.object_placement_scope_depth(),
                            &mut self.substrate,
                            &mut self.interner,
                            &mut self.terrain_objects,
                            &self.ore_growth_config,
                            &mut self.ore_growth_state,
                            &self.session,
                            &mut self.scenario_rng,
                            &mut self.native_unique_ids,
                            &mut self.lifecycle_test_events,
                            &mut self.sound_events,
                            &mut self.projectiles,
                            &mut self.waves,
                            &mut self.resolved_terrain,
                            &self.shared_cell_dummy,
                            &mut self.overlay_grid,
                            &mut self.smudge_grid,
                            &mut self.dirty_cells,
                            &mut self.alpha_shapes,
                            rules,
                            name,
                            anim_coord(old_location),
                            0,
                            0x600,
                            0,
                        );
                    }

                    if let Some(sound) = kind.bounce_sound.as_deref() {
                        self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                            rules.sound_name(sound),
                            anim_coord(old_location),
                        ));
                    }

                    let source = if rules.ares() {
                        let damage = voxel_type_damage(&self.voxel_type_damage, type_id, rules);
                        (kind.damage_radius >= 0 && damage != 0 && kind.warhead.is_some())
                            .then_some(BounceContactDamage::AresVoxel(damage))
                    } else {
                        Some(BounceContactDamage::VoxelType(type_id))
                    };
                    if let Some(source) = source {
                        let warhead = kind
                            .warhead
                            .as_deref()
                            .map(|name| self.interner.intern(name));
                        changed |= self.apply_bounce_contact_damage(
                            body.position_leptons(),
                            kind.damage_radius,
                            source,
                            warhead,
                            rules,
                            effects,
                        );
                    }
                }
            }
        }

        if let Some(debris) = self.substrate.voxel_anims.get_mut(id) {
            debris.finish_flight();
        }
        Ok(changed)
    }

    fn voxel_anim_expiry(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let debris = self.substrate.voxel_anims.get(id).unwrap();
        let type_id = debris.type_id();
        let location = debris.world_coord();
        let impact = debris.bounce().position_leptons();
        let kind = rules.voxel_anim_type(type_id);
        let water = bounce_cell_is_water(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            location,
            rules,
        );
        let above = location.z
            >= bounce_landing_deck_z(
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                location,
            );
        if water && !above {
            if kind.is_meteor {

                if let Some(splash) = rules.combat_damage.splash_list.last() {
                    spawn_named_anim(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.resolved_terrain,
                        &self.shared_cell_dummy,
                        &mut self.overlay_grid,
                        &mut self.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        splash,
                        AnimWorldCoord {
                            z: location.z.wrapping_add(5),
                            ..anim_coord(location)
                        },
                        0,
                        0x600,
                        0,
                    );
                }
                return false;
            }
            spawn_named_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                &rules.general.wake.name,
                anim_coord(location),
                0,
                0x600,
                0,
            );
            if let Some(splash) = rules.combat_damage.splash_list.first() {
                spawn_named_anim(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    splash,
                    AnimWorldCoord {
                        z: location.z.wrapping_add(10),
                        ..anim_coord(location)
                    },
                    0,
                    0x600,
                    0,
                );
            }
            return false;
        }
        let changed = self.voxel_anim_expire_damage(type_id, impact, rules, effects);

        if let Some(sound) = kind.expire_sound.as_deref() {
            self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                rules.sound_name(sound),
                anim_coord(location),
            ));
        }
        let mut ore = Ok(());
        if kind.is_meteor {

            if let Some(child) = kind.spawns.as_deref().filter(|_| kind.spawn_count > 0) {
                let first = self
                    .scenario_rng
                    .next_range_i32_inclusive(0, kind.spawn_count);
                let second = self
                    .scenario_rng
                    .next_range_i32_inclusive(0, kind.spawn_count);
                if let Some(child_id) = rules.voxel_anim_type_id_by_name(child) {
                    for _ in 0..first.wrapping_add(second) {
                        if let Err(error) = emit_debris_voxel(
                            &mut self.substrate,
                            &self.interner,
                            &mut self.terrain_objects,
                            &mut self.scenario_rng,
                            &mut self.native_unique_ids,
                            &mut self.lifecycle_test_events,
                            &mut self.projectiles,
                            &mut self.waves,
                            &self.resolved_terrain,
                            self.smudge_grid.as_ref(),
                            &mut self.alpha_shapes,
                            child_id,
                            rules.voxel_anim_type(child_id),
                            None,
                            impact,
                            true,
                            &mut Vec::new(),
                            rules,
                        ) {
                            log::warn!("meteor child {child} left the launch domain: {error}");
                            break;
                        }
                    }
                }
            }

            if !above {
                self.dig_meteor_craters(impact, rules, effects);
            }

            if kind.is_tiberium && !above {
                let ring = crate::sim::tiberium::ADJACENT_OFFSETS.map(|(dx, dy)| {
                    (
                        (impact.x / 256).wrapping_add(dx) as u16,
                        (impact.y / 256).wrapping_add(dy) as u16,
                    )
                });
                ore = self.voxel_anim_place_tiberium(rules, &ring);
            }
        } else if kind.is_tiberium
            && !above
            && let Some(cell) = Self::map_coord_cell(&self.resolved_terrain, impact.x, impact.y)
        {

            ore = self.voxel_anim_place_tiberium(rules, &[cell]);
        }
        if let Err(error) = ore {
            log::warn!("voxel debris {id} expired without placing its ore: {error}");
        }
        changed
    }

    fn voxel_anim_expire_damage(
        &mut self,
        type_id: VoxelAnimTypeId,
        impact: IVec3,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let kind = rules.voxel_anim_type(type_id);
        let Some(expire) = kind.expire_anim.as_deref() else {
            return false;
        };
        spawn_named_anim(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            expire,
            anim_coord(impact),
            0,
            0x2600,
            -30,
        );
        let Some(warhead) = kind.warhead.as_deref().and_then(|name| rules.warhead(name)) else {
            return false;
        };
        let warhead_ref = self.interner.intern(&warhead.id);
        let coord = ProjectileCoord::new(impact.x, impact.y, impact.z);
        let damage = voxel_type_damage(&self.voxel_type_damage, type_id, rules);
        let changed = world_receiver::apply_area_damage(
            self,
            rules,
            Some(rules.overlay_registry()),
            coord,
            damage,
            warhead,
            true,
            (RAD_NO_ATTACKER, None, warhead_ref),
            effects,
        )
        .bridge_state_changed;

        let damage = voxel_type_damage(&self.voxel_type_damage, type_id, rules);
        self.combat_light_requests.emit(CombatLightRequest::Impact {
            target_id: None,
            damage,
            warhead_ref,
            coord,
            force_create: false,
            flags: 0,
        });
        changed
    }

    fn voxel_anim_place_tiberium(
        &mut self,
        rules: &RuleSet,
        cells: &[(u16, u16)],
    ) -> Result<(), RuntimeOverlayError> {
        use crate::sim::tiberium::{NewTiberiumAdmission, TiberiumPlacementObjectContext};

        let registry = rules.overlay_registry();
        let mut placed = Vec::with_capacity(cells.len());
        for &requested in cells {

            let admitted = {
                let (Some(terrain), Some(grid)) =
                    (self.resolved_terrain.as_ref(), self.overlay_grid.as_ref())
                else {
                    return Ok(());
                };
                let objects = TiberiumPlacementObjectContext::new(
                    &self.substrate.entities,
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    rules,
                    &self.interner,
                    self.terrain_objects.cell_index(),
                );
                crate::sim::tiberium::admit_new_tiberium_target(
                    grid,
                    self.terrain_objects.spawning_cells(),
                    NewTiberiumAdmission::runtime(terrain, objects),
                    requested,
                )
            };
            let Some(cell) = admitted else {
                continue;
            };
            let Some(type_id) = registry.tiberium_type_for_overlay(&rules.tiberium_types, 0x7F)?
            else {
                continue;
            };
            if let Some(placement) =
                crate::sim::tiberium::place_new_tiberium(self, rules, registry, cell, type_id, 0)?
            {
                placed.push(placement.cell());
            }
        }

        if !placed.is_empty() {
            publish_tiberium_cells(
                self.playfield_bounds(),
                &self.substrate.entities,
                &self.interner,
                *self.object_placement_scope_depth,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.structure_navigation_cells,
                &mut self.resolved_terrain,
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                &mut self.dirty_cells,
                rules,
                registry,
                &placed,
            );
        }
        Ok(())
    }

    pub(crate) fn apply_bounce_contact_damage(
        &mut self,
        position: IVec3,
        radius: i32,
        source: BounceContactDamage,
        warhead_ref: Option<InternedId>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(cell) = Self::map_coord_cell(&self.resolved_terrain, position.x, position.y)
        else {
            return false;
        };
        let mut current = cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            cell,
            MovementLayer::Ground,
        )
        .next();
        let mut changed = false;
        while let Some(target) = current {

            let ares_next = matches!(source, BounceContactDamage::AresVoxel(_)).then(|| {
                next_cell_object(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    target,
                )
            });
            let center = match target {
                CellObjectMember::Entity(id) => {
                    self.substrate.entities.get(id).map(|entity| match source {
                        BounceContactDamage::Anim(_) => object_center_xy(entity),
                        BounceContactDamage::VoxelType(_) => position_world_xy(&entity.position),
                        BounceContactDamage::AresVoxel(_) => position_world_xy(&entity.position),
                    })
                }
                CellObjectMember::Terrain(id) => self.terrain_objects.get(id).map(|tree| {
                    let coord = tree.world_coord();
                    [coord.x, coord.y]
                }),
            };
            if let Some([x, y]) = center {
                let distance = position
                    .x
                    .wrapping_sub(x)
                    .wrapping_abs()
                    .wrapping_add(position.y.wrapping_sub(y).wrapping_abs());
                if distance <= radius {
                    let warhead_ref = warhead_ref.unwrap_or_else(|| self.interner.intern(""));
                    let distance_leptons = crate::util::native_x87::adjust_for_z_standard(distance);
                    let (damage, writeback) = match source {
                        BounceContactDamage::Anim(value) => (value, None),
                        BounceContactDamage::VoxelType(id) => (
                            voxel_type_damage(&self.voxel_type_damage, id, rules),
                            Some(DamageWriteback::VoxelType(id)),
                        ),
                        BounceContactDamage::AresVoxel(value) => (value, None),
                    };
                    let receipt = match target {
                        CellObjectMember::Entity(id) => self.commit_direct_damage_receiver(
                            rules,
                            Some(rules.overlay_registry()),
                            EntityDamageEvent::direct_receiver(
                                id,
                                damage,
                                distance_leptons,
                                RAD_NO_ATTACKER,
                                None,
                                warhead_ref,
                                ReceiverCallFlags {
                                    ignore_defenses: false,
                                    arg6: false,
                                },
                            )
                            .with_damage_writeback(writeback),
                            effects,
                        ),
                        CellObjectMember::Terrain(id) => {
                            let tree = self.terrain_objects.get(id).unwrap();
                            let event = TerrainDamageEvent {
                                stable_id: id,
                                rx: tree.cell().0,
                                ry: tree.cell().1,
                                damage,
                                distance_leptons,
                                warhead_ref,
                                near_center_ic_isolation_eligible: false,
                                damage_writeback: writeback,
                            };
                            self.commit_direct_terrain_damage_receiver(
                                rules,
                                Some(rules.overlay_registry()),
                                event,
                                false,
                                effects,
                            )
                        }
                    };
                    changed |= receipt.bridge_state_changed;
                }
            }
            if let Some(next) = ares_next {
                current = next;
                continue;
            }
            current = next_cell_object(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                target,
            );
        }
        changed
    }
}

fn anim_coord(coord: IVec3) -> AnimWorldCoord {
    AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    }
}
