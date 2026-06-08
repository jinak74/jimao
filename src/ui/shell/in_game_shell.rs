use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

use super::geom::{RectPx, ShellAlign};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InGameShellSizes {
    pub background_small: [i32; 2],
    pub background_medium: [i32; 2],
    pub background_large: [i32; 2],
    pub credits: [i32; 2],
    pub top: [i32; 2],
    pub radar: [i32; 2],
    pub side1: [i32; 2],
    pub side2: [i32; 2],
    pub side3: [i32; 2],
    pub addon: [i32; 2],
    pub bottom_spacer: [i32; 2],
    pub left_cap: [i32; 2],
    pub button_background: [i32; 2],
    pub right_cap: [i32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InGameShellLayout {
    pub background: RectPx,
    pub credits: RectPx,
    pub top: RectPx,
    pub radar: RectPx,
    pub top_and_radar: RectPx,
    pub side1: RectPx,
    pub side2: RectPx,
    pub side3: RectPx,
    pub addon: RectPx,
    pub side_column: RectPx,
    pub bottom_clip: RectPx,
    pub bottom_spacer: RectPx,
    pub left_cap: RectPx,
    pub closed_left_cap: RectPx,
    pub button_background: RectPx,
    pub right_cap: RectPx,
    pub side2_count: i32,
    pub bottom_repeat_count: i32,
    pub bottom_left_x: i32,
    pub bottom_closed_x: i32,
    pub bottom_repeat_span: i32,
}

impl InGameShellLayout {

    pub fn new(width: i32, height: i32, sizes: InGameShellSizes) -> Option<Self> {
        if sizes.side2[1] <= 0 || sizes.button_background[0] <= 0 {
            return None;
        }
        let background_size = match width {
            640 => sizes.background_small,
            800 => sizes.background_medium,
            _ => sizes.background_large,
        };
        let background = RectPx::new(0, 0, background_size[0], background_size[1]);

        let column_x = width - sizes.credits[0];
        let column = |y, h| RectPx::new(column_x, y, sizes.credits[0], h);
        let credits = column(0, sizes.credits[1]);
        let top = column(credits.h, sizes.top[1]);
        let radar = column(top.y + top.h, sizes.radar[1]);
        let side1 = column(radar.y + radar.h, sizes.side1[1]);
        let side2 = column(side1.y + side1.h, sizes.side2[1]);

        let side2_count = (height - sizes.side3[1] - side2.y) / side2.h;
        let side3 = column(side2.y + side2_count * side2.h, sizes.side3[1]);
        let addon = column(side3.y + side3.h, sizes.addon[1]);
        let bottom_y = height - 32;
        let bottom_clip = RectPx::new(0, bottom_y, width - 168, 32);
        let bottom = |x, size: [i32; 2]| RectPx::new(x, bottom_y, size[0], size[1]);
        let bottom_spacer = bottom(0, sizes.bottom_spacer);

        let bottom_repeat_count = (width - sizes.left_cap[0] - credits.w - sizes.right_cap[0])
            / sizes.button_background[0];
        let right_cap = bottom(credits.x - sizes.right_cap[0], sizes.right_cap);
        let bottom_repeat_span = bottom_repeat_count * sizes.button_background[0];
        let button_background = bottom(right_cap.x - bottom_repeat_span, sizes.button_background);
        let left_cap = bottom(button_background.x - sizes.left_cap[0], sizes.left_cap);
        let closed_left_cap = bottom(right_cap.x - sizes.left_cap[0], sizes.left_cap);
        Some(Self {
            background,
            credits,
            top,
            radar,
            top_and_radar: column(top.y, top.h + radar.h),
            side1,
            side2,
            side3,
            addon,
            side_column: column(side1.y, side1.h + side2_count * side2.h + side3.h),
            bottom_clip,
            bottom_spacer,
            left_cap,
            closed_left_cap,
            button_background,
            right_cap,
            side2_count,
            bottom_repeat_count,
            bottom_left_x: left_cap.x,
            bottom_closed_x: closed_left_cap.x,
            bottom_repeat_span,
        })
    }

    pub fn button_rect(&self, raw: RectPx, button_size: [i32; 2]) -> RectPx {
        let row = (raw.y + raw.h / 2 - 198) / 44;
        RectPx::new(
            self.credits.x + self.credits.w - 147,
            self.side2.y + row * button_size[1],
            button_size[0],
            button_size[1],
        )
    }

    pub fn lower_button_rect(&self, width: i32, button_size: [i32; 2]) -> RectPx {
        RectPx::new(
            width - 147,
            self.side3.y - button_size[1],
            button_size[0],
            button_size[1],
        )
    }

    pub fn with_centered_background(mut self, width: i32, height: i32) -> Self {
        self.background.x = (width - 168 - self.background.w) / 2;
        self.background.y = (height - 32 - self.background.h) / 2;
        self
    }

    pub fn with_battlefield_background(mut self) -> Self {
        self.background = RectPx::new(0, 0, self.credits.x, self.bottom_clip.y);
        self
    }
}

pub const TITLE: u16 = 0x694;
pub const FOOTER: u16 = 0x695;

pub fn panel_statics() -> [NodeSpec; 2] {
    let text = |id: u16, align: ShellAlign| {
        NodeSpec::new(NodeKind::Text)
            .id(id.into())
            .with(Prop::Align, Value::Int(i32::from(align.0)))
    };
    [
        text(TITLE, ShellAlign::PANEL_TITLE),
        text(FOOTER, ShellAlign::NONE),
    ]
}

pub fn right_panel_title_rect(width: i32) -> RectPx {
    RectPx::new(width - 165, 2, 162, 16)
}

pub fn status_line_rect(height: i32) -> RectPx {
    RectPx::new(10, height - 21, 455, 20)
}

pub fn ordinary_child_rect(raw: RectPx, width: i32, height: i32) -> RectPx {
    RectPx::new(
        (raw.x + (width - 800) / 2).max(0),
        (raw.y + (height - 600) / 2).max(0),
        raw.w,
        raw.h,
    )
}

#[cfg(all(test, tests_ui))]
pub(crate) fn allied_fixture_layout(width: i32, height: i32) -> InGameShellLayout {
    InGameShellLayout::new(
        width,
        height,
        InGameShellSizes {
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
        },
    )
    .unwrap()
}
