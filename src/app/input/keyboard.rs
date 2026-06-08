use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::state::FrontendState;
use crate::app::input::hotkeys::{self, BindingAssignmentError, catalog::registered_commands};
#[cfg(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android"
))]
use crate::app::keyboard_shim::KeyEventExtModifierSupplement;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::{App, AppState, PlatformState};
use crate::assets::csf_file::CsfFile;
use crate::ui::shell::keyboard::*;
use crate::ui::shell::page::PageEvent;
use crate::util::time::Instant;
use jimao_gui::{Prop, Value};
use winit::event::{ElementState, KeyEvent, MouseButton};
use winit::keyboard::{Key, KeyCode, KeyLocation, NamedKey};
#[cfg(not(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android"
)))]
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

pub(crate) struct InGameKeyEdge<'a> {
    pub physical: KeyCode,
    pub logical: &'a Key,
    pub unmodified: &'a Key,
    pub location: KeyLocation,
    pub state: ElementState,
    pub repeat: bool,

    pub text: Option<&'a str>,
}

pub(crate) fn in_game_key_edge(
    state: &mut AppState,
    edge: InGameKeyEdge<'_>,
    paused_at_event: bool,
) {

    if state
        .match_state
        .input
        .camera_scroll_keys
        .release(edge.physical)
    {
        state.match_state.input.keys_held.remove(&edge.physical);
    }

    if !edge.state.is_pressed() {
        crate::app::input::ferry::via_key_edge(
            &state.frontend,
            &mut state.match_state,
            edge.physical,
            false,
        );
        state
            .match_state
            .input
            .formation_line
            .release_key(edge.physical);
    }

    if crate::app::state::active_rules(&state.frontend, &state.match_state)
        .is_some_and(|rules| rules.npatch_fixes())
        && !edge.state.is_pressed()
    {
        state.match_state.input.keys_held.remove(&edge.physical);
        if let Some(scroll_key) = hotkeys::physical_scroll_key(edge.physical) {
            state.match_state.input.keys_held.remove(&scroll_key);
        }
    }

    if crate::app::input::chat::key_edge(state, &edge) {
        if !edge.state.is_pressed() {
            state.match_state.input.keys_held.remove(&edge.physical);
            if let Some(scroll_key) = hotkeys::physical_scroll_key(edge.physical) {
                state.match_state.input.keys_held.remove(&scroll_key);
            }
        }
        return;
    }

    if !hotkeys::input_admitted_while_paused(paused_at_event, edge.logical) {
        return;
    }
    let is_escape = matches!(edge.logical, Key::Named(NamedKey::Escape));
    let locked = crate::app::input::campaign_input::is_locked(&state.match_state);

    let binding_key = hotkeys::binding_logical_key(edge.logical, edge.unmodified, edge.location);
    let mut resolution = state.match_state.input.hotkey_bindings.resolve_event(
        binding_key,
        edge.location,
        state.match_state.input.hotkey_modifiers,
    );

    if locked && is_escape {
        resolution = hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::Options);
    }

    if state.match_state.input.ferry.armed()
        && !locked
        && !paused_at_event
        && resolution == hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::PlanningMode)
    {
        if edge.state.is_pressed() {
            crate::app::input::ferry::via_key_edge(
                &state.frontend,
                &mut state.match_state,
                edge.physical,
                true,
            );
        }
        return;
    }
    let owned_planning_release =
        !edge.state.is_pressed() && state.match_state.input.planning.owns_key(edge.physical);
    if owned_planning_release || !locked || is_escape {
        let planning_consumed = crate::app::input::planning_mode::key_edge(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &state.persistence,
            resolution,
            edge.physical,
            edge.state,
            edge.repeat,
        );
        let consumed = planning_consumed
            || crate::app::input::dispatch::handle_type_select_key_edge(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.persistence,
                resolution,
                edge.physical,
                edge.state,
                edge.repeat,
            );

        if edge.state.is_pressed()
            && !consumed
            && !locked
            && !paused_at_event
            && resolution
                == hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::FormationLine)
        {
            state
                .match_state
                .input
                .formation_line
                .press_key(edge.physical);
        }
        if edge.state.is_pressed() && !edge.repeat && !consumed {
            crate::app::input::dispatch::handle_hotkey_pressed(state, resolution, edge.physical);
        }
    }

    if paused_at_event {
        return;
    }
    if edge.state.is_pressed() {
        if let Some(scroll_key) = hotkeys::camera_command_key(resolution)
            && !locked
        {
            state
                .match_state
                .input
                .camera_scroll_keys
                .press(edge.physical, scroll_key);
            state.match_state.input.keys_held.insert(edge.physical);
        } else if let Some(scroll_key) = hotkeys::fallback_scroll_key(resolution)
            && !locked
        {
            state.match_state.input.keys_held.insert(scroll_key);
        } else if hotkeys::physical_scroll_key(edge.physical).is_none() {
            state.match_state.input.keys_held.insert(edge.physical);
        }
    } else {

        state.match_state.input.keys_held.remove(&edge.physical);
        if let Some(scroll_key) = hotkeys::fallback_scroll_key(resolution)
            .or_else(|| hotkeys::physical_scroll_key(edge.physical))
        {
            state.match_state.input.keys_held.remove(&scroll_key);
        }
    }
}

pub(crate) fn layout(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<KeyboardLayout> {
    layout_and_pointer(platform, renderer, frontend, match_state, persistence)
        .map(|(layout, _)| layout)
}

fn layout_and_pointer(
    _platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    _persistence: &PersistenceState,
) -> Option<(KeyboardLayout, (i32, i32))> {
    frontend.keyboard_dialog.as_ref()?;
    let config = &renderer.gpu.config;
    let (x, y) = match_state.input.cursor_position();
    Some((
        KeyboardLayout::headquarters(config.width as i32, config.height as i32),
        (x.round() as i32, y.round() as i32),
    ))
}

pub(crate) fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<KeyboardLayout> {
    let layout = layout(platform, renderer, frontend, match_state, persistence)?;
    let dialog = frontend.keyboard_dialog.as_ref()?;
    let catalog = registered_commands();
    let bindings = &match_state.input.hotkey_bindings;
    let selected = dialog
        .selected()
        .and_then(|row| dialog.rows.get(row).copied());
    let shortcut = selected
        .and_then(|row| catalog.get(dialog.commands[row].command_index))
        .map(|metadata| {
            bindings
                .first_key(metadata.command)
                .map(key_name)
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let owner = bindings
        .command_at(dialog.captured)
        .filter(|_| dialog.current_owner_visible)
        .and_then(|owner| {
            dialog.commands.iter().position(|row| {
                catalog
                    .get(row.command_index)
                    .is_some_and(|metadata| metadata.command == owner)
            })
        });
    let capture = key_name(dialog.captured);
    let error = dialog.error.map(label);
    let dialog = frontend.keyboard_dialog.as_mut()?;
    let rows = Value::Rect(layout.category_rows(dialog.categories.len()));
    dialog.ui.set_scale(layout.scale);
    let KeyboardState {
        ui,
        commands,
        categories,
        category,
        title,
        ..
    } = dialog;
    super::dialog_page::sync_dialog(
        ui,
        KEYBOARD_PAGE.dialog,

        || jimao_gui::NodeSpec::new(jimao_gui::NodeKind::Dialog),
        |id| layout.rect(id),
        |gui, root| {
            use crate::ui::shell::page::{set, set_text};

            let heading = crate::ui::shell::in_game_shell::TITLE;
            set_text(gui, root, heading, Prop::Text, title.text());
            let face = KeyboardControl::Category.id();
            set(gui, root, face, Prop::PopupRect, rows);
            let name = categories.get(*category).map_or("", String::as_str);
            set_text(gui, root, face, Prop::Text, name);
            let description = selected.map_or("", |row| commands[row].description.as_str());
            set_text(gui, root, DESCRIPTION_TEXT, Prop::Text, description);
            let id = KeyboardControl::CurrentShortcut.id();
            set_text(gui, root, id, Prop::Text, &shortcut);
            let name = owner.map_or("", |row| commands[row].name.as_str());
            set_text(
                gui,
                root,
                KeyboardControl::CurrentOwner.id(),
                Prop::Text,
                name,
            );
            set_text(gui, root, CAPTURE_TEXT, Prop::Text, &capture);
            let error = error.as_deref().unwrap_or("");
            set_text(gui, root, KeyboardControl::Error.id(), Prop::Text, error);
        },
    );
    Some(layout)
}

pub(crate) fn label(key: &str) -> String {
    crate::i18n::tr(&format!("JIM:Keyboard:{key}"))
}

fn localized(
    active: Option<&CsfFile>,
    base: Option<&CsfFile>,
    key: &str,
    parameter: Option<u8>,
) -> String {
    let text = if key.starts_with("JIM:") {
        crate::i18n::tr(key)
    } else if crate::i18n::show_string_keys() {
        label(key)
    } else {
        crate::i18n::find(key)
            .or_else(|| {
                let base = base?;
                let text = active?.get(key)?;
                (!text.trim().is_empty() && base.get(key) != Some(text)).then(|| text.to_owned())
            })
            .unwrap_or_else(|| label(key))
    };
    match parameter {
        Some(value) => text
            .replace("%2d", &format!("{value:2}"))
            .replace("%d", &value.to_string()),
        None => text,
    }
}
pub(crate) fn open(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    parent: KeyboardParent,
) {
    if parent == KeyboardParent::GameControls {

        App::enter_in_game_menu_state(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            crate::ui::pause_menu::InGameMenuState::Keyboard,
        );
    }

    #[cfg(feature = "phobos")]
    let sw_sidebar_globals =
        crate::app::state::active_rules(frontend, match_state).map(|rules| rules.sw_sidebar);

    let ares = crate::app::state::active_rules(frontend, match_state)
        .is_some_and(crate::rules::ruleset::RuleSet::ares);
    const MAX_CSF_BYTES: usize = 8 * 1024 * 1024;
    let base = process_assets
        .manager()
        .filter(|manager| manager.mod_selected())
        .and_then(|manager| {
            CsfFile::load_active(manager.ships_ares(), |name| {
                manager
                    .base_asset_candidates(name, MAX_CSF_BYTES)
                    .next()
                    .map(|(bytes, _)| bytes)
            })
            .ok()
            .map(|(strings, _)| strings)
        });
    let text =
        |key, parameter| localized(process_assets.csf.as_ref(), base.as_ref(), key, parameter);
    let commands = registered_commands()
        .iter()
        .enumerate()
        .filter(|(_, metadata)| ares || !hotkeys::catalog::is_ares_command(metadata.command))
        .filter(|(_, metadata)| {
            #[cfg(feature = "phobos")]
            {
                sw_sidebar_globals.is_none_or(|globals| match metadata.command {
                    hotkeys::HotkeyCommand::FireTacticalSw(_) => globals.keys_enabled,
                    hotkeys::HotkeyCommand::ToggleSwSidebar => globals.toggle_key_enabled,
                    _ => true,
                })
            }
            #[cfg(not(feature = "phobos"))]
            {
                let _ = metadata;
                true
            }
        })
        .map(|(index, metadata)| KeyboardCommandRow {
            command_index: index,
            name: text(metadata.name_key, metadata.parameter),
            category: text(metadata.category_key, None),
            description: text(metadata.description_key, metadata.parameter),
        })
        .collect();
    frontend.keyboard_dialog = Some(KeyboardState::new(
        parent,
        commands,
        vec![text(hotkeys::catalog::JIM_CATEGORY_KEY, None)],
    ));
    refresh_title(frontend);
    platform.window.request_redraw();
}

pub(crate) fn refresh_title(frontend: &mut FrontendState) {
    let text = crate::i18n::tr(KEYBOARD_PAGE.title_key);
    if let Some(dialog) = frontend.keyboard_dialog.as_mut() {
        dialog.title.set_text(&text, Instant::now());
    }
}
fn reload(
    platform: &PlatformState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    reset: bool,
) {
    let Some(config) = platform.game_config.as_ref() else {
        return;
    };
    let archive = process_assets
        .manager()
        .and_then(|a| a.get_archive_ref("KEYBOARDMD.INI"));
    match_state.input.hotkey_bindings = if reset {
        crate::app::persistence::keyboard::reset(config.paths.settings_dir(), archive)
    } else {
        crate::app::persistence::keyboard::reload(config.paths.settings_dir(), archive)
    };
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyboardExit {
    Back,
    Cancel,
    PumpTerminated,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BindingExit {
    Save,
    Reload,
    Retain,
}
impl KeyboardExit {
    fn binding_action(self) -> BindingExit {
        match self {
            Self::Back => BindingExit::Save,
            Self::Cancel => BindingExit::Reload,
            Self::PumpTerminated => BindingExit::Retain,
        }
    }
    fn recreate_parent(self, parent: KeyboardParent) -> bool {
        self != Self::PumpTerminated || parent == KeyboardParent::Launcher
    }
}

pub(crate) fn prepare_terminal_exit(state: &mut AppState) {
    close(state, KeyboardExit::PumpTerminated);
}

fn close(state: &mut AppState, exit: KeyboardExit) {
    let launcher = state
        .frontend
        .keyboard_dialog
        .as_ref()
        .is_some_and(|dialog| dialog.parent == KeyboardParent::Launcher);
    if launcher && exit != KeyboardExit::PumpTerminated {
        App::leave_shell_dialog(
            state,
            crate::app::frontend::shell_transition::ShellSlideKind::Keyboard,
            move |state| {
                crate::app::input::keyboard::commit_close(
                    &mut state.platform,
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &mut state.persistence,
                    exit,
                )
            },
        );
    } else {
        commit_close(
            &mut state.platform,
            &state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &mut state.persistence,
            exit,
        );
    }
}

pub(crate) fn commit_close(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    exit: KeyboardExit,
) {
    let Some(dialog) = frontend.keyboard_dialog.take() else {
        return;
    };
    if exit.binding_action() == BindingExit::Save {
        if let Some(config) = platform.game_config.as_ref()
            && let Err(error) = crate::app::persistence::keyboard::save(
                config.paths.settings_dir(),
                &match_state.input.hotkey_bindings,
            )
        {
            log::warn!("Could not save JIM.INI keyboard settings: {error}");
        }
    } else if exit.binding_action() == BindingExit::Reload {

        reload(platform, match_state, process_assets, false);
    }
    if !exit.recreate_parent(dialog.parent) {
        return;
    }
    match dialog.parent {
        KeyboardParent::Launcher if frontend.options_reopen_at.is_some() => {
            App::open_launcher_options_dialog(
                platform,
                renderer,
                frontend,
                process_assets,
                audio,
                &persistence.options_profile,
            );
        }
        KeyboardParent::Launcher => {},

        KeyboardParent::GameControls => App::enter_in_game_menu_state(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            crate::ui::pause_menu::InGameMenuState::Menu,
        ),
    }
    platform.window.request_redraw();
}
fn activate(state: &mut AppState, id: KeyboardButton) {
    match id {
        KeyboardButton::Back => close(state, KeyboardExit::Back),
        KeyboardButton::ResetAll => {
            reload(
                &state.platform,
                &mut state.match_state,
                &state.process_assets,
                true,
            );
            if let Some(dialog) = state.frontend.keyboard_dialog.as_mut() {
                dialog.reset_categories();
            }
        }
        KeyboardButton::Assign => {
            let Some(dialog) = state.frontend.keyboard_dialog.as_mut() else {
                return;
            };
            let Some(command) = dialog
                .selected_command()
                .map(|r| registered_commands()[r.command_index].command)
            else {
                return;
            };
            let result = state
                .match_state
                .input
                .hotkey_bindings
                .assign(command, dialog.captured);
            dialog.error = result.err().map(|error| match error {
                BindingAssignmentError::CannotMap => "Error:CannotMap",
                BindingAssignmentError::CannotRemap => "Error:CannotRemap",
            });

            dialog.captured = 0;
            dialog.current_owner_visible = false;
        }
    }
}

fn apply(state: &mut AppState, events: Vec<PageEvent>) {
    for event in super::dialog_page::play_cues(
        &state.frontend,
        &state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
        events,
    ) {
        match event {
            PageEvent::Activated(CANCEL) => close(state, KeyboardExit::Cancel),
            PageEvent::Activated(id) => {
                if let Some(KeyboardControl::Button(button)) = KeyboardControl::from_id(id) {
                    activate(state, button);
                }
            }
            PageEvent::Selected(_, row) => {
                if let Some(dialog) = state.frontend.keyboard_dialog.as_mut() {
                    dialog.select_command(row as usize);
                }
            }
            PageEvent::Picked(_, row) => {
                if let Some(dialog) = state.frontend.keyboard_dialog.as_mut() {
                    dialog.select_category(row.max(0) as usize);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn poll_scroll_repeat(
    window: &crate::app::state::PlatformWindow,
    frontend: &mut FrontendState,
) -> Option<Instant> {
    let dialog = frontend.keyboard_dialog.as_mut()?;
    dialog.ui.poll_then(|| window.request_redraw())
}

fn pointer(state: &mut AppState, down: Option<bool>) {
    let Some((layout, (x, y))) = layout_and_pointer(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        &state.persistence,
    ) else {
        return;
    };
    state.platform.window.request_redraw();
    let Some(dialog) = state.frontend.keyboard_dialog.as_mut() else {
        return;
    };
    let rows = Value::Rect(layout.category_rows(dialog.categories.len()));
    dialog.ui.set_scale(layout.scale);
    let events = super::dialog_page::route(
        &mut dialog.ui,
        KEYBOARD_PAGE.dialog,

        || jimao_gui::NodeSpec::new(jimao_gui::NodeKind::Dialog),
        |id| layout.rect(id),
        |gui, root| {
            let category = KeyboardControl::Category.id();
            crate::ui::shell::page::set(gui, root, category, Prop::PopupRect, rows)
        },
        super::dialog_page::event_at(x, y, down),
    );
    apply(state, events);
}

pub(crate) fn cursor_moved(state: &mut AppState) {
    pointer(state, None);
}

pub(crate) fn mouse(state: &mut AppState, button: MouseButton, pressed: bool) {
    if button == MouseButton::Left {
        pointer(state, Some(pressed));
    }
}

pub(crate) fn wheel(state: &mut AppState, lines: f32) {

    let Some((layout, (x, y))) = layout_and_pointer(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        &state.persistence,
    ) else {
        return;
    };
    let Some(dialog) = state.frontend.keyboard_dialog.as_mut() else {
        return;
    };

    let lines = match dialog.category_open() {
        true => lines.signum() as i32,
        false => (lines * 3.0) as i32,
    };
    dialog.ui.set_scale(layout.scale);
    dialog
        .ui
        .on_input(jimao_gui::InputEvent::Wheel { lines, x, y });
    let events = dialog.ui.drain_events();
    let events = crate::ui::shell::page::page_events(dialog.ui.gui(), events);
    apply(state, events);
}
pub(crate) fn key(state: &mut AppState, event: &KeyEvent) {
    let Some(dialog) = state.frontend.keyboard_dialog.as_mut() else {
        return;
    };
    let code = match event.physical_key {
        winit::keyboard::PhysicalKey::Code(code) => Some(code),
        _ => None,
    };
    let gui_key = code.and_then(|code| crate::ui::shell::controller::gui_key(code, false));
    if event.state.is_pressed()
        && let Some(key) = gui_key
    {

        let open = dialog.category_open();
        let consumed = if open {
            let now = dialog.ui.now();
            dialog.ui.gui_mut().key_popup(key, now);
            true
        } else {
            dialog.ui.on_input(jimao_gui::InputEvent::Key(key))
        };
        let mut events = dialog.ui.drain_events();
        events.extend(dialog.ui.gui_mut().drain_events());
        let events = crate::ui::shell::page::page_events(dialog.ui.gui(), events);
        apply(state, events);
        if consumed {
            return;
        }
    } else if dialog.category_open() {
        return;
    }
    let Some(dialog) = state.frontend.keyboard_dialog.as_mut() else {
        return;
    };
    if !dialog.capture_focused() {
        return;
    }
    let unmodified = event.key_without_modifiers();
    let logical = hotkeys::binding_logical_key(&event.logical_key, &unmodified, event.location);
    let Some(vk) = hotkeys::logical_virtual_key(logical, event.location) else {
        return;
    };

    let extended = event.location != winit::keyboard::KeyLocation::Numpad
        && matches!(
            event.logical_key,
            Key::Named(
                NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::ArrowUp
                    | NamedKey::ArrowDown
                    | NamedKey::Home
                    | NamedKey::End
                    | NamedKey::PageUp
                    | NamedKey::PageDown
                    | NamedKey::Insert
            )
        );
    if let Some(captured) = capture_key(
        dialog.captured,
        vk,
        hotkeys::modifier_bits(state.platform.live_modifiers),
        event.state.is_pressed(),
        extended,
    ) {
        dialog.captured = captured;
        dialog.current_owner_visible = true;
        dialog.error = None;
    }
}

fn capture_key(before: u16, vk: u16, modifiers: u16, pressed: bool, extended: bool) -> Option<u16> {
    let modifier = match vk {
        16 => Some(0x100),
        17 => Some(0x200),
        18 => Some(0x400),
        _ => None,
    };
    if let Some(bit) = modifier {
        return if pressed {
            Some(modifiers | bit)
        } else if before & 0xff == 0 {
            Some(modifiers & !bit)
        } else {
            None
        };
    }
    if !pressed {
        return None;
    }

    if matches!(vk, 8 | 9 | 13 | 27 | 32 | 46) || extended {
        Some(0)
    } else {
        Some(vk | modifiers)
    }
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn MapVirtualKeyW(code: u32, map_type: u32) -> u32;
    fn GetKeyNameTextW(parameter: i32, buffer: *mut u16, size: i32) -> i32;
}
fn virtual_key_name(vk: u16) -> String {
    use crate::i18n::{tr, tr_fill};
    let key = match vk {
        0 => return String::new(),
        0x08 => "JIM:KeyBackspace",
        0x09 => "JIM:KeyTab",
        0x0c => "JIM:KeyClear",
        0x0d => "JIM:KeyEnter",
        0x10 => "JIM:KeyShift",
        0x11 => "JIM:KeyCtrl",
        0x12 => "JIM:KeyAlt",
        0x13 => "JIM:KeyPause",
        0x14 => "JIM:KeyCapsLock",
        0x1b => "JIM:KeyEsc",
        0x20 => "JIM:KeySpace",
        0x21 => "JIM:KeyPageUp",
        0x22 => "JIM:KeyPageDown",
        0x23 => "JIM:KeyEnd",
        0x24 => "JIM:KeyHome",
        0x25 => "JIM:KeyArrowLeft",
        0x26 => "JIM:KeyArrowUp",
        0x27 => "JIM:KeyArrowRight",
        0x28 => "JIM:KeyArrowDown",
        0x2c => "JIM:KeyPrintScreen",
        0x2d => "JIM:KeyInsert",
        0x2e => "JIM:KeyDelete",
        0x30..=0x39 | 0x41..=0x5a => return char::from(vk as u8).to_string(),
        0x60..=0x69 => return tr_fill("JIM:KeyNumpad", &[("key", &(vk - 0x60))]),
        0x6a..=0x6f => {
            let key = ["*", "+", ",", "-", ".", "/"][usize::from(vk - 0x6a)];
            return tr_fill("JIM:KeyNumpad", &[("key", &key)]);
        }
        0x70..=0x87 => return format!("F{}", vk - 0x6f),
        0x90 => "JIM:KeyNumLock",
        0x91 => "JIM:KeyScrollLock",
        _ => return oem_key_name(vk),
    };
    tr(key)
}

fn oem_key_name(vk: u16) -> String {
    #[cfg(windows)]
    {
        let mut buffer = [0u16; 32];

        let length = unsafe {
            let scan = MapVirtualKeyW(u32::from(vk), 0);
            GetKeyNameTextW(((scan << 16) | 0x02000001) as i32, buffer.as_mut_ptr(), 32)
        };
        if length > 0 {
            return String::from_utf16_lossy(&buffer[..length as usize]);
        }
    }
    hotkeys::portable_oem_key_name(vk).map_or_else(|| vk.to_string(), |text| text.to_string())
}

pub(crate) fn key_name(encoded: u16) -> String {
    let mut output = String::new();
    for (mask, vk) in [(0x400, 18), (0x200, 17), (0x100, 16)] {
        if encoded & mask != 0 {
            output.push_str(&virtual_key_name(vk));
            output.push('+');
        }
    }
    output.push_str(&virtual_key_name(encoded & 0xff));
    output
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    #[cfg(not(windows))]
    #[test]
    fn a3_punctuation_capture_assignment_and_reload_use_the_same_virtual_key() {
        use winit::keyboard::{KeyLocation, ModifiersState};
        for (plain, shifted, vk) in [
            (";", ":", 0xba),
            ("=", "+", 0xbb),
            (",", "<", 0xbc),
            ("-", "_", 0xbd),
            (".", ">", 0xbe),
            ("/", "?", 0xbf),
            ("`", "~", 0xc0),
            ("[", "{", 0xdb),
            ("\\", "|", 0xdc),
            ("]", "}", 0xdd),
            ("'", "\"", 0xde),
        ] {
            let raw = Key::Character(shifted.into());
            let unmodified = Key::Character(plain.into());
            let key = hotkeys::binding_logical_key(&raw, &unmodified, KeyLocation::Standard);
            let mapped = hotkeys::logical_virtual_key(key, KeyLocation::Standard).unwrap();
            assert_eq!(mapped, vk);
            let captured = capture_key(0, mapped, 0x100, true, false).unwrap();
            assert_eq!(capture_key(captured, mapped, 0x100, false, false), None);
            assert_eq!(key_name(captured), format!("Shift+{plain}"));
            let mut bindings = hotkeys::HotkeyBindings::default();
            bindings
                .assign(hotkeys::HotkeyCommand::StopObject, captured)
                .unwrap();
            let encoded = bindings.to_ini_string();
            let restored = hotkeys::HotkeyBindings::reload_from_ini_bytes(Some(encoded.as_bytes()));
            assert_eq!(
                restored.resolve_event(key, KeyLocation::Standard, ModifiersState::SHIFT),
                hotkeys::HotkeyResolution::Command(hotkeys::HotkeyCommand::StopObject)
            );
        }
    }

    #[test]
    fn terminal_child_exit_preserves_binding_io_distinction_and_parent_final_write() {

        assert_eq!(KeyboardExit::Back.binding_action(), BindingExit::Save);
        assert_eq!(KeyboardExit::Cancel.binding_action(), BindingExit::Reload);
        assert_eq!(
            KeyboardExit::PumpTerminated.binding_action(),
            BindingExit::Retain
        );
        for parent in [KeyboardParent::Launcher, KeyboardParent::GameControls] {
            assert!(KeyboardExit::Back.recreate_parent(parent));
            assert!(KeyboardExit::Cancel.recreate_parent(parent));
        }
        assert!(KeyboardExit::PumpTerminated.recreate_parent(KeyboardParent::Launcher));
        assert!(!KeyboardExit::PumpTerminated.recreate_parent(KeyboardParent::GameControls));
    }
}
