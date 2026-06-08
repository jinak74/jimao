use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_firestorm::ares_fire_at_firestorm;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::effective_shared_cell_dummy;

pub(super) fn projectile_arm_delay(
    arm: i32,
    target: ProjectileTarget,
    entities: &EntityStore,
) -> i32 {
    if matches!(target, ProjectileTarget::Entity(id)
        if entities.get(id).is_some_and(|entity| entity.category() == EntityCategory::Aircraft))
    {
        0
    } else {
        arm
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProjectileDelivery {
    arm_frames: i32,
    tracks_target: bool,
    pub(super) collision: ProjectileCollisionPolicy,
    pub(super) ballistic: bool,

    pub(super) vertical: Option<i32>,

    acceleration: i32,

    pub(super) launch_scatter_is_flak: Option<bool>,
    pub(super) guidance: Option<ProjectileGuidance>,

    pub(super) inviso: bool,
}

fn missing_projectile_fallback() -> &'static crate::rules::projectile_type::ProjectileType {
    static FALLBACK: std::sync::OnceLock<crate::rules::projectile_type::ProjectileType> =
        std::sync::OnceLock::new();
    FALLBACK.get_or_init(|| {
        let ini = crate::rules::ini_parser::IniFile::from_str("[MissingBulletType]\nInviso=yes\n");
        crate::rules::projectile_type::ProjectileType::from_ini_section(
            "MissingBulletType",
            ini.section("MissingBulletType").expect("fallback section"),
            None,
        )
    })
}

pub(super) fn bullet_type<'r>(
    weapon: &crate::rules::weapon_type::WeaponType,
    rules: &'r RuleSet,
) -> &'r crate::rules::projectile_type::ProjectileType {
    rules
        .weapon_projectile(weapon)
        .unwrap_or_else(|| missing_projectile_fallback())
}

pub(super) fn classify_projectile_delivery(
    weapon: &crate::rules::weapon_type::WeaponType,
    rules: &RuleSet,
) -> ProjectileDelivery {
    classify_projectile_type(bullet_type(weapon, rules), weapon.speed, rules)
}

pub(super) fn classify_projectile_type(
    projectile: &crate::rules::projectile_type::ProjectileType,
    max_speed: i32,
    rules: &RuleSet,
) -> ProjectileDelivery {

    let ballistic = projectile.arcing;
    ProjectileDelivery {
        inviso: projectile.inviso,
        arm_frames: projectile.arm,
        tracks_target: projectile.rot > 0,
        collision: ProjectileCollisionPolicy {
            level: projectile.level,
            subject_to_walls: projectile.subject_to_walls,
            native_cell_collision: projectile.rot <= 0 && !projectile.vertical,
            dropping: projectile.dropping,
            subject_to_cliffs: projectile.subject_to_cliffs,
            flak_scatter: projectile.flak_scatter,
            anti_air: projectile.aa,
            airburst: projectile.airburst,
            explodes_airburst: Some(projectile.airburst_arm()),
            inaccurate: projectile.inaccurate,
            floater: projectile.floater,
            #[cfg(feature = "phobos")]
            gravity: projectile.gravity(),
            elasticity_bits: projectile.elasticity.to_bits(),
            arcing: projectile.arcing,
            subject_to_solid: rules.ares() && projectile.bullet_type_ext.subject_to_solid,
        },
        ballistic,
        vertical: projectile
            .vertical
            .then_some(projectile.detonation_altitude),
        acceleration: projectile.acceleration,

        launch_scatter_is_flak: (projectile.inaccurate && projectile.arcing)
            .then_some(projectile.flak_scatter && !projectile.inviso),
        guidance: (projectile.rot > 0).then_some(ProjectileGuidance {
            rot: projectile.rot,
            missile_rot_var: crate::util::native_x87::NativeF64Bits::from_bits(
                rules.general.missile_rot_var.to_bits(),
            ),
            course_lock_duration: projectile.course_lock_duration,
            course_frames: 0,
            course_locked: true,
            very_high: projectile.very_high,
            max_speed,
            acceleration: projectile.acceleration,
            closing_frames: 0,
            closing_accumulator_bits: 0,
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FiredBullet {

    pub(super) native_unique_id: i32,

    pub(super) source_id: u64,

    pub(super) target: ProjectileTarget,

    pub(super) target_position: ProjectileCoord,
    pub(super) payload: ProjectilePayload,

    pub(super) max_speed: i32,

    pub(super) origin: ProjectileCoord,
    pub(super) velocity: crate::sim::projectile::ProjectileVelocity,

    pub(super) speed: u16,

    pub(super) target_on_bridge: bool,

    pub(super) ares_nuke_sw: Option<crate::sim::intern::InternedId>,
}

pub(super) fn target_on_bridge(
    entities: &crate::sim::entity_store::EntityStore,
    target: ProjectileTarget,
) -> bool {
    match target {
        ProjectileTarget::Entity(id) => entities.get(id).is_some_and(|target| target.on_bridge()),
        _ => false,
    }
}

impl FiredBullet {

    pub(crate) fn launched(
        entities: &crate::sim::entity_store::EntityStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        rules: &RuleSet,
        native_unique_id: i32,
        source_id: u64,
        target: ProjectileTarget,
        payload: ProjectilePayload,
        max_speed: i32,
        origin: ProjectileCoord,
        velocity: crate::sim::projectile::ProjectileVelocity,
    ) -> Option<Self> {
        let terrain = resolved_terrain;
        let target_position = match target {
            ProjectileTarget::Cell { rx, ry } => {
                crate::sim::projectile::cell_target_coord(terrain, rx, ry)
            }
            ProjectileTarget::DummyCell => crate::sim::projectile::dummy_cell_target_coord(
                &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
            ),
            ProjectileTarget::Entity(id) => {
                let coords = crate::sim::movement::ground_pose::object_get_coords(
                    entities.get(id)?,
                    terrain,
                );
                ProjectileCoord::new(coords.x, coords.y, coords.z)
            }

            ProjectileTarget::Terrain(id) => terrain_objects.objects().get(&id)?.world_coord(),
            ProjectileTarget::None => return None,
        };

        let velocity = if payload
            .projectile_type()
            .and_then(|id| interner.projectile_type(id, rules))
            .is_some_and(|projectile| projectile.rot > 0)
        {
            crate::sim::projectile::launch::bullet_fire_homing_velocity(velocity)
        } else {
            velocity
        };
        Some(Self {
            native_unique_id,
            source_id,
            target,
            target_position,
            payload,
            max_speed,
            origin,
            velocity,
            speed: crate::sim::projectile::projectile_velocity_magnitude(velocity)
                .clamp(0.0, f64::from(u16::MAX)) as u16,
            target_on_bridge: target_on_bridge(entities, target),
            ares_nuke_sw: None,
        })
    }

    pub(crate) fn with_ares_nuke_sw(
        self,
        ares_nuke_sw: Option<crate::sim::intern::InternedId>,
    ) -> Self {
        Self {
            ares_nuke_sw,
            ..self
        }
    }
}

impl ProjectileDelivery {

    fn spawn(
        &self,
        entities: &EntityStore,
        rules: &RuleSet,
        projectile_type: Option<&crate::rules::projectile_type::ProjectileType>,
        bullet: FiredBullet,
    ) -> ProjectileSpawn {
        let guidance = self.guidance.map(|guidance| ProjectileGuidance {
            max_speed: bullet.max_speed,
            ..guidance
        });
        ProjectileSpawn {
            native_unique_id: bullet.native_unique_id,
            line_trail: projectile_type.and_then(|kind| {
                crate::sim::projectile::ProjectileLineTrail::from_type(
                    kind,
                    rules.general.line_trail_color_override,
                )
            }),
            flat: projectile_type.is_some_and(|projectile| projectile.flat),
            source_id: bullet.source_id,
            origin: bullet.origin,
            target: bullet.target,
            initial_target_position: bullet.target_position,
            payload: bullet.payload,
            speed_leptons_per_frame: bullet.speed,
            velocity: bullet.velocity,
            trajectory: match self.vertical {
                Some(detonation_altitude) => ProjectileTrajectory::Vertical {
                    detonation_altitude,
                    acceleration: self.acceleration,
                    max_speed: bullet.max_speed,
                },
                None if self.ballistic || guidance.is_none() => ProjectileTrajectory::Ballistic,
                None => ProjectileTrajectory::Straight,
            },
            guidance,
            visual: projectile_type.map_or(ProjectileVisualState::new(0, 0, 0), |projectile| {
                ProjectileVisualState::new(
                    projectile.anim_low as u8,
                    projectile.anim_high as u8,
                    projectile.anim_rate as u8,
                )
            }),
            arm_frames: projectile_arm_delay(self.arm_frames, bullet.target, entities),
            fuse_frames: None,

            ranged_fuse: self.tracks_target
                || projectile_type.is_some_and(|projectile| projectile.ranged),
            tracks_target: self.tracks_target,
            target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
            collision: self.collision,
        }
    }
}

pub(crate) fn admit_fired_bullet(
    world: &mut Simulation,
    rules: &RuleSet,
    weapon: &WeaponType,
    bullet_id: u64,
    bullet: FiredBullet,
) {
    let _ = admit_bullet(world, rules, weapon, bullet_id, bullet, false);
}

pub(crate) fn admit_techno_fired_bullet(
    world: &mut Simulation,
    rules: &RuleSet,
    weapon: &WeaponType,
    bullet_id: u64,
    bullet: FiredBullet,
) -> bool {
    admit_bullet(world, rules, weapon, bullet_id, bullet, true)
}

fn admit_bullet(
    world: &mut Simulation,
    rules: &RuleSet,
    weapon: &WeaponType,
    bullet_id: u64,
    bullet: FiredBullet,
    techno_fire: bool,
) -> bool {
    let projectile_type = bullet
        .payload
        .projectile_type()
        .and_then(|id| world.interner.projectile_type(id, rules));
    let delivery = classify_projectile_type(
        projectile_type.unwrap_or_else(|| missing_projectile_fallback()),
        bullet.max_speed,
        rules,
    );
    let spawn = delivery.spawn(&world.substrate.entities, rules, projectile_type, bullet);
    world.admit_projectile(bullet_id, spawn);
    if let Some(sw_type) = bullet.ares_nuke_sw {
        world.projectiles.set_ares_nuke_sw(bullet_id, Some(sw_type));
    }
    world.unlimbo_alpha_shape(bullet_id, crate::sim::world::ObjectKind::Projectile, rules);
    Simulation::construct_bullet_scheme(
        &world.interner,
        &world.substrate,
        &world.houses,
        &mut world.projectiles,
        bullet_id,
        rules,
    );
    #[cfg(test)]
    if let Some(fixture) = world.receiver_fixture.as_mut() {
        fixture
            .admitted_spawns
            .push((bullet_id, delivery.inviso, spawn));
    }
    if rules.ares() && techno_fire {
        ares_fire_at_firestorm(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &mut world.projectiles,
            world.resolved_terrain.as_ref(),
            &world.ares_firestorm,
            bullet_id,
            bullet.origin,
            bullet.target_position,
            rules,
        );
    }

    if delivery.inviso {
        let on_bridge = bullet.target_on_bridge;
        let placement = inviso_fire_placement(
            &mut world.scenario_rng,
            rules,
            delivery.collision.flak_scatter,
            weapon,
            bullet.origin,
            bullet.target_position,
        );

        let placement = if rules.ares() {
            if world.ares_inviso_firestorm(bullet_id, placement, rules) {
                return false;
            }
            ares_inviso_obstacle(
                &world.substrate.occupancy,
                &world.substrate.entities,
                &world.interner,
                &world.house_alliances,
                &world.projectiles,
                world.resolved_terrain.as_ref(),
                world.overlay_grid.as_ref(),
                bullet_id,
                placement,
                rules,
            )
        } else {
            placement
        };
        world
            .projectiles
            .fire_inviso(bullet_id, placement, on_bridge);
    }
    true
}

pub(crate) fn ares_shrapnel_flak_placement(
    interner: &StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    projectiles: &ProjectileStore,
    bullet_id: u64,
    placement: ProjectileCoord,
    rules: &RuleSet,
) -> ProjectileCoord {
    let Some(bullet) = projectiles.get(bullet_id) else {
        return placement;
    };
    let origin = bullet.position();
    let payload = bullet.payload();
    let flak_scatter = payload
        .projectile_type()
        .and_then(|id| interner.projectile_type(id, rules))
        .is_some_and(|kind| kind.flak_scatter);
    let Some(weapon) = payload
        .installed_weapon()
        .and_then(|id| interner.weapon_type(id, rules))
    else {
        return placement;
    };
    inviso_fire_placement(&mut *rng, rules, flak_scatter, weapon, origin, placement)
}

pub(crate) fn ares_inviso_obstacle(
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    projectiles: &ProjectileStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    bullet_id: u64,
    placement: ProjectileCoord,
    rules: &RuleSet,
) -> ProjectileCoord {
    use crate::sim::combat::line_of_fire::{
        CellBuildings, LineOfFireInputs, LineOfFireParties, LineOfFireShot,
        walk_line_for_blocking_cell,
    };
    let (Some(bullet), Some(terrain)) = (projectiles.get(bullet_id), resolved_terrain) else {
        return placement;
    };
    let projectile_type = bullet
        .payload()
        .projectile_type()
        .and_then(|id| interner.projectile_type(id, rules));
    let owner = entities.get(bullet.source_id());
    let point =
        |coord: ProjectileCoord| (i64::from(coord.x), i64::from(coord.y), i64::from(coord.z));
    walk_line_for_blocking_cell(
        point(bullet.position()),
        point(placement),
        LineOfFireShot::of(
            projectile_type,
            LineOfFireParties {
                firing_house: owner.map(|owner| owner.owner()),
                source_object: owner.map(|owner| owner.stable_id()),
                target_object: match bullet.target() {
                    crate::sim::projectile::ProjectileTarget::Entity(id) => Some(id),
                    _ => None,
                },
            },
            rules.ares(),
        ),
        rules,
        &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
        interner,
        &LineOfFireInputs {
            overlay_grid: overlays,
            overlay_registry: Some(rules.overlay_registry()),
            alliances: Some(alliances),
            buildings: Some(CellBuildings::of(occupancy, entities)),
        },
    )
    .map_or(placement, |cell| {
        let coord = cell.get_coords();
        ProjectileCoord::new(coord.x, coord.y, coord.z)
    })
}

fn inviso_fire_placement(
    scenario_rng: &mut crate::sim::rng::SimRng,
    rules: &RuleSet,
    flak_scatter: bool,
    weapon: &WeaponType,
    origin: ProjectileCoord,
    target: ProjectileCoord,
) -> ProjectileCoord {
    if !flak_scatter {
        return target;
    }
    crate::sim::projectile::launch::bullet_fire_flak_placement(
        origin,
        target,
        rules.combat_damage.ballistic_scatter,
        weapon.range_leptons,
        &mut *scenario_rng,
    )
}
