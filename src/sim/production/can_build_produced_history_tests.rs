use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::production::{FactoryHolder, ProductionCategory, construct_active_factory_fixture};
use crate::sim::world::FrameEffects;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

fn category(family: &str) -> ObjectCategory {
    match family {
        "building" => ObjectCategory::Building,
        "unit" => ObjectCategory::Vehicle,
        "infantry" => ObjectCategory::Infantry,
        "aircraft" => ObjectCategory::Aircraft,
        other => panic!("unknown produced family {other}"),
    }
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn type_name(family: &str, index: i32) -> String {
    format!("HISTORY_{family}_{index}")
}

fn rules_for(case: &Value, limit: i32) -> RuleSet {
    let max_index = if case["input"]["allow_growth"].as_bool() == Some(true) {
        65
    } else {
        11
    };
    let mut ini = String::from("[Countries]\n0=C0\n[C0]\nSide=GDI\n");
    for (family, registry) in [
        ("building", "BuildingTypes"),
        ("unit", "VehicleTypes"),
        ("infantry", "InfantryTypes"),
        ("aircraft", "AircraftTypes"),
    ] {
        ini += &format!("[{registry}]\n");
        for index in 0..=max_index {
            ini += &format!("{index}={}\n", type_name(family, index));
        }
        for index in 0..=max_index {
            ini += &format!(
                "[{}]\nStrength=100\nCost=100\nOwner=C0\nTechLevel=1\nBuildLimit={limit}\nDontScore={}\n",
                type_name(family, index),
                case["input"]["dont_score"].as_bool().unwrap()
            );
        }
    }
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("declared native history inputs")
}

fn assert_state(sim: &Simulation, owner: InternedId, expected: &Value, context: &str) {
    let house = &sim.houses[&owner];
    let mut total = 0_u32;
    for family in ["building", "unit", "infantry", "aircraft"] {
        let category = category(family);
        assert_eq!(
            house.last_built_type_index(category),
            int(&expected["last_built"][family]),
            "{context}: last {family}"
        );
        for (index, count) in expected["produced_items"][family].as_object().unwrap() {
            assert_eq!(
                house.produced_count(category, index.parse().unwrap()) as u32,
                u32::try_from(count.as_u64().unwrap()).unwrap(),
                "{context}: {family} item{index}"
            );
        }
        total = total.wrapping_add(
            u32::try_from(expected["produced_totals"][family].as_u64().unwrap()).unwrap(),
        );
    }
    assert_eq!(house.stats().built(), total, "{context}: score Built");
    house.validate_production_history().unwrap();
}
