use super::combobox::COMBO_DROPDOWN_ROW_H;
use super::geom::{RectPx, ShellScale};
use crate::gui::UiMs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListScrollPart {
    Up,
    Down,
    Thumb,
    Track,
}

pub const ROW_HEIGHT: i32 = 19;
const SCROLLBAR_WIDTH: i32 = 20;
const ARROW_HEIGHT: i32 = 22;
const MIN_THUMB_HEIGHT: i32 = 14;

const FRAME_INSET: i32 = 1;

fn grow(px: i32, scale: ShellScale) -> i32 {
    ((px as f32 * scale.factor()).round() as i32).max(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListMetrics {
    pub row_h: i32,
    pub scrollbar_w: i32,
    pub arrow_h: i32,
    pub min_thumb_h: i32,
}

impl ListMetrics {

    pub const RETAIL: Self = Self {
        row_h: ROW_HEIGHT,
        scrollbar_w: SCROLLBAR_WIDTH,
        arrow_h: ARROW_HEIGHT,
        min_thumb_h: MIN_THUMB_HEIGHT,
    };

    pub fn scaled(scale: ShellScale) -> Self {
        if scale.is_unscaled() {
            return Self::RETAIL;
        }
        Self {
            row_h: grow(ROW_HEIGHT, scale),
            scrollbar_w: grow(SCROLLBAR_WIDTH, scale),
            arrow_h: grow(ARROW_HEIGHT, scale),
            min_thumb_h: grow(MIN_THUMB_HEIGHT, scale),
        }
    }

    pub fn combo(scale: ShellScale) -> Self {
        Self {
            row_h: grow(COMBO_DROPDOWN_ROW_H, scale),
            ..Self::scaled(scale)
        }
    }

    pub fn for_text(scale: ShellScale, text: f32) -> Self {
        let metrics = Self::scaled(scale);
        if text == 1.0 {
            return metrics;
        }
        Self {
            row_h: ((ROW_HEIGHT as f32 * scale.factor() * text).round() as i32).max(1),
            ..metrics
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ListScrollInteraction {
    captured: Option<ListScrollPart>,
    hovered: Option<ListScrollPart>,
    repeat_at: Option<UiMs>,
}
impl ListScrollInteraction {
    pub fn press(
        &mut self,
        part: ListScrollPart,
        geometry: ShellListGeometry,
        top: &mut usize,
        y: i32,
        now: UiMs,
    ) {
        self.captured = Some(part);
        self.hovered = Some(part);
        self.repeat_at = Some(now + 500);
        match part {
            ListScrollPart::Up | ListScrollPart::Down => Self::step(part, geometry.max_top, top),
            ListScrollPart::Track => *top = geometry.top_at_pointer(y),

            ListScrollPart::Thumb => {}
        }
    }
    pub fn pointer_moved(&mut self, geometry: ShellListGeometry, top: &mut usize, x: i32, y: i32) {
        self.hovered = geometry.scroll_part_at(x, y);
        if self.captured == Some(ListScrollPart::Thumb) {
            *top = geometry.top_at_pointer(y);
        }
    }

    pub fn poll(
        &mut self,
        geometry: ShellListGeometry,
        top: &mut usize,
        x: i32,
        y: i32,
        now: UiMs,
    ) -> bool {
        let before = (*top, self.pressed_part());
        self.hovered = geometry.scroll_part_at(x, y);
        if self.repeat_at.is_some_and(|deadline| now >= deadline) {
            if let Some(part) = self.hovered {
                Self::step(part, geometry.max_top, top);
            }
            self.repeat_at = Some(now + 25);
        }
        before != (*top, self.pressed_part())
    }
    fn step(part: ListScrollPart, max_top: usize, top: &mut usize) {
        match part {
            ListScrollPart::Up => *top = top.saturating_sub(1),
            ListScrollPart::Down => *top = top.saturating_add(1).min(max_top),
            _ => {}
        }
    }
    pub fn pressed_part(&self) -> Option<ListScrollPart> {
        match (self.captured, self.hovered) {
            (Some(ListScrollPart::Thumb) | None, _) => None,
            (_, Some(part @ (ListScrollPart::Up | ListScrollPart::Down))) => Some(part),
            _ => None,
        }
    }
    pub fn repeat_at(&self) -> Option<UiMs> {
        self.repeat_at
    }

    pub(crate) fn captured_part(&self) -> Option<ListScrollPart> {
        self.captured
    }
    pub fn cancel(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ShellListGeometry {
    pub outer: RectPx,
    pub content: RectPx,
    pub scrollbar: Option<RectPx>,
    pub thumb: Option<RectPx>,
    pub visible_rows: usize,
    pub max_top: usize,
    pub metrics: ListMetrics,
}
impl ShellListGeometry {
    pub fn new(outer: RectPx, count: usize, top: usize, metrics: ListMetrics) -> Self {
        let visible_rows = ((outer.h - 2 * FRAME_INSET).max(0) / metrics.row_h) as usize;
        Self::with_visible_rows(outer, count, visible_rows, top, metrics)
    }

    pub fn with_visible_rows(
        outer: RectPx,
        count: usize,
        visible_rows: usize,
        top: usize,
        metrics: ListMetrics,
    ) -> Self {
        Self::laid_out(outer, FRAME_INSET, count, visible_rows, top, metrics)
    }

    pub fn unframed(
        outer: RectPx,
        count: usize,
        visible_rows: usize,
        top: usize,
        metrics: ListMetrics,
    ) -> Self {
        Self::laid_out(outer, 0, count, visible_rows, top, metrics)
    }
    fn laid_out(
        outer: RectPx,
        inset: i32,
        count: usize,
        visible_rows: usize,
        top: usize,
        metrics: ListMetrics,
    ) -> Self {
        let max_top = count.saturating_sub(visible_rows);
        let (content, scrollbar) = Self::panes(outer, inset, max_top > 0, metrics);
        let thumb = scrollbar.map(|bar| {
            let height = thumb_height(bar.h, max_top, metrics);
            RectPx::new(
                bar.x + 1,
                scrollbar_thumb_y(bar, height, top, max_top, metrics),
                metrics.scrollbar_w - 2,
                height,
            )
        });
        Self {
            outer,
            content,
            scrollbar,
            thumb,
            visible_rows,
            max_top,
            metrics,
        }
    }

    pub(crate) fn panes(
        outer: RectPx,
        inset: i32,
        scrolls: bool,
        metrics: ListMetrics,
    ) -> (RectPx, Option<RectPx>) {
        let bar_w = if scrolls { metrics.scrollbar_w } else { 0 };
        let scrollbar = scrolls.then(|| {
            RectPx::new(
                outer.x + outer.w - metrics.scrollbar_w - inset,
                outer.y,
                metrics.scrollbar_w,
                outer.h,
            )
        });
        let content = RectPx::new(
            outer.x + inset,
            outer.y + inset,
            (outer.w - 2 * inset - bar_w).max(0),
            (outer.h - 2 * inset).max(0),
        );
        (content, scrollbar)
    }
    pub fn row(&self, visible: usize) -> RectPx {
        RectPx::new(
            self.content.x,
            self.content.y + visible as i32 * self.metrics.row_h,
            self.content.w,
            self.metrics
                .row_h
                .min(self.content.h - visible as i32 * self.metrics.row_h)
                .max(0),
        )
    }
    pub fn row_at(&self, count: usize, top: usize, x: i32, y: i32) -> Option<usize> {
        if !self.content.contains(x, y) {
            return None;
        }
        let index = top + ((y - self.content.y) / self.metrics.row_h) as usize;
        (index < count).then_some(index)
    }
    pub fn scroll_part_at(&self, x: i32, y: i32) -> Option<ListScrollPart> {
        let bar = self.scrollbar?;
        if !bar.contains(x, y) {
            return None;
        }
        let local_y = y - bar.y;
        if x <= bar.x {
            return None;
        }
        if local_y < self.metrics.arrow_h {
            return Some(ListScrollPart::Up);
        }
        if local_y > bar.h - 2 - self.metrics.arrow_h {
            return Some(ListScrollPart::Down);
        }
        let thumb = self.thumb?;
        let native_top = thumb.y - bar.y - 1;
        if local_y >= native_top && local_y < native_top + thumb.h {
            Some(ListScrollPart::Thumb)
        } else {
            Some(ListScrollPart::Track)
        }
    }
    pub fn top_at_pointer(&self, y: i32) -> usize {
        let (Some(bar), Some(thumb)) = (self.scrollbar, self.thumb) else {
            return 0;
        };
        scrollbar_top_at_pointer(bar, thumb.h, self.max_top, y, self.metrics)
    }
}

pub fn log_top(old: usize, top: Option<usize>, visible: usize, rows: usize, dropped: usize) -> usize {
    let max_top = rows.saturating_sub(visible);
    match top {
        Some(top) if old.saturating_sub(top) > visible => top.saturating_sub(dropped).min(max_top),
        _ => max_top,
    }
}

pub fn list_box_rect(list: RectPx) -> RectPx {
    RectPx::new(list.x, list.y, list.w + 1, list.h + 1)
}

pub fn list_box_geometry(
    list: RectPx,
    count: usize,
    top: usize,
    metrics: ListMetrics,
) -> ShellListGeometry {
    ShellListGeometry::new(list_box_rect(list), count, top, metrics)
}

pub(crate) fn scrollbar_thumb_y(
    bar: RectPx,
    thumb_h: i32,
    top: usize,
    max_top: usize,
    metrics: ListMetrics,
) -> i32 {
    let span = (bar.h - 2 - metrics.arrow_h * 2 - thumb_h).max(1);
    let offset = if max_top == 0 {
        0
    } else {
        (i64::from(span) * top.min(max_top) as i64 / max_top as i64) as i32
    };
    bar.y + 1 + metrics.arrow_h + offset
}

pub(crate) fn scrollbar_top_at_pointer(
    bar: RectPx,
    thumb_h: i32,
    max_top: usize,
    pointer_y: i32,
    metrics: ListMetrics,
) -> usize {
    let span = (bar.h - 2 - metrics.arrow_h * 2 - thumb_h).max(1);
    let position = (pointer_y - bar.y - metrics.arrow_h - thumb_h / 2).clamp(0, span);
    (i64::from(position) * max_top as i64 / i64::from(span)) as usize
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFrameTone {

    Light,

    Dark,

    Corner,
}

impl ListFrameTone {
    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Light => [0xA7, 0xBE, 0xC5],
            Self::Dark => [0x68, 0x7A, 0x80],
            Self::Corner => [0x87, 0x9C, 0xA2],
        }
    }
}

pub fn list_frame_lines(window: RectPx) -> [(RectPx, ListFrameTone); 12] {
    let ring = |grow: i32, top_left: ListFrameTone, bottom_right: ListFrameTone| {
        let (x0, y0) = (window.x - grow, window.y - grow);
        let (x1, y1) = (window.x + window.w + grow, window.y + window.h + grow);
        [
            (RectPx::new(x0, y0, x1 - x0, 1), top_left),
            (RectPx::new(x0, y0, 1, y1 - y0), top_left),
            (RectPx::new(x1, y0, 1, 1), ListFrameTone::Corner),
            (RectPx::new(x0, y1, 1, 1), ListFrameTone::Corner),
            (RectPx::new(x1, y0 + 1, 1, y1 - y0), bottom_right),
            (RectPx::new(x0 + 1, y1, x1 - x0, 1), bottom_right),
        ]
    };
    let [a, b, c, d, e, f] = ring(1, ListFrameTone::Light, ListFrameTone::Dark);
    let [g, h, i, j, k, l] = ring(0, ListFrameTone::Dark, ListFrameTone::Light);
    [a, b, c, d, e, f, g, h, i, j, k, l]
}

pub fn scrollbar_edge_lines(bar: RectPx) -> [(RectPx, ListFrameTone); 5] {
    let (top, bottom) = (bar.y, bar.y + bar.h - 1);
    [
        (
            RectPx::new(bar.x, top, 1, bottom - top),
            ListFrameTone::Light,
        ),
        (
            RectPx::new(bar.x + 1, top - 1, 1, bottom - top + 1),
            ListFrameTone::Dark,
        ),
        (RectPx::new(bar.x, top, 1, 1), ListFrameTone::Corner),
        (RectPx::new(bar.x + 1, top - 1, 1, 1), ListFrameTone::Corner),
        (RectPx::new(bar.x + 1, bottom, 1, 1), ListFrameTone::Corner),
    ]
}

pub fn scrollbar_interior(bar: RectPx) -> RectPx {
    RectPx::new(bar.x + 2, bar.y + 1, bar.w - 2, bar.h - 2)
}

pub fn scrollbar_arrow_origins(bar: RectPx, arrow_h: i32) -> [(i32, i32); 2] {
    let interior = scrollbar_interior(bar);
    [
        (interior.x, interior.y),
        (interior.x, interior.y + interior.h - arrow_h),
    ]
}

pub fn grip_tiles(thumb: RectPx, tile_h: i32) -> Vec<(i32, i32)> {
    if tile_h <= 0 {
        return Vec::new();
    }
    (thumb.y..thumb.y + thumb.h)
        .step_by(tile_h as usize)
        .map(|y| (y, tile_h.min(thumb.y + thumb.h - y)))
        .collect()
}

pub fn is_double_click(
    last_press: &mut Option<(UiMs, i32, i32)>,
    now: UiMs,
    x: i32,
    y: i32,
    (time, width, height): (UiMs, i32, i32),
) -> bool {
    let double = last_press.is_some_and(|(last, px, py)| {
        now.saturating_sub(last) <= time
            && (x - px).abs() * 2 <= width
            && (y - py).abs() * 2 <= height
    });
    *last_press = if double { None } else { Some((now, x, y)) };
    double
}

pub fn thumb_height(height: i32, range: usize, metrics: ListMetrics) -> i32 {
    let track = f64::from(height - 2 - metrics.arrow_h * 2);
    ftol_f64(track - ((range + 1) as f64).ln() * track * 0.2).max(metrics.min_thumb_h)
}

pub fn ftol_f64(value: f64) -> i32 {
    if value.is_finite() && value.trunc() >= -(2f64.powi(63)) && value.trunc() < 2f64.powi(63) {
        value.trunc() as i64 as i32
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_arrow_waits_500ms_then_steps_each_25ms_without_catch_up() {
        let geometry =
            ShellListGeometry::new(RectPx::new(10, 20, 400, 255), 60, 10, ListMetrics::RETAIL);
        let bar = geometry.scrollbar.unwrap();
        let (x, y) = (bar.x + 10, bar.y + bar.h - 10);
        let now: UiMs = 1_000;
        let mut interaction = ListScrollInteraction::default();
        let mut top = 10;
        interaction.press(ListScrollPart::Down, geometry, &mut top, y, now);
        assert_eq!(top, 11);
        assert_eq!(interaction.pressed_part(), Some(ListScrollPart::Down));
        for (elapsed, expected) in [(499, 11), (500, 12), (524, 12), (525, 13), (900, 14)] {
            interaction.poll(
                geometry,
                &mut top,
                x,
                y,
                now + elapsed,
            );
            assert_eq!(top, expected, "at {elapsed}ms");
        }
        assert_eq!(
            interaction.repeat_at(),
            Some(now + 925)
        );
    }
    #[test]
    fn leaving_arrow_keeps_timer_cadence_and_capture_until_release_or_focus_loss() {
        let geometry =
            ShellListGeometry::new(RectPx::new(10, 20, 400, 255), 60, 10, ListMetrics::RETAIL);
        let bar = geometry.scrollbar.unwrap();
        let (x, y) = (bar.x + 10, bar.y + bar.h - 10);
        let now: UiMs = 1_000;
        let mut interaction = ListScrollInteraction::default();
        let mut top = 10;
        interaction.press(ListScrollPart::Down, geometry, &mut top, y, now);
        interaction.pointer_moved(geometry, &mut top, 0, 0);
        assert_eq!(interaction.pressed_part(), None);
        interaction.poll(geometry, &mut top, 0, 0, now + 500);
        assert_eq!(top, 11);
        assert_eq!(
            interaction.repeat_at(),
            Some(now + 525)
        );
        interaction.pointer_moved(geometry, &mut top, x, y);
        assert_eq!(interaction.pressed_part(), Some(ListScrollPart::Down));
        interaction.poll(geometry, &mut top, x, y, now + 510);
        assert_eq!(top, 11);
        interaction.poll(geometry, &mut top, x, y, now + 525);
        assert_eq!(top, 12);

        interaction.cancel();
        assert_eq!(interaction.repeat_at(), None);
        interaction.poll(geometry, &mut top, x, y, now + 2_000);
        assert_eq!(top, 12);
        assert_eq!(interaction.pressed_part(), None);
    }
    #[test]
    fn repeat_follows_current_arrow_and_clamps_at_each_end() {
        let geometry =
            ShellListGeometry::new(RectPx::new(10, 20, 400, 255), 60, 0, ListMetrics::RETAIL);
        let bar = geometry.scrollbar.unwrap();
        let x = bar.x + 10;
        let now: UiMs = 1_000;
        let mut interaction = ListScrollInteraction::default();
        let mut top = 0;
        interaction.press(ListScrollPart::Up, geometry, &mut top, bar.y + 10, now);
        assert_eq!(top, 0);
        interaction.poll(
            geometry,
            &mut top,
            x,
            bar.y + bar.h - 10,
            now + 500,
        );
        assert_eq!(top, 1);
        assert_eq!(interaction.pressed_part(), Some(ListScrollPart::Down));
        top = geometry.max_top;
        interaction.poll(
            geometry,
            &mut top,
            x,
            bar.y + bar.h - 10,
            now + 525,
        );
        assert_eq!(top, geometry.max_top);
    }
    #[test]
    fn thumb_does_not_jump_on_press_and_track_capture_can_reach_an_arrow() {
        let geometry =
            ShellListGeometry::new(RectPx::new(10, 20, 400, 255), 60, 10, ListMetrics::RETAIL);
        let bar = geometry.scrollbar.unwrap();
        let now: UiMs = 1_000;
        let mut interaction = ListScrollInteraction::default();
        let mut top = 10;
        interaction.press(
            ListScrollPart::Thumb,
            geometry,
            &mut top,
            geometry.thumb.unwrap().y + 1,
            now,
        );
        assert_eq!(top, 10);
        interaction.pointer_moved(geometry, &mut top, bar.x + 10, 1000);
        assert_eq!(top, geometry.max_top);
        interaction.cancel();
        interaction.press(ListScrollPart::Track, geometry, &mut top, bar.y + 40, now);
        let track_top = top;
        interaction.pointer_moved(geometry, &mut top, 0, 0);
        assert_eq!(top, track_top);
        interaction.poll(
            geometry,
            &mut top,
            bar.x + 10,
            bar.y + bar.h - 10,
            now + 500,
        );
        assert_eq!(top, (track_top + 1).min(geometry.max_top));
    }
    #[test]
    fn border_and_scroll_range_share_one_geometry_for_hit_and_paint() {
        let list =
            ShellListGeometry::new(RectPx::new(10, 20, 400, 255), 23, 10, ListMetrics::RETAIL);
        assert_eq!(list.visible_rows, 13);
        assert_eq!(list.max_top, 10);
        assert_eq!(list.scrollbar, Some(RectPx::new(389, 20, 20, 255)));
        assert_eq!(list.row_at(23, 10, 13, 22), Some(10));
        assert_eq!(list.top_at_pointer(2000), 10);
        assert_eq!(list.top_at_pointer(-1), 0);
    }

    #[test]
    fn a_stretched_list_keeps_its_row_count_and_scroll_range() {
        let double = ShellScale::fit(800, 600, 1600, 1200);
        assert_eq!(
            ListMetrics::scaled(ShellScale::unscaled(800, 600)),
            ListMetrics::RETAIL
        );
        let metrics = ListMetrics::scaled(double);
        assert_eq!(metrics.row_h, 38);
        assert_eq!(metrics.scrollbar_w, 40);
        assert_eq!(metrics.arrow_h, 44);
        let stretched = ShellListGeometry::new(RectPx::new(20, 40, 800, 510), 23, 10, metrics);
        assert_eq!(stretched.visible_rows, 13);
        assert_eq!(stretched.max_top, 10);
        assert_eq!(stretched.row_at(23, 10, 40, 100), Some(11));
        assert_eq!(stretched.scrollbar.unwrap().w, 40);
        assert!(stretched.thumb.unwrap().h >= metrics.min_thumb_h);
    }
}
