use crate::app::presentation::render::RenderPhases;
use crate::util::time::{Duration, Instant};
use std::collections::VecDeque;

const FRAME_TIMER_WINDOW: usize = 60;

#[derive(Clone, Copy, Default)]
pub(crate) struct RenderTimingMeter {
    frames: u32,
    sums: [Duration; RenderPhases::COUNT],
}

impl RenderTimingMeter {

    pub(crate) fn record(&mut self, phases: RenderPhases) {
        self.frames = self.frames.saturating_add(1);
        for (sum, span) in self.sums.iter_mut().zip(phases.spans()) {
            *sum += span;
        }
    }

    pub(crate) fn totals(&self) -> [Duration; RenderPhases::COUNT] {
        self.sums
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) fn mean_ms(&self) -> Option<[f32; RenderPhases::COUNT]> {
        if self.frames == 0 {
            return None;
        }
        let frames = self.frames as f32;
        let mut means = [0.0f32; RenderPhases::COUNT];
        for (mean, sum) in means.iter_mut().zip(self.sums) {
            *mean = sum.as_secs_f32() * 1000.0 / frames;
        }
        Some(means)
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) fn report(&self) -> Option<crate::sim::telemetry::RenderTimingReport> {
        let means = self.mean_ms()?;

        let [
            snapshot,
            terrain,
            objects,
            world,
            debug,
            shroud,
            ui,
            sidebar,
            upload,
            lights,
            effects,
            draw_calls,
            handoff,
            other,
        ] = means;
        Some(crate::sim::telemetry::RenderTimingReport {
            frames: self.frames,
            world_ms: terrain + objects + world,
            debug_ms: debug,
            shroud_ms: shroud,
            ui_ms: ui,
            sidebar_ms: sidebar,
            upload_ms: upload,
            lights_ms: lights,
            effects_ms: effects,
            draw_calls_ms: draw_calls,
            handoff_ms: handoff,
            other_ms: snapshot + other,
        })
    }
}

pub(crate) struct FrameTimer {
    samples: VecDeque<Duration>,
    last_tick: Option<Instant>,
}

impl FrameTimer {
    pub(crate) fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(FRAME_TIMER_WINDOW),
            last_tick: None,
        }
    }

    pub(crate) fn sample(&mut self, now: Instant) {
        if let Some(prev) = self.last_tick {
            let dt = now - prev;
            if self.samples.len() == FRAME_TIMER_WINDOW {
                self.samples.pop_front();
            }
            self.samples.push_back(dt);
        }
        self.last_tick = Some(now);
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) fn fps(&self) -> f32 {
        let ms = self.frame_ms_mean();
        if ms > 0.0 { 1000.0 / ms } else { 0.0 }
    }

    pub(crate) fn frame_ms_mean(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let total_ns: u128 = self.samples.iter().map(|d| d.as_nanos()).sum();
        let mean_ns: u128 = total_ns / self.samples.len() as u128;
        (mean_ns as f64 / 1_000_000.0) as f32
    }
}

impl Default for FrameTimer {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) struct DiagnosticsState {
    presentation_clock: PresentationClock,

    pub(crate) debug_frame_step_requested: bool,

    pub(crate) debug_show_pathgrid: bool,

    pub(crate) debug_terrain_cost_speed_type: Option<crate::rules::locomotor_type::SpeedType>,

    pub(crate) debug_show_cell_grid: bool,

    pub(crate) debug_show_heightmap: bool,

    pub(crate) debug_show_foot_path: bool,

    pub(crate) parity_digest_sink: Option<crate::sim::parity_digest::ParityDigestSink>,

    pub(crate) frame_timer: FrameTimer,

    #[cfg(feature = "perf")]
    pub(crate) perf_recorder: crate::app::diagnostics::perf_recorder::PerfRecorder,

    #[cfg(feature = "perf")]
    pub(crate) perf_last_tick: Option<crate::app::diagnostics::perf_recorder::PerfTickSnapshot>,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) render_timing: RenderTimingMeter,

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) render_report_cache: Option<crate::sim::telemetry::RenderTimingReport>,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) process_stats: crate::app::process_stats::ProcessStatsSampler,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_server: Option<crate::app::telemetry_server::TelemetryServer>,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_last_publish: Option<Instant>,

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_history_generation: u64,

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_terrain: Option<crate::sim::telemetry::TerrainGrid>,

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_terrain_dirty: bool,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_observer: crate::app::match_runtime::telemetry::ObserverSession,
    #[cfg(feature = "debug-tools")]
    pub(crate) debug_session_epoch: u64,
}

enum PresentationClock {
    Wall,
    MapExactStep,
}

pub(crate) const MAP_PRESENTATION_CLOCK_POLICY: &str = "map-exact-step-presentation-v1";
pub(crate) const MAP_PRESENTATION_INTERVAL_MS: u64 = 22;

impl DiagnosticsState {
    pub(crate) fn new(
        parity_digest_sink: Option<crate::sim::parity_digest::ParityDigestSink>,
    ) -> Self {
        Self {
            presentation_clock: PresentationClock::Wall,
            debug_frame_step_requested: false,
            debug_show_pathgrid: false,
            debug_terrain_cost_speed_type: None,
            debug_show_cell_grid: false,
            debug_show_heightmap: false,
            debug_show_foot_path: false,
            parity_digest_sink,
            frame_timer: FrameTimer::new(),
            #[cfg(feature = "perf")]
            perf_recorder: crate::app::diagnostics::perf_recorder::PerfRecorder::new(),
            #[cfg(feature = "perf")]
            perf_last_tick: None,
            #[cfg(feature = "telemetry-dashboard")]
            render_timing: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            render_report_cache: None,
            #[cfg(feature = "telemetry-dashboard")]
            process_stats: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_server: None,
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_last_publish: None,
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_history_generation: 0,
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_terrain: None,
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_terrain_dirty: true,
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_observer: Default::default(),
            #[cfg(feature = "debug-tools")]
            debug_session_epoch: 1,
        }
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) fn telemetry_active(&self) -> bool {
        self.telemetry_server
            .as_ref()
            .is_some_and(|server| server.has_clients())
    }

    pub(crate) fn use_map_presentation_clock(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            matches!(self.presentation_clock, PresentationClock::Wall),
            "map presentation clock already installed"
        );
        anyhow::ensure!(
            u64::from(crate::app::types::SIM_TICK_MS) == MAP_PRESENTATION_INTERVAL_MS,
            "compiled step differs from map presentation clock policy"
        );
        self.presentation_clock = PresentationClock::MapExactStep;
        Ok(())
    }

    fn presentation_ms(&self, committed_tick: u64) -> Option<u64> {
        match self.presentation_clock {
            PresentationClock::Wall => None,
            PresentationClock::MapExactStep => Some(
                committed_tick
                    .checked_mul(MAP_PRESENTATION_INTERVAL_MS)
                    .expect("bounded map observation tick overflows presentation time"),
            ),
        }
    }
}

pub(crate) fn diagnostic_presentation_ms(
    diag: &DiagnosticsState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<u64> {
    let tick = match_state
        .sim_runtime
        .runtime()
        .map_or(0, |runtime| runtime.simulation.session().tick());
    diag.presentation_ms(tick)
}

pub(crate) fn radar_presentation_ms(
    diag: &DiagnosticsState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> u64 {
    diagnostic_presentation_ms(diag, match_state)
        .unwrap_or_else(crate::app::match_runtime::frame_pacer::wall_clock_ms)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_map_policy_overrides_existing_clock_sources() {
        let mut diagnostics = DiagnosticsState::new(None);
        assert_eq!(diagnostics.presentation_ms(1), None);
        diagnostics.use_map_presentation_clock().unwrap();
        for (tick, expected) in [(0, 0), (1, 22), (3, 66), (100_000, 2_200_000)] {
            assert_eq!(diagnostics.presentation_ms(tick), Some(expected));
        }
        assert!(diagnostics.use_map_presentation_clock().is_err());
        assert_eq!(DiagnosticsState::new(None).presentation_ms(1), None);
    }

    #[test]
    fn committed_step_message_keeps_its_full_lifetime() {
        let mut diagnostics = DiagnosticsState::new(None);
        diagnostics.use_map_presentation_clock().unwrap();
        let mut messages = crate::ui::messages::MessageList::new(0, 0, 6, 600);
        let now = |tick| diagnostics.presentation_ms(tick).unwrap();
        messages.add_message(
            &crate::ui::messages::MessagePost {
                prefix: None,
                text: "Mission Accomplished",
                rgb: [1.0; 3],
                timeout_ms: Some(4_000),
                silent: true,
            },
            now(1),
            &|text| text.len() as i32,
        );
        assert_eq!(messages.messages()[0].deadline_ms, Some(4_022));

        assert!(!messages.manage(now(182)));
        assert!(messages.manage(now(183)));
        assert!(messages.messages().is_empty());
    }

    #[test]
    fn frame_timer_two_samples_record_one_delta() {
        let mut t = FrameTimer::new();
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(16);
        t.sample(t0);
        t.sample(t1);
        let mean = t.frame_ms_mean();
        assert!((mean - 16.0).abs() < 0.5, "expected ~16ms, got {mean}");
    }
}
