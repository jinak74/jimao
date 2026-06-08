use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::{snapshot::GameSnapshot, world::Simulation};
use serde_json::{Value, json};

fn registry_from(physical: &Value) -> EvaRegistry {
    let mut text = String::new();
    for (section, fields) in physical.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, value) in fields.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    EvaRegistry::from_ini(&IniFile::from_str(&text))
}

fn node_image(node: &VoxNode) -> Value {
    json!({"event": node.event, "priority": node.priority as i32,
        "type": node.eva_type as i32, "sequence": node.seq})
}

fn canonical_state(mut state: Value) -> Value {
    fn node(value: &mut Value) {
        if let Some(name) = value["event"].as_str() {
            value["event"] = Value::String(name.to_ascii_uppercase());
        }
    }
    node(&mut state["pending"]);
    for name in ["critical", "interrupts"] {
        for entry in state[name].as_array_mut().unwrap() {
            node(entry);
        }
    }
    for list in state["queues"].as_object_mut().unwrap().values_mut() {
        for entry in list.as_array_mut().unwrap() {
            node(entry);
        }
    }
    state
}

fn image(queue: &VoxQueue, sim: &Simulation, registry: &EvaRegistry, probe: &VoxNode) -> Value {
    json!({
        "scenario_side": sim.session().scenario_side(),
        "selected_voice": queue.selected_voice(),
        "lookup_filename": queue.sample_for(probe, registry).unwrap_or(""),
        "entry_state": queue.entry_states.get(&probe.event).copied().unwrap_or(2),
        "pending": queue.pending.as_ref().map(node_image),
        "critical": queue.critical_list.iter().map(node_image).collect::<Vec<_>>(),
        "interrupts": queue.interrupt_list.iter().map(node_image).collect::<Vec<_>>(),
        "queues": (0..4).map(|index| (index.to_string(),
            queue.priority_lists[index].iter().map(node_image).collect::<Vec<_>>()))
            .collect::<std::collections::BTreeMap<_, _>>(),
        "sequence": queue.seq_counter,
        "pause_depth": queue.pause_depth,
        "suspend_depth": queue.suspend_depth,
    })
}
