use jimao_gui::{Gui, NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, ShellAlign, dlu_rect};
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use jimao_gui::shell::list::list_box_rect;

pub const MOVIE_LIST_DIALOG: DialogResourceId = DialogResourceId(0x0129);

pub const PLAY_MOVIE_CONTROL: u16 = 0x0745;

pub const MOVIE_LIST_TOOLTIP_KEY: &str = "GUI:SelectMovie";

pub const MOVIE_LIST_PROMPT_KEY: &str = "GUI:SelectMovie";

pub const MOVIE_LIST_PROMPT: u16 = 0x040C;

pub const FAMILY_LIST_ID: i32 = 0x1_0000;

pub const MOVIE_LIST_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: MOVIE_LIST_DIALOG,
    title_key: "GUI:Blank",
    stacked: &[MenuPageButtonSpec::new(
        PLAY_MOVIE_CONTROL,
        122,
        "GUI:PlayMovie",
        "GUI:PlayMovie",
    )],
    back: MenuPageButtonSpec::new(0x0686, 346, "GUI:Back", "STT:MsnDltButtonBack").returning(-1),
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovieListLayout {
    pub page: MenuPageLayout,
    pub list: RectPx,
    pub prompt: RectPx,
}

pub fn compute_movie_list_layout(screen_w: u32, screen_h: u32) -> MovieListLayout {
    MovieListLayout {
        page: menu_page::compute_layout(&MOVIE_LIST_PAGE, screen_w, screen_h),
        list: dlu_rect(80, 79, 266, 187),
        prompt: dlu_rect(80, 45, 266, 24),
    }
}

pub fn compute_wide_movie_list_layout(screen_w: u32, screen_h: u32) -> Option<MovieListLayout> {
    let page = menu_page::compute_wide_layout(&MOVIE_LIST_PAGE, screen_w, screen_h)?;
    let authored = compute_movie_list_layout(800, 600);
    Some(MovieListLayout {
        list: page.wide_content(authored.list),
        prompt: page.wide_content(authored.prompt),
        page,
    })
}

jimao_gui::scaled_rects!(MovieListLayout { page, list, prompt });

impl MovieListLayout {

    pub fn rect_of(&self, id: u16) -> Option<RectPx> {
        match id {
            MOVIE_LIST_PROMPT => Some(self.prompt),
            _ => self.page.button_rect(id),
        }
    }
}

pub fn movie_list_nodes() -> NodeSpec {
    let centred = Value::Int(ShellAlign::H_CENTER.0.into());
    MOVIE_LIST_PAGE.nodes().child(
        NodeSpec::new(NodeKind::Text)
            .id(MOVIE_LIST_PROMPT.into())
            .label(MOVIE_LIST_PROMPT_KEY)
            .with(Prop::Align, centred),
    )
}

pub fn build_family_list(
    gui: &mut Gui,
    parent: NodeId,
    rect: RectPx,
    rows: usize,
    selected: Option<usize>,
    top: usize,
) -> Option<NodeId> {
    let node = gui.create(NodeKind::List, Some(parent)).ok()?;
    gui.set(node, Prop::Rect, Value::Rect(list_box_rect(rect)))
        .ok()?;
    set_family_list(gui, node, rows, selected, top);
    Some(node)
}

pub fn set_family_list(
    gui: &mut Gui,
    node: NodeId,
    rows: usize,
    selected: Option<usize>,
    top: usize,
) {
    let int = |v: usize| Value::Int(i32::try_from(v).unwrap_or(i32::MAX));
    let _ = gui.set(node, Prop::RowCount, int(rows));
    let _ = gui.set(node, Prop::Selected, selected.map_or(Value::Int(-1), int));
    let _ = gui.set(node, Prop::Top, int(top));
}

pub fn find_family_list(controller: &DialogController, dialog: DialogResourceId) -> Option<NodeId> {
    let root = controller.root_in(dialog)?;
    let gui = controller.gui();
    gui.tree()
        .children(root)
        .ok()?
        .iter()
        .copied()
        .find(|node| gui.tree().kind(*node) == Ok(NodeKind::List))
}

pub fn family_list_selected(
    controller: &DialogController,
    dialog: DialogResourceId,
) -> Option<usize> {
    controller
        .gui()
        .list_view(find_family_list(controller, dialog)?)?
        .selected
}

pub fn family_list_node(
    controller: &mut DialogController,
    dialog: DialogResourceId,
    rect: RectPx,
    (rows, selected, top): (usize, Option<usize>, usize),
) -> Option<NodeId> {
    if let Some(node) = find_family_list(controller, dialog) {
        let _ = controller
            .gui_mut()
            .set(node, Prop::Rect, Value::Rect(list_box_rect(rect)));
        return Some(node);
    }
    let root = controller.root_in(dialog)?;
    build_family_list(controller.gui_mut(), root, rect, rows, selected, top)
}

pub type MovieListState = Vec<MovieEntry>;

pub fn retained_movie_row(rows: &[MovieEntry], retained_selection: i32) -> Option<usize> {
    usize::try_from(retained_selection)
        .ok()
        .filter(|index| *index < rows.len())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovieEntry {

    pub file: &'static str,

    pub label_key: &'static str,

    pub cd: i32,
}

const fn entry(file: &'static str, label_key: &'static str, cd: i32) -> MovieEntry {
    MovieEntry {
        file,
        label_key,
        cd,
    }
}

const INTRO_MOVIE: MovieEntry = entry("A00_F00E", "Name:IntroMovie", -1);

const YR_SOVIET_MOVIES: [MovieEntry; 8] = [
    entry("S01_F00e", "Name:Sov01MD", 2),
    entry("S02_F00e", "Name:Sov02MD", 2),
    entry("S03_F00e", "Name:Sov03MD", 2),
    entry("S04_F00e", "Name:Sov04MD", 2),
    entry("S05_F00e", "Name:Sov05MD", 2),
    entry("S06_F00e", "Name:Sov06MD", 2),
    entry("S07_F00e", "Name:Sov07MD", 2),
    entry("S08_F00e", "Name:SovFinalMovie", 2),
];

const YR_ALLIED_MOVIES: [MovieEntry; 8] = [
    entry("A01_F00e", "Name:All01MD", 2),
    entry("A02_F00e", "Name:All02MD", 2),
    entry("A03_F00e", "Name:All03MD", 2),
    entry("A04_F00e", "Name:All04MD", 2),
    entry("A05_F00e", "Name:All05MD", 2),
    entry("A06_F00e", "Name:All06MD", 2),
    entry("A07_F00e", "Name:All07MD", 2),
    entry("A08_F00e", "Name:AllFinalMovie", 2),
];

const RA2_SOVIET_MOVIES: [MovieEntry; 12] = [
    entry("S01_F00e", "Name:Sov01", 1),
    entry("S02_F00e", "Name:Sov02", 1),
    entry("S03_F00e", "Name:Sov03", 1),
    entry("S04_F00e", "Name:Sov04", 1),
    entry("S05_F00e", "Name:Sov05", 1),
    entry("S06_F00e", "Name:Sov06", 1),
    entry("S07_F00e", "Name:Sov07", 1),
    entry("S08_F00e", "Name:Sov08", 1),
    entry("S09_F00e", "Name:Sov09", 1),
    entry("S10_F00e", "Name:Sov10", 1),
    entry("S11_F00e", "Name:Sov11", 1),
    entry("S12_F00e", "Name:Sov12", 1),
];

const RA2_ALLIED_MOVIES: [MovieEntry; 12] = [
    entry("A01_F00e", "Name:All01", 0),
    entry("A02_F00e", "Name:All02", 0),
    entry("A03_F00e", "Name:All03", 0),
    entry("A04_F00e", "Name:All04", 0),
    entry("A05_F00e", "Name:All05", 0),
    entry("A06_F00e", "Name:All06", 0),
    entry("A07_F00e", "Name:All07", 0),
    entry("A08_F00e", "Name:All08", 0),
    entry("A09_F00e", "Name:All09", 0),
    entry("A10_F00e", "Name:All10", 0),
    entry("A11_F00e", "Name:All11", 0),
    entry("A12_F00e", "Name:All12", 0),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovieProgress {
    pub soviet: i32,
    pub allied: i32,
}

impl Default for MovieProgress {
    fn default() -> Self {
        Self {
            soviet: -1,
            allied: -1,
        }
    }
}

fn table_index(table: &[MovieEntry], stem: &str) -> i32 {
    table
        .iter()
        .position(|movie| movie.file.eq_ignore_ascii_case(stem))
        .map_or(-1, |index| index as i32)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovieCatalog {
    YurisRevenge = 0,
    RedAlert2 = 1,
}

impl MovieCatalog {
    pub fn for_launch() -> Self {
        if crate::util::ra2_launch::enabled() {
            Self::RedAlert2
        } else {
            Self::YurisRevenge
        }
    }

    fn campaigns(self) -> (&'static [MovieEntry], &'static [MovieEntry]) {
        match self {
            Self::YurisRevenge => (&YR_SOVIET_MOVIES, &YR_ALLIED_MOVIES),
            Self::RedAlert2 => (&RA2_SOVIET_MOVIES, &RA2_ALLIED_MOVIES),
        }
    }

    pub fn full_progress(self) -> MovieProgress {
        let (soviet, allied) = self.campaigns();
        MovieProgress {
            soviet: soviet.len() as i32 - 1,
            allied: allied.len() as i32 - 1,
        }
    }

    pub fn note_played(self, progress: &mut MovieProgress, stem: &str) {
        let (soviet, allied) = self.campaigns();
        progress.soviet = progress.soviet.max(table_index(soviet, stem));
        progress.allied = progress.allied.max(table_index(allied, stem));
    }

    pub fn entries(self, progress: MovieProgress) -> Vec<MovieEntry> {
        let (soviet, allied) = self.campaigns();
        let take = |index: i32| usize::try_from(index.saturating_add(1)).unwrap_or(0);
        std::iter::once(INTRO_MOVIE)
            .chain(soviet.iter().copied().take(take(progress.soviet)))
            .chain(allied.iter().copied().take(take(progress.allied)))
            .collect()
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use jimao_gui::{DialogKind, InputEvent, MouseButton, UiEvent};

    fn list_page() -> (Gui, NodeId) {
        let mut gui = Gui::new(8);
        let root = gui.create(NodeKind::Dialog, None).unwrap();
        let list = MovieCatalog::YurisRevenge.entries(MovieProgress::default());
        let node = build_family_list(
            &mut gui,
            root,
            compute_movie_list_layout(800, 600).list,
            list.len(),
            retained_movie_row(&list, -1),
            0,
        )
        .unwrap();
        gui.push_dialog(root, DialogKind::Page).unwrap();
        (gui, node)
    }

    fn press(gui: &mut Gui, x: i32, y: i32, now: u64) -> Option<u32> {
        let button = MouseButton::Left;
        gui.input(InputEvent::PointerDown { x, y, button }, now);
        gui.input(InputEvent::PointerUp { x, y, button }, now);
        gui.drain_events()
            .into_iter()
            .find_map(|event| match event {
                UiEvent::ListSelected { row, .. } => Some(row),
                _ => None,
            })
    }

    #[test]
    fn second_press_inside_the_double_click_window_is_not_a_selection_press() {
        let (mut gui, _) = list_page();
        assert_eq!(press(&mut gui, 150, 137, 0), Some(0));
        assert_eq!(press(&mut gui, 151, 138, 300), None);

        assert_eq!(press(&mut gui, 151, 138, 400), Some(0));

        assert_eq!(press(&mut gui, 151, 138, 1000), Some(0));
        assert_eq!(press(&mut gui, 160, 138, 1100), Some(0));
    }

    #[test]
    fn list_and_prompt_keep_raw_dlu_rects_at_every_resolution() {
        for (w, h) in [(640, 480), (800, 600), (1024, 768)] {
            let layout = compute_movie_list_layout(w, h);
            assert_eq!(layout.list, RectPx::new(120, 128, 399, 304));
            assert_eq!(layout.prompt, RectPx::new(120, 73, 399, 39));
        }
        let layout = compute_movie_list_layout(800, 600);
        assert_eq!(
            layout.page.button_rect(PLAY_MOVIE_CONTROL),
            Some(RectPx::new(644, 199, 156, 42))
        );
        assert_eq!(
            layout.page.button_rect(0x0686),
            Some(RectPx::new(644, 535, 156, 42))
        );
    }

    #[test]
    fn the_wide_list_stays_centred_beside_the_docked_panel() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = compute_wide_movie_list_layout(w, h).unwrap();
            let parent = crate::ui::movies_credits_shell::MOVIES_CREDITS_PAGE;
            let parent = menu_page::compute_wide_layout(&parent, w, h).unwrap();
            assert!(wide.page.is_wide(), "{w}x{h}");
            assert_eq!(wide.page.right_panel, parent.right_panel, "{w}x{h}");
            assert_eq!(wide.page.lower_strip, parent.lower_strip, "{w}x{h}");
            assert_eq!(wide.page.status_help, parent.status_help, "{w}x{h}");

            let page = crate::ui::shell::geom::fit_window(w, h, compute_movie_list_layout);
            let step = wide.page.scale.factor().ceil() as i32 + 1;
            for (placed, centred) in [(wide.list, page.list), (wide.prompt, page.prompt)] {
                assert!((placed.x - centred.x).abs() <= step, "{w}x{h}");
                assert!((placed.w - centred.w).abs() <= 1, "{w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h), "{w}x{h}");
                assert!(placed.x + placed.w < wide.page.right_panel.top.x, "{w}x{h}");
            }

            let authored = wide.page.scale.base_rect(wide.list);
            assert_eq!((authored.w, authored.h), (399, 304), "{w}x{h}");
            assert_eq!(wide.page.scale.scale_rect(authored), wide.list, "{w}x{h}");
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1280, 1024)] {
            assert!(compute_wide_movie_list_layout(w, h).is_none(), "{w}x{h}");
        }
    }

    fn files(progress: MovieProgress) -> Vec<&'static str> {
        MovieCatalog::YurisRevenge
            .entries(progress)
            .iter()
            .map(|movie| movie.file)
            .collect()
    }

    #[test]
    fn playing_a_campaign_movie_unlocks_its_prefix_case_insensitively() {
        let mut progress = MovieProgress::default();
        MovieCatalog::YurisRevenge.note_played(&mut progress, "s03_f00e");
        assert_eq!(
            progress,
            MovieProgress {
                soviet: 2,
                allied: -1
            }
        );
        MovieCatalog::YurisRevenge.note_played(&mut progress, "S01_F00E");
        assert_eq!(progress.soviet, 2, "progress never decreases");
        MovieCatalog::YurisRevenge.note_played(&mut progress, "A08_F00e");
        assert_eq!(
            files(progress),
            [
                "A00_F00E", "S01_F00e", "S02_F00e", "S03_F00e", "A01_F00e", "A02_F00e", "A03_F00e",
                "A04_F00e", "A05_F00e", "A06_F00e", "A07_F00e", "A08_F00e",
            ]
        );
    }

    #[test]
    fn intro_and_sneak_peek_do_not_unlock() {
        let mut progress = MovieProgress::default();
        MovieCatalog::YurisRevenge.note_played(&mut progress, "A00_F00E");
        MovieCatalog::YurisRevenge.note_played(&mut progress, "RENEGADE");
        assert_eq!(progress, MovieProgress::default());
    }
}
