pub const TOOLTIP_DELAY_MS: u64 = 1000;

pub const TOOLTIP_DURATION_MS: u64 = 10_000;

pub const TOOLTIP_TEXT_CAP_CHARS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TipRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl TipRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains_inclusive(&self, px: i32, py: i32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TipRegion {
    pub id: u32,
    pub rect: TipRect,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveTip {
    pub id: u32,
    pub text: String,

    pub x: i32,
    pub y: i32,
    pub shown_at_ms: u64,
}

#[derive(Debug, Default)]
pub struct TooltipService {
    enabled: bool,
    regions: Vec<TipRegion>,
    active: Option<ActiveTip>,

    timer_deadline_ms: Option<u64>,

    delay_override_ms: Option<u64>,
    mouse_x: i32,
    mouse_y: i32,
}

impl TooltipService {
    pub fn new() -> Self {
        Self {
            enabled: true,
            ..Default::default()
        }
    }

    fn delay_ms(&self) -> u64 {
        self.delay_override_ms.unwrap_or(TOOLTIP_DELAY_MS)
    }

    pub fn register(&mut self, region: TipRegion) -> bool {
        if self.regions.iter().any(|r| r.id == region.id) {
            return false;
        }
        self.regions.push(region);
        true
    }

    pub fn unregister(&mut self, id: u32) -> bool {
        if self.active.as_ref().is_some_and(|a| a.id == id) {
            self.active = None;
        }
        let before = self.regions.len();
        self.regions.retain(|r| r.id != id);
        self.regions.len() != before
    }

    pub fn sync_regions(&mut self, regions: &[TipRegion]) {
        if let Some(active) = &mut self.active {
            if let Some(region) = regions.iter().find(|r| r.id == active.id)
                && !region.text.is_empty()
            {
                active.text = region.text.chars().take(TOOLTIP_TEXT_CAP_CHARS).collect();
            } else {
                self.active = None;
            }
        }
        self.regions.clear();
        self.regions.extend_from_slice(regions);
    }

    pub fn on_mouse_move(&mut self, x: i32, y: i32, now_ms: u64) {
        if !self.enabled {
            return;
        }
        self.mouse_x = x;
        self.mouse_y = y;
        if self.delay_ms() == 0 {
            self.show_current_region(now_ms);
            return;
        }
        self.active = None;
        self.timer_deadline_ms = Some(now_ms + self.delay_ms());
    }

    pub fn on_mouse_move_immediate(&mut self, x: i32, y: i32, now_ms: u64) {
        if !self.enabled {
            return;
        }
        self.mouse_x = x;
        self.mouse_y = y;
        self.show_current_region(now_ms);
    }

    pub fn on_button(&mut self, _now_ms: u64) {
        self.timer_deadline_ms = None;
        if self.active.is_some() {
            self.active = None;
        }
    }

    pub fn poll(&mut self, now_ms: u64) {
        if !self.enabled {
            return;
        }
        let Some(deadline) = self.timer_deadline_ms else {
            return;
        };
        if now_ms < deadline {
            return;
        }
        self.timer_deadline_ms = None;
        if self.active.is_some() {
            self.active = None;
            return;
        }
        self.show_current_region(now_ms);
    }

    fn show_current_region(&mut self, now_ms: u64) {
        self.active = None;
        let hit = self
            .regions
            .iter()
            .find(|r| r.rect.contains_inclusive(self.mouse_x, self.mouse_y));
        if let Some(r) = hit
            && !r.text.is_empty()
        {
            let text: String = r.text.chars().take(TOOLTIP_TEXT_CAP_CHARS).collect();
            self.active = Some(ActiveTip {
                id: r.id,
                text,
                x: self.mouse_x,
                y: self.mouse_y,
                shown_at_ms: now_ms,
            });
            self.timer_deadline_ms = Some(now_ms + TOOLTIP_DURATION_MS);
        }
    }

    pub fn active(&self) -> Option<&ActiveTip> {
        self.active.as_ref()
    }

    pub fn pass_reads_text(&self, id: u32, rect: TipRect, now_ms: u64) -> bool {
        self.active.as_ref().is_some_and(|tip| tip.id == id)
            || (self.enabled
                && self
                    .timer_deadline_ms
                    .is_some_and(|deadline| now_ms >= deadline)
                && rect.contains_inclusive(self.mouse_x, self.mouse_y))
    }

    pub fn may_read_text(&self, id: u32, rect: TipRect) -> bool {
        self.active.as_ref().is_some_and(|tip| tip.id == id)
            || (self.enabled
                && self.timer_deadline_ms.is_some()
                && rect.contains_inclusive(self.mouse_x, self.mouse_y))
    }

    pub fn shows_on_move(&self) -> bool {
        self.enabled && self.delay_ms() == 0
    }

    pub fn set_delay_override(&mut self, delay_ms: Option<u64>) {
        self.delay_override_ms = delay_ms;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.timer_deadline_ms = None;
            self.active = None;
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn region(id: u32, x: i32, y: i32, w: i32, h: i32, text: &str) -> TipRegion {
        TipRegion {
            id,
            rect: TipRect::new(x, y, w, h),
            text: text.to_string(),
        }
    }

    fn service_with(regions: &[TipRegion]) -> TooltipService {
        let mut s = TooltipService::new();
        for r in regions {
            assert!(s.register(r.clone()));
        }
        s
    }

    #[test]
    fn shows_after_exactly_1000_ms_of_stillness() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(999);
        assert!(s.active().is_none(), "1 ms early: nothing");
        s.poll(1000);
        let tip = s.active().expect("shown at the deadline");
        assert_eq!(tip.id, 1);
        assert_eq!(tip.shown_at_ms, 1000);
        assert_eq!((tip.x, tip.y), (5, 5), "cursor captured at show");
    }

    #[test]
    fn ordinary_move_dismisses_same_region_tip_and_restarts_delay() {
        let mut s = service_with(&[region(500, 0, 0, 100, 100, "unknown")]);
        s.on_mouse_move(20, 20, 0);
        s.poll(1000);
        assert!(s.active().is_some());
        s.on_mouse_move(21, 20, 1100);
        assert!(
            s.active().is_none(),
            "WM_MOUSEMOVE calls the native hide slot"
        );
        s.poll(2099);
        assert!(s.active().is_none());
        s.poll(2100);
        assert_eq!((s.active().unwrap().x, s.active().unwrap().y), (21, 20));
    }

    #[test]
    fn frame_sync_refreshes_dynamic_text_and_empty_text_clears_without_rearming() {
        let mut s = service_with(&[region(500, 0, 0, 100, 100, "unknown")]);
        s.on_mouse_move(20, 20, 0);
        s.poll(1000);
        s.sync_regions(&[region(500, 0, 0, 100, 100, "updated")]);
        let tip = s.active().unwrap();
        assert_eq!(tip.text, "updated");
        assert_eq!(
            tip.shown_at_ms, 1000,
            "text refresh does not restart duration"
        );
        s.sync_regions(&[region(500, 0, 0, 100, 100, "")]);
        assert!(
            s.active().is_none(),
            "native draw resolves the text each frame"
        );
        s.sync_regions(&[region(500, 0, 0, 100, 100, "unknown")]);
        s.poll(10_999);
        assert!(s.active().is_none());
        s.poll(11_000);
        assert!(
            s.active().is_some(),
            "native null-text cleanup leaves the duration timer armed"
        );
    }

    #[test]
    fn coordinates_refresh_visible_tip_and_restore_ordinary_delay() {
        let mut s = service_with(&[region(500, 0, 0, 100, 100, "(10,20)")]);
        s.on_mouse_move_immediate(5, 6, 100);
        assert_eq!(s.active().unwrap().text, "(10,20)");
        s.sync_regions(&[region(500, 0, 0, 100, 100, "(11,20)")]);
        s.on_mouse_move_immediate(7, 6, 200);
        let tip = s.active().unwrap();
        assert_eq!((&*tip.text, tip.x, tip.shown_at_ms), ("(11,20)", 7, 200));
        s.poll(10_199);
        assert!(s.active().is_some());
        s.poll(10_200);
        assert!(s.active().is_none());
        s.on_mouse_move_immediate(8, 6, 11_000);
        s.on_button(11_001);
        s.poll(30_000);
        assert!(s.active().is_none());
        s.on_mouse_move(9, 6, 31_000);
        s.poll(31_999);
        assert!(s.active().is_none());
        s.poll(32_000);
        assert!(s.active().is_some());
        s.set_enabled(false);
        s.on_mouse_move_immediate(10, 6, 33_000);
        assert!(s.active().is_none());
    }

    #[test]
    fn zero_delay_tip_repositions_on_each_move_until_cursor_leaves() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.set_delay_override(Some(0));
        s.on_mouse_move(2, 2, 1000);
        s.poll(1000);
        assert_eq!((s.active().unwrap().x, s.active().unwrap().y), (2, 2));
        for (x, y) in [(4, 3), (7, 8), (9, 1)] {
            s.on_mouse_move(x, y, 1200);
            s.poll(1200);
            let tip = s.active().expect("still inside the region");
            assert_eq!((tip.x, tip.y), (x, y));
            assert_eq!(tip.shown_at_ms, 1200);
        }
        s.on_mouse_move(20, 20, 1400);
        assert!(s.active().is_none(), "leaving the region hides");
        s.poll(1400);
        assert!(s.active().is_none(), "nothing to hit outside the region");
    }

    #[test]
    fn duration_auto_hide_re_arm() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert!(s.active().is_some());
        s.poll(10_999);
        assert!(s.active().is_some(), "duration is 10000 ms from show");
        s.poll(11_000);
        assert!(s.active().is_none(), "auto-hide at shown+10000");
        s.poll(50_000);
        assert!(s.active().is_none(), "stays hidden until the next move");
    }

    #[test]
    fn any_button_kills_timer_and_tip() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.on_mouse_move(5, 5, 0);
        s.on_button(500);
        s.poll(1000);
        assert!(s.active().is_none(), "pending timer killed");
        s.on_mouse_move(5, 5, 2000);
        s.poll(3000);
        assert!(s.active().is_some());
        s.on_button(3100);
        assert!(s.active().is_none(), "visible tip killed");
    }

    #[test]
    fn inclusive_both_edges_vs_control_half_open() {

        let mut s = service_with(&[region(1, 10, 10, 5, 5, "tip")]);
        s.on_mouse_move(15, 15, 0);
        s.poll(1000);
        assert!(s.active().is_some(), "inclusive edge hits");
        let control_rect = crate::ui::shell::geom::RectPx::new(10, 10, 5, 5);
        assert!(
            !control_rect.contains(15, 15),
            "same point misses the control rect"
        );

        let mut s2 = service_with(&[region(1, 10, 10, 5, 5, "tip")]);
        s2.on_mouse_move(16, 15, 0);
        s2.poll(1000);
        assert!(s2.active().is_none());
    }

    #[test]
    fn first_registered_wins_on_overlap() {
        let mut s = service_with(&[
            region(1, 0, 0, 100, 100, "first"),
            region(2, 0, 0, 10, 10, "second-smaller"),
        ]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert_eq!(
            s.active().unwrap().text,
            "first",
            "registration order, NOT smallest-area (unlike the gadget rule)"
        );
    }

    #[test]
    fn duplicate_register_rejected_unregister_hides() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        assert!(
            !s.register(region(1, 50, 50, 5, 5, "dup")),
            "dup id rejected"
        );
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert!(s.active().is_some());
        assert!(s.unregister(1));
        assert!(s.active().is_none(), "unregister hides the visible tip");
        assert!(!s.unregister(1));
    }

    #[test]
    fn empty_text_never_shows() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert!(
            s.active().is_none(),
            "NULL/empty text ⇒ Show fails ⇒ no tip"
        );
    }

    #[test]
    fn zero_delay_jitter_does_not_toggle_the_visible_tip() {

        let mut s = service_with(&[region(1, 0, 0, 10, 10, "cameo")]);
        s.set_delay_override(Some(0));
        s.on_mouse_move(5, 5, 1000);
        s.poll(1000);
        assert!(s.active().is_some());
        for now in [1016, 1032, 1048, 1064] {
            s.on_mouse_move(5, 6, now);
            s.poll(now);
            let tip = s
                .active()
                .unwrap_or_else(|| panic!("tip blinked at {now} ms"));
            assert_eq!((tip.x, tip.y), (5, 6));
        }
    }

    #[test]
    fn sync_regions_keeps_active_iff_id_survives() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert!(s.active().is_some());

        s.sync_regions(&[region(1, 100, 100, 10, 10, "tip")]);
        assert!(s.active().is_some());

        s.sync_regions(&[region(2, 0, 0, 10, 10, "other")]);
        assert!(s.active().is_none());
    }

    #[test]
    fn disable_kills_and_gates() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert!(s.active().is_some());
        s.set_enabled(false);
        assert!(s.active().is_none());
        s.on_mouse_move(5, 5, 2000);
        s.poll(5000);
        assert!(s.active().is_none(), "disabled service ignores input");
    }

    #[test]
    fn text_capped_at_256_chars() {
        let long = "x".repeat(400);
        let mut s = service_with(&[region(1, 0, 0, 10, 10, &long)]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert_eq!(s.active().unwrap().text.chars().count(), 256);
    }

    #[test]
    fn a_pass_reads_only_the_visible_tip_and_a_due_show() {
        let (a, b) = (region(1, 0, 0, 10, 10, "a"), region(2, 20, 0, 10, 10, "b"));
        let mut s = service_with(&[a.clone(), b.clone()]);
        s.on_mouse_move(5, 5, 0);
        assert!(!s.pass_reads_text(1, a.rect, TOOLTIP_DELAY_MS - 1));
        assert!(s.pass_reads_text(1, a.rect, TOOLTIP_DELAY_MS));
        assert!(!s.pass_reads_text(2, b.rect, TOOLTIP_DELAY_MS));
        s.poll(TOOLTIP_DELAY_MS);
        assert_eq!(s.active().unwrap().id, 1);
        assert!(s.pass_reads_text(1, a.rect, TOOLTIP_DELAY_MS + 1));
        assert!(!s.pass_reads_text(2, b.rect, TOOLTIP_DELAY_MS + 1));
        assert!(!s.shows_on_move());
        s.set_delay_override(Some(0));
        assert!(s.shows_on_move());
    }
}
