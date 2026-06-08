use super::*;
use crate::rules::sound_ini::EvaRegistry;
use serde_json::{Value, json};

fn node_image(node: &VoxNode) -> Value {
    json!({
        "event": node.event,
        "priority": node.priority as i32,
        "type": node.eva_type as i32,
        "sequence": node.seq,
    })
}

fn native_node_image(node: &Value) -> Value {
    if node.is_null() {
        return Value::Null;
    }
    json!({
        "event": node["entry"]["name"].as_str().unwrap().to_ascii_uppercase(),
        "priority": node["priority"],
        "type": node["type"],
        "sequence": node["sequence"],
    })
}

fn queue_image(queue: &VoxQueue) -> Value {
    json!({
        "critical": queue.critical_list.iter().map(node_image).collect::<Vec<_>>(),
        "interrupts": queue.interrupt_list.iter().map(node_image).collect::<Vec<_>>(),
        "pending": queue.pending.as_ref().map(node_image),
        "queues": queue.priority_lists.iter().map(|list| list.iter().map(node_image).collect::<Vec<_>>()).collect::<Vec<_>>(),
        "current": queue.current.as_ref().map(|node| &node.event),
        "sequence": queue.seq_counter,
        "pause": queue.pause_depth,
        "suspend": queue.suspend_depth,
        "gap": queue.gap_ms,
    })
}

fn native_queue_image(state: &Value) -> Value {
    let nodes = |field: &Value| {
        field
            .as_array()
            .unwrap()
            .iter()
            .map(native_node_image)
            .collect::<Vec<_>>()
    };
    json!({
        "critical": nodes(&state["critical"]),
        "interrupts": nodes(&state["interrupts"]),
        "pending": native_node_image(&state["pending"]),
        "queues": (0..4).map(|index| nodes(&state["queues"][index.to_string()])).collect::<Vec<_>>(),
        "current": state["current"]["name"].as_str().map(str::to_ascii_uppercase),
        "sequence": state["sequence"],
        "pause": state["pause_flag"],
        "suspend": state["suspend"],
        "gap": state["wait"][0].as_u64().unwrap() | (state["wait"][1].as_u64().unwrap() << 32),
    })
}

fn request_node(entry: &crate::rules::sound_ini::EvaEntry) -> VoxNode {
    VoxNode {
        event: entry.name.to_ascii_uppercase(),
        eva_type: entry.eva_type,
        priority: entry.priority,
        seq: 0,
    }
}

fn dispatch(queue: &mut VoxQueue, registry: &EvaRegistry, step: &Value) -> QueueEffect {
    let call = step["calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|call| call["call"] == "QueueVoice")
        .unwrap();
    assert_eq!(call["type_override"], 2);
    assert_eq!(call["priority_override"], -1);

    queue.selected_voice = step["before"]["side"].as_i64().unwrap() as i32;
    let index = call["index"].as_i64().unwrap() as i32;
    let effect = registry
        .entry_by_index(index)
        .map_or_else(QueueEffect::default, |entry| {
            queue.queue_voice(
                VoxRequest {
                    event: &entry.name,
                    eva_type: entry.eva_type,
                    priority: entry.priority,
                },
                Some(EvaType::Interrupt),
                None,
            )
        });
    let reached = |address: &str| {
        step["calls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|call| call["call"] == address)
    };
    assert_eq!(effect.advance_queue, reached("00752760"));
    assert_eq!(effect.stop_stream, reached("00407F40"));
    if effect.advance_queue {

        assert!(queue.take_next(1, false).is_none());
    }
    effect
}
