use super::*;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::crates::CrateSlot;
use crate::sim::intern::InternedId;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::dispatch::trigger_action_context;
use crate::sim::trigger_runtime::events::has_occurred;
use crate::sim::trigger_runtime::lifecycle::shared_trigger_tag;
use crate::sim::world::intern_rule_type_ids;
use serde_json::{Value, json};

fn fixture() -> (Simulation, RuleSet, OverlayTypeRegistry, InternedId, u64) {
    let (mut sim, rules, registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n\
             [VehicleTypes]\n0=TNK\n[TNK]\nStrength=300\nSpeed=5\nROT=5\n\
             SpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [CrateRules]\nCrateImg=O0\nWoodCrateImg=O0\nWaterCrateImg=O0\n\
             SoloCrateMoney=5000\n[O0]\nCrate=yes\nCrateTrigger=yes\n\
             [Powerups]\nMoney=20,<none>,yes,2000\n",
    );
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    sim.session.game_options_mut_for_test().crates = false;
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner,
            0,
            Some(owner),
            true,
            0,
            10,
        ));
    let actor = sim
        .spawn_object_at_height("TNK", "Americans", 15, 15, 0, 0, &rules)
        .unwrap();
    (sim, rules, registry, owner, actor)
}

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn supply_rng(sim: &mut Simulation, state: &Value) {
    *sim.scenario_rng = SimRng::from_native_state_hex_for_test(state["scenario"].as_str().unwrap());
    *sim.main_rng = SimRng::from_native_state_hex_for_test(state["main"].as_str().unwrap());
    *sim.mapgen_rng = SimRng::from_native_state_hex_for_test(state["mapgen"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, state: &Value, name: &str) {
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        state["scenario"],
        "{name}: Scenario RNG"
    );
    assert_eq!(
        sim.main_rng.native_state_hex(),
        state["main"],
        "{name}: Main RNG"
    );
    assert_eq!(
        sim.mapgen_rng.native_state_hex(),
        state["mapgen"],
        "{name}: MapGen RNG"
    );
}

fn slot_words(slot: &CrateSlot) -> Value {
    json!([
        slot.start_frame,
        slot.aux,
        slot.duration,
        slot.cell_x,
        slot.cell_y
    ])
}

fn zero_slot_priors(sim: &mut Simulation) {

    for index in 0..256 {
        *sim.crate_authority_mut_for_test().slot_mut_for_test(index) = CrateSlot {
            start_frame: 0,
            aux: 0,
            duration: 0,
            cell_x: 0,
            cell_y: 0,
        };
    }
}

fn install(sim: &mut Simulation, rules: &RuleSet, body: &str) -> crate::map::map_file::MapFile {
    let map = super::tests::install_event_ingress_map(sim, rules, body);
    sim.session.install_waypoints(&map.waypoints);
    map
}

fn poll(sim: &mut Simulation, rules: &RuleSet, registry: &OverlayTypeRegistry) {
    let _ = sim.advance_triggers(rules, Some(registry), &mut FrameEffects::default());
}
