use super::{Capture, Ctx, WidgetState};
use crate::gui::{Key, UiEvent, UiMs};
use crate::node::{Node, NodeId, Prop, Tree, Value};
use crate::shell::geom::ShellScale;
use crate::shell::new_edit::NewEdit;

#[derive(Debug, Default)]
pub struct EditState {

    pub focused_at: UiMs,
}

pub(crate) fn press(ctx: &mut Ctx<'_>, node: NodeId, _x: i32, _y: i32) -> Capture {
    let Ok(n) = ctx.tree.node_mut(node) else { return Capture::No };
    if *ctx.focus != Some(node) {
        *ctx.focus = Some(node);
        n.state = WidgetState::Edit(EditState { focused_at: ctx.now });
    }

    if n.bool_prop(Prop::SelectOnFocus, false) {
        let end = n.text_prop(Prop::Text).unwrap_or("").chars().count();
        n.props.insert(Prop::Caret, Value::Int(i32::try_from(end).unwrap_or(i32::MAX)));
        n.props.insert(Prop::AllSelected, Value::Bool(end > 0));
    }
    Capture::No
}

pub(crate) fn drag(_ctx: &mut Ctx<'_>, _node: NodeId, _x: i32, _y: i32) {}

pub(crate) fn release(_ctx: &mut Ctx<'_>, _node: NodeId, _x: i32, _y: i32) {}

pub(crate) fn key(ctx: &mut Ctx<'_>, node: NodeId, key: Key) -> bool {
    let Some(mut edit) = load(ctx, node) else { return false };

    let caret_key = !matches!(key, Key::Enter | Key::Escape);
    if caret_key && take_selection(ctx, node) && matches!(key, Key::Backspace | Key::Delete) {
        edit.units.clear();
        edit.caret = 0;
        store(ctx, node, &edit);
        return true;
    }
    match key {
        Key::Enter => {

            let multiline = ctx.tree.node(node).is_ok_and(|n| n.bool_prop(Prop::Multiline, false));
            if multiline {
                edit.append_enter_line_end();
                store(ctx, node, &edit);
            }
            let text = edit.display_text();
            ctx.events.push(UiEvent::Submitted { node, text });
            return multiline && edit.units.iter().all(|unit| matches!(unit, 10 | 13));
        }
        Key::Escape => {
            ctx.events.push(UiEvent::Cancelled { node });
            return false;
        }
        Key::Backspace => edit.backspace(),
        Key::Delete => edit.delete(),
        Key::Left => edit.left(),
        Key::Right => edit.right(),
        Key::Home => edit.home(),
        Key::End => edit.end(),
        _ => return false,
    }
    store(ctx, node, &edit);
    true
}

pub(crate) fn text(ctx: &mut Ctx<'_>, node: NodeId, text: &str) {
    let Some(mut edit) = load(ctx, node) else { return };

    if text.chars().any(|c| !c.is_control()) && take_selection(ctx, node) {
        edit.units.clear();
        edit.caret = 0;
    }
    let Ok(n) = ctx.tree.node(node) else { return };
    let limit = usize::try_from(n.int_prop(Prop::MaxLen, 0)).unwrap_or(0);
    let max_bytes = usize::try_from(n.int_prop(Prop::MaxBytes, 0)).unwrap_or(0);
    let byte_only = n.bool_prop(Prop::ByteOnly, false);
    let rejected: Vec<u16> = n.text_prop(Prop::Rejected).unwrap_or("").encode_utf16().collect();
    let allowed: Option<Vec<u16>> = n.text_prop(Prop::Allowed).map(|a| a.encode_utf16().collect());
    for ch in text.chars() {
        let mut units = [0; 2];
        let units = ch.encode_utf16(&mut units);
        if allowed.as_ref().is_some_and(|a| units.iter().any(|u| !a.contains(u))) {
            continue;
        }
        if max_bytes != 0 && (ctx.byte_len)(&edit.display_text()) + (ctx.byte_len)(ch.encode_utf8(&mut [0; 4])) > max_bytes {
            continue;
        }
        for unit in units.iter() {
            edit.insert_unit_filtered(*unit, limit, byte_only, &rejected);
        }
    }
    store(ctx, node, &edit);
}

fn take_selection(ctx: &mut Ctx<'_>, node: NodeId) -> bool {
    let Ok(n) = ctx.tree.node_mut(node) else { return false };
    n.props.remove(&Prop::AllSelected) == Some(Value::Bool(true))
}

pub(crate) fn read(n: &Node) -> NewEdit {
    let text = n.text_prop(Prop::Text).unwrap_or("");
    let chars = text.chars().count();
    let caret_chars = match n.props.get(&Prop::Caret) {
        Some(Value::Int(c)) => usize::try_from(*c).unwrap_or(0).min(chars),
        _ => chars,
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    NewEdit {
        caret: text.chars().take(caret_chars).map(char::len_utf16).sum(),
        first_visible_unit: usize::try_from(n.int_prop(Prop::Top, 0)).unwrap_or(0).min(units.len()),
        units,
        password: n.bool_prop(Prop::Password, false),
        ..NewEdit::default()
    }
}

pub(crate) fn write(tree: &mut Tree, node: NodeId, edit: &NewEdit) {
    let caret = String::from_utf16_lossy(&edit.units[..edit.caret.min(edit.units.len())]).chars().count();
    let _ = tree.set(node, Prop::Text, Value::Text(edit.display_text()));
    let _ = tree.set(node, Prop::Caret, Value::Int(i32::try_from(caret).unwrap_or(i32::MAX)));
    let _ = tree.set(node, Prop::Top, Value::Int(i32::try_from(edit.first_visible_unit).unwrap_or(i32::MAX)));
}

fn field_width(n: &Node, scale: ShellScale) -> u32 {
    let less = match n.props.get(&Prop::TextInset) {
        Some(Value::Rect(inset)) => inset.x + inset.w + 2,
        _ => 3,
    };
    u32::try_from((scale.base_rect(n.rect()).w - less).max(0)).unwrap_or(0)
}

pub(crate) fn keep_caret_in_view(tree: &mut Tree, node: NodeId, scale: ShellScale, measure: &dyn Fn(&str) -> u32) {
    let Ok(n) = tree.node(node) else { return };
    let mut edit = read(n);
    edit.scroll_to_caret(field_width(n, scale), measure);
    let _ = tree.set(node, Prop::Top, Value::Int(i32::try_from(edit.first_visible_unit).unwrap_or(i32::MAX)));
}

fn load(ctx: &Ctx<'_>, node: NodeId) -> Option<NewEdit> {
    let n = ctx.tree.node(node).ok()?;
    Some(NewEdit { focused: true, ..read(n) })
}

fn store(ctx: &mut Ctx<'_>, node: NodeId, edit: &NewEdit) {
    let text = edit.display_text();
    let changed = ctx
        .tree
        .node(node)
        .is_ok_and(|n| n.text_prop(Prop::Text).unwrap_or("") != text);
    write(ctx.tree, node, edit);
    if changed {
        ctx.events.push(UiEvent::TextChanged { node, text });
    }
}
