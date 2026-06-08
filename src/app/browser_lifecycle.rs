use serde_json::json;
use winit::event_loop::ActiveEventLoop;

use super::cncnet::{ExternalLaunchReport, ExternalMatchResult};
use super::{App, AppState};

impl App {

    pub(super) fn browser_match_ended(
        frontend: &crate::app::frontend::state::FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
        fallback: ExternalMatchResult,
    ) {
        if !crate::web::match_running() {
            return;
        }
        let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
        let outcome = sim.and_then(|sim| {
            match_state
                .local_player_owner()
                .and_then(|owner| sim.interner().get(owner))
                .and_then(|owner| sim.ready_outcome_for_owner(owner))
        });
        let result = Self::match_result(frontend)
            .or_else(|| {
                outcome.map(|outcome| match outcome.kind {
                    crate::sim::house_state::HouseOutcomeKind::Victory => ExternalMatchResult::Won,
                    crate::sim::house_state::HouseOutcomeKind::Defeat => ExternalMatchResult::Lost,
                })
            })
            .unwrap_or(fallback);
        let mut report = if frontend.external_launch {
            Self::external_launch_report(Some(frontend), None, None)
        } else {
            ExternalLaunchReport::new(Some(result), None, None)
        };
        if !frontend.external_launch {
            report.frames = sim.map_or(0, |sim| sim.session().binary_frame());
            report.duration_seconds = f64::from(
                match_state
                    .scenario_elapsed_clock
                    .elapsed_seconds(crate::app::match_runtime::frame_pacer::wall_clock_ms()),
            );
        }
        let mut report = serde_json::to_value(report).expect("launch report serializes");
        report["map"] =
            serde_json::to_value(&match_state.loaded_map_source).expect("map source serializes");
        report["map_name"] = json!(match_state.map_basic.name);
        report["local_house"] = json!(match_state.local_player_owner());
        report["seed"] = json!(sim.map(|sim| sim.session().seed().to_string()));

        report["scores"] =
            json!(
                sim.and_then(|sim| sim.terminal_score_snapshot().map(|snapshot| {
                    snapshot.rows.iter().map(|row| json!({
                "house": sim.interner().resolve(row.owner),
                "country": row.country.map(|country| sim.interner().resolve(country)),
                "survived": row.survived,
                "kills": row.kills, "losses": row.losses, "built": row.built,
                "raw_score": row.raw_score, "score": row.score,
            })).collect::<Vec<_>>()
                }))
            );
        crate::web::match_ended(report);
    }

    pub(super) fn poll_browser_exit(state: &mut AppState, event_loop: &ActiveEventLoop) -> bool {
        if !state.frontend.browser_exit_pending {
            return false;
        }
        let report = Self::external_launch_report(Some(&state.frontend), None, None);
        crate::web::spawn_finished(&report.json());
        event_loop.exit();
        true
    }

    pub(super) fn browser_exiting(&mut self) {
        let error = self
            .startup_failure
            .as_deref()
            .or_else(|| {
                self.state.as_ref().and_then(|state| {
                    state
                        .frontend
                        .external_launch_error
                        .as_deref()
                        .or(state.frontend.main_menu_shell_error.as_deref())
                })
            })
            .map(str::to_owned);
        crate::web::request_exit(error.as_deref());
        if let Some(state) = self.state.as_mut() {
            Self::browser_match_ended(
                &state.frontend,
                &state.match_state,
                ExternalMatchResult::Quit,
            );

            if state.frontend.external_launch {
                let report = Self::external_launch_report(Some(&state.frontend), error.as_deref(), None);
                crate::web::spawn_finished(&report.json());
            }
            state.audio.stop_theme();
            if let Some(sfx) = state.audio.sfx_player.as_mut() {
                sfx.stop_all();
            }
            state.platform.window.set_cursor_visible(true);
        }
        self.pending_initialization = None;
        let started = self.state.take().is_some();
        crate::web::engine_exited();

        if started {
            crate::web::status("Exited");
        }
    }
}
