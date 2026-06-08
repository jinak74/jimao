use super::*;
use serde_json::{Value, json};

fn building(name: &Value) -> Option<u64> {
    match name.as_str() {
        None => None,
        Some("bld_a") => Some(1),
        Some("bld_b") => Some(2),
        Some(other) => panic!("{other} is not one of the oracle's Buildings"),
    }
}

fn building_name(id: Option<u64>) -> Value {
    match id {
        None => Value::Null,
        Some(1) => json!("bld_a"),
        Some(2) => json!("bld_b"),
        Some(other) => panic!("building {other} is not one of the oracle's"),
    }
}

struct Recorder {
    input: Value,
    calls: Vec<Value>,
    state: u32,
    ready: i64,
    dock: Option<u64>,
}

impl Recorder {
    fn int(&self, key: &str) -> i32 {
        self.input[key].as_i64().unwrap() as i32
    }

    fn log(&mut self, call: Value) {
        self.calls.push(call);
    }
}

impl EnterHost for Recorder {
    fn height(&mut self) -> i32 {
        self.log(json!(["height"]));
        self.int("height")
    }

    fn airport_bound(&mut self) -> bool {
        self.input["airport_bound"].as_bool().unwrap()
    }

    fn nav_com(&mut self) -> EnterNav {
        match self.input["nav"].as_str() {
            None => EnterNav::None,
            Some("cell" | "unit") => EnterNav::Other,
            Some(_) => EnterNav::Building(building(&self.input["nav"]).unwrap()),
        }
    }

    fn building_here(&mut self) -> Option<u64> {
        self.log(json!(["building_here"]));
        building(&self.input["here"])
    }

    fn dock(&mut self) -> Option<u64> {
        self.dock
    }

    fn set_dock(&mut self, dock: Option<u64>) {
        self.log(json!(["set_dock", building_name(dock)]));
        self.dock = dock;
    }

    fn over_out(&mut self) {
        self.log(json!(["over_out"]));
    }

    fn queue(&mut self, mission: MissionType, start: bool) {
        self.log(json!(["queue", mission.id(), u8::from(start)]));
    }

    fn on_ground_layer(&mut self) -> bool {
        self.log(json!(["on_ground_layer"]));
        self.int("layer") == 2
    }

    fn docking(&mut self) -> bool {
        self.log(json!(["docking"]));
        self.int("docking") == 1
    }

    fn approach_pending_entry(&mut self) -> bool {
        self.log(json!(["approach_pending_entry"]));
        self.input["pending"].as_bool().unwrap()
    }

    fn enter_idle_mode(&mut self) {
        self.log(json!(["enter_idle_mode", 0, 1]));
    }

    fn state(&mut self) -> u32 {
        self.state
    }

    fn set_state(&mut self, state: u32) {
        self.log(json!(["set_state", state as i32]));
        self.state = state;
    }

    fn set_transition_ready(&mut self, ready: bool) {
        self.log(json!(["set_transition_ready", u8::from(ready)]));
        self.ready = i64::from(ready);
    }

    fn in_radio_contact(&mut self) -> bool {
        self.log(json!(["in_radio_contact"]));
        self.input["radio"].as_bool().unwrap()
    }

    fn status(&mut self) -> i32 {
        self.log(json!(["status"]));
        self.int("status")
    }

    fn nothing_queued(&mut self) -> bool {
        self.int("queued") == -1
    }

    fn clear_destination(&mut self) {
        self.log(json!(["clear_destination", 1]));
    }

    fn step_toward_nav_com(&mut self) {
        self.log(json!(["step_toward_nav_com"]));
    }

    fn dock_now(&mut self) -> i32 {
        self.log(json!(["dock_now"]));
        self.int("dock_now")
    }

    fn board_contact(&mut self) {
        self.log(json!(["limbo"]));
        self.log(json!(["add_passenger", "contact", "aircraft"]));
    }

    fn deliver_cargo(&mut self) -> bool {
        false
    }
}

fn collapse_rewrites(calls: &[Value]) -> Vec<Value> {
    let mut collapsed: Vec<Value> = Vec::new();
    for call in calls {
        let write = matches!(
            call[0].as_str(),
            Some("set_state" | "set_transition_ready" | "set_dock")
        );
        if !(write && collapsed.last() == Some(call)) {
            collapsed.push(call.clone());
        }
    }
    collapsed
}
