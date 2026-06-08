use super::*;
use serde_json::{Value, json};

fn stock_request(corpus: &Value) -> PlayRequest {
    native_request(corpus, "SquidMove")
}

fn native_request(corpus: &Value, name: &str) -> PlayRequest {
    let sound = corpus["retail"]["sound_fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|sound| sound["name"] == name)
        .unwrap();
    PlayRequest {
        key: sound["name"].as_str().unwrap().to_ascii_uppercase(),
        facts: EntryFacts {
            priority: sound["priority"].as_i64().unwrap() as i32,
            limit: sound["limit"].as_i64().unwrap() as i32,
            control: sound["control"].as_u64().unwrap() as u32,
            loop_count: sound["loop_count"].as_i64().unwrap() as i32,
            delay_ms: (
                sound["delay_min"].as_i64().unwrap() as i32,
                sound["delay_max"].as_i64().unwrap() as i32,
            ),
            entry_volume_linear: (sound["volume_fixed16_raw"].as_i64().unwrap() >> 16) as i32,
            samples_ok: true,
            samples_resolved: true,
        },
        volume_linear: VOLUME_SCALE / 2,
        pan: VOLUME_SCALE / 2,
    }
}

fn event_state(event: &EventRec) -> Value {
    let state = match event.state {
        EventState::NeedsChannel => 0,
        EventState::Ready => 1,
        EventState::PreDelay => 2,
        EventState::Playing => 3,
        EventState::Finished => 4,
    };
    json!({"state": state, "flags": event.flags, "serial": event.serial})
}

fn original_event_state(state: &Value) -> Value {
    json!({"state": state["state"], "flags": state["flags"], "serial": state["serial"]})
}

fn supplied_state(value: &Value) -> EventState {
    match value.as_u64().unwrap() {
        0 => EventState::NeedsChannel,
        1 => EventState::Ready,
        2 => EventState::PreDelay,
        3 => EventState::Playing,
        4 => EventState::Finished,
        other => panic!("unrepresented supplied event state {other}"),
    }
}
