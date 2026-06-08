use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

use super::descriptor::DialogResourceId;
use super::geom::RectPx;
use super::in_game_shell::{self, InGameShellLayout};
use super::layout_data;
use crate::ui::shell::geom::ShellAlign;
use jimao_gui::shell::trackbar::TrackbarRange;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum PauseMenuButton {
    GameControls,
    Load,
    Save,
    Delete,
    Abort,
    Resume,

    SharedPause,

    Keyboard,
}

impl PauseMenuButton {
    pub const NATIVE: [Self; 6] = [
        Self::GameControls,
        Self::Load,
        Self::Save,
        Self::Delete,
        Self::Abort,
        Self::Resume,
    ];
    pub const ALL: [Self; 8] = [
        Self::GameControls,
        Self::Load,
        Self::Save,
        Self::Delete,
        Self::Abort,
        Self::Resume,
        Self::SharedPause,
        Self::Keyboard,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PauseMenuTemplate {

    #[default]
    Offline,

    Network,

    Internet,
}

impl PauseMenuTemplate {

    pub const fn select(offline: bool, jol: bool, local_defeated: bool) -> Self {
        if offline {
            Self::Offline
        } else if jol && !local_defeated {
            Self::Internet
        } else {
            Self::Network
        }
    }

    pub const fn dialog(self) -> DialogResourceId {
        match self {
            Self::Offline => DialogResourceId(0xB5),
            Self::Network => DialogResourceId(0xBBA),
            Self::Internet => DialogResourceId(0xFF),
        }
    }

    pub fn id(self, button: PauseMenuButton) -> u16 {
        match button {
            PauseMenuButton::SharedPause => 0x7E60,
            PauseMenuButton::Keyboard => 0x7E61,
            button => self.control(button).map_or(0, |control| control.id),
        }
    }

    pub fn button(self, id: u16) -> Option<PauseMenuButton> {
        PauseMenuButton::ALL
            .into_iter()
            .find(|button| self.id(*button) == id)
    }

    pub const fn buttons(self) -> &'static [PauseMenuButton] {
        match self {
            Self::Offline => &PauseMenuButton::NATIVE,
            Self::Network | Self::Internet => &[
                PauseMenuButton::GameControls,
                PauseMenuButton::Abort,
                PauseMenuButton::Resume,
            ],
        }
    }

    const fn section(self) -> &'static str {
        match self {
            Self::Offline => "0xB5",
            Self::Network => "0xBBA",
            Self::Internet => "0xFF",
        }
    }

    pub fn control(self, button: PauseMenuButton) -> Option<&'static PauseMenuControl> {
        let table: &[PauseMenuControl] = match self {
            Self::Offline => &B5_BUTTONS,
            Self::Network => &BBA_BUTTONS,
            Self::Internet => &FF_BUTTONS,
        };
        let index = self.buttons().iter().position(|b| *b == button)?;
        Some(&table[index])
    }

    pub const fn title(self) -> PauseMenuControl {
        match self {
            Self::Offline | Self::Network => PauseMenuControl {
                id: TITLE,
                csf_key: "GUI:GameOptions",
                fallback: "Game Options",
                help: None,
            },
            Self::Internet => PauseMenuControl {
                id: TITLE,
                csf_key: "GUI:OptionsInternet",
                fallback: "Internet Options",
                help: None,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseMenuButtonState {
    pub pressed: bool,
    pub highlighted: bool,
    pub enabled: bool,
}

impl Default for PauseMenuButtonState {
    fn default() -> Self {
        Self {
            pressed: false,
            highlighted: false,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseMenuControl {
    pub id: u16,
    pub csf_key: &'static str,
    pub fallback: &'static str,
    pub help: Option<&'static str>,
}

impl PauseMenuControl {
    pub const fn caption(self) -> (&'static str, &'static str) {
        (self.csf_key, self.fallback)
    }
}

const fn button(
    id: u16,
    (csf_key, fallback): (&'static str, &'static str),
    help: &'static str,
) -> PauseMenuControl {
    PauseMenuControl {
        id,
        csf_key,
        fallback,
        help: Some(help),
    }
}

const GAME_CONTROLS: (&str, &str) = ("GUI:GameControls", "Game Controls");
const ABORT: (&str, &str) = ("GUI:AbortMission", "Abort Mission");
const RESUME: (&str, &str) = ("GUI:ResumeMission", "Resume Mission");

const B5_BUTTONS: [PauseMenuControl; 6] = [
    button(0x521, GAME_CONTROLS, "STT:IGSingleOptButtonControls"),
    button(0x51e, ("GUI:LoadGame", "Load Game"), "STT:IGSingleOptButtonLoad"),
    button(0x51f, ("GUI:SaveGame", "Save Game"), "STT:IGSingleOptButtonSave"),
    button(0x520, ("GUI:DeleteGame", "Delete Game"), "STT:IGSingleOptButtonDelete"),
    button(0x522, ABORT, "STT:IGSingleOptButtonAbort"),
    button(0x686, RESUME, "STT:IGSingleOptButtonBack"),
];

const BBA_BUTTONS: [PauseMenuControl; 3] = [
    button(0x521, GAME_CONTROLS, "STT:IGMultiOptButtonControls"),
    button(0x522, ABORT, "STT:IGMultiOptButtonAbort"),
    button(0x686, RESUME, "STT:IGMultiOptButtonResume"),
];

const FF_BUTTONS: [PauseMenuControl; 3] = [
    button(0x521, GAME_CONTROLS, "STT:OptionInternetGameControls"),
    button(0x522, ABORT, "STT:OptionInternetAbortMission"),
    button(0x675, RESUME, "STT:IGMultiOptButtonResume"),
];

pub use super::in_game_shell::{FOOTER, TITLE};

pub const PAUSE_MENU_FOOTER: PauseMenuControl = PauseMenuControl {
    id: FOOTER,
    csf_key: "GUI:Blank",
    fallback: "",
    help: None,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum InternetSlider {

    Connection,

    Speed,
}

impl InternetSlider {
    pub const ALL: [Self; 2] = [Self::Connection, Self::Speed];

    pub const fn id(self) -> u16 {
        match self {
            Self::Connection => 0x3EF,
            Self::Speed => 0x529,
        }
    }

    pub fn from_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|slider| slider.id() == id)
    }

    pub const fn range(self) -> TrackbarRange {
        match self {
            Self::Connection => TrackbarRange::new(0, 3, 1),
            Self::Speed => TrackbarRange::new(0, super::game_speed::MAX_POSITION, 1),
        }
    }

    pub const fn help(self) -> &'static str {
        match self {
            Self::Connection => "STT:OptionInternetLatency",
            Self::Speed => "STT:OptionInternetSpeedSlider",
        }
    }

    pub const fn caption(self) -> (&'static str, &'static str) {
        match self {
            Self::Connection => ("GUI:Connection", "Connection"),
            Self::Speed => ("GUI:GameSpeed", "Game Speed"),
        }
    }

    pub const fn value_caption(self, position: i32) -> (&'static str, &'static str) {
        match (self, position) {
            (Self::Connection, 0) => ("TXT_WORST_CONNECTION", "Worst"),
            (Self::Connection, 1) => ("TXT_POOR_CONNECTION", "Poor"),
            (Self::Connection, 2) => ("TXT_GOOD_CONNECTION", "Good"),
            (Self::Connection, _) => ("TXT_BEST_CONNECTION", "Best"),
            (Self::Speed, 0) => ("TXT_SLOWEST", "Slowest"),
            (Self::Speed, 1) => ("TXT_SLOWER", "Slower"),
            (Self::Speed, 2) => ("TXT_SLOW", "Slow"),
            (Self::Speed, 3) => ("TXT_MEDIUM", "Medium"),
            (Self::Speed, 4) => ("TXT_FAST", "Fast"),
            (Self::Speed, 5) => ("TXT_FASTER", "Faster"),
            (Self::Speed, 6) => ("JIM:GameSpeed60", "60 ticks/s"),
            (Self::Speed, _) => ("JIM:GameSpeed90", "90 ticks/s"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InternetControlsLayout {

    pub group: RectPx,
    pub sliders: [RectPx; 2],
    pub captions: [RectPx; 2],
    pub values: [RectPx; 2],
}

pub const OPTIONS_COLUMN: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseMenuLayout {
    pub template: PauseMenuTemplate,
    buttons: [Option<RectPx>; 8],

    page_rows: [RectPx; OPTIONS_COLUMN],
    shown_rows: Option<usize>,
    pub title: RectPx,
    pub footer: RectPx,
    pub internet: Option<InternetControlsLayout>,
}

impl PauseMenuLayout {
    pub(crate) fn for_headquarters(
        width: i32,
        height: i32,
        template: PauseMenuTemplate,
        advanced: bool,
        shared_pause: bool,
        network_controls: bool,
    ) -> Self {
        let empty = RectPx::default();
        let mut buttons = [None; 8];
        if !advanced {
            for button in template.buttons() {
                buttons[*button as usize] = Some(empty);
            }
            buttons[PauseMenuButton::Keyboard as usize] = Some(empty);
            if shared_pause {
                buttons[PauseMenuButton::SharedPause as usize] = Some(empty);
            }
        }
        Self {
            template,
            buttons,
            page_rows: [empty; OPTIONS_COLUMN],
            shown_rows: Some(if advanced { OPTIONS_COLUMN } else { 1 }),
            title: empty,
            footer: empty,
            internet: network_controls.then_some(InternetControlsLayout {
                group: empty,
                sliders: [empty; 2],
                captions: [empty; 2],
                values: [empty; 2],
            }),
        }.headquarters(width, height)
    }

    pub(crate) fn headquarters(mut self, width: i32, height: i32) -> Self {
        let margin = (width / 20).clamp(21, 56);
        let rail_width = (width / 4).clamp(123, 250);
        let rail_x = width - rail_width - margin;
        let top = (height / 6).clamp(75, 134);
        let gap = (height / 120).clamp(3, 7);
        let row_height = ((height - top - 37) / OPTIONS_COLUMN as i32 - gap).clamp(24, 42);
        let row = |index: usize| RectPx::new(rail_x, top + index as i32 * (row_height + gap), rail_width, row_height);
        self.title = RectPx::new(margin, 29, (rail_x - margin - 20).max(1), 40);
        self.footer = RectPx::new(margin, height - 53, (rail_x - margin - 20).max(1), 30);

        let category_rows = self.shown_rows.unwrap_or(0);
        if category_rows == OPTIONS_COLUMN {
            self.page_rows = std::array::from_fn(row);
        } else {
            let order = [
                PauseMenuButton::GameControls, PauseMenuButton::Keyboard, PauseMenuButton::SharedPause,
                PauseMenuButton::Save, PauseMenuButton::Load, PauseMenuButton::Delete,
                PauseMenuButton::Abort, PauseMenuButton::Resume,
            ];
            let mut next = 0;
            for button in order {
                if self.buttons[button as usize].is_none() { continue; }
                self.buttons[button as usize] = Some(row(next));
                next += 1;
                if button == PauseMenuButton::GameControls && category_rows == 1 {
                    self.page_rows[0] = row(next);
                    next += 1;
                }
            }
        }
        if let Some(internet) = &mut self.internet {
            let bar_width = (rail_x - margin - 42).clamp(96, 290);
            let positions = [100, 148];
            internet.group = RectPx::new(margin, 77, bar_width, 21);
            internet.sliders = positions.map(|y| RectPx::new(margin, y + 17, bar_width, 22));
            internet.captions = positions.map(|y| RectPx::new(margin, y, bar_width / 2, 17));
            internet.values = positions.map(|y| RectPx::new(margin + bar_width / 2, y, bar_width / 2, 17));
        }
        self
    }

    pub fn button(&self, button: PauseMenuButton) -> Option<RectPx> {
        self.buttons[button as usize]
    }

    pub fn buttons(&self) -> impl Iterator<Item = (PauseMenuButton, RectPx)> + '_ {
        self.template
            .buttons()
            .iter()
            .chain([&PauseMenuButton::SharedPause, &PauseMenuButton::Keyboard])
            .filter_map(|button| Some((*button, self.button(*button)?)))
    }

    pub fn rect(&self, id: u16) -> Option<RectPx> {
        if let Some(button) = self.template.button(id) {
            return self.button(button);
        }
        match id {
            TITLE => return Some(self.title),
            FOOTER => return Some(self.footer),
            _ => {}
        }
        let internet = self.internet?;
        let slot = |ids: [u16; 2]| ids.iter().position(|of| *of == id);
        if id == INTERNET_GROUP {
            Some(internet.group)
        } else if let Some(slider) = InternetSlider::from_id(id) {
            Some(internet.sliders[slider as usize])
        } else if let Some(index) = slot(INTERNET_CAPTIONS) {
            Some(internet.captions[index])
        } else {
            slot(INTERNET_VALUES).map(|index| internet.values[index])
        }
    }

    pub fn page_column(&self) -> &[RectPx] {
        &self.page_rows[..self.shown_rows.unwrap_or(0)]
    }

    pub fn add_options_button(&mut self) {
        if self.shown_rows.is_some() {
            return;
        }
        let (Some(controls), Some(resume)) = (
            self.button(PauseMenuButton::GameControls),
            self.button(PauseMenuButton::Resume),
        ) else {
            return;
        };
        let moved = |button: &PauseMenuButton| {
            !matches!(
                button,
                PauseMenuButton::GameControls | PauseMenuButton::Resume
            )
        };
        let below = self.template.buttons().iter().filter(|b| moved(*b)).count()
            + usize::from(self.template != PauseMenuTemplate::Offline);

        let rows = usize::try_from((resume.y - controls.y) / controls.h.max(1)).unwrap_or(0);
        let free = rows.saturating_sub(1 + below);
        let shown = free.min(1);
        let keyboard = free > 1;
        let rows_down = |rect: RectPx, rows: usize| rect.translate(0, rows as i32 * controls.h);
        for button in PauseMenuButton::ALL.iter().filter(|b| moved(*b)) {
            if let Some(rect) = self.buttons[*button as usize].as_mut() {
                *rect = rows_down(*rect, shown + usize::from(keyboard));
            }
        }
        self.page_rows = std::array::from_fn(|row| rows_down(controls, row + 1));
        self.shown_rows = Some(shown);
        if keyboard {
            self.buttons[PauseMenuButton::Keyboard as usize] = Some(rows_down(controls, shown + 1));
        }
    }

    pub fn show_options_column(&mut self) {
        if self.shown_rows.is_some() {
            return;
        }
        let (Some(controls), Some(resume)) = (
            self.button(PauseMenuButton::GameControls),
            self.button(PauseMenuButton::Resume),
        ) else {
            return;
        };

        self.page_rows = std::array::from_fn(|row| {
            if row + 1 < OPTIONS_COLUMN {
                controls.translate(0, row as i32 * controls.h)
            } else {
                resume
            }
        });
        self.shown_rows = Some(OPTIONS_COLUMN);
        self.buttons = [None; 8];
    }

    pub fn raise_internet_group(&mut self) {
        if let Some(internet) = self.internet.as_mut() {
            let raise = |rect: RectPx| rect.translate(0, -INTERNET_GROUP_RAISE);
            internet.group = raise(internet.group);
            internet.sliders = internet.sliders.map(raise);
            internet.captions = internet.captions.map(raise);
            internet.values = internet.values.map(raise);
        }
    }

    pub fn enable_shared_pause(&mut self) {
        if self.template == PauseMenuTemplate::Offline {
            return;
        }

        let Some(abort) = self.button(PauseMenuButton::Abort) else {
            return;
        };

        self.buttons[PauseMenuButton::SharedPause as usize] = Some(abort.translate(0, abort.h));
    }
}

pub fn spec(template: PauseMenuTemplate, positions: [i32; 2], keyboard_help: &str) -> NodeSpec {
    let buttons = template
        .buttons()
        .iter()
        .chain([&PauseMenuButton::SharedPause, &PauseMenuButton::Keyboard])
        .map(|button| {
            let help = match button {
                PauseMenuButton::Keyboard => Some(keyboard_help),
                button => template.control(*button).and_then(|control| control.help),
            };
            NodeSpec::new(NodeKind::Button)
                .id(template.id(*button).into())
                .tooltip(help.unwrap_or_default())
        });
    let sliders = InternetSlider::ALL
        .into_iter()
        .filter(|_| template == PauseMenuTemplate::Internet)
        .map(|slider| {
            let range = slider.range();
            NodeSpec::new(NodeKind::Trackbar)
                .id(slider.id().into())
                .tooltip(slider.help())
                .with(Prop::Min, Value::Int(range.min))
                .with(Prop::Max, Value::Int(range.max))
                .with(Prop::Pos, Value::Int(positions[slider as usize]))
        });
    let text = |id: u16, align: Option<ShellAlign>| {
        let node = NodeSpec::new(NodeKind::Text).id(id.into());
        match align {
            Some(align) => node.with(Prop::Align, Value::Int(i32::from(align.0))),
            None => node,
        }
    };
    let statics = in_game_shell::panel_statics();

    let internet = (template == PauseMenuTemplate::Internet)
        .then(|| {
            [
                text(INTERNET_GROUP, None),
                text(INTERNET_CAPTIONS[0], Some(ShellAlign::H_RIGHT)),
                text(INTERNET_CAPTIONS[1], Some(ShellAlign::H_RIGHT)),
                text(INTERNET_VALUES[0], Some(ShellAlign::NONE)),
                text(INTERNET_VALUES[1], Some(ShellAlign::NONE)),
            ]
        })
        .into_iter()
        .flatten();
    NodeSpec::new(NodeKind::Dialog)
        .children(buttons)
        .children(sliders)
        .children(statics)
        .children(internet)
}

pub const INTERNET_GROUP: u16 = 0xFF02;

pub const INTERNET_GROUP_LABEL: (&str, &str) =
    ("GUI:InternetGameControls", "Internet Game Controls");

pub const KEYBOARD_LABEL: (&str, &str) = ("GUI:Keyboard", "");
pub const INTERNET_CAPTIONS: [u16; 2] = [0xFF00, 0xFF01];

pub const INTERNET_VALUES: [u16; 2] = [0x672, 0x671];

const INTERNET_GROUP_RAISE: i32 = 117;

pub fn pause_menu_layout(
    width: i32,
    height: i32,
    shell: InGameShellLayout,
    button_size: [i32; 2],
    template: PauseMenuTemplate,
) -> PauseMenuLayout {
    let rects = layout_data::in_game(template.section(), &shell, width, height, button_size);
    let mut buttons = [None; 8];
    for button in template.buttons() {
        buttons[*button as usize] = rects.get(template.id(*button));
    }
    let rect = |id| rects.get(id).unwrap_or_default();
    let internet = (template == PauseMenuTemplate::Internet).then(|| InternetControlsLayout {
        group: rect(INTERNET_GROUP),
        sliders: InternetSlider::ALL.map(|slider| rect(slider.id())),
        captions: INTERNET_CAPTIONS.map(rect),
        values: INTERNET_VALUES.map(rect),
    });
    PauseMenuLayout {
        template,
        buttons,
        page_rows: [RectPx::new(0, 0, 0, 0); OPTIONS_COLUMN],
        shown_rows: None,
        title: in_game_shell::right_panel_title_rect(width),
        footer: in_game_shell::status_line_rect(height),
        internet,
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::in_game_shell::InGameShellSizes;

    #[test]
    fn headquarters_pause_rail_keeps_navigation_distinct() {
        for (width, height) in [(640, 480), (1480, 720)] {
            let quick = PauseMenuLayout::for_headquarters(
                width, height, PauseMenuTemplate::Offline, false, false, false,
            );
            let mut buttons: Vec<_> = quick.buttons().map(|(_, rect)| rect).collect();
            buttons.extend(quick.page_column().iter().copied());
            assert_eq!(buttons.len(), OPTIONS_COLUMN);
            for (index, rect) in buttons.iter().enumerate() {
                assert_eq!(rect.intersect(RectPx::new(0, 0, width, height)), *rect);
                assert!(buttons[index + 1..].iter().all(|other| rect.intersect(*other).h == 0));
            }
            let advanced = PauseMenuLayout::for_headquarters(
                width, height, PauseMenuTemplate::Offline, true, false, false,
            );
            assert_eq!(advanced.page_column().len(), OPTIONS_COLUMN);
            assert!(advanced.buttons().next().is_none());
        }
    }

    fn shell_for(fixture: &serde_json::Value, case: &serde_json::Value) -> InGameShellLayout {
        let width = case["width"].as_i64().unwrap() as i32;
        let height = case["height"].as_i64().unwrap() as i32;
        let assets = &fixture["assets"][case["theme"].as_str().unwrap()];
        let size = |address: &str| {
            [
                assets[address]["width"].as_i64().unwrap() as i32,
                assets[address]["height"].as_i64().unwrap() as i32,
            ]
        };
        InGameShellLayout::new(
            width,
            height,
            InGameShellSizes {
                background_small: size("00b0fad4"),
                background_medium: size("00b0fac8"),
                background_large: size("00b0fa50"),
                credits: size("00b0fb08"),
                top: size("00b0f9e0"),
                radar: size("00b0fa68"),
                side1: size("00b0fa70"),
                side2: size("00b0fafc"),
                side3: size("00b0fa8c"),
                addon: size("00b0fa48"),
                bottom_spacer: size("00b0fa3c"),
                left_cap: size("00b0fa90"),
                button_background: size("00b0faa8"),
                right_cap: size("00b0fabc"),
            },
        )
        .unwrap()
    }

    #[test]
    fn template_follows_game_mode_and_local_defeat() {
        use PauseMenuTemplate::*;
        assert_eq!(PauseMenuTemplate::select(true, false, false), Offline);
        assert_eq!(PauseMenuTemplate::select(true, false, true), Offline);
        assert_eq!(PauseMenuTemplate::select(false, false, false), Network);
        assert_eq!(PauseMenuTemplate::select(false, true, false), Internet);
        assert_eq!(PauseMenuTemplate::select(false, true, true), Network);
        assert_eq!(Internet.control(PauseMenuButton::Resume).unwrap().id, 0x675);
        assert_eq!(Network.control(PauseMenuButton::Resume).unwrap().id, 0x686);
        assert_eq!(Internet.title().csf_key, "GUI:OptionsInternet");
        assert!(Network.control(PauseMenuButton::Save).is_none());
    }

}
