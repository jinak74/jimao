use super::*;
use serde_json::Value;
use std::cell::RefCell;

fn f32_hex(value: &Value) -> f32 {
    f32::from_bits(u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
}

fn scalar_cell(level: u8, flags: u32, walkable_hint: bool) -> PathCell {
    PathCell {
        ground_level: level,
        bridge_structural: flags & 0x100 != 0,
        bridge_walkable: walkable_hint,

        bridge_deck_level: level.wrapping_add(4),
        ..DEFAULT_WALKABLE_CELL
    }
}

struct SuppliedEntry {
    answer: Result<u8, String>,
    queries: RefCell<Vec<SearchEntryQuery>>,
}

impl SearchFootEntry for SuppliedEntry {
    fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
        self.queries.borrow_mut().push(query);
        self.answer.clone()
    }
}

#[test]
fn missing_astar_endpoint_refuses_the_route_before_querying_neighbors() {

    let terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    let grid = PathGrid::new(32, 32);
    let entry = SuppliedEntry {
        answer: Ok(0),
        queries: Default::default(),
    };
    let options = AStarOptions {
        resolved_terrain: Some(&terrain),
        ..AStarOptions::new(&entry)
    };
    for (start, goal) in [((9, 32), (9, 31)), ((31, 9), (32, 9))] {
        assert_eq!(
            astar_search(&grid, start, MovementLayer::Ground, goal, &options),
            Err(PathSearchFailure::CellSearchExhausted)
        );
    }
    assert!(entry.queries.borrow().is_empty());
}

#[test]
fn astar_searches_the_real_cells_of_aliased_endpoints() {

    let terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
    let grid = PathGrid::new(32, 32);
    let entry = WalkableEntry::new(&grid);
    let options = AStarOptions {
        resolved_terrain: Some(&terrain),
        ..AStarOptions::new(&entry)
    };
    let path = astar_search(&grid, (512, 9), MovementLayer::Ground, (513, 9), &options).unwrap();
    assert_eq!(
        path.iter().map(|s| (s.rx, s.ry)).collect::<Vec<_>>(),
        [(0, 10), (1, 10)]
    );
}

#[test]
fn unavailable_live_entry_is_not_an_ordinary_blocked_route() {
    let entry = SuppliedEntry {
        answer: Err("unavailable canonical Cell input".into()),
        queries: RefCell::new(Vec::new()),
    };
    assert!(matches!(
        astar_search(
            &PathGrid::new(2, 1),
            (0, 0),
            MovementLayer::Ground,
            (1, 0),
            &AStarOptions::new(&entry),
        ),
        Err(PathSearchFailure::CellEntryUnavailable(cause))
            if cause == "unavailable canonical Cell input"
    ));
    assert_eq!(entry.queries.borrow().len(), 1);
}

#[test]
fn a_wall_class_from_the_live_entry_prices_the_crossing() {

    struct WallLine(u8, bool);
    impl SearchFootEntry for WallLine {
        fn train_pose(&self) -> Option<TrainSearchPose> {
            self.1.then_some(TrainSearchPose {
                facing_octant: 2,
                level: 0,
            })
        }

        fn classify(&self, query: SearchEntryQuery) -> Result<u8, String> {
            Ok(match query.candidate {
                SearchEntryCandidate::CopiedCoord((3, y)) if y < 16 => self.0,
                _ => 0,
            })
        }
    }
    let grid = PathGrid::new(7, 17);
    let crosses = |class: u8, mover_is_train: bool| {
        let entry = WallLine(class, mover_is_train);
        let route = astar_search(
            &grid,
            (0, 0),
            MovementLayer::Ground,
            (6, 0),
            &AStarOptions::new(&entry),
        )
        .unwrap();
        assert_eq!(route.last().map(|step| (step.rx, step.ry)), Some((6, 0)));
        route.iter().any(|step| step.rx == 3 && step.ry < 16)
    };
    assert!(crosses(5, false), "an enemy wall costs 20x: cross it");
    assert!(!crosses(4, false), "an allied wall costs 60x: take the gap");
    assert!(!crosses(7, false), "a refused wall never expands");
    assert!(crosses(4, true), "a train prices an allied wall as clear");
    assert!(!crosses(7, true), "a train never expands a refused wall");
}
