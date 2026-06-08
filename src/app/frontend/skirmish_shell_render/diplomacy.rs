use super::launcher_options::surface::{ACCENT, MUTED, Surface, WHITE, text};
use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::headquarters_typography::TextAlign;
use crate::app::frontend::state::FrontendState;
use crate::app::input::diplomacy::DIALOG;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::i18n::tr;
use crate::ui::shell::diplomacy::{
    DiplomacyControl, DiplomacyHeader, RETURN_LABEL, TAUNTS_LABEL, TITLE_LABEL,
};
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};
use crate::ui::shell::paging;

pub(crate) fn render_diplomacy_shell(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let (layout, each) = crate::app::input::diplomacy::sync(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        persistence,
    )
    .ok_or_else(|| anyhow::anyhow!("Diplomacy geometry is not available"))?;
    let placement = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        &frontend.screen,
        &match_state.match_presentation.sidebar_layout_spec,
    );
    let (w, h) = placement.layout_size();
    let scale = (h as f32 / 42.0).clamp(12.0, 19.0);
    let mut paint = Surface::new(renderer, Some(placement), scale)
        .ok_or_else(|| anyhow::anyhow!("JIMAO diplomacy artwork is not available"))?;
    let ui = (DIALOG.ui)(&match_state.match_presentation)
        .ok_or_else(|| anyhow::anyhow!("Diplomacy controls are not open"))?;
    let root = ui.root_in(DIALOG.id);
    let gui = ui.gui();
    let node = |id| root.and_then(|root| gui.find_id(root, i32::from(id)));
    let caption = |(key, fallback): (&str, &str)| process_assets.csf_label(key, fallback);
    paint.panel(RectPx::new(18, 18, w as i32 - 36, h as i32 - 36));
    paint.heading(
        &caption(TITLE_LABEL),
        RectPx::new(36, 26, w as i32 - 72, 35),
    );
    paint.fill(RectPx::new(36, 67, w as i32 - 72, 1), ACCENT, 0.55, 0.58);

    for header in DiplomacyHeader::ALL {
        let id = DiplomacyControl::Header(header).id();
        if let Some(bounds) = each.rect(&layout, id) {
            paint.line(
                &caption(header.label()),
                bounds,
                scale,
                MUTED,
                true,
                TextAlign::Left,
            );
        }
    }
    for (slot, row) in each.rows.iter().enumerate() {
        let Some(row) = row else { continue };
        let name = layout.names[slot];
        let swatch = RectPx::new(name.x - 19, name.y + (name.h - 10) / 2, 10, 10);
        paint.fill(
            swatch,
            row.rgb.map(|channel| f32::from(channel) / 255.0),
            1.0,
            0.5,
        );
        paint.line(&row.name, name, scale, WHITE, true, TextAlign::Left);
        if let Some(kills) = row.kills {
            paint.line(
                &kills.to_string(),
                layout.kills[slot],
                scale,
                WHITE,
                false,
                TextAlign::Left,
            );
        }
        for control in [DiplomacyControl::Allies(slot), DiplomacyControl::Chat(slot)] {
            let id = control.id();
            if let Some(bounds) = each.rect(&layout, id)
                && let Some(node) = node(id)
            {
                paint.control(gui, node, RETAIL_SCALE, "", false, None);
                if control == DiplomacyControl::Allies(slot)
                    && row.allies.is_some_and(|relation| relation.partner)
                {
                    let mark = RectPx::new(bounds.x + 4, bounds.y + (bounds.h - 13) / 2, 3, 13);
                    paint.fill(mark, ACCENT, 1.0, 0.45);
                }
            }
        }
    }

    for (id, label, primary) in [
        (paging::PREVIOUS, tr(paging::PREVIOUS_LABEL), false),
        (paging::NEXT, tr(paging::NEXT_LABEL), false),
        (DiplomacyControl::Return.id(), caption(RETURN_LABEL), true),
        (DiplomacyControl::Taunts.id(), caption(TAUNTS_LABEL), false),
    ] {
        if let Some(node) = node(id) {
            paint.control(gui, node, RETAIL_SCALE, &label, primary, None);
        }
    }
    for control in [DiplomacyControl::ModeName, DiplomacyControl::MapName] {
        if let Some(node) = node(control.id())
            && let Some(bounds) = each.rect(&layout, control.id())
        {
            paint.line(
                text(gui, node),
                bounds,
                scale,
                MUTED,
                false,
                TextAlign::Left,
            );
        }
    }
    if let Some(bounds) = each.rect(&layout, paging::COUNTER) {
        paint.line(
            &paging::counter_text(each.page_index, each.page_count),
            bounds,
            scale,
            MUTED,
            false,
            TextAlign::Center,
        );
    }
    if let Some(help) = crate::app::input::dialog_page::help(ui, None) {
        paint.help(&process_assets.csf_text(help), layout.status_line);
    }
    paint.draw(
        renderer,
        encoder,
        destination,
        Scene::Frontline,
        "JIMAO match diplomacy",
    );
    Ok(())
}
