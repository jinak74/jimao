use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::{FrameChannel, LifecycleOutput};
use crate::util::native_x87::NativeF32Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaserBirth {
    pub frame: i32,
    pub from: ProjectileCoord,
    pub to: ProjectileCoord,
    pub z_adjust: i32,
    pub duration: i32,
    pub width: i32,

    pub supported: bool,
    pub color: LaserColor,

    pub fade_start: NativeF32Bits,

    pub fade_end: NativeF32Bits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaserColor {

    House(InternedId),

    HouseWithHalfOuter { owner: InternedId, spread: [u8; 3] },
    Explicit {
        inner: [u8; 3],
        outer: [u8; 3],
        spread: [u8; 3],
    },
}

pub(crate) fn fired(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    source_id: u64,
    target: super::TargetKind,
    weapon_index: i32,
    weapon: &WeaponType,
    prism_support_count: i32,
) {
    if super::world_fire::fire_at_effect(weapon) != super::world_fire::FireAtEffect::Laser {
        return;
    }

    let thickness = weapon.ares_visuals.laser_thickness;
    let Some(source) = entities.get(source_id) else {
        return;
    };
    let Some(obj) = interner.object_type(source.type_ref(), rules) else {
        return;
    };

    let weapon = if source.category() == EntityCategory::Structure {
        let Some(current) =
            super::combat_weapon::current_weapon(source, obj, entities, rules, interner)
        else {
            return;
        };
        current
    } else {
        weapon
    };

    let (width, supported) = if rules.ares() {
        if source.category() == EntityCategory::Structure {
            let forwarding = obj.building_type_ext().prism_forwarding();
            let base = if thickness < 0 { 3 } else { thickness };
            if forwarding.can_attack() && prism_support_count > 0 {
                let width = match forwarding.intensity() {
                    intensity @ i32::MIN..0 => base.wrapping_sub(intensity),
                    0 => base,
                    intensity => base.wrapping_add(intensity.wrapping_mul(prism_support_count)),
                };
                (width, true)
            } else {
                (base, false)
            }
        } else if thickness < 0 {
            (2, false)
        } else {
            (thickness, thickness > 3)
        }
    } else {
        let prism = source.category() == EntityCategory::Structure && rules.is_prism_type(obj);
        let supported = prism && prism_support_count > 0;

        let width = if prism {
            if supported { 5 } else { 3 }
        } else if source.category() != EntityCategory::Structure && weapon.is_house_color {
            2
        } else {
            1
        };
        (width, supported)
    };
    if let Some(laser) = create(
        entities,
        interner,
        terrain_objects,
        session,
        lifecycle_outputs,
        terrain,
        shared_cell_dummy,
        rules,
        source_id,
        target.projectile_target(terrain_objects, terrain),
        weapon_index,
        weapon,
        None,
    ) {

        laser.width = width;
        laser.supported = supported;
    }
}

pub(crate) fn create<'w>(
    entities: &'w EntityStore,
    interner: &'w StringInterner,
    terrain_objects: &'w TerrainObjectStore,
    session: &'w ScenarioSession,
    lifecycle_outputs: &'w mut FrameChannel<LifecycleOutput>,
    terrain: Option<&'w ResolvedTerrainGrid>,
    shared_cell_dummy: &'w SharedCellDummy,
    rules: &RuleSet,
    source_id: u64,
    target: ProjectileTarget,
    weapon_index: i32,
    weapon: &WeaponType,
    from: Option<ProjectileCoord>,
) -> Option<&'w mut LaserBirth> {
    let source = entities.get(source_id)?;
    #[cfg(feature = "phobos")]
    let single_color = weapon.phobos_laser_is_single_color;
    #[cfg(not(feature = "phobos"))]
    let single_color = false;
    let color = if weapon.is_house_color {
        LaserColor::House(source.owner())
    } else if single_color {

        LaserColor::Explicit {
            inner: weapon.laser_inner_color,
            outer: [0; 3],
            spread: [0; 3],
        }
    } else {
        LaserColor::Explicit {
            inner: weapon.laser_inner_color,
            outer: weapon.laser_outer_color,
            spread: weapon.laser_outer_spread,
        }
    };
    let (from, z_adjust) =
        if let Some(from) = from.filter(|coord| *coord != ProjectileCoord::new(0, 0, 0)) {
            (from, 0)
        } else {
            let object = interner.object_type(source.type_ref(), rules)?;
            let from = super::fire_coord::fire_coordinate(
                entities,
                interner,
                terrain_objects,
                terrain,
                session.binary_frame(),
                rules,
                &super::fire_coord::FireSource::of_entity(source),
                object,
                weapon_index,
                (source.seldom.weapon_burst.index() & 1) as u8,
                Default::default(),
            )
            .coord;
            (
                from,
                super::fire_coord::effect_z_adjust(
                    terrain,
                    source,
                    from,
                    super::fire_coord::EffectDepthProjection::ClampedBuilding,
                ),
            )
        };
    let to = super::fire_coord::effect_target_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        target,
    )?;
    let birth = construct(
        session,
        &mut *lifecycle_outputs,
        from,
        to,
        z_adjust,
        weapon.laser_duration,
        color,
        NativeF32Bits::POSITIVE_ZERO,
    );

    if rules.ares() && weapon.ares_visuals.laser_thickness > 1 {
        birth.width = weapon.ares_visuals.laser_thickness;
    }
    Some(birth)
}

#[cfg(feature = "phobos")]
pub(crate) fn create_effect(
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    house: Option<InternedId>,
    from: ProjectileCoord,
    to: ProjectileCoord,
    weapon: &WeaponType,
) {
    let (color, width, supported) = if weapon.is_house_color || weapon.phobos_laser_is_single_color
    {
        let color = match (weapon.is_house_color, house) {
            (true, Some(house)) => LaserColor::House(house),
            _ => LaserColor::Explicit {
                inner: weapon.laser_inner_color,
                outer: [0; 3],
                spread: [0; 3],
            },
        };
        let width = weapon.phobos_laser_thickness;
        (color, width, width > 3)
    } else {
        (
            LaserColor::Explicit {
                inner: weapon.laser_inner_color,
                outer: weapon.laser_outer_color,
                spread: weapon.laser_outer_spread,
            },
            3,
            false,
        )
    };
    let birth = construct(
        session,
        &mut *lifecycle_outputs,
        from,
        to,
        0,
        weapon.laser_duration,
        color,
        NativeF32Bits::POSITIVE_ZERO,
    );
    birth.width = width;
    birth.supported = supported;
}

pub(crate) fn construct<'a>(
    session: &ScenarioSession,
    lifecycle_outputs: &'a mut FrameChannel<LifecycleOutput>,
    from: ProjectileCoord,
    to: ProjectileCoord,
    z_adjust: i32,
    duration: i32,
    color: LaserColor,
    fade_end: NativeF32Bits,
) -> &'a mut LaserBirth {
    let birth = lifecycle_outputs.emit_and_finish(LifecycleOutput::LaserCreated(LaserBirth {
        frame: session.binary_frame() as i32,
        from,
        to,
        z_adjust,
        duration,
        width: 1,
        supported: false,
        color,
        fade_start: NativeF32Bits::ONE,
        fade_end,
    }));
    let LifecycleOutput::LaserCreated(laser) = birth else {
        unreachable!("newly appended laser birth")
    };
    laser
}

pub(crate) fn support(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    source_id: u64,
    to: ProjectileCoord,
) {
    let Some(from) = support_source(
        entities,
        interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        source_id,
    ) else {
        return;
    };
    let Some(owner) = entities.get(source_id).map(|source| source.owner()) else {
        return;
    };
    support_beam(
        session,
        lifecycle_outputs,
        rules,
        owner,
        from,
        to,
        None,
        0,
        0,
    );
}

pub(crate) fn support_source(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    source_id: u64,
) -> Option<ProjectileCoord> {
    let source = entities.get(source_id)?;
    let obj = interner.object_type(source.type_ref(), rules)?;
    Some(
        super::fire_coord::fire_coordinate(
            entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            &super::fire_coord::FireSource::of_entity(source),
            obj,
            0,
            (source.seldom.weapon_burst.index() & 1) as u8,
            Default::default(),
        )
        .coord,
    )
}

pub(crate) fn support_beam(
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    rules: &RuleSet,
    owner: InternedId,
    from: ProjectileCoord,
    to: ProjectileCoord,
    weapon: Option<&WeaponType>,
    supporting_prisms: i32,
    intensity: i32,
) {
    let (color, duration) = match weapon {
        None => (
            LaserColor::House(owner),
            rules.general.prism_support.duration,
        ),
        Some(weapon) if weapon.is_house_color => (LaserColor::House(owner), weapon.laser_duration),
        Some(weapon) => (
            LaserColor::Explicit {
                inner: weapon.laser_inner_color,
                outer: weapon.laser_outer_color,
                spread: weapon.laser_outer_spread,
            },
            weapon.laser_duration,
        ),
    };
    let birth = construct(
        session,
        &mut *lifecycle_outputs,
        from,
        to,
        0,
        duration,
        color,
        NativeF32Bits::POSITIVE_ZERO,
    );
    birth.width = 3;

    if rules.ares()
        && let Some(weapon) = weapon
        && weapon.ares_visuals.laser_thickness >= 0
    {
        birth.width = weapon.ares_visuals.laser_thickness;
    }
    if supporting_prisms > 0 {
        if intensity < 0 {
            birth.width = birth.width.wrapping_sub(intensity);
        } else if intensity > 0 {
            birth.width = birth
                .width
                .wrapping_add(intensity.wrapping_mul(supporting_prisms));
        }
        birth.supported = birth.width > 5;
    }
}
