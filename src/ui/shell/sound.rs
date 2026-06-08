use jimao_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use super::controller::DialogController;
use super::descriptor::DialogResourceId;
use super::geom::{self, RectPx};
use super::in_game_shell::{self, InGameShellLayout};

use crate::ui::shell::geom::ShellAlign;

pub const DIALOG: DialogResourceId = DialogResourceId(0xB8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum SoundSlider {
    Music,
    Sound,
    Voice,
}
impl SoundSlider {
    pub const ALL: [Self; 3] = [Self::Music, Self::Sound, Self::Voice];
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundButton {
    Back,
    Play,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundControl {
    Button(SoundButton),
    Slider(SoundSlider),
    Shuffle,
    Repeat,
    List,
}

impl SoundControl {
    pub const ALL: [Self; 9] = [
        Self::Button(SoundButton::Back),
        Self::Button(SoundButton::Play),
        Self::Button(SoundButton::Stop),
        Self::Slider(SoundSlider::Music),
        Self::Slider(SoundSlider::Sound),
        Self::Slider(SoundSlider::Voice),
        Self::Shuffle,
        Self::Repeat,
        Self::List,
    ];

    pub const fn id(self) -> u16 {
        match self {
            Self::Button(SoundButton::Back) => 0x686,
            Self::Button(SoundButton::Play) => 0x531,
            Self::Button(SoundButton::Stop) => 0x535,
            Self::Slider(slider) => SHELL_SOUND_SLIDERS[slider as usize],
            Self::Shuffle => 0x533,
            Self::Repeat => 0x534,
            Self::List => 0x530,
        }
    }

    pub fn from_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|control| control.id() == id)
    }

    pub fn help(self) -> (&'static str, &'static str) {
        match self {
            Self::Slider(SoundSlider::Music) => (
                "STT:SoundOptSliderMusic",
                "Controls the music volume level.",
            ),
            Self::Slider(SoundSlider::Sound) => (
                "STT:SoundOptSliderSound",
                "Controls the sound volume level.",
            ),
            Self::Slider(SoundSlider::Voice) => (
                "STT:SoundOptSliderVoice",
                "Controls the voice volume level.",
            ),
            Self::Button(SoundButton::Back) => {
                ("STT:SoundOptButtonBack", "Return to the previous screen.")
            }
            Self::Button(SoundButton::Play) => ("STT:SoundOptButtonPlay", "Play a music track."),
            Self::Button(SoundButton::Stop) => ("STT:SoundOptButtonStop", "Stop a music track."),
            Self::Shuffle => (
                "STT:SoundOptCBoxShuffle",
                "Shuffle the order of the music tracks that play.",
            ),
            Self::Repeat => ("STT:SoundOptCBoxRepeat", "Repeat a single music track."),
            Self::List => ("STT:SoundOptListScore", "Lists the available music tracks."),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SoundTrackRow {
    pub theme_index: i32,
    pub text: String,
}

#[derive(Debug)]
pub struct SoundState {
    pub rows: Vec<SoundTrackRow>,
    pub ui: DialogController,
}
impl SoundState {
    pub fn new(positions: [u8; 3], rows: Vec<SoundTrackRow>, current: i32) -> Self {

        let selected = rows
            .iter()
            .position(|row| row.theme_index == current)
            .or_else(|| (!rows.is_empty()).then_some(0));
        let top = selected.unwrap_or(0).min(rows.len().saturating_sub(8));
        let row = |row: Option<usize>| Value::Int(row.map_or(-1, |row| row as i32));
        let controls = SoundControl::ALL.map(|control| {
            let node = match control {
                SoundControl::Button(_) => NodeSpec::new(NodeKind::Button),
                SoundControl::Slider(slider) => trackbar(slider, positions, true),

                SoundControl::Shuffle | SoundControl::Repeat => NodeSpec::new(NodeKind::Checkbox),

                SoundControl::List => NodeSpec::new(NodeKind::List)
                    .with(
                        Prop::Items,
                        Value::Items(rows.iter().map(|row| row.text.clone()).collect()),
                    )
                    .with(Prop::Align, Value::Int(i32::from(ShellAlign::NONE.0)))
                    .with(Prop::Selected, row(selected))
                    .with(Prop::Top, row(Some(top))),
            };
            node.id(control.id().into()).tooltip(control.help().0)
        });

        let labels = [0, 1, 2].map(slider_label);
        let mut ui = DialogController::default();
        ui.reset_to(DIALOG);
        if let Some(root) = ui.root_in(DIALOG) {
            super::page::ensure_built(ui.gui_mut(), root, || {
                NodeSpec::new(NodeKind::Dialog)
                    .children(controls)
                    .children(labels)
                    .children(in_game_shell::panel_statics())
            });
        }
        Self { rows, ui }
    }

    fn root(&self) -> Option<NodeId> {
        self.ui.root_in(DIALOG)
    }

    pub fn positions(&self) -> [u8; 3] {
        self.root()
            .map_or([0; 3], |root| shell_sound_positions(self.ui.gui(), root))
    }

    pub fn selected_theme(&self) -> Option<i32> {
        let root = self.root()?;
        let row = super::page::int(self.ui.gui(), root, SoundControl::List.id(), Prop::Selected)?;
        self.rows
            .get(usize::try_from(row).ok()?)
            .map(|row| row.theme_index)
    }
}

pub const PAINT_ORDER: [u16; 11] = [
    SHELL_SOUND_SLIDERS[0],
    SHELL_SOUND_SLIDERS[1],
    SHELL_SOUND_SLIDERS[2],
    SoundControl::Shuffle.id(),
    SoundControl::Repeat.id(),
    SoundControl::List.id(),
    SoundControl::Button(SoundButton::Play).id(),
    SoundControl::Button(SoundButton::Stop).id(),
    SHELL_SOUND_LABELS[0],
    SHELL_SOUND_LABELS[1],
    SHELL_SOUND_LABELS[2],
];

pub fn caption(id: u16) -> Option<(&'static str, &'static str)> {
    const FALLBACKS: [&str; 3] = ["Music Volume", "Sound Volume", "Voice Volume"];
    if let Some(index) = SHELL_SOUND_LABELS.iter().position(|label| *label == id) {
        return Some((SHELL_SOUND_LABEL_KEYS[index], FALLBACKS[index]));
    }
    Some(match SoundControl::from_id(id)? {
        SoundControl::Button(SoundButton::Play) => ("GUI:Play", "Play"),
        SoundControl::Button(SoundButton::Stop) => ("GUI:Stop", "Stop"),
        SoundControl::Shuffle => ("GUI:Shuffle", "Shuffle"),
        SoundControl::Repeat => ("GUI:Repeat", "Repeat"),
        _ => return None,
    })
}

fn slider_label(index: usize) -> NodeSpec {
    let align = i32::from(ShellAlign::H_RIGHT.0);
    NodeSpec::new(NodeKind::Text)
        .id(SHELL_SOUND_LABELS[index].into())
        .label(SHELL_SOUND_LABEL_KEYS[index])
        .with(Prop::Align, Value::Int(align))
}

pub(crate) fn launcher_volume_rects(slider: SoundSlider) -> (RectPx, RectPx) {
    let x = 124 + slider as i32 * 154;
    (RectPx::new(x, 482, 129, 17), RectPx::new(x, 503, 129, 22))
}

pub(crate) fn trackbar(slider: SoundSlider, positions: [u8; 3], enabled: bool) -> NodeSpec {
    let index = slider as usize;
    NodeSpec::new(NodeKind::Trackbar)
        .id(SHELL_SOUND_SLIDERS[index].into())
        .with(Prop::Min, Value::Int(0))
        .with(Prop::Max, Value::Int(10))
        .with(Prop::Pos, Value::Int(positions[index].into()))
        .with(Prop::Enabled, Value::Bool(enabled))
}

pub const SHELL_SOUND_PAGE: super::menu_page::MenuPageSpec = super::menu_page::MenuPageSpec {
    dialog: super::descriptor::DialogResourceId(0x00D6),
    title_key: "GUI:SoundOptions",
    stacked: &[],
    back: super::menu_page::MenuPageButtonSpec {
        id: 0x0686,
        dlu_top: 257,
        csf_key: "GUI:Back",
        tooltip_key: "GUI:Blank",
        result: Some(1),
    },
};

pub const SHELL_SOUND_LABEL_KEYS: [&str; 3] =
    ["GUI:MusicVolume", "GUI:SoundVolume", "GUI:VoiceVolume"];

pub const SHELL_SOUND_SLIDERS: [u16; 3] = [0x052F, 0x0532, 0x0536];

pub(crate) const SHELL_SOUND_LABELS: [u16; 3] = [0x7E50, 0x7E51, 0x7E52];

pub fn shell_sound_spec(positions: [u8; 3], sliders_enabled: bool) -> NodeSpec {
    let rows = SoundSlider::ALL.map(|id| {
        [
            trackbar(id, positions, sliders_enabled),
            slider_label(id as usize),
        ]
    });
    NodeSpec::new(NodeKind::Dialog)
        .child(NodeSpec::new(NodeKind::Button).id(SHELL_SOUND_PAGE.back.id.into()))
        .children(rows.into_iter().flatten())
}

pub fn shell_sound_positions(gui: &Gui, root: NodeId) -> [u8; 3] {

    SHELL_SOUND_SLIDERS.map(|id| {
        super::page::int(gui, root, id, Prop::Pos)
            .unwrap_or(0)
            .clamp(0, 10) as u8
    })
}

pub fn shell_sound_volume(event: &super::page::PageEvent) -> Option<(SoundSlider, f32)> {
    let super::page::PageEvent::Slid {
        id,
        value,
        final_: false,
    } = *event
    else {
        return None;
    };
    let index = SHELL_SOUND_SLIDERS
        .iter()
        .position(|slider| *slider == id)?;

    let volume = (f64::from(value.clamp(0, 10)) * 0.1) as f32;
    Some((SoundSlider::ALL[index], volume))
}

#[derive(Debug, Clone)]
pub struct ShellSoundLayout {
    pub page: super::menu_page::MenuPageLayout,
    pub sliders: [RectPx; 3],
    pub labels: [RectPx; 3],
}
impl ShellSoundLayout {
    pub fn new(width: i32, height: i32, scale: geom::ShellScale) -> Self {
        let (page, rects) =
            super::layout_data::menu_page(&SHELL_SOUND_PAGE, "0xD6", scale, width, height);
        let rect = |id| rects.get(id).unwrap_or_default();
        Self {
            page,
            sliders: SHELL_SOUND_SLIDERS.map(rect),
            labels: SHELL_SOUND_LABELS.map(rect),
        }
    }
    pub fn back(&self) -> RectPx {
        self.page.buttons[0].rect
    }

    pub fn rect(&self, id: u16) -> Option<RectPx> {
        if id == SHELL_SOUND_PAGE.back.id {
            return Some(self.back());
        }
        let slider = SHELL_SOUND_SLIDERS.iter().position(|slider| *slider == id);
        let label = SHELL_SOUND_LABELS.iter().position(|label| *label == id);
        slider
            .map(|index| self.sliders[index])
            .or_else(|| label.map(|index| self.labels[index]))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SoundLayout {
    pub title: RectPx,
    pub back: RectPx,
    pub footer: RectPx,
    pub sliders: [RectPx; 3],
    pub labels: [RectPx; 3],
    pub list: RectPx,
    pub play: RectPx,
    pub stop: RectPx,
    pub shuffle: RectPx,
    pub repeat: RectPx,
}
impl SoundLayout {
    pub(crate) fn headquarters(width: i32, height: i32) -> Self {
        let margin = (width / 19).clamp(19, 60);
        let panel_width = (width - margin * 2).max(1);
        let volume_width = (panel_width / 3).max(1);
        let gap = (width / 28).clamp(12, 29);
        let left_width = panel_width - volume_width - gap;
        let right = margin + left_width + gap;
        let track_x = margin;
        let top = (height / 5).clamp(83, 140);
        let controls_y = height - 108;
        let button_w = ((left_width - 10) / 2).max(1);
        let slider_row = (height / 11).clamp(38, 59);
        Self {
            title: RectPx::new(margin, 28, panel_width, 42),
            back: RectPx::new(margin, height - 58, button_w.min(180), 36),
            footer: RectPx::new(margin + button_w.min(180) + 13, height - 58, (panel_width - button_w.min(180) - 13).max(1), 36),
            list: RectPx::new(track_x, top, left_width, (controls_y - top - 10).max(30)),
            play: RectPx::new(track_x, controls_y, button_w, 36),
            stop: RectPx::new(track_x + button_w + 10, controls_y, button_w, 36),
            sliders: std::array::from_fn(|index| RectPx::new(right, top + (index as i32) * slider_row + 22, volume_width, 22)),
            labels: std::array::from_fn(|index| RectPx::new(right, top + (index as i32) * slider_row, volume_width, 22)),
            shuffle: RectPx::new(right, top + slider_row * 3 + 14, volume_width, 34),
            repeat: RectPx::new(right, top + slider_row * 3 + 54, volume_width, 34),
        }
    }

    pub fn new(width: i32, height: i32, shell: InGameShellLayout, button_size: [i32; 2]) -> Self {
        let rects = super::layout_data::in_game("0xB8", &shell, width, height, button_size);
        let rect = |control: SoundControl| rects.get(control.id()).unwrap_or_default();
        Self {
            title: in_game_shell::right_panel_title_rect(width),
            back: rect(SoundControl::Button(SoundButton::Back)),
            footer: in_game_shell::status_line_rect(height),
            sliders: SoundSlider::ALL.map(|slider| rect(SoundControl::Slider(slider))),
            labels: SHELL_SOUND_LABELS.map(|id| rects.get(id).unwrap_or_default()),
            list: rect(SoundControl::List),
            play: rect(SoundControl::Button(SoundButton::Play)),
            stop: rect(SoundControl::Button(SoundButton::Stop)),
            shuffle: rect(SoundControl::Shuffle),
            repeat: rect(SoundControl::Repeat),
        }
    }
    pub fn button(self, id: SoundButton) -> RectPx {
        match id {
            SoundButton::Back => self.back,
            SoundButton::Play => self.play,
            SoundButton::Stop => self.stop,
        }
    }

    pub fn rect(self, id: u16) -> Option<RectPx> {
        if let Some(index) = SHELL_SOUND_LABELS.iter().position(|label| *label == id) {
            return Some(self.labels[index]);
        }
        match id {
            in_game_shell::TITLE => return Some(self.title),
            in_game_shell::FOOTER => return Some(self.footer),
            _ => {}
        }
        Some(match SoundControl::from_id(id)? {
            SoundControl::Button(button) => self.button(button),
            SoundControl::Slider(slider) => self.sliders[slider as usize],
            SoundControl::Shuffle => self.shuffle,
            SoundControl::Repeat => self.repeat,
            SoundControl::List => self.list,
        })
    }
}
#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn thumb_left(state: &SoundState, id: SoundSlider, rect: RectPx) -> i32 {
        let position = i32::from(state.positions()[id as usize]);
        jimao_gui::shell::trackbar::TrackbarRange::new(0, 10, 1).thumb_left(position, rect.w)
    }
    #[test]
    fn song_selection_keeps_catalog_identity_and_changed_slider_notification() {
        let rows = vec![
            SoundTrackRow {
                theme_index: 4,
                text: "first".into(),
            },
            SoundTrackRow {
                theme_index: 9,
                text: "second".into(),
            },
        ];
        let mut s = SoundState::new([5, 5, 5], rows, 9);
        assert_eq!(s.selected_theme(), Some(9));
        let r = RectPx::new(236, 98, 263, 21);
        let root = s.root().unwrap();
        super::super::page::sync_rects(s.ui.gui_mut(), root, |id| {
            (id == SHELL_SOUND_SLIDERS[0]).then_some(r)
        });
        let y = r.y + r.h - 2;
        let send = |s: &mut SoundState, event| {
            s.ui.on_input(event);
            let events = s.ui.drain_events();
            super::super::page::page_events(s.ui.gui(), events)
                .iter()
                .filter_map(shell_sound_volume)
                .collect::<Vec<_>>()
        };
        use jimao_gui::{InputEvent, MouseButton};
        let thumb = r.x + thumb_left(&s, SoundSlider::Music, r) + 1;
        let button = MouseButton::Left;
        assert_eq!(
            send(
                &mut s,
                InputEvent::PointerDown {
                    x: thumb,
                    y,
                    button
                }
            ),
            []
        );
        let drag = InputEvent::PointerMove { x: 1000, y };
        assert_eq!(send(&mut s, drag.clone()), [(SoundSlider::Music, 1.0)]);
        assert_eq!(send(&mut s, drag), []);
        assert_eq!(s.positions(), [10, 5, 5]);
    }
    #[test]
    fn shell_0xd6_disabled_sliders_take_no_press_and_a_rail_press_applies_once() {
        use super::super::page;
        use jimao_gui::{DialogKind, InputEvent, MouseButton};
        let layout = ShellSoundLayout::new(800, 600, geom::RETAIL_SCALE);
        let mut gui = Gui::new(16);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        gui.push_dialog(root, DialogKind::Page).unwrap();
        page::ensure_built(&mut gui, root, || shell_sound_spec([5, 5, 5], false));
        page::sync_rects(&mut gui, root, |id| layout.rect(id));
        let r = layout.sliders[1];
        let press = |gui: &mut Gui, x: i32| {
            let (y, button) = (r.y + r.h - 2, MouseButton::Left);
            gui.input(InputEvent::PointerDown { x, y, button }, 0);
            gui.input(InputEvent::PointerUp { x, y, button }, 0);
            let events = gui.drain_events();
            page::page_events(gui, events)
                .iter()
                .filter_map(shell_sound_volume)
                .collect::<Vec<_>>()
        };
        let thumb = r.x + jimao_gui::shell::trackbar::TrackbarRange::new(0, 10, 1).thumb_left(5, r.w);
        for x in [r.x + 1, thumb] {
            assert_eq!(press(&mut gui, x), []);
        }
        assert_eq!(shell_sound_positions(&gui, root), [5, 5, 5]);
        for id in SHELL_SOUND_SLIDERS {
            page::set(&mut gui, root, id, Prop::Enabled, Value::Bool(true));
        }
        assert_eq!(press(&mut gui, r.x + 1), [(SoundSlider::Sound, 0.0)]);
        assert_eq!(shell_sound_positions(&gui, root), [5, 0, 5]);
    }
}
