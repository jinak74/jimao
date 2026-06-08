use super::descriptor::DialogResourceId;
use super::geom::{self, RectPx, ScaledRects};
use super::layout::RectTable;

pub mod control {
    pub const OK: u16 = 0x05AE;

    pub const CANCEL: u16 = 0x0002;

    pub const IDOK: u16 = 0x0001;
    pub const THIRD: u16 = 0x05AF;
}

pub const MESSAGE_BOX_W: i32 = 451;
pub const MESSAGE_BOX_H: i32 = 326;

pub const WAIT_TEMPLATE: &str = "0xC4";

pub const FOOTER_TEMPLATE: &str = "0x121.Footer";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxButton {
    pub id: u16,
    pub caption: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellBox {
    pub dialog: DialogResourceId,
    pub body: String,
    pub buttons: Vec<BoxButton>,

    pub template: Option<&'static str>,

    pub on_screen: bool,

    pub footer: Option<Footer>,
    pub edit: Option<BoxEdit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoxEdit {
    pub id: u16,
    max_len: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footer {

    pub list: bool,

    pub raised: &'static [(u16, u16)],
}

impl Footer {
    const INSET: i32 = 24;

    fn is_raised(&self, id: u16) -> bool {
        self.raised.iter().any(|&(raised, _)| raised == id)
    }

    fn arrange(&self, base: BoxParts, ids: &[u16]) -> BoxParts {
        const INSET: i32 = Footer::INSET;
        let scale = base.scale;
        let mut body = scale.derive_rect(base.dialog, |dialog| {
            RectPx::new(
                dialog.x + INSET,
                dialog.y + INSET,
                dialog.w - 2 * INSET,
                dialog.h - 3 * INSET,
            )
        });
        if self.list {
            body = scale.derive_rect(body, |rect| RectPx::new(rect.x, rect.y, rect.w, 66));
        }
        let button = scale.base_rect(base.button(0));
        let place = |slot: i32| {
            scale.derive_rect(base.dialog, |dialog| {
                let x = match slot {
                    0 => INSET,
                    1 => (dialog.w - button.w) / 2,
                    _ => dialog.w - INSET - button.w,
                };
                RectPx::new(
                    dialog.x + x,
                    dialog.y + dialog.h - INSET - button.h,
                    button.w,
                    button.h,
                )
            })
        };
        let cancel = base.rect_of(control::CANCEL).is_some();
        let mut buttons: RectTable = base
            .buttons
            .iter()
            .map(|(id, rect)| match id {
                control::OK => (id, place(if cancel { 0 } else { 2 })),
                control::THIRD => (id, place(1)),
                control::CANCEL => (id, place(2)),
                _ => (id, rect),
            })
            .collect();
        for &(id, under) in self.raised {
            if let (true, Some(rect)) = (ids.contains(&id), buttons.get(under)) {
                let above = scale.derive_rect(rect, |rect| {
                    RectPx::new(rect.x, rect.y - rect.h - 6, rect.w, rect.h)
                });
                buttons.insert(id, above);
            }
        }
        BoxParts {
            body,
            buttons,
            ..base
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoxParts {
    pub dialog: RectPx,
    pub body: RectPx,
    pub centred: bool,
    pub buttons: RectTable,
    pub scale: geom::ShellScale,
}

jimao_gui::scaled_rects!(BoxParts { [scale] dialog, body, buttons; keep: centred });

impl BoxParts {
    pub fn rect_of(&self, id: u16) -> Option<RectPx> {
        self.buttons.get(id)
    }

    pub fn button(&self, index: usize) -> RectPx {
        self.buttons
            .iter()
            .nth(index)
            .map_or_else(RectPx::default, |(_, rect)| rect)
    }

    pub fn progress_track(&self) -> RectPx {
        RectPx::new(self.body.x, self.body.y + self.body.h + 6, self.body.w, 10)
    }
}

fn parts_in(template: &str, area: RectPx) -> BoxParts {
    let dialog = centered_modal_dialog_in(area, MESSAGE_BOX_W, MESSAGE_BOX_H);
    let rects = super::layout_data::in_box(template, dialog);
    let mut rects = rects.iter();
    BoxParts {
        dialog,
        body: rects.next().map_or(dialog, |(_, rect)| rect),
        centred: template == WAIT_TEMPLATE,
        buttons: rects.collect(),
        scale: geom::RETAIL_SCALE,
    }
}

pub fn template_on(template: &str, width: i32, height: i32, scale: geom::ShellScale) -> BoxParts {
    geom::layout_on(scale, width, height, |w, h| {
        parts_in(template, menu_area(w, h))
    })
}

fn count_rule(buttons: usize) -> &'static str {
    ["0xCE", "0x120", "0x121"][buttons.clamp(1, 3) - 1]
}

pub fn message_box_parts(buttons: usize, area: RectPx) -> BoxParts {
    parts_in(count_rule(buttons), area)
}

pub fn menu_message_box(buttons: usize, width: i32, height: i32) -> BoxParts {
    message_box_parts(buttons, menu_area(width, height))
}

pub fn body_node(gui: &jimao_gui::Gui, root: jimao_gui::NodeId) -> Option<jimao_gui::NodeId> {
    let children = gui.tree().children(root).ok()?;
    children.iter().copied().find(|node| {
        gui.tree().kind(*node) == Ok(jimao_gui::NodeKind::Text) && gui.id_of(*node).is_none()
    })
}

pub fn hide_body(gui: &mut jimao_gui::Gui, root: jimao_gui::NodeId) {
    use jimao_gui::{Prop, Value};
    if let Some(body) = body_node(gui, root) {
        super::page::set_if_changed(gui, body, Prop::Visible, Value::Bool(false));
    }
}

impl ShellBox {
    pub fn new(dialog: DialogResourceId, body: impl Into<String>) -> Self {
        Self {
            dialog,
            body: body.into(),
            buttons: Vec::new(),
            template: None,
            on_screen: false,
            footer: None,
            edit: None,
        }
    }

    pub fn message(body: String, ok: String, cancel: String, third: String) -> Self {
        let count = if !third.is_empty() {
            3
        } else {
            1 + usize::from(!cancel.is_empty())
        };
        let ids = [control::OK, control::CANCEL, control::THIRD];
        let dialog = DialogResourceId([0xCE, 0x120, 0x121][count - 1]);
        let captions = [ok, cancel, third].into_iter().take(count);
        ids.into_iter()
            .zip(captions)
            .fold(Self::new(dialog, body), |b, (id, caption)| {
                b.button(id, caption)
            })
    }

    pub fn notice(body: String, ok: String) -> Self {
        Self::message(body, ok, String::new(), String::new())
    }

    pub fn button(mut self, id: u16, caption: impl Into<String>) -> Self {
        self.buttons.push(BoxButton {
            id,
            caption: caption.into(),
            enabled: true,
        });
        self
    }

    pub fn disabled(mut self, id: u16, disabled: bool) -> Self {
        if let Some(button) = self.buttons.iter_mut().find(|b| b.id == id) {
            button.enabled = !disabled;
        }
        self
    }

    pub fn template(mut self, template: &'static str) -> Self {
        self.template = Some(template);
        self
    }

    pub fn on_screen(mut self) -> Self {
        self.on_screen = true;
        self
    }

    pub fn footer(mut self, footer: Footer) -> Self {
        self.footer = Some(footer);
        self
    }

    pub fn with_edit(mut self, id: u16, max_len: i32) -> Self {
        self.edit = Some(BoxEdit { id, max_len });
        self
    }

    pub fn answer(&self, id: u16) -> Option<usize> {
        if id == control::IDOK {
            return Some(1);
        }
        self.buttons.iter().position(|b| b.id == id)
    }

    pub fn set_caption(&mut self, id: u16, caption: String) {
        if let Some(button) = self.buttons.iter_mut().find(|b| b.id == id) {
            button.caption = caption;
        }
    }

    pub fn parts(&self, width: i32, height: i32, scale: geom::ShellScale) -> BoxParts {

        let counted: Vec<u16> = self
            .buttons
            .iter()
            .map(|b| b.id)
            .filter(|id| !self.footer.is_some_and(|footer| footer.is_raised(*id)))
            .collect();
        let template = self.template.unwrap_or(count_rule(counted.len()));
        let mut parts = match self.on_screen {
            true => parts_in(template, RectPx::new(0, 0, width, height)),
            false => template_on(template, width, height, scale),
        };

        let rects: Vec<RectPx> = parts.buttons.iter().map(|(_, rect)| rect).collect();
        parts.buttons = counted.iter().copied().zip(rects).collect();
        if let Some(footer) = self.footer {
            let ids: Vec<u16> = self.buttons.iter().map(|b| b.id).collect();
            parts = footer.arrange(parts, &ids);
        }
        if let Some(edit) = self.edit {
            let factor = parts.scale.factor();
            let inset = (24.0 * factor).round() as i32;
            let gap = (8.0 * factor).round() as i32;
            let first_button_y = parts
                .buttons
                .iter()
                .map(|(_, button)| button.y)
                .min()
                .unwrap_or(parts.dialog.y + parts.dialog.h);
            let rect = RectPx::new(
                parts.dialog.x + inset,
                first_button_y - inset - gap,
                parts.dialog.w - 2 * inset,
                inset,
            );
            parts.body.h = (rect.y - gap - parts.body.y).max(0);
            parts.buttons.insert(edit.id, rect);
        }
        parts
    }

    pub fn nodes(&self) -> jimao_gui::NodeSpec {
        use jimao_gui::{NodeKind, NodeSpec, Prop, Value};
        let body = NodeSpec::new(NodeKind::Text);
        let button = |b: &BoxButton| NodeSpec::new(NodeKind::Button).id(i32::from(b.id));
        let keys = NodeSpec::new(NodeKind::Button)
            .id(i32::from(control::IDOK))
            .with(Prop::Default, Value::Bool(true))
            .with(Prop::Cancel, Value::Bool(true));
        NodeSpec::new(NodeKind::Dialog)
            .child(body)
            .children(self.buttons.iter().map(button))
            .children(self.edit.iter().map(|edit| {
                NodeSpec::new(NodeKind::Edit)
                    .id(i32::from(edit.id))
                    .with(Prop::MaxLen, Value::Int(edit.max_len))
            }))
            .child(keys)
    }

    pub fn sync(&self, gui: &mut jimao_gui::Gui, root: jimao_gui::NodeId, parts: &BoxParts) {
        use super::page::{set_if_changed, set_node_text};
        use jimao_gui::{NodeKind, Prop, Value};
        let body = body_node(gui, root).or_else(|| gui.create(NodeKind::Text, Some(root)).ok());
        if let Some(body) = body {
            let align = [geom::ShellAlign::NONE, geom::ShellAlign::H_CENTER];
            let align = Value::Int(i32::from(align[usize::from(parts.centred)].0));
            set_node_text(gui, body, Prop::Text, &self.body);
            set_if_changed(gui, body, Prop::Align, align);
            set_if_changed(gui, body, Prop::Rect, Value::Rect(parts.body));
            set_if_changed(gui, body, Prop::Visible, Value::Bool(true));
        }

        if let Some(edit) = self.edit
            && let Some(node) = gui.find_id(root, i32::from(edit.id))
            && let Some(rect) = parts.rect_of(edit.id)
        {
            set_if_changed(gui, node, Prop::Rect, Value::Rect(rect));
        }

        let mut synced = 0u64;
        let count = gui.tree().children(root).map_or(0, <[jimao_gui::NodeId]>::len);
        for index in 0..count {
            let child = gui.tree().children(root).ok().and_then(|c| c.get(index).copied());
            let Some(node) = child else { break };
            let id = gui.id_of(node).and_then(|id| u16::try_from(id).ok());
            let Some(at) = id.and_then(|id| self.buttons.iter().position(|b| b.id == id)) else {
                continue;
            };
            let Some(bit) = 1u64.checked_shl(at as u32).filter(|bit| synced & bit == 0) else {
                continue;
            };
            synced |= bit;
            let button = &self.buttons[at];
            let rect = parts.rect_of(button.id);
            set_node_text(gui, node, Prop::Text, &button.caption);
            set_if_changed(gui, node, Prop::Enabled, Value::Bool(button.enabled));
            set_if_changed(gui, node, Prop::Rect, Value::Rect(rect.unwrap_or_default()));
            set_if_changed(gui, node, Prop::Visible, Value::Bool(rect.is_some()));
        }
    }

    pub fn enabled(&self) -> Vec<(u16, bool)> {
        self.buttons.iter().map(|b| (b.id, b.enabled)).collect()
    }
}

pub(crate) fn game_options_form_row(dialog: RectPx, index: usize) -> (RectPx, RectPx) {
    let y = dialog.y + 30 + 30 * index as i32;
    (
        RectPx::new(dialog.x + 24, y + 2, 185, 17),
        RectPx::new(dialog.x + 215, y, 129, 21),
    )
}

pub fn menu_area(screen_w: i32, screen_h: i32) -> RectPx {
    let content = |w, h| RectPx::new(0, 0, w - geom::RIGHT_PANEL_WIDTH, h - geom::LOWER_STRIP_H);
    let scale = geom::shell_scale_for_window(screen_w, screen_h);
    if scale.is_unscaled() {
        content(screen_w, screen_h)
    } else {
        scale.scale_rect(content(geom::SHELL_BASE_W, geom::SHELL_BASE_H))
    }
}

pub fn menu_box(screen_w: i32, screen_h: i32) -> RectPx {
    centered_modal_dialog_in(menu_area(screen_w, screen_h), MESSAGE_BOX_W, MESSAGE_BOX_H)
}

fn centered_modal_dialog_in(area: RectPx, w: i32, h: i32) -> RectPx {
    RectPx::new(
        area.x + (((area.w - w) + 1) / 2).max(0),
        area.y + (((area.h - h) + 1) / 2).max(0),
        w,
        h,
    )
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn count_rule_picks_the_template_and_answers_by_button() {
        let s = |t: &str| t.to_owned();
        let notice = ShellBox::message(s("b"), s("OK"), s(""), s(""));
        assert_eq!(
            (notice.dialog, notice.buttons.len()),
            (DialogResourceId(0xCE), 1)
        );
        let quit = ShellBox::message(s("b"), s("OK"), s("Cancel"), s(""));
        assert_eq!(
            (quit.dialog, quit.answer(control::CANCEL)),
            (DialogResourceId(0x120), Some(1))
        );
        let three = ShellBox::message(s("b"), s("OK"), s(""), s("Maybe"));
        assert_eq!(
            (three.dialog, three.answer(control::THIRD)),
            (DialogResourceId(0x121), Some(2))
        );

        let parts = quit.parts(800, 600, geom::RETAIL_SCALE);
        assert_eq!(
            parts.dialog,
            RectPx::new(91, 121, MESSAGE_BOX_W, MESSAGE_BOX_H)
        );
        let child = |x, y, w, h| geom::child_window(x, y, w, h).translate(91, 121);
        assert_eq!(parts.body, child(40, 40, 220, 50));
        assert_eq!(parts.button(0), child(207, 155, 83, 15));
        assert_eq!(
            parts.rect_of(control::CANCEL),
            Some(child(207, 175, 83, 15))
        );
    }

    #[test]
    fn esc_menu_actions_share_a_balanced_footer() {
        let menu = ShellBox::message("".into(), "O".into(), "C".into(), "E".into())
            .template(FOOTER_TEMPLATE);
        for (w, h) in [(640, 480), (1024, 800)] {
            let scale = geom::shell_scale_for_window(w, h);
            let parts = menu.parts(w, h, scale);
            let panel = scale.base_rect(parts.dialog);
            let [options, cancel, exit] = [0, 1, 2].map(|i| scale.base_rect(parts.button(i)));
            let native = message_box_parts(3, panel).button(0);
            for button in [options, exit, cancel] {
                assert_eq!(
                    (button.y, button.w, button.h),
                    (options.y, native.w, native.h)
                );
            }
            let left_gap = exit.x - (options.x + options.w);
            let right_gap = cancel.x - (exit.x + exit.w);
            assert!(left_gap > 0 && (left_gap - right_gap).abs() <= 1);
            let inset = options.x - panel.x;
            assert!(inset > 0);
            assert_eq!(panel.x + panel.w - (cancel.x + cancel.w), inset);
            assert_eq!(panel.y + panel.h - (options.y + options.h), inset);
        }
    }

    #[test]
    fn menu_boxes_centre_on_the_page_left_of_the_button_column() {

        assert_eq!(menu_box(800, 600), RectPx::new(91, 121, 451, 326));
        assert_eq!(menu_box(640, 480), RectPx::new(11, 61, 451, 326));

        assert_eq!(menu_box(1600, 1200), RectPx::new(407, 405, 451, 326));
        let scale = geom::shell_scale(1600, 1200);
        let notice = ShellBox::notice("b".into(), "OK".into());
        assert_eq!(
            notice.parts(1600, 1200, scale).dialog,
            scale.scale_rect(menu_box(800, 600))
        );

        let frame = |w, h| message_box_parts(2, RectPx::new(0, 0, w, h)).dialog;
        assert_eq!(frame(800, 600), RectPx::new(175, 137, 451, 326));
        assert_eq!(frame(320, 240), RectPx::new(0, 0, 451, 326));
    }

    fn local(rect: RectPx, dialog: RectPx) -> RectPx {
        rect.translate(-dialog.x, -dialog.y)
    }

    #[test]
    fn jol_wait_box_matches_the_template_arithmetic_at_800x600() {

        let wait = ShellBox::new(DialogResourceId(0xC4), "")
            .button(0x58D, "D")
            .button(0x58E, "C")
            .template(WAIT_TEMPLATE)
            .parts(800, 600, geom::RETAIL_SCALE);
        assert_eq!(wait.dialog, RectPx::new(91, 121, 451, 326));
        assert_eq!(wait.button(0), RectPx::new(255, 292, 126, 25));
        assert_eq!(wait.body, RectPx::new(168, 144, 297, 89));
        assert_eq!(wait.button(1), RectPx::new(255, 332, 126, 25));
        assert!(wait.centred);
    }
}
