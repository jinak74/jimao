use super::*;
use serde_json::{Value, json};

struct Row {
    coord: Coord,
    tile: i32,
    sub: u8,
    flags: u32,
}

struct ControlHost {
    cells: Vec<Row>,
    dummy: Row,
    predicate: Vec<Option<bool>>,
    callback: Option<(Coord, i32)>,
    lookups: usize,
    trace: Vec<Value>,
}

impl ControlHost {
    fn row(&self, index: usize) -> &Row {
        self.cells.get(index).unwrap_or(&self.dummy)
    }

    fn row_mut(&mut self, index: usize) -> &mut Row {
        self.cells.get_mut(index).unwrap_or(&mut self.dummy)
    }
}

impl PavementHost for ControlHost {
    type Cell = usize;

    fn lookup(&mut self, requested: Coord) -> usize {
        self.lookups += 1;
        if self.lookups == 3
            && let Some((coord, tile)) = self.callback.take()
        {
            self.cells
                .iter_mut()
                .find(|row| row.coord == coord)
                .unwrap()
                .tile = tile;
            self.trace
                .push(json!({"kind":"entry_write","coord":coord,"tile":tile}));
        }
        let slot = i32::from(requested.1) * 512 + i32::from(requested.0);
        if (0..0x40000).contains(&slot)
            && let Some(index) = self
                .cells
                .iter()
                .position(|row| i32::from(row.coord.1) * 512 + i32::from(row.coord.0) == slot)
        {
            index
        } else {
            self.dummy.coord = requested;
            self.cells.len()
        }
    }

    fn tile(&self, cell: usize) -> i32 {
        self.row(cell).tile
    }
    fn flags(&self, cell: usize) -> u32 {
        self.row(cell).flags
    }

    fn write_flags(&mut self, cell: usize, flags: u32) {
        self.trace
            .push(json!({"kind":"flags","coord":self.row(cell).coord,"flags":flags}));
        self.row_mut(cell).flags = flags;
    }

    fn has_damaged_data(&mut self, cell: usize) -> bool {
        let row = self.row(cell);
        let sub = row.sub;
        self.trace
            .push(json!({"kind":"gate","tile":row.tile,"sub":sub}));
        self.predicate[usize::from(sub) % self.predicate.len()].unwrap_or(false)
    }

    fn initial_screen(&mut self, _: Coord, _: usize) {
        self.trace.push(json!({"kind":"screen"}));
    }
    fn radar(&mut self, cell: usize) {
        self.trace
            .push(json!({"kind":"radar","coord":self.row(cell).coord}));
    }
}

fn coord(row: &Value) -> Coord {
    (
        row[0].as_i64().unwrap() as i16,
        row[1].as_i64().unwrap() as i16,
    )
}
