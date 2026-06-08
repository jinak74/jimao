use super::descriptor::AnchorRule;
use super::geom::{self, RectPx, RightPanelRects};

const SHELL_BASE_W: i32 = 800;

const SHELL_BASE_H: i32 = 600;

pub fn status_line_rect(dlu: RectPx, screen_w: i32, screen_h: i32) -> RectPx {
    let converted = geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h);
    let (w, h) = (converted.w + 1, converted.h + 1);
    let dx = geom::center_offset(screen_w, SHELL_BASE_W);
    let dy = geom::center_offset(screen_h, SHELL_BASE_H);
    RectPx::new(dx + 10, screen_h - h - dy - 1, w, h)
}

pub fn status_text_rect(window: RectPx) -> RectPx {

    const WINDOW_H: i32 = 21;
    const TEXT_W: i32 = 618;
    RectPx {
        w: window.w.max(TEXT_W * window.h / WINDOW_H),
        ..window
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Placer {
    screen_w: i32,
    screen_h: i32,
    panel: RightPanelRects,
    scale: geom::ShellScale,
}

impl Placer {

    pub fn new(screen_w: i32, screen_h: i32) -> Self {
        Self::on(geom::RETAIL_SCALE, screen_w, screen_h)
    }

    pub fn on(scale: geom::ShellScale, screen_w: i32, screen_h: i32) -> Self {
        let (screen_w, screen_h) = if scale.is_unscaled() {
            (screen_w, screen_h)
        } else {
            (SHELL_BASE_W, SHELL_BASE_H)
        };
        Self {
            screen_w,
            screen_h,
            panel: geom::right_panel_rects(screen_w, screen_h),
            scale,
        }
    }

    pub fn at(&self, rule: AnchorRule, x: i32, y: i32, w: i32, h: i32) -> RectPx {
        let placed = apply_anchor(
            rule,
            RectPx::new(x, y, w, h),
            self.screen_w,
            self.screen_h,
            self.panel,
        );
        self.scale.scale_rect(placed)
    }

    pub fn rule(&self, rule: AnchorRule) -> RectPx {
        self.at(rule, 0, 0, 0, 0)
    }

    pub fn px(&self, x: i32, y: i32, w: i32, h: i32) -> RectPx {
        self.scale.scale_rect(RectPx::new(x, y, w, h))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RectTable(Vec<(u16, RectPx)>);

impl RectTable {

    pub fn get(&self, id: u16) -> Option<RectPx> {
        self.0.iter().find(|(c, _)| *c == id).map(|(_, rect)| *rect)
    }

    pub fn insert(&mut self, id: u16, rect: RectPx) {
        match self.0.iter_mut().find(|(c, _)| *c == id) {
            Some(entry) => entry.1 = rect,
            None => self.0.push((id, rect)),
        }
    }

    pub fn remove(&mut self, id: u16) {
        self.0.retain(|(c, _)| *c != id);
    }

    pub fn iter(&self) -> impl Iterator<Item = (u16, RectPx)> + '_ {
        self.0.iter().copied()
    }

    pub fn placed(&self, place: impl Fn(RectPx) -> RectPx) -> Self {
        self.iter().map(|(id, rect)| (id, place(rect))).collect()
    }

    pub fn wide_ground(&self, scale: geom::ShellScale) -> Option<RectPx> {
        let pad = (8.0 * scale.factor()).round() as i32;
        let ground = RectPx::around(self.0.iter().map(|&(_, rect)| rect))?;
        Some(ground.outset(pad))
    }
}

impl FromIterator<(u16, RectPx)> for RectTable {
    fn from_iter<I: IntoIterator<Item = (u16, RectPx)>>(iter: I) -> Self {
        let mut table = Self::default();
        for (id, rect) in iter {
            table.insert(id, rect);
        }
        table
    }
}

impl geom::ScaledRects for RectTable {
    fn scaled_rects(&self, scale: geom::ShellScale) -> Self {
        Self(
            self.0
                .iter()
                .map(|(id, rect)| (*id, scale.scale_rect(*rect)))
                .collect(),
        )
    }
}

fn apply_anchor(
    rule: AnchorRule,
    dlu: RectPx,
    screen_w: i32,
    screen_h: i32,
    panel: RightPanelRects,
) -> RectPx {
    match rule {
        AnchorRule::OwnerDrawButtonSnap { cell_w } => {
            geom::snap_button_round_half_up(dlu.y, panel, cell_w)
        }
        AnchorRule::OwnerDrawButtonBottomRow { cell_w } => {
            let y = panel.bottom.y - geom::RIGHT_PANEL_TILE_H;
            let x = panel.top.x + (geom::RIGHT_PANEL_WIDTH - cell_w);
            RectPx::new(x, y, cell_w, geom::SDBTNANM_CELL_H)
        }
        AnchorRule::Resource => geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h),
        AnchorRule::ChildWindow => geom::child_window(dlu.x, dlu.y, dlu.w, dlu.h),
        AnchorRule::ButtonColumn { cell_w } => geom::snap_button_biased_truncate(
            screen_w,
            screen_h,
            geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h),
            panel,
            cell_w,
        ),
        AnchorRule::ButtonColumnLast { cell_w } => RectPx::new(
            screen_w - geom::center_offset(screen_w, SHELL_BASE_W) - cell_w,
            panel.tile.y + (panel.tile_count - 1).max(0) * geom::RIGHT_PANEL_TILE_H,
            cell_w,
            geom::SDBTNANM_CELL_H,
        ),
        AnchorRule::StatusLine => status_line_rect(dlu, screen_w, screen_h),
        AnchorRule::RightAnchor => right_anchor(
            screen_w,
            screen_h,
            geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h),
            None,
        ),
        AnchorRule::RightAnchorRuntimeAdjust {
            resource_dw,
            resource_dh,
            inset,
            dy,
            dh,
        } => {
            let resource = geom::dlu_rect(dlu.x, dlu.y, dlu.w, dlu.h);
            let adjusted = RectPx::new(
                resource.x,
                resource.y,
                resource.w + resource_dw,
                resource.h + resource_dh,
            );
            let a = right_anchor(screen_w, screen_h, adjusted, inset);
            RectPx::new(a.x, a.y + dy, a.w, a.h + dh)
        }
    }
}

fn right_anchor(screen_w: i32, screen_h: i32, rect: RectPx, inset: Option<i32>) -> RectPx {
    let inset = inset.unwrap_or((geom::RIGHT_PANEL_WIDTH - rect.w) / 2);
    let delta_x = geom::center_offset(screen_w, SHELL_BASE_W);
    let delta_y = geom::center_offset(screen_h, SHELL_BASE_H);
    RectPx::new(
        screen_w - inset - rect.w - delta_x,
        rect.y + delta_y,
        rect.w,
        rect.h,
    )
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::descriptor::{HEADING_ANCHOR, MONITOR_ANCHOR};
    use crate::ui::shell::geom::SDBTNANM_CELL_W_NARROW;

    const SNAP: AnchorRule = AnchorRule::OwnerDrawButtonSnap {
        cell_w: SDBTNANM_CELL_W_NARROW,
    };
    const BOTTOM_ROW: AnchorRule = AnchorRule::OwnerDrawButtonBottomRow {
        cell_w: SDBTNANM_CELL_W_NARROW,
    };

    #[test]
    fn a_status_line_that_reaches_the_bar_end_keeps_its_width() {
        let family = status_line_rect(RectPx::new(2, 355, 303, 12), 800, 600);
        let skirmish = status_line_rect(RectPx::new(2, 355, 410, 12), 800, 600);
        for window in [family, skirmish] {
            let text_box = status_text_rect(window);
            assert_eq!(text_box.x + text_box.w, 628, "{window:?}");
        }
    }

    #[test]
    fn anchor_rules_reproduce_main_menu_rects_800x600() {
        let placer = Placer::new(800, 600);

        assert_eq!(
            placer.at(SNAP, 425, 125, 108, 23),
            RectPx::new(644, 199, 156, 42)
        );

        assert_eq!(placer.rule(BOTTOM_ROW), RectPx::new(644, 535, 156, 42));

        assert_eq!(
            placer.at(HEADING_ANCHOR, 425, 1, 108, 10),
            RectPx::new(635, 9, 163, 18)
        );

        assert_eq!(
            placer.at(MONITOR_ANCHOR, 447, 29, 61, 33),
            RectPx::new(670, 47, 93, 55)
        );
    }

    #[test]
    fn right_panel_statics_take_the_vertical_half_beyond_600() {

        for (screen_h, heading_y, monitor_y) in [(480, 9, 47), (700, 59, 97), (720, 69, 107)] {
            let placer = Placer::new(800, screen_h);
            let heading = placer.at(HEADING_ANCHOR, 425, 1, 108, 10);
            let monitor = placer.at(MONITOR_ANCHOR, 447, 29, 61, 33);
            assert_eq!(heading, RectPx::new(635, heading_y, 163, 18), "{screen_h}");
            assert_eq!(monitor, RectPx::new(670, monitor_y, 93, 55), "{screen_h}");
        }
    }

    #[test]
    fn snap_and_bottom_row_track_supported_screen_sizes() {
        assert_eq!(
            Placer::new(640, 480).rule(BOTTOM_ROW),
            RectPx::new(484, 409, 156, 42)
        );
        let at_1024 = Placer::new(1024, 768);
        assert_eq!(
            at_1024.at(SNAP, 425, 125, 108, 23),
            RectPx::new(756, 283, 156, 42)
        );
        assert_eq!(at_1024.rule(BOTTOM_ROW), RectPx::new(756, 619, 156, 42));
    }
}
