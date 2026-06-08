use super::{CellFields, CellReader, DamageHost, dispatch, select_driver};
use crate::sim::bridge_state::DispatchPath;
use crate::sim::rng::SimRng;
use serde_json::{Value, json};

fn int(case: &Value, key: &str, default: i32) -> i32 {
    case.get(key)
        .and_then(Value::as_i64)
        .map_or(default, |value| value as i32)
}

fn boolean(case: &Value, key: &str, default: bool) -> bool {
    case.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn path_name(path: DispatchPath) -> &'static str {
    match path {
        DispatchPath::HighStateMachine => "A",
        DispatchPath::LowStateMachine => "B",
        DispatchPath::LowDirect => "C",
        DispatchPath::HighDirect => "D",
    }
}

struct Host<'a> {
    input: &'a Value,
    fields: [CellFields; 2],
    rng: SimRng,
    events: Vec<Value>,
    calls: Vec<&'static str>,
    counts: [usize; 4],
}

impl<'a> Host<'a> {
    fn new(input: &'a Value) -> Self {
        Self {
            input,
            fields: [
                CellFields {
                    flags: int(input, "flags", 0x100) as u32,
                    tile: int(input, "tile", -1),
                    overlay: int(input, "overlay", -1),
                    level: int(input, "level", 0) as u8,
                    fixed_deck_z: None,
                },
                CellFields {
                    flags: 0,
                    tile: -1,
                    overlay: int(input, "anchor_overlay", 0x18),
                    level: 0,
                    fixed_deck_z: None,
                },
            ],
            rng: SimRng::new(int(input, "seed", 31) as u64),

            events: vec![json!({"kind": "lookup", "coord": [10, 20]})],
            calls: Vec::new(),
            counts: [0; 4],
        }
    }
}

impl CellReader for Host<'_> {
    type Cell = usize;

    fn fields(&self, cell: Self::Cell) -> CellFields {
        self.fields[cell]
    }

    fn resolve_anchor(&mut self, cell: Self::Cell) -> Option<Self::Cell> {
        let anchor = if self.fields[cell].flags & 0x80 != 0 {
            cell
        } else {
            1
        };
        self.events.push(json!({
            "kind": "lookup", "coord": if anchor == 0 { [10, 20] } else { [9, 20] }
        }));
        Some(anchor)
    }

    fn tile_bases(&self) -> [i32; 2] {
        [
            int(self.input, "bridge_base", 1000),
            int(self.input, "wood_base", 2000),
        ]
    }

    fn middle_tiles(&self) -> Option<[i32; 2]> {
        Some([20, 40])
    }
}

impl DamageHost for Host<'_> {
    fn roll_strength(&mut self) -> i32 {
        let high = int(self.input, "strength", 1500);
        let result = self.rng.next_range_i32_inclusive(1, high);
        self.events
            .push(json!({"kind": "rng", "low": 1, "high": high, "result": result}));
        result
    }

    fn apply(&mut self, path: DispatchPath) -> bool {
        let block = path_name(path);
        let index = usize::from(block.as_bytes()[0] - b'A');
        let invocation = self.counts[index];
        self.counts[index] += 1;
        let returned = self.input["returns"][block]
            .as_array()
            .map(|returns| {
                returns[invocation.min(returns.len() - 1)]
                    .as_bool()
                    .unwrap()
            })
            .unwrap_or(false);
        self.calls.push(block);
        self.events
            .push(json!({"kind": "driver", "block": block, "returned": returned}));
        if let Some(mutations) = self.input["mutations"].as_array() {
            for mutation in mutations {
                if mutation["after_block"] != block
                    || int(mutation, "after_call", 0) as usize != invocation
                {
                    continue;
                }
                let target = usize::from(mutation["target"] != "cell");
                let value = mutation["value"].as_i64().unwrap() as i32;
                match mutation["field"].as_str().unwrap() {
                    "overlay" => self.fields[target].overlay = value,
                    "flags" => self.fields[target].flags = value as u32,
                    "tile" => self.fields[target].tile = value,
                    "level" => self.fields[target].level = value as u8,
                    field => panic!("unsupported native callback field {field}"),
                }
                let mut event = mutation.clone();
                event["kind"] = json!("supplied_callback_write");
                self.events.push(event);
            }
        }
        returned
    }

    fn detach(&mut self, cell: Self::Cell) {
        assert_eq!(cell, 0, "native keeps the original impact cell receiver");
        self.events
            .push(json!({"kind": "detach", "block": self.calls.last().unwrap()}));
    }

    fn dirty(&mut self, path: DispatchPath) {
        self.events
            .push(json!({"kind": "dirty", "block": path_name(path)}));
    }
}

fn semantic_events(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .filter_map(|event| {
            let mut event = event.clone();
            let fields = event.as_object_mut().unwrap();
            match fields["kind"].as_str().unwrap() {
                "project" => return None,
                "rng" => {

                    fields.remove("block");
                }
                "driver" => {
                    fields.remove("entry");
                    fields.remove("coord");
                }
                "dirty_rect" => {
                    fields.insert("kind".to_owned(), json!("dirty"));
                    fields.remove("rect");
                }
                _ => {}
            }
            Some(event)
        })
        .collect()
}
