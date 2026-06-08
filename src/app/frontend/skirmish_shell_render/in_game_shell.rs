use crate::app::frontend::state::FrontendState;
use crate::app::input::dialog_page::InGameDialog;
use crate::app::input::ime::ImeState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::{HudPaint, Material};
use crate::render::movie_backdrop::{MovieBackdrop, WidePage};
use crate::render::scaled_copy::ScaledSurface;
use crate::render::sidebar_chrome::{SidebarChromeAtlas, SidebarChromeEntry};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::in_game_shell::{InGameShellLayout, InGameShellSizes};
use crate::ui::sidebar::command_bar::spacer_pieces;
use crate::ui::sidebar::{ArtKey, SidebarPart};

pub(super) fn shell_layout(
    atlas: &SidebarChromeAtlas,
    width: i32,
    height: i32,
    center_background: bool,
) -> Option<InGameShellLayout> {
    let size = |entry: SidebarChromeEntry| entry.pixel_size.map(|v| v as i32);
    let layout = InGameShellLayout::new(
        width,
        height,
        InGameShellSizes {
            background_small: size(atlas.background_small?),
            background_medium: size(atlas.background_medium?),
            background_large: size(atlas.background_large?),
            credits: size(atlas.art(SidebarPart::Credits, ArtKey::Art, 0)?),
            top: size(atlas.art(SidebarPart::Top, ArtKey::Art, 0)?),
            radar: size(atlas.art(SidebarPart::Radar, ArtKey::Art, 0)?),
            side1: size(atlas.art(SidebarPart::Middle, ArtKey::Art, 0)?),
            side2: size(atlas.art(SidebarPart::Cameos, ArtKey::RowArt, 0)?),
            side3: size(atlas.art(SidebarPart::Cameos, ArtKey::EndArt, 0)?),
            addon: size(atlas.art(SidebarPart::Cameos, ArtKey::FootArt, 0)?),
            bottom_spacer: size(atlas.command_bar.spacer?),
            left_cap: size(atlas.command_bar.left_cap[2]?),
            button_background: size(atlas.command_bar.background?),
            right_cap: size(atlas.command_bar.right_cap?),
        },
    )?;

    Some(if center_background {
        layout.with_centered_background(width, height)
    } else {
        layout.with_battlefield_background()
    })
}

pub(crate) fn in_game_shell_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> (i32, i32) {
    let (width, height) = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &presentation.sidebar_layout_spec,
    )
    .layout_size();
    (width as i32, height as i32)
}

pub(crate) fn in_game_shell_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> (i32, i32) {
    let (x, y) = match_state.input.cursor_position();
    crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .pixel_to_layout(x.round() as i32, y.round() as i32)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct InGameShellGeometry {
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) layout: InGameShellLayout,

    pub(crate) button_size: [i32; 2],
}

impl InGameShellGeometry {

    pub(crate) fn place<L>(
        self,
        layout: impl FnOnce(i32, i32, InGameShellLayout, [i32; 2]) -> L,
    ) -> L {
        layout(self.width, self.height, self.layout, self.button_size)
    }
}

pub(crate) fn native_in_game_shell_active(
    _platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    _persistence: &PersistenceState,
) -> bool {
    use crate::ui::pause_menu::InGameMenuState;
    frontend.screen == GameScreen::InGame
        && renderer.headquarters_art.is_some()
        && matches!(match_state.match_presentation.in_game_menu,
            InGameMenuState::Menu
                | InGameMenuState::Sound
                | InGameMenuState::Keyboard
                | InGameMenuState::AbortConfirm
                | InGameMenuState::SavedGame(_)
                | InGameMenuState::Diplomacy
                | InGameMenuState::MissionBriefing
        )
}

const MATCH_MENU_METRICS: InGameShellSizes = InGameShellSizes {
    background_small: [472, 448],
    background_medium: [632, 568],
    background_large: [856, 736],
    credits: [168, 16],
    top: [168, 32],
    radar: [168, 110],
    side1: [168, 69],
    side2: [168, 50],
    side3: [168, 26],
    addon: [168, 63],
    bottom_spacer: [856, 32],
    left_cap: [28, 32],
    button_background: [52, 32],
    right_cap: [28, 32],
};

pub(crate) fn current_in_game_shell_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<InGameShellGeometry> {
    let (width, height) = in_game_shell_size(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );

    #[cfg(feature = "phobos")]
    let center_background = match_state.match_presentation.center_pause_menu_background;
    #[cfg(not(feature = "phobos"))]
    let center_background = false;
    let atlas =
        crate::app::presentation::sidebar_render::current_sidebar_chrome(frontend, match_state);
    let layout = atlas
        .and_then(|atlas| shell_layout(atlas, width, height, center_background))
        .or_else(|| {
            InGameShellLayout::new(width, height, MATCH_MENU_METRICS).map(|layout| {
                if center_background {
                    layout.with_centered_background(width, height)
                } else {
                    layout.with_battlefield_background()
                }
            })
        })?;
    let button_size = atlas
        .and_then(|atlas| atlas.in_game_shell.buttons[0])
        .map_or([125, 25], |button| button.pixel_size.map(|value| value as i32));
    Some(InGameShellGeometry {
        width,
        height,
        layout,
        button_size,
    })
}

pub(super) fn push_art(
    out: &mut Vec<SpriteInstance>,
    entry: SidebarChromeEntry,
    rect: RectPx,
    clip: RectPx,
) {
    let [w, h] = entry.pixel_size.map(|v| v as i32);
    push_art_scaled(out, entry, RectPx::new(rect.x, rect.y, w, h), clip);
}

pub(super) struct InGamePaint<'a> {
    pub(super) atlas: &'a SidebarChromeAtlas,
    pub(super) shell: InGameShellGeometry,

    pub(super) theme: crate::ui::sidebar::SidebarTheme,
    pub(super) art: Vec<SpriteInstance>,
    pub(super) controls: Vec<SpriteInstance>,
    pub(super) texts: Vec<crate::render::shell_text::ShellTextDraw>,
}

impl<'a> InGamePaint<'a> {

    pub(super) fn new(
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &'a FrontendState,
        match_state: &'a MatchState,
        persistence: &PersistenceState,
    ) -> Self {
        let shell =
            current_in_game_shell_layout(platform, renderer, frontend, match_state, persistence)
                .expect("active-game shell geometry");
        let atlas =
            crate::app::presentation::sidebar_render::current_sidebar_chrome(frontend, match_state)
                .expect("active-game shell art");
        InGamePaint {
            atlas,
            shell,
            theme: crate::app::presentation::sidebar_render::current_sidebar_theme(
                frontend,
                match_state,
            ),
            art: background_instances(renderer, frontend, match_state, atlas, &shell),
            controls: Vec::new(),
            texts: Vec::new(),
        }
    }

    pub(super) fn finish(self, label: &'static str) -> InGameShellFrame {
        InGameShellFrame {
            art: self.art,
            controls: self.controls,
            texts: self.texts,
            label,
        }
    }

    pub(super) fn screen(&self) -> RectPx {
        RectPx::new(0, 0, self.shell.width, self.shell.height)
    }

    pub(super) fn side_buttons(&self) -> super::gui_paint::SideButtons {
        super::gui_paint::SideButtons {
            frames: self.atlas.in_game_shell.buttons,
            theme: self.theme,
            clip: self.screen(),
        }
    }

    pub(super) fn nodes(
        &mut self,
        ime: &ImeState,
        bit_font: &BitFont,
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        ui: &DialogController,
        ids: &[u16],
        style: super::gui_paint::GuiStyle<'_>,
    ) {
        if let Some(root) = ui.top_id().and_then(|dialog| ui.root_in(dialog)) {
            self.nodes_in(
                ime,
                bit_font,
                frontend,
                match_state,
                process_assets,
                ui.gui(),
                root,
                ids,
                style,
            );
        }
    }

    pub(super) fn nodes_in(
        &mut self,
        ime: &ImeState,
        bit_font: &BitFont,
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        gui: &jimao_gui::Gui,
        root: jimao_gui::NodeId,
        ids: &[u16],
        style: super::gui_paint::GuiStyle<'_>,
    ) {
        let atlas = frontend.skirmish_shell_chrome.as_ref();

        let (controls, texts) = (
            std::mem::take(&mut self.controls),
            std::mem::take(&mut self.texts),
        );
        let mut paint = HudPaint::from_lane(Material::Controls, controls, texts);
        let scale = crate::ui::shell::geom::RETAIL_SCALE;
        for node in ids
            .iter()
            .filter_map(|id| gui.find_id(root, i32::from(*id)))
        {
            super::gui_paint::paint_gui_into(
                &mut paint,
                ime,
                bit_font,
                frontend,
                match_state,
                process_assets,
                atlas,
                gui,
                node,
                scale,
                &[],
                style,
            );
        }

        paint.drain_lane(Material::Side, &mut self.art);
        self.controls = paint.take_lane(Material::Controls);
        self.texts = std::mem::take(&mut paint.texts);
    }
}

pub(super) fn paint_dialog(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    dialog: &InGameDialog,
    extras: impl FnOnce(&mut InGamePaint<'_>, &DialogController),
) -> InGameShellFrame {
    use crate::ui::shell::in_game_shell::{FOOTER, TITLE};
    let ui = (dialog.ui)(&match_state.match_presentation).expect("the open dialog's controls");
    let mut paint = InGamePaint::new(platform, renderer, frontend, match_state, persistence);
    let (lower, (key, fallback)) = dialog.lower;
    let under = dialog.help_under_held.then(|| {
        in_game_shell_cursor(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
        )
    });
    let text_of = |id: i32| -> Option<String> {
        match u16::try_from(id).ok()? {
            TITLE => dialog
                .title
                .map(|(key, fallback)| process_assets.csf_label(key, fallback)),
            FOOTER => crate::app::input::dialog_page::help(ui, under)
                .map(|key| process_assets.csf_label(key, (dialog.help_fallback)(key))),
            _ => Some(process_assets.csf_label(key, fallback)),
        }
    };
    let style = super::gui_paint::GuiStyle {
        buttons: super::gui_paint::ButtonArt::Side,
        side: Some(paint.side_buttons()),
        text_of: Some(&text_of),
        ..Default::default()
    };
    let (ime, bit_font) = (&platform.ime, &renderer.bit_font);
    paint.nodes(
        ime,
        bit_font,
        frontend,
        match_state,
        process_assets,
        ui,
        &[lower, TITLE],
        style,
    );
    extras(&mut paint, ui);
    paint.nodes(
        ime,
        bit_font,
        frontend,
        match_state,
        process_assets,
        ui,
        &[FOOTER],
        style,
    );
    paint.finish(dialog.label)
}

fn push_art_scaled(
    out: &mut Vec<SpriteInstance>,
    entry: SidebarChromeEntry,
    rect: RectPx,
    clip: RectPx,
) {
    let x = rect.x.max(clip.x);
    let y = rect.y.max(clip.y);
    let right = (rect.x + rect.w).min(clip.x + clip.w);
    let bottom = (rect.y + rect.h).min(clip.y + clip.h);
    if right <= x || bottom <= y {
        return;
    }
    let sx = entry.uv_size[0] / rect.w as f32;
    let sy = entry.uv_size[1] / rect.h as f32;
    out.push(SpriteInstance {
        position: [x as f32, y as f32],
        size: [(right - x) as f32, (bottom - y) as f32],
        uv_origin: [
            entry.uv_origin[0] + (x - rect.x) as f32 * sx,
            entry.uv_origin[1] + (y - rect.y) as f32 * sy,
        ],
        uv_size: [(right - x) as f32 * sx, (bottom - y) as f32 * sy],
        tint: [1.0; 3],
        alpha: 1.0,
        depth: 0.0006,
        ..Default::default()
    });
}

fn wide_picture<'a>(
    renderer: &RendererState,
    frontend: &'a FrontendState,
    match_state: &MatchState,
    shell: &InGameShellGeometry,
) -> Option<(&'a MovieBackdrop, RectPx)> {
    if !frontend.wide_menus || shell.width * 3 <= shell.height * 4 {
        return None;
    }
    let theme = crate::app::presentation::sidebar_render::current_sidebar_theme(
        frontend,
        match_state,
    );
    let pictures = &frontend.in_game_pictures;
    let page = WidePage::in_game(theme);
    let picture = pictures.own(&renderer.gpu, &renderer.batch_renderer, page)?;
    Some((picture, shell.layout.with_battlefield_background().background))
}

pub(crate) fn prepare_in_game_pictures(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &MatchState,
    settings_dir: Option<&std::path::Path>,
) {
    let folder = frontend
        .wide_menus
        .then(|| crate::render::movie_backdrop::picture_folder(settings_dir));
    frontend.in_game_pictures =
        crate::render::movie_backdrop::PlayerPictures::new(folder.flatten());
    let theme =
        crate::app::presentation::sidebar_render::current_sidebar_theme(frontend, match_state);
    let page = WidePage::in_game(theme);
    let _ = (frontend.in_game_pictures).own(&renderer.gpu, &renderer.batch_renderer, page);
}

pub(super) fn background_instances(
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    atlas: &SidebarChromeAtlas,
    shell: &InGameShellGeometry,
) -> Vec<SpriteInstance> {
    let pictured = wide_picture(renderer, frontend, match_state, shell).is_some();
    shell_art_instances(atlas, shell.layout, shell.width, shell.height, pictured)
}

fn shell_art_instances(
    atlas: &SidebarChromeAtlas,
    layout: InGameShellLayout,
    width: i32,
    height: i32,
    pictured: bool,
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    let screen = RectPx::new(0, 0, width, height);
    let background = match width {
        640 => atlas.background_small,
        800 => atlas.background_medium,
        _ => atlas.background_large,
    };

    if let Some(entry) = background.filter(|_| !pictured) {
        push_art_scaled(&mut out, entry, layout.background, screen);
    }
    for (part, rect) in [
        (SidebarPart::Credits, layout.credits),
        (SidebarPart::Top, layout.top),
        (SidebarPart::Radar, layout.radar),
        (SidebarPart::Middle, layout.side1),
    ] {
        if let Some(entry) = atlas.art(part, ArtKey::Art, 0) {
            push_art(&mut out, entry, rect, screen);
        }
    }
    if let Some(tile) = atlas.in_game_shell.panel_tile {
        for row in 0..layout.side2_count {
            push_art(
                &mut out,
                tile,
                layout.side2.translate(0, row * layout.side2.h),
                screen,
            );
        }
    }
    for (key, rect) in [
        (ArtKey::EndArt, layout.side3),
        (ArtKey::FootArt, layout.addon),
    ] {
        if let Some(entry) = atlas.art(SidebarPart::Cameos, key, 0) {
            push_art(&mut out, entry, rect, screen);
        }
    }

    if let Some(entry) = atlas.command_bar.spacer {
        let strip = layout.bottom_clip;
        let cap_x = (layout.closed_left_cap.x - layout.bottom_spacer.x).max(0) as u32;
        let pieces = spacer_pieces(cap_x, entry.pixel_size[0] as u32);
        for piece in pieces.into_iter().flatten() {
            let rect = RectPx::new(
                layout.bottom_spacer.x + piece.x as i32,
                layout.bottom_spacer.y,
                piece.w as i32,
                layout.bottom_spacer.h,
            );
            let columns = entry.columns(piece.source_x as f32, piece.source_w as f32);
            push_art_scaled(&mut out, columns, rect, strip);
        }
    }

    if let Some(entry) = atlas.command_bar.left_cap[2] {
        push_art(&mut out, entry, layout.closed_left_cap, screen);
    }
    if let Some(entry) = atlas.command_bar.right_cap {
        push_art(&mut out, entry, layout.right_cap, screen);
    }
    out
}

pub(super) struct InGameShellFrame {
    pub art: Vec<SpriteInstance>,
    pub controls: Vec<SpriteInstance>,
    pub texts: Vec<crate::render::shell_text::ShellTextDraw>,
    pub label: &'static str,
}

pub(super) fn render_in_game_shell_frame(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: InGameShellFrame,
) -> anyhow::Result<()> {
    render_shell_frame(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        encoder,
        destination,
        frame,
        ShellFrameArt::Sidebar,
        ShellFrameOverlay::default(),
        ShellFrameCursor::Visible,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShellFrameArt {
    Sidebar,
    Launcher,

    Retained,

    Clear,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShellFrameCursor {
    Visible,
    Hidden,
}

#[derive(Default)]
pub(super) struct ShellFrameOverlay {

    pub wide_background: Option<(WidePage, [RectPx; 2])>,

    pub preview: Option<SpriteInstance>,
    pub controls: Vec<SpriteInstance>,
    pub texts: Vec<crate::render::shell_text::ShellTextDraw>,

    pub smooth_art: bool,
}

pub(super) fn render_shell_frame(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    frame: InGameShellFrame,
    art: ShellFrameArt,
    overlay: ShellFrameOverlay,
    cursor_policy: ShellFrameCursor,
) -> anyhow::Result<()> {
    let width = renderer.render_width(&frontend.screen);
    let height = renderer.render_height(&frontend.screen);
    let window_raster = Some(renderer.bit_font.raster())
        .filter(|raster| *raster != crate::render::bit_font::TextRaster::NATIVE);
    let sidebar_frame = matches!(art, ShellFrameArt::Sidebar).then(|| {
        crate::app::state::sidebar_frame(
            platform,
            persistence,
            renderer,
            &frontend.screen,
            &match_state.match_presentation.sidebar_layout_spec,
        )
    });
    let (shell_width, shell_height) =
        sidebar_frame.map_or((width, height), |frame| frame.layout_size());
    if let Some(frame) = sidebar_frame {

        let gpu = &renderer.gpu;
        let surface = renderer.in_game_shell_surface.get_or_insert_with(|| {
            ScaledSurface::new(
                &gpu.device,
                "In-Game Shell Surface",
                gpu.surface_format,
                (width, height),
                Some(wgpu::TextureFormat::Depth32Float),
            )
        });
        surface.resize(&gpu.device, (width, height));
        surface.place(
            &gpu.queue,
            frame.layout_origin(),
            frame.scale(),
            frame.is_sharp(),
        );
    }

    let cursor_raster = window_raster.map(|_| {
        crate::app::presentation::window_ui::dialog_raster(
            renderer,
            &frontend.screen,
            &match_state.input,
        )
        .unwrap_or(crate::render::bit_font::TextRaster::NATIVE)
    });
    let cursor: Vec<_> = match cursor_policy {
        ShellFrameCursor::Visible => crate::app::frontend::shell_pass::software_cursor(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
            super::SHELL_CURSOR_DEPTH,
        )
        .map(|(_, instance)| cursor_raster.map_or(instance, |raster| raster.quad(instance)))
        .into_iter()
        .collect(),
        ShellFrameCursor::Hidden => Vec::new(),
    };
    let background_texture = match art {
        ShellFrameArt::Sidebar => Some(
            &crate::app::presentation::sidebar_render::current_sidebar_chrome(
                frontend,
                match_state,
            )
            .expect("active side art")
            .texture,
        ),
        ShellFrameArt::Launcher => Some(
            &frontend
                .skirmish_shell_chrome
                .as_ref()
                .expect("launcher art")
                .texture,
        ),
        ShellFrameArt::Retained | ShellFrameArt::Clear => None,
    };
    let control_atlas = frontend.skirmish_shell_chrome.as_ref();
    let InGameShellFrame {
        art: instances,
        controls,
        texts,
        label,
    } = frame;
    let batch = &renderer.batch_renderer;
    let gpu = &renderer.gpu;

    batch.update_camera(
        gpu,
        width as f32,
        height as f32,
        0.0,
        0.0,
        1.0,
        crate::render::batch::DepthAxis::NONE,
    );
    let wide_background = overlay
        .wide_background
        .and_then(|(page, [beside_panel, screen])| {
            let atlas = control_atlas?;
            let picture = atlas.wide_pictures.get(gpu, batch, page);
            let blurred = atlas.wide_shell_background.as_ref();
            picture
                .map(|picture| (beside_panel, picture))
                .or(blurred.map(|background| (screen, background)))
        })
        .and_then(|(area, background)| {
            let instance = background.instance(area, super::SHELL_PARENT_BACKGROUND_DEPTH);
            Some((background, batch.create_instance_buffer(gpu, &[instance])?))
        });
    let in_game = (sidebar_frame.as_ref())
        .and_then(|_| {
            current_in_game_shell_layout(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            )
        })
        .and_then(|shell| {
            let (picture, area) = wide_picture(renderer, frontend, match_state, &shell)?;
            let quads = picture.framed(area, super::SHELL_PARENT_BACKGROUND_DEPTH);
            Some((picture, batch.create_instance_buffer(gpu, &quads)?))
        });
    let wide_background = in_game.or(wide_background);
    let background_buffer = batch.create_instance_buffer(gpu, &instances);
    let control_buffer = batch.create_instance_buffer(gpu, &controls);
    let preview_buffer = overlay
        .preview
        .as_ref()
        .and_then(|instance| batch.create_instance_buffer(gpu, &[*instance]));
    let text_buffers: Vec<_> = texts
        .iter()
        .map(|d| batch.create_instance_buffer(gpu, &d.instances))
        .collect();

    let overlay_buffer = match window_raster {
        Some(raster) => {
            let controls: Vec<_> = overlay
                .controls
                .iter()
                .map(|quad| raster.quad(*quad))
                .collect();
            batch.create_instance_buffer(gpu, &controls)
        }
        None => batch.create_instance_buffer(gpu, &overlay.controls),
    };
    let overlay_text_buffers: Vec<_> = overlay
        .texts
        .iter()
        .map(|d| batch.create_instance_buffer(gpu, &d.instances))
        .collect();
    let cursor_buffer = batch.create_instance_buffer(gpu, &cursor);
    let cursor_texture = match_state
        .match_presentation
        .software_cursor
        .as_ref()
        .and_then(|c| c.get(crate::app::types::CursorId::Default))
        .and_then(|s| s.frames.first())
        .map(|f| &f.texture);
    let source = renderer.shell_surface_presenter.source_render_view();
    let shell_surface = sidebar_frame.and(renderer.in_game_shell_surface.as_ref());
    let (color, depth) = match shell_surface {
        Some(surface) => (surface.color_view(), surface.depth_view()),
        None => (&source, &renderer.depth_view),
    };
    let color_load = match art {
        ShellFrameArt::Retained => wgpu::LoadOp::Load,
        _ => wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    };
    let mut pass = begin_shell_pass(encoder, label, color, depth, color_load, CLEAR_DEPTH);

    pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
    if let Some((background, (buffer, count))) = &wide_background {
        batch.draw_with_buffer_passthrough(
            &mut pass,
            background.batch_texture(),
            buffer,
            *count,
        );
    }
    if let (Some((buffer, count)), Some(background_texture)) =
        (&background_buffer, background_texture)
    {
        batch.draw_chrome(
            &mut pass,
            background_texture,
            buffer,
            *count,
            overlay.smooth_art,
        );
    }
    if let (Some((buffer, count)), Some(preview)) =
        (&preview_buffer, frontend.skirmish_preview_texture.as_ref())
    {
        batch.draw_with_buffer_passthrough(&mut pass, &preview.texture, buffer, *count);
    }
    if let (Some((buffer, count)), Some(control_atlas)) = (&control_buffer, control_atlas) {
        batch.draw_chrome(
            &mut pass,
            &control_atlas.texture,
            buffer,
            *count,
            overlay.smooth_art,
        );
    }
    if window_raster.is_none() {
        crate::render::shell_text::draw_clipped(
            &mut pass,
            batch,
            renderer.bit_font.atlas(),
            &texts,
            &text_buffers,
            (shell_width, shell_height),
        );
    }
    pass.set_scissor_rect(0, 0, shell_width, shell_height);
    if let (Some((buffer, count)), Some(atlas), None) =
        (&overlay_buffer, control_atlas, window_raster)
    {
        batch.draw_chrome(
            &mut pass,
            &atlas.texture,
            buffer,
            *count,
            overlay.smooth_art,
        );
    }
    if window_raster.is_none() {
        crate::render::shell_text::draw_clipped(
            &mut pass,
            batch,
            renderer.bit_font.atlas(),
            &overlay.texts,
            &overlay_text_buffers,
            (shell_width, shell_height),
        );
    }
    drop(pass);
    if let Some(surface) = shell_surface {
        let mut pass = begin_shell_pass(
            encoder,
            label,
            &source,
            &renderer.depth_view,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            CLEAR_DEPTH,
        );
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        surface.draw(&mut pass, None, [0, 0, width, height]);
    }
    let presenter = &renderer.shell_surface_presenter;
    if matches!(art, ShellFrameArt::Sidebar | ShellFrameArt::Launcher) {
        presenter.stage_cursor_free_composition(
            &renderer.retail_screenshot_frame_cache,
            &gpu.device,
            encoder,
            (width, height),
        );
    }
    if let (Some((buffer, count)), Some(texture), None) =
        (&cursor_buffer, cursor_texture, window_raster)
    {
        let mut pass = begin_shell_pass(
            encoder,
            "Shell cursor after retained composition",
            &source,
            &renderer.depth_view,
            wgpu::LoadOp::Load,
            wgpu::LoadOp::Load,
        );
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        batch.draw_with_buffer_passthrough(&mut pass, texture, buffer, *count);
    }
    match renderer.match_zoom_pass(&frontend.screen) {
        Some(zoom) => {
            presenter.encode_present(encoder, zoom.color_texture());
            zoom.draw(encoder, &destination.create_view(&Default::default()));
        }
        None => presenter.encode_present(encoder, destination),
    }
    if let Some(raster) = window_raster {
        let view = destination.create_view(&Default::default());
        let mut pass = renderer.window_ui.begin_pass(renderer, encoder, &view);
        let atlas = renderer.bit_font.atlas();
        for (draw, buffer) in texts.iter().zip(&text_buffers) {
            if let Some((buffer, count)) = buffer {
                pass.draw(atlas, buffer, *count, draw.scissor);
            }
        }
        if let (Some((buffer, count)), Some(control_atlas)) = (&overlay_buffer, control_atlas) {
            let shell = crate::render::shell_text::ScissorRect::of(
                crate::render::shell_text::TextRect {
                    x: 0,
                    y: 0,
                    w: shell_width,
                    h: shell_height,
                },
                raster,
            );
            pass.draw(&control_atlas.texture, buffer, *count, shell);
        }
        for (draw, buffer) in overlay.texts.iter().zip(&overlay_text_buffers) {
            if let Some((buffer, count)) = buffer {
                pass.draw(atlas, buffer, *count, draw.scissor);
            }
        }
        if let (Some((buffer, count)), Some(texture)) = (&cursor_buffer, cursor_texture) {
            let frame = crate::app::presentation::window_ui::frame_rect(
                renderer,
                &frontend.screen,
                &match_state.input,
            );
            pass.draw_cursor(texture, buffer, *count, frame);
        }
        let draws = pass.end();
        renderer.window_ui.keep(draws);
    }
    Ok(())
}

const CLEAR_DEPTH: wgpu::LoadOp<f32> = wgpu::LoadOp::Clear(1.0);

fn begin_shell_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &'static str,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    color_load: wgpu::LoadOp<wgpu::Color>,
    depth_load: wgpu::LoadOp<f32>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: color_load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: depth_load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    #[test]
    fn scaled_background_samples_its_whole_canvas_over_the_battlefield() {
        let entry = SidebarChromeEntry {
            uv_origin: [0.25, 0.5],
            uv_size: [0.5, 0.25],
            pixel_size: [856.0, 736.0],
        };
        let mut out = Vec::new();
        let battlefield = RectPx::new(0, 0, 953, 709);
        push_art_scaled(&mut out, entry, battlefield, RectPx::new(0, 0, 1121, 741));
        let [sprite] = out.as_slice() else {
            panic!("one background sprite, got {}", out.len());
        };
        assert_eq!((sprite.position, sprite.size), ([0.0; 2], [953.0, 709.0]));
        assert_eq!(sprite.uv_origin, entry.uv_origin);
        for (uv, expected) in sprite.uv_size.into_iter().zip(entry.uv_size) {
            assert!((uv - expected).abs() < 1e-6, "{uv} != {expected}");
        }
    }
}
