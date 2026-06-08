use anyhow::Result;

use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;

mod headquarters;

pub(crate) const EDIT_FONT_PIXELS: f32 = 14.5;

pub(crate) fn render_load_saved_game_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    _persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<bool> {
    let (Some(browser), Some(art)) = (
        frontend.load_saved_game.as_ref(),
        renderer.headquarters_art.as_ref(),
    ) else {
        return Ok(false);
    };
    let layout =
        crate::app::frontend::shell_layout::load_saved_game_layout(&renderer.gpu, frontend);
    headquarters::render(
        platform,
        renderer,
        match_state,
        process_assets,
        art,
        &layout.browser,
        browser,
        encoder,
        destination,
    );
    frontend.status_screen_drawn = true;
    Ok(true)
}
