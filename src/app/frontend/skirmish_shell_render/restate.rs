use super::launcher_options::surface::{ACCENT, Surface};
use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::state::FrontendState;
use crate::app::input::restate::DIALOG;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};
use crate::ui::shell::restate::{RETURN_LABEL, RestateControl, TITLE_LABEL};

pub(crate) fn render_restate_shell(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let layout =
        crate::app::input::restate::sync(platform, renderer, frontend, match_state, persistence)
            .ok_or_else(|| anyhow::anyhow!("Mission briefing geometry is not available"))?;
    let placement = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        &frontend.screen,
        &match_state.match_presentation.sidebar_layout_spec,
    );
    let (w, h) = placement.layout_size();
    let mut paint = Surface::new(
        renderer,
        Some(placement),
        (h as f32 / 42.0).clamp(12.0, 19.0),
    )
    .ok_or_else(|| anyhow::anyhow!("JIMAO mission briefing artwork is not available"))?;
    let ui = (DIALOG.ui)(&match_state.match_presentation)
        .ok_or_else(|| anyhow::anyhow!("Mission briefing controls are missing"))?;
    let gui = ui.gui();
    let caption = |(key, fallback): (&str, &str)| process_assets.csf_label(key, fallback);
    paint.panel(RectPx::new(18, 18, w as i32 - 36, h as i32 - 36));
    paint.heading(
        &caption(TITLE_LABEL),
        RectPx::new(36, 28, w as i32 - 72, 42),
    );
    paint.fill(RectPx::new(36, 78, w as i32 - 72, 1), ACCENT, 0.55, 0.58);
    paint.help(&match_state.match_presentation.restate_text, layout.content);
    if let Some(root) = ui.root_in(DIALOG.id)
        && let Some(node) = gui.find_id(root, i32::from(RestateControl::Return.id()))
    {
        paint.control(gui, node, RETAIL_SCALE, &caption(RETURN_LABEL), true, None);
    }
    if let Some(help) = crate::app::input::dialog_page::help(ui, None) {
        paint.help(&process_assets.csf_label(help, ""), layout.status_line);
    }
    paint.draw(
        renderer,
        encoder,
        destination,
        Scene::Briefing,
        "JIMAO mission briefing",
    );
    Ok(())
}
