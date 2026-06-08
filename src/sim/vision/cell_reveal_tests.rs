use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_clear_cell, test_grid};
use crate::sim::vision::MapTransition;
use crate::util::save_codec;
use serde_json::{Value, json};

fn assert_cached_edge_queries(fog: &FogState, viewer: InternedId) {
    let dense = test_grid(12, 12, test_clear_cell);
    let mut cells = dense.cells().to_vec();
    cells.swap(0, 1);
    let looked_up = ResolvedTerrainGrid::from_cells(12, 12, cells);
    for cell in [(5, 5), (6, 5)] {
        for fog_channel in [false, true] {
            assert_eq!(
                fog.map_cell_edge_frame(
                    viewer,
                    cell,
                    fog_channel,
                    Some(&NativeCellQuery::canonical(&dense))
                ),
                fog.map_cell_edge_frame(
                    viewer,
                    cell,
                    fog_channel,
                    Some(&NativeCellQuery::canonical(&looked_up))
                ),
                "{cell:?} channel {fog_channel}",
            );
        }
    }
}

#[test]
fn cached_edges_follow_immediate_reveal_gap_and_fog_regrowth_writes() {
    let viewer = crate::sim::intern::test_intern("Player");
    let mut fog = FogState::new(12, 12);
    fog.reveal_forced_map_cell(viewer, (5, 5), None);
    assert_cached_edge_queries(&fog, viewer);
    fog.reveal_map_cell(viewer, (6, 5), false, None, MapRevealProjection::Transient);
    assert_cached_edge_queries(&fog, viewer);
    fog.begin_fog_regrowth_cell(viewer, (6, 5), None);
    assert_cached_edge_queries(&fog, viewer);
    fog.begin_fog_reveal(viewer, (6, 5), None);
    assert_cached_edge_queries(&fog, viewer);
    let index = fog.by_owner[&viewer].index(6, 5).unwrap();
    fog.by_owner.get_mut(&viewer).unwrap().add_gap_cell(index);
    assert_cached_edge_queries(&fog, viewer);
    fog.by_owner
        .get_mut(&viewer)
        .unwrap()
        .remove_gap_cell(index, true);
    assert_cached_edge_queries(&fog, viewer);
}

#[test]
fn cached_edges_rebuild_after_load_and_clone_mutations_stay_independent() {
    let viewer = crate::sim::intern::test_intern("Player");
    let mut fog = FogState::new(12, 12);
    fog.reveal_forced_map_cell(viewer, (5, 5), None);
    assert_cached_edge_queries(&fog, viewer);
    let saved = save_codec::serialize(&fog).unwrap();
    let mut restored: FogState = save_codec::deserialize(&saved).unwrap();
    assert_cached_edge_queries(&restored, viewer);
    assert_eq!(save_codec::serialize(&restored).unwrap(), saved);
    let mut clone = restored.clone();
    clone.begin_fog_regrowth_cell(viewer, (5, 5), None);
    assert_cached_edge_queries(&clone, viewer);
    assert_eq!(save_codec::serialize(&restored).unwrap(), saved);
    restored.begin_fog_reveal(viewer, (6, 5), None);
    assert_cached_edge_queries(&restored, viewer);
}

#[test]
fn cached_border_geometry_keeps_height_ring_and_viewer_inputs() {
    let viewer = crate::sim::intern::test_intern("Player");
    let other = crate::sim::intern::test_intern("Other");
    let mut fog = FogState::new(24, 24);
    for owner in [viewer, other] {
        for cell in [(12, 12), (13, 12), (11, 11)] {
            fog.reveal_forced_map_cell(owner, cell, None);
        }
    }
    for (owner, origin, radius, inner) in [
        (viewer, (12, 12, 0), 3, 0),
        (other, (12, 12, 0), 3, 0),
        (viewer, (12, 12, 208), 3, 0),
        (viewer, (12, 12, 208), 6, 2),
    ] {
        let mut direct = fog.clone();
        let cells = super::super::sight_border_cells(origin, radius, inner);
        let bounds = CellBounds::of(&cells).unwrap();
        direct
            .by_owner
            .write(owner, (24, 24), PlaneWrite::Border { bounds }, &cells, None);
        fog.refresh_sight_border(owner, origin, radius, inner, None);
        assert_eq!(
            save_codec::serialize(&fog).unwrap(),
            save_codec::serialize(&direct).unwrap()
        );
    }
}

#[test]
fn interior_map_receivers_match_general_lookups_after_the_ground_store() {
    let viewer = crate::sim::intern::test_intern("Player");
    let terrain = test_grid(12, 12, test_clear_cell);
    let general = {
        let mut cells = terrain.cells().to_vec();
        cells.swap(130, 131);
        ResolvedTerrainGrid::from_cells(12, 12, cells)
    };
    let fast_query = NativeCellQuery::canonical(&terrain);
    let general_query = NativeCellQuery::canonical(&general);
    let center = (5, 5);
    let mut fast = FogState::new(12, 12);
    let mut vis = OwnerVisibility::new(12, 12);
    vis.ground_flags.fill(GROUND_VISIBLE | GROUND_OPEN);
    let index = vis.index(center.0, center.1).unwrap();
    vis.ground_flags[index] = GROUND_VISIBLE;
    vis.shroud_knowledge[index].set_counter_for_test(7);
    vis.map_cell_edge_cache[index - 1].initialized = true;
    assert!(vis.interior_index(center, Some(&fast_query)).is_some());
    assert!(vis.interior_index(center, Some(&general_query)).is_none());
    fast.by_owner.insert(viewer, vis);
    let mut general = fast.clone();
    for final_pass in [false, true, false] {
        let notify = |fog: &mut FogState, query| {
            fog.reveal_map_cell(
                viewer,
                center,
                final_pass,
                Some(query),
                MapRevealProjection::Source,
            )
            .map(|n| (n.cell, n.fresh, n.clean_fog))
        };
        assert_eq!(
            notify(&mut fast, &fast_query),
            notify(&mut general, &general_query)
        );
        assert_eq!(
            save_codec::serialize(&fast).unwrap(),
            save_codec::serialize(&general).unwrap()
        );
    }
    let notify = |fog: &mut FogState, query| {
        fog.reveal_forced_map_cell(viewer, center, Some(query))
            .map(|n| (n.cell, n.fresh, n.clean_fog))
    };
    assert_eq!(
        notify(&mut fast, &fast_query),
        notify(&mut general, &general_query)
    );
    assert_eq!(
        save_codec::serialize(&fast).unwrap(),
        save_codec::serialize(&general).unwrap()
    );
    assert_eq!(
        fast.by_owner[&viewer].map_cell_edge_cache[index].frames[0],
        -1
    );
}

#[test]
fn real_map_receiver_with_missing_neighbours_reads_the_retained_dummy() {
    let viewer = crate::sim::intern::test_intern("Player");
    let center = (5, 5);
    let mut terrain = test_grid(12, 12, test_clear_cell);
    terrain.test_set_native_allocated_cells(&[center]);
    let query = NativeCellQuery::canonical(&terrain);
    let mut initial = FogState::new(12, 12);
    let mut vis = OwnerVisibility::new(12, 12);
    vis.dummy_visibility.ground = GROUND_VISIBLE | GROUND_OPEN;
    vis.dummy_visibility.cache.initialized = true;
    vis.dummy_visibility.cache.fog_open = true;
    assert!(vis.interior_index(center, Some(&query)).is_none());
    initial.by_owner.insert(viewer, vis);
    for forced in [false, true] {
        let mut fog = initial.clone();
        if forced {
            fog.reveal_forced_map_cell(viewer, center, Some(&query));
        } else {
            fog.reveal_map_cell(
                viewer,
                center,
                false,
                Some(&query),
                MapRevealProjection::Source,
            );
        }
        assert_eq!(
            fog.by_owner[&viewer].map_cell_edge_cache_for_test(center).0,
            [-1, -1]
        );
        assert_eq!(
            fog.by_owner[&viewer].dummy_visibility,
            initial.by_owner[&viewer].dummy_visibility
        );
    }
}

#[test]
fn counter_updates_preserve_ground_bits_independently_of_projected_sight() {

    let viewer = crate::sim::intern::test_intern("Player");
    let mut results = Vec::new();
    for (final_pass, counter, open) in [
        (false, 7, false),
        (true, 2, false),
        (false, 7, true),
        (true, 2, true),
    ] {
        let mut fog = FogState::new(12, 12);
        let mut vis = OwnerVisibility::new(12, 12);
        let index = vis.index(9, 10).unwrap();
        seed_cell(
            &mut vis,
            VisibilityCell::Real(index),
            &json!({
                "counter": counter, "gap": 0, "alt": 8,
                "flags": 2, "cache": [127, 126],
            }),
        );
        vis.shroud_knowledge[index].set_open_for_test(open);
        fog.by_owner.insert(viewer, vis);
        let notify = fog
            .reveal_map_cell(
                viewer,
                (9, 10),
                final_pass,
                None,
                MapRevealProjection::Transient,
            )
            .unwrap();
        let vis = &fog.by_owner[&viewer];
        results.push((
            vis.shroud_knowledge[index].counter(),
            vis.ground_flags[index],
            vis.shroud_knowledge[index].open(),
        ));
        assert_eq!(vis.map_cell_edge_cache[index].frames, [-2, -2]);
        assert!(!notify.fresh);
    }
    assert_eq!(
        results,
        [(6, 8, false), (0, 8, false), (6, 8, true), (0, 8, true)]
    );
}

#[test]
fn grow_shroud_captures_frontier_before_neighbors_lose_open_and_preserves_counters() {
    let viewer = crate::sim::intern::test_intern("Player");
    let other = crate::sim::intern::test_intern("Other");
    let mut fog = FogState::new(33, 33);
    for (cell, bits, pending) in [
        ((10, 10), 8, false),
        ((11, 10), 24, false),
        ((20, 20), 24, true),
        ((22, 20), 0, true),
        ((1, 1), 8, true),
    ] {
        fog.set_ground_bits_for_test(viewer, cell.0, cell.1, bits);
        let vis = fog.by_owner.get_mut(&viewer).unwrap();
        let index = vis.index(cell.0, cell.1).unwrap();
        vis.shroud_knowledge[index].set_counter_for_test(-7);
        vis.shroud_knowledge[index].set_gap_counter_for_test(3);
        vis.shroud_knowledge[index].set_pending_for_test(pending);
        vis.map_cell_edge_cache[index] = MapCellEdgeCache {
            initialized: true,
            fog_open: true,
            frames: [17, 23],
            ..Default::default()
        };
        vis.publish_knowledge(index);
    }
    fog.set_ground_bits_for_test(other, 10, 10, 24);
    assert!(fog.admit_whole_map_reveal(viewer));
    let before = fog.by_owner[&viewer].clone();
    let other_before = save_codec::serialize(&fog.by_owner[&other]).unwrap();
    fog.grow_shroud(viewer, (16, 16), None);
    let vis = &fog.by_owner[&viewer];
    for (cell, bits, pending) in [
        ((10, 10), 0, false),
        ((11, 10), 8, false),
        ((20, 20), 0, false),
        ((22, 20), 0, false),
        ((1, 1), 8, true),
    ] {
        let i = vis.index(cell.0, cell.1).unwrap();
        assert_eq!(vis.ground_flags[i], bits, "{cell:?}");
        assert_eq!(vis.shroud_knowledge[i].pending(), pending, "{cell:?}");
        assert_eq!(
            vis.shroud_knowledge[i].counter(),
            before.shroud_knowledge[i].counter()
        );
        assert_eq!(
            vis.shroud_knowledge[i].gap_counter(),
            before.shroud_knowledge[i].gap_counter()
        );
        assert_eq!(vis.map_cell_edge_cache[i], before.map_cell_edge_cache[i]);
    }
    assert!(!vis.is_revealed(10, 10));
    assert!(
        vis.is_revealed(11, 10),
        "new frontier waits for the next invocation"
    );
    assert!(fog.whole_map_revealed_for_owner(viewer));
    assert_eq!(
        save_codec::serialize(&fog.by_owner[&other]).unwrap(),
        other_before
    );
    let mut restored: FogState =
        save_codec::deserialize(&save_codec::serialize(&fog).unwrap()).unwrap();
    fog.grow_shroud(viewer, (16, 16), None);
    restored.grow_shroud(viewer, (16, 16), None);
    assert!(!restored.by_owner[&viewer].is_revealed(11, 10));
    assert_eq!(
        save_codec::serialize(&fog).unwrap(),
        save_codec::serialize(&restored).unwrap()
    );
}

#[test]
fn grow_shroud_uses_the_shared_dummy_without_clearing_its_cache() {
    let viewer = crate::sim::intern::test_intern("Player");
    let mut terrain = test_grid(33, 33, test_clear_cell);
    terrain.test_set_native_allocated_cells(&[(10, 10)]);
    let mut fog = FogState::new(33, 33);
    let mut vis = OwnerVisibility::new(33, 33);
    vis.dummy_visibility.ground = 8;
    vis.dummy_visibility.knowledge.set_open_for_test(true);
    vis.dummy_visibility.knowledge.set_counter_for_test(9);
    vis.dummy_visibility.cache = MapCellEdgeCache {
        initialized: true,
        fog_open: true,
        frames: [12, 31],
        ..Default::default()
    };
    let cache = vis.dummy_visibility.cache;
    fog.by_owner.insert(viewer, vis);
    fog.grow_shroud(
        viewer,
        (16, 16),
        Some(&NativeCellQuery::canonical(&terrain)),
    );
    let dummy = fog.by_owner[&viewer].dummy_visibility;
    assert_eq!(dummy.ground, 0);
    assert!(!dummy.knowledge.pending());
    assert!(!dummy.knowledge.open());
    assert_eq!(dummy.knowledge.counter(), 9);
    assert_eq!(dummy.cache, cache);
}

pub(crate) fn pair(value: &Value) -> (u16, u16) {
    (
        value[0].as_i64().unwrap() as u16,
        value[1].as_i64().unwrap() as u16,
    )
}

pub(crate) fn native_map_cell_fixture(
    topology: &Value,
    viewer: InternedId,
) -> (FogState, ResolvedTerrainGrid) {
    let inputs: Vec<Value> = topology["allocated_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|input| {
            if input.is_array() {
                let mut row = topology["cell_constructor_prior"].clone();
                row["cell"] = json!([input[0], input[1]]);
                row["level"] = input[2].clone();
                row
            } else {
                input.clone()
            }
        })
        .collect();
    let slots: Vec<_> = inputs
        .iter()
        .map(|cell| {
            let (x, y) = pair(&cell["cell"]);
            let linear =
                crate::map::cell_index::cell_linear_index(i32::from(x as i16), i32::from(y as i16))
                    .unwrap();
            ((linear % 512) as u16, (linear / 512) as u16)
        })
        .collect();
    let width = slots.iter().map(|p| p.0).max().unwrap() + 1;
    let height = slots.iter().map(|p| p.1).max().unwrap() + 1;
    let mut cells = (0..height)
        .flat_map(|y| (0..width).map(move |x| test_clear_cell(x, y)))
        .collect::<Vec<_>>();
    for (input, &(x, y)) in inputs.iter().zip(&slots) {
        let (rx, ry) = pair(&input["cell"]);
        let mut cell = test_clear_cell(rx, ry);
        cell.level = input["level"].as_i64().unwrap() as u8;
        cell.bridge_facts.raw_flags = input["flags"].as_u64().unwrap() as u32 & !0x63;
        cells[usize::from(y) * usize::from(width) + usize::from(x)] = cell;
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
    terrain.test_set_native_allocated_cells(&slots);
    let dummy = &topology["dummy_prior"];
    terrain.test_set_dummy_cell_level_slope(dummy["level"].as_i64().unwrap() as i8, 0);
    let (x, y) = pair(&dummy["cell"]);
    terrain.stamp_dummy_cell_requested_coord(i32::from(x as i16), i32::from(y as i16));
    let width = inputs
        .iter()
        .map(|cell| pair(&cell["cell"]).0)
        .max()
        .unwrap()
        + 1;
    let height = inputs
        .iter()
        .map(|cell| pair(&cell["cell"]).1)
        .max()
        .unwrap()
        + 1;

    let (width, height) = topology.get("dimensions").map_or((width, height), pair);
    let mut fog = FogState::new(width, height);
    let mut view = OwnerVisibility::new(width, height);
    for input in &inputs {
        let (x, y) = pair(&input["cell"]);
        let key = VisibilityCell::Real(view.index(x, y).unwrap());
        seed_cell(&mut view, key, input);
    }
    seed_cell(&mut view, VisibilityCell::Dummy, dummy);

    view.edge_cells = EdgeCells::default();
    fog.by_owner.insert(viewer, view);
    (fog, terrain)
}

fn seed_cell(view: &mut OwnerVisibility, key: VisibilityCell, input: &Value) {
    let (knowledge, ground, cache) = view.map_cell_parts_mut(key);
    let flags = input["flags"].as_u64().unwrap() as u32;
    *ground = input["alt"].as_u64().unwrap() as u8;
    knowledge.set_counter_for_test(input["counter"].as_i64().unwrap() as i32);
    knowledge.set_gap_counter_for_test(input["gap"].as_i64().unwrap() as i32);
    knowledge.set_open_for_test(*ground & 0x18 == 0x18);
    knowledge.set_pending_for_test(flags & 0x20 != 0);
    *cache = MapCellEdgeCache {
        initialized: flags & 2 != 0,
        fog_open: flags & 1 != 0,
        frames: [
            input["cache"][0].as_i64().unwrap() as i8,
            input["cache"][1].as_i64().unwrap() as i8,
        ],
        ..Default::default()
    };

    view.edge_inputs_cache.take();
    view.stale_frames = StaleFrames::default();
    if let VisibilityCell::Real(index) = key {
        view.publish_knowledge(index);
    }
}

pub(crate) fn assert_native_cell_history(
    fog: &FogState,
    viewer: InternedId,
    row: &Value,
    terrain: &ResolvedTerrainGrid,
    dummy: bool,
) {
    let view = &fog.by_owner[&viewer];
    let cell = pair(&row["cell"]);
    let key = if dummy {
        VisibilityCell::Dummy
    } else {
        VisibilityCell::Real(view.index(cell.0, cell.1).unwrap())
    };
    let (ground, cache) = view.map_cell_parts(key);
    let state = match key {
        VisibilityCell::Real(index) => view.shroud_knowledge[index],
        VisibilityCell::Dummy => view.dummy_visibility.knowledge,
    };
    assert_eq!(
        state.counter(),
        row["counter"].as_i64().unwrap() as i32,
        "counter at {cell:?}"
    );
    assert_eq!(
        state.gap_counter(),
        row["gap"].as_i64().unwrap() as i32,
        "gap at {cell:?}"
    );
    assert_eq!(
        u64::from(ground & 0x18),
        row["alt"].as_u64().unwrap() & 0x18,
        "ground at {cell:?}"
    );
    assert_eq!(
        state.pending(),
        row["flags"].as_u64().unwrap() & 0x20 != 0,
        "pending at {cell:?}"
    );
    assert_eq!(json!(cache.frames), row["cache"], "edge bytes at {cell:?}");
    let flags = u64::from(cache.initialized) * 2 | u64::from(cache.fog_open);
    assert_eq!(
        flags,
        row["flags"].as_u64().unwrap() & 3,
        "map flags at {cell:?}"
    );
    if dummy {
        let actual = terrain.shared_cell_dummy().snapshot();
        assert_eq!(
            json!([actual.coord.0, actual.coord.1]),
            row["cell"],
            "canonical Dummy ordering"
        );
        assert_eq!(i64::from(actual.level), row["level"].as_i64().unwrap());
    }
}

#[test]
fn reveal_cell_explores_every_cell_and_opens_only_surrounded_ones() {
    let viewer = crate::sim::intern::test_intern("Player");
    let mut fog = FogState::new(5, 4);
    let mut notified = Vec::new();
    for y in 0..4 {
        for x in 0..5 {
            let notify = fog
                .reveal_cell(viewer, (x, y), None)
                .expect("an unexplored cell changes");
            assert!(notify.fresh);
            notified.push(notify.cell);
        }
    }
    let rows: Vec<_> = (0..4).flat_map(|y| (0..5).map(move |x| (x, y))).collect();
    assert_eq!(notified, rows);
    let view = &fog.by_owner[&viewer];
    for (x, y) in rows {
        let index = view.index(x, y).unwrap();
        let surrounded = (1..4).contains(&x) && (1..3).contains(&y);
        let expected = if surrounded { 0x18 } else { 0x08 };
        assert_eq!(view.ground_flags[index], expected, "ground at {x},{y}");
        assert_eq!(
            view.shroud_knowledge[index].counter(),
            1,
            "counter at {x},{y}"
        );
        assert!(fog.is_cell_revealed(viewer, x, y));
        assert!(!fog.is_cell_visible(viewer, x, y));
        assert!(fog.is_ground_unshrouded(viewer, x, y));
    }
    assert_eq!(view.dummy_visibility, DummyVisibility::default());
}

#[test]
fn reveal_cell_opens_a_surrounded_neighbor_without_storing_its_frame() {
    let viewer = crate::sim::intern::test_intern("Player");
    let middle = (1, 1);
    let plane = |last: (u16, u16)| {
        let mut fog = FogState::new(3, 3);
        for y in 0..3 {
            for x in 0..3 {
                if (x, y) != last {
                    fog.reveal_cell(viewer, (x, y), None);
                }
            }
        }
        fog
    };
    let open = |fog: &FogState, cell: (u16, u16)| {
        let view = &fog.by_owner[&viewer];
        view.ground_flags[view.index(cell.0, cell.1).unwrap()] & 0x10 != 0
    };

    let corner = (2, 2);
    let mut fog = plane(corner);
    let (before, _) = fog.by_owner[&viewer].map_cell_edge_cache_for_test(middle);
    assert!(before[0] >= 0, "the corner is still unexplored: {before:?}");
    assert_eq!(
        fog.map_cell_edge_frame(viewer, middle, false, None),
        before[0]
    );
    assert!(fog.reveal_cell(viewer, corner, None).unwrap().fresh);
    assert!(open(&fog, middle));
    assert!(!open(&fog, corner), "a corner borders the unexplored Dummy");
    assert_eq!(
        fog.by_owner[&viewer].map_cell_edge_cache_for_test(middle).0,
        before
    );
    assert_eq!(fog.map_cell_edge_frame(viewer, middle, false, None), -1);

    assert!(!fog.reveal_cell(viewer, middle, None).unwrap().fresh);
    assert_eq!(
        fog.by_owner[&viewer].map_cell_edge_cache_for_test(middle).0[0],
        -1
    );

    let mut fog = plane(middle);
    assert!(!open(&fog, middle));
    assert!(fog.reveal_cell(viewer, middle, None).unwrap().fresh);
    assert!(open(&fog, middle));
    assert_eq!(
        fog.by_owner[&viewer].map_cell_edge_cache_for_test(middle).0[0],
        -1
    );
}

#[test]
fn uninitialized_edge_cache_fields_move_the_state_hash() {
    use crate::util::state_hasher::StateHasher;
    use std::hash::Hasher;
    let hash = |visibility: &OwnerVisibility| {
        let mut hasher = StateHasher::new();
        visibility.hash_cells(&mut hasher);
        hasher.finish()
    };
    let base = OwnerVisibility::new(4, 4);
    assert!(!base.map_cell_edge_cache[5].initialized);
    let mut open = base.clone();
    open.map_cell_edge_cache[5].fog_open = true;
    let mut framed = base.clone();
    framed.map_cell_edge_cache[5].frames[0] = 3;
    assert_ne!(hash(&open), hash(&base));
    assert_ne!(hash(&framed), hash(&base));
}

#[test]
fn explored_frontier_keeps_pending_conceal_until_the_sweep() {

    let viewer = crate::sim::intern::test_intern("Player");
    for frontier in [false, true] {
        let mut fog = FogState::new(12, 12);
        fog.reveal_map_cell(viewer, (9, 10), false, None, MapRevealProjection::Fire);
        let index = fog.by_owner[&viewer].index(9, 10).unwrap();
        fog.by_owner.get_mut(&viewer).unwrap().add_gap_cell(index);
        fog.reveal_cell(viewer, (9, 10), None);
        if !frontier {
            fog.reveal_map_cell(viewer, (9, 10), false, None, MapRevealProjection::Fire);
        }
        let before = &fog.by_owner[&viewer];
        assert_eq!(before.ground_flags[index], if frontier { 8 } else { 24 });
        assert_eq!(before.shroud_knowledge[index].counter(), 1);
        assert_eq!(before.shroud_knowledge[index].gap_counter(), 1);
        assert!(before.shroud_knowledge[index].open());
        assert!(before.shroud_knowledge[index].pending());
        fog.reveal_map_cell(viewer, (9, 10), false, None, MapRevealProjection::Transient);
        let after = &fog.by_owner[&viewer];
        assert_eq!(after.shroud_knowledge[index].counter(), -1);
        assert_eq!(after.ground_flags[index], 24);
        assert_eq!(after.shroud_knowledge[index].pending(), frontier);
        fog.sweep_pending_map_cell(viewer, (9, 10), None);
        let swept = &fog.by_owner[&viewer];
        assert!(!swept.shroud_knowledge[index].pending());
        assert_eq!(swept.shroud_knowledge[index].counter(), -1);
        assert_eq!(swept.ground_flags[index], if frontier { 0 } else { 24 });
    }
}

#[test]
fn border_refresh_interior_matches_native_lookup_fallback() {
    let terrain = test_grid(12, 12, test_clear_cell);

    let mut cells = terrain.cells().to_vec();
    cells.swap(130, 131);
    let fallback = ResolvedTerrainGrid::from_cells(12, 12, cells);
    let mut interior = OwnerVisibility::new(12, 12);
    seed_cell(
        &mut interior,
        VisibilityCell::Real(65),
        &json!({"counter": -3, "gap": 2, "alt": 8, "flags": 3, "cache": [77, 62]}),
    );
    let mut looked_up = interior.clone();
    assert!(
        interior
            .interior_index((5, 5), Some(&NativeCellQuery::canonical(&terrain)))
            .is_some()
    );
    assert!(
        looked_up
            .interior_index((5, 5), Some(&NativeCellQuery::canonical(&fallback)))
            .is_none()
    );
    let border = [(5, 5), (6, 5), (5, 5)];
    let bounds = CellBounds::of(&border).unwrap();
    interior.refresh_ground_frames(&border, bounds, Some(&NativeCellQuery::canonical(&terrain)));
    looked_up.refresh_ground_frames(
        &border,
        bounds,
        Some(&NativeCellQuery::canonical(&fallback)),
    );
    assert_eq!(
        save_codec::serialize(&interior).unwrap(),
        save_codec::serialize(&looked_up).unwrap()
    );
    assert_ne!(interior.map_cell_edge_cache[65].frames[0], 77);
    assert_eq!(interior.map_cell_edge_cache[65].frames[1], 62);
    assert_eq!(interior.ground_flags[65], 8);
    assert_eq!(interior.shroud_knowledge[65].counter(), -3);
    assert_eq!(interior.shroud_knowledge[65].gap_counter(), 2);
}

fn assert_border_frames_current(fog: &FogState, viewer: InternedId, cells: &[(u16, u16)]) {
    for &cell in cells {
        assert_eq!(
            fog.by_owner[&viewer].map_cell_edge_cache_for_test(cell).0[0],
            fog.map_cell_edge_frame(viewer, cell, false, None),
            "{cell:?}"
        );
    }
}

#[test]
fn a_sight_border_recomputes_the_frames_a_bulk_shroud_left() {
    let viewer = crate::sim::intern::test_intern("Player");
    let border = super::super::sight_border_cells((12, 12, 0), 3, 0);
    let mut fog = FogState::new(24, 24);
    for cell in [(12, 12), (13, 12), (11, 11)] {
        fog.reveal_forced_map_cell(viewer, cell, None);
    }
    fog.refresh_sight_border(viewer, (12, 12, 0), 3, 0, None);
    assert_border_frames_current(&fog, viewer, &border);
    let shrouded = fog.by_owner.get_mut(&viewer).unwrap();
    shrouded.store_bulk_map_cell((12, 12), true);
    shrouded.store_bulk_map_cell((13, 12), true);
    fog.refresh_sight_border(viewer, (12, 12, 0), 3, 0, None);
    assert_border_frames_current(&fog, viewer, &border);
}

#[test]
fn a_loaded_maps_first_sight_border_recomputes_its_frames() {
    let viewer = crate::sim::intern::test_intern("Player");
    let border = super::super::sight_border_cells((12, 12, 0), 3, 0);
    let mut fog = FogState::new(24, 24);
    for cell in [(12, 12), (13, 12), (11, 11)] {
        fog.reveal_forced_map_cell(viewer, cell, None);
    }
    fog.refresh_sight_border(viewer, (12, 12, 0), 3, 0, None);
    fog.by_owner
        .get_mut(&viewer)
        .unwrap()
        .store_bulk_map_cell((12, 12), true);
    let mut loaded: FogState =
        save_codec::deserialize(&save_codec::serialize(&fog).unwrap()).unwrap();
    assert_ne!(
        loaded.by_owner[&viewer]
            .map_cell_edge_cache_for_test((12, 12))
            .0[0],
        loaded.map_cell_edge_frame(viewer, (12, 12), false, None)
    );
    loaded.refresh_sight_border(viewer, (12, 12, 0), 3, 0, None);
    assert_border_frames_current(&loaded, viewer, &border);
}

#[test]
fn a_sight_border_recomputes_a_stale_frame_on_its_edge() {
    let viewer = crate::sim::intern::test_intern("Player");
    let border = super::super::sight_border_cells((12, 12, 0), 3, 0);
    let edge = border.iter().copied().max().unwrap();
    let east = (edge.0 + 1, edge.1);
    let mut fog = FogState::new(24, 24);
    for y in edge.1 - 1..=edge.1 + 1 {
        for x in edge.0 - 1..=edge.0 + 1 {
            if (x, y) != east {
                fog.reveal_forced_map_cell(viewer, (x, y), None);
            }
        }
    }

    fog.refresh_sight_border(viewer, (12, 12, 0), 5, 0, None);
    fog.by_owner
        .get_mut(&viewer)
        .unwrap()
        .store_bulk_map_cell(east, false);
    assert_ne!(
        fog.by_owner[&viewer].map_cell_edge_cache_for_test(edge).0[0],
        fog.map_cell_edge_frame(viewer, edge, false, None)
    );
    fog.refresh_sight_border(viewer, (12, 12, 0), 3, 0, None);
    assert_border_frames_current(&fog, viewer, &border);
}
