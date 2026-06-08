use std::path::PathBuf;

use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::app::shell_route::ShellRoute;
use crate::app::{App, AppState};
use crate::i18n::tr;
use crate::ui::game_screen::GameScreen;
use crate::util::time::{Duration, Instant};

use super::headquarters_settings::{self as settings, Category, Language, Outcome};

pub(in crate::app) mod dialogs;
mod layout;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Home,
    Settings(Category),
    Assets,
    StartupIssue,
    Multiplayer,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Skirmish,
    Campaign,
    Continue,
    Saves,
    Settings,
    Category(Category),
    Change(settings::Action),
    Multiplayer,
    Jol,
    Lan,
    Movies,
    Quit,
    Exit,
    Back,
    Import,
    ChooseImport,
    CancelImport,
    CloseImport,
    #[cfg(windows)]
    Browse,
    #[cfg(windows)]
    Scan,
    #[cfg(windows)]
    CancelScan,
    #[cfg(windows)]
    Select(usize),
    #[cfg(windows)]
    Inspect(usize),
    #[cfg(windows)]
    AssetPage(i32),
}

#[derive(Default)]
pub(crate) struct Headquarters {
    page: Page,
    pointer: Option<[f64; 2]>,
    focus: Option<Action>,
    pressed: Option<Action>,
    last_save_scan: Option<Instant>,
    latest_save: Option<(PathBuf, String)>,
    issue_candidate: Option<usize>,
    asset_offset: usize,
    settings_error: Option<String>,
}

impl Headquarters {
    pub(crate) fn reset_home(&mut self) {
        self.show(Page::Home);
    }

    fn show(&mut self, page: Page) {
        self.page = page;
        self.focus = None;
        self.pressed = None;
        self.issue_candidate = None;
        self.asset_offset = 0;
        self.settings_error = None;
        if page == Page::Home {
            self.last_save_scan = None;
        }
    }
}

fn is_startup_setup(state: &AppState) -> bool {
    #[cfg(windows)]
    {
        state.frontend.main_menu_shell_error.is_some()
            && state.frontend.startup_files.problem.is_none()
            && state.frontend.game_data_setup.needs_setup()
    }
    #[cfg(not(windows))]
    {
        let _ = state;
        false
    }
}

fn page(state: &AppState) -> Page {
    match state.frontend.headquarters.page {
        Page::Home if is_startup_setup(state) => Page::Assets,
        Page::Home if state.frontend.main_menu_shell_error.is_some() => Page::StartupIssue,
        page => page,
    }
}

pub(crate) fn is_visible(state: &AppState) -> bool {
    let frontend = &state.frontend;
    frontend.screen == GameScreen::MainMenu
        && frontend.shell_route == ShellRoute::MainMenu
        && frontend.keyboard_dialog.is_none()
        && frontend.fullscreen_movie.is_none()
        && frontend.credits_roll.is_none()
        && frontend.shell_exit.is_none()
        && !App::native_launcher_options_active(frontend)
}

fn refresh_latest_save(state: &mut AppState) {
    let hq = &mut state.frontend.headquarters;
    let now = Instant::now();
    if hq
        .last_save_scan
        .is_some_and(|last| now.duration_since(last) < Duration::from_secs(3))
    {
        return;
    }
    hq.last_save_scan = Some(now);
    hq.latest_save = state
        .persistence
        .repository
        .browser_entries()
        .into_iter()
        .filter(|(entry, _)| entry.header.is_compatible())
        .max_by_key(|(_, modified)| *modified)
        .map(|(entry, _)| (entry.path, entry.header.description));
}

pub(crate) fn render(
    state: &mut AppState,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) {
    super::status_screen::apply_import_events(&mut state.frontend.asset_import);
    let current = page(state);
    if current == Page::Home {
        refresh_latest_save(state);
    }
    let projection = layout::project(state, current);
    layout::draw(state, &projection, encoder, view);
    state.frontend.status_screen_drawn = true;
}

pub(crate) fn render_overlay(
    state: &mut AppState,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) {
    let Some(parts) = dialogs::sync(state) else {
        return;
    };
    let renderer = &state.renderer;
    let Some(art) = &renderer.headquarters_art else {
        return;
    };
    let bounds = crate::ui::shell::geom::RectPx::new(
        0,
        0,
        renderer.gpu.config.width as i32,
        renderer.gpu.config.height as i32,
    );
    let draws = dialogs::draws(state, art, &parts, bounds);
    super::shell_pass::encode_sprite_overlay(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (view, &renderer.depth_view),
        "Headquarters modal",
        &draws,
    );
}

pub(crate) fn handle_event(
    state: &mut AppState,
    event: &WindowEvent,
    event_loop: &ActiveEventLoop,
) -> bool {
    if !is_visible(state) || state.frontend.shell_message_box.is_some() {
        return false;
    }
    let current = page(state);
    match event {
        WindowEvent::CursorMoved { position, .. } => {
            state.frontend.headquarters.pointer = Some([position.x, position.y]);
            state.platform.window.request_redraw();
            false
        }
        WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false) => {
            state.frontend.headquarters.pointer = None;
            state.frontend.headquarters.pressed = None;
            state.platform.window.request_redraw();
            false
        }
        WindowEvent::Focused(true) => {
            state.frontend.headquarters.last_save_scan = None;
            false
        }
        WindowEvent::MouseInput {
            state: edge,
            button: MouseButton::Left,
            ..
        } => {
            let projection = layout::project(state, current);
            let hq = &mut state.frontend.headquarters;
            let hovered = hq.pointer.and_then(|point| projection.hit(point));
            if *edge == ElementState::Pressed {
                hq.pressed = hovered;
                hq.focus = None;
            } else if let Some(action) = hq
                .pressed
                .take()
                .filter(|pressed| Some(*pressed) == hovered)
            {
                activate(state, event_loop, current, action);
            }
            state.platform.window.request_redraw();
            true
        }
        #[cfg(windows)]
        WindowEvent::MouseWheel { delta, .. } if current == Page::Assets => {
            let step = match delta {
                MouseScrollDelta::LineDelta(_, y) => *y,
                MouseScrollDelta::PixelDelta(value) => value.y as f32,
            };
            if step != 0.0 {
                activate(
                    state,
                    event_loop,
                    current,
                    Action::AssetPage(if step < 0.0 { 1 } else { -1 }),
                );
            }
            true
        }
        WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
            let projection = layout::project(state, current);
            let hq = &mut state.frontend.headquarters;
            match event.physical_key {
                PhysicalKey::Code(KeyCode::Tab | KeyCode::ArrowDown | KeyCode::ArrowRight) => {
                    let reverse = event.physical_key == PhysicalKey::Code(KeyCode::Tab)
                        && state.platform.live_modifiers.shift_key();
                    hq.focus = projection.focus(hq.focus, reverse);
                }
                PhysicalKey::Code(KeyCode::ArrowUp | KeyCode::ArrowLeft) => {
                    hq.focus = projection.focus(hq.focus, true);
                }
                PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space) => {
                    if !event.repeat
                        && let Some(action) = hq
                            .focus
                            .filter(|action| projection.enabled(*action))
                            .or_else(|| projection.default_action())
                    {
                        activate(state, event_loop, current, action);
                    }
                }
                PhysicalKey::Code(KeyCode::Escape) => {
                    if !event.repeat {
                        let action = if current == Page::Home
                            || (current == Page::StartupIssue && !state.frontend.asset_import.is_open())
                        {
                            Action::Quit
                        } else {
                            Action::Back
                        };
                        activate(state, event_loop, current, action);
                    }
                }
                _ => return true,
            }
            state.platform.window.request_redraw();
            true
        }
        _ => false,
    }
}

fn activate(state: &mut AppState, event_loop: &ActiveEventLoop, current: Page, action: Action) {
    match action {
        Action::Skirmish => App::open_skirmish_setup(
            &state.platform.window,
            &state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &mut state.process_assets,
            &state.persistence.options_profile,
        ),
        Action::Campaign => App::open_campaign_page(
            &mut state.frontend,
            &state.persistence.options_profile,
            &mut state.process_assets,
        ),
        Action::Continue => {
            if let Some((path, _)) = &state.frontend.headquarters.latest_save {
                crate::app::persistence::commands::request_saved_game_load(
                    &state.platform,
                    &mut state.persistence,
                    path.clone(),
                );
            }
        }
        Action::Saves => App::open_load_saved_game_page(state),
        Action::Multiplayer => state.frontend.headquarters.show(Page::Multiplayer),
        Action::Jol => open_multiplayer(state, false),
        Action::Lan => open_multiplayer(state, true),
        Action::Movies => App::open_movies_credits_page(&mut state.frontend),
        Action::Settings => state
            .frontend
            .headquarters
            .show(Page::Settings(Category::Display)),
        Action::Category(category) => {
            let headquarters = &mut state.frontend.headquarters;
            let focus = headquarters.focus.filter(|focused| *focused == action);
            headquarters.show(Page::Settings(category));
            headquarters.focus = focus;
        }
        Action::Change(change) => {
            state.frontend.headquarters.settings_error = None;
            match settings::apply(state, change) {
                Ok(Outcome::Continue) => {}
                Ok(Outcome::OpenAssets) => {
                    #[cfg(windows)]
                    {
                        state.frontend.headquarters.show(Page::Assets);
                        if is_startup_setup(state) {
                            crate::app::game_data_setup::rescan(state);
                        } else {
                            crate::app::game_data_setup::open_management(state);
                        }
                    }
                    #[cfg(target_os = "android")]
                    {
                        state.frontend.headquarters.show(Page::Assets);
                        state.frontend.asset_import.open();
                    }
                }
                Ok(Outcome::OpenAdvanced) => {
                    App::open_launcher_options_dialog(
                        &state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        &state.audio,
                        &state.persistence.options_profile,
                    );
                }
                Ok(Outcome::OpenHotkeys) => {
                    use crate::ui::shell::keyboard::KeyboardParent;
                    crate::app::input::keyboard::open(
                        &mut state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &mut state.persistence,
                        KeyboardParent::Launcher,
                    );
                }
                Err(error) => state.frontend.headquarters.settings_error = Some(error),
            }
        }
        Action::Quit => state.frontend.headquarters.show(Page::Quit),
        Action::Exit => App::close_game(state, event_loop),
        Action::Import => state.frontend.asset_import.open(),
        Action::ChooseImport => {
            if !crate::ui::asset_import::choose_folder() {
                state.frontend.asset_import.fail(tr("JIM:NoFolderPicker"));
            }
        }
        Action::CancelImport => cancel_import(state),
        Action::CloseImport => finish_import(state),
        Action::Back => {
            let import = &state.frontend.asset_import;
            if matches!(current, Page::Assets | Page::StartupIssue) && import.is_open() {
                if import.step() == &crate::ui::asset_import::ImportStep::Done {
                    finish_import(state);
                } else {
                    cancel_import(state);
                }
                return;
            }
            if current == Page::Assets {
                let hq = &mut state.frontend.headquarters;
                if hq.issue_candidate.take().is_some() {
                    hq.asset_offset = 0;
                    hq.focus = None;
                    return;
                }
                #[cfg(windows)]
                if state.frontend.game_data_setup.dismiss_inspection_report() {
                    state.frontend.headquarters.asset_offset = 0;
                    state.frontend.headquarters.focus = None;
                    return;
                }
                #[cfg(windows)]
                if state.frontend.game_data_setup.show_panel() {
                    crate::app::game_data_setup::close_management(state);
                }
                if is_startup_setup(state) && state.frontend.headquarters.page == Page::Home {
                    state.frontend.headquarters.show(Page::Quit);
                } else {
                    state
                        .frontend
                        .headquarters
                        .show(Page::Settings(Category::Assets));
                }
            } else {
                state.frontend.headquarters.show(Page::Home);
            }
        }
        #[cfg(windows)]
        Action::Browse => crate::app::game_data_setup::choose(state),
        #[cfg(windows)]
        Action::Scan => {
            state.frontend.headquarters.asset_offset = 0;
            state.frontend.headquarters.issue_candidate = None;
            crate::app::game_data_setup::rescan(state);
        }
        #[cfg(windows)]
        Action::CancelScan => crate::app::game_data_setup::cancel_scan(state),
        #[cfg(windows)]
        Action::Select(index) => crate::app::game_data_setup::select_candidate(state, index),
        #[cfg(windows)]
        Action::Inspect(index) => {
            state.frontend.headquarters.issue_candidate = Some(index);
            state.frontend.headquarters.asset_offset = 0;
            state.frontend.headquarters.focus = Some(Action::Back);
        }
        #[cfg(windows)]
        Action::AssetPage(step) => {
            let limit = layout::asset_item_count(state).saturating_sub(layout::ASSET_ROWS);
            let hq = &mut state.frontend.headquarters;
            hq.asset_offset = hq
                .asset_offset
                .saturating_add_signed(step as isize)
                .min(limit);
        }
    }
}

fn cancel_import(state: &mut AppState) {
    state.frontend.asset_import.press_right();
    if crate::util::folder_picker::cancel_import() {
        state.frontend.asset_import.cancel_copy();
    }
}

fn finish_import(state: &mut AppState) {
    state.frontend.asset_import.close();
    #[cfg(target_os = "android")]
    crate::android::request_import_reload();
}

pub(crate) fn open_multiplayer(state: &mut AppState, lan: bool) {
    state.frontend.headquarters.show(Page::Multiplayer);
    App::open_jol_lobby(state, lan);
}

fn title(key: &str) -> String {
    tr(&format!("JIM:Hq{key}"))
}

#[cfg(windows)]
pub(crate) enum CaptureAction {
    Skirmish,
    Campaign,
    Settings,
    Multiplayer,
    Lan,
    SelectAsset(usize),
    Saves,
    Movies,
    ToggleVsync,
    LanguageKorean,
}

#[cfg(windows)]
pub(crate) fn capture_activate(
    state: &mut AppState,
    event_loop: &ActiveEventLoop,
    action: CaptureAction,
) -> anyhow::Result<()> {
    anyhow::ensure!(is_visible(state), "headquarters is not active");
    let current = page(state);
    let action = match action {
        CaptureAction::Skirmish => Action::Skirmish,
        CaptureAction::Campaign => Action::Campaign,
        CaptureAction::Settings => Action::Settings,
        CaptureAction::Multiplayer => Action::Multiplayer,
        CaptureAction::Lan => Action::Lan,
        CaptureAction::SelectAsset(index) => Action::Select(index),
        CaptureAction::Saves => Action::Saves,
        CaptureAction::Movies => Action::Movies,
        CaptureAction::ToggleVsync => {
            Action::Change(settings::Action::Toggle(settings::Toggle::VSync))
        }
        CaptureAction::LanguageKorean => {
            Action::Change(settings::Action::SetLanguage(Language::Korean))
        }
    };
    anyhow::ensure!(
        layout::project(state, current).enabled(action),
        "headquarters action {action:?} is not available"
    );
    activate(state, event_loop, current, action);
    Ok(())
}

#[cfg(windows)]
pub(crate) fn capture_page(state: &AppState) -> Option<&'static str> {
    is_visible(state).then(|| match page(state) {
        Page::Home => "home",
        Page::Settings(_) => "settings",
        Page::Assets => "assets",
        Page::StartupIssue => "startup-issue",
        Page::Multiplayer => "multiplayer",
        Page::Quit => "quit",
    })
}
