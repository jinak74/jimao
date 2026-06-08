use super::*;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_tick::{RuntimePassInputs, decide_runtime_pass};
use crate::sim::trigger_runtime::TriggerEffect;

#[test]
fn radar_movie_service_cannot_add_or_release_a_recorded_pause() {
    use crate::sim::replay::{REPLAY_VERSION, ReplayHeader, ReplayLog};
    use crate::sim::runtime::SimRuntime;
    use crate::sim::world::Simulation;

    let mut runtime = SimHost::default();
    runtime.install(Some(SimRuntime::from_simulation(Simulation::with_seed(7))));
    let mut diagnostics = MatchDiagnosticsState::default();
    let apply = |runtime: &mut SimHost, diagnostics: &mut MatchDiagnosticsState, input| {
        apply_live_service(
            runtime,
            diagnostics,
            input,
            ScenarioPauseInput::apply,
            ReplayLog::apply_scenario_pause,
        )
    };

    apply(&mut runtime, &mut diagnostics, ScenarioPauseInput::Pause);
    let sim = &runtime.runtime().unwrap().simulation;
    assert!(sim.session().scenario_paused());
    let paused_hash = sim.state_hash();

    let log = ReplayLog::new(ReplayHeader {
        version: REPLAY_VERSION,
        tick_hz: 15,
        seed: 7,
        map_name: String::new(),
        rules_hash: 0,
        pixel_conversion_bounds: Default::default(),
    });
    diagnostics.begin_playback(std::sync::Arc::new(log), None, "0".repeat(64));
    for input in [ScenarioPauseInput::Resume, ScenarioPauseInput::Pause] {
        assert_eq!(
            apply(&mut runtime, &mut diagnostics, input),
            ScenarioPauseChange::NoEffect
        );
        assert_eq!(
            runtime.runtime().unwrap().simulation.state_hash(),
            paused_hash
        );
    }
}

#[test]
fn saved_timed_hold_rearms_zero_without_losing_an_untimed_hold() {
    let mut sim = crate::sim::world::Simulation::with_seed(0);
    sim.pause_scenario_for_test(0);
    sim.pause_scenario_for_test(120);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .restore_references_for_test()
        .unwrap();
    assert!(restored.session().scenario_paused());
    assert!(restored.session().scenario_pause_timed());
    let clock = ScenarioPauseClock::after_load(999_000);
    assert!(clock.elapsed(999_000));
    assert_eq!(
        restored.expire_scenario_pause_for_test(),
        ScenarioPauseChange::NoEffect
    );
    assert!(restored.session().scenario_paused());
    assert!(!restored.session().scenario_pause_timed());
    assert!(Vec::from(restored.resume_scenario()).contains(&TriggerEffect::ScenarioResume));
    assert!(!restored.session().scenario_paused());
}
