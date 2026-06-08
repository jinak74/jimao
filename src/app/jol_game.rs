use anyhow::{Context, Result};
use jimao_jol_protocol::{CtrlOut, EndReason, Fault, Frame, GameIn, GameOut, Start, StartFailure};

use crate::map::source::LoadedMapSource;
use crate::net::jol_frames::{FrameApplier, encode_order};
use crate::net::jol_scenario::{content_for, launch_owners, require_content};
use crate::sim::command::CommandEnvelope;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::{FrameEffects, SimFrameOutput};
use crate::skirmish_launch::SkirmishLaunchSession;
use crate::util::time::{Duration, Instant};

pub(crate) const INPUT_NOTICE_MS: u64 = 3_000;

fn next_frame_start(started: Instant, finished: Instant, interval: Duration) -> Instant {
    let due = started + interval;
    // 프레임 처리가 한 주기를 다 쓰면 완료 후부터 다시 한 주기를 기다린다.
    if finished < due {
        due
    } else {
        finished + interval
    }
}

pub(crate) fn start_failure_key(reason: StartFailure) -> &'static str {
    match reason {
        StartFailure::ContentMismatch => "JIM:JolStartContentMismatch",
        StartFailure::Unavailable => "JIM:JolStartUnavailable",
        StartFailure::Timeout => "JIM:JolStartTimeout",
        StartFailure::RoomChanged => "JIM:JolStartRoomChanged",
    }
}

#[derive(Clone, Copy)]
pub(crate) enum InputRejection {
    Invalid,
    Limit,
}

impl InputRejection {
    pub(crate) fn from_control(message: CtrlOut) -> Option<Self> {
        match message {
            CtrlOut::Error {
                reason: Fault::Input,
            } => Some(Self::Invalid),
            CtrlOut::Error {
                reason: Fault::InputLimit,
            } => Some(Self::Limit),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Invalid => "JIM:JolInputRejected",
            Self::Limit => "JIM:JolInputLimit",
        }
    }
}

pub(crate) trait GameIo {
    fn send(&self, message: GameIn) -> Result<()>;
    fn receive(&mut self) -> Result<Option<GameOut>>;
    fn take_input_rejection(&mut self) -> Option<InputRejection>;
    fn take_start_failure(&mut self) -> Option<StartFailure> {
        None
    }
}

pub(crate) struct Match {
    connection: Box<dyn GameIo>,
    start: Start,
    launch: SkirmishLaunchSession,
    frames: Option<FrameApplier>,
    serial: u32,
    next_frame: Option<Instant>,
    waiting_since: Option<Instant>,
    last_input_notice_ms: Option<u64>,
    finished: bool,
    end: Option<EndReason>,
}

impl Match {
    pub(crate) fn new(
        connection: Box<dyn GameIo>,
        start: Start,
        launch: SkirmishLaunchSession,
    ) -> Self {
        Self {
            connection,
            start,
            launch,
            frames: None,
            serial: 0,
            next_frame: None,
            waiting_since: None,
            last_input_notice_ms: None,
            finished: false,
            end: None,
        }
    }

    pub(crate) fn replay_start(&self) -> (&SkirmishLaunchSession, u32) {
        (&self.launch, u32::from(self.start.settings.tick_ms))
    }

    pub(crate) fn poll_frame(
        &mut self,
        runtime: &mut SimRuntime,
        source: &LoadedMapSource,
        now: Instant,
    ) -> Result<Option<Frame>> {
        if self.end.is_some() {
            return Ok(None);
        }
        if self.frames.is_none() {
            let content = content_for(source, &runtime.resources.rules)?;
            require_content(&self.start.settings.content, &content)?;
            let frames = FrameApplier::new(launch_owners(
                &self.start,
                &self.launch,
                &runtime.simulation,
            )?)?;
            self.connection.send(GameIn::Loaded { content })?;
            self.frames = Some(frames);
            runtime.simulation.enable_jol_local_orders();
        }

        if runtime.simulation.jol_exit_requested() {
            self.leave()?;
            return Ok(None);
        }
        if self.finished {
            while let Some(message) = self.connection.receive()? {
                match message {
                    GameOut::End { reason } => {
                        self.end = Some(reason);
                        break;
                    }
                    GameOut::Frame { .. } => {}
                    GameOut::Start { .. } => anyhow::bail!("duplicate JOL start"),
                }
            }
            return Ok(None);
        }
        // 첫 확정 프레임을 적용하기 전에는 대기열을 그대로 유지한다.
        if self.has_started() {
            let orders = runtime.simulation.take_jol_local_orders();
            if !orders.is_empty() {
                let commands = orders
                    .iter()
                    .map(encode_order)
                    .collect::<Result<Vec<_>, _>>()?;
                self.serial = self
                    .serial
                    .checked_add(1)
                    .context("JOL input sequence exhausted")?;
                self.connection.send(GameIn::Input {
                    serial: self.serial,
                    commands,
                })?;
            }
        }
        if self.next_frame.is_some_and(|next| now < next) {
            return Ok(None);
        }
        match self.connection.receive()? {
            Some(GameOut::Frame { frame }) => {
                self.waiting_since = None;
                Ok(Some(frame))
            }
            Some(GameOut::End { reason }) => {
                self.end = Some(reason);
                Ok(None)
            }
            Some(GameOut::Start { .. }) => anyhow::bail!("duplicate JOL start"),
            None => {
                self.waiting_since.get_or_insert(now);
                Ok(None)
            }
        }
    }

    pub(crate) fn advance(
        &mut self,
        runtime: &mut SimRuntime,
        frame: Frame,
        local: &[CommandEnvelope],
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput> {
        let applied = frame.tick;
        let tick_ms = u32::from(self.start.settings.tick_ms);
        let frames = self.frames.as_mut().context("JOL game is not loaded")?;
        let started = Instant::now();
        let mut advance = frames.advance_with_local(runtime, frame, local, tick_ms, effects)?;
        if log::log_enabled!(target: "jimao::jol_frame_trace", log::Level::Debug) {
            log::debug!(
                target: "jimao::jol_frame_trace",
                "tick={applied} world={:016x} owners={:?}",
                runtime.simulation.state_hash(),
                runtime.simulation.state_hash_owners(),
            );
        }
        self.finished = frames.match_finished(&runtime.simulation);
        let digest = (self.finished || applied % 32 == 0).then(|| runtime.simulation.state_hash());
        if self.finished {
            self.connection.send(GameIn::Finished {
                applied,
                digest: digest.expect("finished JOL frame has a state digest"),
            })?;
        } else if self.start.settings.max_lead < 4
            || applied == 1
            || applied.is_multiple_of(2)
            || digest.is_some()
        {
            // 충분한 프레임 여유가 있는 방은 연속 적용 위치를 두 프레임마다 알린다.
            self.connection.send(GameIn::Progress { applied, digest })?;
        }
        advance.tick.state_hash = digest.or(advance.tick.state_hash);
        self.next_frame = Some(next_frame_start(
            started,
            Instant::now(),
            Duration::from_millis(u64::from(tick_ms)),
        ));
        Ok(advance)
    }

    pub(crate) fn take_input_notice(&mut self, now_ms: u64) -> Option<&'static str> {
        let rejection = self.connection.take_input_rejection()?;
        if self
            .last_input_notice_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < INPUT_NOTICE_MS)
        {
            return None;
        }
        self.last_input_notice_ms = Some(now_ms);
        Some(rejection.label())
    }

    pub(crate) fn end_reason(&self) -> Option<EndReason> {
        self.end
    }

    pub(crate) fn has_started(&self) -> bool {
        self.next_frame.is_some()
    }

    pub(crate) fn take_start_failure(&mut self) -> Option<StartFailure> {
        self.connection.take_start_failure()
    }

    pub(crate) fn poll_loading(&mut self) -> Result<Option<EndReason>> {
        if self.end.is_none() {
            match self.connection.receive()? {
                None => {}
                Some(GameOut::End { reason }) => self.end = Some(reason),
                Some(_) => anyhow::bail!("JOL sent a game frame before local loading finished"),
            }
        }
        Ok(self.end)
    }

    pub(crate) fn report_load_failed(&mut self) -> Result<()> {
        if self.frames.is_none() && self.end.is_none() {
            self.end = Some(EndReason::StartAborted);
            self.connection.send(GameIn::LoadFailed)?;
        }
        Ok(())
    }

    pub(crate) fn waiting(&self) -> bool {
        self.end.is_none()
            && !self.finished
            && self
                .waiting_since
                .is_some_and(|start| start.elapsed() >= Duration::from_millis(250))
    }

    pub(crate) fn leave(&mut self) -> Result<()> {
        if self.end.is_none() {
            self.connection.send(GameIn::Leave)?;
            self.end = Some(EndReason::Left);
        }
        Ok(())
    }
}

#[cfg(all(test, tests_app))]
mod pacing_tests {
    use super::*;

    #[test]
    fn processing_within_one_interval_keeps_frame_starts_one_interval_apart() {
        let started = Instant::now();
        let interval = Duration::from_millis(66);
        let finished = started + Duration::from_millis(12);
        assert_eq!(
            next_frame_start(started, finished, interval),
            started + interval,
        );
    }

    #[test]
    fn a_slow_frame_or_a_late_start_does_not_create_catch_up() {
        let started = Instant::now();
        let interval = Duration::from_millis(66);
        let finished = started + Duration::from_millis(97);
        assert_eq!(
            next_frame_start(started, started + interval, interval),
            started + interval + interval,
        );
        assert_eq!(
            next_frame_start(started, finished, interval),
            finished + interval,
        );

        let late_start = finished + Duration::from_millis(200);
        let late_finish = late_start + Duration::from_millis(8);
        assert_eq!(
            next_frame_start(late_start, late_finish, interval),
            late_start + interval,
        );
    }
}

pub(crate) fn abort_start(state: &mut super::AppState, reason: StartFailure, report_local: bool) {
    if report_local
        && let Some(game) = state.match_state.jol_match.as_mut()
        && let Err(error) = game.report_load_failed()
    {
        log::warn!("JOL load failure could not be reported: {error:#}");
    }
    let text = crate::i18n::tr(start_failure_key(reason));
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let returning = super::jol_gui::keep_after_start_abort(&mut state.frontend, text.clone());
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let returning = false;
    super::App::return_to_main_menu(state);
    if !returning {
        super::App::open_shell_notice(
            &state.platform.window,
            &state.renderer,
            &mut state.frontend,
            &state.process_assets,
            &state.persistence.options_profile,
            text,
        );
    }
}
