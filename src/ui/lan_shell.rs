use std::collections::VecDeque;

use jimao_gui::{Gui, InputEvent, Key, NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ShellAlign, ShellScale};
use crate::ui::shell::layout::RectTable;
use crate::ui::shell::layout_data;
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};

pub(crate) const CREATE: u16 = 0x6CC;
pub(crate) const JOIN: u16 = 0x6CD;

pub(crate) const OBSERVE: u16 = 0x6CE;
pub(crate) const BACK: u16 = 0x5C0;
pub(crate) const NAME: u16 = 0x541;

pub(crate) const NAME_LIMIT: usize = 16;
pub(crate) const CHAT: u16 = 0x540;
pub(crate) const GAMES: u16 = 0x549;
pub(crate) const PLAYERS: u16 = 0x53E;
pub(crate) const CHAT_LOG: u16 = 0x53F;
pub(crate) const OBSERVER_IMAGE: u16 = 0x75F;
pub(crate) const OBSERVER_TOGGLE: u16 = 0x760;

pub(crate) const TITLE: u16 = 0x694;
pub(crate) const STATUS: u16 = 0x695;

pub(crate) const PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0xBB),
    title_key: "GUI:Lobby",
    stacked: &[
        MenuPageButtonSpec::new(CREATE, 122, "GUI:New", "STT:LobbyButtonNew"),
        MenuPageButtonSpec::new(JOIN, 149, "GUI:Join", "STT:LobbyButtonJoin"),
    ],
    back: MenuPageButtonSpec::new(BACK, 346, "GUI:MainMenu", "STT:LobbyButtonBack"),
};

pub(crate) fn tooltip_key(control: u16) -> Option<&'static str> {
    Some(match control {
        CREATE => "STT:LobbyButtonNew",
        JOIN => "STT:LobbyButtonJoin",
        OBSERVE => "STT:LobbyButtonObserve",
        BACK => "STT:LobbyButtonBack",
        CHAT => "STT:LobbyEditInput",
        NAME => "STT:LobbyEditYourName",
        GAMES => "STT:LobbyListGames",
        PLAYERS => "STT:LobbyListUsers",
        CHAT_LOG => "STT:LobbyEditOutput",
        OBSERVER_TOGGLE => "STT:ObserverToggle",
        _ => return None,
    })
}

pub(crate) fn spec() -> NodeSpec {
    let node = |kind: NodeKind, id: u16| {
        NodeSpec::new(kind)
            .id(i32::from(id))
            .tooltip(tooltip_key(id).unwrap_or_default())
    };

    let list = |id: u16| {
        node(NodeKind::List, id)
            .with(Prop::RowCount, Value::Int(0))
            .with(Prop::TextInset, Value::Rect(RectPx::new(2, 0, 2, 0)))
            .with(Prop::NoSelectionFill, Value::Bool(id == CHAT_LOG))
    };
    let text = |id: u16, align: ShellAlign| {
        NodeSpec::new(NodeKind::Text)
            .id(i32::from(id))
            .with(Prop::Align, Value::Int(align.0.into()))
    };

    let labels = LABELS.map(|(id, key)| text(id, ShellAlign::NONE).label(key));
    NodeSpec::new(NodeKind::Dialog)
        .children(labels)
        .children(crate::ui::shell::page::menu_buttons(&PAGE))
        .child(
            node(NodeKind::Edit, NAME)
                .with(Prop::ByteOnly, Value::Bool(true))
                .with(Prop::MaxBytes, Value::Int(NAME_LIMIT as i32))
                .with(Prop::Rejected, Value::Text(",".into())),
        )
        .child(node(NodeKind::Edit, CHAT))
        .children([GAMES, PLAYERS, CHAT_LOG].map(list))
        .children([OBSERVER_TOGGLE, OBSERVER_IMAGE].map(|id| node(NodeKind::Checkbox, id)))
        .child(text(TITLE, ShellAlign::PANEL_TITLE))
        .child(text(STATUS, ShellAlign::NONE))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LanGameRow {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) open: bool,
}

impl LanGameRow {

    pub(crate) fn label_key(&self) -> &'static str {
        if self.open {
            "TXT_THATGUYS_GAME"
        } else {
            "TXT_THATGUYS_GAME_BRACKET"
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LanPlayerRow {
    pub(crate) name: String,
    pub(crate) color: Option<u32>,
    pub(crate) side_icon: Option<String>,
    pub(crate) host: bool,
    pub(crate) accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LanChatLine {
    pub(crate) text: Vec<u16>,
    pub(crate) color: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum PlayerNameMatch {
    Exact,
    IgnoreAsciiCase,
}

pub(crate) fn saved_player_name_matches(
    saved_name: &str,
    current_name: &str,
    matching: PlayerNameMatch,
) -> bool {
    match matching {
        PlayerNameMatch::Exact => saved_name == current_name,
        PlayerNameMatch::IgnoreAsciiCase => saved_name.eq_ignore_ascii_case(current_name),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LanLobbyAction {
    Create {
        observe: bool,
    },
    Join {
        game_id: Option<u64>,
        observe: bool,
    },
    Back,
    NameChanged(String),
    SendChat(Vec<u16>),
    ObserverChanged(bool),

    SelectGame {
        game_id: Option<u64>,
        change: LanSelectionChange,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LanSelectionChange {

    Unchanged,

    Changed,

    Clamped,
}

fn edit_inputs(code: Option<winit::keyboard::KeyCode>, text: Option<&str>) -> Vec<InputEvent> {
    let inputs = crate::ui::shell::controller::gui_inputs(code, false, text);
    inputs
        .into_iter()
        .filter(|e| !matches!(e, InputEvent::Key(Key::Escape | Key::Tab | Key::BackTab)))
        .collect()
}

pub(crate) fn cap_chat_edit(gui: &mut Gui, node: NodeId) {
    let mut edit = gui.edit_state(node).unwrap_or_default();
    let before = edit.units.len();
    apply_chat_length_limit(&mut edit);
    if edit.units.len() != before {
        let _ = gui.set_edit_state(node, &edit);
    }
}

pub(crate) fn submit_chat_edit(gui: &mut Gui, node: NodeId) -> Option<Vec<u16>> {
    let mut edit = gui.edit_state(node).unwrap_or_default();
    edit.append_enter_line_end();
    apply_chat_length_limit(&mut edit);
    let sent = edit.wide_text(111);
    let _ = gui.set_edit_state(node, &Default::default());
    (sent.len() > 2).then_some(sent)
}

pub(crate) fn chat_key(
    controller: &mut DialogController,
    dialog: DialogResourceId,
    code: Option<winit::keyboard::KeyCode>,
    text: Option<&str>,
) -> Option<Vec<u16>> {
    let node = controller.control(dialog, CHAT)?;
    if controller.focused_control(dialog) != Some(CHAT) {
        return None;
    }
    let mut sent = None;
    for input in edit_inputs(code, text) {
        controller.on_input(input);
        let submitted = controller.drain_events().into_iter().any(
            |event| matches!(event, jimao_gui::UiEvent::Submitted { node: n, .. } if n == node),
        );
        if submitted {
            sent = submit_chat_edit(controller.gui_mut(), node);
        } else {
            cap_chat_edit(controller.gui_mut(), node);
        }
    }
    sent
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LanChatState {
    pub(crate) lines: Vec<LanChatLine>,

    messages: VecDeque<LanChatLine>,
    width: i32,
}

impl LanChatState {

    pub(crate) fn append_message(
        &mut self,
        message: LanChatLine,
        width: i32,
        measure: impl Fn(&[u16]) -> i32,
        mut log: impl FnMut(usize, usize),
    ) {
        if self.rewrap(width, &measure) {
            log(self.lines.len(), 0);
        }

        if self.messages.len() >= CHAT_ROWS {
            self.messages.pop_front();
        }
        self.messages.push_back(message.clone());
        let dropped = append_wrapped(&mut self.lines, message, width, measure);
        log(self.lines.len(), dropped);
    }

    pub(crate) fn rewrap(&mut self, width: i32, measure: impl Fn(&[u16]) -> i32) -> bool {
        if width == self.width {
            return false;
        }
        self.width = width;
        self.lines = self
            .messages
            .iter()
            .flat_map(|message| {
                split_chat_lines(&message.text, width, &measure)
                    .into_iter()
                    .map(|text| LanChatLine {
                        text,
                        color: message.color,
                    })
            })
            .collect();
        let dropped = self.lines.len().saturating_sub(CHAT_ROWS);
        self.lines.drain(..dropped);
        true
    }
}

pub(crate) fn log_to(gui: &mut Gui, list: Option<NodeId>) -> impl FnMut(usize, usize) + '_ {
    move |rows, dropped| {
        if let Some(list) = list {
            let _ = gui.log_rows(list, rows, dropped);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ParkedChat {
    pub(crate) edit: jimao_gui::shell::new_edit::NewEdit,
    pub(crate) top: usize,
    pub(crate) rows: usize,
}

impl ParkedChat {

    pub(crate) fn log(&mut self, rows: usize, dropped: usize, visible: usize) {
        let top =
            jimao_gui::shell::list::log_top(self.rows, Some(self.top), visible, rows, dropped);
        (self.top, self.rows) = (top, rows);
    }
}

pub(crate) fn chat_wrap_width(rect: RectPx, scale: ShellScale, text: f32) -> i32 {
    (scale.base_rect(rect).w as f32 / text) as i32
}

const CHAT_ROWS: usize = 501;

pub(crate) fn append_wrapped(
    lines: &mut Vec<LanChatLine>,
    message: LanChatLine,
    width: i32,
    measure: impl Fn(&[u16]) -> i32,
) -> usize {
    let mut dropped = 0;
    for text in split_chat_lines(&message.text, width, measure) {
        if lines.len() >= CHAT_ROWS {
            lines.remove(0);
            dropped += 1;
        }
        lines.push(LanChatLine {
            text,
            color: message.color,
        });
    }
    dropped
}

pub(crate) fn append_list_message(
    lines: &mut Vec<LanChatLine>,
    top: &mut usize,
    message: LanChatLine,
    width: i32,
    visible: usize,
    measure: impl Fn(&[u16]) -> i32,
) {
    let old = lines.len();
    let dropped = append_wrapped(lines, message, width, measure);
    *top = jimao_gui::shell::list::log_top(old, Some(*top), visible, lines.len(), dropped);
}

fn split_chat_lines(units: &[u16], width: i32, measure: impl Fn(&[u16]) -> i32) -> Vec<Vec<u16>> {
    let units = &units[..units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len())];
    let mut remaining = units;
    let mut count = remaining.len();
    // Worst case is one unit per row; reserve that instead of growing from zero.
    let mut result = Vec::with_capacity(remaining.len().max(1));

    let available = width - 18;
    while count > 0 {
        if let Some(newline) = remaining.iter().position(|unit| *unit == 10) {
            count = count.min(newline + 1);
        }
        let measured = measure(&remaining[..count]);
        if measured < available - 4 {
            let row = &remaining[..count];
            let end = row
                .iter()
                .position(|unit| *unit == 13)
                .or_else(|| row.iter().position(|unit| *unit == 10))
                .unwrap_or(row.len());
            result.push(row[..end].to_vec());
            remaining = &remaining[count..];
            while remaining.first() == Some(&32) {
                remaining = &remaining[1..];
            }
            count = remaining.len();
            continue;
        }
        let step = if measured / 2 > available {
            count = count.saturating_sub(10);
            10
        } else {
            1
        };
        let mut boundary = count.saturating_sub(1);
        while boundary > 0 && chat_graphic_unit(remaining[boundary]) {
            boundary -= 1;
        }
        count = if boundary > 0 {
            boundary
        } else {
            count.saturating_sub(step)
        };
    }
    result
}

fn chat_graphic_unit(unit: u16) -> bool {
    if unit < 0x100 {
        return (0x21..=0x7E).contains(&unit);
    }
    unit != 0xFFFF
        && char::from_u32(u32::from(unit)).is_some_and(|c| !c.is_whitespace() && !c.is_control())
}

#[derive(Debug, Clone)]
pub(crate) struct LanLobbyState {
    pub(crate) chat: LanChatState,

    pub(crate) games: Vec<LanGameRow>,
    pub(crate) players: Vec<LanPlayerRow>,

    pub(crate) selected_game: usize,
    pub(crate) selected_player: Option<usize>,
    pub(crate) enabled: bool,

    pub(crate) selection_enabled: bool,
    pending_command: bool,

    pub(crate) notified_name: String,
}

impl LanLobbyState {
    pub(crate) fn new(name: &str) -> Self {
        let units: Vec<u16> = name.encode_utf16().take(NAME_LIMIT).collect();
        Self {
            chat: LanChatState::default(),
            games: Vec::new(),
            players: Vec::new(),
            selected_game: 0,
            selected_player: None,
            enabled: true,
            selection_enabled: true,
            pending_command: false,
            notified_name: String::from_utf16_lossy(&units),
        }
    }

    pub(crate) fn game_count(&self) -> usize {
        self.games.len() + 1
    }

    pub(crate) fn selected_game(&self) -> Option<&LanGameRow> {
        self.games.get(self.selected_game.checked_sub(1)?)
    }

    pub(crate) fn replace_games(&mut self, games: Vec<LanGameRow>) -> Option<LanLobbyAction> {
        let before = self.selected_game;
        self.games = games;

        self.selected_game = before.min(self.games.len());
        (self.selected_game != before).then(|| LanLobbyAction::SelectGame {
            game_id: self.selected_game().map(|row| row.id),
            change: LanSelectionChange::Clamped,
        })
    }

    pub(crate) fn replace_players(&mut self, players: Vec<LanPlayerRow>) {
        let selected = self
            .selected_player
            .and_then(|index| self.players.get(index))
            .map(|row| row.name.clone());
        self.players = players;
        self.selected_player = selected.and_then(|name| {
            self.players.iter().position(|row| {
                saved_player_name_matches(&name, &row.name, PlayerNameMatch::IgnoreAsciiCase)
            })
        });
    }

    pub(crate) fn select_player(&mut self, index: usize) -> bool {
        if index >= self.players.len() {
            return false;
        }
        self.selected_player = Some(index);
        true
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if enabled {
            self.pending_command = false;
        }
    }

    pub(crate) fn takes_keys(&self) -> bool {
        self.enabled && !self.pending_command
    }

    pub(crate) fn select_game(&mut self, index: usize) -> Option<LanLobbyAction> {
        if !self.enabled
            || self.pending_command
            || !self.selection_enabled
            || index >= self.game_count()
        {
            return None;
        }
        let change = if self.selected_game == index {
            LanSelectionChange::Unchanged
        } else {
            LanSelectionChange::Changed
        };
        self.selected_game = index;

        Some(LanLobbyAction::SelectGame {
            game_id: self.selected_game().map(|row| row.id),
            change,
        })
    }

    pub(crate) fn activate(&mut self, control: u16, observer: bool) -> Option<LanLobbyAction> {
        if !self.enabled || self.pending_command {
            return None;
        }
        let action = match control {
            CREATE => LanLobbyAction::Create { observe: observer },
            JOIN | OBSERVE => LanLobbyAction::Join {
                game_id: self.selected_game().map(|row| row.id),
                observe: control == OBSERVE || observer,
            },
            BACK => LanLobbyAction::Back,
            OBSERVER_IMAGE | OBSERVER_TOGGLE => {
                return Some(LanLobbyAction::ObserverChanged(!observer));
            }
            _ => return None,
        };
        self.pending_command = true;
        if matches!(control, JOIN | OBSERVE) {
            self.set_enabled(false);
        }
        Some(action)
    }

    pub(crate) fn name_edited(&mut self, text: &str) -> (Option<String>, Option<LanLobbyAction>) {
        let collapse = !text.is_empty() && text.chars().all(|c| c == ' ');
        let value = if collapse { "" } else { text };
        let kept = collapse.then(String::new);
        if value == self.notified_name {
            return (kept, None);
        }
        self.notified_name = value.to_owned();
        (kept, Some(LanLobbyAction::NameChanged(value.to_owned())))
    }
}

pub(crate) fn key(
    controller: &mut DialogController,
    lobby: &mut LanLobbyState,
    code: Option<winit::keyboard::KeyCode>,
    text: Option<&str>,
) -> Vec<LanLobbyAction> {
    let mut actions = Vec::new();
    if !lobby.takes_keys() {
        return actions;
    }
    let focus = controller.focused_control(PAGE.dialog);
    let key = code.and_then(|code| crate::ui::shell::controller::gui_key(code, false));
    if let Some(key @ (Key::Tab | Key::BackTab)) = key {
        controller.on_input(InputEvent::Key(key));
        controller.drain_events();
        return actions;
    }
    if focus == Some(CHAT) {
        let sent = chat_key(controller, PAGE.dialog, code, text);
        return sent.map(LanLobbyAction::SendChat).into_iter().collect();
    }
    if focus != Some(NAME) {
        return actions;
    }

    for input in edit_inputs(code, text) {
        controller.on_input(input);
        for event in controller.drain_events() {
            if let jimao_gui::UiEvent::TextChanged { text, .. } = event {
                let (kept, action) = lobby.name_edited(&text);
                if let Some(kept) = kept {
                    controller.set_text(PAGE.dialog, NAME, &kept);
                }
                actions.extend(action);
            }
        }
    }
    actions
}

pub(crate) fn apply_chat_length_limit(edit: &mut jimao_gui::shell::new_edit::NewEdit) {
    let cap = if edit.units.iter().all(|unit| *unit <= 0xff) {
        120
    } else {
        let first_wide = edit
            .units
            .iter()
            .position(|unit| *unit > 0x100)
            .unwrap_or(edit.units.len()) as u32;
        first_wide.wrapping_sub(1).max(40) as usize
    };
    if edit.units.len() > cap {
        edit.set_units_limited(edit.units.clone(), cap);
    }
}

pub(crate) const LABELS: [(u16, &str); 3] = [
    (0xFF00, "GUI:Games"),
    (0xFF01, "GUI:Players"),
    (0xFF02, "GUI:YourName"),
];

#[derive(Debug, Clone)]
pub(crate) struct LanLobbyLayout {
    pub(crate) page: MenuPageLayout,
    pub(crate) rects: RectTable,

    pub(crate) touch_send: bool,
}

impl LanLobbyLayout {
    pub(crate) fn new(width: i32, height: i32, scale: ShellScale) -> Self {
        let (page, rects) = layout_data::menu_page(&PAGE, "0xBB", scale, width, height);
        Self {
            page,
            rects,
            touch_send: true,
        }
    }

    pub(crate) fn wide(width: i32, height: i32) -> Option<Self> {
        use crate::ui::shell::geom::RETAIL_SCALE;
        let page = menu_page::compute_wide_layout(&PAGE, width as u32, height as u32)?;
        let authored = Self::new(800, 600, RETAIL_SCALE);
        let placed = |(id, rect)| (id, page.wide_content(rect));
        let rects = authored.rects.iter().map(placed).collect();
        Some(Self {
            page,
            rects,
            touch_send: true,
        })
    }

    pub(crate) fn wide_ground(&self) -> RectPx {
        let controls = self.rects.iter().map(|(_, rect)| rect);
        let rects = controls.chain(self.chat_text()).chain(self.chat_send());
        let pad = (4.0 * self.page.scale.factor()).round() as i32;
        RectPx::around(rects).unwrap_or_default().outset(pad)
    }

    pub(crate) fn with_touch_send(mut self, on: bool) -> Self {
        self.touch_send = on;
        self
    }

    pub(crate) fn rect(&self, id: u16) -> Option<RectPx> {
        self.rects.get(id).or_else(|| self.page.button_rect(id))
    }

    pub(crate) fn widget_rect(&self, id: u16) -> Option<RectPx> {
        match id {
            TITLE => Some(self.page.title),
            STATUS => Some(crate::ui::shell::layout::status_text_rect(
                self.page.status_help,
            )),
            _ => self.rect(id),
        }
    }

    fn chat_row(&self) -> Option<RectPx> {
        let chat = self.rect(CHAT)?;
        if !self.touch_send {
            return Some(chat);
        }
        let log = self.rect(CHAT_LOG)?;
        let scale = self.page.scale;
        let y = log.y + log.h + (5.0 * scale.factor()).round() as i32;
        Some(RectPx::new(chat.x, y, chat.w, chat.h))
    }

    pub(crate) fn chat_send(&self) -> Option<RectPx> {
        if !self.touch_send {
            return None;
        }
        let chat = self.chat_row()?;
        let log = self.rect(CHAT_LOG)?;
        Some(crate::ui::shell::geom::room_chat_send_rect(
            chat,
            log,
            self.page.scale,
        ))
    }

    pub(crate) fn chat_text(&self) -> Option<RectPx> {
        let chat = self.rect(CHAT)?;
        if !self.touch_send {
            return Some(chat);
        }
        let row = self.chat_row()?;
        let log = self.rect(CHAT_LOG)?;
        Some(crate::ui::shell::geom::room_chat_text_rect(
            row,
            log,
            self.page.scale,
        ))
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn a_player_press_selection_follows_its_name_across_rebuilds() {
        let player = |name: &str| LanPlayerRow {
            name: name.to_owned(),
            color: None,
            side_icon: None,
            host: false,
            accepted: false,
        };
        let mut lobby = LanLobbyState::new("Tester");
        lobby.replace_players(vec![player("A"), player("B")]);
        assert!(lobby.select_player(1));
        assert!(!lobby.select_player(2));
        assert_eq!(lobby.selected_player, Some(1));
        lobby.replace_players(vec![player("b"), player("A")]);
        assert_eq!(lobby.selected_player, Some(0));
        lobby.replace_players(vec![player("A")]);
        assert_eq!(lobby.selected_player, None);
    }

    #[test]
    fn chat_display_strips_line_ends_and_preserves_manual_newlines() {
        let units: Vec<u16> = "[Tester] hello\r\n  second\nthird".encode_utf16().collect();
        let rows = split_chat_lines(&units, 612, |units| units.len() as i32 * 8);
        let rows: Vec<_> = rows
            .iter()
            .map(|row| String::from_utf16_lossy(row))
            .collect();
        assert_eq!(rows, ["[Tester] hello", "second", "third"]);
    }

    fn bb() -> (DialogController, LanLobbyState) {
        let mut controller = DialogController::default();
        controller.push(PAGE.dialog);
        let root = controller.root_in(PAGE.dialog).unwrap();
        crate::ui::shell::page::ensure_built(controller.gui_mut(), root, spec);
        controller.focus_control(PAGE.dialog, Some(CHAT));
        (controller, LanLobbyState::new("Tester"))
    }

    #[test]
    fn chat_retains_501_rows_and_does_not_jump_a_scrolled_view() {
        let line = |value: u16| LanChatLine {
            text: vec![value],
            color: u32::MAX,
        };
        let (mut lines, mut top) = (Vec::new(), 0);
        for value in 1..=501 {
            append_list_message(&mut lines, &mut top, line(value), 600, 8, |_| 8);
        }
        assert_eq!((lines.len(), top), (501, 493));
        top = 10;
        append_list_message(&mut lines, &mut top, line(502), 600, 8, |_| 8);
        assert_eq!(lines.len(), 501);
        assert_eq!(lines.first().unwrap().text, [2]);
        assert_eq!(top, 9);
    }

    #[test]
    fn chat_rewraps_its_messages_to_a_new_width() {
        let measure = |units: &[u16]| units.len() as i32 * 8;
        let message = |text: &str| LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        };
        let rows = |chat: &LanChatState| -> Vec<String> {
            chat.lines
                .iter()
                .map(|line| String::from_utf16_lossy(&line.text))
                .collect()
        };
        let hint = "Players join ready. Press Start Game when everyone is here.";
        let mut chat = LanChatState::default();
        let mut heard = Vec::new();
        chat.append_message(message(hint), 600, measure, |r, d| heard.push((r, d)));
        assert_eq!(rows(&chat), [hint]);
        assert!(chat.rewrap(200, measure));
        assert_eq!(
            rows(&chat),
            [
                "Players join ready.",
                "Press Start Game when",
                "everyone is here."
            ]
        );
        chat.append_message(message("ok"), 600, measure, |r, d| heard.push((r, d)));
        assert_eq!(rows(&chat), [hint, "ok"]);
        assert_eq!(heard, [(0, 0), (1, 0), (1, 0), (2, 0)]);
    }

    fn type_text(
        controller: &mut DialogController,
        lobby: &mut LanLobbyState,
        text: &str,
    ) -> Vec<LanLobbyAction> {
        key(controller, lobby, None, Some(text))
    }

    #[test]
    fn name_edit_drops_units_from_0x100_takes_16_bytes_rejects_commas_and_keeps_spaces() {
        let (mut controller, _) = bb();
        let mut lobby = LanLobbyState::new("");
        controller.set_text(PAGE.dialog, NAME, "");
        key(
            &mut controller,
            &mut lobby,
            Some(winit::keyboard::KeyCode::Tab),
            None,
        );
        assert_eq!(controller.focused_control(PAGE.dialog), Some(NAME));

        type_text(&mut controller, &mut lobby, "  A,é€한😀B");
        assert_eq!(controller.text(PAGE.dialog, NAME), "AéB");
        type_text(&mut controller, &mut lobby, "12345678901234567890");
        let saved = crate::util::native_string::acp_encode(&controller.text(PAGE.dialog, NAME));
        assert_eq!(saved.len(), 16);
        let enter = Some(winit::keyboard::KeyCode::Enter);
        assert_eq!(key(&mut controller, &mut lobby, enter, None), []);
        assert_eq!(LanLobbyState::new(" A ").notified_name, " A ");
    }

    #[test]
    fn name_edit_reports_the_name_it_shows() {
        let (mut controller, _) = bb();
        let mut lobby = LanLobbyState::new("참가자");
        controller.set_text(PAGE.dialog, NAME, &lobby.notified_name.clone());
        controller.focus_control(PAGE.dialog, Some(NAME));
        assert_eq!(
            type_text(&mut controller, &mut lobby, "x"),
            vec![LanLobbyAction::NameChanged("참가자x".into())]
        );
        assert_eq!(
            key(
                &mut controller,
                &mut lobby,
                Some(winit::keyboard::KeyCode::Backspace),
                None
            ),
            vec![LanLobbyAction::NameChanged("참가자".into())]
        );
    }

    #[test]
    fn discovery_clamps_selection_and_join_remains_an_intent() {
        let mut lobby = LanLobbyState::new("Tester");
        let rows = (0..3)
            .map(|id| LanGameRow {
                id,
                name: format!("Player{id}"),
                open: true,
            })
            .collect();
        lobby.replace_games(rows);
        assert_eq!(
            lobby.select_game(3),
            Some(LanLobbyAction::SelectGame {
                game_id: Some(2),
                change: LanSelectionChange::Changed
            })
        );
        assert_eq!(
            lobby.replace_games(Vec::new()),
            Some(LanLobbyAction::SelectGame {
                game_id: None,
                change: LanSelectionChange::Clamped
            })
        );
        assert_eq!(
            lobby.activate(JOIN, false),
            Some(LanLobbyAction::Join {
                game_id: None,
                observe: false
            })
        );
        assert!(!lobby.enabled);
        assert_eq!(lobby.activate(CREATE, false), None);
        lobby.set_enabled(true);
        assert_eq!(
            lobby.activate(OBSERVER_IMAGE, false),
            Some(LanLobbyAction::ObserverChanged(true))
        );
        assert_eq!(
            lobby.activate(CREATE, true),
            Some(LanLobbyAction::Create { observe: true })
        );
    }

    #[test]
    fn the_wide_lobby_centres_its_lists_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = LanLobbyLayout::wide(w, h).unwrap();
            let scale = crate::ui::shell::geom::shell_scale(w, h);
            let page = LanLobbyLayout::new(w, h, scale);
            assert!(wide.page.is_wide() && !page.page.is_wide(), "{w}x{h}");
            let panel_x = wide.page.right_panel.top.x;
            let step = scale.factor().ceil() as i32 + 1;
            let ground = wide.wide_ground();
            assert!(ground.x >= 0 && ground.x + ground.w <= panel_x, "{w}x{h}");
            assert!(ground.y >= 0, "{w}x{h}");
            assert!(ground.y + ground.h <= wide.page.lower_strip.y, "{w}x{h}");
            assert_eq!(wide.rects.iter().count(), page.rects.iter().count());
            for (id, centred) in page.rects.iter() {
                let placed = wide.rect(id).unwrap();
                assert!((placed.x - centred.x).abs() <= step, "{id:#x} at {w}x{h}");
                assert!((placed.w - centred.w).abs() <= 1, "{id:#x} at {w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h));
                assert!(ground.contains(placed.x, placed.y), "{id:#x} at {w}x{h}");
                assert!(ground.contains(placed.x + placed.w - 1, placed.y + placed.h - 1));
            }
            for part in [wide.chat_text().unwrap(), wide.chat_send().unwrap()] {
                assert!(ground.contains(part.x, part.y), "{w}x{h}");
                assert!(ground.contains(part.x + part.w - 1, part.y + part.h - 1));
            }
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(LanLobbyLayout::wide(w, h).is_none(), "{w}x{h}");
        }
    }
}
