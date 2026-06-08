use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::MissionType;
use crate::sim::world::Simulation;

fn frames(sim: &Simulation, rules: &RuleSet, id: u64, hover: Option<u64>) -> Vec<usize> {
    let before = sim.state_hash();
    let entity = sim.entities().get(id).expect("Harrier survives");
    let frame = crate::app::presentation::frame::PresentationFrame::of_test(sim, rules);
    let result = super::ui_overlays::scale_pip_draws(
        sim,
        frame.object(id).unwrap(),
        hover,
        Some(entity.owner()),
        rules,
    )
    .into_iter()
    .map(|pip| pip.frame)
    .collect();
    assert_eq!(
        before,
        sim.state_hash(),
        "display cannot spend or reload Ammo"
    );
    result
}
