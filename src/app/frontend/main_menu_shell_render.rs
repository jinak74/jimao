use crate::util::time::{Duration, Instant};


use crate::app::BUILD_STAMP;
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::app::frontend::state::FrontendState;
use crate::app::mods::Mods;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::render::batch::SpriteInstance;
use crate::render::bink_movie::BinkMovieSurface;
use crate::render::main_menu_shell_chrome::MainMenuShellChromeAtlas;
use crate::render::movie_backdrop::{MovieBackdrop, WidePage, beside_panel};
use crate::render::shell_paint::{
    self, MOVIE_DEPTH, PaintLabel, SHELL_TEXT_RGB_ENABLED,
};
use crate::render::shell_text_reveal::PathAReveal;
use crate::ui::main_menu_shell::{MAIN_MENU_PAGE, MainMenuMovieBase, MainMenuShellLayout};
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::menu_page::MenuPageLayout;
use crate::ui::shell::static_reveal::Kind1RevealWindow;




#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ra2tsDialogOwner {
    MainMenu0xE2,
    MoviesAndCredits0x101,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ra2tsMovieSessionIdentity {
    owner: Ra2tsDialogOwner,
    base: MainMenuMovieBase,
    yr_original_style: bool,
}

impl Ra2tsMovieSessionIdentity {
    const fn new(
        owner: Ra2tsDialogOwner,
        base: MainMenuMovieBase,
        yr_original_style: bool,
    ) -> Self {
        Self {
            owner,
            base,
            yr_original_style,
        }
    }

    pub(crate) const fn owner(self) -> Ra2tsDialogOwner {
        self.owner
    }

    pub(crate) const fn base(self) -> MainMenuMovieBase {
        self.base
    }
}

fn ra2ts_movie_session_is_reusable(
    movie_loaded: bool,
    active_identity: Option<Ra2tsMovieSessionIdentity>,
    requested_identity: Ra2tsMovieSessionIdentity,
) -> bool {
    movie_loaded && active_identity == Some(requested_identity)
}

#[derive(Default)]
pub(crate) struct MenuMovieClock {
    last_paint: Option<Instant>,
}

impl MenuMovieClock {

    pub(crate) fn pause(&mut self) {
        self.last_paint = None;
    }

    fn elapsed(&mut self, now: Instant, playing: bool) -> Option<Duration> {
        if !playing {
            self.pause();
            return None;
        }
        self.last_paint.replace(now).map(|last| now - last)
    }
}

pub(crate) fn clear_ra2ts_movie_session(frontend: &mut FrontendState) {
    frontend.main_menu_movie = None;
    frontend.main_menu_movie_identity = None;
    frontend.main_menu_movie_clock.pause();
}

pub(crate) fn main_menu_title_text(process_assets: &ProcessAssets) -> std::borrow::Cow<'_, str> {
    process_assets.csf_text(MAIN_MENU_PAGE.title_key).into()
}

fn main_menu_has_backdrop(frontend: &FrontendState) -> bool {
    frontend
        .shell_message_box
        .as_ref()
        .is_some_and(|message_box| !message_box.keeps_page())
        || frontend.quit_cascade.is_some()
}

pub(crate) fn shell_reveal_path_a(window: Kind1RevealWindow) -> PathAReveal {
    PathAReveal {
        count: window.count,
        range: window.range,
        base_rgb: [255, 255, 0],
        highlight_rgb: [255, 255, 255],
    }
}

fn version_labels(mods: &Mods, layout: &MainMenuShellLayout) -> Vec<PaintLabel<'static>> {
    let version_rect = RectPx {
        y: layout.tooltip_line.y,
        ..layout.version_line
    };
    let mut out = vec![PaintLabel {
        text: BUILD_STAMP.into(),
        rect: version_rect,
        align: ShellAlign::H_CENTER,
        rgb: SHELL_TEXT_RGB_ENABLED,
        path_a_reveal: None,
    }];

    if let Some(active) = mods.active.as_ref() {

        let gap = layout.tooltip_line.x - layout.lower_strip.x;
        let left = layout.tooltip_line.x + layout.tooltip_line.w;
        let width = layout.right_panel.top.x - gap - left;
        if width > 0 {
            out.push(PaintLabel {
                text: crate::i18n::tr_fill("JIM:MainMenuMod", &[("mod", &active.title)]).into(),
                rect: RectPx::new(left, version_rect.y, width, version_rect.h),
                align: ShellAlign::H_RIGHT,
                rgb: SHELL_TEXT_RGB_ENABLED,
                path_a_reveal: None,
            });
        }
    }
    out
}

pub(crate) fn shell_parent_background_instances(
    atlas: &MainMenuShellChromeAtlas,
    screen_w: i32,
    screen_h: i32,
    scale: crate::ui::shell::geom::ShellScale,
) -> Vec<SpriteInstance> {
    let (entry, (x, y)) = match scale.is_unscaled() {
        true if screen_w == 640 => (
            atlas.parent_background_640_mnscrns,
            crate::ui::shell::geom::dialog_origin(screen_w, screen_h),
        ),
        true => (
            atlas.parent_background_large_mnscrnl,
            crate::ui::shell::geom::dialog_origin(screen_w, screen_h),
        ),
        false => (atlas.parent_background_large_mnscrnl, (0, 0)),
    };
    let mut out = Vec::new();
    if let Some(entry) = entry {
        let depth = shell_paint::PARENT_BACKGROUND_DEPTH;
        shell_paint::push_entry_scaled(&mut out, entry, x, y, scale, depth);
    }
    out
}

pub(crate) fn push_family_list_backing(
    out: &mut Vec<SpriteInstance>,
    atlas: &MainMenuShellChromeAtlas,
    (screen_w, screen_h): (i32, i32),
    scale: crate::ui::shell::geom::ShellScale,
    window: RectPx,
    bar: Option<RectPx>,
) {
    let backgrounds = match scale.is_unscaled() && screen_w == 640 {
        true => (
            atlas.parent_background_640_mnscrns,
            atlas.parent_background_640_mnscrns_list,
        ),
        false => (
            atlas.parent_background_large_mnscrnl,
            atlas.parent_background_large_mnscrnl_list,
        ),
    };
    push_list_backing(out, backgrounds, (screen_w, screen_h), scale, window, bar);
}

pub(crate) fn push_list_backing(
    out: &mut Vec<SpriteInstance>,
    (plain, dark): (
        Option<crate::render::main_menu_shell_chrome::MainMenuShellChromeEntry>,
        Option<crate::render::main_menu_shell_chrome::MainMenuShellChromeEntry>,
    ),
    (screen_w, screen_h): (i32, i32),
    scale: crate::ui::shell::geom::ShellScale,
    window: RectPx,
    bar: Option<RectPx>,
) {

    let back = shell_paint::PARENT_BACKGROUND_DEPTH;
    let mut push =
        |entry: Option<crate::render::main_menu_shell_chrome::MainMenuShellChromeEntry>,
         rect: RectPx,
         depth: f32| {
            let Some(entry) = entry else {
                return;
            };
            if scale.is_unscaled() {
                let origin = crate::ui::shell::geom::dialog_origin(screen_w, screen_h);
                shell_paint::push_entry_crop(out, entry, origin, rect, depth);
            } else {
                let (w, h) = entry.native_size();
                let area = scale.scale_rect(RectPx::new(0, 0, w, h));
                shell_paint::push_entry_window_crop(out, entry, area, rect, depth);
            }
        };
    let interior = RectPx::new(window.x + 1, window.y + 1, window.w - 1, window.h - 1);
    push(dark, interior, back - 0.00001);
    if let Some(bar) = bar {
        let track = jimao_gui::shell::list::scrollbar_interior(bar);
        push(plain, track, back - 0.00002);
    }
}

pub(crate) fn movie_draw(
    main_menu_movie: &Option<BinkMovieSurface>,
    rect: RectPx,
) -> Option<TexturedDraw<'_>> {
    let movie = main_menu_movie.as_ref()?;
    Some(TexturedDraw {
        texture: movie.batch_texture(),
        instances: vec![SpriteInstance {
            position: [rect.x as f32, rect.y as f32],
            size: [rect.w as f32, rect.h as f32],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            depth: MOVIE_DEPTH,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        }],
    })
}

fn wide_picture<'a>(
    renderer: &RendererState,
    frontend: &'a FrontendState,
    page: WidePage,
) -> Option<&'a MovieBackdrop> {
    let atlas = frontend.skirmish_shell_chrome.as_ref()?;
    let pictures = &atlas.wide_pictures;
    pictures.get(&renderer.gpu, &renderer.batch_renderer, page)
}

pub(super) fn sync_wide_backdrop(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    layout: &MenuPageLayout,
    page: WidePage,
) {
    let blurred = layout.is_wide() && wide_picture(renderer, frontend, page).is_none();
    if let Some(movie) = frontend.main_menu_movie.as_mut() {
        movie.show_backdrop(&renderer.gpu, &renderer.batch_renderer, blurred);
    }
}

pub(super) fn wide_backdrop_draws<'a>(
    renderer: &RendererState,
    frontend: &'a FrontendState,
    layout: &MenuPageLayout,
    page: WidePage,
) -> Option<Vec<TexturedDraw<'a>>> {
    if !layout.is_wide() {
        return None;
    }
    let depth = shell_paint::WIDE_BACKDROP_DEPTH;
    let blurred = || {
        let beside_panel = RectPx {
            x: 0,
            w: layout.right_panel.top.x,
            ..layout.movie
        };
        let backdrop = frontend.main_menu_movie.as_ref()?.backdrop()?;
        Some((backdrop, vec![backdrop.instance(beside_panel, depth)]))
    };
    let shown = wide_picture(renderer, frontend, page)
        .map(|picture| {
            let quads = picture.around_movie(layout.screen, layout.movie, depth);
            (picture, quads)
        })
        .or_else(blurred);
    let draw = shown.map(|(backdrop, instances)| TexturedDraw {
        texture: backdrop.batch_texture(),
        instances,
    });
    Some(draw.into_iter().collect())
}

pub(super) fn wide_still_draws<'a>(
    renderer: &RendererState,
    frontend: &'a FrontendState,
    layout: &MenuPageLayout,
    page: WidePage,
) -> Option<Vec<TexturedDraw<'a>>> {
    if !layout.is_wide() {
        return None;
    }
    let blurred = || {
        let campaign = || frontend.campaign_art.as_ref()?.wide_background.as_ref();
        let own = match page {
            WidePage::Campaign | WidePage::CampaignRa2 => campaign(),
            _ => None,
        };
        let atlas = frontend.skirmish_shell_chrome.as_ref()?;
        let background = own.or(atlas.wide_shell_background.as_ref())?;
        Some((background, layout.screen))
    };
    let area = beside_panel(layout.right_panel.top.x, layout.scale);
    let draw = wide_picture(renderer, frontend, page)
        .map(|picture| (picture, area))
        .or_else(blurred)
        .map(|(background, area)| TexturedDraw {
            texture: background.batch_texture(),
            instances: vec![background.instance(area, shell_paint::WIDE_BACKDROP_DEPTH)],
        });
    Some(draw.into_iter().collect())
}

pub(super) fn wide_list_backing(
    frontend: &FrontendState,
    window: RectPx,
) -> Option<TexturedDraw<'_>> {
    wide_grounds(frontend, &[window])
}

pub(super) fn wide_grounds<'a>(
    frontend: &'a FrontendState,
    windows: &[RectPx],
) -> Option<TexturedDraw<'a>> {
    let atlas = frontend.skirmish_shell_chrome.as_ref()?;
    let pixel = atlas.white_pixel?;
    let depth = shell_paint::PARENT_BACKGROUND_DEPTH;
    let shade = |&window: &RectPx| shell_paint::wide_list_shade(pixel, window, depth);
    Some(TexturedDraw {
        texture: &atlas.texture,
        instances: windows.iter().map(shade).collect(),
    })
}
