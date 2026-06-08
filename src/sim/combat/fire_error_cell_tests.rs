use super::{bridge_scene, rules};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid, test_flat_cell};
use crate::sim::combat::TargetKind;
use crate::sim::combat::fire_error::{CellFacts, FireQuery, FirerCell};
use crate::sim::combat::fire_error_world::{FireSubject, WorldQuery};
use crate::sim::components::DriveCoord;
use crate::sim::movement::ground_pose::query_object_cell;
use crate::util::fixed_math::SimFixed;
use serde::Deserialize;

#[derive(Deserialize)]
struct CellInput {
    xy: [i16; 2],
    land: i32,
    flags: u32,
}

#[derive(Deserialize)]
struct Input {
    name: String,
    xyz: [i32; 3],
    marked: u8,
    mapped_cells: Vec<CellInput>,
    dummy: CellInput,
}

#[derive(Deserialize)]
struct Row {
    input: Input,
    identity: String,
    land: i32,
    flags: u32,
    dummy_xy: [i16; 2],
}

#[derive(Deserialize)]
struct Corpus {
    rows: Vec<Row>,
}

fn terrain(input: &Input) -> ResolvedTerrainGrid {
    let width = input
        .mapped_cells
        .iter()
        .map(|cell| cell.xy[0] as u16)
        .max()
        .unwrap()
        + 1;
    let height = input
        .mapped_cells
        .iter()
        .map(|cell| cell.xy[1] as u16)
        .max()
        .unwrap()
        + 1;
    let mut cells: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| test_flat_cell(x, y)))
        .collect();
    for cell in &input.mapped_cells {
        let index = cell.xy[1] as usize * usize::from(width) + cell.xy[0] as usize;
        cells[index].land_type = cell.land as u8;
        cells[index].bridge_facts.raw_flags = cell.flags;
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
    terrain.test_set_native_allocated_cells(
        &input
            .mapped_cells
            .iter()
            .map(|cell| (cell.xy[0] as u16, cell.xy[1] as u16))
            .collect::<Vec<_>>(),
    );
    reset_dummy(&terrain, &input.dummy);
    terrain
}

fn reset_dummy(terrain: &ResolvedTerrainGrid, input: &CellInput) {
    let dummy = terrain.shared_cell_dummy();
    dummy.stamp_coord(i32::from(input.xy[0]), i32::from(input.xy[1]));
    dummy.test_set_land_type(input.land);
    dummy.write_raw_flags(input.flags);
}

#[derive(Deserialize)]
struct EarlyInput {
    initial_dummy_xy: [i16; 2],
    target_xyz: [i32; 3],
}

#[derive(Deserialize)]
struct EarlyRow {
    name: String,
    supplied: EarlyInput,
    result: i32,
    retained_center: Vec<String>,
    dummy_xy: [i16; 2],
}

#[derive(Deserialize)]
struct CenterRow {
    name: String,
    input_xy: [i16; 2],
    center_xyz: [i32; 3],
    receiver: String,
    identity: String,
    dummy_xy: [i16; 2],
}

#[derive(Deserialize)]
struct BoundaryCorpus {
    rows: Vec<EarlyRow>,
    cell_centers: Vec<CenterRow>,
}
