use std::cell::Cell;
use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::task::Poll;

use anyhow::{Context, Result, ensure};
use jimao_jol_protocol::{
    CtrlIn, CtrlOut, EndReason, Fault, GameIn, GameOut, MatchId, PlayerId, RoomId, RoomPhase,
    RoomState, Settings, Start, StartFailure, VERSION,
};
use js_sys::{Array, Function, Promise, Reflect};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{AbortController, AbortSignal};

use super::frontend::state::ShellMessageBoxPurpose;
use super::jol_game::{GameIo, InputRejection, Match, start_failure_key};

const QUEUE_CAPACITY: usize = 34;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchOptions {
    url: String,
    room: String,
    name: String,
    cert: Option<String>,
}

#[derive(Default)]
pub(crate) struct DirectLaunch {
    checked: bool,
    connecting: Option<Connecting>,
}

struct Connecting {
    result: Receiver<Result<Joined>>,
    cancel: Option<AbortController>,
}

impl Drop for Connecting {
    fn drop(&mut self) {
        if let Some(controller) = &self.cancel {
            controller.abort();
        }
    }
}

struct Joined {
    start: Start,
    player: PlayerId,
    game: WebGameIo,
}

struct WebGameIo {
    session: JsValue,
    stream: JsValue,
    frames: Receiver<Result<GameOut>>,
    errors: SyncSender<Result<GameOut>>,
    writing: Rc<Cell<usize>>,
    input_rejection: Rc<Cell<Option<InputRejection>>>,
    start_aborted: Rc<Cell<Option<StartFailure>>>,
    reporting_load_failure: Cell<bool>,
}

impl GameIo for WebGameIo {
    fn send(&self, message: GameIn) -> Result<()> {
        let pending = self.writing.get();
        ensure!(pending < QUEUE_CAPACITY, "JOL browser send queue is full");
        let write = invoke(&self.stream, "send", &[encoded(&message)?])?;
        if matches!(message, GameIn::LoadFailed) {
            invoke(&self.session, "closeAfterLoadFailure", &[write.clone()])?;
            self.reporting_load_failure.set(true);
        }
        self.writing.set(pending + 1);
        let writing = Rc::clone(&self.writing);
        let errors = self.errors.clone();
        spawn_local(async move {
            let result = wait(write).await;
            writing.set(writing.get() - 1);
            if let Err(error) = result {
                let _ = errors.try_send(Err(error));
            }
        });
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<GameOut>> {
        if self.start_aborted.get().is_some() {
            return Ok(Some(GameOut::End {
                reason: EndReason::StartAborted,
            }));
        }
        match self.frames.try_recv() {
            Ok(result) => result.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => anyhow::bail!("JOL web game stream ended"),
        }
    }

    fn take_input_rejection(&mut self) -> Option<InputRejection> {
        self.input_rejection.take()
    }

    fn take_start_failure(&mut self) -> Option<StartFailure> {
        self.start_aborted.take()
    }
}

impl Drop for WebGameIo {
    fn drop(&mut self) {
        if !self.reporting_load_failure.get() {
            let _ = invoke(&self.session, "close", &[]);
        }
    }
}

fn js_error(error: JsValue) -> anyhow::Error {
    let description = error.as_string().or_else(|| {
        Reflect::get(&error, &JsValue::from_str("message"))
            .ok()?
            .as_string()
    });
    anyhow::anyhow!(
        "{}",
        description
            .as_deref()
            .unwrap_or("JOL browser transport error")
    )
}

fn invoke(target: &JsValue, name: &str, parameters: &[JsValue]) -> Result<JsValue> {
    let function: Function = Reflect::get(target, &JsValue::from_str(name))
        .map_err(js_error)?
        .dyn_into()
        .map_err(|_| anyhow::anyhow!("missing JOL browser method {name}"))?;
    let args = Array::new();
    for parameter in parameters {
        args.push(parameter);
    }
    function.apply(target, &args).map_err(js_error)
}

fn future(value: JsValue) -> Result<JsFuture> {
    let promise = value
        .dyn_into::<Promise>()
        .map_err(|_| anyhow::anyhow!("invalid JOL browser response"))?;
    Ok(JsFuture::from(promise))
}

async fn wait(value: JsValue) -> Result<JsValue> {
    future(value)?.await.map_err(js_error)
}

fn encoded<T: Serialize>(message: &T) -> Result<JsValue> {
    Ok(JsValue::from_str(&serde_json::to_string(message)?))
}

async fn send<T: Serialize>(target: &JsValue, method: &str, message: &T) -> Result<()> {
    wait(invoke(target, method, &[encoded(message)?])?).await?;
    Ok(())
}

async fn read<T: DeserializeOwned>(target: &JsValue, method: &str) -> Result<T> {
    decode(wait(invoke(target, method, &[])?).await?)
}

fn decode<T: DeserializeOwned>(message: JsValue) -> Result<T> {
    Ok(serde_json::from_str(
        &message.as_string().context("JOL web stream closed")?,
    )?)
}

type ControlRead = Pin<Box<JsFuture>>;

fn next_control(session: &JsValue) -> Result<ControlRead> {
    Ok(Box::pin(future(invoke(session, "readControl", &[])?)?))
}

struct Preparation {
    room: RoomState,
    attempt: MatchId,
    matches_content: bool,
}

impl Preparation {
    fn challenged(
        state: &RoomState,
        room: RoomId,
        revision: u64,
        settings: &Settings,
        player: PlayerId,
    ) -> bool {
        state.id == room
            && state.revision == revision
            && state.phase == RoomPhase::Preparing
            && state.settings == *settings
            && state.players.iter().any(|occupant| occupant.id == player)
    }

    fn same_setup(&self, state: &RoomState) -> bool {
        state.id == self.room.id
            && state.revision == self.room.revision
            && state.settings == self.room.settings
            && state.players == self.room.players
    }

    fn accepts(&self, start: &Start) -> bool {
        self.matches_content
            && start.id == self.attempt
            && start.settings == self.room.settings
            && start.players == self.room.players
    }

    fn aborted(&self, room: RoomId, attempt: MatchId) -> bool {
        room == self.room.id && attempt == self.attempt
    }

    fn invalidated_by(&self, state: &RoomState) -> bool {
        state.id == self.room.id
            && state.revision >= self.room.revision
            && (!self.same_setup(state) || state.phase == RoomPhase::Lobby)
    }
}

async fn join(options: LaunchOptions, retail: PathBuf, signal: AbortSignal) -> Result<Joined> {
    let global: JsValue = js_sys::global().into();
    let room = options.room.parse()?;
    let mut parameters = vec![JsValue::from_str(&options.url)];
    parameters.push(
        options
            .cert
            .as_deref()
            .map(JsValue::from_str)
            .unwrap_or(JsValue::NULL),
    );
    parameters.push(signal.into());
    let session = wait(invoke(&global, "jimaoJolConnect", &parameters)?).await?;
    let result = join_on(&session, room, options.name, &retail).await;
    if result.is_err() {
        let _ = invoke(&session, "close", &[]);
    }
    result
}

enum OpeningEvent {
    Control(std::result::Result<JsValue, JsValue>),
    Game(Result<(JsValue, GameOut)>),
}

async fn open_pending_game(
    session: &JsValue,
    preparation: &Preparation,
) -> Result<(JsValue, Start, ControlRead)> {
    let mut control = next_control(session)?;
    let mut opening = std::pin::pin!(async {
        let stream = wait(invoke(session, "acceptGame", &[])?).await?;
        let first = read::<GameOut>(&stream, "read").await?;
        Ok((stream, first))
    });
    let mut invalidated = false;
    loop {
        // 두 스트림 중 하나가 늦어도 이미 시작한 제어 읽기를 다시 요청하지 않는다.
        let event = poll_fn(|cx| {
            if let Poll::Ready(message) = control.as_mut().poll(cx) {
                return Poll::Ready(OpeningEvent::Control(message));
            }
            if !invalidated && let Poll::Ready(message) = opening.as_mut().poll(cx) {
                return Poll::Ready(OpeningEvent::Game(message));
            }
            Poll::Pending
        })
        .await;
        match event {
            OpeningEvent::Control(message) => {
                match decode::<CtrlOut>(message.map_err(js_error)?)? {
                    CtrlOut::StartAborted {
                        room,
                        attempt,
                        reason,
                    } if preparation.aborted(room, attempt) => {
                        return Err(reason.into());
                    }
                    CtrlOut::Room { room: state } if preparation.invalidated_by(&state) => {
                        // 방 갱신 뒤에 오는 같은 시도의 중단 통지를 기다린다.
                        invalidated = true;
                    }
                    CtrlOut::Left => return Err(Fault::NoSeat.into()),
                    CtrlOut::Error { reason } if reason != Fault::StaleRoom => {
                        return Err(reason.into());
                    }
                    _ => {}
                }
                control = next_control(session)?;
            }
            OpeningEvent::Game(message) => match message? {
                (stream, GameOut::Start { start }) if preparation.accepts(&start) => {
                    return Ok((stream, start, control));
                }
                (
                    _,
                    GameOut::End {
                        reason: EndReason::StartAborted,
                    },
                ) => {
                    return Err(StartFailure::Unavailable.into());
                }
                _ => return Err(StartFailure::RoomChanged.into()),
            },
        }
    }
}

async fn join_on(session: &JsValue, room: RoomId, name: String, retail: &Path) -> Result<Joined> {
    send(
        session,
        "sendControl",
        &CtrlIn::Hello {
            version: VERSION,
            name,
        },
    )
    .await?;
    let player = match read::<CtrlOut>(session, "readControl").await? {
        CtrlOut::Welcome { player } => player,
        CtrlOut::Error { reason } => return Err(reason.into()),
        _ => anyhow::bail!("JOL did not open the browser session"),
    };
    send(session, "sendControl", &CtrlIn::Join { room }).await?;
    let mut ready = None;
    let mut current_room: Option<RoomState> = None;
    let mut preparation: Option<Preparation> = None;
    let preparation = loop {
        match read::<CtrlOut>(session, "readControl").await? {
            CtrlOut::Room { room: state }
                if state.id == room
                    && current_room
                        .as_ref()
                        .is_none_or(|current| current.revision <= state.revision) =>
            {
                match state.phase {
                    RoomPhase::Loading => {
                        let pending = preparation.take().ok_or(StartFailure::RoomChanged)?;
                        ensure!(
                            pending.same_setup(&state) && pending.matches_content,
                            StartFailure::RoomChanged
                        );
                        break pending;
                    }
                    RoomPhase::Playing => return Err(StartFailure::RoomChanged.into()),
                    RoomPhase::Lobby | RoomPhase::Preparing => {}
                }
                if state.phase == RoomPhase::Lobby
                    && preparation.is_none()
                    && ready != Some(state.revision)
                {
                    ensure!(
                        state.players.iter().any(|occupant| occupant.id == player),
                        Fault::NoSeat
                    );
                    state.settings.validate()?;
                    let content = crate::net::jol_scenario::read_content(
                        retail,
                        &state.settings.map,
                        state.settings.seed,
                    )?;
                    crate::net::jol_scenario::require_content(&state.settings.content, &content)?;
                    send(
                        session,
                        "sendControl",
                        &CtrlIn::Ready {
                            revision: state.revision,
                            content,
                        },
                    )
                    .await?;
                    ready = Some(state.revision);
                }
                current_room = Some(state);
            }
            CtrlOut::PrepareStart {
                room,
                revision,
                attempt,
                settings,
            } if preparation.is_none() && attempt != 0 => {
                let Some(state) = current_room.as_ref().filter(|state| {
                    Preparation::challenged(state, room, revision, &settings, player)
                }) else {
                    continue;
                };
                // 준비에 사용한 해시를 재사용하지 않고 현재 마운트의 자료를 다시 확인한다.
                let content = match crate::net::jol_scenario::read_content(
                    retail,
                    &settings.map,
                    settings.seed,
                ) {
                    Ok(content) => Some(content),
                    Err(error) => {
                        log::warn!("Browser JOL content preparation failed: {error:#}");
                        None
                    }
                };
                let matches_content =
                    content.is_some_and(|content| settings.content.matches_gameplay(&content));
                preparation = Some(Preparation {
                    room: state.clone(),
                    attempt,
                    matches_content,
                });
                send(
                    session,
                    "sendControl",
                    &CtrlIn::StartPrepared {
                        room,
                        revision,
                        attempt,
                        content,
                    },
                )
                .await?;
            }
            CtrlOut::StartAborted {
                room,
                attempt,
                reason,
            } if preparation
                .as_ref()
                .is_some_and(|pending| pending.aborted(room, attempt)) =>
            {
                return Err(reason.into());
            }
            CtrlOut::Left => return Err(Fault::NoSeat.into()),
            CtrlOut::Error {
                reason: Fault::StaleRoom,
            } => {}
            CtrlOut::Error { reason } => return Err(reason.into()),
            _ => {}
        }
    };
    let (stream, start, pending_control) = open_pending_game(session, &preparation).await?;
    let (errors, frames) = mpsc::sync_channel(QUEUE_CAPACITY);
    let sender = errors.clone();
    let reader = stream.clone();
    spawn_local(async move {
        loop {
            let outcome = read::<GameOut>(&reader, "read").await;
            let ended = matches!(&outcome, Ok(GameOut::End { .. }) | Err(_));
            if sender.try_send(outcome).is_err() || ended {
                break;
            }
        }
    });
    let input_rejection = Rc::new(Cell::new(None));
    let start_aborted = Rc::new(Cell::new(None));
    let control = session.clone();
    let control_rejection = Rc::clone(&input_rejection);
    let control_aborted = Rc::clone(&start_aborted);
    spawn_local(async move {
        let mut pending = Some(pending_control);
        loop {
            let message = if let Some(reading) = pending.take() {
                reading.await.map_err(js_error).and_then(decode::<CtrlOut>)
            } else {
                read::<CtrlOut>(&control, "readControl").await
            };
            match message {
                Ok(CtrlOut::StartAborted {
                    room,
                    attempt,
                    reason,
                }) if preparation.aborted(room, attempt) => {
                    control_aborted.set(Some(reason));
                    break;
                }
                Ok(message) => {
                    if let Some(rejection) = InputRejection::from_control(message) {
                        control_rejection.set(Some(rejection));
                    }
                }
                Err(_) => break,
            }
        }
    });
    let game = WebGameIo {
        session: session.clone(),
        stream,
        frames,
        errors,
        writing: Rc::new(Cell::new(0)),
        input_rejection,
        start_aborted,
        reporting_load_failure: Cell::new(false),
    };
    Ok(Joined {
        start,
        player,
        game,
    })
}

pub(crate) fn poll_direct_launch(
    state: &mut super::AppState,
) -> Option<crate::util::time::Instant> {
    use crate::ui::game_screen::GameScreen;
    if state.frontend.screen != GameScreen::MainMenu {
        if state.match_state.direct_jol_web.connecting.take().is_some() && join_box_is_open(state) {
            super::App::close_shell_message_box_from_controller(&mut state.frontend);
        }
        if matches!(state.frontend.screen, GameScreen::MissionResult { .. }) {
            state.match_state.jol_match = None;
        }
        return None;
    }
    let mut direct = std::mem::take(&mut state.match_state.direct_jol_web);
    let result = direct.poll(state);
    state.match_state.direct_jol_web = direct;
    match result {
        Ok(true) => {
            Some(crate::util::time::Instant::now() + crate::util::time::Duration::from_millis(20))
        }
        Ok(false) => None,
        Err(error) => {
            log::error!("Browser JOL setup failed: {error:#}");
            let text = if let Some(reason) = error.downcast_ref::<StartFailure>() {
                crate::i18n::tr(start_failure_key(*reason))
            } else {
                crate::i18n::tr_fill("JIM:JolGuiError", &[("details", &error.to_string())])
            };
            notice(state, text);
            None
        }
    }
}

fn launch_options() -> Result<Option<LaunchOptions>> {
    let global: JsValue = js_sys::global().into();
    if Reflect::get(&global, &JsValue::from_str("jimaoJolLaunchOptions"))
        .map_err(js_error)?
        .is_undefined()
    {
        return Ok(None);
    }
    invoke(&global, "jimaoJolLaunchOptions", &[])?
        .as_string()
        .map(|value| serde_json::from_str(&value).map_err(Into::into))
        .transpose()
}

fn notice(state: &mut super::AppState, text: String) {
    super::App::open_shell_notice(
        &state.platform.window,
        &state.renderer,
        &mut state.frontend,
        &state.process_assets,
        &state.persistence.options_profile,
        text,
    );
}

pub(super) fn open(state: &mut super::AppState, lan: bool) {
    if !lan && matches!(launch_options(), Ok(Some(_))) {
        if state.match_state.direct_jol_web.connecting.is_none() {
            state.match_state.direct_jol_web.checked = false;
        }
        state.platform.window.request_redraw();
        return;
    }
    let key = if lan {
        "JIM:JolWebLan"
    } else {
        "JIM:JolWebInvite"
    };
    notice(state, crate::i18n::tr(key));
}

fn join_box_is_open(state: &super::AppState) -> bool {
    state
        .frontend
        .shell_message_box
        .as_ref()
        .is_some_and(|message| matches!(message.purpose, ShellMessageBoxPurpose::JolWebConnecting))
}

pub(super) fn cancel_join(state: &mut super::AppState) {
    state.match_state.direct_jol_web.connecting = None;
    state.platform.window.request_redraw();
}

pub(super) fn require_stock_sources(state: &super::AppState) -> Result<()> {
    ensure!(
        state.process_assets.stock_ini_roots()
            && state
                .process_assets
                .manager()
                .is_some_and(|assets| !assets.mod_selected()),
        crate::i18n::tr("JIM:JolGuiStockRequired")
    );
    Ok(())
}

impl DirectLaunch {
    fn poll(&mut self, state: &mut super::AppState) -> Result<bool> {
        if !self.checked {
            if state.frontend.shell_message_box.is_some() {
                return Ok(false);
            }
            self.checked = true;
            if let Some(options) = launch_options()? {
                require_stock_sources(state)?;
                let retail = state
                    .platform
                    .game_config
                    .as_ref()
                    .context("missing local game directory")?
                    .paths
                    .ra2_dir
                    .clone();
                let cancel = AbortController::new().map_err(js_error)?;
                let signal = cancel.signal();
                let (sender, receiver) = mpsc::sync_channel(1);
                spawn_local(async move {
                    let _ = sender.try_send(join(options, retail, signal).await);
                });
                self.connecting = Some(Connecting {
                    result: receiver,
                    cancel: Some(cancel),
                });
                super::App::open_shell_message_box(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.frontend,
                    &state.process_assets,
                    &state.persistence.options_profile,
                    crate::ui::shell::modal::ShellBox::notice(
                        crate::i18n::tr("JIM:JolWebPending"),
                        crate::i18n::tr("JIM:Cancel"),
                    ),
                    ShellMessageBoxPurpose::JolWebConnecting,
                );
            }
        }
        let Some(mut connecting) = self.connecting.take() else {
            return Ok(false);
        };
        if !join_box_is_open(state) {
            return Ok(false);
        }
        match connecting.result.try_recv() {
            Ok(outcome) => {
                super::App::close_shell_message_box_from_controller(&mut state.frontend);
                let Joined {
                    start,
                    player,
                    game,
                } = outcome?;
                connecting.cancel = None;
                if let Some(reason) = game.start_aborted.get() {
                    return Err(reason.into());
                }
                let launch = match super::loading::pump::begin_direct_jol_loading(
                    state, &start, player,
                ) {
                    Ok(launch) => launch,
                    Err(error) => {
                        if let Err(report_error) = game.send(GameIn::LoadFailed) {
                            log::warn!(
                                "Browser JOL load failure could not be reported: {report_error:#}"
                            );
                        }
                        return Err(error);
                    }
                };
                state.match_state.jol_match = Some(Match::new(Box::new(game), start, launch));
                Ok(false)
            }
            Err(TryRecvError::Empty) => {
                self.connecting = Some(connecting);
                Ok(true)
            }
            Err(TryRecvError::Disconnected) => {
                super::App::close_shell_message_box_from_controller(&mut state.frontend);
                anyhow::bail!("browser JOL connection ended during startup")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jimao_jol_protocol::{Content, Player};

    fn preparation() -> Preparation {
        Preparation {
            room: RoomState {
                id: 7,
                host: 1,
                revision: 9,
                settings: Settings {
                    map: "Maps/Test.map".into(),
                    content: Content {
                        simulation: [1; 32],
                        map: [2; 32],
                        effective_map: [3; 32],
                        terrain: [4; 32],
                        rules: 5,
                        team_ai: [6; 32],
                        extensions: [7; 32],
                    },
                    slots: 2,
                    seed: 11,
                    tick_ms: 66,
                    input_delay: 1,
                    max_lead: 4,
                },
                players: vec![Player {
                    id: 1,
                    seat: 0,
                    name: "Host".into(),
                    ready: true,
                }],
                phase: RoomPhase::Preparing,
            },
            attempt: 29,
            matches_content: true,
        }
    }

    #[test]
    fn challenge_requires_the_preparing_revision_and_a_local_seat() {
        let prepared = preparation();
        let room = &prepared.room;
        assert!(Preparation::challenged(room, 7, 9, &room.settings, 1));
        assert!(!Preparation::challenged(room, 7, 8, &room.settings, 1));
        assert!(!Preparation::challenged(room, 8, 9, &room.settings, 1));
        assert!(!Preparation::challenged(room, 7, 9, &room.settings, 2));
        let mut loading = room.clone();
        loading.phase = RoomPhase::Loading;
        assert!(!Preparation::challenged(&loading, 7, 9, &room.settings, 1));
        assert!(!prepared.invalidated_by(&loading));
        loading.revision = 8;
        assert!(!prepared.invalidated_by(&loading));
        loading.phase = RoomPhase::Lobby;
        loading.revision = 10;
        assert!(prepared.invalidated_by(&loading));
        assert!(prepared.aborted(7, 29));
        assert!(!prepared.aborted(7, 28));
        assert!(!prepared.aborted(8, 29));
    }

    #[test]
    fn start_must_match_the_prepared_attempt_and_content() {
        let mut prepared = preparation();
        let mut start = Start {
            id: prepared.attempt,
            settings: prepared.room.settings.clone(),
            players: prepared.room.players.clone(),
        };
        assert!(prepared.accepts(&start));
        start.id -= 1;
        assert!(!prepared.accepts(&start));
        start.id += 1;
        start.settings.seed += 1;
        assert!(!prepared.accepts(&start));
        start.settings.seed -= 1;
        start.players[0].id += 1;
        assert!(!prepared.accepts(&start));
        start.players[0].id -= 1;
        prepared.matches_content = false;
        assert!(!prepared.accepts(&start));
    }
}
