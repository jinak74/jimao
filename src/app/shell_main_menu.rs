use super::*;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::menu_page_render::FamilyPage;
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_transition::{ShellExitThen, ShellSlideKind};
use crate::app::frontend::state::FrontendState;
use crate::app::frontend::state::ShellMessageBoxPurpose as Purpose;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::audio::sfx::SfxPlayer;
use crate::ui::main_menu_dialogs::options::LauncherParentResult;
use crate::ui::shell::page::PageCue;
use crate::util::time::{Duration, Instant};

pub(crate) fn use_language(
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    tag: &str,
) -> bool {
    if !crate::i18n::select(tag) {
        return false;
    }
    refresh_string_key_labels(frontend, match_state, process_assets);
    true
}

pub(crate) fn refresh_string_key_labels(
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
) {
    if let Some(csf) = process_assets.csf.as_mut() {
        crate::i18n::apply(csf);
        crate::map::scenario_sources::relabel_records(
            &mut frontend.scenario_catalog.records_mut(),
            csf,
        );
    }
    crate::app::loading::transitions::resolve_status_texts(frontend, match_state, process_assets);
    crate::app::input::keyboard::refresh_title(frontend);
}

pub(crate) fn toggle_string_keys_view(
    window: &crate::app::state::PlatformWindow,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
) {
    if !crate::i18n::string_keys_enabled() {
        return;
    }
    let keys = crate::i18n::toggle_string_keys();
    refresh_string_key_labels(frontend, match_state, process_assets);
    log::info!("String keys: {}", if keys { "keys" } else { "values" });
    window.request_redraw();
}

fn shell_error_card(
    windows: bool,
    files: &crate::app::initialize::StartupFiles,
    menu_assets: bool,
    game_files: Option<&std::path::Path>,
    log_file: Option<&std::path::Path>,
    details: &str,
) -> (String, String) {
    use crate::app::initialize::StartupProblem;
    use crate::i18n::{tr, tr_fill};

    let config = files.config_file.as_deref().map_or_else(
        || "config.toml".to_owned(),
        |path| path.display().to_string(),
    );
    let log = log_file.map_or_else(
        || tr("JIM:NoLogWritten"),
        |path| path.display().to_string(),
    );
    let (title, mut text) = match &files.problem {
        Some(StartupProblem::ConfigFile) => (
            tr("JIM:ConfigUnreadable"),
            tr_fill(
                "JIM:ConfigUnreadableText",
                &[("config", &config), ("log", &log)],
            ),
        ),
        Some(StartupProblem::Settings(folder)) => {
            let folder = folder.as_deref().map_or_else(
                || tr("JIM:SettingsFolderUnknown"),
                |folder| folder.display().to_string(),
            );
            (
                tr("JIM:SettingsFolderUnusable"),
                tr_fill(
                    "JIM:SettingsFolderUnusableText",
                    &[("folder", &folder), ("config", &config), ("log", &log)],
                ),
            )
        }
        None => {

            let title = tr(if menu_assets {
                "JIM:GameMenuUnavailable"
            } else {
                "JIM:GameFilesNotFound"
            });
            let advice = tr_fill(
                match windows {
                    true => "JIM:GameFilesAdviceWindows",
                    false => "JIM:GameFilesAdviceUnix",
                },
                &[("config", &config)],
            );
            let game_files = game_installation_label(game_files);
            (
                title,
                tr_fill(
                    "JIM:GameFilesNeededText",
                    &[
                        ("advice", &advice),
                        ("game_files", &game_files),
                        ("log", &log),
                    ],
                ),
            )
        }
    };
    text.push_str("\n\n");
    text.push_str(&tr_fill("JIM:StartupDetails", &[("details", &details)]));
    (title, text)
}

fn game_installation_label(game_files: Option<&std::path::Path>) -> String {
    let executable_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    game_files.map_or_else(
        || crate::i18n::tr("JIM:NoGameInstallation"),
        |path| {
            if cfg!(target_os = "android") && executable_dir.as_deref() == Some(path) {
                crate::i18n::tr("JIM:NoGameInstallation")
            } else {
                path.display().to_string()
            }
        },
    )
}

#[must_use = "a step runs only when App::apply_step applies it"]
pub(crate) enum ClientStep {

    Leave(ShellSlideKind, ShellExitThen),

    Now(ShellExitThen),
}

impl App {

    pub(crate) fn prepare_multiplayer_settings(
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
        mode: crate::app::match_runtime::session::SessionMode,
    ) -> bool {
        if mode.is_network()
            && let Some(owner) = process_assets.native_rules_mut_with_tile_cache().0
            && let Err(error) = owner.reset_for_network_match()
        {
            frontend.main_menu_shell_error = Some(format!(
                "Could not prepare network rules. Restart the game and try again.\n{error}"
            ));
            return false;
        }

        process_assets.use_own_personal_rules();

        frontend
            .multiplayer_shell_runtime
            .read_multiplayer_settings(process_assets);
        let main = crate::app::state::process_main_draws(&frontend.frontend_main_rng);
        (match_state.session).prepare_multiplayer_settings(&main);
        process_assets.refresh_multiplayer_country_bodies();

        if let Some(rules) = frontend.frontend_rules.as_mut() {
            process_assets.project_multiplayer_countries(rules);
        }
        if !mode.is_network()
            && let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Rules)
        {
            process_assets.project_multiplayer_countries(&mut runtime.resources_mut().rules);
        }
        if let Some(rules) = frontend.frontend_rules.as_ref() {
            (frontend.skirmish_shell_state).refresh_country_catalog(rules);
        } else if let Some(runtime) = match_state.sim_runtime.runtime() {
            (frontend.skirmish_shell_state).refresh_country_catalog(&runtime.resources.rules);
        }
        frontend
            .multiplayer_shell_runtime
            .refresh_multiplayer_country_catalog(process_assets);

        let lobby_colors = frontend.skirmish_shell_state.lobby_colors();
        (frontend.multiplayer_shell_runtime).set_lobby_colors(lobby_colors);
        true
    }

    pub(super) fn score_shell_active(frontend: &FrontendState) -> bool {
        matches!(frontend.screen, GameScreen::MissionResult { .. })
            && frontend.score_page.is_some()
    }

    pub(super) fn campaign_score_shell_active(frontend: &FrontendState) -> bool {
        matches!(frontend.screen, GameScreen::MissionResult { .. })
            && frontend.campaign_score_page.is_some()
    }

    pub(crate) fn open_score_page(
        _renderer: &RendererState,
        frontend: &mut FrontendState,
        _process_assets: &ProcessAssets,
        model: crate::ui::score_shell::ScoreScreenModel,
        title: String,
        detail: String,
    ) {
        use crate::i18n::{tr, tr_fill};
        use crate::ui::score_shell::{ScorePage, ScoreTexts, format_elapsed};

        let duration = format_elapsed(&model, "%02d:%02d:%02d");
        let texts = ScoreTexts {
            game: tr_fill("JIM:DebriefGame", &[("number", &model.game_number)]),
            time: tr_fill("JIM:DebriefTime", &[("duration", &duration)]),
            headers: [
                "JIM:DebriefPlayer",
                "JIM:DebriefKills",
                "JIM:DebriefLosses",
                "JIM:DebriefBuilt",
                "JIM:DebriefScore",
            ]
            .map(tr),
        };
        frontend.campaign_score_page = None;
        frontend.shell_first_paint_slide = None;
        frontend.score_page = Some(ScorePage::open(model, &texts, Instant::now()));
        frontend.screen = GameScreen::MissionResult { title, detail };
        (frontend.shell_controller).reset_to(crate::ui::score_shell::SCORE_DIALOG);
    }

    pub(crate) fn open_campaign_score_page(
        _renderer: &RendererState,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        model: crate::ui::campaign_score_shell::CampaignScoreScreenModel,
        title: String,
        detail: String,
    ) {
        use crate::ui::campaign_score_shell::CampaignScorePage;

        frontend.score_page = None;
        let now = Instant::now();

        let theme = model
            .theme
            .clone()
            .unwrap_or_else(|| crate::app::match_runtime::scenario_exit::SCORE_THEME.to_owned());
        let page = CampaignScorePage::open(&model, |key| process_assets.csf_text(key), now);
        frontend.campaign_score_page = Some(page);
        frontend.shell_first_paint_slide = None;
        frontend.screen = GameScreen::MissionResult { title, detail };
        frontend
            .shell_controller
            .reset_to(crate::ui::campaign_score_shell::CAMPAIGN_SCORE_DIALOG);

        if let Some(assets) = process_assets.manager() {
            let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            let _ = audio.play_theme(&theme, assets, wall_ms);
        }
    }

    pub(crate) fn open_campaign_end_page(
        _renderer: &RendererState,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        model: crate::ui::campaign_score_shell::CampaignEndModel,
    ) {
        use crate::ui::campaign_score_shell::{CAMPAIGN_END_DIALOG, CampaignScorePage};
        frontend.score_page = None;
        let page = CampaignScorePage::open_campaign_end(
            model,
            |key| process_assets.csf_label(key, ""),
            Instant::now(),
        );
        frontend.campaign_score_page = Some(page);
        frontend.shell_first_paint_slide = None;
        frontend.screen = GameScreen::MissionResult {
            title: String::new(),
            detail: String::new(),
        };
        (frontend.shell_controller).reset_to(CAMPAIGN_END_DIALOG);
    }

    pub(super) fn handle_score_shell_mouse(state: &mut AppState, down: Option<bool>) {
        use crate::app::frontend::score_shell_render::{control_rect, controls, nodes};
        use crate::ui::score_shell::{CONTINUE_BUTTON, NEXT_PAGE, PREVIOUS_PAGE, SCORE_DIALOG};

        let Some(page) = state.frontend.score_page.as_ref() else {
            return;
        };
        let paged = page.page_count() > 1;
        let enabled = controls(page);
        let gpu = &state.renderer.gpu;
        match Self::screen_page_pointer(
            &mut state.frontend,
            &state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            SCORE_DIALOG,
            nodes,
            |id| control_rect(gpu, id, paged),
            &enabled,
            down,
        ) {
            Some(CONTINUE_BUTTON) => Self::leave_mission_result_screen(state),
            Some(id @ (PREVIOUS_PAGE | NEXT_PAGE)) => {
                if let Some(page) = state.frontend.score_page.as_mut() {
                    page.change_page(id == NEXT_PAGE, Instant::now());
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_campaign_score_mouse(state: &mut AppState, down: Option<bool>) {
        use crate::app::frontend::campaign_score_shell_render as debrief;
        let Some(dialog) = state.frontend.campaign_score_page.as_ref().map(|page| page.dialog) else {
            return;
        };
        let bounds = debrief::continue_rect(&state.renderer.gpu);
        (state.frontend.shell_controller).ensure_active(dialog.id());
        if Self::page_pointer(
            &mut state.frontend,
            &state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            dialog.id(),
            || debrief::nodes(dialog),
            |id| (id == dialog.continue_button()).then_some(bounds),
            &[],
            down,
        ) == Some(dialog.continue_button()) {
            Self::leave_mission_result_screen(state);
        }
    }

    pub(super) fn leave_mission_result_screen(state: &mut AppState) {
        let campaign_victory = Self::take_campaign_victory(
            &mut state.match_state,
            &state.process_assets,
            &state.persistence.options_profile,
        );
        Self::close_finished_scenario(state);
        match campaign_victory {
            Some(victory) => Self::advance_campaign_victory(state, victory),
            None => Self::resume_shell_after_match(state),
        }
    }

    pub(super) fn close_finished_scenario(state: &mut AppState) {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if let Some(jol) = state.match_state.jol_match.take() {
            super::jol_gui::finish_round(
                &mut state.frontend,
                jol.end_reason() == Some(jimao_jol_protocol::EndReason::Complete),
            );
        }
        Self::retire_finished_scenario(state);
        Self::persist_returned_session_toggles(&mut state.frontend, &state.match_state);
        state.frontend.score_page = None;
        state.frontend.campaign_score_page = None;

        state.frontend.screen = GameScreen::MainMenu;
    }

    pub(crate) fn retire_finished_scenario(state: &mut AppState) {
        crate::app::match_runtime::sim_tick::finish_threaded_frame(state);

        if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {
            runtime.simulation.retire_scenario_started();
        }

        crate::app::match_runtime::sim_tick::flush_replay_log(state);
        Self::capture_returned_multiplayer_scenario(
            &mut state.frontend,
            &state.match_state.sim_runtime,
        );
        state.match_state.startup.clear();
        state.match_state.scenario_elapsed_clock.reset();
        state.match_state.input.zoom_level = 1.0;
        state.match_state.input.zoom_target = 1.0;

        state.frontend.in_game_pictures = Default::default();
    }

    pub(crate) fn ensure_main_menu_shell_chrome(
        renderer: &RendererState,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
    ) -> bool {
        if frontend.main_menu_shell_chrome.is_some() {
            return true;
        }
        if frontend.main_menu_shell_error.is_some() {
            return false;
        }
        let Some(assets) = process_assets.manager() else {
            log::warn!(
                "Could not prepare the main menu shell chrome: process asset manager is unavailable"
            );
            return false;
        };
        let started = crate::util::time::Instant::now();
        let built = crate::render::main_menu_shell_chrome::build_main_menu_shell_chrome_atlas(
            &renderer.gpu,
            &renderer.batch_renderer,
            assets,
        );
        match built {
            Ok(atlas) => {
                log::info!(
                    "Main-menu shell chrome built in {:.0} ms",
                    started.elapsed().as_secs_f64() * 1e3
                );
                frontend.main_menu_shell_chrome = Some(atlas);
                true
            }
            Err(error) => {
                log::warn!("{error:#}");
                frontend.main_menu_shell_error =
                    Some(super::initialize::describe_startup_error(&error));
                false
            }
        }
    }

    pub(crate) fn resume_shell_after_match(state: &mut AppState) {
        if state.frontend.external_launch {

            Self::start_quit_cascade(
                &state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
            );
            return;
        }
        if state.frontend.shell_route == ShellRoute::Skirmish {
            Self::open_skirmish_setup(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &state.persistence.options_profile,
            );
        }
    }

    pub(super) fn return_to_headquarters(frontend: &mut FrontendState) {
        Self::destroy_current_shell_dialog(frontend);
        frontend.shell_route = ShellRoute::MainMenu;
        frontend.headquarters.reset_home();
    }

    pub(super) fn open_skirmish_setup(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
        options_profile: &RetailOptionsProfile,
    ) {
        if process_assets.uses_client_catalog()
            && (frontend.skirmish_modes.is_empty()
                || frontend.scenario_catalog.shell_maps().is_empty())
        {
            Self::open_shell_notice(
                window, renderer, frontend, process_assets, options_profile,
                "No playable skirmish maps were found in this mod's client catalog. Check that the full mod folder was extracted.".into(),
            );
            return;
        }
        if !Self::prepare_multiplayer_settings(
            frontend,
            match_state,
            process_assets,
            crate::app::match_runtime::session::SessionMode::Skirmish,
        ) {
            return;
        }

        frontend.shell_route = ShellRoute::Skirmish;

        (frontend.shell_controller).reset_to(crate::ui::skirmish_shell::page::DIALOG);

        frontend.skirmish_shell_state.statics.reset();

        frontend.multiplayer_shell_runtime.open_skirmish_page(
            &mut frontend.skirmish_shell_state,
            &frontend.scenario_catalog,
            &frontend.skirmish_modes,
        );

        frontend.shell_first_paint_slide = None;
    }

    pub(super) fn poll_language_files(
        platform: &PlatformState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
    ) -> Option<Instant> {
        if !crate::i18n::string_keys_enabled() {
            return None;
        }
        let settings_dir = platform
            .game_config
            .as_ref()
            .map(|config| config.paths.settings_dir().to_path_buf());
        if frontend.language_files.poll(settings_dir.as_deref()) {
            refresh_string_key_labels(frontend, match_state, process_assets);
            platform.window.request_redraw();
        }
        Some(Instant::now() + Duration::from_secs(1))
    }

    pub(crate) fn open_launcher_options_dialog(
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        audio: &AppAudioRuntime,
        options_profile: &RetailOptionsProfile,
    ) {

        Self::destroy_current_shell_dialog(frontend);
        let mut dialog = Self::launcher_options_from_state(
            platform,
            &renderer.performance_overlay,
            frontend.shell_route,
            process_assets,
            audio.launcher_audio_available,
            options_profile,
        );
        dialog.select_category(
            frontend
                .options_reopen_at
                .take()
                .unwrap_or(crate::ui::main_menu_dialogs::options::Category::LauncherMain),
        );
        frontend.options_dialog = Some(dialog);
    }

    pub(crate) fn launcher_options_from_state(
        platform: &PlatformState,
        performance_overlay: &PerformanceOverlay,
        shell_route: ShellRoute,
        process_assets: &ProcessAssets,
        launcher_audio_available: bool,
        options_profile: &RetailOptionsProfile,
    ) -> crate::ui::main_menu_dialogs::OptionsDialogState {
        use crate::app::persistence::options::launcher::launcher_dialog_from_profile;

        let labels = Self::launcher_options_labels(shell_route, process_assets);

        let displays = crate::app::display_target::current_displays(&platform.window)
            .iter()
            .map(|display| display.choice().clone())
            .collect();
        let mut dialog = launcher_dialog_from_profile(
            options_profile,
            labels,
            platform.window.fullscreen().is_some(),
            performance_overlay.is_visible(),
            launcher_audio_available,
            displays,
        );
        dialog.set_languages(crate::i18n::choices(), crate::i18n::selected_language());

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        read_audio_outputs(&mut dialog, options_profile.audio_output.clone());
        let launch = platform.launch_window_size;
        dialog.set_launch_window_size((launch.width, launch.height));
        dialog
    }

    pub(crate) fn launcher_options_labels(
        shell_route: ShellRoute,
        process_assets: &ProcessAssets,
    ) -> crate::ui::main_menu_dialogs::options::LauncherOptionsLabels {
        let mut labels =
            crate::ui::main_menu_dialogs::options::LauncherOptionsLabels::resolve(&|key| {

                process_assets
                    .csf
                    .is_some()
                    .then(|| process_assets.csf_text(key))
            });

        if shell_route != ShellRoute::MainMenu {
            labels.set("GUI:MainMenu", process_assets.csf_label("GUI:Back", "Back"));
        }
        labels
    }

    pub(crate) fn play_page_cue(
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        cue: PageCue,
    ) {
        Self::play_rules_sound(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            |general| match cue {
                PageCue::Button => general.gui_main_button_sound.as_deref(),
                PageCue::ListClick => general.generic_click_sound.as_deref(),
                PageCue::Checkbox => general.gui_checkbox_sound.as_deref(),
                PageCue::ComboOpen => general.gui_combo_open_sound.as_deref(),
                PageCue::ComboClose => general.gui_combo_close_sound.as_deref(),
            },
        );
    }

    fn play_rules_sound(
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        pick: impl FnOnce(&crate::rules::ruleset::GeneralRules) -> Option<&str>,
    ) {
        Self::play_shell_rules_sound(frontend, match_state, process_assets, sfx_player, |rules| {
            pick(&rules.general)
        });
    }

    pub(crate) fn native_launcher_options_active(frontend: &FrontendState) -> bool {
        frontend.screen == GameScreen::MainMenu && frontend.options_dialog.is_some()
    }

    pub(crate) fn run_launcher_options_events(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
        cues: Vec<PageCue>,
        events: Vec<crate::ui::main_menu_dialogs::options::LauncherOptionsEvent>,
    ) -> bool {
        use crate::ui::main_menu_dialogs::options::LauncherOptionsEvent;
        for cue in cues {
            Self::play_page_cue(
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                cue,
            );
        }
        let language = events
            .iter()
            .any(|event| matches!(event, LauncherOptionsEvent::LanguageSelected(_)));
        for event in events {
            crate::app::persistence::options::launcher::dispatch_launcher_preview_event(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                event,
            );
        }
        language
    }

    fn dispatch_launcher_options_output(
        state: &mut AppState,
        mut dialog: crate::ui::main_menu_dialogs::OptionsDialogState,
    ) {
        let output = dialog.drain_output();
        if Self::run_launcher_options_events(
            &mut state.platform,
            &mut state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &mut state.process_assets,
            &mut state.audio,
            &mut state.persistence,
            output.cues,
            output.events,
        ) {
            dialog.set_labels(Self::launcher_options_labels(
                state.frontend.shell_route,
                &state.process_assets,
            ));
        }
        match output.result {

            Some(
                result @ (LauncherParentResult::Back
                | LauncherParentResult::Keyboard
                | LauncherParentResult::Mods),
            ) => {
                state.frontend.options_dialog = Some(dialog);
                Self::leave_shell_dialog(state, ShellSlideKind::Options, move |state| {
                    App::commit_launcher_options_result(
                        &mut state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &mut state.persistence,
                        result,
                    )
                });
            }
            Some(result) => {
                crate::app::persistence::options::launcher::dispatch_launcher_parent_result(
                    &mut state.platform,
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &mut state.persistence,
                    dialog,
                    result,
                    None,
                );
            }
            None => {
                state.frontend.options_dialog = Some(dialog);
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                if output.check_for_updates {
                    Self::leave_shell_dialog(state, ShellSlideKind::Options, |state| {

                        Self::commit_launcher_options_result(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &mut state.audio,
                            &mut state.persistence,
                            LauncherParentResult::Back,
                        );
                        crate::app::updater::open_check(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.frontend,
                            &state.process_assets,
                            &state.persistence.options_profile,
                        );
                    });
                }
            }
        }
    }

    pub(super) fn commit_launcher_options_result(
        platform: &mut PlatformState,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
        result: crate::ui::main_menu_dialogs::options::LauncherParentResult,
    ) {

        frontend.options_reopen_at = match result {
            LauncherParentResult::Keyboard | LauncherParentResult::Mods => frontend
                .options_dialog
                .as_ref()
                .map(|dialog| dialog.category()),
            _ => None,
        };
        let Some(dialog) = frontend.options_dialog.take() else {
            return;
        };
        crate::app::persistence::options::launcher::dispatch_launcher_parent_result(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            dialog,
            result,
            None,
        );
    }

    pub(crate) fn commit_in_game_options_page(
        platform: &mut PlatformState,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
        dialog: crate::ui::main_menu_dialogs::OptionsDialogState,
        opened: crate::ui::main_menu_dialogs::options::LauncherOptionsPacked,
    ) {
        crate::app::persistence::options::launcher::dispatch_launcher_parent_result(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            dialog,
            LauncherParentResult::Back,
            Some(opened),
        );
    }

    pub(crate) fn handle_launcher_options_mouse(state: &mut AppState, down: Option<bool>) {
        if down.is_none() {

            state.frontend.shell_status_line.repaint();
        }
        let Some(mut dialog) = state.frontend.options_dialog.take() else {
            return;
        };
        let (x, y) = (
            state.match_state.input.cursor_x as i32,
            state.match_state.input.cursor_y as i32,
        );
        let layout = shell_layout::launcher_options_layout(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.persistence.options_profile,
            dialog.category(),
        );
        match down {
            Some(true) => dialog.shell_mouse_down(x, y, &layout),
            Some(false) => dialog.shell_mouse_up(x, y, &layout),
            None => dialog.shell_mouse_move(x, y, &layout),
        }
        let next = dialog.category();
        if next != layout.category
            && crate::ui::main_menu_dialogs::options::shell::launcher_slide_column(next).is_some()
        {
            dialog.select_category(layout.category);
            Self::dispatch_launcher_options_output(state, dialog);
            Self::leave_shell_dialog(state, ShellSlideKind::Options, move |state| {
                if let Some(dialog) = state.frontend.options_dialog.as_mut() {
                    dialog.select_category(next);
                    crate::app::frontend::shell_transition::invalidate_main_menu_dialog_instance(
                        &mut state.frontend,
                    );
                }
            });
            return;
        }
        Self::dispatch_launcher_options_output(state, dialog);
    }

    pub(crate) fn close_launcher_options_terminal(
        platform: &mut PlatformState,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
    ) {
        let Some(dialog) = frontend.options_dialog.take() else {
            return;
        };
        crate::app::persistence::options::launcher::dispatch_launcher_parent_result(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            dialog,
            LauncherParentResult::Terminal,
            None,
        );
    }

    pub(super) fn family_page_pointer(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        page: FamilyPage,
        wide_main_menu: bool,
        down: Option<bool>,
    ) -> Option<u16> {
        let layout = page.layout(gpu, wide_main_menu);
        let enabled = page.enabled(frontend.campaign.as_ref());

        let stock = crate::ui::campaign_shell::CampaignMenu::Stock;
        Self::screen_page_pointer(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            page.dialog(),
            || page.nodes(&stock),
            |id| layout.button_rect(id),
            enabled.as_slice(),
            down,
        )
    }

    pub(super) fn screen_page_pointer(
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        nodes: impl FnOnce() -> jimao_gui::NodeSpec,
        rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
        enabled: &[(u16, bool)],
        down: Option<bool>,
    ) -> Option<u16> {
        frontend.shell_controller.ensure_active(dialog);
        let activated = Self::page_pointer(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            dialog,
            nodes,
            rect_of,
            enabled,
            down,
        );
        if down.is_none() {
            frontend.shell_status_line.repaint();
        }
        activated
    }

    pub(crate) fn page_pointer(
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        nodes: impl FnOnce() -> jimao_gui::NodeSpec,
        rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
        enabled: &[(u16, bool)],
        down: Option<bool>,
    ) -> Option<u16> {
        let (x, y) = match_state.input.cursor_px();
        let event = crate::app::input::dialog_page::event_at(x, y, down);
        Self::page_input(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            dialog,
            nodes,
            rect_of,
            enabled,
            event,
        )
    }

    pub(crate) fn page_input(
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        nodes: impl FnOnce() -> jimao_gui::NodeSpec,
        rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
        enabled: &[(u16, bool)],
        event: jimao_gui::InputEvent,
    ) -> Option<u16> {
        Self::page_input_cued(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            dialog,
            nodes,
            rect_of,
            enabled,
            event,
            true,
        )
    }

    pub(crate) fn page_input_cued(
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        dialog: crate::ui::shell::descriptor::DialogResourceId,
        nodes: impl FnOnce() -> jimao_gui::NodeSpec,
        rect_of: impl Fn(u16) -> Option<crate::ui::shell::geom::RectPx>,
        enabled: &[(u16, bool)],
        event: jimao_gui::InputEvent,
        list_click: bool,
    ) -> Option<u16> {
        let controller = &mut frontend.shell_controller;
        crate::ui::shell::menu_page::sync_nodes(controller, dialog, nodes, rect_of, enabled);
        controller.on_input(event);
        let events = Self::shell_page_events(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            list_click,
        );
        events.into_iter().rev().find_map(|event| match event {
            crate::ui::shell::page::PageEvent::Activated(id) => Some(id),
            _ => None,
        })
    }

    pub(crate) fn shell_page_events(
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        list_click: bool,
    ) -> Vec<crate::ui::shell::page::PageEvent> {
        let controller = &mut frontend.shell_controller;
        let raw = controller.drain_events();
        let events = crate::ui::shell::page::page_events(controller.gui(), raw);
        Self::play_page_cues(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            events,
            list_click,
        )
    }

    pub(crate) fn play_page_cues(
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        events: Vec<crate::ui::shell::page::PageEvent>,
        list_click: bool,
    ) -> Vec<crate::ui::shell::page::PageEvent> {
        use crate::ui::shell::page::PageEvent;
        let mut rest = Vec::with_capacity(events.len());
        for event in events {
            match event {
                PageEvent::Cue(PageCue::ListClick) if !list_click => {}
                PageEvent::Cue(cue) => {
                    Self::play_page_cue(frontend, match_state, process_assets, sfx_player, cue)
                }
                event => rest.push(event),
            }
        }
        rest
    }

    pub(super) fn handle_family_page_mouse(
        state: &mut AppState,
        page: FamilyPage,
        down: Option<bool>,
    ) {
        let Some(id) = Self::family_page_pointer(
            &state.renderer.gpu,
            &mut state.frontend,
            &state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            page,
            state.persistence.options_profile.wide_main_menu,
            down,
        ) else {
            return;
        };
        match page {
            FamilyPage::MoviesAndCredits => {
                if let Some(action) = crate::ui::movies_credits_shell::action_for_control(id) {
                    Self::leave_shell_dialog(
                        state,
                        ShellSlideKind::MoviesAndCredits,
                        move |state| {
                            let step = App::handle_movies_credits_action(
                                &state.renderer.gpu,
                                &mut state.frontend,
                                &state.persistence.options_profile,
                                action,
                            );
                            if let Some(step) = step {
                                App::apply_step(state, step);
                            }
                        },
                    );
                }
            }

            _ => {}
        }
    }

    pub(super) fn handle_shell_message_box_mouse(state: &mut AppState, down: bool) {
        let Some(shell_box) = state
            .frontend
            .shell_message_box
            .as_ref()
            .map(|b| b.shell_box.clone())
        else {
            return;
        };
        if state.frontend.shell_controller.top_id() != Some(shell_box.dialog) {
            return;
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        crate::app::updater::notes::sync(&state.renderer.gpu, &mut state.frontend);
        if Self::shell_menu_pointer(
            &mut state.platform,
            &mut state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &mut state.process_assets,
            &mut state.audio,
            &mut state.persistence,
            Some(down),
        ) && down
        {
            return;
        }
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        super::shell_mod_import::sync(&state.renderer, &mut state.frontend);
        let parts = shell_layout::shell_box_parts(&state.renderer.gpu, &shell_box);
        let id = Self::shell_box_pointer(
            &mut state.frontend,
            &state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            &shell_box,
            &parts,
            Some(down),
        );

        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        if let Some(id) = id
            && super::shell_mod_import::is_preview_button(id)
        {
            Self::activate_mod_import_button(
                &mut state.platform,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
                id,
            );
            return;
        }
        if let Some(answer) = id.and_then(|id| shell_box.answer(id)) {
            Self::resolve_shell_message_box(state, answer);
            return;
        }
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        super::shell_mod_import::follow_list(&state.renderer.gpu, &mut state.frontend);
    }

    pub(crate) fn shell_box_pointer(
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        shell_box: &crate::ui::shell::modal::ShellBox,
        parts: &crate::ui::shell::modal::BoxParts,
        down: Option<bool>,
    ) -> Option<u16> {
        let (x, y) = match_state.input.cursor_px();
        let event = crate::app::input::dialog_page::event_at(x, y, down);
        Self::shell_box_input(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            shell_box,
            parts,
            event,
        )
    }

    pub(crate) fn shell_box_input(
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        shell_box: &crate::ui::shell::modal::ShellBox,
        parts: &crate::ui::shell::modal::BoxParts,
        event: jimao_gui::InputEvent,
    ) -> Option<u16> {
        let nodes = || shell_box.nodes();
        let rect_of = |id| parts.rect_of(id);
        let enabled = shell_box.enabled();

        let list_click = !frontend
            .shell_message_box
            .as_ref()
            .is_some_and(|message_box| message_box.is_mod_import());
        let dialog = shell_box.dialog;
        Self::page_input_cued(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            dialog,
            nodes,
            rect_of,
            &enabled,
            event,
            list_click,
        )
    }

    pub(super) fn resolve_shell_message_box(state: &mut AppState, answer: usize) {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if crate::app::jol_gui::answer_chat(state, answer) {
            return;
        }
        let Some(message_box) = state.frontend.shell_message_box.take() else {
            return;
        };
        Self::close_shell_message_box_from_controller(&mut state.frontend);
        let yes = answer == 0;
        match message_box.purpose {
            Purpose::ShellMenu(_) => Self::answer_shell_menu(state, answer),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::JolGui => crate::app::jol_gui::answer(state, answer),
            #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
            Purpose::JolWebConnecting => crate::app::jol_web::cancel_join(state),
            Purpose::Notice => state.platform.window.request_redraw(),
            Purpose::CampaignReplay(retry) => Self::answer_campaign_replay(state, retry, answer),
            Purpose::CampaignVictory(victory) => Self::advance_campaign_victory(state, *victory),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateOffer(_) => crate::app::updater::answer_offer(
                &state.platform,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &mut state.persistence.options_profile,
                answer,
            ),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateProgress => crate::app::updater::cancel_download(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
            ),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateCheck => crate::app::updater::cancel_check(&mut state.frontend),
            Purpose::ModRestart(folder) => Self::answer_mod_restart(
                &state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
                folder,
                yes,
            ),
            Purpose::ModFiles(which) => Self::answer_mod_files(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
                which,
                yes,
            ),
            #[cfg(target_os = "android")]
            Purpose::ModNotice => state.platform.window.request_redraw(),
            #[cfg(target_os = "android")]
            Purpose::ModDelete(folder) => Self::answer_mod_delete(
                &state.platform,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
                &folder,
                yes,
            ),
            Purpose::ModMade(dir) => Self::answer_mod_made(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
                &dir,
                yes,
            ),
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            Purpose::ModImport(dialog) => Self::answer_mod_import(
                &mut state.platform,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
                *dialog,
                answer,
            ),
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            Purpose::ModAddChoice(folder) => match answer {
                0 => Self::open_add_mod(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &state.persistence.options_profile,
                ),
                2 => Self::open_append_import(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &state.persistence.options_profile,
                    folder,
                ),
                _ => {}
            },
            #[cfg(target_os = "android")]
            Purpose::ModExportChoice(folder) => match answer {
                0 | 2 => Self::answer_mod_export(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &state.persistence.options_profile,
                    &folder,
                    answer == 0,
                ),
                _ => {}
            },
        }
    }

    pub(super) fn confirm_quit(
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
    ) {
        Self::close_shell_message_box_from_controller(frontend);
        Self::persist_settings_on_quit(platform, &persistence.options_profile);
        Self::start_quit_cascade(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        );
    }

    pub(super) fn prepare_shell_terminal_exit(state: &mut AppState) {

        crate::app::input::keyboard::prepare_terminal_exit(state);
        Self::close_launcher_options_terminal(
            &mut state.platform,
            &state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &mut state.persistence,
        );
        crate::app::input::pause_menu::on_match_end(
            &mut state.platform,
            &state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &mut state.persistence,
        );
        if crate::app::input::precedence::route_page(&state.frontend)
            == crate::app::input::precedence::ScreenPage::Skirmish
        {

            state.frontend.multiplayer_shell_runtime.pack_durable_state(
                &state.frontend.skirmish_shell_state,
                state.frontend.scenario_catalog.shell_maps(),
                &state.frontend.skirmish_modes,
            );
            Self::teardown_skirmish_shell(&mut state.frontend);
            state.frontend.multiplayer_shell_runtime.persist_snapshot();
        }
    }

    pub(crate) fn play_shell_slide_in_sound(
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) {
        Self::play_rules_sound(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            |general| general.gui_move_in_sound.as_deref(),
        );
    }

    pub(super) fn leave_shell_dialog(
        state: &mut AppState,
        kind: crate::app::frontend::shell_transition::ShellSlideKind,
        then: impl FnOnce(&mut AppState) + 'static,
    ) {
        Self::begin_leaving_shell_dialog(state, kind, Box::new(then));
    }

    pub(super) fn apply_step(state: &mut AppState, step: ClientStep) {
        match step {
            ClientStep::Leave(kind, then) => {
                Self::begin_leaving_shell_dialog(state, kind, then)
            }
            ClientStep::Now(then) => then(state),
        }
    }

    fn begin_leaving_shell_dialog(
        state: &mut AppState,
        kind: crate::app::frontend::shell_transition::ShellSlideKind,
        then: crate::app::frontend::shell_transition::ShellExitThen,
    ) {
        use crate::app::frontend::shell_transition::{ShellExitStart, begin_shell_exit};
        match begin_shell_exit(
            &state.renderer,
            &mut state.frontend,
            &state.match_state,
            kind,
            then,
        ) {

            ShellExitStart::Sliding => {
                Self::play_rules_sound(
                    &state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    |general| general.gui_move_out_sound.as_deref(),
                );
            }
            ShellExitStart::Immediate(then) => then(state),
            ShellExitStart::AlreadyLeaving => {}
        }
    }

    pub(super) fn drive_shell_exit(state: &mut AppState) {
        if let Some(then) = crate::app::frontend::shell_transition::advance_shell_exit(
            &state.platform,
            &mut state.frontend,
            &state.match_state,
            &mut state.audio.sfx_player,
            Instant::now(),
        ) {
            then(state);
        }
    }

    pub(crate) fn play_shell_slide_completion_sound(
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) {
        Self::play_rules_sound(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            |general| general.shell_button_slide_sound.as_deref(),
        );
    }

    pub(super) fn maintain_main_menu_intro(
        frontend: &FrontendState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
    ) {
        if frontend.screen != GameScreen::MainMenu || frontend.quit_cascade.is_some() {
            return;
        }

        if frontend.fullscreen_movie.is_some() {
            return;
        }
        let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();

        if frontend.credits_roll.is_some() {
            return;
        }

        if matches!(
            frontend
                .shell_message_box
                .as_ref()
                .map(|message| &message.purpose),
            Some(Purpose::CampaignReplay(_) | Purpose::CampaignVictory(_))
        ) {
            return;
        }

        if let Some(assets) = process_assets.manager() {
            audio.maintain_main_menu_theme(assets, now_ms);
        }
    }

    pub(crate) fn play_shell_rules_sound(
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        sound: impl for<'r> FnOnce(&'r crate::rules::ruleset::RuleSet) -> Option<&'r str>,
    ) {
        let rules = crate::app::state::active_rules(frontend, match_state);
        let (Some(sound_id), Some(sfx), Some(catalog)) = (
            rules.and_then(sound),
            sfx_player,
            process_assets.audio_catalog(),
        ) else {
            return;
        };
        sfx.play_sound(sound_id, catalog.sounds());
    }

    pub(super) fn open_jol_lobby(state: &mut AppState, lan: bool) {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            use crate::app::jol_gui::{Entry, open};
            open(state, if lan { Entry::Lan } else { Entry::Online });
        }
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        crate::app::jol_web::open(state, lan);
        #[cfg(all(not(feature = "wasm-net"), target_arch = "wasm32", target_os = "unknown"))]
        let _ = (state, lan);
    }

    pub(super) fn open_shell_message_box(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        options_profile: &RetailOptionsProfile,
        shell_box: crate::ui::shell::modal::ShellBox,
        purpose: Purpose,
    ) {
        if frontend.screen != GameScreen::MainMenu {
            let _ =
                Self::ensure_skirmish_shell_chrome(renderer, frontend, process_assets, options_profile);
        }
        let message_box = crate::app::frontend::state::ShellMessageBox { shell_box, purpose };
        frontend.shell_message_box = Some(message_box);
        Self::raise_shell_message_box(frontend);
        window.request_redraw();
    }

    pub(crate) fn open_shell_notice(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        options_profile: &RetailOptionsProfile,
        text: String,
    ) {
        if frontend.shell_message_box.is_some() {
            Self::close_shell_message_box_from_controller(frontend);
        }
        let ok = process_assets.csf_label("TXT_OK", "OK");
        Self::open_shell_message_box(
            window,
            renderer,
            frontend,
            process_assets,
            options_profile,
            crate::ui::shell::modal::ShellBox::notice(text, ok),
            Purpose::Notice,
        );
    }

    pub(super) fn raise_shell_message_box(frontend: &mut FrontendState) {
        let Some(message_box) = frontend.shell_message_box.as_ref() else {
            return;
        };
        let dialog = message_box.shell_box.dialog;
        if frontend.shell_controller.top_id() != Some(dialog) {
            frontend.shell_controller.push_modal(dialog);
        }
    }

    pub(super) fn close_shell_message_box_from_controller(frontend: &mut FrontendState) {
        frontend.shell_message_box = None;
        if matches!(
            frontend.shell_controller.top_id(),
            Some(crate::ui::shell::descriptor::DialogResourceId(
                0x00CE | 0x0120 | 0x0121
            ))
        ) {
            frontend.shell_controller.pop();
        }
    }

    pub(super) fn route_shell_message_box_key(state: &mut AppState, key: jimao_gui::Key) {
        let Some(shell_box) = state
            .frontend
            .shell_message_box
            .as_ref()
            .map(|b| b.shell_box.clone())
        else {
            return;
        };
        Self::raise_shell_message_box(&mut state.frontend);

        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        if key == jimao_gui::Key::Enter
            && let Some(activate) =
                super::shell_mod_import::enter(state.frontend.shell_message_box.as_ref())
        {
            if activate {
                Self::resolve_shell_message_box(state, 0);
            }
            return;
        }
        let parts = shell_layout::shell_box_parts(&state.renderer.gpu, &shell_box);
        let event = jimao_gui::InputEvent::Key(key);
        if let Some(answer) = Self::shell_box_input(
            &mut state.frontend,
            &state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            &shell_box,
            &parts,
            event,
        )
        .and_then(|id| shell_box.answer(id))
        {
            Self::resolve_shell_message_box(state, answer);
        }
    }

    pub(super) fn invalidate_main_menu_movie_if_base_changed(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
    ) {
        let movie_base = crate::ui::main_menu_shell::movie_base_for_screen_width(gpu.config.width);
        if frontend
            .main_menu_movie_identity
            .is_some_and(|identity| identity.base() != movie_base)
        {
            crate::app::frontend::main_menu_shell_render::clear_ra2ts_movie_session(frontend);
        }
    }
}

#[cfg(all(test, tests_app))]
mod status_error_tests {
    use super::shell_error_card;
    use crate::app::initialize::{StartupFiles, StartupProblem};
    use std::path::Path;

    #[test]
    fn a_broken_config_or_settings_folder_is_not_called_missing_game_files() {
        let root = std::env::temp_dir().join(format!("jimao-card-{}", std::process::id()));
        let launch = root.join("launch");
        std::fs::create_dir_all(&launch).unwrap();
        std::fs::create_dir_all(root.join("app")).unwrap();
        let config = launch.join("config.toml");
        std::fs::write(&config, b"[paths]\nra2_dir = 'C:/Gr\xfcn'\n").unwrap();
        let executable = root.join("app/jimao");
        let error = crate::util::config::GameConfig::load_from(&launch, &executable).unwrap_err();
        let files = StartupFiles {
            config_file: crate::util::config::GameConfig::path_for(&launch, &executable).ok(),
            problem: Some(StartupProblem::of_config_load(&error)),
        };
        let _ = std::fs::remove_dir_all(&root);
        let details = format!("{error:#}");
        let (title, text) = shell_error_card(false, &files, false, None, None, &details);
        assert_eq!(title, "config.toml could not be read");
        assert!(text.contains(config.to_str().unwrap()), "{text}");
        assert!(text.contains("not UTF-8 text"), "{text}");

        let files = StartupFiles {
            config_file: None,
            problem: Some(StartupProblem::Settings(Some("/locked/JIMAO".into()))),
        };
        let (title, text) = shell_error_card(
            true,
            &files,
            false,
            None,
            None,
            "Could not prepare JIM.INI: access was denied (os error 5)",
        );
        assert_eq!(title, "Cannot use the settings folder");
        assert!(text.contains("/locked/JIMAO"), "{text}");
    }

    #[test]
    fn the_game_files_card_gives_this_platforms_advice_and_real_paths() {
        let files = StartupFiles {
            config_file: Some("~/.local/share/JIMAO/config.toml".into()),
            problem: None,
        };
        let log = Path::new("~/.local/share/JIMAO/logs/ra2.log");
        let (title, text) = shell_error_card(false, &files, false, None, Some(log), "missing");
        assert_eq!(title, "Game files not found");
        assert!(!text.contains("jimao.exe"), "{text}");
        assert!(text.contains("JIMAO/config.toml"), "{text}");
        assert!(text.contains("JIMAO/logs/ra2.log"), "{text}");

        let (_, text) = shell_error_card(true, &files, false, None, Some(log), "missing");
        assert!(text.contains("Copy jimao.exe"), "{text}");
        assert!(text.contains("ra2md.mix, ra2.mix"), "{text}");
    }

    #[test]
    fn paths_and_details_in_any_script_reach_the_card_whole() {

        let files = StartupFiles {
            config_file: Some("C:/게임/config.toml".into()),
            problem: None,
        };
        let details = "Could not load the game archives: IO error reading asset file: \
지정한 경로를 찾을 수 없습니다. (os error 3)";
        let (_, text) = shell_error_card(true, &files, false, None, None, details);
        assert!(text.contains("C:/게임/config.toml"), "{text}");
        assert!(text.ends_with(&format!("Details: {details}")), "{text}");
        assert!(!text.contains("boxes"), "{text}");
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn read_audio_outputs(
    dialog: &mut crate::ui::main_menu_dialogs::OptionsDialogState,
    saved: String,
) {
    use crate::ui::main_menu_dialogs::options::AudioOutputChoice;
    let (outputs, default) = crate::audio::output_health::list_outputs();
    let choice = |output: crate::audio::output_health::OutputDevice| AudioOutputChoice {
        id: output.id,
        name: output.name,
        short: output.short,
    };
    dialog.set_audio_outputs(
        outputs.into_iter().map(choice).collect(),
        default.map(choice),
        saved,
    );
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn follow_audio_outputs(
    frontend: &mut crate::app::frontend::state::FrontendState,
    presentation: &mut crate::app::presentation::state::MatchPresentationState,
    now_ms: u64,
) {
    let dialogs = [
        frontend.options_dialog.as_mut(),
        presentation
            .options_page
            .as_mut()
            .map(|page| &mut page.dialog),
    ];
    for dialog in dialogs.into_iter().flatten() {
        if dialog.audio_outputs_due(now_ms) {
            let saved = dialog.audio_output().to_owned();
            read_audio_outputs(dialog, saved);
        }
    }
}
