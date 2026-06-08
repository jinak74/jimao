pub(crate) mod combo;
pub(crate) mod edit;
pub(crate) mod list;
pub(crate) mod scrollbar;
pub(crate) mod trackbar;

use crate::gui::{Key, UiEvent, UiMs};
use crate::node::{NodeId, Tree};
use crate::shell::geom::ShellScale;

pub(crate) struct Ctx<'a> {
    pub tree: &'a mut Tree,
    pub events: &'a mut Vec<UiEvent>,

    pub scale: ShellScale,

    pub base_scale: ShellScale,
    pub now: UiMs,

    pub double_click: (UiMs, i32, i32),

    pub byte_len: fn(&str) -> usize,

    pub popup: &'a mut Option<NodeId>,

    pub focus: &'a mut Option<NodeId>,
}

#[derive(Debug, Default)]
pub enum WidgetState {
    #[default]
    None,
    List(list::ListState),
    Combo(combo::ComboState),
    Edit(edit::EditState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Capture {
    No,
    Yes,
}

pub(crate) fn is_edit_key(key: Key) -> bool {
    !matches!(key, Key::Tab | Key::BackTab)
}
