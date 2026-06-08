use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::state::PlatformState;
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;
use crate::ui::main_menu_shell::{MainMenuShellLayout, compute_layout, compute_wide_layout};
use crate::ui::movies_credits_shell;
use crate::ui::shell::geom::{ScaledRects, ShellScale, fit_window};
use crate::ui::shell::menu_page::{self, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::saved_games;
use crate::ui::skirmish_shell::{
    self as skirmish, ChooseMapModalLayout, RandomMapSetupLayout, SavedSeedLayout, SavedSeedMode,
    SkirmishShellLayout,
};

pub(crate) fn shell_screen_size(gpu: &GpuContext) -> (u32, u32) {
    let config = &gpu.config;
    (config.width, config.height)
}

pub(crate) fn fills_window(gpu: &GpuContext) -> bool {
    window_takes_fitted_shell(shell_screen_size(gpu))
}

pub(crate) fn window_takes_fitted_shell(size: (u32, u32)) -> bool {
    !shell_scale_for_screen(size).is_unscaled()
}

pub(crate) fn menu_cursor_scale(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> f32 {
    if frontend.screen == crate::ui::game_screen::GameScreen::InGame {
        return 1.0;
    }
    let fitted = shell_scale_for_screen(shell_screen_size(&renderer.gpu)).factor();
    if crate::app::input::precedence::modal_page(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    )
    .is_some()
    {
        return fitted;
    }

    fitted
}

pub(crate) fn pick<L: ScaledRects>(gpu: &GpuContext, retail: impl FnOnce(u32, u32) -> L) -> L {
    pick_at(fills_window(gpu), shell_screen_size(gpu), retail)
}

fn pick_at<L: ScaledRects>(
    fitted: bool,
    size: (u32, u32),
    retail: impl FnOnce(u32, u32) -> L,
) -> L {
    if fitted {
        fit_window(size.0, size.1, retail)
    } else {
        retail(size.0, size.1)
    }
}

pub(crate) fn on<L>(gpu: &GpuContext, layout: impl FnOnce(i32, i32, ShellScale) -> L) -> L {
    let size = shell_screen_size(gpu);
    layout(size.0 as i32, size.1 as i32, shell_scale_for_screen(size))
}

pub(crate) fn on_wide<L>(
    gpu: &GpuContext,
    wide: bool,
    layout: impl FnOnce(i32, i32, ShellScale) -> L,
    widened: impl FnOnce(L) -> L,
) -> L {
    let (w, h) = shell_screen_size(gpu);
    let (w, h) = (w as i32, h as i32);
    match wide.then(|| menu_page::wide_scale(w, h)).flatten() {
        Some(scale) => widened(layout(w, h, scale)),
        None => on(gpu, layout),
    }
}

pub(crate) fn main_menu_layout(gpu: &GpuContext, wide: bool) -> MainMenuShellLayout {
    let (w, h) = shell_screen_size(gpu);
    if let Some(layout) = wide.then(|| compute_wide_layout(w, h)).flatten() {
        return layout;
    }
    let fitted =
        fills_window(gpu) || !crate::ui::main_menu_shell::retail_column_fits(w as i32, h as i32);
    pick_at(fitted, (w, h), compute_layout)
}

pub(crate) fn shell_box_parts(
    gpu: &GpuContext,
    shell_box: &crate::ui::shell::modal::ShellBox,
) -> crate::ui::shell::modal::BoxParts {
    on(gpu, |w, h, scale| shell_box.parts(w, h, scale))
}

pub(crate) fn shell_menu_settings_layout(
    size: (u32, u32),
    font: &crate::render::bit_font::BitFont,
) -> crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout {
    crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout::esc_menu(
        size.0 as i32,
        size.1 as i32,
        shell_scale_for_screen(size),
        |caption| font.text_width(caption),
    )
}

pub(crate) fn shell_scale_for_screen(size: (u32, u32)) -> ShellScale {
    crate::ui::shell::geom::shell_scale_for_window(size.0 as i32, size.1 as i32)
}

pub(crate) fn movie_page_layout(
    gpu: &GpuContext,
    spec: &MenuPageSpec,
    wide: bool,
) -> MenuPageLayout {
    let wide_layout = |w, h| menu_page::compute_wide_layout(spec, w, h);
    let retail = |w, h| menu_page::compute_layout(spec, w, h);
    pick_wide(gpu, wide, wide_layout, retail)
}

pub(crate) fn skirmish_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
) -> SkirmishShellLayout {
    let (width, height) = (
        renderer.render_width(&frontend.screen),
        renderer.render_height(&frontend.screen),
    );
    let state = &frontend.skirmish_shell_state;
    let rows = skirmish::selected_player_rows(state, frontend.scenario_catalog.shell_maps());
    skirmish::command::skirmish(
        width,
        height,
        rows,
        state.shown_rows(rows),
        state.is_wide(),
        state.panel_map,
    )
}

pub(crate) fn sync_skirmish_wide(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    options_profile: &RetailOptionsProfile,
) {
    frontend.skirmish_shell_state.panel_map = options_profile.skirmish_panel_map;
    let wide = options_profile.wide_main_menu
        && shows_skirmish_pages(frontend.shell_route)
        && skirmish::compute_wide_layout(
            renderer.render_width(&frontend.screen),
            renderer.render_height(&frontend.screen),
        )
        .is_some();
    let maps = frontend.scenario_catalog.shell_maps();
    let rows = skirmish::selected_player_rows(&frontend.skirmish_shell_state, maps);
    frontend.skirmish_shell_state.set_wide(wide, rows);
}

pub(crate) fn shows_skirmish_pages(route: ShellRoute) -> bool {
    route == ShellRoute::Skirmish
}

pub(crate) fn choose_map_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
) -> ChooseMapModalLayout {
    skirmish::command::choose_map(
        renderer.render_width(&frontend.screen),
        renderer.render_height(&frontend.screen),
    )
}

pub(crate) fn random_map_setup_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
) -> RandomMapSetupLayout {
    skirmish::command::random_map(
        renderer.render_width(&frontend.screen),
        renderer.render_height(&frontend.screen),
    )
}

pub(crate) fn saved_seed_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
    mode: SavedSeedMode,
) -> SavedSeedLayout {
    skirmish::command::presets(
        renderer.render_width(&frontend.screen),
        renderer.render_height(&frontend.screen),
        mode,
        false,
    )
}

pub(crate) fn setups_layout(
    renderer: &RendererState,
    frontend: &FrontendState,
) -> SavedSeedLayout {
    skirmish::command::presets(
        renderer.render_width(&frontend.screen),
        renderer.render_height(&frontend.screen),
        SavedSeedMode::Save,
        true,
    )
}

pub(crate) fn campaign_layout(
    gpu: &GpuContext,
    wide: bool,
) -> crate::ui::campaign_shell::CampaignLayout {
    use crate::ui::campaign_shell::{compute_layout, compute_wide_layout};
    pick_wide(gpu, wide, compute_wide_layout, compute_layout)
}

pub(crate) fn campaign_catalog_layout(
    gpu: &GpuContext,
    wide: bool,
) -> crate::ui::campaign_shell::catalog::Layout {
    use crate::ui::campaign_shell::catalog::{layout, wide_layout};
    pick_wide(gpu, wide, wide_layout, layout)
}

fn pick_wide<L: ScaledRects>(
    gpu: &GpuContext,
    wide: bool,
    wide_layout: impl FnOnce(u32, u32) -> Option<L>,
    retail: impl FnOnce(u32, u32) -> L,
) -> L {
    let (w, h) = shell_screen_size(gpu);
    wide.then(|| wide_layout(w, h))
        .flatten()
        .unwrap_or_else(|| pick(gpu, retail))
}

pub(crate) fn load_saved_game_layout(
    gpu: &GpuContext,
    frontend: &FrontendState,
) -> saved_games::MainMenuSavedGameLayout {
    let mode = frontend
        .load_saved_game
        .as_ref()
        .map_or(SavedSeedMode::Load, |browser| browser.mode);
    load_saved_game_layout_for_mode(gpu, frontend, mode)
}

pub(crate) fn load_saved_game_layout_for_mode(
    gpu: &GpuContext,
    frontend: &FrontendState,
    mode: SavedSeedMode,
) -> saved_games::MainMenuSavedGameLayout {
    pick_wide(
        gpu,
        frontend.wide_menus,
        |w, h| saved_games::wide_main_menu_saved_game_layout(mode, w, h),
        |w, h| saved_games::main_menu_saved_game_layout(mode, w, h),
    )
}

pub(crate) fn movie_list_layout(
    gpu: &GpuContext,
    wide: bool,
) -> movies_credits_shell::MovieListLayout {
    use movies_credits_shell::{compute_movie_list_layout, compute_wide_movie_list_layout};
    pick_wide(
        gpu,
        wide,
        compute_wide_movie_list_layout,
        compute_movie_list_layout,
    )
}

pub(crate) fn mods_layout(gpu: &GpuContext, wide: bool) -> crate::ui::mods_shell::ModsLayout {
    use crate::ui::mods_shell::{compute_layout, compute_wide_layout};
    let wide = wide && options_go_wide(shell_screen_size(gpu));
    pick_wide(gpu, wide, compute_wide_layout, compute_layout)
}

fn options_go_wide((width, height): (u32, u32)) -> bool {
    use crate::ui::main_menu_dialogs::options::Category;
    use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
    LauncherOptionsLayout::wide(width as i32, height as i32, Category::LauncherMain).is_some()
}

pub(crate) fn score_layout(gpu: &GpuContext, wide: bool) -> crate::ui::score_shell::ScoreLayout {
    use crate::ui::score_shell::{compute_layout, compute_wide_layout};
    pick_wide(gpu, wide, compute_wide_layout, compute_layout)
}

pub(crate) fn launcher_options_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    options_profile: &RetailOptionsProfile,
    category: crate::ui::main_menu_dialogs::options::Category,
) -> crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout {
    use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
    let (width, height) = (
        renderer.render_width(screen) as i32,
        renderer.render_height(screen) as i32,
    );
    let layout = LauncherOptionsLayout::headquarters(width, height, category);
    let battle = crate::app::App::match_zoom_geometry(platform, &renderer.gpu, options_profile);
    layout.with_battle_frame((battle.src_width, battle.src_height))
}

pub(crate) fn art_key_screen_width(gpu: &GpuContext) -> u32 {
    if fills_window(gpu) {
        crate::ui::shell::geom::SHELL_BASE_W as u32
    } else {
        gpu.config.width
    }
}

pub(crate) fn keyboard_layout(
    gpu: &GpuContext,
    width: i32,
    height: i32,
    shell: Option<(crate::ui::shell::in_game_shell::InGameShellLayout, [i32; 2])>,
    wide: bool,
) -> crate::ui::shell::keyboard::KeyboardLayout {
    let size = (width.max(0) as u32, height.max(0) as u32);
    if wide
        && shell.is_none()
        && options_go_wide(size)
        && let Some(layout) = crate::ui::shell::keyboard::KeyboardLayout::wide(width, height)
    {
        return layout;
    }
    match (fills_window(gpu), shell) {
        (true, None) => crate::ui::shell::keyboard::KeyboardLayout::responsive(width, height),
        _ => crate::ui::shell::keyboard::KeyboardLayout::new(width, height, shell),
    }
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::window_takes_fitted_shell;

    #[test]
    fn exit_message_box_follows_fitted_menu_and_keeps_button_hits() {
        use crate::ui::shell::geom::RectPx;
        let quit = crate::ui::shell::modal::ShellBox::message(
            "Q".into(),
            "OK".into(),
            "Cancel".into(),
            String::new(),
        );
        let parts = |(w, h): (u32, u32)| {
            quit.parts(w as i32, h as i32, super::shell_scale_for_screen((w, h)))
        };
        let layout = parts((2560, 1600));
        assert_eq!(layout.dialog, RectPx::new(456, 323, 1202, 869));
        let (ok, cancel) = (layout.button(0), layout.button(1));
        assert_eq!(ok, RectPx::new(1285, 995, 336, 66));
        assert_eq!(cancel, RectPx::new(1285, 1080, 336, 67));
        assert!(ok.contains(1453, 1028) && cancel.contains(1453, 1113));
        assert!(!ok.contains(1453, 1113) && !cancel.contains(1453, 1028));
        for size in [(800, 600), (640, 480)] {
            let layout = parts(size);
            assert_eq!((layout.dialog.w, layout.dialog.h), (451, 326));
            assert!(layout.scale.is_unscaled());
        }
    }

    #[test]
    fn only_the_retail_shell_sizes_keep_the_retail_layout() {
        assert!(!window_takes_fitted_shell((800, 600)));
        assert!(!window_takes_fitted_shell((640, 480)));
        for size in [
            (1024, 768),
            (1600, 1200),
            (3440, 1440),
            (800, 601),
            (640, 600),
        ] {
            assert!(window_takes_fitted_shell(size), "{size:?}");
        }
    }
}
