#[cfg(test)]
use super::diagnostics::state::DiagnosticsState;
use super::frontend::state::FrontendState;
use super::input::precedence::{ModalPage, ScreenPage};
use super::loading::transitions;
use super::match_runtime::frame_pacer::{LocalFramePacer, MotionInterval};
use super::match_runtime::redraw_gate::ProbeVerdict;
use super::match_runtime::state::MatchState;
use super::persistence::PersistenceState;
use super::presentation::state::MatchPresentationState;
use super::process_assets::ProcessAssets;
use super::renderer_state::RendererState;
use super::{ActiveEventLoop, App, AppState, GameScreen, Instant, PlatformState, Result, render, sim_tick};

fn match_screen_runs_while_hidden(
    screen: &GameScreen,
    campaign_result: bool,
    active_in_game: impl FnOnce() -> bool,
) -> bool {
    campaign_result || (*screen == GameScreen::InGame && active_in_game())
}

#[derive(Default)]
pub(super) struct RuntimeServiceResult {
    pub(super) quit_requested: bool,
    pub(super) main_tick_admitted: bool,

    pub(super) screen_shake_offset: Option<[i32; 2]>,
    pub(super) completed_frames: u32,
    last_frame_completed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameRenderOutcome {
    Presented,
    Unavailable,
    Deferred,

    Unchanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FramePass {
    Draw,

    Probe,
}

fn unit_draw_clock(
    platform: &PlatformState,
    match_state: &MatchState,
    enabled: bool,
    exact: bool,
) -> (u32, Option<MotionInterval>) {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return (0, None);
    };
    let sim = &runtime.simulation;
    let frame = sim.session().binary_frame();
    let interval = if enabled
        && !exact
        && !match_state.paused()
        && !sim.session().scenario_paused()
        && !match_state.frame_stopped
        && !sim.pending_network_wait()
        && sim.pending_network_failure().is_none()
        && match_state.scenario_exit.is_none()
        && match_state.scenario_outcome.is_none()
        && (!match_state.match_diagnostics.is_replay_playback()
            || match_state.match_diagnostics.playback_can_advance())
    {
        platform.frame_pacer.motion_interval(frame)
    } else {
        None
    };
    (frame, interval)
}

fn shake_central_rect(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
    target: &wgpu::Texture,
) -> [u32; 4] {
    let source_height = renderer.render_height(screen);

    let sidebar_frame = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &presentation.sidebar_layout_spec,
    );
    let (_, _, tactical_width, _) = sidebar_frame.tactical_rect();
    let (central_source_x, central_source_width) = (
        sidebar_frame.tactical_rect().0,
        tactical_width.min(renderer.render_width(screen)),
    );

    if let Some(geometry) = renderer.upscale_pass.as_ref().map(|pass| pass.geometry()) {
        let (frame_width, frame_height) = geometry.frame_size();
        let scaled = |source: u32| source.saturating_mul(geometry.percent).saturating_div(100);
        let central_x = scaled(central_source_x).min(frame_width);
        let central_width = scaled(central_source_width);
        [
            geometry.origin.0 + central_x,
            geometry.origin.1,
            central_width.min(frame_width - central_x),
            frame_height.min(target.height().saturating_sub(geometry.origin.1)),
        ]
    } else {
        let central_x = central_source_x.min(target.width());
        [
            central_x,
            0,
            central_source_width.min(target.width() - central_x),
            source_height.min(target.height()),
        ]
    }
}

fn apply_screen_shake(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    offset_px: [i32; 2],
) {
    let central_rect = shake_central_rect(
        platform,
        renderer,
        screen,
        presentation,
        persistence,
        target,
    );
    let device = &renderer.gpu.device;
    renderer
        .screen_presentation
        .apply_offset_px(device, encoder, target, central_rect, offset_px);
}

impl App {

    fn drain_radar_terrain_marks(match_state: &mut MatchState) {
        if !match_state.sim_runtime.is_lent() {
            sim_tick::drain_radar_terrain_marks(match_state);
        }
    }

    pub(super) fn release_held_events(&mut self, event_loop: &ActiveEventLoop) {
        if self.held_window_events.is_empty() {
            return;
        }
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if !state.match_state.sim_runtime.pass_may_run(false) {
            return;
        }
        sim_tick::finish_threaded_frame(state);
        state.platform.window_events_held = false;
        for (window, event) in std::mem::take(&mut self.held_window_events) {
            winit::application::ApplicationHandler::window_event(self, event_loop, window, event);
        }
    }

    pub(super) fn next_local_frame_due(
        frame_pacer: &LocalFramePacer,
        screen: &GameScreen,
        match_state: &MatchState,
        now: Instant,
    ) -> Option<Instant> {
        if *screen != GameScreen::InGame {
            return None;
        }
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        let until = if let Some(tick_ms) = match_state.match_diagnostics.jol_playback_tick_ms() {
            frame_pacer.until_fixed_frame(wall_ms, tick_ms)
        } else {
            let (game_speed, network_fps) = sim_tick::local_pacing_inputs(match_state);
            frame_pacer.until_next_frame(wall_ms, game_speed, network_fps)
        };
        until.map(|left| now + left)
    }

    pub(super) fn match_service_wake(
        frame_pacer: &LocalFramePacer,
        screen: &GameScreen,
        match_state: &MatchState,
        now: Instant,
    ) -> Instant {
        let service = now + crate::app::match_runtime::frame_pacer::SERVICE_WAKE;
        Self::next_local_frame_due(frame_pacer, screen, match_state, now)
            .filter(|due| *due > now)
            .map_or(service, |due| due.min(service))
    }

    pub(super) fn service_match_runtime(
        state: &mut AppState,
        run: &dyn crate::app::RunHost,
        simulation_allowed: bool,
        catch_up_allowed: bool,
        wait_for_tick: bool,
    ) -> RuntimeServiceResult {

        let cost = crate::app::spawn_frame_cost::begin(&state.frontend.external_progress);
        let result = Self::service_match_runtime_pass(
            state,
            run,
            simulation_allowed,
            catch_up_allowed,
            wait_for_tick,
        );
        crate::app::spawn_frame_cost::end_service(&mut state.frontend.external_progress, cost);
        result
    }

    fn service_match_runtime_pass(
        state: &mut AppState,
        run: &dyn crate::app::RunHost,
        simulation_allowed: bool,
        catch_up_allowed: bool,
        wait_for_tick: bool,
    ) -> RuntimeServiceResult {
        if state.persistence.pending_load.is_some() {
            return RuntimeServiceResult::default();
        }

        if !state.match_state.sim_runtime.pass_may_run(wait_for_tick) {
            sim_tick::service_beside_tick(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
            );
            return RuntimeServiceResult {
                screen_shake_offset: (state.frontend.screen == GameScreen::InGame).then(|| {
                    state
                        .match_state
                        .match_presentation
                        .screen_shake
                        .service_offset_snapshot(None, false)
                }),
                ..RuntimeServiceResult::default()
            };
        }
        let started = Instant::now();
        let mut result = RuntimeServiceResult::default();

        let (watcher_catching_up, restoring) = (false, false);
        let profile = &state.persistence.options_profile;
        let (sound, voice) = (
            f64::from(profile.sound_volume),
            f64::from(profile.voice_volume),
        );
        state.audio.mute_for_restore(restoring, sound, voice);
        let catch_up_allowed = catch_up_allowed
            && state.match_state.match_diagnostics.jol_playback_tick_ms().is_none();
        let mut attempts = 0;
        loop {
            if catch_up_allowed {

                state.platform.frame_pacer.begin_service_pass(
                    started,
                    attempts,
                    watcher_catching_up,
                );
            }
            let before = state.match_state.sim_runtime.runtime().map(|runtime| {
                (
                    runtime.simulation.session().tick(),
                    runtime.simulation.session().binary_frame(),
                )
            });
            let pass = Self::service_match_runtime_once(state, run, simulation_allowed);
            result.main_tick_admitted |= pass.main_tick_admitted;
            result.screen_shake_offset = pass.screen_shake_offset;
            result.quit_requested |= pass.quit_requested;
            let after = state.match_state.sim_runtime.runtime().map(|runtime| {
                (
                    runtime.simulation.session().tick(),
                    runtime.simulation.session().binary_frame(),
                )
            });
            result.last_frame_completed = pass.main_tick_admitted
                && before.zip(after).is_some_and(|(before, after)| {
                    after.0 == before.0.wrapping_add(1) && after.1 == before.1.wrapping_add(1)
                });
            result.completed_frames += u32::from(result.last_frame_completed);
            attempts += 1;
            if result.quit_requested
                || !simulation_allowed
                || !catch_up_allowed
                || state.frontend.screen != GameScreen::InGame
                || state.match_state.scenario_exit.is_some()
                || state.match_state.scenario_outcome.is_some()
                || Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || crate::app::match_runtime::network_failure::pending(&state.frontend.screen, &state.match_state)
                || !crate::app::match_runtime::frame_pacer::LocalFramePacer::permits_catch_up(
                    attempts,
                    started.elapsed(),
                    watcher_catching_up,
                )

                || state.match_state.sim_runtime.is_lent()
            {
                break;
            }
            let Some(runtime) = state.match_state.sim_runtime.runtime() else {
                break;
            };
            let session = runtime.simulation.session();
            if before == Some((session.tick(), session.binary_frame())) {
                break;
            }

            let (game_speed, network_fps) = sim_tick::local_pacing_inputs(&state.match_state);
            if !state.platform.frame_pacer.should_admit(
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
                game_speed,
                network_fps,
                false,
            ) {
                break;
            }
        }
        state.platform.frame_pacer.end_service();
        result
    }

    fn service_match_runtime_once(
        state: &mut AppState,
        run: &dyn crate::app::RunHost,
        simulation_allowed: bool,
    ) -> RuntimeServiceResult {

        sim_tick::finish_threaded_frame(state);
        let mut main_tick_admitted = false;

        let network_wait_pending = state
            .match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.pending_network_wait());
        let in_game = state.frontend.screen == GameScreen::InGame;

        let input_is_active = in_game
            && (!crate::app::state::focus_freeze_active(&state.platform, &state.match_state)
                || Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || network_wait_pending);
        let input_frame = input_is_active.then(|| {
            state
                .match_state
                .sim_runtime
                .runtime()
                .map(|rt| rt.simulation.session().binary_frame())
        });
        let screen_shake_offset = if in_game {
            let paused_render_path = state.match_state.match_presentation.in_game_menu.is_open();
            Some(
                state
                    .match_state
                    .match_presentation
                    .screen_shake
                    .service_offset_snapshot(input_frame.flatten(), paused_render_path),
            )
        } else {
            None
        };
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::synchronize_observer(
            &mut state.diag,
            &mut state.match_state,
        );
        #[cfg(feature = "debug-tools")]
        crate::app::debug_tools::service(state);

        let scenario_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        if state.match_state.match_diagnostics.is_replay_playback() {

            #[cfg(target_os = "android")]
            crate::app::mobile_hud::tick(state);
            crate::app::match_runtime::sim_tick::pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
                scenario_now_ms,
            );
            if in_game && simulation_allowed {
                main_tick_admitted =
                    sim_tick::advance_in_game_runtime(state, scenario_now_ms, false);
            }
            return RuntimeServiceResult {
                main_tick_admitted,
                screen_shake_offset,
                ..Default::default()
            };
        }
        Self::poll_external_launch_progress(&mut state.frontend, &state.match_state);
        Self::poll_spawn_actions(state);
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        crate::app::mobile_hud::tick(state);

        if crate::app::match_runtime::network_failure::pending(
            &state.frontend.screen,
            &state.match_state,
        ) {

            crate::app::match_runtime::network_failure::show(
                &state.platform,
                &mut state.frontend.shell_controller,
                &mut state.match_state,
            );
            crate::app::match_runtime::sim_tick::pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
                scenario_now_ms,
            );
            let frame_stopped = state.match_state.frame_stopped;
            if crate::app::match_runtime::network_failure::take_acknowledged(
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
            ) {

                if !frame_stopped {
                    main_tick_admitted =
                        crate::app::match_runtime::sim_tick::resume_after_network_failure(state);

                    Self::consume_scenario_restart_request(state);
                    Self::consume_executed_abort_exit(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &state.persistence,
                        scenario_now_ms,
                    );
                    crate::app::match_runtime::sim_tick::drive_local_player_outcome_exit(
                        state,
                        scenario_now_ms,
                    );
                    Self::drive_scenario_exit(state, scenario_now_ms);
                }

                if matches!(state.frontend.screen, GameScreen::InGame)
                    && (frame_stopped
                        || (state.match_state.scenario_exit.is_none()
                            && state.match_state.scenario_outcome.is_none()))
                {

                    Self::return_disconnected_to_main_menu(state);
                }
            }
            return RuntimeServiceResult {
                main_tick_admitted,
                screen_shake_offset,
                ..Default::default()
            };
        }
        if Self::house_outcome_wait_pending(&state.match_state.sim_runtime) {

            crate::app::match_runtime::sim_tick::pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
                scenario_now_ms,
            );
            main_tick_admitted = sim_tick::advance_in_game_runtime(state, scenario_now_ms, false);
            if !Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                && !crate::app::match_runtime::network_failure::pending(
                    &state.frontend.screen,
                    &state.match_state,
                )
            {
                Self::consume_scenario_restart_request(state);
                Self::consume_executed_abort_exit(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &state.persistence,
                    scenario_now_ms,
                );
                crate::app::match_runtime::sim_tick::drive_local_player_outcome_exit(
                    state,
                    scenario_now_ms,
                );
                Self::drive_scenario_exit(state, scenario_now_ms);
            }
            return RuntimeServiceResult {
                main_tick_admitted,
                screen_shake_offset,
                ..Default::default()
            };
        }

        Self::consume_scenario_restart_request(state);
        Self::consume_executed_abort_exit(
            &state.platform,
            &state.renderer,
            &state.diag,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence,
            scenario_now_ms,
        );
        crate::app::match_runtime::sim_tick::drive_local_player_outcome_exit(
            state,
            scenario_now_ms,
        );

        Self::drive_scenario_exit(state, scenario_now_ms);

        if state.frontend.quit_cascade.is_some() {
            let now = Instant::now();
            let waiting = state.audio.theme_still_playing()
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
            let finished = state
                .frontend
                .quit_cascade
                .as_ref()
                .expect("cascade present")
                .finished(now, waiting);
            if finished {

                state.audio.stop_theme();
                state.frontend.quit_cascade = None;

                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                if state.frontend.external_launch {
                    Self::finish_browser_external_launch(state, None);

                    if let Some(event_loop) = run.event_loop() {
                        Self::poll_browser_exit(state, event_loop);
                    }
                    return RuntimeServiceResult {
                        quit_requested: true,
                        main_tick_admitted,
                        screen_shake_offset,
                        ..Default::default()
                    };
                }

                run.exit();
                return RuntimeServiceResult {
                    quit_requested: true,
                    main_tick_admitted,
                    screen_shake_offset,
                    ..Default::default()
                };
            }
        }

        let main_tick_pumps_audio = crate::app::match_runtime::sim_tick::main_tick_owns_audio_pump(
            &state.frontend.screen,
            &state.match_state,
            simulation_allowed,
        );
        if main_tick_pumps_audio {
            crate::app::match_runtime::sim_tick::service_audio_outputs(
                &state.frontend.screen,
                &state.match_state,
                &mut state.audio,
                scenario_now_ms,
            );
        } else {
            crate::app::match_runtime::sim_tick::pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
                scenario_now_ms,
            );
        }
        crate::app::radar_movie::service(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence,
            scenario_now_ms,
        );
        crate::app::commander_feedback::service(
            &state.renderer,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence.options_profile,
            scenario_now_ms,
        );

        let network_frame_pending = state
            .match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.pending_network_wait());

        if matches!(state.frontend.screen, GameScreen::InGame)
            && (network_frame_pending
                || (simulation_allowed
                    && !crate::app::state::focus_freeze_active(
                        &state.platform,
                        &state.match_state,
                    )
                    && state.match_state.scenario_exit.is_none()
                    && state.match_state.scenario_outcome.is_none()
                    && !Self::local_outcome_exit_ready(&state.match_state)))
        {
            let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();

            main_tick_admitted =
                sim_tick::advance_in_game_runtime(state, now_ms, main_tick_pumps_audio);
            if Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || crate::app::match_runtime::network_failure::pending(
                    &state.frontend.screen,
                    &state.match_state,
                )
            {
                return RuntimeServiceResult {
                    main_tick_admitted,
                    screen_shake_offset,
                    ..Default::default()
                };
            }

            Self::consume_executed_abort_exit(
                &state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
                now_ms,
            );

            crate::app::match_runtime::sim_tick::drive_local_player_outcome_exit(state, now_ms);
            Self::drive_scenario_exit(state, now_ms);
        }
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::publish_if_due(
            &state.platform,
            &state.renderer,
            &mut state.diag,
            &state.frontend,
            &mut state.match_state,
        );
        RuntimeServiceResult {
            quit_requested: false,
            main_tick_admitted,
            screen_shake_offset,
            ..Default::default()
        }
    }


    pub(super) fn online_start_runs_while_hidden(
        _platform: &PlatformState,
        _match_state: &MatchState,
    ) -> bool {
        {
            false
        }
    }

    pub(super) fn match_runs_while_hidden(
        platform: &PlatformState,
        frontend: &FrontendState,
        match_state: &MatchState,
    ) -> bool {
        match_screen_runs_while_hidden(
            &frontend.screen,
            false,
            || {
                Self::house_outcome_wait_pending(&match_state.sim_runtime)
                    || !crate::app::state::focus_freeze_active(platform, match_state)
            },
        )
    }

    fn render_in_game_shell(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        frontend: &FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        persistence: &PersistenceState,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        page: ScreenPage,
    ) -> Result<()> {
        use crate::app::frontend::skirmish_shell_render as shell;
        use crate::ui::pause_menu::InGameMenuState;
        match page {
            ScreenPage::InGameShell(InGameMenuState::Menu) => {
                let buttons = crate::app::input::pause_menu::button_states(match_state);
                shell::render_pause_menu_shell(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    persistence,
                    encoder,
                    destination,
                    buttons,
                )
            }
            ScreenPage::InGameShell(InGameMenuState::AbortConfirm) => shell::render_abort_shell(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                persistence,
                encoder,
                destination,
            ),
            ScreenPage::InGameShell(InGameMenuState::Sound) => shell::render_sound_shell(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                persistence,
                encoder,
                destination,
            ),
            ScreenPage::InGameShell(InGameMenuState::Diplomacy) => shell::render_diplomacy_shell(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                persistence,
                encoder,
                destination,
            ),
            ScreenPage::InGameShell(InGameMenuState::MissionBriefing) => {
                shell::render_restate_shell(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    persistence,
                    encoder,
                    destination,
                )
            }
            ScreenPage::InGameShell(InGameMenuState::SavedGame(_)) => {
                shell::render_saved_game_shell(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    persistence,
                    encoder,
                    destination,
                )
            }

            _ => Ok(()),
        }
    }

    fn show_os_cursor_only_without_game_cursor(
        platform: &mut PlatformState,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        match_state: &MatchState,
        persistence: &PersistenceState,
        run: &dyn crate::app::RunHost,
        battlefield_drawn: bool,
    ) {
        let status_screen_drawn = std::mem::take(&mut frontend.status_screen_drawn);
        let arrow = !platform.owns_pointer()
            || if platform.cursor_confined {

                status_screen_drawn
                    || !crate::app::state::use_software_cursor(
                        platform,
                        renderer,
                        frontend,
                        match_state,
                        persistence,
                    )
            } else {
                status_screen_drawn
                    || if battlefield_drawn {
                        !crate::app::state::use_software_cursor(
                            platform,
                            renderer,
                            frontend,
                            match_state,
                            persistence,
                        ) && match_state.input.cursor_visibility.is_visible()
                    } else {
                        match_state.match_presentation.software_cursor.is_none()
                    }
            };
        crate::app::input::hardware_cursor::show(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
            run,
            arrow,
        );
    }

    pub(super) fn render_frame(
        state: &mut AppState,
        run: &dyn crate::app::RunHost,
        mut shell_capture: Option<&mut crate::app::diagnostics::shell_capture::ShellCaptureSession>,
        mut hidden_run: Option<&mut crate::app::hidden_run::HiddenRun>,
        pass: FramePass,
    ) -> Result<FrameRenderOutcome> {

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if state.renderer.gpu.device_lost().is_some() {
            return Ok(FrameRenderOutcome::Unavailable);
        }

        state
            .renderer
            .gpu
            .set_color_vision_matrix(state.persistence.color_vision_matrix());

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        crate::app::shell_main_menu::follow_audio_outputs(
            &mut state.frontend,
            &mut state.match_state.match_presentation,
            crate::app::match_runtime::frame_pacer::wall_clock_ms(),
        );

        state
            .renderer
            .bit_font
            .begin_frame(&state.renderer.gpu.device, &state.renderer.batch_renderer);
        if let Some(art) = &state.renderer.headquarters_art {
            art.font.begin_frame();
        }
        state.platform.hardware_cursor.set_frames_read_back(
            shell_capture.is_some()
                || hidden_run.is_some()
                || state
                    .match_state
                    .match_diagnostics
                    .playback_capture_requested(),
        );
        if let Some(presented) = crate::app::persistence::commands::pump_saved_game_load(state) {
            crate::app::input::hardware_cursor::hide_game_cursor(&mut state.platform);
            return Ok(if presented {
                FrameRenderOutcome::Presented
            } else {
                FrameRenderOutcome::Deferred
            });
        }
        anyhow::ensure!(
            shell_capture.is_none() || hidden_run.is_none(),
            "a shell capture and a hidden run cannot share a render"
        );
        if state
            .match_state
            .match_diagnostics
            .actor_presentation_observer_active()
        {

            let _ = state.renderer.gpu.device.poll(wgpu::PollType::Poll);
        }
        state.platform.frame_pacer.clear_render_continuation();

        let slow = crate::app::cncnet::SpawnSlowPc::of(&state.frontend);
        crate::app::cncnet::SpawnSlowPc::spend(slow.draw);
        if matches!(pass, FramePass::Draw) {
            crate::app::cncnet::SpawnSlowPc::spend(slow.drawn);
        }
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::synchronize_observer(
            &mut state.diag,
            &mut state.match_state,
        );
        if let Some(session) = hidden_run.as_deref_mut() {
            session.drive_before_render(state)?;
        }
        state
            .match_state
            .match_diagnostics
            .begin_presentation_observation();
        crate::app::diagnostics::performance_overlay::observe_simulation(
            &state.renderer.performance_overlay,
            &state.platform,
            &state.frontend.screen,
            &state.match_state,
            hidden_run.is_some(),
        );
        let tooltip_ms = crate::app::input::tooltips::update(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &state.persistence,
        );

        let shell_capture_owns_simulation = shell_capture.as_deref().is_some_and(|capture| {
            capture.owns_simulation_steps(&state.frontend.screen)
        });

        let runtime_pass = Self::service_match_runtime(
            state,
            run,
            hidden_run.is_none() && !shell_capture_owns_simulation,
            true,
            shell_capture.is_some() || hidden_run.is_some(),
        );
        if runtime_pass.quit_requested {
            return Ok(FrameRenderOutcome::Unavailable);
        }

        let showing_verdict = state
            .match_state
            .scenario_exit
            .as_ref()
            .is_some_and(|exit| exit.holding_banner())
            || crate::app::commander_feedback::verdict_is_waiting_for_clip(
                &state.match_state.match_presentation,
            );
        if Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
            || (state.frontend.screen == GameScreen::InGame
                && state.match_state.scenario_exit.is_some()
                && Self::local_outcome_exit_ready(&state.match_state)
                && !showing_verdict)
        {

            return Ok(FrameRenderOutcome::Unavailable);
        }

        let focus_frozen =
            crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
        let message_ms = if focus_frozen {
            None
        } else {
            crate::app::input::messages::show_status_notices(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.persistence,
            );
            crate::app::input::messages::update(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.persistence,
                runtime_pass.main_tick_admitted || hidden_run.is_some(),
            )
        };

        crate::app::match_runtime::sim_tick::publish_entity_atlas_growth(
            &state.renderer,
            &mut state.match_state,
            &state.process_assets,
            shell_capture.is_some() || hidden_run.is_some(),
        );

        let picture_clock = crate::app::match_runtime::redraw_gate::PictureClock::now();
        let (motion_frame, motion_clock) = unit_draw_clock(
            &state.platform,
            &state.match_state,
            state.persistence.options_profile.render_interpolation,
            focus_frozen || shell_capture.is_some() || hidden_run.is_some(),
        );
        let verdict = (pass == FramePass::Probe).then(|| {
            let phase = motion_clock.map(|span| span.fraction(picture_clock.at));
            let repeat_fits = motion_clock.is_some_and(|span| {
                span.repeat_fits(
                    state.platform.redraw_gate.picture_interval(),
                    state.platform.frame_pacer.draw_work(),
                )
            });
            state.platform.redraw_gate.probe_verdict(
                crate::app::match_runtime::redraw_gate::still_frame(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &state.match_state,
                    &state.persistence,
                    false,
                    runtime_pass.screen_shake_offset,
                    picture_clock,
                ),
                picture_clock.at,

                (repeat_fits || phase.unwrap_or(1.) == 1.)
                    && state
                        .match_state
                        .match_presentation
                        .unit_motion
                        .needs_redraw(motion_frame, phase),
            )
        });
        let unchanged = verdict == Some(ProbeVerdict::Stands);
        match verdict {

            Some(ProbeVerdict::Stands) if state.platform.redraw_gate.auditing() => {}
            Some(ProbeVerdict::Stands | ProbeVerdict::PointerWaits) => {
                return Ok(FrameRenderOutcome::Unchanged);
            }
            Some(ProbeVerdict::DrawWaits) => return Ok(FrameRenderOutcome::Unchanged),
            Some(ProbeVerdict::Draw | ProbeVerdict::DrawMotion) | None => {}
        }

        let draw_started = Instant::now();
        state.diag.frame_timer.sample(draw_started);
        let picture_cost = crate::app::spawn_frame_cost::begin(&state.frontend.external_progress);

        Self::drive_shell_exit(state);
        Self::maintain_main_menu_intro(&state.frontend, &state.process_assets, &mut state.audio);
        state.frontend.wide_menus = state.persistence.options_profile.wide_main_menu;

        if crate::app::frontend::shell_layout::shows_skirmish_pages(state.frontend.shell_route) {
            crate::app::frontend::shell_layout::sync_skirmish_wide(
                &state.renderer,
                &mut state.frontend,
                &state.persistence.options_profile,
            );
        }
        let entry_completed = crate::app::frontend::shell_transition::drive_shell_entry(
            &state.renderer,
            &mut state.frontend,
            &state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            Instant::now(),
        );
        if entry_completed == Some(crate::app::frontend::shell_transition::ShellSlideKind::MainMenu)
            && let Some(session) = shell_capture.as_deref_mut()
            && session.is_entry_sequence()
        {
            session.complete_entry_sequence_after_wave(
                &state.renderer.gpu,
                &state.frontend.shell_first_paint_slide,
            )?;
            run.exit();
            return Ok(FrameRenderOutcome::Unavailable);
        }

        let acquire_started = Instant::now();
        let Some(output) = state
            .renderer
            .gpu
            .acquire_frame()
            .map_err(|e| anyhow::anyhow!("Surface texture: {}", e))?
        else {
            Self::follow_window_size(
                &mut state.platform,
                &mut state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
            );
            return Ok(FrameRenderOutcome::Unavailable);
        };
        let screen_wait = Instant::now().saturating_duration_since(acquire_started);
        let view: wgpu::TextureView = output.texture.create_view(&Default::default());
        let mut encoder: wgpu::CommandEncoder =
            state
                .renderer
                .gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Frame"),
                });

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if state.renderer.gpu.device_lost().is_some() {
            return Ok(FrameRenderOutcome::Unavailable);
        }
        state.renderer.gpu.timer.begin_frame(&mut encoder);
        state.renderer.window_ui.begin_frame();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if state.match_state.input.retail_screenshot_requested {
            state
                .renderer
                .retail_screenshot_frame_cache
                .retain_presented(&state.renderer.gpu.device, &mut encoder);
        }
        use crate::app::diagnostics::shell_capture::PresentedShell;
        let mut presented_shell = PresentedShell::Other;

        let mut shell_capture_current_frame = match shell_capture.as_deref_mut() {
            Some(session) => session.should_capture_current_frame(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &state.persistence,
            )?,
            None => false,
        };
        let mut game_render_output: Option<crate::app::presentation::render::GameRenderOutput> =
            None;

        let in_game_dialog = state.match_state.match_presentation.in_game_menu.is_open();
        if in_game_dialog || crate::app::match_runtime::network_failure::pending(
                &state.frontend.screen,
                &state.match_state,
            )
        {
            Self::ensure_skirmish_shell_chrome(
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
            );
        }

        let headquarters_visible = crate::app::frontend::headquarters::is_visible(state);
        Self::update_saved_game_browser(state, false);

        let (page, screen_page) = crate::app::input::precedence::presented(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.persistence,
        );

        if page.is_some() || screen_page != ScreenPage::Skirmish {
            crate::app::frontend::preview_zoom::close(&state.platform.window, &mut state.frontend);
        }
        match &state.frontend.screen {
            _ if headquarters_visible => {
                crate::app::frontend::headquarters::render(state, &mut encoder, &view);
                if state.frontend.shell_message_box.is_some() {
                    crate::app::frontend::headquarters::render_overlay(state, &mut encoder, &view);
                }
                presented_shell = PresentedShell::Headquarters;
            }
            _ if page == Some(ModalPage::ShellError) => {
                crate::app::frontend::headquarters::render(state, &mut encoder, &view);
                presented_shell = PresentedShell::Headquarters;
            }
            _ if page == Some(ModalPage::NetworkFailure) => {
                crate::app::frontend::skirmish_shell_render::render_network_failure(
                    &mut state.renderer,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut encoder,
                    &output.texture,
                )?;
                state.frontend.status_screen_drawn = true;
            }
            _ if page == Some(ModalPage::Keyboard) => {
                crate::app::frontend::skirmish_shell_render::render_keyboard_shell(
                    &mut state.platform,
                    &mut state.renderer,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &state.persistence,
                    &mut encoder,
                    &output.texture,
                )?;
                presented_shell = PresentedShell::Keyboard;
            }
            _ if screen_page == ScreenPage::FullscreenMovie => {
                let step = Self::advance_fullscreen_movie(
                    &state.renderer.gpu,
                    &mut state.frontend.fullscreen_movie,
                    &mut state.audio,
                    &state.persistence.options_profile,
                );
                if let Some(step) = step {
                    Self::apply_step(state, step);
                }
                if state.frontend.fullscreen_movie.is_some() {
                    crate::app::frontend::movies_credits_render::render_fullscreen_movie(
                        &state.renderer,
                        &state.frontend.fullscreen_movie,
                        &mut encoder,
                        &output.texture,
                    )?;
                    presented_shell = PresentedShell::FullscreenMovie;
                } else {

                    crate::app::frontend::movies_credits_render::render_fullscreen_black(
                        &state.renderer,
                        &mut encoder,
                        &output.texture,
                    );
                }
            }
            _ if screen_page == ScreenPage::CreditsRoll => {
                let step = Self::advance_credits_roll(
                    &mut state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &mut state.persistence.options_profile,
                );
                if let Some(step) = step {
                    Self::apply_step(state, step);
                }
                if state.frontend.credits_roll.is_some() {
                    crate::app::frontend::movies_credits_render::render_credits_roll(
                        state.platform.window_active,
                        &state.renderer,
                        &mut state.frontend.credits_roll,
                        &mut encoder,
                        &output.texture,
                    )?;
                    presented_shell = PresentedShell::CreditsRoll;
                } else {
                    crate::app::frontend::movies_credits_render::render_fullscreen_black(
                        &state.renderer,
                        &mut encoder,
                        &output.texture,
                    );
                }
            }
            GameScreen::MainMenu => {
                use crate::app::frontend::{
                    campaign_shell_render, load_saved_game_render,
                    menu_page_render, mods_render, movies_credits_render,
                    skirmish_shell_render as skirmish,
                };
                let (encoder, texture) = (&mut encoder, &output.texture);

                let shown = match screen_page {
                    ScreenPage::MovieList => movies_credits_render::render_movie_list(
                        &mut state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &state.persistence,
                        encoder,
                        texture,
                    )?
                    .then_some(PresentedShell::MovieList),
                    ScreenPage::Mods => mods_render::render_mods_page(
                        &mut state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &state.persistence,
                        encoder,
                        texture,
                    )?
                    .then_some(PresentedShell::Mods),
                    ScreenPage::Campaign => campaign_shell_render::render_campaign_page(
                        &mut state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &state.persistence,
                        encoder,
                        texture,
                    )?
                    .then_some(PresentedShell::Campaign),
                    ScreenPage::LoadSavedGame => {
                        load_saved_game_render::render_load_saved_game_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &state.persistence,
                            encoder,
                            texture,
                        )?
                        .then_some(PresentedShell::LoadSavedGame)
                    }
                    ScreenPage::LauncherOptions => {
                        skirmish::render_launcher_options(
                            &mut state.platform,
                            &mut state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &state.persistence,
                            encoder,
                            texture,
                        )?;
                        Some(PresentedShell::Options)
                    }
                    ScreenPage::Skirmish => {
                        skirmish::render_skirmish_shell(state, encoder, texture)?;
                        Some(PresentedShell::Skirmish)
                    }
                    ScreenPage::MoviesAndCredits => {
                        match menu_page_render::render_active_menu_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &state.persistence,
                            encoder,
                            &output.texture,
                        )? {
                            menu_page_render::MenuPageRenderResult::Rendered => {
                                Some(PresentedShell::MoviesAndCredits)
                            }
                            menu_page_render::MenuPageRenderResult::Fallback => None,
                        }
                    }
                    _ => {
                        crate::app::frontend::headquarters::render(state, encoder, &view);
                        Some(PresentedShell::Headquarters)
                    }
                };
                match shown {

                    Some(_) if state.frontend.shell_first_paint_slide.is_some() => {}
                    Some(shell) => presented_shell = shell,
                    None => {
                        crate::app::frontend::headquarters::render(state, encoder, &view);
                        presented_shell = PresentedShell::Headquarters;
                    }
                }
                if page == Some(ModalPage::ShellMessageBox) {
                    crate::app::frontend::headquarters::render_overlay(state, encoder, &view);
                }
            }
            GameScreen::Loading => {
                match crate::app::loading::pump::render_loading_screen(
                    state,
                    &mut encoder,
                    &output.texture,
                ) {
                    crate::app::loading::pump::LoadingRenderResult::NativeRendered => {}
                    crate::app::loading::pump::LoadingRenderResult::GenericFallback => {
                        let map_name_display =
                            crate::app::loading::pump::loading_map_name(&state.frontend)
                                .unwrap_or("auto")
                                .to_string();
                        crate::app::frontend::status_screen::render(
                            &state.renderer,
                            &mut state.frontend,
                            &state.match_state.input,
                            &state.process_assets,
                            &mut encoder,
                            &view,
                            &crate::i18n::tr("JIM:Loading"),
                            &crate::i18n::tr_fill("JIM:LoadingMap", &[("map", &map_name_display)]),
                            crate::app::frontend::status_screen::Buttons::NONE,
                        );
                    }
                    crate::app::loading::pump::LoadingRenderResult::Failed => {
                        transitions::clear_screen(&mut encoder, &view);
                    }
                }
            }
            _ if matches!(screen_page, ScreenPage::InGameShell(_)) => {

                let raster = crate::app::presentation::window_ui::shell_raster(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.screen,
                    &state.match_state.match_presentation,
                    &state.persistence,
                    true,
                )
                .unwrap_or(crate::render::bit_font::TextRaster::NATIVE);
                let frame_raster = state.renderer.bit_font.set_raster(raster);
                let painted = Self::render_in_game_shell(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &state.persistence,
                    &mut encoder,
                    &output.texture,
                    screen_page,
                );
                state.renderer.bit_font.set_raster(frame_raster);
                painted?;
                state.frontend.status_screen_drawn = true;
            }
            _ if screen_page == ScreenPage::InGameCard => {
                let abort = state.match_state.match_presentation.in_game_menu
                    == crate::ui::pause_menu::InGameMenuState::AbortConfirm;
                crate::app::frontend::status_screen::render(
                    &state.renderer,
                    &mut state.frontend,
                    &state.match_state.input,
                    &state.process_assets,
                    &mut encoder,
                    &view,
                    &crate::i18n::tr(if abort {
                        "JIM:LeaveMissionQuestion"
                    } else {
                        "JIM:InGameMenuUnavailable"
                    }),
                    &crate::i18n::tr("JIM:InGameMenuArtworkMissing"),
                    if abort {
                        crate::app::frontend::status_screen::Buttons::ABORT_CONFIRM
                    } else {
                        crate::app::frontend::status_screen::Buttons::MISSING_MENU
                    },
                );
            }
            GameScreen::InGame => {

                state.match_state.match_presentation.unit_motion.begin_draw(
                    motion_frame,
                    motion_clock.map(|span| span.fraction(Instant::now())),
                    state.match_state.input.zoom_level,
                );

                let chrono_tactical = state.renderer.frame_to_composition(
                    &state.frontend.screen,
                    crate::app::input::camera::tactical_viewport_px(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.screen,
                        &state.match_state.match_presentation,
                        &state.persistence,
                    ),
                );
                state
                    .match_state
                    .match_presentation
                    .chrono_screen
                    .before_frame(
                        &state.renderer.gpu,
                        &mut encoder,
                        state.renderer.game_frame_texture(),
                        chrono_tactical,
                    );
                let times = render::GameRenderTimes {
                    radar_ms: crate::app::diagnostics::state::radar_presentation_ms(
                        &state.diag,
                        &state.match_state,
                    ),
                    tooltip_ms,
                    message_ms,
                };

                let render_each_draw = shell_capture.is_some() || hidden_run.is_some();
                let cadence = if verdict == Some(ProbeVerdict::DrawMotion) {
                    crate::app::presentation::tactical_composite::CompositeCadence::PerMainTick
                } else if render_each_draw
                    || state
                        .match_state
                        .match_diagnostics
                        .actor_presentation_observer_active()
                {
                    crate::app::presentation::tactical_composite::CompositeCadence::PerDraw
                } else {
                    crate::app::presentation::tactical_composite::CompositeCadence::PerMainTick
                };

                Self::drain_radar_terrain_marks(&mut state.match_state);
                let game_output = if let Some(up) = state.renderer.upscale_pass.as_ref() {

                    let game_depth = up.depth_view().clone();
                    let saved_depth = std::mem::replace(&mut state.renderer.depth_view, game_depth);
                    let result = render::render_game(state, &mut encoder, times, cadence);
                    state.renderer.depth_view = saved_depth;
                    let render_output = result?;
                    let renderer = &state.renderer;
                    renderer.upscale_pass.as_ref().unwrap().present(
                        &mut encoder,
                        renderer.game_frame_texture(),
                        &output.texture,
                    );
                    crate::app::presentation::window_ui::draw_battlefield(
                        &state.platform,
                        &mut state.renderer,
                        &state.frontend.screen,
                        &state.match_state,
                        &state.persistence,
                        &mut encoder,
                        &view,
                        render_output.software_cursor,
                    );
                    render_output
                } else {
                    let render_output = render::render_game(state, &mut encoder, times, cadence)?;
                    state
                        .renderer
                        .copy_game_frame_to(&mut encoder, &output.texture);
                    render::draw_software_cursor(
                        &state.renderer,
                        &state.frontend.screen,
                        &state.match_state.match_presentation,
                        &mut encoder,
                        &view,
                        render_output.software_cursor,
                    );
                    render_output
                };
                game_render_output = Some(game_output);
            }
            GameScreen::MissionResult { title, detail } => {

                let (title, detail) = (title.clone(), detail.clone());

                let score_rendered = match screen_page {
                    ScreenPage::CampaignScore => {
                        crate::app::frontend::campaign_score_shell_render::render_campaign_score_page(
                            &state.renderer,
                            &mut state.frontend,
                            &mut encoder,
                            &output.texture,
                        )
                    }
                    ScreenPage::Score => {
                        crate::app::frontend::score_shell_render::render_score_page(
                            &state.renderer,
                            &mut state.frontend,
                            &mut encoder,
                            &output.texture,
                        )
                    }
                    _ => false,
                };
                if score_rendered {
                    presented_shell = PresentedShell::Score;
                } else {
                    crate::app::frontend::status_screen::render_result(
                        &state.renderer,
                        &mut state.frontend,
                        &state.match_state.input,
                        &mut encoder,
                        &output.texture,
                        &title,
                        &detail,
                    );
                }
            }
        }
        state.renderer.performance_overlay.encode(
            &state.renderer.gpu,
            &state.renderer.batch_renderer,
            &mut encoder,
            &output.texture,
            &state.renderer.bit_font,
            crate::app::diagnostics::performance_overlay::match_panel(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &state.match_state,
                &state.persistence,
            ),
        );
        if state.frontend.screen == GameScreen::InGame
            && let Some(offset_px) = runtime_pass.screen_shake_offset
        {

            apply_screen_shake(
                &state.platform,
                &mut state.renderer,
                &state.frontend.screen,
                &state.match_state.match_presentation,
                &state.persistence,
                &mut encoder,
                &output.texture,
                offset_px,
            );
        }
        Self::show_os_cursor_only_without_game_cursor(
            &mut state.platform,
            &state.renderer,
            &mut state.frontend,
            &state.match_state,
            &state.persistence,
            run,
            game_render_output.is_some(),
        );

        let entry_sequence_identity = match shell_capture.as_deref_mut() {
            Some(session) => session.observe_entry_sequence_after_render(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                &state.persistence,
            )?,
            None => None,
        };
        let pending_entry_sequence = if entry_sequence_identity.is_some() {
            Some(
                crate::render::frame_readback::PendingTextureReadback::encode(
                    &state.renderer.gpu.device,
                    &mut encoder,
                    &output.texture,
                    state.renderer.gpu.config.format,
                    state.renderer.gpu.config.width,
                    state.renderer.gpu.config.height,
                )?,
            )
        } else {
            None
        };
        let hidden_run_current_frame =
            match (hidden_run.as_deref_mut(), game_render_output.as_ref()) {
                (Some(session), Some(render_output)) => session.observe_after_render(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &state.persistence,
                    render_output,
                )?,
                (Some(_), None) | (None, _) => false,
            };
        if let Some(session) = shell_capture.as_deref_mut() {
            shell_capture_current_frame |= session.should_capture_after_render(state, presented_shell)?;
        }
        let replay_capture_current_frame = game_render_output.is_some()
            && state.match_state.match_diagnostics.playback_capture_ready();
        let capture_current_frame =
            shell_capture_current_frame || hidden_run_current_frame || replay_capture_current_frame;
        let pending_capture = if capture_current_frame {
            Some(
                crate::render::frame_readback::PendingTextureReadback::encode(
                    &state.renderer.gpu.device,
                    &mut encoder,
                    &output.texture,
                    state.renderer.gpu.config.format,
                    state.renderer.gpu.config.width,
                    state.renderer.gpu.config.height,
                )?,
            )
        } else {
            None
        };
        let pending_gate_audit = if state.platform.redraw_gate.auditing() {
            Some(
                crate::render::frame_readback::PendingTextureReadback::encode(
                    &state.renderer.gpu.device,
                    &mut encoder,
                    &output.texture,
                    state.renderer.gpu.config.format,
                    state.renderer.gpu.config.width,
                    state.renderer.gpu.config.height,
                )?,
            )
        } else {
            None
        };
        let screenshot_requested =
            std::mem::take(&mut state.match_state.input.retail_screenshot_requested);

        let retail_screenshot_current_frame = screenshot_requested
            && !cfg!(all(
                feature = "wasm",
                target_arch = "wasm32",
                target_os = "unknown"
            ));
        let screenshot_central_rect = shake_central_rect(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state.match_presentation,
            &state.persistence,
            &output.texture,
        );

        let window_text = state.renderer.window_ui.drew_text();
        let previous_composition = state
            .renderer
            .retail_screenshot_frame_cache
            .previous_composition(
                retail_screenshot_current_frame,
                window_text,
                &state.renderer.gpu.device,
                &mut encoder,
                state.renderer.gpu.config.format,
                state.renderer.gpu.config.width,
                state.renderer.gpu.config.height,
                state.renderer.upscale_pass.as_ref(),
            )?;
        if let Some(copy) = previous_composition
            .as_ref()
            .and_then(|previous| previous.copy())
        {
            if window_text {
                state
                    .renderer
                    .window_ui
                    .draw_screenshot_text(&state.renderer, &mut encoder, copy);
            }
        }
        let pending_retail_screenshot = previous_composition
            .map(|previous| {
                previous.read_back(
                    &state.renderer.gpu.device,
                    &mut encoder,
                    state.renderer.gpu.config.format,
                    &mut state.renderer.screen_presentation,
                    screenshot_central_rect,
                )
            })
            .transpose()?;
        let capture_timeout = if capture_current_frame {
            Some(if replay_capture_current_frame {
                crate::render::screenshot::READBACK_TIMEOUT
            } else if shell_capture_current_frame {
                shell_capture
                    .as_deref()
                    .expect("shell capture session exists when readback is requested")
                    .readback_timeout()?
            } else {
                hidden_run
                    .as_deref()
                    .expect("hidden run exists when readback is requested")
                    .readback_timeout()?
            })
        } else {
            None
        };
        let measured_phases = game_render_output
            .as_ref()
            .and_then(|output| output.phases)
            .map(|phases| (phases, Instant::now()));
        state.renderer.gpu.timer.end_frame(&mut encoder);

        state
            .renderer
            .gpu
            .encode_color_vision(&mut encoder, &output.texture);
        let submission = state.renderer.gpu.hand_off_frame(encoder, output);
        let presented_at = Instant::now();
        crate::app::spawn_frame_cost::end_picture(
            &mut state.frontend.external_progress,
            picture_cost,
        );
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if screenshot_requested {

            crate::web::download_screenshot();
        }
        if let Some(render_output) = &game_render_output
            && screen_page == ScreenPage::Battlefield
        {
            state
                .match_state
                .match_presentation
                .unit_motion
                .commit_presented();
            if let Some(cost) = &mut state.frontend.external_progress.frame_cost {
                cost.battlefield_presented(
                    presented_at,
                    &state.match_state.match_presentation.unit_motion,
                    state.renderer.vxl_pose_frame_cache.borrow().buffered_draws,
                    || {
                        let frame = state.match_state.sim_runtime.frame()?;
                        Some(
                            frame
                                .objects()
                                .filter(|object| {
                                    object.category()
                                        != crate::map::entities::EntityCategory::Structure
                                        && object.is_object_alive()
                                        && !object.in_limbo()
                                })
                                .count(),
                        )
                    },
                );
            }
            state
                .match_state
                .match_presentation
                .outcome_banner_presentation
                .record_presented(render_output.rendered_verdict);
        }
        let handoff_waited = state.renderer.gpu.take_handoff_wait();
        if let Some((mut phases, handoff_started)) = measured_phases {

            phases.handoff = state.renderer.terrain_draw_renderer.frame_submit_time()
                + presented_at.duration_since(handoff_started)
                + handoff_waited;
            #[cfg(feature = "telemetry-dashboard")]
            state.diag.render_timing.record(phases);
            state
                .renderer
                .performance_overlay
                .record_render_phases(phases);
            #[cfg(feature = "perf")]
            {
                use crate::app::diagnostics::perf_recorder::PerfRow;

                let tick_snapshot = state.diag.perf_last_tick;
                let (tick, binary_frame, objects, houses, sim, path) = match tick_snapshot {
                    Some(snap) => (
                        snap.tick,
                        snap.binary_frame,
                        snap.objects,
                        snap.houses,
                        snap.sim,
                        snap.path,
                    ),
                    None => (0, 0, 0, 0, None, None),
                };
                let wall_ms = presented_at.duration_since(draw_started).as_secs_f64() * 1000.0;

                let gpu_ms = state.renderer.gpu.timer.take_frame_ms();
                state.diag.perf_recorder.record(PerfRow {
                    tick,
                    binary_frame,
                    wall_ms,
                    objects,
                    houses,
                    sim,
                    render: Some(phases),
                    path,
                    gpu_ms,
                });
            }
        }
        let battlefield = state.frontend.screen == GameScreen::InGame;
        state.platform.frame_pacer.record_presented(
            presented_at,
            battlefield.then_some(draw_started),
            screen_wait,
        );
        if let Some(completed) = state
            .match_state
            .match_diagnostics
            .commit_presentation_observation()
        {

            state.renderer.gpu.queue.on_submitted_work_done(move || {
                *completed.lock().unwrap_or_else(|error| error.into_inner()) =
                    Some(crate::app::match_diagnostics::ObservationTime::now());
            });
        }

        drop(view);
        state
            .renderer
            .retail_screenshot_frame_cache
            .commit_presented(if state.frontend.screen == GameScreen::InGame {
                runtime_pass.screen_shake_offset.unwrap_or([0, 0])
            } else {
                [0, 0]
            });
        state
            .match_state
            .match_presentation
            .screen_shake
            .record_presented(if state.frontend.screen == GameScreen::InGame {
                runtime_pass.screen_shake_offset.unwrap_or([0, 0])
            } else {
                [0, 0]
            });

        state.frontend.shell_monitor.commit_presented();
        state.frontend.shell_page_title.commit_presented();
        let mut status_step = state.frontend.shell_status_line.commit_presented();
        if let Some(page) = state.frontend.score_page.as_mut() {
            page.statics.commit_presented();
        }
        let skirmish = &mut state.frontend.skirmish_shell_state;
        status_step |= skirmish.statics.commit_presented();
        if let Some(modal) = skirmish.choose_map_modal.as_mut() {
            status_step |= modal.statics.commit_presented();
        }
        if let Some(setup) = skirmish.random_map_setup_modal.as_mut() {
            status_step |= setup.statics.commit_presented();
        }
        let still = crate::app::match_runtime::redraw_gate::still_frame(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &state.match_state,
            &state.persistence,
            shell_capture.is_some() || hidden_run.is_some(),
            runtime_pass.screen_shake_offset,
            picture_clock,
        );
        let limits = crate::app::match_runtime::redraw_gate::draw_limits(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.persistence,
            status_step,
        );
        state
            .platform
            .redraw_gate
            .record_presented(still, draw_started, limits);
        if let Some(readback) = pending_gate_audit {
            let pixels = readback.finish(
                &state.renderer.gpu.device,
                submission.index(),
                crate::render::screenshot::READBACK_TIMEOUT,
            )?;
            state
                .platform
                .redraw_gate
                .audit_presented(pixels, unchanged);
        }
        if let (Some(identity), Some(readback)) = (entry_sequence_identity, pending_entry_sequence)
        {
            shell_capture
                .as_deref_mut()
                .expect("entry-sequence session exists for retained readback")
                .record_entry_sequence_submission(identity, readback, submission.index())?;
        }
        if let Some(dialog) = state.frontend.keyboard_dialog.as_mut() {
            dialog.title.commit_presented();
        }
        if let Some(session) = shell_capture.as_deref_mut() {
            session.after_present(state, presented_shell)?;
        }
        if let Some(pending_capture) = pending_capture {
            let pixels = pending_capture.finish(
                &state.renderer.gpu.device,
                submission.index(),
                capture_timeout.expect("capture timeout exists with pending readback"),
            )?;
            let surface_format = state.renderer.gpu.config.format;
            let capture_terminal = if replay_capture_current_frame {
                let runtime = state
                    .match_state
                    .sim_runtime
                    .runtime()
                    .expect("rendered replay runtime");
                state
                    .match_state
                    .match_diagnostics
                    .complete_playback_capture(
                        runtime,
                        state.renderer.gpu.config.width,
                        state.renderer.gpu.config.height,
                        &pixels,
                    )?;
                true
            } else if shell_capture_current_frame {
                let session = shell_capture
                    .as_deref_mut()
                    .expect("shell capture session exists when readback completes");
                session.complete(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    &state.audio.sfx_player,
                    &state.persistence,
                    surface_format,
                    &pixels,
                )?;
                session.is_terminal()
            } else {
                hidden_run
                    .expect("hidden run exists when readback completes")
                    .complete_after_readback(
                        &state.platform,
                        &state.renderer,
                        &state.frontend,
                        &state.match_state,
                        &state.process_assets,
                        &state.persistence,
                        surface_format,
                        &pixels,
                    )?
            };
            if capture_terminal {
                run.exit();
            }
        }
        if let Some(pending_screenshot) = pending_retail_screenshot {
            match pending_screenshot.finish(
                &state.renderer.gpu.device,
                submission.index(),
                crate::render::screenshot::READBACK_TIMEOUT,
            ) {
                Ok(pixels) => match crate::render::screenshot::write_retail_screenshot(
                    state.renderer.gpu.config.width,
                    state.renderer.gpu.config.height,
                    state.renderer.gpu.config.format,
                    &pixels,
                ) {
                    Ok(path) => log::info!("Saved screenshot {}", path.display()),
                    Err(error) => log::error!("Screenshot write failed: {error:#}"),
                },
                Err(error) => log::error!("Screenshot readback failed: {error}"),
            }
        }

        crate::app::loading::pump::after_loading_frame_presented(state)?;
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::publish_if_due(
            &state.platform,
            &state.renderer,
            &mut state.diag,
            &state.frontend,
            &mut state.match_state,
        );

        Ok(FrameRenderOutcome::Presented)
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn hidden_campaign_result_polls_transport_during_stage_handoff() {
        let screen = GameScreen::MainMenu;
        assert!(match_screen_runs_while_hidden(&screen, true, || false));
        assert!(!match_screen_runs_while_hidden(&screen, false, || true));
        assert!(!match_screen_runs_while_hidden(
            &GameScreen::InGame,
            false,
            || false,
        ));
    }
}
