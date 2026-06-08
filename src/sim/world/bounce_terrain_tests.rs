use super::*;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::sim::bounce::{BounceOutcome, BounceState};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::sim_object_admission::emit_debris_voxel;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use serde_json::Value;

#[path = "bounce_cliff_tests.rs"]
mod cliff_tests;

fn terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        tileset_index: None,
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

fn body(case: &Value) -> BounceState {
    let floats = |name: &str| {
        std::array::from_fn(|i| {
            NativeF32Bits::from_bits((case[name][i].as_f64().unwrap() as f32).to_bits())
        })
    };
    BounceState::from_native_for_test(
        NativeF64Bits::from_bits(case["elasticity"].as_f64().unwrap().to_bits()),
        NativeF64Bits::from_bits(case["gravity"].as_f64().unwrap().to_bits()),
        NativeF64Bits::POSITIVE_ZERO,
        floats("position"),
        floats("velocity"),
        IDENTITY,
        IDENTITY,
    )
}

const IDENTITY: [NativeF32Bits; 4] = [
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::ONE,
];
fn fixture(case: &Value) -> Simulation {
    let rows = case["cells"].as_array().unwrap();
    let width = rows
        .iter()
        .map(|c| c[0].as_u64().unwrap() as u16 + 1)
        .max()
        .unwrap_or(1);
    let height = rows
        .iter()
        .map(|c| c[1].as_u64().unwrap() as u16 + 1)
        .max()
        .unwrap_or(1);
    let mut cells: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| terrain_cell(x, y)))
        .collect();
    let mut allocated = Vec::new();
    let mut overlays = OverlayGrid::new(width, height);
    for row in rows {
        let x = row[0].as_u64().unwrap() as u16;
        let y = row[1].as_u64().unwrap() as u16;
        let mut cell = terrain_cell(x, y);
        cell.level = row[2].as_i64().unwrap() as u8;
        cell.slope_type = row[3].as_u64().unwrap() as u8;
        cell.bridge_facts.raw_flags = row[4].as_u64().unwrap() as u32;

        cell.has_bridge_deck =
            cell.bridge_facts.raw_flags & 256 != 0 || row[5].as_i64() == Some(237);
        let overlay = row[5].as_i64().unwrap();
        overlays.cell_mut_for_test(x, y).overlay_id = (overlay >= 0).then_some(overlay as u8);
        cells[usize::from(y) * usize::from(width) + usize::from(x)] = cell;
        allocated.push((x, y));
    }
    let mut grid = ResolvedTerrainGrid::from_cells(width, height, cells);
    grid.test_set_native_allocated_cells(&allocated);
    grid.test_set_dummy_cell_level_slope(
        case["dummy_level"].as_i64().unwrap() as i8,
        case["dummy_slope"].as_u64().unwrap() as u8,
    );
    grid.shared_cell_dummy()
        .set_bridge_flags_0x1180(case["dummy_flags"].as_u64().unwrap() as u32);
    grid.shared_cell_dummy().stamp_coord(1234, -2345);
    let mut sim = Simulation::new();
    *sim.resolved_terrain = Some(grid);
    *sim.overlay_grid = Some(overlays);
    if let Some(objects) = case["objects"].as_array() {
        for kind in objects {
            let name = kind.as_str().unwrap();
            let id = sim.substrate.allocate_stable_id();
            let owner = sim.interner.intern("Neutral");
            let type_ref = sim.interner.intern(name);
            let category = if name == "nonbuilding" {
                EntityCategory::Unit
            } else {
                EntityCategory::Structure
            };
            let entity = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                id,
                0,
                0,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                type_ref,
                category,
                0,
                0,
                false,
            );
            sim.substrate.entities.insert(entity);
            sim.occupancy_mut().add(
                0,
                0,
                id,
                MovementLayer::Ground,
                None,
                crate::sim::occupancy::CellListInsertion::from_category(category),
            );
        }
    }
    sim
}
fn fixture_overlay_types() -> String {
    let name = |index: usize| match index {
        0 => "GASAND".to_owned(),
        2 => "GAWALL".to_owned(),
        26 => "NAWALL".to_owned(),
        237 => "BRIDGEB1".to_owned(),
        243 => "GAFWLL".to_owned(),
        _ => format!("OVERLAY{index}"),
    };
    let mut text = String::from("[OverlayTypes]\n");
    for index in 0..=243 {
        text.push_str(&format!("{index}={}\n", name(index)));
    }
    for wall in ["GASAND", "GAWALL", "NAWALL", "GAFWLL"] {
        text.push_str(&format!("[{wall}]\nWall=yes\n"));
    }
    text
}

fn fixture_rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(&crate::rules::ini_parser::IniFile::from_str(&format!(
        "{}[BuildingTypes]\n0=building\n1=undeploy\n2=large_undeploy\n[VehicleTypes]\n0=nonbuilding\n[building]\nName=Building\n[undeploy]\nUndeploysInto=nonbuilding\n[large_undeploy]\nUndeploysInto=nonbuilding\n[nonbuilding]\nSpeed=5\n[VoxelAnims]\n0=TIRE\n[TIRE]\nElasticity=0.8\nMinZVel=28\nMaxZVel=32\nMaxXYVel=10\nDuration=150\n", fixture_overlay_types())), &crate::rules::ini_parser::IniFile::from_str("[building]\nFoundation=1x1\n[undeploy]\nFoundation=1x1\n[large_undeploy]\nFoundation=2x2\n")).unwrap()
}
struct RecordingTerrain<'a> {
    inner: ResolvedBounceTerrain<'a>,
    events: std::cell::RefCell<Vec<Value>>,
}
impl RecordingTerrain<'_> {
    fn query(&self, address: &str, c: IVec3) {
        self.events
            .borrow_mut()
            .push(serde_json::json!([address, c.x, c.y, c.z]));
    }
}
impl<'a> BounceTerrain for RecordingTerrain<'a> {
    type Cell = CellRef<'a>;
    fn select_cell(&self, c: IVec3) -> Self::Cell {
        self.query("0x565730", c);
        self.inner.select_cell(c)
    }
    fn ground_height_leptons(&self, c: IVec3) -> i32 {
        self.query("0x578080", c);
        self.inner.ground_height_leptons(c)
    }
    fn selected_is_bridge(&self, c: &Self::Cell) -> bool {
        self.inner.selected_is_bridge(c)
    }
    fn cell_height_level(&self, c: IVec3) -> i32 {
        self.query("0x565730", c);
        self.inner.cell_height_level(c)
    }
    fn ramp(&self, c: IVec3) -> u8 {
        self.query("0x565730", c);
        self.inner.ramp(c)
    }
    fn cliff_face_direction(&self, c: IVec3, previous: IVec3) -> Option<u8> {
        self.inner.cliff_face_direction(c, previous)
    }
    fn is_water(&self, c: IVec3) -> bool {
        self.query("0x565730", c);
        self.inner.is_water(c)
    }
    fn has_bounce_surface(&self, c: &Self::Cell) -> bool {
        let (x, y, dummy, has_building) = match c {
            CellRef::Dummy { cell } => {
                let (x, y) = cell.snapshot().coord;
                (x, y, true, false)
            }
            CellRef::Real(cell) => {
                let has = self
                    .inner
                    .occupancy
                    .first_building_on_layer(cell.rx, cell.ry, MovementLayer::Ground)
                    .is_some();
                (i32::from(cell.rx), i32::from(cell.ry), false, has)
            }
        };
        self.events
            .borrow_mut()
            .push(serde_json::json!(["0x47c520", x, y, dummy]));
        if !has_building {
            self.events
                .borrow_mut()
                .push(serde_json::json!(["0x480510", x, y, dummy]));
        }
        self.inner.has_bounce_surface(c)
    }
}

const FLIGHT_CENTER: i32 = 100;

fn flight_sim(terrain_name: &str, center: i32) -> Simulation {
    const RADIUS: i32 = 12;
    let level = |x: i32, y: i32| {
        let ring = (x - center).abs().max((y - center).abs());
        match terrain_name {
            "flat0" => 0,
            "flat2" => 2,
            "mesa" => 4 * u8::from(ring <= 1),
            "pit" => 4 * u8::from(ring > 2),
            other => panic!("unknown terrain {other}"),
        }
    };
    let size = (center + RADIUS + 1) as u16;
    let mut cells: Vec<_> = (0..size)
        .flat_map(|y| (0..size).map(move |x| terrain_cell(x, y)))
        .collect();
    let mut allocated = Vec::new();
    for y in center - RADIUS..=center + RADIUS {
        for x in center - RADIUS..=center + RADIUS {
            let cell = &mut cells[y as usize * usize::from(size) + x as usize];
            cell.level = level(x, y);
            allocated.push((x as u16, y as u16));
        }
    }
    let mut grid = ResolvedTerrainGrid::from_cells(size, size, cells);
    grid.test_set_native_allocated_cells(&allocated);
    grid.test_set_dummy_cell_level_slope(0, 0);
    let mut sim = Simulation::new();
    *sim.resolved_terrain = Some(grid);
    *sim.overlay_grid = Some(OverlayGrid::new(size, size));
    sim
}

fn hex_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
        .collect()
}

fn native_body(bytes: &[u8]) -> BounceState {
    let f64_at = |at: usize| {
        NativeF64Bits::from_bits(u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()))
    };
    let f32_at = |at: usize| {
        NativeF32Bits::from_bits(u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()))
    };
    BounceState::from_native_for_test(
        f64_at(0),
        f64_at(8),
        f64_at(0x10),
        std::array::from_fn(|axis| f32_at(0x18 + axis * 4)),
        std::array::from_fn(|axis| f32_at(0x24 + axis * 4)),
        std::array::from_fn(|i| f32_at(0x30 + i * 4)),
        std::array::from_fn(|i| f32_at(0x40 + i * 4)),
    )
}

fn outcome_code(outcome: BounceOutcome) -> i64 {
    match outcome {
        BounceOutcome::Falling => 0,
        BounceOutcome::Bounced => 1,
        BounceOutcome::Stopped => 2,
    }
}

#[path = "meteor_numeric_tests.rs"]
mod meteor_tests;
