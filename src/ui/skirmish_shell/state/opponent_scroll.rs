use crate::map::scenario_menu::MapMenuEntry;
use jimao_gui::shell::list::{ListMetrics, ShellListGeometry};

use super::super::layout::{RectPx, SkirmishShellLayout};
use super::SkirmishShellState;
use super::player_name::selected_player_rows;

pub fn opponent_scroll_rows(
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
) -> Option<(usize, usize)> {
    let rows = selected_player_rows(state, maps);
    let shown = state.shown_rows(rows);
    (rows > shown).then(|| (rows - 1, shown - 1))
}

pub fn opponent_scroll_geometry(
    layout: &SkirmishShellLayout,
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
) -> Option<ShellListGeometry> {
    let (rows, shown) = opponent_scroll_rows(state, maps)?;
    let metrics = ListMetrics::scaled(layout.scale);
    let rect = layout.opponent_scrollbar;
    let outer = RectPx::new(rect.x, rect.y, metrics.scrollbar_w + 2, rect.h);
    Some(ShellListGeometry::with_visible_rows(
        outer,
        rows,
        shown,
        state.first_opponent,
        metrics,
    ))
}
