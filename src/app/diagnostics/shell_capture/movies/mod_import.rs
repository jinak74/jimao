use std::path::Path;

use anyhow::{Context, Result, ensure};
use jimao_gui::{Prop, Value};
use serde_json::json;

use crate::app::frontend::shell_layout::{mods_layout, shell_box_parts};
use crate::app::frontend::state::ShellMessageBoxPurpose;
use crate::app::{App, AppState, shell_mod_import};
use crate::ui::mods_shell;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::modal::control;

fn center_pointer(state: &mut AppState, bounds: RectPx) {
    state.match_state.input.cursor_x = (bounds.x + bounds.w / 2) as f32;
    state.match_state.input.cursor_y = (bounds.y + bounds.h / 2) as f32;
}

fn click_dialog(state: &mut AppState, bounds: RectPx) {
    center_pointer(state, bounds);
    App::handle_shell_message_box_mouse(state, true);
    App::handle_shell_message_box_mouse(state, false);
}

pub(super) fn preview(
    state: &mut AppState,
    frame: u32,
    fixtures: &Path,
) -> Result<serde_json::Value> {
    let add = mods_layout(&state.renderer.gpu, state.frontend.wide_menus)
        .rect_of(mods_shell::ADD)
        .context("Mods has no Add control")?;
    center_pointer(state, add);
    App::handle_mods_mouse(state, Some(true));
    App::handle_mods_mouse(state, Some(false));

    let dialog = state
        .frontend
        .shell_message_box
        .as_ref()
        .context("Add opened no dialog")?;
    if matches!(dialog.purpose, ShellMessageBoxPurpose::ModAddChoice(_)) {
        let create = shell_box_parts(&state.renderer.gpu, &dialog.shell_box)
            .rect_of(control::OK)
            .context("Add has no Create control")?;
        click_dialog(state, create);
    }

    std::fs::create_dir(fixtures)
        .with_context(|| format!("Create import test data at {}", fixtures.display()))?;
    let count = 9;
    let long_name = "part-04 Supplemental terrain artwork and command interface package for screenshot verification";
    for index in 1..=count {
        let name = if index == 4 {
            long_name.to_owned()
        } else {
            format!("part-{index:02}")
        };
        let path = fixtures.join(name);
        std::fs::create_dir(&path)?;
        App::mod_import_drop(
            &state.platform.window,
            &state.renderer,
            &mut state.frontend,
            &state.process_assets,
            &state.persistence.options_profile,
            path,
        );
    }

    let node = shell_mod_import::node(&state.renderer.gpu, &state.frontend)
        .context("The dropped folders opened no import list")?;
    let gui = state.frontend.shell_controller.gui();
    let Ok(Some(Value::Items(items))) = gui.get(node, Prop::Items) else {
        anyhow::bail!("The import list has no file names");
    };
    ensure!(items.len() == count && items[3] == format!("4. {long_name}"));
    let geometry = gui
        .list_geometry(node)
        .context("The import list has no viewport")?;
    let scrollbar = geometry
        .scrollbar
        .context("The import list cannot scroll")?;
    ensure!(geometry.visible_rows >= 4 && geometry.max_top >= 1);

    click_dialog(state, geometry.row(2));
    let arrow_h = geometry.metrics.arrow_h;
    click_dialog(
        state,
        RectPx::new(
            scrollbar.x,
            scrollbar.y + scrollbar.h - arrow_h,
            scrollbar.w,
            arrow_h,
        ),
    );
    let view = state
        .frontend
        .shell_controller
        .gui()
        .list_view(node)
        .context("The import list went away")?;
    ensure!(
        view.selected == Some(2) && view.top == 1,
        "The import list did not select and scroll: {view:?}"
    );

    Ok(json!({
        "page": "mods",
        "frame": frame,
        "action": "drop temporary folders, select a row, and press the list scroll arrow",
        "files": count,
        "visibleRows": geometry.visible_rows,
        "selectedRow": view.selected,
        "topRow": view.top,
    }))
}
