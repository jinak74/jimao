use crate::ui::lan_shell::LanChatState;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::layout::RectTable;
use crate::ui::shell::layout_data;
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use jimao_gui::shell::trackbar::TrackbarRange;

pub const COOP_SCORE_DIALOG: DialogResourceId = DialogResourceId(0x0BC6);
pub const CONTINUE: u16 = 0x06D1;
pub const QUIT: u16 = 0x05C0;
pub const TIME: u16 = 0x03EA;
pub const NEXT_MISSION: u16 = 0x077E;
pub const MODE_LABEL: u16 = 0x06EC;
pub const MAP_LABEL: u16 = 0x05A8;
pub const PREVIEW: u16 = 0x0468;
pub const DESCRIPTION: u16 = 0x072F;
pub const DIFFICULTY: u16 = 0x0732;
pub const CHAT: u16 = 0x0540;
pub const CHAT_LOG: u16 = 0x053F;

pub const NAMES: [u16; 2] = [0x0411, 0x0412];
pub const READY_ICONS: [u16; 2] = [0x06D2, 0x06D3];
pub const FLAGS: [u16; 2] = [0x06DA, 0x06DB];
pub const COUNTRIES: [u16; 2] = [0x06A1, 0x0510];
pub const COLORS: [u16; 2] = [0x06A2, 0x0522];
pub const STARTS: [u16; 2] = [0x06A3, 0x06A4];

pub const ROW_CELLS: [[u16; 5]; 2] = [
    [0x0781, 0x0783, 0x0785, 0x0787, 0x0789],
    [0x0782, 0x0784, 0x0786, 0x0788, 0x078A],
];

pub const COOP_SCORE_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: COOP_SCORE_DIALOG,
    title_key: "GUI:CampaignResults",
    stacked: &[MenuPageButtonSpec::new(
        CONTINUE,
        149,
        "GUI:Continue",
        "STT:MPCampScoreContinue",
    )],
    back: MenuPageButtonSpec::new(QUIT, 346, "GUI:Quit", "STT:MPCampScoreQuit"),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoopScoreControlSpec {
    pub id: u16,
    pub caption_key: Option<&'static str>,
    pub help_key: Option<&'static str>,
    pub align: ShellAlign,
}

const fn control(
    id: u16,
    caption_key: Option<&'static str>,
    help_key: Option<&'static str>,
    align: ShellAlign,
) -> CoopScoreControlSpec {
    CoopScoreControlSpec {
        id,
        caption_key,
        help_key,
        align,
    }
}

pub const PREVIOUS_MISSION: u16 = 0xFFFF;

const L: ShellAlign = ShellAlign::NONE;
const C: ShellAlign = ShellAlign::H_CENTER;
const R: ShellAlign = ShellAlign::H_RIGHT;

pub const COOP_SCORE_CONTROLS: [CoopScoreControlSpec; 38] = [
    control(0x069D, Some("GUI:Player"), None, L),
    control(0x069E, Some("GUI:Losses"), None, C),
    control(0x069F, Some("GUI:Kills"), None, C),
    control(0x06A0, Some("GUI:Built"), None, C),
    control(0x078B, Some("GUI:Score"), None, C),
    control(0x0781, None, Some("STT:MPScoreLabelPlayer"), L),
    control(0x0785, None, Some("STT:MPScoreLabelLosses"), R),
    control(0x0783, None, Some("STT:MPScoreLabelKills"), R),
    control(0x0787, None, Some("STT:MPScoreLabelBuilt"), R),
    control(0x0789, None, Some("STT:MPScoreLabelScore"), R),
    control(0x0782, None, Some("STT:MPScoreLabelPlayer"), L),
    control(0x0786, None, Some("STT:MPScoreLabelLosses"), R),
    control(0x0784, None, Some("STT:MPScoreLabelKills"), R),
    control(0x0788, None, Some("STT:MPScoreLabelBuilt"), R),
    control(0x078A, None, Some("STT:MPScoreLabelScore"), R),
    control(TIME, None, Some("STT:MPScoreLabelTime"), R),
    control(PREVIOUS_MISSION, Some("GUI:PreviousMission"), None, L),
    control(0x079B, Some("GUI:NextMission"), None, L),
    control(NEXT_MISSION, None, None, L),
    control(0x0411, None, Some("STT:MPScoreLabelPlayer"), L),
    control(0x06D2, None, None, L),
    control(0x06A1, None, Some("STT:HostComboCountry"), L),
    control(0x06DA, None, Some("STT:HostPictureFlag"), L),
    control(0x06A2, None, Some("STT:HostComboColor"), L),
    control(0x0412, None, Some("STT:MPScoreLabelPlayer"), L),
    control(0x06D3, None, None, L),
    control(0x0510, None, Some("STT:HostComboCountry"), L),
    control(0x06DB, None, Some("STT:HostPictureFlag"), L),
    control(0x0522, None, Some("STT:HostComboColor"), L),
    control(CHAT_LOG, None, Some("STT:HostEditOutput"), L),
    control(CHAT, None, Some("STT:HostEditInput"), L),
    control(DIFFICULTY, None, Some("STT:MPScoreLabelDifficulty"), L),
    control(0x0798, Some("TXT_EASY"), None, L),
    control(0x0799, Some("TXT_NORMAL"), None, L),
    control(0x079A, Some("TXT_HARD"), None, L),
    control(0x06A3, None, None, L),
    control(0x06A4, None, None, L),
    control(DESCRIPTION, None, None, L),
];

pub fn hidden_on_final_mission(id: u16) -> bool {
    matches!(
        id,
        CONTINUE | DIFFICULTY | DESCRIPTION | NEXT_MISSION | 0x079B | PREVIEW | MAP_LABEL
    ) || NAMES.contains(&id)
        || COUNTRIES.contains(&id)
        || COLORS.contains(&id)
        || STARTS.contains(&id)
}

pub const DIFFICULTY_RANGE: TrackbarRange = TrackbarRange::new(0, 2, 1);

#[derive(Debug, Clone)]
pub struct CoopScoreLayout {
    pub page: MenuPageLayout,
    controls: RectTable,
}

impl CoopScoreLayout {
    pub fn new(width: i32, height: i32, responsive: bool) -> Self {
        let scale = if responsive {
            crate::ui::shell::geom::shell_scale(width, height)
        } else {
            crate::ui::shell::geom::RETAIL_SCALE
        };
        let (page, controls) =
            layout_data::menu_page(&COOP_SCORE_PAGE, "0xBC6", scale, width, height);
        Self { page, controls }
    }

    pub fn wide(width: i32, height: i32) -> Option<Self> {
        let docked = menu_page::wide_scale(width, height)?;
        let (page, controls) =
            layout_data::menu_page(&COOP_SCORE_PAGE, "0xBC6", docked, width, height);
        let page = page.widened();
        let controls = controls.placed(|rect| match rect.x < page.right_panel.top.x {
            true => page.wide_shifted(rect),
            false => rect,
        });
        Some(Self { page, controls })
    }

    pub fn control_rect(&self, id: u16) -> Option<RectPx> {
        self.controls.get(id).or_else(|| self.page.button_rect(id))
    }
}

pub fn help_key(id: u16) -> Option<&'static str> {
    COOP_SCORE_PAGE
        .buttons()
        .find(|button| button.id == id)
        .map(|button| button.tooltip_key)
        .or_else(|| {
            COOP_SCORE_CONTROLS
                .iter()
                .find(|spec| spec.id == id)
                .and_then(|spec| spec.help_key)
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoopScoreAction {
    Continue,
    Quit,
    Chat(Vec<u16>),
}

pub const TITLE: u16 = 0x0694;
pub const STATUS: u16 = 0x0695;

pub fn shown(id: u16, can_continue: bool, slots: [bool; 2]) -> bool {
    if !can_continue && (hidden_on_final_mission(id) || FLAGS.contains(&id)) {
        return false;
    }
    let row = [NAMES, READY_ICONS, FLAGS, COUNTRIES, COLORS, STARTS]
        .iter()
        .find_map(|ids| ids.iter().position(|each| *each == id));
    row.is_none_or(|row| slots[row])
}

pub fn nodes() -> jimao_gui::NodeSpec {
    use jimao_gui::{NodeKind, NodeSpec, Prop, Value};
    let node = |kind, id: u16| NodeSpec::new(kind).id(id.into());
    let hover = |kind, id: u16| node(kind, id).tooltip(help_key(id).unwrap_or_default());
    let align =
        |spec: NodeSpec, align: ShellAlign| spec.with(Prop::Align, Value::Int(align.0.into()));
    let spec_align = |id: u16| {
        COOP_SCORE_CONTROLS
            .iter()
            .find(|spec| spec.id == id)
            .map_or(ShellAlign::NONE, |spec| spec.align)
    };
    let statics = COOP_SCORE_CONTROLS
        .iter()
        .filter(|spec| {
            spec.caption_key.is_some() || matches!(spec.id, TIME | NEXT_MISSION | DESCRIPTION)
        })
        .map(move |spec| align(hover(NodeKind::Text, spec.id), spec.align));
    let labels =
        [MODE_LABEL, MAP_LABEL].map(|id| align(hover(NodeKind::Text, id), ShellAlign::H_CENTER));
    let cells = ROW_CELLS
        .into_iter()
        .flatten()
        .map(move |id| align(hover(NodeKind::Text, id), spec_align(id)));
    let slots = (0..2).flat_map(move |row| {
        let combo = |id| {
            hover(NodeKind::Combo, id)
                .with(Prop::Enabled, Value::Bool(false))
                .with(Prop::Selected, Value::Int(0))
        };
        [
            hover(NodeKind::Image, READY_ICONS[row]),
            hover(NodeKind::Image, FLAGS[row]),
            combo(NAMES[row]),
            combo(COUNTRIES[row]),
            combo(COLORS[row]),
            combo(STARTS[row]),
        ]
    });
    let range = DIFFICULTY_RANGE;
    let difficulty = hover(NodeKind::Trackbar, DIFFICULTY)
        .with(Prop::Enabled, Value::Bool(false))
        .with(Prop::ShowValue, Value::Bool(false))
        .with(Prop::Min, Value::Int(range.min))
        .with(Prop::Max, Value::Int(range.max))
        .with(Prop::Step, Value::Int(range.step));
    let inset = jimao_gui::Rect::new(2, 0, 2, 0);
    let log = hover(NodeKind::List, CHAT_LOG)
        .with(Prop::RowCount, Value::Int(0))
        .with(Prop::TextInset, Value::Rect(inset))
        .with(Prop::NoSelectionFill, Value::Bool(true));
    COOP_SCORE_PAGE
        .nodes()
        .child(align(node(NodeKind::Text, TITLE), ShellAlign::PANEL_TITLE))
        .child(node(NodeKind::Text, STATUS))
        .children(statics)
        .children(labels)
        .children(cells)
        .children(slots)
        .child(difficulty)
        .child(hover(NodeKind::Edit, CHAT))
        .child(log)
        .child(menu_page::hover_target(
            PREVIEW,
            help_key(PREVIEW).unwrap_or_default(),
        ))
}

#[derive(Debug, Clone, Default)]
pub struct CoopScoreState {
    pub chat: LanChatState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoopScoreModel {
    pub rows: Vec<crate::ui::score_shell::ScoreRow>,
    pub time: String,
    pub next_mission: String,
    pub mode_label: String,
    pub map_label: String,
    pub description: String,

    pub side: i32,

    pub map_index: Option<usize>,
    pub can_continue: bool,
}

#[derive(Debug, Clone)]
pub struct CoopScorePage {
    pub model: CoopScoreModel,
    pub ui: CoopScoreState,

    pub victory: bool,

    pub campaign_end: Option<crate::ui::campaign_score_shell::CampaignEndModel>,
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::skirmish_shell::COMBO_FACE_H;

    #[test]
    fn the_final_mission_hides_continuation() {
        assert!(hidden_on_final_mission(CONTINUE));
        assert!(hidden_on_final_mission(COUNTRIES[1]));
        assert!(!hidden_on_final_mission(QUIT));
        assert!(!hidden_on_final_mission(ROW_CELLS[0][4]));
    }

    #[test]
    fn the_wide_page_centres_its_body_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1920, 1080), (1920, 1200), (3440, 1440)] {
            let wide = CoopScoreLayout::wide(w, h).unwrap();
            let page = CoopScoreLayout::new(w, h, true);
            let panel_x = wide.page.right_panel.top.x;
            let step = wide.page.scale.factor().ceil() as i32 + 1;
            let moved = wide.page.scale.dialog_rect().x - page.page.scale.dialog_rect().x;
            for (id, fitted) in page.controls.iter() {
                let placed = wide.controls.get(id).unwrap();
                assert_eq!((placed.y, placed.h), (fitted.y, fitted.h));
                if [PREVIEW, MODE_LABEL, MAP_LABEL].contains(&id) {
                    assert!((placed.x - fitted.x - moved).abs() <= 1, "{id:#x} at {w}x{h}");
                    assert!(placed.x >= panel_x, "{id:#x} at {w}x{h}");
                } else {
                    assert!((placed.x - fitted.x).abs() <= step, "{id:#x} at {w}x{h}");
                    assert!(placed.x >= 0 && placed.x + placed.w <= panel_x, "{w}x{h}");
                }
            }
            for id in [CONTINUE, QUIT] {
                assert!(wide.control_rect(id).unwrap().x >= panel_x, "{w}x{h}");
            }
        }
        assert!(CoopScoreLayout::wide(1024, 768).is_none());
    }
}
