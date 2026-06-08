use super::launcher_options::surface::{ACCENT, Surface};
use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::network_failure::{DIALOG, jim_body, labels, ok_pressed, parts, sync_box};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::modal::{ShellBox, control};

pub(crate) fn render_network_failure(
    renderer: &mut RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let parts = parts(renderer.gpu.config.width as i32, renderer.gpu.config.height as i32);
    let (body, button) = labels(&match_state.sim_runtime);
    let shell_box = ShellBox::notice(
        jim_body(frontend, match_state, process_assets)
            .unwrap_or_else(|| process_assets.csf_label(body.0, body.1)),
        process_assets.csf_label(button.0, button.1),
    );
    let ui = &mut frontend.shell_controller;
    sync_box(ui, &shell_box, &parts);
    let mut surface = Surface::new(renderer, None, (parts.dialog.w as f32 / 37.0).clamp(12.0, 22.0))
        .ok_or_else(|| anyhow::anyhow!("JIMAO connection status artwork is not available"))?;
    surface.panel(parts.dialog);
    let top = RectPx::new(
        parts.body.x,
        parts.dialog.y + 4,
        parts.body.w,
        (parts.body.y - parts.dialog.y - 10).max(0),
    );
    surface.fill(RectPx::new(parts.dialog.x, parts.dialog.y, parts.dialog.w, 2), ACCENT, 0.72, 0.58);
    surface.heading(&crate::i18n::tr("JIM:HeadquartersConnectionIssue"), top);
    surface.help(&shell_box.body, parts.body);
    surface.button(
        &shell_box.buttons[0].caption,
        parts.button(0),
        true,
        true,
        crate::ui::shell::menu_page::hovered_id(ui, DIALOG) == Some(control::OK),
        ok_pressed(ui),
    );
    surface.draw(renderer, encoder, destination, Scene::Frontline, "JIMAO session status");
    Ok(())
}
