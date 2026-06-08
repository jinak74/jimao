use super::*;
use serde_json::{Value, json};

const DOCK: u64 = 0xD0C;

fn dock_name(dock: u64) -> Value {
    if dock == DOCK {
        json!("dock")
    } else {
        json!(dock)
    }
}

struct Recorder<'a> {
    input: &'a Value,
    calls: Vec<Value>,
    team: bool,
    state: i64,
    latch: i64,
}

impl Recorder<'_> {
    fn flag(&self, key: &str) -> bool {
        self.input[key].as_bool().unwrap()
    }

    fn mission(&self, key: &str) -> MissionId {
        MissionId::from_raw(self.input[key].as_i64().unwrap() as i32)
    }
}

impl IdleHost for Recorder<'_> {
    fn current(&mut self) -> MissionId {
        self.mission("current")
    }

    fn queued(&mut self) -> MissionId {
        self.mission("queued")
    }

    fn restore(&mut self) -> MissionId {
        self.calls.push(json!(["restore"]));

        self.mission("suspended")
    }

    fn restart_patrol(&mut self) {
        self.state = 0;
        self.latch = 0;
    }

    fn commence(&mut self) {
        self.calls.push(json!(["commence"]));
    }

    fn foot_enter_idle(&mut self) -> bool {
        self.calls.push(json!(["foot_enter_idle", 0, 1]));
        self.flag("foot")
    }

    fn team(&mut self) -> bool {
        self.team
    }

    fn team_entered_map(&mut self) -> bool {
        self.calls.push(json!(["has_entered_map"]));
        self.flag("entered")
    }

    fn leave_team(&mut self) {
        self.calls.push(json!(["remove_member", -1, 0]));
        self.team = false;
    }

    fn target(&mut self) -> bool {
        self.flag("target")
    }

    fn nav_com(&mut self) -> bool {
        self.flag("nav_com")
    }

    fn in_air(&mut self) -> bool {
        self.calls.push(json!(["in_air"]));
        self.flag("high")
    }

    fn clear_target(&mut self) {
        self.calls.push(json!(["assign_target", null]));
    }

    fn clear_destination(&mut self) {
        self.calls.push(json!(["assign_destination", null, 1]));
    }

    fn find_dock(&mut self) -> Option<u64> {
        self.calls.push(json!(["dock_search", "type_dock", 0, 0]));
        self.flag("dock").then_some(DOCK)
    }

    fn hello(&mut self, dock: u64) -> bool {
        self.calls.push(json!([
            "transmit_message",
            RadioMessage::Hello as u8,
            dock_name(dock)
        ]));
        self.input["hello"].as_i64() == Some(i64::from(RadioResponse::Roger.code()))
    }

    fn assign_dock(&mut self, dock: u64) {
        self.calls
            .push(json!(["assign_destination", dock_name(dock), 1]));
    }

    fn assign_airfield(&mut self) {
        self.calls.push(json!(["nearest_airfield"]));
        self.calls
            .push(json!(["assign_destination", "airfield", 1]));
    }

    fn crash(&mut self) {
        self.calls.push(json!(["crash", null]));
    }

    fn in_radio_contact(&mut self) -> bool {
        self.calls.push(json!(["in_radio_contact"]));
        self.flag("radio")
    }

    fn queue(&mut self, mission: MissionType) {
        self.calls.push(json!(["queue_mission", mission.id(), 0]));
    }

    fn ready(&mut self) -> bool {
        self.calls.push(json!(["ready"]));
        self.flag("ready")
    }
}
