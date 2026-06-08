use crate::util::time::{Duration, Instant};
use std::cell::RefCell;
use std::ops::Range;

pub(crate) struct FrameClock {
    started: Instant,
    previous: Instant,
    phases: FramePhases,
}

impl FrameClock {
    pub(crate) fn start() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            previous: now,
            phases: FramePhases::default(),
        }
    }

    pub(crate) fn stamp(&mut self, phase: usize) {
        let now = Instant::now();
        self.phases.add(phase, now.duration_since(self.previous));
        self.previous = now;
    }

    pub(crate) fn split_object_pass<T>(&mut self, pass: impl FnOnce() -> T) -> T {
        AREAS.set(Some(AreaClock {
            previous: self.previous,
            current: phase::UNIT_AI,
            phases: FramePhases::default(),
        }));
        let result = pass();
        if let Some(areas) = AREAS.take() {
            for slot in 0..PHASE_COUNT {
                self.phases.add(slot, areas.phases.get(slot));
            }
            self.previous = areas.previous;
        }
        result
    }

    pub(crate) fn finish(self) -> (FramePhases, Duration) {
        (self.phases, self.previous.duration_since(self.started))
    }
}

thread_local! {

    static AREAS: RefCell<Option<AreaClock>> = const { RefCell::new(None) };
}

struct AreaClock {
    previous: Instant,

    current: usize,
    phases: FramePhases,
}

impl AreaClock {

    fn switch_to(&mut self, slot: usize) -> usize {
        let now = Instant::now();
        self.phases
            .add(self.current, now.duration_since(self.previous));
        self.previous = now;
        std::mem::replace(&mut self.current, slot)
    }
}

#[must_use = "an area ends when this guard is dropped"]
pub(crate) struct Area {
    outer: Option<usize>,
}

impl Drop for Area {
    fn drop(&mut self) {
        if let Some(outer) = self.outer {
            AREAS.with_borrow_mut(|areas| {
                if let Some(areas) = areas {
                    areas.switch_to(outer);
                }
            });
        }
    }
}

pub(crate) fn area(slot: usize) -> Area {
    Area {
        outer: AREAS.with_borrow_mut(|areas| areas.as_mut().map(|areas| areas.switch_to(slot))),
    }
}

pub mod phase {
    pub const COMMANDS_INGRESS: usize = 0;
    pub const COMMANDS_ADMIT: usize = 1;
    pub const TRIGGERS: usize = 2;
    pub const SHROUD: usize = 3;
    pub const LIGHTING: usize = 4;
    pub const ORE_GROWTH: usize = 5;
    pub const BOMBS: usize = 6;
    pub const SUPERWEAPONS: usize = 7;
    pub const RADIATION: usize = 8;
    pub const TEAM_AI: usize = 9;

    pub const UNIT_AI: usize = 10;
    pub const PATHFINDING: usize = 11;
    pub const TARGETING: usize = 12;
    pub const MOVEMENT: usize = 13;
    pub const FIRING: usize = 14;
    pub const BUILDINGS: usize = 15;
    pub const BULLETS: usize = 16;
    pub const EFFECTS: usize = 17;
    pub const WAKES: usize = 18;
    pub const VISION: usize = 19;
    pub const COMBAT: usize = 20;
    pub const ION_BLASTS: usize = 21;
    pub const CRATES: usize = 22;
    pub const PRODUCTION: usize = 23;
    pub const LATE_AI: usize = 24;
    pub const OVERLAYS: usize = 25;
    pub const DEBUG_ASSERTS: usize = 26;
    pub const ANIMS: usize = 27;
    pub const SCORE: usize = 28;
    pub const HASH: usize = 29;
}

pub const PHASE_COUNT: usize = 30;

pub const PHASE_KEYS: [&str; PHASE_COUNT] = [
    "commands_ingress",
    "commands_admit",
    "triggers",
    "shroud",
    "lighting",
    "ore_growth",
    "bombs",
    "superweapons",
    "radiation",
    "team_ai",
    "unit_ai",
    "pathfinding",
    "targeting",
    "movement",
    "firing",
    "buildings",
    "bullets",
    "effects",
    "wakes",
    "vision",
    "combat",
    "ion_blasts",
    "crates",
    "production",
    "late_ai",
    "overlays",
    "debug_asserts",
    "anims",
    "score",
    "hash",
];

const LOGIC_SLICE: Range<usize> = phase::COMMANDS_INGRESS..phase::UNIT_AI;
const OBJECTS_SLICE: Range<usize> = phase::UNIT_AI..phase::VISION;
const VISION_SLICE: Range<usize> = phase::VISION..phase::COMBAT;
const TAIL_SLICE: Range<usize> = phase::COMBAT..PHASE_COUNT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FramePhases {
    spans: [Duration; PHASE_COUNT],
}

impl Default for FramePhases {
    fn default() -> Self {
        Self {
            spans: [Duration::ZERO; PHASE_COUNT],
        }
    }
}

impl FramePhases {

    pub fn set(&mut self, index: usize, span: Duration) {
        self.spans[index] = span;
    }

    pub fn add(&mut self, index: usize, span: Duration) {
        self.spans[index] += span;
    }

    pub fn get(&self, index: usize) -> Duration {
        self.spans[index]
    }

    pub fn sum(&self, slice: Range<usize>) -> Duration {
        self.spans[slice].iter().copied().sum()
    }

    pub fn logic(&self) -> Duration {
        self.sum(LOGIC_SLICE)
    }

    pub fn objects(&self) -> Duration {
        self.sum(OBJECTS_SLICE)
    }

    pub fn vision(&self) -> Duration {
        self.sum(VISION_SLICE)
    }

    pub fn tail(&self) -> Duration {
        self.sum(TAIL_SLICE)
    }

    pub fn sim(&self) -> Duration {
        self.logic() + self.objects() + self.vision() + self.tail()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameProfile {
    frames: u64,

    spans_ns: [u128; PHASE_COUNT],

    total_ns: u128,
    peak_frame_ns: u128,

    last_phases: Option<FramePhases>,

    last_total: Duration,
}

impl FrameProfile {

    pub fn record(&mut self, phases: FramePhases, total: Duration) {
        self.frames += 1;
        for (slot, span) in self.spans_ns.iter_mut().zip(phases.spans) {
            *slot += span.as_nanos();
        }
        self.total_ns += total.as_nanos();
        self.peak_frame_ns = self.peak_frame_ns.max(total.as_nanos());
        self.last_phases = Some(phases);
        self.last_total = total;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn last_frame(&self) -> Option<(FramePhases, Duration)> {
        self.last_phases.zip(Some(self.last_total))
    }

    pub fn totals_ns(&self) -> (u64, [u128; PHASE_COUNT]) {
        (self.frames, self.spans_ns)
    }

    pub fn report(&self) -> Option<FrameProfileReport> {
        if self.frames == 0 {
            return None;
        }
        let frames = self.frames as f64;
        let mut phases_ms = [0.0f64; PHASE_COUNT];
        for (slot, ms) in phases_ms.iter_mut().zip(self.spans_ns) {
            *slot = ns_to_ms(ms) / frames;
        }

        let logic = self.spans_ns[LOGIC_SLICE].iter().sum::<u128>();
        let objects = self.spans_ns[OBJECTS_SLICE].iter().sum::<u128>();
        let vision = self.spans_ns[VISION_SLICE].iter().sum::<u128>();
        let tail = self.spans_ns[TAIL_SLICE].iter().sum::<u128>();
        let bucketed = logic + objects + vision + tail;

        let unmarked = self.total_ns.saturating_sub(bucketed);
        Some(FrameProfileReport {
            frames: self.frames,
            mean_frame_ms: ns_to_ms(self.total_ns) / frames,
            peak_frame_ms: ns_to_ms(self.peak_frame_ns),
            logic_ms: ns_to_ms(logic) / frames,
            objects_ms: ns_to_ms(objects) / frames,
            vision_ms: ns_to_ms(vision) / frames,
            tail_ms: ns_to_ms(tail) / frames,
            unmarked_ms: ns_to_ms(unmarked) / frames,
            phases_ms,
        })
    }
}

fn ns_to_ms(nanos: u128) -> f64 {
    nanos as f64 / 1.0e6
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FrameProfileReport {

    pub frames: u64,

    pub mean_frame_ms: f64,

    pub peak_frame_ms: f64,

    pub logic_ms: f64,

    pub objects_ms: f64,

    pub vision_ms: f64,

    pub tail_ms: f64,

    pub unmarked_ms: f64,

    pub phases_ms: [f64; PHASE_COUNT],
}

impl Default for FrameProfileReport {
    fn default() -> Self {
        Self {
            frames: 0,
            mean_frame_ms: 0.0,
            peak_frame_ms: 0.0,
            logic_ms: 0.0,
            objects_ms: 0.0,
            vision_ms: 0.0,
            tail_ms: 0.0,
            unmarked_ms: 0.0,
            phases_ms: [0.0; PHASE_COUNT],
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn last_frame_is_the_most_recently_recorded_frame() {
        let mut profile = FrameProfile::default();
        assert!(profile.last_frame().is_none());
        let first = spread(
            Duration::from_millis(1),
            Duration::from_millis(2),
            Duration::from_millis(3),
            Duration::from_millis(4),
        );
        profile.record(first, Duration::from_millis(10));
        assert_eq!(profile.last_frame().unwrap().0, first);
        assert_eq!(profile.last_frame().unwrap().1, Duration::from_millis(10));
        let second = spread(
            Duration::from_millis(5),
            Duration::from_millis(5),
            Duration::from_millis(5),
            Duration::from_millis(5),
        );
        profile.record(second, Duration::from_millis(20));

        assert_eq!(profile.last_frame().unwrap().0, second);
        assert_eq!(profile.last_frame().unwrap().1, Duration::from_millis(20));
    }

    fn fill(phases: &mut FramePhases, slice: Range<usize>, total: Duration) {
        let count = (slice.end - slice.start) as u32;
        let each = total / count;
        for slot in slice.clone() {
            phases.set(slot, each);
        }
        phases.add(slice.start, total - each * count);
    }

    fn spread(logic: Duration, objects: Duration, vision: Duration, tail: Duration) -> FramePhases {
        let mut phases = FramePhases::default();
        fill(&mut phases, LOGIC_SLICE, logic);
        fill(&mut phases, OBJECTS_SLICE, objects);
        phases.set(phase::VISION, vision);
        fill(&mut phases, TAIL_SLICE, tail);
        phases
    }

    #[test]
    fn buckets_average_over_frames() {
        let mut profile = FrameProfile::default();
        for _ in 0..4 {
            profile.record(
                spread(
                    Duration::from_micros(100),
                    Duration::from_micros(200),
                    Duration::from_micros(300),
                    Duration::from_micros(400),
                ),
                Duration::from_micros(1000),
            );
        }
        let report = profile.expect_report();
        assert_eq!(report.frames, 4);
        assert_eq!(report.mean_frame_ms, 1.0);
        assert_eq!(report.logic_ms, 0.1);
        assert_eq!(report.objects_ms, 0.2);
        assert_eq!(report.vision_ms, 0.3);
        assert_eq!(report.tail_ms, 0.4);
        assert_eq!(
            report.unmarked_ms, 0.0,
            "the buckets cover the frame exactly"
        );
    }

    #[test]
    fn sub_phases_sum_to_their_buckets() {
        let mut profile = FrameProfile::default();
        let mut phases = FramePhases::default();
        phases.set(phase::COMMANDS_INGRESS, Duration::from_micros(10));
        phases.set(phase::COMMANDS_ADMIT, Duration::from_micros(20));
        phases.set(phase::TRIGGERS, Duration::from_micros(30));
        phases.set(phase::TEAM_AI, Duration::from_micros(40));
        phases.set(phase::UNIT_AI, Duration::from_micros(500));
        phases.set(phase::VISION, Duration::from_micros(100));
        phases.set(phase::COMBAT, Duration::from_micros(60));
        phases.set(phase::PRODUCTION, Duration::from_micros(50));
        phases.set(phase::LATE_AI, Duration::from_micros(40));
        phases.set(phase::HASH, Duration::from_micros(30));
        assert_eq!(phases.logic(), Duration::from_micros(100), "10+20+30+40 µs");
        assert_eq!(phases.tail(), Duration::from_micros(180), "60+50+40+30 µs");
        profile.record(phases, Duration::from_micros(880));
        let report = profile.expect_report();
        assert_eq!(report.logic_ms, 0.1);
        assert_eq!(report.tail_ms, 0.18);
        assert_eq!(report.phases_ms[phase::COMMANDS_INGRESS], 0.01);
        assert_eq!(report.phases_ms[phase::TEAM_AI], 0.04);
        assert_eq!(report.phases_ms[phase::HASH], 0.03);
        assert_eq!(report.unmarked_ms, 0.0);
    }

    #[test]
    fn every_slot_has_a_key_and_exactly_one_bucket_owns_it() {
        assert_eq!(PHASE_KEYS.len(), PHASE_COUNT);
        for (index, key) in PHASE_KEYS.iter().enumerate() {
            assert!(!key.is_empty(), "slot {index} has no wire key");
            assert!(
                key.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "slot {index} key `{key}` is not a stable identifier"
            );
            let buckets = [&LOGIC_SLICE, &OBJECTS_SLICE, &VISION_SLICE, &TAIL_SLICE]
                .iter()
                .filter(|slice| slice.contains(&index))
                .count();
            assert_eq!(buckets, 1, "slot {index} must sit in exactly one bucket");
        }
    }

    #[test]
    fn areas_nest_without_overlapping_and_do_nothing_outside_the_pass() {
        let outside = area(phase::FIRING);
        assert!(outside.outer.is_none(), "nothing is measuring yet");
        drop(outside);

        let nap = Duration::from_millis(4);
        let at_least = nap / 2;
        let mut clock = FrameClock::start();
        clock.split_object_pass(|| {
            let building = area(phase::BUILDINGS);
            {
                let _scan = area(phase::TARGETING);
                std::thread::sleep(nap);
            }

            std::thread::sleep(nap);
            drop(building);
            std::thread::sleep(nap);
        });
        clock.stamp(phase::UNIT_AI);
        let (phases, total) = clock.finish();
        assert!(phases.get(phase::TARGETING) >= at_least);
        assert!(phases.get(phase::BUILDINGS) >= at_least);
        assert!(phases.get(phase::UNIT_AI) >= at_least);
        assert_eq!(phases.sim(), total, "every span is in exactly one slot");
        assert!(
            AREAS.with_borrow(Option::is_none),
            "the clock is taken down"
        );
    }

    #[test]
    fn aborted_frames_show_up_as_unmarked_time() {
        let mut profile = FrameProfile::default();

        profile.record(
            spread(
                Duration::from_micros(100),
                Duration::from_micros(100),
                Duration::from_micros(100),
                Duration::ZERO,
            ),
            Duration::from_micros(500),
        );
        let report = profile.expect_report();
        assert_eq!(report.tail_ms, 0.0);
        assert_eq!(report.unmarked_ms, 0.2);
    }

    impl FrameProfile {

        fn expect_report(&self) -> FrameProfileReport {
            self.report().expect("a profile with frames reports")
        }
    }
}
