use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;

const TREE_FIRE_FLAGS: u32 = 0x600;

const TREE_FIRE_RAISE: i32 = 0x50;
const TREE_FIRE_LOOPS: i32 = 0xFF;
const TREE_FIRE_Z_DROP: i32 = 20;

const SPREAD_ROLL_SCALE: f64 = 1.0 / 2_147_483_648.0;

pub(crate) fn terrain_catch_fire(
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
    terrain_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(terrain) = terrain_objects.get(terrain_id) else {
        return false;
    };
    if terrain.on_fire() {
        return false;
    }
    let Some(terrain_type) =
        rules.terrain_object_type_case_insensitive(interner.resolve(terrain.type_ref()))
    else {
        return false;
    };
    if terrain_type.spawns_tiberium || !terrain_type.is_flammable {
        return false;
    }
    let centre = terrain.world_coord();
    let pick = (rng.next_u32() & 1) as usize;
    if let Some(name) = rules.forest_fire().tree_fire.get(pick) {
        let world = crate::sim::anim_class::AnimWorldCoord {
            x: centre.x,
            y: centre.y,
            z: centre.z + TREE_FIRE_RAISE,
        };
        let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
        let descriptor = AnimClassSpawnDescriptor {
            draw_flags: TREE_FIRE_FLAGS,
            loop_count: TREE_FIRE_LOOPS,
            owner: Some(terrain_id),
            ..AnimClassSpawnDescriptor::new(interner.intern(name), rx, ry, sub_x, sub_y, z)
        };
        if let Ok(anim) = spawn_anim_at_world(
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
            let z_adjust = substrate.anims.get(anim).map_or(0, |anim| anim.z_adjust());
            substrate.set_anim_z_adjust(anim, z_adjust.wrapping_sub(TREE_FIRE_Z_DROP));
        }
    }
    terrain_objects.set_on_fire(terrain_id, true);
    true
}

pub(crate) fn terrain_finish_fire_death(terrain_objects: &mut TerrainObjectStore, terrain_id: u64) {
    if terrain_objects
        .get(terrain_id)
        .is_some_and(|terrain| terrain.on_fire())
    {
        terrain_objects.set_on_fire(terrain_id, false);
    }
}

pub(crate) fn ares_spread_forest_fire(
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
    terrain_id: u64,
    rules: &RuleSet,
) {
    let flammability = f64::from_bits(rules.forest_fire().tree_flammability.bits());
    let Some(terrain) = terrain_objects.get(terrain_id) else {
        return;
    };
    if !terrain.on_fire() || !(flammability > 0.0) {
        return;
    }
    let (rx, ry) = terrain.cell();
    if rng.next_range_i32_inclusive(0, 99) != 0 {
        return;
    }
    for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
        let (Ok(x), Ok(y)) = (
            u16::try_from(i32::from(rx) + dx),
            u16::try_from(i32::from(ry) + dy),
        ) else {
            continue;
        };
        let Some(neighbour) = terrain_objects.id_at((x, y)) else {
            continue;
        };
        if terrain_objects
            .get(neighbour)
            .is_none_or(|tree| tree.on_fire())
        {
            continue;
        }
        let roll = rng.next_range_i32_inclusive(1, 0x7FFF_FFFF);
        if f64::from(roll) * SPREAD_ROLL_SCALE < flammability {
            terrain_catch_fire(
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
                neighbour,
                rules,
            );
        }
    }
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "terrain_fire_tests.rs"]
mod tests;
