use crate::util::time::{Duration, Instant};

use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::layout::RectTable;
use crate::ui::shell::layout_data;
use crate::ui::shell::menu_page::{self, MenuPageButtonSpec, MenuPageLayout, MenuPageSpec};
use crate::ui::shell::paging::RowPage;
use crate::ui::shell::static_reveal::{Kind1Params, Kind1RevealWindow, PresentedKind1Static};

pub const SCORE_DIALOG: DialogResourceId = DialogResourceId(0x0108);
pub const CONTINUE_BUTTON: u16 = 0x06D1;

pub const PREVIOUS_PAGE: u16 = 0xF201;
pub const NEXT_PAGE: u16 = 0xF202;

pub const SCORE_PAGE: MenuPageSpec = MenuPageSpec {
    dialog: SCORE_DIALOG,

    title_key: "GUI:MultiplayerScore",
    stacked: &[],
    back: MenuPageButtonSpec::new(
        CONTINUE_BUTTON,
        326,
        "GUI:Continue",
        "STT:MPScoreButtonContinue",
    )
    .returning(1),
};

pub const HEADING: u16 = 0x0694;

pub fn nodes() -> jimao_gui::NodeSpec {
    use jimao_gui::{NodeKind, NodeSpec};
    let paging = [(PREVIOUS_PAGE, "JIM:Previous"), (NEXT_PAGE, "JIM:Next")];
    SCORE_PAGE
        .nodes()
        .children(paging.map(|(id, label)| {
            NodeSpec::new(NodeKind::Button)
                .id(i32::from(id))
                .label(label)
        }))
        .child(static_node(HEADING, ShellAlign::H_CENTER))
        .children(table_statics().map(|(id, align)| static_node(id, align)))
        .child(crate::ui::shell::paging::counter_node())
        .children(BAND_IDS.map(|id| NodeSpec::new(NodeKind::Image).id(i32::from(id))))
}

pub(crate) fn static_node(id: u16, align: ShellAlign) -> jimao_gui::NodeSpec {
    use jimao_gui::{NodeKind, NodeSpec, Prop, Value};
    NodeSpec::new(NodeKind::Text)
        .id(i32::from(id))
        .with(Prop::Align, Value::Int(i32::from(align.0)))
}

fn table_statics() -> impl Iterator<Item = (u16, ShellAlign)> {
    let (left, right) = (ShellAlign::NONE, ShellAlign::H_RIGHT);
    let column = move |column: usize| if column == 0 { left } else { right };
    let headers = HEADER_IDS.into_iter().enumerate();
    let cells = ROW_CELL_IDS.into_iter().flat_map(|ids| ids.into_iter().enumerate());
    [(GAME_LABEL, left), (TIME_LABEL, right)]
        .into_iter()
        .chain(headers.chain(cells).map(move |(index, id)| (id, column(index))))
}

pub fn sync_static_texts<'a>(
    gui: &mut jimao_gui::Gui,
    root: jimao_gui::NodeId,
    text_of: impl Fn(u16) -> Option<(jimao_gui::Prop, &'a str)>,
) {
    let count = gui.tree().children(root).map_or(0, <[_]>::len);
    for index in 0..count {
        let Some(node) = gui
            .tree()
            .children(root)
            .ok()
            .and_then(|children| children.get(index).copied())
        else {
            break;
        };
        if gui.tree().kind(node) != Ok(jimao_gui::NodeKind::Text) {
            continue;
        }
        let id = gui.id_of(node).and_then(|id| u16::try_from(id).ok());
        if let Some((prop, text)) = id.and_then(&text_of) {
            crate::ui::shell::page::set_node_text(gui, node, prop, text);
        }
    }
}

pub const SCORE_ROW_SLOTS: usize = 8;

const GAME_LABEL: u16 = 0x06D2;
const TIME_LABEL: u16 = 0x03EA;

const HEADER_IDS: [u16; 5] = [0x069D, 0x069F, 0x069E, 0x06A0, 0x078B];

const ROW_CELL_IDS: [[u16; 5]; SCORE_ROW_SLOTS] = [
    [0x0411, 0x0419, 0x06A3, 0x06A5, 0x06A6],
    [0x0412, 0x041A, 0x06A4, 0x06A7, 0x06A8],
    [0x0413, 0x041B, 0x06A9, 0x06AA, 0x06AB],
    [0x0414, 0x041C, 0x06AC, 0x06AD, 0x06AE],
    [0x0415, 0x041D, 0x06AF, 0x06B0, 0x06B1],
    [0x0416, 0x041E, 0x06B2, 0x06B3, 0x06B4],
    [0x0417, 0x041F, 0x06B5, 0x06B6, 0x06B7],
    [0x0418, 0x0420, 0x06B8, 0x06B9, 0x06BA],
];

pub const BAND_IDS: [u16; 10] = [
    0x790, 0x791, 0x78F, 0x792, 0x793, 0x794, 0x795, 0x796, 0x797, 0x798,
];

pub const MAX_DISPLAY_SECONDS: u32 = 359_999;

const LABEL_KIND1: Kind1Params = Kind1Params {
    interval: Duration::from_millis(30),
    step: 1,
    range: 32,
};

const NUMBER_KIND1: Kind1Params = Kind1Params {
    interval: Duration::from_millis(60),
    step: 1,
    range: 64,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreRow {
    pub name: String,

    pub rgb: [u8; 3],
    pub kills: u32,
    pub losses: u32,
    pub built: u32,
    pub score: i32,
}

impl ScoreRow {

    pub fn cells(&self) -> [String; 5] {
        [
            self.name.clone(),
            self.kills.to_string(),
            self.losses.to_string(),
            self.built.to_string(),
            self.score.to_string(),
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScoreScreenModel {

    pub title_key: &'static str,

    pub game_number: u32,

    pub elapsed_seconds: u32,

    pub side: i32,

    pub theme: Option<String>,

    pub rows: Vec<ScoreRow>,
}

pub fn format_elapsed(model: &ScoreScreenModel, format: &str) -> String {
    let total = model.elapsed_seconds.min(MAX_DISPLAY_SECONDS);
    substitute_numbers(format, &[total / 3600, (total % 3600) / 60, total % 60], 2)
}

pub fn format_game_number(model: &ScoreScreenModel, format: &str) -> String {
    substitute_numbers(format, &[model.game_number], 0)
}

fn substitute_numbers(format: &str, values: &[u32], default_pad: usize) -> String {
    let mut out = String::with_capacity(format.len() + values.len() * 2);
    let mut next = values.iter();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut pad = String::new();
        while chars.peek().is_some_and(|p| p.is_ascii_digit()) {
            pad.push(chars.next().unwrap_or_default());
        }
        match chars.peek() {
            Some('d') => {
                chars.next();
                let width = pad.parse::<usize>().unwrap_or(default_pad);
                match next.next() {
                    Some(value) => out.push_str(&format!("{value:0width$}")),
                    None => out.push_str(&format!("%{pad}d")),
                }
            }
            Some('%') => {
                chars.next();
                out.push('%');
            }
            _ => {
                out.push('%');
                out.push_str(&pad);
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreLayout {
    pub page: MenuPageLayout,
    pub table: RectTable,
}

jimao_gui::scaled_rects!(ScoreLayout { page, table });

pub fn compute_layout(screen_w: u32, screen_h: u32) -> ScoreLayout {
    let (w, h) = (screen_w as i32, screen_h as i32);
    let (page, table) = layout_data::menu_page(
        &SCORE_PAGE,
        "0x108",
        crate::ui::shell::geom::RETAIL_SCALE,
        w,
        h,
    );
    ScoreLayout { page, table }
}

pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<ScoreLayout> {
    use jimao_gui::shell::geom::ScaledRects;
    let docked = menu_page::wide_scale(screen_w as i32, screen_h as i32)?;
    let authored = compute_layout(800, 600);
    let page = authored.page.scaled_rects(docked).widened();
    let table = authored.table.placed(|rect| page.wide_content(rect));
    Some(ScoreLayout { page, table })
}

impl ScoreLayout {

    pub fn shaded_rect(&self, rows: usize) -> Option<RectPx> {
        let scale = self.page.scale;
        let last = ROW_CELL_IDS.get(rows.checked_sub(1)?)?[4];
        let game = scale.base_rect(self.table.get(GAME_LABEL)?);
        let last = scale.base_rect(self.table.get(last)?);
        let (left, top) = (game.x - 4, game.y - 8);
        let (right, bottom) = (last.x + last.w + 4, last.y + last.h + 8);
        Some(scale.scale_rect(RectPx::new(left, top, right - left, bottom - top)))
    }

    pub fn paging_button(&self, id: u16) -> Option<RectPx> {
        let slot = [PREVIOUS_PAGE, NEXT_PAGE].iter().position(|&p| p == id)?;
        let rects = |continue_button| crate::ui::shell::paging::button_rects(continue_button);
        Some(
            self.page
                .scale
                .derive_rect(self.continue_button(), |c| rects(c)[slot]),
        )
    }

    pub fn page_label(&self) -> RectPx {
        use crate::ui::shell::paging::{button_rects, counter_rect};
        self.page
            .scale
            .derive_rect(self.continue_button(), |c| counter_rect(button_rects(c)))
    }

    pub fn node_rect(&self, id: u16, paged: bool) -> Option<RectPx> {
        match id {
            HEADING => Some(self.page.title),
            crate::ui::shell::paging::COUNTER => paged.then(|| self.page_label()),
            id => self
                .control_rect(id, paged)
                .or_else(|| self.table.get(id)),
        }
    }

    pub fn control_rect(&self, id: u16, paged: bool) -> Option<RectPx> {
        self.page
            .button_rect(id)
            .or_else(|| paged.then(|| self.paging_button(id)).flatten())
    }

    pub fn continue_button(&self) -> RectPx {
        self.page
            .button_rect(CONTINUE_BUTTON)
            .expect("the score page lays out Continue")
    }
}

#[derive(Debug, Clone)]
pub struct ScoreStatic {
    pub id: u16,
    pub align: ShellAlign,
    pub rgb: Option<[u8; 3]>,
    reveal: PresentedKind1Static,

    window: Option<Kind1RevealWindow>,
}

impl ScoreStatic {
    pub fn new(
        id: u16,
        align: ShellAlign,
        rgb: Option<[u8; 3]>,
        params: Kind1Params,
        text: &str,
        now: Instant,
    ) -> Self {
        let mut reveal = PresentedKind1Static::new(params);
        reveal.set_text(text, now);
        Self {
            id,
            align,
            rgb,
            reveal,
            window: None,
        }
    }

    pub fn text(&self) -> &str {
        self.reveal.text()
    }

    #[cfg(test)]
    pub(crate) fn params(&self) -> Kind1Params {
        self.reveal.params()
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScoreStatics(pub Vec<ScoreStatic>);

impl ScoreStatics {
    pub fn start(&mut self, now: Instant) {
        for text in &mut self.0 {
            text.reveal.start(now);
        }
    }

    pub fn commit_presented(&mut self) {
        for text in &mut self.0 {
            text.reveal.commit_presented();
        }
    }

    pub fn is_terminal(&self) -> bool {
        self.0.iter().all(|text| text.reveal.is_terminal())
    }

    pub fn paint(&mut self, now: Instant, show: bool) {
        for text in &mut self.0 {
            text.window = if show { text.reveal.paint(now) } else { None };
        }
    }

    pub fn shown(&self, id: u16) -> Option<(Kind1RevealWindow, Option<[u8; 3]>)> {
        let text = self.0.iter().find(|text| text.id == id)?;
        Some((text.window?, text.rgb))
    }

    pub fn text(&self, id: u16) -> Option<&str> {
        self.0
            .iter()
            .find(|text| text.id == id)
            .map(ScoreStatic::text)
    }

    pub fn set_text(&mut self, id: u16, text: &str, now: Instant) {
        if let Some(static_text) = self.0.iter_mut().find(|static_text| static_text.id == id) {
            static_text.reveal.set_text(text, now);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreTexts {

    pub game: String,

    pub time: String,

    pub headers: [String; 5],
}

#[derive(Debug, Clone)]
pub struct ScorePage {
    pub model: ScoreScreenModel,
    pub statics: ScoreStatics,
    texts: ScoreTexts,
    page: RowPage,
}

impl ScorePage {

    pub fn open(model: ScoreScreenModel, texts: &ScoreTexts, now: Instant) -> Self {
        let mut page = Self {
            model,
            statics: ScoreStatics::default(),
            texts: texts.clone(),
            page: RowPage::default(),
        };
        page.rebuild_table(now);
        page
    }

    fn rebuild_table(&mut self, now: Instant) {
        let (left, right) = (ShellAlign::NONE, ShellAlign::H_RIGHT);
        let texts = &self.texts;
        let label =
            |id, align, text: &str| ScoreStatic::new(id, align, None, LABEL_KIND1, text, now);
        let mut table = vec![
            label(GAME_LABEL, left, &texts.game),
            label(TIME_LABEL, right, &texts.time),
        ];
        for (column, (id, text)) in HEADER_IDS.into_iter().zip(&texts.headers).enumerate() {
            table.push(label(id, if column == 0 { left } else { right }, text));
        }
        let rows = self.model.rows[self.visible_range()].iter();
        for (row, ids) in rows.zip(ROW_CELL_IDS) {
            for (column, (id, text)) in ids.into_iter().zip(row.cells()).enumerate() {
                let (align, params) = if column == 0 {
                    (left, LABEL_KIND1)
                } else {
                    (right, NUMBER_KIND1)
                };
                table.push(ScoreStatic::new(
                    id,
                    align,
                    Some(row.rgb),
                    params,
                    &text,
                    now,
                ));
            }
        }
        self.statics = ScoreStatics(table);
    }

    pub fn page_index(&self) -> usize {
        self.page.index(self.model.rows.len(), SCORE_ROW_SLOTS)
    }
    pub(crate) fn texts(&self) -> &ScoreTexts {
        &self.texts
    }
    pub fn page_count(&self) -> usize {
        RowPage::count(self.model.rows.len(), SCORE_ROW_SLOTS)
    }
    pub fn visible_range(&self) -> std::ops::Range<usize> {
        self.page.range(self.model.rows.len(), SCORE_ROW_SLOTS)
    }

    pub fn change_page(&mut self, next: bool, now: Instant) -> bool {
        if !self
            .page
            .change(next, self.model.rows.len(), SCORE_ROW_SLOTS)
        {
            return false;
        }
        self.rebuild_table(now);
        self.statics.start(now);
        true
    }

    pub fn visible_row_texts(&self) -> Vec<[String; 5]> {
        let cells = &self.statics.0[2 + HEADER_IDS.len()..];
        cells
            .chunks_exact(5)
            .map(|cells| std::array::from_fn(|column| cells[column].text().to_owned()))
            .collect()
    }
}

pub fn sort_rows(rows: &mut [ScoreRow]) {
    crate::util::retail_pointer_sort::sort_by(rows, |a, b| b.score.cmp(&a.score));
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::geom::fit_window;

    #[test]
    fn thirty_results_are_presented_in_order_through_the_existing_table() {
        let rows: Vec<_> = (0..30)
            .map(|i| ScoreRow {
                name: format!("Player{i}"),
                score: i,
                ..row("", 0)
            })
            .collect();
        let model = ScoreScreenModel {
            rows: rows.clone(),
            ..Default::default()
        };
        let texts = ScoreTexts {
            game: "Game".into(),
            time: "Time".into(),
            headers: ["Player", "Kills", "Losses", "Built", "Score"].map(str::to_owned),
        };
        let mut page = ScorePage::open(model.clone(), &texts, Instant::now());
        let mut shown = Vec::new();
        loop {
            shown.extend(
                page.visible_row_texts()
                    .into_iter()
                    .map(|row| row[0].clone()),
            );
            if !page.change_page(true, Instant::now()) {
                break;
            }
        }
        assert_eq!(
            shown,
            rows.iter().map(|row| row.name.clone()).collect::<Vec<_>>()
        );
        assert_eq!(page.model, model);
        assert_eq!(page.visible_range().len(), 6);
        assert_eq!(
            ScorePage::open(model, &texts, Instant::now()).page_index(),
            0
        );
    }

    #[test]
    fn paging_controls_and_page_caption_scale_with_the_page() {

        let base = compute_layout(800, 600);
        let scaled = fit_window(1600, 1200, compute_layout);
        let doubled = |r: RectPx| RectPx::new(2 * r.x, 2 * r.y, 2 * r.w, 2 * r.h);
        assert_eq!(scaled.page_label(), doubled(base.page_label()));
        for id in [PREVIOUS_PAGE, NEXT_PAGE] {
            assert_eq!(
                scaled.paging_button(id),
                base.paging_button(id).map(doubled)
            );
        }
    }

    #[test]
    fn the_shaded_rect_ends_eight_pixels_under_the_last_row() {
        let layout = compute_layout(800, 600);

        assert_eq!(layout.shaded_rect(2), Some(RectPx::new(95, 116, 440, 140)));
        assert_eq!(layout.shaded_rect(0), None);

        assert_eq!(layout.shaded_rect(8), Some(RectPx::new(95, 116, 440, 354)));
    }

    fn row(name: &str, score: i32) -> ScoreRow {
        ScoreRow {
            name: name.into(),
            rgb: [0, 0, 0],
            kills: 0,
            losses: 0,
            built: 0,
            score,
        }
    }

    #[test]
    fn page_texts_follow_the_template_and_the_rows() {
        let model = ScoreScreenModel {
            title_key: "GUI:SkirmishScore",
            game_number: 1,
            elapsed_seconds: 79,
            side: 0,
            theme: None,
            rows: vec![
                ScoreRow {
                    name: "Computer".into(),
                    rgb: [255, 25, 25],
                    kills: 0,
                    losses: 0,
                    built: 3,
                    score: 0,
                },
                ScoreRow {
                    name: "[New Player]".into(),
                    rgb: [34, 107, 212],
                    kills: 0,
                    losses: 15,
                    built: 0,
                    score: 0,
                },
            ],
        };
        let texts = ScoreTexts {
            game: format_game_number(&model, "Game: %d"),
            time: format_elapsed(&model, "Time: %02d:%02d:%02d"),
            headers: ["Player", "Kills", "Losses", "Built", "Score"].map(String::from),
        };
        let page = ScorePage::open(model, &texts, Instant::now());
        let shown: Vec<(u16, &str, ShellAlign, Option<[u8; 3]>)> = page
            .statics
            .0
            .iter()
            .map(|text| (text.id, text.text(), text.align, text.rgb))
            .collect();
        assert_eq!(shown.len(), 2 + 5 + 2 * 5);
        assert_eq!(shown[0], (GAME_LABEL, "Game: 1", ShellAlign::NONE, None));
        assert_eq!(
            shown[1],
            (TIME_LABEL, "Time: 00:01:19", ShellAlign::H_RIGHT, None)
        );
        assert_eq!(shown[7].1, "Computer");
        assert_eq!(shown[7].3, Some([255, 25, 25]));

        let losses = (0x06A4, "15", ShellAlign::H_RIGHT, Some([34, 107, 212]));
        assert_eq!(shown[14], losses);
    }

    #[test]
    fn elapsed_clamps_to_the_native_ceiling() {
        let mut model = ScoreScreenModel {
            elapsed_seconds: 3661,
            ..Default::default()
        };
        assert_eq!(format_elapsed(&model, "%d:%d:%d"), "01:01:01");
        model.elapsed_seconds = 10_000_000;
        assert_eq!(
            format_elapsed(&model, "Time: %02d:%02d:%02d"),
            "Time: 99:59:59"
        );
    }

    #[test]
    fn format_substitution_survives_a_translation_with_missing_or_extra_fields() {
        let model = ScoreScreenModel {
            elapsed_seconds: 61,
            game_number: 2,
            ..Default::default()
        };
        assert_eq!(
            format_elapsed(&model, "%02d:%02d:%02d:%02d"),
            "00:01:01:%02d"
        );
        assert_eq!(format_game_number(&model, "%d%% %s"), "2% %s");
        assert_eq!(format_game_number(&model, "Game: %d"), "Game: 2");
    }

    #[test]
    fn the_wide_page_centres_its_table_beside_the_docked_panel() {
        use crate::ui::shell::geom::fit_window;
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (1920, 1200)]
            .into_iter()
            .chain([(2560, 1440), (3440, 1440), (3840, 2160)])
        {
            let wide = compute_wide_layout(w, h).unwrap();
            let page = fit_window(w, h, compute_layout);
            let panel_x = wide.page.right_panel.top.x;
            let step = wide.page.scale.factor().ceil() as i32 + 1;
            assert!(wide.page.is_wide() && !page.page.is_wide(), "{w}x{h}");
            assert_eq!(wide.page.lower_strip.x, 0, "{w}x{h}");
            for (id, centred) in page.table.iter() {
                let placed = wide.table.get(id).unwrap();
                assert!((placed.x - centred.x).abs() <= step, "{id:#x} at {w}x{h}");
                assert_eq!((placed.y, placed.h), (centred.y, centred.h));
                assert!(placed.x >= 0 && placed.x + placed.w <= panel_x, "{w}x{h}");
            }
            let (shade, centred) = (wide.shaded_rect(8).unwrap(), page.shaded_rect(8).unwrap());
            assert!((shade.x - centred.x).abs() <= step, "{w}x{h}");
            assert_eq!((shade.y, shade.h), (centred.y, centred.h), "{w}x{h}");
            for id in [CONTINUE_BUTTON, PREVIOUS_PAGE, NEXT_PAGE] {
                assert!(wide.control_rect(id, true).unwrap().x >= panel_x, "{w}x{h}");
            }
        }
        assert!(compute_wide_layout(1024, 768).is_none());
        assert!(compute_wide_layout(800, 600).is_none());
    }
}
