use super::{
    Category, HAS_CHECK_FOR_UPDATES, HAS_MODS, HAS_SET_WINDOW_SIZE, LauncherButton,
    LauncherCheckboxId, LauncherComboId, LauncherOptionsEvent, LauncherParentResult,
    LauncherTrackbarId, OptionsDialogState, Setting, SidebarSize, Zoom,
};
use std::borrow::Cow;

use jimao_gui::{
    DialogKind, Gui, InputEvent, MouseButton, NodeId, NodeKind, NodeSpec, Prop, Value,
};

use crate::i18n::tr;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::geom::{
    RectPx, ShellScale, center_offset, child_window, dlu_rect, right_panel_rects,
};
use crate::ui::shell::in_game_shell;
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageSpec};
use crate::ui::shell::modal::{FOOTER_TEMPLATE, template_on};
use crate::ui::shell::page::{self, PageCue, PageEvent};
use crate::ui::skirmish_shell::COMBO_FACE_H;

mod launcher_pages;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    Label(PageLabel),
    Setting(Setting),
    Button(LauncherButton),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageLabel {

    Heading,
    Section(Category),

    Caption(Setting),

    Localized(&'static str),

    Step(LauncherTrackbarId),

    Blank,
}

pub(super) struct ShellGui {
    gui: Gui,

    panel: NodeId,
    built: Vec<(Control, NodeId)>,

    status_help: Option<String>,

    epoch: crate::util::time::Instant,
}

impl Default for ShellGui {
    fn default() -> Self {
        let mut gui = Gui::new(256);
        let root = gui.create(NodeKind::Dialog, None).expect("an empty tree");
        let panel = gui.create(NodeKind::Panel, Some(root)).expect("budget");
        gui.push_dialog(root, DialogKind::Page)
            .expect("a Dialog root");
        Self {
            gui,
            panel,
            built: Vec::new(),
            status_help: None,
            epoch: crate::util::time::Instant::now(),
        }
    }
}

impl std::fmt::Debug for ShellGui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellGui")
            .field("controls", &self.built.len())
            .field("status_help", &self.status_help)
            .finish()
    }
}

impl ShellGui {

    fn input(&mut self, event: InputEvent) {
        let now = crate::util::time::Instant::now().saturating_duration_since(self.epoch);
        self.gui.input(event, now.as_millis() as u64);
    }

    #[cfg(all(test, tests_ui))]
    fn node(&self, control: Control) -> Option<NodeId> {
        self.built
            .iter()
            .find(|(built, _)| *built == control)
            .map(|(_, node)| *node)
    }

    fn control(&self, id: u16) -> Option<Control> {
        self.built.get(usize::from(id)).map(|(control, _)| *control)
    }

    fn control_of(&self, node: NodeId) -> Option<Control> {
        self.control(u16::try_from(self.gui.id_of(node)?).ok()?)
    }

    fn held_slider(&self) -> Option<LauncherTrackbarId> {
        match self.gui.pressed().and_then(|node| self.control_of(node)) {
            Some(Control::Setting(Setting::Slider(id))) => Some(id),
            _ => None,
        }
    }

    pub(super) fn clear(&mut self) {
        for (_, node) in self.built.drain(..) {
            let _ = self.gui.remove(node);
        }
    }

    fn sync(&mut self, wanted: Vec<(Control, NodeSpec)>, scale: ShellScale) {
        let same = wanted
            .iter()
            .map(|(control, _)| control)
            .eq(self.built.iter().map(|(control, _)| control));
        if !same {
            self.clear();
            for (id, (control, spec)) in wanted.iter().enumerate() {
                let node = self
                    .gui
                    .create(spec.kind, Some(self.panel))
                    .expect("a page stays far below the node budget");
                let _ = self.gui.set(node, Prop::Id, Value::Int(id as i32));
                self.built.push((*control, node));
            }
        }
        for ((_, node), (_, spec)) in self.built.iter().zip(wanted) {
            for (prop, value) in spec.props {
                let _ = self.gui.set(*node, prop, value);
            }
        }
        if let Some(dialog) = self.gui.top_dialog() {
            self.gui.set_dialog_scale(dialog, scale);
        }
    }
}

pub(crate) const KEYBOARD_BUTTON: u16 = 0x05CE;
pub(crate) const MAIN_MENU_BUTTON: u16 = 0x0686;

const CATEGORY_BUTTONS: [u16; 6] = [0x7FF0, 0x7FF1, 0x7FF2, 0x7FF3, 0x7FF4, 0x7FF5];
const _: () = assert!(CATEGORY_BUTTONS.len() == Category::ALL.len());

const MODS_BUTTON: u16 = 0x7FF6;

const fn category_button(index: usize) -> MenuPageButtonSpec {
    MenuPageButtonSpec::new(CATEGORY_BUTTONS[index], 149 + 27 * index as i32, "", "")
}

const COLUMN: &[MenuPageButtonSpec] = &[
    MenuPageButtonSpec::new(
        KEYBOARD_BUTTON,
        122,
        "GUI:Keyboard",
        "STT:MainOptButtonKeyboard",
    ),
    category_button(0),
    category_button(1),
    category_button(2),
    category_button(3),
    category_button(4),
    category_button(5),
    MenuPageButtonSpec::new(MODS_BUTTON, 149 + 27 * 6, "", ""),
];

pub(crate) const OPTIONS_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: DialogResourceId(0x00D5),
    title_key: "GUI:OptionsMenu",
    stacked: if HAS_MODS {
        COLUMN
    } else {
        COLUMN.split_at(COLUMN.len() - 1).0
    },
    back: MenuPageButtonSpec::new(
        MAIN_MENU_BUTTON,
        346,
        "GUI:MainMenu",
        "STT:MainOptButtonBack",
    )
    .returning(0x05CB),
};

pub(crate) fn launcher_slide_column(category: Category) -> Option<(u32, bool)> {
    match category {
        Category::LauncherMain => Some((4, HAS_MODS)),
        Category::Enhancements | Category::Experimental | Category::Extensions => Some((0, false)),
        _ => None,
    }
}

pub(crate) fn retail_column_fits(width: i32, height: i32) -> bool {
    right_panel_rects(width, height).tile_count > OPTIONS_PAGE.stacked.len() as i32
}

const HEADING: (i32, i32) = (20, 18);
const ROW_X: i32 = 89;
const BOX_X: i32 = 93;
const FIRST_ROW: i32 = 38;
const BOX_PITCH: i32 = 15;
const SLIDER_PITCH: i32 = 37;
const LIST_PITCH: i32 = 27;

const BOX_W: i32 = 160;

const OPTIONS_COMBO_W: i32 = 180;
const ESC_MENU_ROW_PITCH: i32 = 40;
const ESC_MENU_COLUMN_GAP: i32 = 18;

pub(crate) const IN_GAME_KEYBOARD_HELP: &str = "STT:IGGameOptButtonKeyboard";

const NOT_IN_MATCH_HELP: &str = "JIM:NotInMatchHelp";

const HD_LOOK_NEEDS_PACK_HELP: &str = "JIM:HdLookNeedsPack";
const SET_WINDOW_SIZE_LABEL: &str = "JIM:SetWindowSize";

const IN_GAME_FIRST_ROW: i32 = FIRST_ROW + 8;

const IN_GAME_FIRST_ROW_UNDER_FF_GROUP: i32 = IN_GAME_FIRST_ROW + 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptionsSurface {
    Launcher,
    InGame,

    EscMenu(RectPx),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LauncherOptionsLayout {

    pub(crate) category: Category,
    pub(crate) title: RectPx,
    pub(crate) warning: RectPx,

    pub(crate) status_help: RectPx,

    pub(crate) controls: Vec<(Control, RectPx)>,

    pub(crate) scale: ShellScale,

    screen: (u32, u32),

    battle_frame: (u32, u32),
    surface: OptionsSurface,
}

fn page_rows(
    out: &mut Vec<(Control, RectPx)>,
    settings: &[Setting],
    first_row: i32,
    px: impl Fn(RectPx) -> RectPx,
) -> i32 {
    let dlu = |x, y, w, h| px(dlu_rect(x, y, w, h));
    let mut top = first_row;
    for &setting in settings {
        let caption = Control::Label(PageLabel::Caption(setting));
        let control = Control::Setting(setting);
        match setting {
            Setting::List(_) => {
                out.push((caption, dlu(ROW_X, top, 120, 10)));

                let at = dlu_rect(ROW_X, top, 0, 0);
                let face = RectPx::new(at.x, at.y + 16, OPTIONS_COMBO_W, COMBO_FACE_H);
                out.push((control, px(face)));
                top += LIST_PITCH;
            }

            Setting::Slider(id) => {
                let width = if id.plaque_reserve() > 0 { 150 } else { 120 };
                if width == 150 {
                    out.push((caption, dlu(ROW_X, top, 150, 10)));
                } else {

                    let step_w = match id {
                        LauncherTrackbarId::HouseColorStrength => 20,
                        _ => 60,
                    };
                    out.push((caption, dlu(ROW_X, top, 120 - step_w, 10)));
                    let step = Control::Label(PageLabel::Step(id));
                    out.push((step, dlu(ROW_X + 120 - step_w, top, step_w, 10)));
                }
                out.push((control, px(child_window(ROW_X, top + 15, width, 13))));
                top += SLIDER_PITCH;
            }
            Setting::Checkbox(_) => {
                out.push((control, dlu(BOX_X, top, BOX_W, 10)));
                top += BOX_PITCH;
            }
        }
    }
    top
}

fn page_button(
    category: Category,
    end: i32,
    px: impl Fn(RectPx) -> RectPx,
) -> Option<(Control, RectPx)> {
    let id = match category {
        Category::General if HAS_CHECK_FOR_UPDATES => LauncherButton::CheckForUpdates,
        Category::Interface => LauncherButton::EditLayout,
        _ => return None,
    };
    Some((Control::Button(id), px(dlu_rect(ROW_X, end + 6, 83, 15))))
}

const SETTINGS_PITCH: i32 = 53;

fn append_headquarters_settings(
    controls: &mut Vec<(Control, RectPx)>,
    settings: &[Setting],
    columns: [i32; 2],
    top: i32,
    width: i32,
    px: impl Fn(RectPx) -> RectPx,
) {
    let rows = settings.len().div_ceil(2).max(1);
    for (index, &setting) in settings.iter().enumerate() {
        let x = columns[index / rows];
        let y = top + (index % rows) as i32 * SETTINGS_PITCH;
        let setting_rect = match setting {
            Setting::Checkbox(_) => RectPx::new(x, y + 9, width, 35),
            Setting::List(_) | Setting::Slider(_) => {
                let caption = |width| px(RectPx::new(x, y, width, 19));
                let label = Control::Label(PageLabel::Caption(setting));
                if let Setting::Slider(id) = setting
                    && id.plaque_reserve() == 0
                {
                    let step_width = (width / 3).min(90);
                    controls.push((label, caption(width - step_width - 3)));
                    controls.push((Control::Label(PageLabel::Step(id)),
                        px(RectPx::new(x + width - step_width, y, step_width, 19))));
                } else {
                    controls.push((label, caption(width)));
                }
                let height = if matches!(setting, Setting::List(_)) { COMBO_FACE_H } else { 23 };
                RectPx::new(x, y + 22, width, height)
            }
        };
        controls.push((Control::Setting(setting), px(setting_rect)));
    }
}

impl LauncherOptionsLayout {
    pub(crate) fn headquarters(width: i32, height: i32, category: Category) -> Self {
        let scale = crate::ui::shell::geom::shell_scale(width, height);
        let px = |x, y, w, h| scale.scale_rect(RectPx::new(x, y, w, h));
        let page = match category {
            Category::LauncherMain => Category::Display,
            Category::Enhancements | Category::Experimental => Category::General,
            category => category,
        };
        let tabs = Category::ALL.into_iter().chain([Category::Extensions]);
        let mut controls: Vec<_> = tabs.enumerate().map(|(index, tab)| {
            (Control::Button(LauncherButton::Category(tab)), px(35, 102 + 48 * index as i32, 174, 39))
        }).collect();
        controls.push((Control::Button(LauncherButton::Exit(LauncherParentResult::Keyboard)), px(35, 452, 174, 36)));
        if HAS_MODS {
            controls.push((Control::Button(LauncherButton::Exit(LauncherParentResult::Mods)), px(35, 495, 174, 36)));
        }
        controls.push((Control::Button(LauncherButton::Exit(LauncherParentResult::Back)), px(35, 541, 174, 36)));
        controls.push((Control::Label(PageLabel::Section(page)), px(240, 94, 516, 25)));

        let mut settings = page.settings();
        let is_compatibility = |setting: &Setting| matches!(setting,
            Setting::List(LauncherComboId::Ares | LauncherComboId::Kratos | LauncherComboId::Npatch));
        if page != Category::Extensions {
            settings.retain(|setting| !is_compatibility(setting));
        } else {
            settings.extend(Category::Gameplay.settings().into_iter().filter(is_compatibility));
        }
        append_headquarters_settings(&mut controls, &settings, [240, 507], 132, 245, |rect| {
            scale.scale_rect(rect)
        });
        if page == Category::General && HAS_CHECK_FOR_UPDATES {
            controls.push((Control::Button(LauncherButton::CheckForUpdates), px(240, 481, 245, 36)));
        }
        let size = (width.max(0) as u32, height.max(0) as u32);
        Self {
            category,
            title: px(35, 28, 725, 43),
            warning: px(240, 532, 516, 22),
            status_help: px(240, 542, 516, 40),
            controls,
            scale,
            screen: size,
            battle_frame: size,
            surface: OptionsSurface::Launcher,
        }
    }

    pub(crate) fn fit_battle_controls(mut self, title: RectPx, footer: RectPx, first_y: i32) -> Self {
        let first = title.x;
        let right_edge = self.controls.iter()
            .filter_map(|(control, rect)| matches!(control, Control::Button(button) if !button.on_page()).then_some(rect.x))
            .min()
            .unwrap_or(title.x + title.w);
        let left_width = (right_edge - first - 23).max(210);
        let width = (left_width - 12) / 2;
        let top = first_y;
        let entries: Vec<_> = self.controls.iter().filter_map(|(control, _)| match control {
            Control::Setting(setting) => Some(*setting),
            _ => None,
        }).collect();
        let actions: Vec<_> = self.controls.iter().filter_map(|(control, _)| match control {
            Control::Button(button) if button.on_page() => Some(*button),
            _ => None,
        }).collect();
        self.controls.retain(|(control, _)| matches!(control, Control::Button(button) if !button.on_page()));
        append_headquarters_settings(&mut self.controls, &entries, [first, first + width + 12], top, width, |rect| rect);
        let button_y = top + (entries.len().div_ceil(2) as i32 * SETTINGS_PITCH);
        let button_width = ((left_width - 20) / 3).max(1);
        for (index, button) in actions.into_iter().enumerate() {
            self.controls.push((Control::Button(button),
                RectPx::new(first + index as i32 * (button_width + 10), button_y,
                    button_width, 33)));
        }
        self.title = title;
        self.status_help = footer;
        self
    }

    pub(crate) fn new(width: i32, height: i32, category: Category) -> Self {
        let scale = if retail_column_fits(width, height) {
            crate::ui::shell::geom::RETAIL_SCALE
        } else {
            crate::ui::shell::geom::shell_scale(width, height)
        };
        Self::build(width, height, scale, category)
    }

    pub(crate) fn wide(width: i32, height: i32, category: Category) -> Option<Self> {
        launcher_slide_column(category)?;
        let scale = crate::ui::shell::geom::shell_scale(width, height).anchored_right();
        let docked = scale.dialog_rect().x;
        let spare = (docked as f32 / scale.factor()).floor() as i32;
        let columns = launcher_pages::WideColumns::new(spare)?;

        let dx = match category {
            Category::LauncherMain => 0,
            _ => -(spare / 2),
        };
        let panel = menu_page::compute_layout_on(&OPTIONS_PAGE, scale);
        let controls = launcher_pages::controls(category, &panel, Some(&columns), |rect| {
            scale.scale_rect(rect.translate(dx, 0))
        })?;
        let size = (width.max(0) as u32, height.max(0) as u32);
        Some(Self {
            category,
            title: panel.title,
            warning: panel.warning_monitor,
            status_help: panel.status_help.translate(-docked, 0),
            controls,
            scale,
            screen: size,
            battle_frame: size,
            surface: OptionsSurface::Launcher,
        })
    }

    pub(crate) fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }

    pub(crate) fn wide_heading_lines(&self) -> impl Iterator<Item = RectPx> + '_ {
        let px = |authored: f32| (authored * self.scale.factor()).round().max(1.0) as i32;
        let thick = px(1.0);
        let gap = px(4.0);
        self.controls
            .iter()
            .filter(|(control, _)| {
                self.is_wide() && matches!(control, Control::Label(PageLabel::Section(_)))
            })
            .map(move |&(_, rect)| RectPx::new(rect.x, rect.y + rect.h + gap, rect.w, thick))
    }

    pub(crate) fn responsive(width: i32, height: i32, category: Category) -> Self {
        let scale = crate::ui::shell::geom::shell_scale(width, height);
        Self::build(width, height, scale, category)
    }

    fn build(width: i32, height: i32, scale: ShellScale, category: Category) -> Self {

        let stretch = !scale.is_unscaled();
        let (offset_x, offset_y) = if stretch {
            (0, 0)
        } else {
            (center_offset(width, 800), center_offset(height, 600))
        };
        let px = |rect: RectPx| scale.scale_rect(rect.translate(offset_x, offset_y));

        let panel = if stretch {
            menu_page::compute_responsive_layout(&OPTIONS_PAGE, width as u32, height as u32)
        } else {
            menu_page::compute_layout(&OPTIONS_PAGE, width as u32, height as u32)
        };
        if let Some(controls) = launcher_pages::controls(category, &panel, None, px) {
            let size = (width.max(0) as u32, height.max(0) as u32);
            return Self {
                category,
                title: panel.title,
                warning: panel.warning_monitor,
                status_help: panel.status_help,
                controls,
                scale,
                screen: size,
                battle_frame: size,
                surface: OptionsSurface::Launcher,
            };
        }
        let keyboard = (
            KEYBOARD_BUTTON,
            LauncherButton::Exit(LauncherParentResult::Keyboard),
        );
        let column = std::iter::once(keyboard)
            .chain(
                CATEGORY_BUTTONS
                    .into_iter()
                    .zip(Category::ALL.map(LauncherButton::Category)),
            )
            .chain([
                (
                    MODS_BUTTON,
                    LauncherButton::Exit(LauncherParentResult::Mods),
                ),
                (
                    MAIN_MENU_BUTTON,
                    LauncherButton::Exit(LauncherParentResult::Back),
                ),
            ]);
        let mut controls: Vec<_> = column
            .filter_map(|(id, button)| Some((Control::Button(button), panel.button_rect(id)?)))
            .collect();
        controls.push((
            Control::Label(PageLabel::Heading),
            px(dlu_rect(HEADING.0, HEADING.1, 298, 10)),
        ));
        controls.push((
            Control::Label(PageLabel::Blank),
            px(dlu_rect(2, 355, 303, 12)),
        ));
        let end = page_rows(&mut controls, &category.settings(), FIRST_ROW, px);
        controls.extend(page_button(category, end, px));
        let size = (width.max(0) as u32, height.max(0) as u32);
        Self {
            category,
            title: panel.title,
            warning: panel.warning_monitor,
            status_help: panel.status_help,
            controls,
            scale,
            screen: size,
            battle_frame: size,
            surface: OptionsSurface::Launcher,
        }
    }

    pub(crate) fn in_game(
        (width, height): (i32, i32),
        column: &[RectPx],
        category: Category,
        internet: bool,
        ff_group: bool,
        game_speed: bool,
        keyboard: bool,
        window: (u32, u32),
    ) -> Self {
        let nothing = RectPx::new(0, 0, 0, 0);
        let px = |rect: RectPx| in_game_shell::ordinary_child_rect(rect, width, height);
        let mut controls = Vec::new();
        if category == Category::GameControls {
            controls.extend(
                column
                    .first()
                    .map(|&rect| (Control::Button(LauncherButton::InGameOptions), rect)),
            );
        } else if let Some((&back, rows)) = column.split_last() {
            let ids = std::iter::once(LauncherButton::Exit(LauncherParentResult::Keyboard))
                .chain(Category::ALL.map(LauncherButton::Category));
            controls.extend(ids.map(Control::Button).zip(rows.iter().copied()));
            controls.push((Control::Button(LauncherButton::InGameBack), back));
        }
        let first_row = if ff_group && category == Category::Gameplay {
            IN_GAME_FIRST_ROW_UNDER_FF_GROUP
        } else {
            IN_GAME_FIRST_ROW
        };
        let settings: Vec<Setting> = category
            .settings()
            .into_iter()
            .filter(|setting| match setting {
                Setting::Slider(LauncherTrackbarId::GameSpeed) => game_speed,

                Setting::Checkbox(LauncherCheckboxId::CommanderFeedback) => !internet,
                _ => true,
            })
            .collect();
        let end = page_rows(&mut controls, &settings, first_row, px);
        controls.extend(page_button(category, end, px));
        if category == Category::GameControls {

            let top = end + 3;
            if HAS_SET_WINDOW_SIZE {
                let caption = Control::Label(PageLabel::Localized(SET_WINDOW_SIZE_LABEL));
                controls.push((caption, px(dlu_rect(ROW_X, top, 83, 10))));
            }
            let row = [
                (HAS_SET_WINDOW_SIZE, LauncherButton::SetWindowSize),
                (keyboard, LauncherButton::InGameKeyboard),
                (true, LauncherButton::InGameSound),
            ];
            let shown = row
                .into_iter()
                .filter_map(|(shown, id)| shown.then_some(id));
            for (x, id) in (0..).map(|i| ROW_X + 90 * i).zip(shown) {
                controls.push((Control::Button(id), px(dlu_rect(x, top + 10, 83, 15))));
            }
        }
        Self {
            category,
            title: nothing,
            warning: nothing,
            status_help: in_game_shell::status_line_rect(height),
            controls,
            scale: crate::ui::shell::geom::RETAIL_SCALE,
            screen: window,
            battle_frame: window,
            surface: OptionsSurface::InGame,
        }
    }

    pub(crate) fn esc_menu(
        width: i32,
        height: i32,
        scale: ShellScale,
        text_width: impl Fn(&str) -> u32,
    ) -> Self {
        use LauncherCheckboxId::{FullScreen, PerformanceStats};
        let modal = template_on(FOOTER_TEMPLATE, width, height, scale);
        let dialog = scale.base_rect(modal.dialog);
        let action = scale.base_rect(modal.button(0));
        let inset = action.x - dialog.x;
        let available = dialog.w - 2 * inset;
        let rows = [
            Setting::Checkbox(FullScreen),
            Setting::Checkbox(PerformanceStats),
            Setting::List(LauncherComboId::Language),
        ]
        .into_iter()
        .filter(|setting| setting.available())
        .collect::<Vec<_>>();
        let captions = rows
            .iter()
            .map(|setting| setting.text().0)
            .chain(HAS_SET_WINDOW_SIZE.then_some(SET_WINDOW_SIZE_LABEL))
            .collect::<Vec<_>>();

        let max_caption = (available - ESC_MENU_COLUMN_GAP - action.w).max(0) as u32;
        let caption_w = captions
            .iter()
            .map(|key| text_width(&tr(key)))
            .max()
            .unwrap_or(0)
            .min(max_caption) as i32;
        let offset = caption_w + ESC_MENU_COLUMN_GAP;
        let value_x = action.x + offset;
        let control_w = OPTIONS_COMBO_W.min(available - offset);
        let body = RectPx::new(
            action.x,
            dialog.y + 8,
            offset + control_w,
            action.y - dialog.y - 16,
        );
        let row_h = COMBO_FACE_H.max(action.h);
        let count = captions.len() as i32;
        let top = body.y + (body.h - (count - 1) * ESC_MENU_ROW_PITCH - row_h) / 2;
        let cell = |row: usize, x, w, h| {
            let y = top + row as i32 * ESC_MENU_ROW_PITCH + (row_h - h) / 2;
            scale.scale_rect(RectPx::new(x, y, w, h))
        };
        let mut controls: Vec<_> = captions
            .iter()
            .enumerate()
            .map(|(row, &key)| {
                let label = Control::Label(PageLabel::Localized(key));
                (label, cell(row, body.x, offset, 17))
            })
            .collect();
        let window_size_row = rows.len();
        for (row, setting) in rows.into_iter().enumerate() {
            let h = if matches!(setting, Setting::List(_)) {
                COMBO_FACE_H
            } else {
                18
            };
            controls.push((Control::Setting(setting), cell(row, value_x, control_w, h)));
        }
        if HAS_SET_WINDOW_SIZE {
            let button = Control::Button(LauncherButton::SetWindowSize);
            controls.push((
                button,
                cell(window_size_row, value_x, action.w, action.h),
            ));
        }
        let nothing = RectPx::new(0, 0, 0, 0);
        let size = (width.max(0) as u32, height.max(0) as u32);
        Self {
            category: Category::ALL[0],
            title: nothing,
            warning: nothing,
            status_help: nothing,
            controls,
            scale,
            screen: size,
            battle_frame: size,
            surface: OptionsSurface::EscMenu(scale.scale_rect(body)),
        }
    }

    pub(crate) fn with_battle_frame(mut self, battle_frame: (u32, u32)) -> Self {
        self.battle_frame = battle_frame;
        self
    }

    pub(crate) fn rect(&self, control: Control) -> Option<RectPx> {
        self.controls
            .iter()
            .find(|(candidate, _)| *candidate == control)
            .map(|(_, rect)| *rect)
    }

    #[cfg(all(test, tests_ui))]
    pub(crate) fn buttons(&self) -> impl Iterator<Item = (LauncherButton, RectPx)> + '_ {
        self.controls
            .iter()
            .filter_map(|&(control, rect)| match control {
                Control::Button(id) => Some((id, rect)),
                _ => None,
            })
    }

    #[cfg(test)]
    pub(crate) fn settings(&self) -> impl Iterator<Item = (Setting, RectPx)> + '_ {
        self.controls
            .iter()
            .filter_map(|&(control, rect)| match control {
                Control::Setting(setting) => Some((setting, rect)),
                _ => None,
            })
    }

    pub(crate) fn button_rect(&self, id: LauncherButton) -> Option<RectPx> {
        self.rect(Control::Button(id))
    }

    #[cfg(test)]
    pub(crate) fn trackbar_rect(&self, id: LauncherTrackbarId) -> Option<RectPx> {
        self.rect(Control::Setting(Setting::Slider(id)))
    }

    #[cfg(test)]
    pub(crate) fn checkbox_rect(&self, id: LauncherCheckboxId) -> Option<RectPx> {
        self.rect(Control::Setting(Setting::Checkbox(id)))
    }

    #[cfg(test)]
    pub(crate) fn combo_rect(&self, id: LauncherComboId) -> Option<RectPx> {
        self.rect(Control::Setting(Setting::List(id)))
    }
}

fn audio_output_popup(face: RectPx, layout: &LauncherOptionsLayout, rows: usize) -> Option<RectPx> {
    if rows == 0 {
        return None;
    }
    let row_h = jimao_gui::shell::list::ListMetrics::combo(layout.scale).row_h;
    let h = row_h * i32::try_from(rows).ok()?;
    let screen_h = i32::try_from(layout.screen.1).unwrap_or(i32::MAX);
    let y = if face.y > screen_h / 2 {
        face.y - 1 - h
    } else {
        face.y + face.h + 1
    };
    let x = if layout.is_wide() {
        face.x - face.w
    } else {
        face.x
    };
    Some(RectPx::new(x, y, face.w * 2, h))
}

#[cfg(all(test, tests_ui))]
#[test]
fn headquarters_settings_fit_landscape_and_keep_all_controls_disjoint() {
    for (width, height) in [(640, 480), (1480, 720), (1920, 1080)] {
        let screen = RectPx::new(0, 0, width, height);
        for category in Category::ALL.into_iter().chain([Category::Extensions]) {
            let layout = LauncherOptionsLayout::headquarters(width, height, category);
            assert_eq!(layout.title.intersect(screen), layout.title);
            let interactives: Vec<_> = layout.controls.into_iter()
                .filter(|(control, _)| !matches!(control, Control::Label(_)))
                .collect();
            for (index, (control, rect)) in interactives.iter().enumerate() {
                assert!(rect.w > 0 && rect.h > 0, "{category:?} {control:?}");
                assert_eq!(rect.intersect(screen), *rect, "{category:?} {control:?}");
                assert!(interactives[index + 1..].iter().all(|(_, other)| {
                    let overlap = rect.intersect(*other);
                    overlap.w == 0 || overlap.h == 0
                }), "{category:?} {control:?}");
            }
        }
    }
}

pub(crate) struct LauncherList {
    pub(crate) rows: Vec<String>,
    pub(crate) shown: Option<usize>,
    pub(crate) face: String,
    picks: Vec<LauncherOptionsEvent>,
}

impl LauncherList {

    fn new<T: PartialEq>(
        choices: Vec<T>,
        shown: &T,
        label: impl Fn(&T) -> String,
        pick: fn(T) -> LauncherOptionsEvent,
    ) -> Self {
        Self {
            rows: choices.iter().map(&label).collect(),
            shown: choices.iter().position(|choice| choice == shown),
            face: label(shown),
            picks: choices.into_iter().map(pick).collect(),
        }
    }
}

impl OptionsDialogState {

    pub(crate) fn shell_cancel_pointer_gesture(&mut self) {
        self.shell.gui.cancel_pointer();
    }

    pub(crate) fn shell_pointer_taken(&self) -> bool {
        self.shell_list_open() || self.shell.held_slider().is_some()
    }

    pub(crate) fn shell_list_open(&self) -> bool {
        self.shell.gui.popup().is_some()
    }

    pub(crate) fn shell_close_list(&mut self) -> bool {
        let closed = self.shell.gui.close_popup();
        if closed {
            self.pending_cues.push(PageCue::ComboClose);
        }
        closed
    }

    pub(crate) fn shell_gui(&self) -> (&Gui, NodeId) {
        (&self.shell.gui, self.shell.panel)
    }

    pub(crate) fn shell_control(&self, id: i32) -> Option<Control> {
        self.shell.control(u16::try_from(id).ok()?)
    }

    pub(crate) fn shell_popup_rect(&self) -> Option<RectPx> {
        let node = self.shell.gui.popup()?;
        Some(self.shell.gui.combo_drop_down(node)?.popup.rect)
    }

    fn page_label(
        &self,
        layout: &LauncherOptionsLayout,
        label: PageLabel,
    ) -> (Cow<'_, str>, ShellAlign) {
        let text = match label {
            PageLabel::Heading => self.text(layout.category.heading()),
            PageLabel::Section(category) => self.text(category.heading()),
            PageLabel::Caption(Setting::Slider(LauncherTrackbarId::GameSpeed)) => {
                self.game_speed_caption.as_str().into()
            }
            PageLabel::Caption(setting @ Setting::Slider(id))
                if layout.category == Category::LauncherMain
                    && !layout.is_wide()
                    && id.is_audio() =>
            {
                return (self.text(setting.text().0), ShellAlign::H_CENTER);
            }
            PageLabel::Caption(setting) => self.text(setting.text().0),
            PageLabel::Localized(key) => tr(key).into(),
            PageLabel::Step(id) => return (self.slider_step(id), ShellAlign::H_RIGHT),
            PageLabel::Blank => self.labels.get("GUI:Blank").into(),
        };
        (text, ShellAlign::NONE)
    }

    pub(super) fn slider_step(&self, id: LauncherTrackbarId) -> Cow<'_, str> {
        let position = usize::from(self.trackbar_position(id));
        Cow::Borrowed(match id {
            LauncherTrackbarId::GameSpeed => self
                .game_speed_names
                .get(position)
                .map_or("", String::as_str),
            LauncherTrackbarId::HouseColorStrength => {
                return Cow::Owned(self.house_color_strength().to_string());
            }
            _ => id
                .steps()
                .get(position)
                .map_or("", |key| self.labels.get(key)),
        })
    }

    pub(super) fn shell_checkbox_face_text(
        &self,
        layout: &LauncherOptionsLayout,
        id: LauncherCheckboxId,
    ) -> Cow<'_, str> {
        match layout.surface {
            OptionsSurface::EscMenu(_) => {
                let checked = self.shell_checkbox_checked(id);
                self.labels
                    .get(if checked { "GUI:Yes" } else { "GUI:No" })
                    .into()
            }
            _ => self.text(Setting::Checkbox(id).text().0),
        }
    }

    pub(crate) fn shell_button_label(&self, id: LauncherButton) -> Cow<'_, str> {
        self.text(match id {
            LauncherButton::Exit(LauncherParentResult::Keyboard)
            | LauncherButton::InGameKeyboard => "GUI:Keyboard",
            LauncherButton::Exit(LauncherParentResult::Back) => "GUI:MainMenu",
            LauncherButton::Exit(LauncherParentResult::Mods) => crate::ui::mods_shell::TITLE_KEY,
            LauncherButton::Exit(LauncherParentResult::Terminal) => return Cow::Borrowed(""),
            LauncherButton::Category(Category::LauncherMain) => "JIM:Previous",
            LauncherButton::Category(category) => category.heading(),
            LauncherButton::InGameOptions => "GUI:OptionsMenu",
            LauncherButton::InGameBack => "GUI:Back",
            LauncherButton::CheckForUpdates => "JIM:CheckForUpdates",
            LauncherButton::EditLayout => "JIM:LayoutEdit",
            LauncherButton::SetWindowSize => {
                let (width, height) = self.launch_window_size;
                return Cow::Owned(format!("{width}x{height}"));
            }
            LauncherButton::InGameSound => return Cow::Borrowed(&self.in_game_sound_label),
        })
    }

    pub(crate) fn shell_button_selected(&self, id: LauncherButton) -> bool {
        id == LauncherButton::Category(self.category)
    }

    pub(crate) fn shell_title_text(&self) -> &str {
        self.labels.get("GUI:OptionsMenu")
    }

    #[cfg(all(test, tests_ui))]
    pub(crate) fn shell_button_pressed(&self, id: LauncherButton) -> bool {
        self.shell
            .node(Control::Button(id))
            .is_some_and(|node| self.shell.gui.shows_pressed(node))
    }

    pub(super) fn shell_selected_zoom(&self, layout: &LauncherOptionsLayout) -> Zoom {
        match self.zoom {
            Zoom::Auto => Zoom::Auto,
            fixed => Zoom::Percent(fixed.percent(layout.screen.0, layout.screen.1)),
        }
    }

    pub(super) fn shell_selected_sidebar(&self, layout: &LauncherOptionsLayout) -> SidebarSize {
        let (width, height) = layout.battle_frame;
        self.values.sidebar.in_effect(width, height)
    }

    pub(crate) fn shell_list(
        &self,
        combo: LauncherComboId,
        layout: &LauncherOptionsLayout,
    ) -> LauncherList {
        use super::{ColorVisionMode, DisplayTarget, HealthBarMode, SidebarColumns};
        use LauncherOptionsEvent as E;
        let v = &self.values;
        match combo {
            LauncherComboId::Zoom => {
                let (screen, original_shape) =
                    (layout.screen, v[LauncherCheckboxId::OriginalShape]);
                let label = |zoom: &Zoom| super::zoom_label(*zoom, screen, original_shape);
                let choices = Zoom::choices(screen.0, screen.1);
                LauncherList::new(
                    choices,
                    &self.shell_selected_zoom(layout),
                    label,
                    E::ZoomSelected,
                )
            }
            LauncherComboId::Sidebar => {
                let (width, height) = layout.battle_frame;
                let choices = SidebarSize::choices(width, height);
                let shown = self.shell_selected_sidebar(layout);
                LauncherList::new(choices, &shown, |size| size.label(), E::SidebarSelected)
            }
            LauncherComboId::SidebarColumns => LauncherList::new(
                SidebarColumns::choices(),
                &v.sidebar_columns,
                |c| c.label(),
                E::SidebarColumnsSelected,
            ),
            LauncherComboId::HealthBars => LauncherList::new(
                HealthBarMode::choices(),
                &v.health_bars,
                |m| m.label(),
                E::HealthBarModeSelected,
            ),
            LauncherComboId::ColorVision => LauncherList::new(
                ColorVisionMode::choices(),
                &v.color_vision,
                |m| m.label(),
                E::ColorVisionModeSelected,
            ),
            LauncherComboId::HdLook if !v.hd_look_available => LauncherList::new(
                super::HdLook::choices_without_pack(),
                &super::HdLook::Off,
                |look| look.label(),
                E::HdLookSelected,
            ),
            LauncherComboId::HdLook => LauncherList::new(
                super::HdLook::choices(),
                &v.hd_look,
                |look| look.label(),
                E::HdLookSelected,
            ),
            LauncherComboId::Ares => LauncherList::new(
                super::ares_choices(),
                &v.ares,
                |s| super::ares_label(*s),
                E::AresSelected,
            ),
            LauncherComboId::Kratos => LauncherList::new(
                super::kratos_choices(),
                &v.kratos,
                |s| super::kratos_label(*s),
                E::KratosSelected,
            ),
            LauncherComboId::Npatch => LauncherList::new(
                super::npatch_choices(),
                &v.npatch,
                |s| super::npatch_label(*s),
                E::NpatchSelected,
            ),
            LauncherComboId::GraphicsApi => LauncherList::new(
                super::GraphicsApi::choices(),
                &v.graphics_api,
                |api| api.label(),
                E::GraphicsApiSelected,
            ),
            LauncherComboId::Display => {
                let label = |target: &DisplayTarget| match target {
                    DisplayTarget::Auto => tr("JIM:DisplayAuto"),
                    DisplayTarget::Fixed(id) => self
                        .displays
                        .iter()
                        .position(|choice| &choice.id == id)
                        .map_or_else(|| id.clone(), |index| self.displays[index].label(index + 1)),
                };
                LauncherList::new(
                    self.display_choices(),
                    &self.display,
                    label,
                    E::DisplaySelected,
                )
            }
            LauncherComboId::Language => {
                let tags = self
                    .languages
                    .iter()
                    .map(|choice| choice.tag.clone())
                    .collect();
                let label = |tag: &String| {
                    self.languages
                        .iter()
                        .find(|choice| &choice.tag == tag)
                        .map_or_else(|| tag.clone(), |choice| choice.name.clone())
                };
                LauncherList::new(tags, &self.language, label, E::LanguageSelected)
            }
            LauncherComboId::AudioOutput => {
                let mut list = LauncherList::new(
                    self.audio_output_choices(),
                    &self.audio_output().to_owned(),
                    |id| self.audio_output_label(id, false),
                    E::AudioOutputSelected,
                );
                list.face = self.audio_output_label(self.audio_output(), true);
                list
            }
        }
    }

    pub(crate) fn shell_status_help(&self) -> Option<&str> {
        self.shell.status_help.as_deref()
    }

    fn control_help(
        &self,
        control: Control,
        layout: &LauncherOptionsLayout,
    ) -> Option<&'static str> {
        let id = match control {
            Control::Label(_) => return None,

            Control::Setting(Setting::Slider(id)) if self.in_match && id.fixed_in_match() => {
                return Some(NOT_IN_MATCH_HELP);
            }

            Control::Setting(Setting::List(LauncherComboId::HdLook))
                if !self.values.hd_look_available =>
            {
                return Some(HD_LOOK_NEEDS_PACK_HELP);
            }
            Control::Setting(setting) => return Some(setting.text().1),
            Control::Button(id) => id,
        };
        let in_game = layout.surface == OptionsSurface::InGame;
        Some(match id {
            LauncherButton::Category(category) => return category.help(),
            LauncherButton::InGameOptions => "JIM:InGameOptionsHelp",
            LauncherButton::InGameBack => "JIM:InGameOptionsBackHelp",
            LauncherButton::CheckForUpdates if self.button_enabled(id) => {
                "JIM:CheckForUpdatesHelp"
            }
            LauncherButton::CheckForUpdates => NOT_IN_MATCH_HELP,

            LauncherButton::EditLayout => "JIM:EditLayoutHelp",
            LauncherButton::Exit(LauncherParentResult::Mods) => {
                crate::ui::mods_shell::BUTTON_HELP_KEY
            }

            LauncherButton::SetWindowSize => return in_game.then_some("JIM:SetWindowSizeHelp"),

            LauncherButton::InGameKeyboard => IN_GAME_KEYBOARD_HELP,
            LauncherButton::Exit(LauncherParentResult::Keyboard) if in_game => {
                IN_GAME_KEYBOARD_HELP
            }
            LauncherButton::InGameSound => "STT:IGGameOptButtonSound",
            LauncherButton::Exit(LauncherParentResult::Keyboard) => COLUMN[0].tooltip_key,
            LauncherButton::Exit(LauncherParentResult::Back | LauncherParentResult::Terminal) => {
                OPTIONS_PAGE.back.tooltip_key
            }
        })
    }

    fn shell_wanted(&self, layout: &LauncherOptionsLayout) -> Vec<(Control, NodeSpec)> {
        let esc_menu = match layout.surface {
            OptionsSurface::EscMenu(body) => Some(body),
            _ => None,
        };
        let control_spec = |control: Control, rect: RectPx| {
            let kind = match control {
                Control::Label(_) => NodeKind::Text,
                Control::Setting(Setting::Slider(_)) => NodeKind::Trackbar,
                Control::Setting(Setting::Checkbox(_)) => NodeKind::Checkbox,
                Control::Setting(Setting::List(_)) => NodeKind::Combo,
                Control::Button(_) => NodeKind::Button,
            };
            let mut node = NodeSpec::new(kind).with(Prop::Rect, Value::Rect(rect));
            if let Some(help) = self.control_help(control, layout) {
                node = node.tooltip(help);
            }
            match control {
                Control::Label(label) => {
                    let (caption, align) = self.page_label(layout, label);
                    node.with(Prop::Text, Value::Text(caption.into_owned()))
                        .with(Prop::Align, Value::Int(i32::from(align.0)))
                }
                Control::Setting(Setting::Slider(id)) => {
                    let base = id.value_base();
                    let position = base + i32::from(self.trackbar_position(id));
                    node.with(Prop::Min, Value::Int(base))
                        .with(
                            Prop::Max,
                            Value::Int(base + i32::from(self.trackbar_maximum(id))),
                        )
                        .with(Prop::Step, Value::Int(1))
                        .with(Prop::Pos, Value::Int(position))
                        .with(
                            Prop::ShowValue,
                            Value::Bool(
                                if layout.category == Category::Enhancements
                                    && layout.surface == OptionsSurface::Launcher
                                {
                                    launcher_pages::shows_value(id)
                                } else {
                                    id.plaque_reserve() > 0
                                },
                            ),
                        )
                        .with(Prop::Enabled, Value::Bool(self.trackbar_enabled(id)))
                }

                Control::Setting(Setting::Checkbox(id)) => {
                    node = node
                        .with(Prop::Checked, Value::Bool(self.shell_checkbox_checked(id)))
                        .with(
                            Prop::Text,
                            Value::Text(self.shell_checkbox_face_text(layout, id).into_owned()),
                        );
                    match esc_menu {

                        Some(body) => node.with(
                            Prop::HitRect,
                            Value::Rect(RectPx {
                                x: body.x,
                                w: body.w,
                                ..rect
                            }),
                        ),
                        None => node,
                    }
                }

                Control::Setting(Setting::List(combo)) => {
                    let list = self.shell_list(combo, layout);
                    let rows = list.rows.len();
                    node = node
                        .with(Prop::Selected, Value::Int(list.shown.unwrap_or(0) as i32))
                        .with(Prop::Text, Value::Text(list.face))
                        .with(Prop::Items, Value::Items(list.rows))

                        .with(Prop::TextInset, Value::Rect(RectPx::new(3, 0, 20, 0)))
                        .with(Prop::OpenAnywhere, Value::Bool(true));
                    match esc_menu {

                        Some(body) => node.with(Prop::PopupBottom, Value::Int(body.y + body.h)),
                        None if combo == LauncherComboId::AudioOutput => {
                            match audio_output_popup(rect, layout, rows) {
                                Some(popup) => node.with(Prop::PopupRect, Value::Rect(popup)),
                                None => node,
                            }
                        }
                        None => node,
                    }
                }

                Control::Button(id) => node
                    .with(Prop::Enabled, Value::Bool(self.button_enabled(id)))
                    .with(
                        Prop::Text,
                        Value::Text(self.shell_button_label(id).into_owned()),
                    )
                    .with(Prop::Toggled, Value::Bool(self.shell_button_selected(id))),
            }
        };
        layout
            .controls
            .iter()
            .map(|&(control, rect)| (control, control_spec(control, rect)))
            .collect()
    }

    pub(crate) fn shell_sync(&mut self, layout: &LauncherOptionsLayout) {
        let wanted = self.shell_wanted(layout);
        self.shell.sync(wanted, layout.scale);
    }

    fn shell_pointer_moved(&mut self, x: i32, y: i32) {
        let held = self.shell.gui.pressed().is_some() || self.shell_list_open();
        self.shell.input(InputEvent::PointerMove { x, y });
        if !held {
            self.shell.status_help = page::hovered_help(&self.shell.gui, self.shell.gui.hovered());
        }
    }

    pub(crate) fn shell_mouse_down(&mut self, x: i32, y: i32, layout: &LauncherOptionsLayout) {
        self.shell_sync(layout);
        let down = InputEvent::PointerDown {
            x,
            y,
            button: MouseButton::Left,
        };
        if self.shell_list_open() {

            self.shell.input(down);
            self.shell_events(layout);
            self.shell.status_help = None;
            return;
        }
        if self.shell.held_slider().is_some() {
            return;
        }
        self.shell_pointer_moved(x, y);
        self.shell.input(down);
        self.shell_events(layout);
    }

    pub(crate) fn shell_mouse_move(&mut self, x: i32, y: i32, layout: &LauncherOptionsLayout) {
        self.shell_sync(layout);
        self.shell_pointer_moved(x, y);
        self.shell_events(layout);
    }

    pub(crate) fn shell_mouse_up(&mut self, x: i32, y: i32, layout: &LauncherOptionsLayout) {
        self.shell_sync(layout);
        let up = InputEvent::PointerUp {
            x,
            y,
            button: MouseButton::Left,
        };

        if self.shell.held_slider().is_some() {
            self.shell.input(up);
            self.shell_pointer_moved(x, y);
        } else {
            self.shell_pointer_moved(x, y);
            self.shell.input(up);
        }
        self.shell_events(layout);
    }

    fn shell_events(&mut self, layout: &LauncherOptionsLayout) {
        let raw = self.shell.gui.drain_events();
        for event in page::page_events(&self.shell.gui, raw) {
            let id = match event {
                PageEvent::Cue(cue) => {
                    self.pending_cues.push(cue);
                    continue;
                }
                PageEvent::Toggled(id, _)
                | PageEvent::Picked(id, _)
                | PageEvent::Slid { id, .. }
                | PageEvent::Activated(id) => id,
                _ => continue,
            };

            let Some(control) = self.shell.control(id) else {
                continue;
            };
            match (event, control) {
                (PageEvent::Toggled(_, on), Control::Setting(Setting::Checkbox(id))) => {
                    self.set_checkbox(id, on)
                }
                (PageEvent::Slid { value, .. }, Control::Setting(Setting::Slider(id))) => {
                    if let Ok(position) = u8::try_from(value - id.value_base()) {
                        self.set_trackbar_position(id, position);
                    }
                }
                (PageEvent::Picked(_, row), Control::Setting(Setting::List(combo))) => {
                    let picks = self.shell_list(combo, layout).picks;
                    let row = usize::try_from(row).ok();
                    if let Some(pick) = row.and_then(|row| picks.into_iter().nth(row)) {
                        self.publish(pick);
                    }
                }
                (PageEvent::Activated(_), Control::Button(id)) => self.activate_button(id),
                _ => {}
            }
        }
    }

    fn activate_button(&mut self, id: LauncherButton) {
        let event = match id {
            LauncherButton::Exit(result) => return self.request_result(result),
            LauncherButton::Category(category) => return self.select_category(category),
            LauncherButton::InGameOptions => return self.select_category(Category::ALL[0]),
            LauncherButton::InGameBack => return self.select_category(Category::GameControls),
            LauncherButton::CheckForUpdates => return self.request_update_check(),
            LauncherButton::EditLayout => LauncherOptionsEvent::EditLayoutRequested,
            LauncherButton::SetWindowSize => LauncherOptionsEvent::SetWindowSizeRequested,
            LauncherButton::InGameKeyboard => LauncherOptionsEvent::InGameKeyboardRequested,
            LauncherButton::InGameSound => LauncherOptionsEvent::InGameSoundRequested,
        };
        self.pending_events.push(event);
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LauncherComboPopup {
    pub(crate) combo: LauncherComboId,
    pub(crate) rect: RectPx,
    pub(crate) row_height: i32,
    pub(crate) rows: usize,
    pub(crate) selected: usize,
    pub(crate) hovered: Option<usize>,
}

#[cfg(test)]
impl LauncherComboPopup {
    pub(crate) fn row_rect(self, row: usize) -> RectPx {
        let y = self.rect.y + row as i32 * self.row_height;
        RectPx::new(self.rect.x, y, self.rect.w, self.row_height)
    }
}

#[cfg(test)]
impl OptionsDialogState {
    pub(crate) fn shell_trackbar_thumb_left(
        &self,
        id: LauncherTrackbarId,
        window: RectPx,
        scale: ShellScale,
    ) -> i32 {
        let range = jimao_gui::shell::trackbar::TrackbarRange {
            reserve: id.plaque_reserve(),
            ..jimao_gui::shell::trackbar::TrackbarRange::new(
                0,
                i32::from(self.trackbar_maximum(id)),
                1,
            )
        };
        range.thumb_left_in(i32::from(self.trackbar_position(id)), window, scale)
    }

    #[cfg(test)]
    pub(crate) fn shell_trackbar_hold(&self) -> Option<(LauncherTrackbarId, bool)> {
        self.shell
            .held_slider()
            .map(|id| (id, self.shell.gui.dragging()))
    }

    pub(crate) fn shell_open_list(&self) -> Option<LauncherComboId> {
        Some(
            self.shell_popup(&LauncherOptionsLayout::new(800, 600, self.category))?
                .combo,
        )
    }

    pub(crate) fn shell_popup(&self, _: &LauncherOptionsLayout) -> Option<LauncherComboPopup> {
        let node = self.shell.gui.popup()?;
        let Some(Control::Setting(Setting::List(combo))) = self.shell.control_of(node) else {
            return None;
        };
        let open = self.shell.gui.combo_drop_down(node)?;
        let selected = match self.shell.gui.get(node, Prop::Selected) {
            Ok(Some(Value::Int(row))) => *row as usize,
            _ => 0,
        };
        Some(LauncherComboPopup {
            combo,
            rect: open.popup.rect,
            row_height: open.popup.row_height,
            rows: open.popup.total,
            selected,
            hovered: open.hot_row,
        })
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::rules::house_colors::{STRENGTH_MAX, STRENGTH_RETAIL};
    use crate::ui::main_menu_dialogs::options::{
        DisplayChoice, DisplayTarget, HealthBarMode, LauncherOptionsLabels, LauncherOptionsValues,
    };
    use crate::ui::shell::pause_menu::{
        PauseMenuButton, PauseMenuLayout, PauseMenuTemplate, pause_menu_layout,
    };

    fn state() -> OptionsDialogState {
        OptionsDialogState::new(
            LauncherOptionsLabels::resolve(&|_| None),
            LauncherOptionsValues::default(),
            Zoom::Auto,
            true,
            vec![
                DisplayChoice {
                    id: "\\\\.\\DISPLAY1".to_owned(),
                    width: 1920,
                    height: 1080,
                    refresh_millihertz: Some(60_000),
                },
                DisplayChoice {
                    id: "\\\\.\\DISPLAY2".to_owned(),
                    width: 2560,
                    height: 1440,
                    refresh_millihertz: Some(144_000),
                },
            ],
            DisplayTarget::Auto,
        )
    }

    fn page(category: Category) -> LauncherOptionsLayout {
        LauncherOptionsLayout::new(800, 600, category)
    }

    fn checkbox(layout: &LauncherOptionsLayout, id: LauncherCheckboxId) -> RectPx {
        layout
            .checkbox_rect(id)
            .unwrap_or_else(|| panic!("{id:?} on the {:?} page", layout.category))
    }

    fn button(layout: &LauncherOptionsLayout, id: LauncherButton) -> RectPx {
        layout
            .button_rect(id)
            .unwrap_or_else(|| panic!("{id:?} on the {:?} page", layout.category))
    }

    fn buttons(layout: &LauncherOptionsLayout) -> Vec<(LauncherButton, RectPx)> {
        layout.buttons().collect()
    }

    fn trackbars(layout: &LauncherOptionsLayout) -> Vec<(LauncherTrackbarId, RectPx)> {
        let slider = |(setting, rect)| match setting {
            Setting::Slider(id) => Some((id, rect)),
            _ => None,
        };
        layout.settings().filter_map(slider).collect()
    }

    fn checkboxes(layout: &LauncherOptionsLayout) -> Vec<(LauncherCheckboxId, RectPx)> {
        let check = |(setting, rect)| match setting {
            Setting::Checkbox(id) => Some((id, rect)),
            _ => None,
        };
        layout.settings().filter_map(check).collect()
    }

    fn combos(layout: &LauncherOptionsLayout) -> Vec<(LauncherComboId, RectPx)> {
        let list = |(setting, rect)| match setting {
            Setting::List(id) => Some((id, rect)),
            _ => None,
        };
        layout.settings().filter_map(list).collect()
    }

    fn labels(layout: &LauncherOptionsLayout) -> Vec<(RectPx, PageLabel)> {
        let label = |&(control, rect): &(Control, RectPx)| match control {
            Control::Label(label) => Some((rect, label)),
            _ => None,
        };
        layout.controls.iter().filter_map(label).collect()
    }

    fn box_caption(state: &OptionsDialogState, id: LauncherCheckboxId) -> String {
        state.text(Setting::Checkbox(id).text().0).into_owned()
    }

    fn help_at(
        state: &mut OptionsDialogState,
        x: i32,
        y: i32,
        layout: &LauncherOptionsLayout,
    ) -> Option<String> {
        state.shell_mouse_move(x, y, layout);
        state.shell_status_help().map(str::to_owned)
    }

    fn drained(state: &mut OptionsDialogState) -> (Vec<PageCue>, Vec<LauncherOptionsEvent>) {
        let output = state.drain_output();
        (output.cues, output.events)
    }

    fn label_rect(
        state: &OptionsDialogState,
        layout: &LauncherOptionsLayout,
        text: &str,
    ) -> Option<RectPx> {
        labels(layout)
            .into_iter()
            .find(|(_, label)| state.page_label(layout, *label).0 == text)
            .map(|(rect, _)| rect)
    }

    fn disjoint(a: RectPx, b: RectPx) -> bool {
        a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
    }

    #[test]
    fn every_page_slider_lands_on_an_authored_trackbar_frame() {
        use crate::render::skirmish_shell_chrome::trackbar_frame_slot;
        for category in Category::ALL {
            let layout = page(category);
            for (id, rect) in trackbars(&layout) {
                let base = layout.scale.base_rect(rect);
                assert!(
                    trackbar_frame_slot(id.plaque_reserve() > 0, base.w, base.h).is_some(),
                    "{id:?} on the {category:?} page is {}x{}, which no authored trackbar frame covers",
                    base.w,
                    base.h
                );
            }
        }
    }

    #[test]
    fn every_combo_face_uses_an_authored_width() {
        for category in Category::ALL {
            let layout = page(category);
            for (id, rect) in combos(&layout) {
                assert_eq!(
                    layout.scale.base_rect(rect).w,
                    180,
                    "{id:?} on the {category:?} page"
                );
            }
        }
    }

    #[test]
    fn launcher_mods_slot_and_gui_hit_rect_are_next_to_main_menu() {
        for (w, h) in [(640, 480), (800, 600), (1536, 1152)] {
            let layout = LauncherOptionsLayout::responsive(w, h, Category::LauncherMain);
            let mods = LauncherButton::Exit(LauncherParentResult::Mods);
            assert_eq!(layout.button_rect(mods).is_some(), HAS_MODS);
            if let Some(rect) = layout.button_rect(mods) {
                let back = button(&layout, LauncherButton::Exit(LauncherParentResult::Back));
                assert_eq!((rect.x, rect.y + rect.h, rect.w), (back.x, back.y, back.w));
                let mut dialog = state();
                dialog.shell_mouse_down(rect.x + 4, rect.y + 4, &layout);
                dialog.shell_mouse_up(rect.x + 4, rect.y + 4, &layout);
                assert_eq!(
                    dialog.drain_output().result,
                    Some(LauncherParentResult::Mods)
                );
            }
        }
    }

    #[test]
    fn the_wide_pages_dock_the_panel_and_keep_every_control_at_its_size() {
        use crate::render::skirmish_shell_chrome::trackbar_frame_slot;
        let pages = [
            Category::LauncherMain,
            Category::Enhancements,
            Category::Experimental,
            Category::Extensions,
        ];
        for (w, h) in [(1280, 720), (1280, 800), (1366, 768), (1920, 1080)]
            .into_iter()
            .chain([(1920, 1200), (2560, 1440), (3440, 1440), (3840, 2160)])
        {
            for category in pages {
                let at = format!("{category:?} {w}x{h}");
                let wide = LauncherOptionsLayout::wide(w, h, category).expect(&at);
                let page = LauncherOptionsLayout::responsive(w, h, category);
                assert!(wide.is_wide() && !page.is_wide(), "{at}");

                for &(control, _) in &page.controls {
                    let count = |layout: &LauncherOptionsLayout| {
                        layout.controls.iter().filter(|(c, _)| *c == control).count()
                    };
                    assert_eq!(count(&wide), count(&page), "{control:?} {at}");
                }
                assert_eq!(wide.controls.len(), page.controls.len(), "{at}");

                let back = wide.controls.iter().find_map(|&(control, rect)| {
                    matches!(control, Control::Button(id) if !id.on_page()).then_some(rect)
                });
                assert_eq!(back.map(|rect| rect.x + rect.w), Some(w), "{at}");
                let panel = menu_page::compute_layout_on(&OPTIONS_PAGE, wide.scale)
                    .right_panel
                    .top;
                assert!(wide.status_help.x >= 0);
                let rows: Vec<_> = wide
                    .controls
                    .iter()
                    .filter(|(control, _)| !matches!(control, Control::Button(id) if !id.on_page()))
                    .map(|&(control, rect)| (control, rect))
                    .collect();
                for (index, &(control, rect)) in rows.iter().enumerate() {
                    assert!(rect.x >= 0 && rect.x + rect.w <= panel.x, "{control:?} {at}");
                    assert!(rect.y + rect.h <= wide.status_help.y, "{control:?} {at}");
                    if category == Category::LauncherMain {
                        for &(other, taken) in &rows[index + 1..] {
                            assert!(disjoint(rect, taken), "{control:?} on {other:?} {at}");
                        }
                    } else {

                        let old = page.rect(control).unwrap();
                        assert!((rect.x - old.x).abs() <= 4 && rect.y == old.y, "{control:?} {at}");
                    }
                }
                for (id, rect) in trackbars(&wide) {
                    let base = wide.scale.base_rect(rect);
                    assert!(
                        trackbar_frame_slot(id.plaque_reserve() > 0, base.w, base.h).is_some(),
                        "{id:?} is {}x{} {at}",
                        base.w,
                        base.h
                    );
                }
                if let Some(face) = wide.combo_rect(LauncherComboId::AudioOutput) {
                    let popup = audio_output_popup(face, &wide, 8).unwrap();
                    assert!(popup.x >= 0 && popup.x + popup.w <= panel.x, "{at}");
                    assert!(popup.y + popup.h <= wide.status_help.y, "{at}");
                }
                for (id, rect) in combos(&wide) {
                    let base = wide.scale.base_rect(rect);
                    assert_eq!((base.w, base.h), (180, COMBO_FACE_H), "{id:?} {at}");
                }
            }
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1500, 1000)] {
            for category in pages {
                assert!(LauncherOptionsLayout::wide(w, h, category).is_none());
            }
        }
        assert!(LauncherOptionsLayout::wide(1920, 1080, Category::Display).is_none());
    }

    #[test]
    fn the_wide_main_page_takes_clicks_where_it_draws_its_controls() {
        use LauncherCheckboxId as Check;
        let layout = LauncherOptionsLayout::wide(1920, 1080, Category::LauncherMain).unwrap();
        let mut dialog = state();
        dialog.select_category(Category::LauncherMain);
        for id in [Check::LockCursor, Check::BuildingProductionQueue] {
            let rect = checkbox(&layout, id);
            dialog.shell_mouse_down(rect.x + 4, rect.y + rect.h / 2, &layout);
            dialog.shell_mouse_up(rect.x + 4, rect.y + rect.h / 2, &layout);
            let events = dialog.drain_output().events;
            assert!(
                matches!(events.as_slice(), [LauncherOptionsEvent::Toggled(got, _)] if *got == id),
                "{id:?}: {events:?}"
            );
        }
        let voice = layout.trackbar_rect(LauncherTrackbarId::Voice).unwrap();
        let thumb = dialog.shell_trackbar_thumb_left(LauncherTrackbarId::Voice, voice, layout.scale);
        dialog.shell_mouse_down(voice.x + thumb + 5, voice.y + voice.h - 3, &layout);
        assert_eq!(
            dialog.shell_trackbar_hold(),
            Some((LauncherTrackbarId::Voice, true))
        );
        dialog.shell_mouse_up(voice.x + thumb + 5, voice.y + voice.h - 3, &layout);
        dialog.drain_output();

        let zoom = layout.combo_rect(LauncherComboId::Zoom).unwrap();
        dialog.shell_mouse_down(zoom.x + 4, zoom.y + zoom.h / 2, &layout);
        let popup = dialog.shell_popup(&layout).expect("the list opens");
        assert_eq!(popup.combo, LauncherComboId::Zoom);
        assert!(popup.row_rect(0).y >= zoom.y + zoom.h - 2);

        let lines: Vec<_> = layout.wide_heading_lines().collect();
        assert_eq!(lines.len(), 4);
        for line in lines {
            for &(control, rect) in &layout.controls {
                assert!(disjoint(line, rect), "a line crosses {control:?}");
            }
        }
    }

    #[test]
    fn launcher_main_aligns_display_columns_and_centers_the_volume_captions() {
        use LauncherCheckboxId as Check;
        use LauncherComboId as Combo;
        use LauncherTrackbarId as Slider;

        for (w, h) in [(800, 600), (1600, 1200)] {
            let layout = LauncherOptionsLayout::responsive(w, h, Category::LauncherMain);
            let mut dialog = state();
            dialog.select_category(Category::LauncherMain);
            let fullscreen = checkbox(&layout, Check::FullScreen);
            let lock = checkbox(&layout, Check::LockCursor);
            let shape = checkbox(&layout, Check::OriginalShape);
            assert_eq!(fullscreen.x, lock.x);
            assert_eq!(fullscreen.x, shape.x);
            assert!(fullscreen.y + fullscreen.h <= lock.y && lock.y + lock.h <= shape.y);
            if super::super::HAS_VSYNC {
                let vsync = checkbox(&layout, Check::VSync);
                assert_eq!(vsync.x, fullscreen.x);
                assert!(fullscreen.y + fullscreen.h <= vsync.y && vsync.y + vsync.h <= lock.y);
                dialog.shell_mouse_down(vsync.x + 2, vsync.y + 2, &layout);
                dialog.shell_mouse_up(vsync.x + 2, vsync.y + 2, &layout);
                assert!(matches!(
                    dialog.drain_output().events.as_slice(),
                    [LauncherOptionsEvent::Toggled(Check::VSync, _)]
                ));
            }

            let labels = labels(&layout);
            let gameplay = labels
                .iter()
                .find(|(_, label)| *label == PageLabel::Section(Category::Gameplay))
                .unwrap()
                .0;
            let zoom = layout.combo_rect(Combo::Zoom).unwrap();
            let mut previous = zoom;
            for id in [Combo::Display, Combo::GraphicsApi] {
                if let Some(rect) = layout.combo_rect(id) {
                    assert_eq!((rect.x, rect.w), (zoom.x, zoom.w));
                    assert!(previous.y + previous.h <= rect.y);
                    previous = rect;
                }
            }
            assert!(previous.y + previous.h < gameplay.y);
            for id in [Slider::Difficulty, Slider::Scroll] {
                assert_eq!(layout.trackbar_rect(id).unwrap().x, zoom.x);
            }

            let wanted = dialog.shell_wanted(&layout);
            let [score, sound, voice] = [Slider::Score, Slider::Sound, Slider::Voice].map(|id| {
                let setting = Setting::Slider(id);
                let label = PageLabel::Caption(setting);
                let track = layout.trackbar_rect(id).unwrap();
                let caption = labels.iter().find(|(_, l)| *l == label).unwrap().0;
                assert_eq!((caption.x, caption.w), (track.x, track.w));
                assert_eq!(dialog.page_label(&layout, label).1, ShellAlign::H_CENTER);
                let (_, node) = wanted
                    .iter()
                    .find(|(control, _)| *control == Control::Setting(setting))
                    .unwrap();
                assert!(node.props.contains(&(Prop::ShowValue, Value::Bool(true))));
                track
            });
            assert_eq!((score.w, score.y), (sound.w, sound.y));
            assert_eq!((score.w, score.y), (voice.w, voice.y));
            assert_eq!(sound.x - score.x, voice.x - sound.x);
            let thumb = dialog.shell_trackbar_thumb_left(Slider::Sound, sound, layout.scale);
            dialog.shell_mouse_down(sound.x + thumb + 5, sound.y + sound.h - 3, &layout);
            assert_eq!(dialog.shell_trackbar_hold(), Some((Slider::Sound, true)));
            dialog.shell_mouse_up(sound.x + thumb + 5, sound.y + sound.h - 3, &layout);
        }
    }

    #[test]
    fn launcher_graphics_api_keeps_its_saved_choice_and_opens_from_its_new_face() {
        use super::super::GraphicsApi;

        for (w, h) in [(800, 600), (1600, 1200)] {
            let layout = LauncherOptionsLayout::responsive(w, h, Category::LauncherMain);
            let combo = LauncherComboId::GraphicsApi;
            let face = layout.combo_rect(combo);
            assert_eq!(face.is_some(), super::super::HAS_GRAPHICS_API);
            let Some(face) = face else { continue };
            let saved = GraphicsApi::choices()[1];
            let mut dialog = state();
            dialog.select_category(Category::LauncherMain);
            dialog.values.graphics_api = saved;
            let list = dialog.shell_list(combo, &layout);
            assert_eq!(list.face, saved.label());
            assert_eq!(list.rows.len(), GraphicsApi::choices().len());

            dialog.shell_mouse_down(face.x + 4, face.y + face.h / 2, &layout);
            let popup = dialog.shell_popup(&layout).unwrap();
            assert_eq!((popup.combo, popup.selected), (combo, 1));
            dialog.drain_output();
            let auto = popup.row_rect(0);
            dialog.shell_mouse_down(auto.x + 4, auto.y + auto.h / 2, &layout);
            assert_eq!(dialog.values.graphics_api, GraphicsApi::Auto);
            assert_eq!(
                dialog.drain_output().events,
                [LauncherOptionsEvent::GraphicsApiSelected(GraphicsApi::Auto)]
            );
        }
    }

    #[test]
    fn launcher_audio_output_lists_the_default_first_and_publishes_a_pick() {
        use super::super::AudioOutputChoice;

        let layout = LauncherOptionsLayout::responsive(800, 600, Category::LauncherMain);
        let combo = LauncherComboId::AudioOutput;
        let face = layout.combo_rect(combo);
        assert_eq!(face.is_some(), super::super::HAS_AUDIO_OUTPUT);
        let Some(face) = face else { return };
        let score = layout.trackbar_rect(LauncherTrackbarId::Score).unwrap();
        assert!(face.y + face.h < score.y);

        let mut dialog = state();
        dialog.select_category(Category::LauncherMain);
        let device = |id: &str, name: &str| AudioOutputChoice {
            id: id.to_owned(),
            name: format!("{name} (USB)"),
            short: name.to_owned(),
        };
        dialog.set_audio_outputs(
            vec![
                device("wasapi:a", "Headphones"),
                device("wasapi:b", "Speakers"),
            ],
            Some(device("wasapi:a", "Headphones")),
            "wasapi:gone".to_owned(),
        );
        let list = dialog.shell_list(combo, &layout);
        assert_eq!(list.rows.len(), 4);
        assert!(list.rows[0].contains("Headphones (USB)"));
        assert_eq!(list.face, crate::i18n::tr("JIM:AudioOutputMissing"));

        dialog.shell_mouse_down(face.x + 4, face.y + face.h / 2, &layout);
        let popup = dialog.shell_popup(&layout).unwrap();
        assert_eq!((popup.combo, popup.selected), (combo, 3));
        dialog.drain_output();
        let speakers = popup.row_rect(2);
        dialog.shell_mouse_down(speakers.x + 4, speakers.y + speakers.h / 2, &layout);
        assert_eq!(
            dialog.drain_output().events,
            [LauncherOptionsEvent::AudioOutputSelected(
                "wasapi:b".to_owned()
            )]
        );
        assert_eq!(dialog.audio_output(), "wasapi:b");

        assert_eq!(dialog.shell_list(combo, &layout).face, "Speakers");
    }

    #[test]
    fn enhancements_give_both_slider_tracks_the_same_value_reserve() {
        use LauncherTrackbarId::{HouseColorStrength, SidebarColumns};
        let layout = page(Category::Enhancements);
        let rect = |id| {
            layout
                .controls
                .iter()
                .find(|(control, _)| *control == Control::Setting(Setting::Slider(id)))
                .unwrap()
                .1
        };
        assert_eq!(
            (rect(SidebarColumns).x, rect(SidebarColumns).w),
            (rect(HouseColorStrength).x, rect(HouseColorStrength).w)
        );
        let dialog = state();
        for id in [SidebarColumns, HouseColorStrength] {
            let controls = dialog.shell_wanted(&layout);
            let (_, node) = controls
                .iter()
                .find(|(control, _)| *control == Control::Setting(Setting::Slider(id)))
                .unwrap();
            assert!(node.props.contains(&(Prop::ShowValue, Value::Bool(true))));
        }
    }

    #[test]
    fn the_column_holds_keyboard_every_category_mods_and_main_menu() {
        let layout = page(Category::Display);
        let mut expected = vec![LauncherButton::Exit(LauncherParentResult::Keyboard)];
        expected.extend(Category::ALL.map(LauncherButton::Category));
        if HAS_MODS {
            expected.push(LauncherButton::Exit(LauncherParentResult::Mods));
        }
        expected.push(LauncherButton::Exit(LauncherParentResult::Back));
        let ids: Vec<_> = layout.buttons().map(|(id, _)| id).collect();
        assert_eq!(ids, expected);
        let tile = |row: i32| RectPx::new(644, 199 + 42 * row, 156, 42);
        let all = buttons(&layout);
        let (main_menu, stacked) = all.split_last().unwrap();
        for (row, (id, rect)) in stacked.iter().enumerate() {
            assert_eq!(*rect, tile(row as i32), "{id:?}");
        }
        assert_eq!(main_menu.1, tile(8));
    }

    #[test]
    fn a_window_too_short_for_the_column_takes_the_fitted_page() {
        assert!(retail_column_fits(800, 600));
        assert!(!retail_column_fits(640, 480));
        let layout = LauncherOptionsLayout::new(640, 480, Category::Display);
        assert_eq!(
            layout,
            LauncherOptionsLayout::responsive(640, 480, Category::Display)
        );
        let all = buttons(&layout);
        assert_eq!(all.len(), 8 + usize::from(HAS_MODS));
        for (index, (id, a)) in all.iter().enumerate() {
            assert!(a.x + a.w <= 640 && a.y + a.h <= 480, "{id:?} at {a:?}");
            for (other, b) in &all[index + 1..] {
                assert!(disjoint(*a, *b), "{id:?} overlaps {other:?}");
            }
        }
    }

    #[test]
    fn every_page_keeps_its_controls_clear_of_one_another_and_the_column() {
        for (width, height) in [(800, 600), (640, 480), (1920, 1080)] {
            for category in Category::ALL {
                let layout = if (width, height) == (1920, 1080) {
                    LauncherOptionsLayout::responsive(width, height, category)
                } else {
                    LauncherOptionsLayout::new(width, height, category)
                };
                let column = button(&layout, LauncherButton::Exit(LauncherParentResult::Back));
                let rects: Vec<RectPx> = layout
                    .settings()
                    .map(|(_, rect)| rect)
                    .chain(layout.button_rect(LauncherButton::CheckForUpdates))
                    .collect();
                for (index, a) in rects.iter().enumerate() {
                    assert!(
                        a.x >= 0 && a.x + a.w <= column.x && a.y + a.h <= layout.status_help.y,
                        "{category:?} at {width}x{height}: {a:?}"
                    );
                    for b in &rects[index + 1..] {
                        assert!(
                            disjoint(*a, *b),
                            "{category:?} at {width}x{height}: {a:?} overlaps {b:?}"
                        );
                    }
                }
            }
        }
    }







    #[test]
    fn a_stretched_slider_maps_the_pointer_back_to_its_authored_track() {
        let mut dialog = state();
        let base = page(Category::Audio);
        let scale = crate::ui::shell::geom::shell_scale(1600, 1200);
        let wide = LauncherOptionsLayout::responsive(1600, 1200, Category::Audio);
        let authored = base.trackbar_rect(LauncherTrackbarId::Score).unwrap();
        let stretched = wide.trackbar_rect(LauncherTrackbarId::Score).unwrap();
        assert_eq!(stretched, scale.scale_rect(authored));

        let thumb = dialog.shell_trackbar_thumb_left(
            LauncherTrackbarId::Score,
            authored,
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        let wide_thumb =
            dialog.shell_trackbar_thumb_left(LauncherTrackbarId::Score, stretched, scale);
        assert_eq!(wide_thumb, (thumb as f32 * scale.factor()).round() as i32);

        let press = (authored.x + thumb + 5, authored.y + authored.h - 3);
        dialog.shell_mouse_down(press.0, press.1, &base);
        let held = Some((LauncherTrackbarId::Score, true));
        assert_eq!(dialog.shell_trackbar_hold(), held);
        let pressed_position = dialog.trackbar_position(LauncherTrackbarId::Score);
        dialog.shell_mouse_up(press.0, press.1, &base);
        let device = scale.scale_rect(RectPx::new(press.0, press.1, 1, 1));
        let mut stretched_dialog = state();
        stretched_dialog.shell_mouse_down(device.x, device.y, &wide);
        assert_eq!(
            stretched_dialog.shell_trackbar_hold(),
            held,
            "{device:?} over {stretched:?}"
        );
        assert_eq!(
            stretched_dialog.trackbar_position(LauncherTrackbarId::Score),
            pressed_position
        );

        let jump = (authored.x + authored.w - 2, authored.y + authored.h - 3);
        dialog.shell_mouse_down(jump.0, jump.1, &base);
        let jumped = dialog.trackbar_position(LauncherTrackbarId::Score);
        dialog.shell_mouse_up(jump.0, jump.1, &base);
        let device = scale.scale_rect(RectPx::new(jump.0, jump.1, 1, 1));
        let mut stretched_dialog = state();
        stretched_dialog.shell_mouse_down(device.x, device.y, &wide);
        assert_eq!(
            stretched_dialog.trackbar_position(LauncherTrackbarId::Score),
            jumped,
            "{device:?} over {stretched:?}"
        );
    }

    #[test]
    fn pressing_a_category_shows_its_page_in_place_and_main_menu_closes() {
        let before = state().pack();
        let mut state = state();
        assert_eq!(state.category(), Category::Display);
        assert!(state.shell_button_selected(LauncherButton::Category(Category::Display)));
        let display = page(Category::Display);
        let audio = button(&display, LauncherButton::Category(Category::Audio));
        state.shell_mouse_down(audio.x + 5, audio.y + 5, &display);
        assert!(state.shell_button_pressed(LauncherButton::Category(Category::Audio)));
        state.shell_mouse_up(audio.x + 5, audio.y + 5, &display);
        assert_eq!(state.category(), Category::Audio);
        assert!(state.shell_button_selected(LauncherButton::Category(Category::Audio)));
        assert!(!state.shell_button_selected(LauncherButton::Category(Category::Display)));
        let output = state.drain_output();
        assert_eq!(
            (output.cues, output.events),
            (vec![PageCue::Button], vec![])
        );
        assert_eq!((output.result, output.check_for_updates), (None, false));

        assert_eq!(state.shell_status_help(), Some("JIM:AudioPageHelp"));
        let audio_page = page(Category::Audio);
        assert_eq!(state.shell_title_text(), "Options");
        assert_eq!(
            state.page_label(&audio_page, PageLabel::Heading).0,
            "Audio Options"
        );
        let back = button(
            &audio_page,
            LauncherButton::Exit(LauncherParentResult::Back),
        );
        state.shell_mouse_down(back.x + 5, back.y + 5, &audio_page);
        state.shell_mouse_up(back.x + 5, back.y + 5, &audio_page);
        assert_eq!(
            state.drain_output().result,
            Some(LauncherParentResult::Back)
        );
        assert_eq!(state.pack(), before);
    }

    #[test]
    fn launcher_subpages_show_previous_and_return_to_options() {
        let previous = LauncherButton::Category(Category::LauncherMain);
        for category in [
            Category::Enhancements,
            Category::Experimental,
            Category::Extensions,
        ] {
            let mut dialog = state();
            dialog.select_category(category);
            let layout = page(category);
            let back = button(&layout, previous);
            assert_eq!(
                dialog.shell_button_label(previous),
                crate::i18n::tr("JIM:Previous")
            );

            dialog.shell_mouse_down(back.x + 5, back.y + 5, &layout);
            dialog.shell_mouse_up(back.x + 5, back.y + 5, &layout);
            assert_eq!(dialog.category(), Category::LauncherMain);
            assert_eq!(dialog.drain_output().result, None);
        }
    }

    #[test]
    fn launcher_column_gives_experimental_its_own_button_after_enhancements() {
        use LauncherCheckboxId::{AutoRepair, PerformanceStats, WideMainMenu};
        let link = LauncherButton::Category;
        let layout = page(Category::LauncherMain);
        let column: Vec<_> = layout.buttons().map(|(id, _)| id).take(4).collect();
        assert_eq!(
            column,
            [
                LauncherButton::Exit(LauncherParentResult::Keyboard),
                link(Category::Enhancements),
                link(Category::Experimental),
                link(Category::Extensions),
            ]
        );
        let mut dialog = state();
        assert_eq!(
            dialog.shell_button_label(link(Category::Experimental)),
            crate::i18n::tr("JIM:Experimental")
        );
        let at = button(&layout, link(Category::Experimental));
        dialog.shell_mouse_down(at.x + 5, at.y + 5, &layout);
        dialog.shell_mouse_up(at.x + 5, at.y + 5, &layout);
        assert_eq!(dialog.category(), Category::Experimental);

        let enhancements = page(Category::Enhancements);
        let experimental = page(Category::Experimental);
        for id in [PerformanceStats, WideMainMenu] {
            assert!(enhancements.checkbox_rect(id).is_none(), "{id:?}");
            assert!(experimental.checkbox_rect(id).is_some(), "{id:?}");
        }
        assert!(enhancements.checkbox_rect(AutoRepair).is_some());
        assert!(experimental.checkbox_rect(AutoRepair).is_none());
    }

    #[test]
    fn switching_category_drops_an_open_list() {
        let mut state = state();
        let layout = page(Category::Display);
        let zoom = layout.combo_rect(LauncherComboId::Zoom).unwrap();
        state.shell_mouse_down(zoom.x + 10, zoom.y + 5, &layout);
        assert_eq!(state.shell_open_list(), Some(LauncherComboId::Zoom));
        state.select_category(Category::Audio);
        assert_eq!(state.shell_open_list(), None);
        assert!(state.shell_popup(&page(Category::Audio)).is_none());
    }

    #[test]
    fn the_language_list_publishes_a_new_pick_by_tag() {
        use crate::i18n::LanguageChoice;
        let mut state = state();
        let choice = |tag: &str, name: &str| LanguageChoice {
            tag: tag.to_owned(),
            name: name.to_owned(),
        };
        state.set_languages(
            vec![choice("en", "English"), choice("zh-CN", "Chinese")],
            "en".to_owned(),
        );
        state.select_category(Category::General);
        let layout = page(Category::General);
        let face = layout.combo_rect(LauncherComboId::Language).unwrap();
        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        let popup = state.shell_popup(&layout).unwrap();
        assert_eq!(
            (popup.combo, popup.rows, popup.selected),
            (LauncherComboId::Language, 2, 0)
        );
        let list =
            |state: &OptionsDialogState| state.shell_list(LauncherComboId::Language, &layout);
        assert_eq!(list(&state).rows, ["English", "Chinese"]);

        let first = popup.row_rect(0);
        state.shell_mouse_down(first.x + 10, first.y + 5, &layout);
        let cues = vec![PageCue::ComboOpen, PageCue::ComboClose];
        assert_eq!(drained(&mut state), (cues.clone(), vec![]));
        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        let second = popup.row_rect(1);
        state.shell_mouse_down(second.x + 10, second.y + 5, &layout);
        assert_eq!(list(&state).face, "Chinese");
        assert_eq!(
            drained(&mut state),
            (
                cues,
                vec![LauncherOptionsEvent::LanguageSelected("zh-CN".to_owned())]
            )
        );
    }

    #[test]
    fn esc_menu_controls_follow_the_widest_visible_caption() {
        let stats = tr("JIM:PerformanceStats");
        for width in [94, 166] {
            let layout = LauncherOptionsLayout::esc_menu(
                800,
                600,
                crate::ui::shell::geom::RETAIL_SCALE,
                |caption| {
                    if caption == stats { width } else { 40 }
                },
            );
            let face = layout.combo_rect(LauncherComboId::Language).unwrap();
            let gap = face.x - (labels(&layout)[0].0.x + width as i32);
            assert!(
                (12..=22).contains(&gap),
                "gap after the longest caption is {gap}px"
            );
            let lamp = checkbox(&layout, LauncherCheckboxId::FullScreen);
            assert!(help_at(&mut state(), face.x + face.w + 1, lamp.y + 2, &layout).is_none());
        }
    }

    #[test]
    fn esc_menu_settings_stay_clear_of_the_box_buttons() {
        use crate::i18n::LanguageChoice;
        let mut state = state();
        let languages = (0..11)
            .map(|i| LanguageChoice {
                tag: i.to_string(),
                name: i.to_string(),
            })
            .collect();
        state.set_languages(languages, "0".to_owned());
        for (w, h) in [(640, 480), (1920, 1080)] {
            let scale = crate::ui::shell::geom::shell_scale_for_window(w, h);
            let layout = LauncherOptionsLayout::esc_menu(w, h, scale, |_| 100);
            let message_box = template_on(FOOTER_TEMPLATE, w, h, scale);
            let face = layout.combo_rect(LauncherComboId::Language).unwrap();
            let caption = |kind| layout.rect(Control::Label(kind)).unwrap();
            let language = caption(PageLabel::Localized("JIM:Language"));
            assert!(language.x + language.w <= face.x);
            assert!(language.y < face.y + face.h && face.y < language.y + language.h);
            for (id, rect) in &checkboxes(&layout) {
                let title = label_rect(&state, &layout, &box_caption(&state, *id)).unwrap();
                assert!(title.x == language.x && title.y < rect.y + rect.h);
                assert!(rect.y < title.y + title.h && rect.x == face.x);
            }
            if HAS_SET_WINDOW_SIZE {
                let size = button(&layout, LauncherButton::SetWindowSize);
                let title = caption(PageLabel::Localized(SET_WINDOW_SIZE_LABEL));
                assert_eq!((title.x, size.x), (language.x, face.x));
                assert!(title.y < size.y + size.h && size.y < title.y + title.h);
                assert!(size.y + size.h < message_box.button(0).y);
            }
            state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
            let list = state.shell_popup(&layout).unwrap().rect;
            assert_eq!((list.x, list.w), (face.x, face.w));
            assert!(list.y >= message_box.dialog.y && list.y + list.h < message_box.button(0).y);
            assert!(state.shell_close_list());
            assert!(!state.shell_close_list());
            assert_eq!(
                drained(&mut state),
                (vec![PageCue::ComboOpen, PageCue::ComboClose], vec![])
            );
        }
    }

    #[test]
    fn esc_menu_set_window_size_asks_on_release_over_the_button() {
        if !HAS_SET_WINDOW_SIZE {
            return;
        }
        let mut state = state();
        let layout =
            LauncherOptionsLayout::esc_menu(800, 600, crate::ui::shell::geom::RETAIL_SCALE, |_| {
                100
            });
        let rect = button(&layout, LauncherButton::SetWindowSize);
        let (x, y) = (rect.x + 2, rect.y + 2);
        state.shell_mouse_down(x, y, &layout);
        assert_eq!(drained(&mut state), (vec![PageCue::Button], vec![]));
        state.shell_mouse_up(x, y - 100, &layout);
        assert_eq!(drained(&mut state), (vec![], vec![]));
        state.shell_mouse_down(x, y, &layout);
        state.shell_mouse_up(x, y, &layout);
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::Button],
                vec![LauncherOptionsEvent::SetWindowSizeRequested]
            )
        );
    }

    #[test]
    fn esc_menu_set_window_size_names_the_launch_size() {
        let mut state = state();
        state.set_launch_window_size((640, 480));
        assert_eq!(
            state.shell_button_label(LauncherButton::SetWindowSize),
            "640x480"
        );
    }

    #[test]
    fn esc_menu_checkboxes_publish_what_the_options_page_does() {
        let mut state = state();
        let layout =
            LauncherOptionsLayout::esc_menu(800, 600, crate::ui::shell::geom::RETAIL_SCALE, |_| {
                100
            });
        for id in [
            LauncherCheckboxId::FullScreen,
            LauncherCheckboxId::PerformanceStats,
        ] {
            let rect = checkbox(&layout, id);
            let title = label_rect(&state, &layout, &box_caption(&state, id)).unwrap();
            for (x, y) in [
                (rect.x + 2, rect.y + 2),
                (title.x + 2, title.y + 2),
                (rect.x + 30, rect.y + 2),
            ] {
                let checked = !state.shell_checkbox_checked(id);
                state.shell_mouse_down(x, y, &layout);
                assert!(
                    state
                        .drain_output()
                        .events
                        .contains(&LauncherOptionsEvent::Toggled(id, checked)),
                    "{id:?}"
                );
                assert_eq!(
                    state.shell_checkbox_face_text(&layout, id),
                    if checked { "Yes" } else { "No" }
                );
                state.shell_mouse_up(x, y, &layout);
            }
        }
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn high_refresh_checkbox_sends_both_choices_with_vsync_off() {
        let layout = LauncherOptionsLayout::new(640, 480, Category::Display);
        let mut dialog = state();
        dialog.values[LauncherCheckboxId::VSync] = false;
        let id = LauncherCheckboxId::HighRefreshRateInBattle;
        let rect = checkbox(&layout, id);
        assert!(!dialog.shell_checkbox_checked(id));
        for enabled in [true, false] {
            dialog.shell_mouse_down(rect.x + 2, rect.y + 2, &layout);
            dialog.shell_mouse_up(rect.x + 2, rect.y + 2, &layout);
            assert_eq!(dialog.shell_checkbox_checked(id), enabled);
            assert!(
                dialog
                    .drain_output()
                    .events
                    .contains(&LauncherOptionsEvent::Toggled(id, enabled))
            );
            assert!(!dialog.shell_checkbox_checked(LauncherCheckboxId::VSync));
        }
    }

    #[test]
    fn status_help_names_the_control_under_the_pointer() {
        let csf = |key: &str| Some(key.to_owned());
        let text = csf;
        let mut dialog = state();
        let layout = page(Category::Display);
        let mut at = |rect: RectPx| help_at(&mut dialog, rect.x + 2, rect.y + 2, &layout);
        for (result, key) in [
            (LauncherParentResult::Keyboard, "STT:MainOptButtonKeyboard"),
            (LauncherParentResult::Back, "STT:MainOptButtonBack"),
        ] {
            assert_eq!(
                at(button(&layout, LauncherButton::Exit(result))),
                csf(key),
                "{result:?}"
            );
        }
        for category in Category::ALL {
            assert_eq!(
                at(button(&layout, LauncherButton::Category(category))),
                text(category.help().expect("every page in the column has help"))
            );
        }
        assert_eq!(at(RectPx::new(3, 3, 1, 1)), None);
        assert_eq!(
            at(layout.combo_rect(LauncherComboId::Zoom).unwrap()),
            text("JIM:ZoomHelp")
        );
        use LauncherCheckboxId::*;
        for (id, help) in [
            (FullScreen, "JIM:FullScreenHelp"),
            (OriginalShape, "JIM:OriginalShapeHelp"),
            (PerformanceStats, "JIM:PerformanceStatsHelp"),
        ] {
            assert_eq!(at(checkbox(&layout, id)), text(help), "{id:?}");
        }
    }




    #[test]
    fn physical_slider_capture_crosses_other_controls_without_activating_them() {
        let mut state = state();
        let layout = page(Category::Audio);
        let rect = layout.trackbar_rect(LauncherTrackbarId::Score).unwrap();
        let thumb = state.shell_trackbar_thumb_left(LauncherTrackbarId::Score, rect, layout.scale);
        state.shell_mouse_down(rect.x + thumb + 5, rect.y + 10, &layout);
        assert_eq!(
            state.shell_trackbar_hold(),
            Some((LauncherTrackbarId::Score, true))
        );
        state.shell_mouse_move(799, 550, &layout);
        state.shell_mouse_up(799, 550, &layout);
        assert_eq!(state.trackbar_position(LauncherTrackbarId::Score), 10);
        assert_eq!(state.shell_trackbar_hold(), None);
        let output = state.drain_output();
        assert_eq!(output.events, [LauncherOptionsEvent::ScorePreview(1.0)]);
        assert_eq!(output.result, None);
    }

    #[test]
    fn lost_focus_cancels_drag_before_pointer_reentry() {
        let mut state = state();
        let layout = page(Category::Audio);

        let rect = layout.trackbar_rect(LauncherTrackbarId::Score).unwrap();
        let thumb = state.shell_trackbar_thumb_left(LauncherTrackbarId::Score, rect, layout.scale);
        state.shell_mouse_down(rect.x + thumb + 5, rect.y + rect.h / 2, &layout);
        assert_eq!(
            state.shell_trackbar_hold(),
            Some((LauncherTrackbarId::Score, true))
        );
        state.shell_cancel_pointer_gesture();
        let before = state.pack();
        state.shell_mouse_move(799, 550, &layout);
        state.shell_mouse_up(799, 550, &layout);
        assert_eq!(state.pack(), before);
        assert!(state.drain_output().events.is_empty());
    }

    #[test]
    fn every_slider_press_holds_the_mouse_until_release() {
        let mut state = state();
        let gameplay = page(Category::Gameplay);
        let srect = gameplay
            .trackbar_rect(LauncherTrackbarId::Difficulty)
            .unwrap();
        let held = Some((LauncherTrackbarId::Difficulty, false));

        state.shell_mouse_down(srect.x + 2, srect.y + 2, &gameplay);
        assert_eq!(
            state.trackbar_position(LauncherTrackbarId::Difficulty),
            1,
            "native lower strip rejects y=2"
        );
        assert_eq!(state.shell_trackbar_hold(), held);
        state.shell_mouse_up(srect.x + 2, srect.y + 2, &gameplay);

        state.shell_mouse_down(srect.x + 2, srect.y + 10, &gameplay);
        assert_eq!(state.trackbar_position(LauncherTrackbarId::Difficulty), 0);
        assert_eq!(state.shell_trackbar_hold(), held);
        assert_eq!(drained(&mut state), (vec![PageCue::ListClick], vec![]));
        state.shell_mouse_move(srect.x + 2, srect.y + 10, &gameplay);
        assert_eq!(
            state.shell_status_help(),
            Some("STT:MainOptSliderDifficulty")
        );
        state.shell_mouse_up(srect.x + srect.w - 2, srect.y + srect.h - 3, &gameplay);
        assert_eq!(state.shell_trackbar_hold(), None);

        let back = button(&gameplay, LauncherButton::Exit(LauncherParentResult::Back));
        state.shell_mouse_move(back.x + 5, back.y + 5, &gameplay);
        assert_eq!(state.shell_status_help(), Some("STT:MainOptButtonBack"));
        assert_eq!(state.drain_output().result, None);

        let interface = page(Category::Interface);
        let crect = checkbox(&interface, LauncherCheckboxId::Tooltips);
        state.shell_mouse_down(crect.x + 30, crect.y + 5, &interface);
        assert!(state.shell_checkbox_checked(LauncherCheckboxId::Tooltips));
        state.shell_mouse_down(crect.x + 5, crect.y + 5, &interface);
        assert!(!state.shell_checkbox_checked(LauncherCheckboxId::Tooltips));
        assert_eq!(drained(&mut state), (vec![PageCue::Checkbox], vec![]));
    }

    #[test]
    fn button_release_requires_the_pressed_button_and_popup_dismissal_consumes_click() {
        let layout = page(Category::Display);
        let mut state = state();

        let audio = button(&layout, LauncherButton::Category(Category::Audio));
        state.shell_mouse_down(audio.x + 5, audio.y + 5, &layout);
        assert!(state.shell_button_pressed(LauncherButton::Category(Category::Audio)));
        state.shell_mouse_up(audio.x - 200, audio.y + 5, &layout);
        assert_eq!(state.category(), Category::Display);
        assert_eq!(state.drain_output().result, None);

        let zoom = layout.combo_rect(LauncherComboId::Zoom).unwrap();
        state.shell_mouse_down(zoom.x + 10, zoom.y + 5, &layout);
        assert_eq!(state.shell_open_list(), Some(LauncherComboId::Zoom));
        let back = button(&layout, LauncherButton::Exit(LauncherParentResult::Back));
        state.shell_mouse_down(back.x + 5, back.y + 5, &layout);
        state.shell_mouse_up(back.x + 5, back.y + 5, &layout);
        assert_eq!(state.shell_open_list(), None);
        let dismissed = state.drain_output();
        assert_eq!(dismissed.result, None);
        assert_eq!(
            (dismissed.cues, dismissed.events),
            (vec![PageCue::ComboOpen, PageCue::ComboClose], vec![])
        );
        state.shell_mouse_down(back.x + 5, back.y + 5, &layout);
        state.shell_mouse_up(back.x + 5, back.y + 5, &layout);
        assert_eq!(
            state.drain_output().result,
            Some(LauncherParentResult::Back)
        );
    }

    #[test]
    fn zoom_selection_uses_the_painted_row_and_emits_at_once() {
        let mut state = state();
        let layout = page(Category::Display);
        let zoom = layout.combo_rect(LauncherComboId::Zoom).unwrap();
        state.shell_mouse_down(zoom.x + 10, zoom.y + 5, &layout);
        state.drain_output();
        let popup = state.shell_popup(&layout).unwrap();

        assert_eq!((popup.rows, popup.selected), (2, 0));
        assert_eq!(popup.rect.h, 2 * popup.row_height);
        let row = popup.row_rect(1);
        state.shell_mouse_move(row.x + 10, row.y + 5, &layout);
        assert_eq!(state.shell_popup(&layout).unwrap().hovered, Some(1));
        state.shell_mouse_down(row.x + 10, row.y + 5, &layout);
        assert_eq!(state.shell_selected_zoom(&layout), Zoom::Percent(100));
        assert!(state.shell_popup(&layout).is_none());
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboClose],
                vec![LauncherOptionsEvent::ZoomSelected(Zoom::Percent(100))]
            )
        );

        let mut state = OptionsDialogState::new(
            LauncherOptionsLabels::resolve(&|_| None),
            LauncherOptionsValues::default(),
            Zoom::Percent(300),
            true,
            Vec::new(),
            DisplayTarget::Auto,
        );

        let layout = LauncherOptionsLayout::responsive(1920, 1080, Category::Display);
        let face = layout.combo_rect(LauncherComboId::Zoom).unwrap();
        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        assert_eq!(state.shell_selected_zoom(&layout), Zoom::Percent(200));
        let popup = state.shell_popup(&layout).unwrap();
        assert_eq!((popup.rows, popup.selected), (4, 3));
        let below = popup.row_rect(4);
        state.shell_mouse_down(below.x + 10, below.y + 5, &layout);
        assert_eq!(
            state.zoom,
            Zoom::Percent(300),
            "below the last row picks nothing"
        );
    }

    #[test]
    fn sidebar_list_offers_the_sizes_the_battle_frame_has_room_for() {
        let mut state = state();

        let layout = page(Category::Interface).with_battle_frame((1920, 1080));
        let face = layout.combo_rect(LauncherComboId::Sidebar).unwrap();
        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        assert_eq!(state.shell_open_list(), Some(LauncherComboId::Sidebar));
        let popup = state.shell_popup(&layout).unwrap();
        assert_eq!(
            (popup.combo, popup.rows, popup.selected),
            (LauncherComboId::Sidebar, 3, 0)
        );
        let xl = popup.row_rect(2);
        state.drain_output();
        state.shell_mouse_down(xl.x + 10, xl.y + 5, &layout);
        assert_eq!(state.shell_open_list(), None);
        assert_eq!(
            state.shell_selected_sidebar(&layout),
            SidebarSize::ExtraLarge
        );
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboClose],
                vec![LauncherOptionsEvent::SidebarSelected(
                    SidebarSize::ExtraLarge
                )]
            )
        );

        let zoomed = page(Category::Interface).with_battle_frame((1720, 720));
        assert_eq!(state.shell_selected_sidebar(&zoomed), SidebarSize::Large);
        state.shell_mouse_down(face.x + 10, face.y + 5, &zoomed);
        let popup = state.shell_popup(&zoomed).unwrap();
        assert_eq!((popup.rows, popup.selected), (2, 1));
    }

    #[test]
    fn display_list_picks_the_screen_a_row_names() {
        let mut state = state();
        let layout = page(Category::Display);
        let face = layout.combo_rect(LauncherComboId::Display).unwrap();

        assert_eq!(
            state
                .shell_list(LauncherComboId::Display, &page(Category::Display))
                .face,
            "Auto"
        );
        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        assert_eq!(state.shell_open_list(), Some(LauncherComboId::Display));
        let popup = state.shell_popup(&layout).unwrap();
        assert_eq!(
            (popup.combo, popup.rows, popup.selected),
            (LauncherComboId::Display, 3, 0),
            "Auto, then the two screens"
        );
        assert_eq!(
            state.shell_list(LauncherComboId::Display, &layout).rows,
            [
                "Auto".to_owned(),
                "Screen 1: 1920x1080 60Hz".to_owned(),
                "Screen 2: 2560x1440 144Hz".to_owned(),
            ]
        );

        state.drain_output();
        let second = popup.row_rect(2);
        state.shell_mouse_down(second.x + 10, second.y + 5, &layout);
        assert_eq!(state.shell_open_list(), None);
        assert_eq!(
            state
                .shell_list(LauncherComboId::Display, &page(Category::Display))
                .face,
            "Screen 2: 2560x1440 144Hz"
        );
        let display2 = DisplayTarget::Fixed("\\\\.\\DISPLAY2".to_owned());
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboClose],
                vec![LauncherOptionsEvent::DisplaySelected(display2)]
            )
        );

        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        let popup = state.shell_popup(&layout).unwrap();
        assert_eq!(popup.selected, 2, "the picked screen shows selected");
        state.drain_output();
        let auto = popup.row_rect(0);
        state.shell_mouse_down(auto.x + 10, auto.y + 5, &layout);
        assert_eq!(
            state
                .shell_list(LauncherComboId::Display, &page(Category::Display))
                .face,
            "Auto"
        );
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboClose],
                vec![LauncherOptionsEvent::DisplaySelected(DisplayTarget::Auto)]
            )
        );
    }

    #[test]
    fn display_face_names_a_saved_screen_the_desktop_no_longer_has() {

        let mut state = OptionsDialogState::new(
            LauncherOptionsLabels::resolve(&|_| None),
            LauncherOptionsValues::default(),
            Zoom::Auto,
            true,
            state().displays().to_vec(),
            DisplayTarget::Fixed("\\\\.\\DISPLAY9".to_owned()),
        );
        assert_eq!(
            state
                .shell_list(LauncherComboId::Display, &page(Category::Display))
                .face,
            "\\\\.\\DISPLAY9"
        );
        let layout = page(Category::Display);
        let face = layout.combo_rect(LauncherComboId::Display).unwrap();
        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        let popup = state.shell_popup(&layout).unwrap();
        assert_eq!(
            (popup.rows, popup.selected),
            (3, 0),
            "an absent screen still falls back to Auto's row"
        );
    }

    #[test]
    fn every_box_toggles_with_its_cue_and_jim_boxes_report_it() {
        for category in Category::ALL {
            let layout = page(category);
            for (id, rect) in checkboxes(&layout) {
                let mut state = state();
                let mut expected = state.values;
                let checked = !state.shell_checkbox_checked(id);
                expected[id] = checked;
                state.shell_mouse_down(rect.x + 5, rect.y + 5, &layout);
                assert_eq!(state.values, expected, "{id:?}");
                let events = if id.publishes() {
                    vec![LauncherOptionsEvent::Toggled(id, checked)]
                } else {
                    vec![]
                };
                assert_eq!(drained(&mut state), (vec![PageCue::Checkbox], events));
            }
        }
    }

    #[test]
    fn health_bars_list_publishes_its_pick_at_once() {
        let mut state = state();
        let layout = page(Category::Interface);
        let face = layout.combo_rect(LauncherComboId::HealthBars).unwrap();
        assert_eq!(state.values.health_bars, HealthBarMode::Vanilla);
        state.shell_mouse_down(face.x + 10, face.y + 5, &layout);
        assert_eq!(state.shell_open_list(), Some(LauncherComboId::HealthBars));
        let popup = state.shell_popup(&layout).unwrap();
        assert_eq!(
            (popup.combo, popup.rows, popup.selected),
            (LauncherComboId::HealthBars, 3, 0)
        );
        state.drain_output();
        let last = popup.row_rect(2);
        state.shell_mouse_down(last.x + 10, last.y + 5, &layout);
        assert_eq!(state.shell_open_list(), None);
        assert_eq!(state.values.health_bars, HealthBarMode::AlwaysExceptFull);
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ComboClose],
                vec![LauncherOptionsEvent::HealthBarModeSelected(
                    HealthBarMode::AlwaysExceptFull
                )]
            )
        );
    }

    #[test]
    fn house_color_strength_slider_publishes_the_level_it_stops_on() {
        let mut state = state();
        let layout = page(Category::Display);
        let slider = layout
            .trackbar_rect(LauncherTrackbarId::HouseColorStrength)
            .unwrap();
        assert_eq!(state.house_color_strength(), STRENGTH_RETAIL);
        state.shell_sync(&layout);
        assert_eq!(
            state.slider_step(LauncherTrackbarId::HouseColorStrength),
            "1"
        );

        let retail_pack = state.pack();
        state.shell_mouse_down(slider.x + slider.w - 2, slider.y + slider.h - 3, &layout);
        state.shell_mouse_up(slider.x + slider.w - 2, slider.y + slider.h - 3, &layout);
        assert_eq!(state.house_color_strength(), STRENGTH_MAX);
        assert_eq!(
            state.slider_step(LauncherTrackbarId::HouseColorStrength),
            "10"
        );
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ListClick],
                vec![LauncherOptionsEvent::HouseColorStrengthChanged(
                    STRENGTH_MAX
                )]
            ),
            "the notch click leads the level it stands for"
        );
        assert_eq!(state.pack(), retail_pack, "the retail pack is untouched");

        state.shell_mouse_down(slider.x + 1, slider.y + slider.h - 3, &layout);
        state.shell_mouse_up(slider.x + 1, slider.y + slider.h - 3, &layout);
        assert_eq!(state.house_color_strength(), STRENGTH_RETAIL);
        assert_eq!(
            drained(&mut state),
            (
                vec![PageCue::ListClick],
                vec![LauncherOptionsEvent::HouseColorStrengthChanged(
                    STRENGTH_RETAIL
                )]
            )
        );
    }

    #[test]
    fn performance_stats_box_follows_live_state() {
        let mut state = state();
        let id = LauncherCheckboxId::PerformanceStats;
        let layout = page(Category::Display);
        let rect = checkbox(&layout, id);
        state.shell_mouse_down(rect.x + 5, rect.y + 5, &layout);
        assert!(state.shell_checkbox_checked(id));

        state.sync_performance_stats(false);
        assert!(!state.shell_checkbox_checked(id));
    }
}
