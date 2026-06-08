use jimao_gui::time::{Duration, Instant};

pub const KIND1_TIMER_INTERVAL: Duration = Duration::from_millis(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind1Params {
    pub interval: Duration,
    pub step: u32,
    pub range: u32,
}

pub const HEADING_KIND1: Kind1Params = Kind1Params {
    interval: KIND1_TIMER_INTERVAL,
    step: 1,
    range: 8,
};

pub const STATUS_LINE_KIND1: Kind1Params = Kind1Params {
    interval: Duration::from_millis(15),
    step: 3,
    range: 16,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind1RevealWindow {
    pub count: u32,
    pub range: u32,
}

#[derive(Debug, Clone)]
struct RunningReveal {
    internal_count: u32,
    displayed_count: Option<u32>,
    target_count: u32,
    next_timer_at: Option<Instant>,

    dirty: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct PresentedKind1Static {
    params: Kind1Params,
    running: Option<RunningReveal>,

    pending: bool,
    text: String,
}

impl PresentedKind1Static {
    pub fn new(params: Kind1Params) -> Self {
        Self {
            params,
            running: None,
            pending: false,
            text: String::new(),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.params);
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    #[cfg(test)]
    pub fn params(&self) -> Kind1Params {
        self.params
    }

    pub fn set_text(&mut self, text: &str, now: Instant) {
        if self.text == text {
            return;
        }
        self.text.clear();
        self.text.push_str(text);
        if self.running.take().is_some() {
            self.start(now);
        }
    }

    pub fn repaint(&mut self) {
        if let Some(running) = self.running.as_mut() {
            running.dirty.get_or_insert(running.internal_count);
        }
    }

    pub fn start(&mut self, now: Instant) -> bool {
        if self.running.is_some() {
            return false;
        }
        let Some(target_count) = u32::try_from(self.text.encode_utf16().count())
            .ok()
            .and_then(|units| units.checked_add(1 + self.params.range))
        else {
            return false;
        };
        self.pending = false;
        self.running = Some(RunningReveal {
            internal_count: 1,
            displayed_count: None,
            target_count,
            next_timer_at: now.checked_add(self.params.interval),
            dirty: Some(1),
        });
        true
    }

    pub fn show(&mut self, now: Instant) {
        if !self.start(now) {
            self.repaint();
        }
    }

    pub fn paint(&mut self, now: Instant) -> Option<Kind1RevealWindow> {
        if let Some(running) = self.running.as_mut()
            && let Some(deadline) = running.next_timer_at
            && now >= deadline
        {
            running.next_timer_at = Some(next_deadline_after(deadline, now, self.params.interval));
            running.dirty.get_or_insert(running.internal_count);
        }
        self.paint_undelivered()
    }

    fn paint_undelivered(&mut self) -> Option<Kind1RevealWindow> {
        let running = self.running.as_ref()?;
        self.pending = running.dirty.is_some();
        let count = running.dirty.or(running.displayed_count)?;
        Some(Kind1RevealWindow {
            count,
            range: self.params.range,
        })
    }

    pub fn commit_presented(&mut self) -> bool {
        if !std::mem::take(&mut self.pending) {
            return false;
        }
        let Some(running) = self.running.as_mut() else {
            return false;
        };
        let Some(count) = running.dirty.take() else {
            return false;
        };
        running.displayed_count = Some(count);
        if running.internal_count < running.target_count {
            running.internal_count = running.internal_count.saturating_add(self.params.step);
            if running.internal_count >= running.target_count {
                running.next_timer_at = None;
            }
        }
        true
    }

    pub fn is_terminal(&self) -> bool {
        !self.pending
            && self.running.as_ref().is_some_and(|running| {
                running.internal_count >= running.target_count
                    && running.displayed_count.is_some()
                    && running.dirty.is_none()
                    && running.next_timer_at.is_none()
            })
    }

    pub fn paint_text(&mut self, now: Instant, timers: bool) -> Option<StaticPaint<'_>> {
        let window = if timers {
            self.paint(now)?
        } else {
            self.paint_undelivered()?
        };
        Some(StaticPaint {
            text: &self.text,
            window,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticPaint<'a> {
    pub text: &'a str,
    pub window: Kind1RevealWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogStaticsPaint<'a> {
    pub heading: Option<StaticPaint<'a>>,
    pub status_line: Option<StaticPaint<'a>>,
}

#[derive(Debug, Clone)]
pub struct DialogStatics {
    heading: PresentedKind1Static,

    status_line: PresentedKind1Static,
}

impl Default for DialogStatics {
    fn default() -> Self {
        Self {
            heading: PresentedKind1Static::new(HEADING_KIND1),
            status_line: PresentedKind1Static::new(STATUS_LINE_KIND1),
        }
    }
}

impl DialogStatics {

    pub fn show(&mut self, heading: &str, now: Instant) {
        self.heading.set_text(heading, now);
        self.heading.show(now);
        self.status_line.show(now);
    }

    pub fn hover(&mut self, help: &str, now: Instant) -> bool {
        let changed = self.status_line.text() != help;
        self.status_line.set_text(help, now);
        self.status_line.repaint();
        changed
    }

    pub fn uncovered(&mut self) {
        self.heading.repaint();
        self.status_line.repaint();
    }

    pub fn paint(&mut self, now: Instant, sliding: bool) -> DialogStaticsPaint<'_> {
        let heading = if sliding {
            None
        } else {
            self.heading.paint_text(now, true)
        };
        DialogStaticsPaint {
            heading,
            status_line: self.status_line.paint_text(now, !sliding),
        }
    }

    pub fn commit_presented(&mut self) -> bool {
        self.heading.commit_presented();
        self.status_line.commit_presented()
    }

    pub fn is_terminal(&self) -> bool {
        self.heading.is_terminal() && self.status_line.is_terminal()
    }
}

fn next_deadline_after(deadline: Instant, now: Instant, interval: Duration) -> Instant {
    let overdue = now.duration_since(deadline);
    let intervals = overdue.as_nanos() / interval.as_nanos() + 1;
    let Ok(intervals) = u32::try_from(intervals) else {
        return now.checked_add(interval).unwrap_or(deadline);
    };
    deadline
        .checked_add(interval * intervals)
        .unwrap_or_else(|| now.checked_add(interval).unwrap_or(deadline))
}

#[cfg(all(test, tests_ui))]
pub mod tests {
    use super::*;

    fn present(reveal: &mut PresentedKind1Static, now: Instant) -> Option<Kind1RevealWindow> {
        let window = reveal.paint(now);
        reveal.commit_presented();
        window
    }

    #[test]
    fn status_line_paints_every_third_unit_and_stops_at_its_target() {
        let t0 = Instant::now();
        let mut status = PresentedKind1Static::new(STATUS_LINE_KIND1);
        status.set_text("Hello", t0);

        assert_eq!(status.paint(t0), None);
        assert!(status.start(t0));

        let counts: Vec<u32> = (0..8)
            .map(|tick| {
                present(&mut status, t0 + Duration::from_millis(15 * tick))
                    .expect("started")
                    .count
            })
            .collect();
        assert_eq!(counts, [1, 4, 7, 10, 13, 16, 19, 19]);
        assert!(status.is_terminal());
        assert_eq!(
            status.paint(t0 + Duration::from_secs(1)),
            Some(Kind1RevealWindow {
                count: 19,
                range: 16
            })
        );
    }

    #[test]
    fn hover_messages_repaint_the_status_line_and_advance_a_running_reveal() {
        let t0 = Instant::now();
        let mut status = PresentedKind1Static::new(STATUS_LINE_KIND1);
        status.set_text("Hello", t0);
        assert!(status.start(t0));
        assert_eq!(present(&mut status, t0).map(|w| w.count), Some(1));

        status.repaint();
        assert_eq!(
            present(&mut status, t0 + Duration::from_millis(5)).map(|w| w.count),
            Some(4)
        );
        assert_eq!(
            present(&mut status, t0 + Duration::from_millis(15)).map(|w| w.count),
            Some(7)
        );
        for tick in 2..8 {
            present(&mut status, t0 + Duration::from_millis(15 * tick));
        }
        assert!(status.is_terminal());
        let finished = status.paint(t0 + Duration::from_secs(1)).expect("shown");
        assert_eq!(finished.count, 19);

        status.repaint();
        assert_eq!(
            present(&mut status, t0 + Duration::from_secs(1)).map(|w| w.count),
            Some(22)
        );
        status.repaint();
        assert_eq!(
            present(&mut status, t0 + Duration::from_secs(2)).map(|w| w.count),
            Some(22)
        );
        assert!(status.is_terminal());
    }

    #[test]
    fn changed_text_restarts_a_started_reveal_but_not_an_unstarted_one() {
        let t0 = Instant::now();
        let mut status = PresentedKind1Static::new(STATUS_LINE_KIND1);
        status.set_text("A", t0);
        status.set_text("B", t0);
        assert_eq!(status.paint(t0), None);
        assert!(status.start(t0));
        assert_eq!(status.text(), "B");
        for tick in 0..8 {
            present(&mut status, t0 + Duration::from_millis(15 * tick));
        }
        assert!(status.is_terminal());

        status.set_text("B", t0 + Duration::from_millis(200));
        assert!(status.is_terminal());
        status.set_text("Other", t0 + Duration::from_millis(200));
        assert_eq!(
            present(&mut status, t0 + Duration::from_millis(200)).map(|w| w.count),
            Some(1)
        );
        assert!(!status.is_terminal());

        status.set_text("", t0 + Duration::from_millis(215));
        assert_eq!(status.text(), "");
        assert_eq!(
            present(&mut status, t0 + Duration::from_millis(215)).map(|w| w.count),
            Some(1)
        );
    }

    #[test]
    fn start_uses_exact_utf16_target_and_is_single_shot() {
        let now = Instant::now();
        let mut reveal = PresentedKind1Static::new(HEADING_KIND1);

        reveal.set_text("A😀B", now);
        assert!(reveal.start(now));
        assert!(!reveal.start(now));
        let mut last = 0;
        for tick in 0..20 {
            last = present(&mut reveal, now + KIND1_TIMER_INTERVAL * tick)
                .unwrap()
                .count;
        }
        assert_eq!(last, 12);
        assert!(reveal.is_terminal());
    }

    #[test]
    fn an_unpresented_paint_is_drawn_again_without_advancing() {
        let now = Instant::now();
        let mut reveal = PresentedKind1Static::new(HEADING_KIND1);
        reveal.set_text("abc", now);
        assert!(reveal.start(now));
        assert_eq!(reveal.paint(now).map(|w| w.count), Some(1));
        assert_eq!(
            reveal
                .paint(now + Duration::from_millis(95))
                .map(|w| w.count),
            Some(1)
        );
        assert!(reveal.commit_presented());

        assert_eq!(
            present(&mut reveal, now + Duration::from_millis(100)).map(|w| w.count),
            Some(1)
        );
        assert_eq!(
            present(&mut reveal, now + Duration::from_millis(120)).map(|w| w.count),
            Some(2)
        );
    }

    #[test]
    fn main_menu_retains_count_17_after_internal_count_reaches_18() {
        let start = Instant::now();
        let mut reveal = PresentedKind1Static::new(HEADING_KIND1);
        reveal.set_text("Main Menu", start);
        assert!(reveal.start(start));
        for count in 1..=17 {
            let now = start + KIND1_TIMER_INTERVAL * (count - 1);
            assert_eq!(present(&mut reveal, now).map(|w| w.count), Some(count));
        }
        assert!(reveal.is_terminal());
        assert_eq!(
            reveal.paint(start + Duration::from_secs(10)),
            Some(Kind1RevealWindow {
                count: 17,
                range: 8,
            })
        );
    }

    fn present_dialog(statics: &mut DialogStatics, now: Instant) -> (Option<u32>, Option<u32>) {
        present_dialog_sliding(statics, now, false)
    }

    fn present_dialog_sliding(
        statics: &mut DialogStatics,
        now: Instant,
        sliding: bool,
    ) -> (Option<u32>, Option<u32>) {
        let shown = statics.paint(now, sliding);
        let counts = (
            shown.heading.map(|shown| shown.window.count),
            shown.status_line.map(|shown| shown.window.count),
        );
        statics.commit_presented();
        counts
    }

    #[test]
    fn commit_reports_only_a_new_status_line_step() {
        let t0 = Instant::now();
        let mut statics = DialogStatics::default();
        statics.hover("Help", t0);
        statics.show("Choose Map", t0);
        statics.paint(t0, false);
        assert!(statics.commit_presented());
        statics.paint(t0, false);
        assert!(!statics.commit_presented(), "no timer came due");
        statics.paint(t0 + Duration::from_millis(15), false);
        assert!(statics.commit_presented());
    }

    #[test]
    fn dialog_statics_start_once_and_repaint_when_the_dialog_shows_again() {
        let t0 = Instant::now();
        let mut statics = DialogStatics::default();

        assert!(statics.hover("Help", t0));
        assert_eq!(present_dialog(&mut statics, t0), (None, None));
        statics.show("Choose Map", t0);
        assert_eq!(present_dialog(&mut statics, t0), (Some(1), Some(1)));
        let mut now = t0;
        while !statics.is_terminal() {
            now += Duration::from_millis(15);
            present_dialog(&mut statics, now);
        }

        assert_eq!(present_dialog(&mut statics, now), (Some(18), Some(19)));

        assert_eq!(
            present_dialog_sliding(&mut statics, now, true),
            (None, Some(19))
        );
        statics.show("Choose Map", now);
        assert_eq!(present_dialog(&mut statics, now), (Some(19), Some(22)));
        assert!(statics.is_terminal());

        statics.uncovered();
        assert_eq!(present_dialog(&mut statics, now), (Some(19), Some(22)));
    }

    #[test]
    fn no_timer_reaches_the_status_line_while_a_slide_runs() {
        let t0 = Instant::now();
        let mut statics = DialogStatics::default();
        statics.show("Choose Map", t0);
        statics.hover("Create a random battlefield.", t0);
        assert_eq!(present_dialog(&mut statics, t0), (Some(1), Some(1)));

        let mut now = t0;
        for _ in 0..30 {
            now += Duration::from_millis(15);
            assert_eq!(
                present_dialog_sliding(&mut statics, now, true),
                (None, Some(1))
            );
        }

        now += Duration::from_millis(15);
        assert_eq!(present_dialog(&mut statics, now), (Some(2), Some(4)));
    }
}
