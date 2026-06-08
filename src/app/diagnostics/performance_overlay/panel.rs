use crate::app::diagnostics::core_load::{self, CoreLoadSampler};
use crate::app::diagnostics::state::RenderTimingMeter;
use crate::app::diagnostics::thread_load::{ThreadLoadSampler, ThreadLoads};
use crate::app::match_runtime::frame_pacer::LoopCounts;
use crate::app::presentation::render::RenderPhases;
use crate::i18n::{tr, tr_fill};
use crate::sim::frame_profile::PHASE_COUNT;
use crate::util::time::{Duration, Instant};

pub(super) const GREEN: [u8; 3] = [60, 210, 45];
pub(super) const WARM: [u8; 3] = [249, 255, 0];
pub(super) const HOT: [u8; 3] = [255, 0, 0];

pub(super) const TRACK: [u8; 3] = [30, 84, 24];

const WINDOW: Duration = Duration::from_secs(1);

pub(super) const DOT: &str = "  ·  ";

const MIN_AREA_PERCENT: f32 = 1.0;

const MOST_AREAS: usize = 8;

const SIM_AREAS: [&str; PHASE_COUNT] = [
    "JIM:CpuCommandsIn",
    "JIM:CpuCommands",
    "JIM:CpuTriggers",
    "JIM:CpuShroud",
    "JIM:CpuLighting",
    "JIM:CpuOreGrowth",
    "JIM:CpuBombs",
    "JIM:CpuSuperweapons",
    "JIM:CpuRadiation",
    "JIM:CpuTeamAI",
    "JIM:CpuUnitAI",
    "JIM:CpuPathfinding",
    "JIM:CpuTargeting",
    "JIM:CpuMovement",
    "JIM:CpuFiring",
    "JIM:CpuBuildings",
    "JIM:CpuBullets",
    "JIM:CpuEffects",
    "JIM:CpuWakes",
    "JIM:CpuVision",
    "JIM:CpuCombat",
    "JIM:CpuIonBlasts",
    "JIM:CpuCrates",
    "JIM:CpuProduction",
    "JIM:CpuLateAI",
    "JIM:CpuOverlays",
    "JIM:CpuDebugChecks",
    "JIM:CpuAnims",
    "JIM:CpuScore",
    "JIM:CpuStateHash",
];

const RENDER_AREAS: [&str; RenderPhases::COUNT] = [
    "JIM:CpuDrawSnapshot",
    "JIM:CpuDrawTerrain",
    "JIM:CpuDrawObjects",
    "JIM:CpuDrawWorld",
    "JIM:CpuDrawDebug",
    "JIM:CpuDrawShroud",
    "JIM:CpuDrawUI",
    "JIM:CpuDrawSidebar",
    "JIM:CpuGpuUpload",
    "JIM:CpuDrawLights",
    "JIM:CpuDrawEffects",
    "JIM:CpuDrawCalls",
    "JIM:CpuDriverHandoff",
    "JIM:CpuDrawOther",
];

#[derive(Clone, Copy)]
pub(super) struct MatchSample {
    pub(super) units: usize,

    pub(super) profile: (u64, [u128; PHASE_COUNT]),

    pub(super) loop_counts: LoopCounts,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LoopRates {
    pub(super) main_ticks: f32,
    pub(super) simulation_ticks: f32,
    pub(super) turns: f32,
}

#[derive(Default)]
pub(super) struct Shown {
    pub(super) frame_ms: f32,
    pub(super) tps: Option<f32>,
    pub(super) units: Option<usize>,

    pub(super) areas: Vec<(&'static str, f32)>,
    pub(super) core_loads: Option<Vec<f32>>,

    pub(super) allowed_cores: Option<(u32, u32)>,
    pub(super) threads: Option<ThreadLoads>,
    pub(super) loop_rates: Option<LoopRates>,

    pub(super) gpu_ms: Option<f32>,
}

#[derive(Default)]
pub(super) struct PanelStats {
    window_start: Option<Instant>,
    render: RenderTimingMeter,
    sim_baseline: Option<(u64, [u128; PHASE_COUNT])>,
    loop_baseline: Option<LoopCounts>,
    cores: CoreLoadSampler,
    threads: ThreadLoadSampler,
    pub(super) shown: Shown,
}

impl PanelStats {
    pub(super) fn record_render(&mut self, phases: RenderPhases) {
        self.render.record(phases);
    }

    pub(super) fn due(&self, now: Instant) -> bool {
        self.window_start
            .is_none_or(|start| now.duration_since(start) >= WINDOW)
    }

    pub(super) fn close_window(
        &mut self,
        now: Instant,
        frame_ms: f32,
        tps: Option<f32>,
        sample: Option<MatchSample>,
        gpu_ms: Option<f32>,
    ) {
        let wall = self
            .window_start
            .replace(now)
            .map(|start| now.duration_since(start));
        let render = std::mem::take(&mut self.render).totals();
        let sim_spans = sample
            .zip(self.sim_baseline)
            .and_then(|(sample, before)| profile_delta(before, sample.profile));
        self.sim_baseline = sample.map(|sample| sample.profile);
        let loop_counts = sample
            .zip(self.loop_baseline)
            .and_then(|(sample, before)| sample.loop_counts.since(before));
        self.loop_baseline = sample.map(|sample| sample.loop_counts);
        self.shown = Shown {
            frame_ms,
            tps,
            units: sample.map(|sample| sample.units),
            areas: wall.map_or_else(Vec::new, |wall| most_cpu(wall, sim_spans.as_ref(), &render)),
            core_loads: self.cores.sample(),
            allowed_cores: core_load::allowed_cores(),
            threads: self.threads.sample(now),
            loop_rates: wall
                .zip(loop_counts)
                .and_then(|(wall, counts)| loop_rates(wall, counts)),
            gpu_ms,
        };
    }
}

fn profile_delta(
    (before_frames, before): (u64, [u128; PHASE_COUNT]),
    (frames, now): (u64, [u128; PHASE_COUNT]),
) -> Option<[u128; PHASE_COUNT]> {
    if frames < before_frames {
        return None;
    }
    let mut spans = [0; PHASE_COUNT];
    for ((span, now), before) in spans.iter_mut().zip(now).zip(before) {
        *span = now.checked_sub(before)?;
    }
    Some(spans)
}

fn loop_rates(wall: Duration, counts: LoopCounts) -> Option<LoopRates> {
    let seconds = wall.as_secs_f64();
    let rate = |count: u64| (count as f64 / seconds) as f32;
    (seconds > 0.0).then(|| LoopRates {
        main_ticks: rate(counts.inline_frames),
        simulation_ticks: rate(counts.lent_frames),
        turns: rate(counts.turns),
    })
}

fn most_cpu(
    wall: Duration,
    sim: Option<&[u128; PHASE_COUNT]>,
    render: &[Duration; RenderPhases::COUNT],
) -> Vec<(&'static str, f32)> {
    let wall_ns = wall.as_nanos().max(1) as f64;
    let sim = sim
        .into_iter()
        .flat_map(|spans| SIM_AREAS.into_iter().zip(spans.iter().copied()));
    let render = RENDER_AREAS
        .into_iter()
        .zip(render.iter().map(Duration::as_nanos));
    let mut areas: Vec<_> = sim
        .chain(render)
        .map(|(name, ns)| (name, (ns as f64 * 100.0 / wall_ns) as f32))
        .filter(|&(_, percent)| percent >= MIN_AREA_PERCENT)
        .collect();
    areas.sort_by(|a, b| b.1.total_cmp(&a.1));
    areas.truncate(MOST_AREAS);
    areas
}

#[derive(Debug, PartialEq)]
pub(super) enum Part {
    Text(String, [u8; 3]),
    Bars(Vec<f32>),
}

pub(super) fn rows(shown: &Shown, thread_rows: bool) -> Vec<Vec<Part>> {
    let mut rows = vec![vec![Part::Text(first_row(shown), GREEN)]];
    if let Some((first, rest)) = shown.areas.split_first() {
        let mut row = vec![
            Part::Text(format!("{}  ", tr("JIM:FpsPanelMostCpu")), GREEN),
            Part::Text(area(first), WARM),
        ];
        if !rest.is_empty() {
            let rest = rest.iter().map(|other| format!("{DOT}{}", area(other)));
            row.push(Part::Text(rest.collect(), GREEN));
        }
        rows.push(row);
    }
    if let Some(loads) = shown.core_loads.as_ref().filter(|loads| !loads.is_empty()) {
        let average = format!("{:.0}", loads.iter().sum::<f32>() / loads.len() as f32);
        let average = tr_fill("JIM:FpsPanelAverage", &[("percent", &average)]);
        let mut row = vec![
            Part::Text(format!("{}  ", tr("JIM:FpsPanelCores")), GREEN),
            Part::Bars(loads.clone()),
            Part::Text(format!("   {average}"), GREEN),
        ];

        if let Some((allowed, total)) = shown
            .allowed_cores
            .filter(|(allowed, total)| allowed < total)
        {
            let allowed = tr_fill(
                "JIM:FpsPanelCoresAllowed",
                &[
                    ("allowed", &allowed.to_string()),
                    ("total", &total.to_string()),
                ],
            );
            row.push(Part::Text(format!("{DOT}{allowed}"), WARM));
        }
        rows.push(row);
    }

    if let Some(threads) = shown.threads.filter(|_| thread_rows) {
        let load = |key, percent: f32| tr_fill(key, &[("percent", &format!("{percent:.0}"))]);
        rows.push(vec![
            Part::Text(format!("{}  ", tr("JIM:FpsPanelThreads")), GREEN),
            Part::Text(
                format!(
                    "{}{DOT}{}{DOT}{}",
                    load("JIM:FpsPanelMainThread", threads.main),
                    load("JIM:FpsPanelSimThread", threads.simulation),
                    load("JIM:FpsPanelOtherThreads", threads.others),
                ),
                GREEN,
            ),
        ]);
    }

    if let Some(rates) = shown.loop_rates.filter(|_| thread_rows) {
        let count = |key, rate: f32| tr_fill(key, &[("count", &thousands(rate.round() as usize))]);
        rows.push(vec![
            Part::Text(format!("{}  ", tr("JIM:FpsPanelTicks")), GREEN),
            Part::Text(
                format!(
                    "{}{DOT}{}{DOT}{}",
                    count("JIM:FpsPanelTicksMain", rates.main_ticks),
                    count("JIM:FpsPanelTicksSim", rates.simulation_ticks),
                    count("JIM:FpsPanelLoopTurns", rates.turns),
                ),
                GREEN,
            ),
        ]);
    }

    let frame_ms = Some(shown.frame_ms).filter(|ms| ms.is_finite() && *ms > 0.0);
    if let Some((gpu_ms, frame_ms)) = shown.gpu_ms.zip(frame_ms) {
        let load = (gpu_ms * 100.0 / frame_ms).min(100.0);
        let percent = tr_fill(
            "JIM:FpsPanelGpuLoad",
            &[("percent", &format!("{load:.0}"))],
        );
        let time = tr_fill("JIM:FpsPanelFrameTime", &[("ms", &milliseconds(gpu_ms))]);
        rows.push(vec![
            Part::Text(format!("{}  ", tr("JIM:FpsPanelGpu")), GREEN),
            Part::Bars(vec![load]),
            Part::Text(format!("   {percent}{DOT}{time}"), GREEN),
        ]);
    }
    rows
}

fn milliseconds(ms: f32) -> String {
    if ms < 10.0 {
        format!("{ms:.1}")
    } else {
        format!("{ms:.0}")
    }
}

fn first_row(shown: &Shown) -> String {
    let frame_ms = shown.frame_ms;
    let mut row = if frame_ms.is_finite() && frame_ms > 0.0 {
        let fps = format!("{:.0}", 1000.0 / frame_ms);
        format!(
            "{}{DOT}{}",
            tr_fill("JIM:FpsPanelFps", &[("fps", &fps)]),
            tr_fill("JIM:FpsPanelFrameTime", &[("ms", &milliseconds(frame_ms))])
        )
    } else {
        tr_fill("JIM:FpsPanelFps", &[("fps", &"--")])
    };
    if let Some(tps) = shown.tps {
        let tps = format!("{tps:.0}");
        let sim = tr_fill("JIM:FpsPanelSim", &[("tps", &tps)]);
        row.push_str(&format!("{DOT}{sim}"));
    }
    if let Some(units) = shown.units {
        let units = tr_fill("JIM:FpsPanelUnits", &[("count", &thousands(units))]);
        row.push_str(&format!("{DOT}{units}"));
    }
    row
}

fn area(&(key, percent): &(&str, f32)) -> String {
    let percent = format!("{percent:.0}");
    tr_fill(
        "JIM:FpsPanelArea",
        &[("area", &tr(key)), ("percent", &percent)],
    )
}

fn thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn text(part: &Part) -> &str {
        match part {
            Part::Text(text, _) => text,
            Part::Bars(_) => "",
        }
    }

    #[test]
    fn panel_rows_read_rates_costliest_areas_and_cores() {
        let shown = Shown {
            frame_ms: 1000.0 / 60.0,
            tps: Some(30.0),
            units: Some(12_345),
            areas: vec![
                ("JIM:CpuMovement", 38.4),
                ("JIM:CpuDrawWorld", 27.0),
                ("JIM:CpuVision", 11.0),
            ],
            core_loads: Some(vec![90.0, 10.0]),
            ..Shown::default()
        };
        let rows = rows(&shown, false);
        assert_eq!(
            text(&rows[0][0]),
            "FPS 60  ·  17 ms  ·  Sim 30 TPS  ·  Units 12,345"
        );
        assert_eq!(rows[1][1], Part::Text("Movement 38%".to_owned(), WARM));
        assert_eq!(text(&rows[1][2]), "  ·  Draw world 27%  ·  Vision 11%");
        assert_eq!(rows[2][1], Part::Bars(vec![90.0, 10.0]));
        assert_eq!(text(&rows[2][2]), "   avg 50%");
        assert_eq!(rows.len(), 3);

        let shell = rows_of(Shown {
            frame_ms: 4.0,
            ..Shown::default()
        });
        assert_eq!(shell, ["FPS 250  ·  4.0 ms"]);
    }

    #[test]
    fn the_gpu_row_reads_the_gpus_share_of_the_time_between_frames() {
        let gpu = |gpu_ms, frame_ms| {
            rows(
                &Shown {
                    frame_ms,
                    gpu_ms: Some(gpu_ms),
                    ..Shown::default()
                },
                false,
            )
            .pop()
            .expect("a first row")
        };
        let row = gpu(5.0, 20.0);
        assert_eq!(text(&row[0]), "GPU  ");
        assert_eq!(row[1], Part::Bars(vec![25.0]));
        assert_eq!(text(&row[2]), "   25%  ·  5.0 ms");

        assert_eq!(gpu(30.0, 20.0)[1], Part::Bars(vec![100.0]));
        assert_eq!(gpu(5.0, f32::NAN).len(), 1);
    }

    fn rows_of(shown: Shown) -> Vec<String> {
        rows(&shown, true)
            .iter()
            .map(|row| row.iter().map(text).collect())
            .collect()
    }

    #[test]
    fn every_panel_label_has_english_text() {
        let rows = rows_of(Shown {
            frame_ms: f32::NAN,
            tps: Some(30.0),
            areas: SIM_AREAS
                .iter()
                .chain(&RENDER_AREAS)
                .map(|&key| (key, 1.0))
                .collect(),
            core_loads: Some(vec![40.0]),
            allowed_cores: Some((1, 2)),
            threads: Some(ThreadLoads {
                main: 1.0,
                simulation: 1.0,
                others: 1.0,
            }),
            loop_rates: Some(LoopRates {
                main_ticks: 1.0,
                simulation_ticks: 1.0,
                turns: 1.0,
            }),
            ..Shown::default()
        });
        assert_eq!(rows[0], "FPS --  ·  Sim 30 TPS");
        assert!(rows[1].starts_with("Most CPU:  Commands in 1%  ·  Commands 1%"));
        assert_eq!(rows[2], "Cores     avg 40%  ·  1 of 2 allowed");
        assert_eq!(rows.len(), 5);
        for text in &rows {
            assert!(!text.contains("MISSING:"), "{text}");
        }
    }

    #[test]
    fn thread_and_tick_rows_say_which_thread_does_the_work() {
        let counts = |inline_frames, lent_frames, turns| LoopCounts {
            inline_frames,
            lent_frames,
            turns,
        };

        let rates = counts(121, 40, 2_860)
            .since(counts(100, 40, 1_000))
            .and_then(|counts| loop_rates(Duration::from_millis(1_500), counts));
        let shown = Shown {
            frame_ms: 50.0,
            core_loads: Some(vec![100.0, 10.0]),
            allowed_cores: Some((1, 8)),
            threads: Some(ThreadLoads {
                main: 96.6,
                simulation: 0.0,
                others: 112.0,
            }),
            loop_rates: rates,
            ..Shown::default()
        };
        assert_eq!(super::rows(&shown, false).len(), 2);
        let rows = rows_of(shown);
        assert_eq!(rows[1], "Cores     avg 55%  ·  1 of 8 allowed");
        assert_eq!(
            rows[2],
            "Threads  Main 97%  ·  Simulation 0%  ·  Others 112%"
        );
        assert_eq!(
            rows[3],
            "Ticks  14 on main  ·  0 on simulation  ·  1,240 loop turns"
        );

        let rows = rows_of(Shown {
            frame_ms: 50.0,
            core_loads: Some(vec![100.0, 10.0]),
            allowed_cores: Some((8, 8)),
            loop_rates: counts(0, 0, 0)
                .since(counts(100, 40, 1_000))
                .and_then(|counts| loop_rates(Duration::from_secs(1), counts)),
            ..Shown::default()
        });
        assert_eq!(rows, ["FPS 20  ·  50 ms", "Cores     avg 55%"]);
    }

    #[test]
    fn world_drawing_parts_show_under_their_own_labels() {
        let mut meter = RenderTimingMeter::default();
        meter.record(RenderPhases {
            snapshot: Duration::from_millis(50),
            terrain: Duration::from_millis(100),
            objects: Duration::from_millis(300),
            world: Duration::from_millis(200),
            other: Duration::from_millis(20),
            ..RenderPhases::default()
        });
        let areas = most_cpu(Duration::from_secs(1), None, &meter.totals());
        assert_eq!(
            areas,
            [
                ("JIM:CpuDrawObjects", 30.0),
                ("JIM:CpuDrawWorld", 20.0),
                ("JIM:CpuDrawTerrain", 10.0),
                ("JIM:CpuDrawSnapshot", 5.0),
                ("JIM:CpuDrawOther", 2.0)
            ]
        );
        let labels: Vec<_> = areas.iter().map(area).collect();
        assert_eq!(
            labels,
            [
                "Draw objects 30%",
                "Draw world 20%",
                "Draw terrain 10%",
                "Frame snapshot 5%",
                "Draw other 2%"
            ]
        );
    }

    #[test]
    fn most_cpu_ranks_sim_and_render_areas_and_skips_a_restarted_profile() {
        let mut sim = [0u128; PHASE_COUNT];
        sim[crate::sim::frame_profile::phase::MOVEMENT] = 300_000_000;
        sim[crate::sim::frame_profile::phase::VISION] = 5_000_000;
        let mut render = [Duration::ZERO; RenderPhases::COUNT];
        render[3] = Duration::from_millis(200);
        render[12] = Duration::from_millis(400);
        render[13] = Duration::from_millis(5);
        assert_eq!(
            most_cpu(Duration::from_secs(1), Some(&sim), &render),
            [
                ("JIM:CpuDriverHandoff", 40.0),
                ("JIM:CpuMovement", 30.0),
                ("JIM:CpuDrawWorld", 20.0)
            ]
        );
        let later = sim.map(|ns| ns + 1);
        assert_eq!(profile_delta((10, sim), (5, later)), None);
        assert_eq!(profile_delta((10, later), (12, sim)), None);
        assert_eq!(
            profile_delta((10, sim), (12, later)),
            Some([1; PHASE_COUNT])
        );
    }
}
