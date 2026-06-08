use super::DamageNote;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::anim_class::EffectAnims;
use crate::sim::combat::{CombatLightRequest, RAD_NO_ATTACKER, detonation_anim};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::trigger_camera::trigger_cell_coord;

pub(crate) fn trigger_explosion_at_waypoint(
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
    combat_light_requests: &mut FrameChannel<CombatLightRequest>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    weapon_index: i32,
    waypoint: i32,
) -> Option<()> {
    let cell = session.waypoint_cell(waypoint)?;
    let weapon = rules.weapon_by_array_index(weapon_index)?;
    trigger_explosion_at_cell(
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
        combat_light_requests,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        lightning_storm,
        alpha_shapes,
        rules,
        weapon,
        cell,
        (RAD_NO_ATTACKER, None),
    )
}

pub(crate) fn trigger_explosion_at_cell(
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
    combat_light_requests: &mut FrameChannel<CombatLightRequest>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    weapon: &WeaponType,
    cell: (i16, i16),
    source: (u64, Option<InternedId>),
) -> Option<()> {

    let [x, y, z] = trigger_cell_coord(resolved_terrain.as_ref(), cell)?;
    let coordinate = ProjectileCoord::new(x, y, z);
    let damage = weapon.damage;

    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return Some(());
    };

    let land = detonation_anim::land_at(resolved_terrain.as_ref(), shared_cell_dummy, coordinate);
    if let Some(effect) = detonation_anim::explosion_effect(
        &mut *interner,
        &mut *rng,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        lightning_storm,
        rules,
        warhead,
        damage,
        land,
        coordinate,
        coordinate,
        false,
    ) {
        super::damage_consequences::admit_explosion_effect(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *houses,
            effect_anims,
            &mut *resolved_terrain,
            shared_cell_dummy,
            &mut *overlay_grid,
            &mut *smudge_grid_slot,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            effect,
        );
    }

    let warhead_ref = interner.intern(&warhead.id);
    combat_light_requests.emit(CombatLightRequest::Impact {
        target_id: None,
        damage,
        warhead_ref,
        coord: coordinate,
        force_create: false,
        flags: 0,
    });
    let (attacker, attacker_house) = source;
    substrate.call_follow_ups.damage(DamageNote::Area {
        impact: coordinate,
        damage,
        affects_tiberium: true,
        origin: (attacker, attacker_house, warhead_ref),
    });
    Some(())
}
