use super::state::{HAS_EDITION_SWITCH, MAIN_MENU_DIALOG, MainMenuControlId, SWITCH_EDITION};
use crate::ui::shell::descriptor::{AnchorRule, HEADING_ANCHOR, MONITOR_ANCHOR};
use crate::ui::shell::geom::SDBTNANM_CELL_W_NARROW;
pub use crate::ui::shell::geom::{RIGHT_PANEL_TILE_H, RIGHT_PANEL_WIDTH};
pub use crate::ui::shell::geom::{RectPx, RightPanelRects};
pub use crate::ui::shell::geom::{SHELL_BASE_H, SHELL_BASE_W};
use crate::ui::shell::geom::{
    ScaledRects, ShellScale, dlu_rect, lower_strip_rect, right_panel_rects,
};
use crate::ui::shell::layout::Placer;
use crate::ui::shell::menu_page::{
    MenuPageButtonRect, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec,
};

pub const RA2TS_L_W: i32 = 632;
pub const RA2TS_L_H: i32 = 570;
pub const RA2TS_S_W: i32 = 472;
pub const RA2TS_S_H: i32 = 450;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainMenuMovieBase {
    Ra2tsS,
    Ra2tsL,
}

impl MainMenuMovieBase {
    pub const fn asset_name(self) -> &'static str {
        match self {
            Self::Ra2tsS => "ra2ts_s.bik",
            Self::Ra2tsL => "ra2ts_l.bik",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainMenuButtonRect {
    pub id: MainMenuControlId,
    pub rect: RectPx,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainMenuShellLayout {

    pub scale: ShellScale,
    pub screen: RectPx,
    pub movie_base: MainMenuMovieBase,
    pub movie: RectPx,
    pub title: RectPx,

    pub version_line: RectPx,

    pub tooltip_line: RectPx,

    pub warning_monitor: RectPx,

    pub buttons: Vec<MainMenuButtonRect>,
    pub right_panel: RightPanelRects,
    pub lower_strip: RectPx,
}

fn movie_origin(screen_w: i32, screen_h: i32) -> (i32, i32) {
    let x = if screen_w <= SHELL_BASE_W {
        0
    } else {
        (screen_w - SHELL_BASE_W) / 2
    };
    let y = if screen_h <= SHELL_BASE_H {
        0
    } else {
        (screen_h - SHELL_BASE_H) / 2
    };
    (x, y)
}

pub fn movie_base_for_screen_width(screen_w: u32) -> MainMenuMovieBase {
    if screen_w == 640 {
        MainMenuMovieBase::Ra2tsS
    } else {
        MainMenuMovieBase::Ra2tsL
    }
}

fn tooltip_line_rect(screen_w: i32, screen_h: i32) -> RectPx {
    crate::ui::shell::layout::status_line_rect(RectPx::new(2, 355, 303, 12), screen_w, screen_h)
}

fn version_line_rect(screen_w: i32, right_panel: RightPanelRects) -> RectPx {
    let base = dlu_rect(425, 357, 108, 10);
    let ctrl_w = base.w + 1;
    let ctrl_h = base.h + 1;
    let inset = (RIGHT_PANEL_WIDTH - ctrl_w) / 2;
    let delta_x = if screen_w > SHELL_BASE_W {
        (screen_w - SHELL_BASE_W) / 2
    } else {
        0
    };
    let x = screen_w - inset - ctrl_w - delta_x;
    let cap_bottom = right_panel.bottom.y + right_panel.bottom.h;
    let y = cap_bottom - ctrl_h;
    RectPx::new(x, y, ctrl_w, ctrl_h)
}

const BUTTON_CELL_W: i32 = SDBTNANM_CELL_W_NARROW;

pub const MAIN_MENU_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: MAIN_MENU_DIALOG,
    title_key: "GUI:MainMenu",
    stacked: &[
        MenuPageButtonSpec::new(
            0x0683,
            125,
            "GUI:SinglePlayer",
            "STT:MainButtonSinglePlayer",
        )
        .returning(1),
        MenuPageButtonSpec::new(0x0684, 152, "JIM:OnlineTitle", "JIM:OnlineHelp").returning(2),
        MenuPageButtonSpec::new(0x0578, 179, "GUI:Network", "STT:MainButtonNetwork").returning(3),
        MenuPageButtonSpec::new(0x0686, 206, "GUI:MoviesAndCredits", "STT:MainButtonMovies")
            .returning(4),
        MenuPageButtonSpec::new(0x055C, 233, "GUI:Options", "STT:MainButtonOptions").returning(5),
    ],
    back: MenuPageButtonSpec::new(0x03EE, 330, "GUI:ExitGame", "STT:MainButtonExitGamemd")
        .returning(6),
};

fn edition_button(ra2: bool) -> MenuPageButtonSpec {
    let key = if ra2 {
        "JIM:SwitchToYR"
    } else {
        "JIM:SwitchToRA2"
    };
    MenuPageButtonSpec::new(SWITCH_EDITION, 0, key, "JIM:SwitchEditionHelp")
}

pub(crate) fn nodes(ra2: bool) -> jimao_gui::NodeSpec {
    use jimao_gui::{NodeKind, NodeSpec};
    NodeSpec::new(NodeKind::Dialog).children(
        MAIN_MENU_PAGE
            .stacked
            .iter()
            .copied()
            .chain(HAS_EDITION_SWITCH.then(|| edition_button(ra2)))
            .chain([MAIN_MENU_PAGE.back])
            .map(|button| button.node()),
    )
}

pub(crate) fn retail_column_fits(screen_w: i32, screen_h: i32) -> bool {
    !HAS_EDITION_SWITCH
        || right_panel_rects(screen_w, screen_h).tile_count
            >= MAIN_MENU_PAGE.stacked.len() as i32 + 2
}

pub fn compute_layout(screen_w: u32, screen_h: u32) -> MainMenuShellLayout {
    let screen_w = screen_w as i32;
    let screen_h = screen_h as i32;
    let movie_base = movie_base_for_screen_width(screen_w as u32);
    let (movie_x, movie_y) = movie_origin(screen_w, screen_h);
    let (movie_w, movie_h) = match movie_base {
        MainMenuMovieBase::Ra2tsS => (RA2TS_S_W, RA2TS_S_H),
        MainMenuMovieBase::Ra2tsL => (RA2TS_L_W, RA2TS_L_H),
    };
    let right_panel = right_panel_rects(screen_w, screen_h);
    let lower_strip = lower_strip_rect(screen_w, screen_h);
    let version_line = version_line_rect(screen_w, right_panel);
    let tooltip_line = tooltip_line_rect(screen_w, screen_h);

    let placer = Placer::new(screen_w, screen_h);
    let button = |button: &MenuPageButtonSpec, rule| MainMenuButtonRect {
        id: MainMenuControlId::from_resource_id(button.id)
            .expect("0xE2 buttons are main-menu controls"),
        rect: placer.at(rule, 425, button.dlu_top, 108, 23),
    };
    let snap = AnchorRule::OwnerDrawButtonSnap {
        cell_w: BUTTON_CELL_W,
    };
    let bottom_row = AnchorRule::OwnerDrawButtonBottomRow {
        cell_w: BUTTON_CELL_W,
    };
    let exit = button(&MAIN_MENU_PAGE.back, bottom_row);
    let mut buttons: Vec<_> = MAIN_MENU_PAGE
        .stacked
        .iter()
        .map(|b| button(b, snap))
        .collect();
    if HAS_EDITION_SWITCH && retail_column_fits(screen_w, screen_h) {
        let mut rect = exit.rect;
        rect.y -= crate::ui::shell::geom::RIGHT_PANEL_TILE_H;
        buttons.push(MainMenuButtonRect {
            id: MainMenuControlId::SwitchEdition,
            rect,
        });
    }
    buttons.push(exit);

    MainMenuShellLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        movie_base,
        movie: RectPx::new(movie_x, movie_y, movie_w, movie_h),

        title: placer.at(HEADING_ANCHOR, 425, 1, 108, 10),
        version_line,
        tooltip_line,
        warning_monitor: placer.at(MONITOR_ANCHOR, 447, 29, 61, 33),
        buttons,
        right_panel,
        lower_strip,
    }
}

pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<MainMenuShellLayout> {
    let docked = crate::ui::shell::menu_page::wide_scale(screen_w as i32, screen_h as i32)?;
    let spare = docked.dialog_rect().x;
    let base = compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    let mut layout = base.scaled_rects(docked);
    layout.movie = docked.centred().scale_rect(base.movie);
    layout.tooltip_line.x -= spare;
    layout.lower_strip.x = 0;
    layout.lower_strip.w = layout.right_panel.top.x;
    Some(layout)
}

pub const RA2TS_BASE_MOVIE: RectPx = RectPx::new(0, 0, RA2TS_L_W, RA2TS_L_H);

pub fn movie_base_for_responsive_width(_screen_w: u32) -> MainMenuMovieBase {
    MainMenuMovieBase::Ra2tsL
}

jimao_gui::scaled_rects!(MainMenuButtonRect { rect; keep: id });
jimao_gui::scaled_rects!(MainMenuShellLayout {
    [scale, screen]
    movie, title, version_line, tooltip_line, warning_monitor, buttons, right_panel, lower_strip;
    keep: movie_base
});

impl MainMenuShellLayout {

    pub fn page(&self) -> MenuPageLayout {
        MenuPageLayout {
            scale: self.scale,
            screen: self.screen,
            movie_base: self.movie_base,
            movie: self.movie,
            title: self.title,
            warning_monitor: self.warning_monitor,
            status_help: self.tooltip_line,
            buttons: self
                .buttons
                .iter()
                .map(|b| MenuPageButtonRect {
                    id: b.id.resource_id(),
                    rect: b.rect,
                })
                .collect(),
            right_panel: self.right_panel,
            lower_strip: self.lower_strip,
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::geom::fit_window;

    #[test]
    fn buttons_grid_snap_and_exit_special_case_800x600() {
        let layout = compute_layout(800, 600);

        let expected_y = [199, 241, 283, 325, 367];
        for (button, y) in layout.buttons[..5].iter().zip(expected_y) {
            assert_eq!(button.rect, RectPx::new(644, y, 156, 42));
        }

        assert_eq!(
            layout.buttons.last().unwrap().rect,
            RectPx::new(644, 535, 156, 42)
        );
    }

    #[test]
    fn the_edition_switch_precedes_exit_without_overlapping_at_every_size() {
        use MainMenuControlId::*;
        let ids = |layout: MainMenuShellLayout| {
            layout
                .buttons
                .iter()
                .map(|button| button.id)
                .collect::<Vec<_>>()
        };
        let mut expected = vec![
            SinglePlayer0x683,
            Jol0x684,
            Network0x578,
            MoviesAndCredits0x686,
            Options0x55c,
            ExitGame0x3ee,
        ];
        if HAS_EDITION_SWITCH {
            expected.insert(expected.len() - 1, SwitchEdition);
        }
        let compact = if retail_column_fits(640, 480) {
            compute_layout(640, 480)
        } else {
            fit_window(640, 480, compute_layout)
        };
        for layout in [
            compact,
            compute_layout(800, 600),
            fit_window(1920, 1080, compute_layout),
        ] {
            assert!(
                layout
                    .buttons
                    .windows(2)
                    .all(|pair| pair[0].rect.y + pair[0].rect.h <= pair[1].rect.y)
            );
            assert_eq!(ids(layout), expected);
        }
        assert_eq!(edition_button(false).csf_key, "JIM:SwitchToRA2");
        assert_eq!(edition_button(true).csf_key, "JIM:SwitchToYR");
    }

    #[test]
    fn title_rect_matches_enrolled_runtime_at_required_resolutions() {

        assert_eq!(compute_layout(640, 480).title, RectPx::new(475, 9, 163, 18));
        assert_eq!(compute_layout(800, 600).title, RectPx::new(635, 9, 163, 18));
        assert_eq!(
            compute_layout(1024, 768).title,
            RectPx::new(747, 93, 163, 18)
        );
    }

    #[test]
    fn tooltip_line_anchors_bottom_left_with_10_px_inset() {

        let layout = compute_layout(800, 600);
        assert_eq!(layout.tooltip_line, RectPx::new(10, 578, 456, 21));
    }

    #[test]
    fn version_line_uses_sidebar_inset_and_bottom_cap_anchor() {

        let layout = compute_layout(800, 600);
        assert_eq!(layout.version_line, RectPx::new(635, 583, 163, 17));
    }

    #[test]
    fn key_rects_match_640x480_movie_choice() {
        let layout = compute_layout(640, 480);
        assert_eq!(layout.movie_base, MainMenuMovieBase::Ra2tsS);
        assert_eq!(layout.movie, RectPx::new(0, 0, 472, 450));
        assert_eq!(
            layout.buttons.last().unwrap().rect,
            RectPx::new(484, 409, 156, 42)
        );
    }

    #[test]
    fn large_screen_offsets_movie_without_scaling() {
        let layout = compute_layout(1024, 768);
        assert_eq!(layout.movie_base, MainMenuMovieBase::Ra2tsL);
        assert_eq!(layout.movie, RectPx::new(112, 84, 632, 570));
        assert_eq!(layout.right_panel.top, RectPx::new(744, 84, 168, 199));
        assert_eq!(layout.right_panel.tile, RectPx::new(744, 283, 168, 42));
        assert_eq!(layout.right_panel.bottom, RectPx::new(744, 661, 168, 23));
        assert_eq!(layout.lower_strip, RectPx::new(112, 652, 632, 32));
        assert_eq!(layout.title, RectPx::new(747, 93, 163, 18));
    }

    #[test]
    fn responsive_layout_fits_the_base_shell_centred_in_the_window() {
        let layout = fit_window(1600, 900, compute_layout);
        assert_eq!(layout.screen, RectPx::new(0, 0, 1600, 900));
        assert_eq!(layout.movie_base, MainMenuMovieBase::Ra2tsL);

        assert_eq!(layout.movie, RectPx::new(200, 0, 948, 855));

        assert_eq!(layout.buttons[0].rect, RectPx::new(1166, 299, 234, 63));
        assert_eq!(
            layout.buttons.last().unwrap().rect,
            RectPx::new(1166, 803, 234, 63)
        );
    }

    #[test]
    fn the_wide_layout_docks_the_panel_and_leaves_the_movie_in_place() {
        let wide = compute_wide_layout(1920, 1080).unwrap();
        assert_eq!(wide.right_panel.top, RectPx::new(1618, 0, 302, 358));
        assert_eq!(wide.movie, RectPx::new(240, 0, 1138, 1026));
        assert_eq!(wide.lower_strip, RectPx::new(0, 1022, 1618, 58));
        assert_eq!(wide.tooltip_line.x, 18);
        assert_eq!(wide.buttons[0].rect, RectPx::new(1639, 358, 281, 76));
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1200), (2560, 1440)]
            .into_iter()
            .chain([(3440, 1440), (3840, 2160)])
        {
            let wide = compute_wide_layout(w, h).unwrap();
            let page = fit_window(w, h, compute_layout);
            let (w, panel) = (w as i32, wide.right_panel.top);
            assert_eq!(wide.movie, page.movie, "{w}x{h}");
            assert_eq!(panel.x + panel.w, w, "{w}x{h}");
            assert_eq!(wide.lower_strip.x + wide.lower_strip.w, panel.x);

            let right = panel.x - (wide.movie.x + wide.movie.w);
            assert!((right - wide.movie.x).abs() <= 1, "{w}x{h}");
            for (button, centred) in wide.buttons.iter().zip(&page.buttons) {
                assert_eq!(button.rect.x + button.rect.w, w, "{w}x{h}");
                assert_eq!(button.rect.y, centred.rect.y);
                assert_eq!(button.id, centred.id);
            }
        }

        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(compute_wide_layout(w, h).is_none(), "{w}x{h}");
        }
    }

    #[test]
    fn scaled_panel_rows_land_on_their_buttons() {
        let base = compute_layout(800, 600);
        let layout = fit_window(1366, 768, compute_layout);
        let panel = layout.right_panel;
        for (authored, button) in base.buttons.iter().zip(&layout.buttons) {
            let row = (authored.rect.y - base.right_panel.tile.y) / 42;
            assert_eq!(panel.row_cell(row, 156, 42), button.rect, "row {row}");
        }
        for row in 0..panel.tile_count {
            let rect = panel.tile_row(row);
            assert_eq!(rect.y + rect.h, panel.tile_row(row + 1).y, "row {row}");
        }
        assert_eq!(panel.tile_row(panel.tile_count).y, panel.bottom.y);
    }

    #[test]
    fn responsive_layout_keeps_large_movie_when_shrunk_to_640x480() {

        let layout = fit_window(640, 480, compute_layout);
        assert_eq!(layout.movie_base, MainMenuMovieBase::Ra2tsL);
        assert_eq!(layout.movie, RectPx::new(0, 0, 506, 456));

        assert_eq!(layout.buttons[0].rect, RectPx::new(515, 159, 125, 34));
    }
    #[test]
    fn production_main_menu_title_uses_exact_runtime_rect_at_required_resolutions() {
        for (screen_w, screen_h, expected) in [
            (640, 480, RectPx::new(475, 9, 163, 18)),
            (800, 600, RectPx::new(635, 9, 163, 18)),
            (1024, 768, RectPx::new(747, 93, 163, 18)),
        ] {
            let actual = compute_layout(screen_w, screen_h).title;
            assert_eq!(actual, expected, "{screen_w}x{screen_h}");
        }
    }
}
