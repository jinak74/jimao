use std::cell::{Cell, RefCell};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

use anyhow::{Context, Result, ensure};
use jimao_jol_protocol::{
    Content, CtrlIn, CtrlOut, Fault, GameIn, GameOut, MatchId, PlayerId, RoomId, RoomPhase,
    RoomState, Settings, Start, StartFailure, VERSION,
};
use jimao_jol_transport::{Client, Host, JolServer, LanInvitation, Peer, ServerLimits};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc as async_mpsc;

use super::jol_game::{GameIo, InputRejection};

const CONTROL_CAPACITY: usize = 16;
const GAME_CAPACITY: usize = 34;

pub(crate) enum Address {
    Lan(LanInvitation),
    Host {
        bind: SocketAddr,
        invitation: PathBuf,
    },
    Internet {
        address: SocketAddr,
        server_name: String,
    },
}

pub(crate) enum Event {
    Control(CtrlOut),
    Start {
        start: Start,
        player: PlayerId,
        channel: GameChannel,
    },
    Closed(String),
}

pub(crate) struct Controller {
    requests: async_mpsc::Sender<CtrlIn>,
    events: Receiver<Event>,
    match_room: RefCell<Option<RoomState>>,
    match_abort: RefCell<Option<(RoomId, MatchId, StartFailure)>>,
}

impl Controller {
    pub(crate) fn connect(address: Address, name: String) -> io::Result<Self> {
        let (requests, incoming) = async_mpsc::channel(CONTROL_CAPACITY);
        let (outgoing, events) = mpsc::sync_channel(CONTROL_CAPACITY);
        std::thread::Builder::new()
            .name("jol-quic".into())
            .spawn(move || {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(anyhow::Error::from)
                    .and_then(|runtime| {
                        runtime.block_on(connected(address, name, incoming, outgoing.clone()))
                    });
                let status = result.err().map_or_else(
                    || "JOL connection closed".into(),
                    |error| format!("{error:#}"),
                );
                let _ = outgoing.try_send(Event::Closed(status));
            })?;
        Ok(Self {
            requests,
            events,
            match_room: RefCell::default(),
            match_abort: RefCell::default(),
        })
    }

    pub(crate) fn request(&self, command: CtrlIn) -> Result<()> {
        self.requests
            .try_send(command)
            .context("JOL control queue is unavailable")
    }

    pub(crate) fn take_match_room(&self) -> Option<RoomState> {
        self.match_room.borrow_mut().take()
    }

    pub(crate) fn take_match_abort(&self) -> Option<(RoomId, MatchId, StartFailure)> {
        self.match_abort.borrow_mut().take()
    }

    pub(crate) fn poll(&self) -> Result<Option<Event>> {
        match self.events.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("JOL connection closed")),
        }
    }

    #[cfg(all(test, tests_app))]
    pub(super) fn for_lobby_test() -> (Self, async_mpsc::Receiver<CtrlIn>) {
        let (requests, incoming) = async_mpsc::channel(CONTROL_CAPACITY);
        let (_, events) = mpsc::sync_channel(CONTROL_CAPACITY);
        (
            Self {
                requests,
                events,
                match_room: RefCell::default(),
                match_abort: RefCell::default(),
            },
            incoming,
        )
    }
}

pub(crate) struct GameChannel {
    requests: async_mpsc::Sender<GameIn>,
    frames: Receiver<GameOut>,
}

impl GameChannel {
    pub(crate) fn report_load_failed(&self) {
        if let Err(error) = self.requests.try_send(GameIn::LoadFailed) {
            log::warn!("JOL load failure could not be queued: {error}");
        }
    }
}

async fn connected(
    address: Address,
    name: String,
    mut requests: async_mpsc::Receiver<CtrlIn>,
    events: SyncSender<Event>,
) -> Result<()> {
    let remote = match &address {
        Address::Lan(invitation) => invitation.address,
        Address::Host { bind, .. } | Address::Internet { address: bind, .. } => *bind,
    };
    let bind = SocketAddr::new(
        if remote.is_ipv6() {
            std::net::Ipv6Addr::UNSPECIFIED.into()
        } else {
            std::net::Ipv4Addr::UNSPECIFIED.into()
        },
        0,
    );
    let (client, peer, _host) = match address {
        Address::Lan(invitation) => {
            let client = invitation.client(bind)?;
            let peer = client.connect_lan(&invitation).await?;
            (client, peer, None)
        }
        Address::Host {
            bind: listen,
            invitation,
        } => {
            ensure!(
                !listen.ip().is_unspecified(),
                "JOL invitation needs a reachable local address"
            );
            let (host, invite) = Host::bind_lan(listen)?;
            let host = JolServer::spawn(host, ServerLimits::default());
            InvitationFile::from(&invite).write(&invitation)?;
            let client = invite.client(bind)?;
            let peer = client.connect_lan(&invite).await?;
            (client, peer, Some(host))
        }
        Address::Internet {
            address,
            server_name,
        } => {
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            let client = Client::bind(bind, roots)?;
            let peer = client.connect(address, &server_name).await?;
            (client, peer, None)
        }
    };
    let mut control = peer.open_stream().await?;
    control
        .send(&CtrlIn::Hello {
            version: VERSION,
            name,
        })
        .await?;
    let welcome = control
        .receive::<CtrlOut>()
        .await?
        .context("JOL welcome was not delivered")?;
    let CtrlOut::Welcome { player } = welcome else {
        anyhow::bail!("JOL did not open a session: {welcome:?}");
    };
    emit(&events, Event::Control(welcome))?;
    let (mut receive, mut send) = control.split();
    let controls = async {
        loop {
            tokio::select! {
                request = requests.recv() => {
                    let Some(request) = request else { return Ok(()); };
                    send.send(&request).await?;
                }
                message = receive.receive::<CtrlOut>() => {
                    let Some(message) = message? else { return Ok(()); };
                    emit(&events, Event::Control(message))?;
                }
            }
        }
    };
    let game_open = Cell::new(false);
    let games = games(&peer, player, &events, &game_open);
    tokio::pin!(games);
    let result = tokio::select! {
        result = controls => {
            if result.is_ok() && game_open.get() {
                // 제어 소유자가 먼저 닫혀도 이미 대기열에 넣은 로드 실패를 보낸다.
                tokio::time::timeout(std::time::Duration::from_millis(750), &mut games)
                    .await.unwrap_or(result)
            } else {
                result
            }
        }
        result = &mut games => result,
    };
    peer.close();
    drop(client);
    result
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InvitationFile {
    address: SocketAddr,
    certificate: Vec<u8>,
}

impl From<&LanInvitation> for InvitationFile {
    fn from(invitation: &LanInvitation) -> Self {
        Self {
            address: invitation.address,
            certificate: invitation.certificate.to_vec(),
        }
    }
}

impl InvitationFile {
    fn read(path: &Path) -> Result<LanInvitation> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(16 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 16 * 1024, "JOL invitation is too large");
        let invitation: Self = serde_json::from_slice(&bytes)?;
        Ok(LanInvitation {
            address: invitation.address,
            certificate: invitation.certificate.into(),
        })
    }

    fn write(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(self)?;
        match std::fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                crate::util::file_system::write_new(path, &bytes)?;
            }
            Err(error) => return Err(error.into()),
            Ok(metadata) => {
                ensure!(
                    metadata.is_file(),
                    "JOL invitation path is not a regular file"
                );
                Self::read(path).context("the existing file is not a JOL invitation")?;
                let directory = path.parent().unwrap_or_else(|| Path::new("."));
                crate::util::file_system::write_staged::<std::io::Error>(
                    directory,
                    &bytes,
                    |stage| std::fs::rename(stage, path),
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
enum LaunchOptions {
    Host {
        bind: SocketAddr,
        invitation: PathBuf,
        name: String,
        map: String,
        #[serde(default = "default_room_slots")]
        slots: u8,
    },
    Join {
        invitation: PathBuf,
        name: String,
    },
    Internet {
        address: SocketAddr,
        server_name: String,
        name: String,
        room: RoomId,
    },
    QuickMatch {
        address: SocketAddr,
        server_name: String,
        name: String,
        map: String,
    },
}

#[derive(Default)]
pub(crate) struct DirectLaunch {
    checked: bool,
    active: Option<Joining>,
}

enum LobbyIntent {
    Host(Settings),
    Join(Option<RoomId>),
    QuickMatch(Settings),
}

pub(crate) const fn default_room_slots() -> u8 {
    2
}

fn local_content(
    sources: &super::process_assets::GameAssetSources,
    map: &str,
    seed: u32,
) -> Result<jimao_jol_protocol::Content> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("jol-content".into())
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(scope, || {
                let mut assets = sources.open()?;
                crate::headless_scenario::read_jol_content_with_assets(
                    &sources.root,
                    map,
                    seed,
                    &mut assets,
                )
                .map_err(anyhow::Error::msg)
            })?
            .join()
            .map_err(|_| anyhow::anyhow!("JOL resource worker panicked"))?
    })
}

pub(crate) fn prepare_room(
    sources: &super::process_assets::GameAssetSources,
    settings: &Settings,
) -> Result<jimao_jol_protocol::Content> {
    settings.validate()?;
    let content = local_content(sources, &settings.map, settings.seed)?;
    crate::net::jol_scenario::require_content(&settings.content, &content)?;
    Ok(content)
}

pub(crate) fn local_settings(
    sources: &super::process_assets::GameAssetSources,
    map: String,
    slots: u8,
) -> Result<Settings> {
    anyhow::ensure!(
        (2..=8).contains(&slots),
        crate::i18n::tr("JIM:JolGuiRoomSize")
    );
    let map = map.replace('\\', "/");
    let seed = 0x5eed_0001;
    let content = local_content(sources, &map, seed)?;
    Ok(Settings {
        map,
        content,
        slots,
        seed,
        tick_ms: u16::try_from(crate::headless_scenario::SIM_TICK_MS)?,
        input_delay: 1,
        max_lead: 4,
    })
}

pub(crate) fn read_invitation(path: &Path) -> Result<Address> {
    Ok(Address::Lan(InvitationFile::read(path)?))
}

#[derive(Default)]
pub(super) struct StartPreparation {
    current: Option<Preparing>,
}

struct Preparing {
    room: RoomId,
    revision: u64,
    attempt: MatchId,
    settings: Settings,
    worker: Option<Receiver<Result<Content>>>,
    reported: bool,
    passed: bool,
}

impl StartPreparation {
    pub(super) fn begin(
        &mut self,
        room: &RoomState,
        player: Option<PlayerId>,
        revision: u64,
        attempt: MatchId,
        settings: Settings,
        sources: &super::process_assets::GameAssetSources,
    ) -> bool {
        if room.phase != RoomPhase::Preparing
            || room.revision != revision
            || room.settings != settings
            || !room.players.iter().any(|seat| Some(seat.id) == player)
            || self.matches(room.id, attempt)
        {
            return false;
        }
        let sources = sources.clone();
        let input = settings.clone();
        let worker = super::worker::spawn("jol-start-content", Default::default(), move |_| {
            input.validate()?;
            local_content(&sources, &input.map, input.seed)
        });
        self.current = Some(Preparing {
            room: room.id,
            revision,
            attempt,
            settings,
            worker,
            reported: false,
            passed: false,
        });
        true
    }

    pub(super) fn reconcile(&mut self, room: &RoomState, player: Option<PlayerId>) {
        let Some(pending) = &mut self.current else {
            return;
        };
        if pending.room != room.id || !room.players.iter().any(|seat| Some(seat.id) == player) {
            self.current = None;
        } else if pending.revision != room.revision || pending.settings != room.settings {
            // 이전 시도의 응답은 버리되 같은 방의 종료 알림은 아직 받는다.
            pending.worker = None;
            pending.reported = true;
            pending.passed = false;
        }
    }

    pub(super) fn poll(&mut self, controller: &Controller) -> Result<bool> {
        let Some(pending) = self.current.as_mut().filter(|pending| !pending.reported) else {
            return Ok(false);
        };
        let content = match pending.worker.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(content))) => Some(content),
            Some(Err(TryRecvError::Empty)) => return Ok(false),
            Some(Ok(Err(error))) => {
                log::warn!("JOL start resource check failed: {error:#}");
                None
            }
            Some(Err(TryRecvError::Disconnected)) | None => None,
        };
        pending.worker = None;
        controller.request(CtrlIn::StartPrepared {
            room: pending.room,
            revision: pending.revision,
            attempt: pending.attempt,
            content,
        })?;
        pending.reported = true;
        pending.passed =
            content.is_some_and(|content| pending.settings.content.matches_gameplay(&content));
        Ok(true)
    }

    pub(super) fn matches(&self, room: RoomId, attempt: MatchId) -> bool {
        self.current
            .as_ref()
            .is_some_and(|pending| pending.room == room && pending.attempt == attempt)
    }

    pub(super) fn accepts(&self, room: &RoomState, start: &Start) -> bool {
        self.current.as_ref().is_some_and(|pending| {
            matches!(room.phase, RoomPhase::Preparing | RoomPhase::Loading)
                && pending.passed
                && pending.room == room.id
                && pending.revision == room.revision
                && pending.attempt == start.id
                && pending.settings == start.settings
                && room.players == start.players
        })
    }
}

struct Joining {
    controller: Controller,
    intent: LobbyIntent,
    sources: super::process_assets::GameAssetSources,
    local: Option<PlayerId>,
    room: Option<RoomState>,
    preparation: StartPreparation,
    ready_revision: Option<u64>,
    started: bool,
    next_list: Option<crate::util::time::Instant>,
    deadline: crate::util::time::Instant,
}

impl Joining {
    fn begin(
        options: LaunchOptions,
        sources: super::process_assets::GameAssetSources,
    ) -> Result<Self> {
        let (address, name, intent) = match options {
            LaunchOptions::Host {
                bind,
                invitation,
                name,
                map,
                slots,
            } => (
                Address::Host { bind, invitation },
                name,
                LobbyIntent::Host(local_settings(&sources, map, slots)?),
            ),
            LaunchOptions::Join { invitation, name } => (
                Address::Lan(InvitationFile::read(&invitation)?),
                name,
                LobbyIntent::Join(None),
            ),
            LaunchOptions::Internet {
                address,
                server_name,
                name,
                room,
            } => (
                Address::Internet {
                    address,
                    server_name,
                },
                name,
                LobbyIntent::Join(Some(room)),
            ),
            LaunchOptions::QuickMatch {
                address,
                server_name,
                name,
                map,
            } => (
                Address::Internet {
                    address,
                    server_name,
                },
                name,
                LobbyIntent::QuickMatch(local_settings(&sources, map, default_room_slots())?),
            ),
        };
        Ok(Self {
            controller: Controller::connect(address, name)?,
            intent,
            sources,
            local: None,
            room: None,
            preparation: StartPreparation::default(),
            ready_revision: None,
            started: false,
            next_list: None,
            deadline: crate::util::time::Instant::now()
                + crate::util::time::Duration::from_secs(90),
        })
    }

    fn update(&mut self, message: CtrlOut) -> Result<()> {
        match message {
            CtrlOut::Welcome { player } => {
                self.local = Some(player);
                let request = match &self.intent {
                    LobbyIntent::Host(settings) => CtrlIn::Create {
                        settings: settings.clone(),
                    },
                    LobbyIntent::Join(Some(room)) => CtrlIn::Join { room: *room },
                    LobbyIntent::Join(None) => CtrlIn::List,
                    LobbyIntent::QuickMatch(settings) => CtrlIn::Queue {
                        settings: settings.clone(),
                    },
                };
                self.controller.request(request)?;
            }
            CtrlOut::Rooms { rooms } => {
                if let Some(room) = rooms.iter().find(|room| {
                    room.phase == RoomPhase::Lobby
                        && room.players.len() < usize::from(room.settings.slots)
                }) {
                    self.next_list = None;
                    self.controller.request(CtrlIn::Join { room: room.id })?;
                } else {
                    self.next_list = Some(
                        crate::util::time::Instant::now()
                            + crate::util::time::Duration::from_millis(250),
                    );
                }
            }
            CtrlOut::Room { room } => {
                self.preparation.reconcile(&room, self.local);
                self.prepare(&room)?;
                self.room = Some(room);
            }
            CtrlOut::PrepareStart {
                room,
                revision,
                attempt,
                settings,
            } => {
                if let Some(current) = self.room.as_ref().filter(|current| current.id == room)
                    && self.preparation.begin(
                        current,
                        self.local,
                        revision,
                        attempt,
                        settings,
                        &self.sources,
                    )
                {
                    use crate::util::time::{Duration, Instant};
                    self.deadline = self.deadline.max(Instant::now() + Duration::from_secs(65));
                }
            }
            CtrlOut::StartAborted {
                room,
                attempt,
                reason,
            } => {
                if self.preparation.matches(room, attempt) {
                    anyhow::bail!(
                        "{}",
                        crate::i18n::tr(super::jol_game::start_failure_key(reason))
                    );
                }
            }
            CtrlOut::Error {
                reason: Fault::StaleRoom,
            } => self.started = false,
            CtrlOut::Error { reason } => return Err(reason.into()),
            CtrlOut::Left | CtrlOut::Chat { .. } | CtrlOut::Queued | CtrlOut::QueueCanceled => {}
        }
        Ok(())
    }

    fn prepare(&mut self, room: &RoomState) -> Result<()> {
        if room.phase != RoomPhase::Lobby {
            return Ok(());
        }
        if self.ready_revision != Some(room.revision) {
            let content = prepare_room(&self.sources, &room.settings)?;
            self.controller.request(CtrlIn::Ready {
                revision: room.revision,
                content,
            })?;
            self.ready_revision = Some(room.revision);
        }
        if matches!(self.intent, LobbyIntent::Host(_))
            && !self.started
            && room.players.len() == usize::from(room.settings.slots)
            && room.players.iter().all(|player| player.ready)
        {
            self.controller.request(CtrlIn::Start {
                revision: room.revision,
            })?;
            self.started = true;
        }
        Ok(())
    }
}

pub(crate) fn poll_direct_launch(
    state: &mut super::AppState,
) -> Option<crate::util::time::Instant> {
    use crate::ui::game_screen::GameScreen;
    if state.frontend.screen != GameScreen::MainMenu {
        return None;
    }
    let mut direct = std::mem::take(&mut state.match_state.direct_jol);
    let result = direct.poll(state);
    state.match_state.direct_jol = direct;
    match result {
        Ok(true) => {
            Some(crate::util::time::Instant::now() + crate::util::time::Duration::from_millis(20))
        }
        Ok(false) => None,
        Err(error) => {
            log::error!("JOL setup failed: {error:#}");
            state.frontend.external_launch_error = Some(error.to_string());
            None
        }
    }
}

impl DirectLaunch {
    fn poll(&mut self, state: &mut super::AppState) -> Result<bool> {
        if !self.checked {
            self.checked = true;
            if let Some(options) = std::env::var_os("JIMAO_JOL_DIRECT") {
                let options: LaunchOptions =
                    serde_json::from_str(options.to_str().context("invalid JOL launch options")?)?;
                let retail = &state
                    .platform
                    .game_config
                    .as_ref()
                    .context("missing local game directory")?
                    .paths
                    .ra2_dir;
                self.active = Some(Joining::begin(
                    options,
                    state.process_assets.source_plan(retail),
                )?);
            }
        }
        let Some(mut joining) = self.active.take() else {
            return Ok(false);
        };
        let now = crate::util::time::Instant::now();
        ensure!(
            now < joining.deadline,
            "the JOL entry expired before a match began"
        );
        if joining.next_list.is_some_and(|next| now >= next) {
            joining.next_list = None;
            joining.controller.request(CtrlIn::List)?;
        }
        while let Some(event) = joining.controller.poll()? {
            match event {
                Event::Control(message) => joining.update(message)?,
                Event::Start {
                    start,
                    player,
                    channel,
                } => {
                    if joining.local != Some(player)
                        || !joining
                            .room
                            .as_ref()
                            .is_some_and(|room| joining.preparation.accepts(room, &start))
                    {
                        channel.report_load_failed();
                        anyhow::bail!("{}", crate::i18n::tr("JIM:JolStartUnavailable"));
                    }
                    if let Err(error) = require_current_sources(state, &joining.sources) {
                        channel.report_load_failed();
                        return Err(error);
                    }
                    enter_native_game(state, Rc::new(joining.controller), start, player, channel)?;
                    return Ok(false);
                }
                Event::Closed(error) => anyhow::bail!("{error}"),
            }
        }
        joining.preparation.poll(&joining.controller)?;
        self.active = Some(joining);
        Ok(true)
    }
}

pub(crate) fn require_current_sources(
    state: &super::AppState,
    expected: &super::process_assets::GameAssetSources,
) -> Result<()> {
    let paths = &state
        .platform
        .game_config
        .as_ref()
        .context("missing local game directory")?
        .paths;
    ensure!(
        state.process_assets.source_plan(&paths.ra2_dir) == *expected,
        "local resource selection changed after JOL preflight"
    );
    Ok(())
}

pub(crate) fn enter_native_game(
    state: &mut super::AppState,
    controller: Rc<Controller>,
    start: Start,
    player: PlayerId,
    channel: GameChannel,
) -> Result<()> {
    let launch = match super::loading::pump::begin_direct_jol_loading(state, &start, player) {
        Ok(launch) => launch,
        Err(error) => {
            channel.report_load_failed();
            return Err(error);
        }
    };
    state.match_state.jol_match = Some(super::jol_game::Match::new(
        Box::new(NativeGameIo {
            controller,
            game: channel,
            input_rejection: None,
            start_failure: None,
            attempt: start.id,
        }),
        start,
        launch,
    ));
    Ok(())
}

fn emit(events: &SyncSender<Event>, event: Event) -> Result<()> {
    events
        .try_send(event)
        .map_err(|_| anyhow::anyhow!("JOL interface queue is unavailable"))
}

async fn games(
    peer: &Peer,
    player: PlayerId,
    events: &SyncSender<Event>,
    game_open: &Cell<bool>,
) -> Result<()> {
    loop {
        let mut game = peer.accept_stream().await?;
        let Some(GameOut::Start { start }) = game.receive().await? else {
            anyhow::bail!("JOL game stream did not start with a start record");
        };
        let (mut receive, mut send) = game.split();
        let (requests, mut incoming) = async_mpsc::channel(GAME_CAPACITY);
        let (outgoing, frames) = mpsc::sync_channel(GAME_CAPACITY);
        emit(
            events,
            Event::Start {
                start,
                player,
                channel: GameChannel { requests, frames },
            },
        )?;
        game_open.set(true);
        let mut departure_sent = false;
        loop {
            tokio::select! {
                outgoing_request = incoming.recv() => {
                    let Some(outgoing_request) = outgoing_request else {
                        if !departure_sent {
                            send.send(&GameIn::Leave).await?;
                        }
                        break;
                    };
                    departure_sent |= matches!(outgoing_request, GameIn::Leave | GameIn::LoadFailed);
                    send.send(&outgoing_request).await?;
                }
                message = receive.receive::<GameOut>() => {
                    let Some(message) = message? else { break; };
                    let ended = matches!(message, GameOut::End { .. });
                    if outgoing.try_send(message).is_err() {
                        if !departure_sent && !ended {
                            send.send(&GameIn::Leave).await?;
                        }
                        break;
                    }
                    if ended { break; }
                }
            }
        }
        game_open.set(false);
    }
}

struct NativeGameIo {
    controller: Rc<Controller>,
    game: GameChannel,
    input_rejection: Option<InputRejection>,
    start_failure: Option<StartFailure>,
    attempt: MatchId,
}

impl GameIo for NativeGameIo {
    fn send(&self, message: GameIn) -> Result<()> {
        self.game
            .requests
            .try_send(message)
            .context("JOL game queue is unavailable")
    }

    fn receive(&mut self) -> Result<Option<GameOut>> {
        // 대기실 알림은 전투 채널을 막지 않도록 비운다.
        while let Some(event) = self.controller.poll()? {
            match event {
                Event::Closed(error) => anyhow::bail!("{error}"),
                Event::Start { .. } => anyhow::bail!("unexpected JOL start during a match"),
                Event::Control(CtrlOut::Room { room }) => {
                    *self.controller.match_room.borrow_mut() = Some(room);
                }
                Event::Control(CtrlOut::StartAborted {
                    room,
                    attempt,
                    reason,
                }) if attempt == self.attempt => {
                    *self.controller.match_abort.borrow_mut() = Some((room, attempt, reason));
                    self.start_failure = Some(reason);
                }
                Event::Control(message) => {
                    if let Some(rejection) = InputRejection::from_control(message) {
                        self.input_rejection = Some(rejection);
                    }
                }
            }
        }
        match self.game.frames.try_recv() {
            Ok(message) => Ok(Some(message)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => anyhow::bail!("JOL game stream ended"),
        }
    }

    fn take_input_rejection(&mut self) -> Option<InputRejection> {
        self.input_rejection.take()
    }

    fn take_start_failure(&mut self) -> Option<StartFailure> {
        self.start_failure.take()
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use jimao_jol_protocol::Player;

    fn preparing() -> (RoomState, StartPreparation, mpsc::Sender<Result<Content>>) {
        let room = RoomState {
            id: 11,
            host: 3,
            revision: 4,
            settings: Settings {
                map: "Fixture.mmx".into(),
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
                seed: 8,
                tick_ms: 66,
                input_delay: 1,
                max_lead: 4,
            },
            players: vec![Player {
                id: 3,
                seat: 0,
                name: "Host".into(),
                ready: true,
            }],
            phase: RoomPhase::Preparing,
        };
        let (sender, worker) = mpsc::channel();
        let pending = StartPreparation {
            current: Some(Preparing {
                room: room.id,
                revision: room.revision,
                attempt: 9,
                settings: room.settings.clone(),
                worker: Some(worker),
                reported: false,
                passed: false,
            }),
        };
        (room, pending, sender)
    }

    #[test]
    fn native_start_requires_its_own_passed_challenge() {
        let (mut room, mut preparation, sender) = preparing();
        let (controller, mut requests) = Controller::for_lobby_test();
        let mut start = Start {
            id: 9,
            settings: room.settings.clone(),
            players: room.players.clone(),
        };
        assert!(!preparation.accepts(&room, &start));
        sender.send(Ok(room.settings.content)).unwrap();
        assert!(preparation.poll(&controller).unwrap());
        assert_eq!(
            requests.try_recv().unwrap(),
            CtrlIn::StartPrepared {
                room: 11,
                revision: 4,
                attempt: 9,
                content: Some(room.settings.content),
            }
        );
        room.phase = RoomPhase::Loading;
        assert!(preparation.accepts(&room, &start));
        start.id += 1;
        assert!(!preparation.accepts(&room, &start));
        start.id -= 1;
        room.revision += 1;
        preparation.reconcile(&room, Some(3));
        assert!(!preparation.accepts(&room, &start));
    }

    #[test]
    fn stale_native_worker_result_cannot_report_a_start_proof() {
        let (mut room, mut preparation, sender) = preparing();
        let (controller, mut requests) = Controller::for_lobby_test();
        sender.send(Ok(room.settings.content)).unwrap();
        room.phase = RoomPhase::Lobby;
        room.revision += 1;
        preparation.reconcile(&room, Some(3));
        assert!(!preparation.poll(&controller).unwrap());
        assert!(requests.try_recv().is_err());
        assert!(preparation.matches(room.id, 9));
    }
}
