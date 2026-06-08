use super::{ground_pose, locomotor::MovementLayer};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::{CellListInsertion, OBJECT_OCCUPATION_BIT};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::LifecycleTestEvent;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::leave_player_discovery;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::recalculate_track_cell;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct InfantrySpot(Option<u8>);

impl InfantrySpot {

    pub(crate) const fn new(spot: Option<u8>) -> Self {
        Self(spot)
    }

    pub(crate) const fn get(self) -> Option<u8> {
        self.0
    }

    pub(crate) fn hold(&mut self, spot: u8) {
        self.0 = Some(spot);
    }

    pub(crate) fn hold_offset(
        &mut self,
        sub_x: crate::util::fixed_math::SimFixed,
        sub_y: crate::util::fixed_math::SimFixed,
    ) {
        self.0 = Some(crate::sim::cell_kernel::infantry_preferred_spot(
            crate::sim::cell_kernel::CellQueryPoint {
                x: sub_x.to_num::<i32>(),
                y: sub_y.to_num::<i32>(),
            },
        ));
    }

    pub(crate) fn release(&mut self) {
        self.0 = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct OccupationEnable(bool);

impl OccupationEnable {

    pub(crate) const fn constructed() -> Self {
        Self(true)
    }

    pub(crate) const fn get(self) -> bool {
        self.0
    }

    pub(crate) fn suspend(&mut self) {
        self.0 = false;
    }

    pub(crate) fn resume(&mut self) {
        self.0 = true;
    }
}

pub(super) fn raw_occupation_plane(
    coord: DriveCoord,
    needs_structural: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    path_grid: Option<&PathGrid>,
) -> ((u16, u16), MovementLayer) {
    let at = ((coord.x / 256) as u16, (coord.y / 256) as u16);
    let deck_surface =
        ground_pose::ground_surface_z_at([coord.x, coord.y], true, terrain, path_grid)
            .unwrap_or_else(|| {
                coord
                    .z
                    .wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
            });
    let deck = coord.z >= deck_surface
        && (!needs_structural
            || terrain
                .and_then(|terrain| terrain.cell(at.0, at.1))
                .is_some_and(|cell| cell.bridge_facts.has_structural_bridge()));
    (
        at,
        if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
    )
}

impl Simulation {

    pub(crate) fn mark_entity_refresh(substrate: &ObjectSubstrate, id: u64) -> bool {
        substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() != EntityCategory::Structure)
    }
}

pub(crate) fn techno_mark_after_object(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    if substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.seldom.tether.partner().is_some())
    {
        let _ = crate::sim::radio::transmit_anim_stop_to_contact(substrate, interner, id, rules);
    }
}

pub(crate) fn foot_mark_remove(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    foot_mark_remove_with(
        playfield_bounds,
        substrate,
        interner,
        lifecycle_test_events,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        id,
        rules,
        registry,
        true,
    )
}

fn foot_mark_remove_with(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    recalc: bool,
) -> bool {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    if !entity.lifecycle.admit_mark_up() {
        return false;
    }
    techno_mark_after_object(&*substrate, interner, id, rules);
    foot_pick_up(
        playfield_bounds,
        &mut *substrate,
        &mut *lifecycle_test_events,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        structure_navigation_cells,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        id,
        rules,
        registry,
        recalc,
    );
    true
}

pub(crate) fn foot_mark_query_lift(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    foot_mark_remove_with(
        playfield_bounds,
        &mut *substrate,
        interner,
        &mut *lifecycle_test_events,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        structure_navigation_cells,
        &mut *resolved_terrain,
        &mut *overlay_grid,
        id,
        rules,
        registry,
        false,
    )
}

pub(crate) fn foot_mark_query_restore(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    marked: bool,
) {
    if marked {
        foot_mark_put_with(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            rules,
            registry,
            false,
        );
    }
}

pub(crate) fn foot_pick_up(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    lifecycle_test_events: &mut LifecycleTestEvents,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    recalc: bool,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let Some((cell, layer)) = foot_mark_cell(&substrate.entities, resolved_terrain.as_ref(), id)
    else {
        return;
    };
    substrate
        .occupancy
        .remove_on_layer(cell.0, cell.1, id, layer);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::RawOccupationListUnlinked,
    );
    if Simulation::foot_mark_raw(
        &mut *substrate,
        &*path_grid_slot,
        &*resolved_terrain,
        id,
        false,
        rules.ares_form(),
    ) {
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut *lifecycle_test_events,
            LifecycleTestEvent::RawOccupationCleared,
        );
    }
    if recalc {
        recalculate_track_cell(
            playfield_bounds,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            cell,
            registry,
        );
    }
}

pub(crate) fn foot_mark_put(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    foot_mark_put_with(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        rules,
        registry,
        true,
    )
}

fn foot_mark_put_with(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    recalc: bool,
) -> bool {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    if !entity.lifecycle.admit_mark_down() {
        return false;
    }
    techno_mark_after_object(&*substrate, interner, id, rules);
    foot_place_down(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        rules,
        registry,
        recalc,
    );
    #[cfg(any(test, feature = "test-support"))]
    crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::CellMarked,
    );
    true
}

pub(crate) fn foot_place_down(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    recalc: bool,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let Some((cell, layer)) = foot_mark_cell(&substrate.entities, resolved_terrain.as_ref(), id)
    else {
        return;
    };
    let (sub_cell, insertion) = {
        let entity = substrate.entities.get(id).expect("placed Foot");
        (
            entity.sub_cell(),
            CellListInsertion::from_category(entity.category()),
        )
    };
    substrate
        .occupancy
        .add(cell.0, cell.1, id, layer, sub_cell, insertion);
    leave_player_discovery(
        object_placement_scope_depth,
        &mut substrate.entities,
        &mut substrate.discovery_follow_ups,
        interner,
        session,
        fog,
        &mut *houses,
        resolved_terrain.as_ref(),
        &mut *power_states,
        triggers,
        id,
        cell,
        rules,
    );
    #[cfg(any(test, feature = "test-support"))]
    crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::RawOccupationListLinked,
    );
    if Simulation::foot_mark_raw(
        &mut *substrate,
        &*path_grid_slot,
        &*resolved_terrain,
        id,
        true,
        rules.ares_form(),
    ) {
        #[cfg(any(test, feature = "test-support"))]
        crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test(
            &mut *lifecycle_test_events,
            LifecycleTestEvent::RawOccupationMarked,
        );
    }
    if recalc {
        recalculate_track_cell(
            playfield_bounds,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            cell,
            registry,
        );
    }
}

pub(crate) fn foot_mark_cell(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<((u16, u16), MovementLayer)> {
    let entity = entities.get(id)?;
    let layer = crate::sim::occupancy::cell_list_layer_for_entity(entity, resolved_terrain)?;
    let cell = (entity.position.rx(), entity.position.ry());
    if resolved_terrain.is_some_and(|terrain| {
        terrain
            .native_fixed_cell_index(cell.0 as i16, cell.1 as i16)
            .is_none()
    }) {
        return None;
    }
    Some((cell, layer))
}

pub(crate) fn unit_mark_up_raw_cleared(
    entities: &EntityStore,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Vec<((u16, u16), MovementLayer)> {
    let Some(entity) = entities.get(id) else {
        return Vec::new();
    };
    if entity.category() != EntityCategory::Unit
        || entity.lifecycle.in_limbo()
        || !entity.lifecycle.cell_marked()
        || !entity.foot_occupation_enabled()
        || foot_mark_cell(entities, terrain, id).is_none()
    {
        return Vec::new();
    }
    let (at, layer) = raw_occupation_plane(
        ground_pose::position_world_coord(&entity.position),
        false,
        terrain,
        path_grid,
    );
    let mut cleared = vec![(at, layer)];

    if let Some(deck) = entity.ares_alt_occupation() {
        let last = if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        if last != layer {
            cleared.push((at, last));
        }
    }
    cleared
}

impl Simulation {

    fn foot_mark_raw(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        put: bool,
        ares: bool,
    ) -> bool {
        let Some(entity) = substrate.entities.get(id) else {
            return false;
        };
        if !entity.foot_occupation_enabled() || entity.category() == EntityCategory::Infantry {
            return false;
        }
        let coord = ground_pose::position_world_coord(&entity.position);
        Self::object_raw_receiver_at(substrate, path_grid, resolved_terrain, id, coord, put, ares)
    }

    pub(crate) fn object_raw_receiver_at(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        coord: DriveCoord,
        put: bool,
        ares: bool,
    ) -> bool {
        let Some(entity) = substrate.entities.get(id) else {
            return false;
        };
        match entity.category() {
            EntityCategory::Unit => {
                Self::track_raw_mark_at(
                    substrate,
                    path_grid,
                    resolved_terrain,
                    id,
                    coord,
                    put,
                    ares,
                );
            }
            EntityCategory::Infantry => {
                let owner = entity.owner();
                super::walk_head::raw_at(
                    &mut substrate.raw_cell_occupation,
                    owner,
                    coord,
                    put,
                    resolved_terrain.as_ref(),
                    path_grid.as_deref(),
                );
            }
            EntityCategory::Aircraft => {
                Self::object_raw_mark_at(substrate, path_grid, resolved_terrain, coord, put)
            }
            _ => return false,
        }
        true
    }

    fn object_raw_mark_at(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        coord: DriveCoord,
        put: bool,
    ) {
        let (at, layer) =
            raw_occupation_plane(coord, true, resolved_terrain.as_ref(), path_grid.as_deref());
        let raw = &mut substrate.raw_cell_occupation;
        match (put, layer) {
            (true, MovementLayer::Bridge) => raw.mark_deck(at.0, at.1, OBJECT_OCCUPATION_BIT),
            (true, _) => raw.mark_ground(at.0, at.1, OBJECT_OCCUPATION_BIT),
            (false, MovementLayer::Bridge) => raw.clear_deck(at.0, at.1, OBJECT_OCCUPATION_BIT),
            (false, _) => raw.clear_ground(at.0, at.1, OBJECT_OCCUPATION_BIT),
        }
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn replace_foot_marked_byte(&mut self, id: u64, marked: bool) -> bool {
        let entity = self.entities.get_mut(id).expect("marked Foot exists");
        entity.lifecycle.replace_cell_marked(marked)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {

    pub(crate) fn foot_mark_remove_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> bool {
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            id,
            rules,
            registry,
        )
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_mark_tests.rs"]
mod tests;
