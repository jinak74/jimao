use super::*;
use crate::sim::superweapon::super_placement_anims;
use crate::sim::world::intern_rule_type_ids;

fn runtime_state(sim: &Simulation, rules: &RuleSet, owner: InternedId, id: InternedId) -> Value {
    let mut result = state(sim, owner, id);
    let instance = &sim.super_weapons[&owner][&id];
    let sw = rules.super_weapon(sim.interner.resolve(id)).unwrap();
    result["effective_recharge"] = json!(instance.recharge_time(sw));
    result["ready_tick"] = json!(instance.ready_tick());
    result["charge_drain_state"] = json!(instance.charge_drain_state());
    result
}

fn assert_runtime_state(actual: &Value, native: &Value, label: &str) {
    for (key, value) in actual.as_object().unwrap() {
        assert_eq!(value, &native[key], "{label}: {key}");
    }
}

fn reset_world(
    rules: &RuleSet,
    input: &Value,
    data: &Value,
) -> (Simulation, InternedId, InternedId, InternedId) {
    let mut sim = Simulation::with_seed(0);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.session
        .set_binary_frame_for_test(int(&input["frame"]) as u32);
    let owner = sim.interner.intern("IncomingHouse");
    let other = sim.interner.intern("UnrelatedHouse");
    for house in [owner, other] {
        sim.houses
            .register(HouseState::new(house, 0, None, false, 0, 10));
        crate::sim::superweapon::construct_house_supers(
            &mut sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.super_weapons,
            sim.session.binary_frame(),
            rules,
            house,
            false,
        );
    }
    let id = sim.interner.get("NukeSpecial").unwrap();
    let instance = sim
        .super_weapons
        .map_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&id)
        .unwrap();
    instance.set_recharge_time(int(&input["custom_recharge"]));
    instance.set_charge_start_tick_for_test(int(&input["start"]));
    instance.set_charge_duration_for_test(int(&input["duration"]));
    instance.set_is_active_for_test(input["granted"].as_bool().unwrap());
    instance.set_is_ready_for_test(input["ready"].as_bool().unwrap());
    instance.set_is_suspended_for_test(input["held"].as_bool().unwrap());
    instance.set_ready_tick_for_test(int(&input["ready_tick"]));
    instance.set_charge_drain_state_for_test(int(&input["charge_drain_state"]));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_preferred_super_weapon_target(cell(&input["preferred"]));
    sim.houses
        .get_mut(&other)
        .unwrap()
        .set_preferred_super_weapon_target(cell(&input["other_preferred"]));
    sim.super_weapons
        .map_mut_for_test()
        .get_mut(&other)
        .unwrap()
        .get_mut(&id)
        .unwrap()
        .set_recharge_time(int(&input["other_custom_recharge"]));
    seeded_rngs(&mut sim, data);
    (sim, owner, other, id)
}

fn action(raw: &str) -> ActionEntry {
    let ini = crate::rules::ini_parser::IniFile::from_str(&format!("[Actions]\nCASE=1,{raw}\n"));
    crate::map::actions::parse_actions(&ini)
        .remove("CASE")
        .unwrap()
        .entries()[0]
        .clone()
}

fn execute(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    entry: ActionEntry,
    owner_present: bool,
) -> bool {
    let resolved = RuntimeDefinitions::default().resolve_action(entry, None, None, None);
    let context = TriggerActionContext {
        live_index: None,
        incoming_house: owner_present.then_some(owner),
        input: TagEventInput::default(),
    };
    let mut effects = Vec::new();
    let (returned, draws) = crate::sim::rng::trace_draws(|| {
        sim.apply_live_trigger_action(
            &resolved,
            context,
            &mut effects,
            rules,
            None,
            &mut FrameEffects::default(),
        )
    });
    assert!(draws.is_empty() && effects.is_empty());
    returned
}

fn replay_row(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    other: InternedId,
    id: InternedId,
    row: &Value,
    compare_native_rng_prior: bool,
) {
    let input = &row["input"];
    let label = row["name"].as_str().unwrap();
    sim.session
        .set_binary_frame_for_test(int(&input["frame"]) as u32);
    assert_runtime_state(&runtime_state(sim, rules, owner, id), input, label);
    let unrelated = serde_json::to_value(&sim.super_weapons[&other][&id]).unwrap();
    let other_target = sim.houses[&other].preferred_super_weapon_target();
    let entry = action(row["read"]["raw"].as_str().unwrap());
    assert_eq!(json!(entry.kind), row["read"]["kind"]);
    assert_eq!(json!(entry.literal_value()), row["read"]["value"]);
    assert_eq!(json!(entry.auxiliary_value()), row["read"]["auxiliary"]);
    let incoming_rng = rng_hashes(sim);
    if compare_native_rng_prior {
        assert_eq!(incoming_rng, row["rng_before"], "{label}");
    }
    let returned = execute(
        sim,
        rules,
        owner,
        entry,
        input["owner_present"].as_bool().unwrap(),
    );
    assert_eq!(i32::from(returned), int(&row["returned"]), "{label}");
    assert_runtime_state(&runtime_state(sim, rules, owner, id), &row["output"], label);
    assert_eq!(
        serde_json::to_value(&sim.super_weapons[&other][&id]).unwrap(),
        unrelated,
        "{label}: other Super"
    );
    assert_eq!(
        sim.houses[&other].preferred_super_weapon_target(),
        other_target
    );
    assert_eq!(rng_hashes(sim), incoming_rng, "{label}: no RNG draws");
    if compare_native_rng_prior {
        assert_eq!(rng_hashes(sim), row["rng_after"], "{label}");
    }
    assert!(row["rng_calls"].as_array().unwrap().is_empty());
}
