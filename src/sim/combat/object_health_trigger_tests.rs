use super::*;

fn live(entity: &GameEntity, strength: &Cell<i32>, tag: &Cell<bool>) -> Value {
    json!({
        "health": entity.health.current(),
        "alive": u8::from(entity.lifecycle.object_alive()),
        "strength": strength.get(),
        "attached_tag": tag.get(),
    })
}

fn virtual_slot(callback: HealthCallback) -> &'static str {
    match callback {
        HealthCallback::Changed => "148",
        HealthCallback::Kill => "0E0",
        HealthCallback::Destroy => "0DC",
        HealthCallback::Tag { .. } => unreachable!(),
    }
}

fn normalized_virtuals(output: &Value) -> Value {
    let mut calls = output["callbacks"].clone();
    for call in calls.as_array_mut().unwrap() {
        if call["slot"] == "0E0" {
            call["argument"] = json!(i64::from(call["argument"].as_u64().unwrap() != 0));
        }
    }
    calls
}

fn normalized_tags(output: &Value) -> Value {
    json!(
        output["tag_calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|call| json!({
                "kind": call["kind"], "source": call["source"].as_u64().unwrap() != 0,
                "health": call["health"], "alive": call["alive"],
            }))
            .collect::<Vec<_>>()
    )
}
