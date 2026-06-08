pub mod ares_list;
pub(crate) mod catalog;
pub(crate) mod screen;

use crate::util::time::{Duration, Instant};

use crate::rules::ares_ui_settings::{CampaignButton, CampaignButtons};
use crate::rules::campaigns::CampaignRegistry;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ScaledRects, ShellScale, center_offset};
use crate::ui::shell::layout_data;
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use ares_list::{AresCampaignList, ListLayout};
use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

pub const CAMPAIGN_DIALOG: DialogResourceId = DialogResourceId(0x0094);

pub const ALLIED_EMBLEM: u16 = 0x06EA;

pub const BOOTCAMP_EMBLEM: u16 = 0x06EB;

pub const SOVIET_EMBLEM: u16 = 0x06EC;

pub const FOURTH_EMBLEM: u16 = 0x06ED;

pub const EMBLEMS: [u16; 4] = [ALLIED_EMBLEM, SOVIET_EMBLEM, BOOTCAMP_EMBLEM, FOURTH_EMBLEM];

pub fn emblem_slot(id: u16) -> Option<usize> {
    EMBLEMS.iter().position(|&emblem| emblem == id)
}

pub const DIFFICULTY_SLIDER: u16 = 0x050F;
pub const BACK_BUTTON: u16 = 0x0686;

pub const LOAD_BUTTON: u16 = 0x040E;
pub const CAMPAIGN_LIST: u16 = 0x0455;
pub(crate) const SAVED_GAME_BUTTON: u16 = 0x0689;
const SAVED_GAME_CONTROL: MenuPageButtonSpec = MenuPageButtonSpec::new(
    SAVED_GAME_BUTTON,
    149,
    "JIM:CampaignLoadSavedGame",
    "JIM:CampaignLoadSavedGameHelp",
);

pub const DIFFICULTY_MAX: i32 = 2;

pub const DIFFICULTY_LABEL_KEYS: [&str; 3] = ["TXT_EASY", "TXT_NORMAL", "TXT_HARD"];

pub const HOVER_VOICE_DELAY: Duration = Duration::from_millis(500);

pub const EMBLEM_FRAME_INTERVAL: Duration = Duration::from_millis(100);

pub const CAMPAIGN_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: CAMPAIGN_DIALOG,
    title_key: "GUI:CampaignMenu",
    stacked: &[],
    back: MenuPageButtonSpec::new(BACK_BUTTON, 253, "GUI:Back", "STT:CampaignButtonBack")
        .returning(-1),
};

pub fn nodes(menu: &CampaignMenu) -> NodeSpec {
    let slider = NodeSpec::new(NodeKind::Trackbar)
        .id(DIFFICULTY_SLIDER.into())
        .tooltip("STT:CampaignSliderDifficulty")
        .with(Prop::Max, Value::Int(DIFFICULTY_MAX))
        .with(Prop::ShowValue, Value::Bool(false));
    if let Some(list) = menu.list() {
        return ares_list::PAGE.nodes().child(list.node()).child(slider);
    }

    let emblems = [BOOTCAMP_EMBLEM, ALLIED_EMBLEM, SOVIET_EMBLEM, FOURTH_EMBLEM].map(|id| {
        let node = NodeSpec::new(NodeKind::Button).id(id.into());
        let tooltip = emblem_slot(id)
            .and_then(|slot| menu.campaign(slot))
            .map(|campaign| campaign.tooltip)
            .filter(|key| !key.is_empty());
        match tooltip {
            Some(key) => node.tooltip(key),
            None => node,
        }
    });
    CAMPAIGN_PAGE.nodes().children(emblems).child(slider)
}

pub(crate) fn headquarters_nodes(mut root: NodeSpec, headquarters: bool) -> NodeSpec {
    if headquarters {
        root = root.child(SAVED_GAME_CONTROL.node());
        for child in &mut root.children {
            for (prop, value) in &mut child.props {
                if matches!(prop, Prop::Label | Prop::Tooltip)
                    && let Value::Text(key) = value
                {
                    *key = headquarters_text_key(key).to_owned();
                }
            }
            if child.kind == NodeKind::Button {
                child.props.push((Prop::TabStop, Value::Bool(true)));
            }
        }
    }
    root
}

pub(crate) fn headquarters_text_key(key: &str) -> &str {
    match key {
        "GUI:Difficulty" => "JIM:CampaignDifficulty",
        "TXT_EASY" => "JIM:CampaignDifficultyEasy",
        "TXT_NORMAL" => "JIM:CampaignDifficultyNormal",
        "TXT_HARD" => "JIM:CampaignDifficultyHard",
        "GUI:SelectMission" | "GUI:SelectCampaign" => "JIM:CampaignSelectOperation",
        "GUI:StartGame" | "GUI:PlayMission" => "JIM:CampaignStartOperation",
        "GUI:Back" => "JIM:HqBack",
        "STT:CampaignButtonBack" => "JIM:CampaignBackHelp",
        "STT:CampaignButtonLoad" => "JIM:CampaignSelectOperation",
        "STT:CampaignSliderDifficulty" => "JIM:CampaignDifficultyHelp",
        "STT:AlliedCampaignIcon" => "JIM:CampaignAllied",
        "STT:SovietCampaignIcon" => "JIM:CampaignSoviet",
        "STT:CampaignAnimTutorial" => "JIM:CampaignTutorial",
        _ => key,
    }
}

fn add_saved_game_rect(page: &mut MenuPageLayout) {
    const SAVED_GAME_PAGE: MenuPageSpec = MenuPageSpec {
        stacked: &[SAVED_GAME_CONTROL],
        ..CAMPAIGN_PAGE
    };
    let layout =
        menu_page::compute_layout_for(&SAVED_GAME_PAGE, page.scale, page.screen.w, page.screen.h);
    if let Some(rect) = layout.button_rect(SAVED_GAME_BUTTON) {
        page.buttons.push(menu_page::MenuPageButtonRect {
            id: SAVED_GAME_BUTTON,
            rect,
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampaignSide {
    Allied,
    Soviet,
    BootCamp,
}

impl CampaignSide {

    pub const ALL: [CampaignSide; 2] = [CampaignSide::Allied, CampaignSide::Soviet];

    pub const ALL_RA2: [CampaignSide; 3] = [
        CampaignSide::BootCamp,
        CampaignSide::Allied,
        CampaignSide::Soviet,
    ];

    pub fn active() -> &'static [CampaignSide] {
        if crate::util::ra2_launch::enabled() {
            &Self::ALL_RA2
        } else {
            &Self::ALL
        }
    }

    pub fn emblem(self) -> u16 {
        match self {
            CampaignSide::Allied => ALLIED_EMBLEM,
            CampaignSide::Soviet => SOVIET_EMBLEM,
            CampaignSide::BootCamp => BOOTCAMP_EMBLEM,
        }
    }

    pub fn from_emblem(id: u16) -> Option<Self> {
        Self::ALL_RA2.into_iter().find(|side| side.emblem() == id)
    }

    pub fn in_slot(slot: usize) -> Option<Self> {
        Self::active()
            .iter()
            .copied()
            .find(|side| side.slot() == slot)
    }

    pub fn campaign_name(self) -> &'static str {
        match self {
            CampaignSide::Allied => "all1",
            CampaignSide::Soviet => "sov1",
            CampaignSide::BootCamp => "tut1",
        }
    }

    pub fn voice(self) -> &'static str {
        match self {
            CampaignSide::Allied => "AlliedCampaignSelect",
            CampaignSide::Soviet => "SovietCampaignSelect",
            CampaignSide::BootCamp => "BootCampSelect",
        }
    }

    pub fn caption_key(self) -> &'static str {
        match self {
            CampaignSide::Allied => "STT:AlliedCampaignIcon",
            CampaignSide::Soviet => "STT:SovietCampaignIcon",
            CampaignSide::BootCamp => "STT:CampaignAnimTutorial",
        }
    }

    pub fn slot(self) -> usize {
        match self {
            CampaignSide::Allied => 0,
            CampaignSide::Soviet => 1,
            CampaignSide::BootCamp => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmblemCampaign<'a> {

    pub battle: &'a str,

    pub caption: &'a str,

    pub tooltip: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CampaignMenu {

    Stock,

    Ares {
        buttons: CampaignButtons,
        slots: [Option<usize>; 4],
    },

    AresList(AresCampaignList),
}

impl CampaignMenu {

    pub(crate) fn from_authored_tracks(
        buttons: CampaignButtons,
        campaigns: Option<&CampaignRegistry>,
    ) -> Self {
        let slots = std::array::from_fn(|slot| {
            let battle = buttons.button(slot)?.battle();
            if battle.is_empty() || battle.eq_ignore_ascii_case("no") {
                return None;
            }
            campaigns?.find_index(battle).map(|_| slot)
        });
        Self::Ares { buttons, slots }
    }

    pub fn ares(buttons: CampaignButtons) -> Self {
        let valid = buttons.valid();
        let order = if valid[3] {
            [Some(0), Some(1), Some(2), Some(3)]
        } else {
            [Some(0), None, Some(1), Some(2)]
        };
        let slots = order.map(|campaign| campaign.filter(|&index| valid[index]));
        Self::Ares { buttons, slots }
    }

    pub fn list(&self) -> Option<&AresCampaignList> {
        match self {
            Self::AresList(list) => Some(list),
            Self::Stock | Self::Ares { .. } => None,
        }
    }

    pub fn ares_button(&self, slot: usize) -> Option<&CampaignButton> {
        match self {
            Self::Stock | Self::AresList(_) => None,
            Self::Ares { buttons, slots } => buttons.button((*slots.get(slot)?)?),
        }
    }

    pub fn campaign(&self, slot: usize) -> Option<EmblemCampaign<'_>> {
        match self {
            Self::Stock => CampaignSide::in_slot(slot).map(|side| EmblemCampaign {
                battle: side.campaign_name(),
                caption: side.caption_key(),
                tooltip: side.caption_key(),
            }),

            Self::Ares { .. } => self.ares_button(slot).map(|button| EmblemCampaign {
                battle: button.battle(),
                caption: button.subline(),
                tooltip: button.tooltip(),
            }),
            Self::AresList(_) => None,
        }
    }

    pub fn voice<'a>(
        &'a self,
        slot: usize,
        campaigns: Option<&'a CampaignRegistry>,
    ) -> Option<&'a str> {
        match self {
            Self::Stock => CampaignSide::in_slot(slot).map(CampaignSide::voice),
            Self::Ares { .. } => {
                let campaigns = campaigns?;
                let index = campaigns.find_index(self.campaign(slot)?.battle)?;
                Some(campaigns.get(index)?.hover_sound()).filter(|sound| !sound.is_empty())
            }
            Self::AresList(_) => None,
        }
    }
}

fn ares_place(slots: &[Option<usize>; 4], slot: usize) -> Option<usize> {

    const MOVES: [(usize, usize, usize); 4] = [(1, 2, 0), (0, 3, 0), (3, 4, 1), (2, 5, 1)];
    slots.get(slot)?.as_ref()?;
    let (neighbour, side, centre) = MOVES[slot];
    Some(if slots[neighbour].is_some() {
        side
    } else {
        centre
    })
}

fn ares_places(allied: RectPx, soviet_top: i32) -> ([RectPx; 6], [RectPx; 6]) {

    let (cx, cy) = (allied.w * 4 / 5, allied.h);

    let row2 = soviet_top;
    let width = allied.x + allied.x + allied.w;
    let side = (width - 2 * cx) / 3;
    let lefts = [(width - cx) / 2, side, width - side - cx];
    let place = |x, y| RectPx::new(x, y, cx, cy);
    let emblems = [
        place(lefts[0], allied.y),
        place(lefts[0], row2),
        place(lefts[1], allied.y),
        place(lefts[2], allied.y),
        place(lefts[1], row2),
        place(lefts[2], row2),
    ];
    let captions = std::array::from_fn(|index| {
        let emblem = emblems[index];
        let widen = if index < 2 { (width - cx) / 2 } else { 15 };
        RectPx::new(emblem.x - widen, emblem.y + cy, cx + 2 * widen, 20)
    });
    (emblems, captions)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignLayout {
    pub page: MenuPageLayout,

    pub list_page: MenuPageLayout,
    pub allied: RectPx,
    pub soviet: RectPx,

    pub bootcamp: RectPx,
    pub allied_caption: RectPx,
    pub soviet_caption: RectPx,
    pub bootcamp_caption: RectPx,
    pub slider: RectPx,
    pub difficulty_label: RectPx,
    pub difficulty_value: RectPx,

    pub ares_emblems: [RectPx; 6],
    pub ares_captions: [RectPx; 6],

    pub scale: ShellScale,
}

impl CampaignLayout {
    pub(crate) fn with_saved_game_button(mut self, visible: bool) -> Self {
        if visible {
            add_saved_game_rect(&mut self.page);
            add_saved_game_rect(&mut self.list_page);
        }
        self
    }

    pub fn emblem(&self, side: CampaignSide) -> RectPx {
        match side {
            CampaignSide::Allied => self.allied,
            CampaignSide::Soviet => self.soviet,
            CampaignSide::BootCamp => self.bootcamp,
        }
    }

    pub fn caption(&self, side: CampaignSide) -> RectPx {
        match side {
            CampaignSide::Allied => self.allied_caption,
            CampaignSide::Soviet => self.soviet_caption,
            CampaignSide::BootCamp => self.bootcamp_caption,
        }
    }

    pub fn difficulty_ground(&self, menu: &CampaignMenu) -> RectPx {
        let (slider, labels) = match menu.list().map(|list| self.list(list)) {
            Some(list) => (list.slider, [list.difficulty_label, list.difficulty_value]),
            None => (self.slider, [self.difficulty_label, self.difficulty_value]),
        };
        let pad = (8.0 * self.scale.factor()).round() as i32;
        labels.into_iter().fold(slider, RectPx::union).outset(pad)
    }

    pub fn emblem_rect(&self, menu: &CampaignMenu, slot: usize) -> Option<RectPx> {
        match menu {
            CampaignMenu::Stock => CampaignSide::in_slot(slot).map(|side| self.emblem(side)),
            CampaignMenu::Ares { slots, .. } => {
                ares_place(slots, slot).map(|place| self.ares_emblems[place])
            }
            CampaignMenu::AresList(_) => None,
        }
    }

    pub fn caption_rect(&self, menu: &CampaignMenu, slot: usize) -> Option<RectPx> {
        match menu {
            CampaignMenu::Stock => CampaignSide::in_slot(slot).map(|side| self.caption(side)),
            CampaignMenu::Ares { slots, .. } => {
                ares_place(slots, slot).map(|place| self.ares_captions[place])
            }
            CampaignMenu::AresList(_) => None,
        }
    }

    pub fn page(&self, menu: &CampaignMenu) -> &MenuPageLayout {
        match menu.list() {
            Some(_) => &self.list_page,
            None => &self.page,
        }
    }

    pub fn list(&self, list: &AresCampaignList) -> ListLayout {
        let mut layout = ListLayout::new(list);
        if self.page.is_wide() {
            layout.move_left(self.page.wide_shift());
        }
        layout.scaled_rects(self.scale)
    }

    pub fn slider_rect(&self, menu: &CampaignMenu) -> RectPx {
        match menu.list() {
            Some(list) => self.list(list).slider,
            None => self.slider,
        }
    }

    pub fn control_rect(&self, menu: &CampaignMenu, id: u16) -> Option<RectPx> {
        if let Some(list) = menu.list() {
            let list = self.list(list);
            return list
                .control_rect(id)
                .or_else(|| self.list_page.button_rect(id));
        }
        match emblem_slot(id) {
            Some(slot) => self.emblem_rect(menu, slot),
            None if id == DIFFICULTY_SLIDER => Some(self.slider),
            None => self.page.button_rect(id),
        }
    }
}

const OVERRIDE_MIN_WIDTH: u32 = 800;

fn compute_ra2_layout(
    page: MenuPageLayout,
    list_page: MenuPageLayout,
    screen_w: u32,
    screen_h: u32,
) -> CampaignLayout {
    let dx = if screen_w < OVERRIDE_MIN_WIDTH {
        0
    } else {
        center_offset(screen_w as i32, 800)
    };
    let dy = if screen_w < OVERRIDE_MIN_WIDTH {
        0
    } else {
        center_offset(screen_h as i32, 600)
    };
    let at = |x: i32, y: i32, w: i32, h: i32| RectPx::new(x + dx, y + dy, w, h);
    let (allied, soviet) = (at(30, 26, 570, 135), at(98, 298, 444, 149));
    let (ares_emblems, ares_captions) = ares_places(allied, soviet.y);
    CampaignLayout {
        page,
        list_page,
        allied,
        bootcamp: at(82, 187, 468, 108),
        soviet,
        allied_caption: at(30, 161, 570, 20),
        bootcamp_caption: at(82, 295, 468, 20),
        soviet_caption: at(98, 447, 444, 20),
        slider: at(177, 509, 272, 21),
        difficulty_label: at(177, 476, 141, 20),
        difficulty_value: at(309, 476, 141, 20),
        ares_emblems,
        ares_captions,
        scale: crate::ui::shell::geom::RETAIL_SCALE,
    }
}

pub fn compute_layout(screen_w: u32, screen_h: u32) -> CampaignLayout {
    let page = menu_page::compute_layout(&CAMPAIGN_PAGE, screen_w, screen_h);
    let list_page = menu_page::compute_layout(&ares_list::PAGE, screen_w, screen_h);

    if crate::util::ra2_launch::enabled() {
        return compute_ra2_layout(page, list_page, screen_w, screen_h);
    }

    let section = if screen_w < OVERRIDE_MIN_WIDTH {
        "0x94"
    } else {
        "0x94.Wide"
    };
    let rects = layout_data::place(
        section,
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w as i32,
        screen_h as i32,
    );
    let rect = |id| rects.get(id).unwrap_or_default();
    let (allied, soviet) = (rect(ALLIED_EMBLEM), rect(SOVIET_EMBLEM));
    let (ares_emblems, ares_captions) = ares_places(allied, soviet.y);
    CampaignLayout {
        page,
        list_page,
        allied,
        soviet,

        bootcamp: rect(ALLIED_EMBLEM),
        allied_caption: rect(0x7A7),
        soviet_caption: rect(0x7A8),
        bootcamp_caption: rect(0x7A7),
        slider: rect(DIFFICULTY_SLIDER),
        difficulty_label: rect(0xFF00),
        difficulty_value: rect(0xFF01),
        ares_emblems,
        ares_captions,
        scale: crate::ui::shell::geom::RETAIL_SCALE,
    }
}

pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<CampaignLayout> {
    let page = menu_page::compute_wide_layout(&CAMPAIGN_PAGE, screen_w, screen_h)?;
    let list_page = menu_page::compute_wide_layout(&ares_list::PAGE, screen_w, screen_h)?;
    let authored = compute_layout(800, 600);
    let placed = |rect| page.wide_content(rect);
    Some(CampaignLayout {
        allied: placed(authored.allied),
        soviet: placed(authored.soviet),
        bootcamp: placed(authored.bootcamp),
        allied_caption: placed(authored.allied_caption),
        soviet_caption: placed(authored.soviet_caption),
        bootcamp_caption: placed(authored.bootcamp_caption),
        slider: placed(authored.slider),
        difficulty_label: placed(authored.difficulty_label),
        difficulty_value: placed(authored.difficulty_value),
        ares_emblems: authored.ares_emblems.map(placed),
        ares_captions: authored.ares_captions.map(placed),
        scale: page.scale,
        page,
        list_page,
    })
}

jimao_gui::scaled_rects!(CampaignLayout {
    [scale]
    page, list_page, allied, soviet, bootcamp, allied_caption, soviet_caption,
    bootcamp_caption, slider, difficulty_label, difficulty_value, ares_emblems, ares_captions
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EmblemAnimation {

    next_frame: usize,

    shown_frame: usize,

    next_step_at: Option<Instant>,
}

impl EmblemAnimation {
    pub fn shown_frame(&self) -> usize {
        self.shown_frame
    }

    pub fn running(&self) -> bool {
        self.next_step_at.is_some()
    }

    fn reset(&mut self) {
        *self = Self::default();
    }

    fn start(&mut self, now: Instant) {
        if self.next_step_at.is_none() {
            self.next_step_at = Some(now + EMBLEM_FRAME_INTERVAL);
        }
    }

    fn advance(&mut self, now: Instant, frame_count: usize) {
        let Some(due) = self.next_step_at else {
            return;
        };
        if now < due || frame_count == 0 {
            return;
        }
        self.shown_frame = self.next_frame;
        self.next_frame = (self.next_frame + 1) % frame_count;
        if self.next_frame == 0 {
            self.next_step_at = None;
            return;
        }
        let mut next = due + EMBLEM_FRAME_INTERVAL;
        while next <= now {
            next += EMBLEM_FRAME_INTERVAL;
        }
        self.next_step_at = Some(next);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignShellState {
    menu: CampaignMenu,
    selected_side: Option<usize>,
    hovered: Option<usize>,
    pending_voice: Option<(usize, Instant)>,
    emblems: [EmblemAnimation; 4],

    difficulty: i32,

    listed: Option<usize>,
}

impl CampaignShellState {

    pub fn open(options_difficulty: i32, menu: CampaignMenu) -> Self {
        let selected_side = (0..EMBLEMS.len()).find(|&slot| menu.campaign(slot).is_some());
        Self {
            menu,
            selected_side,
            hovered: None,
            pending_voice: None,
            emblems: [EmblemAnimation::default(); 4],
            difficulty: options_difficulty.clamp(0, DIFFICULTY_MAX),
            listed: None,
        }
    }

    pub fn menu(&self) -> &CampaignMenu {
        &self.menu
    }

    pub(crate) fn selected_side(&self) -> Option<usize> {
        self.selected_side
    }

    pub(crate) fn select_side(&mut self, slot: usize) -> bool {
        if self.selected_side == Some(slot) || self.menu.campaign(slot).is_none() {
            return false;
        }
        self.selected_side = Some(slot);
        true
    }

    pub fn list_selected(&mut self, row: usize) -> Option<usize> {
        let campaign = self.menu.list()?.campaign(row)?;
        if self.listed == Some(campaign) {
            return None;
        }
        self.listed = Some(campaign);
        Some(campaign)
    }

    pub fn listed(&self) -> Option<usize> {
        self.listed
    }

    pub fn enabled(&self) -> Option<(u16, bool)> {
        self.menu
            .list()
            .map(|_| (LOAD_BUTTON, self.listed.is_some()))
    }

    pub fn difficulty(&self) -> i32 {
        self.difficulty
    }

    pub fn difficulty_label_key(&self) -> &'static str {
        DIFFICULTY_LABEL_KEYS[self.difficulty as usize]
    }

    pub fn hovered(&self) -> Option<usize> {
        self.hovered
    }

    pub fn emblem(&self, slot: usize) -> &EmblemAnimation {
        &self.emblems[slot]
    }

    fn emblem_mut(&mut self, slot: usize) -> &mut EmblemAnimation {
        &mut self.emblems[slot]
    }

    pub fn pointer_moved(&mut self, emblem_under: Option<usize>, now: Instant) {
        if emblem_under == self.hovered {
            return;
        }
        if let Some(old) = self.hovered.take() {
            self.emblem_mut(old).reset();
        }
        self.pending_voice = None;
        if let Some(slot) = emblem_under {
            self.pending_voice = Some((slot, now + HOVER_VOICE_DELAY));
            self.emblem_mut(slot).start(now);
            self.hovered = Some(slot);
        }
    }

    pub fn select(&mut self) {
        if let Some(hovered) = self.hovered {
            self.emblem_mut(hovered).reset();
        }
    }

    pub fn pointer_up(&mut self, emblem_under: Option<usize>, now: Instant) {
        match emblem_under {
            Some(slot) => {
                if let Some(old) = self.hovered.take() {
                    self.emblem_mut(old).reset();
                }
                self.emblem_mut(slot).reset();
                self.emblem_mut(slot).start(now);
                self.hovered = Some(slot);
            }
            None => {
                if let Some(old) = self.hovered.take() {
                    self.emblem_mut(old).reset();
                }
            }
        }
    }

    pub fn take_selection_voice(&mut self) -> Option<usize> {
        self.pending_voice.take().map(|(slot, _)| slot)
    }

    pub fn take_due_voice(&mut self, now: Instant) -> Option<usize> {
        let (slot, due) = self.pending_voice?;

        if now <= due {
            return None;
        }
        self.pending_voice = None;
        Some(slot)
    }

    pub fn advance_emblems(&mut self, now: Instant, frame_counts: [usize; 4]) -> bool {
        let mut changed = false;
        for (emblem, frames) in self.emblems.iter_mut().zip(frame_counts) {
            let before = emblem.shown_frame;
            let running = emblem.running();
            emblem.advance(now, frames);
            changed |= running && emblem.shown_frame != before;
        }
        changed
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        let voice = self.pending_voice.map(|(_, due)| due);
        let emblems = self.emblems.iter().filter_map(|emblem| emblem.next_step_at);
        voice.into_iter().chain(emblems).min()
    }

    pub fn set_difficulty(&mut self, position: i32) -> bool {
        let position = position.clamp(0, DIFFICULTY_MAX);
        let changed = position != self.difficulty;
        self.difficulty = position;
        changed
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::rules::ares_ui_settings::CampaignMenuSettings;

    fn t0() -> Instant {
        Instant::now()
    }

    fn open() -> CampaignShellState {
        CampaignShellState::open(1, CampaignMenu::Stock)
    }

    const ALLIED: usize = 0;
    const SOVIET: usize = 1;

    #[test]
    fn wide_screens_take_the_fixed_control_rects_centred() {
        let layout = compute_layout(800, 600);
        assert_eq!(layout.allied, RectPx::new(141, 58, 348, 136));
        assert_eq!(layout.slider, RectPx::new(177, 265, 272, 22));
        assert_eq!(layout.difficulty_value, RectPx::new(309, 291, 141, 20));
        let wide = compute_layout(1024, 768);
        assert_eq!(wide.soviet, RectPx::new(141 + 112, 364 + 84, 348, 136));
        let small = compute_layout(640, 480);
        assert_eq!(
            small.slider,
            crate::ui::shell::geom::dlu_rect(137, 140, 140, 14)
        );
    }

    #[test]
    fn layout_puts_back_on_the_last_row() {
        let layout = compute_layout(800, 600);
        assert_eq!(
            layout.page.button_rect(BACK_BUTTON),
            Some(RectPx::new(644, 535, 156, 42))
        );
        assert!(
            layout.page.buttons.len() == 1,
            "only Back is on the right panel"
        );
    }

    #[test]
    fn slider_starts_at_the_options_difficulty_clamped_to_its_range() {
        let open = |difficulty| CampaignShellState::open(difficulty, CampaignMenu::Stock);
        assert_eq!(open(1).difficulty(), 1);
        assert_eq!(open(4).difficulty(), 2);
        assert_eq!(open(-3).difficulty(), 0);
        assert_eq!(open(1).difficulty_label_key(), "TXT_NORMAL");
    }

    fn page() -> (jimao_gui::Gui, CampaignLayout) {
        use crate::ui::shell::page as shell_page;
        let scale = crate::ui::shell::geom::shell_scale(1600, 1200);
        let layout = crate::ui::shell::geom::fit_window(1600, 1200, compute_layout);
        let mut gui = jimao_gui::Gui::new(16);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        let dialog = gui
            .push_dialog(root, jimao_gui::DialogKind::Page)
            .unwrap();
        gui.set_dialog_scale(dialog, scale);
        shell_page::ensure_built(&mut gui, root, || nodes(&CampaignMenu::Stock));
        shell_page::sync_rects(&mut gui, root, |id| {
            layout.control_rect(&CampaignMenu::Stock, id)
        });
        shell_page::set(&mut gui, root, DIFFICULTY_SLIDER, Prop::Pos, Value::Int(1));
        (gui, layout)
    }

    fn click(gui: &mut jimao_gui::Gui, (x, y): (i32, i32), up: Option<(i32, i32)>) {
        use jimao_gui::{InputEvent, MouseButton::Left};
        gui.input(InputEvent::PointerMove { x, y }, 0);
        gui.input(InputEvent::PointerDown { x, y, button: Left }, 0);
        let (x, y) = up.unwrap_or((x, y));
        gui.input(InputEvent::PointerMove { x, y }, 0);
        gui.input(InputEvent::PointerUp { x, y, button: Left }, 0);
    }

    fn events(gui: &mut jimao_gui::Gui) -> Vec<crate::ui::shell::page::PageEvent> {
        let events = gui.drain_events();
        crate::ui::shell::page::page_events(gui, events)
    }

    #[test]
    fn an_emblem_selects_on_a_release_over_its_own_press() {
        use crate::ui::shell::page::{PageCue, PageEvent};
        let (mut gui, layout) = page();
        let centre = |r: RectPx| (r.x + r.w / 2, r.y + r.h / 2);
        click(&mut gui, centre(layout.soviet), None);
        assert_eq!(
            events(&mut gui),
            [
                PageEvent::Cue(PageCue::Button),
                PageEvent::Activated(SOVIET_EMBLEM)
            ]
        );
        click(&mut gui, centre(layout.allied), Some(centre(layout.soviet)));
        assert_eq!(events(&mut gui), [PageEvent::Cue(PageCue::Button)]);
    }

    #[test]
    fn a_stretched_slider_presses_and_drags_on_its_authored_track() {
        use crate::ui::shell::page::PageEvent;

        let (mut gui, _) = page();
        let at = |x: i32, y: i32| (2 * (177 + x), 2 * (265 + y));
        click(&mut gui, at(40, 3), None);
        let slid = |value, final_| PageEvent::Slid {
            id: DIFFICULTY_SLIDER,
            value,
            final_,
        };
        assert_eq!(
            events(&mut gui),
            [slid(1, true)],
            "above the admitted strip"
        );
        click(&mut gui, at(40, 10), Some(at(200, 10)));
        assert_eq!(
            events(&mut gui),
            [slid(0, false), slid(0, true)],
            "a rail press does not drag"
        );
        click(&mut gui, at(5, 10), Some(at(200, 10)));
        assert_eq!(events(&mut gui), [slid(2, false), slid(2, true)]);
    }

    #[test]
    fn hovering_an_emblem_queues_its_voice_after_half_a_second() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        assert_eq!(state.hovered(), Some(ALLIED));
        assert_eq!(
            state.take_due_voice(start + Duration::from_millis(500)),
            None
        );
        assert_eq!(
            state.take_due_voice(start + Duration::from_millis(501)),
            Some(ALLIED)
        );
        assert_eq!(
            state.take_due_voice(start + Duration::from_secs(2)),
            None,
            "plays once"
        );
    }

    #[test]
    fn leaving_the_emblem_before_the_delay_cancels_the_voice() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);

        state.pointer_moved(None, start + Duration::from_millis(200));
        assert_eq!(state.hovered(), None);
        assert_eq!(state.take_due_voice(start + Duration::from_secs(1)), None);
        assert!(!state.emblem(ALLIED).running());
    }

    #[test]
    fn a_hovered_emblem_plays_once_at_100_ms_a_frame_and_keeps_its_last_frame() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        let frames = [4; 4];
        assert!(!state.advance_emblems(start + Duration::from_millis(99), frames));
        assert_eq!(state.emblem(ALLIED).shown_frame(), 0);
        for (ms, frame) in [(100, 0), (200, 1), (300, 2), (400, 3)] {
            state.advance_emblems(start + Duration::from_millis(ms), frames);
            assert_eq!(state.emblem(ALLIED).shown_frame(), frame, "at {ms} ms");
        }
        assert!(!state.emblem(ALLIED).running(), "the wrap stops it");
        state.advance_emblems(start + Duration::from_secs(5), frames);
        assert_eq!(state.emblem(ALLIED).shown_frame(), 3);

        state.pointer_moved(None, start + Duration::from_secs(6));
        assert_eq!(state.emblem(ALLIED).shown_frame(), 0);
    }

    #[test]
    fn a_release_on_another_emblem_moves_the_highlight_there() {
        let start = t0();
        let mut state = open();
        state.pointer_up(Some(SOVIET), start);
        assert_eq!(state.hovered(), Some(SOVIET));
        assert!(state.emblem(SOVIET).running());
    }

    #[test]
    fn a_selection_keeps_the_emblem_hovered_so_moving_on_it_queues_no_voice() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        state.advance_emblems(start + Duration::from_millis(100), [5; 4]);
        let at = start + Duration::from_millis(150);
        state.select();
        assert_eq!(state.take_selection_voice(), Some(ALLIED));
        assert_eq!(state.hovered(), Some(ALLIED));
        assert_eq!(state.emblem(ALLIED).shown_frame(), 0);
        assert!(!state.emblem(ALLIED).running());
        state.pointer_moved(Some(ALLIED), at);
        assert_eq!(state.take_due_voice(at + Duration::from_secs(1)), None);
        assert!(!state.emblem(ALLIED).running());
    }

    #[test]
    fn an_uncaptured_release_on_the_hovered_emblem_restarts_it() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(SOVIET), start);
        for ms in [100, 200] {
            state.advance_emblems(start + Duration::from_millis(ms), [5; 4]);
        }
        assert_eq!(state.emblem(SOVIET).shown_frame(), 1);
        let at = start + Duration::from_millis(250);
        state.pointer_up(Some(SOVIET), at);
        assert_eq!(state.emblem(SOVIET).shown_frame(), 0);
        state.advance_emblems(at + Duration::from_millis(100), [5; 4]);
        assert_eq!(state.emblem(SOVIET).shown_frame(), 0);
        assert!(
            state
                .take_due_voice(start + Duration::from_millis(501))
                .is_some(),
            "the queued voice survives the release"
        );
    }

    #[test]
    fn a_stalled_timer_paints_one_step() {
        let start = t0();
        let mut state = open();
        state.pointer_moved(Some(ALLIED), start);
        state.advance_emblems(start + Duration::from_millis(450), [5; 4]);
        assert_eq!(state.emblem(ALLIED).shown_frame(), 0);
        assert_eq!(
            state.next_deadline(),
            Some(start + Duration::from_millis(500))
        );
    }

    #[test]
    fn ares_three_campaigns_stand_one_above_two() {
        let uimd = b"[UISettings]\nCampaign3=YURI1\nCampaign3.Image=FSYLG.SHP\n";
        let settings = CampaignMenuSettings::from_uimd_bytes(Some(uimd), |_| true);
        let menu = CampaignMenu::ares(settings.buttons);
        let battles: Vec<_> = (0..4)
            .map(|slot| menu.campaign(slot).map(|campaign| campaign.battle))
            .collect();
        assert_eq!(battles, [Some("ALL1"), None, Some("SOV1"), Some("YURI1")]);

        let layout = compute_layout(800, 600);
        let emblems: Vec<_> = (0..4).map(|slot| layout.emblem_rect(&menu, slot)).collect();
        let place = |x, y| Some(RectPx::new(x, y, 278, 136));
        assert_eq!(
            emblems,
            [place(176, 58), None, place(24, 364), place(328, 364)]
        );
        assert_eq!(
            layout.caption_rect(&menu, 0),
            Some(RectPx::new(0, 194, 630, 20))
        );
        assert_eq!(
            layout.caption_rect(&menu, 3),
            Some(RectPx::new(313, 500, 308, 20))
        );
        assert_eq!(layout.control_rect(&menu, SOVIET_EMBLEM), None);
        assert_eq!(layout.control_rect(&menu, FOURTH_EMBLEM), place(328, 364));
    }

    #[test]
    fn ares_lists_the_visible_campaigns_and_enables_play_on_a_new_selection() {
        use crate::rules::ini_parser::IniFile;
        let mut campaigns = CampaignRegistry::default();
        let battles = "[Battles]\n1=ALL1\n2=SOV1\n3=TEST1\n4=YURI1\n\
                       [ALL1]\nCD=1\n[SOV1]\nCD=1\n[TEST1]\nDebugOnly=yes\n[YURI1]\nCD=1\n";
        let movies = crate::rules::movies::MovieRegistry::default();
        campaigns.apply_ini(&IniFile::from_str(battles), &movies);
        let uimd = b"[UISettings]\nCampaignList=yes\nCampaignListSize=2\n";
        let settings = CampaignMenuSettings::from_uimd_bytes(Some(uimd), |_| true).list;
        let list = AresCampaignList::new(settings, Some(&campaigns));
        assert_eq!(list.campaigns(), [0, 1, 3], "TEST1 is DebugOnly");
        let menu = CampaignMenu::AresList(list);

        let layout = compute_layout(800, 600);
        let list = layout.list(menu.list().unwrap());
        assert_eq!(list.list, RectPx::new(126, 70, 377, 59));
        assert_eq!(list.slider, RectPx::new(180, 158, 272, 22));
        assert_eq!(list.difficulty_value, RectPx::new(316, 184, 136, 20));
        assert_eq!(list.summary, Some(RectPx::new(126, 223, 379, 120)));
        assert_eq!(layout.control_rect(&menu, ALLIED_EMBLEM), None);
        assert!(layout.control_rect(&menu, LOAD_BUTTON).is_some());

        let mut state = CampaignShellState::open(1, menu);
        assert_eq!(state.enabled(), Some((LOAD_BUTTON, false)));
        assert_eq!(state.list_selected(2), Some(3), "YURI1's sound plays");
        assert_eq!(state.enabled(), Some((LOAD_BUTTON, true)));
        assert_eq!(state.list_selected(2), None, "the same campaign is quiet");
        assert_eq!(state.list_selected(0), Some(0));
        assert_eq!(state.listed(), Some(0));
    }

    #[test]
    fn the_wide_page_centres_its_emblems_beside_the_docked_panel() {
        use crate::rules::ini_parser::IniFile;
        let stock = CampaignMenu::Stock;
        let uimd = b"[UISettings]\nCampaign3=YURI1\nCampaign3.Image=FSYLG.SHP\n";
        let settings = CampaignMenuSettings::from_uimd_bytes(Some(uimd), |_| true);
        let ares = CampaignMenu::ares(settings.buttons);
        let mut campaigns = CampaignRegistry::default();
        let battles = "[Battles]\n1=ALL1\n[ALL1]\nCD=1\n";
        let movies = crate::rules::movies::MovieRegistry::default();
        campaigns.apply_ini(&IniFile::from_str(battles), &movies);
        let uimd = b"[UISettings]\nCampaignList=yes\n";
        let settings = CampaignMenuSettings::from_uimd_bytes(Some(uimd), |_| true).list;
        let listed = CampaignMenu::AresList(AresCampaignList::new(settings, Some(&campaigns)));
        let apart = |a: RectPx, b: RectPx| a.y + a.h <= b.y || b.y + b.h <= a.y;
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = compute_wide_layout(w, h).unwrap();
            let page = crate::ui::shell::geom::fit_window(w, h, compute_layout);
            assert!(wide.page.is_wide(), "{w}x{h}");
            assert!(!page.page.is_wide(), "{w}x{h}");
            assert_eq!(wide.scale, wide.page.scale, "{w}x{h}");
            let panel_x = wide.page.right_panel.top.x;
            let step = wide.scale.factor().ceil() as i32 + 1;
            for (placed, centred) in [
                (wide.allied, page.allied),
                (wide.soviet, page.soviet),
                (wide.allied_caption, page.allied_caption),
                (wide.soviet_caption, page.soviet_caption),
                (wide.slider, page.slider),
                (wide.difficulty_label, page.difficulty_label),
                (wide.difficulty_value, page.difficulty_value),
            ] {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                assert!(placed.x + placed.w < panel_x, "{w}x{h}");
            }

            let slider = wide.scale.base_rect(wide.slider);
            let authored = compute_layout(800, 600).slider;
            assert_eq!((slider.w, slider.h), (authored.w, authored.h), "{w}x{h}");

            let ground = wide.difficulty_ground(&stock);
            for part in [wide.slider, wide.difficulty_label, wide.difficulty_value] {
                assert!(ground.contains(part.x, part.y), "{w}x{h}");
                assert!(ground.contains(part.x + part.w - 1, part.y + part.h - 1));
            }
            for part in [wide.allied, wide.allied_caption, wide.soviet] {
                assert!(apart(ground, part), "{w}x{h}");
            }

            assert_eq!(wide.control_rect(&stock, ALLIED_EMBLEM), Some(wide.allied));
            assert_eq!(wide.control_rect(&stock, DIFFICULTY_SLIDER), Some(wide.slider));
            assert_eq!(
                wide.control_rect(&stock, BACK_BUTTON),
                wide.page.button_rect(BACK_BUTTON)
            );

            let beside = |placed: RectPx, centred: RectPx| {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                assert!(placed.x >= 0 && placed.x + placed.w <= panel_x, "{w}x{h}");
            };
            for slot in (0..4).filter(|&slot| ares.campaign(slot).is_some()) {
                let emblem = |layout: &CampaignLayout| layout.emblem_rect(&ares, slot);
                beside(emblem(&wide).unwrap(), emblem(&page).unwrap());
            }
            for id in [CAMPAIGN_LIST, DIFFICULTY_SLIDER] {
                let control = |layout: &CampaignLayout| layout.control_rect(&listed, id);
                beside(control(&wide).unwrap(), control(&page).unwrap());
            }
            let (list, centred) = (listed.list().unwrap(), listed.list().unwrap());
            let (list, centred) = (wide.list(list), page.list(centred));
            beside(list.summary.unwrap(), centred.summary.unwrap());
            let ground = wide.difficulty_ground(&listed);
            assert!(ground.contains(list.slider.x, list.slider.y), "{w}x{h}");
            assert!(apart(ground, list.list), "{w}x{h}");
            assert!(wide.page(&listed).is_wide(), "{w}x{h}");
            let load = wide.control_rect(&listed, LOAD_BUTTON).unwrap();
            assert!(load.x >= panel_x, "{w}x{h}");
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(compute_wide_layout(w, h).is_none(), "{w}x{h}");
        }
    }
}
