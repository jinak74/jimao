use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_effect_particle_system;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElectricBoltBirth {
    pub frame: i32,
    pub from: ProjectileCoord,
    pub to: ProjectileCoord,
    pub z_adjust: i32,
    pub phase: i32,
    pub alternate_color: bool,

    pub colors: [Option<[u8; 3]>; 3],

    pub owner: Option<ElectricBoltOwner>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElectricBoltOwner {
    pub unit: u64,
    pub weapon_index: i32,
}

fn bolt_source(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    index: i32,
) -> ProjectileCoord {
    super::fire_coord::fire_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &super::fire_coord::FireSource::of_entity(source),
        object,
        index,
        (source.seldom.weapon_burst.index() & 1) as u8,
        Default::default(),
    )
    .coord
}

pub fn owner_source(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    owner: ElectricBoltOwner,
) -> Option<ProjectileCoord> {
    let source = entities.get(owner.unit)?;
    let object = interner.object_type(source.type_ref(), rules)?;
    Some(bolt_source(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        source,
        object,
        owner.weapon_index,
    ))
}

pub(crate) fn fired(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    target: super::TargetKind,
    fired_weapon: &crate::rules::weapon_type::WeaponType,
) {
    if super::world_fire::fire_at_effect(fired_weapon)
        != super::world_fire::FireAtEffect::ElectricBolt
    {
        return;
    }
    let Some(source) = substrate.entities.get(source_id) else {
        return;
    };
    let Some(object) = interner.object_type(source.type_ref(), rules) else {
        return;
    };
    let Some((index, Some(selected))) = super::combat_weapon::select_weapon_against(
        rules,
        source,
        object,
        &super::combat_weapon::attacker_facts(source, object),
        Some(&target),
        &substrate.entities,
        &*terrain_objects,
        overlays,
        binary_frame,
        interner,
        terrain,
        Some(alliances),
    ) else {
        return;
    };
    let from = bolt_source(
        &substrate.entities,
        interner,
        &*terrain_objects,
        terrain,
        binary_frame,
        rules,
        source,
        object,
        index,
    );

    let owner = (source.category() == crate::map::entities::EntityCategory::Unit
        && source.is_object_alive()
        && !source.in_limbo())
    .then_some(ElectricBoltOwner {
        unit: source_id,
        weapon_index: index,
    });
    create(
        substrate,
        interner,
        terrain_objects,
        main_rng,
        native_unique_ids_slot,
        lifecycle_outputs,
        lifecycle_test_events,
        projectiles,
        waves,
        effect_anims,
        terrain,
        shared_cell_dummy,
        smudge_grid,
        alpha_shapes,
        binary_frame,
        rules,
        source_id,
        target.projectile_target(&*terrain_objects, terrain),
        selected.weapon,
        from,
        owner,
    );
}

pub(crate) fn create(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    target: crate::sim::projectile::ProjectileTarget,
    weapon: &crate::rules::weapon_type::WeaponType,
    from: ProjectileCoord,
    owner: Option<ElectricBoltOwner>,
) {
    let Some(source) = substrate.entities.get(source_id) else {
        return;
    };
    let z_adjust = super::fire_coord::effect_z_adjust(
        terrain,
        source,
        from,
        super::fire_coord::EffectDepthProjection::ClampedBuilding,
    );
    let Some(to) = super::fire_coord::effect_target_coordinate(
        &substrate.entities,
        interner,
        &*terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        target,
    ) else {
        return;
    };

    emit(
        substrate,
        interner,
        terrain_objects,
        main_rng,
        native_unique_ids_slot,
        lifecycle_outputs,
        lifecycle_test_events,
        projectiles,
        waves,
        effect_anims,
        terrain,
        shared_cell_dummy,
        smudge_grid,
        alpha_shapes,
        binary_frame,
        rules,
        from,
        to,
        z_adjust,
        weapon,
        owner,
        rules.ares(),
    );
}

#[cfg(feature = "phobos")]
pub(crate) fn create_effect(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    from: ProjectileCoord,
    to: ProjectileCoord,
    weapon: &crate::rules::weapon_type::WeaponType,
    owner: Option<ElectricBoltOwner>,
) {
    emit(
        substrate,
        interner,
        terrain_objects,
        main_rng,
        native_unique_ids_slot,
        lifecycle_outputs,
        lifecycle_test_events,
        projectiles,
        waves,
        effect_anims,
        terrain,
        shared_cell_dummy,
        smudge_grid,
        alpha_shapes,
        binary_frame,
        rules,
        from,
        to,
        0,
        weapon,
        owner,
        false,
    );
}

fn emit(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    from: ProjectileCoord,
    to: ProjectileCoord,
    z_adjust: i32,
    weapon: &crate::rules::weapon_type::WeaponType,
    owner: Option<ElectricBoltOwner>,
    ares_ext: bool,
) {
    let alternate_color = weapon.is_alternate_color;
    let visuals = ares_ext.then_some(&weapon.ares_visuals);
    let colors = visuals.map_or([None; 3], |visuals| visuals.bolt_colors);

    let phase = main_rng.next_range_i32_inclusive(0, 256);
    lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::ElectricBoltCreated(
        ElectricBoltBirth {
            frame: binary_frame as i32,
            from,
            to,
            z_adjust,
            phase,
            alternate_color,
            colors,
            owner,
        },
    ));

    let default_system = || rules.combat_damage.default_spark_system.as_deref();

    let system = match visuals.and_then(|visuals| visuals.bolt_particle_system.as_ref()) {
        Some(system) => system.as_deref(),
        None => default_system(),
    };
    if let Some(system_type) = system.and_then(|name| rules.ps_type_id_by_name(name)) {
        spawn_effect_particle_system(
            substrate,
            interner,
            terrain_objects,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            waves,
            effect_anims,
            terrain,
            shared_cell_dummy,
            smudge_grid,
            alpha_shapes,
            system_type,
            glam::IVec3::new(to.x, to.y, to.z),
            None,
            None,
            glam::IVec3::ZERO,
            None,
            rules,
        );
    }
}
