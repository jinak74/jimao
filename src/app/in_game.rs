use super::{App, AppState, GameScreen, Instant, ModifiersState};
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;

impl App {

    pub(super) fn capture_returned_multiplayer_scenario(
        frontend: &mut crate::app::frontend::state::FrontendState,
        sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    ) {
        let gameplay_rng = sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .map(|simulation| {
                (
                    simulation.clone_scenario_rng(),
                    simulation.session().start_header(),
                )
            });
        if let Some((gameplay_rng, start_header)) = gameplay_rng
            && frontend
                .multiplayer_shell_runtime
                .capture_returned_gameplay_scenario(gameplay_rng, start_header)
        {
            log::info!("Returned gameplay Scenario cursor and header to the multiplayer shell");
        }
    }

    pub(crate) fn persist_returned_session_toggles(
        frontend: &mut crate::app::frontend::state::FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
    ) {
        if match_state.session_mode().is_network() {
            frontend.multiplayer_shell_runtime.persist_session_toggles();
        }
    }

    pub(super) fn return_to_main_menu(state: &mut AppState) {
        if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {

            runtime
                .simulation
                .reset_campaign_mission_counter_on_shell_exit();
        }
        Self::retire_running_scenario(state);
        state.frontend.screen = GameScreen::MainMenu;
        Self::resume_shell_after_match(state);
        log::info!("Returned to the shell");
    }

    pub(super) fn return_disconnected_to_main_menu(state: &mut AppState) {
        Self::record_match_result(
            &mut state.frontend,
            &state.match_state,
            super::cncnet::ExternalMatchResult::Disconnected,
        );
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        Self::browser_match_ended(
            &state.frontend,
            &state.match_state,
            super::cncnet::ExternalMatchResult::Disconnected,
        );
        Self::return_to_main_menu(state);
    }

    pub(super) fn leave_network_wait_to_main_menu(state: &mut AppState) {
        if state
            .match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.pending_network_wait())
        {
            crate::app::match_runtime::sim_tick::leave_network_wait(state);
        }
        Self::return_disconnected_to_main_menu(state);
    }

    fn retire_running_scenario(state: &mut AppState) {

        crate::app::match_runtime::sim_tick::finish_threaded_frame(state);
        if let Some(mut jol) = state.match_state.jol_match.take() {
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            super::jol_gui::finish_round(
                &mut state.frontend,
                jol.end_reason() == Some(jimao_jol_protocol::EndReason::Complete),
            );
            let _ = jol.leave();
        }

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        Self::browser_match_ended(
            &state.frontend,
            &state.match_state,
            super::cncnet::ExternalMatchResult::Quit,
        );
        state.match_state.input.planning.reset();
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        crate::app::radar_movie::retire(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence,
            wall_ms,
        );
        crate::app::commander_feedback::retire(&mut state.match_state.match_presentation);
        crate::app::chrono_screen::retire(
            &state.frontend.screen,
            &mut state.match_state,
            &mut state.audio,
            wall_ms,
        );
        if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {

            runtime.simulation.retire_scenario_started();
        }
        state.match_state.scenario_restart_requested = false;
        state.match_state.debug_pause = false;
        crate::app::input::pause_menu::on_match_end(
            &mut state.platform,
            &state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &mut state.persistence,
        );
        state.match_state.match_presentation.options_page_category = None;
        state.match_state.match_presentation.in_game_menu =
            crate::ui::pause_menu::InGameMenuState::Closed;
        state.match_state.match_presentation.dialog_ui = Default::default();
        state.match_state.match_presentation.diplomacy_page = Default::default();
        state.match_state.match_presentation.sound_dialog = None;
        state.match_state.match_presentation.saved_game_browser = None;
        state.match_state.network_failure = None;

        crate::app::match_runtime::sim_tick::flush_replay_log(state);
        state.match_state.frame_stopped = false;
        Self::capture_returned_multiplayer_scenario(
            &mut state.frontend,
            &state.match_state.sim_runtime,
        );
        Self::persist_returned_session_toggles(&mut state.frontend, &state.match_state);
        state.match_state.startup.clear();
        state.match_state.scenario_elapsed_clock.reset();
        state.audio.stop_theme();

        if let Some(ref mut sfx) = state.audio.sfx_player {
            sfx.stop_all();
        }
        state.audio.restore_sound_master();
        state.match_state.match_audio.reset_for_new_match();
        state.match_state.input.zoom_level = 1.0;
        state.match_state.input.zoom_target = 1.0;

        state.renderer.hd_art_zoom_pending = true;
    }

    pub(super) fn prepare_campaign_restart(
        match_state: &crate::app::match_runtime::state::MatchState,
        profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) -> Option<crate::app::match_bootstrap::PreparedCampaignStartup> {
        let campaign = match_state.startup.installed_campaign()?;
        let game_speed = match_state
            .sim_runtime
            .runtime()
            .map_or(profile.game_speed, |runtime| {
                runtime.simulation.session().game_options().game_speed
            });
        Some(campaign.restart(
            profile.difficulty,
            game_speed,
            &mut crate::app::match_bootstrap::OrdinaryMatchSeedClock,
        ))
    }

    fn restart_campaign_scenario(state: &mut AppState) {
        let Some(startup) =
            Self::prepare_campaign_restart(&state.match_state, &state.persistence.options_profile)
        else {
            log::warn!("Restart has no installed campaign start; returning to the shell");
            Self::return_to_main_menu(state);
            return;
        };
        log::info!("Restarting campaign mission {}", startup.scenario());

        if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {
            let _ = runtime.simulation.take_executed_exit_owner();
        }
        Self::retire_running_scenario(state);

        state.frontend.screen = GameScreen::MainMenu;
        Self::start_campaign_scenario(
            state,
            crate::app::loading::pump::LoadingRequest::campaign(startup),
        );
    }

    pub(super) fn consume_scenario_restart_request(state: &mut AppState) {
        if Self::house_outcome_wait_pending(&state.match_state.sim_runtime) {
            return;
        }
        if !std::mem::take(&mut state.match_state.scenario_restart_requested) {
            return;
        }
        let outcome_ready = Self::local_outcome_exit_ready(&state.match_state);
        let route = crate::app::match_runtime::scenario_exit::route_scenario_termination(
            crate::app::match_runtime::scenario_exit::TerminationRequests {
                outcome_ready,
                restart: true,
                exit: false,
            },
        );
        if state.match_state.scenario_exit.is_some()
            || route != Some(crate::app::match_runtime::scenario_exit::TerminationRoute::Restart)
        {
            log::info!("Restart request dropped by a higher-priority scenario termination");
            return;
        }
        Self::restart_campaign_scenario(state);
    }

    pub(super) fn local_outcome_exit_ready(
        match_state: &crate::app::match_runtime::state::MatchState,
    ) -> bool {
        let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return false;
        };
        crate::app::input::commands::preferred_local_owner(match_state)
            .as_deref()
            .and_then(|owner| sim.interner().get(owner))
            .is_some_and(|owner| sim.ready_outcome_for_owner(owner).is_some())
    }

    pub(crate) fn house_outcome_wait_pending(
        sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    ) -> bool {
        sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.pending_outcome_wait().is_some())
    }

    pub(super) fn set_window_active(
        platform: &mut PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        persistence: &PersistenceState,
        audio: &mut AppAudioRuntime,
        active: bool,
    ) {
        if platform.window_active == active {
            return;
        }
        platform.window_active = active;
        Self::sync_window_movies(
            platform,
            frontend,
            match_state.session_mode(),
            &mut match_state.match_presentation,
        );
        if active {
            platform.clear_attention();
        }
        match_state.input.keys_held.clear();

        match_state.input.formation_line.clear_key();
        match_state.input.hotkey_modifiers = ModifiersState::empty();
        platform.live_modifiers = ModifiersState::empty();
        platform.held_modifier_keys.clear();
        match_state.input.type_select.clear_held();
        crate::app::input::planning_mode::release_on_focus_change(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
        );

        if let Some(player) = audio.music_player.as_mut() {
            player.set_focus_output_active(active);
        }
        if let Some(player) = audio.sfx_player.as_mut() {
            player.set_focus_output_active(active);
        }
        if platform.pause_on_focus_loss && active && match_state.session_mode().is_single_player() {

            platform.frame_pacer.reset_for_immediate_frame();
        }
        if active {
            platform.window.request_redraw();
        }
        log::info!(
            "Window {}",
            if active { "activated" } else { "deactivated" }
        );
    }

    fn sync_window_movies(
        platform: &PlatformState,
        frontend: &mut FrontendState,
        session: SessionMode,
        presentation: &mut MatchPresentationState,
    ) {
        if !platform.movie_activity(None).runs() {
            frontend.main_menu_movie_clock.pause();
        }
        if let Some(movie) = frontend.fullscreen_movie.as_mut() {
            movie.sync_window(platform, session);
        }
        crate::app::radar_movie::sync_activity(platform, session, presentation);
    }

    pub(super) fn set_window_hidden(
        platform: &mut PlatformState,
        frontend: &mut FrontendState,
        session: SessionMode,
        presentation: &mut MatchPresentationState,
        hidden: bool,
    ) {
        if platform.window_hidden == hidden {
            return;
        }
        platform.window_hidden = hidden;
        Self::sync_window_movies(platform, frontend, session, presentation);
        if !hidden {
            platform.window.request_redraw();
        }
    }

    pub(super) fn in_game_menu_owns_escape(
        presentation: &crate::app::presentation::state::MatchPresentationState,
    ) -> bool {
        crate::ui::pause_menu::escape_belongs_to_modal_machine(presentation.in_game_menu)
    }

    pub(super) fn route_in_game_menu_escape(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
    ) {
        use crate::ui::pause_menu::InGameMenuState;

        let current = match_state.match_presentation.in_game_menu;
        if current == InGameMenuState::Menu
            && (crate::app::input::pause_menu::close_options_list(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
            ) || crate::app::input::pause_menu::back_from_options(
                &mut match_state.match_presentation,
            ))
        {
            return;
        }
        Self::enter_in_game_menu_state(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            current.on_escape(),
        );
    }

    pub(crate) fn enter_in_game_menu_state(
        platform: &mut PlatformState,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
        next: crate::ui::pause_menu::InGameMenuState,
    ) {
        use crate::ui::pause_menu::InGameMenuState;

        let previous = match_state.match_presentation.in_game_menu;
        if previous == next {
            return;
        }
        if !previous.is_open() && next.is_open() && !Self::state_machine_admits_modal(match_state) {
            return;
        }
        if previous == InGameMenuState::Menu {
            crate::app::input::pause_menu::on_close(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
            );
        }
        if !next.is_open() {

            match_state.match_presentation.options_page_category = None;
        }
        let was_open = previous.is_open();
        let will_be_open = next.is_open();
        if !was_open && will_be_open {

            Self::ensure_skirmish_shell_chrome(
                renderer,
                frontend,
                process_assets,
                &persistence.options_profile,
            );
        }
        if was_open != will_be_open {
            let locked = crate::app::input::campaign_input::is_locked(match_state);
            let cursor = &mut match_state.input.cursor_visibility;
            if will_be_open {
                cursor.show_for_menus();
            } else {
                cursor.leave_menus(locked);
            }
        }
        if was_open != will_be_open {

            if will_be_open {
                audio.enter_state_machine_pause();
            } else {
                audio.exit_state_machine_pause();
            }
        }
        if was_open != will_be_open && !match_state.session_mode().is_network() {
            let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            if will_be_open
                || match_state
                    .match_presentation
                    .radar_anim
                    .as_ref()
                    .is_some_and(|radar| radar.movie_pause())
            {
                match_state.scenario_elapsed_clock.pause(now_ms);
            } else {
                match_state.scenario_elapsed_clock.resume(now_ms);
            }
        }
        match_state.match_presentation.in_game_menu = next;
        crate::app::radar_movie::sync_activity(
            platform,
            match_state.session_mode(),
            &mut match_state.match_presentation,
        );

        match_state.match_presentation.dialog_ui.close_all();
        match_state.match_presentation.diplomacy_page = Default::default();
        match_state.match_presentation.sound_dialog = None;
        if will_be_open {

            match_state.input.cancel_tactical_drag();
            crate::app::input::chrome_input::cancel(&mut match_state.match_presentation);
        }
        if next == InGameMenuState::Menu {
            match_state.match_presentation.pause_menu_has_saves =
                persistence.repository.has_browser_entry();
            crate::app::input::pause_menu::on_open(
                platform,
                &renderer.performance_overlay,
                frontend,
                match_state,
                process_assets,
                audio.launcher_audio_available,
                &persistence.options_profile,
            );
        }
        if next == InGameMenuState::AbortConfirm {
            crate::app::input::abort::on_open(match_state);
        }

        match_state.debug_pause = false;
        if !next.is_open() {

            platform.frame_pacer.reset_for_immediate_frame();
        }
        platform.window.request_redraw();
    }

    fn state_machine_admits_modal(
        match_state: &mut crate::app::match_runtime::state::MatchState,
    ) -> bool {
        if Self::house_outcome_wait_pending(&match_state.sim_runtime) {
            return false;
        }

        if crate::app::commander_feedback::verdict_is_waiting_for_clip(
            &match_state.match_presentation,
        ) {
            return true;
        }
        let sim = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.simulation);
        let latch = Self::state_machine_admission(
            sim.is_some_and(|sim| !sim.session().uses_campaign_world()),
            match_state.match_presentation.modal_latch,
            sim.and_then(|sim| {
                sim.session()
                    .current_house()
                    .and_then(|house| sim.houses().get(&house))
            }),
        );
        if let Some(latch) = latch {
            match_state.match_presentation.modal_latch = latch;
        }
        latch.is_some()
    }

    pub(crate) fn state_machine_admission(
        uses_match_latch: bool,
        latch: bool,
        local: Option<&crate::sim::house_state::HouseState>,
    ) -> Option<bool> {
        let Some(house) = local.filter(|_| uses_match_latch) else {
            return Some(latch);
        };
        if house.has_won() || house.has_lost() || house.is_to_die() {
            return None;
        }
        (latch || house.is_defeated()).then_some(true)
    }

    pub(crate) fn apply_in_game_modal_outcome(
        platform: &mut PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
        outcome: crate::ui::pause_menu::ModalOutcome,
    ) {
        use crate::ui::pause_menu::ModalOutcome;
        match outcome {
            ModalOutcome::Stay => {}
            ModalOutcome::Enter(next) => Self::enter_in_game_menu_state(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                next,
            ),
            ModalOutcome::LeaveMatch { destruct } => {
                if destruct {
                    Self::queue_local_destruct(match_state);
                }
                Self::exit_match_to_shell(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    audio,
                    persistence,
                )
            }
            ModalOutcome::Observe => {

                Self::queue_local_destruct(match_state);
                match_state.match_presentation.modal_latch = false;
                Self::enter_in_game_menu_state(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    audio,
                    persistence,
                    crate::ui::pause_menu::InGameMenuState::Closed,
                );
            }
            ModalOutcome::RestartScenario => {

                match_state.scenario_restart_requested = true;
                Self::enter_in_game_menu_state(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    audio,
                    persistence,
                    crate::ui::pause_menu::InGameMenuState::Closed,
                );
            }
        }
    }

    fn queue_local_destruct(match_state: &mut crate::app::match_runtime::state::MatchState) {
        let Some(owner) = crate::app::input::commands::preferred_local_owner(match_state) else {
            log::warn!("Abort DESTRUCT has no local command owner");
            return;
        };
        if crate::app::input::commands::try_schedule_command(
            match_state,
            &owner,
            crate::sim::command::Command::Destruct,
        )
        .is_none()
        {
            log::warn!("Abort DESTRUCT event could not be queued for '{owner}'");
        }
    }

    fn exit_match_to_shell(
        platform: &mut PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
    ) {

        if crate::app::commander_feedback::verdict_is_waiting_for_clip(
            &match_state.match_presentation,
        ) {
            let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            crate::app::commander_feedback::skip_verdict_clip(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                wall_ms,
            );
            Self::enter_in_game_menu_state(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                crate::ui::pause_menu::InGameMenuState::Closed,
            );
            return;
        }
        log::info!("Abort Mission confirmed — queueing EXIT event");

        match_state.match_presentation.modal_latch = false;
        if match_state.scenario_exit.is_some() {
            return;
        }
        let Some(owner) = crate::app::input::commands::preferred_local_owner(match_state) else {
            log::warn!("Abort Mission confirmation has no local command owner");
            return;
        };
        if crate::app::input::commands::try_schedule_command(
            match_state,
            &owner,
            crate::sim::command::Command::ExitMatch,
        )
        .is_none()
        {
            log::warn!("Abort Mission EXIT event could not be queued for '{owner}'");
            return;
        }
        Self::enter_in_game_menu_state(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            crate::ui::pause_menu::InGameMenuState::Closed,
        );
    }

    pub(super) fn consume_executed_abort_exit(
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        wall_ms: u64,
    ) {
        if Self::house_outcome_wait_pending(&match_state.sim_runtime) {
            return;
        }

        let local_owner = crate::app::input::commands::preferred_local_owner(match_state);
        let local_owner_id = local_owner.as_deref().and_then(|owner| {
            match_state
                .sim_runtime
                .runtime()
                .map(|rt| &rt.simulation)
                .and_then(|sim| sim.interner().get(owner))
        });
        let local_outcome_exit_ready = Self::local_outcome_exit_ready(match_state);

        if !match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.executed_exit_owner_pending())
        {
            return;
        }
        let executed_owner = match_state
            .sim_runtime
            .write_sim(SimWrite::Lifecycle)
            .map(|rt| &mut rt.simulation)
            .and_then(|sim| sim.take_executed_exit_owner());
        let Some(executed_owner) = executed_owner else {
            return;
        };
        if Some(executed_owner) != local_owner_id {
            log::warn!("Ignoring executed EXIT event not owned by the local player");
            return;
        }
        if crate::app::match_runtime::scenario_exit::route_scenario_termination(
            crate::app::match_runtime::scenario_exit::TerminationRequests {
                outcome_ready: local_outcome_exit_ready,
                exit: true,
                ..Default::default()
            },
        ) != Some(crate::app::match_runtime::scenario_exit::TerminationRoute::Exit)
        {

            return;
        }
        if match_state.scenario_exit.is_some() {
            return;
        }

        match_state.scenario_outcome = None;
        Self::record_match_result(
            frontend,
            match_state,
            super::cncnet::ExternalMatchResult::Quit,
        );

        crate::app::radar_movie::retire(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            wall_ms,
        );
        crate::app::commander_feedback::retire(&mut match_state.match_presentation);
        crate::app::chrono_screen::retire(&frontend.screen, match_state, audio, wall_ms);
        let elapsed_seconds = match_state.scenario_elapsed_clock.stop(wall_ms);

        audio.fade_out_theme(wall_ms);
        let destination = Self::aborted_score_destination(
            frontend,
            match_state,
            process_assets,
            &persistence.options_profile,
            elapsed_seconds,
        )
        .unwrap_or(crate::app::match_runtime::scenario_exit::ScenarioExitDestination::MainMenu);
        let showed_score = !matches!(
            &destination,
            crate::app::match_runtime::scenario_exit::ScenarioExitDestination::MainMenu
        );
        let mut scenario_exit =
            crate::app::match_runtime::scenario_exit::ScenarioExitCascade::start(
                wall_ms,
                destination,
            );
        if showed_score {
            scenario_exit = scenario_exit.with_battle_control_terminated();
        }

        if let Some(action) = scenario_exit.take_start_voice_action() {
            Self::apply_scenario_exit_voice_action(match_state, process_assets, audio, action);
        }
        match_state.scenario_exit = Some(scenario_exit);
    }

    fn aborted_score_destination(
        frontend: &mut crate::app::frontend::state::FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
        process_assets: &crate::app::process_assets::ProcessAssets,
        options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
        elapsed_seconds: i32,
    ) -> Option<crate::app::match_runtime::scenario_exit::ScenarioExitDestination> {
        let eligible = match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| !runtime.simulation.session().uses_campaign_world())
            && match_state.jol_match.is_none()
            && !crate::app::cooperative_round::applies(match_state)
            && !match_state.map_basic.skip_score.unwrap_or(false);
        if !eligible {
            return None;
        }

        frontend.finished_game_count = frontend.finished_game_count.saturating_add(1);
        log::info!("Abort Mission: the score page follows ({elapsed_seconds} s played)");
        Some(
            crate::app::match_runtime::scenario_exit::ScenarioExitDestination::Score {
                title: crate::app::match_runtime::scenario_exit::outcome_title(
                    crate::sim::house_state::HouseOutcomeKind::Defeat,
                ),
                detail: crate::i18n::tr("JIM:YouLeftTheBattle"),
                model: crate::app::match_runtime::sim_tick::build_aborted_score_screen_model(
                    frontend,
                    match_state,
                    process_assets,
                    options_profile,
                    elapsed_seconds,
                ),
            },
        )
    }
}

impl App {

    pub(super) fn persist_settings_on_quit(
        platform: &crate::app::PlatformState,
        profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
    ) {
        crate::app::persistence::options::persist_options_profile(platform, profile);
    }

    pub(super) fn start_quit_cascade(
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
    ) {
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        crate::app::radar_movie::retire(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            wall_ms,
        );
        crate::app::commander_feedback::retire(&mut match_state.match_presentation);
        crate::app::chrono_screen::retire(&frontend.screen, match_state, audio, wall_ms);
        audio.fade_out_theme(wall_ms);
        frontend.quit_cascade = Some(crate::app::frontend::quit_cascade::QuitCascade::start(
            Instant::now(),
        ));
    }

    pub(super) fn drive_scenario_exit(state: &mut AppState, wall_ms: u64) {
        if state.match_state.scenario_exit.is_none() {
            return;
        }
        let master_moving = state.audio.sound_master_moving();
        let poll_voices = state
            .match_state
            .scenario_exit
            .as_ref()
            .is_some_and(|exit| exit.needs_voice_poll(wall_ms, master_moving));
        let voices_active = poll_voices
            && match (
                &mut state.audio.sfx_player,
                state.process_assets.manager(),
                state.process_assets.audio_catalog(),
            ) {
                (Some(sfx), Some(assets), Some(catalog)) => {
                    sfx.pump_and_check_voices(catalog.eva(), assets, catalog.index())
                }
                _ => false,
            };
        let tick = state
            .match_state
            .scenario_exit
            .as_mut()
            .expect("scenario exit remains present")
            .tick(wall_ms, master_moving, voices_active);

        state
            .audio
            .apply_scenario_exit_tick(&tick, state.process_assets.manager(), wall_ms);
        if !tick.finished {
            return;
        }

        let destination = state.match_state.scenario_exit.as_mut().and_then(
            crate::app::match_runtime::scenario_exit::ScenarioExitCascade::take_destination,
        );
        state.match_state.scenario_exit = None;
        let Some(destination) = destination else {
            log::error!("Scenario exit finished without a destination");
            return;
        };

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            Self::browser_match_ended(
                &state.frontend,
                &state.match_state,
                super::cncnet::ExternalMatchResult::Quit,
            );
            if state.frontend.external_launch {
                Self::return_to_main_menu(state);
                return;
            }
        }
        let movie = state.process_assets.native_rules().and_then(|rules| {
            crate::app::campaign_victory::win_movie(
                &destination,
                &state.match_state.map_basic,
                rules.movies(),
            )
            .map(str::to_owned)
        });
        if let Some(movie) = movie {

            state.frontend.screen = GameScreen::MainMenu;
            Self::start_fullscreen_movie(
                state,
                &movie,
                crate::app::frontend::fullscreen_movie::MovieReturn::CampaignResult(Box::new(
                    destination,
                )),
            );
        } else {
            Self::complete_scenario_exit(state, destination);
        }
    }

    pub(super) fn complete_scenario_exit(
        state: &mut AppState,
        destination: crate::app::match_runtime::scenario_exit::ScenarioExitDestination,
    ) {
        use crate::app::match_runtime::scenario_exit::ScenarioExitDestination;
        match destination {
            ScenarioExitDestination::Score {
                title,
                detail,
                model,
            } => {
                Self::open_score_page(
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    model,
                    title,
                    detail,
                );
            }
            ScenarioExitDestination::CampaignScore {
                title,
                detail,
                model,
            } => {
                Self::open_campaign_score_page(
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &mut state.audio,
                    model,
                    title,
                    detail,
                );
            }
            ScenarioExitDestination::CampaignVictoryContinue => {
                Self::leave_mission_result_screen(state)
            }
            ScenarioExitDestination::CampaignDefeat => Self::begin_campaign_defeat(state),
            ScenarioExitDestination::CooperativeResult { .. } => {
                Self::leave_mission_result_screen(state)
            }
            ScenarioExitDestination::MainMenu => {
                Self::return_to_main_menu(state);
            }
        }
    }

    fn apply_scenario_exit_voice_action(
        match_state: &crate::app::match_runtime::state::MatchState,
        process_assets: &crate::app::process_assets::ProcessAssets,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
        action: crate::app::match_runtime::scenario_exit::ScenarioExitVoiceAction,
    ) {
        match action {
            crate::app::match_runtime::scenario_exit::ScenarioExitVoiceAction::InterruptBattleControlTerminated => {
                if match_state.local_player_owner().is_none() {
                    log::warn!("Battle-control termination EVA has no pinned local owner");
                    return;
                }

                if let (Some(sfx), Some(assets), Some(catalog)) = (&mut audio.sfx_player, process_assets.manager(), process_assets.audio_catalog()) {
                    let _ = sfx.play_eva(
                        "EVA_BattleControlTerminated",
                        Some(crate::rules::sound_ini::EvaType::Interrupt),
                        catalog.eva(),
                        assets,
                        catalog.index(),
                    );
                }
            }
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {

    #[test]
    fn only_the_transition_owner_writes_the_in_game_menu_state() {
        fn direct_writers(dir: &std::path::Path, writers: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    direct_writers(&path, writers);
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs") || path.ends_with("in_game.rs") {
                    continue;
                }
                let source: String = std::fs::read_to_string(&path)
                    .unwrap()
                    .split_whitespace()
                    .collect();
                if source
                    .match_indices(".in_game_menu=")
                    .any(|(at, write)| !source[at + write.len()..].starts_with('='))
                {
                    writers.push(path);
                }
            }
        }
        let mut writers = Vec::new();
        direct_writers(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app"),
            &mut writers,
        );
        assert!(writers.is_empty(), "{writers:?}");
    }
}
