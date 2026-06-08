use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::trigger_runtime::events::has_occurred;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::append_house_base_building_for_test;
use crate::sim::world::house_by_country_index;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::{
    combat::Health, game_entity::GameEntity, house_state::HouseState, intern::InternedId,
};
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn fixture(countries: &[i32]) -> (Simulation, RuleSet, [InternedId; 3]) {
    let mut text = String::from("[Countries]\n");
    for index in 0..20 {
        text.push_str(&format!("{index}=Country{index}\n"));
    }
    for index in 0..20 {
        text.push_str(&format!("[Country{index}]\n"));
    }
    text.push_str("[BuildingTypes]\n");
    for (index, rtti) in [0, 1, 15, 16].into_iter().enumerate() {
        text.push_str(&format!("{index}=F{rtti}\n"));
    }
    text.push_str("[F0]\n[F1]\nFactory=Unit\n[F15]\nFactory=Infantry\n[F16]\nFactory=InfantryType\n[VehicleTypes]\n0=ACTOR\n[ACTOR]\nStrength=100\n");
    let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
    let mut sim = Simulation::with_seed(31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let houses = std::array::from_fn(|index| {
        let owner = sim.interner.intern(&format!("House{index}"));
        let country = sim.interner.intern(&format!("Country{}", countries[index]));
        sim.houses.register(HouseState::new(
            owner,
            index as u8,
            Some(country),
            false,
            0,
            10,
        ));
        owner
    });
    (sim, rules, houses)
}

fn seed_native(sim: &mut Simulation, state: &Value) {
    use crate::sim::rng::SimRng;
    let restore = |stream: &str| {
        let record = state[stream].as_str().unwrap();
        if record.len() == 64 {

            SimRng::new(31)
        } else {
            SimRng::from_native_state_hex_for_test(record)
        }
    };
    *sim.scenario_rng = restore("scenario");
    *sim.main_rng = restore("main");
    *sim.mapgen_rng = restore("mapgen");
    assert_rng_state(sim, state);
}

fn rng_state(sim: &Simulation) -> Value {
    json!({"scenario":sim.scenario_rng.native_state_hex(),
        "main":sim.main_rng.native_state_hex(),"mapgen":sim.mapgen_rng.native_state_hex()})
}

fn assert_rng_state(sim: &Simulation, expected: &Value) {
    let actual = rng_state(sim);
    for stream in ["scenario", "main", "mapgen"] {
        let hex = actual[stream].as_str().unwrap();
        if expected[stream].as_str().unwrap().len() == 64 {
            let bytes: Vec<_> = (0..hex.len())
                .step_by(2)
                .map(|offset| u8::from_str_radix(&hex[offset..offset + 2], 16).unwrap())
                .collect();
            assert_eq!(crate::util::sha256::sha256_hex(&bytes), expected[stream]);
        } else {
            assert_eq!(actual[stream], expected[stream]);
        }
    }
}
