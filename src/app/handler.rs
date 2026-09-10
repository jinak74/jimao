use super::audio_runtime::AppAudioRuntime;
use super::diagnostics::state::DiagnosticsState;
use super::frame::{FramePass, FrameRenderOutcome};
use super::frontend::menu_page_render::FamilyPage;
use super::frontend::state::FrontendState;
use super::input::dispatch;
use super::input::hotkeys::HotkeyCommand;
use super::input::precedence::{InputLayer, ModalPage, ScreenPage};
use super::input::state::MatchInputState;
use super::match_runtime::state::MatchState;
use super::persistence::PersistenceState;
use super::persistence::options_profile::RetailOptionsProfile;
use super::presentation::state::MatchPresentationState;
use super::process_assets::ProcessAssets;
use super::renderer_state::RendererState;
use super::{
    ActiveEventLoop, App, AppState, ApplicationHandler, ControlFlow, GameScreen, GpuContext,
    Instant, KeyCode, KeyEventExtModifierSupplement, MouseButton, MouseScrollDelta, PhysicalKey,
    PhysicalSize, PlatformState, SfxPlayer, WindowEvent, WindowId,
};
use crate::ui::pause_menu::InGameMenuState;
use winit::event::{ElementState, KeyEvent};

#[derive(Clone, Copy)]
enum Input<'a> {
    Key(&'a KeyEvent),

    Move,
    Button(MouseButton, ElementState),

    Wheel(f32),
}

fn release_held_key(input: &mut MatchInputState, event: &KeyEvent) {
    if !event.state.is_pressed()
        && let PhysicalKey::Code(code) = event.physical_key
    {
        input.keys_held.remove(&code);
    }
}

fn capture_render_continues(deadline: &mut Option<Instant>, outcome: FrameRenderOutcome) -> bool {
    if outcome == FrameRenderOutcome::Deferred {
        *deadline = None;
        true
    } else {
        false
    }
}

impl App {

    fn capture_render_wait_until(
        &self,
        now: Instant,
        service_wake: Option<Instant>,
    ) -> Option<Instant> {
        self.capture_render_not_before
            .filter(|deadline| now < *deadline)
            .map(|deadline| service_wake.map_or(deadline, |service| deadline.min(service)))
    }

    pub(crate) fn handle_main_menu_dialog_key(
        state: &mut AppState,
        code: KeyCode,
        pressed: bool,
        repeat: bool,
    ) -> bool {
        if !state.frontend.main_menu_dialog_open() {
            return false;
        }
        let is_escape = code == KeyCode::Escape && pressed && !repeat;

        if repeat
            && state
                .frontend
                .shell_message_box
                .as_ref()
                .is_some_and(|message_box| message_box.keeps_page())
        {
            return true;
        }
        if is_escape
            && Self::close_shell_menu_list(
                &mut state.platform,
                &mut state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &mut state.audio,
                &mut state.persistence,
            )
        {
            return true;
        }
        if state.frontend.shell_message_box.is_some() {

            if pressed
                && let Some(key) = crate::ui::shell::controller::gui_key(code, false)

                && (key != jimao_gui::Key::Enter || !state.platform.live_modifiers.alt_key())
            {
                Self::route_shell_message_box_key(state, key);
            }
        }

        true
    }

    pub(crate) fn release_in_game_pointer_state(match_state: &mut MatchState) {
        match_state.input.tactical_mouse.reset_on_focus_loss();
        match_state.input.selection_state.cancel_drag();

        match_state.input.last_selection_click = None;

        match_state.input.formation_line.cancel();
        match_state.input.cancel_minimap_press();

        match_state.input.touch_mapper.reset();
        crate::app::input::chrome_input::cancel(&mut match_state.match_presentation);
        let presentation = &mut match_state.match_presentation;
        presentation.dialog_ui.gui_mut().cancel_pointer();
        presentation.diplomacy_page = Default::default();
        if let Some(page) = presentation.options_page.as_mut() {
            page.dialog.shell_cancel_pointer_gesture();
        }
        if let Some(dialog) = presentation.sound_dialog.as_mut() {
            dialog.ui.gui_mut().cancel_pointer();
        }
        if let Some(browser) = match_state.match_presentation.saved_game_browser.as_mut() {
            browser.reset_interaction();
        }
    }

    fn resize_surface_for_window_size(
        platform: &PlatformState,
        renderer: &mut RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        size: PhysicalSize<u32>,
    ) {
        renderer.gpu.resize(size.width, size.height);
        renderer.depth_view = renderer.gpu.create_depth_texture();
        renderer.shell_surface_presenter.resize(&renderer.gpu);

        Self::invalidate_main_menu_movie_if_base_changed(&renderer.gpu, frontend);
        Self::sync_zoom_pass(platform, renderer, &persistence.options_profile);
        crate::app::presentation::sidebar_render::refresh_sidebar_projection(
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

    pub(crate) fn sync_zoom_pass(
        platform: &PlatformState,
        renderer: &mut RendererState,
        profile: &RetailOptionsProfile,
    ) {
        let (width, height) = (renderer.gpu.config.width, renderer.gpu.config.height);
        let geometry = Self::match_zoom_geometry(platform, &renderer.gpu, profile);
        if geometry.is_whole_window(width, height) {
            renderer.upscale_pass = None;
        } else if let Some(pass) = renderer.upscale_pass.as_mut() {
            pass.set_geometry(&renderer.gpu, geometry);
        } else {
            renderer.upscale_pass = Some(crate::render::upscale_pass::UpscalePass::new(
                &renderer.gpu,
                geometry,
            ));
        }
    }

    pub(crate) fn sync_present_mode(
        platform: &PlatformState,
        gpu: &mut GpuContext,
        profile: &RetailOptionsProfile,
    ) {
        let force_capture_vsync =
            platform.capture_client_size.is_some() && !platform.capture_uses_player_options;
        let vsync = profile.vsync || force_capture_vsync;
        gpu.set_vsync(vsync);
    }

    pub(crate) fn match_zoom_geometry(
        platform: &PlatformState,
        gpu: &GpuContext,
        profile: &RetailOptionsProfile,
    ) -> crate::ui::main_menu_dialogs::options::ZoomGeometry {
        use crate::ui::main_menu_dialogs::options::{FrameShape, ZoomGeometry};
        let (width, height) = (gpu.config.width, gpu.config.height);

        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        let original_shape = profile.original_shape && !crate::app::mobile_hud::active();
        #[cfg(not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )))]
        let original_shape = profile.original_shape;
        let (percent, shape) = if platform.capture_client_size.is_some() {
            let zoom = platform.capture_presentation.zoom;
            (zoom.percent(width, height), FrameShape::Window)
        } else if original_shape {
            (profile.zoom.percent(width, height), FrameShape::Original)
        } else {
            (profile.zoom.percent(width, height), FrameShape::Window)
        };
        ZoomGeometry::new(width, height, percent, shape)
    }

    pub(crate) fn set_full_screen(
        platform: &mut PlatformState,
        profile: &RetailOptionsProfile,
        full_screen: bool,
    ) {
        if !full_screen {

            Self::restore_launch_window(platform);
            return;
        }
        let window = platform.window.clone();
        let displays = crate::app::display_target::current_displays(&window);
        let target = profile.display.clone();
        crate::app::display_target::center_windowed(&window, &displays, &target);
        window.set_fullscreen(Some(crate::app::display_target::fullscreen_for(
            &displays, &target,
        )));
    }

    pub(crate) fn restore_launch_window(platform: &mut PlatformState) {
        if platform.capture_client_size.is_none() {
            platform.launch_window_owed = true;
            platform.window.set_fullscreen(None);
        }
    }

    fn follow_window_full_screen(
        platform: &mut PlatformState,
        frontend: &mut FrontendState,
        presentation: &mut MatchPresentationState,
        profile: &mut RetailOptionsProfile,
    ) {
        if platform.capture_client_size.is_some() {
            return;
        }
        let full_screen = platform.window.fullscreen().is_some();
        #[cfg(target_os = "macos")]
        if !full_screen {
            show_menu_bar_and_dock_after_full_screen();
        }
        if full_screen {
            platform.recenter_windowed = false;
        } else {
            let leaving_full_screen = profile.full_screen;

            if leaving_full_screen || platform.recenter_windowed {
                let displays = crate::app::display_target::current_displays(&platform.window);
                let on_choice = crate::app::display_target::window_is_on(
                    &platform.window,
                    &displays,
                    &profile.display,
                );
                if !on_choice {
                    crate::app::display_target::center_windowed(
                        &platform.window,
                        &displays,
                        &profile.display,
                    );
                }
                platform.recenter_windowed = !on_choice;
            }
            if std::mem::take(&mut platform.launch_window_owed) {
                let displays = crate::app::display_target::current_displays(&platform.window);
                let size = platform.launch_window_size;
                crate::app::display_target::restore_launch_placement(
                    &platform.window,
                    &displays,
                    &profile.display,
                    winit::dpi::LogicalSize::new(size.width, size.height),
                );
            }
        }
        let changed = profile.full_screen != full_screen;
        profile.full_screen = full_screen;
        if let Some(dialog) = frontend.options_dialog.as_mut() {
            dialog.sync_full_screen(full_screen);
        }
        if let Some(page) = presentation.options_page.as_mut() {
            page.dialog.sync_full_screen(full_screen);
        }
        Self::shell_menu_follow_full_screen(
            platform,
            &mut frontend.shell_message_box,
            profile,
            full_screen,
            changed,
        );
    }

    pub(super) fn follow_window_size(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
    ) {
        if platform.capture_client_size.is_some() {
            return;
        }
        let size = platform.window.inner_size();
        let config = &renderer.gpu.config;
        if size.width == 0
            || size.height == 0
            || (size.width, size.height) == (config.width, config.height)
        {
            return;
        }
        log::warn!(
            "Window is {}x{} but its surface is {}x{}; fitting the surface to the window",
            size.width,
            size.height,
            config.width,
            config.height
        );
        Self::resize_surface_for_window_size(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            size,
        );
        crate::app::input::cursor::apply_cursor_confinement(platform);
    }

    fn screen_pointer(
        state: &mut AppState,
        screen: ScreenPage,
        edge: Option<(MouseButton, winit::event::ElementState)>,
    ) {
        let down = edge.map(|(_, edge)| edge.is_pressed());
        let left = edge.is_none_or(|(button, _)| button == MouseButton::Left);
        let skirmish = |state: &mut AppState| match down {
            None => Self::handle_skirmish_shell_mouse_move(state),
            Some(true) => Self::handle_skirmish_shell_mouse_down(state),
            Some(false) => Self::handle_skirmish_shell_mouse_up(state),
        };
        match screen {

            ScreenPage::CreditsRoll if down.is_some() => Self::credits_roll_input(
                &mut state.frontend.credits_roll,
                crate::app::frontend::credits_roll::CreditsInput::Other,
            ),
            ScreenPage::MovieList if left => {
                let step = Self::handle_movie_list_mouse(
                    &state.renderer.gpu,
                    &mut state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    state.persistence.options_profile.wide_main_menu,
                    down,
                );
                if let Some(step) = step {
                    Self::apply_step(state, step);
                }
            }
            ScreenPage::Mods if left => Self::handle_mods_mouse(state, down),
            ScreenPage::Campaign if left => match down {
                None => Self::handle_campaign_mouse_move(
                    &state.renderer.gpu,
                    &mut state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                ),
                Some(true) => Self::handle_campaign_mouse_down(
                    &state.renderer.gpu,
                    &mut state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                ),
                Some(false) => Self::handle_campaign_mouse_up(state),
            },
            ScreenPage::LoadSavedGame if left => match down {
                None => Self::handle_load_saved_game_mouse_move(state),
                Some(pressed) => Self::handle_load_saved_game_mouse(state, pressed),
            },
            ScreenPage::LauncherOptions if left => Self::handle_launcher_options_mouse(state, down),

            _ if down.is_some() && state.frontend.main_menu_dialog_open() => {
                if screen == ScreenPage::MainMenu
                    && state.frontend.shell_message_box.is_some()
                    && left
                {
                    Self::handle_shell_message_box_mouse(state, down == Some(true));
                }
            }
            ScreenPage::CampaignScore if left => Self::handle_campaign_score_mouse(state, down),
            ScreenPage::Score if left => Self::handle_score_shell_mouse(state, down),
            ScreenPage::Skirmish if left => skirmish(state),
            ScreenPage::MoviesAndCredits if left => {
                Self::handle_family_page_mouse(state, FamilyPage::MoviesAndCredits, down);
            }

            ScreenPage::MainMenu
                if down.is_none() && state.frontend.shell_message_box.is_some() =>
            {
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                crate::app::updater::notes::cursor_moved(
                    &state.renderer.gpu,
                    &mut state.frontend,
                    &state.match_state.input,
                );
            }
            ScreenPage::InGameShell(_) | ScreenPage::Battlefield => match edge {
                None => dispatch::handle_cursor_moved_in_game(state),
                Some((button, edge)) => dispatch::handle_mouse_input(state, button, edge),
            },
            _ => {}
        }
    }

    fn route_input(state: &mut AppState, input: Input) {
        Self::route_to_layer(state, input);
        if !matches!(input, Input::Move) || state.frontend.screen != GameScreen::InGame {
            state.platform.window.request_redraw();
        }
    }

    fn route_to_layer(state: &mut AppState, input: Input) {
        use crate::app::frontend::preview_zoom;
        use crate::app::input::tooltips;
        let layer = crate::app::input::precedence::input_layer(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.persistence,
        );

        match (layer, input) {
            (InputLayer::HouseOutcomeWait, Input::Key(event)) => {
                return release_held_key(&mut state.match_state.input, event);
            }
            (InputLayer::HouseOutcomeWait, Input::Button(_, edge)) => {
                if !edge.is_pressed() {
                    Self::release_in_game_pointer_state(&mut state.match_state);
                }
                return;
            }
            (InputLayer::HouseOutcomeWait, _) => return,
            (InputLayer::Page(ModalPage::NetworkFailure), input) => {
                use crate::app::match_runtime::network_failure;
                match input {
                    Input::Key(event) => network_failure::key(
                        &state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                        event,
                    ),
                    Input::Move => network_failure::cursor_moved(
                        &state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                    ),
                    Input::Button(button, edge) => network_failure::mouse(
                        &state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                        button,
                        edge.is_pressed(),
                    ),
                    Input::Wheel(_) => {}
                }
                return;
            }
            _ => {}
        }
        let zoom_page = matches!(
            layer,
            InputLayer::Screen(ScreenPage::Skirmish)
        );
        match input {
            Input::Key(event)
                if Self::window_key(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &mut state.process_assets,
                    &state.persistence,
                    event,
                ) =>
            {
                return;
            }

            Input::Move
                if zoom_page
                    && preview_zoom::pointer(
                        &state.platform.window,
                        &mut state.frontend,
                        &state.match_state.input,
                        None,
                    ) =>
            {
                return;
            }

            Input::Move => tooltips::on_mouse_move(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &state.persistence,
            ),
            Input::Button(..) => tooltips::on_button_event(&state.diag, &mut state.match_state),
            Input::Key(_) | Input::Wheel(_) => {}
        }
        let screen = match layer {
            InputLayer::Screen(screen) => screen,

            InputLayer::Page(ModalPage::NetworkWait) => {
                return;
            }
            InputLayer::Page(ModalPage::Keyboard) => {
                use crate::app::input::keyboard;
                match input {
                    Input::Key(event) => keyboard::key(state, event),
                    Input::Move => keyboard::cursor_moved(state),
                    Input::Button(button, edge) => {
                        keyboard::mouse(state, button, edge.is_pressed())
                    }
                    Input::Wheel(lines) => keyboard::wheel(state, lines),
                }
                return;
            }

            InputLayer::Page(ModalPage::ShellMessageBox) => {
                match input {
                    Input::Key(event) => {
                        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                        if crate::app::jol_gui::chat_key(state, event) {
                            return;
                        }
                        if let PhysicalKey::Code(code) = event.physical_key {
                            Self::raise_shell_message_box(&mut state.frontend);
                            Self::handle_main_menu_dialog_key(
                                state,
                                code,
                                event.state.is_pressed(),
                                event.repeat,
                            );
                        }
                    }
                    Input::Move => {
                        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                        crate::app::updater::notes::cursor_moved(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            &state.match_state.input,
                        );
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        super::shell_mod_import::cursor_moved(
                            &state.renderer,
                            &mut state.frontend,
                            &state.match_state.input,
                        );
                        Self::shell_menu_pointer(
                            &mut state.platform,
                            &mut state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &mut state.process_assets,
                            &mut state.audio,
                            &mut state.persistence,
                            None,
                        );
                    }
                    Input::Button(MouseButton::Left, edge) => {
                        Self::raise_shell_message_box(&mut state.frontend);

                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        if super::shell_mod_import::pointer_button(
                            &state.renderer,
                            &mut state.frontend,
                            edge.is_pressed(),
                        ) {
                            return;
                        }
                        Self::handle_shell_message_box_mouse(state, edge.is_pressed());
                    }
                    Input::Button(..) => {}
                    Input::Wheel(_lines) => {
                        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                        crate::app::updater::notes::wheel(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            _lines,
                        );
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        super::shell_mod_import::wheel(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.frontend,
                            _lines,
                        );
                    }
                }
                return;
            }

            InputLayer::ShellTransition
            | InputLayer::HouseOutcomeWait
            | InputLayer::Page(ModalPage::NetworkFailure | ModalPage::ShellError) => return,
        };
        match input {
            Input::Key(event) => Self::screen_key(state, screen, event),
            Input::Move => Self::screen_pointer(state, screen, None),
            Input::Button(_, edge)
                if zoom_page
                    && preview_zoom::pointer(
                        &state.platform.window,
                        &mut state.frontend,
                        &state.match_state.input,
                        Some(edge.is_pressed()),
                    ) => {}
            Input::Button(button, edge) => {
                Self::screen_pointer(state, screen, Some((button, edge)))
            }
            Input::Wheel(lines) => Self::screen_wheel(state, screen, lines),
        }
    }

    fn window_key(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
        persistence: &PersistenceState,
        event: &KeyEvent,
    ) -> bool {

        if !event.state.is_pressed()
            && frontend.screen == GameScreen::InGame
            && let PhysicalKey::Code(code) = event.physical_key
            && match_state.input.planning.owns_key(code)
        {
            crate::app::input::planning_mode::key_edge(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                persistence,
                crate::app::input::hotkeys::HotkeyResolution::Unhandled,
                code,
                event.state,
                event.repeat,
            );
            match_state.input.keys_held.remove(&code);
            return true;
        }

        let modifiers = platform.live_modifiers;
        let fixed = match event.physical_key {
            PhysicalKey::Code(KeyCode::ScrollLock) => Some(HotkeyCommand::LockCursor),
            PhysicalKey::Code(KeyCode::KeyF)
                if cfg!(target_os = "macos")
                    && modifiers.control_key()
                    && modifiers.super_key()
                    && !modifiers.alt_key() =>
            {
                Some(HotkeyCommand::FullScreen)
            }
            _ => None,
        };
        let capturing = frontend
            .keyboard_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.capture_focused());
        let window_command = fixed.or_else(|| {
            if capturing {
                return None;
            }
            let unmodified = event.key_without_modifiers();
            let logical = crate::app::input::hotkeys::binding_logical_key(
                &event.logical_key,
                &unmodified,
                event.location,
            );
            match_state
                .input
                .hotkey_bindings
                .window_command(logical, event.location, modifiers)
        });

        let Some(command) = window_command.filter(|command| {
            *command != HotkeyCommand::FullScreen || platform.capture_client_size.is_none()
        }) else {
            return false;
        };
        if event.state.is_pressed() && !event.repeat {
            dispatch::run_window_command(
                platform,
                &mut renderer.performance_overlay,
                frontend,
                match_state,
                process_assets,
                &persistence.options_profile,
                command,
            );
        }
        true
    }

    fn screen_key(state: &mut AppState, screen: ScreenPage, event: &KeyEvent) {
        let pressed = event.state.is_pressed();
        let fresh_press = pressed && !event.repeat;
        let zoom_page = screen == ScreenPage::Skirmish;
        if zoom_page
            && crate::app::frontend::preview_zoom::key(
                &state.platform.window,
                &mut state.frontend,
                event,
            )
        {
            return;
        }
        if fresh_press
            && event.physical_key == PhysicalKey::Code(KeyCode::Escape)
            && state.frontend.shell_message_box.is_none()
        {
            match screen {
                ScreenPage::Campaign => Self::commit_campaign_back(
                    &mut state.frontend, &state.persistence.repository,
                ),
                ScreenPage::Skirmish
                    if state.frontend.skirmish_shell_state.choose_map_modal.is_none()
                        && state.frontend.skirmish_shell_state.random_map_setup_modal.is_none()
                        && Self::skirmish_leaves_escape(&state.frontend.skirmish_shell_state) =>
                {
                    Self::commit_skirmish_back(&mut state.frontend, &state.persistence.repository);
                }
                ScreenPage::LoadSavedGame
                    if Self::load_saved_game_leaves_escape(state.frontend.load_saved_game.as_ref()) =>
                {
                    Self::commit_load_saved_game_back(&mut state.frontend, &state.persistence.repository);
                }
                ScreenPage::MoviesAndCredits => Self::return_to_headquarters(&mut state.frontend),
                ScreenPage::MovieList => Self::open_movies_credits_page(&mut state.frontend),
                ScreenPage::Mods => Self::close_mods_page(&mut state.frontend),
                _ => {}
            }
            if matches!(
                screen,
                ScreenPage::Campaign
                    | ScreenPage::LoadSavedGame
                    | ScreenPage::Skirmish
                    | ScreenPage::MoviesAndCredits
                    | ScreenPage::MovieList
                    | ScreenPage::Mods
            ) && crate::app::input::precedence::route_page(&state.frontend) != screen
            {
                state.platform.window.request_redraw();
                return;
            }
        }
        #[cfg(target_os = "android")]
        if screen == ScreenPage::Mods && state.frontend.mods.name_dialog.is_some() {
            crate::app::App::name_dialog_key(state, event);
            return;
        }
        match screen {
            ScreenPage::Campaign => {
                if pressed
                    && let PhysicalKey::Code(code) = event.physical_key
                    && let Some(key) = crate::ui::shell::controller::gui_key(
                        code,
                        state.platform.live_modifiers.shift_key(),
                    )
                    && (key != jimao_gui::Key::Enter || fresh_press)
                {
                    Self::campaign_key(state, key);
                    state.platform.window.request_redraw();
                }
                return;
            }

            _ if zoom_page
                && Self::choose_map_search_key(
                    &state.platform,
                    &state.renderer,
                    &mut state.frontend,
                    &state.match_state,
                    &state.persistence,
                    event,
                ) =>
            {
                return;
            }
            _ => {}
        }
        if screen == ScreenPage::Skirmish {

            let shell = &state.frontend.skirmish_shell_state;
            let game_options = shell.game_options.is_some();
            let browser_key: Option<fn(&mut AppState, Option<KeyCode>, Option<&str>)> =
                if shell.saved_seed_browser.is_some() {
                    Some(|state, code, text| {
                        Self::handle_saved_seed_browser_key(
                            state.platform.game_config.as_ref(),
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &mut state.process_assets,
                            &mut state.audio.sfx_player,
                            code,
                            text,
                        )
                    })
                } else if shell.setups_browser.is_some() {
                    Some(|state, code, text| {
                        Self::handle_skirmish_setups_key(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.frontend,
                            &state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                            code,
                            text,
                        )
                    })
                } else {
                    None
                };
            if let Some(browser_key) = browser_key {
                if pressed {
                    let code = match event.physical_key {
                        PhysicalKey::Code(code) => Some(code),
                        _ => None,
                    };
                    browser_key(state, code, event.text.as_deref());
                }
                return;
            }

            if game_options {
                let key = match event.physical_key {
                    PhysicalKey::Code(KeyCode::Escape) => Some(jimao_gui::Key::Escape),
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => {
                        Some(jimao_gui::Key::Enter)
                    }
                    _ => None,
                };
                if let Some(key) = key.filter(|_| fresh_press) {
                    Self::skirmish_game_options_key(
                        &state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.process_assets,
                        &mut state.persistence.options_profile,
                        key,
                    );
                }
                return;
            }
        }
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };

        let is_escape = code == KeyCode::Escape && fresh_press;
        let enter_or_escape = matches!(
            code,
            KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter
        );
        let in_game = state.frontend.screen == GameScreen::InGame;
        let paused_at_event = in_game && state.match_state.paused();
        let locally_paused_at_event = in_game && state.match_state.local_paused();
        let modifiers = state.platform.live_modifiers;

        if in_game
            && code == KeyCode::Pause
            && !(modifiers.shift_key()
                || modifiers.control_key()
                || modifiers.alt_key()
                || modifiers.super_key())
            && crate::app::input::pause_menu::multiplayer_control(&state.match_state).is_some()
        {
            if fresh_press {
                crate::app::input::pause_menu::toggle_multiplayer_pause(
                    &state.platform.window,
                    &mut state.match_state,
                );
            }
            return;
        }
        match screen {
            ScreenPage::FullscreenMovie => {
                return Self::fullscreen_movie_key(
                    state.platform.live_modifiers,
                    &mut state.frontend.fullscreen_movie,
                    code,
                    pressed,
                );
            }
            ScreenPage::CreditsRoll => {
                use crate::app::frontend::credits_roll::CreditsInput;

                let bare =
                    !(modifiers.shift_key() || modifiers.control_key() || modifiers.alt_key());
                let input = if code == KeyCode::Escape && pressed && bare {
                    CreditsInput::Escape
                } else {
                    CreditsInput::Other
                };
                return Self::credits_roll_input(&mut state.frontend.credits_roll, input);
            }
            _ => {}
        }
        if Self::handle_main_menu_dialog_key(state, code, pressed, event.repeat)
            || (screen == ScreenPage::Skirmish
                && fresh_press
                && (Self::route_validation_modal_key(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    code,
                ) || (enter_or_escape
                    && Self::answer_choose_map_prompt_key(state, code != KeyCode::Escape))))
        {
            return;
        }
        let menu = state.match_state.match_presentation.in_game_menu;
        match screen {
            ScreenPage::Score => {
                if fresh_press {
                    match code {
                        KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape => {
                            Self::leave_mission_result_screen(state);
                        }
                        KeyCode::ArrowLeft | KeyCode::ArrowRight => {
                            if let Some(page) = state.frontend.score_page.as_mut() {
                                page.change_page(code == KeyCode::ArrowRight, Instant::now());
                            }
                        }
                        _ => return,
                    }
                    state.platform.window.request_redraw();
                }
                return;
            }
            ScreenPage::CampaignScore => {
                if fresh_press && matches!(code, KeyCode::Enter | KeyCode::NumpadEnter) {
                    Self::leave_mission_result_screen(state);
                    state.platform.window.request_redraw();
                }
                return;
            }
            ScreenPage::LoadSavedGame => {
                if pressed {
                    Self::handle_load_saved_game_key(state, Some(code), event.text.as_deref());
                }
                return;
            }
            ScreenPage::InGameShell(InGameMenuState::SavedGame(_)) => {
                if pressed {
                    Self::saved_game_key(state, Some(code), event.text.as_deref());
                }
                return;
            }

            _ if in_game && menu == InGameMenuState::Surrender => {
                if fresh_press && enter_or_escape {
                    crate::app::input::surrender::key(
                        &mut state.platform,
                        &state.renderer,
                        &state.diag,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &mut state.persistence,
                    );
                }
                return;
            }

            ScreenPage::InGameShell(
                InGameMenuState::Sound
                | InGameMenuState::Diplomacy
                | InGameMenuState::MissionBriefing,
            ) => return,

            ScreenPage::InGameShell(InGameMenuState::AbortConfirm) => {
                if fresh_press && matches!(code, KeyCode::Enter | KeyCode::NumpadEnter) {
                    crate::app::input::abort::activate(
                        &mut state.platform,
                        &state.renderer,
                        &state.diag,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &mut state.persistence,
                        crate::ui::shell::abort::AbortButton::Resume,
                    );
                }
                return;
            }
            _ => {}
        }

        if !crate::app::input::hotkeys::input_admitted_while_paused(
            locally_paused_at_event,
            &event.logical_key,
        ) || (screen == ScreenPage::Skirmish
            && pressed
            && !is_escape
            && Self::handle_skirmish_shell_key_input(
                &state.platform,
                &state.renderer.bit_font,
                &mut state.frontend,
                code,
                event.text.as_deref(),
            ))
            || !in_game
        {
            return;
        }

        if is_escape && Self::in_game_menu_owns_escape(&state.match_state.match_presentation) {
            return Self::route_in_game_menu_escape(
                &mut state.platform,
                &mut state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &mut state.audio,
                &mut state.persistence,
            );
        }
        let unmodified = event.key_without_modifiers();
        crate::app::input::keyboard::in_game_key_edge(
            state,
            crate::app::input::keyboard::InGameKeyEdge {
                physical: code,
                logical: &event.logical_key,
                unmodified: &unmodified,
                location: event.location,
                state: event.state,
                repeat: event.repeat,
                text: event.text.as_deref(),
            },
            paused_at_event,
        );
    }

    fn screen_wheel(state: &mut AppState, screen: ScreenPage, lines: f32) {
        match screen {
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            ScreenPage::MainMenu => {
                crate::app::updater::notes::wheel(&state.renderer.gpu, &mut state.frontend, lines);
            }

            ScreenPage::Skirmish
                if crate::app::frontend::preview_zoom::wheel(
                    &state.platform.window,
                    &mut state.frontend,
                ) => {}

            ScreenPage::Campaign if state.process_assets.client_campaigns().is_some() => {
                Self::campaign_catalog_wheel(&mut state.frontend, lines)
            }
            ScreenPage::Mods => {
                Self::handle_mods_wheel(&state.renderer.gpu, &mut state.frontend, lines)
            }
            ScreenPage::Skirmish => {
                if Self::handle_skirmish_shell_mouse_wheel(
                    &state.renderer,
                    &mut state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    lines,
                ) {
                    state.platform.window.request_redraw();
                }
            }
            ScreenPage::InGameShell(_) | ScreenPage::Battlefield
                if !state.match_state.paused()
                    && !crate::app::input::campaign_input::is_locked(&state.match_state) =>
            {
                if crate::app::presentation::super_timers::wheel(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.screen,
                    &mut state.match_state,
                    &state.persistence,
                    lines,
                ) {
                    return;
                }

                if state.persistence.options_profile.mouse_wheel_zoom
                    && crate::app::input::camera::cursor_over_battlefield(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.screen,
                        &state.match_state,
                        &state.persistence,
                    )
                {
                    crate::app::input::camera::wheel_zoom(&mut state.match_state.input, lines);
                } else if let Some(action) = dispatch::wheel_notch(lines) {

                    dispatch::sidebar_scroll_command(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.screen,
                        &mut state.match_state,
                        &state.persistence,
                        action,
                    );
                }
            }
            _ => {}
        }
    }

    fn poll_route_page(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
    ) -> Option<Instant> {
        match crate::app::input::precedence::route_page(frontend) {
            ScreenPage::MovieList | ScreenPage::Mods => {
                Self::poll_family_list(window, &mut frontend.shell_controller)
            }

            ScreenPage::Campaign
                if process_assets.client_campaigns().is_some()
                    || (frontend.campaign.as_ref()).is_some_and(|c| c.menu().list().is_some()) =>
            {
                Self::poll_family_list(window, &mut frontend.shell_controller)
            }
            ScreenPage::Campaign => Self::poll_campaign(frontend, process_assets, sfx_player),
            ScreenPage::LoadSavedGame => {
                Self::update_load_saved_game_scroll(renderer, frontend);
                None
            }
            _ => None,
        }
    }

}

#[cfg(target_os = "macos")]
fn show_menu_bar_and_dock_after_full_screen() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationPresentationOptions as Options};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let options = app.presentationOptions();
    if options.intersects(Options::HideDock | Options::HideMenuBar)
        && !options.contains(Options::FullScreen)
    {
        app.setPresentationOptions(Options::Default);
    }
}

impl App {
    fn accept_initialization_step(
        &mut self,
        event_loop: &ActiveEventLoop,
        result: anyhow::Result<super::initialize::InitializationStep>,
    ) {
        match result {
            Ok(super::initialize::InitializationStep::Pending(job)) => {
                self.pending_initialization = Some(job);
                event_loop.set_control_flow(ControlFlow::Poll);
            }
            Ok(super::initialize::InitializationStep::Ready(state, events)) => {
                let mut state = *state;

                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                crate::app::persistence::startup_backend::start_finished();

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
                if let Some(request) = self.replay_request.take() {
                    let loading = request.replay.standalone_startup().and_then(|startup| {
                        crate::app::loading::pump::LoadingRequest::replay(
                            startup,
                            request.map_beside.as_deref(),
                        )
                    });
                    match loading {
                        Ok(loading) => {
                            state.match_state.match_diagnostics.begin_playback(
                                request.replay,
                                request.capture_output,
                                request.replay_sha256,
                            );
                            crate::app::loading::pump::begin_loading(&mut state, loading);
                        }
                        Err(error) => log::error!("The diagnostic replay cannot start: {error:#}"),
                    }
                }
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                let mut browser_spawn_failure = None;
                if let Some(request) = self.spawn_request.take()
                    && let Err(error) = Self::start_spawn_session(&mut state, request)
                {
                    let rules_mismatch = error
                        .downcast_ref::<crate::app::frontend::cncnet_spawn::RulesMismatch>()
                        .and_then(|mismatch| mismatch.parts.clone());
                    let error = format!("CnCNet startup failed: {error:#}");
                    log::error!("{error}");

                    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                    {
                        crate::web::status(&error);
                        state.frontend.external_rules_mismatch = rules_mismatch;
                        browser_spawn_failure = Some(error);
                    }
                    #[cfg(not(all(
                        feature = "wasm",
                        target_arch = "wasm32",
                        target_os = "unknown"
                    )))]
                    {
                        self.startup_failure = Some(error);
                        self.spawn_rules_mismatch = rules_mismatch;
                        event_loop.exit();
                        return;
                    }
                }
                if let Some(session) = self.shell_capture.as_mut() {
                    session.prepare_state(
                        &mut state.frontend,
                        &mut state.match_state,
                        &mut state.process_assets,
                        &mut state.persistence,
                    );
                }
                if let Some(session) = self.hidden_run.as_mut()
                    && let Err(err) = session.prepare_state(&mut state)
                {
                    log::error!("The {} could not start: {err:#}", session.name());
                    session.fail(format!("{} preparation failed: {err:#}", session.name()));
                    event_loop.exit();
                    return;
                }

                let window_id = state.platform.window.id();
                self.state = Some(state);
                for event in events {
                    self.window_event(event_loop, window_id, event);
                }
                if let Some(state) = self.state.as_mut() {
                    crate::app::input::cursor::apply_cursor_confinement(&mut state.platform);
                }
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                crate::web::status(
                    &self
                        .state
                        .as_ref()
                        .and_then(|state| state.frontend.main_menu_shell_error.clone())
                        .unwrap_or_else(|| crate::i18n::tr("JIM:EngineReady")),
                );
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                if let (Some(error), Some(state)) = (browser_spawn_failure, self.state.as_mut()) {
                    Self::finish_browser_external_launch(state, Some(&error));
                }
                log::info!("Initialization complete");
            }
            Err(err) => {
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                {

                    crate::web::request_exit(Some(&format!("Startup failed: {err:#}")));
                    crate::web::status(&crate::i18n::tr_fill(
                        "JIM:StartupFailed",
                        &[("error", &format!("{err:#}"))],
                    ));
                }
                log::error!("Failed to initialize: {:#}", err);
                if self.spawn_request.is_some() || self.replay_request.is_some() {
                    self.startup_failure = Some(format!("CnCNet initialization failed: {err:#}"));
                } else if cfg!(not(all(target_arch = "wasm32", target_os = "unknown")))
                    && self.shell_capture.is_none()
                    && self.hidden_run.is_none()
                {

                    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                    crate::app::system_dialog::report_startup_failure(&err);
                    self.startup_failure = Some(format!("Startup failed: {err:#}"));
                }
                if let Some(session) = self.shell_capture.as_mut() {
                    session.fail(format!("shell capture initialization failed: {err:#}"));
                }
                if let Some(session) = self.hidden_run.as_mut() {
                    session.fail(format!("{} initialization failed: {err:#}", session.name()));
                }
                event_loop.exit();
            }
        }
    }

    pub(super) fn close_game(state: &mut AppState, event_loop: &ActiveEventLoop) {
        Self::prepare_shell_terminal_exit(state);
        event_loop.exit();
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn leave_screen(platform: &mut PlatformState, audio: &mut AppAudioRuntime) {
        audio.stop_theme();
        if let Some(sfx) = audio.sfx_player.as_mut() {
            sfx.stop_all();
        }

        crate::app::input::cursor::release_cursor_confinement(platform);
        platform.window.set_visible(false);
    }
}

#[cfg(not(target_os = "linux"))]
fn pan_touch_camera(input: &mut MatchInputState, frame_scale: f32, dx: f32, dy: f32) {
    let zoom = input.zoom_level.max(0.01) * frame_scale.max(0.01);
    let position = (input.camera_x + dx / zoom, input.camera_y + dy / zoom);
    crate::app::input::camera::set_camera_position(input, position);
}

fn cancel_touch_drag(state: &mut AppState) {
    let input = &mut state.match_state.input;
    input.cancel_pointer_drag();
    input.tactical_mouse.record_physical_button(MouseButton::Left, false);
    crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
}

fn handoff_to_pointer(state: &mut AppState) {
    if state.match_state.input.touch_mapper.interrupt_for_pointer() {
        cancel_touch_drag(state);
    }
    state.match_state.input.cursor_from_touch = false;
}

#[cfg(not(target_os = "linux"))]
fn touch_surface(state: &AppState, point: winit::dpi::PhysicalPosition<f64>) -> super::input::touch::TouchSurface {
    use super::input::touch::TouchSurface;
    let screen = &state.frontend.screen;
    let (x, y) = (point.x as f32, point.y as f32);
    let point = state.renderer.tactical_zoom(screen).map_or((x, y), |zoom| zoom.window_to_source(x, y));
    let chrome = crate::app::input::chrome_input::touch_control_at(
        &state.match_state.match_presentation,
        point.0.round() as i32,
        point.1.round() as i32,
    );
    chrome.unwrap_or_else(|| {
        if crate::app::input::camera::point_on_battlefield(
            &state.platform,
            &state.renderer,
            screen,
            &state.match_state,
            &state.persistence,
            point,
        ) {
            TouchSurface::Battlefield
        } else {
            TouchSurface::Button { secondary: false }
        }
    })
}

#[cfg(target_os = "android")]
fn pump_android_pointer(app: &mut App, event_loop: &ActiveEventLoop) {
    let window_id = app
        .state
        .as_ref()
        .map(|state| state.platform.window.id())
        .or_else(|| {
            app.pending_initialization
                .as_ref()
                .map(|job| job.window_id())
        });
    let Some(window_id) = window_id else { return };
    let mut translated = Vec::new();
    for event in crate::app::input::android_mouse::take() {
        let in_game = app.state.as_ref().is_some_and(|state| {
            state.frontend.screen == GameScreen::InGame && !state.match_state.paused()
        });
        app.android_pointer
            .translate(event, in_game, &mut translated);
        for event in translated.drain(..) {
            app.window_event(event_loop, window_id, event);
        }
    }
}

impl ApplicationHandler for App {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, _cause: winit::event::StartCause) {
        if let Some(job) = self.pending_initialization.as_mut() {
            job.admit_event_loop_turn();
        }

        #[cfg(target_os = "android")]
        pump_android_pointer(self, _event_loop);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.pending_initialization.is_some() {
            return;
        }
        if self.state.is_some() {
            #[cfg(target_os = "android")]
            {
                let state = self.state.as_mut().expect("checked initialized app");
                if let Err(error) = state.renderer.gpu.restore_surface() {
                    log::error!("Could not rebuild the surface: {error:#}");
                    event_loop.exit();
                    return;
                }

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
                state.platform.window.request_redraw();
            }
            return;
        }

        if std::mem::take(&mut self.ask_for_game_folder) && !super::app_bundle::ensure_game_folder()
        {
            log::info!("No game folder chosen; exiting");
            event_loop.exit();
            return;
        }
        log::info!("Application resumed — creating window and GPU context");
        let capture_dimensions = match (self.shell_capture.as_ref(), self.hidden_run.as_ref()) {
            (Some(session), None) => Some((session.request().width(), session.request().height())),
            (None, Some(session)) => Some(session.size()),
            (None, None) => None,
            (Some(_), Some(_)) => {
                log::error!("Shell capture and hidden runs are mutually exclusive");
                event_loop.exit();
                return;
            }
        };
        let headquarters_capture = self
            .shell_capture
            .as_ref()
            .is_some_and(|session| session.request().is_headquarters());
        let result = Self::initialize(
            super::initialize::WindowHost::Loop(event_loop),
            capture_dimensions,
            headquarters_capture,
            self.startup_options,
            self.spawn_request.is_some() || self.replay_request.is_some(),
            self.replay_request
                .as_ref()
                .map(|request| request.retail_dir.as_path()),
            self.spawn_request.is_some() && Self::spawn_hidden_window_requested(),
            self.mod_switch.as_ref(),
            self.spawn_request
                .as_ref()
                .and_then(|request| request.ares_setting)
                .or_else(|| {
                    self.hidden_run
                        .as_ref()
                        .and_then(super::hidden_run::HiddenRun::ares_setting)
                }),
        );
        let result = if capture_dimensions.is_some() {
            result.and_then(super::initialize::InitializationStep::finish_synchronously)
        } else {
            result
        };
        self.accept_initialization_step(event_loop, result);
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        {

            self.android_pointer = Default::default();
            let _ = crate::app::input::android_mouse::take();
            self.pending_initialization = None;
            if let Some(state) = self.state.as_mut() {
                state.renderer.gpu.suspend_surface();
            }
            _event_loop.set_control_flow(ControlFlow::Wait);
        }
        log::info!("Application suspended");
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {

        #[cfg(target_os = "android")]
        if matches!(event, WindowEvent::RedrawRequested)
            && self
                .state
                .as_ref()
                .is_some_and(|state| !state.renderer.gpu.has_surface())
        {
            return;
        }
        if let Some(job) = &mut self.pending_initialization {
            if job.window_id() == _id {
                if matches!(event, WindowEvent::CloseRequested) {
                    self.pending_initialization = None;
                    event_loop.exit();
                } else if matches!(
                    &event,
                    WindowEvent::Focused(_)
                        | WindowEvent::Occluded(_)
                        | WindowEvent::Resized(_)
                        | WindowEvent::CursorEntered { .. }
                        | WindowEvent::CursorLeft { .. }
                        | WindowEvent::CursorMoved { .. }
                ) {

                    job.defer_window_event(event);
                }
            }
            return;
        }

        if let Some(state) = self.state.as_mut() {
            match event {
                WindowEvent::RedrawRequested => {}
                WindowEvent::CursorMoved { .. } | WindowEvent::AxisMotion { .. } => {
                    state.platform.redraw_gate.note_pointer_motion();
                }
                _ => state.platform.redraw_gate.note_input(),
            }
        }

        let pointer_motion = !cfg!(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        )) && matches!(event, WindowEvent::CursorMoved { .. })
            && self.held_window_events.is_empty();
        if !matches!(event, WindowEvent::RedrawRequested)
            && !pointer_motion
            && self
                .state
                .as_ref()
                .is_some_and(|state| state.match_state.sim_runtime.is_lent())
        {
            self.held_window_events.push((_id, event));
            if let Some(state) = self.state.as_mut() {
                state.platform.window_events_held = true;
            }
            return;
        }
        let shell_capture_active = self.shell_capture.is_some();
        let hidden_run_active = self.hidden_run.is_some();

        let from_touch = self.dispatching_touch;

        #[cfg(target_os = "android")]
        if let WindowEvent::PanGesture { delta, .. } = &event {
            if !shell_capture_active
                && !hidden_run_active
                && let Some(state) = self.state.as_mut()
                && state.frontend.screen == GameScreen::InGame
                && !state.match_state.paused()
                && state.persistence.pending_load.is_none()
            {
                let frame_scale = state.renderer.frame_scale(&state.frontend.screen);
                pan_touch_camera(&mut state.match_state.input, frame_scale, -delta.x, -delta.y);
                state.platform.window.request_redraw();
            }
            return;
        }

        #[cfg(not(target_os = "linux"))]
        {
            if !shell_capture_active
                && !hidden_run_active
                && let WindowEvent::Touch(touch) = &event
            {
                let Some(state) = self.state.as_mut() else {
                    return;
                };
                if state.persistence.pending_load.is_some() {
                    return;
                }

                #[cfg(target_os = "android")]
                if matches!(touch.phase, winit::event::TouchPhase::Started)
                    && let Some(movie) = state.frontend.fullscreen_movie.as_mut()
                {
                    log::info!("Touch skipped the movie");
                    movie.abort();
                    state.platform.window.request_redraw();
                    return;
                }
                let in_game = state.frontend.screen == GameScreen::InGame;
                let tactical = in_game && !state.match_state.paused();
                if tactical && !state.match_state.input.cursor_from_touch {
                    let mouse = &state.match_state.input.tactical_mouse;
                    if mouse.left_held() || mouse.right_held() {
                        return;
                    }
                }
                let scale = state.platform.window.scale_factor();
                let surface = if tactical && touch.phase == winit::event::TouchPhase::Started {
                    touch_surface(state, touch.location)
                } else {
                    super::input::touch::TouchSurface::Battlefield
                };
                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
                if matches!(touch.phase, winit::event::TouchPhase::Started) {
                    let hud = crate::app::mobile_hud::gestures(state);
                    state.match_state.input.touch_mapper.set_touch_hud(hud);
                }
                let touch_mapper = &mut state.match_state.input.touch_mapper;
                let tracked = touch_mapper.tracks_contact(touch.id);
                let mut output =
                    touch_mapper.translate_on(touch, Instant::now(), tactical, scale, surface);
                if !tracked && !touch_mapper.tracks_contact(touch.id) {
                    return;
                }

                state.match_state.input.cursor_from_touch = true;
                if let Some(surface) = output.control_click
                    && let Some(WindowEvent::CursorMoved { position, .. }) = output.events[0]
                    && (!tactical || touch_surface(state, position) != surface)
                {
                    output.events = Default::default();
                    output.tapped = false;
                }
                if output.cancel_drag {
                    cancel_touch_drag(state);
                }
                #[cfg(target_os = "android")]
                {
                    let right = output.events.iter().flatten().any(|event| {
                        matches!(
                            event,
                            WindowEvent::MouseInput {
                                state: ElementState::Pressed,
                                button: MouseButton::Right,
                                ..
                            }
                        )
                    });
                    let inside = crate::app::input::messages::lane_contains_window_px(
                        state,
                        touch.location.x as i32,
                        touch.location.y as i32,
                    );
                    if in_game && right && inside {
                        crate::app::input::chat::open_touch_edit(state);
                        return;
                    }

                    if in_game
                        && inside
                        && matches!(touch.phase, winit::event::TouchPhase::Started)
                        && crate::app::input::chat::send_touch(state)
                    {
                        return;
                    }
                }
                if let Some((dx, dy)) = output.pan
                    && tactical
                {
                    let frame_scale = state.renderer.frame_scale(&state.frontend.screen);
                    pan_touch_camera(&mut state.match_state.input, frame_scale, dx, dy);
                }

                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
                let output = crate::app::mobile_hud::aim_touch(state, output);
                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
                let (held, tapped) = (output.held, output.tapped);
                let pinch = output.pinch.filter(|_| {
                    matches!(output.events[0], Some(WindowEvent::CursorMoved { position, .. })
                        if touch_surface(state, position) == super::input::touch::TouchSurface::Battlefield)
                });
                self.dispatching_touch = true;
                for event in output.events.into_iter().flatten() {
                    self.window_event(event_loop, _id, event);
                }
                if let Some(factor) = pinch
                    && tactical
                    && let Some(state) = self.state.as_mut()
                    && (!cfg!(target_os = "android") || state.persistence.options_profile.touch_controls)
                {
                    crate::app::input::camera::pinch_zoom(&mut state.match_state.input, factor);
                }

                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
                if (held || tapped)
                    && let Some(state) = self.state.as_mut()
                {
                    if held {
                        if crate::app::mobile_hud::long_press(state) {
                            state.match_state.input.touch_mapper.end_held();
                        } else {
                            let events = state
                                .match_state
                                .input
                                .touch_mapper
                                .begin_held_box(touch.device_id);
                            for event in events.into_iter().flatten() {
                                self.window_event(event_loop, _id, event);
                            }
                        }
                    } else {
                        crate::app::mobile_hud::tapped(state);
                    }
                }
                self.dispatching_touch = false;
                return;
            }
        }

        let Some(state) = &mut self.state else { return };
        crate::app::state::sync_cursor_space(
            &state.renderer,
            &state.frontend.screen,
            &mut state.match_state.input,
        );

        let replay = state.match_state.match_diagnostics.is_replay_playback();
        let watching = !replay
            && state.frontend.screen == GameScreen::InGame
            && crate::app::match_runtime::watching::active(&state.match_state);
        if replay || watching {
            match &event {
                WindowEvent::CloseRequested if replay => {
                    event_loop.exit();
                    return;
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        let pressed = event.state.is_pressed();

                        crate::app::input::hotkeys::record_modifier_key(
                            &mut state.platform.held_modifier_keys,
                            &mut state.platform.live_modifiers,
                            &mut state.match_state.input.hotkey_modifiers,
                            code,
                            pressed,
                            false,
                        );
                        if replay && code == KeyCode::Escape {
                            if pressed {
                                event_loop.exit();
                            }
                        } else if watching
                            && crate::app::match_runtime::watching::key(
                                &state.platform,
                                &state.frontend,
                                &mut state.match_state,
                                &mut state.audio.sfx_player,
                                code,
                                pressed,
                                event.repeat,
                            )
                        {

                        } else if matches!(
                            code,
                            KeyCode::ArrowLeft
                                | KeyCode::ArrowRight
                                | KeyCode::ArrowUp
                                | KeyCode::ArrowDown
                        ) {
                            if pressed {
                                state.match_state.input.keys_held.insert(code);
                            } else {
                                state.match_state.input.keys_held.remove(&code);
                            }
                        }
                    }
                    return;
                }
                WindowEvent::CursorMoved { position, .. } => {
                    crate::app::state::set_cursor_from_window(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.screen,
                        &mut state.match_state.input,
                        position.x as f32,
                        position.y as f32,
                    );

                    return;
                }

                WindowEvent::MouseInput {
                    state: button_state,
                    button,
                    ..
                } => {
                    if watching {
                        crate::app::match_runtime::watching::mouse(
                            &state.platform,
                            &mut state.renderer,
                            &state.frontend,
                            &mut state.match_state,
                            &state.persistence,
                            *button,
                            button_state.is_pressed(),
                        );
                    }
                    return;
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let lines = match delta {
                        MouseScrollDelta::LineDelta(_, y) => *y,
                        MouseScrollDelta::PixelDelta(position) => {
                            (position.y as f32 / 30.0).clamp(-3.0, 3.0)
                        }
                    };
                    crate::app::input::camera::wheel_zoom(&mut state.match_state.input, lines);
                    return;
                }

                WindowEvent::CloseRequested
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_)
                | WindowEvent::Occluded(_)
                | WindowEvent::RedrawRequested
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. } => {}
                _ => return,
            }
        }

        #[cfg(target_os = "linux")]
        if (shell_capture_active || hidden_run_active)
            && state.platform.window.is_visible() == Some(false)
            && !state.platform.window.has_focus()
            && matches!(&event, WindowEvent::Ime(winit::event::Ime::Disabled))
        {
            return;
        }

        if hidden_run_active {
            let session = self.hidden_run.as_mut().expect("hidden run exists");
            match event {
                WindowEvent::CloseRequested => {
                    session.close_requested();
                    event_loop.exit();
                }
                WindowEvent::Resized(size) => {
                    if session.accepts_size(size) {
                        Self::resize_surface_for_window_size(
                            &state.platform,
                            &mut state.renderer,
                            &state.diag,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &mut state.audio,
                            &state.persistence,
                            size,
                        );
                    } else {
                        event_loop.exit();
                    }
                }
                WindowEvent::Focused(true) => {
                    if session.reject_focus() {
                        event_loop.exit();
                    }
                }
                WindowEvent::KeyboardInput { .. }
                | WindowEvent::ModifiersChanged(_)
                | WindowEvent::Ime(_)
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::PinchGesture { .. }
                | WindowEvent::PanGesture { .. }
                | WindowEvent::DoubleTapGesture { .. }
                | WindowEvent::RotationGesture { .. }
                | WindowEvent::TouchpadPressure { .. }
                | WindowEvent::AxisMotion { .. }
                | WindowEvent::Touch(_)
                | WindowEvent::DroppedFile(_)
                | WindowEvent::HoveredFile(_)
                | WindowEvent::HoveredFileCancelled => {
                    if session.reject_input("window") {
                        event_loop.exit();
                    }
                }
                _ => {}
            }
            return;
        }

        if shell_capture_active {
            let session = self.shell_capture.as_mut().expect("capture session exists");
            match event {
                WindowEvent::CloseRequested => {
                    log::info!("Shell-capture window close requested");
                    session.fail("shell-capture window closed before bundle completion");
                    event_loop.exit();
                }
                WindowEvent::Resized(size) => {
                    let expected =
                        PhysicalSize::new(session.request().width(), session.request().height());
                    if size != expected {
                        session.fail(format!(
                            "shell-capture surface resized to {}x{}, expected {}x{}",
                            size.width, size.height, expected.width, expected.height
                        ));
                        event_loop.exit();
                    } else {
                        Self::resize_surface_for_window_size(
                            &state.platform,
                            &mut state.renderer,
                            &state.diag,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &mut state.audio,
                            &state.persistence,
                            size,
                        );
                    }
                }
                WindowEvent::Focused(true) => {
                    session.fail("shell-capture window unexpectedly received focus");
                    event_loop.exit();
                }
                WindowEvent::KeyboardInput { .. }
                | WindowEvent::ModifiersChanged(_)
                | WindowEvent::Ime(_)
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::PinchGesture { .. }
                | WindowEvent::PanGesture { .. }
                | WindowEvent::DoubleTapGesture { .. }
                | WindowEvent::RotationGesture { .. }
                | WindowEvent::TouchpadPressure { .. }
                | WindowEvent::AxisMotion { .. }
                | WindowEvent::Touch(_)
                | WindowEvent::DroppedFile(_)
                | WindowEvent::HoveredFile(_)
                | WindowEvent::HoveredFileCancelled => {
                    session.fail("shell-capture received unexpected window input");
                    event_loop.exit();
                }
                _ => {}
            }
            return;
        }

        if let WindowEvent::MouseInput {
            state: edge,
            button,
            ..
        } = &event
        {
            state
                .match_state
                .input
                .tactical_mouse
                .record_physical_button(*button, edge.is_pressed());
        }

        let paused = state.match_state.paused();
        let key_edge = match &event {
            WindowEvent::KeyboardInput { event, .. } => match event.physical_key {
                PhysicalKey::Code(code) => Some((code, event.state.is_pressed())),
                _ => None,
            },
            _ => None,
        };
        state
            .match_state
            .input
            .track_pause(paused, state.platform.live_modifiers, key_edge);

        if let WindowEvent::KeyboardInput { event, .. } = &event
            && let PhysicalKey::Code(code) = event.physical_key
        {
            crate::app::input::hotkeys::record_modifier_key(
                &mut state.platform.held_modifier_keys,
                &mut state.platform.live_modifiers,
                &mut state.match_state.input.hotkey_modifiers,
                code,
                event.state.is_pressed(),
                paused,
            );
        }

        if state.persistence.pending_load.is_some() {
            match &event {
                WindowEvent::CloseRequested => state.persistence.pending_load = None,
                WindowEvent::KeyboardInput { event, .. } if !event.state.is_pressed() => {}
                WindowEvent::RedrawRequested
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_)
                | WindowEvent::Occluded(_)
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. } => {}
                _ => return,
            }
        }
        if crate::app::frontend::headquarters::handle_event(state, &event, event_loop)
            || crate::app::frontend::status_screen::handle_event(state, &event, event_loop)
        {
            return;
        }

        match event {
            WindowEvent::CloseRequested => {
                log::info!("Close requested");
                Self::close_game(state, event_loop);
            }
            WindowEvent::Resized(size) => {

                let hidden = size.width == 0
                    || size.height == 0
                    || state.platform.window.is_minimized().unwrap_or(false);
                Self::set_window_hidden(
                    &mut state.platform,
                    &mut state.frontend,
                    state.match_state.session_mode(),
                    &mut state.match_state.match_presentation,
                    hidden,
                );

                if !hidden {
                    state.match_state.input.edge_scroll = Default::default();
                    Self::resize_surface_for_window_size(
                        &state.platform,
                        &mut state.renderer,
                        &state.diag,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &state.persistence,
                        size,
                    );

                    crate::app::input::cursor::apply_cursor_confinement(&mut state.platform);
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {

                state.match_state.input.reset_window_cursor_motion();
            }
            WindowEvent::Focused(active) => {
                #[cfg(target_os = "android")]
                if !active {
                    self.android_pointer = Default::default();
                }
                state.match_state.input.reset_window_cursor_motion();

                if active {
                    crate::app::input::cursor::refresh_pointer_in_client(&mut state.platform);
                    crate::app::input::cursor::apply_cursor_confinement(&mut state.platform);

                    Self::refresh_mods_page(
                        state.platform.game_config.as_ref(),
                        &mut state.frontend,
                    );
                }
                if !active {

                    crate::app::input::hardware_cursor::give_back_arrow(&mut state.platform);

                    crate::app::input::cursor::release_cursor_confinement(&mut state.platform);
                    Self::release_in_game_pointer_state(&mut state.match_state);
                    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                    super::shell_mod_import::pointer_button(
                        &state.renderer,
                        &mut state.frontend,
                        false,
                    );
                    if let Some(browser) = state
                        .frontend
                        .skirmish_shell_state
                        .saved_seed_browser
                        .as_mut()
                    {
                        browser.reset_interaction();
                    }
                    if let Some(browser) =
                        state.frontend.skirmish_shell_state.setups_browser.as_mut()
                    {
                        browser.reset_interaction();
                    }
                    if let Some(dialog) = state.frontend.keyboard_dialog.as_mut() {
                        dialog.reset_interaction();
                    }
                    if let Some(dialog) = state.frontend.options_dialog.as_mut() {
                        dialog.shell_cancel_pointer_gesture();
                    }

                    if [
                        crate::ui::skirmish_shell::page::DIALOG,
                        crate::ui::skirmish_shell::random_map_page::DIALOG,
                    ]
                    .map(Some)
                    .contains(&state.frontend.shell_controller.top_id())
                    {
                        state.frontend.shell_controller.gui_mut().cancel_pointer();
                    }
                    Self::release_campaign_slider(&mut state.frontend.shell_controller);
                }
                Self::set_window_active(
                    &mut state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &state.persistence,
                    &mut state.audio,
                    active,
                );
            }
            WindowEvent::Occluded(occluded) => {

                let invisible_spawn =
                    Self::invisible_spawn_window(&state.platform, &state.frontend);
                Self::set_window_hidden(
                    &mut state.platform,
                    &mut state.frontend,
                    state.match_state.session_mode(),
                    &mut state.match_state.match_presentation,
                    occluded && !invisible_spawn,
                );
            }
            WindowEvent::CursorEntered { .. } => {
                state.match_state.input.reset_window_cursor_motion();

                state.platform.pointer_in_client = true;
                state.platform.window.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {

                if crate::app::input::cursor::hold_pointer_in_window(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.screen,
                    &mut state.match_state.input,
                ) {
                    state.platform.window.request_redraw();
                    return;
                }
                state.match_state.input.reset_window_cursor_motion();

                state.platform.pointer_in_client = false;
                crate::app::input::tooltips::on_button_event(&state.diag, &mut state.match_state);
                state.platform.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(_) => {

            }
            WindowEvent::KeyboardInput { event, .. } => {

                if !(event.state.is_pressed() && state.platform.ime.composing()) {
                    Self::route_input(state, Input::Key(&event));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {

                if !from_touch {
                    handoff_to_pointer(state);
                }
                crate::app::state::set_cursor_from_window(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.screen,
                    &mut state.match_state.input,
                    position.x as f32,
                    position.y as f32,
                );
                Self::route_input(state, Input::Move);
            }
            WindowEvent::MouseInput {
                state: edge,
                button,
                ..
            } => {

                if !from_touch {
                    handoff_to_pointer(state);
                    if edge.is_pressed() {
                        crate::app::input::cursor::relock_cursor_on_click(
                            &mut state.platform,
                            &state.persistence.options_profile,
                        );
                    }
                }
                Self::route_input(state, Input::Button(button, edge));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !from_touch {
                    handoff_to_pointer(state);
                }
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => (pos.y as f32 / 30.0).clamp(-3.0, 3.0),
                };
                Self::route_input(state, Input::Wheel(lines));
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            WindowEvent::DroppedFile(path) => Self::mod_import_drop(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
                path,
            ),
            WindowEvent::Ime(ime) => crate::app::input::ime::event(state, ime),
            WindowEvent::RedrawRequested => {
                let state = {
                    self.release_held_events(event_loop);
                    let Some(state) = self.state.as_mut() else {
                        return;
                    };
                    state
                };

                if state
                    .platform
                    .redraw_gate
                    .hold_requested_draw(Instant::now())
                {
                    return;
                }
                match Self::render_frame(state, event_loop, None, None, FramePass::Draw) {
                    Ok(FrameRenderOutcome::Deferred) => {
                        event_loop.set_control_flow(ControlFlow::Poll);
                        state.platform.window.request_redraw();
                    }
                    Ok(_) => {}
                    Err(err) => {
                        log::error!("Render: {:#}", err);
                        if state
                            .match_state
                            .match_diagnostics
                            .playback_capture_requested()
                        {
                            state.frontend.external_launch_error =
                                Some(format!("Replay capture failed: {err:#}"));
                            event_loop.exit();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    #[cfg(target_os = "android")]
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: ()) {
        if crate::util::import_status::has_pending()
            && let Some(state) = &self.state
        {
            state.platform.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if crate::android::take_import_reload() {
            self.state = None;
            self.held_window_events.clear();
            self.resumed(event_loop);
            return;
        }

        if self
            .pending_initialization
            .as_ref()
            .is_some_and(|job| !job.may_resume())
        {
            event_loop.set_control_flow(ControlFlow::Poll);
            return;
        }
        if let Some(job) = self.pending_initialization.take() {
            self.accept_initialization_step(event_loop, job.advance());

            return;
        }

        if let Some(state) = self.state.as_mut() {
            state.platform.frame_pacer.count_loop_turn();
        }

        self.install_sim_wake();
        let tick_back = self.shell_capture.is_none()
            && self.hidden_run.is_none()
            && self.state.as_mut().is_some_and(|state| {
                state.match_state.sim_runtime.is_lent()
                    && state.match_state.sim_runtime.pass_may_run(false)
            });
        self.release_held_events(event_loop);
        if tick_back
            && let Some(state) = self.state.as_mut()
            && !state.platform.window_hidden
        {
            let pass = Self::service_match_runtime(state, event_loop, true, true, false);
            if pass.quit_requested {
                return;
            }

            state
                .platform
                .frame_pacer
                .count_frames_without_present(pass.completed_frames);
        }
        let shell_scroll_wake = if let Some(state) = self.state.as_mut() {
            #[cfg(windows)]
            if super::game_data_setup::poll(state) {
                if let Some(session) = self.shell_capture.as_mut()
                    && let Err(error) = session.record_headquarters_restart()
                {
                    log::error!("Headquarters capture restart: {error:#}");
                    session.fail(format!("headquarters capture restart failed: {error:#}"));
                }
                event_loop.exit();
                return;
            }

            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            if Self::poll_browser_exit(state, event_loop) {
                return;
            }
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            if Self::close_after_graphics_loss(state, event_loop) {
                return;
            }
            Self::follow_window_full_screen(
                &mut state.platform,
                &mut state.frontend,
                &mut state.match_state.match_presentation,
                &mut state.persistence.options_profile,
            );

            crate::app::input::cursor::reassert_cursor_confinement(&mut state.platform);

            if self.shell_capture.is_none()
                && self.hidden_run.is_none()
                && !(cfg!(all(
                    feature = "wasm-threads",
                    target_arch = "wasm32",
                    target_os = "unknown"
                )) && state.match_state.sim_runtime.is_lent())
            {
                crate::app::input::ime::sync(state);
            }
            Self::update_saved_seed_browser_scroll(
                state.platform.game_config.as_ref(),
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &mut state.audio.sfx_player,
                false,
            );
            Self::update_skirmish_setups_scroll(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                false,
            );
            type Poll = fn(&mut AppState) -> Option<Instant>;
            let polls: &[Poll] = &[
                |state| {
                    crate::app::input::keyboard::poll_scroll_repeat(
                        &state.platform.window,
                        &mut state.frontend,
                    )
                },
                |state| {
                    crate::app::persistence::autosave::poll(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.screen,
                        &mut state.match_state,
                        &mut state.persistence,
                        &state.audio,
                        &state.diag,
                        &state.process_assets,
                    );
                    None
                },
                |state| {
                    crate::app::input::sound::poll_scroll_repeat(
                        &state.platform.window,
                        &mut state.match_state.match_presentation,
                    )
                },
                |state| {
                    Self::poll_route_page(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                    )
                },
                |state| {
                    Self::poll_mod_files(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.frontend,
                        &state.process_assets,
                        &state.persistence.options_profile,
                    )
                },
                #[cfg(any(
                    windows,
                    target_os = "macos",
                    target_os = "linux",
                    target_os = "android"
                ))]
                |state| {
                    Self::poll_mod_import(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &state.persistence,
                    )
                },
                |state| {
                    Self::poll_choose_map_scroll(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.frontend,
                    )
                },
                |state| {
                    Self::poll_skirmish_opponent_scroll(
                        &state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &state.match_state,
                        &state.persistence,
                    )
                },
                |state| {
                    Self::poll_language_files(
                        &state.platform,
                        &mut state.frontend,
                        &mut state.match_state,
                        &mut state.process_assets,
                    )
                },
            ];

            let live_polls: &[Poll] = &[
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                crate::app::jol_gui::poll,
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                crate::app::jol_quic::poll_direct_launch,
                #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
                crate::app::jol_web::poll_direct_launch,
                |state| {
                    #[cfg(target_os = "android")]
                    {
                        crate::app::map_picture::poll_helper(
                            &state.platform,
                            &mut state.frontend,
                            &state.persistence,
                        )
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        crate::app::map_picture::poll(
                            &state.platform,
                            &mut state.frontend,
                            &state.persistence,
                        )
                    }
                },
                |state| {
                    crate::app::mods::poll(
                        &state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &state.match_state,
                        &state.process_assets,
                        &state.persistence,
                    )
                },
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                crate::app::updater::poll,
            ];
            let live = self.shell_capture.is_none() && self.hidden_run.is_none();
            let wake = polls
                .iter()
                .chain(if live { live_polls } else { &[] })
                .filter_map(|poll| poll(state))
                .min();
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            let wake = if self
                .shell_capture
                .as_ref()
                .is_some_and(|capture| capture.drives_jol_lan_rematch())
            {
                wake.into_iter().chain(crate::app::jol_gui::poll(state)).min()
            } else {
                wake
            };
            wake
        } else {
            None
        };

        #[cfg(target_os = "android")]
        if self
            .state
            .as_ref()
            .is_some_and(|state| !state.renderer.gpu.has_surface())
        {
            let state = self.state.as_mut().expect("checked initialized app");
            let wake = if Self::match_runs_while_hidden(
                &state.platform,
                &state.frontend,
                &state.match_state,
            ) {
                if Self::service_match_runtime(state, event_loop, true, true, false).quit_requested
                {
                    return;
                }
                let service = Instant::now() + crate::app::match_runtime::frame_pacer::SERVICE_WAKE;
                Some(shell_scroll_wake.map_or(service, |wake| wake.min(service)))
            } else {
                shell_scroll_wake
            };

            let flow = if crate::app::input::ime::keyboard_active(state) {
                ControlFlow::Poll
            } else {
                wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
            };
            event_loop.set_control_flow(flow);
            return;
        }
        if self.shell_capture.is_some() || self.hidden_run.is_some() {

            if self
                .shell_capture
                .as_ref()
                .is_some_and(|session| session.is_finished())
                || self
                    .hidden_run
                    .as_ref()
                    .is_some_and(|session| session.is_finished())
            {
                event_loop.exit();
                return;
            }
            if let Some(deadline) =
                self.capture_render_wait_until(Instant::now(), shell_scroll_wake)
            {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                return;
            }
        }
        if let (Some(state), Some(session)) = (self.state.as_mut(), self.hidden_run.as_mut()) {
            let outcome = match Self::render_frame(
                state,
                event_loop,
                None,
                Some(&mut *session),
                FramePass::Draw,
            ) {
                Ok(outcome) => outcome,
                Err(err) => {
                    log::error!("The {} could not render: {err:#}", session.name());
                    session.fail(format!("{} render failed: {err:#}", session.name()));
                    event_loop.exit();
                    return;
                }
            };
            if capture_render_continues(&mut self.capture_render_not_before, outcome) {
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
            }
            if !session.is_finished() {
                let deadline = session.next_wake_deadline();
                self.capture_render_not_before = Some(deadline);
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    shell_scroll_wake.map_or(deadline, |service| deadline.min(service)),
                ));
            }
        } else if let (Some(state), Some(session)) =
            (self.state.as_mut(), self.shell_capture.as_mut())
        {
            #[cfg(windows)]
            if let Err(error) = session.prepare_headquarters_frame(state, event_loop) {
                log::error!("Headquarters capture setup: {error:#}");
                session.fail(format!("headquarters capture setup failed: {error:#}"));
                event_loop.exit();
                return;
            }
            let outcome = match Self::render_frame(
                state,
                event_loop,
                Some(&mut *session),
                None,
                FramePass::Draw,
            ) {
                Ok(outcome) => outcome,
                Err(err) => {
                    log::error!("Shell capture render: {err:#}");
                    session.fail(format!("shell capture render failed: {err:#}"));
                    event_loop.exit();
                    return;
                }
            };
            if capture_render_continues(&mut self.capture_render_not_before, outcome) {
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
            }
            if !session.is_finished() {
                let mut deadline = session.next_wake_deadline();
                self.capture_render_not_before = Some(deadline);
                if let Some(service) = shell_scroll_wake {
                    deadline = deadline.min(service);
                }
                event_loop.set_control_flow(if deadline <= Instant::now() {
                    ControlFlow::Poll
                } else {
                    ControlFlow::WaitUntil(deadline)
                });
            }
        } else if let Some(state) = self.state.as_mut() {
            let no_online_render = true;
            if no_online_render {
                state.platform.frame_pacer.clear_render_continuation();
            }
            if Self::invisible_spawn_window(&state.platform, &state.frontend) {

                let pass = match state.platform.redraw_gate.next_pass(Instant::now()) {
                    crate::app::match_runtime::redraw_gate::NextPass::Probe => FramePass::Probe,
                    crate::app::match_runtime::redraw_gate::NextPass::Draw => FramePass::Draw,
                };
                let deferred = matches!(
                    Self::render_frame(state, event_loop, None, None, pass),
                    Ok(FrameRenderOutcome::Deferred)
                );
                event_loop.set_control_flow(if deferred {
                    ControlFlow::Poll
                } else {
                    ControlFlow::WaitUntil(Self::match_service_wake(
                        &state.platform.frame_pacer,
                        &state.frontend.screen,
                        &state.match_state,
                        Instant::now(),
                    ))
                });
            } else if state.platform.frame_pacer.render_deferred() {
                event_loop.set_control_flow(ControlFlow::Poll);
                state.platform.window.request_redraw();
            } else if state.platform.window_hidden {
                if Self::match_runs_while_hidden(
                    &state.platform,
                    &state.frontend,
                    &state.match_state,
                ) {

                    if Self::service_match_runtime(state, event_loop, true, true, false)
                        .quit_requested
                    {
                        return;
                    }
                    event_loop.set_control_flow(ControlFlow::WaitUntil(Self::match_service_wake(
                        &state.platform.frame_pacer,
                        &state.frontend.screen,
                        &state.match_state,
                        Instant::now(),
                    )));
                } else {

                    event_loop.set_control_flow(
                        shell_scroll_wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
                    );
                }
            } else if state.platform.redraw_gate.next_pass(Instant::now())
                == crate::app::match_runtime::redraw_gate::NextPass::Probe
            {

                let pass = state
                    .platform
                    .redraw_gate
                    .probe_due(Instant::now())
                    .then(|| Self::render_frame(state, event_loop, None, None, FramePass::Probe));
                match pass {
                    Some(Ok(FrameRenderOutcome::Deferred)) => {
                        event_loop.set_control_flow(ControlFlow::Poll);
                        state.platform.window.request_redraw();
                    }
                    outcome => {
                        if let Some(Err(err)) = outcome {
                            log::error!("Render: {err:#}");
                        }
                        let now = Instant::now();
                        if state.platform.redraw_gate.next_pass(now)
                            == crate::app::match_runtime::redraw_gate::NextPass::Draw
                        {
                            event_loop.set_control_flow(
                                shell_scroll_wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
                            );
                            state.platform.window.request_redraw();
                        } else {

                            let frame_due = Self::next_local_frame_due(
                                &state.platform.frame_pacer,
                                &state.frontend.screen,
                                &state.match_state,
                                now,
                            );
                            let wake = state.platform.redraw_gate.probe_wake(now, frame_due);
                            event_loop.set_control_flow(ControlFlow::WaitUntil(
                                shell_scroll_wake.map_or(wake, |service| service.min(wake)),
                            ));
                        }
                    }
                }
            } else {

                event_loop.set_control_flow(
                    shell_scroll_wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
                );
                state.platform.window.request_redraw();
            }
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.as_mut() {
            crate::app::match_runtime::sim_tick::flush_replay_log(state);
            crate::app::map_picture::stop_for_exit(&mut state.frontend.map_pictures);
            crate::app::mods::left(&mut state.frontend);
        }
        log::logger().flush();

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if let Some(state) = self.state.as_mut()
            && let Some(lost) = state.frontend.graphics_lost.take()
        {
            Self::leave_screen(&mut state.platform, &mut state.audio);
            crate::app::system_dialog::report_graphics_lost(&lost);
        }

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        self.browser_exiting();
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn deferred_capture_clears_render_delay_for_the_next_event_loop_pass() {
        let deadline = Instant::now() + std::time::Duration::from_millis(8);
        let mut not_before = Some(deadline);
        assert!(!capture_render_continues(
            &mut not_before,
            FrameRenderOutcome::Unavailable
        ));
        assert_eq!(not_before, Some(deadline));
        assert!(capture_render_continues(
            &mut not_before,
            FrameRenderOutcome::Deferred
        ));
        assert_eq!(not_before, None);
        assert!(!capture_render_continues(
            &mut not_before,
            FrameRenderOutcome::Presented
        ));
    }

    #[test]
    fn capture_render_deadline_survives_early_service_wakes_and_admits_when_due() {
        use std::time::Duration;

        let mut app = App::default();
        let rendered_at = Instant::now();
        assert_eq!(app.capture_render_wait_until(rendered_at, None), None);

        let deadline = rendered_at + Duration::from_millis(8);
        app.capture_render_not_before = Some(deadline);
        let service = rendered_at + Duration::from_millis(1);
        assert_eq!(
            app.capture_render_wait_until(rendered_at, Some(service)),
            Some(service)
        );
        assert_eq!(app.capture_render_wait_until(service, None), Some(deadline));
        assert_eq!(app.capture_render_not_before, Some(deadline));
        assert_eq!(app.capture_render_wait_until(deadline, None), None);
        assert_eq!(
            app.capture_render_wait_until(deadline + Duration::from_secs(1), None),
            None
        );
    }
}
