use anyhow::{Context, Result, ensure};

use crate::util::time::Instant;

use super::{App, AppState};
use crate::app::frontend::cncnet_spawn::{SpawnGame, SpawnRequest};
use crate::app::frontend::startup_options::RetailStartupOptions;
use crate::app::match_bootstrap::{MatchSeedClock, MatchSeedSource, OrdinaryMatchSeedClock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExternalMatchResult {
    Won,
    Lost,

    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "The spawn protocol reserves exit code 12 for a draw")
    )]
    Draw,
    Disconnected,
    Quit,
}

impl ExternalMatchResult {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Won => "won",
            Self::Lost => "lost",
            Self::Draw => "draw",
            Self::Disconnected => "disconnected",
            Self::Quit => "quit",
        }
    }

    pub(crate) const fn exit_code(self) -> i32 {
        match self {
            Self::Quit => 0,
            Self::Won => 10,
            Self::Lost => 11,
            Self::Draw => 12,
            Self::Disconnected => 13,
        }
    }
}

pub(crate) const FAILED_LAUNCH_EXIT_CODE: i32 = 1;

pub(crate) const SPAWN_RESULT_FILE: &str = "spawn_result.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ExternalLaunchMode {
    #[default]
    Single,
    Relay,
    Direct,
}

#[derive(Debug, Default)]
pub(crate) struct ExternalLaunchProgress {
    pub(crate) mode: ExternalLaunchMode,
    pub(crate) match_id: Option<String>,
    pub(crate) source_index: Option<usize>,

    pub(crate) watch: bool,

    pub(crate) match_started: Option<Instant>,
    pub(crate) match_last: Option<Instant>,

    pub(crate) frames: u32,

    pub(crate) frame_cost: Option<crate::app::spawn_frame_cost::FrameCost>,

    pub(crate) opponents_left: bool,

    pub(crate) pending_actions: Vec<SpawnAction>,
    #[cfg_attr(
        all(target_arch = "wasm32", target_os = "unknown"),
        expect(dead_code, reason = "the browser build runs no scripted actions")
    )]
    pub(crate) actions_fired: SpawnActionsFired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpawnAction {

    Leave,

    Resign,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpawnActionsFired {
    leave: bool,
    resign: bool,

    leave_at_frame: bool,
    leave_score: bool,
}

#[cfg_attr(
    all(target_arch = "wasm32", target_os = "unknown"),
    expect(dead_code, reason = "the browser build runs no test switch")
)]
fn leave_at_frame_due(
    leave_at: u32,
    frames: u32,
    on_score: bool,
    fired: &mut SpawnActionsFired,
) -> Option<SpawnAction> {
    if !fired.leave_at_frame {
        fired.leave_at_frame = frames >= leave_at;
        return fired.leave_at_frame.then_some(SpawnAction::Leave);
    }
    if on_score && !fired.leave_score {
        fired.leave_score = true;
        return Some(SpawnAction::Leave);
    }
    None
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpawnActionTimers {
    leave: Option<std::time::Duration>,
    resign: Option<std::time::Duration>,
}

#[cfg_attr(
    all(target_arch = "wasm32", target_os = "unknown"),
    expect(dead_code, reason = "the browser build runs no scripted actions")
)]
impl SpawnActionTimers {

    pub(crate) fn from_values(leave: Option<&str>, resign: Option<&str>) -> Self {
        let seconds = |value: Option<&str>| {
            value
                .and_then(|value| value.trim().parse::<u64>().ok())
                .map(std::time::Duration::from_secs)
        };
        Self {
            leave: seconds(leave),
            resign: seconds(resign),
        }
    }

    pub(crate) fn due(
        &self,
        elapsed: std::time::Duration,
        fired: &mut SpawnActionsFired,
    ) -> Vec<SpawnAction> {
        let mut due = Vec::new();
        if !fired.resign && self.resign.is_some_and(|after| elapsed >= after) {
            fired.resign = true;
            due.push(SpawnAction::Resign);
        }
        if !fired.leave && self.leave.is_some_and(|after| elapsed >= after) {
            fired.leave = true;
            due.push(SpawnAction::Leave);
        }
        due
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct ExternalLaunchReport {

    pub(crate) result: &'static str,
    pub(crate) exit_code: i32,
    pub(crate) mode: ExternalLaunchMode,

    pub(crate) match_id: Option<String>,

    pub(crate) source_index: Option<usize>,

    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) watch: bool,
    pub(crate) frames: u32,

    pub(crate) duration_seconds: f64,
    pub(crate) opponents_left: bool,

    pub(crate) reason: Option<String>,

    network_quality: (),

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) frame_cost: Option<crate::app::spawn_frame_cost::FrameCostReport>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) failure: Option<&'static str>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rules_parts: Option<crate::app::rules_parts::RulesParts>,
}

impl ExternalLaunchReport {
    pub(crate) fn new(
        result: Option<ExternalMatchResult>,
        progress: Option<&ExternalLaunchProgress>,
        failure: Option<&str>,
    ) -> Self {
        let (result, exit_code) = match failure {
            Some(_) => ("failed", FAILED_LAUNCH_EXIT_CODE),
            None => {
                let result = result.unwrap_or(ExternalMatchResult::Quit);
                (result.as_str(), result.exit_code())
            }
        };
        let empty = ExternalLaunchProgress::default();
        let progress = progress.unwrap_or(&empty);
        let duration = progress
            .match_started
            .zip(progress.match_last)
            .map_or(0.0, |(start, last)| {
                (last.saturating_duration_since(start).as_millis() as f64) / 1000.0
            });
        Self {
            result,
            exit_code,
            mode: progress.mode,
            match_id: progress.match_id.clone(),
            source_index: progress.source_index,
            watch: progress.watch,
            frames: progress.frames,
            duration_seconds: duration,
            opponents_left: progress.opponents_left,
            reason: failure.map(str::to_owned),
            network_quality: (),
            frame_cost: progress.frame_cost.as_ref().and_then(|cost| cost.report()),
            failure: None,
            rules_parts: None,
        }
    }

    pub(crate) fn rules_mismatch(&mut self, parts: crate::app::rules_parts::RulesParts) {
        self.failure = Some("rules_mismatch");
        self.rules_parts = Some(parts);
    }

    pub(crate) fn json(&self) -> String {
        serde_json::to_string(self).expect("report serializes")
    }
}

fn running_match_result(
    result: ExternalMatchResult,
    sim: Option<&crate::sim::world::Simulation>,
) -> Option<ExternalMatchResult> {
    let sim = sim.filter(|sim| sim.session().started())?;
    let local = sim
        .session()
        .current_house()
        .and_then(|owner| sim.houses().get(&owner));
    let result = match (result, local) {
        (ExternalMatchResult::Quit | ExternalMatchResult::Disconnected, Some(house))
            if house.has_won() =>
        {
            ExternalMatchResult::Won
        }
        (ExternalMatchResult::Quit | ExternalMatchResult::Disconnected, Some(house))
            if house.has_lost() || house.is_defeated() =>
        {
            ExternalMatchResult::Lost
        }
        (result, _) => result,
    };
    Some(result)
}


#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn write_spawn_result(
    path: &std::path::Path,
    report: &ExternalLaunchReport,
) -> Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = std::path::PathBuf::from(temporary);
    let mut bytes = serde_json::to_vec_pretty(report)?;
    bytes.push(b'\n');
    std::fs::write(&temporary, bytes).with_context(|| format!("write {}", temporary.display()))?;
    std::fs::rename(&temporary, path).with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

struct SpawnSeedClock {
    seed: Option<u32>,
}

impl MatchSeedClock for SpawnSeedClock {
    fn low_u32(&mut self) -> u32 {
        self.seed
            .unwrap_or_else(|| OrdinaryMatchSeedClock.low_u32())
    }

    fn source(&self) -> MatchSeedSource {
        if self.seed.is_some() {
            MatchSeedSource::Controlled
        } else {
            OrdinaryMatchSeedClock.source()
        }
    }

    fn seed_authority_certifying(&self) -> bool {
        self.seed.is_none() && OrdinaryMatchSeedClock.seed_authority_certifying()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SpawnSlowPc {

    pub(crate) draw: std::time::Duration,

    pub(crate) drawn: std::time::Duration,
    pub(crate) tick: std::time::Duration,
    pub(crate) unreported: std::time::Duration,
}

type SlowPoint = (f64, [f64; 3]);

impl SpawnSlowPc {
    pub(crate) fn of(frontend: &crate::app::frontend::state::FrontendState) -> Self {
        let progress = &frontend.external_progress;
        if !frontend.external_launch || progress.mode == ExternalLaunchMode::Single {
            return Self::default();
        }
        let Some(started) = progress.match_started else {
            return Self::default();
        };
        let mut slow = Self::at(Self::plan(), started.elapsed().as_secs_f64());
        let (drawn, tick) = Self::fixed();
        slow.drawn = drawn;
        slow.tick += tick;
        slow
    }

    fn at(plan: &[SlowPoint], second: f64) -> Self {
        let Some(&(_, mut delays)) = plan.first() else {
            return Self::default();
        };
        for pair in plan.windows(2) {
            let ((from, before), (to, after)) = (pair[0], pair[1]);
            if second >= to {
                delays = after;
            } else if second > from {
                let share = (second - from) / (to - from);
                delays = std::array::from_fn(|i| before[i] + (after[i] - before[i]) * share);
            }
        }
        let millis = |value: f64| std::time::Duration::from_secs_f64(value.max(0.0) / 1000.0);
        Self {
            draw: millis(delays[0]),
            tick: millis(delays[1]),
            unreported: millis(delays[2]),
            ..Self::default()
        }
    }

    fn parse(text: &str) -> Option<Vec<SlowPoint>> {
        let mut plan = text
            .split(',')
            .filter(|point| !point.trim().is_empty())
            .map(|point| {
                let fields = point
                    .trim()
                    .split(':')
                    .map(|field| field.trim().parse::<f64>().ok())
                    .collect::<Option<Vec<_>>>()?;
                match fields[..] {
                    [second, draw, tick] => Some((second, [draw, tick, 0.0])),
                    [second, draw, tick, unreported] => Some((second, [draw, tick, unreported])),
                    _ => None,
                }
            })
            .collect::<Option<Vec<_>>>()?;
        plan.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(plan)
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn plan() -> &'static [SlowPoint] {
        static PLAN: std::sync::OnceLock<Vec<SlowPoint>> = std::sync::OnceLock::new();
        PLAN.get_or_init(|| {
            let Ok(text) = std::env::var("JIMAO_SPAWN_SLOW_PLAN") else {
                return Vec::new();
            };
            match Self::parse(&text) {
                Some(plan) => {
                    log::info!("Spawn test switch: playing as a slow PC, plan {plan:?}");
                    plan
                }
                None => {
                    log::warn!(
                        "Spawn test switch: ignoring malformed JIMAO_SPAWN_SLOW_PLAN {text:?}"
                    );
                    Vec::new()
                }
            }
        })
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    fn plan() -> &'static [SlowPoint] {
        &[]
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn fixed() -> (std::time::Duration, std::time::Duration) {
        static FIXED: std::sync::OnceLock<(std::time::Duration, std::time::Duration)> =
            std::sync::OnceLock::new();
        *FIXED.get_or_init(|| {
            let millis = |name| {
                std::time::Duration::from_millis(
                    std::env::var(name)
                        .ok()
                        .and_then(|value| value.trim().parse().ok())
                        .unwrap_or(0),
                )
            };
            let fixed = (
                millis("JIMAO_SPAWN_SLOW_DRAW_MS"),
                millis("JIMAO_SPAWN_SLOW_TICK_MS"),
            );
            if fixed != Default::default() {
                log::info!(
                    "Spawn test switch: playing as a slow PC, drawn {:?}, tick {:?}",
                    fixed.0,
                    fixed.1
                );
            }
            fixed
        })
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    fn fixed() -> (std::time::Duration, std::time::Duration) {
        Default::default()
    }

    pub(crate) fn spend(delay: std::time::Duration) {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let _ = delay;
    }
}

impl App {

    pub fn new_spawn(options: RetailStartupOptions) -> Result<Self> {
        let result_path = std::path::absolute(SPAWN_RESULT_FILE)?;
        let app = (|| {
            ensure!(
                std::env::var_os("RA2_QUICKPLAY").is_none(),
                "-SPAWN cannot be combined with RA2_QUICKPLAY"
            );
            Self::new_spawn_at(std::path::Path::new("spawn.ini"), options)
        })();
        match app {
            Ok(mut app) => {
                app.spawn_result_path = Some(result_path);
                Ok(app)
            }
            Err(error) => {

                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                if let Err(write) = write_spawn_result(
                    &result_path,
                    &ExternalLaunchReport::new(None, None, Some(&format!("{error:#}"))),
                ) {
                    log::error!("Could not write {}: {write:#}", result_path.display());
                }
                Err(error)
            }
        }
    }

    pub(crate) fn new_spawn_at(
        path: &std::path::Path,
        options: RetailStartupOptions,
    ) -> Result<Self> {
        let request = SpawnRequest::read(path)?;
        let mut app = Self::new(options);
        app.spawn_request = Some(request);
        Ok(app)
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn set_spawn_request(&mut self, request: SpawnRequest) {
        self.spawn_request = Some(request);
    }

    pub(super) fn start_spawn_session(state: &mut AppState, request: SpawnRequest) -> Result<()> {
        ensure!(
            state.frontend.main_menu_shell_error.is_none(),
            "retail assets are unavailable: {}",
            state
                .frontend
                .main_menu_shell_error
                .as_deref()
                .unwrap_or_default()
        );
        let request = request.admit_loaded_modes(&state.frontend.skirmish_modes)?;
        request.check_country_limits(state.process_assets.reads_ares_way())?;
        if let Some(reason) = state.frontend.mods.refusal() {
            anyhow::bail!("{reason}");
        }
        Self::check_spawn_expectations(&state.platform, &state.process_assets, &request)?;
        state.frontend.external_launch = true;
        state.frontend.external_progress = ExternalLaunchProgress::default();
        state.persistence.options_profile.game_speed = request.game_speed;
        Self::destroy_current_shell_dialog(&mut state.frontend);
        state.frontend.shell_first_paint_slide = None;
        let mut clock = SpawnSeedClock { seed: request.seed };
        match request.game {
            SpawnGame::Skirmish(session) => {
                crate::app::frontend::skirmish_session::prepare_external_skirmish_countries(
                    &mut state.process_assets,
                    &session,
                );
                log::info!(
                    "CnCNet offline skirmish: scenario={:?}, players={}, seed={:?}",
                    session.selected_map_file,
                    1 + session.opponents.len(),
                    request.seed
                );
                Self::start_skirmish_session(state, *session, &mut clock)?;
            }
            SpawnGame::Campaign(campaign) => {
                state.process_assets.refresh_empty_campaigns_if_available();
                let catalog = state
                    .process_assets
                    .campaigns()
                    .context("retail campaign catalog unavailable")?;
                let side = campaign.side;
                let campaign_id = campaign.campaign_id;
                let startup = campaign.prepare_startup(catalog, request.game_speed, &mut clock)?;
                state.persistence.options_profile.difficulty = startup.difficulty();
                state.frontend.shell_route = crate::app::shell_route::ShellRoute::MainMenu;
                log::info!(
                    "CnCNet campaign: scenario={}, side={}, difficulty={}, client_campaign_id={}",
                    startup.scenario(),
                    side,
                    startup.difficulty(),
                    campaign_id
                );
                Self::start_campaign_scenario(
                    state,
                    crate::app::loading::pump::LoadingRequest::campaign(startup),
                );
            }
        }
        Ok(())
    }

    fn check_spawn_expectations(
        platform: &crate::app::PlatformState,
        process_assets: &crate::app::process_assets::ProcessAssets,
        request: &SpawnRequest,
    ) -> Result<()> {
        let session = match &request.game {
            SpawnGame::Skirmish(session) => Some(&**session),
            SpawnGame::Campaign(_) => None,
        };
        let map = session.and_then(|session| session.selected_map_file.as_deref());
        let checked = request.expected.mismatch(
            &crate::app::shell_network_setup::agreement::version(),
            || {
                let session = session.context("launch has no game mode")?;
                process_assets
                    .multiplayer_rules_digest(&session.mode.override_file)
                    .map_err(anyhow::Error::msg)
            },
            || {
                let map = map.context("launch has no map")?;
                let root = &platform
                    .game_config
                    .as_ref()
                    .context("no asset directory")?
                    .paths
                    .ra2_dir;
                let assets = process_assets
                    .manager()
                    .context("retail assets are unavailable")?;
                Ok(
                    crate::app::spawn_probe::spawn_map_identity(root, map, assets)?
                        .map
                        .source_sha256,
                )
            },
        );
        checked.map_err(|mut error| {
            if let (Some(mismatch), Some(session)) = (
                error.downcast_mut::<crate::app::frontend::cncnet_spawn::RulesMismatch>(),
                session,
            ) {
                match process_assets.multiplayer_rules_parts(&[session.mode.override_file.as_str()])
                {
                    Ok(mut parts) => {
                        mismatch.parts = parts.pop();
                        if let Some(parts) = &mismatch.parts {
                            log::info!("Rules parts: {}", parts.json());
                        }
                    }
                    Err(parts_error) => log::warn!("No rules parts: {parts_error}"),
                }
            }
            error
        })
    }

    pub(super) fn poll_external_launch_progress(
        frontend: &mut crate::app::frontend::state::FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
    ) {
        if !frontend.external_launch
            || frontend.screen != crate::ui::game_screen::GameScreen::InGame
        {
            return;
        }
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let frame = runtime.simulation.session().binary_frame();
        let progress = &mut frontend.external_progress;
        let now = Instant::now();
        if progress.match_started.is_none() {
            log::info!("External launch: match on screen at frame {frame}");
            progress.match_started = Some(now);
            progress.frame_cost = crate::app::spawn_frame_cost::FrameCost::requested();
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            crate::web::status("spawn:match_started");
        }
        progress.match_last = Some(now);

        if frame / 900 > progress.frames / 900 {
            log::info!("External launch: frame {frame}");
        }
        progress.frames = progress.frames.max(frame);
        if let Some(cost) = &mut progress.frame_cost {
            cost.observe_frame(frame);
        }
    }

    pub(crate) fn external_launch_report(
        frontend: Option<&crate::app::frontend::state::FrontendState>,
        failure: Option<&str>,
        rules_mismatch: Option<&crate::app::rules_parts::RulesParts>,
    ) -> ExternalLaunchReport {
        let failure = failure
            .or_else(|| frontend.and_then(|frontend| frontend.external_launch_error.as_deref()));
        let mut report = ExternalLaunchReport::new(
            frontend.and_then(Self::match_result),
            frontend.map(|frontend| &frontend.external_progress),
            failure,
        );
        if let Some(parts) = rules_mismatch
            .or_else(|| frontend.and_then(|frontend| frontend.external_rules_mismatch.as_ref()))
        {
            report.rules_mismatch(parts.clone());
        }
        report
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn finish_spawn_launch(&self) -> Option<i32> {
        let path = self.spawn_result_path.as_deref()?;
        let report = Self::external_launch_report(
            self.state.as_ref().map(|state| &state.frontend),
            self.startup_failure.as_deref(),
            self.spawn_rules_mismatch.as_ref(),
        );
        log::info!("External launch result: {}", report.json());
        if let Err(error) = write_spawn_result(path, &report) {
            log::error!("Could not write {}: {error:#}", path.display());
        }
        Some(report.exit_code)
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(super) fn finish_browser_external_launch(state: &mut AppState, failure: Option<&str>) {
        if state.frontend.browser_exit_pending {
            return;
        }
        if let Some(error) = failure {
            state
                .frontend
                .external_launch_error
                .get_or_insert_with(|| error.to_owned());
        }
        Self::browser_match_ended(
            &state.frontend,
            &state.match_state,
            ExternalMatchResult::Quit,
        );
        crate::web::request_exit(state.frontend.external_launch_error.as_deref());
        Self::destroy_current_shell_dialog(&mut state.frontend);
        state.frontend.browser_exit_pending = true;
    }

    pub(super) fn poll_spawn_actions(state: &mut AppState) {
        if !state.frontend.external_launch {
            return;
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            use std::sync::OnceLock;
            static LEAVE_AT_FRAME: OnceLock<Option<u32>> = OnceLock::new();
            let leave_at = *LEAVE_AT_FRAME.get_or_init(|| {
                std::env::var("JIMAO_SPAWN_LEAVE_AT_FRAME")
                    .ok()
                    .and_then(|value| value.trim().parse().ok())
            });
            let on_score = matches!(
                state.frontend.screen,
                crate::ui::game_screen::GameScreen::MissionResult { .. }
            );
            let progress = &mut state.frontend.external_progress;
            if let Some(action) = leave_at.and_then(|leave_at| {
                leave_at_frame_due(
                    leave_at,
                    progress.frames,
                    on_score,
                    &mut progress.actions_fired,
                )
            }) {
                log::info!(
                    "Spawn test switch: requesting {action:?} at frame {}",
                    progress.frames
                );
                progress.pending_actions.push(action);
            }
        }
        if state.frontend.external_progress.mode == ExternalLaunchMode::Single {
            Self::apply_pending_spawn_action(state);
            return;
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            use std::sync::OnceLock;
            static TIMERS: OnceLock<SpawnActionTimers> = OnceLock::new();
            let timers = TIMERS.get_or_init(|| {
                SpawnActionTimers::from_values(
                    std::env::var("JIMAO_SPAWN_LEAVE_AFTER_SECONDS")
                        .ok()
                        .as_deref(),
                    std::env::var("JIMAO_SPAWN_RESIGN_AFTER_SECONDS")
                        .ok()
                        .as_deref(),
                )
            });
            let progress = &mut state.frontend.external_progress;
            if let Some(started) = progress.match_started {
                let elapsed = started.elapsed();
                for action in timers.due(elapsed, &mut progress.actions_fired) {
                    log::info!(
                        "Spawn test switch: requesting {action:?} after {elapsed:?} in the match"
                    );
                    progress.pending_actions.push(action);
                }
            }
        }
        Self::apply_pending_spawn_action(state);
    }

    fn apply_pending_spawn_action(state: &mut AppState) {
        let Some(&action) = state.frontend.external_progress.pending_actions.first() else {
            return;
        };
        if Self::apply_spawn_action(state, action) {
            state.frontend.external_progress.pending_actions.remove(0);
        }
    }

    fn apply_spawn_action(state: &mut AppState, action: SpawnAction) -> bool {
        use crate::ui::game_screen::GameScreen;
        use crate::ui::shell::abort::{AbortButton, AbortSecondary};
        match &state.frontend.screen {
            GameScreen::InGame => {
                if !state.match_state.sim_runtime.is_installed()
                    || state.match_state.scenario_exit.is_some()
                    || state.match_state.scenario_outcome.is_some()
                    || Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                    || crate::app::match_runtime::network_failure::pending(
                        &state.frontend.screen,
                        &state.match_state,
                    )
                {
                    return false;
                }

                Self::enter_in_game_menu_state(
                    &mut state.platform,
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &mut state.persistence,
                    crate::ui::pause_menu::InGameMenuState::AbortConfirm,
                );
                let secondary = state.match_state.match_presentation.abort_secondary;
                match action {
                    SpawnAction::Leave => {
                        log::info!(
                            "Spawn action: pressing Leave (abort box secondary {secondary:?})"
                        );
                        crate::app::input::abort::activate(
                            &mut state.platform,
                            &state.renderer,
                            &state.diag,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &mut state.audio,
                            &mut state.persistence,
                            AbortButton::Leave,
                        );
                    }
                    SpawnAction::Resign if secondary == AbortSecondary::Observe => {
                        log::info!("Spawn action: resigning through the abort box's Observe");
                        crate::app::input::abort::activate(
                            &mut state.platform,
                            &state.renderer,
                            &state.diag,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &mut state.audio,
                            &mut state.persistence,
                            AbortButton::Secondary,
                        );
                    }
                    SpawnAction::Resign => {
                        log::warn!(
                            "Spawn action: resign unavailable (abort box secondary {secondary:?}); nothing pressed"
                        );
                        Self::enter_in_game_menu_state(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &mut state.audio,
                            &mut state.persistence,
                            crate::ui::pause_menu::InGameMenuState::Closed,
                        );
                    }
                }
                true
            }
            GameScreen::MissionResult { .. } => {
                if action == SpawnAction::Leave {
                    log::info!("Spawn action: pressing Continue on the score screen");
                    if Self::score_shell_active(&state.frontend) {
                        Self::leave_shell_dialog(
                            state,
                            crate::app::frontend::shell_transition::ShellSlideKind::Score,
                            App::leave_mission_result_screen,
                        );
                    } else {
                        Self::leave_mission_result_screen(state);
                    }
                } else {
                    log::warn!("Spawn action: the match already ended; resign ignored");
                }
                true
            }

            GameScreen::Loading => false,
            GameScreen::MainMenu => state.frontend.external_progress.match_started.is_some(),
        }
    }

    pub fn spawn_hidden_window_requested() -> bool {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {

            static REQUESTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *REQUESTED.get_or_init(|| {
                std::env::var_os("JIMAO_SPAWN_HIDDEN_WINDOW").is_some_and(|value| value == "1")
            })
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            false
        }
    }

    pub(super) fn invisible_spawn_window(
        platform: &crate::app::PlatformState,
        frontend: &crate::app::frontend::state::FrontendState,
    ) -> bool {
        frontend.external_launch
            && Self::spawn_hidden_window_requested()
            && platform.window.is_visible() == Some(false)
    }

    pub(crate) fn match_result(
        frontend: &crate::app::frontend::state::FrontendState,
    ) -> Option<ExternalMatchResult> {
        frontend.match_result
    }

    pub(crate) fn match_result_at(
        frontend: &crate::app::frontend::state::FrontendState,
    ) -> Option<Instant> {
        frontend.match_result_at
    }

    pub(crate) fn clear_match_result(frontend: &mut crate::app::frontend::state::FrontendState) {
        frontend.match_result = None;
        frontend.match_result_at = None;
    }

    pub(crate) fn record_match_result(
        frontend: &mut crate::app::frontend::state::FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
        result: ExternalMatchResult,
    ) {
        use crate::app::match_runtime::session::SessionMode;

        if (!frontend.external_launch && match_state.session_mode() != SessionMode::Jol)
            || frontend.match_result.is_some()
            || crate::app::match_runtime::watching::active(match_state)
        {
            return;
        }
        let sim = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.simulation);
        let Some(result) = running_match_result(result, sim) else {
            return;
        };
        frontend.match_result = Some(result);
        frontend.match_result_at = Some(Instant::now());
    }

    pub(crate) fn fail_external_launch(state: &mut AppState, error: &str) {
        log::error!("External launch failed: {error}");
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        crate::web::status(&format!("CnCNet launch failed: {error}"));
        state
            .frontend
            .external_launch_error
            .get_or_insert_with(|| format!("CnCNet launch failed: {error}"));
        Self::resume_shell_after_match(state);
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::app::frontend::cncnet_spawn::{SpawnGame, SpawnRequest};

    #[test]
    fn a_slow_plan_goes_linearly_between_its_points_and_holds_after() {
        use std::time::Duration;
        let plan = SpawnSlowPc::parse("120:10:2:6, 0:0:0,180:4:0").unwrap();
        let at = |second| SpawnSlowPc::at(&plan, second);
        assert_eq!(at(0.0), SpawnSlowPc::default());
        assert_eq!(at(60.0).draw, Duration::from_millis(5));
        assert_eq!(at(60.0).tick, Duration::from_millis(1));
        assert_eq!(at(60.0).unreported, Duration::from_millis(3));
        assert_eq!(at(150.0).draw, Duration::from_millis(7));
        assert_eq!(at(1000.0).draw, Duration::from_millis(4));
        assert_eq!(at(1000.0).tick, Duration::ZERO);
        let steady = SpawnSlowPc::parse("0:8:1").unwrap();
        assert_eq!(
            SpawnSlowPc::at(&steady, 999.0).draw,
            Duration::from_millis(8)
        );
        assert_eq!(SpawnSlowPc::at(&[], 5.0), SpawnSlowPc::default());
        assert!(SpawnSlowPc::parse("0:8").is_none());
        assert!(SpawnSlowPc::parse("0:8:1:2:3").is_none());
        assert!(SpawnSlowPc::parse("x:1:2").is_none());
    }

    #[test]
    fn spawn_action_switches_are_off_by_default_and_fire_once() {
        use std::time::Duration;
        let off = SpawnActionTimers::from_values(None, None);
        let mut fired = SpawnActionsFired::default();
        assert_eq!(off, SpawnActionTimers::default());
        assert!(off.due(Duration::from_secs(10_000), &mut fired).is_empty());
        assert_eq!(
            SpawnActionTimers::from_values(Some("x"), Some("-1")),
            SpawnActionTimers::default()
        );
        let timers = SpawnActionTimers::from_values(Some(" 90 "), Some("30"));
        assert!(timers.due(Duration::from_secs(29), &mut fired).is_empty());
        assert_eq!(
            timers.due(Duration::from_secs(30), &mut fired),
            [SpawnAction::Resign]
        );
        assert!(timers.due(Duration::from_secs(31), &mut fired).is_empty());
        assert_eq!(
            timers.due(Duration::from_secs(95), &mut fired),
            [SpawnAction::Leave]
        );
        assert!(timers.due(Duration::from_secs(200), &mut fired).is_empty());
        let mut fresh = SpawnActionsFired::default();
        assert_eq!(
            timers.due(Duration::from_secs(100), &mut fresh),
            [SpawnAction::Resign, SpawnAction::Leave]
        );
    }

    #[test]
    fn leave_at_frame_leaves_the_match_once_then_the_score_page_once() {
        let mut fired = SpawnActionsFired::default();
        assert_eq!(leave_at_frame_due(900, 899, false, &mut fired), None);
        assert_eq!(
            leave_at_frame_due(900, 900, false, &mut fired),
            Some(SpawnAction::Leave)
        );

        assert_eq!(leave_at_frame_due(900, 905, false, &mut fired), None);
        assert_eq!(
            leave_at_frame_due(900, 905, true, &mut fired),
            Some(SpawnAction::Leave)
        );
        assert_eq!(leave_at_frame_due(900, 905, true, &mut fired), None);

        let mut early = SpawnActionsFired::default();
        assert_eq!(leave_at_frame_due(900, 10, true, &mut early), None);
    }

    #[test]
    fn exit_codes_are_distinct_and_keep_zero_for_quit() {
        use ExternalMatchResult::*;
        let codes: Vec<_> = [Quit, Won, Lost, Draw, Disconnected]
            .into_iter()
            .map(ExternalMatchResult::exit_code)
            .collect();
        assert_eq!(codes, [0, 10, 11, 12, 13]);
        assert!(!codes.contains(&FAILED_LAUNCH_EXIT_CODE));
    }

    #[test]
    fn report_takes_the_decided_result_or_quit_and_failure_wins() {
        let progress = ExternalLaunchProgress {
            mode: ExternalLaunchMode::Relay,
            match_id: Some("m".into()),
            source_index: Some(1),
            match_started: Some(Instant::now()),
            match_last: None,
            frames: 781,
            opponents_left: true,
            ..Default::default()
        };
        let won = ExternalLaunchReport::new(Some(ExternalMatchResult::Won), Some(&progress), None);
        assert_eq!((won.result, won.exit_code), ("won", 10));
        let value: serde_json::Value = serde_json::from_str(&won.json()).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"result":"won","exit_code":10,"mode":"relay","match_id":"m",
                "source_index":1,"frames":781,"duration_seconds":0.0,"opponents_left":true,
                "reason":null,"network_quality":null})
        );
        let quit = ExternalLaunchReport::new(None, None, None);
        assert_eq!(
            (quit.result, quit.exit_code, quit.mode),
            ("quit", 0, ExternalLaunchMode::Single)
        );
        let failed = ExternalLaunchReport::new(
            Some(ExternalMatchResult::Lost),
            Some(&progress),
            Some("boom"),
        );
        assert_eq!((failed.result, failed.exit_code), ("failed", 1));
        assert_eq!(failed.reason.as_deref(), Some("boom"));

        let watched = ExternalLaunchProgress {
            source_index: None,
            watch: true,
            ..progress
        };
        let value: serde_json::Value =
            serde_json::from_str(&ExternalLaunchReport::new(None, Some(&watched), None).json())
                .unwrap();
        assert_eq!(
            (&value["result"], &value["source_index"], &value["watch"]),
            (
                &serde_json::json!("quit"),
                &serde_json::Value::Null,
                &serde_json::json!(true)
            )
        );
    }

    #[test]
    fn only_the_running_match_decides_a_leaving_players_result() {

        let mut sim = crate::sim::world::Simulation::new();
        let local = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                local, 0, None, true, 0, 10,
            ))
            .set_is_defeated_for_test(true);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        let quit = |sim: Option<&crate::sim::world::Simulation>| {
            running_match_result(ExternalMatchResult::Quit, sim)
        };
        assert_eq!(quit(None), None);
        assert_eq!(quit(Some(&sim)), None);

        sim.publish_scenario_started();
        assert_eq!(quit(Some(&sim)), Some(ExternalMatchResult::Lost));
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn result_file_is_replaced_whole() {
        let dir = crate::map::source::test_support::TestDirectory::new("spawn-result");
        let path = dir.path().join(SPAWN_RESULT_FILE);
        std::fs::write(&path, "old").unwrap();
        let report = ExternalLaunchReport::new(Some(ExternalMatchResult::Lost), None, None);
        write_spawn_result(&path, &report).unwrap();
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["result"], "lost");
        assert_eq!(written["exit_code"], 11);

        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from(SPAWN_RESULT_FILE)]);
    }

    fn network(human_count: usize, has_ai: bool) -> crate::skirmish_launch::SkirmishLaunchSession {
        use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

        let opponents = [(LaunchCountry::from_country_index(2), AiDifficulty::Hard)];
        let mut launch = jimao_core::headless_scenario::battle_session(
            "TEST.MAP",
            if has_ai { &opponents } else { &[] },
        );
        for source in 1..human_count {
            let mut human = launch.humans[0].clone();
            human.name = format!("P{source}");
            human.raw_slot_index = Some(source as u8);
            human.slot.color_index = source as u8;
            launch.humans.push(human);
        }
        if let Some(ai) = launch.opponents.first_mut() {
            ai.raw_slot_index = human_count as u8;
        }
        launch
    }


}
