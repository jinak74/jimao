use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::keyboard::InGameKeyEdge;
use crate::app::match_runtime::beacons::{self, BeaconTarget};
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::sim::intern::InternedId;
use crate::sim::skirmish_cheats::SkirmishCheat;
use crate::ui::messages::{EditInput, EditKey};
use winit::event::MouseButton;
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ChatTarget {
    #[default]
    None,

    Skirmish,

    Listeners,

    Allies,

    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatState {
    target: ChatTarget,

    muted: std::collections::BTreeSet<usize>,

    overflow: Option<LineKind>,
}

impl Default for ChatState {
    fn default() -> Self {
        Self {
            target: ChatTarget::None,
            muted: Default::default(),
            overflow: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Message,
    Command,
}

#[derive(Debug, PartialEq, Eq)]
enum SkirmishPost {
    Message(String),
    Command(String),
    CommandTooLong,
}

impl ChatState {

    fn skirmish_post(&mut self, result: EditInput) -> Option<SkirmishPost> {
        let (line, more) = match result {
            EditInput::Sent(line) => (line, false),
            EditInput::Overflowed(line) => (line, true),
            EditInput::Ended => {
                self.target = ChatTarget::None;
                self.overflow = None;
                return None;
            }
            _ => return None,
        };
        let previous = self.overflow;
        let kind = previous.unwrap_or_else(|| {
            if line.trim_start().starts_with('/') {
                LineKind::Command
            } else {
                LineKind::Message
            }
        });
        self.overflow = more.then_some(kind);
        if !more {
            self.target = ChatTarget::None;
        }
        match kind {
            LineKind::Message => Some(SkirmishPost::Message(line)),
            LineKind::Command if more => None,
            LineKind::Command if previous.is_some() => Some(SkirmishPost::CommandTooLong),
            LineKind::Command => Some(SkirmishPost::Command(line)),
        }
    }

    pub(crate) fn listens(&self, house_index: usize) -> bool {

        !self.muted.contains(&house_index)
    }

    pub(crate) fn set_listens(&mut self, house_index: usize, listens: bool) {
        if listens {
            self.muted.remove(&house_index);
        } else {
            self.muted.insert(house_index);
        }
    }

    pub(crate) fn local_player_defeated(&mut self) {
        self.muted.clear();
    }
}

fn start_target(logical: &Key, ctrl: bool, alt: bool) -> Option<ChatTarget> {
    match logical {
        Key::Named(NamedKey::Home) => Some(ChatTarget::Allies),
        Key::Named(NamedKey::End) => Some(ChatTarget::All),
        _ if ctrl && !alt => None,
        Key::Named(NamedKey::Enter) => Some(ChatTarget::Listeners),
        Key::Named(NamedKey::Backspace) => Some(ChatTarget::Allies),
        Key::Character(text) if text.as_str() == "\\" => Some(ChatTarget::All),
        _ => None,
    }
}

fn opens_skirmish_chat(key: &Key, modifiers: ModifiersState) -> bool {
    modifiers.is_empty() && matches!(key, Key::Named(NamedKey::Enter | NamedKey::Backspace))
}

fn edit_keys(edge: &InGameKeyEdge<'_>) -> Vec<EditKey> {
    let once = |key| if edge.repeat { Vec::new() } else { vec![key] };
    match edge.logical {
        Key::Named(NamedKey::Enter) => once(EditKey::Enter),
        Key::Named(NamedKey::Escape) => once(EditKey::Escape),
        Key::Named(NamedKey::Home) => once(EditKey::Delete),
        Key::Named(NamedKey::End) => once(EditKey::Unit(u16::from(b'\\'))),
        Key::Named(NamedKey::Backspace) => vec![EditKey::Delete],
        _ => edge
            .text
            .map(|text| text.encode_utf16().map(EditKey::Unit).collect())
            .unwrap_or_else(|| vec![EditKey::Other]),
    }
}

pub(crate) fn key_edge(state: &mut AppState, edge: &InGameKeyEdge<'_>) -> bool {
    let list = &state.match_state.match_presentation.message_list;
    if !list.editing() {
        if !edge.state.is_pressed() || edge.repeat {
            return false;
        }
        let modifiers = state.match_state.input.hotkey_modifiers;
        if !state.match_state.session_mode().is_network() {
            if edge.logical == &Key::Named(NamedKey::Escape)
                && skirmish_input_available(&state.match_state)
                && cancel_skirmish_spawn(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.persistence,
                )
            {
                return true;
            }
            if opens_skirmish_chat(edge.logical, modifiers)
                && skirmish_input_available(&state.match_state)
            {
                return open_edit(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &state.persistence,
                    ChatTarget::Skirmish,
                );
            }
            if edge.text == Some("/")
                && !modifiers.super_key()
                && state.persistence.options_profile.skirmish_cheats
                && skirmish_input_available(&state.match_state)
            {
                let presentation = &mut state.match_state.match_presentation;
                if presentation.message_list.add_edit("", [1.0; 3], true) {
                    presentation.chat.target = ChatTarget::Skirmish;
                    presentation.chat.overflow = None;
                    cancel_skirmish_spawn(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        &mut state.match_state,
                        &state.persistence,
                    );
                    apply_input(state, EditKey::Unit(u16::from(b'/')));
                    return true;
                }
            }
            return false;
        }
        let Some(target) = start_target(edge.logical, modifiers.control_key(), modifiers.alt_key())
        else {
            return false;
        };

        if beacons::own_selected(&state.match_state) {
            return open_beacon_edit(
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
            );
        }
        return open_edit(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &state.persistence,
            target,
        );
    }
    if !edge.state.is_pressed() {
        return true;
    }
    for key in edit_keys(edge) {
        apply_input(state, key);
    }
    true
}

pub(crate) fn commit_text(state: &mut AppState, text: &str) {
    if !state.match_state.match_presentation.message_list.editing() {
        return;
    }
    for unit in text.encode_utf16() {
        apply_input(state, EditKey::Unit(unit));
    }

    if state.match_state.match_presentation.chat.target != ChatTarget::Skirmish
        && beacons::own_selected(&state.match_state)
    {
        follow_label(&state.platform.ime, &mut state.match_state, None);
    }
}

pub(crate) fn composition_changed(
    ime: &crate::app::input::ime::ImeState,
    match_state: &mut MatchState,
) {
    if match_state.match_presentation.chat.target != ChatTarget::Skirmish
        && match_state.match_presentation.message_list.editing()
        && composition(ime).is_some()
    {
        follow_label(ime, match_state, None);
    }
}

fn composition(ime: &crate::app::input::ime::ImeState) -> Option<Vec<u16>> {
    ime.composition(crate::app::input::ime::ImeTarget::InGameChat)
        .map(|(units, _)| units.to_vec())
}

fn follow_label(
    ime: &crate::app::input::ime::ImeState,
    match_state: &mut MatchState,
    typed: Option<Vec<u16>>,
) {
    let mut text = typed
        .or_else(|| {
            let list = &match_state.match_presentation.message_list;
            list.edit_typed().map(<[u16]>::to_vec)
        })
        .unwrap_or_default();
    text.extend(composition(ime).unwrap_or_default());
    text.push(u16::from(b'_'));
    beacons::edit_beacon_message(match_state, Some(&text), BeaconTarget::Selected);
}

pub(crate) fn right_button(state: &mut AppState) {

    #[cfg(target_os = "android")]
    if TOUCH_OPENED_AT.with(|at| {
        at.borrow()
            .is_some_and(|at| at.elapsed() < crate::util::time::Duration::from_millis(400))
    }) {
        return;
    }
    if state.match_state.match_presentation.message_list.editing() {
        apply_input(state, EditKey::RightClick);
    }
}

#[cfg(target_os = "android")]
thread_local! {

    static TOUCH_OPENED_AT: std::cell::RefCell<Option<crate::util::time::Instant>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn open_touch_edit(state: &mut AppState) -> bool {
    if state.match_state.match_presentation.message_list.editing() {
        return false;
    }

    let target = if skirmish_input_available(&state.match_state) {
        ChatTarget::Skirmish
    } else {
        ChatTarget::Listeners
    };
    let opened = open_edit(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &state.persistence,
        target,
    );
    #[cfg(target_os = "android")]
    if opened {
        TOUCH_OPENED_AT.with(|at| *at.borrow_mut() = Some(crate::util::time::Instant::now()));
    }
    opened
}

#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn send_line(state: &mut AppState, text: &str) {
    let editing = state.match_state.match_presentation.message_list.editing();
    if text.trim().is_empty() || (!editing && !open_touch_edit(state)) {
        return;
    }
    commit_text(state, text);
    apply_input(state, EditKey::Enter);
}

#[cfg(target_os = "android")]
pub(crate) fn backspace(state: &mut AppState) {
    if state.match_state.match_presentation.message_list.editing() {
        apply_input(state, EditKey::Delete);
    }
}

#[cfg(target_os = "android")]
pub(crate) fn send_touch(state: &mut AppState) -> bool {
    if !state.match_state.match_presentation.message_list.editing() {
        return false;
    }
    apply_input(state, EditKey::Enter);
    true
}

fn open_edit(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    target: ChatTarget,
) -> bool {
    let Some(local) = local_house(&match_state.sim_runtime) else {
        return false;
    };

    let Some(name) = crate::app::presentation::house_ui::house_ui_name(
        frontend, match_state, process_assets, local,
    ) else {
        return false;
    };
    let template = process_assets.csf_text("TXT_FROM");
    let prefix = crate::assets::csf_file::format_csf(
        &template,
        &[crate::assets::csf_file::CsfArg::Str(&name)],
    );
    let rgb = crate::app::input::messages::player_line_rgb(frontend, match_state, local);
    let presentation = &mut match_state.match_presentation;
    if presentation.message_list.add_edit(&prefix, rgb, true) {
        presentation.chat.target = target;
        presentation.chat.overflow = None;
        if target == ChatTarget::Skirmish {
            cancel_skirmish_spawn(platform, renderer, diag, frontend, match_state, persistence);
        }
    }
    true
}

fn open_beacon_edit(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
) -> bool {
    let Some(local) = local_house(&match_state.sim_runtime) else {
        return false;
    };
    let prefix = process_assets.csf_text("TXT_BEACON_MESSAGE");
    let rgb = crate::app::input::messages::player_line_rgb(frontend, match_state, local);
    let list = &mut match_state.match_presentation.message_list;
    if list.add_edit(&prefix, rgb, false) {
        list.hide_edit();
    }
    let cursor = [u16::from(b'_')];
    beacons::edit_beacon_message(match_state, Some(&cursor), BeaconTarget::Selected);
    true
}

fn apply_input(state: &mut AppState, key: EditKey) {

    let before = state
        .match_state
        .match_presentation
        .message_list
        .edit_typed()
        .map(<[u16]>::to_vec)
        .unwrap_or_default();
    let font = &state.renderer.bit_font;
    let presentation = &mut state.match_state.match_presentation;
    let result = presentation
        .message_list
        .input(key, &|text| font.text_width(text) as i32);
    if presentation.chat.target == ChatTarget::Skirmish {
        match presentation.chat.skirmish_post(result) {
            Some(SkirmishPost::Message(text)) => {
                if let Some(local) = local_house(&state.match_state.sim_runtime)
                    && let Some(name) = crate::app::presentation::house_ui::house_ui_name(
                        &state.frontend,
                        &state.match_state,
                        &state.process_assets,
                        local,
                    )
                {
                    let rgb = crate::app::input::messages::player_line_rgb(
                        &state.frontend,
                        &state.match_state,
                        local,
                    );
                    crate::app::input::messages::post_chat_line(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                        &state.persistence,
                        &name,
                        &text,
                        rgb,
                    );
                }
            }
            Some(SkirmishPost::Command(line)) => {
                let reply = skirmish_command(state, &line).unwrap_or_else(crate::i18n::tr);
                crate::app::input::messages::post_selection_navigation_text(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.persistence,
                    &reply,
                );
            }
            Some(SkirmishPost::CommandTooLong) => {
                crate::app::input::messages::post_selection_navigation_text(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.persistence,
                    &crate::i18n::tr("JIM:CheatTooLong"),
                );
            }
            None => {}
        }
        return;
    }
    let typed = match &result {
        EditInput::Sent(text) => text.encode_utf16().collect(),
        _ => presentation
            .message_list
            .edit_typed()
            .map_or(before, <[u16]>::to_vec),
    };

    let own = beacons::own_selected(&state.match_state);
    if (own && result == EditInput::Typed)
        || matches!(
            result,
            EditInput::Deleted | EditInput::Ended | EditInput::Overflowed(_)
        )
        || composition(&state.platform.ime).is_some()
    {
        if key == EditKey::Escape {
            beacons::edit_beacon_message(
                &mut state.match_state,
                None,
                BeaconTarget::Selected,
            );
        } else {
            follow_label(
                &state.platform.ime,
                &mut state.match_state,
                Some(typed.clone()),
            );
        }
    }

    if matches!(result, EditInput::Sent(_) | EditInput::Overflowed(_)) && own {
        beacons::edit_beacon_message(
            &mut state.match_state,
            Some(&typed),
            BeaconTarget::Selected,
        );
        if matches!(result, EditInput::Sent(_)) {
            state.match_state.match_presentation.chat.target = ChatTarget::None;
        }
        return;
    }
    let presentation = &mut state.match_state.match_presentation;
    match result {
        EditInput::Ended if key == EditKey::Escape => presentation.chat.target = ChatTarget::None,
        EditInput::Sent(text) => {
            let target = state.match_state.match_presentation.chat.target;
            let whole_line = state.match_state.match_presentation.chat.overflow.is_none();

            send(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.persistence,
                target,
                &text,
            );
            if let Some(want) = pause_command(&text).filter(|_| whole_line) {
                crate::app::input::pause_menu::chat_command(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    &state.persistence,
                    want,
                );
            }

            state.match_state.match_presentation.chat.target = ChatTarget::None;
        }
        EditInput::Overflowed(chunk) => {
            state.match_state.match_presentation.chat.overflow = Some(LineKind::Message);
            let target = state.match_state.match_presentation.chat.target;
            send(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.persistence,
                target,
                &chunk,
            );
        }
        _ => {}
    }
}

fn skirmish_input_available(match_state: &MatchState) -> bool {
    match_state.session_mode() == SessionMode::Skirmish
        && !match_state.match_diagnostics.is_replay_playback()
        && !match_state.frame_stopped
        && !match_state.paused()
        && !crate::app::input::campaign_input::is_locked(match_state)
        && !crate::app::App::house_outcome_wait_pending(&match_state.sim_runtime)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SpawnOrder {
    type_id: String,
    count: u16,
}

#[derive(Debug, PartialEq, Eq)]
enum SkirmishCommand {
    Help,
    Apply(SkirmishCheat),
    Place(SpawnOrder),
}

fn parse_skirmish_command(line: &str) -> Result<SkirmishCommand, &'static str> {
    const USAGE: &str = "JIM:CheatUsage";
    let mut words = line.split_ascii_whitespace();
    let name = words
        .next()
        .and_then(|word| word.strip_prefix('/'))
        .ok_or(USAGE)?;
    let command = if name.eq_ignore_ascii_case("help") {
        SkirmishCommand::Help
    } else if name.eq_ignore_ascii_case("spysat") {
        SkirmishCommand::Apply(SkirmishCheat::SpySat)
    } else if name.eq_ignore_ascii_case("money") {
        SkirmishCommand::Apply(SkirmishCheat::Money(
            words.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?,
        ))
    } else if name.eq_ignore_ascii_case("spawn") || name.eq_ignore_ascii_case("rhino") {
        let type_id = if name.eq_ignore_ascii_case("rhino") {
            "HTNK"
        } else {
            words.next().ok_or(USAGE)?
        };
        let count = words.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
        SkirmishCommand::Place(SpawnOrder {
            type_id: type_id.to_owned(),
            count,
        })
    } else {
        return Err(USAGE);
    };
    if words.next().is_some() {
        return Err(USAGE);
    }
    Ok(command)
}

fn ready_skirmish_cheats(state: &mut AppState) -> Result<(), &'static str> {
    if !skirmish_input_available(&state.match_state) {
        return Err("JIM:CheatUnavailable");
    }
    if !state.persistence.options_profile.skirmish_cheats {
        return Err("JIM:CheatDisabled");
    }
    crate::app::match_runtime::sim_tick::finish_threaded_frame(state);
    skirmish_input_available(&state.match_state)
        .then_some(())
        .ok_or("JIM:CheatUnavailable")
}

fn skirmish_command(state: &mut AppState, line: &str) -> Result<String, &'static str> {
    ready_skirmish_cheats(state)?;
    match parse_skirmish_command(line)? {
        SkirmishCommand::Help => Ok(crate::i18n::tr("JIM:CheatHelp")),
        SkirmishCommand::Apply(command) => {
            apply_skirmish_cheat(&mut state.match_state, &state.process_assets, command)
        }
        SkirmishCommand::Place(order) => {
            let rt = state
                .match_state
                .sim_runtime
                .home_runtime()
                .ok_or("JIM:CheatUnavailable")?;
            let unit = crate::sim::skirmish_cheats::skirmish_spawn_type(
                &rt.resources.rules,
                &order.type_id,
                order.count,
            )?;
            let prompt = crate::i18n::tr_fill(
                "JIM:CheatChooseSpawnCell",
                &[("count", &order.count), ("unit", &unit.id)],
            );

            state.match_state.input.cancel_tactical_drag();
            crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
            state.match_state.input.skirmish_spawn = Some(order);
            Ok(prompt)
        }
    }
}

fn cancel_skirmish_spawn(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) -> bool {
    if match_state.input.skirmish_spawn.take().is_none() {
        return false;
    }
    match_state.input.tactical_mouse.release();
    super::messages::post_selection_navigation_text(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        persistence,
        &crate::i18n::tr("JIM:CheatSpawnCancelled"),
    );
    true
}

pub(crate) fn skirmish_spawn_mouse(
    state: &mut AppState,
    button: MouseButton,
    pressed: bool,
) -> bool {
    if state.match_state.input.skirmish_spawn.is_none() {
        return false;
    }
    let mouse = &mut state.match_state.input.tactical_mouse;
    match (button, pressed) {
        (MouseButton::Left, _) if mouse.right_held() => {}
        (MouseButton::Left, true) => {
            if super::camera::spawn_pointer_world_point(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &state.match_state,
                &state.persistence,
            )
            .is_some()
            {
                state.match_state.input.tactical_mouse.begin_left_press();
            } else {
                super::messages::post_selection_navigation_text(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.persistence,
                    &crate::i18n::tr("JIM:CheatPointAtMap"),
                );
            }
        }
        (MouseButton::Left, false) if mouse.end_left_press() => {
            let result = place_skirmish_spawn(state);
            if !matches!(result, Err("JIM:CheatPointAtMap")) {
                state.match_state.input.skirmish_spawn = None;
            }
            super::messages::post_selection_navigation_text(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.persistence,
                &result.unwrap_or_else(crate::i18n::tr),
            );
        }
        (MouseButton::Right, true) => {
            let cursor = state.match_state.input.cursor_position();
            state
                .match_state
                .input
                .tactical_mouse
                .begin_right_drag(cursor);
        }
        (MouseButton::Right, false) if mouse.end_right_press() == Some(true) => {
            cancel_skirmish_spawn(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.persistence,
            );
        }
        (MouseButton::Left | MouseButton::Right, false) => {}
        _ => return false,
    }
    true
}

fn place_skirmish_spawn(state: &mut AppState) -> Result<String, &'static str> {
    use crate::app::match_runtime::sim_tick;

    let (x, y) = super::camera::spawn_pointer_world_point(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &state.match_state,
        &state.persistence,
    )
    .ok_or("JIM:CheatPointAtMap")?;
    ready_skirmish_cheats(state)?;
    let sim = &state
        .match_state
        .sim_runtime
        .home_runtime()
        .ok_or("JIM:CheatUnavailable")?
        .simulation;
    let terrain = sim_tick::tactical_cells(sim).ok_or("JIM:CheatPointAtMap")?;
    let cell = sim_tick::world_point_to_cell(x, y, Some(terrain));
    let order = state
        .match_state
        .input
        .skirmish_spawn
        .as_ref()
        .ok_or("JIM:CheatUnavailable")?;

    let command = SkirmishCheat::SpawnAt {
        type_id: order.type_id.clone(),
        count: order.count,
        cell,
    };
    apply_skirmish_cheat(&mut state.match_state, &state.process_assets, command)
}

fn apply_skirmish_cheat(
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    command: SkirmishCheat,
) -> Result<String, &'static str> {
    use crate::app::match_runtime::{sim_host::SimWrite, sim_tick};
    use crate::i18n::{tr, tr_fill};
    use crate::sim::skirmish_cheats::CheatEffect;
    sim_tick::prepare_replay_recording(match_state, process_assets);
    let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return Err("JIM:CheatUnavailable");
    };
    let result = match match_state.match_diagnostics.replay_log.as_mut() {
        Some(log) => log.apply_skirmish_cheat(&mut rt.simulation, &rt.resources.rules, command),
        None => rt
            .simulation
            .apply_skirmish_cheat(&command, &rt.resources.rules),
    };
    Ok(match result? {
        CheatEffect::Money(amount) => tr_fill("JIM:CheatMoney", &[("amount", &amount)]),
        CheatEffect::SpySat => tr("JIM:CheatSpySat"),
        CheatEffect::Spawned {
            placed,
            requested,
            type_id,
        } => tr_fill(
            "JIM:CheatSpawn",
            &[
                ("placed", &placed),
                ("count", &requested),
                ("unit", &type_id),
            ],
        ),
    })
}

fn pause_command(line: &str) -> Option<bool> {
    let word = line.trim_matches(' ');
    if word.eq_ignore_ascii_case("/pause") {
        Some(true)
    } else if word.eq_ignore_ascii_case("/resume") {
        Some(false)
    } else {
        None
    }
}

pub(crate) fn send_to_all(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    text: &str,
) {
    send(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        ChatTarget::All,
        text,
    );
}

fn send(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    target: ChatTarget,
    text: &str,
) {
    if !match_state.session_mode().is_network() {
        return;
    }
    let Some(local) = local_house(&match_state.sim_runtime) else {
        return;
    };
    let Some(refused) = routing_refused(match_state, local, target) else {
        return;
    };
    if refused {
        crate::app::input::messages::post_observer_refusal(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
        );
        match_state.match_presentation.chat.target = ChatTarget::None;
    }

    let rgb = crate::app::input::messages::player_line_rgb(frontend, match_state, local);
    crate::app::input::messages::post_chat_line(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        "",
        text,
        rgb,
    );
}

fn routing_refused(
    match_state: &MatchState,
    local: InternedId,
    target: ChatTarget,
) -> Option<bool> {
    let runtime = match_state.sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let houses: Vec<ChatHouse> = sim
        .houses()
        .order()
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, house)| {
            sim.houses()
                .get(house)
                .and_then(|state| state.country())
                .is_some_and(|country| rules.country_multiplay(sim.interner().resolve(country)))
        })
        .map(|(index, house)| ChatHouse {
            index,
            allied: crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(sim.house_alliances()),
                sim.interner(),
                local,
                house,
            ),
        })
        .collect();
    Some(refuses_chat_target(
        target,
        sim.local_player_defeated(),
        &match_state.match_presentation.chat,
        &houses,
    ))
}

#[derive(Debug, Clone)]
struct ChatHouse {

    index: usize,

    allied: bool,

}

fn refuses_chat_target(
    target: ChatTarget,
    local_inactive: bool,
    chat: &ChatState,
    houses: &[ChatHouse],
) -> bool {
    let inside = |house: &ChatHouse| match target {
        ChatTarget::None | ChatTarget::Skirmish => false,
        ChatTarget::Listeners => chat.listens(house.index),
        ChatTarget::Allies => house.allied,
        ChatTarget::All => true,
    };
    local_inactive
        && matches!(target, ChatTarget::Listeners | ChatTarget::Allies)
        && houses.iter().any(|house| !inside(house))
}

fn local_house(sim_runtime: &SimHost) -> Option<InternedId> {
    sim_runtime.runtime()?.simulation.session().current_house()
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn three_keys_open_the_edit_and_ctrl_blocks_them() {
        let named = |key| Key::Named(key);
        assert_eq!(
            start_target(&named(NamedKey::Enter), false, false),
            Some(ChatTarget::Listeners)
        );
        assert_eq!(
            start_target(&named(NamedKey::Backspace), false, false),
            Some(ChatTarget::Allies)
        );
        assert_eq!(
            start_target(&named(NamedKey::Home), false, false),
            Some(ChatTarget::Allies)
        );
        assert_eq!(
            start_target(&named(NamedKey::End), false, false),
            Some(ChatTarget::All)
        );
        assert_eq!(
            start_target(&Key::Character("\\".into()), false, false),
            Some(ChatTarget::All)
        );
        assert_eq!(
            start_target(&Key::Character("a".into()), false, false),
            None
        );
        assert_eq!(start_target(&named(NamedKey::Enter), true, false), None);
        assert_eq!(
            start_target(&named(NamedKey::End), true, false),
            Some(ChatTarget::All),
            "Home and End ignore Ctrl"
        );
        assert_eq!(
            start_target(&Key::Character("\\".into()), true, true),
            Some(ChatTarget::All),
            "AltGr"
        );
    }

    #[test]
    fn skirmish_chat_opens_on_plain_enter_and_backspace_and_accepts_chat_or_commands() {
        for key in [NamedKey::Enter, NamedKey::Backspace] {
            assert!(opens_skirmish_chat(
                &Key::Named(key),
                ModifiersState::empty()
            ));
            assert!(!opens_skirmish_chat(
                &Key::Named(key),
                ModifiersState::CONTROL
            ));
        }
        let mut chat = ChatState::default();
        let mut list = crate::ui::messages::MessageList::scenario();
        list.set_width(640);
        for (text, expected) in [
            ("hello", SkirmishPost::Message("hello ".into())),
            ("/help", SkirmishPost::Command("/help ".into())),
        ] {
            chat.target = ChatTarget::Skirmish;
            assert!(list.add_edit("Player: ", [1.0; 3], true));
            for unit in text.encode_utf16() {
                assert_eq!(
                    chat.skirmish_post(list.input(EditKey::Unit(unit), &|s| s.len() as i32)),
                    None
                );
            }
            assert_eq!(
                chat.skirmish_post(list.input(EditKey::Enter, &|s| s.len() as i32)),
                Some(expected)
            );
            assert_eq!(chat.target, ChatTarget::None);
        }
    }

    #[test]
    fn wrapped_skirmish_chat_cannot_turn_into_a_cheat() {
        let mut chat = ChatState::default();
        let message = "Here is the command ";
        assert_eq!(
            chat.skirmish_post(EditInput::Overflowed(message.into())),
            Some(SkirmishPost::Message(message.into()))
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Sent("/money 10000".into())),
            Some(SkirmishPost::Message("/money 10000".into()))
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Overflowed("/spawn ".into())),
            None
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Sent("/money 10000".into())),
            Some(SkirmishPost::CommandTooLong)
        );
    }

    #[test]
    fn spawn_command_accepts_an_order_before_picking_a_cell() {
        assert_eq!(
            parse_skirmish_command("/spawn ZEP 100"),
            Ok(SkirmishCommand::Place(SpawnOrder {
                type_id: "ZEP".into(),
                count: 100
            }))
        );
    }

    #[test]
    fn the_rhino_shortcut_and_rules_id_reach_the_same_command() {
        assert_eq!(
            parse_skirmish_command("/RhInO 200 "),
            parse_skirmish_command("/spawn HTNK 200")
        );
        assert!(parse_skirmish_command("/money 10000 extra").is_err());
        assert!(parse_skirmish_command("/rhino -1").is_err());
        assert_eq!(parse_skirmish_command("/help"), Ok(SkirmishCommand::Help));
    }

    #[test]
    fn only_a_whole_pause_or_resume_line_is_a_command() {
        assert_eq!(pause_command("/pause"), Some(true));
        assert_eq!(pause_command(" /Resume "), Some(false));
        assert_eq!(pause_command("/pause please"), None);
        assert_eq!(pause_command("pause"), None);
    }

    fn houses() -> [ChatHouse; 3] {
        [

            ChatHouse {
                index: 0,
                allied: true,
            },
            ChatHouse {
                index: 1,
                allied: true,
            },
            ChatHouse {
                index: 2,
                allied: false,
            },
        ]
    }

    #[test]
    fn an_inactive_player_may_only_reach_everyone() {
        let mut chat = ChatState::default();
        let houses = houses();
        assert_eq!(
            refuses_chat_target(ChatTarget::Listeners, true, &chat, &houses),
            false,
            "every House listens"
        );
        assert_eq!(
            refuses_chat_target(ChatTarget::Allies, true, &chat, &houses),
            true,
            "an enemy is outside"
        );
        chat.set_listens(1, false);
        assert_eq!(
            refuses_chat_target(ChatTarget::Listeners, true, &chat, &houses),
            true,
        );
        assert_eq!(
            refuses_chat_target(ChatTarget::All, true, &chat, &houses),
            false,
        );
    }

    #[test]
    fn later_house_chat_selection_and_beacons_survive_defeat_and_reset() {
        let mut chat = ChatState::default();
        let houses = [
            ChatHouse {
                index: 8,
                allied: false,
            },
            ChatHouse {
                index: 31,
                allied: true,
            },
        ];
        assert_eq!(
            refuses_chat_target(ChatTarget::Listeners, false, &chat, &houses),
            false,
        );
        chat.set_listens(31, false);
        assert_eq!(
            refuses_chat_target(ChatTarget::Listeners, false, &chat, &houses),
            false,
        );
        chat.local_player_defeated();
        assert_eq!(
            refuses_chat_target(ChatTarget::Listeners, true, &chat, &houses),
            false,
        );
        let mut beacons = crate::app::match_runtime::beacons::BeaconManager::default();
        assert_eq!(beacons.store(31, [10, 20, 0], None), Some(0));
        assert_eq!(
            beacons.iter().next().map(|(house, slot, _)| (house, slot)),
            Some((31, 0))
        );
        beacons = Default::default();
        assert_eq!(beacons.iter().count(), 0);
        assert!(beacons.can_place(31));
    }

    #[test]
    fn the_mask_starts_set_and_defeat_sets_it_again() {
        let mut chat = ChatState::default();
        assert!((0..8).all(|index| chat.listens(index)));
        chat.set_listens(2, false);
        assert!(!chat.listens(2));
        assert!(chat.listens(31), "JIM includes every House registry index");
        chat.local_player_defeated();
        assert!(chat.listens(2));
    }
}
