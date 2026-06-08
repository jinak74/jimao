use std::collections::BTreeSet;
use std::sync::Arc;

use crate::map::overlay::OverlayEntry;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::overlay_grid::damage_wall_overlay_with_runtime_host;
use crate::sim::overlay_grid::recalc_overlay_passability;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::terrain_speed;
use crate::sim::pathfinding::zone_incremental::ZoneRepairKind;

use super::ObjectKind;
use super::Simulation;
use super::SimulationWallRuntimeHost;
use super::navigation;
use super::repair_zone_after_recalc;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::lifecycle::classify_object;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::sim_construction::resolve_rule_animation_lists;

#[derive(Clone, Debug, Default)]
pub(crate) struct StructureNavigationCells(BTreeSet<(u16, u16)>);

impl StructureNavigationCells {

    fn reset(&mut self, cells: BTreeSet<(u16, u16)>) {
        self.0 = cells;
    }

    pub(crate) fn contains(&self, cell: (u16, u16)) -> bool {
        self.0.contains(&cell)
    }

    fn publish(&mut self, cell: (u16, u16), blocked: bool) {
        if blocked {
            self.0.insert(cell);
        } else {
            self.0.remove(&cell);
        }
    }

    pub(super) fn cells(&self) -> &BTreeSet<(u16, u16)> {
        &self.0
    }
}

impl Simulation {

    pub(crate) fn rebuild_caches_after_load(
        &mut self,
        resolved_terrain: ResolvedTerrainGrid,
        terrain_speed_config: terrain_speed::TerrainSpeedConfig,
        rules: &RuleSet,
    ) {
        rebuild_caches_after_load(
            &mut self.interner,
            &self.terrain_objects,
            &mut self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.bridge_explosions,
            &mut self.metallic_debris,
            &mut self.terrain_speed_config,
            resolved_terrain,
            terrain_speed_config,
            rules,
        )
    }
}

pub(crate) fn rebuild_caches_after_load(
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain_grid: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    bridge_explosions: &mut Vec<InternedId>,
    metallic_debris: &mut Vec<InternedId>,
    terrain_speed_config_owner: &mut crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
    mut resolved_terrain: ResolvedTerrainGrid,
    terrain_speed_config: terrain_speed::TerrainSpeedConfig,
    rules: &RuleSet,
) {
    resolved_terrain.bind_shared_cell_dummy((*shared_cell_dummy).clone());

    let projected_cells: Vec<_> = resolved_terrain
        .cells()
        .iter()
        .filter(|cell| cell.terrain_object_occupation.is_some())
        .map(|cell| (cell.rx, cell.ry))
        .collect();
    for cell in projected_cells {
        resolved_terrain.set_terrain_object_occupation(cell, None);
    }

    for &cell in terrain_objects.cell_index().keys() {
        terrain_objects.project_cell_occupation(&mut resolved_terrain, cell);
    }

    resolved_terrain.set_terrain_deformation(rules.combat_damage.terrain_deformation);
    *resolved_terrain_grid = Some(resolved_terrain);
    *terrain_speed_config_owner = terrain_speed_config;
    resolve_rule_animation_lists(interner, bridge_explosions, metallic_debris, rules);
}

impl Simulation {

    pub fn rebuild_logic_membership(&mut self) {
        rebuild_logic_membership(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.projectiles,
            &mut self.waves,
            self.smudge_grid.as_ref(),
        )
    }
}

pub fn rebuild_logic_membership(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
) {
    for kind in ObjectKind::ALL {
        match kind {
            ObjectKind::Entity => {
                for entity in substrate.entities.values_mut() {
                    entity.seldom.in_logic_vector.mark(false);
                }
            }
            ObjectKind::Anim => {
                for anim in substrate.anims.values_mut() {
                    anim.mark_logic_membership(false);
                }
            }
            ObjectKind::VoxelAnim => {
                for debris in substrate.voxel_anims.values_mut() {
                    debris.mark_logic_membership(false);
                }
            }
            ObjectKind::Spotlight => {
                for light in substrate.spotlights.values_mut() {
                    light.mark_logic_membership(false);
                }
            }
            ObjectKind::ParticleSystem => {
                for (_, system) in substrate.particle_systems.iter_mut() {
                    system.mark_logic_membership(false);
                }
            }
            ObjectKind::Terrain => terrain_objects.clear_logic_memberships(),
            ObjectKind::Projectile => {
                for (_, projectile) in projectiles.iter_mut() {
                    projectile.mark_logic_membership(false);
                }
            }
            ObjectKind::Wave => {
                for (_, wave) in waves.iter_mut() {
                    wave.mark_logic_membership(false);
                }
            }
            ObjectKind::Smudge | ObjectKind::Particle => {}
        }
    }
    for id in substrate.logic.snapshot() {
        if let Some(kind) = classify_object(
            &substrate.logic,
            &substrate.entities,
            &substrate.anims,
            &substrate.voxel_anims,
            &substrate.spotlights,
            &substrate.particle_systems,
            &*terrain_objects,
            &*projectiles,
            &*waves,
            smudge_grid,
            id,
        )
        .filter(|kind| kind.joins_logic())
        {
            substrate.logic.note_kind(id, kind);
            crate::sim::world::Simulation::set_logic_membership_flag(
                &mut *terrain_objects,
                &mut *substrate,
                &mut *projectiles,
                &mut *waves,
                id,
                kind,
                true,
            );
        }
    }

}

impl Simulation {

    pub fn path_grid(&self) -> Option<&PathGrid> {
        self.path_grid.as_deref()
    }

    pub fn path_grid_snapshot(&self) -> Option<Arc<PathGrid>> {
        path_grid_snapshot(&self.path_grid)
    }
}

pub fn path_grid_snapshot(
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
) -> Option<Arc<PathGrid>> {
    (*path_grid_slot).clone()
}

impl Simulation {

    pub fn rebuild_dynamic_navigation(&mut self, rules: &RuleSet) -> bool {
        rebuild_dynamic_navigation(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            self.resolved_terrain.as_ref(),
            self.bridge_state.as_ref(),
            self.overlay_grid.as_ref(),
            rules,
        )
    }
}

pub fn rebuild_dynamic_navigation(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let result = navigation::NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays,
        playfield_bounds,
    }
    .rebuild_dynamic(terrain, bridge_state, entities, interner, rules);
    match result {
        Ok(cells) => structure_navigation_cells.reset(cells),
        Err(error) => {
            log::error!("Navigation restoration refused: {error}");
            return false;
        }
    }
    true
}

fn publish_structure_navigation(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let current: BTreeSet<_> =
        navigation::structure_movement_cells(entities, interner, rules, terrain).collect();
    let candidates: Vec<_> = current
        .union(structure_navigation_cells.cells())
        .copied()
        .collect();
    publish_recalculated_cells_with_presence(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlays,
        rules,
        &candidates,
        &current,
    );
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NavigationRequests {
    pub(super) land: bool,
    pub(super) bridges: bool,
    pub(super) structures: bool,
}

impl NavigationRequests {

    pub(crate) fn land_changed(&mut self) {
        self.land = true;
    }

    pub(crate) fn bridge_changed(&mut self) {
        self.bridges = true;
    }

    pub(crate) fn structure_left(&mut self) {
        self.structures = true;
    }

    pub(super) fn take(&mut self) -> Self {
        std::mem::take(self)
    }
}

pub(super) fn finalize_frame_overlays_and_navigation(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    frame_overlay_removals: &mut Vec<(u16, u16)>,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    navigation_rebuild_requested: bool,
    structures_changed: bool,
) -> Vec<OverlayEntry> {
    let mut overlay_updates = Vec::new();
    let mut navigation_cells = Vec::new();
    let overlay_ready = resolved_terrain.as_ref().is_some() && overlay_registry.is_some();
    if overlay_ready && let Some(grid) = overlay_grid.as_mut() {
        *frame_overlay_removals = grid.take_removed_render_cells();
        let dirty_cells = grid.take_dirty_cells();
        navigation_cells = grid.take_synchronous_navigation_cells();

        let terrain = resolved_terrain.as_mut().expect("overlay-ready terrain");
        let registry = overlay_registry.expect("overlay-ready registry");
        for &(rx, ry) in &dirty_cells {
            if recalc_overlay_passability(grid, terrain, registry, rx, ry)
                && !navigation_cells.contains(&(rx, ry))
            {
                navigation_cells.push((rx, ry));
            }
        }
        for (rx, ry) in dirty_cells {
            let cell = grid.cell(rx, ry);
            if let Some(overlay_id) = cell.overlay_id {
                overlay_updates.push(OverlayEntry {
                    rx,
                    ry,
                    overlay_id,
                    frame: cell.overlay_data,
                });
            }
        }
    }

    if navigation_rebuild_requested {
        let _ = rebuild_dynamic_navigation(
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
        );
    } else {
        if structures_changed {
            publish_structure_navigation(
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
            );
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
            &navigation_cells,
        );
    }
    overlay_updates
}

impl Simulation {

    pub(crate) fn publish_recalculated_cells(&mut self, rules: &RuleSet, cells: &[(u16, u16)]) {
        publish_recalculated_cells(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            self.resolved_terrain.as_ref(),
            self.bridge_state.as_ref(),
            self.overlay_grid.as_ref(),
            rules,
            cells,
        )
    }
}

pub(crate) fn publish_recalculated_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    cells: &[(u16, u16)],
) {

    if cells.is_empty()
        || (path_grid_slot.as_deref().is_none() && zone_grid_slot.as_ref().is_none())
    {
        return;
    }
    let blocked = navigation::structure_blocked_among(entities, interner, rules, terrain, cells);
    publish_recalculated_cells_with_presence(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        terrain,
        bridge_state,
        overlays,
        rules,
        cells,
        &blocked,
    );
}

fn publish_recalculated_cells_with_presence(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    cells: &[(u16, u16)],
    blocked: &BTreeSet<(u16, u16)>,
) {

    if cells.is_empty() {
        return;
    }
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let mut caches = navigation::NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays,
        playfield_bounds,
    };

    for coord in cells
        .iter()
        .filter_map(|&coord| terrain.allocated_cell_coord(coord))
    {
        let structure_blocked = blocked.contains(&coord);
        if let Err(error) =
            caches.publish_recalculated_cell_with_presence(terrain, coord, structure_blocked)
        {
            log::warn!("Recalc navigation publication fell back to a rebuild: {error}");
            let _ = rebuild_dynamic_navigation(
                playfield_bounds,
                entities,
                interner,
                zone_grid_slot,
                path_grid_slot,
                structure_navigation_cells,
                resolved_terrain,
                bridge_state,
                overlays,
                rules,
            );
            return;
        }
        structure_navigation_cells.publish(coord, structure_blocked);
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn rebuild_zone_grid(&mut self, path_grid: &PathGrid) {
        rebuild_zone_grid(
            self.playfield_bounds(),
            &mut self.zone_grid,
            &mut self.path_grid,
            self.resolved_terrain.as_ref(),
            self.bridge_state.as_ref(),
            self.overlay_grid.as_ref(),
            path_grid,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn rebuild_zone_grid(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    path_grid: &PathGrid,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    navigation::NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays,
        playfield_bounds,
    }
    .rebuild_zones(Arc::new(path_grid.clone()), terrain, bridge_state);
}

pub(super) fn rebuild_zone_grid_full(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    path_grid: Arc<PathGrid>,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    navigation::NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays,
        playfield_bounds,
    }
    .rebuild_zones_full(path_grid, terrain, bridge_state);
}

pub(super) fn finish_terrain_navigation_changes(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    rules: &RuleSet,
    terrain_changed_cells: &[(u16, u16)],
) {

    let overlay_cells = if overlay_grid
        .as_ref()
        .is_some_and(|grid| grid.has_synchronous_navigation_cells())
    {
        overlay_grid
            .as_mut()
            .map(|grid| grid.take_synchronous_navigation_cells())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let all_cells: Vec<_> = overlay_cells
        .iter()
        .chain(terrain_changed_cells)
        .copied()
        .collect();
    let blocked = navigation::structure_blocked_among(
        entities,
        interner,
        rules,
        resolved_terrain,
        &all_cells,
    );
    publish_recalculated_cells_with_presence(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlay_grid.as_ref(),
        rules,
        &overlay_cells,
        &blocked,
    );

    for &cell in terrain_changed_cells {

        let real = resolved_terrain.is_some_and(|terrain| {
            matches!(
                terrain.native_cell_identity((cell.0 as i16, cell.1 as i16)),
                crate::map::cell_index::NativeCellIdentity::Real(_)
            )
        });
        let initializing = object_placement_scope_active(object_placement_scope_depth);
        if real {

            publish_recalculated_cells_with_presence(
                playfield_bounds,
                entities,
                interner,
                zone_grid_slot,
                path_grid_slot,
                structure_navigation_cells,
                resolved_terrain,
                bridge_state,
                overlay_grid.as_ref(),
                rules,
                &[cell],
                &blocked,
            );
        }

        if !initializing
            && let (Some(terrain), Some(path)) = (resolved_terrain, path_grid_slot.as_deref())
        {
            repair_zone_after_recalc(
                &mut *zone_grid_slot,
                path,
                terrain,
                bridge_state,
                playfield_bounds,
                cell,
                ZoneRepairKind::AssignOrphaned,
            );
        }

        if !initializing {

            dirty_cells.mark_radar([cell]);
        }
    }
}

impl Simulation {

    pub(crate) fn publish_cell_and_assign_orphaned_zone(
        &mut self,
        rules: &RuleSet,
        cell: (u16, u16),
        blocked: Option<&BTreeSet<(u16, u16)>>,
    ) {
        publish_cell_and_assign_orphaned_zone(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            self.resolved_terrain.as_ref(),
            self.bridge_state.as_ref(),
            self.overlay_grid.as_ref(),
            rules,
            cell,
            blocked,
        )
    }
}

pub(crate) fn publish_cell_and_assign_orphaned_zone(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut crate::sim::world::StructureNavigationCells,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    cell: (u16, u16),
    blocked: Option<&BTreeSet<(u16, u16)>>,
) {
    let owned_blocked;
    let blocked = match blocked {
        Some(blocked) => blocked,
        None => {
            owned_blocked = navigation::structure_blocked_among(
                entities,
                interner,
                rules,
                resolved_terrain,
                &[cell],
            );
            &owned_blocked
        }
    };
    publish_recalculated_cells_with_presence(
        playfield_bounds,
        entities,
        interner,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlays,
        rules,
        &[cell],
        blocked,
    );
    if let (Some(terrain), Some(path)) = (resolved_terrain, path_grid_slot.as_deref()) {
        repair_zone_after_recalc(
            &mut *zone_grid_slot,
            path,
            terrain,
            bridge_state,
            playfield_bounds,
            cell,
            ZoneRepairKind::AssignOrphaned,
        );
    }
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn apply_wall_damage(
        &mut self,
        target: crate::sim::overlay_grid::WallPointerTarget,
        damage: i32,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) {
        apply_wall_damage(
            self.playfield_bounds(),
            &mut self.scenario_rng,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.dirty_cells,
            target,
            damage,
            overlay_registry,
        )
    }
}

pub(crate) fn apply_wall_damage(
    playfield_bounds: Option<PlayfieldBounds>,
    rng: &mut SimRng,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid_owner: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    target: crate::sim::overlay_grid::WallPointerTarget,
    damage: i32,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let Some(grid) = overlay_grid_owner.as_mut() else {
        return;
    };
    let mut host = SimulationWallRuntimeHost {
        dirty_cells: &mut *dirty_cells,
        zone_grid: &mut *zone_grid_slot,
        path_grid: &mut *path_grid_slot,
        bridge_state,
        playfield_bounds,
    };
    let _ = damage_wall_overlay_with_runtime_host(
        grid,
        overlay_registry,
        resolved_terrain.as_mut(),
        target,
        damage,
        &mut *rng,
        Some(&mut host),
    );
}
