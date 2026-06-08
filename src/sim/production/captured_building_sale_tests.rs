use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::c4_plant::PendingC4Detonation;
use crate::sim::combat::Health;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::power_system::PowerState;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::clone_scenario_rng;
use crate::sim::world::install_session_admission;
use crate::sim::world::intern_rule_type_ids;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const BUILDING: u64 = 1;
const HOUSES: [&str; 3] = ["INITIAL", "PREVIOUS", "NEW"];

fn signed(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("signed native input")).unwrap()
}

fn boolean(value: &Value) -> bool {
    value.as_bool().expect("native boolean input")
}

fn name(value: &Value) -> &str {
    value.as_str().expect("native name")
}

fn state(sim: &Simulation, rules: &RuleSet, new_owner: InternedId) -> Value {
    let building = sim.entities().get(BUILDING).unwrap();
    let power = &sim.power_states[&new_owner];
    json!({
        "owner": sim.interner.resolve(building.owner()),
        "initial_owner": sim.interner.resolve(building.initial_owner()),
        "mission": building.mission.current().raw(),
        "queued": building.mission.queued().raw(),
        "status": building.mission.handler_state(),
        "buildup": rules.has_buildup(sim.interner.resolve(building.type_ref())),
        "c4": building.building.pending_c4_detonation.pending().is_some(),
        "upgrade_count": building.building_upgrades().count(),
        "upgrade_slots": building.building_upgrades().types().map(|kind|
            kind.map(|kind| sim.interner.resolve(kind))),
        "credits": sim.houses[&new_owner].economy().credits(),
        "power_dirty": power.power_recheck_for_test(),
        "radar_dirty": power.radar_recheck_for_test(),
    })
}
