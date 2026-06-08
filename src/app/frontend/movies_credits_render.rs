use anyhow::Result;

use crate::app::frontend::credits_roll::CreditsRollSession;
use crate::app::frontend::fullscreen_movie::FullscreenMovie;
use crate::app::frontend::menu_page_render::page_tree;
use crate::app::frontend::shell_pass::{ShellComposition, TexturedDraw, encode_shell_pass};
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::shell_surface_present::SurfaceEffects;
use crate::render::shell_text::ShellTextDraw;
use crate::ui::movies_credits_shell::{MOVIE_LIST_DIALOG, find_family_list, movie_list_nodes};
use crate::ui::shell::controller::DialogController;
use jimao_gui::ListView;
use jimao_gui::shell::list::ShellListGeometry;

mod headquarters;

pub(crate) fn family_list_view(
    shell_controller: &DialogController,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
) -> Option<(ShellListGeometry, ListView)> {
    let gui = shell_controller.gui();
    let node = find_family_list(shell_controller, dialog)?;
    Some((gui.list_geometry(node)?, gui.list_view(node)?))
}

pub(crate) fn family_list_hovered(
    shell_controller: &DialogController,
    dialog: crate::ui::shell::descriptor::DialogResourceId,
) -> bool {
    let controller = shell_controller;
    controller.top_id() == Some(dialog)
        && find_family_list(controller, dialog)
            .is_some_and(|node| controller.gui().hovered() == Some(node))
}

pub(crate) fn render_headquarters_archive(
    art: &crate::app::frontend::headquarters_art::HeadquartersArt,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    process_assets: &ProcessAssets,
    layout: &crate::ui::shell::menu_page::MenuPageLayout,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    headquarters::render(
        art,
        renderer,
        frontend,
        process_assets,
        headquarters::ArchivePage::Menu(layout),
        encoder,
        destination,
    );
}

pub(crate) fn render_movie_list(
    _platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    _match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<bool> {
    let Some(art) = renderer.headquarters_art.as_ref() else {
        return Ok(false);
    };
    let layout = crate::app::frontend::shell_layout::movie_list_layout(
        &renderer.gpu,
        persistence.options_profile.wide_main_menu,
    );
    page_tree(
        &mut frontend.shell_controller,
        MOVIE_LIST_DIALOG,
        movie_list_nodes,
        |id| layout.rect_of(id),
        &[],
    );
    headquarters::render(
        art,
        renderer,
        frontend,
        process_assets,
        headquarters::ArchivePage::List(&layout),
        encoder,
        destination,
    );
    Ok(true)
}

pub(crate) fn render_fullscreen_black(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    encode_shell_pass(
        renderer,
        encoder,
        destination,
        "Shell black",
        ShellComposition::default(),
    );
}

pub(crate) fn render_fullscreen_movie(
    renderer: &RendererState,
    fullscreen_movie: &Option<FullscreenMovie>,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<()> {
    let Some(movie) = fullscreen_movie.as_ref() else {
        return Ok(());
    };
    let instance = movie.instance(
        renderer.gpu.config.width as i32,
        renderer.gpu.config.height as i32,
    );
    let draws = [TexturedDraw {
        texture: movie.surface().batch_texture(),
        instances: vec![instance],
    }];
    let subtitle: Vec<_> = movie.subtitle_text(
        &renderer.bit_font,
        renderer.gpu.config.width as i32,
        renderer.gpu.config.height as i32,
    );
    encode_shell_pass(
        renderer,
        encoder,
        destination,
        "Play_Movie",
        ShellComposition {
            draws: &draws,
            text: &subtitle,
            ..ShellComposition::default()
        },
    );
    Ok(())
}

pub(crate) fn render_credits_roll(
    window_active: bool,
    renderer: &RendererState,
    credits_roll: &mut Option<CreditsRollSession>,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<()> {
    let screen_w = renderer.gpu.config.width;
    let screen_h = renderer.gpu.config.height;
    let viewport = super::credits_roll::CreditsViewport::new(screen_w, screen_h);
    let active = window_active;
    let Some(session) = credits_roll.as_mut() else {
        return Ok(());
    };
    if active || session.last_drawn.is_empty() {
        session.last_drawn = session.roll.instances(&renderer.bit_font, viewport);
    }

    let text = [ShellTextDraw {
        instances: session.last_drawn.clone(),
        scissor: viewport.scissor,
    }];
    encode_shell_pass(
        renderer,
        encoder,
        destination,
        "Show_Credits",
        ShellComposition {
            text: &text,
            effects: Some(SurfaceEffects {
                fade_rows: viewport.fade_rows,
            }),
            ..ShellComposition::default()
        },
    );
    Ok(())
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use crate::ui::main_menu_shell::RectPx;
    use jimao_gui::shell::list::{ListMetrics, list_box_geometry};

    #[test]
    fn list_rows_match_the_native_capture() {
        let list = RectPx::new(120, 128, 399, 304);

        let state = crate::ui::movies_credits_shell::MovieCatalog::YurisRevenge
            .entries(crate::ui::movies_credits_shell::MovieProgress::default());
        let geometry = |rows, top| list_box_geometry(list, rows, top, ListMetrics::RETAIL);
        let short = geometry(state.len(), 0);
        assert_eq!(short.row(0), RectPx::new(121, 129, 398, 19));
        assert_eq!(short.visible_rows, 15);
        assert!(short.scrollbar.is_none());

        let rows = crate::ui::movies_credits_shell::MovieCatalog::YurisRevenge.entries(
            crate::ui::movies_credits_shell::MovieProgress {
                soviet: 7,
                allied: 7,
            },
        );
        assert_eq!(rows.len(), 17);
        let full = geometry(rows.len(), 0);
        assert_eq!(full.scrollbar, Some(RectPx::new(499, 128, 20, 305)));
        assert_eq!(full.thumb, Some(RectPx::new(500, 151, 18, 202)));
        assert_eq!(full.row(0), RectPx::new(121, 129, 378, 19));
        assert_eq!(
            geometry(rows.len(), 2).thumb,
            Some(RectPx::new(500, 208, 18, 202))
        );
    }
}
