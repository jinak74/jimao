use super::*;
use crate::map::playfield::PlayfieldBounds;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::mission::MissionType;
use crate::sim::rng::SimRng;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::append_house_base_building_for_test;
use crate::sim::world::edge_cell;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;
use serde_json::Value;

fn combinations(row: &Value) -> Vec<serde_json::Map<String, Value>> {
    let mut all = Vec::new();
    for cover in row["covers"].as_array().unwrap() {
        let mut partial = vec![row["input"].as_object().unwrap().clone()];
        for (axis, values) in cover.as_object().unwrap() {
            partial = partial
                .into_iter()
                .flat_map(|base| {
                    values.as_array().unwrap().iter().map(move |value| {
                        let mut next = base.clone();
                        next.insert(axis.clone(), value.clone());
                        next
                    })
                })
                .collect();
        }
        all.extend(partial);
    }
    all
}

fn field<'a>(
    input: &'a serde_json::Map<String, Value>,
    defaults: &'a Value,
    key: &str,
) -> &'a Value {
    input.get(key).unwrap_or(&defaults[key])
}

fn code(raw: i64) -> Option<FireError> {
    use FireError::*;
    Some(match raw {
        0 => Ok,
        1 => Ammo,
        2 => Facing,
        3 => Rearm,
        4 => Rotating,
        5 => Illegal,
        6 => Cant,
        7 => Moving,
        8 => Range,
        9 => Cloaked,
        10 => Busy,
        11 => MustDeploy,

        _ => return None,
    })
}

fn expected_events(row: &Value) -> Vec<&'static str> {
    row["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|call| {
            let name = call["call"].as_str().or(call["native"].as_str())?;
            Some(match name {
                "fire_error" => "fire_error",
                "is_close" => "is_close",
                "facing_set" => "facing_set",
                "fire_at" => "fire_at",
                "scatter" => "scatter",
                "assign_dest" => "assign_dest",
                "uncloak" => "uncloak",
                "random_ranged" => "draw",
                "select_weapon" | "get_weapon" | "strafe" | "fighter" => return None,
                other => panic!("unexpected strike call {other}"),
            })
        })
        .collect()
}

fn strike_rows(payload: &Value) -> impl Iterator<Item = &Value> {
    ["states", "extras", "epilogue", "state9_delay"]
        .into_iter()
        .flat_map(|family| payload[family].as_array().unwrap())
        .filter(|row| row["input"]["state"].as_u64().unwrap() != 10)
}

struct ExitReplay {
    edge: i64,
    rng: SimRng,
    bounds: PlayfieldBounds,
    events: Vec<String>,
}

impl ExitHost for ExitReplay {
    fn clear_target(&mut self) {
        self.events.push("set_target(null)".into());
    }
    fn assign_edge_destination(&mut self) {
        let edge = edge_cell::Edge::own_edge(self.edge as u8);
        let (rx, ry) =
            edge_cell::find_paradrop_edge_cell(Some(self.bounds), None, edge, &mut self.rng)
                .expect("an edge cell");
        self.events.push(format!("assign_dest({rx},{ry})"));
    }
    fn retreat(&mut self) {
        self.events.push("queue_mission(4,0)".into());
    }
    fn enter_idle_mode(&mut self) {
        self.events.push("enter_idle(0,1)".into());
    }
}

fn expected_exit_events(row: &Value) -> Vec<String> {
    let mut events = Vec::new();
    let mut cell = None;
    for call in row["calls"].as_array().unwrap() {
        match (call["call"].as_str(), call["native"].as_str()) {
            (_, Some("set_target")) => events.push("set_target(null)".into()),
            (_, Some("pick_edge")) => {
                let ret = &call["ret"];
                cell = Some((ret[0].as_i64().unwrap(), ret[1].as_i64().unwrap()));
            }
            (Some("assign_dest"), _) => {
                let (rx, ry) = cell.take().expect("the edge cell precedes its assignment");
                events.push(format!("assign_dest({rx},{ry})"));
            }
            (Some("queue_mission"), _) => events.push("queue_mission(4,0)".into()),
            (Some("enter_idle"), _) => events.push("enter_idle(0,1)".into()),
            _ => {}
        }
    }
    events
}
