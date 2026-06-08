use super::{Capture, Ctx, WidgetState};
use crate::Rect;
use crate::gui::{UiEvent, UiMs};
use crate::node::{Node, NodeId, Prop, Tree, Value};
use crate::shell::geom::ShellScale;
use crate::shell::list::{
    ListMetrics, ListScrollInteraction, ListScrollPart, ShellListGeometry, is_double_click, log_top,
};

#[derive(Debug, Default)]
pub struct ListState {
    rows: usize,

    selected: Option<usize>,
    top: usize,

    last_press: Option<(UiMs, i32, i32)>,

    scroll: ListScrollInteraction,

    visible_rows: Option<usize>,

    pointer: (i32, i32),

    touch_drag: Option<(i32, usize)>,

    pending_row: Option<usize>,
}

impl ListState {

    fn geometry(&self, list: Rect, metrics: ListMetrics) -> ShellListGeometry {
        match self.visible_rows {
            Some(rows) => {
                ShellListGeometry::with_visible_rows(list, self.rows, rows, self.top, metrics)
            }
            None => ShellListGeometry::new(list, self.rows, self.top, metrics),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListView {
    pub rows: usize,
    pub top: usize,
    pub selected: Option<usize>,
    pub pressed: Option<ListScrollPart>,
}

fn metrics_of(n: &Node, scale: ShellScale) -> ListMetrics {
    let mut metrics = ListMetrics::scaled(scale);
    if let Some(Value::Int(row_h)) = n.props.get(&Prop::RowHeight) {
        metrics.row_h = (*row_h).max(1);
    }
    metrics
}

fn visible_rows_of(n: &Node) -> Option<usize> {
    match n.props.get(&Prop::VisibleRows) {
        Some(Value::Int(rows)) => usize::try_from(*rows).ok(),
        _ => None,
    }
}

pub(crate) fn view(tree: &Tree, node: NodeId) -> Option<ListView> {
    let n = tree.node(node).ok()?;
    let pressed = match &n.state {
        WidgetState::List(state) => state.scroll.pressed_part(),
        _ => None,
    };
    Some(ListView {
        rows: n.row_count(),
        top: n.int_prop(Prop::Top, 0).max(0) as usize,
        selected: n.selected(),
        pressed,
    })
}

fn with_list<R>(
    ctx: &mut Ctx<'_>,
    node: NodeId,
    f: impl FnOnce(&mut ListState, Rect, ListMetrics, &mut Vec<UiEvent>) -> R,
) -> Option<R> {
    let rect = ctx.tree.screen_rect(node).ok()?;
    let n = ctx.tree.node_mut(node).ok()?;
    let metrics = metrics_of(n, ctx.scale);
    let count = n.row_count();
    let top = n.int_prop(Prop::Top, 0).max(0) as usize;
    let selected = n.selected();
    let mut state = match std::mem::take(&mut n.state) {
        WidgetState::List(state) => state,
        _ => ListState::default(),
    };
    state.rows = count;
    state.top = top;
    state.selected = selected;
    state.visible_rows = visible_rows_of(n);
    let result = f(&mut state, rect, metrics, ctx.events);
    let (new_top, new_selected) = (state.top, state.selected);
    let n = ctx.tree.node_mut(node).ok()?;
    n.state = WidgetState::List(state);
    if new_selected != selected {
        let row = new_selected.map_or(-1, |row| row as i32);
        n.props.insert(Prop::Selected, Value::Int(row));
    }
    if new_top != top {
        n.props.insert(Prop::Top, Value::Int(new_top as i32));
        ctx.events.push(UiEvent::Scrolled {
            node,
            top: new_top as i32,
        });
    }
    Some(result)
}

pub(crate) fn geometry(tree: &Tree, node: NodeId, scale: ShellScale) -> Option<ShellListGeometry> {
    let rect = tree.screen_rect(node).ok()?;
    let n = tree.node(node).ok()?;
    let state = ListState {
        rows: n.row_count(),
        top: n.int_prop(Prop::Top, 0).max(0) as usize,
        visible_rows: visible_rows_of(n),
        ..ListState::default()
    };
    Some(state.geometry(rect, metrics_of(n, scale)))
}

pub(crate) fn log_rows(
    tree: &mut Tree,
    node: NodeId,
    scale: ShellScale,
    rows: usize,
    dropped: usize,
) {
    let Ok(rect) = tree.screen_rect(node) else {
        return;
    };
    let Ok(n) = tree.node_mut(node) else { return };
    let visible = match n.props.get(&Prop::VisibleRows) {
        Some(Value::Int(v)) => usize::try_from(*v).unwrap_or(0),
        _ => ShellListGeometry::new(rect, 0, 0, metrics_of(n, scale)).visible_rows,
    };
    let top = match n.props.get(&Prop::Top) {
        Some(Value::Int(top)) => Some(usize::try_from(*top).unwrap_or(0)),
        _ => None,
    };
    let top = log_top(n.row_count(), top, visible, rows, dropped);
    n.props.insert(
        Prop::RowCount,
        Value::Int(i32::try_from(rows).unwrap_or(i32::MAX)),
    );
    n.props.insert(Prop::Top, Value::Int(top as i32));
}

pub(crate) fn ensure_row_visible(tree: &mut Tree, node: NodeId, scale: ShellScale, row: usize) {
    let Some(g) = geometry(tree, node, scale) else {
        return;
    };
    let Ok(n) = tree.node_mut(node) else { return };
    let top = n.int_prop(Prop::Top, 0).max(0) as usize;
    let visible = g.visible_rows.max(1);
    let top = if row < top {
        row
    } else if row >= top + visible {
        row + 1 - visible
    } else {
        top
    };
    let top = top.min(g.max_top);
    n.props.insert(
        Prop::Top,
        Value::Int(i32::try_from(top).unwrap_or(i32::MAX)),
    );
}

pub(crate) fn cancel_scroll(tree: &mut Tree, node: NodeId) {
    if let Ok(n) = tree.node_mut(node)
        && let WidgetState::List(state) = &mut n.state
    {
        state.scroll.cancel();
        state.touch_drag = None;
        state.pending_row = None;
    }
}

pub(crate) fn forget_press(tree: &mut Tree, node: NodeId) {
    if let Ok(n) = tree.node_mut(node)
        && let WidgetState::List(state) = &mut n.state
    {
        state.last_press = None;
    }
}

pub(crate) fn press(ctx: &mut Ctx<'_>, node: NodeId, x: i32, y: i32) -> Capture {
    let (now, limits) = (ctx.now, ctx.double_click);
    let multi = ctx
        .tree
        .node(node)
        .is_ok_and(|n| n.bool_prop(Prop::MultiSelect, false));
    let mut toggled = None;
    let capture = with_list(ctx, node, |s, rect, metrics, events| {
        s.pointer = (x, y);

        let geometry = s.geometry(rect, metrics);
        if let Some(part) = geometry.scroll_part_at(x, y) {
            s.scroll.press(part, geometry, &mut s.top, y, now);
            return Capture::Yes;
        }

        if is_double_click(&mut s.last_press, now, x, y, limits) {
            if let Some(row) = s.selected {
                events.push(UiEvent::ListDoubleClicked {
                    node,
                    row: row as u32,
                });
            }
            return Capture::No;
        }

        if let Some(row) = geometry.row_at(s.rows, s.top, x, y) {
            if cfg!(target_os = "android") {

                s.pending_row = Some(row);
            } else {
                match multi {
                    true => toggled = Some(row),
                    false => s.selected = Some(row),
                }
                events.push(UiEvent::ListSelected {
                    node,
                    row: row as u32,
                });
            }
        }

        if cfg!(target_os = "android") {
            s.touch_drag = Some((y, s.top));
            return Capture::Yes;
        }
        Capture::No
    })
    .unwrap_or(Capture::No);

    if let Some(row) = toggled {
        toggle_row(ctx.tree, node, row);
    }
    capture
}

fn toggle_row(tree: &mut Tree, node: NodeId, row: usize) {
    if let Ok(n) = tree.node_mut(node) {
        let mut rows = selected_rows(n);
        match rows.iter().position(|known| *known == row) {
            Some(at) => {
                rows.remove(at);
            }
            None => rows.push(row),
        }
        let rows = rows.iter().map(usize::to_string).collect();
        n.props.insert(Prop::SelectedRows, Value::Items(rows));
    }
}

pub(crate) fn selected_rows(n: &Node) -> Vec<usize> {
    match n.props.get(&Prop::SelectedRows) {
        Some(Value::Items(rows)) => rows.iter().filter_map(|row| row.parse().ok()).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn drag(ctx: &mut Ctx<'_>, node: NodeId, x: i32, y: i32) {
    with_list(ctx, node, |s, rect, metrics, _| {
        s.pointer = (x, y);
        let geometry = s.geometry(rect, metrics);
        if let Some((start_y, start_top)) = s.touch_drag {
            let distance = i64::from(start_y) - i64::from(y);
            if distance.abs() > 3 {
                s.pending_row = None;
                s.last_press = None;
            }
            let row_h = i64::from(metrics.row_h.max(1));
            let rows = (distance + distance.signum() * (row_h / 2)) / row_h;
            let top = (start_top as i64 + rows).clamp(0, geometry.max_top as i64) as usize;
            s.top = top;
            return;
        }
        s.scroll.pointer_moved(geometry, &mut s.top, x, y);
    });
}

pub(crate) fn release(ctx: &mut Ctx<'_>, node: NodeId, _x: i32, _y: i32) {
    let multi = ctx
        .tree
        .node(node)
        .is_ok_and(|n| n.bool_prop(Prop::MultiSelect, false));
    let pending = with_list(ctx, node, |s, _, _, events| {
        s.touch_drag = None;
        s.scroll.cancel();
        let row = s.pending_row.take().filter(|row| *row < s.rows)?;
        if !multi {
            s.selected = Some(row);
        }
        events.push(UiEvent::ListSelected {
            node,
            row: row as u32,
        });
        Some(row)
    })
    .flatten();
    if let Some(row) = pending.filter(|_| multi) {
        toggle_row(ctx.tree, node, row);
    }
}

pub(crate) fn wheel(ctx: &mut Ctx<'_>, node: NodeId, lines: i32) -> bool {
    let step = ctx
        .tree
        .node(node)
        .map_or(3, |n| n.int_prop(Prop::WheelStep, 3));
    with_list(ctx, node, |s, rect, metrics, _| {
        let max_top = s.geometry(rect, metrics).max_top as i64;
        let top = (s.top as i64 - i64::from(lines) * i64::from(step)).clamp(0, max_top) as usize;
        let scrolled = top != s.top;
        s.top = top;
        scrolled
    })
    .unwrap_or(false)
}

pub(crate) fn poll(ctx: &mut Ctx<'_>, node: NodeId) -> Option<UiMs> {
    let now = ctx.now;
    with_list(ctx, node, |s, rect, metrics, _| {
        let (x, y) = s.pointer;
        if s.scroll.repeat_at().is_some() {
            let geometry = s.geometry(rect, metrics);
            s.scroll.poll(geometry, &mut s.top, x, y, now);
        }
        s.scroll.repeat_at()
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use crate::Rect;
    use crate::gui::{DialogKind, Gui, InputEvent, MouseButton, UiEvent};
    use crate::node::{NodeId, NodeKind, Prop, Value};

    fn list_page(rows: Value) -> (Gui, NodeId) {
        let mut g = Gui::new(8);
        let root = g.create(NodeKind::Dialog, None).unwrap();
        let list = g.create(NodeKind::List, Some(root)).unwrap();
        g.set(list, Prop::Rect, Value::Rect(Rect::new(10, 20, 400, 255)))
            .unwrap();
        let prop = if matches!(rows, Value::Int(_)) {
            Prop::RowCount
        } else {
            Prop::Items
        };
        g.set(list, prop, rows).unwrap();
        g.push_dialog(root, DialogKind::Page).unwrap();
        (g, list)
    }

    fn click(g: &mut Gui, x: i32, y: i32, now: u64) -> Vec<UiEvent> {
        g.input(InputEvent::PointerMove { x, y }, now);
        g.input(
            InputEvent::PointerDown {
                x,
                y,
                button: MouseButton::Left,
            },
            now,
        );
        g.input(
            InputEvent::PointerUp {
                x,
                y,
                button: MouseButton::Left,
            },
            now,
        );
        g.drain_events()
            .into_iter()
            .filter(|e| !matches!(e, UiEvent::Hovered { .. }))
            .collect()
    }

    #[test]
    fn second_press_in_time_opens_the_selection_and_rows_end_at_the_last() {
        let (mut g, list) = list_page(Value::Int(3));
        let row1 = 20 + 19 + 5;
        assert_eq!(
            click(&mut g, 50, row1, 0),
            vec![UiEvent::ListSelected { node: list, row: 1 }]
        );
        assert_eq!(
            click(&mut g, 52, row1 + 2, 300),
            vec![UiEvent::ListDoubleClicked { node: list, row: 1 }]
        );

        assert_eq!(
            click(&mut g, 50, row1, 400),
            vec![UiEvent::ListSelected { node: list, row: 1 }]
        );

        assert_eq!(click(&mut g, 50, 20 + 19 * 5, 2000), vec![]);
        assert_eq!(
            click(&mut g, 51, 20 + 19 * 5, 2100),
            vec![UiEvent::ListDoubleClicked { node: list, row: 1 }]
        );
        assert_eq!(g.get(list, Prop::Selected).unwrap(), Some(&Value::Int(1)));
    }

    #[test]
    fn held_down_arrow_captures_silently_then_repeats_after_500ms_until_release() {
        let (mut g, list) = list_page(Value::Items(vec![String::new(); 60]));
        let (x, y) = (400, 270);
        g.input(InputEvent::PointerMove { x, y }, 0);
        g.input(
            InputEvent::PointerDown {
                x,
                y,
                button: MouseButton::Left,
            },
            0,
        );
        assert_eq!(g.pressed(), Some(list));
        let events: Vec<_> = g
            .drain_events()
            .into_iter()
            .filter(|e| !matches!(e, UiEvent::Hovered { .. }))
            .collect();
        assert_eq!(events, vec![UiEvent::Scrolled { node: list, top: 1 }]);
        assert_eq!(g.poll(499), Some(500));
        assert_eq!(g.get(list, Prop::Top).unwrap(), Some(&Value::Int(1)));
        assert_eq!(g.poll(500), Some(525));
        assert_eq!(g.get(list, Prop::Top).unwrap(), Some(&Value::Int(2)));
        g.input(
            InputEvent::PointerUp {
                x,
                y,
                button: MouseButton::Left,
            },
            510,
        );
        assert_eq!(g.poll(600), None);
        assert_eq!(g.get(list, Prop::Top).unwrap(), Some(&Value::Int(2)));

        g.input(
            InputEvent::PointerDown {
                x,
                y,
                button: MouseButton::Left,
            },
            700,
        );
        g.cancel_pointer();
        assert_eq!(
            (g.poll(1300), g.list_view(list).unwrap().pressed),
            (None, None)
        );
    }

    #[test]
    fn a_log_at_its_end_follows_new_rows_and_a_scrolled_one_keeps_its_rows() {
        let (mut g, list) = list_page(Value::Int(0));
        g.log_rows(list, 20, 0).unwrap();
        assert_eq!(g.get(list, Prop::Top).unwrap(), Some(&Value::Int(7)));
        g.log_rows(list, 21, 0).unwrap();
        assert_eq!(g.get(list, Prop::Top).unwrap(), Some(&Value::Int(8)));
        g.set(list, Prop::Top, Value::Int(5)).unwrap();
        g.log_rows(list, 21, 2).unwrap();
        assert_eq!(g.get(list, Prop::Top).unwrap(), Some(&Value::Int(3)));
        assert_eq!(g.get(list, Prop::RowCount).unwrap(), Some(&Value::Int(21)));
    }

    #[test]
    fn ensure_row_visible_scrolls_the_least_within_the_range() {
        let (mut g, list) = list_page(Value::Items(vec![String::new(); 60]));
        g.drain_events();
        g.ensure_row_visible(list, 20).unwrap();
        assert_eq!(g.list_view(list).unwrap().top, 8, "row 20 the last of 13");
        g.ensure_row_visible(list, 10).unwrap();
        assert_eq!(g.list_view(list).unwrap().top, 8, "already shown");
        g.ensure_row_visible(list, 3).unwrap();
        assert_eq!(g.list_view(list).unwrap().top, 3);
        g.set(list, Prop::Top, Value::Int(55)).unwrap();
        g.ensure_row_visible(list, 59).unwrap();
        assert_eq!(g.list_view(list).unwrap().top, 47, "within the range");
        assert_eq!(g.drain_events(), vec![]);
    }

    #[test]
    fn a_page_wheel_steps_its_list_by_its_wheel_step_off_the_list_too() {
        let (mut g, list) = list_page(Value::Items(vec![String::new(); 60]));
        g.set(list, Prop::WheelStep, Value::Int(1)).unwrap();
        g.input(InputEvent::PointerMove { x: 900, y: 900 }, 0);
        g.drain_events();
        assert!(g.wheel_list(list, -2, 0));
        assert_eq!(
            g.drain_events(),
            vec![UiEvent::Scrolled { node: list, top: 2 }]
        );
        assert!(g.wheel_list(list, 5, 0));
        assert!(!g.wheel_list(list, 1, 0), "already at the top");
        g.set(list, Prop::Visible, Value::Bool(false)).unwrap();
        assert!(!g.wheel_list(list, -1, 0), "a hidden list takes no wheel");
    }

    #[test]
    fn a_multi_select_press_toggles_its_row() {
        let (mut g, list) = list_page(Value::Int(3));
        g.set(list, Prop::MultiSelect, Value::Bool(true)).unwrap();
        let (row0, row1) = (20 + 5, 20 + 19 + 5);
        assert_eq!(
            click(&mut g, 50, row1, 0),
            vec![UiEvent::ListSelected { node: list, row: 1 }]
        );
        click(&mut g, 50, row0, 1000);
        assert_eq!(g.selected_rows(list), [1, 0]);
        click(&mut g, 50, row1, 2000);
        assert_eq!(g.selected_rows(list), [0]);
        assert_eq!(g.get(list, Prop::Selected).unwrap(), None);
    }

    #[test]
    fn wheel_scrolls_three_rows_a_notch_within_the_range() {
        let (mut g, list) = list_page(Value::Items(vec![String::new(); 60]));
        g.input(InputEvent::PointerMove { x: 50, y: 50 }, 0);
        g.drain_events();
        assert!(
            !g.input(
                InputEvent::Wheel {
                    lines: 1,
                    x: 0,
                    y: 0
                },
                0
            )
            .consumed,
            "already at the top"
        );
        assert!(
            g.input(
                InputEvent::Wheel {
                    lines: -1,
                    x: 0,
                    y: 0
                },
                0
            )
            .consumed
        );
        assert_eq!(
            g.drain_events(),
            vec![UiEvent::Scrolled { node: list, top: 3 }]
        );
        g.input(
            InputEvent::Wheel {
                lines: -100,
                x: 0,
                y: 0,
            },
            0,
        );
        assert_eq!(g.get(list, Prop::Top).unwrap(), Some(&Value::Int(47)));
    }
}
