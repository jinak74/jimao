use std::borrow::Cow;

use anyhow::Result;

use crate::app::frontend::movies_credits_render::family_list_hovered;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::mods::Listed;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::ui::mods_shell::{self, PAGE};
use crate::ui::movies_credits_shell::family_list_selected;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::menu_page;
use jimao_gui::{NodeId, Prop, Value};

mod headquarters;

fn detail_lines(row: &Listed, in_use: bool) -> [Option<String>; 5] {
    let state: Option<String> = if in_use {
        Some(crate::i18n::tr("JIM:ModInUse"))
    } else {
        row.needs
            .as_ref()
            .map(|needs| crate::i18n::tr_fill("JIM:ModNeeds", &[("needs", needs)]))
    };
    let author = row
        .author
        .as_ref()
        .map(|author| crate::i18n::tr_fill("JIM:ModAuthor", &[("author", author)]));
    let terms = row
        .terms
        .as_ref()
        .map(|terms| crate::i18n::tr_fill("JIM:ModTerms", &[("terms", terms)]));
    [
        Some(row.title().into_owned()),
        state,
        author,
        row.about().map(Cow::into_owned),
        terms,
    ]
}

fn sync_texts(frontend: &mut FrontendState, selected: Option<usize>) {
    let dialog = PAGE.dialog;
    let Some(root) = frontend.shell_controller.root_in(dialog) else {
        return;
    };
    let mods = &frontend.mods;

    let mut texts: [Option<String>; 6] = Default::default();
    if let Some(page) = mods.page.as_ref() {
        texts[0] = crate::app::mods::none_installed_hint(page);
        if let Some(row) = selected.and_then(|selected| page.get(selected)) {
            let lines = detail_lines(row, mods.in_use(row));
            for (text, line) in texts[1..].iter_mut().zip(lines) {
                *text = line;
            }
        }
    }
    let gui = frontend.shell_controller.gui_mut();
    let count = gui.tree().children(root).map_or(0, <[NodeId]>::len);
    for index in 0..count {
        let Some(child) = gui
            .tree()
            .children(root)
            .ok()
            .and_then(|c| c.get(index).copied())
        else {
            break;
        };
        let id = gui.id_of(child).and_then(|id| u16::try_from(id).ok());
        let slot = match id {
            Some(mods_shell::HINT_TEXT) => 0,
            Some(id) => match mods_shell::DETAIL_TEXTS.iter().position(|text| *text == id) {
                Some(line) => line + 1,
                None => continue,
            },
            None => continue,
        };
        let text = Value::Text(texts[slot].take().unwrap_or_default());
        crate::ui::shell::page::set_if_changed(gui, child, Prop::Text, text);
    }
}

fn mods_status_key(shell_controller: &DialogController) -> Option<&'static str> {
    let controller = shell_controller;
    if controller.top_id() != Some(PAGE.dialog) {
        return None;
    }
    if family_list_hovered(shell_controller, PAGE.dialog) {
        return Some(mods_shell::PROMPT_KEY);
    }
    PAGE.button(menu_page::hovered_id(controller, PAGE.dialog)?)
        .map(|button| button.tooltip_key)
}

pub(crate) fn render_mods_page(
    _platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    _process_assets: &ProcessAssets,
    _persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<bool> {
    if renderer.headquarters_art.is_none() {
        return Ok(false);
    }
    let layout =
        crate::app::frontend::shell_layout::mods_layout(&renderer.gpu, frontend.wide_menus);
    let dialog = PAGE.dialog;
    let mods = &frontend.mods;
    let selected = family_list_selected(&frontend.shell_controller, dialog);
    let enabled = [
        (mods_shell::USE, mods.switch_to(selected).is_some()),
        (mods_shell::CHECK, mods.picked_is_mod(selected)),
    ];
    frontend
        .shell_controller
        .set_scale_in(dialog, layout.page.scale);
    menu_page::sync_nodes(
        &mut frontend.shell_controller,
        dialog,
        mods_shell::nodes,
        |id| layout.rect_of(id),
        &enabled,
    );
    #[cfg(target_os = "android")]
    crate::app::App::sync_name_dialog(&renderer.gpu, frontend);
    sync_texts(frontend, selected);
    headquarters::render(
        _platform,
        renderer,
        frontend,
        &layout,
        match_state.input.cursor_px(),
        encoder,
        destination,
    );
    frontend.status_screen_drawn = true;
    Ok(true)
}
