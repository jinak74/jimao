use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::aircraft_edge_cell;
use crate::sim::world::aircraft_house_waypoint_edge;
use crate::sim::world::edge_cell::Edge;
use crate::sim::world::refresh_object_sight;
use crate::sim::world::refresh_object_sight_border;
use crate::sim::world::{SimSoundEvent, Simulation, UninitContext};

const OVERFLY_DISTANCE: i32 = 0x300;

const OVERFLY_FRAMES: i32 = 3;

pub(super) fn approach(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> i32 {
    let frames = rules.general.spy_plane_camera_frames;
    let Some(entity) = sim.substrate.entities.get(id) else {
        return frames;
    };
    let target = entity.attack_target.target();
    let distance = super::target_distance(
        &sim.substrate.entities,
        &sim.terrain_objects,
        &sim.projectiles,
        sim.resolved_terrain.as_ref(),
        id,
        target,
    );
    let range = weapon(&sim.substrate.entities, &sim.interner, id, rules).map(|(range, _)| range);
    match target {
        None => {
            sim.assign_aircraft_destination(id, None, rules, frame_effects);
            crate::sim::mission::authority::queue_mission(
                &mut sim.substrate.entities,
                id,
                MissionType::Retreat,
            );
        }
        Some(target) if super::nav_com_absent(&sim.substrate.entities, id) => {
            sim.assign_aircraft_destination(id, Some(target.into()), rules, frame_effects);
        }
        Some(_) => {
            if range.is_some_and(|range| distance <= range) {
                snapshot(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.discovery_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &sim.house_alliances,
                    &mut sim.sound_events,
                    &mut sim.houses,
                    &sim.reveal_viewers,
                    &sim.path_grid,
                    &sim.resolved_terrain,
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.trigger_runtime,
                    id,
                    rules,
                    true,
                    frame_effects,
                );
            }
        }
    }
    if distance <= OVERFLY_DISTANCE {
        crate::sim::mission::authority::queue_mission(
            &mut sim.substrate.entities,
            id,
            MissionType::SpyplaneOverfly,
        );
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.mission_leaf.set_aircraft_action_latch(true);
        }
        head_for_opposite_edge(
            sim.playfield_bounds(),
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &mut sim.scenario_rng,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            id,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    frames
}

pub(super) fn overfly(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &ProjectileStore,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> i32 {
    let Some(entity) = entities.get(id) else {
        return OVERFLY_FRAMES;
    };
    let target = entity.attack_target.target();
    let distance = super::target_distance(
        &*entities,
        terrain_objects,
        projectiles,
        resolved_terrain.as_ref(),
        id,
        target,
    );
    if weapon(&*entities, interner, id, rules).is_some_and(|(range, _)| distance <= range) {
        snapshot(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            &mut *entities,
            &mut *discovery_follow_ups,
            interner,
            session,
            &mut *fog,
            alliances,
            &mut *sounds,
            &mut *houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            id,
            rules,
            false,
            frame_effects,
        );
    }
    if super::nav_com_absent(&*entities, id) {
        head_for_opposite_edge(
            playfield_bounds,
            &*entities,
            &mut *call_follow_ups,
            &mut *rng,
            &*houses,
            resolved_terrain.as_ref(),
            id,
        );
    }
    OVERFLY_FRAMES
}

fn weapon(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<(i32, i32)> {
    let plane = entities.get(id)?;
    let object = interner.object_type(plane.type_ref(), rules)?;
    let primary =
        crate::sim::combat::combat_weapon::primary_for_tier(object, plane.veterancy.rank())
            .and_then(|name| rules.weapon(name))?;
    Some((primary.range_leptons, primary.damage))
}

fn head_for_opposite_edge(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    rng: &mut SimRng,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    let edge = Edge::opposite_edge(aircraft_house_waypoint_edge(entities, houses, id));
    if let Some((rx, ry)) = aircraft_edge_cell(playfield_bounds, &mut *rng, terrain, edge)
        .filter(|&cell| cell != (0, 0))
    {

        call_follow_ups.push(CallFollowUp::AircraftDestination {
            id,
            target: Some(NavTargetRef::cell(rx, ry)),
        });
    }
}

fn snapshot(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    sound: bool,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some((_, damage)) = weapon(&*entities, interner, id, rules) else {
        return;
    };
    refresh_object_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain.as_ref(),
        dirty_cells,
        power_states,
        triggers,
        id,
        rules,
        damage,
        frame_effects,
    );
    refresh_object_sight_border(
        &*entities,
        session,
        &mut *fog,
        &*houses,
        reveal_viewers,
        resolved_terrain,
        id,
        UninitContext::new(rules).with_effects(frame_effects),
    );
    if sound
        && let Some(camera) = rules.general.spy_plane_camera.as_deref()
        && let Some(plane) = entities.get(id)
    {
        let event = SimSoundEvent::voc_at(rules.sound_name(camera), &plane.position);
        sounds.emit(event);
    }
}
