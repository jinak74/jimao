use super::ObjectAiCtx;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::flh::Flh;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::building_construction::BuildingBodyMode;
use crate::sim::combat::fire_coord::{self, FireSource, fire_coordinate};
use crate::sim::combat::{FiredBullet, TargetKind, admit_fired_bullet};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{
    ProjectileCoord, ProjectilePayload, ProjectileTarget, cell_ground_coord,
};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::NativeF64Bits;

const WARNING_ANIM: &str = crate::rules::effect_asset_catalog::PSI_WARNING_ANIM;

const MISSILE_SPEED: i32 = 0xFF;

const MISSILE_VELOCITY_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x4024_0000_0000_0000);

const TAKE_OFF_Z_ADJUST: i32 = -100;

const ANIM_DRAW_FLAGS: u32 = 0x600;

pub(super) fn mission_missile(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) -> i32 {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let silo = sim
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.nuke_silo);
    let status = entity.mission.handler_state();
    if !silo || status > 4 {
        return emp_cannon(sim, id, rules, ctx, bridge_state_changed);
    }
    let now = sim.session.binary_frame() as i32;
    let mut warning = None;
    if status == 0 {
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.mission_leaf.set_building_ready_latch(0);
            entity.begin_building_body(BuildingBodyMode::Active, now);
            entity.mission.set_handler_state(1);
        }
        warning = spawn_warning(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            id,
        );
    }
    match status {
        0..=2 => {
            if status <= 1
                && let Some(entity) = sim.substrate.entities.get_mut(id)
                && entity.building_ready_latch() != 0
            {
                entity.begin_building_body(BuildingBodyMode::Aux1, now);
                entity.mission.set_handler_state(2);
            }
            launch_missile(sim, rules, id, warning)
        }
        3 => {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.begin_building_body(BuildingBodyMode::Aux2, now);
                entity.mission.set_handler_state(4);
            }
            6
        }
        _ => park(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            rules,
        ),
    }
}

fn park(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let now = binary_frame;
    if let Some(entity) = entities.get_mut(id) {
        entity.begin_building_body(BuildingBodyMode::Idle, now as i32);
    }
    queue_guard(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        rules,
    );
    60
}

fn queue_guard(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let frame = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(MissionType::Guard),
        0,
        frame,
        &LiveReadyInputProvider { rules },
    );
}

const PULSE_BALL_ANIM: &str = "PULSBALL";

const PULSE_BALL_DELAY: i32 = 0x20;

const EMP_FALLBACK_PITCH: u16 = 0xFA00;

fn emp_cannon(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) -> i32 {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return 1;
    };
    let cannon = object.emp_pulse_cannon;
    let owner = entity.owner();
    let firing = entity
        .mission_leaf
        .as_building()
        .map_or(-1, |leaf| leaf.firing_super_weapon());
    if firing != -1 {
        if rules.ares() {
            let super_target = entity.ares_super_target();
            if cannon {
                if let Some(cell) = super_target
                    && let Some(house) = sim.houses.get_mut(&owner)
                {
                    house.aim_emp_cannons(cell);
                }
            } else {
                let Some(target) =
                    super_target.or_else(|| nuke_target(&sim.substrate.entities, &sim.houses, id))
                else {
                    return 1;
                };
                fire_weapon_zero(sim, id, rules, ctx, bridge_state_changed, target);
                queue_guard(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    id,
                    rules,
                );
                return 1;
            }
        } else if let Some(target) = nuke_target(&sim.substrate.entities, &sim.houses, id) {
            fire_weapon_zero(sim, id, rules, ctx, bridge_state_changed, target);
            queue_guard(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            );
        }
    }
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let status = entity.mission.handler_state();
    if !cannon || status > 3 {
        return rules.mission_control.rate_frames(MissionType::Missile);
    }
    let Some(cell) = sim.houses.get(&owner).map(|house| house.emp_target()) else {
        return 1;
    };
    let now = sim.session.binary_frame();
    match status {
        0 => {
            let Some(body) = fire_coord::building_direction_to(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                rules,
                entity,
                TargetKind::Cell(cell.0, cell.1),
            ) else {
                return 1;
            };
            let barrel = emp_barrel_pitch(
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                sim.resolved_terrain.as_ref(),
                rules,
                id,
                cell,
            );
            let Some(entity) = sim.substrate.entities.get_mut(id) else {
                return 1;
            };
            if entity.body_facing.current(now) != body {
                entity.body_facing.set(body, now);
            } else if let Some(barrel) = barrel
                && entity.barrel_elevation().current(now) != barrel
            {
                entity.set_barrel_elevation(barrel, now);
            } else {
                entity.mission.set_handler_state(1);
            }
            1
        }
        1 => {
            let (ball, delay) = if rules.ares() {
                match entity
                    .ares_super_weapon()
                    .and_then(|attached| {
                        rules.super_weapon_metadata(sim.interner.resolve(attached.sw_type))
                    })
                    .map(|metadata| metadata.launch().emp_pulse())
                {
                    Some(emp) => (
                        emp.pulse_ball
                            .clone()
                            .unwrap_or_else(|| Some(PULSE_BALL_ANIM.to_owned())),
                        emp.pulse_delay,
                    ),
                    None => (Some(PULSE_BALL_ANIM.to_owned()), PULSE_BALL_DELAY),
                }
            } else {
                (Some(PULSE_BALL_ANIM.to_owned()), PULSE_BALL_DELAY)
            };
            let flh = fire_coordinate(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                rules,
                &FireSource::of_entity(entity),
                object,
                0,
                0,
                Flh::default(),
            )
            .coord;
            if let Some(ball) = ball {
                spawn_anim(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    &mut sim.overlay_grid,
                    &mut sim.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    &ball,
                    flh,
                    false,
                );
            }
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.mission.set_handler_state(2);
            }
            delay
        }
        2 => {
            let shot = emp_shot(
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.native_unique_ids,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.shared_cell_dummy,
                rules,
                id,
                cell,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            match shot {
                EmpShot::Parked(delay) => delay,
                EmpShot::Fired(report) => emp_shot_report(
                    &mut sim.substrate.entities,
                    &mut sim.main_rng,
                    &mut sim.sound_events,
                    rules,
                    id,
                    report,
                ),
            }
        }
        _ => {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.set_barrel_elevation(crate::sim::game_entity::BARREL_LEVEL, now);
            }
            park(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            )
        }
    }
}

impl Simulation {

    pub(crate) fn emp_cannon_detonate_self(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlays: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let Some(weapon) = weapon_zero(&self.substrate.entities, &self.interner, rules, entity)
        else {
            return false;
        };
        let Some(warhead) = weapon.warhead.as_deref() else {
            return false;
        };
        let impact = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            self.resolved_terrain.as_ref(),
        );
        let payload = ProjectilePayload::new(
            weapon.damage,
            self.interner.intern(warhead),
            weapon
                .projectile
                .as_deref()
                .map(|id| self.interner.intern(id)),
            weapon.bright,
        )
        .with_installed_weapon(Some(self.interner.intern(&weapon.id)));
        let detonation = crate::sim::projectile::ProjectileDetonation {
            projectile_id: id,
            source_id: id,
            target: ProjectileTarget::Entity(id),
            impact: ProjectileCoord::new(impact.x, impact.y, impact.z),
            payload,
            reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
        };
        self.commit_logic_projectile_detonations(rules, overlays, &[detonation], effects)
    }
}

fn fire_weapon_zero(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
    (rx, ry): (u16, u16),
) {
    *bridge_state_changed |= sim
        .commit_fire_visit(
            crate::sim::combat::world_fire::FireVisit::Direct {
                id,
                target: TargetKind::Cell(rx, ry),
                weapon_index: 0,
            },
            rules,
            ctx.overlay_registry,
            &mut ctx.effects,
        )
        .bridge_state_changed;
}

fn emp_launch_speed(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
    cell: (u16, u16),
) -> i32 {
    let distance = object_distance_to(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        id,
        TargetKind::Cell(cell.0, cell.1),
    )
    .unwrap_or(0);
    crate::util::native_ballistics::ballistic_launch_speed(
        distance,
        crate::util::native_ballistics::BallisticGravity::Rules(rules.general.gravity),
        false,
    )
}

fn emp_arc_pitch(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
    source: ProjectileCoord,
    cell: (u16, u16),
    speed: i32,
) -> Option<u16> {
    let entity = entities.get(id)?;
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let to = crate::sim::movement::ground_pose::target_get_coords(
        TargetKind::Cell(cell.0, cell.1),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )?;
    let target = ProjectileCoord::new(to.x, to.y, to.z);
    let range = crate::sim::projectile::launch::fireat_launch_distance(
        source,
        target,
        session.map_exceeds_original_size(),
    );
    let height = target.z.wrapping_sub(source.z);

    let high_root = match weapon_zero(entities, interner, rules, entity) {
        None => true,
        Some(weapon) => {
            let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
            let tar_com = entity.attack_target.target().and_then(|target| {
                crate::sim::movement::ground_pose::target_get_coords(
                    target,
                    entities,
                    voxel_anims,
                    terrain_objects,
                    cells.as_ref(),
                )
            });
            crate::sim::projectile::launch::high_arc_root(
                weapon.lobber,
                ProjectileCoord::new(location.x, location.y, location.z),
                tar_com.map(|coord| ProjectileCoord::new(coord.x, coord.y, coord.z)),
            )
        }
    };
    let gravity = crate::sim::projectile::projectile_gravity(rules.general.gravity, None, false);
    let solve = |speed| {
        crate::sim::projectile::launch::solve_launch_direction(
            range, height, speed, gravity, high_root,
        )
    };
    solve(speed).or_else(|| solve(speed.wrapping_mul(10) / 8))
}

fn weapon_zero<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &'r RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    let object = interner.object_type(entity.type_ref(), rules)?;
    crate::sim::combat::combat_weapon::get_weapon(entity, object, 0, entities, rules, interner)
}

fn emp_barrel_pitch(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
    cell: (u16, u16),
) -> Option<u16> {
    let speed = emp_launch_speed(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        rules,
        id,
        cell,
    );
    let entity = entities.get(id)?;
    let source = fire_coord::turret_pivot_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        entity,
        0,
    )?;
    emp_arc_pitch(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        terrain,
        rules,
        id,
        source,
        cell,
        speed,
    )
}

fn emp_shot<'r>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &'r RuleSet,
    id: u64,
    cell: (u16, u16),
) -> EmpShot<'r> {
    let Some(entity) = substrate.entities.get(id) else {
        return EmpShot::Parked(1);
    };
    let (Some(weapon), Some(object)) = (
        weapon_zero(&substrate.entities, &*interner, rules, entity),
        interner.object_type(entity.type_ref(), rules),
    ) else {

        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    if cell == (0, 0) {
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    }
    let now = session.binary_frame();
    if let Some(barrel) = emp_barrel_pitch(
        &substrate.entities,
        &substrate.voxel_anims,
        &*interner,
        terrain_objects,
        session,
        terrain,
        rules,
        id,
        cell,
    ) && let Some(entity) = substrate.entities.get_mut(id)
    {
        entity.set_barrel_elevation(barrel, now);
    }
    let Some(entity) = substrate.entities.get(id) else {
        return EmpShot::Parked(1);
    };
    let flh = fire_coordinate(
        &substrate.entities,
        &*interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        &FireSource::of_entity(entity),
        object,
        0,
        0,
        Flh::default(),
    )
    .coord;
    let centre = (
        i32::from(cell.0 as i16) * 256 + 128,
        i32::from(cell.1 as i16) * 256 + 128,
    );
    let speed = emp_launch_speed(
        &substrate.entities,
        &substrate.voxel_anims,
        terrain_objects,
        terrain,
        rules,
        id,
        cell,
    );
    let Some(source) = fire_coord::turret_pivot_coordinate(
        &substrate.entities,
        &*interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        entity,
        0,
    ) else {
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    let pitch = emp_arc_pitch(
        &substrate.entities,
        &substrate.voxel_anims,
        &*interner,
        terrain_objects,
        session,
        terrain,
        rules,
        id,
        source,
        cell,
        speed,
    )
    .unwrap_or(EMP_FALLBACK_PITCH);
    let velocity = crate::sim::projectile::launch::emp_cannon_launch_velocity(
        crate::sim::projectile::launch::emp_cannon_heading(flh, centre),
        speed,
        pitch,
    );
    let Some(warhead) = weapon
        .warhead
        .as_deref()
        .and_then(|name| rules.warhead(name))
    else {

        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    let bullet_id = substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    let payload = ProjectilePayload::new(
        weapon.damage,
        interner.intern(&warhead.id),
        weapon.projectile.as_deref().map(|id| interner.intern(id)),
        weapon.bright,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    let target = ProjectileTarget::looked_up_cell(terrain, cell.0, cell.1);
    let Some(bullet) = FiredBullet::launched(
        &substrate.entities,
        &*interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        native_unique_id,
        id,
        target,
        payload,
        speed.wrapping_mul(3) / 4,
        source,
        velocity,
    ) else {
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    substrate
        .call_follow_ups
        .admit_bullet(&mut *interner, weapon, bullet_id, bullet);
    EmpShot::Fired(EmpShotReport {
        weapon,
        has_turret: object.has_turret,
        is_gattling: object.is_gattling,
        flh,
    })
}

enum EmpShot<'r> {
    Parked(i32),
    Fired(EmpShotReport<'r>),
}

struct EmpShotReport<'r> {
    weapon: &'r crate::rules::weapon_type::WeaponType,
    has_turret: bool,
    is_gattling: bool,
    flh: ProjectileCoord,
}

fn emp_shot_report(
    entities: &mut EntityStore,
    main_rng: &mut SimRng,
    sounds: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    id: u64,
    report: EmpShotReport<'_>,
) -> i32 {
    if let Some(entity) = entities.get_mut(id) {
        entity.fire_voxel_recoil(report.has_turret);
    }

    let count = report.weapon.report_count();
    if !report.is_gattling && count > 0 {
        let pick = main_rng.next_u32() % count as u32;
        if let Some(sound) = report.weapon.report_item(pick as usize) {
            sounds.emit(SimSoundEvent::voc_at_world_coord(
                rules.sound_name(sound),
                crate::sim::anim_class::AnimWorldCoord {
                    x: report.flh.x,
                    y: report.flh.y,
                    z: report.flh.z,
                },
            ));
        }
    }
    if let Some(entity) = entities.get_mut(id) {
        entity.mission.set_handler_state(3);
    }
    1
}

fn spawn_warning(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
) -> Option<crate::sim::anim_class::AnimId> {
    let owner = substrate.entities.get(id)?.owner();
    let (rx, ry) = nuke_target(&substrate.entities, houses, id)?;
    let coord = cell_ground_coord(resolved_terrain.as_ref(), rx, ry);

    let warning = if rules.ares() {
        firing_nuke(&substrate.entities, rules, id)?
            .psi_warning
            .clone()?
    } else {
        WARNING_ANIM.to_owned()
    };
    let anim = spawn_anim(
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
        &warning,
        coord,
        true,
    )?;
    substrate.set_anim_owner_house(anim, owner);
    Some(anim)
}

fn nuke_target(entities: &EntityStore, houses: &Houses, id: u64) -> Option<(u16, u16)> {
    let entity = entities.get(id)?;
    entity
        .mission_leaf
        .as_building()
        .and_then(|leaf| leaf.own_nuke_target())
        .or_else(|| houses.get(&entity.owner()).map(|house| house.nuke_target()))
}

fn launch_missile(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    warning: Option<crate::sim::anim_class::AnimId>,
) -> i32 {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let firing = entity
        .mission_leaf
        .as_building()
        .map_or(-1, |leaf| leaf.firing_super_weapon());
    let weapon = usize::try_from(firing)
        .ok()
        .and_then(|index| rules.super_weapon_order.get(index))
        .and_then(|name| rules.super_weapon(name))
        .and_then(|sw| sw.weapon_type.as_deref())
        .and_then(|name| rules.weapon(name));
    let warhead = weapon.and_then(|weapon| rules.weapon_warhead(weapon));
    let (Some(weapon), Some(warhead), Some(object)) =
        (weapon, warhead, sim.object_type(entity.type_ref(), rules))
    else {

        return 1;
    };
    let Some((rx, ry)) = nuke_target(&sim.substrate.entities, &sim.houses, id) else {
        return 1;
    };
    let origin = fire_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        rules,
        &FireSource::of_entity(entity),
        object,
        0,
        0,
        Flh::default(),
    )
    .coord;
    let bullet_id = sim.substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut sim.native_unique_ids);
    if let Some(warning) = warning {
        sim.substrate
            .set_anim_attached_bullet(warning, Some(bullet_id));
    }

    let velocity = if rules.ares() {
        crate::sim::projectile::ProjectileVelocity::new(
            0,
            0,
            if weapon
                .projectile
                .as_deref()
                .and_then(|name| rules.projectile(name))
                .is_some_and(|projectile| projectile.vertical)
            {
                10
            } else {
                100
            },
        )
    } else {
        crate::sim::projectile::launch::missile_launch_velocity(MISSILE_VELOCITY_SCALE)
    };

    let target = ProjectileTarget::looked_up_cell(sim.resolved_terrain.as_ref(), rx, ry);
    let payload = ProjectilePayload::new(
        weapon.damage,
        sim.interner.intern(&warhead.id),
        weapon
            .projectile
            .as_deref()
            .map(|id| sim.interner.intern(id)),
        weapon.bright,
    )
    .with_installed_weapon(Some(sim.interner.intern(&weapon.id)));

    let firing_type = if rules.ares() {
        usize::try_from(firing)
            .ok()
            .and_then(|index| rules.super_weapon_order.get(index))
            .map(|name| sim.interner.intern(name))
    } else {
        None
    };
    if let Some(bullet) = FiredBullet::launched(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        rules,
        native_unique_id,
        id,
        target,
        payload,
        MISSILE_SPEED,
        origin,
        velocity,
    ) {
        let bullet = bullet.with_ares_nuke_sw(firing_type);
        admit_fired_bullet(sim, rules, weapon, bullet_id, bullet);
    }

    let take_off = if rules.ares() {
        firing_nuke(&sim.substrate.entities, rules, id)
            .and_then(|nuke| nuke.take_off.clone())
            .unwrap_or_else(|| Some(rules.general.nuke_take_off.clone()))
    } else {
        Some(rules.general.nuke_take_off.clone())
    };
    if let Some(anim) = take_off.and_then(|name| {
        spawn_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            &name,
            origin,
            false,
        )
    }) {
        let unset = if rules.ares() {
            sim.substrate
                .anims
                .get(anim)
                .is_some_and(|anim| anim.z_adjust() == 0)
        } else {
            true
        };
        if unset {
            sim.substrate.set_anim_z_adjust(anim, TAKE_OFF_Z_ADJUST);
        }
    }
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.mission.set_handler_state(3);
    }
    1
}

fn firing_nuke<'r>(
    entities: &EntityStore,
    rules: &'r RuleSet,
    id: u64,
) -> Option<&'r crate::rules::superweapon_type::AresNukeRules> {
    let firing = entities
        .get(id)?
        .mission_leaf
        .as_building()?
        .firing_super_weapon();
    let name = rules
        .super_weapon_order
        .get(usize::try_from(firing).ok()?)?;
    Some(rules.super_weapon_metadata(name)?.launch().nuke())
}

fn spawn_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    name: &str,
    coord: ProjectileCoord,
    hidden: bool,
) -> Option<crate::sim::anim_class::AnimId> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let world = crate::sim::anim_class::AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    };
    let type_name = interner.intern(&name.to_ascii_uppercase());
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        draw_runtime: crate::sim::anim_class::AnimDrawRuntime {
            hidden,
            ..Default::default()
        },
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
    };
    match spawn_anim_at_world(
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
        world,
    ) {
        Ok(anim) => Some(anim),
        Err(error) => {
            log::debug!("nuclear silo anim [{name}] did not construct: {error}");
            None
        }
    }
}

#[cfg(all(test, tests_sim_world_techno))]
mod tests {

    use super::*;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, test_flat_cell, test_grid};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::sim::projectile::ProjectileTrajectory;
    use serde_json::Value;

    const RULES: &str = "[General]\nNukeTakeOff=NUKETO\n\
        [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
        [BuildingTypes]\n0=NAMISL\n1=GAPILE\n\
        [SuperWeaponTypes]\n0=NukeSpecial\n\
        [NukeSpecial]\nType=MultiMissile\nWeaponType=NukeCarrier\n\
        [NAMISL]\nStrength=1000\nNukeSilo=yes\nSuperWeapon=NukeSpecial\n\
        [GAPILE]\nStrength=1000\n\
        [NukeCarrier]\nDamage=1000\nProjectile=GiantNukeUp\nSpeed=100\nWarhead=NukeMaker\n\
        [GiantNukeUp]\nArm=2\nAcceleration=1\nVertical=yes\nDetonationAltitude=20000\n\
        [Warheads]\n0=NukeMaker\n\
        [NukeMaker]\nNukeMaker=yes\n\
        [Animations]\n0=PSIWARN\n1=NUKETO\n\
        [Missile]\nRate=1\n";
    const ART: &str = "[NAMISL]\nFoundation=1x1\n[GAPILE]\nFoundation=1x1\n\
        [PSIWARN]\n[NUKETO]\n";

    fn int(value: &Value) -> i32 {
        i32::try_from(value.as_i64().unwrap()).unwrap()
    }

    fn rules() -> RuleSet {
        let art = IniFile::from_str(ART);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(RULES),
            &art,
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    }

    fn world(
        rules: &RuleSet,
        kind: &str,
        target: (u16, u16),
        target_level: u8,
    ) -> (Simulation, u64) {
        let mut sim = Simulation::with_seed(5);
        crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, rules);
        crate::sim::world::sim_construction::resolve_type_handles(
            &mut sim.interner,
            &mut sim.rule_handles,
            rules,
        );
        let owner = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(owner, 1, None, true, 0, 10));
        *sim.resolved_terrain = Some(test_grid(80, 220, |x, y| ResolvedTerrainCell {
            level: if (x, y) == target { target_level } else { 0 },
            ..test_flat_cell(x, y)
        }));
        crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, (target, target_level));
        let silo = sim
            .spawn_object_at_height(kind, "Russians", 20, 30, 0, 0, rules)
            .unwrap();
        sim.houses.get_mut(&owner).unwrap().set_nuke_target(target);
        sim.substrate
            .entities
            .get_mut(silo)
            .unwrap()
            .mission_leaf
            .set_building_firing_super_weapon(0);
        (sim, silo)
    }

    fn velocity_bits(velocity: crate::sim::projectile::ProjectileVelocity) -> Vec<u64> {
        velocity
            .native()
            .iter()
            .map(|component| component.bits())
            .collect()
    }

    #[test]
    fn ares_silo_missile_takes_the_firing_types_anims() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let art = IniFile::from_str(&format!("{ART}[FLAME]\n"));
        let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
        ini.merge(&IniFile::from_str(
            "[NukeSpecial]\nNuke.PsiWarning=none\nNuke.TakeOff=FLAME\n\
             [Animations]\n0=PSIWARN\n1=NUKETO\n2=FLAME\n",
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let (mut sim, silo) = world(&rules, "NAMISL", (50, 60), 0);
        sim.substrate
            .entities
            .get_mut(silo)
            .unwrap()
            .mission
            .set_handler_state(0);
        mission_missile(
            &mut sim,
            silo,
            &rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
        let names: Vec<_> = sim
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
            .collect();
        assert_eq!(names, ["FLAME"]);
        let (_, bullet) = sim.projectiles.iter().next().unwrap();
        assert_eq!(
            bullet.ares_nuke_sw().map(|id| sim.interner.resolve(id)),
            Some("NukeSpecial")
        );
    }

    #[test]
    fn the_missile_aims_at_the_bridge_deck_of_its_target_cell() {
        let rules = rules();
        let target = (50, 60);
        let (mut sim, silo) = world(&rules, "NAMISL", target, 0);
        let grid = sim.resolved_terrain.as_mut().unwrap();
        grid.cell_mut_for_test(target.0, target.1)
            .unwrap()
            .bridge_facts
            .raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        sim.substrate
            .entities
            .get_mut(silo)
            .unwrap()
            .mission
            .set_handler_state(2);
        mission_missile(
            &mut sim,
            silo,
            &rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
        let (_, bullet) = sim.projectiles.iter().next().unwrap();
        let ground = cell_ground_coord(sim.resolved_terrain.as_ref(), target.0, target.1);
        assert_eq!(
            [
                bullet.launch_target().x,
                bullet.launch_target().y,
                bullet.launch_target().z
            ],
            [ground.x, ground.y, ground.z + 416]
        );
    }
}
