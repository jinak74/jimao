use winit::event_loop::ActiveEventLoop;

use super::{App, AppState};
use crate::app::system_dialog::GraphicsLost;

impl App {

    pub(super) fn close_after_graphics_loss(
        state: &mut AppState,
        event_loop: &ActiveEventLoop,
    ) -> bool {
        if state.frontend.graphics_lost.is_some() {
            return false;
        }
        let Some(error) = state.renderer.gpu.device_lost().map(str::to_owned) else {
            return false;
        };

        let error = match state.renderer.gpu.device_removed_reason() {
            Some(reason) => {
                log::error!("{reason}");
                format!("{error}. {reason}")
            }
            None => error,
        };
        log::info!("Closing: the graphics device is lost");
        let saved = save_match(state);

        let retry = crate::app::persistence::startup_backend::record_loss();
        state.frontend.graphics_lost = Some(GraphicsLost {
            error,
            saved,
            retry,
        });
        Self::close_game(state, event_loop);
        true
    }
}

fn save_match(state: &mut AppState) -> Option<String> {
    if !state.match_state.session_mode().is_single_player()
        || !state.match_state.sim_runtime.is_installed()
    {
        return None;
    }
    crate::app::match_runtime::sim_tick::finish_threaded_frame(state);
    if state.match_state.scenario_outcome.is_some() || state.match_state.scenario_exit.is_some() {
        return None;
    }
    let description = App::current_save_description(&state.match_state, &state.process_assets);
    match crate::app::persistence::commands::save_game(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &mut state.match_state,
        &state.persistence,
        &state.audio,
        &state.diag,
        &state.process_assets,
        &description,
        None,
    ) {
        Ok(path) => {
            log::info!("Saved the match to {}", path.display());
            Some(description)
        }
        Err(error) => {
            log::error!("Could not save the match: {error}");
            None
        }
    }
}
