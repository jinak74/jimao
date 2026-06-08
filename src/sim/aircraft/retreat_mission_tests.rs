use super::*;
use serde_json::{Value, json};

fn edge_index(edge: Edge) -> u8 {
    match edge {
        Edge::North => 0,
        Edge::East => 1,
        Edge::South => 2,
        Edge::West => 3,
    }
}

struct Recorder {
    pick: (u16, u16),
    calls: Vec<Value>,
}

impl RetreatHost for Recorder {
    fn edge_cell(&mut self, edge: Edge) -> Option<(u16, u16)> {
        self.calls.push(json!([
            "pick_cell_on_edge",
            edge_index(edge),
            "empty_cell",
            "empty_cell",
            4,
            1,
            0
        ]));
        Some(self.pick)
    }

    fn assign_destination(&mut self, cell: Option<(u16, u16)>) {
        let cell = cell.map(|(x, y)| json!(["cell", x as i16, y as i16]));
        if let Some(cell) = &cell {
            self.calls.push(json!(["map_cell", [cell[1], cell[2]]]));
        }
        self.calls.push(json!(["assign_destination", cell, 1]));
    }
}
