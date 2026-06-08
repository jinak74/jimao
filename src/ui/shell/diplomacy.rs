use jimao_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use super::descriptor::DialogResourceId;
use super::geom::RectPx;
use super::in_game_shell::{self, InGameShellLayout};
use crate::ui::shell::checkbox::CheckboxFace;

pub const DIALOG: DialogResourceId = DialogResourceId(0x73);

pub const DIPLOMACY_ROWS: usize = 8;

const NAME_IDS: [u16; DIPLOMACY_ROWS] = [0x411, 0x412, 0x413, 0x414, 0x415, 0x416, 0x417, 0x418];
const KILLS_IDS: [u16; DIPLOMACY_ROWS] = [0x419, 0x41A, 0x41B, 0x41C, 0x41D, 0x41E, 0x41F, 0x420];
const ALLIES_IDS: [u16; DIPLOMACY_ROWS - 1] = [0x6CF, 0x6D0, 0x6D1, 0x6D2, 0x6D3, 0x6D4, 0x6D5];
const CHAT_IDS: [u16; DIPLOMACY_ROWS - 1] = [0x6D6, 0x6D7, 0x6D8, 0x6D9, 0x6E2, 0x6E3, 0x6E4];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiplomacyHeader {
    Player,
    Allies,
    Chat,
    Kills,
}

impl DiplomacyHeader {
    pub const ALL: [Self; 4] = [Self::Player, Self::Allies, Self::Chat, Self::Kills];

    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Player => ("GUI:Player", "Player"),
            Self::Allies => ("GUI:Allies", "Allies"),
            Self::Chat => ("GUI:Chat", "Chat"),
            Self::Kills => ("GUI:Kills", "Kills"),
        }
    }
}

pub const TITLE_LABEL: (&str, &str) = ("GUI:DiplomacyMenu", "Diplomacy");
pub const RETURN_LABEL: (&str, &str) = ("GUI:Return", "Return");

pub const TAUNTS_LABEL: (&str, &str) = ("GUI:TauntsOn", "Taunts On");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiplomacyControl {
    Return,
    PreviousPage,
    NextPage,
    Header(DiplomacyHeader),
    Insignia(usize),
    Name(usize),
    Kills(usize),

    Allies(usize),

    Chat(usize),
    Taunts,
    ModeName,
    MapName,
}

impl DiplomacyControl {

    pub fn help_key(self) -> Option<&'static str> {
        match self {
            Self::Return => Some("STT:DiplomacyButtonReturn"),
            Self::Name(_) => Some("STT:DiplomacyLabelPlayer"),
            Self::Kills(_) => Some("STT:DiplomacyCBoxKills"),
            Self::Allies(_) => Some("STT:DiplomacyCBoxAllies"),
            Self::Chat(_) => Some("STT:DiplomacyCBoxListeners"),
            Self::Taunts => Some("STT:TauntsOn"),
            Self::Header(_)
            | Self::Insignia(_)
            | Self::ModeName
            | Self::MapName
            | Self::PreviousPage
            | Self::NextPage => None,
        }
    }

    fn all() -> impl Iterator<Item = Self> {
        [Self::Return, Self::PreviousPage, Self::NextPage]
            .into_iter()
            .chain((0..DIPLOMACY_ROWS).flat_map(|row| {
                [
                    Self::Insignia(row),
                    Self::Name(row),
                    Self::Kills(row),
                    Self::Allies(row),
                    Self::Chat(row),
                ]
            }))
            .chain(DiplomacyHeader::ALL.map(Self::Header))
            .chain([Self::ModeName, Self::MapName, Self::Taunts])
    }

    pub fn from_id(id: u16) -> Option<Self> {
        Self::all().find(|control| control.id() == id)
    }

    pub fn id(self) -> u16 {
        match self {
            Self::Return => 0x423,
            Self::PreviousPage => super::paging::PREVIOUS,
            Self::NextPage => super::paging::NEXT,
            Self::Header(DiplomacyHeader::Player) => 0x421,
            Self::Header(DiplomacyHeader::Allies) => 0x597,
            Self::Header(DiplomacyHeader::Chat) => 0x425,
            Self::Header(DiplomacyHeader::Kills) => 0x422,
            Self::Insignia(row) => 0x6DA + row as u16,
            Self::Name(row) => NAME_IDS[row],
            Self::Kills(row) => KILLS_IDS[row],
            Self::Allies(0) => 0xF203,
            Self::Chat(0) => 0xF204,
            Self::Allies(row) => ALLIES_IDS[row - 1],
            Self::Chat(row) => CHAT_IDS[row - 1],
            Self::Taunts => 0x730,
            Self::ModeName => 0x426,
            Self::MapName => 0x71B,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiplomacyLayout {
    pub title: RectPx,
    pub return_button: RectPx,
    pub paging: [RectPx; 2],
    pub status_line: RectPx,
    pub headers: [RectPx; 4],
    pub insignia: [RectPx; DIPLOMACY_ROWS],
    pub names: [RectPx; DIPLOMACY_ROWS],
    pub kills: [RectPx; DIPLOMACY_ROWS],

    pub allies: [RectPx; DIPLOMACY_ROWS],
    pub chat: [RectPx; DIPLOMACY_ROWS],
    pub taunts: RectPx,
    pub mode_name: RectPx,
    pub map_name: RectPx,
}

pub fn diplomacy_layout(
    width: i32,
    height: i32,
    shell: InGameShellLayout,
    button_size: [i32; 2],
) -> DiplomacyLayout {
    let rects = super::layout_data::in_game("0x73", &shell, width, height, button_size);
    let rect = |control: DiplomacyControl| rects.get(control.id()).unwrap_or_default();
    let rows =
        |control: fn(usize) -> DiplomacyControl| std::array::from_fn(|row| rect(control(row)));
    let return_button = rect(DiplomacyControl::Return);
    DiplomacyLayout {
        title: in_game_shell::right_panel_title_rect(width),
        return_button,
        paging: super::paging::button_rects(return_button),
        status_line: in_game_shell::status_line_rect(height),
        headers: DiplomacyHeader::ALL.map(|header| rect(DiplomacyControl::Header(header))),
        insignia: rows(DiplomacyControl::Insignia),
        names: rows(DiplomacyControl::Name),
        kills: rows(DiplomacyControl::Kills),
        allies: rows(DiplomacyControl::Allies),
        chat: rows(DiplomacyControl::Chat),
        taunts: rect(DiplomacyControl::Taunts),
        mode_name: rect(DiplomacyControl::ModeName),
        map_name: rect(DiplomacyControl::MapName),
    }
}

impl DiplomacyLayout {
    pub fn control_rect(&self, control: DiplomacyControl) -> RectPx {
        match control {
            DiplomacyControl::Return => self.return_button,
            DiplomacyControl::PreviousPage => self.paging[0],
            DiplomacyControl::NextPage => self.paging[1],
            DiplomacyControl::Header(header) => self.headers[header as usize],
            DiplomacyControl::Insignia(row) => self.insignia[row],
            DiplomacyControl::Name(row) => self.names[row],
            DiplomacyControl::Kills(row) => self.kills[row],
            DiplomacyControl::Allies(row) => self.allies[row],
            DiplomacyControl::Chat(row) => self.chat[row],
            DiplomacyControl::Taunts => self.taunts,
            DiplomacyControl::ModeName => self.mode_name,
            DiplomacyControl::MapName => self.map_name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiplomacyAlliesBox {

    pub checked: bool,

    pub partner: bool,

    pub enabled: bool,
}

impl DiplomacyAlliesBox {
    pub fn face(self) -> CheckboxFace {
        CheckboxFace::dual_state(self.checked, self.partner)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiplomacyRow {

    pub insignia: Option<String>,

    pub name: String,

    pub rgb: [u8; 3],

    pub kills: Option<i32>,

    pub allies: Option<DiplomacyAlliesBox>,

    pub chat: Option<DiplomacyChatBox>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiplomacyChatBox {
    pub checked: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiplomacyView {
    pub rows: [Option<DiplomacyRow>; DIPLOMACY_ROWS],

    pub first_row: usize,
    pub page_index: usize,
    pub page_count: usize,

    pub allies_header: bool,

    pub chat_header: bool,

    pub mode_name: Option<String>,

    pub taunts: Option<bool>,

    pub map_name: String,
}

pub fn spec() -> NodeSpec {
    let left = Value::Int(i32::from(crate::ui::shell::geom::ShellAlign::NONE.0));
    let controls = DiplomacyControl::all().map(|control| {
        let kind = match control {
            DiplomacyControl::Return
            | DiplomacyControl::PreviousPage
            | DiplomacyControl::NextPage => NodeKind::Button,
            DiplomacyControl::Allies(_) | DiplomacyControl::Chat(_) | DiplomacyControl::Taunts => {
                NodeKind::Checkbox
            }
            DiplomacyControl::Insignia(_) => NodeKind::Image,
            _ => NodeKind::Text,
        };
        let node = NodeSpec::new(kind)
            .id(control.id().into())
            .tooltip(control.help_key().unwrap_or_default());
        match control {
            DiplomacyControl::PreviousPage => node.label(super::paging::PREVIOUS_LABEL),
            DiplomacyControl::NextPage => node.label(super::paging::NEXT_LABEL),
            _ if kind == NodeKind::Text => node.with(Prop::Align, left.clone()),
            _ => node,
        }
    });
    NodeSpec::new(NodeKind::Dialog)
        .children(controls)
        .child(super::paging::counter_node())
        .children(in_game_shell::panel_statics())
}

impl DiplomacyView {
    fn shows(&self, control: DiplomacyControl) -> bool {
        let row = |row: usize| self.rows[row].as_ref();
        match control {
            DiplomacyControl::Return | DiplomacyControl::ModeName | DiplomacyControl::MapName => {
                true
            }
            DiplomacyControl::PreviousPage | DiplomacyControl::NextPage => self.page_count > 1,
            DiplomacyControl::Insignia(r)
            | DiplomacyControl::Name(r)
            | DiplomacyControl::Kills(r) => row(r).is_some(),
            DiplomacyControl::Allies(r) => row(r).is_some_and(|row| row.allies.is_some()),
            DiplomacyControl::Chat(r) => row(r).is_some_and(|row| row.chat.is_some()),
            DiplomacyControl::Header(DiplomacyHeader::Allies) => self.allies_header,
            DiplomacyControl::Header(DiplomacyHeader::Chat) => self.chat_header,
            DiplomacyControl::Header(_) => true,
            DiplomacyControl::Taunts => self.taunts.is_some(),
        }
    }

    pub fn rect(&self, layout: &DiplomacyLayout, id: u16) -> Option<RectPx> {
        match id {
            super::paging::COUNTER => {
                return (self.page_count > 1).then(|| super::paging::counter_rect(layout.paging));
            }
            in_game_shell::TITLE => return Some(layout.title),
            in_game_shell::FOOTER => return Some(layout.status_line),
            _ => {}
        }
        let control = DiplomacyControl::from_id(id)?;
        self.shows(control).then(|| layout.control_rect(control))
    }

    pub fn sync(&self, layout: &DiplomacyLayout, gui: &mut Gui, root: NodeId) {
        use super::page::{set, set_text};
        let boxed = |gui: &mut Gui, control: DiplomacyControl, checked: bool, enabled: bool| {
            let id = control.id();
            set(gui, root, id, Prop::Checked, Value::Bool(checked));
            set(gui, root, id, Prop::Enabled, Value::Bool(enabled));
            let rect = layout.control_rect(control);
            if control != DiplomacyControl::Taunts {
                set(gui, root, id, Prop::HitRect, Value::Rect(rect));
            }
        };
        for (index, row) in self.rows.iter().enumerate() {
            let Some(row) = row else { continue };
            let insignia = row.insignia.as_deref().unwrap_or_default();
            set_text(gui, root, DiplomacyControl::Insignia(index).id(), Prop::Art, insignia);
            let [r, g, b] = row.rgb;
            let rgb = Value::Rgba(jimao_gui::Rgba(r, g, b, 255));
            let name = DiplomacyControl::Name(index).id();
            set_text(gui, root, name, Prop::Text, &row.name);
            set(gui, root, name, Prop::Color, rgb.clone());
            let kills = DiplomacyControl::Kills(index).id();
            match row.kills {
                Some(count) => set_text(gui, root, kills, Prop::Text, &count.to_string()),
                None => set_text(gui, root, kills, Prop::Text, ""),
            }
            set(gui, root, kills, Prop::Color, rgb);
            if let Some(allies) = row.allies {
                let control = DiplomacyControl::Allies(index);
                boxed(gui, control, allies.checked, allies.enabled);
                let partner = Value::Int(i32::from(allies.partner));
                set(gui, root, control.id(), Prop::Selected, partner);
            }
            if let Some(chat) = row.chat {
                boxed(gui, DiplomacyControl::Chat(index), chat.checked, chat.enabled);
            }
        }
        if let Some(on) = self.taunts {
            boxed(gui, DiplomacyControl::Taunts, on, true);
        }
        let mode = self.mode_name.as_deref().unwrap_or_default();
        set_text(gui, root, DiplomacyControl::ModeName.id(), Prop::Text, mode);
        set_text(gui, root, DiplomacyControl::MapName.id(), Prop::Text, &self.map_name);
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::in_game_shell::allied_fixture_layout as shell;

    fn all_controls() -> Vec<DiplomacyControl> {
        let mut out = vec![DiplomacyControl::Return];
        out.extend(DiplomacyHeader::ALL.map(DiplomacyControl::Header));
        for row in 0..DIPLOMACY_ROWS {
            out.extend([
                DiplomacyControl::Insignia(row),
                DiplomacyControl::Name(row),
                DiplomacyControl::Kills(row),
            ]);
            if row > 0 {
                out.extend([DiplomacyControl::Allies(row), DiplomacyControl::Chat(row)]);
            }
        }
        out.extend([
            DiplomacyControl::Taunts,
            DiplomacyControl::ModeName,
            DiplomacyControl::MapName,
        ]);
        out
    }

    #[test]
    fn title_return_and_status_line_share_the_pause_menu_placements() {
        use crate::ui::shell::pause_menu::{PauseMenuButton, PauseMenuTemplate, pause_menu_layout};
        for (width, height) in [(640, 480), (800, 600), (1024, 768)] {
            let shell = shell(width, height);
            let layout = diplomacy_layout(width, height, shell, [125, 25]);
            let pause =
                pause_menu_layout(width, height, shell, [125, 25], PauseMenuTemplate::Offline);
            assert_eq!(layout.title, pause.title);
            assert_eq!(
                layout.return_button,
                pause.button(PauseMenuButton::Resume).unwrap()
            );
            assert_eq!(layout.status_line, pause.footer);
        }
    }

    #[test]
    fn sync_puts_the_rows_on_their_nodes() {
        use crate::ui::shell::page::get;
        let layout = diplomacy_layout(800, 600, shell(800, 600), [125, 25]);
        let mut view = DiplomacyView {
            map_name: "Dustbowl".into(),
            ..DiplomacyView::default()
        };
        view.rows[1] = Some(DiplomacyRow {
            insignia: Some("usai.pcx".into()),
            name: "Peer".into(),
            rgb: [10, 20, 30],
            kills: Some(7),
            allies: Some(DiplomacyAlliesBox {
                checked: true,
                partner: true,
                enabled: false,
            }),
            chat: None,
        });
        let mut gui = Gui::new(256);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        crate::ui::shell::page::ensure_built(&mut gui, root, spec);
        view.sync(&layout, &mut gui, root);
        let text = |gui: &Gui, control: DiplomacyControl| {
            match get(gui, root, control.id(), Prop::Text) {
                Some(Value::Text(text)) => text.clone(),
                _ => String::from("<none>"),
            }
        };
        let insignia = gui.find_id(root, DiplomacyControl::Insignia(1).id().into()).unwrap();
        assert_eq!(gui.tree().kind(insignia).unwrap(), NodeKind::Image);
        assert_eq!(
            get(&gui, root, DiplomacyControl::Insignia(1).id(), Prop::Art),
            Some(&Value::Text("usai.pcx".into()))
        );
        assert_eq!(text(&gui, DiplomacyControl::Name(1)), "Peer");
        assert_eq!(text(&gui, DiplomacyControl::Kills(1)), "7");
        assert_eq!(
            get(&gui, root, DiplomacyControl::Kills(1).id(), Prop::Color),
            Some(&Value::Rgba(jimao_gui::Rgba(10, 20, 30, 255)))
        );
        let allies = DiplomacyControl::Allies(1).id();
        assert_eq!(get(&gui, root, allies, Prop::Selected), Some(&Value::Int(1)));
        assert_eq!(get(&gui, root, allies, Prop::Enabled), Some(&Value::Bool(false)));
        assert_eq!(text(&gui, DiplomacyControl::ModeName), "");
        assert_eq!(text(&gui, DiplomacyControl::MapName), "Dustbowl");
    }

    #[test]
    fn hidden_children_take_no_pointer_and_disabled_ones_do() {
        let layout = diplomacy_layout(800, 600, shell(800, 600), [125, 25]);
        let row = |allies| DiplomacyRow {
            insignia: None,
            name: String::new(),
            rgb: [0; 3],
            kills: None,
            allies,
            chat: None,
        };
        let disabled = DiplomacyAlliesBox {
            checked: false,
            partner: false,
            enabled: false,
        };
        let mut view = DiplomacyView {
            rows: [
                Some(row(None)),
                Some(row(Some(disabled))),
                None,
                None,
                None,
                None,
                None,
                None,
            ],
            ..DiplomacyView::default()
        };
        let control_at = |view: &DiplomacyView, x, y| {
            let mut gui = Gui::new(256);
            let root = gui.create(NodeKind::Dialog, None).unwrap();
            crate::ui::shell::page::ensure_built(&mut gui, root, spec);
            crate::ui::shell::page::sync_rects(&mut gui, root, |id| view.rect(&layout, id));
            view.sync(&layout, &mut gui, root);
            let node = gui.hit_at(root, x, y, false)?;
            DiplomacyControl::from_id(gui.id_of(node)? as u16)
        };
        let allies = layout.allies[1];
        assert_eq!(
            control_at(&view, allies.x, allies.y),
            Some(DiplomacyControl::Allies(1))
        );
        let chat = layout.chat[1];
        assert_eq!(control_at(&view, chat.x, chat.y), None);
        let name2 = layout.names[2];
        assert_eq!(control_at(&view, name2.x, name2.y), None);
        view.rows[1] = Some(row(None));
        assert_eq!(control_at(&view, allies.x, allies.y), None);
        let taunts = layout.taunts;
        assert_eq!(control_at(&view, taunts.x, taunts.y), None);
        view.taunts = Some(false);
        assert_eq!(
            control_at(&view, taunts.x, taunts.y),
            Some(DiplomacyControl::Taunts)
        );
    }
}
