use crate::app::diagnostics::thread_load::calling_thread_cpu;
use crate::util::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(crate) struct FrameCost {

    from_frame: u32,

    frames: Option<(u32, u32)>,

    pictures: Vec<Duration>,
    last_present: Option<Instant>,
    present_intervals: Vec<Duration>,
    intermediate_pictures: usize,
    infantry_pictures: usize,
    jumpjet_pictures: usize,
    fly_pictures: usize,
    shp_drive_pictures: usize,
    hover_pictures: usize,
    ship_pictures: usize,
    buffered_voxels: crate::render::unit_pose_cache::BufferedDraws,
    last_population_bucket: Option<u32>,
    fewest_mobile: Option<usize>,

    service: Duration,

    inline_ticks: Duration,

    ticks: Vec<Duration>,

    lent: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Span(Option<Duration>);

impl Span {
    fn elapsed(self) -> Option<Duration> {
        Some(calling_thread_cpu()?.saturating_sub(self.0?))
    }
}

impl FrameCost {

    pub(crate) fn requested() -> Option<Self> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            Self::from_value(std::env::var("JIMAO_SPAWN_FRAME_COST").ok().as_deref())
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            None
        }
    }

    #[cfg_attr(
        all(target_arch = "wasm32", target_os = "unknown"),
        expect(dead_code, reason = "the browser build reads no test switch")
    )]
    fn from_value(value: Option<&str>) -> Option<Self> {
        let from_frame = value?.trim().parse().ok()?;
        log::info!("Spawn test switch: counting frame cost from frame {from_frame}");
        Some(Self {
            from_frame,
            ..Self::default()
        })
    }

    pub(crate) fn observe_frame(&mut self, frame: u32) {
        if frame >= self.from_frame {
            let first = self.frames.map_or(frame, |(first, _)| first);
            self.frames = Some((first, frame));
        }
    }

    pub(crate) fn battlefield_presented(
        &mut self,
        at: Instant,
        motion: &crate::app::presentation::unit_motion::UnitMotion,
        buffered: crate::render::unit_pose_cache::BufferedDraws,
        population: impl FnOnce() -> Option<usize>,
    ) {
        let Some((_, frame)) = self.frames else {
            return;
        };
        self.buffered_voxels.atlas += buffered.atlas;
        self.buffered_voxels.gpu += buffered.gpu;
        self.buffered_voxels.cpu += buffered.cpu;
        if let Some(last) = self.last_present.replace(at) {
            self.present_intervals
                .push(at.saturating_duration_since(last));
        }
        if motion.intermediate_units() > 0 {
            self.intermediate_pictures += 1;
            let kinds = motion.intermediate_kinds();
            self.jumpjet_pictures += usize::from(kinds.jumpjet);
            self.fly_pictures += usize::from(kinds.fly);
            self.infantry_pictures += usize::from(kinds.infantry);
            self.shp_drive_pictures += usize::from(kinds.shp_drive);
            self.hover_pictures += usize::from(kinds.hover);
            self.ship_pictures += usize::from(kinds.ship);
        }
        let bucket = frame / 100;
        if self.last_population_bucket != Some(bucket)
            && let Some(n) = population()
        {
            self.fewest_mobile = Some(self.fewest_mobile.map_or(n, |last| last.min(n)));
            self.last_population_bucket = Some(bucket);
        }
    }

    fn counting(&self) -> bool {
        self.frames.is_some()
    }

    pub(crate) fn report(&self) -> Option<FrameCostReport> {
        let (first_frame, last_frame) = self.frames?;
        if self.pictures.is_empty() || self.ticks.is_empty() {
            return None;
        }
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let mean = |times: &[Duration]| ms(times.iter().sum()) / times.len() as f64;
        let mut pictures = self.pictures.clone();
        pictures.sort_unstable();
        let mut ticks = self.ticks.clone();
        ticks.sort_unstable();
        let at = |sorted: &[Duration], fraction: f64| {
            ms(sorted[((sorted.len() - 1) as f64 * fraction).round() as usize])
        };
        let mut present_intervals = self.present_intervals.clone();
        present_intervals.sort_unstable();
        let draw_ms = mean(&pictures);

        let service_ms =
            ms(self.service.saturating_sub(self.inline_ticks)) / self.ticks.len() as f64;
        Some(FrameCostReport {
            first_frame,
            last_frame,
            frame_ms: draw_ms + service_ms,
            draw_ms,
            draw_p50_ms: at(&pictures, 0.5),
            draw_p99_ms: at(&pictures, 0.99),
            service_ms,
            pictures: pictures.len(),
            present_p99_ms: (!present_intervals.is_empty()).then(|| at(&present_intervals, 0.99)),
            intermediate_pictures: self.intermediate_pictures,
            infantry_pictures: self.infantry_pictures,
            jumpjet_pictures: self.jumpjet_pictures,
            fly_pictures: self.fly_pictures,
            shp_drive_pictures: self.shp_drive_pictures,
            hover_pictures: self.hover_pictures,
            ship_pictures: self.ship_pictures,
            buffered_voxels: self.buffered_voxels,
            fewest_mobile: self.fewest_mobile,
            tick_ms: mean(&ticks),
            tick_p99_ms: at(&ticks, 0.99),
            ticks: ticks.len(),
            lent_ticks: self.lent,
        })
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct FrameCostReport {

    pub(crate) first_frame: u32,
    pub(crate) last_frame: u32,

    pub(crate) frame_ms: f64,

    pub(crate) draw_ms: f64,
    pub(crate) draw_p50_ms: f64,
    pub(crate) draw_p99_ms: f64,

    pub(crate) service_ms: f64,
    pub(crate) pictures: usize,

    pub(crate) present_p99_ms: Option<f64>,

    pub(crate) intermediate_pictures: usize,

    pub(crate) infantry_pictures: usize,

    pub(crate) jumpjet_pictures: usize,
    pub(crate) fly_pictures: usize,

    pub(crate) ship_pictures: usize,

    pub(crate) buffered_voxels: crate::render::unit_pose_cache::BufferedDraws,
    pub(crate) hover_pictures: usize,
    pub(crate) shp_drive_pictures: usize,

    pub(crate) fewest_mobile: Option<usize>,

    pub(crate) tick_ms: f64,
    pub(crate) tick_p99_ms: f64,
    pub(crate) ticks: usize,

    pub(crate) lent_ticks: u32,
}

fn counting(progress: &mut crate::app::cncnet::ExternalLaunchProgress) -> Option<&mut FrameCost> {
    progress.frame_cost.as_mut().filter(|cost| cost.counting())
}

pub(crate) fn begin(progress: &crate::app::cncnet::ExternalLaunchProgress) -> Span {
    let counting = progress
        .frame_cost
        .as_ref()
        .is_some_and(FrameCost::counting);
    Span(counting.then(calling_thread_cpu).flatten())
}

pub(crate) fn end_service(progress: &mut crate::app::cncnet::ExternalLaunchProgress, span: Span) {
    if let Some((cost, spent)) = counting(progress).zip(span.elapsed()) {
        cost.service += spent;
    }
}

pub(crate) fn end_inline_tick(
    progress: &mut crate::app::cncnet::ExternalLaunchProgress,
    span: Span,
) {
    if let Some((cost, spent)) = counting(progress).zip(span.elapsed()) {
        cost.inline_ticks += spent;
    }
}

pub(crate) fn end_picture(progress: &mut crate::app::cncnet::ExternalLaunchProgress, span: Span) {
    if let Some((cost, spent)) = counting(progress).zip(span.elapsed()) {
        cost.pictures.push(spent);
    }
}

pub(crate) fn tick(
    progress: &mut crate::app::cncnet::ExternalLaunchProgress,
    tick: Duration,
    lent: bool,
) {
    if let Some(cost) = counting(progress) {
        cost.ticks.push(tick);
        cost.lent += u32::from(lent);
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_a_frame_and_counts_from_it() {
        assert!(FrameCost::from_value(None).is_none());
        assert!(FrameCost::from_value(Some("soon")).is_none());
        let mut cost = FrameCost::from_value(Some(" 300 ")).expect("a frame");
        cost.observe_frame(299);
        assert!(!cost.counting());
        cost.observe_frame(300);
        cost.observe_frame(450);
        assert_eq!(cost.frames, Some((300, 450)));
    }

    #[test]
    fn a_frame_costs_its_picture_and_its_service_without_inline_ticks() {
        let ms = Duration::from_millis;
        let mut cost = FrameCost {
            frames: Some((300, 302)),
            pictures: vec![ms(4), ms(6), ms(8), ms(6)],

            service: ms(32),
            inline_ticks: ms(20),
            ticks: vec![ms(20), ms(30)],
            lent: 1,
            ..FrameCost::default()
        };
        let report = cost.report().expect("pictures and ticks were counted");
        assert_eq!((report.draw_ms, report.service_ms), (6.0, 6.0));
        assert_eq!(report.frame_ms, 12.0);
        assert_eq!((report.draw_p50_ms, report.draw_p99_ms), (6.0, 8.0));
        assert_eq!((report.tick_ms, report.tick_p99_ms), (25.0, 30.0));
        assert_eq!(
            (report.pictures, report.ticks, report.lent_ticks),
            (4, 2, 1)
        );

        cost.pictures.clear();
        assert_eq!(cost.report(), None);
    }
}
