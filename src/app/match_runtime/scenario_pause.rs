use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::{AppState, PlatformState};
use crate::sim::replay::{ReplayLog, ScenarioPauseInput, ScenarioServiceInput};
use crate::sim::scenario_session::ScenarioPauseChange;
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;

#[derive(Debug, Default)]
pub(crate) struct ScenarioPauseClock {
    timer: CdTimer,
}

impl ScenarioPauseClock {

    fn after_load(wall_ms: u64) -> Self {
        Self {
            timer: CdTimer::started(bucket(wall_ms), 0),
        }
    }

    fn rearm(&mut self, duration: i32, wall_ms: u64) {
        if duration != 0 {
            self.timer.start(bucket(wall_ms), duration.wrapping_mul(60));
        }
    }

    pub(super) fn elapsed(&self, wall_ms: u64) -> bool {
        self.timer.remaining(bucket(wall_ms)) <= 0
    }
}

const fn bucket(wall_ms: u64) -> i32 {
    ((wall_ms as u32) >> 4) as i32
}

pub(crate) fn blocks_main_tick(mode: super::session::SessionMode, paused: bool) -> bool {
    paused
        && matches!(
            mode,
            super::session::SessionMode::Campaign | super::session::SessionMode::Skirmish
        )
}

pub(crate) fn enter(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    duration: i32,
    outermost: bool,
    wall_ms: u64,
) {
    let mode = match_state.session_mode();
    enter_with_owners(
        &mut match_state.match_presentation.scenario_pause,
        &mut match_state.scenario_elapsed_clock,
        mode,
        audio.sfx_player.as_mut(),
        duration,
        outermost,
        wall_ms,
    );
}

pub(crate) fn enter_with_owners(
    clock: &mut ScenarioPauseClock,
    elapsed: &mut super::frame_pacer::ScenarioElapsedClock,
    mode: super::session::SessionMode,
    sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
    duration: i32,
    outermost: bool,
    wall_ms: u64,
) {
    clock.rearm(duration, wall_ms);
    if !outermost {
        return;
    }
    if matches!(
        mode,
        super::session::SessionMode::Campaign | super::session::SessionMode::Skirmish
    ) {
        elapsed.pause(wall_ms);
    }
    if let Some(sfx) = sfx {
        sfx.set_paused(true, wall_ms);
    }
}

pub(crate) fn resume(
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    wall_ms: u64,
) {
    let elapsed_paused = match_state.elapsed_clock_paused(screen);
    let audio_paused = match_state.presentation_paused(screen);
    resume_with_owners(
        &mut match_state.scenario_elapsed_clock,
        audio.sfx_player.as_mut(),
        elapsed_paused,
        audio_paused,
        wall_ms,
    );
}

pub(crate) fn resume_with_owners(
    elapsed: &mut super::frame_pacer::ScenarioElapsedClock,
    sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
    elapsed_paused: bool,
    audio_paused: bool,
    wall_ms: u64,
) {
    if !elapsed_paused {
        elapsed.resume(wall_ms);
    }
    if let Some(sfx) = sfx {
        sfx.set_paused(audio_paused, wall_ms);
    }
}

pub(crate) fn poll(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    wall_ms: u64,
) {
    if matches!(
        match_state.session_mode(),
        super::session::SessionMode::Campaign | super::session::SessionMode::Skirmish
    ) && match_state
        .match_presentation
        .scenario_pause
        .elapsed(wall_ms)
        && let Some(rt) = match_state.sim_runtime.runtime()
        && rt.simulation.session().scenario_pause_timed()
    {
        apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            ScenarioPauseInput::ExpireTimedPause,
        );
    }
}

pub(crate) fn apply_pause_service(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    input: ScenarioPauseInput,
) {
    let change = apply_live_service(
        &mut match_state.sim_runtime,
        &mut match_state.match_diagnostics,
        input,
        ScenarioPauseInput::apply,
        ReplayLog::apply_scenario_pause,
    );
    match change {
        ScenarioPauseChange::NoEffect => {}
        ScenarioPauseChange::Pause {
            duration,
            outermost,
            lock_input,
        } => {
            let now = super::frame_pacer::wall_clock_ms();
            enter(match_state, audio, duration, outermost, now);
            if lock_input {
                crate::app::input::campaign_input::apply_lock_effect(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    audio,
                    persistence,
                    true,
                    false,
                );
            }
        }
        ScenarioPauseChange::Resume { unlock_input } => {
            if let Some(was_locked) = unlock_input {
                crate::app::input::campaign_input::apply_lock_effect(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    audio,
                    persistence,
                    false,
                    was_locked,
                );
            }
            let now = super::frame_pacer::wall_clock_ms();
            resume(&frontend.screen, match_state, audio, now);
        }
    }
}

pub(crate) fn apply_chrono_screen_step(state: &mut AppState) {
    let effects = apply_live_service(
        &mut state.match_state.sim_runtime,
        &mut state.match_state.match_diagnostics,
        ScenarioServiceInput::StepChronoScreen,
        ScenarioServiceInput::apply,
        ReplayLog::apply_scenario_service,
    );
    super::sim_tick::apply_trigger_effects(state, &effects);
}

fn apply_live_service<I, T: Default>(
    runtime: &mut SimHost,
    diagnostics: &mut MatchDiagnosticsState,
    input: I,
    apply: fn(I, &mut Simulation) -> T,
    apply_recorded: fn(&mut ReplayLog, &mut Simulation, I) -> T,
) -> T {

    if diagnostics.is_replay_playback() {
        return T::default();
    }
    let Some(rt) = runtime.write_sim(SimWrite::Tick) else {
        return T::default();
    };
    match diagnostics.get_or_begin_replay(rt) {
        Some(log) => apply_recorded(log, &mut rt.simulation, input),
        None => apply(input, &mut rt.simulation),
    }
}

pub(crate) fn load_clock(
    presentation: &mut crate::app::presentation::state::MatchPresentationState,
    wall_ms: u64,
) {
    presentation.scenario_pause = ScenarioPauseClock::after_load(wall_ms);
}

pub(crate) fn reset_clock(
    presentation: &mut crate::app::presentation::state::MatchPresentationState,
) {
    presentation.scenario_pause = ScenarioPauseClock::default();
}

#[cfg(all(test, tests_app_match))]
#[path = "scenario_pause_tests.rs"]
mod tests;
