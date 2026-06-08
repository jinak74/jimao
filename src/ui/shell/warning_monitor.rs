use jimao_gui::time::{Duration, Instant};

pub const WARNING_MONITOR_CONTROL: u16 = 0x071C;

const STARTUP_TIMER: Duration = Duration::from_millis(1);

#[derive(Debug, Clone, Default)]
pub struct WarningMonitor {
    started: Option<Instant>,

    next_timer: Option<Instant>,

    displayed: usize,

    next_frame: usize,

    dirty: bool,

    pending: Option<usize>,
}

impl WarningMonitor {

    pub fn paint(&mut self, now: Instant, frames: usize, timers: bool) -> Option<usize> {
        self.pending = None;
        if frames == 0 {
            return None;
        }
        let started = *self.started.get_or_insert(now);
        if !timers {
            return Some(self.displayed % frames);
        }
        let startup_elapsed = now.saturating_duration_since(started) > STARTUP_TIMER;
        let timer_due = match self.next_timer {

            None => startup_elapsed,
            Some(deadline) => now >= deadline,
        };
        if timer_due {
            let interval = frame_count_interval(frames);
            self.next_timer = Some(match self.next_timer {

                None => now + interval,

                Some(deadline) => {
                    let periods = now.duration_since(deadline).as_nanos() / interval.as_nanos() + 1;
                    deadline + interval * u32::try_from(periods).unwrap_or(u32::MAX)
                }
            });
            self.dirty = true;
        }
        if self.dirty {
            let frame = self.next_frame % frames;
            self.pending = Some(frame);
            Some(frame)
        } else {
            Some(self.displayed % frames)
        }
    }

    pub fn commit_presented(&mut self) {
        if let Some(frame) = self.pending.take() {
            self.displayed = frame;
            self.next_frame = frame + 1;
            self.dirty = false;
        }
    }
}

fn frame_count_interval(frames: usize) -> Duration {
    Duration::from_millis(frames as u64)
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    const SDWRNANM_FRAMES: usize = 91;

    fn step(monitor: &mut WarningMonitor, now: Instant) -> usize {
        let frame = monitor.paint(now, SDWRNANM_FRAMES, true).expect("frames");
        monitor.commit_presented();
        frame
    }

    #[test]
    fn frame_zero_is_drawn_before_and_at_the_first_timer() {
        let t0 = Instant::now();
        let mut monitor = WarningMonitor::default();
        assert_eq!(step(&mut monitor, t0), 0);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(1)), 0);

        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(16)), 0);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(100)), 0);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(107)), 1);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(198)), 2);
    }

    #[test]
    fn unpresented_timer_paint_is_redrawn_without_advancing() {
        let t0 = Instant::now();
        let mut monitor = WarningMonitor::default();
        assert_eq!(step(&mut monitor, t0), 0);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(5)), 0);

        assert_eq!(
            monitor.paint(t0 + Duration::from_millis(96), SDWRNANM_FRAMES, true),
            Some(1)
        );
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(110)), 1);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(187)), 2);
    }

    #[test]
    fn late_paints_keep_the_periodic_timer_cadence() {
        let t0 = Instant::now();
        let mut monitor = WarningMonitor::default();
        step(&mut monitor, t0);

        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(2)), 0);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(103)), 1);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(183)), 1);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(184)), 2);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(560)), 3);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(638)), 3);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(639)), 4);
    }

    #[test]
    fn frames_wrap_at_the_shp_frame_count() {
        let t0 = Instant::now();
        let mut monitor = WarningMonitor::default();
        step(&mut monitor, t0);

        let frames: Vec<usize> = (0..93)
            .map(|tick| step(&mut monitor, t0 + Duration::from_millis(2 + tick * 91)))
            .collect();
        assert_eq!(&frames[..3], &[0, 1, 2]);
        assert_eq!(&frames[89..], &[89, 90, 0, 1]);
    }

    #[test]
    fn the_slide_holds_frame_zero_and_the_first_timer_fires_after_it() {
        let t0 = Instant::now();
        let mut monitor = WarningMonitor::default();

        for ms in [0, 16, 300, 540] {
            let frame = monitor.paint(t0 + Duration::from_millis(ms), SDWRNANM_FRAMES, false);
            monitor.commit_presented();
            assert_eq!(frame, Some(0));
        }

        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(556)), 0);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(646)), 0);
        assert_eq!(step(&mut monitor, t0 + Duration::from_millis(647)), 1);
    }
}
