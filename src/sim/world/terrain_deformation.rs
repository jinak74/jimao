use crate::map::bridge_facts::{
    BRIDGE_FLAG_DESTROYED_OR_RAMP, BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL,
};
use crate::map::bridge_pavement::DAMAGED_PAVEMENT;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::corner_heights::{self, CornerCells, CornerGrid, FinalCell, FinalTiles};
use crate::map::entities::EntityCategory;
use crate::map::playfield::size_diamond_contains;
use crate::map::resolved_terrain::DynamicTerrainCells;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::publish_cell_lighting_levels;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::{TerrainObjectState, TerrainObjectStore};
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
#[cfg(all(test, tests_sim_world_t_z))]
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::sim_navigation_rebuild::publish_recalculated_cells;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;

const DENT_WINDOW: i32 = 14;

const CRATER_WINDOW: i32 = 16;

const MAX_CRATER_RADIUS: i32 = 11;

const TOP_LEVEL: i32 = 12;

const SECOND_STEP_FRAMES: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PendingTerrainDent {
    cell: (i16, i16),
    mask: u8,
    frame: u32,
}

struct LiveCornerCells<'a> {
    terrain: &'a ResolvedTerrainGrid,

    size: Option<(i32, i32)>,
    overlays: Option<&'a OverlayGrid>,
    occupancy: &'a OccupancyGrid,
    entities: &'a EntityStore,
    terrain_objects: &'a TerrainObjectStore,

    crater: bool,
}

impl LiveCornerCells<'_> {
    fn cell(&self, x: i32, y: i32) -> Option<&ResolvedTerrainCell> {
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return None;
        };
        self.terrain.cell(x, y)
    }

    fn in_bounds(&self, x: i32, y: i32) -> bool {
        self.cell(x, y).is_some()
            && self
                .size
                .is_none_or(|(w, h)| size_diamond_contains(w, h, (x as i16, y as i16)))
    }

    fn holds_ground(&self, (x, y): (u16, u16)) -> bool {
        self.occupancy.get(x, y).is_some_and(|cell| {
            cell.iter_layer(MovementLayer::Bridge).next().is_some()
                || cell.iter_layer(MovementLayer::Ground).any(|occupant| {
                    self.entities.get(occupant.entity_id).is_none_or(|entity| {
                        !is_foot(entity) && (entity.is_alive() || !self.crater)
                    })
                })
        }) || self.terrain_objects.members_at((x, y)).any(|id| {
            self.terrain_objects
                .get(id)
                .is_none_or(TerrainObjectState::is_live)
        })
    }
}

fn is_foot(entity: &GameEntity) -> bool {
    matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    )
}

impl CornerCells for LiveCornerCells<'_> {
    fn in_diamond(&self, x: i32, y: i32) -> bool {
        self.cell(x, y).is_some()
    }

    fn level_slope(&self, x: i32, y: i32) -> (i32, u8) {
        self.cell(x, y).map_or((0, 0), |cell| {

            let slope = match cell.slope_type {
                19 => 17,
                20 => 18,
                slope => slope,
            };
            (i32::from(cell.level as i8), slope)
        })
    }

    fn editable(&self, x: i32, y: i32) -> bool {
        let Some(cell) = self.cell(x, y) else {
            return false;
        };
        let under_bridge = |nx: i32, ny: i32, span_bit: bool| {
            self.cell(nx, ny).is_some_and(|neighbour| {
                let flags = neighbour.bridge_facts.raw_flags;
                flags & (BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DESTROYED_OR_RAMP) != 0
                    && (flags & BRIDGE_FLAG_DIRECTION_ZERO != 0) == span_bit
            })
        };
        let coord = (x as u16, y as u16);
        self.in_bounds(x, y)
            && !cell.has_bridge_deck
            && cell.bridge_facts.raw_flags & !DAMAGED_PAVEMENT == 0
            && !under_bridge(x, y - 1, true)
            && !under_bridge(x - 1, y, false)
            && self
                .overlays
                .is_none_or(|grid| grid.cell(coord.0, coord.1).overlay_id.is_none())
            && !self.holds_ground(coord)
            && self.terrain.deformation_tile_diggable(cell, self.crater)
    }
}

fn window(cell: (i16, i16), radius: i32) -> ((i32, i32), i32) {
    (
        (i32::from(cell.0) - radius, i32::from(cell.1) - radius),
        2 * radius + 2,
    )
}

fn window_cells(origin: (i32, i32), stride: i32) -> impl Iterator<Item = (i32, i32)> {
    (origin.1..origin.1 + stride - 1)
        .flat_map(move |y| (origin.0..origin.0 + stride - 1).map(move |x| (x, y)))
}

fn corner_heights(rules: &RuleSet) -> (i32, i32) {
    (
        rules.combat_damage.deform_lowest_level * corner_heights::LEVEL,
        TOP_LEVEL * corner_heights::LEVEL,
    )
}

impl Simulation {

    pub(crate) fn roll_terrain_deformation(
        &mut self,
        rules: &RuleSet,
        warhead: &WarheadType,
        impact: ProjectileCoord,
        cell: (u16, u16),
        damage: i32,
        effects: &mut FrameEffects<'_>,
    ) {
        if !rules.combat_damage.terrain_deformation || damage <= warhead.deform_threshold {
            return;
        }

        let chance = (f64::from(damage) * 0.01 * warhead.deform_f64 * 100.0) as i32;
        if (self.scenario_rng.next_range_u32_inclusive(0, 99) as i32) >= chance {
            return;
        }
        let on_deck = self
            .resolved_terrain
            .as_ref()
            .and_then(|terrain| terrain.cell(cell.0, cell.1))
            .is_some_and(|ground| {
                ground.bridge_facts.raw_flags & BRIDGE_FLAG_STRUCTURAL != 0
                    && crate::util::lepton::ground_height_leptons(
                        ground.level,
                        ground.slope_type,
                        impact.x,
                        impact.y,
                    )
                    .is_ok_and(|z| impact.z >= z + BRIDGE_DECK_HEIGHT_LEPTONS)
            });
        if !on_deck {
            self.dent_terrain(
                (cell.0 as i16, cell.1 as i16),
                rules,
                Some(warhead),
                effects,
            );
        }
    }

    pub(crate) fn dig_meteor_craters(
        &mut self,
        landing: glam::IVec3,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let level = rules.general.crater_level;
        if !rules.combat_damage.terrain_deformation || level == 0 {
            return;
        }

        let centre = ((landing.x / 256) as i16, (landing.y / 256) as i16);
        self.dent_terrain(centre, rules, None, effects);
        if level > 1 {
            for (direction, &(dx, dy)) in DIRECTION_DELTAS.iter().enumerate() {
                if direction % 2 == 1 || level > 2 {
                    let cell = (
                        centre.0.wrapping_add(dx as i16),
                        centre.1.wrapping_add(dy as i16),
                    );
                    self.dent_terrain(cell, rules, None, effects);
                }
            }
        }
        if level > 3 {
            self.dent_terrain(centre, rules, None, effects);
        }
    }

    pub(crate) fn dent_terrain(
        &mut self,
        cell: (i16, i16),
        rules: &RuleSet,
        warhead: Option<&WarheadType>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let (cx, cy) = (i32::from(cell.0), i32::from(cell.1));
        let admitted = live_corner_cells(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            false,
        )
        .is_some_and(|(cells, _)| {
            DIRECTION_DELTAS
                .iter()
                .all(|&(dx, dy)| cells.in_bounds(cx + dx, cy + dy))
        });
        if !admitted {
            return false;
        }
        let mask = 1 << self.scenario_rng.next_range_u32_inclusive(0, 3);
        let (radius, depth) = warhead.map_or((0, 1), |warhead| {
            (
                warhead.deform_radius.clamp(0, MAX_CRATER_RADIUS),
                warhead.deform_depth.clamp(1, CRATER_WINDOW),
            )
        });
        if radius > 0 || depth > 1 {
            return dig_crater(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.building_upgrade_art_names,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.lighting_sources,
                &mut self.houses,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.dynamic_terrain_cells,
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                cell,
                mask,
                radius,
                depth,
                rules,
                effects,
            );
        }
        if !lower_terrain_corners(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.lighting_sources,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.dynamic_terrain_cells,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            cell,
            mask,
            rules,
            effects,
        ) {
            return false;
        }
        *self.terrain_dent = Some(PendingTerrainDent {
            cell,
            mask: (mask ^ 0xF) as u8,
            frame: self.session.binary_frame().wrapping_add(SECOND_STEP_FRAMES),
        });
        true
    }
}

pub(crate) fn finish_terrain_dent(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    terrain_dent_slot: &mut Option<crate::sim::world::terrain_deformation::PendingTerrainDent>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(dent) = terrain_dent_slot.filter(|dent| dent.frame == session.binary_frame()) else {
        return;
    };
    lower_terrain_corners(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        session,
        fog,
        lifecycle_test_events,
        lighting_sources,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        dynamic_terrain_cells,
        bridge_state,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        triggers,
        dent.cell,
        u32::from(dent.mask),
        rules,
        effects,
    );
    *terrain_dent_slot = None;
}

pub(super) fn hash_terrain_dent(
    terrain_dent_slot: &Option<crate::sim::world::terrain_deformation::PendingTerrainDent>,
    hasher: &mut impl std::hash::Hasher,
) {
    use std::hash::Hash;
    if let Some(dent) = terrain_dent_slot {
        b"terrain-dent-v1".hash(hasher);
        dent.hash(hasher);
    }
}

fn live_corner_cells<'w>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &'w OccupancyGrid,
    entities: &'w EntityStore,
    terrain_objects: &'w TerrainObjectStore,
    resolved_terrain: Option<&'w ResolvedTerrainGrid>,
    overlays: Option<&'w OverlayGrid>,
    crater: bool,
) -> Option<(LiveCornerCells<'w>, FinalTiles)> {
    let terrain = resolved_terrain?;
    let tiles = terrain.deformation_tiles()?;
    let cells = LiveCornerCells {
        terrain,
        size: map_size_diamond(playfield_bounds, playfield_size_height),
        overlays,
        occupancy,
        entities,
        terrain_objects,
        crater,
    };
    Some((cells, tiles))
}

fn lower_terrain_corners(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    cell: (i16, i16),
    mask: u32,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let finals = {
        let Some((cells, tiles)) = live_corner_cells(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.entities,
            terrain_objects,
            resolved_terrain.as_ref(),
            overlay_grid.as_ref(),
            false,
        ) else {
            return false;
        };
        let (origin, stride) = window(cell, DENT_WINDOW);
        let mut corners = CornerGrid::build(&cells, origin, stride, corner_heights(rules));
        if !corners.apply_or_discard(-1, i32::from(cell.0), i32::from(cell.1), mask) {
            return false;
        }
        corners.finalize(&cells, window_cells(origin, stride), tiles)
    };
    stamp_terrain_dent(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        session,
        fog,
        lifecycle_test_events,
        lighting_sources,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        dynamic_terrain_cells,
        bridge_state,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        triggers,
        &finals,
        rules,
        effects,
    );
    true
}

fn dig_crater(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    cell: (i16, i16),
    first: u32,
    radius: i32,
    depth: i32,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let finals = {
        let Some((cells, tiles)) = live_corner_cells(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.entities,
            terrain_objects,
            resolved_terrain.as_ref(),
            overlay_grid.as_ref(),
            true,
        ) else {
            return false;
        };
        let (cx, cy) = (i32::from(cell.0), i32::from(cell.1));
        let (origin, stride) = window(cell, CRATER_WINDOW);
        let mut corners = CornerGrid::build(&cells, origin, stride, corner_heights(rules));
        let start = corners.clone();
        if corners.apply_or_discard(-1, cx, cy, first) {
            corners.apply_or_discard(-1, cx, cy, first ^ 0xF);
        }

        let area: Vec<_> = (cy - radius..=cy + radius)
            .flat_map(|y| (cx - radius..=cx + radius).map(move |x| (x, y)))
            .map(|(x, y)| (x, y, (x - cx).pow(2) + (y - cy).pow(2)))
            .filter(|&(_, _, d2)| 4 * d2 <= (2 * radius + 1).pow(2))
            .collect();
        for level in 1..=depth {

            let reach = (2 * radius + 1) * (depth - level + 1);
            for &(x, y, d2) in &area {
                if 4 * d2 * depth * depth > reach * reach {
                    continue;
                }
                let floor = start
                    .cell_heights(x, y)
                    .map(|height| height - level * corner_heights::LEVEL);
                let now = corners.cell_heights(x, y);
                let mask = (0..4)
                    .filter(|&i| now[i] > floor[i])
                    .fold(0, |mask, i| mask | 1 << i);
                if mask != 0 {
                    corners.apply_or_discard(-1, x, y, mask);
                }
            }
        }
        corners.finalize(&cells, window_cells(origin, stride), tiles)
    };
    if finals.is_empty() {
        return false;
    }
    stamp_terrain_dent(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        session,
        fog,
        lifecycle_test_events,
        lighting_sources,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        dynamic_terrain_cells,
        bridge_state,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        triggers,
        &finals,
        rules,
        effects,
    );
    true
}

fn stamp_terrain_dent(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    finals: &[FinalCell],
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if finals.is_empty() {
        return;
    }
    let feet: Vec<u64> = finals
        .iter()
        .filter_map(|f| substrate.occupancy.get(f.x as u16, f.y as u16))
        .flat_map(|cell| cell.iter_layer(MovementLayer::Ground))
        .map(|occupant| occupant.entity_id)
        .filter(|&id| substrate.entities.get(id).is_some_and(is_foot))
        .collect();
    if let (Some(grid), Some(terrain)) = (smudge_grid_slot.as_mut(), resolved_terrain.as_ref()) {
        for f in finals {

            let _ = grid.clear_footprint_identity_at(
                (f.x as i16, f.y as i16),
                &rules.smudge_types,
                terrain,
                |identity, at, changed| {
                    if changed && matches!(identity, NativeCellIdentity::Real(_)) {
                        dirty_cells.mark_cell((at.0 as u16, at.1 as u16));
                    }
                },
            );
        }
    }
    Simulation::flush_smudge_dirty(&mut *smudge_grid_slot, &mut *dirty_cells);
    let Some(terrain) = resolved_terrain.as_mut() else {
        return;
    };
    let changed = terrain.stamp_deformation(finals);
    publish_cell_lighting_levels(
        &mut *lighting_sources,
        resolved_terrain.as_ref(),
        changed.iter().copied(),
    );

    publish_recalculated_cells(
        playfield_bounds,
        &substrate.entities,
        interner,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        &mut *structure_navigation_cells,
        resolved_terrain.as_ref(),
        bridge_state,
        overlay_grid.as_ref(),
        rules,
        &changed,
    );
    for &coord in &changed {
        dirty_cells.mark_radar([coord]);
        dirty_cells.mark_tactical_once(coord);
    }
    let terrain = resolved_terrain.as_ref().expect("dented terrain");
    for &(x, y) in &changed {
        if let Some(cell) = terrain.cell(x, y) {
            dynamic_terrain_cells.record(cell);
        }
    }
    for id in feet {
        set_object_height(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            bridge_state,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            triggers,
            id,
            0,
            rules,
            effects,
        );
        let level = substrate.entities.get(id).and_then(|entity| {
            let terrain = resolved_terrain.as_ref()?;
            let cell = terrain.cell(entity.position.rx(), entity.position.ry())?;
            Some((cell.level, entity.on_bridge()))
        });
        if let (Some((level, on_bridge)), Some(entity)) = (level, substrate.entities.get_mut(id)) {
            entity.position.store_cell_level(level, on_bridge);
        }
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
mod tests {
    use super::*;
    use crate::map::bridge_facts::BridgeCellFacts;
    use crate::map::resolved_terrain::{test_clear_cell, test_grid, test_smudge_cell};
    use crate::rules::ini_parser::IniFile;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::occupancy::CellListInsertion;
    use crate::sim::snapshot::GameSnapshot;

    const RAMP_BASE: u16 = 600;

    const GROUND: u8 = 4;
    const GROUND_Z: i32 = GROUND as i32 * 104;

    fn rules(enabled: bool, extra: &str) -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [CombatDamage]\nTerrainDeformation={}\n\
             [Warheads]\n0=CRATERWH\n\
             [CRATERWH]\nDeform=100%\nDeformThreshhold=100\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{extra}",
            if enabled { "yes" } else { "no" },
        )))
        .expect("deformation rules")
    }

    fn ground(rx: u16, ry: u16) -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            level: GROUND,
            bridge_deck_level: GROUND,
            ..test_smudge_cell(rx, ry)
        }
    }

    fn flat_sim(overlay: (u16, u16)) -> Simulation {
        sim_of(12, ground, overlay)
    }

    fn sim_of(
        size: u16,
        cell: fn(u16, u16) -> ResolvedTerrainCell,
        overlay: (u16, u16),
    ) -> Simulation {
        let mut sim = Simulation::new();
        let mut terrain = test_grid(size, size, cell);
        terrain.test_install_deformation_catalog(0, RAMP_BASE);
        *sim.resolved_terrain = Some(terrain);
        let mut overlays = OverlayGrid::new(size, size);
        overlays.place_overlay(overlay.0, overlay.1, 0, 0);
        *sim.overlay_grid = Some(overlays);
        sim
    }

    fn level_slope(terrain: Option<&ResolvedTerrainGrid>, x: u16, y: u16) -> (i8, u8) {
        let cell = terrain.unwrap().cell(x, y).unwrap();
        (cell.level as i8, cell.slope_type)
    }

    fn crater(sim: &mut Simulation, rules: &RuleSet, cell: (i16, i16)) -> bool {
        let warhead = rules.warhead("CRATERWH").expect("crater warhead");
        sim.dent_terrain(cell, rules, Some(warhead), &mut FrameEffects::default())
    }

    fn place(substrate: &mut ObjectSubstrate, (x, y): (u16, u16), category: EntityCategory) -> u64 {
        let id = substrate.allocate_stable_id();
        let entity = GameEntity::test_default_of_category(id, "OBJ", "Americans", x, y, category);
        substrate.entities.insert(entity);
        substrate.occupancy.add(
            x,
            y,
            id,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        id
    }

    #[test]
    fn a_dent_sinks_the_drawn_corner_and_the_other_three_five_frames_later() {
        let rules = rules(true, "");
        let mut sim = flat_sim((0, 0));
        sim.session.set_binary_frame_for_test(100);
        let mut expected = sim.scenario_rng.clone();
        let corner = expected.next_range_u32_inclusive(0, 3);
        let effects = &mut FrameEffects::default();
        assert!(sim.dent_terrain((5, 5), &rules, None, effects));
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());

        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 5, 5),
            (3, 9 + corner as u8)
        );
        assert_eq!(
            *sim.terrain_dent,
            Some(PendingTerrainDent {
                cell: (5, 5),
                mask: 0xF ^ (1 << corner),
                frame: 105,
            })
        );
        sim.session.set_binary_frame_for_test(104);
        finish_terrain_dent(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.building_upgrade_art_names,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.lighting_sources,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &mut sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.dynamic_terrain_cells,
            &mut sim.terrain_dent,
            sim.bridge_state.as_ref(),
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            effects,
        );
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 5, 5),
            (3, 9 + corner as u8)
        );
        sim.session.set_binary_frame_for_test(105);
        finish_terrain_dent(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.building_upgrade_art_names,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.lighting_sources,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &mut sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.dynamic_terrain_cells,
            &mut sim.terrain_dent,
            sim.bridge_state.as_ref(),
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            effects,
        );
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 5), (3, 0));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 4), (3, 4));
        assert_eq!(*sim.terrain_dent, None);
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    }

    #[test]
    fn the_roll_dents_under_an_air_burst_but_not_under_a_bridge_deck_after_its_draw() {
        let bridged = |rx, ry| ResolvedTerrainCell {
            bridge_facts: BridgeCellFacts {
                raw_flags: if (rx, ry) == (5, 5) {
                    BRIDGE_FLAG_STRUCTURAL
                } else {
                    0
                },
                ..Default::default()
            },
            ..ground(rx, ry)
        };

        for (enabled, bridge, height, damage, draws) in [
            (false, false, 0, 500, 0),
            (true, false, 0, 100, 0),
            (true, false, BRIDGE_DECK_HEIGHT_LEPTONS, 101, 2),
            (true, true, BRIDGE_DECK_HEIGHT_LEPTONS, 101, 1),
            (true, true, 0, 101, 2),
        ] {
            let rules = rules(enabled, "");
            let warhead = rules.warhead("CRATERWH").expect("crater warhead");
            let mut sim = if bridge {
                sim_of(12, bridged, (0, 0))
            } else {
                flat_sim((0, 0))
            };
            let mut expected = sim.scenario_rng.clone();
            for draw in 0..draws {
                let _ = expected.next_range_u32_inclusive(0, if draw == 0 { 99 } else { 3 });
            }
            let impact = ProjectileCoord::new(5 * 256 + 128, 5 * 256 + 128, GROUND_Z + height);
            sim.roll_terrain_deformation(
                &rules,
                warhead,
                impact,
                (5, 5),
                damage,
                &mut FrameEffects::default(),
            );
            assert_eq!(
                sim.scenario_rng.logical_state(),
                expected.logical_state(),
                "draws for {enabled} {bridge} {height} {damage}"
            );

            let dented = draws == 2 && !bridge;
            assert_eq!(
                level_slope(sim.resolved_terrain.as_ref(), 5, 5).0,
                GROUND as i8 - i8::from(dented)
            );
        }
    }

    #[test]
    fn a_meteor_dents_its_cell_and_its_diagonals_at_crater_level_two_only_when_switched_on() {
        assert_eq!(rules(true, "").general.crater_level, 4);
        let landing = glam::IVec3::new(5 * 256 + 128, 5 * 256 + 128, GROUND_Z);
        for enabled in [false, true] {
            let rules = rules(enabled, "[General]\nCraterLevel=2\n");
            let mut sim = flat_sim((0, 0));
            let mut expected = sim.scenario_rng.clone();
            let dents = if enabled { 5 } else { 0 };
            for _ in 0..dents {
                let _ = expected.next_range_u32_inclusive(0, 3);
            }
            sim.dig_meteor_craters(landing, &rules, &mut FrameEffects::default());
            assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());

            assert_eq!(
                sim.terrain_dent.map(|dent| dent.cell),
                enabled.then_some((4, 4))
            );
            assert_eq!(sim.dynamic_terrain_cells.is_empty(), !enabled);
        }
    }

    #[test]
    fn a_dent_moves_vehicles_with_the_ground_but_not_a_building_or_a_tile_that_is_not_morphable() {
        let mut sim = sim_of(
            12,
            |rx, ry| {
                if (rx, ry) == (8, 5) {
                    ResolvedTerrainCell {
                        level: GROUND,
                        bridge_deck_level: GROUND,
                        ..test_clear_cell(rx, ry)
                    }
                } else {
                    ground(rx, ry)
                }
            },
            (0, 0),
        );
        let rules = rules(true, "");
        let tank = place(&mut sim.substrate, (5, 5), EntityCategory::Unit);
        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(GROUND_Z));
        place(&mut sim.substrate, (2, 5), EntityCategory::Structure);
        let effects = &mut FrameEffects::default();
        sim.session.set_binary_frame_for_test(0);
        assert!(sim.dent_terrain((5, 5), &rules, None, effects));
        sim.session.set_binary_frame_for_test(SECOND_STEP_FRAMES);
        finish_terrain_dent(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.building_upgrade_art_names,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.lighting_sources,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &mut sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.dynamic_terrain_cells,
            &mut sim.terrain_dent,
            sim.bridge_state.as_ref(),
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            effects,
        );
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 5, 5),
            (GROUND as i8 - 1, 0)
        );
        let position = sim.substrate.entities.get(tank).unwrap().position;
        assert_eq!(position.exact_z_leptons(), Some(GROUND_Z - 104));
        assert_eq!(position.z(), GROUND - 1);

        assert!(!sim.dent_terrain((2, 5), &rules, None, effects));
        assert!(!sim.dent_terrain((8, 5), &rules, None, effects));
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 2, 5),
            (GROUND as i8, 0)
        );
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 8, 5),
            (GROUND as i8, 0)
        );
    }

    #[test]
    fn a_dent_sinks_below_level_zero_around_an_overlay_cell_it_cannot_move() {

        let rules = rules(true, "");
        let mut sim = sim_of(12, test_smudge_cell, (0, 0));
        let corner = sim.scenario_rng.clone().next_range_u32_inclusive(0, 3) as usize;

        let (dx, dy) = [(-1, -1), (1, -1), (1, 1), (-1, 1)][(corner + 2) % 4];
        let overlay = ((5 + dx) as u16, (5 + dy) as u16);
        let overlays = sim.overlay_grid.as_mut().expect("overlays");
        overlays.place_overlay(overlay.0, overlay.1, 0, 0);
        let effects = &mut FrameEffects::default();
        sim.session.set_binary_frame_for_test(0);
        assert!(sim.dent_terrain((5, 5), &rules, None, effects));
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 5, 5),
            (-1, 9 + corner as u8)
        );

        sim.session.set_binary_frame_for_test(SECOND_STEP_FRAMES);
        finish_terrain_dent(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.building_upgrade_art_names,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.lighting_sources,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &mut sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            &mut sim.dynamic_terrain_cells,
            &mut sim.terrain_dent,
            sim.bridge_state.as_ref(),
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            &rules,
            effects,
        );
        assert_eq!(*sim.terrain_dent, None);
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 5, 5),
            (-1, 9 + corner as u8)
        );
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), overlay.0, overlay.1),
            (0, 0)
        );
    }

    #[test]
    fn a_crater_digs_under_what_the_blast_killed_but_not_the_living() {
        let mut sim = flat_sim((0, 0));

        let building = place(&mut sim.substrate, (5, 5), EntityCategory::Structure);
        let tank = place(&mut sim.substrate, (8, 5), EntityCategory::Unit);
        for id in [building, tank] {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity.health.set_for_test(0);
            entity.position.set_exact_z_leptons_for_test(Some(GROUND_Z));
        }
        place(&mut sim.substrate, (2, 5), EntityCategory::Structure);
        let rules = rules(true, "DeformRadius=3\n");
        assert!(crater(&mut sim, &rules, (5, 5)));
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 5, 5),
            (GROUND as i8 - 1, 0)
        );
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 8, 5),
            (GROUND as i8 - 1, 0)
        );

        let position = sim.substrate.entities.get(tank).unwrap().position;
        assert_eq!(position.exact_z_leptons(), Some(GROUND_Z - 104));
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 2, 5),
            (GROUND as i8, 0)
        );
    }

    #[test]
    fn a_crater_digs_flat_road_except_beside_water() {

        let mut sim = sim_of(
            12,
            |rx, ry| ResolvedTerrainCell {
                level: GROUND,
                bridge_deck_level: GROUND,
                land_type: if (rx, ry) == (9, 5) {
                    LandType::Water
                } else {
                    LandType::Road
                }
                .as_index(),
                ..test_clear_cell(rx, ry)
            },
            (0, 0),
        );
        let rules = rules(true, "DeformRadius=3\n");
        assert!(crater(&mut sim, &rules, (5, 5)));
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 5, 5),
            (GROUND as i8 - 1, 0)
        );
        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 2, 5),
            (GROUND as i8 - 1, 0)
        );

        assert_eq!(
            level_slope(sim.resolved_terrain.as_ref(), 8, 5),
            (GROUND as i8, 0)
        );
    }

    #[test]
    fn a_deeper_crater_widens_a_cell_per_level_until_ground_it_cannot_move() {
        let rules = rules(true, "DeformDepth=3\n");

        let mut sim = flat_sim((0, 0));
        assert!(crater(&mut sim, &rules, (5, 5)));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 5), (1, 0));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 4), (1, 4));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 2), (3, 4));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 1), (4, 0));
        assert_eq!(*sim.terrain_dent, None);

        let mut sim = flat_sim((8, 5));
        assert!(crater(&mut sim, &rules, (5, 5)));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 5), (2, 0));
    }

    #[test]
    fn a_crater_radius_digs_a_terraced_bowl_around_ground_it_cannot_move() {
        let rules = rules(true, "DeformDepth=2\nDeformRadius=3\n");

        let mut sim = flat_sim((0, 0));
        assert!(crater(&mut sim, &rules, (5, 5)));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 5), (2, 0));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 3), (2, 4));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 2), (3, 0));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 1), (3, 4));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 0), (4, 0));

        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 8, 6), (3, 0));

        let mut sim = flat_sim((5, 5));
        assert!(crater(&mut sim, &rules, (5, 5)));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 5), (4, 0));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 3), (3, 0));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 5, 2), (3, 0));
    }

    #[test]
    fn a_crater_radius_reaches_the_widest_cell_spread_and_no_further() {
        let rules = rules(true, "DeformRadius=12\n");
        let mut sim = sim_of(30, ground, (0, 0));
        assert!(crater(&mut sim, &rules, (15, 15)));

        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 26, 15), (3, 0));
        assert_eq!(level_slope(sim.resolved_terrain.as_ref(), 28, 15), (4, 0));
    }

    #[test]
    fn a_dent_and_its_second_step_survive_a_save_and_load() {
        let rules = rules(true, "");
        let mut sim = flat_sim((0, 0));

        let mut pristine = (*sim.resolved_terrain).clone().expect("terrain");
        pristine.set_terrain_deformation(false);

        *sim.real_cell_bridge_flags_0x1180 = pristine.capture_real_cell_bridge_flags_0x1180();
        assert!(sim.dent_terrain((5, 5), &rules, None, &mut FrameEffects::default()));

        let bytes = GameSnapshot::save(&sim, 0, 0, "crater", 0);
        let mut restored = GameSnapshot::load(&bytes).expect("load").sim;
        restored.restore_after_snapshot_load().expect("restore");
        crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load(
            &mut restored.interner,
            &restored.terrain_objects,
            &mut restored.resolved_terrain,
            &restored.shared_cell_dummy,
            &mut restored.bridge_explosions,
            &mut restored.metallic_debris,
            &mut restored.terrain_speed_config,
            pristine,
            Default::default(),
            &rules,
        );
        restored
            .restore_map_authority_after_snapshot_load(&rules, rules.overlay_registry(), None)
            .expect("map authority");

        assert_eq!(
            level_slope(restored.resolved_terrain.as_ref(), 5, 5),
            level_slope(sim.resolved_terrain.as_ref(), 5, 5)
        );
        assert_eq!(*restored.dynamic_terrain_cells, *sim.dynamic_terrain_cells);
        assert!(restored.terrain_dent.is_some());
        assert_eq!(*restored.terrain_dent, *sim.terrain_dent);
        assert!(
            restored
                .resolved_terrain
                .as_ref()
                .expect("restored terrain")
                .terrain_deformation()
        );
    }
}
