use super::*;
use serde_json::{Value, json};

const DOCK: u64 = 1;

fn facts(input: &Value) -> GuardFacts {
    let int = |key: &str| input[key].as_i64().unwrap() as i32;
    let flag = |key: &str| input[key].as_bool().unwrap();
    GuardFacts {
        height: int("height"),
        flight_level: int("flight_level"),
        team: flag("team"),
        nav_com: flag("nav_com"),
        weapon: flag("weapon"),
        armed: flag("armed"),
        ammo: int("ammo"),
        type_ammo: int("type_ammo"),
        human: flag("human"),
    }
}

struct Recorder {
    input: Value,
    calls: Vec<Value>,
    ready: i64,
}

impl Recorder {
    fn flag(&self, key: &str) -> bool {
        self.input[key].as_bool().unwrap()
    }

    fn int(&self, key: &str) -> i32 {
        self.input[key].as_i64().unwrap() as i32
    }

    fn log(&mut self, call: Value) {
        self.calls.push(call);
    }
}

impl GuardHost for Recorder {
    fn set_transition_ready(&mut self) {
        self.log(json!(["set_transition_ready", 1]));
        self.ready = 1;
    }

    fn queue(&mut self, mission: MissionType) {
        self.log(json!(["queue", mission.id(), 0]));
    }

    fn rate(&mut self) -> i32 {
        self.log(json!(["rate"]));
        self.int("rate")
    }

    fn assign_own_cell(&mut self) {
        self.log(json!(["assign_own_cell", 1]));
    }

    fn enter_idle_mode(&mut self) {
        self.log(json!(["enter_idle_mode", 0, 1]));
    }

    fn in_radio_contact(&mut self) -> bool {
        self.log(json!(["in_radio_contact"]));
        !self.input["contact"].is_null()
    }

    fn find_dock(&mut self) -> Option<u64> {
        self.log(json!(["find_dock", "type_dock", 0, 0]));
        self.flag("dock").then_some(DOCK)
    }

    fn assign_dock(&mut self, dock: u64) {
        assert_eq!(dock, DOCK);
        self.log(json!(["assign_dock", "dock", 1]));
    }

    fn clear_target(&mut self) {
        self.log(json!(["clear_target"]));
    }

    fn contact_reloads(&mut self) -> bool {
        self.log(json!(["contact_reloads"]));
        self.input["contact"] == "reload"
    }

    fn target(&mut self) -> bool {
        self.log(json!(["target"]));
        self.flag("target")
    }

    fn attack_bridge_unit(&mut self) {
        self.log(json!(["attack_bridge_unit"]));
        if self.flag("bridge_unit") {
            self.log(json!(["assign_target", "bridge_unit"]));
            self.log(json!(["queue", MissionType::Attack.id(), 0]));
        }
    }

    fn in_air(&mut self) -> bool {
        self.log(json!(["in_air"]));
        self.flag("in_air")
    }

    fn jitter(&mut self) -> i32 {
        self.log(json!(["jitter", 0, 2]));
        self.int("jitter")
    }

    fn foot_guard(&mut self) -> i32 {
        self.log(json!(["foot_guard"]));
        self.int("foot")
    }

    fn foot_area_guard(&mut self) -> i32 {
        self.log(json!(["foot_area_guard"]));
        self.int("foot")
    }
}
