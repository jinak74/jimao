use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::Value;

use crate::map::rmg::grid::{CellRef, GridCell, RmgGrid};
use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;
use crate::map::theater::{RmgTileKeys, TheaterCliffRanges};
use crate::rng_continuation::MapGenRngContinuation;

use super::shore::{BlockPlacement, PlacementResult, SubTile, TileBlock, TileBlocks};
use super::{cliff_materialization, cliff_variants, island_passes, shore};

type Placement = (i32, (i32, i32), bool, bool);

thread_local! {

    static PLACEMENTS: RefCell<Option<Vec<Placement>>> = const { RefCell::new(None) };
}

pub(super) fn observe_placement(tile: i32, origin: (i32, i32), result: &PlacementResult) {
    PLACEMENTS.with_borrow_mut(|log| {
        if let Some(log) = log {
            log.push((tile, origin, result.complete, result.admitted));
        }
    });
}

fn number(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}
fn bytes(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}
fn word(raw: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(raw[offset..offset + 4].try_into().unwrap())
}
pub(super) fn native_state(doc: &Value, index: &Value) -> MapGenRngContinuation {
    let raw = bytes(
        doc["rng_states_hex"][index.as_u64().unwrap() as usize]
            .as_str()
            .unwrap(),
    );
    assert_eq!(raw.len(), 0x3f4);
    let state = std::array::from_fn(|i| word(&raw, 12 + 4 * i));
    MapGenRngContinuation::from_native_parts(
        raw[0],
        state,
        word(&raw, 4) as usize,
        word(&raw, 8) as usize,
    )
}
fn compare_rng(doc: &Value, row: &Value, rng: RmgRng) {
    let mut stream = rng_from_before(doc, row);
    for draw in row["raw_draws"].as_array().unwrap() {
        assert_eq!(
            draw["stream"], "mapgen",
            "{}: original draw stream",
            row["id"]
        );
        assert_eq!(
            stream.next_u32(),
            draw["word"].as_u64().unwrap() as u32,
            "{}: ordered raw draw",
            row["id"]
        );
    }
    let actual = rng.into_continuation().into_native_parts();
    let expected = native_state(doc, &row["after_rng"]["mapgen"]).into_native_parts();
    assert_eq!(actual, expected, "{}: full MapGen state/cursor", row["id"]);
    assert_eq!(
        stream.into_continuation().into_native_parts(),
        expected,
        "{}: native raw draw count/order",
        row["id"]
    );
    for stream in ["main", "scenario"] {
        assert_eq!(
            row["before_rng"][stream], row["after_rng"][stream],
            "{}: unexpected {stream} draw",
            row["id"]
        );
    }
}
fn rng_from_before(doc: &Value, row: &Value) -> RmgRng {
    RmgRng::from_native_control(native_state(doc, &row["before_rng"]["mapgen"]))
}

pub(super) fn ranges(doc: &Value, input: &Value) -> TheaterCliffRanges {
    let mut globals = doc["inputs"]["family_globals"].as_object().unwrap().clone();
    if input["all_unset"] == true {
        for value in globals.values_mut() {
            *value = Value::from(u32::MAX);
        }
    }
    if let Some(overrides) = input["family_globals"].as_object() {
        for (key, value) in overrides {
            globals.insert(key.clone(), value.clone());
        }
    }
    let base = |address: &str| u16::try_from(number(&globals[address])).ok();
    TheaterCliffRanges {
        cliff_set: base("00AA1020"),
        cliff_ramps: base("00ABBEBC"),
        water_cliffs: base("00AA101C"),
        destroyable_cliffs: base("00ABC2C8"),
        bridge_set: base("00AA0E28"),
        wood_bridge_set: base("00ABAD1C"),
        water_caves: base("00ABAD24"),
        waterfall_east: base("00AA073C"),
        waterfall_west: base("00ABB110"),
        waterfall_north: base("00AA10A0"),
        waterfall_south: base("00AA1050"),
    }
}

pub(super) struct Blocks(BTreeMap<i32, TileBlock>);
impl TileBlocks for Blocks {
    fn block(&self, tile: i32) -> Option<&TileBlock> {
        self.0.get(&tile)
    }
}
pub(super) fn blocks(doc: &Value) -> Blocks {
    Blocks(
        doc["inputs"]["registered_tiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tile| {
                let subtiles = tile["subtiles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| {
                        if s.is_null() {
                            None
                        } else {
                            Some(SubTile {
                                height: number(&s["height"]) as u8,
                                terrain: number(&s["terrain"]) as u8,
                                slope: number(&s["slope"]) as u8,
                            })
                        }
                    })
                    .collect();
                (
                    number(&tile["tile"]),
                    TileBlock {
                        width: number(&tile["width"]),
                        height: number(&tile["height"]),
                        subtiles,
                    },
                )
            })
            .collect(),
    )
}
fn xy(value: &Value) -> (i32, i32) {
    (number(&value[0]), number(&value[1]))
}
fn cell_fields(cell: GridCell) -> (i32, u8, u8, u8) {
    (cell.tile, cell.sub_tile, cell.level, cell.slope)
}

fn native_fields(value: &Value) -> (i32, u8, u8, u8) {
    (
        number(&value["tile"]),
        number(&value["subtile"]) as u8,
        number(&value["level"]) as u8,
        number(&value["slope"]) as u8,
    )
}

fn border(grid: &RmgGrid) -> ((i32, u8, u8, u8), (i32, i32)) {
    (
        cell_fields(*grid.ref_cell(CellRef::Border)),
        grid.border_coord(),
    )
}
fn native_border(value: &Value) -> ((i32, u8, u8, u8), (i32, i32)) {
    (native_fields(value), xy(&value["coords"]))
}
