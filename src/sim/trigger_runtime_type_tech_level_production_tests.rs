use super::*;
use crate::rules::process_owner::NativeScenarioRulesPrefix;
use crate::sim::command::{Command, ProductionEvent, ProductionRecord};
use crate::sim::intern::InternedId;
use crate::sim::production::{self, CanBuild, ProductionCategory};
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::TickLane;
use crate::sim::world::intern_rule_type_ids;

fn production_stage<'a>(history: &'a Value, name: &str) -> &'a Value {
    history["stages"]
        .as_array()
        .expect("the original production history must have executed")
        .iter()
        .find(|stage| stage["name"] == name)
        .unwrap_or_else(|| panic!("missing executed native production boundary {name}"))
}

fn can_build_value(sim: &Simulation, rules: &RuleSet, owner: InternedId, id: &str) -> i32 {
    let object = rules
        .object_in_category(ObjectCategory::Aircraft, id)
        .unwrap();
    match production::can_build(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        rules,
        owner,
        object,
        false,
        true,
    ) {
        CanBuild::No => 0,
        CanBuild::Yes => 1,
        CanBuild::AtLimit => -1,
    }
}

fn assert_production_state(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    original: &Value,
    observed_frame: u32,
) {
    let name = original["name"].as_str().unwrap();
    assert_eq!(
        i64::from(observed_frame),
        original["frame"].as_i64().unwrap(),
        "{name}"
    );
    for id in ["ORCA", "BEAG"] {
        let object = rules
            .object_in_category(ObjectCategory::Aircraft, id)
            .unwrap();
        assert_eq!(
            sim.object_tech_level(object),
            number(&original["tech_levels"][id]),
            "{name}/{id}: shared current type field"
        );
        assert_eq!(
            can_build_value(sim, rules, owner, id),
            number(&original["can_build"][id]),
            "{name}/{id}: original CanBuild(0,1)"
        );
    }
    let house = &sim.houses[&owner];
    assert_eq!(
        house.tech_recheck_pending(),
        original["dirty"].as_bool().unwrap(),
        "{name}: House+1FC"
    );
    assert_eq!(
        house.economy().credits(),
        number(&original["credits"]),
        "{name}: actual wallet"
    );
    assert_eq!(
        house.economy().spent_credits(),
        number(&original["spent"]),
        "{name}: money-spent statistic"
    );
    let actual = sim
        .production
        .factories()
        .iter_insertion_ordered()
        .into_iter()
        .find(|factory| {
            factory.owner() == owner && factory.category() == ProductionCategory::Aircraft
        });
    let expected = &original["factory"];
    if expected.is_null() || expected["exists"] == false {
        assert!(actual.is_none(), "{name}: the empty Factory was deleted");
    } else {
        let factory = actual.expect("native retained the aircraft Factory");
        assert_eq!(
            i32::from(factory.progress()),
            number(&expected["stage"]),
            "{name}"
        );
        assert_eq!(factory.balance(), number(&expected["balance"]), "{name}");
        assert_eq!(
            i32::from(factory.step_rate_frames()),
            number(&expected["rate"]),
            "{name}"
        );

        assert_eq!(
            factory.step_timer().start_frame(),
            number(&expected["timer"][0]),
            "{name}"
        );
        assert_eq!(
            factory.step_timer().duration(),
            number(&expected["timer"][2]),
            "{name}"
        );
        assert_eq!(
            factory
                .object()
                .as_ref()
                .map(|object| sim.interner.resolve(object.type_id)),
            expected["held_type"].as_str(),
            "{name}: same held type"
        );
    }
}
