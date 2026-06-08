use jimao_gui::{Gui, InputEvent, Key, MouseButton, NodeId, NodeKind, Prop, UiEvent, Value};
use winit::keyboard::KeyCode;

use super::descriptor::DialogResourceId;
use crate::util::time::{Duration, Instant};

pub fn gui_key(code: KeyCode, shift: bool) -> Option<Key> {
    Some(match code {
        KeyCode::Enter | KeyCode::NumpadEnter => Key::Enter,
        KeyCode::Escape => Key::Escape,
        KeyCode::Tab if shift => Key::BackTab,
        KeyCode::Tab => Key::Tab,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::ArrowLeft => Key::Left,
        KeyCode::ArrowRight => Key::Right,
        KeyCode::ArrowUp => Key::Up,
        KeyCode::ArrowDown => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        _ => return None,
    })
}

pub fn per_char(event: InputEvent) -> Vec<InputEvent> {
    match event {
        InputEvent::Text(text) => text.chars().map(|c| InputEvent::Text(c.into())).collect(),
        event => vec![event],
    }
}

pub fn gui_inputs(code: Option<KeyCode>, shift: bool, text: Option<&str>) -> Vec<InputEvent> {
    gui_input(code, shift, text).map_or_else(Vec::new, per_char)
}

pub fn gui_input(code: Option<KeyCode>, shift: bool, text: Option<&str>) -> Option<InputEvent> {
    match (code.and_then(|code| gui_key(code, shift)), text) {
        (Some(key), _) => Some(InputEvent::Key(key)),
        (None, Some(text)) if !text.is_empty() => Some(InputEvent::Text(text.to_owned())),
        _ => None,
    }
}

#[cfg(windows)]
pub fn host_double_click_limits() -> (Duration, i32, i32) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDoubleClickTime() -> u32;
        fn GetSystemMetrics(index: i32) -> i32;
    }

    unsafe {
        (
            Duration::from_millis(u64::from(GetDoubleClickTime())),
            GetSystemMetrics(36),
            GetSystemMetrics(37),
        )
    }
}
#[cfg(not(windows))]
pub fn host_double_click_limits() -> (Duration, i32, i32) {
    (Duration::from_millis(500), 4, 4)
}

struct Instance {
    id: DialogResourceId,
    dialog: jimao_gui::DialogId,

    overlay: bool,
}

pub struct DialogController {
    gui: Gui,
    stack: Vec<Instance>,
    epoch: Instant,

    pending: Vec<UiEvent>,
}

impl Default for DialogController {
    fn default() -> Self {

        let mut gui = Gui::new(16384);
        gui.set_base_scale(crate::ui::shell::geom::RETAIL_SCALE);
        let (time, width, height) = host_double_click_limits();
        gui.set_double_click(time.as_millis() as u64, width, height);
        gui.set_byte_len(|text| crate::util::native_string::acp_encode(text).len());
        Self { gui, stack: Vec::new(), epoch: Instant::now(), pending: Vec::new() }
    }
}

impl std::fmt::Debug for DialogController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.stack.iter().map(|i| i.id)).finish()
    }
}

impl DialogController {
    pub fn push(&mut self, id: DialogResourceId) {
        self.push_kind(id, jimao_gui::DialogKind::Page, false);
    }

    pub fn push_modal(&mut self, id: DialogResourceId) {
        self.push_kind(id, jimao_gui::DialogKind::Modal, false);
    }

    pub fn push_overlay(&mut self, id: DialogResourceId) {
        self.push_kind(id, jimao_gui::DialogKind::Page, true);
    }

    pub fn push_modal_overlay(&mut self, id: DialogResourceId) {
        self.push_kind(id, jimao_gui::DialogKind::Modal, true);
    }

    fn push_kind(&mut self, id: DialogResourceId, kind: jimao_gui::DialogKind, overlay: bool) {
        let root = self.gui.create(NodeKind::Dialog, None).expect("the shell stack stays far below the node budget");
        let dialog = self.gui.push_dialog(root, kind).expect("a fresh Dialog node");
        let at = match overlay {
            true => self.stack.len(),
            false => self.stack.iter().position(|i| i.overlay).unwrap_or(self.stack.len()),
        };
        self.stack.insert(at, Instance { id, dialog, overlay });
        for inst in &self.stack[at + 1..] {
            let _ = self.gui.raise_dialog(inst.dialog);
        }
    }

    pub fn pop(&mut self) -> Option<DialogResourceId> {
        let at = self.stack.iter().rposition(|i| !i.overlay)?;
        Some(self.remove(at))
    }

    pub fn close(&mut self, id: DialogResourceId) {
        if let Some(at) = self.stack.iter().rposition(|i| i.id == id) {
            self.remove(at);
        }
    }

    fn remove(&mut self, at: usize) -> DialogResourceId {
        let inst = self.stack.remove(at);
        let _ = self.gui.pop_dialog(inst.dialog);
        self.pending.clear();
        inst.id
    }

    pub fn gui(&self) -> &Gui {
        &self.gui
    }

    pub fn gui_mut(&mut self) -> &mut Gui {
        &mut self.gui
    }

    pub fn focus_edit(&mut self, node: Option<NodeId>) {
        let now = self.now();
        let _ = self.gui.focus_edit(node, now);
    }

    pub fn caret_visible(&self, node: NodeId) -> bool {
        let from = self.stack.iter().rposition(|i| !i.overlay).unwrap_or(0);
        self.stack[from..].iter().any(|i| self.gui.caret_visible_in(i.dialog, node, self.now()))
    }

    pub fn caret_visible_in(&self, dialog: DialogResourceId, node: NodeId) -> bool {
        self.instance(dialog)
            .is_some_and(|inst| self.gui.caret_visible_in(inst.dialog, node, self.now()))
    }

    pub fn control(&self, dialog: DialogResourceId, id: u16) -> Option<NodeId> {
        self.gui.find_id(self.root_in(dialog)?, i32::from(id))
    }

    pub fn prop(&self, dialog: DialogResourceId, id: u16, prop: Prop) -> Option<&Value> {
        self.gui.get(self.control(dialog, id)?, prop).ok().flatten()
    }

    pub fn flag(&self, dialog: DialogResourceId, id: u16, prop: Prop, default: bool) -> bool {
        match self.prop(dialog, id, prop) {
            Some(Value::Bool(on)) => *on,
            _ => default,
        }
    }

    pub fn set_prop(&mut self, dialog: DialogResourceId, id: u16, prop: Prop, value: Value) {
        if let Some(node) = self.control(dialog, id) {
            let _ = self.gui.set(node, prop, value);
        }
    }

    pub fn text(&self, dialog: DialogResourceId, id: u16) -> String {
        match self.prop(dialog, id, Prop::Text) {
            Some(Value::Text(text)) => text.clone(),
            _ => String::new(),
        }
    }

    pub fn set_text(&mut self, dialog: DialogResourceId, id: u16, text: &str) {
        self.set_prop(dialog, id, Prop::Text, Value::Text(text.to_owned()));
        self.set_prop(dialog, id, Prop::Caret, Value::Int(text.chars().count() as i32));
        self.set_prop(dialog, id, Prop::Top, Value::Int(0));
    }

    pub fn focus_control(&mut self, dialog: DialogResourceId, id: Option<u16>) {
        let now = self.now();
        let node = id.and_then(|id| self.control(dialog, id));
        if let Some(inst) = self.instance(dialog).map(|inst| inst.dialog) {
            let _ = self.gui.focus_edit_in(inst, node, now);
        }
    }

    pub fn focused_control(&self, dialog: DialogResourceId) -> Option<u16> {
        let node = self.gui.focus_in(self.instance(dialog)?.dialog)?;
        self.gui.id_of(node).and_then(|id| u16::try_from(id).ok())
    }

    pub fn drop_pointer_in(&mut self, dialog: DialogResourceId) {
        if let Some(inst) = self.instance(dialog).map(|inst| inst.dialog) {
            self.gui.drop_pointer_in(inst);
        }
    }

    pub fn root_in(&self, id: DialogResourceId) -> Option<NodeId> {
        self.gui.dialog_root(self.instance(id)?.dialog)
    }

    pub fn set_scale(&mut self, scale: crate::ui::shell::geom::ShellScale) {
        if let Some(inst) = self.base() {
            self.gui.set_dialog_scale(inst.dialog, scale);
        }
    }

    pub fn set_scale_in(&mut self, id: DialogResourceId, scale: crate::ui::shell::geom::ShellScale) {
        if let Some(inst) = self.instance(id) {
            self.gui.set_dialog_scale(inst.dialog, scale);
        }
    }

    pub fn drain_events(&mut self) -> Vec<UiEvent> {
        std::mem::take(&mut self.pending)
    }

    pub fn discard_cancelled(&mut self) {
        self.pending.retain(|event| !matches!(event, UiEvent::Cancelled { .. }));
    }

    pub fn on_input(&mut self, event: InputEvent) -> bool {
        if self.stack.is_empty() {
            return false;
        }
        let down = matches!(event, InputEvent::PointerDown { .. });
        let consumed = self.gui.input(event, self.now()).consumed;
        self.collect();
        if down {
            self.note_edit_press();
        }
        consumed
    }

    pub fn chrome_input(&mut self, event: InputEvent) -> Option<(jimao_gui::InputResult, Vec<UiEvent>)> {
        if !self.stack.is_empty() || self.gui.chrome().is_none() {
            return None;
        }
        let result = self.gui.input(event, self.now());
        Some((result, self.gui.drain_events()))
    }

    fn note_edit_press(&self) {
        #[cfg(target_os = "android")]
        if self.gui.pressed_edit()
            && let Some(dialog) = self.top_id()
        {
            crate::util::android_ime::arm(dialog.0);
            crate::util::android_ime::request_show();
        }
    }

    pub fn poll(&mut self) -> Option<Instant> {
        let next = self.gui.poll(self.now());
        self.collect();
        next.map(|ms| self.epoch + Duration::from_millis(ms))
    }

    pub fn poll_then(&mut self, redraw: impl FnOnce()) -> Option<Instant> {
        let next = self.poll();
        if !self.drain_events().is_empty() {
            redraw();
        }
        next
    }

    fn collect(&mut self) {
        jimao_gui::append_events(&mut self.pending, self.gui.drain_events());
    }

    pub fn close_all(&mut self) {
        while let Some(inst) = self.stack.pop() {
            let _ = self.gui.pop_dialog(inst.dialog);
        }
        self.pending.clear();
        let _ = self.gui.drain_events();
        if let Some(chrome) = self.gui.chrome() {
            self.gui.drop_pointer_in(chrome);
        }
    }

    pub fn reset_to(&mut self, id: DialogResourceId) {
        while self.pop().is_some() {}
        self.pending.clear();
        self.push(id);
    }

    pub fn ensure_active(&mut self, id: DialogResourceId) {
        if self.top_id() != Some(id) {
            self.reset_to(id);
        }
    }

    pub fn top_id(&self) -> Option<DialogResourceId> {
        self.base().map(|i| i.id)
    }

    pub fn overlay_id(&self) -> Option<DialogResourceId> {
        self.stack.iter().rev().find(|i| i.overlay).map(|i| i.id)
    }

    fn base(&self) -> Option<&Instance> {
        self.stack.iter().rev().find(|i| !i.overlay)
    }

    pub fn pressed_node_in(&self, id: DialogResourceId) -> Option<NodeId> {
        self.gui.pressed_in(self.instance(id)?.dialog)
    }

    pub fn hovered_node_in(&self, id: DialogResourceId) -> Option<NodeId> {
        self.gui.hovered_in(self.instance(id)?.dialog)
    }

    fn instance(&self, id: DialogResourceId) -> Option<&Instance> {
        self.stack.iter().rev().find(|i| i.id == id)
    }

    pub fn restart_instance(&mut self, id: DialogResourceId) {
        for inst in self.stack.iter().filter(|i| i.id == id) {
            self.gui.reset_pointer(inst.dialog);
        }
    }

    pub fn on_pointer_down(&mut self, x: i32, y: i32) {
        self.pointer(InputEvent::PointerDown { x, y, button: MouseButton::Left });
    }

    pub fn on_pointer_up(&mut self, x: i32, y: i32) {
        self.pointer(InputEvent::PointerUp { x, y, button: MouseButton::Left });
    }

    pub fn on_pointer_move(&mut self, x: i32, y: i32) {
        self.pointer(InputEvent::PointerMove { x, y });
    }

    fn pointer(&mut self, event: InputEvent) {
        if self.base().is_some() {
            let down = matches!(event, InputEvent::PointerDown { .. });
            self.gui.input(event, self.now());
            self.collect();
            if down {
                self.note_edit_press();
            }
        }
    }

    pub fn now(&self) -> u64 {
        Instant::now().saturating_duration_since(self.epoch).as_millis() as u64
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    const A: DialogResourceId = DialogResourceId(0x00E2);
    const B: DialogResourceId = DialogResourceId(0x0100);

    #[test]
    fn keys_reach_the_top_dialogs_cancel_button_through_the_one_adapter() {
        let mut c = DialogController::default();
        c.ensure_active(A);
        let back = c.gui.create(NodeKind::Button, c.root_in(A)).unwrap();
        c.gui.set(back, Prop::Cancel, Value::Bool(true)).unwrap();
        c.push(B);
        let escape = gui_input(Some(KeyCode::Escape), false, Some("\u{1b}")).unwrap();
        assert!(!c.on_input(escape.clone()), "the box over it has no Cancel");
        c.pop();
        assert!(c.on_input(escape));
        assert_eq!(c.drain_events(), [UiEvent::Activated { node: back }]);
        assert_eq!(gui_key(KeyCode::Tab, true), Some(Key::BackTab));
        assert_eq!(gui_input(Some(KeyCode::KeyA), false, Some("a")), Some(InputEvent::Text("a".into())));
    }

    #[test]
    fn an_overlay_stays_on_top_with_its_widgets_through_resets() {
        let page = DialogResourceId(0x00CF);
        let mut c = DialogController::default();
        c.ensure_active(A);
        c.push_overlay(page);
        let edit = c.gui.create(NodeKind::Edit, c.root_in(page)).unwrap();
        c.ensure_active(B);
        c.push(A);

        assert_eq!((c.top_id(), c.overlay_id()), (Some(A), Some(page)));
        assert_eq!(c.gui.top_dialog(), c.instance(page).map(|i| i.dialog));
        assert_eq!(c.pop(), Some(A));
        assert!(c.gui.tree().kind(edit).is_ok(), "the overlay kept its widgets");
        c.close(page);
        assert_eq!((c.top_id(), c.root_in(page)), (Some(B), None));
    }

    #[test]
    fn resets_keep_the_chrome_layer() {
        let mut c = DialogController::default();
        let root = c.gui.create(NodeKind::Dialog, None).unwrap();
        let chrome = c.gui.push_chrome(root, 1024 * 768).unwrap();
        let button = c.gui.create(NodeKind::Button, Some(root)).unwrap();
        c.ensure_active(A);
        c.push_overlay(B);
        c.close_all();
        assert_eq!((c.top_id(), c.overlay_id()), (None, None));
        assert_eq!(c.gui.chrome(), Some(chrome));
        assert!(c.gui.tree().kind(button).is_ok());
        c.reset_to(A);
        c.ensure_active(B);
        assert_eq!(c.gui.chrome(), Some(chrome));
        assert!(c.gui.tree().kind(button).is_ok());
    }

    #[test]
    fn push_over_base_pops_back_to_it() {
        let modal = DialogResourceId(0x0120);
        let mut c = DialogController::default();
        c.ensure_active(A);
        c.push(modal);
        assert_eq!(c.top_id(), Some(modal));
        assert_eq!(c.pop(), Some(modal));
        assert_eq!(c.top_id(), Some(A), "LIFO pop restores the shell beneath");
    }

    #[test]
    fn ensure_active_resets_only_on_dialog_change() {
        let mut c = DialogController::default();
        c.ensure_active(A);
        let button = c.gui.create(NodeKind::Button, c.root_in(A)).unwrap();
        let _ = c.gui.set(button, Prop::Rect, Value::Rect(jimao_gui::Rect::new(0, 0, 10, 10)));
        c.on_pointer_down(5, 5);
        assert_eq!(c.pressed_node_in(A), Some(button));
        c.ensure_active(A);
        assert_eq!(c.pressed_node_in(A), Some(button), "the press survives the gesture");
        c.ensure_active(B);
        assert_eq!(c.pressed_node_in(B), None);
    }
}
