use super::*;

#[test]
fn fill_terrain_colors_preserves_two_halves_and_clipped_edges() {
    let mut raw = vec![[0; 3]; 5];
    fill_raw_cell(&mut raw, (5, 1), (-1, 0), [1, 2, 3], [11, 12, 13]);
    fill_raw_cell(&mut raw, (5, 1), (1, 0), [21, 22, 23], [31, 32, 33]);
    fill_raw_cell(&mut raw, (5, 1), (4, 0), [41, 42, 43], [51, 52, 53]);
    assert_eq!(
        raw,
        vec![
            [11, 12, 13],
            [21, 22, 23],
            [31, 32, 33],
            [0, 0, 0],
            [41, 42, 43],
        ]
    );
}

#[test]
fn overlay_color_replaces_both_halves_before_weighted_generation() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 2, 1).unwrap();
    let surface = NativeRadarTerrainSurface::new(
        geometry,
        vec![NativeRadarCellColors {
            cell: (0, 0),
            left: [10, 20, 30],
            right: [40, 50, 60],
        }],
        BTreeMap::from([((0, 0), [77, 88, 99])]),
        1.0,
        Default::default(),
    );
    assert_eq!(surface.raw_rgb, vec![[77, 88, 99], [77, 88, 99]]);
    assert!(
        surface
            .generated_rgb565()
            .iter()
            .all(|&pixel| pixel == RGB565.pack_rgb8([77, 88, 99]))
    );
}

fn packed_hash(pixels: &[u16]) -> String {
    crate::util::sha256::sha256_hex(
        &pixels
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect::<Vec<_>>(),
    )
}

fn fixture(size: (i32, i32)) -> Vec<[u8; 3]> {
    (0..size.1)
        .flat_map(|y| {
            (0..size.0).map(move |x| {
                [
                    x.wrapping_mul(17).wrapping_add(y.wrapping_mul(3)) as u8,
                    x.wrapping_mul(5).wrapping_add(y.wrapping_mul(29)) as u8,
                    x.wrapping_mul(41).wrapping_add(y.wrapping_mul(7)) as u8,
                ]
            })
        })
        .collect()
}

#[test]
fn hd_terrain_resamples_changed_cells_like_full_generation() {

    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(80, 0, 161, 159).unwrap();
    let color = |x: u16, y: u16, half: u16| [(x * 3) as u8, (y * 3) as u8, (half * 200) as u8];
    let cells = (0..80u16)
        .flat_map(|x| (0..80u16).map(move |y| (x, y)))
        .map(|(x, y)| NativeRadarCellColors {
            cell: (x, y),
            left: color(x, y, 0),
            right: color(x, y, 1),
        })
        .collect();
    let mut surface =
        NativeRadarTerrainSurface::new(geometry, cells, BTreeMap::new(), 1.0, Default::default());
    surface.set_hd_scale(Some(3));
    let (_, revision) = surface.hd_rgb565().unwrap();

    let inner = NativeRadarCellColors {
        cell: (40, 41),
        left: [250, 1, 2],
        right: [3, 250, 4],
    };
    let corner = NativeRadarCellColors {
        cell: (79, 79),
        left: color(79, 79, 0),
        right: color(79, 79, 1),
    };
    assert!(surface.set_cell_states([
        NativeRadarCellUpdate {
            base: inner,
            override_color: None,
        },
        NativeRadarCellUpdate {
            base: corner,
            override_color: Some([9, 9, 250]),
        },
    ]));
    let (resampled, changed) = surface.hd_rgb565().unwrap();
    assert_ne!(changed, revision);
    let full = HdTerrain::new(surface.raw_rgb(), geometry, 3);
    assert_eq!(resampled, full.rgb565.as_slice());
}

#[test]
fn visibility_cells_answer_as_the_native_inverse_on_and_off_the_surface() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(3, 40, 137, 149).unwrap();
    let surface = NativeRadarTerrainSurface::new(
        geometry,
        Vec::new(),
        BTreeMap::new(),
        1.0,
        Default::default(),
    );
    let (width, height) = geometry.generated_size();
    for pixel in [
        (0, 0),
        (width - 1, 0),
        (0, height - 1),
        (width - 1, height - 1),
        (-2, 5),
        (width, height - 1),
        (4, height),
    ] {
        assert_eq!(
            surface.visibility_cell(pixel),
            geometry.surface_pixel_to_visibility_cell(pixel),
            "{pixel:?}"
        );
    }
}

#[test]
fn cell_updates_match_full_generation_of_the_final_state() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(80, 0, 161, 159).unwrap();
    let color = |x: u16, y: u16, half: u16| [(x * 3) as u8, (y * 3) as u8, (half * 200) as u8];
    let mut cells: Vec<_> = (0..80u16)
        .flat_map(|x| (0..80u16).map(move |y| (x, y)))
        .map(|(x, y)| NativeRadarCellColors {
            cell: (x, y),
            left: color(x, y, 0),
            right: color(x, y, 1),
        })
        .collect();
    let mut surface = NativeRadarTerrainSurface::new(
        geometry,
        cells.clone(),
        BTreeMap::new(),
        1.0,
        Default::default(),
    );
    let mut overrides = BTreeMap::new();
    let updates = [
        ((0, 0), [9, 9, 9], None),
        ((79, 0), [1, 2, 3], Some([200, 10, 10])),
        ((0, 79), [4, 5, 6], None),
        ((40, 40), [7, 8, 9], Some([10, 200, 10])),
        ((40, 40), [7, 8, 9], None),
        ((79, 79), [250, 250, 250], None),
    ];
    for (cell, left, override_color) in updates {
        let base = NativeRadarCellColors {
            cell,
            left,
            right: [left[2], left[1], left[0]],
        };
        assert!(surface.set_cell_states([NativeRadarCellUpdate {
            base,
            override_color,
        }]));
        *cells.iter_mut().find(|known| known.cell == cell).unwrap() = base;
        match override_color {
            Some(color) => overrides.insert(cell, color),
            None => overrides.remove(&cell),
        };
    }
    let full = NativeRadarTerrainSurface::new(geometry, cells, overrides, 1.0, Default::default());
    assert_eq!(surface.raw_rgb(), full.raw_rgb());
    assert_eq!(surface.generated_rgb565(), full.generated_rgb565());
}

#[test]
fn a_changed_left_edge_cell_writes_its_right_colour_one_pixel_on() {
    let geometry = NativeRadarSurfaceGeometry::from_raw_rect(0, 0, 4, 2).unwrap();
    let cells = [(0, 1), (1, 0)].map(|cell| NativeRadarCellColors {
        cell,
        left: [cell.0 as u8, 10, 0],
        right: [cell.0 as u8, 20, 0],
    });
    let (edge, neighbour) = (cells[0], cells[1]);
    assert_eq!(geometry.cell_to_raw_pixel(edge.cell), (-1, 1));
    assert_eq!(geometry.cell_to_raw_pixel(neighbour.cell), (1, 1));
    let mut surface = NativeRadarTerrainSurface::new(
        geometry,
        cells.to_vec(),
        BTreeMap::new(),
        1.0,
        Default::default(),
    );
    assert_eq!(&surface.raw_rgb()[4..6], &[edge.right, neighbour.left]);
    let changed = NativeRadarCellColors {
        right: [99, 99, 99],
        ..edge
    };
    assert!(surface.set_cell_states([NativeRadarCellUpdate {
        base: changed,
        override_color: None,
    }]));
    assert_eq!(&surface.raw_rgb()[4..6], &[edge.right, [99, 99, 99]]);
}

#[test]
fn shroud_cells_follow_the_raised_lattice() {
    let mut grid = crate::map::resolved_terrain::test_grid(8, 8, |rx, ry| {
        crate::map::resolved_terrain::test_flat_cell(rx, ry)
    });
    for (cell, level) in [((5, 5), 2), ((6, 6), 3), ((0, 0), 2)] {
        grid.cell_mut_for_test(cell.0, cell.1).unwrap().level = level;
    }
    let pack = |(rx, ry): (u32, u32)| rx | ry << 16;
    let lattice = RadarShroudLattice::new(&grid);
    assert_eq!(
        lattice.texels(&[
            pack((5, 5)),
            pack((6, 6)),
            pack((2, 3)),
            pack((0, 0)),
            pack((20, 20))
        ]),
        vec![
            [pack((4, 4)), NO_CELL],
            [pack((4, 4)), pack((5, 5))],
            [pack((2, 3)), NO_CELL],
            [DUMMY_CELL, NO_CELL],
            [DUMMY_CELL, NO_CELL],
        ]
    );
}
