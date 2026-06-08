pub use crate::ui::shell::geom::{RectPx, RightPanelRects};
use crate::ui::shell::geom::{
    ScaledRects, ShellScale, child_window, dialog_origin, dlu_rect, right_panel_rects,
};
use crate::ui::shell::layout_data;
use jimao_gui::scaled_rects;
use jimao_gui::shell::list::ListMetrics;

pub(crate) mod command;

pub const SHELL_BASE_W: i32 = 800;
pub const SHELL_BASE_H: i32 = 600;
pub const RIGHT_PANEL_WIDTH: i32 = crate::ui::shell::geom::RIGHT_PANEL_WIDTH;
pub const SDBTNBKGD_H: i32 = crate::ui::shell::geom::RIGHT_PANEL_TILE_H;
pub const CHECKBOX_ICON_W: i32 = 18;
pub const CHECKBOX_ICON_H: i32 = 18;
pub const CHECKBOX_TEXT_LEFT_OFFSET: i32 = 26;
pub const SKIRMISH_ROW_COUNT: usize = 8;

pub const SKIRMISH_LONG_ROW_COUNT: usize = 13;

pub fn shown_player_rows(rows: usize) -> usize {
    rows.clamp(SKIRMISH_ROW_COUNT, SKIRMISH_LONG_ROW_COUNT)
}

const ROW_TOP_DLU: i32 = 36;
const ROW_PITCH_DLU: i32 = 16;

const ROW_NUMBER_X_DLU: i32 = 4;
const ROW_NUMBER_W_DLU: i32 = 30;
const ROW_NUMBER_H_DLU: i32 = 13;

fn row_column<const N: usize>(first: usize, x: i32, w: i32, h: i32) -> [RectPx; N] {
    std::array::from_fn(|index| {
        dlu_rect(
            x,
            ROW_TOP_DLU + ROW_PITCH_DLU * (first + index) as i32,
            w,
            h,
        )
    })
}
pub use jimao_gui::shell::combobox::{
    COMBO_ARROW_RESERVE_W, COMBO_DROPDOWN_ROW_H, COMBO_FACE_H, combo_arrow_hit_rect,
    combo_face_rect,
};
pub const COMBO_ARROW_X_FROM_RIGHT: i32 = 19;
pub const COMBO_ARROW_Y: i32 = 1;
pub const COMBO_TEXT_LEFT_INSET: i32 = 2;
pub const COMBO_SWATCH_INSET: i32 = 2;

pub fn combo_dropdown_row_rect(content: RectPx, scale: ShellScale, visible_row: usize) -> RectPx {
    let row_h = ListMetrics::combo(scale).row_h;
    RectPx::new(
        content.x,
        content.y + visible_row as i32 * row_h,
        content.w,
        row_h,
    )
}

pub const FRAMED_EDIT_TEXT_INSET: RectPx = RectPx::new(3, 1, 1, 1);

const SETUP_LABEL_X: i32 = 74;
const SETUP_LABEL_W: i32 = 93;
const SETUP_CONTROL_X: i32 = 179;
const SETUP_CONTROL_W: i32 = 150;
const SETUP_TRACKBAR_H: i32 = 13;

const SETUP_ROWS: [(i32, i32, i32, i32); 6] = [
    (41, 40, 14, 103),
    (65, 64, 14, 101),
    (90, 90, 12, 103),
    (114, 114, 12, 103),
    (138, 138, 12, 103),
    (163, 162, 14, SETUP_TRACKBAR_H),
];

const SETUP_ADVANCED_ROW_Y: [i32; 7] = [41, 65, 90, 114, 138, 163, 187];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishCheckboxId {
    ShortGame0x54e,
    McvRepacks0x693,
    CratesAppear0x696,
    SuperWeapons0x69a,
    BuildOffAlly0x69d,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishTrackbarId {
    GameSpeed0x529,
    Credits0x511,
    UnitCount0x50c,
}

pub const TITLE_STATIC: u16 = 0x694;
pub const GAME_TYPE_STATIC: u16 = 0x6EC;
pub const MAP_LABEL_STATIC: u16 = 0x5A8;
pub const HEADINGS: u16 = 0x7500;

pub const TEAM_MENU: u16 = 0x7105;
pub const SEAT_MENU: u16 = 0x7106;

pub const LAYOUT_SWITCH: u16 = 0x7107;

const OPTIONS: [u16; 13] = [
    0x54E, 0x693, 0x696, 0x69A, 0x69D, 0x529, 0x511, 0x50C, 0x7505, 0x7506, 0x7507, TEAM_MENU,
    SEAT_MENU,
];

const MENU_TOP_DLU: i32 = 242;
const MENU_W: i32 = 207;

fn place_menus(statics: &mut crate::ui::shell::layout::RectTable) {
    let top = dlu_rect(0, MENU_TOP_DLU, 0, 0).y;
    for (menu, under) in [(TEAM_MENU, 0x54E), (SEAT_MENU, 0x69D)] {
        let x = statics.get(under).map_or(0, |rect| rect.x);
        statics.insert(menu, RectPx::new(x, top, MENU_W, COMBO_FACE_H));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkirmishRowRects {

    pub ai_type_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT - 1],
    pub side_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT],
    pub start_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT],
    pub team_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishShellLayout {

    pub scale: ShellScale,
    pub screen: RectPx,
    pub right_panel: RightPanelRects,

    pub statics: crate::ui::shell::layout::RectTable,
    pub map_preview: RectPx,
    pub player_name: RectPx,

    pub rows: SkirmishRowRects,
    pub color_combos: [RectPx; SKIRMISH_LONG_ROW_COUNT],
    pub flags: [RectPx; SKIRMISH_LONG_ROW_COUNT],

    pub row_numbers: [RectPx; SKIRMISH_LONG_ROW_COUNT],

    pub shown_rows: usize,

    pub opponent_scrollbar: RectPx,
    pub status_help: RectPx,

    pub warning_monitor: Option<RectPx>,

    pub wide: bool,
}

impl SkirmishShellLayout {

    pub fn static_rect(&self, id: u16) -> RectPx {
        self.statics.get(id).unwrap_or_default()
    }

    pub fn is_wide(&self) -> bool {
        self.wide
    }

    pub fn keeps_monitor(&self) -> bool {
        self.warning_monitor.is_some()
    }

    fn shift_player_rows(&mut self, dx: i32) {
        let rows = &mut self.rows;
        (rows.ai_type_combos.iter_mut())
            .chain(&mut rows.side_combos)
            .chain(&mut rows.start_combos)
            .chain(&mut rows.team_combos)
            .chain(&mut self.color_combos)
            .chain(&mut self.flags)
            .chain(&mut self.row_numbers)
            .chain([&mut self.player_name, &mut self.opponent_scrollbar])
            .for_each(|rect| *rect = rect.translate(dx, 0));
        for id in (HEADINGS..HEADINGS + 5).chain([0x6A0]) {
            if let Some(rect) = self.statics.get(id) {
                self.statics.insert(id, rect.translate(dx, 0));
            }
        }
    }

    fn with_layout_switch(mut self) -> Self {
        self.wide = true;
        if let Some(setups) = self.statics.get(0x7102) {
            let tile = setups.translate(0, SDBTNBKGD_H);
            self.statics.insert(LAYOUT_SWITCH, tile);
        }
        self
    }

    pub fn content_scale(&self) -> ShellScale {
        if self.is_wide() {
            self.scale.centred()
        } else {
            self.scale
        }
    }

    pub fn shell_origin(&self) -> (i32, i32) {
        let (x, y) = dialog_origin(self.screen.w, self.screen.h);
        self.content_scale()
            .dialog_origin_or((self.screen.x + x, self.screen.y + y))
    }

    pub fn shell_height(&self) -> i32 {
        if self.scale.is_unscaled() {
            if self.screen.h > 767 {
                600
            } else {
                self.screen.h
            }
        } else {
            self.scale.dialog_rect().h
        }
    }

    pub fn authored_width(&self) -> i32 {
        if self.scale.is_unscaled() {
            self.screen.w
        } else {
            SHELL_BASE_W
        }
    }
}

pub const CHOOSE_MAP_TITLE_KEY: &str = "GUI:ChooseMap";

pub const RANDOM_MAP_TITLE_KEY: &str = "JIM:HqSkirmishGenerator";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapModalButton {
    UseMap0x6c5,
    Cancel0x5c0,
    CreateRandomMap0x583,

    Favorite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvancedField {
    Water,
    Hills,
    Buildings,
    Vegetation,
    OreFields,

    PlateauSize,
    Accessibility,

    TechBuildings,

    Derelicts,

    Damage,

    Civilians,

    Animals,

    Wild,
}

impl AdvancedField {

    pub const ALL: [Self; 13] = [
        Self::Water,
        Self::Hills,
        Self::Buildings,
        Self::Vegetation,
        Self::OreFields,
        Self::PlateauSize,
        Self::Accessibility,
        Self::TechBuildings,
        Self::Derelicts,
        Self::Damage,
        Self::Civilians,
        Self::Animals,
        Self::Wild,
    ];

    pub const PAGE_SIZE: usize = 7;
    pub const PAGE_COUNT: usize = 2;

    pub const fn row(self) -> usize {
        self as usize
    }

    pub const fn page(self) -> usize {
        self.row() / Self::PAGE_SIZE
    }

    pub const fn page_row(self) -> usize {
        self.row() % Self::PAGE_SIZE
    }

    pub fn advanced_scrollbar_rect(layout: &RandomMapSetupLayout) -> RectPx {
        let first = layout.advanced_control_rects[0];
        let last = layout.advanced_control_rects[Self::PAGE_SIZE - 1];
        RectPx::new(
            first.x + first.w + 4,
            first.y,
            ListMetrics::scaled(layout.scale).scrollbar_w,
            last.y + last.h - first.y,
        )
    }

    pub const fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Water => ("JIM:RandomMapWater", "Water"),
            Self::Hills => ("JIM:RandomMapHills", "Hills"),
            Self::Buildings => ("JIM:RandomMapBuildings", "Buildings"),
            Self::Vegetation => ("JIM:RandomMapVegetation", "Vegetation"),
            Self::OreFields => ("JIM:RandomMapExtraOre", "Ore Fields"),
            Self::PlateauSize => ("JIM:RandomMapPlateauSize", "Plateau Size"),
            Self::Accessibility => ("JIM:RandomMapAccessibility", "Accessibility"),
            Self::TechBuildings => ("JIM:RandomMapTechBuildings", "Tech Buildings"),
            Self::Derelicts => ("JIM:RandomMapDerelicts", "Derelicts"),
            Self::Damage => ("JIM:RandomMapDamage", "Damage"),
            Self::Civilians => ("JIM:RandomMapCivilians", "Civilians"),
            Self::Animals => ("JIM:RandomMapAnimals", "Animals"),
            Self::Wild => ("JIM:RandomMapWild", "Neutral Defenders"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RandomMapSetupControl {
    MapType0x405,
    Time0x3ea,
    Theater0x407,
    Size0x406,
    Resources0x408,
    Players0x3eb,
    Randomize0x621,
    Generate0x620,
    Ok0x6c5,
    Load0x6c2,
    Save0x6c3,
    Delete0x6c4,
    Cancel0x5c0,

    AdvancedToggle,

    Advanced(AdvancedField),

    AdvancedScrollbar,

    ExportMap,

    FairStartsToggle,

    PresetCycle,

    ExtrasRow(usize),

    UrbanAreas5000,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChooseMapModalLayout {

    pub scale: ShellScale,
    pub screen: RectPx,
    pub dialog: RectPx,
    pub mode_list: RectPx,
    pub map_list: RectPx,

    pub map_search: RectPx,
    pub title: RectPx,
    pub status_help: RectPx,
    pub preview: RectPx,

    pub rects: crate::ui::shell::layout::RectTable,
}

impl ChooseMapModalLayout {

    pub fn rect(&self, id: u16) -> RectPx {
        self.rects.get(id).unwrap_or_default()
    }

    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }

    pub fn authored_width(&self) -> i32 {
        if self.scale.is_unscaled() {
            self.screen.w
        } else {
            SHELL_BASE_W
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomMapSetupLayout {

    pub scale: ShellScale,
    pub screen: RectPx,
    pub dialog: RectPx,
    pub label_rects: [RectPx; 6],
    pub control_rects: [RectPx; 6],
    pub title: RectPx,
    pub preview: RectPx,

    pub advanced_label_rects: [RectPx; 7],
    pub advanced_control_rects: [RectPx; 7],

    pub status_help: RectPx,

    pub rects: crate::ui::shell::layout::RectTable,
}

impl RandomMapSetupLayout {

    pub const PROGRESS_BAR: u16 = 0x7452;

    const UNDER_OPTIONS: [u16; 6] = [0x621, 0x620, 0x6C6, 0x7451, Self::PROGRESS_BAR, 5000];

    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }

    pub fn options_ground(&self) -> RectPx {
        let scrollbar = AdvancedField::advanced_scrollbar_rect(self);

        let faces = self.control_rects.map(|rect| combo_face_rect(rect, self.scale));
        let parts = (self.label_rects.into_iter())
            .chain(faces)
            .chain(self.advanced_label_rects)
            .chain(self.advanced_control_rects)
            .chain(Self::UNDER_OPTIONS.map(|id| self.rect(id)));
        let pad = (8.0 * self.scale.factor()).round() as i32;
        parts.fold(scrollbar, RectPx::union).outset(pad)
    }

    pub fn rect(&self, id: u16) -> RectPx {
        self.rects.get(id).unwrap_or_default()
    }
}

pub fn checkbox_icon_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        RectPx::new(rect.x, rect.y, CHECKBOX_ICON_W, CHECKBOX_ICON_H)
    })
}

pub fn checkbox_text_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        RectPx::new(
            rect.x + CHECKBOX_TEXT_LEFT_OFFSET,
            rect.y,
            rect.w - CHECKBOX_TEXT_LEFT_OFFSET,
            rect.h,
        )
    })
}

pub fn combo_arrow_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        RectPx::new(
            rect.x + rect.w - COMBO_ARROW_X_FROM_RIGHT,
            rect.y + COMBO_ARROW_Y,
            0,
            0,
        )
    })
}

pub fn combo_text_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        let w = rect.w - COMBO_ARROW_RESERVE_W;
        RectPx::new(
            rect.x + COMBO_TEXT_LEFT_INSET,
            rect.y,
            if w > 0 { w } else { 0 },
            COMBO_FACE_H,
        )
    })
}

pub fn combo_centred_text_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        let w = (rect.w - COMBO_ARROW_RESERVE_W).max(0);
        RectPx::new(rect.x + COMBO_TEXT_LEFT_INSET, rect.y, w + 2, COMBO_FACE_H)
    })
}

pub fn combo_swatch_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        let w = rect.w - COMBO_ARROW_RESERVE_W - COMBO_SWATCH_INSET * 2;
        let h = COMBO_FACE_H - COMBO_SWATCH_INSET * 2;
        RectPx::new(
            rect.x + COMBO_SWATCH_INSET,
            rect.y + COMBO_SWATCH_INSET,
            if w > 0 { w } else { 0 },
            if h > 0 { h } else { 0 },
        )
    })
}

pub fn compute_layout(screen_w: u32, screen_h: u32) -> SkirmishShellLayout {
    compute_layout_for_rows(screen_w, screen_h, SKIRMISH_ROW_COUNT)
}

pub fn compute_layout_for_rows(
    screen_w: u32,
    screen_h: u32,
    player_rows: usize,
) -> SkirmishShellLayout {
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);
    let rows = SkirmishRowRects {
        ai_type_combos: row_column(1, 39, 100, 74),
        side_combos: row_column(0, 191, 78, 74),
        start_combos: row_column(0, 324, 25, 73),
        team_combos: row_column(0, 364, 25, 73),
    };
    let mut statics = layout_data::place(
        "0x102",
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w,
        screen_h,
    );
    place_menus(&mut statics);
    let at = |id| statics.get(id).unwrap_or_default();
    SkirmishShellLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        right_panel: right_panel_rects(screen_w, screen_h),
        map_preview: at(0x468),
        player_name: at(0x6A0),
        status_help: at(0x695),
        opponent_scrollbar: opponent_scrollbar_rect(&rows, SKIRMISH_ROW_COUNT),
        rows,
        color_combos: row_column(0, 282, 29, 73),
        flags: row_column(0, 150, 32, 12),
        row_numbers: row_column(0, ROW_NUMBER_X_DLU, ROW_NUMBER_W_DLU, ROW_NUMBER_H_DLU),
        shown_rows: SKIRMISH_ROW_COUNT,
        warning_monitor: None,
        wide: false,
        statics,
    }
    .with_rows(player_rows)
}

const WIDE_ROSTER_W: i32 = 554;

const WIDE_NUMBER_W: i32 = 24;
const WIDE_NAME_X: i32 = 28;

const WIDE_OPTIONS_X: i32 = 613;
const WIDE_OPTIONS_W: i32 = 232;

const WIDE_W: i32 = WIDE_OPTIONS_X + WIDE_OPTIONS_W;
const WIDE_MARGIN: i32 = 16;

const WIDE_PREVIEW_Y: i32 = 283;
const WIDE_PREVIEW_H: i32 = 273;

const WIDE_BOX_PITCH: i32 = 28;
const WIDE_SLIDERS_Y: i32 = 215;
const WIDE_MENUS_Y: [i32; 2] = [312, 344];

pub fn compute_wide_layout(screen_w: u32, screen_h: u32) -> Option<SkirmishShellLayout> {
    let WideFrame { scale, spare, left } = wide_frame(screen_w, screen_h)?;
    let mut page = compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);

    page.shift_player_rows(left + WIDE_NAME_X - page.player_name.x);
    for number in &mut page.row_numbers {
        (number.x, number.w) = (left, WIDE_NUMBER_W);
    }

    let mut place = |id: u16, to: &dyn Fn(RectPx) -> RectPx| {
        if let Some(rect) = page.statics.get(id) {
            page.statics.insert(id, to(rect));
        }
    };
    let options = left + WIDE_OPTIONS_X;
    let first_row = page.rows.side_combos[0].y;
    for (row, id) in (0..).zip([0x54E, 0x693, 0x696, 0x69A, 0x69D]) {
        let y = first_row + WIDE_BOX_PITCH * row;
        place(id, &|rect| {
            RectPx::new(options, y, rect.w.min(WIDE_OPTIONS_W), rect.h)
        });
    }

    let heading = page.statics.get(HEADINGS + 5).unwrap_or_default();
    let (slide_x, slide_y) = (options - heading.x, WIDE_SLIDERS_Y - heading.y);
    let mut place = |id: u16, to: &dyn Fn(RectPx) -> RectPx| {
        if let Some(rect) = page.statics.get(id) {
            page.statics.insert(id, to(rect));
        }
    };
    for id in [0x529, 0x511, 0x50C, 0x7505, 0x7506, 0x7507] {
        place(id, &|rect| rect.translate(slide_x, slide_y));
    }
    for (id, y) in [TEAM_MENU, SEAT_MENU].into_iter().zip(WIDE_MENUS_Y) {
        place(id, &|rect| RectPx::new(options, y, rect.w, rect.h));
    }

    let menu = crate::ui::main_menu_shell::compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    page.map_preview = RectPx::new(left, WIDE_PREVIEW_Y, WIDE_ROSTER_W, WIDE_PREVIEW_H);
    page.status_help = page.status_help.translate(-spare, 0);
    page.warning_monitor = Some(menu.warning_monitor);
    page.statics.insert(0x468, page.map_preview);
    page.statics.insert(0x695, page.status_help);
    page.statics.insert(TITLE_STATIC, menu.title);
    Some(page.with_layout_switch().scaled_rects(scale))
}

pub fn compute_wide_panel_map_layout(
    screen_w: u32,
    screen_h: u32,
    player_rows: usize,
) -> Option<SkirmishShellLayout> {
    let WideFrame { scale, spare, .. } = wide_frame(screen_w, screen_h)?;
    let (base_w, base_h) = (SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    let mut page = compute_layout_for_rows(base_w, base_h, player_rows);

    let dx = -(spare / 2);
    page.shift_player_rows(dx);
    for id in OPTIONS {
        if let Some(rect) = page.statics.get(id) {
            page.statics.insert(id, rect.translate(dx, 0));
        }
    }
    page.status_help = page.status_help.translate(-spare, 0);
    page.statics.insert(0x695, page.status_help);
    Some(page.with_layout_switch().scaled_rects(scale))
}

struct WideFrame {
    scale: ShellScale,
    spare: i32,
    left: i32,
}

fn wide_frame(screen_w: u32, screen_h: u32) -> Option<WideFrame> {
    let scale = crate::ui::shell::geom::shell_scale(screen_w as i32, screen_h as i32)
        .anchored_right();
    let spare = (scale.dialog_rect().x as f32 / scale.factor()).floor() as i32;
    let content = spare + SHELL_BASE_W - RIGHT_PANEL_WIDTH;
    (content >= WIDE_W + 2 * WIDE_MARGIN).then(|| WideFrame {
        scale,
        spare,
        left: (content - WIDE_W) / 2 - spare,
    })
}

const WIDE_CHOOSER_GAP: i32 = 28;
const WIDE_CHOOSER_PREVIEW_H: i32 = 230;
const WIDE_CHOOSER_AUTHOR_GAP: i32 = 8;

const WIDE_CHOOSER_MORE_ROWS: i32 = 4;

pub fn compute_wide_choose_map_layout(
    screen_w: u32,
    screen_h: u32,
) -> Option<ChooseMapModalLayout> {
    let WideFrame { scale, spare, left } = wide_frame(screen_w, screen_h)?;
    let mut page = compute_choose_map_modal_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);

    let dx = left - page.mode_list.x;
    let longer = WIDE_CHOOSER_MORE_ROWS * ListMetrics::RETAIL.row_h;
    for list in [&mut page.mode_list, &mut page.map_list] {
        *list = list.translate(dx, 0);
        list.h += longer;
    }
    page.map_search = page.map_search.translate(dx, 0);

    page.preview = wide_side_preview(left);
    let menu = crate::ui::main_menu_shell::compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    page.title = menu.title;
    page.status_help = page.status_help.translate(-spare, 0);

    let preview = page.preview;
    let mut place = |id: u16, to: &dyn Fn(RectPx) -> RectPx| {
        if let Some(rect) = page.rects.get(id) {
            page.rects.insert(id, to(rect));
        }
    };
    place(0x468, &|_| preview);
    place(0x694, &|_| menu.title);
    place(0x695, &|rect| rect.translate(-spare, 0));

    place(0x7130, &|rect| RectPx::new(left, rect.y, WIDE_W, rect.h));
    for id in [0x7131, 0x7132] {
        place(id, &|rect| rect.translate(dx, 0));
    }
    place(CHOOSE_MAP_AUTHOR, &|rect| {
        let y = preview.y + preview.h + WIDE_CHOOSER_AUTHOR_GAP;
        RectPx::new(preview.x, y, preview.w, rect.h)
    });
    Some(page.scaled_rects(scale))
}

fn wide_side_preview(left: i32) -> RectPx {
    let page = compute_choose_map_modal_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    let lists_w = page.map_list.x + page.map_list.w - page.mode_list.x;
    let x = left + lists_w + WIDE_CHOOSER_GAP;
    let y = page.mode_list.y;
    RectPx::new(x, y, left + WIDE_W - x, WIDE_CHOOSER_PREVIEW_H)
}

pub fn compute_wide_side_preview(screen_w: u32, screen_h: u32) -> Option<RectPx> {
    let WideFrame { scale, left, .. } = wide_frame(screen_w, screen_h)?;
    Some(scale.scale_rect(wide_side_preview(left)))
}

pub fn compute_wide_random_map_setup_layout(
    screen_w: u32,
    screen_h: u32,
) -> Option<RandomMapSetupLayout> {
    let WideFrame { scale, spare, left } = wide_frame(screen_w, screen_h)?;
    let mut page = compute_random_map_setup_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);

    let dx = left - page.label_rects[0].x;
    let shift = |rect: &mut RectPx| *rect = rect.translate(dx, 0);
    page.label_rects.iter_mut().for_each(shift);
    page.control_rects.iter_mut().for_each(shift);
    page.advanced_label_rects.iter_mut().for_each(shift);
    page.advanced_control_rects.iter_mut().for_each(shift);
    for id in RandomMapSetupLayout::UNDER_OPTIONS {
        if let Some(rect) = page.rects.get(id) {
            page.rects.insert(id, rect.translate(dx, 0));
        }
    }

    let menu = crate::ui::main_menu_shell::compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    page.title = menu.title;
    page.status_help = page.status_help.translate(-spare, 0);
    page.preview = wide_side_preview(left);
    page.rects.insert(0x694, page.title);
    page.rects.insert(0x695, page.status_help);
    page.rects.insert(0x468, page.preview);
    Some(page.scaled_rects(scale))
}

fn wide_browser(
    mut page: SavedSeedLayout,
    frame: WideFrame,
    preview: bool,
) -> SavedSeedLayout {
    let WideFrame { scale, spare, left } = frame;
    let dx = match preview {
        true => left - page.list.x,
        false => -(spare / 2),
    };
    page.prompt = page.prompt.translate(dx, 0);
    page.list = page.list.translate(dx, 0);
    page.name_edit = page.name_edit.map(|rect| rect.translate(dx, 0));
    let menu = crate::ui::main_menu_shell::compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    page.title = menu.title;
    page.blank = page.blank.translate(-spare, 0);
    page.scaled_rects(scale)
}

pub fn compute_wide_saved_seed_layout(
    mode: SavedSeedMode,
    screen_w: u32,
    screen_h: u32,
) -> Option<SavedSeedLayout> {
    let frame = wide_frame(screen_w, screen_h)?;
    let page = compute_saved_seed_layout(mode, SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    Some(wide_browser(page, frame, true))
}

pub fn compute_wide_setups_layout(
    screen_w: u32,
    screen_h: u32,
    panel_map: bool,
) -> Option<SavedSeedLayout> {
    let frame = wide_frame(screen_w, screen_h)?;
    let page = compute_setups_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32);
    let title = frame.scale.scale_rect(page.title);
    let mut layout = wide_browser(page, frame, !panel_map);
    if panel_map {
        layout.title = title;
    }
    Some(layout)
}

impl SkirmishShellLayout {

    fn with_rows(mut self, rows: usize) -> Self {
        let shown = shown_player_rows(rows);
        let pitch = self.rows.side_combos[1].y - self.rows.side_combos[0].y;
        let dy = (shown - SKIRMISH_ROW_COUNT) as i32 * pitch;
        for id in OPTIONS {
            if let Some(rect) = self.statics.get(id) {
                self.statics.insert(id, rect.translate(0, dy));
            }
        }
        self.shown_rows = shown;
        self.opponent_scrollbar = opponent_scrollbar_rect(&self.rows, shown);
        self
    }
}

const OPPONENT_SCROLLBAR_GAP: i32 = 12;

fn opponent_scrollbar_rect(rows: &SkirmishRowRects, shown: usize) -> RectPx {
    let first = rows.team_combos[0];
    let last = rows.team_combos[shown - 1];
    let top = first.y + 1;
    let bottom = last.y + COMBO_FACE_H - 1;
    RectPx::new(
        first.x + first.w + OPPONENT_SCROLLBAR_GAP,
        top,
        ListMetrics::RETAIL.scrollbar_w + 2,
        bottom - top,
    )
}

const MAP_SEARCH_H: i32 = 17;
const MAP_SEARCH_LIST_SHIFT: i32 = MAP_SEARCH_H + 3;

const LIST_WIDEN: i32 = 20;

fn widen_left(rect: RectPx) -> RectPx {
    RectPx::new(rect.x - LIST_WIDEN, rect.y, rect.w + LIST_WIDEN, rect.h)
}

pub const CHOOSE_MAP_AUTHOR: u16 = 0x7133;

pub fn compute_choose_map_modal_layout(screen_w: u32, screen_h: u32) -> ChooseMapModalLayout {
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);

    let map_list = child_window(225, 78, 130, 211);
    let map_list = RectPx::new(map_list.x, map_list.y, map_list.w + LIST_WIDEN, map_list.h);

    let mut rects = layout_data::place(
        "0x6B",
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w,
        screen_h,
    );

    if let Some(author) = rects.get(CHOOSE_MAP_AUTHOR) {
        rects.insert(CHOOSE_MAP_AUTHOR, author.translate(0, -2));
    }
    let at = |id| rects.get(id).unwrap_or_default();
    ChooseMapModalLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        dialog: RectPx::new(0, 0, screen_w, screen_h),
        mode_list: widen_left(child_window(77, 78, 130, 211)),
        map_list: RectPx::new(
            map_list.x,
            map_list.y + MAP_SEARCH_LIST_SHIFT,
            map_list.w,
            map_list.h - MAP_SEARCH_LIST_SHIFT,
        ),
        map_search: RectPx::new(map_list.x, map_list.y, map_list.w, MAP_SEARCH_H),
        title: at(0x694),
        status_help: at(0x695),
        preview: at(0x468),
        rects,
    }
}

pub fn compute_random_map_setup_layout(screen_w: u32, screen_h: u32) -> RandomMapSetupLayout {
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);
    let rects = layout_data::place(
        "0x105",
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w,
        screen_h,
    );
    let at = |id| rects.get(id).unwrap_or_default();
    RandomMapSetupLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        dialog: RectPx::new(0, 0, screen_w, screen_h),
        label_rects: SETUP_ROWS.map(|(_, y, h, _)| dlu_rect(SETUP_LABEL_X, y, SETUP_LABEL_W, h)),

        control_rects: SETUP_ROWS.map(|(y, _, _, h)| {
            let window = if h == SETUP_TRACKBAR_H {
                child_window
            } else {
                dlu_rect
            };
            window(SETUP_CONTROL_X, y, SETUP_CONTROL_W, h)
        }),
        title: at(0x694),
        preview: at(0x468),
        advanced_label_rects: SETUP_ADVANCED_ROW_Y
            .map(|y| dlu_rect(SETUP_LABEL_X, y - 1, SETUP_LABEL_W, SETUP_TRACKBAR_H + 2)),
        advanced_control_rects: SETUP_ADVANCED_ROW_Y
            .map(|y| child_window(SETUP_CONTROL_X, y, SETUP_CONTROL_W, SETUP_TRACKBAR_H)),
        status_help: at(0x695),
        rects,
    }
}

pub fn random_map_setup_dropdown_rect(
    layout: &RandomMapSetupLayout,
    row: usize,
    item_count: usize,
) -> RectPx {
    let face = combo_face_rect(layout.control_rects[row], layout.scale);
    let top = face.y + face.h;
    let mut bottom = top + ListMetrics::combo(layout.scale).row_h * item_count as i32;

    for (index, &control) in layout.control_rects.iter().enumerate().skip(row + 1) {
        let text = if index + 1 == layout.control_rects.len() {
            jimao_gui::shell::trackbar::value_text_rect(control, layout.scale)
        } else {
            combo_text_rect(control, layout.scale)
        };
        if text.y < bottom && bottom < text.y + text.h {
            bottom = text.y + text.h;
        }
    }
    RectPx::new(face.x, top, face.w, bottom - top)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedSeedMode {
    Load,
    Save,
    Delete,
}

impl SavedSeedMode {

    pub const fn template(self) -> (&'static str, u16, u16) {
        match self {
            Self::Load => ("0xB7", 0x525, 0x40F),
            Self::Save => ("0x2B4", 0x527, 0x6C7),
            Self::Delete => ("0x2B5", 0x528, 0x6C8),
        }
    }

    pub const fn action_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Load => ("GUI:Load", "Load"),
            Self::Save => ("GUI:Save", "Save"),
            Self::Delete => ("GUI:Delete", "Delete"),
        }
    }

    pub const fn title_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Load => ("JIM:RandomMapLoad", "Load Map"),
            Self::Save => ("JIM:RandomMapSave", "Save Map"),
            Self::Delete => ("JIM:RandomMapDelete", "Delete Map"),
        }
    }

    pub const fn map_prompt_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Load => ("JIM:RandomMapLoadPrompt", "Choose a saved map to generate."),
            Self::Save => ("JIM:RandomMapSavePrompt", "Name the map and choose a slot."),
            Self::Delete => ("JIM:RandomMapDeletePrompt", "Choose a saved map to delete."),
        }
    }

    pub const fn prompt_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Load => ("GUI:SelectMission", "Select a mission"),
            Self::Save => ("GUI:SaveMission", "Save mission"),
            Self::Delete => ("GUI:DeleteMission", "Delete mission"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedSeedLayout {

    pub scale: ShellScale,
    pub screen: RectPx,
    pub dialog: RectPx,
    pub title: RectPx,
    pub prompt: RectPx,
    pub list: RectPx,

    pub name_edit: Option<RectPx>,
    pub action: RectPx,

    pub convert: Option<RectPx>,

    pub load: Option<RectPx>,
    pub delete: Option<RectPx>,
    pub back: RectPx,
    pub blank: RectPx,
}

impl SavedSeedLayout {

    pub fn is_wide(&self) -> bool {
        self.scale.is_anchored_right()
    }
}

pub fn compute_saved_seed_layout(
    mode: SavedSeedMode,
    screen_w: u32,
    screen_h: u32,
) -> SavedSeedLayout {
    let (screen_w, screen_h) = (screen_w as i32, screen_h as i32);
    let (dialog, list, action) = mode.template();
    let rects = layout_data::place(
        dialog,
        crate::ui::shell::geom::RETAIL_SCALE,
        screen_w,
        screen_h,
    );
    let at = |id| rects.get(id).unwrap_or_default();
    SavedSeedLayout {
        scale: crate::ui::shell::geom::RETAIL_SCALE,
        screen: RectPx::new(0, 0, screen_w, screen_h),
        dialog: RectPx::new(0, 0, screen_w, screen_h),
        title: at(0x694),
        prompt: at(0x40C),
        list: at(list),
        name_edit: rects.get(0x526),
        action: at(action),
        convert: None,
        load: None,
        delete: None,
        back: at(0x686),
        blank: at(0x695),
    }
}

scaled_rects!(SkirmishRowRects {
    ai_type_combos,
    side_combos,
    start_combos,
    team_combos
});
scaled_rects!(SkirmishShellLayout {
    [scale, screen]
    right_panel, statics, map_preview, player_name, rows, color_combos, flags, row_numbers,
    opponent_scrollbar, status_help, warning_monitor;
    keep: shown_rows, wide
});
scaled_rects!(ChooseMapModalLayout {
    [scale, screen]
    dialog, mode_list, map_list, map_search, title, status_help, preview, rects
});
scaled_rects!(RandomMapSetupLayout {
    [scale, screen]
    dialog, label_rects, control_rects, title, preview, advanced_label_rects,
    advanced_control_rects, status_help, rects
});
scaled_rects!(SavedSeedLayout {
    [scale, screen]
    dialog, title, prompt, list, name_edit, action, convert, load, delete, back, blank
});

pub fn compute_layout_on(scale: ShellScale, screen_w: u32, screen_h: u32) -> SkirmishShellLayout {
    if scale.is_unscaled() {
        compute_layout(screen_w, screen_h)
    } else {
        compute_layout(SHELL_BASE_W as u32, SHELL_BASE_H as u32).scaled_rects(scale)
    }
}

pub fn compute_setups_layout(screen_w: u32, screen_h: u32) -> SavedSeedLayout {
    let mut layout = compute_saved_seed_layout(SavedSeedMode::Save, screen_w, screen_h);
    layout.load = Some(layout.action.translate(0, SDBTNBKGD_H));
    layout.delete = Some(layout.action.translate(0, 2 * SDBTNBKGD_H));
    layout
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::AdvancedField;
    use super::RandomMapSetupControl;
    use crate::ui::skirmish_shell::random_map_page::control_at as random_map_setup_control_at_view;

    #[test]
    fn the_wide_panel_map_page_centres_the_four_by_three_controls() {
        use super::{
            HEADINGS, LAYOUT_SWITCH, OPTIONS, RectPx, SKIRMISH_LONG_ROW_COUNT,
            compute_layout_for_rows, compute_wide_panel_map_layout as panel_map,
        };
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (2560, 1440)]
            .into_iter()
            .chain([(3440, 1440), (3840, 2160)])
        {
            let large = super::compute_wide_layout(w, h).expect("large preview");
            for players in [2, 8, 30] {
                let page = panel_map(w, h, players).expect("panel preview");
                let base = fit_window(w, h, |w, h| compute_layout_for_rows(w, h, players));
                assert!(page.is_wide() && !page.keeps_monitor(), "{w}x{h}");
                assert!(large.is_wide() && large.keeps_monitor(), "{w}x{h}");
                assert!(!base.is_wide() && base.statics.get(LAYOUT_SWITCH).is_none());
                assert_eq!(page.right_panel, large.right_panel, "{w}x{h}");
                assert_eq!(page.static_rect(LAYOUT_SWITCH), large.static_rect(LAYOUT_SWITCH));
                assert_eq!(page.shown_rows, base.shown_rows, "{w}x{h}");
                let switch = page.static_rect(LAYOUT_SWITCH);
                assert!(switch.y >= page.static_rect(0x7102).y + page.static_rect(0x7102).h - 1);
                assert!(switch.y + switch.h <= page.static_rect(0x5C0).y, "{w}x{h}");
                assert!(page.map_preview.x >= page.right_panel.top.x, "{w}x{h}");

                let step = page.scale.factor().ceil() as i32 + 1;
                let mut pairs: Vec<(RectPx, RectPx)> = OPTIONS
                    .into_iter()
                    .chain(HEADINGS..HEADINGS + 5)
                    .chain([0x6A0])
                    .map(|id| (page.static_rect(id), base.static_rect(id)))
                    .collect();
                pairs.push((page.player_name, base.player_name));
                pairs.push((page.opponent_scrollbar, base.opponent_scrollbar));
                for slot in 0..SKIRMISH_LONG_ROW_COUNT {
                    pairs.push((page.rows.side_combos[slot], base.rows.side_combos[slot]));
                    pairs.push((page.rows.start_combos[slot], base.rows.start_combos[slot]));
                    pairs.push((page.rows.team_combos[slot], base.rows.team_combos[slot]));
                    pairs.push((page.color_combos[slot], base.color_combos[slot]));
                    pairs.push((page.flags[slot], base.flags[slot]));
                    pairs.push((page.row_numbers[slot], base.row_numbers[slot]));
                }
                for (index, (wide, base)) in pairs.into_iter().enumerate() {
                    assert!((wide.x - base.x).abs() <= step, "{index} at {w}x{h}");
                    assert_eq!((wide.y, wide.h), (base.y, base.h), "{index} at {w}x{h}");
                    assert!(wide.x + wide.w <= page.right_panel.top.x, "{index} at {w}x{h}");
                }
            }
        }
        for (w, h) in [(800, 600), (1024, 768), (1920, 1200)] {
            assert!(panel_map(w, h, 8).is_none(), "{w}x{h}");
        }
    }

    #[test]
    fn the_wide_pages_over_skirmish_keep_the_choosers_preview() {
        use super::{
            RandomMapSetupLayout, RectPx, SavedSeedMode, compute_saved_seed_layout,
            compute_setups_layout, compute_wide_choose_map_layout as wide_chooser,
            compute_wide_random_map_setup_layout as wide_random_map,
            compute_wide_saved_seed_layout as wide_seeds,
            compute_wide_setups_layout as wide_setups, compute_wide_side_preview,
        };
        let within = |inner: RectPx, outer: RectPx| {
            inner.x >= outer.x
                && inner.y >= outer.y
                && inner.x + inner.w <= outer.x + outer.w
                && inner.y + inner.h <= outer.y + outer.h
        };
        let modes = [SavedSeedMode::Load, SavedSeedMode::Save, SavedSeedMode::Delete];
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (2560, 1440)]
            .into_iter()
            .chain([(3440, 1440), (3840, 2160)])
        {
            let chooser = wide_chooser(w, h).expect("wide chooser");
            let preview = chooser.preview;
            assert_eq!(compute_wide_side_preview(w, h), Some(preview), "{w}x{h}");
            let panel_x = chooser.scale.scale_rect(RectPx::new(632, 0, 1, 1)).x;
            let strip_y = chooser.scale.scale_rect(RectPx::new(0, 568, 1, 1)).y;
            let content = RectPx::new(0, 0, panel_x, strip_y);

            let page = wide_random_map(w, h).expect("wide 0x105");
            assert!(page.is_wide(), "{w}x{h}");
            assert_eq!((page.preview, page.rect(0x468)), (preview, preview));
            assert_eq!((page.title, page.scale), (chooser.title, chooser.scale));
            assert_eq!(page.label_rects[0].x, chooser.mode_list.x, "{w}x{h}");
            let ground = page.options_ground();
            assert!(within(ground, content), "{ground:?} at {w}x{h}");
            assert!(ground.x + ground.w <= preview.x, "{ground:?} at {w}x{h}");
            let faces = page
                .control_rects
                .map(|rect| super::combo_face_rect(rect, page.scale));
            let parts = (page.label_rects.into_iter())
                .chain(faces)
                .chain(page.advanced_label_rects)
                .chain(page.advanced_control_rects)
                .chain(RandomMapSetupLayout::UNDER_OPTIONS.map(|id| page.rect(id)))
                .chain([AdvancedField::advanced_scrollbar_rect(&page)]);
            for (index, part) in parts.enumerate() {
                assert!(part.w > 0 && within(part, ground), "{index} at {w}x{h}");
            }
            for id in [
                0x6C5, 0x6C2, 0x6C3, 0x6C4, 0x7401, 0x7402, 0x7403, 0x7404, 0x5C0,
            ] {
                assert!(page.rect(id).x >= panel_x, "{id:#x} at {w}x{h}");
            }
            let base = fit_window(w, h, compute_random_map_setup_layout);
            assert!(!base.is_wide(), "{w}x{h}");

            for row in 0..6 {
                let gap = |page: &RandomMapSetupLayout| {
                    page.control_rects[row].x - page.label_rects[row].x
                };
                assert!((gap(&page) - gap(&base)).abs() <= 1, "{row} at {w}x{h}");
            }

            let step = chooser.scale.factor().ceil() as i32 + 1;
            let seeds = modes.map(|mode| {
                let base = fit_window(w, h, |w, h| compute_saved_seed_layout(mode, w, h));
                (wide_seeds(mode, w, h).expect("wide browser"), base)
            });
            let setups = fit_window(w, h, compute_setups_layout);
            let beside = wide_setups(w, h, false).expect("wide Setups");
            let centred = wide_setups(w, h, true).expect("wide Setups");
            for (page, base) in seeds
                .into_iter()
                .chain([(beside, setups.clone()), (centred, setups)])
            {
                assert!(page.is_wide() && !base.is_wide(), "{w}x{h}");
                assert!((page.list.w - base.list.w).abs() <= 1, "{w}x{h}");
                assert_eq!((page.list.y, page.list.h), (base.list.y, base.list.h));
                let parts = [Some(page.list), page.name_edit];
                assert!(parts.into_iter().flatten().all(|part| within(part, content)));
                let buttons = [Some(page.action), page.load, page.delete, Some(page.back)];
                for (button, base) in buttons.into_iter().flatten().zip(
                    [Some(base.action), base.load, base.delete, Some(base.back)]
                        .into_iter()
                        .flatten(),
                ) {
                    assert!(button.x >= panel_x && button.y == base.y, "{w}x{h}");
                }
                if page.title == chooser.title {
                    assert_eq!(page.list.x, chooser.mode_list.x, "{w}x{h}");
                    assert!(parts.into_iter().flatten().all(|part| part.x + part.w <= preview.x));
                } else {
                    assert!((page.list.x - base.list.x).abs() <= step, "{w}x{h}");
                }
            }
            assert_eq!(wide_setups(w, h, false).unwrap().title, chooser.title);
            assert_ne!(wide_setups(w, h, true).unwrap().title, chooser.title);
        }
        for (w, h) in [(800, 600), (1024, 768), (1920, 1200)] {
            assert!(wide_random_map(w, h).is_none(), "{w}x{h}");
            assert!(modes.iter().all(|&mode| wide_seeds(mode, w, h).is_none()));
            assert!(wide_setups(w, h, false).is_none() && wide_setups(w, h, true).is_none());
            assert!(compute_wide_side_preview(w, h).is_none(), "{w}x{h}");
        }
    }

    #[test]
    fn the_wide_chooser_stands_where_wide_skirmish_does() {
        use super::{CHOOSE_MAP_AUTHOR, RectPx, compute_wide_choose_map_layout as wide_chooser};
        let apart = |a: RectPx, b: RectPx| {
            a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
        };
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (2560, 1440)]
            .into_iter()
            .chain([(3440, 1440), (3840, 2160), (5120, 1440)])
        {
            let page = wide_chooser(w, h).expect("wide chooser");
            let skirmish = super::compute_wide_layout(w, h).expect("wide Skirmish");
            assert!(page.is_wide(), "{w}x{h}");
            assert_eq!(page.scale, skirmish.scale, "{w}x{h}");
            assert_eq!(page.title, skirmish.statics.get(super::TITLE_STATIC).unwrap());

            let line = |rect: RectPx| (rect.x, rect.y, rect.h);
            assert_eq!(line(page.status_help), line(skirmish.status_help));
            assert_eq!(page.rect(0x468), page.preview, "{w}x{h}");

            assert_eq!(page.mode_list.x, skirmish.map_preview.x, "{w}x{h}");

            let panel_x = page.scale.scale_rect(RectPx::new(632, 0, 1, 1)).x;
            let strip_y = page.scale.scale_rect(RectPx::new(0, 568, 1, 1)).y;
            for id in [0x6C5, 0x583, 0x7120, 0x5C0] {
                assert!(page.rect(id).x >= panel_x, "{id:#x} at {w}x{h}");
            }
            let parts = [
                page.mode_list,
                page.map_search,
                page.map_list,
                page.preview,
                page.rect(CHOOSE_MAP_AUTHOR),
                page.rect(0x7131),
                page.rect(0x7132),
                page.rect(0x7130),
            ];
            for (index, &part) in parts.iter().enumerate() {
                assert!(part.w > 0 && part.h > 0 && part.x >= 0, "{index} at {w}x{h}");
                assert!(part.x + part.w <= panel_x, "{index} at {w}x{h}");
                assert!(part.y + part.h <= strip_y, "{index} at {w}x{h}");
                for (other, &next) in parts.iter().enumerate().skip(index + 1) {
                    assert!(apart(part, next), "{index} and {other} at {w}x{h}");
                }
            }

            use crate::ui::skirmish_shell::choose_map_page::text_shade;
            for (id, centred) in [(0x7130, true), (0x7131, true), (0x7132, true)]
                .into_iter()
                .chain([(CHOOSE_MAP_AUTHOR, false)])
            {
                let rect = page.rect(id);
                let shade = text_shade(rect, (rect.w, rect.h), centred, page.scale);
                assert!(shade.x >= 0 && shade.y >= 0, "{id:#x} at {w}x{h}");
                assert!(shade.x + shade.w <= panel_x, "{id:#x} at {w}x{h}");
                for &part in &parts[..4] {
                    assert!(apart(shade, part), "{id:#x} at {w}x{h}");
                }

                let short = text_shade(rect, (rect.w / 2, rect.h / 2), centred, page.scale);
                assert!((2 * short.x + short.w - (2 * rect.x + rect.w)).abs() <= 2);
                assert_eq!(short.y > shade.y, centred, "{id:#x} at {w}x{h}");
            }

            let base = fit_window(w, h, compute_choose_map_modal_layout);
            assert!(!base.is_wide(), "{w}x{h}");
            let row = super::ListMetrics::scaled(page.scale).row_h;
            for (list, base) in [
                (page.mode_list, base.mode_list),
                (page.map_list, base.map_list),
            ] {
                assert!((list.w - base.w).abs() <= 1, "{w}x{h}");
                assert!((list.h - base.h - 4 * row).abs() <= 4, "{w}x{h}");
            }
            let ends = [page.mode_list, page.map_list].map(|list| list.y + list.h);
            assert!((ends[0] - ends[1]).abs() <= 1, "{w}x{h}");
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1920, 1200)] {
            assert!(wide_chooser(w, h).is_none(), "{w}x{h}");
            assert!(super::compute_wide_layout(w, h).is_none(), "{w}x{h}");
        }
    }

    fn random_map_setup_control_at(
        layout: &super::RandomMapSetupLayout,
        x: i32,
        y: i32,
        ares: bool,
    ) -> Option<RandomMapSetupControl> {
        random_map_setup_control_at_view(layout, x, y, false, false, ares, 0)
    }
    use super::{
        ChooseMapModalButton, RectPx, SavedSeedMode, checkbox_icon_rect, checkbox_text_rect,
        combo_arrow_rect, combo_face_rect, combo_swatch_rect, combo_text_rect,
        compute_choose_map_modal_layout, compute_layout, compute_random_map_setup_layout,
        compute_saved_seed_layout, dlu_rect,
    };
    use crate::ui::shell::geom::fit_window;


    #[test]
    fn responsive_layouts_keep_the_window_as_screen_and_centre_the_shell() {

        let shell = fit_window(1920, 1080, compute_layout);
        assert_eq!(shell.screen, RectPx::new(0, 0, 1920, 1080));
        assert_eq!(shell.shell_origin(), (240, 0));
        assert_eq!(shell.shell_height(), 1080);

        let seeds = fit_window(1920, 1080, |w, h| {
            compute_saved_seed_layout(SavedSeedMode::Save, w, h)
        });
        assert_eq!(seeds.screen, RectPx::new(0, 0, 1920, 1080));
        let chooser = fit_window(1920, 1080, compute_choose_map_modal_layout);
        assert_eq!(chooser.screen, RectPx::new(0, 0, 1920, 1080));

        assert_eq!(chooser.dialog, RectPx::new(240, 0, 1440, 1080));
    }

    #[test]
    fn setups_page_stacks_load_and_delete_under_save_above_back() {
        use super::{SDBTNBKGD_H, compute_setups_layout};
        for layout in [
            compute_setups_layout(640, 480),
            compute_setups_layout(800, 600),
        ] {
            let load = layout.load.unwrap();
            let delete = layout.delete.unwrap();
            assert_eq!(load, layout.action.translate(0, SDBTNBKGD_H));
            assert_eq!(delete, load.translate(0, SDBTNBKGD_H));
            assert!(delete.y + delete.h <= layout.back.y, "{layout:?}");
        }

        let seeds = compute_saved_seed_layout(SavedSeedMode::Save, 800, 600);
        assert_eq!((seeds.load, seeds.delete), (None, None));
    }

    #[test]
    fn key_rects_match_800x600() {
        let layout = compute_layout(800, 600);
        assert_eq!(layout.static_rect(0x617), RectPx::new(644, 241, 156, 42));

        assert_eq!(layout.static_rect(0x7101), RectPx::new(644, 283, 156, 42));
        assert_eq!(layout.static_rect(0x5AA), RectPx::new(644, 325, 156, 42));
        assert_eq!(layout.map_preview, RectPx::new(644, 37, 144, 112));
        assert_eq!(layout.static_rect(0x5C0), RectPx::new(644, 535, 156, 42));
    }

    #[test]
    fn the_wide_page_stands_its_columns_beside_the_docked_panel() {
        use super::{
            RectPx, SEAT_MENU, SKIRMISH_ROW_COUNT, TEAM_MENU, compute_layout, compute_wide_layout,
        };
        let page = compute_wide_layout(1920, 1080).unwrap();
        assert_eq!(page.right_panel.top, RectPx::new(1618, 0, 302, 358));
        assert_eq!(page.map_preview, RectPx::new(48, 509, 997, 492));
        assert_eq!(page.static_rect(0x468), page.map_preview);
        assert_eq!(page.static_rect(0x617), RectPx::new(1639, 434, 281, 75));

        let authored = compute_layout(800, 600);
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (2560, 1440)]
            .into_iter()
            .chain([(3440, 1440), (3840, 2160)])
        {
            let page = compute_wide_layout(w, h).unwrap();
            let panel = page.right_panel.top;
            assert_eq!(panel.x + panel.w, w as i32, "{w}x{h}");
            let last = SKIRMISH_ROW_COUNT - 1;
            let column = [
                0x54E, 0x693, 0x696, 0x69A, 0x69D, 0x7505, 0x7506, 0x7507, 0x529, 0x511, 0x50C,
                TEAM_MENU, SEAT_MENU,
            ]
            .map(|id| page.static_rect(id));
            let rows_bottom = page.rows.team_combos[last].y
                + (f64::from(page.scale.factor()) * 24.0).ceil() as i32;
            assert!(rows_bottom < page.map_preview.y, "{w}x{h}");
            assert!(page.map_preview.y + page.map_preview.h < page.status_help.y);
            assert!(page.row_numbers[0].x >= 0 && page.status_help.x >= 0);
            assert!(page.row_numbers[0].x + page.row_numbers[0].w <= page.player_name.x);
            let roster = page.opponent_scrollbar;
            let options = column.iter().map(|rect| rect.x).min().unwrap();
            assert!(roster.x + roster.w < options, "{w}x{h}");
            assert!(page.map_preview.x + page.map_preview.w < options);
            for (index, rect) in column.iter().enumerate() {
                assert!(rect.x + rect.w <= panel.x, "{w}x{h} control {index}");

                for other in &column[index + 1..] {
                    assert!((rect.x, rect.y) != (other.x, other.y), "{w}x{h}");
                }
            }

            for id in [0x529, 0x511, 0x50C, TEAM_MENU, SEAT_MENU] {
                let (got, want) = (
                    page.scale.base_rect(page.static_rect(id)),
                    authored.static_rect(id),
                );
                assert_eq!((got.w, got.h), (want.w, want.h), "{w}x{h} {id:#x}");
            }
            let side = page.scale.base_rect(page.rows.side_combos[last]);
            let want = authored.rows.side_combos[last];
            assert_eq!((side.w, side.h), (want.w, want.h), "{w}x{h}");
        }
        for (w, h) in [(640, 480), (800, 600), (1024, 768), (1920, 1200)] {
            assert!(compute_wide_layout(w, h).is_none(), "{w}x{h}");
        }
        assert!(!authored.is_wide());
    }

    #[test]
    fn key_rects_match_640x480_formula() {
        let layout = compute_layout(640, 480);
        assert_eq!(layout.static_rect(0x617), RectPx::new(484, 241, 156, 42));

        assert_eq!(layout.static_rect(0x7101), RectPx::new(484, 283, 156, 42));
        assert_eq!(layout.static_rect(0x5AA), RectPx::new(484, 325, 156, 42));

        assert_eq!(layout.static_rect(0x7102), RectPx::new(484, 367, 156, 42));
        assert_eq!(layout.map_preview, RectPx::new(484, 37, 144, 112));
        assert_eq!(layout.static_rect(0x5C0), RectPx::new(484, 409, 156, 42));
    }

    #[test]
    fn represented_0102_player_name_one_pixel_fixup_is_applied() {
        let layout = compute_layout(800, 600);
        assert_eq!(layout.player_name, RectPx::new(58, 59, 151, 23));
    }

    #[test]
    fn color_combos_and_flags_do_not_right_anchor() {
        let layout_800 = compute_layout(800, 600);
        let layout_1024 = compute_layout(1024, 768);
        assert_eq!(layout_800.color_combos, layout_1024.color_combos);
        assert_eq!(layout_800.flags, layout_1024.flags);
        assert_eq!(layout_800.color_combos[0], RectPx::new(423, 59, 44, 119));
        assert_eq!(layout_800.flags[0], RectPx::new(225, 59, 48, 20));
    }

    #[test]
    fn a_map_past_eight_starts_grows_the_rows_into_the_room_under_the_options() {
        use super::{COMBO_FACE_H, SKIRMISH_LONG_ROW_COUNT, compute_layout_for_rows};
        let retail = compute_layout(800, 600);
        assert_eq!(compute_layout_for_rows(800, 600, 8), retail);
        let ten = compute_layout_for_rows(800, 600, 10).shown_rows;
        let thirty = compute_layout_for_rows(800, 600, 30);
        assert_eq!(
            (retail.shown_rows, ten, thirty.shown_rows),
            (8, 10, SKIRMISH_LONG_ROW_COUNT)
        );

        let pitch = retail.rows.side_combos[1].y - retail.rows.side_combos[0].y;
        assert_eq!(
            thirty.rows.side_combos[12].y,
            retail.rows.side_combos[7].y + 5 * pitch
        );
        let moved = |rect: RectPx| rect.translate(0, 5 * pitch);
        for id in [0x54E, 0x693, 0x696, 0x69A, 0x69D] {
            assert_eq!(thirty.static_rect(id), moved(retail.static_rect(id)));
        }
        assert_eq!(thirty.static_rect(0x50C), moved(retail.static_rect(0x50C)));
        assert_eq!(
            thirty.static_rect(crate::ui::skirmish_shell::layout::HEADINGS + 6),
            moved(retail.static_rect(crate::ui::skirmish_shell::layout::HEADINGS + 6))
        );
        let last_row_bottom = thirty.rows.side_combos[12].y + COMBO_FACE_H;
        assert!(last_row_bottom < thirty.static_rect(0x529).y);
        let options_bottom = [0x54E, 0x693, 0x696, 0x69A, 0x69D]
            .map(|id| thirty.static_rect(id))
            .iter()
            .map(|r| r.y + r.h)
            .max()
            .unwrap();
        assert!(options_bottom < thirty.status_help.y);
    }

    #[test]
    fn game_options_sits_second_in_every_panel() {
        use super::{SDBTNBKGD_H, compute_layout_for_rows};
        for layout in [
            compute_layout(640, 480),
            compute_layout_for_rows(800, 600, 30),
        ] {
            let column = [
                layout.static_rect(0x617),
                layout.static_rect(0x7101),
                layout.static_rect(0x5AA),
                layout.static_rect(0x7102),
            ];
            for pair in column.windows(2) {
                assert_eq!(pair[1], pair[0].translate(0, SDBTNBKGD_H));
            }
            let setups = layout.static_rect(0x7102);
            assert!(setups.y + setups.h <= layout.static_rect(0x5C0).y);
        }
    }

    #[test]
    fn row_combo_rects_match_800x600_resource_geometry() {
        let layout = compute_layout(800, 600);
        assert_eq!(
            layout.static_rect(crate::ui::skirmish_shell::layout::HEADINGS),
            RectPx::new(59, 34, 146, 16)
        );
        assert_eq!(layout.rows.ai_type_combos[0], RectPx::new(59, 85, 150, 120));
        assert_eq!(layout.rows.side_combos[0], RectPx::new(287, 59, 117, 120));
        assert_eq!(layout.color_combos[0], RectPx::new(423, 59, 44, 119));
        assert_eq!(layout.rows.start_combos[0], RectPx::new(486, 59, 38, 119));
        assert_eq!(layout.rows.team_combos[0], RectPx::new(546, 59, 38, 119));
    }

    #[test]
    fn setup_left_column_matches_800x600_resource_geometry() {
        let setup = compute_random_map_setup_layout(800, 600);

        assert_eq!(setup.control_rects[0], dlu_rect(179, 41, 150, 103));
        assert_eq!(
            setup.control_rects[1],
            dlu_rect(179, 65, 150, 101),
            "the time combo's dropdown is two DLU shorter"
        );
        assert_eq!(setup.control_rects[2], dlu_rect(179, 90, 150, 103));
        assert_eq!(
            setup.control_rects[5],
            RectPx::new(269, 265, 226, 22),
            "players is a trackbar, in its runtime window"
        );
        assert_eq!(setup.rect(0x621), dlu_rect(74, 257, 83, 15));
        assert_eq!(setup.rect(0x620), dlu_rect(246, 257, 83, 15));
        assert_eq!(setup.rect(0x6C6), dlu_rect(74, 219, 150, 11));
        assert_eq!(
            setup.rect(super::RandomMapSetupLayout::PROGRESS_BAR),
            dlu_rect(229, 217, 100, 21)
        );
    }

    #[test]
    fn advanced_sliders_and_toggle_fit_the_dialog() {
        let setup = compute_random_map_setup_layout(800, 600);
        let sliders = setup.advanced_control_rects;
        for pair in sliders.windows(2) {
            assert!(pair[0].y + pair[0].h <= pair[1].y, "{pair:?} overlap");
        }
        assert!(sliders[6].y + sliders[6].h <= setup.rect(0x6C6).y);
        assert!(setup.rect(0x7401).y >= setup.rect(0x6C4).y + setup.rect(0x6C4).h);
        assert!(setup.rect(0x7401).y + setup.rect(0x7401).h <= setup.rect(0x7402).y);
        assert!(setup.rect(0x7402).y + setup.rect(0x7402).h <= setup.rect(0x5C0).y);
        assert!(setup.rect(0x7401).y + setup.rect(0x7401).h <= setup.rect(0x5C0).y);
        assert!(setup.rect(0x7403).y >= setup.rect(0x7401).y + 2 * setup.rect(0x7401).h);
        assert!(setup.rect(0x7403).y + setup.rect(0x7403).h <= setup.rect(0x7404).y);
        assert!(setup.rect(0x7404).y + setup.rect(0x7404).h <= setup.rect(0x5C0).y);

        let water = sliders[AdvancedField::Water.row()];
        let (cx, cy) = (water.x + water.w / 2, water.y + water.h / 2);
        assert_eq!(
            random_map_setup_control_at_view(&setup, cx, cy, true, false, false, 0),
            Some(RandomMapSetupControl::Advanced(AdvancedField::Water))
        );
        assert_eq!(
            random_map_setup_control_at_view(&setup, cx, cy, true, true, false, 0),
            Some(RandomMapSetupControl::ExtrasRow(AdvancedField::Water.row())),
            "the Extras view takes the sliders' rows"
        );
        assert_eq!(
            random_map_setup_control_at_view(&setup, cx, cy, false, false, false, 0),
            Some(RandomMapSetupControl::MapType0x405),
            "the basic view keeps the original rows"
        );
        let toggle = (setup.rect(0x7401).x + 4, setup.rect(0x7401).y + 4);
        assert_eq!(
            random_map_setup_control_at_view(&setup, toggle.0, toggle.1, false, false, false, 0),
            Some(RandomMapSetupControl::AdvancedToggle)
        );
    }

    #[test]
    fn advanced_scrollbar_sits_beside_the_sliders_and_maps_to_pages() {
        use crate::ui::shell::page::PageCue;
        use crate::ui::skirmish_shell::RandomMapSetupModalState as Modal;
        use crate::ui::skirmish_shell::page::Pointer;
        use crate::ui::skirmish_shell::random_map_page;
        let setup = compute_random_map_setup_layout(800, 600);
        let bar = AdvancedField::advanced_scrollbar_rect(&setup);
        let sliders = setup.advanced_control_rects;
        assert!(bar.x > sliders[0].x + sliders[0].w);
        assert_eq!(bar.y, sliders[0].y);
        assert_eq!(bar.y + bar.h, sliders[6].y + sliders[6].h);
        let (px, py) = (bar.x + bar.w / 2, bar.y + bar.h / 2);
        assert_eq!(
            random_map_setup_control_at_view(&setup, px, py, true, false, false, 0),
            Some(RandomMapSetupControl::AdvancedScrollbar)
        );

        let options = crate::map::rmg::options::RmgOptions {
            seed: 1,
            ..Default::default()
        };
        let mut modal = Modal::open(options, None, false);
        modal.toggle_advanced();
        let mut controller = crate::ui::shell::controller::DialogController::default();
        let mut at = |modal: &mut Modal, pointer, y| {
            random_map_page::pointer(&mut controller, modal, &setup, pointer, px, y).0
        };
        let (down, up) = (bar.y + bar.h - 2, bar.y + 2);
        assert_eq!(at(&mut modal, Pointer::Down, down), [PageCue::ListClick]);
        at(&mut modal, Pointer::Up, down);
        assert_eq!(modal.advanced_page, 1);
        assert_eq!(at(&mut modal, Pointer::Down, up), [PageCue::ListClick]);
        assert_eq!(modal.advanced_page, 0);
        at(&mut modal, Pointer::Up, up);

        let (low, high) = (bar.y + bar.h - 30, bar.y + 25);
        assert_eq!(at(&mut modal, Pointer::Down, low), [PageCue::ListClick]);
        assert_eq!(at(&mut modal, Pointer::Move, high), [PageCue::ListClick]);
        assert_eq!(modal.advanced_page, 0);
        at(&mut modal, Pointer::Up, high);
        assert!(at(&mut modal, Pointer::Move, low).is_empty());
        assert_eq!(modal.advanced_page, 0, "released");
    }

    #[test]
    fn setup_label_heights_are_not_uniform() {

        let setup = compute_random_map_setup_layout(800, 600);
        assert_eq!(setup.label_rects[0], dlu_rect(74, 40, 93, 14));
        assert_eq!(setup.label_rects[1], dlu_rect(74, 64, 93, 14));
        assert_eq!(setup.label_rects[2], dlu_rect(74, 90, 93, 12));
        assert_eq!(setup.label_rects[4], dlu_rect(74, 138, 93, 12));
        assert_eq!(setup.label_rects[5], dlu_rect(74, 162, 93, 14));
    }

    #[test]
    fn setup_shares_the_choose_map_frame_and_right_column() {
        let choose = compute_choose_map_modal_layout(800, 600);
        let setup = compute_random_map_setup_layout(800, 600);

        assert_eq!(setup.screen, choose.screen);
        assert_eq!(setup.dialog, choose.dialog);

        assert_eq!(setup.rect(0x6C5), choose.rect(0x6C5));
        assert_eq!(setup.rect(0x5C0), choose.rect(0x5C0));
        assert_eq!(setup.title, choose.title);
        assert_eq!(setup.preview, choose.preview);

        assert_eq!(setup.rect(0x6C2), choose.rect(0x583));
    }

    #[test]
    fn setup_hit_test_returns_controls_in_draw_order() {
        let setup = compute_random_map_setup_layout(800, 600);
        let centre = |rect: RectPx| (rect.x + rect.w / 2, rect.y + 2);

        let (x, y) = centre(setup.control_rects[0]);
        assert_eq!(
            random_map_setup_control_at(&setup, x, y, false),
            Some(RandomMapSetupControl::MapType0x405)
        );
        let (x, y) = centre(setup.control_rects[5]);
        assert_eq!(
            random_map_setup_control_at(&setup, x, y, false),
            Some(RandomMapSetupControl::Players0x3eb)
        );
        let (x, y) = centre(setup.rect(0x621));
        assert_eq!(
            random_map_setup_control_at(&setup, x, y, false),
            Some(RandomMapSetupControl::Randomize0x621)
        );
        let (x, y) = centre(setup.rect(0x620));
        assert_eq!(
            random_map_setup_control_at(&setup, x, y, false),
            Some(RandomMapSetupControl::Generate0x620)
        );
        assert_eq!(random_map_setup_control_at(&setup, 0, 0, false), None);
    }

    #[test]
    fn collapsed_combo_helpers_follow_owner_draw_constants() {
        let rect = RectPx::new(423, 59, 44, 119);

        assert_eq!(
            combo_face_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(423, 59, 44, 24)
        );
        assert_eq!(
            combo_arrow_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(448, 60, 0, 0)
        );
        assert_eq!(
            combo_text_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(425, 59, 24, 24)
        );
        assert_eq!(
            combo_swatch_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(425, 61, 20, 20)
        );
    }

    #[test]
    fn option_label_static_rects_preserve_resource_positions() {
        for layout in [
            compute_layout(640, 480),
            compute_layout(800, 600),
            compute_layout(1024, 768),
        ] {
            assert_eq!(
                layout.static_rect(crate::ui::skirmish_shell::layout::HEADINGS + 5),
                RectPx::new(302, 286, 90, 16)
            );
            assert_eq!(
                layout.static_rect(crate::ui::skirmish_shell::layout::HEADINGS + 6),
                RectPx::new(302, 314, 90, 16)
            );
            assert_eq!(
                layout.static_rect(crate::ui::skirmish_shell::layout::HEADINGS + 7),
                RectPx::new(302, 341, 90, 16)
            );
        }
    }

    #[test]
    fn checkbox_rects_match_800x600_final_geometry() {
        let layout = compute_layout(800, 600);
        assert_eq!(layout.static_rect(0x54E), RectPx::new(71, 286, 150, 16));
        assert_eq!(layout.static_rect(0x693), RectPx::new(71, 314, 150, 16));
        assert_eq!(layout.static_rect(0x696), RectPx::new(71, 341, 150, 16));
        assert_eq!(layout.static_rect(0x69A), RectPx::new(71, 371, 155, 16));
        assert_eq!(layout.static_rect(0x69D), RectPx::new(302, 369, 249, 18));
    }

    #[test]
    fn checkbox_icon_and_text_rects_follow_owner_draw_constants() {
        let rect = RectPx::new(71, 286, 150, 16);

        assert_eq!(
            checkbox_icon_rect(rect, crate::ui::shell::geom::RETAIL_SCALE),
            RectPx::new(71, 286, 18, 18)
        );
        assert_eq!(
            checkbox_text_rect(rect, crate::ui::shell::geom::RETAIL_SCALE).x,
            rect.x + 26
        );
    }

    #[test]
    fn right_panel_globals_match_research_modes() {
        let a = compute_layout(800, 600);
        assert_eq!(a.right_panel.top, RectPx::new(632, 0, 168, 199));
        assert_eq!(a.right_panel.tile, RectPx::new(632, 199, 168, 42));
        assert_eq!(a.right_panel.tile_count, 9);
        assert_eq!(a.right_panel.bottom, RectPx::new(632, 577, 168, 23));

        let b = compute_layout(1024, 768);
        assert_eq!(b.right_panel.top, RectPx::new(744, 84, 168, 199));
        assert_eq!(b.right_panel.tile, RectPx::new(744, 283, 168, 42));
        assert_eq!(b.right_panel.tile_count, 9);
        assert_eq!(b.right_panel.bottom, RectPx::new(744, 661, 168, 23));

        let c = compute_layout(640, 480);
        assert_eq!(c.right_panel.top, RectPx::new(472, 0, 168, 199));
        assert_eq!(c.right_panel.tile, RectPx::new(472, 199, 168, 42));
        assert_eq!(c.right_panel.tile_count, 6);
        assert_eq!(c.right_panel.bottom, RectPx::new(472, 451, 168, 29));
    }

    #[test]
    fn choose_map_modal_layout_matches_verified_0x6b_geometry() {
        let layout = compute_choose_map_modal_layout(800, 600);

        assert_eq!(layout.screen, RectPx::new(0, 0, 800, 600));
        assert_eq!(layout.dialog, RectPx::new(0, 0, 800, 600));

        assert_eq!(layout.mode_list, RectPx::new(96, 127, 216, 344));

        assert_eq!(layout.map_list, RectPx::new(338, 147, 216, 324));
        assert_eq!(layout.rect(0x6C5), RectPx::new(644, 199, 156, 42));
        assert_eq!(layout.rect(0x583), RectPx::new(644, 241, 156, 42));
        assert_eq!(layout.rect(0x5C0), RectPx::new(644, 535, 156, 42));
        assert_eq!(layout.title, RectPx::new(635, 3, 163, 17));
        assert_eq!(layout.rect(0x7130), RectPx::new(120, 33, 386, 20));
        assert_eq!(layout.rect(0x7131), RectPx::new(96, 98, 215, 16));
        assert_eq!(layout.rect(0x7132), RectPx::new(338, 98, 215, 16));

        assert_eq!(layout.map_search, RectPx::new(338, 127, 216, 17));
        assert_eq!(layout.rect(0x7120), RectPx::new(644, 283, 156, 42));
        assert_eq!(layout.status_help, RectPx::new(10, 578, 456, 21));
        assert_eq!(layout.preview, RectPx::new(644, 37, 144, 112));
    }

    #[test]
    fn choose_map_modal_high_res_preserves_lists_and_offsets_shell_helpers() {
        let layout = compute_choose_map_modal_layout(1024, 768);

        assert_eq!(layout.screen, RectPx::new(0, 0, 1024, 768));
        assert_eq!(layout.dialog, RectPx::new(0, 0, 1024, 768));

        assert_eq!(layout.mode_list, RectPx::new(96, 127, 216, 344));
        assert_eq!(layout.map_list, RectPx::new(338, 147, 216, 324));
        assert_eq!(layout.rect(0x6C5), RectPx::new(756, 283, 156, 42));
        assert_eq!(layout.rect(0x583), RectPx::new(756, 325, 156, 42));
        assert_eq!(layout.rect(0x5C0), RectPx::new(756, 619, 156, 42));
        assert_eq!(layout.title, RectPx::new(747, 87, 163, 17));
        assert_eq!(layout.rect(0x7130), RectPx::new(120, 33, 386, 20));
        assert_eq!(layout.rect(0x7131), RectPx::new(96, 98, 215, 16));
        assert_eq!(layout.rect(0x7132), RectPx::new(338, 98, 215, 16));
        assert_eq!(layout.status_help, RectPx::new(122, 662, 456, 21));
        assert_eq!(layout.preview, RectPx::new(756, 121, 144, 112));
    }

    #[test]
    fn choose_map_author_line_fits_between_the_preview_and_use_map() {
        for (w, h) in [(800, 600), (1024, 768)] {
            let chooser = compute_choose_map_modal_layout(w, h);
            let top = compute_layout(w, h).right_panel.top;
            let author = chooser.rect(super::CHOOSE_MAP_AUTHOR);
            assert!(author.y >= chooser.preview.y + chooser.preview.h);
            assert!(author.y + author.h <= chooser.rect(0x6C5).y);
            assert!(author.x >= top.x && author.x + author.w <= top.x + top.w);
        }
    }


    fn double(rect: RectPx) -> RectPx {
        RectPx::new(rect.x * 2, rect.y * 2, rect.w * 2, rect.h * 2)
    }

    #[test]
    fn responsive_layouts_are_identity_at_the_base_size() {
        assert_eq!(
            fit_window(800, 600, compute_layout),
            compute_layout(800, 600)
        );
        assert_eq!(
            fit_window(800, 600, compute_choose_map_modal_layout),
            compute_choose_map_modal_layout(800, 600)
        );
        assert_eq!(
            fit_window(800, 600, compute_random_map_setup_layout),
            compute_random_map_setup_layout(800, 600)
        );
        for mode in [
            SavedSeedMode::Load,
            SavedSeedMode::Save,
            SavedSeedMode::Delete,
        ] {
            assert_eq!(
                fit_window(800, 600, |w, h| compute_saved_seed_layout(mode, w, h)),
                compute_saved_seed_layout(mode, 800, 600)
            );
        }
    }

    #[test]
    fn responsive_skirmish_layout_doubles_the_verified_base_geometry() {
        let base = compute_layout(800, 600);
        let layout = fit_window(1600, 1200, compute_layout);

        assert_eq!(
            layout.scale,
            crate::ui::shell::geom::shell_scale(1600, 1200)
        );
        assert_eq!(layout.screen, RectPx::new(0, 0, 1600, 1200));
        for (rect, base_rect) in [
            (layout.static_rect(0x617), base.static_rect(0x617)),
            (layout.static_rect(0x5AA), base.static_rect(0x5AA)),
            (layout.static_rect(0x5C0), base.static_rect(0x5C0)),
            (layout.map_preview, base.map_preview),
            (layout.player_name, base.player_name),
            (layout.status_help, base.status_help),
            (
                layout.static_rect(crate::ui::skirmish_shell::layout::TITLE_STATIC),
                base.static_rect(crate::ui::skirmish_shell::layout::TITLE_STATIC),
            ),
            (
                layout.static_rect(crate::ui::skirmish_shell::layout::HEADINGS),
                base.static_rect(crate::ui::skirmish_shell::layout::HEADINGS),
            ),
            (layout.rows.side_combos[0], base.rows.side_combos[0]),
            (layout.rows.team_combos[7], base.rows.team_combos[7]),
            (layout.color_combos[0], base.color_combos[0]),
            (layout.flags[0], base.flags[0]),
            (layout.static_rect(0x529), base.static_rect(0x529)),
            (
                layout.static_rect(crate::ui::skirmish_shell::layout::HEADINGS + 7),
                base.static_rect(crate::ui::skirmish_shell::layout::HEADINGS + 7),
            ),
            (layout.static_rect(0x54E), base.static_rect(0x54E)),
        ] {
            assert_eq!(rect, double(base_rect));
        }

        assert_eq!(layout.right_panel.top.x + layout.right_panel.top.w, 1600);
        assert_eq!(layout.right_panel.top.h, 199 * 2);
        assert_eq!(layout.right_panel.tile_count, base.right_panel.tile_count);
    }

    #[test]
    fn responsive_hit_tests_follow_the_stretched_rects() {
        let base = compute_random_map_setup_layout(800, 600);
        let setup = fit_window(1600, 1200, compute_random_map_setup_layout);
        let face = setup.control_rects[0];

        assert_eq!(
            random_map_setup_control_at(&setup, face.x + face.w / 2, face.y + 2, false),
            Some(RandomMapSetupControl::MapType0x405)
        );

        let base_face = base.control_rects[0];
        assert_eq!(
            random_map_setup_control_at(&setup, base_face.x + 5, base_face.y + 2, false),
            None
        );
    }
}
