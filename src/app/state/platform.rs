use winit::dpi::PhysicalSize;
use winit::window::UserAttentionType;

use super::PlatformWindow;

use crate::app::frontend::startup_options::ScreenSize;
use crate::app::match_runtime::frame_pacer::LocalFramePacer;

pub(crate) struct PlatformState {
    pub(crate) window: PlatformWindow,

    pub(crate) cursor_confined: bool,

    pub(crate) pointer_held: bool,

    pub(crate) pointer_in_client: bool,

    pub(crate) os_cursor_visible: Option<bool>,

    pub(crate) hardware_cursor: crate::app::input::hardware_cursor::HardwareCursor,

    pub(crate) live_modifiers: winit::keyboard::ModifiersState,

    pub(crate) held_modifier_keys: crate::app::input::hotkeys::HeldModifierKeys,

    pub(crate) ime: crate::app::input::ime::ImeState,

    pub(crate) touch_send: bool,

    pub(crate) window_active: bool,

    pub(crate) pause_on_focus_loss: bool,

    pub(crate) window_hidden: bool,

    pub(crate) attention_requested: bool,

    pub(crate) frame_pacer: LocalFramePacer,

    pub(crate) redraw_gate: crate::app::match_runtime::redraw_gate::RedrawGate,

    pub(crate) window_events_held: bool,

    pub(crate) game_config: Option<crate::util::config::GameConfig>,

    pub(crate) capture_client_size: Option<PhysicalSize<u32>>,

    pub(crate) capture_presentation: CapturePresentation,

    pub(crate) capture_uses_player_options: bool,

    pub(crate) recenter_windowed: bool,

    pub(crate) launch_window_size: ScreenSize,

    pub(crate) launch_window_owed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CapturePresentation {
    pub(crate) zoom: crate::ui::main_menu_dialogs::options::Zoom,
    pub(crate) sidebar: crate::ui::main_menu_dialogs::options::SidebarSize,
    pub(crate) hd_radar: bool,
    pub(crate) smooth_sidebar: bool,

    pub(crate) map_picture: bool,
}

impl Default for CapturePresentation {
    fn default() -> Self {
        Self {
            zoom: crate::ui::main_menu_dialogs::options::Zoom::Percent(100),
            sidebar: crate::ui::main_menu_dialogs::options::SidebarSize::Normal,
            hd_radar: false,
            smooth_sidebar: false,
            map_picture: false,
        }
    }
}

impl PlatformState {
    pub(crate) fn new(
        window: PlatformWindow,
        game_config: Option<crate::util::config::GameConfig>,
        capture_client_size: Option<PhysicalSize<u32>>,
        capture_uses_player_options: bool,
        launch_window_size: ScreenSize,
    ) -> Self {
        let pause_on_focus_loss = game_config
            .as_ref()
            .is_some_and(|config| config.gameplay.pause_on_focus_loss);
        Self {
            window,
            cursor_confined: false,
            pointer_held: false,
            pointer_in_client: true,
            os_cursor_visible: None,
            hardware_cursor: Default::default(),
            live_modifiers: winit::keyboard::ModifiersState::empty(),
            held_modifier_keys: Default::default(),
            ime: Default::default(),
            touch_send: true,
            window_active: true,
            pause_on_focus_loss,
            window_hidden: false,
            attention_requested: false,
            frame_pacer: LocalFramePacer::new(),
            redraw_gate: crate::app::match_runtime::redraw_gate::RedrawGate::from_environment(),
            window_events_held: false,
            game_config,
            capture_client_size,
            capture_presentation: CapturePresentation::default(),
            capture_uses_player_options,
            recenter_windowed: false,
            launch_window_size,
            launch_window_owed: false,
        }
    }

    pub(crate) fn movie_activity(
        &self,
        session: Option<crate::app::match_runtime::session::SessionMode>,
    ) -> crate::app::movie_playback::MovieActivity {
        crate::app::movie_playback::MovieActivity::for_window(
            self.window_active,
            self.window_hidden,
            self.pause_on_focus_loss,
            session,
        )
    }

    pub(crate) fn owns_pointer(&self) -> bool {
        self.pointer_in_client && self.window_active
    }

    pub(crate) fn confines_pointer(&self) -> bool {
        self.pointer_held && self.window_active
    }

    pub(crate) fn capture_choices(&self) -> Option<&CapturePresentation> {
        self.capture_client_size
            .is_some()
            .then_some(&self.capture_presentation)
    }

    pub(crate) fn translucent_fog_enabled(&self) -> bool {
        self.game_config
            .as_ref()
            .is_some_and(|config| config.graphics.translucent_fog)
    }

    pub(crate) fn request_attention(&mut self, until_back: bool) {
        if self.window_active {
            return;
        }
        let kind = if until_back {
            UserAttentionType::Critical
        } else {
            UserAttentionType::Informational
        };
        log::info!("Asked for the player's attention ({kind:?})");
        self.window.request_user_attention(Some(kind));
        self.attention_requested = true;
    }

    pub(crate) fn clear_attention(&mut self) {
        if std::mem::take(&mut self.attention_requested) {
            self.window.request_user_attention(None);
        }
    }
}
