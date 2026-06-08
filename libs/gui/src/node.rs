use std::collections::BTreeMap;
use std::ops::ControlFlow;

use crate::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId {
    idx: u32,
    generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NotFound,
    Stale,
    WrongKind,
    Limit,

    Denied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Panel,
    Dialog,
    Text,
    Button,
    Checkbox,
    Combo,
    List,
    Trackbar,
    Edit,

    ScrollBar,

    Image,

    Bar,

    External,
}

impl NodeKind {
    pub fn is_container(self) -> bool {
        matches!(self, NodeKind::Panel | NodeKind::Dialog)
    }

    pub fn is_focusable(self) -> bool {
        matches!(
            self,
            NodeKind::Button
                | NodeKind::Checkbox
                | NodeKind::Combo
                | NodeKind::List
                | NodeKind::Trackbar
                | NodeKind::Edit
                | NodeKind::ScrollBar
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prop {

    Name,

    Fill,

    Art,

    Clip,
    Background,

    Id,
    Visible,
    Enabled,
    Text,
    Label,
    Tooltip,
    Rect,
    Toggled,
    Checked,
    Selected,
    Pos,
    Min,
    Max,
    Step,

    Items,

    RowCount,

    Top,

    Open,

    VisibleRows,

    MaxLen,
    Password,

    ByteOnly,

    MaxBytes,

    SelectOnFocus,

    AllSelected,

    Rejected,

    Allowed,

    Caret,

    Align,

    ShowValue,

    OpenAnywhere,

    PopupBottom,

    HitRect,
    Color,

    Swatches,

    PopupWiden,

    PopupFlipBelow,

    PopupRect,

    RowHeight,

    ScaleScreen,

    PressThrough,

    PopupHidden,

    DisabledColor,

    TextInset,

    NoSelectionFill,

    MultiSelect,

    Draggable,

    DragThreshold,

    DropTarget,

    SelectedRows,

    Default,

    Cancel,

    TabStop,

    KeepsBlink,

    FocusOnPress,

    ReleaseActivates,

    RehoverOnRelease,

    WheelStep,

    WheelPicks,

    FocusTarget,

    BlurOnPress,

    Multiline,

    Buttons,

    PressActivates,

    Passthrough,

    ToggleOnRelease,

    Opaque,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i32),
    Text(String),
    Rect(Rect),
    Rgba(Rgba),
    Items(Vec<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ValueType {
    Bool,
    Int,
    Text,
    Rect,
    Rgba,
    Items,
}

impl Prop {
    fn value_type(self) -> ValueType {
        match self {
            Prop::Visible
            | Prop::Enabled
            | Prop::Toggled
            | Prop::Checked
            | Prop::Open
            | Prop::ShowValue
            | Prop::OpenAnywhere
            | Prop::Password
            | Prop::PressThrough
            | Prop::PopupHidden
            | Prop::NoSelectionFill
            | Prop::MultiSelect
            | Prop::Draggable
            | Prop::DropTarget
            | Prop::Default
            | Prop::Cancel
            | Prop::TabStop
            | Prop::KeepsBlink
            | Prop::FocusOnPress
            | Prop::ReleaseActivates
            | Prop::RehoverOnRelease
            | Prop::BlurOnPress
            | Prop::Multiline
            | Prop::PressActivates
            | Prop::Passthrough
            | Prop::Opaque
            | Prop::WheelPicks
            | Prop::SelectOnFocus
            | Prop::AllSelected
            | Prop::Clip
            | Prop::ByteOnly => ValueType::Bool,
            Prop::Items | Prop::Swatches | Prop::SelectedRows => ValueType::Items,
            Prop::Text
            | Prop::Label
            | Prop::Tooltip
            | Prop::Name
            | Prop::Art
            | Prop::Rejected
            | Prop::Allowed => {
                ValueType::Text
            }
            Prop::Rect | Prop::HitRect | Prop::PopupRect | Prop::ScaleScreen | Prop::TextInset => ValueType::Rect,
            Prop::Color | Prop::DisabledColor | Prop::Background => ValueType::Rgba,
            Prop::Id
            | Prop::Selected
            | Prop::Pos
            | Prop::Min
            | Prop::Max
            | Prop::Step
            | Prop::RowCount
            | Prop::Top
            | Prop::VisibleRows
            | Prop::DragThreshold
            | Prop::MaxLen
            | Prop::MaxBytes
            | Prop::Caret
            | Prop::Align
            | Prop::PopupBottom
            | Prop::PopupWiden
            | Prop::PopupFlipBelow
            | Prop::RowHeight
            | Prop::FocusTarget
            | Prop::Fill
            | Prop::Buttons
            | Prop::ToggleOnRelease
            | Prop::WheelStep => ValueType::Int,
        }
    }

    fn allowed_on(self, kind: NodeKind) -> bool {
        match self {
            Prop::Toggled
            | Prop::Default
            | Prop::Cancel
            | Prop::ReleaseActivates
            | Prop::Buttons
            | Prop::PressActivates
            | Prop::Passthrough
            | Prop::Opaque
            | Prop::ToggleOnRelease => kind == NodeKind::Button,
            Prop::TabStop => kind.is_focusable(),
            Prop::KeepsBlink | Prop::BlurOnPress | Prop::Multiline => kind == NodeKind::Edit,
            Prop::FocusOnPress => !kind.is_container() && kind != NodeKind::Edit,
            Prop::Checked => kind == NodeKind::Checkbox,
            Prop::OpenAnywhere
            | Prop::PopupBottom
            | Prop::Swatches
            | Prop::PopupWiden
            | Prop::PopupFlipBelow
            | Prop::PopupRect
            | Prop::WheelPicks => kind == NodeKind::Combo,
            Prop::NoSelectionFill | Prop::WheelStep | Prop::MultiSelect | Prop::SelectedRows => {
                kind == NodeKind::List
            }
            Prop::RowHeight => matches!(kind, NodeKind::List | NodeKind::Combo),
            Prop::ScaleScreen => kind == NodeKind::Trackbar,
            Prop::Min | Prop::Step => kind == NodeKind::Trackbar,
            Prop::Max => matches!(kind, NodeKind::Trackbar | NodeKind::ScrollBar),
            Prop::Fill => kind == NodeKind::Bar,
            Prop::Clip => kind.is_container(),
            _ => true,
        }
    }
}

impl Value {
    fn value_type(&self) -> ValueType {
        match self {
            Value::Bool(_) => ValueType::Bool,
            Value::Int(_) => ValueType::Int,
            Value::Text(_) => ValueType::Text,
            Value::Rect(_) => ValueType::Rect,
            Value::Rgba(_) => ValueType::Rgba,
            Value::Items(_) => ValueType::Items,
        }
    }
}

pub(crate) struct Node {
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub props: BTreeMap<Prop, Value>,

    pub state: crate::widget::WidgetState,
}

impl Node {
    pub fn bool_prop(&self, prop: Prop, default: bool) -> bool {
        match self.props.get(&prop) {
            Some(Value::Bool(b)) => *b,
            _ => default,
        }
    }

    pub fn int_prop(&self, prop: Prop, default: i32) -> i32 {
        match self.props.get(&prop) {
            Some(Value::Int(v)) => *v,
            _ => default,
        }
    }

    pub fn row_count(&self) -> usize {
        match self.props.get(&Prop::Items) {
            Some(Value::Items(items)) => items.len(),
            _ => self.int_prop(Prop::RowCount, 0).max(0) as usize,
        }
    }

    pub fn selected(&self) -> Option<usize> {
        usize::try_from(self.int_prop(Prop::Selected, -1)).ok()
    }

    pub fn text_prop(&self, prop: Prop) -> Option<&str> {
        match self.props.get(&prop) {
            Some(Value::Text(s)) => Some(s),
            _ => None,
        }
    }

    pub fn rect(&self) -> Rect {
        match self.props.get(&Prop::Rect) {
            Some(Value::Rect(r)) => *r,
            _ => Rect::default(),
        }
    }
}

struct Slot {
    generation: u32,
    node: Option<Node>,
}

pub struct Tree {
    slots: Vec<Slot>,
    free: Vec<u32>,
    live: usize,
    max_nodes: usize,
}

impl Tree {
    pub fn new(max_nodes: usize) -> Self {
        Tree { slots: Vec::new(), free: Vec::new(), live: 0, max_nodes }
    }

    pub(crate) fn max_nodes(&self) -> usize {
        self.max_nodes
    }

    pub fn live_count(&self) -> usize {
        self.live
    }

    pub fn create(&mut self, kind: NodeKind, parent: Option<NodeId>) -> Result<NodeId, Refused> {
        if let Some(p) = parent {
            if !self.node(p)?.kind.is_container() {
                return Err(Refused::WrongKind);
            }
        }
        if self.live >= self.max_nodes {
            return Err(Refused::Limit);
        }
        let node = Node { kind, parent, children: Vec::new(), props: BTreeMap::new(), state: Default::default() };
        let id = match self.free.pop() {
            Some(idx) => {
                let slot = &mut self.slots[idx as usize];
                slot.node = Some(node);
                NodeId { idx, generation: slot.generation }
            }
            None => {
                let idx = self.slots.len() as u32;
                self.slots.push(Slot { generation: 0, node: Some(node) });
                NodeId { idx, generation: 0 }
            }
        };
        self.live += 1;
        if let Some(p) = parent {
            self.node_mut(p).expect("checked above").children.push(id);
        }
        Ok(id)
    }

    pub fn remove(&mut self, id: NodeId) -> Result<(), Refused> {
        if let Some(p) = self.node(id)?.parent {
            self.node_mut(p)?.children.retain(|c| *c != id);
        }
        self.remove_subtree(id);
        Ok(())
    }

    pub(crate) fn remove_all(&mut self, ids: &[NodeId]) {
        let mut parents = Vec::new();
        for &id in ids {
            let Ok(node) = self.node(id) else { continue };
            parents.extend(node.parent);
            self.remove_subtree(id);
        }
        parents.sort_unstable();
        parents.dedup();
        for parent in parents {
            let Ok(node) = self.node_mut(parent) else {
                continue;
            };
            let mut children = std::mem::take(&mut node.children);
            children.retain(|child| self.node(*child).is_ok());
            if let Ok(node) = self.node_mut(parent) {
                node.children = children;
            }
        }
    }

    fn remove_subtree(&mut self, id: NodeId) {
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            let slot = &mut self.slots[id.idx as usize];
            let Some(node) = slot.node.take() else { continue };

            if let Some(next) = slot.generation.checked_add(1) {
                slot.generation = next;
                self.free.push(id.idx);
            }
            self.live -= 1;
            pending.extend(node.children.into_iter().rev());
        }
    }

    pub fn set(&mut self, id: NodeId, prop: Prop, value: Value) -> Result<(), Refused> {
        let node = self.node_mut(id)?;
        if prop.value_type() != value.value_type() || !prop.allowed_on(node.kind) {
            return Err(Refused::WrongKind);
        }
        node.props.insert(prop, value);
        Ok(())
    }

    pub fn clear(&mut self, id: NodeId, prop: Prop) -> Result<bool, Refused> {
        Ok(self.node_mut(id)?.props.remove(&prop).is_some())
    }

    pub fn get(&self, id: NodeId, prop: Prop) -> Result<Option<&Value>, Refused> {
        Ok(self.node(id)?.props.get(&prop))
    }

    pub fn kind(&self, id: NodeId) -> Result<NodeKind, Refused> {
        Ok(self.node(id)?.kind)
    }

    pub fn walk<B>(
        &self,
        id: NodeId,
        f: &mut impl FnMut(NodeId, NodeKind) -> ControlFlow<B>,
    ) -> ControlFlow<B> {
        let Ok(node) = self.node(id) else { return ControlFlow::Continue(()) };
        f(id, node.kind)?;
        for child in &node.children {
            self.walk(*child, f)?;
        }
        ControlFlow::Continue(())
    }

    pub fn children(&self, id: NodeId) -> Result<&[NodeId], Refused> {
        Ok(&self.node(id)?.children)
    }

    pub fn parent(&self, id: NodeId) -> Result<Option<NodeId>, Refused> {
        Ok(self.node(id)?.parent)
    }

    pub(crate) fn node(&self, id: NodeId) -> Result<&Node, Refused> {
        match self.slots.get(id.idx as usize) {
            None => Err(Refused::NotFound),
            Some(Slot { generation, node: Some(n) }) if *generation == id.generation => Ok(n),
            Some(_) => Err(Refused::Stale),
        }
    }

    pub(crate) fn node_mut(&mut self, id: NodeId) -> Result<&mut Node, Refused> {
        match self.slots.get_mut(id.idx as usize) {
            None => Err(Refused::NotFound),
            Some(Slot { generation, node: Some(n) }) if *generation == id.generation => Ok(n),
            Some(_) => Err(Refused::Stale),
        }
    }

    pub(crate) fn effective(&self, id: NodeId, prop: Prop) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            let Ok(n) = self.node(c) else { return false };
            if !n.bool_prop(prop, true) {
                return false;
            }
            cur = n.parent;
        }
        true
    }

    pub fn screen_rect(&self, id: NodeId) -> Result<Rect, Refused> {
        Ok(self.node(id)?.rect())
    }

    pub fn screen_hit_rect(&self, id: NodeId) -> Result<Rect, Refused> {
        match self.node(id)?.props.get(&Prop::HitRect) {
            Some(Value::Rect(r)) => Ok(*r),
            _ => self.screen_rect(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_id_is_stale_and_slot_reuse_does_not_revive_it() {
        let mut t = Tree::new(8);
        let root = t.create(NodeKind::Dialog, None).unwrap();
        let child = t.create(NodeKind::Button, Some(root)).unwrap();
        t.remove(root).unwrap();
        let again = t.create(NodeKind::Button, None).unwrap();
        assert_eq!(t.get(child, Prop::Text), Err(Refused::Stale));
        assert!(t.get(again, Prop::Text).is_ok());
        assert_eq!(t.live_count(), 1);
    }

    #[test]
    fn a_slot_out_of_generations_is_retired() {
        let mut t = Tree::new(1);
        let first = t.create(NodeKind::Button, None).unwrap();
        t.remove(first).unwrap();
        t.slots[0].generation = u32::MAX;
        let last = t.create(NodeKind::Button, None).unwrap();
        t.remove(last).unwrap();
        let next = t.create(NodeKind::Button, None).unwrap();
        assert_ne!(next.idx, last.idx);
        assert_eq!(t.get(last, Prop::Text), Err(Refused::Stale));
    }

    #[test]
    fn wrong_value_type_leaves_old_value() {
        let mut t = Tree::new(8);
        let b = t.create(NodeKind::Button, None).unwrap();
        t.set(b, Prop::Label, Value::Text("GUI:Ok".into())).unwrap();
        assert_eq!(t.set(b, Prop::Label, Value::Int(1)), Err(Refused::WrongKind));
        assert_eq!(t.get(b, Prop::Label).unwrap(), Some(&Value::Text("GUI:Ok".into())));
    }

    #[test]
    fn leaves_hold_no_children_and_toggled_is_button_only() {
        let mut t = Tree::new(8);
        let text = t.create(NodeKind::Text, None).unwrap();
        assert_eq!(t.create(NodeKind::Button, Some(text)), Err(Refused::WrongKind));
        assert_eq!(t.set(text, Prop::Toggled, Value::Bool(true)), Err(Refused::WrongKind));
    }

    #[test]
    fn limit_is_enforced() {
        let mut t = Tree::new(1);
        t.create(NodeKind::Panel, None).unwrap();
        assert_eq!(t.create(NodeKind::Panel, None), Err(Refused::Limit));
    }
}
