use std::collections::VecDeque;
use crate::util::time::{Duration, Instant};

use crate::sim::telemetry::TimingSample;

const RING_CAPACITY: usize = 240;

pub struct TickTimingRing {
    samples: VecDeque<f32>,
}

impl TickTimingRing {

    pub fn push(&mut self, tick_ms: f32) {
        if self.samples.len() == RING_CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back(tick_ms);
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn summarize(&self, budget_ms: Option<f32>) -> TimingSample {
        let budget_ms = budget_ms.filter(|value| value.is_finite() && *value > 0.0);
        let mut sorted: Vec<f32> = self.samples.iter().copied().collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let tick_ms = self.samples.back().copied().unwrap_or(0.0);
        TimingSample {
            tick_ms,
            p50_ms: percentile(&sorted, 0.5),
            p99_ms: percentile(&sorted, 0.99),
            budget_ms,
            budget_utilization: budget_ms.map(|budget| tick_ms / budget),
            fps: 0.0,
            tick_hz: 0.0,
        }
    }
}

impl Default for TickTimingRing {
    fn default() -> Self {
        Self {
            samples: VecDeque::with_capacity(RING_CAPACITY),
        }
    }
}

const HISTORY_TICKS: u32 = 15;

pub const REPORT_POINT_TICKS: u64 = 75;

const REPORT_POINT_CAPACITY: usize = 1440;

#[derive(Default)]
pub struct ReportHistory {
    points: VecDeque<crate::sim::telemetry::ReportPoint>,
}

impl ReportHistory {

    pub fn due(tick: u64) -> bool {
        tick != 0 && tick % REPORT_POINT_TICKS == 0
    }

    pub fn push(&mut self, point: crate::sim::telemetry::ReportPoint) {
        if self.points.len() == REPORT_POINT_CAPACITY {
            self.points.pop_front();
        }
        self.points.push_back(point);
    }

    pub fn points(&self) -> Vec<crate::sim::telemetry::ReportPoint> {
        self.points.iter().cloned().collect()
    }

    pub fn latest(&self) -> Option<crate::sim::telemetry::ReportPoint> {
        self.points.back().cloned()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

const HISTORY_CAPACITY: usize = 7200;

#[derive(Default)]
pub struct MatchHistory {
    samples: VecDeque<crate::sim::telemetry::MatchHistorySample>,
    ticks: u32,
    sum_ms: f32,
    peak_ms: f32,
    entities: u32,
    houses: u32,
    path_batch: Option<crate::sim::movement::PathBatchStats>,
}

impl MatchHistory {

    pub fn record_tick(
        &mut self,
        tick: u64,
        tick_ms: f32,
        entities: usize,
        houses: usize,
        path_batch: Option<crate::sim::movement::PathBatchStats>,
    ) {
        let cast = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        self.ticks += 1;
        self.sum_ms += tick_ms;
        self.peak_ms = self.peak_ms.max(tick_ms);
        self.entities = cast(entities);
        self.houses = cast(houses);
        self.path_batch = path_batch;
        if self.ticks < HISTORY_TICKS {
            return;
        }
        if self.samples.len() == HISTORY_CAPACITY {
            self.samples.pop_front();
        }
        self.samples
            .push_back(crate::sim::telemetry::MatchHistorySample {
                tick,
                tick_ms: self.sum_ms / self.ticks as f32,
                peak_ms: self.peak_ms,
                entities: self.entities,
                houses: self.houses,
                path_batch: self.path_batch,
            });
        self.ticks = 0;
        self.sum_ms = 0.0;
        self.peak_ms = 0.0;
    }

    pub fn samples(&self) -> Vec<crate::sim::telemetry::MatchHistorySample> {
        self.samples.iter().cloned().collect()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Default)]
pub(crate) struct ObserverSession {
    active: bool,
}

impl ObserverSession {
    pub(crate) fn active(&self) -> bool {
        self.active
    }

    pub(crate) fn synchronize(
        &mut self,
        simulation: Option<&mut crate::sim::world::Simulation>,
        active: bool,
    ) -> bool {
        if let Some(simulation) = simulation {

            simulation.set_frame_profiling(true);
        }
        let changed = self.active != active;
        self.active = active;
        changed
    }
}

fn percentile(sorted: &[f32], fraction: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (fraction * sorted.len() as f32).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

pub struct TickRateMeter {
    window_start: Option<Instant>,
    last_event: Option<Instant>,
    events: u32,
    rate: f32,
}

const RATE_WINDOW: Duration = Duration::from_millis(500);

const SILENCE_TIMEOUT: Duration = Duration::from_millis(1500);

impl TickRateMeter {

    pub fn record(&mut self, now: Instant) {
        let start = *self.window_start.get_or_insert(now);
        self.events += 1;
        self.last_event = Some(now);
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= RATE_WINDOW {

            let intervals = self.events.saturating_sub(1) as f32;
            self.rate = intervals / elapsed.as_secs_f32();

            self.events = 1;
            self.window_start = Some(now);
        }
    }

    pub fn rate(&self, now: Instant) -> f32 {
        match self.last_event {
            Some(last) if now.saturating_duration_since(last) <= SILENCE_TIMEOUT => self.rate,
            _ => 0.0,
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

impl Default for TickRateMeter {
    fn default() -> Self {
        Self {
            window_start: None,
            last_event: None,
            events: 0,
            rate: 0.0,
        }
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    #[test]
    fn profiling_continues_across_attach_and_detach() {
        let mut simulation = crate::sim::world::Simulation::with_seed(41);
        let mut observer = ObserverSession::default();
        assert!(observer.synchronize(Some(&mut simulation), true));
        simulation.advance_tick(&[], None, None, None, 67);
        assert_eq!(simulation.frame_profile().frames(), 1);
        let paused_tick = simulation.session().tick();
        let saved = crate::util::save_codec::serialize(&simulation).unwrap();

        assert!(observer.synchronize(Some(&mut simulation), false));
        assert_eq!(
            simulation.frame_profile().frames(),
            1,
            "measurement continues after detach"
        );
        assert!(observer.synchronize(Some(&mut simulation), true));
        assert_eq!(
            simulation.frame_profile().frames(),
            1,
            "re-attaching does not reset the ledger"
        );
        assert_eq!(simulation.session().tick(), paused_tick);
        assert_eq!(
            crate::util::save_codec::serialize(&simulation).unwrap(),
            saved
        );
        simulation.advance_tick(&[], None, None, None, 67);
        assert_eq!(simulation.frame_profile().frames(), 2);
        assert!(!observer.synchronize(Some(&mut simulation), true));
    }

    #[test]
    fn tick_rate_meter_reports_committed_ticks_per_second() {
        let mut meter = TickRateMeter::default();
        let start = Instant::now();

        for step in 1..=20u32 {
            meter.record(start + Duration::from_millis(u64::from(step) * 50));
        }
        let rate = meter.rate(start + Duration::from_millis(1000));
        assert!((rate - 20.0).abs() < 0.01, "expected 20 Hz, got {rate}");
    }
}
