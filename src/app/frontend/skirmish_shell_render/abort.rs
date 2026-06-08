use super::launcher_options::surface::{ACCENT, Surface};
use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::state::FrontendState;
use crate::app::input::abort::DIALOG;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::ui::shell::abort::{AbortButton, QUESTION_LABEL};
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};

pub(crate) fn render_abort_shell(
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
        crate::app::input::abort::sync(platform, renderer, frontend, match_state, persistence)
            .ok_or_else(|| anyhow::anyhow!("Abort confirmation geometry is not available"))?;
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
    .ok_or_else(|| anyhow::anyhow!("JIMAO match artwork is not available"))?;
    let ui = (DIALOG.ui)(&match_state.match_presentation)
        .ok_or_else(|| anyhow::anyhow!("Abort confirmation controls are missing"))?;
    let root = ui.root_in(DIALOG.id);
    let gui = ui.gui();
    let caption = |(key, fallback): (&str, &str)| process_assets.csf_label(key, fallback);
    paint.panel(RectPx::new(18, 18, w as i32 - 36, h as i32 - 36));
    paint.heading(
        &caption(QUESTION_LABEL),
        RectPx::new(36, 30, w as i32 - 72, 46),
    );
    paint.fill(RectPx::new(36, 84, w as i32 - 72, 1), ACCENT, 0.55, 0.58);
    for (button, _) in layout.buttons() {
        if let Some(node) = root.and_then(|root| gui.find_id(root, i32::from(button.id()))) {
            paint.control(
                gui,
                node,
                RETAIL_SCALE,
                &caption(button.label(layout.secondary_kind)),
                button == AbortButton::Resume,
                None,
            );
        }
    }
    if let Some(help) = crate::app::input::dialog_page::help(ui, None)
        && let Some((_, fallback)) = layout.buttons().find_map(|(button, _)| {
            let label = button.help(layout.secondary_kind);
            (label.0 == help).then_some(label)
        })
    {
        paint.help(&process_assets.csf_label(help, fallback), layout.footer);
    }
    paint.draw(
        renderer,
        encoder,
        destination,
        Scene::Frontline,
        "JIMAO match exit",
    );
    Ok(())
}
