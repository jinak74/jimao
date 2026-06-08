use super::{FrameEffects, SimSoundEvent, Simulation, UninitContext};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::DynamicTerrainCells;
use crate::map::resolved_terrain::IceTiles;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::cell_content::cell_has_bridge_head;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::sim_navigation_rebuild::{NavigationRequests, publish_recalculated_cells};
use crate::sim::world::sinking::begin_ice_sinking;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct CrackedIce {
    cell: (i16, i16),

    frame: i32,
}

const ADJACENT: [(i16, i16); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

const EDGE_NEIGHBOURS: [((i16, i16), usize); 8] = [
    ((1, -1), 0x01),
    ((1, 0), 0x02),
    ((1, 1), 0x04),
    ((0, 1), 0x08),
    ((-1, 1), 0x10),
    ((-1, 0), 0x20),
    ((-1, -1), 0x40),
    ((0, -1), 0x80),
];

#[rustfmt::skip]
const EDGE_PIECE: [i8; 256] = [
    -1, 33, 2, 2, 34, 37, 2, 2, 4, 26, 6, 6, 4, 26, 6, 6,
    35, 45, 17, 17, 38, 41, 17, 17, 4, 26, 6, 6, 4, 26, 6, 6,
    8, 21, 10, 10, 27, 31, 10, 10, 12, 23, 14, 14, 12, 23, 14, 14,
    8, 21, 10, 10, 27, 31, 10, 10, 12, 23, 14, 14, 12, 23, 14, 14,
    32, 36, 25, 25, 44, 40, 25, 25, 19, 30, 20, 20, 19, 30, 20, 20,
    39, 43, 29, 29, 42, 46, 29, 29, 19, 30, 20, 20, 19, 30, 20, 20,
    8, 21, 10, 10, 27, 31, 10, 10, 12, 23, 14, 14, 12, 23, 14, 14,
    8, 21, 10, 10, 27, 31, 10, 10, 12, 23, 14, 14, 12, 23, 14, 14,
    1, 1, 3, 3, 16, 16, 3, 3, 5, 5, 7, 7, 5, 5, 7, 7,
    24, 24, 18, 18, 28, 28, 18, 18, 5, 5, 7, 7, 5, 5, 7, 7,
    9, 9, 11, 11, 22, 22, 11, 11, 13, 13, -2, -2, 13, 13, -2, -2,
    9, 9, 11, 11, 22, 22, 11, 11, 13, 13, -2, -2, 13, 13, -2, -2,
    1, 1, 3, 3, 16, 16, 3, 3, 5, 5, 7, 7, 5, 5, 7, 7,
    24, 24, 18, 18, 28, 28, 18, 18, 5, 5, 7, 7, 5, 5, 7, 7,
    9, 9, 11, 11, 22, 22, 11, 11, 13, 13, -2, -2, 13, 13, -2, -2,
    9, 9, 11, 11, 22, 22, 11, 11, 13, 13, -2, -2, 13, 13, -2, -2,
];

const BREAK_STEP: [(i16, i16); 9] = [
    (1, -1),
    (1, -1),
    (1, 1),
    (1, 1),
    (1, 1),
    (-1, 1),
    (-1, 1),
    (-1, -1),
    (0, 0),
];

fn offset((x, y): (i16, i16), (dx, dy): (i16, i16)) -> (i16, i16) {
    (x.wrapping_add(dx), y.wrapping_add(dy))
}

fn sides(coord: (i16, i16)) -> [(i16, i16); 4] {
    [(0, -1), (0, 1), (1, 0), (-1, 0)].map(|step| offset(coord, step))
}

pub(super) fn facing_eighth(facing: u16) -> usize {
    ((usize::from(facing >> 12) + 1) >> 1) & 7
}

struct IceRun {
    tiles: IceTiles,

    dirty: Vec<(i16, i16)>,

    changed: Vec<(u16, u16)>,

    recalced: Vec<(u16, u16)>,

    zones: bool,
}

impl IceRun {
    fn new(tiles: IceTiles) -> Self {
        Self {
            tiles,
            dirty: Vec::new(),
            changed: Vec::new(),
            recalced: Vec::new(),
            zones: false,
        }
    }

    fn touch(&mut self, coord: (i16, i16)) {
        if let Some(index) = self.dirty.iter().position(|&dirty| dirty == coord) {
            self.dirty.remove(index);
        }
        self.dirty.push(coord);
    }

    fn note(cells: &mut Vec<(u16, u16)>, cell: (u16, u16)) {
        if !cells.contains(&cell) {
            cells.push(cell);
        }
    }
}

pub(super) fn hash_ice_cracks(
    ice_cracks: &Vec<crate::sim::world::ice::CrackedIce>,
    hasher: &mut impl std::hash::Hasher,
) {
    use std::hash::Hash;
    if !ice_cracks.is_empty() {
        b"ice-cracks-v1".hash(hasher);
        ice_cracks.hash(hasher);
    }
}

fn ice_tiles(terrain: Option<&ResolvedTerrainGrid>) -> Option<IceTiles> {
    terrain?.ice_tiles()
}

fn ice_tile(resolved_terrain: Option<&ResolvedTerrainGrid>, coord: (i16, i16)) -> i32 {
    resolved_terrain.map_or(IceTiles::DUMMY_TILE, |terrain| terrain.ice_tile_at(coord))
}

fn random_ice_set(rng: &mut SimRng, tiles: IceTiles) -> i32 {
    tiles.ice[rng.next_range_u32_inclusive(0, 2) as usize]
}

fn write_ice_tile(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
    tile: i32,
) {
    if let Some(cell) = resolved_terrain
        .as_mut()
        .and_then(|terrain| terrain.set_ice_tile(coord, tile, false))
    {
        IceRun::note(&mut run.changed, cell);
    }
}

fn recalc_ice_at(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
) {
    if let Some(cell) = resolved_terrain
        .as_mut()
        .and_then(|terrain| terrain.recalc_ice_cell(coord))
    {
        IceRun::note(&mut run.recalced, cell);
    }
}

fn stamp_ice(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
    tile: i32,
) {
    if let Some(cell) = resolved_terrain
        .as_mut()
        .and_then(|terrain| terrain.set_ice_tile(coord, tile, true))
    {
        IceRun::note(&mut run.changed, cell);
        recalc_ice_at(resolved_terrain, run, coord);
    }
}

fn smooth_ice(
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
) {
    let tiles = run.tiles;
    let tile = ice_tile(resolved_terrain.as_ref(), coord);
    if !tiles.smooth_eligible(tile) {
        return;
    }
    let mask = [((0, -1), 1), ((1, 0), 2), ((0, 1), 4), ((-1, 0), 8)]
        .into_iter()
        .filter(|&(step, _)| {
            tiles.smooth_open(ice_tile(resolved_terrain.as_ref(), offset(coord, step)))
        })
        .fold(0, |mask, (_, bit)| mask | bit);
    if tiles.smooth_settled(tile, mask) {
        return;
    }
    let draw = random_ice_set(rng, tiles);
    stamp_ice(
        resolved_terrain,
        run,
        coord,
        draw + mask + i32::from(mask != 0),
    );
    run.touch(coord);
}

fn edge_ice(
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
) {
    let tiles = run.tiles;
    let tile = ice_tile(resolved_terrain.as_ref(), coord);
    if !tiles.edge_eligible(tile) {
        return;
    }
    let mask = EDGE_NEIGHBOURS
        .into_iter()
        .filter(|&(step, _)| {
            tiles.edge_solid(ice_tile(resolved_terrain.as_ref(), offset(coord, step)))
        })
        .fold(0, |mask, (_, bit)| mask | bit);
    let piece = match EDGE_PIECE[mask] {
        -2 => 15,
        piece => i32::from(piece),
    };
    if piece < 0 {
        let draw = random_ice_set(rng, tiles);
        stamp_ice(resolved_terrain, run, coord, draw + 0x3f);
        run.touch(coord);
        return;
    }
    let [ice1, ice2, _] = tiles.ice;
    if tile == ice1 + 0x10 + piece || tile == ice2 + 0x10 + piece {
        return;
    }
    let draw = random_ice_set(rng, tiles);
    stamp_ice(resolved_terrain, run, coord, draw + 0x10 + piece);
    run.touch(coord);
    for side in sides(coord) {
        smooth_ice(rng, resolved_terrain, run, side);
    }
}

fn update_ice(
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
    coord: (i16, i16),
) {
    let tiles = run.tiles;
    let mut tile = ice_tile(resolved_terrain.as_ref(), coord);
    run.touch(coord);
    if tiles.is_base(tile)
        && [0, 2, 4, 6].into_iter().any(|dir| {
            tiles.is_shore(ice_tile(
                resolved_terrain.as_ref(),
                offset(coord, ADJACENT[dir]),
            ))
        })
    {
        tile = tiles.ice[0] + 0x11;
        write_ice_tile(resolved_terrain, run, coord, tile);
    }
    let base = tiles.is_base(tile);
    if base {
        for side in sides(coord) {
            smooth_ice(rng, resolved_terrain, run, side);
        }
    }
    if tiles.is_smoothed_family(tile) {
        smooth_ice(rng, resolved_terrain, run, coord);
    } else if tiles.is_edge_piece(tile) {
        edge_ice(rng, resolved_terrain, run, coord);
    }
    if !base {
        for side in sides(coord) {
            smooth_ice(rng, resolved_terrain, run, side);
        }
    }
    for step in ADJACENT {
        edge_ice(rng, resolved_terrain, run, offset(coord, step));
    }
}

fn recalc_ice(resolved_terrain: &mut Option<ResolvedTerrainGrid>, run: &mut IceRun) {
    let dirty = std::mem::take(&mut run.dirty);
    for &coord in dirty.iter().rev() {
        recalc_ice_at(resolved_terrain, run, coord);
    }
    run.zones = true;
}

impl Simulation {

    fn crack_ice(
        &mut self,
        run: &mut IceRun,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        cell: (u16, u16),
        breaker: Option<u64>,
    ) -> bool {
        if breaker.is_some_and(|id| {
            self.substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.on_bridge())
        }) {
            return false;
        }
        let tiles = run.tiles;
        let coord = (cell.0 as i16, cell.1 as i16);
        let tile = ice_tile(self.resolved_terrain.as_ref(), coord);
        if tiles.is_cracked(tile) {
            return self.break_ice(run, rules, effects, cell, breaker);
        }
        if !tiles.is_crackable(tile) {
            return false;
        }
        let draw = random_ice_set(&mut self.scenario_rng, tiles);
        stamp_ice(&mut self.resolved_terrain, run, coord, draw + 0x10);
        update_ice(
            &mut self.scenario_rng,
            &mut self.resolved_terrain,
            run,
            coord,
        );
        recalc_ice_at(&mut self.resolved_terrain, run, coord);
        let frame = (self.session.binary_frame() as i32)
            .wrapping_add(rules.general.ice.solidify_frame_time);
        self.ice_cracks.push(CrackedIce { cell: coord, frame });
        let sounds = &rules.general.ice.crack_sounds;
        if !sounds.is_empty() {
            let pick = self.scenario_rng.next_u32() % sounds.len() as u32;
            self.sound_events.emit(SimSoundEvent::VocCentered {
                sound_id: rules.sound_name(&sounds[pick as usize]),
            });
        }
        false
    }

    fn break_ice(
        &mut self,
        run: &mut IceRun,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        cell: (u16, u16),
        breaker: Option<u64>,
    ) -> bool {
        let row = match breaker {
            Some(id) => {
                let Some(entity) = self.substrate.entities.get(id) else {
                    return false;
                };

                if entity.on_bridge() {
                    return false;
                }
                facing_eighth(entity.body_facing_current(self.session.binary_frame()))
            }
            None => 8,
        };
        let (dx, dy) = BREAK_STEP[row];
        let origin = (cell.0 as i16, cell.1 as i16);
        let footprint: Vec<(i16, i16)> = (0..2i16)
            .flat_map(|i| {
                (0..2i16).map(move |j| offset(origin, (i.wrapping_mul(dx), j.wrapping_mul(dy))))
            })
            .collect();
        if !footprint.iter().all(|&coord| {
            run.tiles
                .breakable(ice_tile(self.resolved_terrain.as_ref(), coord))
        }) {
            return false;
        }
        for &coord in &footprint {
            let draw = random_ice_set(&mut self.scenario_rng, run.tiles);
            stamp_ice(&mut self.resolved_terrain, run, coord, draw + 0x12);
            update_ice(
                &mut self.scenario_rng,
                &mut self.resolved_terrain,
                run,
                coord,
            );
            recalc_ice_at(&mut self.resolved_terrain, run, coord);
        }
        for &coord in &footprint {
            self.sink_ice_occupants(rules, effects, coord);
        }
        true
    }

    fn sink_ice_occupants(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        coord: (i16, i16),
    ) {

        let Some(cell) = self
            .resolved_terrain
            .as_ref()
            .and_then(|terrain| terrain.ice_cell_index(coord))
            .map(|_| (coord.0 as u16, coord.1 as u16))
        else {
            return;
        };
        let occupants: Vec<u64> = cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            cell,
            MovementLayer::Ground,
        )
        .filter_map(|member| match member {
            CellObjectMember::Entity(id) => Some(id),
            CellObjectMember::Terrain(_) => None,
        })
        .collect();
        for id in occupants {
            let Some(entity) = self.substrate.entities.get(id) else {
                continue;
            };

            if !entity.category().is_foot() || !entity.lifecycle.object_alive() {
                continue;
            }
            let category = entity.category();
            let zone = self
                .object_type(entity.type_ref(), rules)
                .map(|object| object.movement_zone);
            let centre = position_world_coord(&entity.position);
            let mut context = UninitContext::new(rules).with_effects(effects);
            match category {
                EntityCategory::Infantry | EntityCategory::Aircraft => {
                    for event in [48, 29] {
                        if self
                            .substrate
                            .entities
                            .get(id)
                            .is_some_and(|entity| entity.lifecycle.object_alive())
                        {
                            self.dispatch_object_tag_event(
                                id,
                                event,
                                Some(id),
                                None,
                                context.reborrow(),
                            );
                        }
                    }
                    self.uninit_with_context(id, context);
                }
                _ if matches!(
                    zone,
                    Some(
                        MovementZone::AmphibiousDestroyer
                            | MovementZone::AmphibiousCrusher
                            | MovementZone::Amphibious
                    )
                ) =>
                {
                    continue;
                }
                _ => {
                    begin_ice_sinking(
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        id,
                    );
                    self.apply_call_follow_ups(rules, context.effects());
                }
            }
            let wake = AnimWorldCoord {
                x: centre.x,
                y: centre.y,
                z: centre.z,
            };
            let type_id = self.interner.intern(&rules.general.wake.name);
            let (rx, ry, sub_x, sub_y, z) = wake.to_cell_sub_z();
            let descriptor = AnimClassSpawnDescriptor {
                draw_flags: 0x600,
                ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
            };
            if let Err(error) = spawn_anim_at_world(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                descriptor,
                wake,
            ) {
                log::debug!(
                    "ice wake [{}] did not construct: {error}",
                    rules.general.wake.name
                );
            }
        }
    }
}

fn grow_ice(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    session: &ScenarioSession,
    rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    run: &mut IceRun,
) -> bool {
    if !session.ice_growth_enabled() {
        return false;
    }
    let tiles = run.tiles;
    let Some(terrain) = resolved_terrain.as_ref() else {
        return false;
    };
    let flag = |cell: &crate::map::resolved_terrain::ResolvedTerrainCell| {
        (cell.legacy_ice_byte != 0 && tiles.grow_candidate(cell.final_tile_index))
            .then_some((cell.rx as i16, cell.ry as i16))
    };
    let flagged: Vec<(i16, i16)> = match map_size_diamond(playfield_bounds, playfield_size_height) {
        Some((width, _)) => terrain
            .native_cell_iterator(width)
            .filter_map(flag)
            .collect(),

        None => terrain.iter().filter_map(flag).collect(),
    };
    let mut changed = false;
    for coord in flagged {
        if tiles.grow_refreezes(ice_tile(resolved_terrain.as_ref(), coord)) {
            write_ice_tile(resolved_terrain, run, coord, tiles.ice[0]);
            update_ice(rng, resolved_terrain, run, coord);
            changed = true;
        }
    }
    changed
}

pub(crate) fn tick_ice_growth(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    navigation: &mut NavigationRequests,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(tiles) = ice_tiles(resolved_terrain.as_ref()) else {
        return;
    };
    let rate = rules.general.ice.growth_rate;
    if rate == 0.0
        || rate.is_nan()
        || !session.poll_ice_growth(crate::rules::ruleset::native_minutes_to_frames(rate))
    {
        return;
    }
    let mut run = IceRun::new(tiles);
    if grow_ice(
        playfield_bounds,
        playfield_size_height,
        &*session,
        rng,
        resolved_terrain,
        &mut run,
    ) {
        recalc_ice(resolved_terrain, &mut run);
    }
    publish_ice_run(
        playfield_bounds,
        entities,
        interner,
        navigation,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        dynamic_terrain_cells,
        bridge_state,
        overlay_grid,
        dirty_cells,
        run,
        rules,
        registry,
    );
}

pub(crate) fn solidify_ice(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    navigation: &mut NavigationRequests,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    ice_cracks: &mut Vec<crate::sim::world::ice::CrackedIce>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(tiles) = ice_tiles(resolved_terrain.as_ref()) else {
        return;
    };
    if ice_cracks.is_empty() || !session.ice_growth_enabled() {
        return;
    }
    let now = session.binary_frame() as i32;
    let mut run = IceRun::new(tiles);
    for index in (0..ice_cracks.len()).rev() {
        let CrackedIce { cell: coord, frame } = ice_cracks[index];
        if frame >= now || !tiles.solidifies(ice_tile(resolved_terrain.as_ref(), coord)) {
            continue;
        }
        let draw = random_ice_set(rng, tiles);
        write_ice_tile(resolved_terrain, &mut run, coord, draw);
        let compass = [0, 2, 4, 6].map(|dir| offset(coord, ADJACENT[dir]));
        for side in compass {
            if tiles.is_cracked(ice_tile(resolved_terrain.as_ref(), side)) {
                let draw = random_ice_set(rng, tiles);
                write_ice_tile(resolved_terrain, &mut run, side, draw);
            }
        }
        update_ice(rng, resolved_terrain, &mut run, coord);
        recalc_ice_at(resolved_terrain, &mut run, coord);
        for side in compass {
            update_ice(rng, resolved_terrain, &mut run, side);
        }
        ice_cracks.remove(index);
    }
    publish_ice_run(
        playfield_bounds,
        entities,
        interner,
        navigation,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        dynamic_terrain_cells,
        bridge_state,
        overlay_grid,
        dirty_cells,
        run,
        rules,
        registry,
    );
}

impl Simulation {

    pub(crate) fn unit_arrival_ice(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(tiles) = ice_tiles(self.resolved_terrain.as_ref()) else {
            return;
        };
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(weight) = self
            .object_type(entity.type_ref(), rules)
            .map(|object| object.weight)
        else {
            return;
        };
        let cell = (entity.position.rx(), entity.position.ry());
        if !tiles.is_smoothed_family(ice_tile(
            self.resolved_terrain.as_ref(),
            (cell.0 as i16, cell.1 as i16),
        )) {
            return;
        }
        let ice = &rules.general.ice;
        let mut run = IceRun::new(tiles);
        let broke = if weight >= ice.breaking_weight {
            self.break_ice(&mut run, rules, effects, cell, Some(id))
        } else if weight >= ice.cracking_weight {
            self.crack_ice(&mut run, rules, effects, cell, Some(id))
        } else {
            return;
        };
        if broke {
            begin_ice_sinking(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                id,
            );
            self.apply_call_follow_ups(rules, effects);
            recalc_ice(&mut self.resolved_terrain, &mut run);
        }
        publish_ice_run(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.navigation_requests,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.dynamic_terrain_cells,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.dirty_cells,
            run,
            rules,
            registry,
        );
    }

    pub(crate) fn explosion_ice(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        warhead: &WarheadType,
        impact: ProjectileCoord,
        cell: (u16, u16),
    ) {
        let Some(tiles) = ice_tiles(self.resolved_terrain.as_ref()) else {
            return;
        };
        if !warhead.wall && !warhead.fire {
            return;
        }

        if cell_has_bridge_head(self.resolved_terrain.as_ref(), cell) {
            let ground = self.resolved_terrain.as_ref().and_then(|terrain| {
                let cell = terrain.cell(cell.0, cell.1)?;
                crate::util::lepton::ground_height_leptons(
                    cell.level,
                    cell.slope_type,
                    impact.x,
                    impact.y,
                )
                .ok()
            });
            if ground.is_some_and(|ground| {
                impact.z >= ground + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
            }) {
                return;
            }
        }
        let mut run = IceRun::new(tiles);
        if self.crack_ice(&mut run, rules, effects, cell, None) {
            recalc_ice(&mut self.resolved_terrain, &mut run);
        }
        publish_ice_run(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.navigation_requests,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.dynamic_terrain_cells,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.dirty_cells,
            run,
            rules,
            registry,
        );
    }
}

fn publish_ice_run(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    navigation: &mut NavigationRequests,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    run: IceRun,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    if run.changed.is_empty() && run.recalced.is_empty() {
        return;
    }
    if let (Some(grid), Some(terrain), Some(registry)) =
        (overlay_grid.as_mut(), resolved_terrain.as_mut(), registry)
    {
        for &(x, y) in &run.recalced {
            crate::sim::overlay_grid::recalc_overlay_passability(grid, terrain, registry, x, y);
        }
    }
    publish_recalculated_cells(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain.as_ref(),
        bridge_state,
        overlay_grid.as_ref(),
        rules,
        &run.recalced,
    );
    if run.zones {
        navigation.land_changed();
    }
    for &cell in &run.changed {
        dirty_cells.mark_radar([cell]);
        dirty_cells.mark_tactical_once(cell);
    }
    if let Some(terrain) = resolved_terrain.as_ref() {
        for &(x, y) in run.changed.iter().chain(&run.recalced) {
            if let Some(cell) = terrain.cell(x, y) {
                dynamic_terrain_cells.record(cell);
            }
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "ice_tests.rs"]
mod tests;
