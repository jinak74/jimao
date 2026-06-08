use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::world::{FrameEffects, Simulation, TickLane};
use std::collections::BTreeMap;

const OWNER: &str = "YuriCountry";

fn frames(sim: &Simulation, rules: &RuleSet, reactor: u64, hover: Option<u64>) -> Vec<usize> {
    let entity = sim.entities().get(reactor).unwrap();
    let before = (
        sim.state_hash(),
        sim.main_rng().native_state_hex(),
        sim.scenario_rng().native_state_hex(),
        sim.mapgen_rng().native_state_hex(),
        entity
            .passenger_role()
            .cargo()
            .map(|cargo| (cargo.passengers().to_vec(), cargo.total_size())),
    );
    let frame = crate::app::presentation::frame::PresentationFrame::of_test(sim, rules);
    let result = super::ui_overlays::scale_pip_draws(
        sim,
        frame.object(reactor).unwrap(),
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
            entity
                .passenger_role()
                .cargo()
                .map(|cargo| (cargo.passengers().to_vec(), cargo.total_size())),
        ),
        "pip queries leave cargo, simulation state and RNG untouched"
    );
    result
}

fn advance(sim: &mut Simulation, rules: &RuleSet) {
    sim.advance_app_frame(
        &[],
        rules,
        33,
        TickLane::Ordinary,
        &mut FrameEffects::default(),
    )
    .expect("ordinary stock Bio Reactor frame");
}
