use winit::event::KeyEvent;
use winit::keyboard::{KeyCode, PhysicalKey};

use super::{App, AppState};
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_transition;
use crate::app::frontend::state::FrontendState;
use crate::app::frontend::state::{ShellMessageBox, ShellMessageBoxPurpose};
use crate::app::input::precedence::ScreenPage;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::ui::main_menu_dialogs::{OptionsDialogState, shell_menu};
use crate::ui::shell::controller::gui_input;
use crate::ui::shell::keyboard::KeyboardParent;

impl App {

    pub(super) fn shell_menu_key(
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        launcher_audio_available: bool,
        options_profile: &RetailOptionsProfile,
        event: &KeyEvent,
        screen: ScreenPage,
    ) -> bool {
        if event.physical_key != PhysicalKey::Code(KeyCode::Escape)
            || !event.state.is_pressed()
            || event.repeat
            || frontend.shell_message_box.is_some()
            || shell_transition::current_shell_slide_target(frontend, match_state).is_none()
            || !Self::page_leaves_escape(frontend, screen)
        {
            return false;
        }

        let escape = gui_input(Some(KeyCode::Escape), false, event.text.as_deref());
        let controller = &mut frontend.shell_controller;
        if escape.is_some_and(|escape| controller.on_input(escape)) {
            return true;
        }

        controller.discard_cancelled();
        Self::open_shell_menu(
            platform,
            renderer,
            frontend,
            process_assets,
            launcher_audio_available,
            options_profile,
        );
        true
    }

    fn page_leaves_escape(frontend: &FrontendState, screen: ScreenPage) -> bool {
        match screen {
            ScreenPage::MainMenu
            | ScreenPage::MoviesAndCredits
            | ScreenPage::MovieList
            | ScreenPage::Mods
            | ScreenPage::Campaign => true,
            ScreenPage::LoadSavedGame => {
                Self::load_saved_game_leaves_escape(frontend.load_saved_game.as_ref())
            }
            ScreenPage::Skirmish => {
                Self::skirmish_leaves_escape(&frontend.skirmish_shell_state)
            }
            _ => false,
        }
    }

    fn open_shell_menu(
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        process_assets: &ProcessAssets,
        launcher_audio_available: bool,
        options_profile: &RetailOptionsProfile,
    ) {

        Self::ensure_skirmish_shell_chrome(renderer, frontend, process_assets, options_profile);
        if frontend.skirmish_shell_chrome.is_none() {
            return;
        }
        let csf = |key: &str, fallback: &str| process_assets.csf_label(key, fallback);
        let shell_box = shell_menu(&csf);
        let settings = Box::new(Self::launcher_options_from_state(
            platform,
            &renderer.performance_overlay,
            frontend.shell_route,
            process_assets,
            launcher_audio_available,
            options_profile,
        ));
        Self::open_shell_message_box(
            &platform.window,
            renderer,
            frontend,
            process_assets,
            options_profile,
            shell_box,
            ShellMessageBoxPurpose::ShellMenu(settings),
        );
    }

    pub(super) fn shell_menu_pointer(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
        pressed: Option<bool>,
    ) -> bool {
        let size = shell_layout::shell_screen_size(&renderer.gpu);
        let Some(settings) = frontend
            .shell_message_box
            .as_mut()
            .and_then(ShellMessageBox::menu_settings_mut)
        else {
            return false;
        };
        let layout = shell_layout::shell_menu_settings_layout(size, &renderer.bit_font);
        let (x, y) = match_state.input.cursor_px();
        let list_open = settings.shell_list_open();
        match pressed {
            Some(true) => settings.shell_mouse_down(x, y, &layout),
            Some(false) => settings.shell_mouse_up(x, y, &layout),
            None => settings.shell_mouse_move(x, y, &layout),
        }
        Self::run_shell_menu_settings(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        );
        list_open && pressed == Some(true)
    }

    pub(super) fn close_shell_menu_list(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
    ) -> bool {
        if !Self::shell_menu_settings(&mut frontend.shell_message_box)
            .is_some_and(|settings| settings.shell_close_list())
        {
            return false;
        }
        Self::run_shell_menu_settings(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        );
        true
    }

    fn shell_menu_settings(
        message_box: &mut Option<ShellMessageBox>,
    ) -> Option<&mut OptionsDialogState> {
        message_box
            .as_mut()
            .and_then(ShellMessageBox::menu_settings_mut)
    }

    fn run_shell_menu_settings(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        process_assets: &mut ProcessAssets,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
    ) {
        let Some(settings) = Self::shell_menu_settings(&mut frontend.shell_message_box) else {
            return;
        };
        let output = settings.drain_output();
        if Self::run_launcher_options_events(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            output.cues,
            output.events,
        ) {
            let csf = |key: &str, fallback: &str| process_assets.csf_label(key, fallback);
            let shell_box = shell_menu(&csf);
            let option_labels = Self::launcher_options_labels(frontend.shell_route, process_assets);
            if let Some(message_box) = frontend.shell_message_box.as_mut() {
                message_box.shell_box = shell_box;
                if let Some(settings) = message_box.menu_settings_mut() {
                    settings.set_labels(option_labels);
                }
            }
            crate::app::persistence::options::persist_options_profile(
                platform,
                &persistence.options_profile,
            );
        }
    }

    pub(super) fn shell_menu_follow_full_screen(
        platform: &PlatformState,
        shell_message_box: &mut Option<ShellMessageBox>,
        options_profile: &RetailOptionsProfile,
        full_screen: bool,
        changed: bool,
    ) {
        let Some(settings) = Self::shell_menu_settings(shell_message_box) else {
            return;
        };
        settings.sync_full_screen(full_screen);
        if changed {
            crate::app::persistence::options::persist_options_profile(platform, options_profile);
        }
    }

    pub(crate) fn shell_menu_follow_performance_stats(
        message_box: &mut Option<ShellMessageBox>,
        shown: bool,
    ) {
        if let Some(settings) = Self::shell_menu_settings(message_box) {
            settings.sync_performance_stats(shown);
        }
    }

    pub(super) fn answer_shell_menu(state: &mut AppState, answer: usize) {
        match answer {
            0 => match shell_transition::current_shell_slide_target(
                &state.frontend,
                &state.match_state,
            ) {
                Some(kind) => {
                    Self::leave_shell_dialog(state, kind, |state| {
                        App::open_launcher_options_dialog(
                            &state.platform,
                            &state.renderer,
                            &mut state.frontend,
                            &state.process_assets,
                            &state.audio,
                            &state.persistence.options_profile,
                        )
                    });
                }
                None => Self::open_launcher_options_dialog(
                    &state.platform,
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &state.audio,
                    &state.persistence.options_profile,
                ),
            },
            2 => {
                Self::prepare_shell_terminal_exit(state);
                Self::confirm_quit(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &state.persistence,
                );
            }
            _ => {}
        }
    }

    pub(crate) fn close_shell_menu_at_launch(state: &mut AppState) {
        if state
            .frontend
            .keyboard_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.parent == KeyboardParent::Launcher)
        {
            crate::app::input::keyboard::prepare_terminal_exit(state);
        }
        Self::close_launcher_options_terminal(
            &mut state.platform,
            &state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &mut state.persistence,
        );
        if state
            .frontend
            .shell_message_box
            .as_ref()
            .is_some_and(ShellMessageBox::keeps_page)
        {
            Self::close_shell_message_box_from_controller(&mut state.frontend);
        }
    }
}
