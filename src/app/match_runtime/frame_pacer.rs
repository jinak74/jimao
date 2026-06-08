use crate::util::time::{Duration, Instant};

const FRAME_BUCKET_SHIFT: u32 = 4;
const FRAME_BUCKET_MS: u64 = 1 << FRAME_BUCKET_SHIFT;

pub(crate) const FRAME_BUCKET: std::time::Duration =
    std::time::Duration::from_millis(FRAME_BUCKET_MS);

pub(crate) const SERVICE_WAKE: std::time::Duration =
    std::time::Duration::from_millis(FRAME_BUCKET_MS / 2);

const CADENCE_SLACK_BUCKETS: u32 = 2;

#[cfg(test)]
const MIN_RENDER_STANDING: Duration = Duration::from_millis(50);

#[cfg(test)]
const MAX_TICKS_BETWEEN_PRESENTS: u32 = 128;
const MIN_TIMED_GAME_SPEED: u8 = 1;
const MAX_TIMED_GAME_SPEED: u8 = 6;
const ELAPSED_CLOCK_STOPPED: u32 = u32::MAX;
const SCORE_BUCKETS_PER_SECOND: i32 = 60;

#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeGetTime() -> u32;
    fn timeBeginPeriod(period_ms: u32) -> u32;
    fn timeEndPeriod(period_ms: u32) -> u32;
}

#[cfg(windows)]
const WALL_CLOCK_PERIOD_MS: u32 = 1;

pub(crate) struct WallClockPeriod {
    #[cfg(windows)]
    held: bool,
}

impl WallClockPeriod {
    pub(crate) fn hold() -> Self {
        Self {
            #[cfg(windows)]
            held: {

                let held = unsafe { timeBeginPeriod(WALL_CLOCK_PERIOD_MS) } == 0;
                if !held {
                    log::warn!("Windows refused the {WALL_CLOCK_PERIOD_MS} ms timer period");
                }
                held
            },
        }
    }
}

impl Drop for WallClockPeriod {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.held {

            unsafe { timeEndPeriod(WALL_CLOCK_PERIOD_MS) };
        }
    }
}

pub(crate) fn wall_clock_ms() -> u64 {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        static START: std::sync::OnceLock<crate::util::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(crate::util::time::Instant::now)
            .elapsed()
            .as_millis() as u64
    }
    #[cfg(windows)]
    {

        u64::from(unsafe { timeGetTime() })
    }
    #[cfg(unix)]
    {
        #[cfg(target_os = "macos")]
        let clock = libc::CLOCK_MONOTONIC_RAW;
        #[cfg(target_os = "linux")]
        let clock = libc::CLOCK_BOOTTIME;
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let clock = libc::CLOCK_MONOTONIC;
        let mut sample = std::mem::MaybeUninit::<libc::timespec>::uninit();

        let result = unsafe { libc::clock_gettime(clock, sample.as_mut_ptr()) };
        assert_eq!(
            result,
            0,
            "presentation uptime: {}",
            std::io::Error::last_os_error()
        );

        let sample = unsafe { sample.assume_init() };
        (sample.tv_sec as u64) * 1_000 + (sample.tv_nsec as u64) / 1_000_000
    }
}

#[derive(Debug, Default)]
pub(crate) struct LocalFramePacer {
    last_frame_start_ms: Option<u32>,

    motion_frame: Option<(u32, MotionInterval)>,
    last_presented: Option<crate::util::time::Instant>,

    draw_cost: Option<Duration>,

    draw_work: Option<Duration>,
    frames_since_present: u32,
    render_deferred: bool,
    total_render_deferrals: u64,

    debug_speed: u8,

    service_pass: Option<(Instant, usize, bool)>,

    inline_frame_cost: Option<Duration>,
    lent_frame_cost: Option<Duration>,
    counts: LoopCounts,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct MotionInterval {
    start: Instant,
    duration: Duration,
}

impl MotionInterval {

    pub(crate) fn fraction(self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.start).as_secs_f64() / self.duration.as_secs_f64())
            .min(1.) as f32
    }

    pub(crate) fn repeat_fits(self, picture: Duration, work: Duration) -> bool {
        self.duration - self.duration / 16 > picture && work <= picture / 2 && !picture.is_zero()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LoopCounts {
    pub(crate) inline_frames: u64,
    pub(crate) lent_frames: u64,
    pub(crate) turns: u64,
}

impl LoopCounts {

    pub(crate) fn since(self, before: Self) -> Option<Self> {
        Some(Self {
            inline_frames: self.inline_frames.checked_sub(before.inline_frames)?,
            lent_frames: self.lent_frames.checked_sub(before.lent_frames)?,
            turns: self.turns.checked_sub(before.turns)?,
        })
    }
}

#[cfg(feature = "dev-overlays")]
const MAX_DEBUG_SPEED: u8 = 10;




#[derive(Debug)]
pub(crate) struct ScenarioElapsedClock {
    start_bucket: u32,
    accumulated_buckets: u32,

    multiplayer_resume: Option<bool>,
}

pub(crate) struct ScenarioClockSave {
    accumulated_buckets: u32,
    resume_source: bool,
}

impl ScenarioClockSave {
    pub(crate) fn accumulated_buckets(&self) -> u32 {
        self.accumulated_buckets
    }
}

impl Default for ScenarioElapsedClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ScenarioElapsedClock {
    pub(crate) const fn new() -> Self {
        Self {
            start_bucket: ELAPSED_CLOCK_STOPPED,
            accumulated_buckets: 0,
            multiplayer_resume: None,
        }
    }

    pub(crate) fn begin_save(&mut self, now_ms: u64) -> ScenarioClockSave {
        let resume_source = self
            .multiplayer_resume
            .unwrap_or(self.start_bucket != ELAPSED_CLOCK_STOPPED);
        self.pause(now_ms);
        ScenarioClockSave {
            accumulated_buckets: self.accumulated_buckets,
            resume_source,
        }
    }

    pub(crate) fn finish_save(&mut self, saved: ScenarioClockSave, now_ms: u64) {
        if saved.resume_source {
            self.resume(now_ms);
        }
    }

    pub(crate) fn from_saved_accumulator(accumulated_buckets: u32, now_ms: u64) -> Self {
        Self {
            start_bucket: frame_bucket(now_ms),
            accumulated_buckets,
            multiplayer_resume: None,
        }
    }

    pub(crate) fn start(&mut self, now_ms: u64) {
        self.accumulated_buckets = 0;
        self.multiplayer_resume = None;
        self.start_bucket = frame_bucket(now_ms);
    }

    pub(crate) fn pause(&mut self, now_ms: u64) {
        if let Some(resume) = &mut self.multiplayer_resume {
            *resume = false;
        }
        self.accumulate_and_stop(now_ms);
    }

    fn accumulate_and_stop(&mut self, now_ms: u64) {
        if self.start_bucket == ELAPSED_CLOCK_STOPPED {
            return;
        }
        self.accumulated_buckets = self
            .accumulated_buckets
            .wrapping_add(frame_bucket(now_ms).wrapping_sub(self.start_bucket));
        self.start_bucket = ELAPSED_CLOCK_STOPPED;
    }

    pub(crate) fn resume(&mut self, now_ms: u64) {
        if let Some(resume) = &mut self.multiplayer_resume {
            *resume = true;
        } else if self.start_bucket == ELAPSED_CLOCK_STOPPED {
            self.start_bucket = frame_bucket(now_ms);
        }
    }

    pub(crate) fn set_multiplayer_paused(&mut self, paused: bool, now_ms: u64) {
        match (paused, self.multiplayer_resume) {
            (true, None) => {
                self.multiplayer_resume = Some(self.start_bucket != ELAPSED_CLOCK_STOPPED);
                self.accumulate_and_stop(now_ms);
            }
            (false, Some(resume)) => {
                self.multiplayer_resume = None;
                if resume {
                    self.resume(now_ms);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn stop(&mut self, now_ms: u64) -> i32 {
        self.stop_buckets(now_ms) / SCORE_BUCKETS_PER_SECOND
    }

    pub(crate) fn stop_buckets(&mut self, now_ms: u64) -> i32 {
        self.pause(now_ms);
        self.accumulated_buckets as i32
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::new();
    }

    fn elapsed_buckets(&self, now_ms: u64) -> u32 {
        self.accumulated_buckets
            .wrapping_add(if self.start_bucket != ELAPSED_CLOCK_STOPPED {
                frame_bucket(now_ms).wrapping_sub(self.start_bucket)
            } else {
                0
            })
    }

    pub(crate) fn elapsed_seconds(&self, now_ms: u64) -> i32 {
        (self.elapsed_buckets(now_ms) as i32) / SCORE_BUCKETS_PER_SECOND
    }
}

impl LocalFramePacer {

    pub(crate) fn admits_canonical_frame(frame: u32, committed_frontier: u32) -> bool {
        frame == 0 || frame <= committed_frontier
    }

    pub(crate) fn permits_catch_up(
        attempts: usize,
        elapsed: std::time::Duration,
        watcher: bool,
    ) -> bool {
        if watcher {
            elapsed < std::time::Duration::from_millis(50)
        } else {
            attempts < 8 && elapsed < std::time::Duration::from_millis(8)
        }
    }

    pub(crate) const fn new() -> Self {
        Self {
            last_frame_start_ms: None,
            motion_frame: None,
            last_presented: None,
            draw_cost: None,
            draw_work: None,
            frames_since_present: 0,
            render_deferred: false,
            total_render_deferrals: 0,
            debug_speed: 1,
            service_pass: None,
            inline_frame_cost: None,
            lent_frame_cost: None,
            counts: LoopCounts {
                inline_frames: 0,
                lent_frames: 0,
                turns: 0,
            },
        }
    }

    pub(crate) fn begin_service_pass(&mut self, started: Instant, finished: usize, watcher: bool) {
        self.service_pass = Some((started, finished, watcher));
    }

    pub(crate) fn end_service(&mut self) {
        self.service_pass = None;
    }

    pub(crate) fn record_frame_cost(&mut self, cost: Duration, lent: bool) {
        if lent {
            self.lent_frame_cost = Some(cost);
            self.counts.lent_frames += 1;
        } else {
            self.inline_frame_cost = Some(cost);
            self.counts.inline_frames += 1;
        }
    }

    pub(crate) fn count_loop_turn(&mut self) {
        self.counts.turns += 1;
    }

    pub(crate) fn loop_counts(&self) -> LoopCounts {
        self.counts
    }

    pub(crate) fn another_pass_follows(
        &self,
        now: Instant,
        now_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
    ) -> bool {
        self.catch_up_continues(now) && self.should_admit(now_ms, game_speed, network_fps, false)
    }


    fn catch_up_continues(&self, now: Instant) -> bool {
        self.service_pass
            .is_some_and(|(started, finished, watcher)| {
                Self::permits_catch_up(
                    finished + 1,
                    now.saturating_duration_since(started) + self.expected_frame_cost(),
                    watcher,
                )
            })
    }

    pub(crate) fn expected_frame_cost(&self) -> Duration {
        match (self.inline_frame_cost, self.lent_frame_cost) {
            (Some(inline), Some(lent)) => inline.min(lent),
            (inline, lent) => inline.or(lent).unwrap_or_default(),
        }
    }

    pub(crate) fn debug_speed(&self) -> u8 {
        self.debug_speed
    }

    #[cfg(feature = "dev-overlays")]
    pub(crate) fn change_debug_speed(&mut self, faster: bool) -> u8 {
        let speed = if faster {
            self.debug_speed + 1
        } else {
            self.debug_speed - 1
        };
        self.debug_speed = speed.clamp(1, MAX_DEBUG_SPEED);
        self.debug_speed
    }






    pub(crate) fn reset_for_new_world(&mut self) {
        self.reset_for_immediate_frame();
        self.draw_cost = None;
        self.draw_work = None;
        self.debug_speed = 1;
        self.inline_frame_cost = None;
        self.lent_frame_cost = None;
    }

    pub(crate) fn clear_render_continuation(&mut self) {
        self.render_deferred = false;
    }



    pub(crate) fn count_frames_without_present(&mut self, completed_frames: u32) {
        self.frames_since_present = self.frames_since_present.saturating_add(completed_frames);
    }

    pub(crate) fn render_deferred(&self) -> bool {
        self.render_deferred
    }

    pub(crate) fn total_render_deferrals(&self) -> u64 {
        self.total_render_deferrals
    }

    pub(crate) fn record_presented(
        &mut self,
        now: Instant,
        battlefield_draw: Option<Instant>,
        screen_wait: Duration,
    ) {
        self.last_presented = battlefield_draw.map(|_| now);
        if let Some(started) = battlefield_draw {
            let cost = now.saturating_duration_since(started);
            let work = cost.saturating_sub(screen_wait);
            self.draw_cost = Some(self.draw_cost.map_or(cost, |old| (old * 3 + cost) / 4));
            self.draw_work = Some(self.draw_work.map_or(work, |old| (old * 3 + work) / 4));
        }
        self.frames_since_present = 0;
        self.render_deferred = false;
    }

    pub(crate) fn draw_work(&self) -> Duration {
        self.draw_work.unwrap_or_default()
    }

    pub(crate) fn budget_ms(&self, game_speed: u8, network_fps: Option<u16>) -> Option<f32> {
        pacing_timer(game_speed, network_fps).map(PacingTimer::length_ms)
    }

    pub(crate) fn should_admit(
        &self,
        now_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
        paused: bool,
    ) -> bool {
        if paused {
            return false;
        }

        pacing_timer(game_speed, network_fps)
            .zip(self.last_frame_start_ms)
            .is_none_or(|(timer, start)| timer.elapsed(now_ms, start) >= timer.length(start) as i32)
    }

    pub(crate) fn admitted_frame_start_ms(
        &self,
        now_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
    ) -> u64 {
        let Some((timer, start)) =
            pacing_timer(game_speed, network_fps).zip(self.last_frame_start_ms)
        else {
            return now_ms;
        };
        let late = i64::from(timer.elapsed(now_ms, start)) - i64::from(timer.length(start));
        if !(0..i64::from(timer.cadence_window())).contains(&late) {
            return now_ms;
        }

        let due = timer.due_ms(start);
        now_ms.wrapping_sub(u64::from((now_ms as u32).wrapping_sub(due)))
    }

    pub(crate) fn record_admitted_frame(&mut self, frame_start_ms: u64) {
        self.last_frame_start_ms = Some(frame_start_ms as u32);
    }

    pub(crate) fn commit_motion_frame(
        &mut self,
        native_frame: u32,
        game_speed: u8,
        network_fps: Option<u16>,
        fixed_interval_ms: Option<u32>,
        sequenced: bool,
        picture_interval: Duration,
        now: Instant,
        wall_ms: u64,
    ) {
        let local_interval = || {
            fixed_interval_ms
                .map(PacingTimer::Milliseconds)
                .or_else(|| pacing_timer(game_speed, network_fps))
                .zip(self.last_frame_start_ms)
                .and_then(|(timer, start)| {
                    let elapsed =
                        Duration::from_millis(u64::from((wall_ms as u32).wrapping_sub(start)));
                    let duration =
                        Duration::from_millis(u64::from(timer.due_ms(start).wrapping_sub(start)));
                    Some(MotionInterval {
                        start: now.checked_sub(elapsed)?,
                        duration,
                    })
                })
        };
        let interval = {
            let _ = sequenced;
            local_interval()
        };

        self.motion_frame = interval
            .filter(|span| {
                let continuous = self.motion_frame.is_some_and(|(previous, old)| {
                    previous == native_frame
                        && old.duration.abs_diff(span.duration) <= Duration::from_millis(1)
                });
                self.debug_speed == 1
                    && !span.duration.is_zero()
                    && (continuous || span.repeat_fits(picture_interval, self.draw_work()))
            })
            .map(|span| (native_frame.wrapping_add(1), span));
    }

    pub(crate) fn motion_interval(&self, frame: u32) -> Option<MotionInterval> {
        self.motion_frame
            .filter(|(id, _)| *id == frame)
            .map(|(_, span)| span)
    }

    pub(crate) fn reset_for_immediate_frame(&mut self) {
        self.last_frame_start_ms = None;
        self.motion_frame = None;
    }

    pub(crate) fn reanchor(&mut self, now_ms: u64) {
        self.last_frame_start_ms = Some(now_ms as u32);
        self.motion_frame = None;
    }

    pub(crate) fn until_next_frame(
        &self,
        now_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
    ) -> Option<Duration> {
        self.until_frame_due(now_ms, pacing_timer(game_speed, network_fps)?)
    }

    pub(crate) fn until_fixed_frame(&self, now_ms: u64, tick_ms: u32) -> Option<Duration> {
        self.until_frame_due(now_ms, PacingTimer::Milliseconds(tick_ms))
    }

    fn until_frame_due(&self, now_ms: u64, timer: PacingTimer) -> Option<Duration> {
        let start = self.last_frame_start_ms?;
        let left = timer.due_ms(start).wrapping_sub(now_ms as u32) as i32;
        Some(Duration::from_millis(left.max(0) as u64))
    }

    #[cfg(test)]
    fn next_deadline_ms(&self, game_speed: u8) -> Option<u64> {
        let timer = pacing_timer(game_speed, None)?;
        Some(u64::from(timer.due_ms(self.last_frame_start_ms?)))
    }
}

#[derive(Debug, Clone, Copy)]
enum PacingTimer {
    Buckets(u32),
    Milliseconds(u32),

    NinetyHz,
}

impl PacingTimer {

    fn elapsed(self, now_ms: u64, start: u32) -> i32 {
        if matches!(self, Self::Buckets(_)) {
            frame_bucket(now_ms).wrapping_sub(start >> FRAME_BUCKET_SHIFT) as i32
        } else {
            (now_ms as u32).wrapping_sub(start) as i32
        }
    }

    fn length(self, start: u32) -> u32 {
        match self {
            Self::Buckets(length) | Self::Milliseconds(length) => length,
            Self::NinetyHz => {
                let phase = u64::from(start) * 90 % 1000;
                (1000 - phase).div_ceil(90) as u32
            }
        }
    }

    fn due_ms(self, start: u32) -> u32 {
        if matches!(self, Self::Buckets(_)) {
            ((start >> FRAME_BUCKET_SHIFT).wrapping_add(self.length(start))) << FRAME_BUCKET_SHIFT
        } else {
            start.wrapping_add(self.length(start))
        }
    }

    fn cadence_window(self) -> u32 {
        let slack = if matches!(self, Self::Buckets(_)) {
            CADENCE_SLACK_BUCKETS
        } else {
            CADENCE_SLACK_BUCKETS << FRAME_BUCKET_SHIFT
        };
        self.length(0).max(slack)
    }

    fn length_ms(self) -> f32 {
        match self {
            Self::Buckets(length) => (length << FRAME_BUCKET_SHIFT) as f32,
            Self::Milliseconds(length) => length as f32,
            Self::NinetyHz => 1000.0 / 90.0,
        }
    }
}

fn pacing_timer(game_speed: u8, network_fps: Option<u16>) -> Option<PacingTimer> {
    if let Some(fps) = network_fps {
        return Some(if fps == 90 {
            PacingTimer::NinetyHz
        } else {
            PacingTimer::Milliseconds(network_interval_ms(fps))
        });
    }
    (game_speed != 0).then(|| {
        if game_speed == crate::sim::game_options::GAME_SPEED_90_TPS {
            PacingTimer::NinetyHz
        } else {
            PacingTimer::Buckets(u32::from(
                game_speed.clamp(MIN_TIMED_GAME_SPEED, MAX_TIMED_GAME_SPEED),
            ))
        }
    })
}

fn network_interval_ms(frames_per_second: u16) -> u32 {

    if frames_per_second == 0 {
        33
    } else {
        1000 / u32::from(frames_per_second)
    }
}

pub(crate) const fn frame_bucket(now_ms: u64) -> u32 {
    (now_ms as u32) >> FRAME_BUCKET_SHIFT
}

pub(crate) fn wall_clock_bucket() -> u32 {
    frame_bucket(wall_clock_ms())
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;


    #[cfg(feature = "dev-overlays")]
    #[test]
    fn debug_speed_steps_within_1x_to_10x_and_resets_for_a_new_world() {
        let mut pacer = LocalFramePacer::new();
        assert_eq!(pacer.change_debug_speed(false), 1);
        for _ in 0..12 {
            pacer.change_debug_speed(true);
        }
        assert_eq!(pacer.debug_speed(), 10);
        pacer.reset_for_new_world();
        assert_eq!(pacer.debug_speed(), 1);
    }

    #[test]
    fn fixed_replay_frames_share_the_admission_and_motion_intervals() {
        let mut pacer = LocalFramePacer::new();
        let wall_ms = u64::from(u32::MAX) - 16;
        let now = Instant::now();
        assert_eq!(pacer.until_fixed_frame(wall_ms, 44), None);

        pacer.record_admitted_frame(wall_ms);
        assert_eq!(pacer.until_fixed_frame(wall_ms + 43, 44), Some(Duration::from_millis(1)));
        assert_eq!(pacer.until_fixed_frame(wall_ms + 44, 44), Some(Duration::ZERO));
        pacer.commit_motion_frame(14, 2, None, Some(44), false, FRAME_BUCKET, now, wall_ms);
        let span = pacer.motion_interval(15).unwrap();
        assert_eq!(span.fraction(now + Duration::from_millis(22)), 0.5);

        pacer.record_admitted_frame(wall_ms + 191);
        assert_eq!(
            pacer.until_fixed_frame(wall_ms + 191, 44),
            Some(Duration::from_millis(44))
        );
    }

    #[test]
    fn admitting_the_next_tick_keeps_the_committed_motion_clock() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(1_600);
        pacer.commit_motion_frame(14, 2, None, None, false, FRAME_BUCKET, start + ms(8), 1_608);

        pacer.record_admitted_frame(1_632);
        let span = pacer.motion_interval(15).unwrap();
        assert_eq!(span.fraction(start + ms(16)), 0.5);
        assert_eq!(span.fraction(start + ms(80)), 1.);
        assert!(pacer.motion_interval(16).is_none());
        pacer.draw_work = Some(ms(12));
        pacer.commit_motion_frame(15, 2, None, None, false, FRAME_BUCKET, start + ms(40), 1_640);
        let loaded = pacer.motion_interval(16).unwrap();
        assert!(!loaded.repeat_fits(FRAME_BUCKET, pacer.draw_work()));
        assert_eq!(loaded.fraction(start + ms(48)), 0.5);
        pacer.reset_for_new_world();
        assert!(pacer.motion_interval(16).is_none());
    }











    #[test]
    fn the_wait_for_the_screen_is_not_draw_work() {
        let ms = Duration::from_millis;
        let mut pacer = LocalFramePacer::new();
        let started = Instant::now();
        pacer.record_presented(started + ms(7), Some(started), ms(6));
        assert_eq!(pacer.draw_work(), ms(1));
        assert_eq!(pacer.draw_cost, Some(ms(7)));
    }


    #[test]
    fn canonical_frontier_admits_buffered_ticks_without_a_local_timer_and_bounds_work() {
        assert!(
            LocalFramePacer::admits_canonical_frame(0, 0),
            "startup keeps polling"
        );
        assert!(LocalFramePacer::admits_canonical_frame(17, 19));
        assert!(LocalFramePacer::admits_canonical_frame(19, 19));
        assert!(
            !LocalFramePacer::admits_canonical_frame(20, 19),
            "no missing frame is skipped"
        );
        assert!(LocalFramePacer::permits_catch_up(
            7,
            std::time::Duration::from_millis(7),
            false
        ));
        assert!(!LocalFramePacer::permits_catch_up(
            8,
            std::time::Duration::ZERO,
            false
        ));
        assert!(!LocalFramePacer::permits_catch_up(
            1,
            std::time::Duration::from_millis(8),
            false
        ));
    }

    #[test]
    fn a_catching_up_watcher_runs_long_passes() {
        let mut pacer = LocalFramePacer::new();
        let started = Instant::now();
        let later = started + std::time::Duration::from_millis(20);
        pacer.begin_service_pass(started, 8, true);
        assert!(pacer.catch_up_continues(later));
        assert!(!pacer.catch_up_continues(started + std::time::Duration::from_millis(50)));
        pacer.begin_service_pass(started, 8, false);
        assert!(!pacer.catch_up_continues(started));
    }

    #[test]
    fn network_fps_uses_millisecond_timer_and_resets_for_rematch() {
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(17);
        assert!(!pacer.should_admit(38, 0, Some(45), false));
        assert!(pacer.should_admit(39, 6, Some(45), false));
        assert_eq!(pacer.budget_ms(0, Some(45)), Some(22.0));
        assert!(!pacer.should_admit(49, 0, Some(0), false));
        assert!(pacer.should_admit(50, 0, Some(0), false));
        pacer.record_admitted_frame(u64::from(u32::MAX - 7));
        assert!(pacer.should_admit(8, 6, Some(60), false));
        pacer.reset_for_immediate_frame();
        assert!(pacer.should_admit(8, 6, Some(30), false));
    }

    fn frames_at_refresh(
        hz: u64,
        duration_ms: u64,
        game_speed: u8,
        network_fps: Option<u16>,
    ) -> u32 {
        let mut pacer = LocalFramePacer::new();
        let mut frames = 0;
        for pass in 0..=duration_ms * hz / 1000 {
            let now = 1_000 + pass * 1000 / hz;
            let mut attempts = 0;
            while pacer.should_admit(now, game_speed, network_fps, false)
                && LocalFramePacer::permits_catch_up(attempts, std::time::Duration::ZERO, false)
            {
                let start = pacer.admitted_frame_start_ms(now, game_speed, network_fps);
                pacer.record_admitted_frame(start);
                frames += 1;
                attempts += 1;
            }
        }
        frames
    }

    #[test]
    fn a_60_hz_refresh_keeps_the_native_timer_cadence() {

        assert_eq!(frames_at_refresh(60, 3_000, 0, Some(45)), 137);

        assert_eq!(frames_at_refresh(60, 3_000, 2, None), 95);
    }

    #[test]
    fn a_60_hz_refresh_runs_intervals_shorter_than_a_refresh() {

        assert_eq!(frames_at_refresh(60, 3_000, 1, None), 189);

        assert_eq!(frames_at_refresh(60, 3_000, 0, Some(60)), 188);
    }

    #[test]
    fn ninety_ticks_keeps_its_rate_offline_and_on_lan_at_sixty_hz_refresh() {
        let speed = crate::sim::game_options::GAME_SPEED_90_TPS;
        assert_eq!(frames_at_refresh(60, 3_000, speed, None), 271);
        assert_eq!(frames_at_refresh(60, 3_000, speed, Some(90)), 271);
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(1_000);
        assert!(!pacer.should_admit(1_011, speed, None, false));
        assert!(pacer.should_admit(1_012, speed, None, false));
        assert_eq!(pacer.admitted_frame_start_ms(1_017, speed, None), 1_012);
        assert!(!pacer.should_admit(1_012, speed, None, true));
        pacer.record_admitted_frame(1_012);
        pacer.record_admitted_frame(u64::from(u32::MAX - 7));
        assert!(pacer.should_admit(8, speed, None, false));
    }

    #[test]
    fn a_frame_late_by_a_whole_interval_restarts_from_now() {
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(1_000);
        assert_eq!(pacer.admitted_frame_start_ms(1_030, 0, Some(45)), 1_022);
        assert_eq!(pacer.admitted_frame_start_ms(1_054, 0, Some(45)), 1_054);

        assert_eq!(pacer.admitted_frame_start_ms(1_030, 1, None), 1_008);
        assert_eq!(pacer.admitted_frame_start_ms(1_040, 1, None), 1_040);
        assert_eq!(pacer.admitted_frame_start_ms(1_050, 3, None), 1_040);
        assert_eq!(pacer.admitted_frame_start_ms(1_090, 3, None), 1_090);
        pacer.record_admitted_frame(u64::from(u32::MAX - 7));
        assert_eq!(pacer.admitted_frame_start_ms(20, 0, Some(45)) as u32, 14);
    }
    #[test]
    fn wall_clock_process_probe() {
        if std::env::var_os("JIMAO_PACING_CLOCK_PROBE").is_some() {
            println!("JIMAO_PACING_CLOCK_MS={}", wall_clock_ms());
        }
    }

    #[test]
    fn wall_clock_continues_between_processes() {

        let before = wall_clock_ms() as u32;
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::match_runtime::frame_pacer::tests::wall_clock_process_probe",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("JIMAO_PACING_CLOCK_PROBE", "1")
            .output()
            .unwrap();
        let after = wall_clock_ms() as u32;
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let child: u64 = stdout
            .split_once("JIMAO_PACING_CLOCK_MS=")
            .expect("child clock sample")
            .1
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let child = child as u32;
        assert!(
            child.wrapping_sub(before) <= after.wrapping_sub(before),
            "new process clock {child} outside parent samples {before}..{after}"
        );
    }

    #[test]
    fn only_a_services_last_frame_has_no_pass_behind_it() {
        let started = Instant::now();
        let at = |millis| started + Duration::from_millis(millis);

        let mut pacer = LocalFramePacer::new();
        assert!(!pacer.another_pass_follows(started, 0, 0, None));
        pacer.begin_service_pass(started, 0, false);
        assert!(pacer.another_pass_follows(started, 0, 0, None));
        pacer.begin_service_pass(started, 7, false);
        assert!(!pacer.another_pass_follows(started, 0, 0, None));

        pacer.begin_service_pass(started, 0, false);
        pacer.record_frame_cost(Duration::from_millis(9), true);
        assert!(!pacer.another_pass_follows(started, 0, 0, None));
        pacer.record_frame_cost(Duration::from_millis(5), false);
        assert_eq!(pacer.expected_frame_cost(), Duration::from_millis(5));
        assert!(pacer.another_pass_follows(at(2), 0, 0, None));
        assert!(!pacer.another_pass_follows(at(3), 0, 0, None));
        pacer.end_service();
        assert!(!pacer.another_pass_follows(started, 0, 0, None));

        let mut paced = LocalFramePacer::new();
        paced.begin_service_pass(started, 0, false);
        paced.record_admitted_frame(32);
        assert!(!paced.another_pass_follows(started, 32, 1, None));
        assert!(paced.another_pass_follows(started, 32 + FRAME_BUCKET_MS, 1, None));
    }


    #[test]
    fn timed_speeds_require_the_exact_bucket_distance() {
        for speed in MIN_TIMED_GAME_SPEED..=MAX_TIMED_GAME_SPEED {
            let mut pacer = LocalFramePacer::new();
            pacer.record_admitted_frame(32);
            let deadline = 32 + u64::from(speed) * FRAME_BUCKET_MS;
            assert!(!pacer.should_admit(deadline - 1, speed, None, false));
            assert!(pacer.should_admit(deadline, speed, None, false));
            assert_eq!(pacer.next_deadline_ms(speed), Some(deadline));
        }
    }

    #[test]
    fn the_time_to_the_next_frame_ends_where_it_is_admitted() {
        let mut pacer = LocalFramePacer::new();

        assert_eq!(pacer.until_next_frame(40, 2, None), None);
        pacer.record_admitted_frame(32);

        let left = |now_ms| pacer.until_next_frame(now_ms, 2, None);
        assert_eq!(left(40), Some(Duration::from_millis(24)));
        assert!(!pacer.should_admit(63, 2, None, false));
        assert_eq!(left(63), Some(Duration::from_millis(1)));
        assert!(pacer.should_admit(64, 2, None, false));
        assert_eq!(left(64), Some(Duration::ZERO));
        assert_eq!(left(90), Some(Duration::ZERO));

        assert_eq!(pacer.until_next_frame(40, 0, None), None);
    }

    #[test]
    fn native_signed_bucket_subtraction_stalls_at_uptime_rollover() {
        let mut pacer = LocalFramePacer::new();
        pacer.record_admitted_frame(u64::from(u32::MAX - 7));

        assert!(!pacer.should_admit(u64::from(u32::MAX) + 1, 1, None, false));
    }

    #[test]
    fn scenario_elapsed_clock_excludes_explicit_modal_time() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(10 << 4);
        clock.pause(70 << 4);
        assert_eq!(clock.elapsed_seconds(10_000 << 4), 1);

        clock.resume(1_070 << 4);
        assert_eq!(clock.stop(1_130 << 4), 2);

        assert_eq!(clock.elapsed_seconds(5_000 << 4), 2);
    }

    #[test]
    fn multiplayer_clock_preserves_native_pause_and_resume_intent() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(0);
        clock.set_multiplayer_paused(true, 10 << 4);
        clock.pause(20 << 4);
        clock.set_multiplayer_paused(false, 30 << 4);
        assert_eq!(clock.elapsed_buckets(40 << 4), 10);
        clock.set_multiplayer_paused(true, 40 << 4);

        crate::app::match_runtime::scenario_pause::resume_with_owners(
            &mut clock,
            None,
            false,
            true,
            50 << 4,
        );
        assert_eq!(clock.elapsed_buckets(60 << 4), 10);
        clock.set_multiplayer_paused(false, 70 << 4);
        assert_eq!(clock.elapsed_buckets(80 << 4), 20);
    }

    #[test]
    fn multiplayer_clock_save_restores_intent_without_releasing_the_hold() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(0);
        clock.set_multiplayer_paused(true, 10 << 4);
        let saved = clock.begin_save(20 << 4);
        assert_eq!(saved.accumulated_buckets(), 10);
        clock.finish_save(saved, 30 << 4);
        assert_eq!(clock.elapsed_buckets(40 << 4), 10);
        clock.set_multiplayer_paused(false, 50 << 4);
        assert_eq!(clock.elapsed_buckets(60 << 4), 20);
    }

    #[test]
    fn multiplayer_clock_terminal_stop_reset_and_load_drop_resume_intent() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(0);
        clock.set_multiplayer_paused(true, 10 << 4);
        assert_eq!(clock.stop_buckets(20 << 4), 10);
        clock.set_multiplayer_paused(false, 30 << 4);
        assert_eq!(clock.elapsed_buckets(40 << 4), 10);
        clock.set_multiplayer_paused(true, 50 << 4);
        clock.reset();
        clock.set_multiplayer_paused(false, 60 << 4);
        assert_eq!(clock.elapsed_buckets(70 << 4), 0);
        clock.set_multiplayer_paused(true, 80 << 4);
        clock.start(90 << 4);
        assert_eq!(clock.elapsed_buckets(100 << 4), 10);
        let loaded = ScenarioElapsedClock::from_saved_accumulator(77, 110 << 4);
        assert_eq!(loaded.elapsed_buckets(120 << 4), 87);
    }

    #[test]
    fn scenario_elapsed_clock_preserves_native_rollover_arithmetic() {
        let mut clock = ScenarioElapsedClock::new();
        clock.start(u64::from(u32::MAX - 15));

        assert_eq!(clock.elapsed_seconds(u64::from(u32::MAX) + 1), -4_473_924);
    }

}
