use jimao_gui::{NodeId, NodeKind, NodeSpec, Prop, Value};

use super::controller::DialogController;
use super::geom::{self, RectPx, ShellScale};
use super::in_game_shell::{self, InGameShellLayout};

pub const KEYBOARD_PAGE: super::menu_page::MenuPageSpec = super::menu_page::MenuPageSpec {
    dialog: super::descriptor::DialogResourceId(0x00A3),
    title_key: "JIM:HeadquartersSettingsKeyboard",
    stacked: &[],
    back: super::menu_page::MenuPageButtonSpec {
        id: 0x0686,
        dlu_top: 346,
        csf_key: "GUI:Back",
        tooltip_key: "STT:KeyboardButtonBack",
        result: None,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardParent {
    Launcher,
    GameControls,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardButton {
    Back,
    Assign,
    ResetAll,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardControl {
    Button(KeyboardButton),
    Category,
    Commands,
    Description,
    Capture,
    CurrentShortcut,
    CurrentOwner,
    Error,
}

const CONTROLS: [(KeyboardControl, u16, &str); 10] = [
    (
        KeyboardControl::Button(KeyboardButton::Back),
        0x686,
        "STT:KeyboardButtonBack",
    ),
    (
        KeyboardControl::Button(KeyboardButton::Assign),
        0x4CF,
        "STT:KeyboardButtonAssign",
    ),
    (
        KeyboardControl::Button(KeyboardButton::ResetAll),
        0x4D0,
        "STT:KeyboardButtonResetAll",
    ),
    (
        KeyboardControl::Category,
        0x4C7,
        "STT:KeyboardComboCategory",
    ),
    (KeyboardControl::Commands, 0x4C8, "STT:KeyboardListCommands"),
    (KeyboardControl::Capture, 0x4CD, "STT:KeyboardEditEntry"),
    (
        KeyboardControl::CurrentShortcut,
        0x63C,
        "STT:KeyboardLabelShortcut",
    ),
    (
        KeyboardControl::CurrentOwner,
        0x63B,
        "STT:KeyboardLabelAssigned",
    ),
    (KeyboardControl::Error, 0x63D, "STT:KeyboardLabelError"),
    (
        KeyboardControl::Description,
        0x6E9,
        "STT:KeyboardGroupDescription",
    ),
];

impl KeyboardControl {
    fn row(self) -> (KeyboardControl, u16, &'static str) {
        CONTROLS
            .into_iter()
            .find(|row| row.0 == self)
            .expect("every control has a row")
    }
    pub fn id(self) -> u16 {
        self.row().1
    }
    pub fn from_id(id: u16) -> Option<Self> {
        CONTROLS
            .into_iter()
            .find(|row| row.1 == id)
            .map(|row| row.0)
    }
    pub fn help_key(self) -> &'static str {
        self.row().2
    }
}

pub const CANCEL: u16 = 2;

fn spec() -> NodeSpec {
    use crate::ui::shell::geom::ShellAlign;
    let focus = |node: NodeSpec| node.with(Prop::FocusOnPress, Value::Bool(true));
    let align =
        |node: NodeSpec, align: ShellAlign| node.with(Prop::Align, Value::Int(i32::from(align.0)));
    let text = || align(NodeSpec::new(NodeKind::Text), ShellAlign::NONE);
    let controls = CONTROLS.map(|(control, id, help)| {
        let node = match control {
            KeyboardControl::Button(_) => NodeSpec::new(NodeKind::Button),

            KeyboardControl::Commands => align(NodeSpec::new(NodeKind::List), ShellAlign::NONE)
                .with(Prop::Items, Value::Items(Vec::new()))
                .with(Prop::WheelStep, Value::Int(1)),
            KeyboardControl::Category => focus(NodeSpec::new(NodeKind::Combo))
                .with(Prop::RowCount, Value::Int(0))
                .with(Prop::OpenAnywhere, Value::Bool(true))

                .with(Prop::WheelPicks, Value::Bool(true))
                .with(Prop::TextInset, Value::Rect(combo_caption_inset())),
            KeyboardControl::Capture => focus(NodeSpec::new(NodeKind::Text)),
            KeyboardControl::Description => NodeSpec::new(NodeKind::Text),
            _ => text(),
        };
        node.id(id.into()).tooltip(help)
    });
    let cancel = NodeSpec::new(NodeKind::Button)
        .id(CANCEL.into())
        .with(Prop::Cancel, Value::Bool(true));
    let labels = LABELS.map(|(id, key, centred)| {
        let look = if centred {
            ShellAlign::H_CENTER
        } else {
            ShellAlign::NONE
        };
        align(NodeSpec::new(NodeKind::Text), look)
            .id(id.into())
            .with(Prop::Label, Value::Text(key.into()))
    });
    NodeSpec::new(NodeKind::Dialog)
        .children(controls)
        .child(cancel)
        .children(labels)
        .child(text().id(DESCRIPTION_TEXT.into()))
        .child(text().id(CAPTURE_TEXT.into()))
        .child(NodeSpec::new(NodeKind::Text).id(CAPTURE_FRAME.into()))
        .children(in_game_shell::panel_statics())
}

fn combo_caption_inset() -> RectPx {
    use crate::ui::skirmish_shell::{COMBO_ARROW_RESERVE_W, COMBO_TEXT_LEFT_INSET};
    RectPx::new(
        COMBO_TEXT_LEFT_INSET,
        0,
        COMBO_ARROW_RESERVE_W - COMBO_TEXT_LEFT_INSET,
        0,
    )
}

#[derive(Debug, Clone)]
pub struct KeyboardCommandRow {
    pub command_index: usize,
    pub name: String,
    pub category: String,
    pub description: String,
}
#[derive(Debug)]
pub struct KeyboardState {
    pub(crate) title: super::static_reveal::PresentedKind1Static,
    pub parent: KeyboardParent,
    pub commands: Vec<KeyboardCommandRow>,
    pub categories: Vec<String>,
    pub category: usize,
    pub rows: Vec<usize>,
    pub captured: u16,

    pub current_owner_visible: bool,
    pub error: Option<&'static str>,

    pub ui: DialogController,
}
impl KeyboardState {

    pub fn new(
        parent: KeyboardParent,
        commands: Vec<KeyboardCommandRow>,
        trailing_categories: Vec<String>,
    ) -> Self {

        let mut categories: Vec<_> = commands.iter().map(|r| r.category.clone()).collect();
        categories.sort_by_key(|s| s.to_lowercase());
        categories.dedup();
        categories.retain(|category| !trailing_categories.contains(category));
        for category in trailing_categories {
            if !categories.contains(&category) {
                categories.push(category);
            }
        }
        let mut result = Self {
            title: super::static_reveal::PresentedKind1Static::new(
                super::static_reveal::HEADING_KIND1,
            ),
            parent,
            commands,
            categories,
            category: 0,
            rows: Vec::new(),
            captured: 0,
            current_owner_visible: false,
            error: None,
            ui: DialogController::default(),
        };
        result.ui.reset_to(KEYBOARD_PAGE.dialog);
        if let Some(root) = result.root() {
            let gui = result.ui.gui_mut();
            super::page::ensure_built(gui, root, spec);
            let count = Value::Int(result.categories.len() as i32);
            super::page::set(
                gui,
                root,
                KeyboardControl::Category.id(),
                Prop::RowCount,
                count,
            );
        }
        result.select_category(0);
        result
    }
    pub fn select_category(&mut self, category: usize) {
        self.ui.gui_mut().close_popup();

        if category == self.category && !self.rows.is_empty() {
            return;
        }
        self.rebuild_category(category);
    }
    pub fn reset_categories(&mut self) {
        self.rebuild_category(0);
    }
    fn rebuild_category(&mut self, category: usize) {
        if category >= self.categories.len() {
            return;
        }
        self.category = category;
        self.rows = self
            .commands
            .iter()
            .enumerate()
            .filter(|(_, r)| r.category == self.categories[category])
            .map(|(i, _)| i)
            .collect();
        self.rows
            .sort_by_key(|i| self.commands[*i].name.to_lowercase());

        let names = self.rows.iter().map(|i| self.commands[*i].name.clone());
        let names = Value::Items(names.collect());
        if let Some(node) = self.list_node() {
            let gui = self.ui.gui_mut();
            let _ = gui.set(node, Prop::Items, names);
            let _ = gui.set(node, Prop::Selected, Value::Int(-1));
            let _ = gui.set(node, Prop::Top, Value::Int(0));
        }
        if let Some(node) = self.category_node() {
            let gui = self.ui.gui_mut();
            let _ = gui.set(node, Prop::Selected, Value::Int(category as i32));
            gui.close_popup();
        }
        self.current_owner_visible = false;
    }
    fn category_node(&self) -> Option<NodeId> {
        self.ui
            .gui()
            .find_id(self.root()?, KeyboardControl::Category.id().into())
    }

    pub fn category_open(&self) -> bool {
        self.category_node()
            .is_some_and(|node| self.ui.gui().combo_drop_down(node).is_some())
    }

    #[cfg(all(test, tests_ui))]
    pub fn category_hot_row(&self) -> Option<usize> {
        let node = self.category_node()?;
        self.ui.gui().combo_drop_down(node)?.hot_row
    }
    fn root(&self) -> Option<NodeId> {
        self.ui.root_in(KEYBOARD_PAGE.dialog)
    }
    fn list_node(&self) -> Option<NodeId> {
        self.ui
            .gui()
            .find_id(self.root()?, KeyboardControl::Commands.id().into())
    }

    pub fn list(&self) -> jimao_gui::ListView {
        let view = self
            .list_node()
            .and_then(|node| self.ui.gui().list_view(node));
        view.unwrap_or(jimao_gui::ListView {
            rows: 0,
            top: 0,
            selected: None,
            pressed: None,
        })
    }
    pub fn selected(&self) -> Option<usize> {
        self.list().selected
    }
    fn capture_node(&self) -> Option<NodeId> {
        self.ui
            .gui()
            .find_id(self.root()?, KeyboardControl::Capture.id().into())
    }

    pub fn capture_focused(&self) -> bool {
        self.capture_node().is_some() && self.ui.gui().focused_control() == self.capture_node()
    }
    pub fn selected_command(&self) -> Option<&KeyboardCommandRow> {
        self.selected()
            .and_then(|i| self.rows.get(i))
            .map(|i| &self.commands[*i])
    }
    pub fn select_command(&mut self, row: usize) {
        if row >= self.rows.len() {
            return;
        }
        if let Some(node) = self.list_node() {
            let _ = self
                .ui
                .gui_mut()
                .set(node, Prop::Selected, Value::Int(row as i32));
        }
        self.current_owner_visible = false;
        self.captured = 0;
        if let Some(node) = self.capture_node() {
            let _ = self.ui.gui_mut().focus_control(node);
        }
    }
    pub fn reset_interaction(&mut self) {
        let gui = self.ui.gui_mut();
        gui.cancel_pointer();
        gui.close_popup();
    }
}

pub const LABELS: [(u16, &str, bool); 6] = [
    (0xFF00, "GUI:Category", false),
    (0xFF01, "GUI:Commands", false),
    (0xFF02, "GUI:PressShortcut", false),
    (0xFF03, "GUI:CustomizeKeyboard", true),
    (0xFF04, "GUI:CurAssignedTo", false),
    (0xFF05, "GUI:CurrentShortcut", false),
];

pub const DESCRIPTION_TEXT: u16 = 0xFF06;

pub const CAPTURE_TEXT: u16 = 0xFF07;

pub const CAPTURE_FRAME: u16 = 0xFF08;

#[derive(Debug, Clone, Copy)]
pub struct KeyboardLayout {
    pub title: RectPx,
    pub back: RectPx,
    pub footer: RectPx,
    pub category: RectPx,
    pub commands: RectPx,
    pub group: RectPx,
    pub description: RectPx,
    pub capture: RectPx,
    pub assign: RectPx,
    pub reset: RectPx,
    pub current_owner: RectPx,
    pub current_shortcut: RectPx,
    pub error: RectPx,
    pub labels: [(&'static str, RectPx, bool); 6],

    pub scale: ShellScale,
}
impl KeyboardLayout {
    pub(crate) fn headquarters(width: i32, height: i32) -> Self {
        let scale = geom::shell_scale(width, height);
        let px = |x, y, w, h| scale.scale_rect(RectPx::new(x, y, w, h));
        let labels = [
            px(39, 93, 330, 23),
            px(39, 165, 330, 23),
            px(411, 283, 350, 24),
            px(39, 23, 722, 49),
            px(411, 366, 345, 23),
            px(411, 233, 345, 23),
        ];
        Self {
            title: px(39, 23, 722, 49),
            back: px(39, 526, 171, 42),
            footer: px(224, 529, 536, 39),
            category: px(39, 119, 331, 32),
            commands: px(39, 190, 331, 308),
            group: px(400, 93, 362, 368),
            description: px(413, 128, 335, 84),
            capture: px(411, 313, 339, 39),
            assign: px(589, 462, 162, 38),
            reset: px(411, 462, 163, 38),
            current_owner: px(411, 390, 339, 25),
            current_shortcut: px(411, 256, 339, 23),
            error: px(411, 428, 339, 26),
            labels: std::array::from_fn(|index| (LABELS[index].1, labels[index], LABELS[index].2)),
            scale,
        }
    }

    pub fn new(width: i32, height: i32, shell: Option<(InGameShellLayout, [i32; 2])>) -> Self {
        Self::build(width, height, shell, crate::ui::shell::geom::RETAIL_SCALE)
    }

    pub fn responsive(width: i32, height: i32) -> Self {
        Self::build(
            width,
            height,
            None,
            crate::ui::shell::geom::shell_scale(width, height),
        )
    }

    pub fn wide(width: i32, height: i32) -> Option<Self> {
        let page = super::menu_page::compute_wide_layout(
            &KEYBOARD_PAGE,
            width as u32,
            height as u32,
        )?;
        let panel = (page.title, page.buttons[0].rect, page.status_help);
        Some(Self::arrange(panel, page.scale, |template: RectPx| {
            page.wide_content(geom::dlu_rect(
                template.x, template.y, template.w, template.h,
            ))
        }))
    }

    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }

    pub fn wide_grounds(&self) -> [RectPx; 3] {
        [self.commands, self.group, self.capture]
    }

    fn build(
        width: i32,
        height: i32,
        shell: Option<(InGameShellLayout, [i32; 2])>,
        scale: ShellScale,
    ) -> Self {

        let dlu = |template: RectPx| {
            let r = geom::dlu_rect(template.x, template.y, template.w, template.h);
            if scale.is_unscaled() {
                in_game_shell::ordinary_child_rect(r, width, height)
            } else {
                scale.scale_rect(r)
            }
        };
        let (title, back, footer) = if let Some((shell, size)) = shell {
            (
                in_game_shell::right_panel_title_rect(width),
                shell.lower_button_rect(width, size),
                in_game_shell::status_line_rect(height),
            )
        } else if scale.is_unscaled() {

            let page =
                super::menu_page::compute_layout(&KEYBOARD_PAGE, width as u32, height as u32);
            (page.title, page.buttons[0].rect, page.status_help)
        } else {
            let page = super::menu_page::compute_responsive_layout(
                &KEYBOARD_PAGE,
                width as u32,
                height as u32,
            );
            (page.title, page.buttons[0].rect, page.status_help)
        };
        Self::arrange((title, back, footer), scale, dlu)
    }

    fn arrange(
        (title, back, footer): (RectPx, RectPx, RectPx),
        scale: ShellScale,
        dlu: impl Fn(RectPx) -> RectPx,
    ) -> Self {
        let rects = super::layout_data::map("0xA3", dlu);
        let rect = |id| rects.get(id).unwrap_or_default();
        let control = |control: KeyboardControl| rect(control.id());
        let mut category = control(KeyboardControl::Category);
        category.h =
            (crate::ui::skirmish_shell::COMBO_FACE_H as f32 * scale.factor()).round() as i32;
        Self {
            title,
            back,
            footer,
            category,
            commands: control(KeyboardControl::Commands),
            group: control(KeyboardControl::Description),
            description: rect(DESCRIPTION_TEXT),
            capture: control(KeyboardControl::Capture),
            assign: control(KeyboardControl::Button(KeyboardButton::Assign)),
            reset: control(KeyboardControl::Button(KeyboardButton::ResetAll)),
            current_owner: control(KeyboardControl::CurrentOwner),
            current_shortcut: control(KeyboardControl::CurrentShortcut),
            error: control(KeyboardControl::Error),
            labels: LABELS.map(|(id, key, centred)| (key, rect(id), centred)),
            scale,
        }
    }
    pub fn button(self, button: KeyboardButton) -> RectPx {
        match button {
            KeyboardButton::Back => self.back,
            KeyboardButton::Assign => self.assign,
            KeyboardButton::ResetAll => self.reset,
        }
    }

    pub fn rect(self, id: u16) -> Option<RectPx> {
        let capture = self.capture;
        match id {
            in_game_shell::TITLE => return Some(self.title),
            in_game_shell::FOOTER => return Some(self.footer),
            DESCRIPTION_TEXT => return Some(self.description),

            CAPTURE_TEXT => {
                return Some(RectPx::new(
                    capture.x + 4,
                    capture.y + 4,
                    capture.w - 8,
                    capture.h - 8,
                ));
            }

            CAPTURE_FRAME => {
                return Some(RectPx::new(
                    capture.x - 2,
                    capture.y - 2,
                    capture.w + 5,
                    capture.h + 5,
                ));
            }
            _ => {}
        }
        if let Some(index) = LABELS.iter().position(|label| label.0 == id) {
            return Some(self.labels[index].1);
        }
        Some(match KeyboardControl::from_id(id)? {
            KeyboardControl::Button(button) => self.button(button),
            KeyboardControl::Category => self.category,
            KeyboardControl::Commands => self.commands,
            KeyboardControl::Capture => self.capture,
            KeyboardControl::CurrentShortcut => self.current_shortcut,
            KeyboardControl::CurrentOwner => self.current_owner,
            KeyboardControl::Error => self.error,
            KeyboardControl::Description => self.group,
        })
    }

    pub fn category_popup(self, count: usize) -> RectPx {
        self.scale.derive_rect(self.category, |face| {
            RectPx::new(
                face.x,
                face.y + face.h,
                face.w,
                count as i32 * crate::ui::skirmish_shell::COMBO_DROPDOWN_ROW_H + 4,
            )
        })
    }

    pub fn category_rows(self, count: usize) -> RectPx {
        let popup = self.category_popup(count);
        RectPx::new(popup.x + 2, popup.y + 2, popup.w - 4, popup.h - 4)
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    #[test]
    fn a_stretched_keyboard_page_moves_its_popup_rows_with_the_face() {
        use crate::ui::skirmish_shell::{COMBO_DROPDOWN_ROW_H, COMBO_FACE_H};
        use jimao_gui::shell::list::ListMetrics;

        let retail = KeyboardLayout::new(800, 600, None);
        let base = KeyboardLayout::responsive(800, 600);
        assert_eq!(base.category, retail.category);
        assert_eq!(base.commands, retail.commands);
        assert_eq!(base.title, retail.title);
        assert_eq!(base.back, retail.back);

        let stretched = KeyboardLayout::responsive(1600, 1200);
        assert_eq!(stretched.category.h, COMBO_FACE_H * 2);
        assert_eq!(stretched.category.w, retail.category.w * 2);

        for (layout, row_h) in [
            (retail, COMBO_DROPDOWN_ROW_H),
            (stretched, ListMetrics::combo(stretched.scale).row_h),
        ] {
            assert_eq!(
                ListMetrics::combo(layout.scale).row_h,
                row_h,
                "layout rows and paint pitch agree"
            );
            let rows = (0..4)
                .map(|i| KeyboardCommandRow {
                    command_index: i,
                    name: format!("Command {i}"),
                    category: format!("Category {i}"),
                    description: String::new(),
                })
                .collect();
            let mut state = KeyboardState::new(KeyboardParent::Launcher, rows, Vec::new());
            let count = state.categories.len();
            let popup = layout.category_popup(count);
            assert_eq!(popup.x, layout.category.x);
            assert_eq!(popup.w, layout.category.w);
            state.ui.set_scale(layout.scale);
            let root = state.root().unwrap();
            let gui = state.ui.gui_mut();
            super::super::page::sync_rects(gui, root, |id| layout.rect(id));
            let rows = Value::Rect(layout.category_rows(count));
            super::super::page::set(
                gui,
                root,
                KeyboardControl::Category.id(),
                Prop::PopupRect,
                rows,
            );
            for i in 0..count {
                let face = layout.category;
                state.ui.on_pointer_move(face.x + 2, face.y + 2);
                state.ui.on_pointer_down(face.x + 2, face.y + 2);
                assert!(state.category_open());
                let y = popup.y + 2 + i as i32 * row_h + row_h / 2;
                state.ui.on_pointer_move(popup.x + row_h, y);
                assert_eq!(state.category_hot_row(), Some(i), "row {i} of {face:?}");
                state.ui.on_pointer_down(popup.x + row_h, y);
                assert!(!state.category_open());
            }
        }
    }
    #[test]
    fn the_gui_moves_the_focus_between_the_category_and_the_capture_field() {
        use crate::ui::shell::page::{PageEvent, page_events};
        let rows = vec![KeyboardCommandRow {
            command_index: 0,
            name: "Stop".into(),
            category: "Control".into(),
            description: "stop".into(),
        }];
        let mut state = KeyboardState::new(KeyboardParent::Launcher, rows, Vec::new());
        let layout = KeyboardLayout::new(800, 600, None);
        let root = state.root().unwrap();
        super::super::page::sync_rects(state.ui.gui_mut(), root, |id| layout.rect(id));
        let press = |state: &mut KeyboardState, r: RectPx| {
            state.ui.on_pointer_move(r.x + 2, r.y + 2);
            state.ui.on_pointer_down(r.x + 2, r.y + 2);
            state.ui.on_pointer_up(r.x + 2, r.y + 2);
            state.ui.gui_mut().close_popup();
        };
        assert!(!state.capture_focused());
        press(&mut state, layout.capture);
        assert!(state.capture_focused());
        press(&mut state, layout.assign);
        assert!(state.capture_focused(), "a button leaves the focus");
        press(&mut state, layout.category);
        assert!(!state.capture_focused());
        state.select_command(0);
        assert!(state.capture_focused());
        state.ui.drain_events();
        state
            .ui
            .on_input(jimao_gui::InputEvent::Key(jimao_gui::Key::Escape));
        let events = state.ui.drain_events();
        assert!(page_events(state.ui.gui(), events).contains(&PageEvent::Activated(CANCEL)));
    }

    #[test]
    fn trailing_categories_follow_every_command_category() {
        let rows = vec![
            KeyboardCommandRow {
                command_index: 0,
                name: "Stop".into(),
                category: "Control".into(),
                description: "stop".into(),
            },
            KeyboardCommandRow {
                command_index: 1,
                name: "Health".into(),
                category: "Selection".into(),
                description: "health".into(),
            },
        ];

        let state = KeyboardState::new(
            KeyboardParent::Launcher,
            rows,
            vec!["AaaJim".into(), "AaaJim".into()],
        );
        assert_eq!(state.categories, ["Control", "Selection", "AaaJim"]);
        assert_eq!(state.category, 0, "the retail category opens selected");
    }

    #[test]
    fn populated_trailing_category_stays_last_and_keeps_command_identity() {
        let rows = vec![
            KeyboardCommandRow {
                command_index: 7,
                name: "Extension".into(),
                category: "AaaJim".into(),
                description: "extension".into(),
            },
            KeyboardCommandRow {
                command_index: 8,
                name: "Stop".into(),
                category: "Control".into(),
                description: "stop".into(),
            },
        ];
        let mut state = KeyboardState::new(
            KeyboardParent::Launcher,
            rows,
            vec!["AaaJim".into(), "AaaJim".into()],
        );
        assert_eq!(state.categories, ["Control", "AaaJim"]);
        state.select_category(1);
        state.select_command(0);
        assert_eq!(state.selected_command().unwrap().command_index, 7);
    }

    #[test]
    fn sorted_categories_and_commands_keep_identity_and_no_initial_selection() {
        let rows = vec![
            KeyboardCommandRow {
                command_index: 9,
                name: "Stop".into(),
                category: "Control".into(),
                description: "stop".into(),
            },
            KeyboardCommandRow {
                command_index: 5,
                name: "Health".into(),
                category: "Selection".into(),
                description: "health".into(),
            },
            KeyboardCommandRow {
                command_index: 2,
                name: "Alliance".into(),
                category: "Control".into(),
                description: "alliance".into(),
            },
        ];
        let mut state = KeyboardState::new(KeyboardParent::Launcher, rows, Vec::new());
        assert_eq!(state.categories, ["Control", "Selection"]);
        assert!(state.selected_command().is_none());
        state.select_command(0);
        assert_eq!(state.selected_command().unwrap().command_index, 2);
        assert!(state.capture_focused());
        state.captured = 81;
        state.error = Some("Error:CannotMap");
        state.current_owner_visible = true;
        state.select_category(0);
        assert_eq!(state.captured, 81);
        assert_eq!(state.selected(), Some(0));
        assert!(!state.category_open());
        state.reset_categories();
        assert!(state.selected().is_none());
        assert_eq!(state.captured, 81);
        assert!(!state.current_owner_visible);
        state.select_command(1);
        assert_eq!(state.error, Some("Error:CannotMap"));
        assert_eq!(state.captured, 0);
        assert_eq!(state.selected_command().unwrap().command_index, 9);
        state.captured = 81;
        state.current_owner_visible = true;
        state.select_category(1);
        assert_eq!(state.captured, 81);
        assert_eq!(state.error, Some("Error:CannotMap"));
        assert!(!state.current_owner_visible);
        assert!(state.selected_command().is_none());
        assert_eq!(state.rows, [1]);
    }

    #[test]
    fn the_wide_page_centres_its_controls_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = KeyboardLayout::wide(w, h).unwrap();
            let page = KeyboardLayout::responsive(w, h);
            assert!(wide.is_wide() && !page.is_wide(), "{w}x{h}");
            let docked = crate::ui::shell::menu_page::compute_wide_layout(
                &KEYBOARD_PAGE,
                w as u32,
                h as u32,
            )
            .unwrap();
            assert_eq!(wide.back, docked.buttons[0].rect, "{w}x{h}");
            assert_eq!(wide.title, docked.title, "{w}x{h}");
            assert_eq!(wide.footer, docked.status_help, "{w}x{h}");
            let step = wide.scale.factor().ceil() as i32 + 1;
            let panel_x = docked.right_panel.top.x;
            let mut parts = vec![
                (wide.category, page.category),
                (wide.commands, page.commands),
                (wide.group, page.group),
                (wide.description, page.description),
                (wide.capture, page.capture),
                (wide.assign, page.assign),
                (wide.reset, page.reset),
                (wide.current_owner, page.current_owner),
                (wide.current_shortcut, page.current_shortcut),
                (wide.error, page.error),
            ];
            parts.extend((wide.labels.iter().zip(&page.labels)).map(|(a, b)| (a.1, b.1)));
            for (placed, centred) in parts {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                assert!(placed.x + placed.w < panel_x, "{w}x{h}");
            }
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(KeyboardLayout::wide(w, h).is_none(), "{w}x{h}");
        }
    }
}
