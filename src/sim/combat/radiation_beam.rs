use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::util::native_x87::{MaskedX87Chop53 as M, NativeF64Bits};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadiationBeamBirth {
    pub frame: i32,
    pub from: ProjectileCoord,
    pub to: ProjectileCoord,
    pub z_adjust: i32,
    pub color: [u8; 3],

    pub house: Option<crate::sim::intern::InternedId>,
    pub house_color: BeamHouseColor,
    pub duration: i32,
    pub amplitude: NativeF64Bits,

    pub eruption: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeamHouseColor {

    None,

    Laser,

    House,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CopiedBeamMode {
    Radiation,
    Chrono,
}

pub(crate) fn fired(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    target: super::TargetKind,
    weapon: &crate::rules::weapon_type::WeaponType,
    weapon_index: i32,
) {
    if super::world_fire::fire_at_effect(weapon) != super::world_fire::FireAtEffect::RadiationBeam {
        return;
    }
    let mode = if rules
        .weapon_warhead(weapon)
        .is_some_and(|warhead| warhead.temporal)
    {
        CopiedBeamMode::Chrono
    } else {
        CopiedBeamMode::Radiation
    };
    create(
        entities,
        interner,
        terrain_objects,
        lifecycle_outputs,
        terrain,
        shared_cell_dummy,
        binary_frame,
        rules,
        source_id,
        target.projectile_target(terrain_objects, terrain),
        mode,
        Some((weapon_index, weapon)),
    );
}

pub(crate) fn create(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    target: crate::sim::projectile::ProjectileTarget,
    mode: CopiedBeamMode,
    fired_weapon: Option<(i32, &crate::rules::weapon_type::WeaponType)>,
) {

    let flh_index = if rules.ares() {
        fired_weapon.map_or(0, |(index, _)| index)
    } else {
        0
    };
    let Some(source) = entities.get(source_id) else {
        return;
    };
    let Some(object) = interner.object_type(source.type_ref(), rules) else {
        return;
    };
    let from = super::fire_coord::fire_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &super::fire_coord::FireSource::of_entity(source),
        object,
        flh_index,
        (source.seldom.weapon_burst.index() & 1) as u8,
        Default::default(),
    )
    .coord;
    let owner = source.owner();
    let z_adjust = super::fire_coord::effect_z_adjust(
        terrain,
        source,
        from,
        super::fire_coord::EffectDepthProjection::ChangedY,
    );
    let Some(to) = super::fire_coord::effect_target_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        target,
    ) else {
        return;
    };

    if rules.ares()
        && let Some((_, weapon)) = fired_weapon
    {
        let visuals = &weapon.ares_visuals;
        let [rad_color, chrono_color] = [
            mode_color(rules, CopiedBeamMode::Radiation),
            mode_color(rules, CopiedBeamMode::Chrono),
        ];
        let color = visuals.beam_color(
            matches!(mode, CopiedBeamMode::Chrono),
            chrono_color,
            rad_color,
        );
        emit(
            lifecycle_outputs,
            RadiationBeamBirth {
                frame: binary_frame as i32,
                from,
                to,
                z_adjust,
                color,
                house: Some(owner),
                house_color: if visuals.beam_is_house_color {
                    BeamHouseColor::House
                } else {
                    BeamHouseColor::None
                },
                duration: visuals.beam_duration,
                amplitude: visuals.beam_amplitude,
                eruption: false,
            },
        );
        return;
    }
    create_endpoints(
        lifecycle_outputs,
        binary_frame,
        rules,
        from,
        to,
        z_adjust,
        mode,
        None,
    );
}

fn mode_color(rules: &crate::rules::ruleset::RuleSet, mode: CopiedBeamMode) -> [u8; 3] {
    match mode {
        CopiedBeamMode::Radiation => {
            let (r, g, b) = rules.radiation.color;
            [r, g, b]
        }
        CopiedBeamMode::Chrono => rules.general.chrono_beam_color,
    }
}

fn emit(
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    birth: RadiationBeamBirth,
) {
    lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::RadiationBeamCreated(
        birth,
    ));
}

pub(crate) fn create_endpoints(
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    from: ProjectileCoord,
    to: ProjectileCoord,
    z_adjust: i32,
    mode: CopiedBeamMode,
    house: Option<crate::sim::intern::InternedId>,
) {
    let color = mode_color(rules, mode);
    emit(
        lifecycle_outputs,
        RadiationBeamBirth {
            frame: binary_frame as i32,
            from,
            to,
            z_adjust,
            color,
            house,
            house_color: if house.is_some() {
                BeamHouseColor::Laser
            } else {
                BeamHouseColor::None
            },
            duration: 15,
            amplitude: NativeF64Bits::from_bits(40.0_f64.to_bits()),
            eruption: false,
        },
    );
}

pub(crate) fn erupted(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    main_rng: &mut SimRng,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    weapon: &crate::rules::weapon_type::WeaponType,
) {
    if super::world_fire::fire_at_effect(weapon)
        != super::world_fire::FireAtEffect::RadiationEruption
    {
        return;
    }

    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return;
    };
    let spread = M::ftol_i32_low_masked(M::load_f64(NativeF64Bits::from_bits(
        warhead.cell_spread_f64.to_bits(),
    )));
    let Some(from) = super::world_fire::object_get_coords(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        source_id,
    ) else {
        return;
    };
    let cell = [(from.x / 256) as i16, (from.y / 256) as i16];
    let (r, g, b) = rules.radiation.color;
    let frame = binary_frame as i32;
    for dx in -1_i32..=1 {
        for dy in -1_i32..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let x = cell[0].wrapping_add(dx.wrapping_mul(spread) as i16);
            let y = cell[1].wrapping_add(dy.wrapping_mul(spread) as i16);
            let center =
                crate::sim::cell_rect::get_cellclass_fallback(terrain, i32::from(x), i32::from(y))
                    .get_coords();
            let main = &mut *main_rng;
            let to = ProjectileCoord::new(
                center
                    .x
                    .wrapping_add(main.next_range_i32_inclusive(-128, 128)),
                center
                    .y
                    .wrapping_add(main.next_range_i32_inclusive(-128, 128)),
                center.z,
            );
            let duration = main.next_range_i32_inclusive(5, 20);
            let amplitude = main.next_range_i32_inclusive(100, 500);
            let _travel_rate = main.next_range_i32_inclusive(0, 20);
            lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::RadiationBeamCreated(
                RadiationBeamBirth {
                    frame,
                    from,
                    to,
                    z_adjust: 0,
                    color: [r, g, b],
                    house: None,
                    house_color: BeamHouseColor::None,
                    duration,
                    amplitude: NativeF64Bits::from_bits(f64::from(amplitude).to_bits()),
                    eruption: true,
                },
            ));
        }
    }
}
