use super::*;
use crate::sim::world::house_is_human_player;
use serde_json::{Value, json};

fn number(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn native_tag_map(input: &Value) -> String {
    let definitions = input["triggers"].as_array().unwrap();
    let mut headers = String::from("[Triggers]\n");
    let mut events = String::from("[Events]\n");
    let mut actions = String::from("[Actions]\n");
    for (index, definition) in definitions.iter().enumerate() {
        let linked = if index + 1 < definitions.len() {
            format!("TR{}", index + 1)
        } else {
            "<none>".into()
        };
        headers.push_str(&format!(
            "TR{index}=Country0,{linked},Native{index},0,1,1,1,0\n"
        ));
        let source_events = definition["events"].as_array().unwrap();
        events.push_str(&format!("TR{index}={}", source_events.len()));
        for event in source_events {
            events.push_str(&format!(",{},0,{}", number(&event[0]), number(&event[1])));
        }
        events.push('\n');
        let source_actions = definition["actions"].as_array().unwrap();
        actions.push_str(&format!("TR{index}={}", source_actions.len()));
        for action in source_actions {
            let kind = number(&action[0]);
            if action.as_array().unwrap().len() == 3 {
                actions.push_str(&format!(",{kind},2,TR{},0,0,0,0,A", number(&action[2])));
            } else {
                actions.push_str(&format!(",{kind},0,{},0,0,0,0,A", number(&action[1])));
            }
        }
        actions.push('\n');
    }
    format!(
        "{headers}{events}{actions}[Tags]\nTAG={},Native,TR0\n",
        number(&input["repeat"])
    )
}
