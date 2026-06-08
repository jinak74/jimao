use crate::rules::locomotor_type::MovementZone;
use crate::sim::movement::locomotor::MovementLayer;
#[path = "path_finishing.rs"]
mod path_finishing;
use crate::sim::pathfinding::SearchMarkerOverlay;
use crate::sim::pathfinding::zone_search;

use super::PathfindingContext;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MovePathFailure {
    MissingGrid,

    UnrepresentedPrefix,
    Search(zone_search::PathSearchFailure),
}

pub(super) fn find_move_path(
    ctx: PathfindingContext<'_>,
    start: (u16, u16),
    start_layer: MovementLayer,
    goal: (u16, u16),
    zone_mz: MovementZone,
    movement_zone: Option<MovementZone>,
    marker_overlay: Option<&SearchMarkerOverlay>,
    urgency: u8,
    allow_zone_hierarchy: bool,
    foot_entry: &dyn crate::sim::pathfinding::SearchFootEntry,
) -> Result<Vec<i32>, MovePathFailure> {
    let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::PATHFINDING);
    let facts = crate::sim::pathfinding::MoverSearchFacts {
        urgency,
        foot_entry,
    };
    let grid = ctx.path_grid.ok_or(MovePathFailure::MissingGrid)?;
    let zone_grid = ctx.zone_grid;
    let path = zone_search::find_layered_path_zoned_marker_detailed(
        grid,
        start,
        start_layer,
        goal,
        zone_grid,
        zone_mz,
        movement_zone,
        ctx.resolved_terrain,
        marker_overlay,
        ctx.blocker_neighbor_counts,
        facts,
        allow_zone_hierarchy,
        ctx.playfield_bounds,
    )
    .map_err(MovePathFailure::Search)?;
    log::trace!(
        "find_move_path: A* succeeded ({:?}→{:?}), {} steps",
        start,
        goal,
        path.len(),
    );

    path_finishing::finish(path, ctx, grid, foot_entry, marker_overlay).map_err(|cause| {
        MovePathFailure::Search(zone_search::PathSearchFailure::CellEntryUnavailable(cause))
    })
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    use crate::sim::pathfinding::{PathGrid, SearchEntryQuery, SearchFootEntry};

    #[test]
    fn finished_directions_can_cross_the_represented_grid_border() {

        struct BorderEntry;
        impl SearchFootEntry for BorderEntry {
            fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
                let allowed = match query.from {
                    Some((29, 11)) => query.direction == 1,
                    Some((30, 10)) => query.direction == 3,
                    Some((31, 11)) => query.direction == 0,
                    None => true,
                    _ => false,
                };
                Ok(if allowed { 0 } else { 7 })
            }

            fn is_passive_unit(&self) -> bool {
                true
            }

            fn finishing_threat_coefficient(
                &self,
            ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
                Ok(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO)
            }

            fn finishing_house_threat(&self, _: (i16, i16)) -> Result<i32, String> {
                Ok(0)
            }
        }

        let terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
        let grid = PathGrid::from_resolved_terrain(&terrain);
        let path = find_move_path(
            PathfindingContext {
                path_grid: Some(&grid),
                zone_grid: None,
                resolved_terrain: Some(&terrain),
                playfield_bounds: None,
                blocker_neighbor_counts: None,
            },
            (29, 11),
            MovementLayer::Ground,
            (31, 10),
            MovementZone::Normal,
            Some(MovementZone::Normal),
            None,
            0,
            true,
            &BorderEntry,
        )
        .expect("the finished route reaches the Foot");
        let mut queue = crate::sim::components::FootPathQueue::default();
        queue.install_directions(&path, false);
        assert_eq!(queue.remaining_directions(), &[2, 1, 1]);
    }

    #[test]
    fn gsi_04_12_layered_failure_does_not_retry_flat_ground_path() {

        struct DeckStepRefused;
        impl SearchFootEntry for DeckStepRefused {
            fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
                Ok(if query.path_height == 0 { 0 } else { 7 })
            }
            fn finishing_threat_coefficient(
                &self,
            ) -> Result<crate::util::native_x87::NativeF64Bits, String> {
                Ok(crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO)
            }
            fn finishing_house_threat(&self, _coord: (i16, i16)) -> Result<i32, String> {
                Ok(0)
            }
        }
        let mut grid = PathGrid::test_all_passable(3, 1);

        grid.set_cell_for_test(0, 0, 0, true, false);
        assert!(grid.is_walkable(2, 0), "goal must remain ground-walkable");

        let ground = find_move_path(
            PathfindingContext {
                path_grid: Some(&grid),
                zone_grid: None,
                resolved_terrain: None,
                playfield_bounds: None,
                blocker_neighbor_counts: None,
            },
            (0, 0),
            MovementLayer::Ground,
            (2, 0),
            MovementZone::Normal,
            Some(MovementZone::Normal),
            None,
            0,
            true,
            &DeckStepRefused,
        )
        .expect("fixture must prove a ground-plane search could succeed");
        assert_eq!(ground, [2, 2]);

        let deck = find_move_path(
            PathfindingContext {
                path_grid: Some(&grid),
                zone_grid: None,
                resolved_terrain: None,
                playfield_bounds: None,
                blocker_neighbor_counts: None,
            },
            (0, 0),
            MovementLayer::Bridge,
            (2, 0),
            MovementZone::Normal,
            Some(MovementZone::Normal),
            None,
            0,
            true,
            &DeckStepRefused,
        );

        assert!(
            deck.is_err(),
            "a failed deck search must remain failed instead of launching a second ground A*"
        );
    }

    #[test]
    fn a_ship_goal_under_a_deck_is_answered_by_the_cell_astar() {
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::components::DriveCoord;
        use crate::sim::entity_store::EntityStore;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::pathfinding::zone_search::PathSearchFailure;
        use crate::sim::pathfinding::{BlockerNeighborCounts, SearchEntryCandidate, WalkableEntry};

        struct GoalWitness<'a> {
            ground: WalkableEntry<'a>,
            goal_heights: std::cell::RefCell<Vec<i32>>,
        }
        impl SearchFootEntry for GoalWitness<'_> {
            fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
                if query.candidate == SearchEntryCandidate::CopiedCoord((2, 0)) {
                    self.goal_heights.borrow_mut().push(query.path_height);
                }
                self.ground.classify(query)
            }
        }

        let mut grid = PathGrid::test_all_passable(3, 1);
        grid.set_cell_for_test(2, 0, 0, true, false);
        grid.set_blocked(2, 0, true);
        let mut entities = EntityStore::new();
        let mut ship = GameEntity::test_default(1, "DEST", "Americans", 0, 0);
        ship.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
        let id = entities.insert(ship);
        let goal = DriveCoord::cell(2, 0, 0);
        let request =
            super::super::movement_tick::FootPathRequest::track(&entities, id, goal, 0, None)
                .expect("live Ship");
        let witness = GoalWitness {
            ground: WalkableEntry::new(&grid),
            goal_heights: Default::default(),
        };
        let counts = BlockerNeighborCounts::new(3, 1);
        let found = request.search(
            goal,
            &entities,
            PathfindingContext {
                path_grid: Some(&grid),
                zone_grid: None,
                resolved_terrain: None,
                playfield_bounds: None,
                blocker_neighbor_counts: Some(&counts),
            },
            &witness,
            true,
        );

        assert_eq!(
            found,
            Err(MovePathFailure::Search(
                PathSearchFailure::CellSearchExhausted
            )),
            "the cell A* answers the Ship, not a refusal before it"
        );
        assert_eq!(
            *witness.goal_heights.borrow(),
            vec![0],
            "the A* asks about the goal once, at the Ship's surface height"
        );
    }
}
