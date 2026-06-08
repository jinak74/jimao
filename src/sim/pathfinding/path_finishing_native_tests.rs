use super::*;
use crate::util::native_x87::NativeF64Bits;
use serde_json::{Value, json};
use std::cell::RefCell;

struct TranscriptContext<'a> {
    row: &'a Value,
    entries: Vec<&'a Value>,
    next_entry: RefCell<usize>,
    events: RefCell<Vec<Value>>,
    dummy_coord: RefCell<PackedCell>,
}

#[derive(Clone, Copy, Debug)]
enum FixtureCell {
    Real(PackedCell),
    Dummy,
}

fn coord(value: &Value) -> PackedCell {
    (
        value[0].as_i64().unwrap() as i16,
        value[1].as_i64().unwrap() as i16,
    )
}

fn outer_event(event: &Value) -> Option<Value> {
    let caller = event["caller"].as_str().unwrap();
    match event["pc"].as_str().unwrap() {
        "005657a0" if caller.starts_with("0042b") || caller.starts_with("0042c") => {
            Some(json!(["cell", event["xy"]]))
        }
        "0073f0a0" => Some(json!([
            "entry",
            event["xy"],
            event["direction"],
            event["height"],
            event["previous"],
            event["arg5"]
        ])),
        "0056bcd0" => Some(json!(["threat", event["xy"]])),
        _ => None,
    }
}

impl TranscriptContext<'_> {
    fn cell_row(&self, cell: PackedCell) -> Option<&Value> {
        self.row["input"]["cells"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| coord(r) == cell))
    }

    fn cell_coord(&self, cell: FixtureCell) -> PackedCell {
        match cell {
            FixtureCell::Real(coord) => coord,
            FixtureCell::Dummy => *self.dummy_coord.borrow(),
        }
    }

    fn lookup(&self, requested: PackedCell) -> FixtureCell {
        let index = i32::from(requested.1) * 512 + i32::from(requested.0);
        if (0..0x40000).contains(&index) {
            let allocated = ((index % 512) as i16, (index / 512) as i16);
            let missing = self.row["input"]["missing_cells"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|r| coord(r) == allocated));
            if allocated.0 < 32 && allocated.1 < 32 && !missing {
                return FixtureCell::Real(allocated);
            }
        }
        *self.dummy_coord.borrow_mut() = requested;
        FixtureCell::Dummy
    }
}

impl PathFinishingContext for TranscriptContext<'_> {
    type Cell = FixtureCell;

    fn get_cell(&self, cell: PackedCell) -> Self::Cell {
        self.events.borrow_mut().push(json!(["cell", cell]));
        self.lookup(cell)
    }

    fn ground_level(&self, cell: Self::Cell) -> i32 {
        match cell {
            FixtureCell::Real(coord) => self
                .cell_row(coord)
                .map_or(0, |r| r[2].as_i64().unwrap() as u8 as i8 as i32),
            FixtureCell::Dummy => {
                self.row["input"]["dummy"]["level"].as_i64().unwrap_or(0) as u8 as i8 as i32
            }
        }
    }

    fn flags(&self, cell: Self::Cell) -> u32 {
        match cell {
            FixtureCell::Real(coord) => self
                .cell_row(coord)
                .map_or(0, |r| r[3].as_u64().unwrap() as u32),
            FixtureCell::Dummy => self.row["input"]["dummy"]["flags"].as_u64().unwrap_or(0) as u32,
        }
    }

    fn can_enter(&self, cell: Self::Cell, direction: i32, height: i32) -> Result<u8, String> {
        let mut next = self.next_entry.borrow_mut();
        let event = self
            .entries
            .get(*next)
            .ok_or_else(|| format!("unexpected extra entry {cell:?}/{direction}/{height}"))?;
        let actual = json!(["entry", self.cell_coord(cell), direction, height, 0, 1]);
        assert_eq!(
            Some(actual.clone()),
            outer_event(event),
            "{} entry{}",
            self.row["input"]["name"],
            *next
        );
        self.events.borrow_mut().push(actual);
        if !event["before"].is_null() {
            assert_eq!(
                event["before"]["identity"],
                match cell {
                    FixtureCell::Real(_) => "real",
                    FixtureCell::Dummy => "dummy",
                }
            );
            assert_eq!(event["before"]["level"], self.ground_level(cell));
            assert_eq!(event["before"]["flags"], self.flags(cell));

            *self.dummy_coord.borrow_mut() = coord(&event["after"]["dummy_coord"]);
        }
        *next += 1;
        Ok(event["returned"].as_u64().unwrap() as u8)
    }

    fn house_threat(&self, cell: PackedCell) -> Result<i32, String> {
        self.events.borrow_mut().push(json!(["threat", cell]));
        self.lookup(cell);
        Ok(self.row["input"]["threat"].as_i64().unwrap_or(0) as i32)
    }

    fn threat_coefficient(&self) -> Result<NativeF64Bits, String> {
        if let Some(bits) = self.row["input"]["coefficient_bits"].as_str() {
            return Ok(NativeF64Bits::from_bits(
                u64::from_str_radix(bits, 16).unwrap(),
            ));
        }
        Ok(NativeF64Bits::from_bits(
            self.row["input"]["coefficient"]
                .as_f64()
                .unwrap_or(0.0)
                .to_bits(),
        ))
    }

    fn tube_exit(&self, cell: Self::Cell) -> Option<PackedCell> {
        let FixtureCell::Real(cell) = cell else {
            return None;
        };
        self.row["input"]["tubes"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| coord(&r["cell"]) == cell))
            .map(|r| coord(&r["exit"]))
    }
}
