pub use jimao_gui::shell::geom::{RectPx, ScaledRects, ShellScale, layout_on};

pub const SHELL_BASE_W: i32 = 800;
pub const SHELL_BASE_H: i32 = 600;

pub const RETAIL_SCALE: ShellScale = ShellScale::unscaled(SHELL_BASE_W, SHELL_BASE_H);

pub const fn shell_scale(screen_w: i32, screen_h: i32) -> ShellScale {
    ShellScale::fit(SHELL_BASE_W, SHELL_BASE_H, screen_w, screen_h)
}

pub fn shell_scale_for_window(screen_w: i32, screen_h: i32) -> ShellScale {
    if matches!((screen_w, screen_h), (800, 600) | (640, 480)) {
        RETAIL_SCALE
    } else {
        shell_scale(screen_w, screen_h)
    }
}

pub fn fit_window<L: ScaledRects>(
    screen_w: u32,
    screen_h: u32,
    base: impl FnOnce(u32, u32) -> L,
) -> L {
    jimao_gui::shell::geom::fit_window(SHELL_BASE_W, SHELL_BASE_H, screen_w, screen_h, base)
}

pub(crate) fn room_chat_text_rect(chat: RectPx, log: RectPx, scale: ShellScale) -> RectPx {
    let tile = (26.0 * scale.factor()).round() as i32;
    let gap = (6.0 * scale.factor()).round() as i32;
    RectPx::new(chat.x, chat.y, (log.w - tile - gap).max(1), chat.h)
}

pub(crate) fn room_chat_send_rect(chat: RectPx, log: RectPx, scale: ShellScale) -> RectPx {
    let text = room_chat_text_rect(chat, log, scale);
    let tile_w = (26.0 * scale.factor()).round() as i32;
    let tile_h = (23.0 * scale.factor()).round() as i32;
    let gap = (6.0 * scale.factor()).round() as i32;
    RectPx::new(
        text.x + text.w + gap,
        chat.y - (1.0 * scale.factor()).round() as i32,
        tile_w,
        tile_h,
    )
}

pub const DLU_BASE_X: i32 = 6;
pub const DLU_BASE_Y: i32 = 13;

pub const RIGHT_PANEL_WIDTH: i32 = 168;
pub const RIGHT_PANEL_TOP_H: i32 = 199;
pub const RIGHT_PANEL_TILE_H: i32 = 42;
pub const RIGHT_PANEL_TILE_COUNT_CAP: i32 = 9;
pub const SDBTNANM_CELL_H: i32 = 42;
pub const LOWER_STRIP_H: i32 = 32;

pub const SDBTNANM_CELL_W_NARROW: i32 = 156;

pub const RIGHT_PANEL_FACE_W: u32 = 110;

pub(crate) const FAMILY_CAPTION_W: i32 = 116 - 2;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellAlign(pub u8);

impl ShellAlign {
    pub const NONE: ShellAlign = ShellAlign(0);
    pub const H_CENTER: ShellAlign = ShellAlign(0x01);
    pub const H_RIGHT: ShellAlign = ShellAlign(0x02);
    pub const V_CENTER: ShellAlign = ShellAlign(0x04);

    pub const PANEL_FACE: ShellAlign = ShellAlign(0x08);

    pub const BUTTON_CAPTION: ShellAlign = ShellAlign(0x01 | 0x04 | 0x08);

    pub const PANEL_TITLE: ShellAlign = ShellAlign(0x01 | 0x08);

    pub const ART_CAPTION: ShellAlign = ShellAlign(0x01 | 0x10);
    pub(crate) const SINGLE_LINE: ShellAlign = ShellAlign(0x10);

    pub fn contains(self, flag: ShellAlign) -> bool {
        (self.0 & flag.0) != 0
    }
}

impl std::ops::BitOr for ShellAlign {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        ShellAlign(self.0 | rhs.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RightPanelRects {
    pub top: RectPx,

    pub tile: RectPx,
    pub tile_count: i32,
    pub bottom: RectPx,

    scale: ShellScale,
    authored_tile: RectPx,
}

impl RightPanelRects {

    pub(crate) fn family_title_caption(self, title: RectPx) -> RectPx {
        let art = self.scale.scale_rect(RectPx::new(
            self.authored_tile.x + (RIGHT_PANEL_WIDTH - FAMILY_CAPTION_W) / 2,
            0,
            FAMILY_CAPTION_W,
            0,
        ));
        RectPx::new(art.x, title.y, art.w, title.h)
    }

    pub fn tile_row(&self, row: i32) -> RectPx {
        self.row_cell(row, self.authored_tile.w, self.authored_tile.h)
    }

    pub fn row_cell(&self, row: i32, w: i32, h: i32) -> RectPx {
        let tile = self.authored_tile;
        self.scale.scale_rect(RectPx::new(
            tile.x + tile.w - w,
            tile.y + row * tile.h,
            w,
            h,
        ))
    }

    pub fn translate(self, dx: i32, dy: i32) -> Self {
        debug_assert!(
            self.scale.is_unscaled(),
            "a scaled panel already fills its window"
        );
        Self {
            top: self.top.translate(dx, dy),
            tile: self.tile.translate(dx, dy),
            bottom: self.bottom.translate(dx, dy),
            authored_tile: self.authored_tile.translate(dx, dy),
            ..self
        }
    }

    pub fn scaled(self, scale: ShellScale) -> Self {
        debug_assert!(self.scale.is_unscaled(), "panels scale once, from 800x600");
        Self {
            top: scale.scale_rect(self.top),
            tile: scale.scale_rect(self.tile),
            tile_count: self.tile_count,
            bottom: scale.scale_rect(self.bottom),
            scale,
            authored_tile: self.authored_tile,
        }
    }

    pub fn stretch(&self) -> (f32, f32) {
        (
            (self.tile.w as f32 / RIGHT_PANEL_WIDTH as f32).max(1.0),
            (self.top.h as f32 / RIGHT_PANEL_TOP_H as f32).max(1.0),
        )
    }
}

pub fn mul_div_round(n: i32, numer: i32, denom: i32) -> i32 {
    let value = n * numer;
    if value >= 0 {
        (value + denom / 2) / denom
    } else {
        (value - denom / 2) / denom
    }
}

pub fn dlu_rect(x: i32, y: i32, w: i32, h: i32) -> RectPx {
    RectPx::new(
        mul_div_round(x, DLU_BASE_X, 4),
        mul_div_round(y, DLU_BASE_Y, 8),
        mul_div_round(w, DLU_BASE_X, 4),
        mul_div_round(h, DLU_BASE_Y, 8),
    )
}

pub fn child_window(x: i32, y: i32, w: i32, h: i32) -> RectPx {
    let rect = dlu_rect(x, y, w, h);
    RectPx::new(rect.x, rect.y, rect.w + 1, rect.h + 1)
}

pub fn dialog_origin(screen_w: i32, screen_h: i32) -> (i32, i32) {
    (
        if screen_w > 1023 {
            (screen_w - 800) / 2
        } else {
            0
        },
        if screen_h > 767 {
            (screen_h - 600) / 2
        } else {
            0
        },
    )
}

pub fn center_offset(screen: i32, base: i32) -> i32 {
    ((screen - base) / 2).max(0)
}

impl ScaledRects for RightPanelRects {
    fn scaled_rects(&self, scale: ShellScale) -> Self {
        self.scaled(scale)
    }
}

pub fn centred_in_window(window: RectPx, w: i32, h: i32) -> (i32, i32) {
    let dx = if window.w > w { (window.w - w) / 2 } else { 0 };
    let dy = if window.h > h { (window.h - h) / 2 } else { 0 };
    (window.x + dx, window.y + dy)
}

pub fn right_panel_rects(screen_w: i32, screen_h: i32) -> RightPanelRects {
    let left_margin = if screen_w > 1023 {
        (screen_w - 800) / 2
    } else {
        0
    };
    let top_margin = if screen_h > 767 {
        (screen_h - 600) / 2
    } else {
        0
    };
    let effective_right = screen_w - left_margin;
    let top = RectPx::new(
        effective_right - RIGHT_PANEL_WIDTH,
        top_margin,
        RIGHT_PANEL_WIDTH,
        RIGHT_PANEL_TOP_H,
    );
    let tile = RectPx::new(top.x, top.y + top.h, RIGHT_PANEL_WIDTH, RIGHT_PANEL_TILE_H);
    let effective_h = if screen_h > 767 {
        screen_h - top_margin * 2
    } else {
        screen_h
    };
    let remaining = (effective_h - top.h).max(0);
    let tile_count = (remaining / RIGHT_PANEL_TILE_H).min(RIGHT_PANEL_TILE_COUNT_CAP);
    let bottom_y = tile.y + tile_count * RIGHT_PANEL_TILE_H;
    let bottom_h = (screen_h - top_margin - bottom_y).max(0);
    RightPanelRects {
        top,
        tile,
        tile_count,
        bottom: RectPx::new(top.x, bottom_y, RIGHT_PANEL_WIDTH, bottom_h),
        scale: RETAIL_SCALE,
        authored_tile: tile,
    }
}

pub fn lower_strip_rect(screen_w: i32, screen_h: i32) -> RectPx {
    let left_margin = if screen_w > 1023 {
        (screen_w - 800) / 2
    } else {
        0
    };
    let top_margin = if screen_h > 767 {
        (screen_h - 600) / 2
    } else {
        0
    };
    let shell_h = if screen_h > 767 { 600 } else { screen_h };

    let w = if screen_w == 640 { 472 } else { 632 };
    RectPx::new(
        left_margin,
        top_margin + shell_h - LOWER_STRIP_H,
        w,
        LOWER_STRIP_H,
    )
}

pub fn snap_button_round_half_up(dlu_y: i32, panel: RightPanelRects, cell_w: i32) -> RectPx {
    let dlu_top = mul_div_round(dlu_y, DLU_BASE_Y, 8) + panel.top.y;
    let panel_y = panel.tile.y;
    let row_h = RIGHT_PANEL_TILE_H;
    let delta = (dlu_top - panel_y).max(0);
    let q = delta / row_h;
    let rem = delta % row_h;
    let q = if row_h - rem <= rem { q + 1 } else { q };
    let y = q * row_h + panel_y;
    let x = panel.top.x + (RIGHT_PANEL_WIDTH - cell_w);
    RectPx::new(x, y, cell_w, SDBTNANM_CELL_H)
}

pub fn snap_button_biased_truncate(
    screen_w: i32,
    screen_h: i32,
    source: RectPx,
    panel: RightPanelRects,
    cell_w: i32,
) -> RectPx {
    let offset_x = center_offset(screen_w, 800);
    let source_y = source.y + center_offset(screen_h, 600);
    let tile_h = panel.tile.h.max(1);
    let tile_index = ((source_y - panel.tile.y + tile_h / 2) / tile_h).max(0);
    RectPx::new(
        screen_w - offset_x - cell_w,
        panel.tile.y + tile_index * tile_h,
        cell_w,
        SDBTNANM_CELL_H,
    )
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn family_caption_fits_the_black_heading_at_native_and_scaled_sizes() {
        let layout = crate::ui::main_menu_shell::compute_layout(800, 600);
        let panel = layout.right_panel;
        let title = layout.title;
        let actual = panel.family_title_caption(title);
        assert_eq!(actual, RectPx::new(659, title.y, 114, title.h));
        for size in [(1600, 1200), (2048, 1532)] {
            let scale = shell_scale(size.0, size.1);
            assert_eq!(
                panel.scaled(scale).family_title_caption(scale.scale_rect(title)),
                scale.scale_rect(actual),
            );
        }
    }

    #[test]
    fn dialog_origin_letterboxes_only_from_1024x768() {
        assert_eq!(dialog_origin(640, 480), (0, 0));
        assert_eq!(dialog_origin(800, 600), (0, 0));
        assert_eq!(dialog_origin(1023, 767), (0, 0));

        assert_eq!(dialog_origin(1024, 768), (112, 84));
        assert_eq!(dialog_origin(1280, 1024), (240, 212));
    }

    #[test]
    fn snap_biased_truncate_reproduces_single_player_0x100_native_cells() {

        let panel = right_panel_rects(800, 600);
        let dlu = [
            dlu_rect(425, 122, 108, 23),
            dlu_rect(425, 149, 108, 23),
            dlu_rect(425, 176, 108, 23),
        ];
        let expected_y = [199, 241, 283];
        for (src, ey) in dlu.iter().zip(expected_y) {
            assert_eq!(
                snap_button_biased_truncate(800, 600, *src, panel, SDBTNANM_CELL_W_NARROW),
                RectPx::new(644, ey, 156, 42)
            );
        }
    }
}
