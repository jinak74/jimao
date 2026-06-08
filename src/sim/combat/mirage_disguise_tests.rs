use super::{
    EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, receiver_health, resolve_receive_damage,
};
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::DisguiseRuntime;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{StringInterner, test_interner};
use crate::sim::timer::CdTimer;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn word(value: &Value) -> u32 {
    u32::try_from(value.as_u64().unwrap()).unwrap()
}

fn restore_disguise(native: &Value, interner: &mut StringInterner) -> DisguiseRuntime {
    let type_id = native["type"].as_str().map(|name| interner.intern(name));
    let house_pointer = native["house_pointer"].as_str().unwrap();
    let house = (house_pointer != "0x0").then(|| interner.intern(house_pointer));

    serde_json::from_value(json!({
        "disguised": native["disguised"] == 1,
        "disguise_creation_frame": native["creation_frame"],
        "disguise_type": type_id,
        "disguised_as_house": house,
        "reveal_timer": CdTimer::from_raw(
            int(&native["reveal_start"]), int(&native["reveal_duration"])
        ),

        "blink_timer": CdTimer::default(),
    }))
    .expect("native disguise prior fits the retained-state schema")
}

fn assert_identity(
    state: &DisguiseRuntime,
    expected: &Value,
    interner: &StringInterner,
    context: &str,
) {
    assert_eq!(
        json!(u8::from(state.is_disguised())),
        expected["disguised"],
        "{context}"
    );
    assert_eq!(
        json!(state.creation_frame()),
        expected["creation_frame"],
        "{context}"
    );
    assert_eq!(
        json!(state.type_id().map(|id| interner.resolve(id))),
        expected["type"],
        "{context}: retained type identity"
    );
    assert_eq!(
        state.house().map_or("0x0", |id| interner.resolve(id)),
        expected["house_pointer"].as_str().unwrap(),
        "{context}: retained house identity"
    );
}

fn assert_disguise(
    state: &DisguiseRuntime,
    expected: &Value,
    interner: &StringInterner,
    context: &str,
) {
    assert_identity(state, expected, interner, context);
    assert_eq!(
        state.reveal_timer().start_frame(),
        int(&expected["reveal_start"]),
        "{context}"
    );
    assert_eq!(
        state.reveal_timer().duration(),
        int(&expected["reveal_duration"]),
        "{context}"
    );
}

fn rules_for_control(root: &IniFile, art: &IniFile, input: &Value) -> RuleSet {
    let mut layers = RulesLayerStack::new(root.clone());

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(&format!(
            "[MGTK]\nCanDisguise={}\nPermaDisguise={}\n",
            word(&input["can_disguise"]),
            word(&input["perma_disguise"]),
        )),
    );
    let processed = layers.process_with_fixed_art(art).unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}
