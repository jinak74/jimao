use super::{FrameEffects, Simulation, UninitContext};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::map::resolved_terrain::{AllocatedCellOrder, ROW_NEIGHBORS};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimStore;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::LifecycleOutput;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::fog_objects::clean_fog;
use crate::sim::world::fog_objects::fog_cell;
use crate::sim::world::gap_generator::refresh_map_callback_gap;
use crate::sim::world::gap_generator::refresh_map_callback_gaps;
use crate::sim::world::lifecycle::leave_techno_discovery;
use crate::sim::world::lifecycle::techno_discovered_by_viewer;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::world_commands::object_deselect;
use crate::sim::world::world_hash::shared_cell_dummy_retained;
use crate::sim::world::world_orders::house_is_human_player;
use crate::sim::{pathfinding::PathGrid, vision};

#[derive(Debug)]
pub(crate) enum HumanPlayerClients {
    None,

    Own(InternedId),

    All(std::sync::Arc<[InternedId]>),
}

impl std::ops::Deref for HumanPlayerClients {
    type Target = [InternedId];

    fn deref(&self) -> &[InternedId] {
        match self {
            Self::None => &[],
            Self::Own(house) => std::slice::from_ref(house),
            Self::All(clients) => clients,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ParanoidMaps {

    unsettled: Option<std::collections::BTreeSet<InternedId>>,

    dummy_retained: Option<bool>,

    learning: bool,

    pause: u32,

    misses: u32,
}

impl ParanoidMaps {

    fn restrict(&mut self) {
        self.learning = false;
        self.misses = 0;
    }

    fn walk_every_map(&mut self, quiet: bool) -> bool {
        if std::mem::take(&mut self.learning) {

            self.pause = 1 << self.misses.min(16);
            self.misses += 1;
        }
        if self.pause > 0 {
            self.pause -= 1;
            return false;
        }
        self.learning = quiet;
        quiet
    }
}

pub(crate) struct AllianceWalks {

    maps: Option<Vec<InternedId>>,

    journaled: bool,

    edge_maps: std::collections::BTreeSet<InternedId>,
}

impl AllianceWalks {

    fn skipped(&self) -> bool {
        self.maps.as_ref().is_some_and(Vec::is_empty)
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "shroud_refresh_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "paranoid_walks_tests.rs"]
mod paranoid_walks_tests;

#[cfg(test)]
thread_local! {

    static WALK_EVERY_MAP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "reveal_to_all_tests.rs"]
mod reveal_to_all_tests;

#[path = "house_sight.rs"]
mod house_sight;
#[path = "object_sight.rs"]
mod object_sight;
#[cfg(all(test, tests_sim_world_p_s))]
#[path = "sight_cadence_tests.rs"]
mod sight_cadence_tests;
pub(crate) use house_sight::admit_alliance_sight;
pub(crate) use house_sight::close_alliance_walks;
pub(crate) use house_sight::initialize_scenario_sight;
pub(crate) use house_sight::open_alliance_walks;
pub(crate) use house_sight::release_alliance_sight;
pub(crate) use house_sight::rereveal_sight_to_current_house;
pub(crate) use house_sight::reveal_sight_to_current_house;
pub(crate) use house_sight::sight_height_grid;
pub(super) use house_sight::update_initial_house_sight;
use house_sight::walk_map_sight;
pub(crate) use object_sight::refresh_object_sight;
pub(crate) use object_sight::refresh_object_sight_border;
use object_sight::refresh_object_sight_border_on;
pub(crate) use object_sight::refresh_sight_sources;
use object_sight::release_object_sight_event;
pub(crate) use object_sight::release_object_sight_with_context;
pub(crate) use object_sight::reveal_object_sight_on_unlimbo;
pub(crate) use object_sight::reveal_uncached_object_sight;
pub(crate) use object_sight::sight_reveal_config;
use object_sight::update_object_sight_for_viewers;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use object_sight::update_object_sight_in_view;
pub(crate) use object_sight::update_object_sight_with_context;
use object_sight::walk_source_sight;

pub(crate) struct SightHeights(SightLevels);

enum SightLevels {

    Flat,

    Published(std::sync::Arc<PathGrid>),

    Terrain,
}

impl SightHeights {

    pub(crate) fn cell_levels<'a>(
        &'a self,
        terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> Option<vision::CellLevels<'a>> {
        match &self.0 {
            SightLevels::Flat => None,
            SightLevels::Published(grid) => {
                Some(vision::CellLevels::Plane(grid.ground_height_grid()))
            }
            SightLevels::Terrain => terrain.map(vision::CellLevels::Terrain),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
struct RevealCalls {

    map_calls: usize,
    walks: Vec<Vec<(u16, u16)>>,
    border_scans: Vec<((u16, u16, i32), i32)>,

    border_receivers: Vec<(u16, u16)>,
    border_ground_after: Vec<i8>,
    discovery_queries: std::collections::BTreeSet<(u16, u16)>,
    notifications: Vec<((u16, u16), bool)>,

    edge_visits: usize,
    edge_notifications: Vec<(bool, (u16, u16), bool)>,

    settings_reads: usize,

    footprints: usize,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static REVEAL_CALLS: std::cell::RefCell<Option<RevealCalls>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn trace_reveal_calls<T>(run: impl FnOnce() -> T) -> (T, RevealCalls) {
    REVEAL_CALLS.with_borrow_mut(|trace| {
        assert!(trace.is_none(), "nested RevealArea traces");
        *trace = Some(RevealCalls::default());
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            REVEAL_CALLS.with_borrow_mut(|trace| *trace = None);
        }
    }
    let reset = Reset;
    let result = run();
    let calls = REVEAL_CALLS.with_borrow_mut(|trace| trace.take().unwrap());
    drop(reset);
    (result, calls)
}

#[cfg(test)]
thread_local! {

    static FIRST_CELL_RECEIVER: std::cell::RefCell<Option<FirstCellReceiver>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
type FirstCellReceiver = Box<dyn FnOnce(&mut EntityStore, &mut FogState)>;

#[cfg(test)]
fn with_first_cell_receiver<T>(
    receiver: impl FnOnce(&mut EntityStore, &mut FogState) + 'static,
    run: impl FnOnce() -> T,
) -> T {
    FIRST_CELL_RECEIVER.with_borrow_mut(|hook| {
        assert!(hook.is_none());
        *hook = Some(Box::new(receiver));
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            FIRST_CELL_RECEIVER.with_borrow_mut(|hook| *hook = None);
        }
    }
    let reset = Reset;
    let result = run();
    drop(reset);
    result
}

pub(crate) fn represented_player_maps(
    session: &ScenarioSession,
    houses: &Houses,
) -> Vec<InternedId> {
    each_represented_player_map(session, houses).collect()
}

pub(crate) fn each_represented_player_map<'w>(
    session: &'w ScenarioSession,
    houses: &'w Houses,
) -> impl Iterator<Item = InternedId> + 'w {
    let network = session.execution_topology().is_lockstep();
    let network_maps = network.then(|| network_player_maps(houses));
    let offline_map = (!network).then(|| session.current_house()).flatten();
    network_maps.into_iter().flatten().chain(offline_map)
}

pub(super) fn network_player_maps(houses: &Houses) -> impl Iterator<Item = InternedId> + '_ {
    houses
        .in_order()
        .filter(|house| house.is_human())
        .map(|house| house.name())
}

pub(super) fn offline_player_map(session: &ScenarioSession) -> Option<InternedId> {
    session.current_house()
}

pub(crate) fn deselect_over_player_shroud(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    player_owned: impl FnOnce(
        &EntityStore,
        &ScenarioSession,
        &FogState,
        &FrameChannel<LifecycleOutput>,
        Option<&ResolvedTerrainGrid>,
        InternedId,
    ) -> bool,
) {
    let (Some(player), Some(terrain)) = (session.current_house(), resolved_terrain) else {
        return;
    };
    let Some(entity) = entities
        .get(id)
        .filter(|entity| entity.seldom.selection.is_selected())
    else {
        return;
    };
    if player_owned(
        &*entities,
        session,
        fog,
        &*lifecycle_outputs,
        resolved_terrain,
        entity.owner(),
    ) {
        return;
    }
    let location = crate::sim::movement::ground_pose::object_location(entity, Some(terrain));
    let cells = crate::map::resolved_terrain::NativeCellQuery::for_local_input(
        terrain,
        session.execution_topology().is_lockstep(),
    );
    if vision::point_is_shrouded(fog, &cells, player, location) {
        object_deselect(&mut *entities, &mut *lifecycle_outputs, id);
    }
}

impl Simulation {

    pub(crate) fn trigger_conceal_at_waypoint(
        &mut self,
        index: i32,
        mut context: UninitContext<'_>,
    ) -> bool {
        let viewers = represented_player_maps(&self.session, &self.houses);
        if viewers.is_empty() {
            return false;
        }
        if viewers
            .iter()
            .all(|&viewer| self.fog.whole_map_revealed_for_owner(viewer))
        {
            return true;
        }
        let rules = context.rules();
        let cell = self.session.waypoint_cell(index).unwrap_or((0, 0));
        let coord = {
            let Some(terrain) = context.terrain().or(self.resolved_terrain.as_ref()) else {
                return false;
            };
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let bridge = cells.flags(cells.lookup(cell)) & 0x100 != 0
                || cells.flags(cells.lookup(cell)) & 0x400 != 0;
            let level = i32::from(cells.ground_fields(cells.lookup(cell)).0 as i8)
                + if bridge { 4 } else { 0 };
            let half = (level / 2) as i16;
            [
                i32::from(cell.0.wrapping_sub(half))
                    .wrapping_shl(8)
                    .wrapping_add(128),
                i32::from(cell.1.wrapping_sub(half))
                    .wrapping_shl(8)
                    .wrapping_add(128),
                level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
            ]
        };
        let cells = vision::conceal_area_cells(coord, rules.reveal_trigger_radius());
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.walks.push(cells.clone());
            }
        });
        for viewer in viewers {
            if self.fog.whole_map_revealed_for_owner(viewer) {
                continue;
            }
            for &cell in &cells {
                let native_cells = context
                    .terrain()
                    .or(self.resolved_terrain.as_ref())
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                self.fog
                    .conceal_map_cell(viewer, cell, native_cells.as_ref());
            }
            self.update_shroud_edges(viewer, context.reborrow());
        }
        true
    }

    pub(super) fn tick_pending_shroud_conceal(&mut self, mut context: UninitContext<'_>) {
        if (self.session.binary_frame() as i32) % 120 != 0 {
            return;
        }

        let mut viewers: Vec<_> = self
            .houses
            .order()
            .iter()
            .copied()
            .filter(|owner| self.fog.by_owner().contains_key(owner))
            .collect();
        let mut extra: Vec<_> = self
            .fog
            .by_owner()
            .keys()
            .copied()
            .filter(|owner| !self.houses.order().contains(owner))
            .collect();
        extra.sort_unstable();
        viewers.extend(extra);
        for viewer in viewers {
            self.update_shroud_edges(viewer, context.reborrow());
        }
    }

    fn update_shroud_edges(
        &mut self,
        viewer: crate::sim::intern::InternedId,
        context: UninitContext<'_>,
    ) {
        self.update_shroud_edges_notifying(viewer, context, &mut |sim, notify, context| {
            notify_cell_change(
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &mut sim.houses,
                sim.resolved_terrain.as_ref(),
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.trigger_runtime,
                notify.cell,
                viewer,
                notify.fresh,
                context.reborrow(),
            );
        });
    }

    fn update_shroud_edges_notifying(
        &mut self,
        viewer: crate::sim::intern::InternedId,
        mut context: UninitContext<'_>,
        notify: &mut dyn FnMut(&mut Self, vision::MapCellNotification, &mut UninitContext<'_>),
    ) {
        let order = map_size_diamond(self.playfield_bounds(), self.playfield_size_height())
            .filter(|_| !vision::visit_every_cell())
            .and_then(|(width, _)| {
                let terrain = context.terrain().or(self.resolved_terrain.as_ref())?;
                Some((
                    terrain.allocated_cell_order(width)?,
                    (terrain.width(), terrain.height()),
                ))
            });
        for refresh in [false, true] {
            match &order {
                Some((order, terrain_size)) => {
                    let listed = self.fog.take_edge_cells(viewer, refresh, *terrain_size);
                    let every = listed.is_none();
                    self.walk_edge_cells(
                        viewer,
                        refresh,
                        order,
                        listed,
                        context.reborrow(),
                        notify,
                    );
                    self.fog.finish_edge_walk(viewer);
                    if refresh && every {
                        self.fog.complete_edge_cells(viewer);
                    }
                }
                None => {
                    self.fog.untrack_edge_cells(viewer);
                    let mut cells = allocated_map_cells(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.fog,
                        self.resolved_terrain.as_ref(),
                        &mut self.native_allocated_cell_cursor,
                        &context,
                    );
                    while let Some(cell) = next_allocated_map_cell_of(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.resolved_terrain.as_ref(),
                        &mut self.native_allocated_cell_cursor,
                        &mut cells,
                        &context,
                    ) {
                        if let Some(change) = Self::visit_edge_cell(
                            &mut self.fog,
                            &self.resolved_terrain,
                            viewer,
                            cell,
                            refresh,
                            context.reborrow(),
                        ) {
                            notify(self, change, &mut context);
                        }
                    }
                }
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some((order, _)) = &order
            && let Some(terrain) = context.terrain().or(self.resolved_terrain.as_ref())
        {
            let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
            let missing = order.missing_neighbors_through(u32::MAX);
            for rank in 0..order.len() {
                let beside_dummy = missing
                    .binary_search_by_key(&rank, |&(rank, _)| rank)
                    .is_ok();
                self.fog
                    .assert_edge_cell_tracked(viewer, order.cell(rank), beside_dummy, &cells);
            }
        }
    }

    fn visit_edge_cell(
        fog: &mut FogState,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        viewer: crate::sim::intern::InternedId,
        cell: (u16, u16),
        refresh: bool,
        context: UninitContext<'_>,
    ) -> Option<vision::MapCellNotification> {
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.edge_visits += 1;
            }
        });
        let cells = context
            .terrain()
            .or(resolved_terrain.as_ref())
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let change = if refresh {
            fog.refresh_map_cell_ground_frame(viewer, cell, cells.as_ref())
        } else {
            fog.sweep_pending_map_cell(viewer, cell, cells.as_ref())
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Some(change) = &change {
            REVEAL_CALLS.with_borrow_mut(|trace| {
                if let Some(trace) = trace {
                    trace
                        .edge_notifications
                        .push((refresh, change.cell, change.fresh));
                }
            });
        }
        change
    }

    fn walk_edge_cells(
        &mut self,
        viewer: crate::sim::intern::InternedId,
        refresh: bool,
        order: &AllocatedCellOrder,
        listed: Option<vision::ListedEdgeCells>,
        mut context: UninitContext<'_>,
        notify: &mut dyn FnMut(&mut Self, vision::MapCellNotification, &mut UninitContext<'_>),
    ) {
        let mut ranks = RankSet::new(order.len());
        match listed {
            None => ranks.fill(order.len()),
            Some(listed) => ranks.add_listed(order, &listed, refresh, 0),
        }
        let mut notified = None;
        while let Some(rank) = ranks.pop() {
            let Some(change) = Self::visit_edge_cell(
                &mut self.fog,
                &self.resolved_terrain,
                viewer,
                order.cell(rank),
                refresh,
                context.reborrow(),
            ) else {
                continue;
            };
            if refresh {
                restamp_edge_dummy(
                    &self.fog,
                    self.resolved_terrain.as_ref(),
                    viewer,
                    order,
                    notified,
                    rank,
                    context.reborrow(),
                );
            }
            let cursor = order.cursor_after(rank);
            *self.native_allocated_cell_cursor = Some(cursor);
            let mark = self.fog.edge_cells_listed(viewer, refresh);
            notify(self, change, &mut context);
            notified = Some(rank);
            if *self.native_allocated_cell_cursor != Some(cursor) {

                let rest: Vec<_> = ranks.drain().map(|rank| order.cell(rank)).collect();
                self.fog.relist_edge_cells(viewer, refresh, rest);
                while let Some(cell) = next_allocated_map_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.resolved_terrain.as_ref(),
                    &mut self.native_allocated_cell_cursor,
                    &context,
                ) {
                    if let Some(change) = Self::visit_edge_cell(
                        &mut self.fog,
                        &self.resolved_terrain,
                        viewer,
                        cell,
                        refresh,
                        context.reborrow(),
                    ) {
                        notify(self, change, &mut context);
                    }
                }
                return;
            }
            let since = self.fog.edge_cells_since(viewer, refresh, mark);
            ranks.add_listed(order, &since, refresh, rank + 1);
        }
        if refresh && let Some(last) = order.len().checked_sub(1) {
            restamp_edge_dummy(
                &self.fog,
                self.resolved_terrain.as_ref(),
                viewer,
                order,
                notified,
                last,
                context,
            );
        }
        *self.native_allocated_cell_cursor = Some(order.end());
    }
}

fn restamp_edge_dummy(
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    viewer: crate::sim::intern::InternedId,
    order: &AllocatedCellOrder,
    after: Option<u32>,
    through: u32,
    context: UninitContext<'_>,
) {
    let Some(terrain) = context.terrain().or(resolved_terrain) else {
        return;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    for &(rank, missing) in order.missing_neighbors_through(through).iter().rev() {
        if after.is_some_and(|after| rank <= after) {
            return;
        }
        let cell = order.cell(rank);
        if fog.ground_frame_reads_neighbors(viewer, cell, Some(&cells)) {
            let (dx, dy) = ROW_NEIGHBORS[7 - missing.leading_zeros() as usize];
            cells.lookup((
                (cell.0 as i16).wrapping_add(dx),
                (cell.1 as i16).wrapping_add(dy),
            ));
            return;
        }
    }
}

impl Simulation {

    pub fn trigger_reveal_at_waypoint(&mut self, index: i32, context: UninitContext<'_>) -> bool {
        trigger_reveal_at_waypoint(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            &self.path_grid,
            self.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            index,
            context,
        )
    }
}

pub fn trigger_reveal_at_waypoint(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    index: i32,
    mut context: UninitContext<'_>,
) -> bool {
    let rules = context.rules();
    let viewers = represented_player_maps(session, &*houses);
    if viewers.is_empty() {
        return false;
    }
    let viewers: Vec<_> = viewers
        .into_iter()
        .filter(|&viewer| !fog.whole_map_revealed_for_owner(viewer))
        .collect();
    if viewers.is_empty() {
        return true;
    }
    let Some(cell) = session.waypoint_cell(index) else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let bridge = cells.flags(cells.lookup(cell)) & 0x100 != 0
        || cells.flags(cells.lookup(cell)) & 0x400 != 0;

    let level =
        i32::from(cells.ground_fields(cells.lookup(cell)).0 as i8) + if bridge { 4 } else { 0 };
    let half_level = (level / 2) as i16;
    let center = (
        cell.0.wrapping_sub(half_level) as u16,
        cell.1.wrapping_sub(half_level) as u16,
    );
    let z = level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
    let radius = rules.reveal_trigger_radius().clamp(0, i32::from(u16::MAX)) as u16;
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let height_grid = sight_height_grid(&*fog, path_grid_slot, resolved_terrain, &config);

    for viewer in viewers {
        for final_pass in [false, true] {
            let _ = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                &[viewer],
                center,
                z,
                radius,
                Some(&height_grid),
                final_pass,
                &config,
                context.reborrow(),
                crate::sim::vision::MapRevealProjection::Transient,
                session.current_house(),
            );
        }
    }
    true
}

impl Simulation {

    pub(crate) fn trigger_reveal_zone_at_waypoint(
        &mut self,
        index: i32,
        context: UninitContext<'_>,
    ) -> bool {
        trigger_reveal_zone_at_waypoint(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            self.resolved_terrain.as_ref(),
            &mut self.native_local_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            index,
            context,
        )
    }
}

pub(crate) fn trigger_reveal_zone_at_waypoint(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_local_cell_cursor_slot: &mut Option<crate::map::resolved_terrain::NativeLocalCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    index: i32,
    mut context: UninitContext<'_>,
) -> bool {
    use crate::map::resolved_terrain::{NativeCellQuery, NativeLocalCellCursor};
    use crate::rules::locomotor_type::MovementZone;

    let viewers = represented_player_maps(session, &*houses);
    if viewers.is_empty() {
        return false;
    }
    let network = session.execution_topology().is_lockstep();
    let viewers: Vec<_> = viewers
        .into_iter()
        .filter(|&viewer| !fog.whole_map_revealed_for_owner(viewer))
        .collect();
    if viewers.is_empty() {
        return true;
    }
    let rules = context.rules();
    let (Some(waypoint), Some(bounds)) = (session.waypoint_cell(index), playfield_bounds) else {
        return false;
    };
    let target_zone = {
        let (Some(terrain), Some(zones)) = (context.terrain().or(resolved_terrain), zone_grid)
        else {
            return false;
        };
        let query = NativeCellQuery::canonical(terrain);
        let Some(zone) = zones.get_zone_id_native_in_query(
            terrain,
            (waypoint.0 as u16, waypoint.1 as u16),
            MovementZone::Crusher,
            false,
            Some(&query),
        ) else {
            return false;
        };
        zone
    };
    *native_local_cell_cursor_slot = Some(NativeLocalCellCursor::reset(bounds));
    let mut height_source = (*path_grid_slot).clone();
    let mut height_grid = sight_height_grid(
        &*fog,
        path_grid_slot,
        resolved_terrain,
        &sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules),
    );
    loop {

        let identity = {
            let (Some(terrain), Some(bounds), Some(cursor)) = (
                context.terrain().or(resolved_terrain),
                playfield_bounds,
                native_local_cell_cursor_slot.as_mut(),
            ) else {
                return false;
            };
            cursor.next_in_query(bounds, &NativeCellQuery::canonical(terrain))
        };
        let Some(identity) = identity else {
            return true;
        };
        let half_level = {
            let (Some(terrain), Some(zones)) = (context.terrain().or(resolved_terrain), zone_grid)
            else {
                return false;
            };
            let query = NativeCellQuery::canonical(terrain);
            let coord = query.coord(identity);
            let Some(zone) = zones.get_zone_id_native_in_query(
                terrain,
                (coord.0 as u16, coord.1 as u16),
                MovementZone::Crusher,
                false,
                Some(&query),
            ) else {
                return false;
            };
            if zone != target_zone {
                continue;
            }
            i32::from(query.ground_fields(identity).0 as i8) / 2
        };
        let quarter_level = (half_level / 2) as i16;
        for final_pass in [false, true] {

            let center = {
                let Some(terrain) = context.terrain().or(resolved_terrain) else {
                    return false;
                };
                let coord = NativeCellQuery::canonical(terrain).coord(identity);
                (
                    coord.0.wrapping_sub(quarter_level) as u16,
                    coord.1.wrapping_sub(quarter_level) as u16,
                )
            };
            let current_viewer;
            let active_viewers = if network {
                viewers.as_slice()
            } else {
                let Some(viewer) = session.current_house() else {
                    return false;
                };
                current_viewer = [viewer];
                current_viewer.as_slice()
            };
            let config =
                sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);

            let same_heights = match (&height_source, path_grid_slot) {
                (Some(before), Some(current)) => std::sync::Arc::ptr_eq(before, current),
                (None, None) => true,
                _ => false,
            };
            if !same_heights {
                height_grid = sight_height_grid(&*fog, path_grid_slot, resolved_terrain, &config);
                height_source = (*path_grid_slot).clone();
            }
            for &viewer in active_viewers {
                let _ = reveal_area(
                    object_placement_scope_depth,
                    occupancy,
                    entities,
                    discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    houses,
                    resolved_terrain,
                    dirty_cells,
                    power_states,
                    triggers,
                    &[viewer],
                    center,
                    half_level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
                    2,
                    Some(&height_grid),
                    final_pass,
                    &config,
                    context.reborrow(),
                    crate::sim::vision::MapRevealProjection::Transient,
                    session.current_house(),
                );
            }
        }
    }
}

pub(crate) fn reveal_talk_bubble_actor(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    actor: u64,
    mut context: UninitContext<'_>,
) {
    let Some(entity) = entities.get(actor) else {
        return;
    };
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        context.terrain().or(resolved_terrain.as_ref()),
    );
    let config = sight_reveal_config(
        playfield_bounds,
        playfield_size_height,
        &*houses,
        context.rules(),
    );

    let heights = sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
    let viewers = represented_player_maps(session, &*houses);
    let cell = ((coord.x / 256) as u16, (coord.y / 256) as u16);
    for viewer in viewers {
        if let Some(origin) = reveal_area(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            resolved_terrain.as_ref(),
            dirty_cells,
            power_states,
            triggers,
            &[viewer],
            cell,
            coord.z,
            2,
            Some(&heights),
            false,
            &config,
            context.reborrow(),
            vision::MapRevealProjection::UncachedConditional,
            Some(viewer),
        ) {
            crate::sim::world::Simulation::refresh_sight_border(
                &mut *fog,
                resolved_terrain,
                viewer,
                origin,
                5,
                context.reborrow(),
            );
        }
    }
}

impl Simulation {

    pub(crate) fn reveal_area(
        &mut self,
        viewers: &[crate::sim::intern::InternedId],
        cell: (u16, u16),
        z: i32,
        radius: u16,
        line_of_sight: Option<&SightHeights>,
        final_pass: bool,
        config: &vision::VisionConfig,
        context: UninitContext<'_>,
        projection: vision::MapRevealProjection,
        notification_viewer: Option<crate::sim::intern::InternedId>,
    ) -> Option<(u16, u16, i32)> {
        reveal_area(
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            self.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            viewers,
            cell,
            z,
            radius,
            line_of_sight,
            final_pass,
            config,
            context,
            projection,
            notification_viewer,
        )
    }
}

pub(crate) fn reveal_area(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewers: &[crate::sim::intern::InternedId],
    cell: (u16, u16),
    z: i32,
    radius: u16,
    line_of_sight: Option<&SightHeights>,
    final_pass: bool,
    config: &vision::VisionConfig,
    mut context: UninitContext<'_>,
    projection: vision::MapRevealProjection,
    notification_viewer: Option<crate::sim::intern::InternedId>,
) -> Option<(u16, u16, i32)> {
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.map_calls += 1;
        }
    });

    if projection == vision::MapRevealProjection::Rejected {
        return None;
    }

    let notification_viewer = notification_viewer.filter(|viewer| viewers.contains(viewer));
    let network = session.execution_topology().is_lockstep();
    let local_origin = config.area_origin(cell, radius, z);

    let mut cells = fog.take_reveal_cells();
    config.extend_area_cells(
        &mut cells,
        cell,
        radius,
        z,
        line_of_sight.and_then(|heights| heights.cell_levels(terrain)),
        (fog.width(), fog.height()),
    );
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.walks.push(cells.clone());
        }
    });
    for &viewer in viewers {
        let notify_view = reveal_notifies_viewer(session, &*houses, viewer, notification_viewer);
        if projection == vision::MapRevealProjection::Source
            && !session.game_options().fog_of_war
            && !notify_view
        {

            let native_cells = context
                .terrain()
                .or(terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.reveal_source_map_cells(viewer, &cells, final_pass, native_cells.as_ref());
            continue;
        }
        for &cell in &cells {
            apply_reveal_map_cell(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                viewer,
                cell,
                final_pass,
                projection,
                notify_view,
                context.reborrow(),
            );
        }
    }
    fog.restore_reveal_cells(cells);

    local_origin.filter(|_| (network && !viewers.is_empty()) || notification_viewer.is_some())
}

pub(crate) fn reveal_notifies_viewer(
    session: &ScenarioSession,
    houses: &Houses,
    viewer: InternedId,
    notification_viewer: Option<InternedId>,
) -> bool {
    if session.execution_topology().is_lockstep() {
        houses.get(&viewer).is_some_and(|house| house.is_human())
    } else {
        notification_viewer == Some(viewer)
    }
}

pub(crate) fn apply_reveal_map_cell(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewer: InternedId,
    cell: (u16, u16),
    final_pass: bool,
    projection: vision::MapRevealProjection,
    notify_view: bool,
    mut context: UninitContext<'_>,
) {
    {
        let native_cells = context
            .terrain()
            .or(terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        fog.clear_pending_fog(viewer, cell, native_cells.as_ref());
    }
    if projection == vision::MapRevealProjection::FogProtect {
        let admitted = {
            let native_cells = context
                .terrain()
                .or(terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.admits_fog_reveal(viewer, cell, native_cells.as_ref())
        };
        if admitted {
            reveal_fog_map_cell(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                viewer,
                cell,
                notify_view,
                context,
            );
        }
        return;
    }
    let notify = {
        let native_cells = context
            .terrain()
            .or(terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        if matches!(
            projection,
            vision::MapRevealProjection::UncachedConditional | vision::MapRevealProjection::Fire
        ) && fog.map_cell_fully_known(viewer, cell, native_cells.as_ref())
        {
            return;
        }
        fog.reveal_map_cell(viewer, cell, final_pass, native_cells.as_ref(), projection)
    };
    if let Some(notify) = notify {
        if notify_view {
            notify_cell_change(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                notify.cell,
                viewer,
                notify.fresh,
                context.reborrow(),
            );
        }
        if notify.clean_fog {
            clean_fog(
                occupancy,
                &*entities,
                session,
                &mut *fog,
                terrain,
                viewer,
                notify.cell,
                context,
            );
        }
    }
}

pub(crate) fn notify_cell_change(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    cell: (u16, u16),
    viewer: crate::sim::intern::InternedId,
    fresh: bool,
    context: UninitContext<'_>,
) {

    fog.note_shared_write();
    #[cfg(test)]
    {
        let receiver = FIRST_CELL_RECEIVER.with_borrow_mut(Option::take);
        if let Some(receiver) = receiver {
            receiver(&mut *entities, &mut *fog);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.notifications.push((cell, fresh));
        }
    });
    for rung in 0..7i16 {
        let diagonal = (
            (cell.0 as i16).wrapping_add(rung),
            (cell.1 as i16).wrapping_add(rung),
        );
        let candidate = {
            let Some(terrain) = context.terrain().or(resolved_terrain) else {
                continue;
            };
            let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let identity = query.lookup(diagonal);
            let level = i16::from(query.ground_fields(identity).0 as i8);
            if level < 2 * rung - 1 || level > 2 * rung + 1 {
                continue;
            }
            let coord = query.coord(identity);
            (coord.0 as u16, coord.1 as u16)
        };
        if fresh {
            dirty_cells.mark_radar([candidate]);
        }
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.discovery_queries.insert(candidate);
            }
        });
        if let Some(id) = nearest_cell_object(
            occupancy,
            &*entities,
            candidate,
            crate::sim::movement::locomotor::MovementLayer::Ground,
            None,
        ) {
            leave_techno_discovery(
                object_placement_scope_depth,
                entities,
                discovery_follow_ups,
                interner,
                session,
                houses,
                power_states,
                triggers,
                id,
                viewer,
                context.rules(),
                0,
            );
        }
    }
}

impl Simulation {

    pub fn reveal_entire_map(
        &mut self,
        house: Option<crate::sim::intern::InternedId>,
        context: UninitContext<'_>,
    ) {
        reveal_entire_map(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            self.resolved_terrain.as_ref(),
            &mut self.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            house,
            context,
        )
    }
}

pub fn reveal_entire_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    house: Option<crate::sim::intern::InternedId>,
    mut context: UninitContext<'_>,
) {
    if let Some(state) = house.and_then(|house| houses.get_mut(&house)) {
        state.mark_map_clear();
    }
    if session.execution_topology().is_lockstep() {

        let viewers: Vec<_> = houses
            .order()
            .iter()
            .copied()
            .filter(|viewer| {
                house.is_none_or(|house| house == *viewer)
                    && houses.get(viewer).is_some_and(|state| state.is_human())
            })
            .collect();
        for viewer in viewers {
            if fog.admit_whole_map_reveal(viewer) {
                reveal_allocated_map_cells(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    occupancy,
                    entities,
                    discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    houses,
                    terrain,
                    native_allocated_cell_cursor_slot,
                    dirty_cells,
                    power_states,
                    triggers,
                    false,
                    Some(viewer),
                    context.reborrow(),
                );
            }
        }
    } else {
        let Some(player) = session.current_house() else {
            return;
        };
        if house.is_some_and(|house| house != player) || !fog.admit_whole_map_reveal(player) {
            return;
        }
        reveal_allocated_map_cells(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            false,
            None,
            context,
        );
    }
}

impl Simulation {

    pub(crate) fn trigger_reveal_entire_map(&mut self, context: UninitContext<'_>) -> bool {
        trigger_reveal_entire_map(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.houses,
            self.resolved_terrain.as_ref(),
            &mut self.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            context,
        )
    }
}

pub(crate) fn trigger_reveal_entire_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) -> bool {
    let network = session.execution_topology().is_lockstep();
    let viewers = represented_player_maps(session, &*houses);
    if viewers.is_empty()
        || viewers
            .iter()
            .all(|&viewer| fog.whole_map_revealed_for_owner(viewer))
    {
        return false;
    }
    if context.terrain().or(terrain).is_none()
        || map_size_diamond(playfield_bounds, playfield_size_height).is_none()
    {
        return false;
    }
    for viewer in viewers {
        if fog.admit_whole_map_reveal(viewer) {
            reveal_allocated_map_cells(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                native_allocated_cell_cursor_slot,
                dirty_cells,
                power_states,
                triggers,
                true,
                network.then_some(viewer),
                context.reborrow(),
            );
        }
    }
    true
}

fn reveal_allocated_map_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    forced: bool,
    represented_viewer: Option<InternedId>,
    mut context: UninitContext<'_>,
) {
    let mut cells = allocated_map_cells(
        playfield_bounds,
        playfield_size_height,
        &*fog,
        terrain,
        native_allocated_cell_cursor_slot,
        &context,
    );
    while let Some(cell) = next_allocated_map_cell_of(
        playfield_bounds,
        playfield_size_height,
        terrain,
        native_allocated_cell_cursor_slot,
        &mut cells,
        &context,
    ) {
        reveal_allocated_map_cell(
            object_placement_scope_depth,
            occupancy,
            &mut *entities,
            &mut *discovery_follow_ups,
            interner,
            session,
            &mut *fog,
            &mut *houses,
            terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            cell,
            forced,
            represented_viewer,
            context.reborrow(),
        );
    }
}

pub(crate) fn allocated_map_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    fog: &FogState,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    context: &UninitContext<'_>,
) -> AllocatedMapCells {
    if reset_allocated_map_cell_cursor(
        playfield_bounds,
        playfield_size_height,
        &mut *native_allocated_cell_cursor_slot,
    ) {
        return AllocatedMapCells::Native;
    }
    let cells: Vec<(u16, u16)> = match context.terrain().or(resolved_terrain) {
        Some(terrain) => terrain.iter().map(|cell| (cell.rx, cell.ry)).collect(),
        None => fog.rectangular_cells(),
    };
    AllocatedMapCells::Listed(cells.into_iter())
}

pub(crate) fn next_allocated_map_cell_of(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    walk: &mut AllocatedMapCells,
    context: &UninitContext<'_>,
) -> Option<(u16, u16)> {
    match walk {
        AllocatedMapCells::Native => next_allocated_map_cell(
            playfield_bounds,
            playfield_size_height,
            terrain,
            &mut *native_allocated_cell_cursor_slot,
            context,
        ),
        AllocatedMapCells::Listed(cells) => cells.next(),
    }
}

pub(crate) enum AllocatedMapCells {

    Native,

    Listed(std::vec::IntoIter<(u16, u16)>),
}

pub(super) fn reset_allocated_map_cell_cursor(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
) -> bool {
    let Some((width, _)) = map_size_diamond(playfield_bounds, playfield_size_height) else {
        return false;
    };
    *native_allocated_cell_cursor_slot =
        Some(crate::map::resolved_terrain::NativeAllocatedCellCursor::reset(width));
    true
}

pub(super) fn next_allocated_map_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    context: &UninitContext<'_>,
) -> Option<(u16, u16)> {
    let (width, _) = map_size_diamond(playfield_bounds, playfield_size_height)?;
    let terrain = context.terrain().or(resolved_terrain)?;
    let identity = native_allocated_cell_cursor_slot
        .as_mut()?
        .next_in_terrain(terrain, width)?;
    let coord = terrain.native_cell_coord(identity);
    Some((coord.0 as u16, coord.1 as u16))
}

fn reveal_allocated_map_cell(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    cell: (u16, u16),
    forced: bool,
    represented_viewer: Option<InternedId>,
    mut context: UninitContext<'_>,
) {

    let Some(player) = represented_viewer.or_else(|| session.current_house()) else {
        return;
    };
    let notify = {
        let cells = context
            .terrain()
            .or(terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        if forced {
            fog.reveal_forced_map_cell(player, cell, cells.as_ref())
        } else {
            fog.reveal_cell(player, cell, cells.as_ref())
        }
    };
    if let Some(notify) = notify {
        notify_cell_change(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            notify.cell,
            player,
            notify.fresh,
            context.reborrow(),
        );
        if notify.clean_fog {
            clean_fog(
                occupancy,
                &*entities,
                session,
                &mut *fog,
                terrain,
                player,
                notify.cell,
                context,
            );
        }
    }
}

impl Simulation {

    pub(crate) fn reveal_map_for_owner(
        &mut self,
        owner: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) {
        reveal_map_for_owner(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            rules,
        )
    }
}

pub(crate) fn reveal_map_for_owner(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    transition_house_map(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        native_allocated_cell_cursor_slot,
        dirty_cells,
        power_states,
        triggers,
        owner,
        vision::MapTransition::Reveal,
        rules,
    );
}

impl Simulation {

    pub(crate) fn reset_shroud_for_owner(
        &mut self,
        owner: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) {
        reset_shroud_for_owner(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            rules,
        )
    }
}

pub(crate) fn reset_shroud_for_owner(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    transition_house_map(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        native_allocated_cell_cursor_slot,
        dirty_cells,
        power_states,
        triggers,
        owner,
        vision::MapTransition::ResetShroud,
        rules,
    );
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_explored_for_test(
        &mut self,
        owner: crate::sim::intern::InternedId,
        explored: bool,
        rules: &RuleSet,
    ) {
        set_map_explored_for_test(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            explored,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_map_explored_for_test(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    explored: bool,
    rules: &RuleSet,
) {
    if explored {
        reveal_map_for_owner(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            owner,
            rules,
        );
    } else {
        reset_shroud_for_owner(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            owner,
            rules,
        );
    }
}

impl Simulation {

    pub(crate) fn trigger_reshroud_map(
        &mut self,
        incoming: Option<crate::sim::intern::InternedId>,
        rules: &RuleSet,
    ) {
        trigger_reshroud_map(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            incoming,
            rules,
        )
    }
}

pub(crate) fn trigger_reshroud_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    incoming: Option<crate::sim::intern::InternedId>,
    rules: &RuleSet,
) {
    if let Some(owner) = incoming.and_then(|owner| houses.get_mut(&owner)) {
        owner.mark_map_shrouded();
    }
    for player in represented_player_maps(session, &*houses) {
        if incoming.is_none_or(|owner| owner == player) {
            transition_house_map(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                session,
                fog,
                alliances,
                houses,
                reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                native_allocated_cell_cursor_slot,
                dirty_cells,
                power_states,
                triggers,
                player,
                vision::MapTransition::Reshroud,
                rules,
            );
        }
    }
}

impl Simulation {

    pub(crate) fn reset_shroud_keeping_counters(&mut self, context: UninitContext<'_>) {
        reset_shroud_keeping_counters(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.display,
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &mut self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            context,
        )
    }
}

pub(crate) fn reset_shroud_keeping_counters(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) {
    let viewers = represented_player_maps(session, &*houses);
    let mut cells = Vec::new();
    let mut walk = allocated_map_cells(
        playfield_bounds,
        playfield_size_height,
        &*fog,
        resolved_terrain.as_ref(),
        native_allocated_cell_cursor_slot,
        &context,
    );
    while let Some(cell) = next_allocated_map_cell_of(
        playfield_bounds,
        playfield_size_height,
        resolved_terrain.as_ref(),
        native_allocated_cell_cursor_slot,
        &mut walk,
        &context,
    ) {
        cells.push(cell);
    }
    for &viewer in &viewers {
        fog.store_cleared_map(viewer, cells.clone());
    }
    if session.execution_topology().is_lockstep() {
        for &viewer in &viewers {
            refresh_techno_shroud(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                display,
                occupancy,
                &mut *entities,
                &mut *discovery_follow_ups,
                interner,
                session,
                &mut *fog,
                alliances,
                &mut *houses,
                &mut *reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                &mut *dirty_cells,
                &mut *power_states,
                triggers,
                false,
                false,
                Some(viewer),
                context.reborrow(),
            );
        }
    } else {
        refresh_techno_shroud(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            display,
            occupancy,
            &mut *entities,
            &mut *discovery_follow_ups,
            interner,
            session,
            &mut *fog,
            alliances,
            &mut *houses,
            &mut *reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            false,
            false,
            None,
            context,
        );
    }
    for viewer in viewers {
        fog.invalidate_whole_map_reveal_for_owner(viewer);
    }
}

pub(super) fn tick_shroud_growth(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    context: UninitContext<'_>,
) {
    let rules = &context.rules().general;
    let rate = f64::from_bits(rules.shroud_rate.bits());
    if !rules.shroud_grow
        || rate == 0.0
        || rate.is_nan()
        || !session.poll_shroud_growth(rules.shroud_growth_interval_frames())
    {
        return;
    }
    grow_shroud(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        display,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        &*session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
    );
}

pub(crate) fn grow_shroud(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) {
    let viewers = represented_player_maps(session, &*houses);
    if let Some(size) = map_size_diamond(playfield_bounds, playfield_size_height) {
        let cells = context
            .terrain()
            .or(resolved_terrain.as_ref())
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        for &viewer in &viewers {
            fog.grow_shroud(viewer, size, cells.as_ref());
        }
    }
    if session.execution_topology().is_lockstep() {
        for viewer in viewers {
            refresh_techno_shroud(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                display,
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
                resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                false,
                false,
                Some(viewer),
                context.reborrow(),
            );
        }
    } else {
        refresh_techno_shroud(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            display,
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
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            false,
            false,
            None,
            context,
        );
    }
}

fn refresh_techno_shroud(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    skip_buildings: bool,
    reveal_fog: bool,
    only_viewer: Option<crate::sim::intern::InternedId>,
    mut context: UninitContext<'_>,
) {
    let rules = context.rules();
    let mut ordinal = 0;
    while let Some(id) = display
        .members(super::display_layers::DisplayLayer::GROUND)
        .get(ordinal)
        .copied()
    {
        let arguments = entities.get(id).and_then(|entity| {
            let building = entity.category() == EntityCategory::Structure;
            if skip_buildings && building {
                return None;
            }

            let human = only_viewer.map_or_else(
                || house_is_human_player(session, &*houses, entity.owner()),
                |viewer| {
                    super::ControlProjection::for_native_view(session, &*houses)
                        .native_player_on(entity.owner(), Some(viewer))
                },
            );
            if human {

                let discovered = only_viewer.map_or_else(
                    || entity.seldom.discovery.discovered_by_current_house(),
                    |viewer| {
                        if session.execution_topology().is_lockstep() {
                            techno_discovered_by_viewer(&*entities, session, &*houses, id, viewer)
                        } else {
                            fog.sight_is_latched(id, viewer)
                        }
                    },
                );
                discovered.then_some((false, reveal_fog))
            } else if building
                && rules.general.ally_reveal
                && only_viewer
                    .or(session.current_house())
                    .is_some_and(|viewer| alliances.is_allied(interner, entity.owner(), viewer))
            {
                Some((reveal_fog, false))
            } else {
                None
            }
        });
        if let Some((incremental, skip_reveal)) = arguments {
            reveal_uncached_object_sight(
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
                resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                id,
                incremental,
                skip_reveal,
                only_viewer,
                context.reborrow(),
            );
        }
        ordinal += 1;
    }

}

pub(super) fn tick_fog_regrowth(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    anims: &AnimStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &mut ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) {
    let rate = f64::from_bits(context.rules().general.fog_rate.bits());
    if !session.game_options().fog_of_war
        || rate == 0.0
        || rate.is_nan()
        || !session.poll_fog_regrowth(context.rules().general.fog_regrowth_interval_frames())
    {
        return;
    }

    for &viewer in fog_viewers(&*session, &*houses, &*reveal_viewers).iter() {
        let mut walk = allocated_map_cells(
            playfield_bounds,
            playfield_size_height,
            &*fog,
            resolved_terrain.as_ref(),
            native_allocated_cell_cursor_slot,
            &context,
        );
        while let Some(cell) = next_allocated_map_cell_of(
            playfield_bounds,
            playfield_size_height,
            resolved_terrain.as_ref(),
            native_allocated_cell_cursor_slot,
            &mut walk,
            &context,
        ) {
            let cells = context
                .terrain()
                .or(resolved_terrain.as_ref())
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.mark_pending_fog(viewer, cell, cells.as_ref());
        }
        refresh_techno_shroud(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            display,
            occupancy,
            &mut *entities,
            &mut *discovery_follow_ups,
            interner,
            &*session,
            &mut *fog,
            alliances,
            &mut *houses,
            &mut *reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            &mut *dirty_cells,
            &mut *power_states,
            triggers,
            false,
            true,
            Some(viewer),
            context.reborrow(),
        );
        let mut walk = allocated_map_cells(
            playfield_bounds,
            playfield_size_height,
            &*fog,
            resolved_terrain.as_ref(),
            native_allocated_cell_cursor_slot,
            &context,
        );
        while let Some(cell) = next_allocated_map_cell_of(
            playfield_bounds,
            playfield_size_height,
            resolved_terrain.as_ref(),
            native_allocated_cell_cursor_slot,
            &mut walk,
            &context,
        ) {
            let pending = {
                let cells = context
                    .terrain()
                    .or(resolved_terrain.as_ref())
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                fog.take_pending_fog(viewer, cell, cells.as_ref())
            };
            if pending {
                regrow_fog_at_cell(
                    playfield_bounds,
                    playfield_size_height,
                    occupancy,
                    &mut *entities,
                    anims,
                    interner,
                    type_tech_levels,
                    terrain_objects,
                    &*session,
                    &mut *fog,
                    &mut *lifecycle_outputs,
                    resolved_terrain.as_ref(),
                    viewer,
                    cell,
                    context.reborrow(),
                );
            }
        }
    }
}

pub(crate) fn fog_viewers(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
) -> std::sync::Arc<[crate::sim::intern::InternedId]> {
    let Some(clients) = reveal_viewers.pass_clients() else {
        return read_fog_viewers(session, houses).into();
    };
    debug_assert!(
        !crate::sim::touch_log::live_read_check_enabled()
            || *clients == *read_fog_viewers(session, houses),
        "the client maps changed during the object pass"
    );
    clients
}

fn read_fog_viewers(
    session: &ScenarioSession,
    houses: &Houses,
) -> Vec<crate::sim::intern::InternedId> {
    if session.execution_topology().is_lockstep() {
        return represented_player_maps(session, houses);
    }
    let current = session.current_house();
    let mut viewers: Vec<_> = houses
        .order()
        .iter()
        .copied()
        .filter(|house| Some(*house) == current || owner_is_human(session, houses, *house))
        .collect();
    if let Some(current) = current
        && !viewers.contains(&current)
    {
        viewers.push(current);
    }
    viewers
}

pub(crate) fn human_player_client_set(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    house: InternedId,
) -> HumanPlayerClients {
    let control = super::ControlProjection::for_native_view(session, houses);
    if control.uses_player_pointer() {
        if owner_is_human(session, houses, house) {
            HumanPlayerClients::Own(house)
        } else {
            HumanPlayerClients::None
        }
    } else if control.native_player_on(house, None) {
        HumanPlayerClients::All(fog_viewers(session, houses, reveal_viewers))
    } else {
        HumanPlayerClients::None
    }
}

fn fog_clients_current_first(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
) -> Vec<crate::sim::intern::InternedId> {
    if session.execution_topology().is_lockstep() {
        return represented_player_maps(session, houses);
    }
    let mut clients = fog_viewers(session, houses, reveal_viewers).to_vec();
    if let Some(current) = session.current_house() {
        clients.retain(|&viewer| viewer != current);
        clients.insert(0, current);
    }
    clients
}

fn any_fog_client(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    mut admits: impl FnMut(&InternedId) -> bool,
) -> bool {
    if session.execution_topology().is_lockstep() {
        return each_represented_player_map(session, houses).any(|house| admits(&house));
    }
    session.current_house().iter().any(&mut admits)
        || fog_viewers(session, houses, reveal_viewers)
            .iter()
            .any(admits)
}

fn regrow_fog_at_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    viewer: crate::sim::intern::InternedId,
    cell: (u16, u16),
    mut context: UninitContext<'_>,
) {
    let in_bounds = |cell: (u16, u16)| {
        map_size_diamond(playfield_bounds, playfield_size_height).map_or(
            cell.0 < fog.width() && cell.1 < fog.height(),
            |(w, h)| {
                crate::map::playfield::size_diamond_contains(w, h, (cell.0 as i16, cell.1 as i16))
            },
        )
    };
    if !in_bounds(cell) {
        return;
    }
    let terrain = context.terrain();
    let begin = |fog: &mut FogState, resolved_terrain: Option<&ResolvedTerrainGrid>, cell| {
        let cells = terrain
            .or(resolved_terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        fog.begin_fog_regrowth_cell(viewer, cell, cells.as_ref())
    };
    let mut stack = vec![(cell, 0usize, begin(fog, resolved_terrain, cell))];
    while let Some((current, ordinal, _)) = stack.last_mut() {
        if *ordinal == 8 {
            let (current, _, was_known) = stack.pop().unwrap();
            if was_known {
                fog_cell(
                    playfield_bounds,
                    playfield_size_height,
                    occupancy,
                    entities,
                    anims,
                    interner,
                    type_tech_levels,
                    terrain_objects,
                    session,
                    fog,
                    lifecycle_outputs,
                    resolved_terrain,
                    viewer,
                    current,
                    context.reborrow(),
                );
            }
            continue;
        }
        let (dx, dy) = crate::map::resolved_terrain::ROW_NEIGHBORS[*ordinal];
        *ordinal += 1;
        let next = (
            (current.0 as i16).wrapping_add(dx) as u16,
            (current.1 as i16).wrapping_add(dy) as u16,
        );
        let recurse = {
            let cells = context
                .terrain()
                .or(resolved_terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.refresh_regrown_fog_neighbor(viewer, next, cells.as_ref())
        };
        let in_bounds = map_size_diamond(playfield_bounds, playfield_size_height).map_or(
            next.0 < fog.width() && next.1 < fog.height(),
            |(w, h)| {
                crate::map::playfield::size_diamond_contains(w, h, (next.0 as i16, next.1 as i16))
            },
        );
        if recurse && in_bounds {
            stack.push((next, 0, begin(fog, resolved_terrain, next)));
        }
    }
}

impl Simulation {

    pub(crate) fn initialize_fog_of_war(&mut self, context: UninitContext<'_>) {
        initialize_fog_of_war(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &mut self.fog,
            &mut self.lifecycle_outputs,
            &self.houses,
            &self.reveal_viewers,
            self.resolved_terrain.as_ref(),
            &mut self.native_allocated_cell_cursor,
            context,
        )
    }
}

pub(crate) fn initialize_fog_of_war(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    terrain: Option<&ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    mut context: UninitContext<'_>,
) {
    if !session.game_options().fog_of_war {
        return;
    }
    for &viewer in fog_viewers(session, houses, reveal_viewers).iter() {
        let mut walk = allocated_map_cells(
            playfield_bounds,
            playfield_size_height,
            &*fog,
            terrain,
            native_allocated_cell_cursor_slot,
            &context,
        );
        while let Some(cell) = next_allocated_map_cell_of(
            playfield_bounds,
            playfield_size_height,
            terrain,
            native_allocated_cell_cursor_slot,
            &mut walk,
            &context,
        ) {
            let initialized = {
                let cells = context
                    .terrain()
                    .or(terrain)
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                fog.fog_cell_initialized(viewer, cell, cells.as_ref())
            };
            if !initialized {
                fog_cell(
                    playfield_bounds,
                    playfield_size_height,
                    occupancy,
                    &mut *entities,
                    anims,
                    interner,
                    type_tech_levels,
                    terrain_objects,
                    session,
                    &mut *fog,
                    &mut *lifecycle_outputs,
                    terrain,
                    viewer,
                    cell,
                    context.reborrow(),
                );
            }
        }
    }
}

fn reveal_fog_map_cell(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewer: crate::sim::intern::InternedId,
    cell: (u16, u16),
    notify_viewer: bool,
    mut context: UninitContext<'_>,
) {
    let notify = {
        let cells = context
            .terrain()
            .or(terrain)
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        fog.begin_fog_reveal(viewer, cell, cells.as_ref())
    };
    for (dx, dy) in crate::map::resolved_terrain::ROW_NEIGHBORS {
        let next = (
            (cell.0 as i16).wrapping_add(dx) as u16,
            (cell.1 as i16).wrapping_add(dy) as u16,
        );
        let recurse = {
            let cells = context
                .terrain()
                .or(terrain)
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            fog.propagate_map_cell_edge(viewer, next, true, cells.as_ref())
        };
        if recurse {
            reveal_fog_map_cell(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                viewer,
                next,
                notify_viewer,
                context.reborrow(),
            );
        }
    }
    if let Some(notify) = notify {
        if notify_viewer {
            notify_cell_change(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                notify.cell,
                viewer,
                notify.fresh,
                context.reborrow(),
            );
        }
        if notify.clean_fog {
            clean_fog(
                occupancy,
                &*entities,
                session,
                &mut *fog,
                terrain,
                viewer,
                notify.cell,
                context,
            );
        }
    }
}

fn transition_house_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    transition: vision::MapTransition,
    rules: &RuleSet,
) {
    let reset = transition != vision::MapTransition::Reveal;

    if transition != vision::MapTransition::Reshroud
        && let Some(house) = houses.get_mut(&owner)
    {
        if reset {
            house.mark_map_shrouded();
        } else {
            house.mark_map_clear();
        }
    }
    if !fog_viewers(session, &*houses, reveal_viewers).contains(&owner)
        || !fog.begin_map_transition(owner, transition)
    {
        return;
    }
    let mut context = UninitContext::new(rules);

    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context.reborrow(),
        true,
        Some(&[owner]),
        false,
    );

    let cells = if reset_allocated_map_cell_cursor(
        playfield_bounds,
        playfield_size_height,
        &mut *native_allocated_cell_cursor_slot,
    ) {
        let mut cells = Vec::new();
        while let Some(cell) = next_allocated_map_cell(
            playfield_bounds,
            playfield_size_height,
            resolved_terrain.as_ref(),
            &mut *native_allocated_cell_cursor_slot,
            &context,
        ) {
            cells.push(cell);
        }
        cells
    } else {
        resolved_terrain.as_ref().map_or_else(
            || fog.rectangular_cells(),
            |terrain| terrain.iter().map(|cell| (cell.rx, cell.ry)).collect(),
        )
    };
    fog.store_map_transition(owner, cells, transition);
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
        false,
        Some(&[owner]),
        false,
    );
    if reset {

        fog.invalidate_whole_map_reveal_for_owner(owner);
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn transition_whole_map_with_gap_reentry(
        &mut self,
        owner: crate::sim::intern::InternedId,
        cells: Vec<(u16, u16)>,
        transition: vision::MapTransition,
        _old_spy_sat_active: bool,
        sources: &std::collections::BTreeMap<u64, Option<vision::SightAdmission>>,
        gap_reentry: Option<&[vision::GapGeneratorSource]>,
        alternates: &std::collections::BTreeMap<u64, vision::SightAdmission>,
        config: &vision::VisionConfig,
        context: UninitContext<'_>,
    ) {
        transition_whole_map_with_gap_reentry(
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.path_grid,
            self.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            owner,
            cells,
            transition,
            _old_spy_sat_active,
            sources,
            gap_reentry,
            alternates,
            config,
            context,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn transition_whole_map_with_gap_reentry(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    cells: Vec<(u16, u16)>,
    transition: vision::MapTransition,
    _old_spy_sat_active: bool,
    sources: &std::collections::BTreeMap<u64, Option<vision::SightAdmission>>,
    gap_reentry: Option<&[vision::GapGeneratorSource]>,
    alternates: &std::collections::BTreeMap<u64, vision::SightAdmission>,
    config: &vision::VisionConfig,
    mut context: UninitContext<'_>,
) {
    assert!(entities.is_empty(), "footprint-only map fixture");
    let Some(plan) =
        fog.prepare_map_transition(owner, transition, sources, gap_reentry, alternates)
    else {
        return;
    };
    for &id in &plan.ids {
        if plan.held.contains(&id) {
            release_object_sight_event(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                alliances,
                houses,
                path_grid_slot,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                id,
                &[owner],
                config,
                context.reborrow(),
                session.current_house(),
            );
        }
        for &gap in plan.gaps.get(&id).into_iter().flatten() {
            fog.remove_map_transition_gap(owner, gap, _old_spy_sat_active);
        }
    }
    fog.store_map_transition(owner, cells, transition);
    for id in plan.ids {
        if plan.held.contains(&id)
            && let Some(Some(source)) = sources.get(&id)
        {
            fog.retain_sight_admission(id, owner, source.clone(), false);
            let heights = sight_height_grid(&*fog, path_grid_slot, terrain, config);
            walk_source_sight(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                owner,
                source,
                false,
                config,
                Some(&heights),
                context.reborrow(),
                session.current_house(),
            );
        }
        if let Some(source) = alternates.get(&id) {
            if !fog.holds_alternate_sight(id, owner) {
                fog.retain_sight_admission(id, owner, source.clone(), true);
            }
            let heights = sight_height_grid(&*fog, path_grid_slot, terrain, config);
            walk_source_sight(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                owner,
                source,
                false,
                config,
                Some(&heights),
                context.reborrow(),
                session.current_house(),
            );
        }
        for &gap in plan.reentry.get(&id).into_iter().flatten() {
            fog.reenter_map_transition_gap(owner, gap);
        }
    }
    if transition != vision::MapTransition::Reveal {
        fog.invalidate_whole_map_reveal_for_owner(owner);
    }
}

impl Simulation {

    fn in_ally_bracket_walk(entity: &crate::sim::game_entity::GameEntity) -> bool {
        !entity.lifecycle.in_limbo() && !entity.death.is_dying()
    }
}

impl Simulation {
    #[cfg(test)]
    pub(super) fn refresh_high_flying_sight_before_process(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        refresh_high_flying_sight_before_process(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &mut self.reveal_viewers,
            &self.path_grid,
            &self.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            rules,
            effects,
        )
    }
}

pub(super) fn refresh_high_flying_sight_before_process(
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
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let frame = session.binary_frame();
    let Some(entity) = entities.get(stable_id) else {
        return;
    };
    if entity.death.is_dying()
        || entity.lifecycle.in_limbo()
        || !matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        )
        || !crate::sim::movement::motion_query::is_moving_now(
            entity,
            crate::sim::movement::SpeedRules::new(rules, interner, &*houses),
            frame,
        )
    {
        return;
    }
    let high = crate::sim::movement::air_movement::is_high_flying(
        entity,
        resolved_terrain.as_ref(),
        Some((rules, interner)),
    );
    if !high {
        return;
    }

    let clients = fog_viewers(session, &*houses, &*reveal_viewers);
    let viewers = reveal_viewers.allied(alliances.as_map(), entity.owner(), interner, &clients);
    let due: Vec<_> = viewers
        .iter()
        .copied()
        .filter(|&viewer| {
            entity
                .seldom
                .sight_refresh_timers
                .timer(viewer)
                .expired(frame as i32)
        })
        .collect();
    if due.is_empty() {
        return;
    }
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);

    let mut context = UninitContext::new(rules).with_effects(effects);
    release_object_sight_event(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        path_grid_slot,
        resolved_terrain.as_ref(),
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        &due,
        &config,
        context.reborrow(),
        session.current_house(),
    );
    let heights = sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
    update_object_sight_for_viewers(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        resolved_terrain.as_ref(),
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        0,
        &due,
        &config,
        Some(&heights),
        context.reborrow(),
    );
    for viewer in due {
        let Some(entity) = entities.get(stable_id) else {
            break;
        };
        let terrain = context.terrain().or(resolved_terrain.as_ref());

        let height = crate::sim::movement::air_movement::current_fly_height(entity, terrain);
        let radius = fog
            .source_sight(stable_id, viewer)
            .map_or(0, |source| source.radius);
        let inner = if height == entity.seldom.sight_refresh_timers.last_height(viewer) {
            radius.wrapping_sub(3)
        } else {
            0
        };
        let origin = (
            entity.position.rx(),
            entity.position.ry(),
            crate::sim::movement::ground_pose::object_world_z_leptons(entity, terrain),
        );
        crate::sim::world::Simulation::refresh_sight_border_range(
            &mut *fog,
            resolved_terrain,
            viewer,
            origin,
            radius.wrapping_add(3),
            inner,
            context.reborrow(),
        );
        let Some(entity) = entities.get(stable_id) else {
            break;
        };

        let height = crate::sim::movement::air_movement::current_fly_height(
            entity,
            context.terrain().or(resolved_terrain.as_ref()),
        );
        let now = session.binary_frame();
        let clocks = &mut entities
            .get_mut(stable_id)
            .unwrap()
            .seldom
            .sight_refresh_timers;
        clocks.set_last_height(viewer, height);
        clocks.reload(viewer, now);
    }
}

struct RankSet {
    words: Vec<u64>,

    first: usize,
}

impl RankSet {
    fn new(len: u32) -> Self {
        Self {
            words: vec![0; (len as usize).div_ceil(64)],
            first: 0,
        }
    }

    fn insert(&mut self, rank: u32) {
        let word = rank as usize / 64;
        self.words[word] |= 1 << (rank % 64);
        self.first = self.first.min(word);
    }

    fn fill(&mut self, len: u32) {
        self.words.fill(u64::MAX);
        if let Some(last) = self.words.last_mut()
            && len % 64 != 0
        {
            *last = (1 << (len % 64)) - 1;
        }
        self.first = 0;
    }

    fn add_listed(
        &mut self,
        order: &AllocatedCellOrder,
        listed: &vision::ListedEdgeCells,
        refresh: bool,
        from: u32,
    ) {
        let mut add = |cell: (i32, i32)| {
            if let Some(rank) = order.rank(cell).filter(|&rank| rank >= from) {
                self.insert(rank);
            }
        };
        for &(x, y) in &listed.cells {
            let (x, y) = (i32::from(x), i32::from(y));
            add((x, y));
            if refresh {
                for (dx, dy) in ROW_NEIGHBORS {
                    add((x + i32::from(dx), y + i32::from(dy)));
                }
            }
        }
        if refresh && listed.beside_dummy {
            for &(rank, _) in order.missing_neighbors_through(u32::MAX) {
                if rank >= from {
                    self.insert(rank);
                }
            }
        }
    }

    fn pop(&mut self) -> Option<u32> {
        while let Some(word) = self.words.get_mut(self.first) {
            if *word == 0 {
                self.first += 1;
                continue;
            }
            let bit = word.trailing_zeros();
            *word &= *word - 1;
            return Some(self.first as u32 * 64 + bit);
        }
        None
    }

    fn drain(&mut self) -> impl Iterator<Item = u32> + '_ {
        std::iter::from_fn(|| self.pop())
    }
}
