pub(crate) mod native_path_entry;
mod precheck_retry;

use super::{BlockerNeighborCounts, MoverSearchFacts, RouteProgress, SearchMarkerOverlay};

use super::zone_hierarchy::{
    ZoneHierarchy, ZoneLevelGraph, ZonePrecheckExclusions, ZonePrecheckOutcome, ZonePrecheckResult,
    ZonePrecheckThreat, zone_precheck_flat,
};
use super::zone_map::{ZoneGrid, ZoneId};
use super::{HierarchyGate, LayeredPathStep, PathGrid, find_layered_path_marker};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::tube_facts::TubeSource;
use crate::rules::locomotor_type::MovementZone;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::movement::locomotor::MovementLayer;
use crate::util::native_x87::NativeF64Bits;
use native_path_entry::{NativePathEntry, prepare_native_path_entry};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSearchFailure {

    CellEntryUnavailable(String),

    NativeEntryRejected,

    MissingHierarchyCell,

    CompatibilityZoneRejected,

    CellSearchExhausted,

    Stopped,
}

fn can_use_reduced_zone_precheck(movement_zone: Option<MovementZone>) -> bool {
    movement_zone != Some(MovementZone::Invalid)
}

fn can_reach_same_or_zoned(
    zg: &ZoneGrid,
    mz: MovementZone,
    from: (u16, u16),
    from_layer: MovementLayer,
    to: (u16, u16),
    to_layer: MovementLayer,
) -> bool {
    from == to || zg.can_reach(mz, from, from_layer, to, to_layer)
}

fn can_reach_through_explicit_tube(
    zg: &ZoneGrid,
    mz: MovementZone,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    resolved_terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    terrain.tube_facts().iter().any(|tube| {
        tube.source == TubeSource::ExplicitMap
            && tube.path_len() > 0
            && tube.exit != (0, 0)
            && can_reach_same_or_zoned(
                zg,
                mz,
                start,
                start_layer,
                tube.entry,
                MovementLayer::Ground,
            )
            && can_reach_same_or_zoned(
                zg,
                mz,
                tube.exit,
                MovementLayer::Ground,
                goal,
                MovementLayer::Ground,
            )
    })
}

struct HierarchyCorridor<'a> {
    level0_zones: &'a ZoneLevelGraph,
    blocker_neighbor_counts: &'a BlockerNeighborCounts,

    routes: ZonePrecheckResult,

    progress: RouteProgress,
}

impl HierarchyCorridor<'_> {

    fn gate(&mut self) -> (HierarchyGate<'_>, &mut RouteProgress) {
        (
            HierarchyGate {
                level0_zones: self.level0_zones,
                marked_level0: self.routes.marked(0),
                blocker_neighbor_counts: self.blocker_neighbor_counts,
                level0_route: self.routes.route(0),
            },
            &mut self.progress,
        )
    }
}

struct CorridorPrecheck<'a> {
    zone_grid: &'a ZoneGrid,
    hierarchy: &'a ZoneHierarchy,
    level0_zones: &'a ZoneLevelGraph,
    blocker_neighbor_counts: &'a BlockerNeighborCounts,
    start_zone: ZoneId,
    goal_zone: ZoneId,
    movement_zone: MovementZone,
    threat_coefficient: NativeF64Bits,
}

impl<'a> CorridorPrecheck<'a> {

    fn run(
        &self,
        exclusions: &ZonePrecheckExclusions,
        foot_entry: &dyn super::SearchFootEntry,
        start: (u16, u16),
    ) -> Result<Option<HierarchyCorridor<'a>>, PathSearchFailure> {
        let padded_lookup = |index| foot_entry.hierarchy_house_threat(index);
        let threat = ZonePrecheckThreat::new(self.threat_coefficient, &padded_lookup);
        let outcome = zone_precheck_flat(
            self.hierarchy,
            self.start_zone,
            self.goal_zone,
            self.movement_zone,
            exclusions,
            Some(threat),
        )
        .map_err(PathSearchFailure::CellEntryUnavailable)?;
        let ZonePrecheckOutcome::Passed(routes) = outcome else {
            return Ok(None);
        };
        Ok(Some(HierarchyCorridor {
            level0_zones: self.level0_zones,
            blocker_neighbor_counts: self.blocker_neighbor_counts,
            routes,
            progress: RouteProgress {
                index: 0,
                cell: start,
            },
        }))
    }
}

const CELL_SEARCH_TRIES: usize = 5;

struct ZoneLadderQuery<'e> {
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    goal_layer: MovementLayer,
    entry: &'e NativePathEntry,
}

fn admit_zone_search<'a>(
    zone_grid: Option<&'a ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    blocker_neighbor_counts: Option<&'a BlockerNeighborCounts>,
    query: &ZoneLadderQuery<'_>,
    foot_entry: &dyn super::SearchFootEntry,
) -> Result<Option<(CorridorPrecheck<'a>, HierarchyCorridor<'a>)>, PathSearchFailure> {
    let entry = query.entry;
    if !can_use_reduced_zone_precheck(movement_zone) {
        return Ok(None);
    }
    let Some(zg) = zone_grid.filter(|_| entry.endpoints_in_playfield) else {
        return Ok(None);
    };
    let Some(zone_map) = zg.map_for(mz) else {
        return Ok(None);
    };

    let zones_match = entry.raw_equal.unwrap_or_else(|| {
        zone_map.zone_at(query.start.0, query.start.1, query.start_layer)
            == zone_map.zone_at(query.goal.0, query.goal.1, query.goal_layer)
    });

    if let Some(blocker_neighbor_counts) = blocker_neighbor_counts
        && let Some(hierarchy) = zg.hierarchy_for(mz)
        && let Some(level0_zones) = hierarchy.level(0)
    {

        if !zones_match {
            return Err(if entry.raw_equal.is_some() {
                PathSearchFailure::NativeEntryRejected
            } else {
                PathSearchFailure::CompatibilityZoneRejected
            });
        }
        let start_zone = zg
            .hierarchy_zone_at_native(0, entry.hierarchy_start)
            .ok_or(PathSearchFailure::MissingHierarchyCell)?;
        let goal_zone = zg
            .hierarchy_zone_at_native(0, entry.hierarchy_goal)
            .ok_or(PathSearchFailure::MissingHierarchyCell)?;
        let precheck = CorridorPrecheck {
            zone_grid: zg,
            hierarchy,
            level0_zones,
            blocker_neighbor_counts,
            start_zone,
            goal_zone,
            movement_zone: movement_zone.unwrap_or(mz),
            threat_coefficient: foot_entry
                .finishing_threat_coefficient()
                .map_err(PathSearchFailure::CellEntryUnavailable)?,
        };

        return Ok(precheck
            .run(&ZonePrecheckExclusions::default(), foot_entry, query.start)?
            .map(|corridor| (precheck, corridor)));
    }

    if zg.can_reach(
        mz,
        query.start,
        query.start_layer,
        query.goal,
        query.goal_layer,
    ) || zones_match
        || can_reach_through_explicit_tube(
            zg,
            mz,
            query.start,
            query.start_layer,
            query.goal,
            resolved_terrain,
        )
    {
        return Ok(None);
    }
    log::trace!(
        "zone_search: unreachable {:?} ({:?} layer={:?} -> {:?}), skipping A*",
        mz,
        query.start,
        query.start_layer,
        query.goal,
    );
    Err(PathSearchFailure::CompatibilityZoneRejected)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn find_layered_path_zoned_marker(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    zone_grid: Option<&ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    blocker_neighbor_counts: Option<&BlockerNeighborCounts>,
    allow_zone_hierarchy: bool,
    playfield_bounds: Option<PlayfieldBounds>,
) -> Option<Vec<LayeredPathStep>> {
    find_layered_path_zoned_marker_detailed(
        grid,
        start,
        start_layer,
        goal,
        zone_grid,
        mz,
        movement_zone,
        resolved_terrain,
        marker_overlay,
        blocker_neighbor_counts,
        MoverSearchFacts {
            urgency: 0,
            foot_entry: &super::WalkableEntry::new(grid),
        },
        allow_zone_hierarchy,
        playfield_bounds,
    )
    .ok()
}

pub(crate) fn find_layered_path_zoned_marker_detailed(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    zone_grid: Option<&ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    blocker_neighbor_counts: Option<&BlockerNeighborCounts>,
    facts: MoverSearchFacts<'_>,
    allow_zone_hierarchy: bool,
    playfield_bounds: Option<PlayfieldBounds>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {

    let entry = prepare_native_path_entry(
        zone_grid,
        resolved_terrain,
        movement_zone.unwrap_or(mz),
        start,
        start_layer == MovementLayer::Bridge,
        goal,
        allow_zone_hierarchy,
        playfield_bounds,
    );
    find_layered_path_after_entry(
        grid,
        start,
        start_layer,
        goal,
        &entry,
        zone_grid,
        mz,
        movement_zone,
        resolved_terrain,
        marker_overlay,
        facts,
        blocker_neighbor_counts,
        playfield_bounds,
    )
}

fn find_layered_path_after_entry(
    grid: &PathGrid,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    entry: &NativePathEntry,
    zone_grid: Option<&ZoneGrid>,
    mz: MovementZone,
    movement_zone: Option<MovementZone>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    facts: MoverSearchFacts<'_>,
    blocker_neighbor_counts: Option<&BlockerNeighborCounts>,
    playfield_bounds: Option<PlayfieldBounds>,
) -> Result<Vec<LayeredPathStep>, PathSearchFailure> {
    let layer = |bridge: bool| {
        if bridge {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        }
    };
    let admitted = admit_zone_search(
        zone_grid,
        mz,
        movement_zone,
        resolved_terrain,
        blocker_neighbor_counts,
        &ZoneLadderQuery {
            start,
            start_layer: layer(start_layer == MovementLayer::Bridge),
            goal,
            goal_layer: layer(entry.goal_bridge),
            entry,
        },
        facts.foot_entry,
    )?;
    let search = |hierarchy: Option<(HierarchyGate<'_>, &mut RouteProgress)>| {
        find_layered_path_marker(
            grid,
            start,
            start_layer,
            goal,
            hierarchy,
            resolved_terrain,
            marker_overlay,
            facts,
        )
    };
    let Some((precheck, mut corridor)) = admitted else {
        return search(None);
    };
    let mut exclusions = ZonePrecheckExclusions::default();
    let mut tries = 0;
    loop {
        match search(Some(corridor.gate())) {
            Err(PathSearchFailure::CellSearchExhausted) => {}
            found => return found,
        }
        tries += 1;
        let retry = precheck_retry::RetryInputs {
            zone_grid: precheck.zone_grid,
            hierarchy: precheck.hierarchy,
            terrain: resolved_terrain.ok_or_else(|| {
                PathSearchFailure::CellEntryUnavailable(
                    "the hierarchy retry floods map cells".into(),
                )
            })?,
            bounds: playfield_bounds,
            movement_zone: precheck.movement_zone,
            foot_entry: facts.foot_entry,
        };
        let hierarchy_usable = precheck_retry::update_hierarchical_edges(
            &retry,
            &corridor.routes,
            corridor.progress.cell,
            &mut exclusions,
        )?;
        if tries >= CELL_SEARCH_TRIES {
            return Err(PathSearchFailure::CellSearchExhausted);
        }
        if !hierarchy_usable {
            return search(None);
        }
        corridor = precheck
            .run(&exclusions, facts.foot_entry, start)?
            .ok_or(PathSearchFailure::CellSearchExhausted)?;
    }
}

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
#[path = "zone_search_tests.rs"]
mod zone_search_tests;
