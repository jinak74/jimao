use crate::app::AppState;
use crate::ui::shell::geom::RectPx;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::Ime;

pub(crate) const COMPOSITION_RGB: [u8; 3] = [0x9F, 0x9F, 0x00];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImeTarget {
    InGameChat,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    JolRoomChat,
    #[cfg(not(target_os = "android"))]
    ChooseMapSearch,
    #[cfg(not(target_os = "android"))]
    MainMenuConversionName,
    #[cfg(not(target_os = "android"))]
    InGameConversionName,

    #[cfg(target_os = "android")]
    Gui,
}

#[derive(Debug, Default)]
pub(crate) struct ImeState {

    allowed: bool,
    target: Option<ImeTarget>,

    composition: Vec<u16>,

    cursor: usize,

    area: Option<RectPx>,

    #[cfg(target_os = "android")]
    android_text: String,

    #[cfg(target_os = "android")]
    android_target: Option<ImeTarget>,

    #[cfg(target_os = "android")]
    android_reseed: u8,

    #[cfg(target_os = "android")]
    android_synced: bool,

    #[cfg(target_os = "android")]
    android_secret: Option<bool>,
}

impl ImeState {

    pub(crate) fn composition(&self, target: ImeTarget) -> Option<(&[u16], usize)> {
        (self.target == Some(target) && !self.composition.is_empty())
            .then_some((self.composition.as_slice(), self.cursor))
    }

    pub(crate) fn open_composition(&self) -> Option<(&[u16], usize)> {
        let target = self.target?;
        self.composition(target)
    }

    pub(crate) fn composing(&self) -> bool {
        !self.composition.is_empty()
    }

    fn cancel(&mut self) {
        self.composition.clear();
        self.cursor = 0;
    }
}

fn target(state: &AppState) -> Option<(ImeTarget, RectPx)> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    if let Some(rect) = crate::app::jol_gui::chat_ime_rect(state) {
        return Some((ImeTarget::JolRoomChat, rect));
    }
    if state.frontend.main_menu_dialog_open()
        || crate::app::frontend::preview_zoom::is_open(&state.frontend.preview_zoom)
    {
        return None;
    }
    #[cfg(not(target_os = "android"))]
    {
        edit_target(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.process_assets,
            &state.persistence,
        )
    }
    #[cfg(target_os = "android")]
    {
        edit_target(state)
    }
}

#[cfg(not(target_os = "android"))]
fn edit_target(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    persistence: &crate::app::persistence::PersistenceState,
) -> Option<(ImeTarget, RectPx)> {
    use crate::app::input::precedence::{InputLayer, ScreenPage};
    use crate::app::{App, GameScreen};
    use crate::render::shell_text::{ScissorRect, TextRect};
    use crate::ui::pause_menu::InGameMenuState;

    let saved_browser = match frontend.screen {
        GameScreen::MainMenu => frontend.load_saved_game.as_ref(),
        GameScreen::InGame => match_state.match_presentation.saved_game_browser.as_ref(),
        _ => None,
    };
    if let Some(browser) = saved_browser.filter(|browser| browser.is_naming_conversion()) {
        if !browser.edit().focused {
            return None;
        }
        let (target, layout) = match crate::app::input::precedence::input_layer(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
        ) {
            InputLayer::Screen(ScreenPage::LoadSavedGame) => (
                ImeTarget::MainMenuConversionName,
                crate::app::frontend::shell_layout::load_saved_game_layout(&renderer.gpu, frontend)
                    .browser,
            ),
            InputLayer::Screen(ScreenPage::InGameShell(InGameMenuState::SavedGame(_))) => (
                ImeTarget::InGameConversionName,
                App::saved_game_layout(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    persistence,
                    browser.mode,
                )?,
            ),
            _ => return None,
        };
        let rect = layout.name_edit?;

        let rect = match crate::app::presentation::window_ui::shell_raster(
            platform,
            renderer,
            &frontend.screen,
            &match_state.match_presentation,
            persistence,
            true,
        ) {
            Some(raster) => {
                let at = ScissorRect::of(TextRect::of(rect), raster);
                RectPx::new(at.x as i32, at.y as i32, at.w as i32, at.h as i32)
            }
            None => rect,
        };
        return Some((target, rect));
    }
    [
        (
            ImeTarget::InGameChat,
            crate::app::input::messages::ime_edit_rect(
                renderer,
                &frontend.screen,
                &match_state.match_presentation,
            ),
        ),
        (
            ImeTarget::ChooseMapSearch,
            crate::app::App::choose_map_search_ime_rect(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            ),
        ),
    ]
    .into_iter()
    .find_map(|(target, rect)| rect.map(|rect| (target, rect)))
}

#[cfg(target_os = "android")]
fn edit_target(state: &AppState) -> Option<(ImeTarget, RectPx)> {
    if let Some(rect) = crate::app::input::messages::ime_edit_rect(
        &state.renderer,
        &state.frontend.screen,
        &state.match_state.match_presentation,
    ) {
        return Some((ImeTarget::InGameChat, rect));
    }
    if let Some((screen, edit)) = gui_edit(state)
        && (!screen.needs_tap() || gui_armed(state))
    {
        return Some((ImeTarget::Gui, edit.rect));
    }
    None
}

pub(crate) fn sync(state: &mut AppState) {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    for ime in crate::web::ime::take_events() {
        event(state, ime);
    }
    let found = target(state);
    let target = found.map(|(target, _)| target);
    let platform = &mut state.platform;
    let ime = &mut platform.ime;
    if ime.target != target && target.is_none() {
        crate::util::android_ime::clear_armed();
    }
    if ime.target != target {
        log::info!("IME target {target:?}");
        ime.cancel();
        ime.target = target;
    }
    if ime.allowed != target.is_some() {
        ime.allowed = target.is_some();
        ime.area = None;
        platform.window.set_ime_allowed(ime.allowed);
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        crate::web::ime::set_allowed(ime.allowed);
    }
    if let Some((_, rect)) = found
        && ime.area != Some(rect)
    {
        ime.area = Some(rect);
        platform.window.set_ime_cursor_area(
            PhysicalPosition::new(rect.x, rect.y),
            PhysicalSize::new(rect.w.max(1) as u32, rect.h.max(1) as u32),
        );
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        crate::web::ime::set_area(rect.x, rect.y, rect.w.max(1) as u32, rect.h.max(1) as u32);
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    if ime.allowed {
        crate::web::ime::keep_focus();
    }
    #[cfg(target_os = "android")]
    android::sync(state, target);
}

#[cfg(target_os = "android")]
pub(crate) fn keyboard_active(state: &AppState) -> bool {
    state.platform.ime.allowed
}

#[cfg(target_os = "android")]
struct GuiEdit {
    text: String,

    caret: usize,

    rect: RectPx,

    secret: bool,
}

#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GuiScreen {
    Skirmish,

    Setups,
    ChooseMap,

    LoadSavedGame,

    InGameSavedGame,

    ModName,
}

#[cfg(target_os = "android")]
impl GuiScreen {

    fn needs_tap(self) -> bool {
        matches!(self, Self::Skirmish | Self::ChooseMap)
    }
}

#[cfg(target_os = "android")]
fn gui_screen(state: &AppState) -> Option<(GuiScreen, &jimao_gui::Gui)> {
    use crate::app::input::precedence::{InputLayer, ScreenPage, input_layer};
    use crate::ui::pause_menu::InGameMenuState;
    let shell = &state.frontend.shell_controller;

    let chooser = state
        .frontend
        .skirmish_shell_state
        .choose_map_modal
        .as_ref()
        .is_some_and(|modal| modal.message_box.is_none() && !modal.is_hidden());
    match input_layer(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        &state.persistence,
    ) {
        InputLayer::Screen(ScreenPage::Skirmish) if chooser => {
            Some((GuiScreen::ChooseMap, shell.gui()))
        }

        InputLayer::Screen(ScreenPage::Skirmish)
            if state.frontend.skirmish_shell_state.setups_browser.is_some() =>
        {
            let browser = state
                .frontend
                .skirmish_shell_state
                .setups_browser
                .as_ref()?;
            Some((GuiScreen::Setups, browser.ime_ui().gui()))
        }
        InputLayer::Screen(ScreenPage::Skirmish)
            if state
                .frontend
                .skirmish_shell_state
                .saved_seed_browser
                .is_some() =>
        {
            let browser = state
                .frontend
                .skirmish_shell_state
                .saved_seed_browser
                .as_ref()?;
            Some((GuiScreen::Setups, browser.ime_ui().gui()))
        }
        InputLayer::Screen(ScreenPage::Skirmish) => Some((GuiScreen::Skirmish, shell.gui())),
        InputLayer::Screen(ScreenPage::Mods) if state.frontend.mods.name_dialog.is_some() => {
            Some((GuiScreen::ModName, shell.gui()))
        }
        InputLayer::Screen(ScreenPage::LoadSavedGame) => Some((
            GuiScreen::LoadSavedGame,
            state.frontend.load_saved_game.as_ref()?.ui.gui(),
        )),
        InputLayer::Screen(ScreenPage::InGameShell(InGameMenuState::SavedGame(_))) => Some((
            GuiScreen::InGameSavedGame,
            state
                .match_state
                .match_presentation
                .saved_game_browser
                .as_ref()?
                .ui
                .gui(),
        )),
        _ => None,
    }
}

#[cfg(target_os = "android")]
fn focused_edit(gui: &jimao_gui::Gui) -> Option<GuiEdit> {
    use jimao_gui::{NodeKind, Prop, Value};
    let node = gui.focus()?;
    if gui.tree().kind(node).ok()? != NodeKind::Edit {
        return None;
    }
    let text = match gui.get(node, Prop::Text).ok().flatten() {
        Some(Value::Text(text)) => text.clone(),
        _ => String::new(),
    };
    let caret = match gui.get(node, Prop::Caret).ok().flatten() {
        Some(Value::Int(caret)) => usize::try_from(*caret).unwrap_or(0),
        _ => text.chars().count(),
    };
    let rect = gui.tree().screen_rect(node).ok()?;
    let secret = matches!(
        gui.get(node, Prop::Password).ok().flatten(),
        Some(Value::Bool(true))
    );
    Some(GuiEdit {
        text,
        caret,
        rect: RectPx::new(rect.x, rect.y, rect.w, rect.h),
        secret,
    })
}

#[cfg(target_os = "android")]
fn gui_edit(state: &AppState) -> Option<(GuiScreen, GuiEdit)> {
    let (screen, gui) = gui_screen(state)?;
    Some((screen, focused_edit(gui)?))
}

#[cfg(target_os = "android")]
fn gui_armed(state: &AppState) -> bool {
    let shell = &state.frontend.skirmish_shell_state;
    let controller = gui_screen(state).and_then(|(screen, _)| match screen {
        GuiScreen::Setups => shell
            .setups_browser
            .as_ref()
            .map(|browser| browser.ime_ui())
            .or_else(|| {
                shell
                    .saved_seed_browser
                    .as_ref()
                    .map(|browser| browser.ime_ui())
            }),
        _ => None,
    });
    let armed = |id: u16| crate::util::android_ime::armed(id);
    let by_screen = gui_screen(state).map(|(screen, _)| match screen {
        GuiScreen::Setups => controller
            .and_then(|controller| controller.top_id())
            .map(|dialog| armed(dialog.0)),

        _ => None,
    });
    by_screen.flatten().unwrap_or_else(|| {
        state
            .frontend
            .shell_controller
            .top_id()
            .is_some_and(|dialog| armed(dialog.0))
    })
}

#[cfg(target_os = "android")]
fn gui_key(state: &mut AppState, code: Option<winit::keyboard::KeyCode>, text: Option<&str>) {
    let Some((screen, _)) = gui_screen(state) else {
        return;
    };
    match screen {

        GuiScreen::Skirmish => {

            let code = code.unwrap_or(winit::keyboard::KeyCode::Enter);
            crate::app::App::handle_skirmish_shell_key_input(
                &state.platform,
                &state.renderer.bit_font,
                &mut state.frontend,
                code,
                text,
            );
        }
        GuiScreen::Setups => {
            if state.frontend.skirmish_shell_state.setups_browser.is_some() {
                crate::app::App::handle_skirmish_setups_key(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    code,
                    text,
                );
            } else {
                crate::app::App::handle_saved_seed_browser_key(
                    state.platform.game_config.as_ref(),
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.match_state,
                    &mut state.process_assets,
                    &mut state.audio.sfx_player,
                    code,
                    text,
                );
            }
        }
        GuiScreen::ChooseMap => match code {
            Some(winit::keyboard::KeyCode::Backspace) => {
                crate::app::App::choose_map_search_backspace(state);
            }
            _ => {
                if let Some(text) = text {
                    crate::app::App::choose_map_search_text(
                        &state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &state.match_state,
                        &state.persistence,
                        text,
                    );
                }
            }
        },
        GuiScreen::LoadSavedGame => crate::app::App::handle_load_saved_game_key(state, code, text),
        GuiScreen::InGameSavedGame => crate::app::App::saved_game_key(state, code, text),
        GuiScreen::ModName => crate::app::App::name_dialog_input(state, code, text),
    }
}

#[cfg(target_os = "android")]
mod android {
    use super::*;

    fn seed(state: &AppState, focused: ImeTarget) -> Option<(String, usize, bool)> {
        match focused {
            ImeTarget::InGameChat => crate::app::input::messages::ime_edit_state(state)
                .map(|(text, caret)| (text, caret, false)),
            ImeTarget::JolRoomChat => crate::app::jol_gui::chat_edit_state(state)
                .map(|(text, caret)| (text, caret, false)),
            ImeTarget::Gui => {
                let (_, edit) = gui_edit(state)?;
                Some((edit.text, edit.caret, edit.secret))
            }
        }
    }

    pub(super) fn sync(state: &mut AppState, target: Option<ImeTarget>) {
        let Some(focused) = target else {

            let was_editing = state.platform.ime.android_target.take().is_some();
            if was_editing {
                crate::util::android_ime::hide();
            }
            let ime = &mut state.platform.ime;
            ime.android_text.clear();
            ime.android_reseed = 0;
            ime.android_synced = false;
            ime.android_secret = None;
            return;
        };
        let Some((text, cursor, secret)) = seed(state, focused) else {
            return;
        };

        if state.platform.ime.android_secret != Some(secret) {
            state.platform.ime.android_secret = Some(secret);
            crate::util::android_ime::set_secret(secret);
        }

        if crate::util::android_ime::take_show_request() {
            crate::util::android_ime::set_state(&text, cursor);
            let ime = &mut state.platform.ime;
            ime.android_text = text;
            ime.android_target = Some(focused);
            ime.android_reseed = 8;
            ime.android_synced = false;
            crate::util::android_ime::show();
            return;
        }
        if state.platform.ime.android_target != Some(focused) {
            crate::util::android_ime::set_state(&text, cursor);
            let ime = &mut state.platform.ime;
            ime.android_text = text;
            ime.android_target = Some(focused);
            ime.android_reseed = 8;
            ime.android_synced = false;
            crate::util::android_ime::show();
            return;
        }

        if !state.platform.ime.android_synced {
            let current = crate::util::android_ime::state();
            if current.text == state.platform.ime.android_text {
                state.platform.ime.android_synced = true;
                return;
            }
            if state.platform.ime.android_reseed > 0 {
                state.platform.ime.android_reseed -= 1;
                crate::util::android_ime::set_state(&state.platform.ime.android_text, cursor);
                crate::util::android_ime::show();
                return;
            }
            state.platform.ime.android_text = current.text;
            state.platform.ime.android_synced = true;
            return;
        }
        let current = crate::util::android_ime::state();

        let units: Vec<u16> = current.text.encode_utf16().collect();
        let (committed, preedit) =
            crate::util::android_ime::split_composition(&units, current.compose, current.cursor);
        let committed = String::from_utf16_lossy(&committed);
        state.platform.ime.composition = preedit
            .as_ref()
            .map(|(text, _)| text.clone())
            .unwrap_or_default();
        state.platform.ime.cursor = preedit.as_ref().map_or(0, |(_, caret)| *caret);
        if committed == state.platform.ime.android_text && (preedit.is_some() || committed == text)
        {
            return;
        }
        if committed != state.platform.ime.android_text {
            let (removed, inserted) =
                crate::util::android_ime::edit_of(&state.platform.ime.android_text, &committed);
            state.platform.ime.android_text = committed;

            let backspaces = match focused {
                ImeTarget::Gui | ImeTarget::JolRoomChat => removed,
                ImeTarget::InGameChat => {
                    text.chars().rev().take(removed).map(char::len_utf16).sum()
                }
            };
            for _ in 0..backspaces {
                backspace(state, focused);
            }
            if !inserted.is_empty() {
                commit(state, &inserted);
            }
        }

        if preedit.is_none()
            && let Some((text, cursor, _)) = seed(state, focused)
            && let Some(resync) =
                crate::util::android_ime::resync_to(&text, &state.platform.ime.android_text)
        {
            crate::util::android_ime::set_state(&text, cursor);
            state.platform.ime.android_text = resync;
        }
    }

    fn backspace(state: &mut AppState, focused: ImeTarget) {
        match focused {
            ImeTarget::InGameChat => crate::app::input::chat::backspace(state),
            ImeTarget::Gui => gui_key(state, Some(winit::keyboard::KeyCode::Backspace), None),
            ImeTarget::JolRoomChat => crate::app::jol_gui::chat_backspace(state),
        }
    }
}

pub(crate) fn event(state: &mut AppState, event: Ime) {
    match event {
        Ime::Preedit(text, cursor) => {
            let ime = &mut state.platform.ime;
            ime.composition = text.encode_utf16().collect();

            ime.cursor = cursor
                .and_then(|(start, _)| text.get(..start))
                .map_or(ime.composition.len(), |prefix| {
                    prefix.encode_utf16().count()
                });
            if target(state).is_some_and(|(target, _)| target == ImeTarget::InGameChat) {
                crate::app::input::chat::composition_changed(
                    &state.platform.ime,
                    &mut state.match_state,
                );
            }
        }
        Ime::Commit(text) => {
            state.platform.ime.cancel();
            commit(state, &text);
        }
        Ime::Disabled => state.platform.ime.cancel(),
        Ime::Enabled => {}
    }
    state.platform.window.request_redraw();
}

fn commit(state: &mut AppState, text: &str) {
    match target(state).map(|(target, _)| target) {
        Some(ImeTarget::InGameChat) => crate::app::input::chat::commit_text(state, text),
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        Some(ImeTarget::JolRoomChat) => crate::app::jol_gui::chat_text(state, text),
        #[cfg(not(target_os = "android"))]
        Some(ImeTarget::ChooseMapSearch) => {
            crate::app::App::choose_map_search_text(
                &state.platform,
                &state.renderer,
                &mut state.frontend,
                &state.match_state,
                &state.persistence,
                text,
            );
        }
        #[cfg(not(target_os = "android"))]
        Some(ImeTarget::MainMenuConversionName) => {
            crate::app::App::handle_load_saved_game_key(state, None, Some(text));
        }
        #[cfg(not(target_os = "android"))]
        Some(ImeTarget::InGameConversionName) => {
            crate::app::App::saved_game_key(state, None, Some(text))
        }
        #[cfg(target_os = "android")]
        Some(ImeTarget::Gui) => gui_key(state, None, Some(text)),
        None => {}
    }
}
