use super::OverlayTypeRegistry;
use crate::app::shell_route::ShellRoute;

mod platform;
mod platform_window;

pub(crate) use platform::{CapturePresentation, PlatformState};
pub(crate) use platform_window::PlatformWindow;

pub(crate) struct AppState {
    pub(crate) platform: PlatformState,

    pub(crate) renderer: crate::app::renderer_state::RendererState,

    pub(crate) diag: crate::app::diagnostics::state::DiagnosticsState,

    pub(crate) frontend: crate::app::frontend::state::FrontendState,

    pub(crate) match_state: crate::app::match_runtime::state::MatchState,

    pub(crate) process_assets: crate::app::process_assets::ProcessAssets,

    pub(crate) audio: crate::app::audio_runtime::AppAudioRuntime,

    pub(crate) persistence: crate::app::persistence::PersistenceState,
}

pub(crate) fn reset_scenario_exit_runtime(
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    npatch: bool,
) {
    match_state.scenario_outcome = None;
    match_state.scenario_exit = None;
    match_state.match_presentation.outcome_banner_presentation = Default::default();
    match_state.network_failure = None;
    match_state.frame_stopped = false;

    audio.restore_sound_master();

    if npatch {
        match_state
            .match_presentation
            .screen_shake
            .reset_for_scenario();
    }
}

pub(crate) fn color_vision_matrix_for(
    mode: crate::ui::main_menu_dialogs::options::ColorVisionMode,
) -> Option<crate::render::color_vision::Mat3> {
    use crate::render::color_vision as cv;
    use crate::ui::main_menu_dialogs::options::ColorVisionMode as Mode;
    match mode {
        Mode::Off => None,
        Mode::Generic | Mode::Deuteranopia => Some(cv::CORRECT_DEUTERANOPIA),
        Mode::Protanopia => Some(cv::CORRECT_PROTANOPIA),
        Mode::Tritanopia => Some(cv::CORRECT_TRITANOPIA),
    }
}

pub(crate) fn focus_freeze_from_flags(
    pause_on_focus_loss: bool,
    window_active: bool,
    session: Option<crate::app::match_runtime::session::SessionMode>,
) -> bool {
    pause_on_focus_loss && !window_active && session.is_none_or(|mode| mode.is_single_player())
}

pub(crate) fn focus_freeze_active(
    platform: &PlatformState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> bool {
    focus_freeze_from_flags(
        platform.pause_on_focus_loss,
        platform.window_active,
        Some(match_state.session_mode()),
    )
}

pub(crate) fn set_cursor_from_window(
    platform: &PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input: &mut crate::app::input::state::MatchInputState,
    x: f32,
    y: f32,
) {
    input.set_cursor_from_window(
        (x, y),
        renderer.tactical_zoom(screen),
        platform.confines_pointer() && !input.cursor_from_touch,
    );
}

pub(crate) fn sync_cursor_space(
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    input: &mut crate::app::input::state::MatchInputState,
) {
    input.sync_cursor_space(renderer.tactical_zoom(screen));
}

pub(crate) fn main_menu_at_rest(
    platform: &PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    persistence: &crate::app::persistence::PersistenceState,
) -> bool {
    use crate::app::input::precedence::{InputLayer, ScreenPage, input_layer};
    input_layer(platform, renderer, frontend, match_state, persistence)
        == InputLayer::Screen(ScreenPage::MainMenu)
        && frontend.shell_route == ShellRoute::MainMenu
        && !frontend.main_menu_dialog_open()
}

pub(crate) fn main_menu_not_shown(frontend: &crate::app::frontend::state::FrontendState) -> bool {
    use crate::ui::game_screen::GameScreen;
    frontend.screen == GameScreen::MainMenu
        && frontend.shell_route == ShellRoute::MainMenu
        && frontend.shell_slide_active_shell.is_none()
        && frontend.main_menu_shell_error.is_none()
        && frontend.quit_cascade.is_none()
        && !frontend.main_menu_dialog_open()
}

pub(crate) fn use_software_cursor(
    platform: &PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    persistence: &crate::app::persistence::PersistenceState,
) -> bool {
    platform.owns_pointer()
        && !(frontend.screen == crate::ui::game_screen::GameScreen::MainMenu
            && frontend.main_menu_shell_error.is_some())
        && match_state.match_presentation.software_cursor.is_some()
        && (!match_state.paused()
            || crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            )
            || match_state
                .match_presentation
                .in_game_menu
                .draws_over_battlefield())
}

pub(crate) fn ra2_dir<'a>(
    platform: &'a PlatformState,
    process_assets: &'a crate::app::process_assets::ProcessAssets,
) -> Option<&'a std::path::Path> {
    platform
        .game_config
        .as_ref()
        .map(|config| config.paths.ra2_dir.as_path())
        .or_else(|| process_assets.manager().map(|assets| assets.ra2_dir()))
}

pub(crate) fn sidebar_frame(
    platform: &PlatformState,
    persistence: &crate::app::persistence::PersistenceState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
) -> crate::ui::sidebar::SidebarFrame {
    let zoom = renderer
        .match_zoom_pass(screen)
        .map_or(100, |pass| pass.geometry().percent);
    let capture = platform.capture_choices();
    let (width, height) = renderer.render_size(screen);
    let frame = sidebar_frame_for(platform, persistence, spec, width, height).in_window(
        zoom,
        persistence.hd_radar(capture) || persistence.smooth_sidebar(capture),
    );

    if hd_art_on(persistence).0 {
        frame.with_whole_draw_scale()
    } else {
        frame
    }
}

pub(crate) fn hd_art_on(persistence: &crate::app::persistence::PersistenceState) -> (bool, bool) {
    if !crate::render::hd_art::pack_available() {
        return (false, false);
    }
    crate::render::hd_switch::env_override()
        .unwrap_or((persistence.options_profile.hd_art_on, false))
}

pub(crate) fn sidebar_frame_for(
    platform: &PlatformState,
    persistence: &crate::app::persistence::PersistenceState,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
    width: u32,
    height: u32,
) -> crate::ui::sidebar::SidebarFrame {
    let size = persistence.sidebar_size(platform.capture_choices());
    let percent = size.percent(width, height);
    if spec.battle_hud.is_some() {
        let percent = if platform.capture_client_size.is_some() {
            percent
        } else {
            let screen = platform.window.inner_size();
            let density = platform.window.scale_factor().max(1.0);
            let preference = f64::from(size.percent(screen.width, screen.height));
            (preference.max(100.0 * density) * f64::from(height) / f64::from(screen.height.max(1)))
                .round() as u32
        };
        return crate::ui::sidebar::SidebarFrame::for_layout(width, height, percent, spec);
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    if let Some(percent) = crate::app::mobile_hud::sidebar_percent(platform, width) {
        return crate::ui::sidebar::SidebarFrame::for_layout(width, height, percent, spec);
    }
    crate::ui::sidebar::SidebarFrame::for_layout(width, height, percent, spec)
}

pub(crate) fn active_overlay_registry<'a>(
    frontend: &'a crate::app::frontend::state::FrontendState,
    match_state: &'a crate::app::match_runtime::state::MatchState,
) -> Option<&'a OverlayTypeRegistry> {
    match_state
        .sim_runtime
        .runtime()
        .map(|rt| rt.resources.rules.overlay_registry())
        .or(frontend.shell_preview_overlay_registry.as_deref())
}

pub(crate) fn active_rules<'a>(
    frontend: &'a crate::app::frontend::state::FrontendState,
    match_state: &'a crate::app::match_runtime::state::MatchState,
) -> Option<&'a crate::rules::ruleset::RuleSet> {
    match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.resources.rules)
        .or(frontend.frontend_rules.as_ref())
}

pub(crate) fn lobby_colors(
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> crate::rules::skirmish_colors::SkirmishColorMode {
    active_rules(frontend, match_state)
        .map(crate::rules::ruleset::RuleSet::skirmish_colors)
        .unwrap_or_default()
}

pub(crate) fn process_main_draws(
    frontend: &crate::sim::rng::MainRng,
) -> crate::sim::rng::MainRngDraws {
    frontend.draws()
}

#[cfg(all(test, tests_app))]
mod main_draw_tests {
    use super::process_main_draws;
    use crate::sim::{
        rng::{MainRng, SimRng},
        world::Simulation,
    };

    #[test]
    fn an_installed_scenario_draws_its_own_main_from_the_installed_cursor() {
        let frontend = MainRng::new(31);
        let retained = frontend.draws();
        let mut installed = Simulation::with_seed(42);
        let scenario = installed.rng_state().scenario;
        let mut reference = SimRng::new(42);
        for _ in 0..7 {
            assert_eq!(
                installed.main_rng_mut_for_test().next_u32(),
                reference.next_u32()
            );
        }
        installed.install_fresh_process_main(&frontend);

        assert_eq!(frontend.logical_state(), reference.logical_state());

        assert_eq!(installed.rng_state().main, reference.logical_state());
        let mut world = reference.clone();
        assert_eq!(
            process_main_draws(&frontend).ranged(0, 4),
            reference.next_range_i32_inclusive(0, 4)
        );
        assert_eq!(
            installed.main_rng_mut_for_test().next_u32(),
            world.next_u32()
        );
        assert_eq!(retained.next_u32(), reference.next_u32());
        assert_eq!(installed.rng_state().main, world.logical_state());
        assert_eq!(installed.rng_state().scenario, scenario);
    }
}
