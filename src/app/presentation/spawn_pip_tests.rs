use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::spawn_manager::SpawnSlotState;
use crate::sim::world::Simulation;
use std::collections::BTreeSet;

const OWNER: &str = "Americans";

fn frames(sim: &Simulation, rules: &RuleSet, carrier: u64, hover: Option<u64>) -> Vec<usize> {
    let entity = sim.entities().get(carrier).expect("Carrier survives");
    let before = (
        sim.state_hash(),
        sim.main_rng().native_state_hex(),
        sim.scenario_rng().native_state_hex(),
        sim.mapgen_rng().native_state_hex(),
        entity.spawn_manager().cloned(),
    );
    let frame = crate::app::presentation::frame::PresentationFrame::of_test(sim, rules);
    let result = super::ui_overlays::scale_pip_draws(
        sim,
        frame.object(carrier).unwrap(),
        hover,
        sim.interner().get(OWNER),
        rules,
    )
    .into_iter()
    .map(|pip| pip.frame)
    .collect();
    assert_eq!(
        before,
        (
            sim.state_hash(),
            sim.main_rng().native_state_hex(),
            sim.scenario_rng().native_state_hex(),
            sim.mapgen_rng().native_state_hex(),
            entity.spawn_manager().cloned(),
        ),
        "drawing reads retained nodes without advancing RNG, timers or targets"
    );
    result
}
