use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::ArtEntry;
use crate::rules::flh::Flh;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::capture_manager::outermost_transporter;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_targeting::AttackerSnapshot;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(all(test, tests_sim_combat_d_z))]
use crate::sim::world::Simulation;
use crate::sim::world::effective_shared_cell_dummy;
use crate::util::direction_tables::{facing16_between, round_facing16_to_8, step32_from_facing16};
use crate::util::lepton::LEPTONS_PER_LEVEL;
use crate::util::pixel_conversion::PixelConversionBounds;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FireCoordinate {

    pub coord: ProjectileCoord,

    pub source_z: i32,

    pub aim_facing16: u16,

    pub offset_y: i32,
}

pub(crate) fn effect_target_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    target: ProjectileTarget,
) -> Option<ProjectileCoord> {
    match target {
        ProjectileTarget::Entity(id) => {
            let target = entities.get(id)?;
            let point = crate::sim::movement::ground_pose::object_target_coords(
                target,
                terrain,
                interner.object_type(target.type_ref(), rules),
            );
            Some(ProjectileCoord::new(point.x, point.y, point.z))
        }

        ProjectileTarget::Terrain(id) => terrain_objects
            .objects()
            .get(&id)
            .map(crate::sim::terrain_object::TerrainObjectState::world_coord),
        ProjectileTarget::Cell { rx, ry } => {
            Some(crate::sim::projectile::cell_target_coord(terrain, rx, ry))
        }
        ProjectileTarget::DummyCell => Some(crate::sim::projectile::dummy_cell_target_coord(
            &effective_shared_cell_dummy(terrain, shared_cell_dummy),
        )),

        ProjectileTarget::None => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectDepthProjection {
    ClampedBuilding,
    ChangedY,
}

pub(crate) fn effect_z_adjust(
    terrain: Option<&ResolvedTerrainGrid>,
    source: &GameEntity,
    from: ProjectileCoord,
    projection: EffectDepthProjection,
) -> i32 {
    if projection == EffectDepthProjection::ClampedBuilding
        && source.category() != EntityCategory::Structure
    {
        return 0;
    }
    let location = crate::sim::movement::ground_pose::object_location(source, terrain);
    let base = if source.category() == EntityCategory::Structure {
        crate::sim::movement::ground_pose::building_render_order_parts(location, false, false).0
    } else {
        location
    };
    if projection == EffectDepthProjection::ChangedY && from.y == base.y {
        return 0;
    }
    let project_y = |x, y, z| crate::util::lepton::absolute_leptons_to_screen(x, y, z).1 as i32;
    let delta = project_y(from.x, from.y, from.z).wrapping_sub(project_y(base.x, base.y, base.z));
    match projection {
        EffectDepthProjection::ClampedBuilding => delta.min(0),
        EffectDepthProjection::ChangedY => delta,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FireSource {
    pub stable_id: u64,
    pub category: EntityCategory,
    pub rx: u16,
    pub ry: u16,
    pub sub_x: crate::util::fixed_math::SimFixed,
    pub sub_y: crate::util::fixed_math::SimFixed,

    pub level: u8,
    pub exact_z_leptons: Option<i32>,

    pub hull_facing: crate::sim::movement::FacingClass,
    pub barrel_facing: Option<crate::sim::movement::FacingClass>,
    pub veterancy: u16,

    pub garrison_fire_index: Option<i32>,

    pub tar_com: Option<TargetKind>,
}

impl FireSource {

    pub(crate) fn of_entity(entity: &crate::sim::game_entity::GameEntity) -> Self {
        Self {
            stable_id: entity.stable_id(),
            category: entity.category(),
            rx: entity.position.rx(),
            ry: entity.position.ry(),
            sub_x: entity.position.sub_x(),
            sub_y: entity.position.sub_y(),
            level: entity.position.z(),
            exact_z_leptons: entity.position.exact_z_leptons(),
            hull_facing: entity.body_facing,
            barrel_facing: entity.barrel_facing,
            veterancy: entity.veterancy.rank(),
            garrison_fire_index: None,
            tar_com: entity.attack_target.target(),
        }
    }

    pub(crate) fn of_entity_at(
        entity: &crate::sim::game_entity::GameEntity,
        origin: &crate::sim::game_entity::GameEntity,
    ) -> Self {
        let mut source = Self::of_entity(entity);
        source.rx = origin.position.rx();
        source.ry = origin.position.ry();
        source.sub_x = origin.position.sub_x();
        source.sub_y = origin.position.sub_y();
        source.level = origin.position.z();
        source.exact_z_leptons = origin.position.exact_z_leptons();
        source
    }
}

impl From<&AttackerSnapshot> for FireSource {
    fn from(snap: &AttackerSnapshot) -> Self {
        Self {
            stable_id: snap.stable_id,
            category: snap.category,
            rx: snap.pos_rx,
            ry: snap.pos_ry,
            sub_x: snap.sub_x,
            sub_y: snap.sub_y,
            level: snap.pos_z,
            exact_z_leptons: snap.pos_exact_z_leptons,
            hull_facing: snap.hull_facing,
            barrel_facing: snap.barrel_facing,
            veterancy: snap.veterancy,
            garrison_fire_index: snap.garrison.as_ref().map(|garrison| garrison.fire_index),

            tar_com: snap.building_shot.map(|shot| shot.target()),
        }
    }
}

pub fn turret_pivot_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    entity: &GameEntity,
    weapon_index: i32,
) -> Option<ProjectileCoord> {
    let obj = interner.object_type(entity.type_ref(), rules)?;
    let source = FireSource::of_entity(entity);
    if entity.category() == EntityCategory::Infantry {
        return Some(
            fire_coordinate(
                entities,
                interner,
                terrain_objects,
                terrain,
                binary_frame,
                rules,
                &source,
                obj,
                weapon_index,
                entity.seldom.weapon_burst.index() as u8,
                Flh::default(),
            )
            .coord,
        );
    }
    let base = fire_coordinate_base(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &source,
        obj,
    );
    let building = entity.category() == EntityCategory::Structure;
    if building {
        if let Some((px, py)) = building_pixel_offset(base.art, &source) {
            let (dx, dy) = PixelConversionBounds::isometric_pixel_to_leptons(px, py);
            return Some(ProjectileCoord::new(
                base.x.wrapping_add(dx),
                base.y.wrapping_add(dy),
                base.z,
            ));
        }
        if obj.barrel_anim_is_voxel {
            return barrel_voxel_coordinate(entities, binary_frame, &source, obj, &base)
                .map(|fire| fire.coord);
        }
    }
    let (voxel_x, voxel_y) = if building && obj.turret_anim_is_voxel {
        PixelConversionBounds::isometric_pixel_to_leptons(obj.turret_anim_x, obj.turret_anim_y)
    } else {
        (0, 0)
    };
    let offset = base.art.map_or(0, |art| art.turret_offset);
    let delta = if entity.locomotor.is_some() {

        crate::util::flh_transform::native_flh_world_delta(
            0,
            0,
            0,
            offset,
            base.facings,
            0,
            base.locomotor_basis,
        )?
    } else {
        (offset, 0, 0)
    };
    Some(ProjectileCoord::new(
        base.x.wrapping_add(delta.0).wrapping_add(voxel_x),
        base.y.wrapping_add(delta.1).wrapping_add(voxel_y),
        base.z.wrapping_add(delta.2),
    ))
}

pub(crate) fn fire_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    snap: &FireSource,
    obj: &ObjectType,
    weapon_index: i32,
    burst_index: u8,
    base_coords: Flh,
) -> FireCoordinate {
    if snap.category == EntityCategory::Infantry
        && let Some(fire) = open_topped_port_coordinate(
            entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            snap,
        )
    {
        return fire;
    }
    let base_coords = if matches!(
        snap.category,
        EntityCategory::Structure | EntityCategory::Infantry
    ) {
        Flh::default()
    } else {
        base_coords
    };
    let base = fire_coordinate_base(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        snap,
        obj,
    );
    let (source_x, source_y, source_z) = (base.x, base.y, base.z);
    let aim_facing16 = base.fire_facing;
    let art = base.art;

    let flh = if weapon_index < 0 {
        obj.alternate_fire_flh((-i64::from(weapon_index) - 1) as usize)
    } else {
        let record = if let Some(entity) = entities.get(snap.stable_id) {
            super::combat_weapon::get_weapon_record(
                entity,
                obj,
                weapon_index,
                entities,
                rules,
                interner,
            )
        } else {
            super::combat_weapon::weapon_for_index(obj, snap.veterancy, weapon_index)
        };
        record.map_or_else(Flh::default, |record| record.flh)
    };
    let flh = Flh {
        forward: flh.forward.wrapping_add(base_coords.forward),
        lateral: flh.lateral.wrapping_add(base_coords.lateral),
        height: flh.height.wrapping_add(base_coords.height),
    };
    let flh_delta = flh_world_delta(
        art.map_or(0, |art| art.turret_offset),
        flh,
        base.facings,
        burst_index,
        base.locomotor_basis,
    )
    .unwrap_or((0, 0, 0));
    if snap.category == EntityCategory::Structure
        && let Some((px, py)) = building_pixel_offset(art, snap)
    {
        let (dx, dy) = PixelConversionBounds::isometric_pixel_to_leptons(px, py);

        let flh = if snap.garrison_fire_index.is_none()
            && art.is_some_and(|art| art.primary_fire_dual_offset)
        {
            flh_delta
        } else {
            (0, 0, 0)
        };
        return FireCoordinate {
            coord: ProjectileCoord::new(
                source_x.wrapping_add(flh.0).wrapping_add(dx),
                source_y.wrapping_add(flh.1).wrapping_add(dy),
                source_z.wrapping_add(flh.2),
            ),
            source_z,
            aim_facing16,
            offset_y: flh.1.wrapping_add(dy),
        };
    }

    if snap.category == EntityCategory::Structure
        && building_pixel_offset(art, snap).is_none()
        && obj.barrel_anim_is_voxel
        && let Some(fire) = barrel_voxel_coordinate(entities, binary_frame, snap, obj, &base)
    {
        return fire;
    }

    let (voxel_x, voxel_y) = if snap.category == EntityCategory::Structure
        && snap.garrison_fire_index.is_none()
        && obj.turret_anim_is_voxel
    {
        PixelConversionBounds::isometric_pixel_to_leptons(obj.turret_anim_x, obj.turret_anim_y)
    } else {
        (0, 0)
    };

    FireCoordinate {
        coord: ProjectileCoord::new(
            (source_x + flh_delta.0).wrapping_add(voxel_x),
            (source_y + flh_delta.1).wrapping_add(voxel_y),
            source_z + flh_delta.2,
        ),
        source_z,
        aim_facing16,
        offset_y: flh_delta.1.wrapping_add(voxel_y),
    }
}

struct FireBase<'r> {
    x: i32,
    y: i32,
    z: i32,
    facings: crate::util::flh_transform::FlhFacings,
    locomotor_basis: crate::util::flh_transform::FlhBasis,

    fire_facing: u16,
    art: Option<&'r ArtEntry>,
}

fn fly_locomotor_basis(
    terrain: Option<&ResolvedTerrainGrid>,
    entity: &GameEntity,
    obj: &ObjectType,
    secondary: &crate::sim::movement::FacingClass,
    frame: u32,
) -> glam::Mat4 {
    use crate::map::voxel_pose::{
        crash_fly_locomotor_matrix, normal_fly_locomotor_matrix, voxel_body_facing,
    };
    use crate::sim::movement::facing_class::RotationDirection;
    let step = step32_from_facing16(secondary.current(frame));
    if crate::sim::movement::air_movement::current_fly_height(entity, terrain) <= 0 {
        return voxel_body_facing(step);
    }
    let pitching = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.current_fly_speed())
        .is_some_and(|speed| f64::from_bits(speed.bits()) > obj.fly_pitch_speed());
    if entity.crash.is_crashing() {
        let mut angles = entity
            .rocking
            .as_ref()
            .map_or([0.; 2], |r| r.angles_native());
        if pitching {
            use crate::util::native_x87::{NativeF32Bits, X87Chop53 as X};
            let single =
                |value: f32| X::load_f32(NativeF32Bits::from_bits(value.to_bits())).unwrap();
            angles[1] = f32::from_bits(
                X::store_f32(X::add(
                    single(angles[1]),
                    single(obj.fly_pitch_angle_radians()),
                ))
                .expect("finite Fly crash pitch")
                .bits(),
            );
        }
        return crash_fly_locomotor_matrix(step, angles);
    }
    let pitch = if pitching {
        obj.fly_pitch_angle_radians()
    } else {
        0.0
    };
    let roll = if pitching {
        match secondary.rotation_direction_at(frame) {
            Some(RotationDirection::Positive) => obj.fly_roll_angle_f32(),
            Some(RotationDirection::Negative) => -obj.fly_roll_angle_f32(),
            None => 0.0,
        }
    } else {
        0.0
    };
    normal_fly_locomotor_matrix(step, pitch, roll)
}

fn fire_coordinate_base<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    u32: u32,
    rules: &'r RuleSet,
    snap: &FireSource,
    obj: &ObjectType,
) -> FireBase<'r> {
    let binary_frame = u32;
    let source_z = entities
        .get(snap.stable_id)
        .map(|entity| crate::sim::movement::ground_pose::object_world_z_leptons(entity, terrain))
        .or(snap.exact_z_leptons)
        .unwrap_or_else(|| i32::from(snap.level).wrapping_mul(LEPTONS_PER_LEVEL as i32));

    let location = crate::sim::components::DriveCoord {
        x: i32::from(snap.rx) * 256 + snap.sub_x.to_num::<i32>(),
        y: i32::from(snap.ry) * 256 + snap.sub_y.to_num::<i32>(),
        z: source_z,
    };
    let base = if snap.category == EntityCategory::Structure {
        crate::sim::movement::ground_pose::building_render_order_parts(location, false, false).0
    } else {
        location
    };
    let source_x = base.x;
    let source_y = base.y;

    let body_facing16 = snap.hull_facing.current(binary_frame);
    let aim_facing16 = snap
        .barrel_facing
        .as_ref()
        .map_or(body_facing16, |barrel| barrel.current(binary_frame));
    let matrix_facing16 = if entities
        .get(snap.stable_id)
        .and_then(|e| e.locomotor.as_ref())
        .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Fly)
    {

        aim_facing16
    } else {
        body_facing16
    };

    let art = firer_art(rules, obj);

    let locomotor_basis = entities.get(snap.stable_id).and_then(|entity| {
        use crate::rules::locomotor_type::LocomotorKind;
        let kind = entity.locomotor.as_ref()?.active_kind();
        if kind == LocomotorKind::Fly {
            return Some(fly_locomotor_basis(
                terrain,
                entity,
                obj,
                snap.barrel_facing.as_ref().unwrap_or(&snap.hull_facing),
                binary_frame,
            ));
        }
        use crate::map::voxel_pose::{VxlSlopeBlend, ground_locomotor_matrix};
        use crate::sim::movement::slope_transition::{SlopeRenderPhase, phase_for_entity};
        if !matches!(
            kind,
            LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Hover
        ) {
            return None;
        }
        let half_sizes = rules.object_voxel_half_sizes(&obj.id)?;
        let angles = entity
            .rocking
            .as_ref()
            .map_or([0.; 2], |state| state.angles_native());
        let (slope, blend) = if kind == LocomotorKind::Hover {
            let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
            (
                crate::sim::movement::hover::hover_draw_slope(entity, cells.as_ref(), angles),
                None,
            )
        } else {
            match phase_for_entity(entity, binary_frame) {
                Some(SlopeRenderPhase::Stable(slope)) => (slope, None),
                Some(SlopeRenderPhase::Transition {
                    from_slope,
                    to_slope,
                    phase_num,
                    phase_den,
                }) => (
                    to_slope,
                    Some(VxlSlopeBlend {
                        from_slope,
                        to_slope,
                        phase_num,
                        phase_den,
                    }),
                ),
                None => (0, None),
            }
        };
        Some(ground_locomotor_matrix(
            slope,
            blend,
            crate::util::direction_tables::step32_from_facing16(body_facing16),
            angles,
            half_sizes,
        ))
    });
    let (flh_facing16, fire_facing) = if snap.category == EntityCategory::Structure {
        building_fire_facings(
            entities,
            interner,
            terrain_objects,
            terrain,
            rules,
            snap,
            obj,
            art,
            aim_facing16,
        )
    } else {
        (aim_facing16, aim_facing16)
    };

    FireBase {
        x: source_x,
        y: source_y,
        z: source_z,
        facings: crate::util::flh_transform::FlhFacings {
            aim: flh_facing16,
            body: body_facing16,
            matrix: matrix_facing16,
        },
        locomotor_basis: if snap.category == EntityCategory::Structure {
            crate::util::flh_transform::FlhBasis::NoLocomotor
        } else {
            crate::util::flh_transform::FlhBasis::Locomotor(locomotor_basis)
        },
        fire_facing,
        art,
    }
}

pub fn firer_art<'r>(rules: &'r RuleSet, obj: &ObjectType) -> Option<&'r ArtEntry> {
    rules
        .art()
        .get(&obj.image)
        .or_else(|| rules.art().get(&obj.id))
}

fn building_fire_facings(
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    snap: &FireSource,
    obj: &ObjectType,
    art: Option<&ArtEntry>,
    current: u16,
) -> (u16, u16) {
    let entities = entity_store;
    let building = entities.get(snap.stable_id);
    let origin = building.map(|entity| coords_xy(super::target_coords(entity)));
    let target = snap.tar_com.and_then(|target| {
        super::resolve_target_coords(&target, entity_store, terrain_objects, terrain)
    });
    let (Some(origin), Some(target)) = (origin, target.map(coords_xy)) else {

        return (current, u16::from(round_facing16_to_8(current)) << 8);
    };
    if building.is_some_and(|entity| entity.building_upgrades().has_turret(obj, rules, interner)) {

        let fire = if obj.turret_anim_is_voxel {
            facing16_between(aim_origin(origin, obj, art), target)
        } else {
            u16::from(step32_from_facing16(current)) << 11
        };
        return (current, fire);
    }
    (
        facing16_between(origin, target),
        facing16_between(aim_origin(origin, obj, art), target),
    )
}

pub fn building_direction_to(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    building: &GameEntity,
    target: TargetKind,
) -> Option<u16> {
    let obj = interner.object_type(building.type_ref(), rules)?;
    let target = super::resolve_target_coords(&target, entities, terrain_objects, terrain)?;
    let origin = coords_xy(super::target_coords(building));
    Some(facing16_between(
        aim_origin(origin, obj, firer_art(rules, obj)),
        coords_xy(target),
    ))
}

fn aim_origin(origin: [i32; 2], obj: &ObjectType, art: Option<&ArtEntry>) -> [i32; 2] {
    let pixel = primary_fire_pixel_offset(art).or_else(|| {
        (obj.turret_anim_x != 0 || obj.turret_anim_y != 0)
            .then_some((obj.turret_anim_x, obj.turret_anim_y))
    });
    let (dx, dy) = pixel.map_or((0, 0), |(x, y)| {
        PixelConversionBounds::isometric_pixel_to_leptons(x, y)
    });
    [origin[0].wrapping_add(dx), origin[1].wrapping_add(dy)]
}

fn primary_fire_pixel_offset(art: Option<&ArtEntry>) -> Option<(i32, i32)> {
    art?.primary_fire_pixel_offset
        .filter(|&offset| offset != (0xFFFF, 0xFFFF))
}

fn coords_xy(
    (rx, ry, sub_x, sub_y): (
        u16,
        u16,
        crate::util::fixed_math::SimFixed,
        crate::util::fixed_math::SimFixed,
    ),
) -> [i32; 2] {
    [
        i32::from(rx) * 256 + sub_x.to_num::<i32>(),
        i32::from(ry) * 256 + sub_y.to_num::<i32>(),
    ]
}

fn flh_world_delta(
    turret_offset: i32,
    flh: crate::rules::flh::Flh,
    facings: crate::util::flh_transform::FlhFacings,
    burst_index: u8,
    locomotor_basis: crate::util::flh_transform::FlhBasis,
) -> Option<(i32, i32, i32)> {
    crate::util::flh_transform::native_flh_world_delta(
        flh.forward,
        flh.lateral,
        flh.height,
        turret_offset,
        facings,
        burst_index,
        locomotor_basis,
    )
}

fn open_topped_port_coordinate(
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    snap: &FireSource,
) -> Option<FireCoordinate> {
    let entities = entity_store;
    let rider = entities.get(snap.stable_id)?;
    let transport_id = rider.passenger_role().open_transport_id()?;
    let transport = entities.get(transport_id)?;
    let port = transport
        .passenger_role()
        .cargo()?
        .passengers()
        .iter()
        .position(|&id| id == snap.stable_id)?;
    let transport_obj = interner.object_type(transport.type_ref(), rules)?;

    let outer = rules
        .npatch_fixes()
        .then(|| outermost_transporter(entity_store, transport_id))
        .flatten()
        .and_then(|id| entities.get(id));
    let source = outer.map_or_else(
        || FireSource::of_entity(transport),
        |outer| FireSource::of_entity_at(transport, outer),
    );
    let base = fire_coordinate_base(
        entity_store,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &source,
        transport_obj,
    );
    let flh = transport_obj.alternate_fire_flh(port);
    let burst_index = (transport.seldom.weapon_burst.index() & 1) as u8;
    let delta = flh_world_delta(
        base.art.map_or(0, |art| art.turret_offset),
        flh,
        base.facings,
        burst_index,
        base.locomotor_basis,
    )
    .unwrap_or((0, 0, 0));
    let rider_aim = fire_coordinate_base(
        entity_store,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        snap,
        interner.object_type(rider.type_ref(), rules)?,
    )
    .facings
    .aim;
    Some(FireCoordinate {
        coord: ProjectileCoord::new(base.x + delta.0, base.y + delta.1, base.z + delta.2),
        source_z: base.z,
        aim_facing16: rider_aim,
        offset_y: delta.1,
    })
}

fn building_pixel_offset(art: Option<&ArtEntry>, snap: &FireSource) -> Option<(i32, i32)> {
    if let Some(fire_index) = snap.garrison_fire_index {

        return Some(
            usize::try_from(fire_index)
                .ok()
                .and_then(|index| art?.muzzle_flash_positions.get(index).copied())
                .unwrap_or((0, 0)),
        );
    }

    primary_fire_pixel_offset(art)
}

fn barrel_voxel_coordinate(
    entities: &EntityStore,
    binary_frame: u32,
    snap: &FireSource,
    obj: &ObjectType,
    base: &FireBase,
) -> Option<FireCoordinate> {

    let entity = entities.get(snap.stable_id)?;
    let frame = binary_frame;

    let (delta_x, delta_y, delta_z) =
        crate::util::flh_transform::native_building_barrel_world_delta(
            obj.barrel_voxel.building_pivot,
            obj.barrel_voxel.rotate_pivot,
            obj.barrel_voxel.pitch_pivot,
            snap.hull_facing.current(frame),
            entity.barrel_elevation().current(frame),
        )?;
    let (voxel_x, voxel_y) =
        PixelConversionBounds::isometric_pixel_to_leptons(obj.turret_anim_x, obj.turret_anim_y);
    Some(FireCoordinate {
        coord: ProjectileCoord::new(
            base.x.wrapping_add(delta_x).wrapping_add(voxel_x),
            base.y.wrapping_add(delta_y).wrapping_add(voxel_y),
            base.z.wrapping_add(delta_z),
        ),
        source_z: base.z,
        aim_facing16: base.fire_facing,
        offset_y: delta_y.wrapping_add(voxel_y),
    })
}

pub(crate) fn muzzle_anim_name(
    weapon: &crate::rules::weapon_type::WeaponType,
    aim_facing16: u16,
    occupied_fire: bool,
    in_open_transport: bool,
    ares: bool,
    ra2: bool,
) -> Option<&str> {
    use crate::util::direction_tables::{ares_facing_bucket, muzzle_anim_index_8way};
    let picked = if occupied_fire && !ra2 {
        weapon.occupant_anim.as_deref()
    } else {
        let count = weapon.anim.len();
        let index = if ares {
            usize::try_from(ares_facing_bucket(
                u32::try_from(count).unwrap_or(u32::MAX),
                aim_facing16,
            ))
            .unwrap_or(usize::MAX)
        } else if count == 8 {
            usize::from(muzzle_anim_index_8way(aim_facing16))
        } else {
            0
        };
        weapon.anim.get(index).map(String::as_str)
    };
    picked.or_else(|| {
        in_open_transport
            .then_some(weapon.open_topped_anim.as_deref())
            .flatten()
    })
}

pub fn building_muzzle_z_adjust(offset_y: i32, occupied: bool) -> i32 {
    if occupied {
        return OCCUPIED_MUZZLE_Z_ADJUST;
    }
    (offset_y / 4).wrapping_neg().min(0)
}

const OCCUPIED_MUZZLE_Z_ADJUST: i32 = -200;

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::util::fixed_math::SimFixed;

    fn rules() -> RuleSet {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n0=E1\n1=INIT\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=BUNK\n1=TOWER\n\
             [Animations]\n0=F0\n1=F1\n2=F2\n3=F3\n4=F4\n5=F5\n6=F6\n7=F7\n8=GUNFIRE\n9=SPARE\n\
             [E1]\nStrength=125\nImage=GI\nPrimary=M60\nSecondary=ONE\n\
             [INIT]\nStrength=125\nPrimary=JAB\n\
             [BUNK]\nStrength=500\nCanBeOccupied=yes\n\
             [TOWER]\nStrength=500\nPrimary=M60\nSecondary=BARE\n\
             [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\nOccupantAnim=UCFLASH\n\
             Anim=F0,F1,F2,F3,F4,F5,F6,F7\n\
             [ONE]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\nAnim=GUNFIRE,SPARE\n\
             [BARE]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\
             [JAB]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\nOpenToppedAnim=GUNFIRE\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            ),
            &IniFile::from_str(
                "[GI]\nPrimaryFireFLH=0,0,105\nSecondaryFireFLH=0,0,90\n\
             [BUNK]\nMuzzleFlash0=30,15\nMuzzleFlash1=-30,15\n\
             [TOWER]\nPrimaryFirePixelOffset=30,15\nPrimaryFireDualOffset=yes\n",
            ),
        )
        .unwrap();
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
            "[GI]\nPrimaryFireFLH=0,0,105\nSecondaryFireFLH=0,0,90\n\
             [BUNK]\nMuzzleFlash0=30,15\nMuzzleFlash1=-30,15\n\
             [TOWER]\nPrimaryFirePixelOffset=30,15\nPrimaryFireDualOffset=yes\n",
        )));
        rules
    }

    fn source(category: EntityCategory) -> FireSource {
        FireSource {
            stable_id: 999,
            category,
            rx: 10,
            ry: 11,
            sub_x: SimFixed::from_num(128),
            sub_y: SimFixed::from_num(128),
            level: 2,
            exact_z_leptons: None,
            hull_facing: crate::sim::movement::FacingClass::new(0, 0),
            barrel_facing: None,
            veterancy: 0,
            garrison_fire_index: None,
            tar_com: None,
        }
    }

    const X: i32 = 10 * 256 + 128;
    const Y: i32 = 11 * 256 + 128;
    const Z: i32 = 2 * 104;

    #[test]
    fn retail_boris_plane_burst_uses_its_banked_locomotor_matrix() {
        use crate::sim::movement::FacingClass;
        use crate::util::native_x87::NativeF64Bits;
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };

        let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 128);
        let id = world
            .spawn_object("BPLN", "Russians", 90, 71, 0, &rules)
            .unwrap();
        world.session.set_binary_frame_for_test(146);
        let facing: FacingClass = serde_json::from_value(serde_json::json!({
            "current": 11242, "prev": 23140, "start_frame": 146,
            "duration_frames": 23, "rot_per_frame": 512
        }))
        .unwrap();
        let actor = world.substrate.entities.get_mut(id).unwrap();
        actor.position.set_sub_x_for_test(SimFixed::from_num(158));
        actor.position.set_sub_y_for_test(SimFixed::from_num(18));
        actor.position.set_exact_z_leptons_for_test(Some(1916));
        actor.body_facing = facing;
        actor.barrel_facing = Some(facing);
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .set_current_speed_bits_for_test(NativeF64Bits::ONE);
        assert_eq!(facing.current(146), 23133);
        let obj = rules.object("BPLN").unwrap();
        for (speed, z, expected) in [
            (
                NativeF64Bits::ONE,
                1916,
                [[23266, 18136, 1867], [23171, 18279, 1965]],
            ),

            (
                NativeF64Bits::from_bits(0x3fd0_0000_0000_0000),
                1916,
                [[23274, 18125, 1916], [23164, 18291, 1916]],
            ),

            (
                NativeF64Bits::ONE,
                0,
                [[23274, 18125, 0], [23164, 18291, 0]],
            ),
        ] {
            let actor = world.substrate.entities.get_mut(id).unwrap();
            actor.position.set_exact_z_leptons_for_test(Some(z));
            actor
                .locomotor
                .as_mut()
                .unwrap()
                .fly_runtime_mut()
                .unwrap()
                .set_current_speed_bits_for_test(speed);
            let source = FireSource::of_entity(world.substrate.entities.get(id).unwrap());
            for (burst, [x, y, z]) in expected.into_iter().enumerate() {
                let fire = fire_coordinate(
                    &world.substrate.entities,
                    &world.interner,
                    &world.terrain_objects,
                    world.resolved_terrain.as_ref(),
                    world.session.binary_frame(),
                    &rules,
                    &source,
                    obj,
                    0,
                    burst as u8,
                    Flh::default(),
                );
                assert_eq!(
                    fire.coord,
                    ProjectileCoord::new(x, y, z),
                    "{speed:?} burst{burst}"
                );
            }
        }
    }

    #[test]
    fn numbered_weapon_index_and_elite_weapon_binding_reach_fire_coordinate() {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=FV\n[FV]\nTurretCount=4\nWeaponCount=3\n\
             Weapon1=W\nWeapon3=W\nEliteWeapon3=WE\n[W]\nDamage=1\n[WE]\nDamage=2\n",
            ),
            &IniFile::from_str(
                "[FV]\nWeapon1FLH=0,0,3\nWeapon3FLH=0,0,6\n\
             EliteWeapon1FLH=0,0,99\nEliteWeapon3FLH=0,0,9\n",
            ),
        )
        .unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
            "[FV]\nWeapon1FLH=0,0,3\nWeapon3FLH=0,0,6\n\
             EliteWeapon1FLH=0,0,99\nEliteWeapon3FLH=0,0,9\n",
        )));
        let world = Simulation::new();
        let mut shooter = source(EntityCategory::Unit);
        let obj = rules.object("FV").unwrap();
        assert_eq!(
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &shooter,
                obj,
                2,
                0,
                Flh::default()
            )
            .coord
            .z,
            Z + 6
        );
        shooter.veterancy = 200;
        assert_eq!(
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &shooter,
                obj,
                2,
                0,
                Flh::default()
            )
            .coord
            .z,
            Z + 9
        );

        assert_eq!(
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &shooter,
                obj,
                0,
                0,
                Flh::default()
            )
            .coord
            .z,
            Z + 3
        );
    }

    fn layered_firing_offset_rules(map: &str) -> RuleSet {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=TEST\n[TEST]\nImage=OLD\nTurretCount=2\nWeaponCount=1\nWeapon1=W\n[W]\nDamage=1\n",
        ));
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(map));
        let art = IniFile::from_str("[OLD]\nVoxel=yes\nWeapon1FLH=0,0,73\n[NEW]\nVoxel=yes\n");
        let mut rules =
            RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        rules
    }

    #[test]
    fn image_change_keeps_the_previously_read_weapon_firing_offset() {

        let retained = layered_firing_offset_rules("[TEST]\nImage=NEW\n");
        let unchanged = layered_firing_offset_rules("[TEST]\n");
        let world = Simulation::new();
        let source = source(EntityCategory::Unit);
        let shot = |rules: &RuleSet| {
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                rules,
                &source,
                rules.object("TEST").unwrap(),
                0,
                0,
                Flh::default(),
            )
        };
        assert_eq!(shot(&retained), shot(&unchanged));
        assert_eq!(shot(&retained).coord.z, Z + 73);
    }

    #[test]
    fn reducing_weapon_count_keeps_the_skipped_firing_offset() {

        let retained = layered_firing_offset_rules("[TEST]\nWeaponCount=0\n");
        let unchanged = layered_firing_offset_rules("[TEST]\n");
        let world = Simulation::new();
        let source = source(EntityCategory::Unit);
        let shot = |rules: &RuleSet| {
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                rules,
                &source,
                rules.object("TEST").unwrap(),
                0,
                0,
                Flh::default(),
            )
        };
        assert_eq!(shot(&retained), shot(&unchanged));
        assert_eq!(shot(&retained).coord.z, Z + 73);
    }

    #[test]
    fn a_stored_firers_exact_height_carries_into_the_fire_coordinate() {
        let rules = rules();
        let mut world = Simulation::new();
        let id = world.substrate.allocate_stable_id();
        let mut gi =
            crate::sim::game_entity::GameEntity::test_default(id, "E1", "Americans", 10, 11);
        gi.position.set_exact_z_leptons_for_test(Some(333));
        world.substrate.entities.insert(gi);
        let mut shooter = source(EntityCategory::Infantry);
        shooter.stable_id = id;
        let fire = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &shooter,
            rules.object("E1").unwrap(),
            0,
            0,
            Flh::default(),
        );
        assert_eq!((fire.source_z, fire.coord.z), (333, 333 + 105));
    }

    #[test]
    fn an_occupied_building_fires_from_the_occupants_muzzle_port() {
        let (rules, world) = (rules(), Simulation::new());
        let obj = rules.object("BUNK").unwrap();
        let mut bunker = source(EntityCategory::Structure);

        bunker.garrison_fire_index = Some(0);
        let port0 = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &bunker,
            obj,
            0,
            0,
            Flh::default(),
        );
        assert_eq!(port0.coord, ProjectileCoord::new(X - 128 + 256, Y - 128, Z));
        assert_eq!(port0.offset_y, 0);

        bunker.garrison_fire_index = Some(1);
        let port1 = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &bunker,
            obj,
            0,
            0,
            Flh::default(),
        );
        assert_eq!(port1.coord, ProjectileCoord::new(X - 128, Y - 128 + 256, Z));
        assert_eq!(port1.offset_y, 256);

        bunker.garrison_fire_index = Some(7);
        let none = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &bunker,
            obj,
            0,
            0,
            Flh::default(),
        );
        assert_eq!(none.coord, ProjectileCoord::new(X - 128, Y - 128, Z));
    }

    #[test]
    fn muzzle_anim_pick_follows_the_native_ladder() {
        let rules = rules();
        let eight = rules.weapon("M60").unwrap();

        assert_eq!(
            muzzle_anim_name(eight, 0x0000, false, false, false, false),
            Some("F1")
        );
        assert_eq!(
            muzzle_anim_name(eight, 0x4000, false, false, false, false),
            Some("F3")
        );
        assert_eq!(
            muzzle_anim_name(eight, 0xE000, false, false, false, false),
            Some("F0")
        );

        assert_eq!(
            muzzle_anim_name(eight, 0x4000, true, false, false, false),
            Some("UCFLASH")
        );

        let one = rules.weapon("ONE").unwrap();
        assert_eq!(
            muzzle_anim_name(one, 0x4000, false, false, false, false),
            Some("GUNFIRE")
        );

        assert_eq!(
            muzzle_anim_name(one, 0x4000, true, false, false, false),
            None
        );
        assert_eq!(
            muzzle_anim_name(rules.weapon("BARE").unwrap(), 0, false, false, false, false),
            None
        );

        let jab = rules.weapon("JAB").unwrap();
        assert_eq!(
            muzzle_anim_name(jab, 0, false, true, false, false),
            Some("GUNFIRE")
        );
        assert_eq!(muzzle_anim_name(jab, 0, false, false, false, false), None);
        assert_eq!(
            muzzle_anim_name(eight, 0x4000, false, true, false, false),
            Some("F3")
        );
        assert_eq!(
            muzzle_anim_name(rules.weapon("BARE").unwrap(), 0, false, true, false, false),
            None
        );
    }

    #[test]
    fn ra2_occupied_building_keeps_the_weapons_own_anim() {
        let rules = rules();
        let one = rules.weapon("ONE").unwrap();
        let m60 = rules.weapon("M60").unwrap();

        assert_eq!(
            muzzle_anim_name(one, 0x4000, true, false, false, false),
            None
        );
        assert_eq!(
            muzzle_anim_name(m60, 0x4000, true, false, false, false),
            Some("UCFLASH")
        );

        assert_eq!(
            muzzle_anim_name(one, 0x4000, true, false, false, true),
            Some("GUNFIRE"),
            "RA2 has no OccupantAnim, so the weapon's Anim must play"
        );
        assert_eq!(
            muzzle_anim_name(m60, 0x4000, true, false, false, true),
            Some("F3"),
            "RA2 keeps the ordinary facing-picked Anim ladder"
        );
    }

    #[test]
    fn ares_picks_a_muzzle_anim_from_any_list_of_eight_or_more() {
        let mut weapon = rules().weapon("M60").unwrap().clone();
        weapon.anim = (0..16).map(|i| format!("A{i}")).collect();

        fn pick(
            weapon: &crate::rules::weapon_type::WeaponType,
            facing: u16,
            ares: bool,
        ) -> Option<&str> {
            muzzle_anim_name(weapon, facing, false, false, ares, false)
        }
        assert_eq!(pick(&weapon, 0x0000, true), Some("A2"));
        assert_eq!(pick(&weapon, 0xF000, true), Some("A1"));
        assert_eq!(pick(&weapon, 0x0000, false), Some("A0"));

        weapon.anim.truncate(9);
        assert_eq!(pick(&weapon, 0x4000, true), Some("A3"));
        assert_eq!(pick(&weapon, 0x4000, false), Some("A0"));
    }

    #[test]
    fn building_muzzle_z_adjust_follows_the_native_clamp() {

        assert_eq!(building_muzzle_z_adjust(130, false), -32);

        assert_eq!(building_muzzle_z_adjust(3, false), 0);
        assert_eq!(building_muzzle_z_adjust(7, false), -1);

        assert_eq!(building_muzzle_z_adjust(-130, false), 0);
        assert_eq!(building_muzzle_z_adjust(-130, true), -200);
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "fire_coord_building_tests.rs"]
mod building_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "fire_coord_hover_tests.rs"]
mod hover_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
mod control_link_port_tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::FrameEffects;

}
