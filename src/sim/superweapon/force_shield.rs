#[cfg(all(test, tests_sim_superweapon))]
#[path = "force_shield_tests.rs"]
mod tests;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::invulnerability::{InvulnKind, techno_iron_curtain};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{FrameEffects, SimSoundEvent};

const WALK_SENTINELS: [[i32; 3]; 2] = [[0, 0, 0], [128, 128, 0]];

pub(crate) fn launch(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &FogState,
    alliances: &HouseAlliances,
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
    power_states: &mut PowerStates,
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    sw_type: InternedId,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let general = &rules.general;
    let frame = session.binary_frame();

    let deck @ [x, y, z] = super::deck_coords(resolved_terrain.as_ref(), (target_rx, target_ry));
    let _ = super::spawn_super_anim(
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
        &mut *resolved_terrain,
        shared_cell_dummy,
        &mut *overlay_grid,
        &mut *smudge_grid_slot,
        &mut *dirty_cells,
        &mut *alpha_shapes,
        rules,
        &general.force_shield_invoke_anim,
        [x, y, z.wrapping_add(super::INVOKE_ANIM_Z_LIFT_LEPTONS)],
    );

    if let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) {
        instance.arm_fade(
            general
                .force_shield_duration
                .wrapping_sub(general.force_shield_fade_sound_time),
            deck,
        );
    }

    if rules
        .super_weapon(interner.resolve(sw_type))
        .is_some_and(|sw| sw.start_sound.is_some())
    {
        sounds.emit(SimSoundEvent::SuperWeaponActivation {
            sw_type,
            world: crate::sim::anim_class::AnimWorldCoord { x, y, z },
        });
        frame_effects.flush_sound(
            || {
                client_world(
                    session,
                    &*interner,
                    houses,
                    alliances,
                    fog,
                    resolved_terrain.as_ref(),
                    &substrate.entities,
                    &*sounds,
                    &*super_weapons,
                )
            },
            rules,
        );
    }

    if houses.contains_key(&owner) {
        power_states
            .house_mut(owner)
            .start_blackout(frame, general.force_shield_blackout_duration);
    }

    let terrain = resolved_terrain.as_ref();
    let ground = crate::sim::projectile::cell_ground_coord(terrain, target_rx, target_ry);
    let centre = [ground.x, ground.y, ground.z];
    let (ids, buildings): (Vec<u64>, Vec<(bool, [i32; 3])>) = substrate
        .entities
        .values()
        .filter(|building| building.category() == EntityCategory::Structure)
        .map(|building| {
            let allied = alliances.is_allied(&*interner, building.owner(), owner);
            let coords = crate::sim::movement::ground_pose::object_get_coords(building, terrain);
            (
                building.stable_id(),
                (allied, [coords.x, coords.y, coords.z]),
            )
        })
        .unzip();
    let shielded = walk(centre, general.force_shield_radius, &buildings);
    for &index in &shielded {
        if let Some(building) = substrate.entities.get_mut(ids[index]) {
            let object = interner.object_type(building.type_ref(), rules);
            techno_iron_curtain(
                building,
                object,
                frame,
                general.force_shield_duration,
                InvulnKind::ForceShield,
                rules.ares(),
            );
        }
    }

    let [x, y, z] = deck;
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world: crate::sim::anim_class::AnimWorldCoord { x, y, z },
    });

    log::info!(
        "ForceShield launched at ({}, {}) by '{}', {} buildings shielded",
        target_rx,
        target_ry,
        interner.resolve(owner),
        shielded.len()
    );

    true
}

fn walk(centre: [i32; 3], radius_cells: i32, buildings: &[(bool, [i32; 3])]) -> Vec<usize> {
    if WALK_SENTINELS.contains(&centre) {
        return Vec::new();
    }
    (0..buildings.len())
        .rev()
        .filter(|&index| {
            let (allied, coords) = buildings[index];
            allied && within_radius(centre, coords, radius_cells)
        })
        .collect()
}

fn within_radius(centre: [i32; 3], coords: [i32; 3], radius_cells: i32) -> bool {
    crate::util::native_x87::distance_3d_leptons(centre, coords) < radius_cells.wrapping_shl(8)
}
