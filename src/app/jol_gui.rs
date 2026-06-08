use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};

use anyhow::{Context, Result};
use jimao_jol_protocol::{CtrlIn, CtrlOut, Fault, PlayerId, RoomId, RoomPhase, RoomState};
use serde::Deserialize;

use super::frontend::state::{FrontendState, ShellMessageBoxPurpose};
use super::jol_quic::{Address, Controller, Event, StartPreparation};
use super::state::PlatformWindow;
use super::{App, AppState};
use crate::i18n::{tr, tr_fill};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::modal::{Footer, ShellBox, control};
use crate::util::time::{Duration, Instant};

mod lan_addresses;
mod local_maps;
mod room_chat;

use local_maps::{LocalMaps, MAX_SEATS, MIN_SEATS};
use room_chat::RoomChat;

const CHAT_BUTTON: u16 = 0x0570;
const CHAT_EDIT: u16 = 0x0571;
pub(crate) const LAN_SEATS: u16 = 0x0572;
const LAN_MAP_SEARCH: u16 = 0x0573;
const CONFIG_NAME: &str = "jol-gui.json";
const INVITATION_NAME: &str = "jol-invite.json";
const ROOM_REPLY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    Online,
    Lan,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    name: Option<String>,
    #[serde(default)]
    map: String,
    #[serde(default = "super::jol_quic::default_room_slots")]
    slots: u8,
    internet: Option<Internet>,
    lan: Option<Lan>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Internet {
    address: SocketAddr,
    server_name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lan {
    bind: Option<SocketAddr>,
    invitation: Option<PathBuf>,
}

impl Config {
    fn read(path: &Path) -> Result<Option<Self>> {
        match std::fs::read_to_string(path) {
            Ok(source) => serde_json::from_str(&source)
                .map(Some)
                .with_context(|| path.display().to_string()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(anyhow::Error::new(error).context(path.display().to_string())),
        }
    }

    fn local() -> Self {
        Self {
            name: None,
            map: String::new(),
            slots: super::jol_quic::default_room_slots(),
            internet: None,
            lan: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intent {
    Browse,
    Create,
    Quick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Entry,
    OnlineRooms,
    LanSetup,
    LanMaps,
    LanAddress {
        index: usize,
    },
    LanInvitation,
    CheckingLanHost,
    Connecting,
    Browse,
    Joining,
    Queue,
    Room,
    Leaving {
        request: LeaveRequest,
        deadline: Instant,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeaveRequest {
    Room,
    Matchmaking,
}

impl LeaveRequest {
    fn message(self) -> CtrlIn {
        match self {
            Self::Room => CtrlIn::Leave,
            Self::Matchmaking => CtrlIn::CancelQueue,
        }
    }
}

enum Round {
    Playing,
    Returning { deadline: Instant },
}

struct Check {
    for_room: Option<(RoomId, u64)>,
    host_bind: Option<SocketAddr>,
    result: Receiver<Result<CtrlIn>>,
}

pub(crate) struct Lobby {
    config: Config,
    sources: super::process_assets::GameAssetSources,
    entry: Entry,
    page: Page,
    intent: Intent,
    invitation: PathBuf,
    lan_addresses: Vec<Ipv4Addr>,
    local_maps: LocalMaps,
    host_create: Option<CtrlIn>,
    hosted_invitation: bool,
    controller: Option<Rc<Controller>>,
    round: Option<Round>,
    local: Option<PlayerId>,
    rooms: Vec<RoomState>,
    selected: Option<RoomId>,
    room: Option<RoomState>,
    chat: RoomChat,
    check: Option<Check>,
    ready_sent: Option<(RoomId, u64)>,
    preparation: StartPreparation,
    starting: bool,
    error: Option<String>,
}

impl Lobby {
    fn new(
        config: Config,
        sources: super::process_assets::GameAssetSources,
        entry: Entry,
        settings_dir: &Path,
    ) -> Self {
        let invitation = config
            .lan
            .as_ref()
            .and_then(|lan| lan.invitation.as_deref())
            .unwrap_or_else(|| Path::new(INVITATION_NAME));
        Self {
            invitation: settings_dir.join(invitation),
            local_maps: LocalMaps::default(),
            host_create: None,
            config,
            sources,
            entry,
            page: Page::Entry,
            intent: Intent::Browse,
            lan_addresses: Vec::new(),
            hosted_invitation: false,
            controller: None,
            round: None,
            local: None,
            rooms: Vec::new(),
            selected: None,
            room: None,
            chat: RoomChat::default(),
            check: None,
            ready_sent: None,
            preparation: StartPreparation::default(),
            starting: false,
            error: None,
        }
    }

    pub(crate) fn displayed_room(&self) -> Option<&RoomState> {
        (self.page == Page::Room && self.round.is_none())
            .then_some(self.room.as_ref())
            .flatten()
    }

    pub(crate) fn choosing_lan_address(&self) -> bool {
        matches!(self.page, Page::LanAddress { .. })
    }

    pub(crate) fn showing_lan_setup(&self) -> bool {
        self.page == Page::LanSetup
    }

    pub(crate) fn lan_setup_capacity(&self) -> Option<(u8, u8)> {
        self.showing_lan_setup()
            .then(|| (self.config.slots, self.lan_max_seats()))
    }

    fn connect(&mut self, address: Address, intent: Intent) -> Result<()> {
        let hosted_invitation = matches!(&address, Address::Host { .. });
        let name = self.config.name.clone().unwrap_or_else(|| {
            tr(if hosted_invitation {
                "JIM:JolGuiHost"
            } else {
                "JIM:JolGuiLanGuest"
            })
        });
        self.controller = Some(Rc::new(Controller::connect(address, name)?));
        self.hosted_invitation = hosted_invitation;
        self.intent = intent;
        self.chat = RoomChat::default();
        self.page = Page::Connecting;
        Ok(())
    }

    fn connect_online(&mut self, intent: Intent) -> Result<()> {
        let endpoint = self
            .config
            .internet
            .as_ref()
            .with_context(|| tr("JIM:JolGuiMissingOnline"))?;
        let address = Address::Internet {
            address: endpoint.address,
            server_name: endpoint.server_name.clone(),
        };
        self.connect(address, intent)
    }

    fn choose_lan_host(&mut self) -> Result<()> {
        if let Some(bind) = self.config.lan.as_ref().and_then(|lan| lan.bind) {
            return self.check_lan_host(bind);
        }
        self.page = Page::LanSetup;
        Ok(())
    }

    fn lan_map_title(&self) -> &str {
        self.local_maps
            .find(&self.config.map)
            .map_or(self.config.map.as_str(), |map| map.title.as_str())
    }

    fn lan_max_seats(&self) -> u8 {
        self.local_maps
            .find(&self.config.map)
            .map_or(MAX_SEATS, |map| map.max_seats)
    }

    fn choose_lan_address(&mut self) -> Result<()> {
        anyhow::ensure!(!self.config.map.is_empty(), tr("JIM:JolGuiLanNoMap"));
        self.lan_addresses = lan_addresses::private_ipv4_addresses()
            .with_context(|| tr("JIM:JolGuiLanAddressUnavailable"))?;
        self.lan_addresses.push(Ipv4Addr::LOCALHOST);
        self.page = Page::LanAddress { index: 0 };
        Ok(())
    }

    fn check_lan_host(&mut self, bind: SocketAddr) -> Result<()> {
        anyhow::ensure!(!self.config.map.is_empty(), tr("JIM:JolGuiLanNoMap"));
        self.begin_check(None, Some(bind))?;
        self.page = Page::CheckingLanHost;
        Ok(())
    }

    fn stop_lan_host_check(&mut self, error: Option<String>) {
        self.check = None;
        self.error = error;
        self.page = if self.config.lan.as_ref().and_then(|lan| lan.bind).is_some() {
            Page::Entry
        } else {
            Page::LanSetup
        };
    }

    fn connect_lan_host(&mut self, bind: SocketAddr) -> Result<()> {
        let invitation = self.invitation.clone();
        if let Some(parent) = invitation
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).with_context(|| parent.display().to_string())?;
        }
        log::info!("JOL LAN host selected {bind}; map {}", self.config.map);
        self.connect(Address::Host { bind, invitation }, Intent::Create)
    }

    fn join_lan(&mut self, window: &PlatformWindow) -> Result<()> {
        match super::jol_quic::read_invitation(&self.invitation) {
            Ok(address) => self.connect(address, Intent::Browse),
            Err(error) if invitation_picker_available() => {
                log::debug!("JOL saved invitation could not be read: {error:#}");
                self.pick_lan_invitation(window)
            }
            Err(error) => Err(error).with_context(|| {
                tr_fill(
                    "JIM:JolGuiLanInviteUnreadable",
                    &[("path", &self.invitation.display())],
                )
            }),
        }
    }

    fn pick_lan_invitation(&mut self, _window: &PlatformWindow) -> Result<()> {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let Some(path) =
            super::mod_import_picker::pick_invitation_file(_window, &tr("JIM:JolGuiLanOpenInvite"))?
        {
            let address = super::jol_quic::read_invitation(&path).with_context(|| {
                tr_fill(
                    "JIM:JolGuiLanInviteUnreadable",
                    &[("path", &path.display())],
                )
            })?;
            self.connect(address, Intent::Browse)?;
        }
        Ok(())
    }

    fn request(&self, command: CtrlIn) -> Result<()> {
        self.controller
            .as_ref()
            .context("JOL is not connected")?
            .request(command)
    }

    fn begin_check(
        &mut self,
        for_room: Option<(RoomId, u64)>,
        host_bind: Option<SocketAddr>,
    ) -> Result<()> {
        let sources = self.sources.clone();
        let map = self.config.map.clone();
        let intent = host_bind.map_or(self.intent, |_| Intent::Create);
        let slots = if intent == Intent::Quick {
            super::jol_quic::default_room_slots()
        } else {
            self.config.slots
        };
        let settings = self
            .room
            .as_ref()
            .filter(|room| Some((room.id, room.revision)) == for_room)
            .map(|room| room.settings.clone());
        let result = super::worker::spawn("jol-gui-content", Default::default(), move |_| {
            if let Some((_, revision)) = for_room {
                let settings = settings.context("JOL room changed before preflight")?;
                let content = super::jol_quic::prepare_room(&sources, &settings)?;
                return Ok(CtrlIn::Ready { revision, content });
            }
            let settings = super::jol_quic::local_settings(&sources, map, slots)?;
            Ok(if intent == Intent::Quick {
                CtrlIn::Queue { settings }
            } else {
                CtrlIn::Create { settings }
            })
        })
        .context("could not start the JOL content check")?;
        self.check = Some(Check {
            for_room,
            host_bind,
            result,
        });
        Ok(())
    }

    fn poll_check(&mut self) -> Result<bool> {
        let Some(check) = &self.check else {
            return Ok(false);
        };
        let result = match check.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("JOL content check closed")),
        };
        let for_room = check.for_room;
        let host_bind = check.host_bind;
        self.check = None;
        if let Some(key) = for_room
            && !self.room.as_ref().is_some_and(|room| {
                (room.id, room.revision) == key && room.phase == RoomPhase::Lobby
            })
        {
            return Ok(false);
        }
        match (result, host_bind) {
            (Ok(message), Some(bind)) => {
                self.connect_lan_host(bind)?;
                self.host_create = Some(message);
            }
            (Ok(message), None) => {
                self.request(message)?;
                self.ready_sent = for_room;
            }
            (Err(error), _) if for_room.is_some() => self.error = Some(error.to_string()),
            (Err(error), _) => return Err(error),
        }
        Ok(true)
    }

    fn finish_leaving(&mut self, error: Option<String>) {
        // 대전 스트림에서 늦게 도착한 이전 방의 시작 알림은 다음 방으로 넘기지 않는다.
        self.controller = None;
        self.hosted_invitation = false;
        self.host_create = None;
        self.round = None;
        self.local = None;
        self.rooms.clear();
        self.selected = None;
        self.room = None;
        self.chat = RoomChat::default();
        self.check = None;
        self.ready_sent = None;
        self.preparation = StartPreparation::default();
        self.starting = false;
        self.error = error;
        self.page = if self.entry == Entry::Online && self.intent != Intent::Quick {
            Page::OnlineRooms
        } else {
            Page::Entry
        };
    }

    fn back(&mut self) -> Result<bool> {
        match self.page {
            Page::Entry => return Ok(false),
            Page::OnlineRooms => self.page = Page::Entry,
            Page::LanSetup | Page::LanInvitation => self.page = Page::Entry,
            Page::LanMaps | Page::LanAddress { .. } => self.page = Page::LanSetup,
            Page::CheckingLanHost => self.stop_lan_host_check(None),
            Page::Leaving { .. } => (),
            Page::Browse => self.finish_leaving(None),
            Page::Connecting | Page::Joining | Page::Queue | Page::Room => {
                let request = if self.intent == Intent::Quick {
                    LeaveRequest::Matchmaking
                } else {
                    LeaveRequest::Room
                };
                self.check = None;
                self.preparation = StartPreparation::default();
                self.chat.open = false;
                if let Err(error) = self.request(request.message()) {
                    self.finish_leaving(Some(error.to_string()));
                } else {
                    self.page = Page::Leaving {
                        request,
                        deadline: Instant::now() + ROOM_REPLY_TIMEOUT,
                    };
                }
            }
        }
        Ok(true)
    }

    fn update(&mut self, message: CtrlOut) -> Result<bool> {
        if let Page::Leaving { request, deadline } = self.page {
            return match (request, message) {
                (LeaveRequest::Room, CtrlOut::Left)
                | (LeaveRequest::Matchmaking, CtrlOut::QueueCanceled) => {
                    self.finish_leaving(None);
                    Ok(true)
                }
                (
                    LeaveRequest::Matchmaking,
                    CtrlOut::Error {
                        reason: Fault::Playing,
                    },
                ) => {
                    // 빠른 대전이 이미 시작됐다면 같은 좌석을 일반 퇴장으로 정리한다.
                    if let Err(error) = self.request(CtrlIn::Leave) {
                        self.finish_leaving(Some(error.to_string()));
                        return Ok(true);
                    }
                    self.page = Page::Leaving {
                        request: LeaveRequest::Room,
                        deadline,
                    };
                    Ok(false)
                }
                _ => Ok(false),
            };
        }
        match message {
            CtrlOut::Welcome { player } => {
                self.local = Some(player);
                if self.intent == Intent::Browse {
                    self.request(CtrlIn::List)?;
                } else if let Some(create) = self.host_create.take() {
                    self.request(create)?;
                } else {
                    self.begin_check(None, None)?;
                }
            }
            CtrlOut::Rooms { rooms } => {
                self.rooms = rooms.into_iter().filter(joinable).collect();
                self.selected = selected_room(&self.rooms, self.selected).map(|room| room.id);
                if self.page == Page::Connecting {
                    self.page = Page::Browse;
                }
            }
            CtrlOut::Queued => self.page = Page::Queue,
            CtrlOut::Room { room } => {
                if matches!(self.round, Some(Round::Returning { .. })) {
                    if !self
                        .room
                        .as_ref()
                        .is_some_and(|previous| room_after_round(previous, &room, self.local))
                    {
                        return Ok(false);
                    }
                    log::info!(
                        "JOL returned to room {} at revision {}",
                        room.id,
                        room.revision
                    );
                    self.round = None;
                }
                if !self.room.as_ref().is_some_and(|old| old.id == room.id)
                    || !room
                        .players
                        .iter()
                        .any(|player| Some(player.id) == self.local)
                {
                    self.chat = RoomChat::default();
                }
                if room.phase != RoomPhase::Lobby {
                    self.chat.open = false;
                }
                let key = (room.id, room.revision);
                if self.room.as_ref().map(|old| (old.id, old.revision)) != Some(key) {
                    if !self
                        .room
                        .as_ref()
                        .is_some_and(|old| old.id == room.id && old.phase != RoomPhase::Lobby)
                    {
                        self.error = None;
                    }
                    self.starting = false;
                    self.ready_sent = None;
                    self.check = None;
                }
                self.preparation.reconcile(&room, self.local);
                self.room = Some(room);
                self.page = Page::Room;
                if self.intent == Intent::Quick && self.can_ready() {
                    self.begin_check(Some(key), None)?;
                }
            }
            CtrlOut::PrepareStart {
                room,
                revision,
                attempt,
                settings,
            } => {
                let Some(current) = self.room.as_ref().filter(|current| current.id == room) else {
                    return Ok(false);
                };
                if !self.preparation.begin(
                    current,
                    self.local,
                    revision,
                    attempt,
                    settings,
                    &self.sources,
                ) {
                    return Ok(false);
                }
                self.starting = true;
                self.chat.open = false;
                self.error = None;
            }
            CtrlOut::StartAborted {
                room,
                attempt,
                reason,
            } => {
                if !self.preparation.matches(room, attempt) {
                    return Ok(false);
                }
                let error = tr(super::jol_game::start_failure_key(reason));
                if self.intent == Intent::Quick {
                    self.finish_leaving(Some(error));
                } else {
                    self.preparation = StartPreparation::default();
                    self.starting = false;
                    self.ready_sent = None;
                    self.error = Some(error);
                }
            }
            CtrlOut::Left | CtrlOut::QueueCanceled => {
                self.finish_leaving(None);
            }
            CtrlOut::Error {
                reason: Fault::Chat,
            } => {
                self.chat.error = Some(invalid_chat());
                return Ok(self.chat.open);
            }
            CtrlOut::Error { reason } => {
                if self.page == Page::Joining
                    && matches!(reason, Fault::UnknownRoom | Fault::Full | Fault::Playing)
                {
                    self.room = None;
                    self.rooms.clear();
                    self.page = Page::Browse;
                    self.request(CtrlIn::List)?;
                } else if matches!(self.page, Page::Connecting | Page::Joining) {
                    return Err(reason.into());
                }
                self.error = Some(reason.to_string());
                self.ready_sent = None;
                self.starting = false;
            }
            CtrlOut::Chat { player, text } => {
                if self.page != Page::Room || self.round.is_some() {
                    return Ok(false);
                }
                let Some(room) = self
                    .room
                    .as_ref()
                    .filter(|room| room.players.iter().any(|seat| Some(seat.id) == self.local))
                else {
                    return Ok(false);
                };
                // 같은 방의 권위 있는 에코만 기록하고 좌석 교체 뒤에도 발신 이름을 보존한다.
                return Ok(self.chat.receive(room, player, text) && self.chat.open);
            }
        }
        Ok(true)
    }

    fn can_ready(&self) -> bool {
        let Some(room) = &self.room else {
            return false;
        };
        can_ready(room, self.local)
            && self.check.is_none()
            && self.ready_sent != Some((room.id, room.revision))
    }

    fn can_start(&self) -> bool {
        self.intent != Intent::Quick
            && !self.starting
            && self
                .room
                .as_ref()
                .is_some_and(|room| can_start(room, self.local))
    }

    fn can_chat(&self) -> bool {
        !self.starting
            && self.controller.is_some()
            && self.displayed_room().is_some_and(|room| {
                room.phase == RoomPhase::Lobby
                    && room.players.iter().any(|seat| Some(seat.id) == self.local)
            })
    }

    fn can_enter_match(&self) -> bool {
        self.page == Page::Room && self.round.is_none() && self.room.is_some()
    }

    fn select(&mut self, choice: usize, window: &PlatformWindow) -> Result<bool> {
        self.error = None;
        if choice == 1 {
            return self.back();
        }
        match (self.page, self.entry, choice) {
            (Page::Entry, Entry::Online, 0) => self.page = Page::OnlineRooms,
            (Page::Entry, Entry::Online, 2) => self.connect_online(Intent::Quick)?,
            (Page::OnlineRooms, _, 2) => self.connect_online(Intent::Create)?,
            (Page::OnlineRooms, _, 0) => self.connect_online(Intent::Browse)?,
            (Page::Entry, Entry::Lan, 0) => self.choose_lan_host()?,
            (Page::LanSetup, _, 0) => self.choose_lan_address()?,
            (Page::LanSetup, _, 2) if !self.local_maps.is_empty() => {
                self.local_maps.begin(&self.config.map);
                self.page = Page::LanMaps;
            }
            (Page::LanSetup, _, 3) if !self.config.map.is_empty() => {
                self.config.slots = if self.config.slots >= self.lan_max_seats() {
                    MIN_SEATS
                } else {
                    self.config.slots.clamp(MIN_SEATS - 1, MAX_SEATS - 1) + 1
                };
            }
            (Page::LanMaps, _, 0) => {
                if let Some(map) = self.local_maps.selected() {
                    self.config.slots = self.config.slots.clamp(MIN_SEATS, map.max_seats);
                    self.config.map.clone_from(&map.file);
                    self.page = Page::LanSetup;
                }
            }
            (Page::LanMaps, _, 2) => self.local_maps.next(),
            (Page::Entry | Page::LanInvitation, Entry::Lan, 2) => self.join_lan(window)?,
            (Page::LanInvitation, Entry::Lan, 0) if invitation_picker_available() => {
                self.pick_lan_invitation(window)?;
            }
            (Page::LanAddress { index }, _, 0) => {
                let address = self
                    .lan_addresses
                    .get(index)
                    .copied()
                    .with_context(|| tr("JIM:JolGuiLanAddressUnavailable"))?;
                self.check_lan_host(SocketAddr::from((address, 0)))?;
            }
            (Page::LanAddress { index }, _, 2) if self.lan_addresses.len() > 1 => {
                self.page = Page::LanAddress {
                    index: (index + 1) % self.lan_addresses.len(),
                };
            }
            (Page::Browse, _, 0) => {
                if let Some(room) = selected_room(&self.rooms, self.selected) {
                    self.request(CtrlIn::Join { room: room.id })?;
                    self.page = Page::Joining;
                }
            }
            (Page::Browse, _, 2) if self.rooms.len() > 1 => {
                self.selected = next_room(&self.rooms, self.selected);
            }
            (Page::Browse, _, 2) => self.request(CtrlIn::List)?,
            (Page::Room, _, 0) if self.can_ready() => {
                let room = self.room.as_ref().context("JOL room disappeared")?;
                self.begin_check(Some((room.id, room.revision)), None)?;
            }
            (Page::Room, _, 3) if self.can_chat() => self.chat.open = true,
            (Page::Room, _, 2) if self.can_start() => {
                let room = self.room.as_ref().context("JOL room disappeared")?;
                self.request(CtrlIn::Start {
                    revision: room.revision,
                })?;
                self.starting = true;
            }
            _ => {}
        }
        Ok(true)
    }

    fn view(&self) -> ShellBox {
        if self.chat.open {
            return self.chat_view();
        }
        let back = tr(if self.page == Page::Queue {
            "JIM:Cancel"
        } else {
            "GUI:Back"
        });
        let connecting = || {
            tr(match self.entry {
                Entry::Online => "JIM:ContactingOnline",
                Entry::Lan => "JIM:JolGuiLanConnecting",
            })
        };
        let (body, first, third, first_enabled, third_enabled) = match (self.page, self.entry) {
            (Page::Entry, Entry::Online) => (
                tr("JIM:JolGuiOnline"),
                tr("JIM:JolGuiRooms"),
                tr("JIM:JolGuiQuick"),
                true,
                true,
            ),
            (Page::Entry, Entry::Lan) => (
                tr("JIM:JolGuiLan"),
                tr("JIM:JolGuiHost"),
                tr("JIM:JolGuiJoin"),
                true,
                true,
            ),
            (Page::OnlineRooms, _) => (
                tr("JIM:JolGuiRooms"),
                tr("JIM:JolGuiBrowse"),
                tr("JIM:JolGuiCreate"),
                true,
                true,
            ),
            (Page::LanSetup, _) => (
                if self.config.map.is_empty() {
                    tr("JIM:JolGuiLanNoMap")
                } else {
                    tr_fill(
                        "JIM:JolGuiLanSetup",
                        &[
                            ("map", &self.lan_map_title()),
                            ("slots", &self.config.slots),
                        ],
                    )
                },
                tr("JIM:JolGuiLanContinue"),
                tr("JIM:ChooseMap"),
                !self.config.map.is_empty(),
                !self.local_maps.is_empty(),
            ),
            (Page::LanMaps, _) => {
                let (position, total) = self.local_maps.position();
                let body = self.local_maps.selected().map_or_else(
                    || tr("JIM:JolGuiLanMapNotFound"),
                    |map| {
                        tr_fill(
                            "JIM:JolGuiLanMapSearch",
                            &[
                                ("title", &map.title),
                                ("file", &map.file),
                                ("position", &position),
                                ("total", &total),
                                ("slots", &map.max_seats),
                            ],
                        )
                    },
                );
                (
                    body,
                    tr("JIM:JolGuiLanUseMap"),
                    tr("JIM:JolGuiLanNextMap"),
                    total != 0,
                    total > 1,
                )
            }
            (Page::LanAddress { index }, _) => {
                let address = self
                    .lan_addresses
                    .get(index)
                    .copied()
                    .unwrap_or(Ipv4Addr::LOCALHOST);
                (
                    tr_fill(
                        if address.is_loopback() {
                            "JIM:JolGuiLanSameDevice"
                        } else {
                            "JIM:JolGuiLanAddress"
                        },
                        &[("address", &address), ("map", &self.config.map)],
                    ),
                    tr("JIM:JolGuiHost"),
                    tr("JIM:JolGuiLanNextAddress"),
                    true,
                    self.lan_addresses.len() > 1,
                )
            }
            (Page::LanInvitation, _) => (
                tr("JIM:JolGuiLanRetryInvite"),
                tr("JIM:JolGuiLanOpenInvite"),
                tr("JIM:JolGuiJoin"),
                invitation_picker_available(),
                true,
            ),
            (Page::Connecting | Page::Joining, _) => (
                connecting(),
                tr("JIM:JolGuiBrowse"),
                String::new(),
                false,
                false,
            ),
            (Page::CheckingLanHost, _) => (
                tr("JIM:JolGuiLanChecking"),
                String::new(),
                String::new(),
                false,
                false,
            ),
            (Page::Queue, _) => (
                tr("JIM:JolGuiQueued"),
                tr("JIM:JolGuiQuick"),
                String::new(),
                false,
                false,
            ),
            (Page::Browse, _) => {
                let selection = selected_room(&self.rooms, self.selected);
                let text = selection.map_or_else(|| tr("JIM:JolGuiEmpty"), |room| room_text(room));
                let cycle = self.rooms.len() > 1;
                (
                    text,
                    tr("JIM:JolGuiJoin"),
                    tr(if cycle {
                        "JIM:JolGuiNext"
                    } else {
                        "JIM:JolGuiRefresh"
                    }),
                    selection.is_some(),
                    true,
                )
            }
            (Page::Room, _) => {
                let mut body = self.room.as_ref().map_or_else(connecting, room_text);
                if self.hosted_invitation {
                    body.push_str("\n\n");
                    body.push_str(&tr_fill(
                        "JIM:JolGuiLanInvitationPath",
                        &[("path", &self.invitation.display())],
                    ));
                }
                (
                    body,
                    tr("JIM:JolGuiReady"),
                    tr("JIM:JolGuiStart"),
                    self.can_ready(),
                    self.can_start(),
                )
            }
            (Page::Leaving { .. }, _) => (
                tr("JIM:JolGuiLeaving"),
                String::new(),
                String::new(),
                false,
                false,
            ),
        };
        let body = match &self.error {
            Some(error) => format!("{body}\n\n{error}"),
            None => body,
        };
        let box_view = ShellBox::message(body, first, back, third)
            .disabled(control::OK, !first_enabled)
            .disabled(control::CANCEL, matches!(self.page, Page::Leaving { .. }))
            .disabled(control::THIRD, !third_enabled);
        match self.page {
            Page::Room => box_view
                .button(CHAT_BUTTON, tr("JIM:JolGuiChat"))
                .disabled(CHAT_BUTTON, !self.can_chat())
                .footer(Footer {
                    list: false,
                    raised: &[(CHAT_BUTTON, control::THIRD)],
                }),
            Page::LanSetup => box_view
                .button(
                    LAN_SEATS,
                    tr_fill("JIM:JolGuiLanSeats", &[("slots", &self.config.slots)]),
                )
                .disabled(
                    LAN_SEATS,
                    self.config.map.is_empty() || self.lan_max_seats() == MIN_SEATS,
                )
                .footer(Footer {
                    list: false,
                    raised: &[(LAN_SEATS, control::THIRD)],
                }),
            Page::LanMaps => box_view.with_edit(LAN_MAP_SEARCH, 96),
            _ => box_view,
        }
    }

    fn chat_view(&self) -> ShellBox {
        let mut lines = self.chat.lines().rev().peekable();
        let mut body = tr("JIM:JolGuiChat");
        if let Some(error) = &self.chat.error {
            body.push_str("\n\n");
            body.push_str(error);
        }
        if lines.peek().is_none() {
            body.push_str("\n\n");
            body.push_str(&tr("JIM:JolGuiChatEmpty"));
        }
        for (name, text) in lines {
            body.push('\n');
            body.push_str(&tr_fill(
                "JIM:JolGuiChatLine",
                &[("name", &name), ("text", &text)],
            ));
        }
        ShellBox::message(
            body,
            tr("JIM:JolGuiChatSend"),
            tr("GUI:Back"),
            String::new(),
        )
        .with_edit(CHAT_EDIT, jimao_jol_protocol::MAX_CHAT_BYTES as i32)
        .disabled(control::OK, !self.can_chat())
    }
}

fn invitation_picker_available() -> bool {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        super::mod_import_picker::available()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

fn invalid_chat() -> String {
    tr_fill(
        "JIM:JolGuiChatInvalid",
        &[("bytes", &jimao_jol_protocol::MAX_CHAT_BYTES)],
    )
}

fn room_after_round(previous: &RoomState, next: &RoomState, local: Option<PlayerId>) -> bool {
    next.id == previous.id
        && next.revision > previous.revision
        && next.phase == RoomPhase::Lobby
        && next.players.iter().any(|member| Some(member.id) == local)
}

fn joinable(room: &RoomState) -> bool {
    room.phase == RoomPhase::Lobby && room.players.len() < usize::from(room.settings.slots)
}

fn selected_room(rooms: &[RoomState], selected: Option<RoomId>) -> Option<&RoomState> {
    selected
        .and_then(|id| rooms.iter().find(|room| room.id == id))
        .or_else(|| rooms.first())
}

fn next_room(rooms: &[RoomState], selected: Option<RoomId>) -> Option<RoomId> {
    let next = selected
        .and_then(|id| rooms.iter().position(|room| room.id == id))
        .map_or(0, |at| at + 1);
    rooms
        .get(next)
        .or_else(|| rooms.first())
        .map(|room| room.id)
}

fn can_ready(room: &RoomState, local: Option<PlayerId>) -> bool {
    room.phase == RoomPhase::Lobby
        && room
            .players
            .iter()
            .any(|player| Some(player.id) == local && !player.ready)
}

fn can_start(room: &RoomState, local: Option<PlayerId>) -> bool {
    room.phase == RoomPhase::Lobby
        && Some(room.host) == local
        && room.players.len() >= 2
        && room.players.iter().all(|player| player.ready)
}

fn room_text(room: &RoomState) -> String {
    let mut text = tr_fill(
        "JIM:JolGuiRoomInfo",
        &[
            ("id", &room.id),
            ("map", &room.settings.map),
            ("count", &room.players.len()),
            ("slots", &room.settings.slots),
        ],
    );
    for player in &room.players {
        let status = if player.ready {
            "JIM:JolGuiReady"
        } else {
            "JIM:JolGuiWaiting"
        };
        let host = if player.id == room.host { " *" } else { "" };
        text.push_str(&format!("\n{}{host}   {}", player.name, tr(status)));
    }
    if let Some(status) = match room.phase {
        RoomPhase::Preparing => Some("JIM:JolStartPreparing"),
        RoomPhase::Loading => Some("JIM:JolStartLoading"),
        RoomPhase::Lobby | RoomPhase::Playing => None,
    } {
        text.push_str("\n\n");
        text.push_str(&tr(status));
    }
    text
}

fn show(state: &mut AppState, lobby: Box<Lobby>) {
    let next = lobby.view();
    let editor = next.edit.map(|edit| (next.dialog, edit.id));
    state.frontend.jol_gui = Some(lobby);
    if let Some(active) = &mut state.frontend.shell_message_box
        && matches!(active.purpose, ShellMessageBoxPurpose::JolGui)
        && active.shell_box.dialog == next.dialog
        && active.shell_box.edit == next.edit
    {
        active.shell_box = next;
        state.platform.window.request_redraw();
        return;
    }
    App::close_shell_message_box_from_controller(&mut state.frontend);
    App::open_shell_message_box(
        &state.platform.window,
        &state.renderer,
        &mut state.frontend,
        &state.process_assets,
        &state.persistence.options_profile,
        next,
        ShellMessageBoxPurpose::JolGui,
    );
    if let Some((dialog, id)) = editor
        && let Some(active) = state.frontend.shell_message_box.as_ref()
    {
        let parts =
            super::frontend::shell_layout::shell_box_parts(&state.renderer.gpu, &active.shell_box);
        let controller = &mut state.frontend.shell_controller;
        crate::ui::shell::menu_page::sync_box(controller, &active.shell_box, &parts);
        controller.focus_control(dialog, Some(id));
        if id == LAN_MAP_SEARCH
            && let Some(lobby) = &state.frontend.jol_gui
        {
            controller.set_text(dialog, id, lobby.local_maps.query());
        }
    }
}

fn editor(state: &AppState) -> Option<(crate::ui::shell::descriptor::DialogResourceId, u16)> {
    let active = state.frontend.shell_message_box.as_ref()?;
    let lobby = state.frontend.jol_gui.as_ref()?;
    let id = active.shell_box.edit?.id;
    (matches!(active.purpose, ShellMessageBoxPurpose::JolGui)
        && ((id == CHAT_EDIT && lobby.chat.open && lobby.displayed_room().is_some())
            || (id == LAN_MAP_SEARCH && lobby.page == Page::LanMaps))
        && state.frontend.shell_controller.top_id() == Some(active.shell_box.dialog))
    .then_some((active.shell_box.dialog, id))
}

pub(crate) fn chat_ime_rect(state: &AppState) -> Option<crate::ui::shell::geom::RectPx> {
    let (dialog, id) = editor(state)?;
    let controller = &state.frontend.shell_controller;
    if controller.focused_control(dialog) != Some(id) {
        return None;
    }
    let node = controller.control(dialog, id)?;
    controller.gui().tree().screen_rect(node).ok()
}

pub(crate) fn chat_text(state: &mut AppState, text: &str) {
    if chat_ime_rect(state).is_some() {
        chat_input(state, jimao_gui::InputEvent::Text(text.to_owned()));
    }
}

#[cfg(target_os = "android")]
pub(crate) fn chat_edit_state(state: &AppState) -> Option<(String, usize)> {
    let (dialog, id) = editor(state)?;
    let controller = &state.frontend.shell_controller;
    let text = controller.text(dialog, id);
    let caret = match controller.prop(dialog, id, jimao_gui::Prop::Caret) {
        Some(jimao_gui::Value::Int(caret)) => usize::try_from(*caret).unwrap_or(0),
        _ => text.chars().count(),
    };
    Some((text, caret))
}

#[cfg(target_os = "android")]
pub(crate) fn chat_backspace(state: &mut AppState) {
    if chat_ime_rect(state).is_some() {
        chat_input(state, jimao_gui::InputEvent::Key(jimao_gui::Key::Backspace));
    }
}

fn chat_input(state: &mut AppState, event: jimao_gui::InputEvent) {
    let Some((dialog, id)) = editor(state) else {
        return;
    };
    let controller = &mut state.frontend.shell_controller;
    controller.on_input(event);
    let _ = controller.drain_events();
    if id == LAN_MAP_SEARCH
        && let Some(lobby) = &mut state.frontend.jol_gui
        && lobby.local_maps.search(controller.text(dialog, id))
        && let Some(active) = &mut state.frontend.shell_message_box
    {
        active.shell_box = lobby.view();
    }
    state.platform.window.request_redraw();
}

pub(crate) fn chat_key(state: &mut AppState, event: &winit::event::KeyEvent) -> bool {
    use winit::keyboard::{KeyCode, PhysicalKey};

    let Some((dialog, id)) = editor(state) else {
        return false;
    };
    if !event.state.is_pressed() {
        return true;
    }
    let code = match event.physical_key {
        PhysicalKey::Code(code) => Some(code),
        _ => None,
    };
    let modifiers = state.platform.live_modifiers;
    match code {
        Some(KeyCode::Enter | KeyCode::NumpadEnter) if !event.repeat && !modifiers.alt_key() => {
            if id == CHAT_EDIT {
                let _ = answer_chat(state, 0);
            } else if state
                .frontend
                .jol_gui
                .as_ref()
                .is_some_and(|lobby| lobby.local_maps.selected().is_some())
            {
                App::resolve_shell_message_box(state, 0);
            }
        }
        Some(KeyCode::Escape) => {
            App::resolve_shell_message_box(state, 1);
        }
        Some(KeyCode::Enter | KeyCode::NumpadEnter) => {}
        _ => {
            let focused = state.frontend.shell_controller.focused_control(dialog) == Some(id);
            let text = event.text.as_deref().filter(|_| focused);
            if let Some(input) =
                crate::ui::shell::controller::gui_input(code, modifiers.shift_key(), text)
            {
                chat_input(state, input);
            }
        }
    }
    true
}

pub(crate) fn answer_chat(state: &mut AppState, answer: usize) -> bool {
    let Some((dialog, CHAT_EDIT)) = editor(state) else {
        return false;
    };
    let Some(mut lobby) = state.frontend.jol_gui.take() else {
        return false;
    };
    if answer == 0 && lobby.can_chat() {
        let text = state.frontend.shell_controller.text(dialog, CHAT_EDIT);
        lobby.chat.error = match RoomChat::command(text) {
            Some(command) => match lobby.request(command) {
                Ok(()) => {
                    state
                        .frontend
                        .shell_controller
                        .set_text(dialog, CHAT_EDIT, "");
                    None
                }
                Err(_) => Some(tr("JIM:JolGuiChatUnavailable")),
            },
            None => Some(invalid_chat()),
        };
    } else if answer == 1 {
        lobby.chat.open = false;
        lobby.chat.error = None;
    }
    show(state, lobby);
    true
}

fn notice(state: &mut AppState, message: String) {
    App::open_shell_notice(
        &state.platform.window,
        &state.renderer,
        &mut state.frontend,
        &state.process_assets,
        &state.persistence.options_profile,
        message,
    );
}

fn report(state: &mut AppState, error: anyhow::Error) {
    log::warn!("JOL lobby: {error:#}");
    notice(
        state,
        tr_fill("JIM:JolGuiError", &[("details", &format!("{error:#}"))]),
    );
}

pub(crate) fn open(state: &mut AppState, entry: Entry) {
    let Some(config) = &state.platform.game_config else {
        notice(state, tr("JIM:JolGuiLocalRequired"));
        return;
    };
    let sources = state.process_assets.source_plan(&config.paths.ra2_dir);
    let settings_dir = config.paths.settings_dir().to_owned();
    let path = settings_dir.join(CONFIG_NAME);
    let mut lobby_config = match (entry, Config::read(&path)) {
        (Entry::Lan, Ok(None)) => {
            log::info!("JOL LAN is using local defaults");
            Config::local()
        }
        (Entry::Lan, Ok(Some(config))) => config,
        (Entry::Online, Ok(Some(config))) if config.name.is_some() && !config.map.is_empty() => {
            config
        }
        (Entry::Online, Ok(_)) => {
            notice(
                state,
                tr_fill("JIM:JolGuiConfigure", &[("path", &path.display())]),
            );
            return;
        }
        (_, Err(error)) => {
            report(state, error);
            return;
        }
    };
    let frontend = &state.frontend;
    let local_maps = if entry == Entry::Lan {
        let records = frontend.scenario_catalog.records();
        let local_maps = LocalMaps::from_catalog(records);
        if lobby_config.map.is_empty() {
            let preferred = records
                .get(frontend.skirmish_shell_state.selected_map_idx)
                .map(|map| map.file_name.as_str());
            if let Some(map) = local_maps.default_map(preferred, lobby_config.slots) {
                lobby_config.map.clone_from(&map.file);
            }
        }
        local_maps
    } else {
        LocalMaps::default()
    };
    let mut lobby = Lobby::new(lobby_config, sources, entry, &settings_dir);
    lobby.local_maps = local_maps;
    show(state, Box::new(lobby));
}

pub(crate) fn answer(state: &mut AppState, choice: usize) {
    let Some(mut lobby) = state.frontend.jol_gui.take() else {
        return;
    };
    match lobby.select(choice, &state.platform.window) {
        Ok(true) => show(state, lobby),
        Ok(false) => state.platform.window.request_redraw(),
        Err(error) => {
            lobby.error = Some(error.to_string());
            show(state, lobby);
        }
    }
}

pub(crate) fn finish_round(frontend: &mut FrontendState, complete: bool) {
    let Some(lobby) = frontend
        .jol_gui
        .as_mut()
        .filter(|lobby| matches!(lobby.round, Some(Round::Playing)))
    else {
        return;
    };
    if complete {
        lobby.intent = Intent::Browse;
        lobby.round = Some(Round::Returning {
            deadline: Instant::now() + ROOM_REPLY_TIMEOUT,
        });
    } else {
        frontend.jol_gui = None;
    }
}

pub(crate) fn keep_after_start_abort(frontend: &mut FrontendState, error: String) -> bool {
    let Some(lobby) = frontend.jol_gui.as_mut().filter(|lobby| {
        lobby.intent != Intent::Quick && matches!(lobby.round, Some(Round::Playing))
    }) else {
        return false;
    };
    lobby.round = Some(Round::Returning {
        deadline: Instant::now() + ROOM_REPLY_TIMEOUT,
    });
    lobby.error = Some(error);
    true
}

pub(crate) fn poll(state: &mut AppState) -> Option<Instant> {
    let mut lobby = state.frontend.jol_gui.take()?;
    let modal = state.frontend.shell_message_box.as_ref();
    if let Some(round) = &lobby.round {
        if matches!(round, Round::Playing) || modal.is_some() {
            state.frontend.jol_gui = Some(lobby);
            return None;
        }
    } else if !modal
        .is_some_and(|message| matches!(message.purpose, ShellMessageBoxPurpose::JolGui))
    {
        return None;
    }
    if state.frontend.screen != GameScreen::MainMenu {
        return None;
    }

    match advance(state, &mut lobby) {
        Err(error) if lobby.page == Page::CheckingLanHost => {
            lobby.stop_lan_host_check(Some(error.to_string()));
            show(state, lobby);
        }
        Err(error) if matches!(lobby.page, Page::Leaving { .. }) => {
            lobby.finish_leaving(Some(error.to_string()));
            show(state, lobby);
        }
        Err(error)
            if lobby.entry == Entry::Lan
                && lobby.page == Page::Connecting
                && lobby.intent == Intent::Browse =>
        {
            lobby.finish_leaving(Some(error.to_string()));
            lobby.page = Page::LanInvitation;
            show(state, lobby);
        }
        Err(error) => report(state, error),
        Ok(true) if lobby.round.is_none() => show(state, lobby),
        Ok(_) => state.frontend.jol_gui = Some(lobby),
    }
    state.frontend.jol_gui.as_ref().and_then(|lobby| {
        (!matches!(lobby.round, Some(Round::Playing))
            && (lobby.controller.is_some() || lobby.check.is_some()))
        .then(|| Instant::now() + Duration::from_millis(20))
    })
}

fn advance(state: &mut AppState, lobby: &mut Lobby) -> Result<bool> {
    let mut changed = false;
    if let Some(room) = lobby
        .controller
        .as_ref()
        .and_then(|controller| controller.take_match_room())
    {
        changed |= lobby.update(CtrlOut::Room { room })?;
    }
    if let Some((room, attempt, reason)) = lobby
        .controller
        .as_ref()
        .and_then(|controller| controller.take_match_abort())
    {
        changed |= lobby.update(CtrlOut::StartAborted {
            room,
            attempt,
            reason,
        })?;
    }
    while let Some(controller) = &lobby.controller {
        match controller.poll()? {
            Some(Event::Control(message)) => changed |= lobby.update(message)?,
            Some(Event::Start {
                start,
                player,
                channel,
            }) => {
                if matches!(lobby.page, Page::Leaving { .. }) {
                    continue;
                }
                if !lobby.can_enter_match()
                    || lobby.local != Some(player)
                    || !lobby
                        .room
                        .as_ref()
                        .is_some_and(|room| lobby.preparation.accepts(room, &start))
                {
                    channel.report_load_failed();
                    continue;
                }
                if let Err(error) = super::jol_quic::require_current_sources(state, &lobby.sources)
                {
                    channel.report_load_failed();
                    if lobby.intent == Intent::Quick {
                        return Err(error);
                    }
                    log::warn!("JOL start resource selection changed: {error:#}");
                    lobby.error = Some(tr("JIM:JolStartContentMismatch"));
                    return Ok(true);
                }
                let controller = Rc::clone(controller);
                if let Err(error) =
                    super::jol_quic::enter_native_game(state, controller, start, player, channel)
                {
                    if lobby.intent == Intent::Quick {
                        return Err(error);
                    }
                    log::warn!("JOL start could not install local loading: {error:#}");
                    lobby.error = Some(tr("JIM:JolStartUnavailable"));
                    return Ok(true);
                }
                App::close_shell_message_box_from_controller(&mut state.frontend);
                lobby.chat.open = false;
                lobby.chat.error = None;
                lobby.round = Some(Round::Playing);
                return Ok(false);
            }
            Some(Event::Closed(error)) => anyhow::bail!("{error}"),
            None => break,
        }
    }
    if let Some(Round::Returning { deadline }) = lobby.round {
        anyhow::ensure!(
            Instant::now() < deadline,
            "JOL room did not return after the match"
        );
    }
    if let Page::Leaving { deadline, .. } = lobby.page
        && Instant::now() >= deadline
    {
        lobby.finish_leaving(Some(tr("JIM:JolGuiLeaveTimeout")));
        return Ok(true);
    }
    changed |= lobby.poll_check()?;
    if let Some(controller) = &lobby.controller {
        changed |= lobby.preparation.poll(controller)?;
    }
    Ok(changed)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::map::skirmish_scenarios::{
        SkirmishScenarioKind, SkirmishScenarioRecord, SkirmishScenarioSource,
    };
    use jimao_jol_protocol::{Content, Player, Settings};

    #[test]
    fn default_lan_map_uses_eligible_local_selection_or_first_local_map() {
        let map = |name: &str, capacity| {
            let mut map = SkirmishScenarioRecord::random_map_sentinel(0, name, capacity);
            map.kind = SkirmishScenarioKind::ConcreteMap;
            map.file_name = name.to_owned();
            map
        };
        let mut remote = map("downloaded.mmx", 2);
        remote.source = SkirmishScenarioSource::Online("online".to_owned());
        let mut too_many = map("four-minimum.mmx", 4);
        too_many.min_players = Some(4);
        let rows = [
            remote,
            SkirmishScenarioRecord::random_map_sentinel(0, "Random", 8),
            too_many,
            map("first.mmx", 2),
            map("selected.mmx", 3),
        ];
        let mut catalog = LocalMaps::from_catalog(&rows);
        assert_eq!(
            catalog
                .default_map(Some("selected.mmx"), 2)
                .map(|map| map.file.as_str()),
            Some("selected.mmx")
        );
        assert_eq!(
            catalog
                .default_map(Some("downloaded.mmx"), 2)
                .map(|map| map.file.as_str()),
            Some("first.mmx")
        );
        assert!(
            LocalMaps::from_catalog(&rows[..3])
                .default_map(None, 2)
                .is_none()
        );
        catalog.begin("first.mmx");
        assert!(catalog.search("SeLeCtEd".to_owned()));
        assert_eq!(catalog.selected().unwrap().max_seats, 3);
        assert!(catalog.search("downloaded".to_owned()));
        assert!(catalog.selected().is_none());
    }

    #[test]
    fn guest_lan_configuration_only_needs_the_invitation_override() {
        let configured: Config =
            serde_json::from_str(r#"{"lan":{"invitation":"share.json"}}"#).unwrap();
        let lan = configured.lan.unwrap();
        assert_eq!(lan.invitation.as_deref(), Some(Path::new("share.json")));
        assert!(lan.bind.is_none());
        assert!(configured.name.is_none());
        assert!(configured.map.is_empty());
        assert_eq!(configured.slots, 2);
    }

    fn connected_lobby() -> (Lobby, tokio::sync::mpsc::Receiver<CtrlIn>) {
        let sources = super::super::process_assets::ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        )
        .source_plan(Path::new("."));
        let config = serde_json::from_str(r#"{"name":"Host","map":"Death.mmx"}"#).unwrap();
        let mut lobby = Lobby::new(config, sources, Entry::Online, Path::new("."));
        let (controller, requests) = Controller::for_lobby_test();
        lobby.controller = Some(Rc::new(controller));
        (lobby, requests)
    }

    fn room(id: RoomId) -> RoomState {
        RoomState {
            id,
            host: 1,
            revision: 2,
            phase: RoomPhase::Lobby,
            settings: Settings {
                map: "Death.mmx".into(),
                content: Content {
                    simulation: [0; 32],
                    map: [1; 32],
                    effective_map: [2; 32],
                    terrain: [13; 32],
                    rules: 3,
                    team_ai: [4; 32],
                    extensions: [5; 32],
                },
                slots: 3,
                seed: 1,
                tick_ms: 33,
                input_delay: 2,
                max_lead: 4,
            },
            players: vec![Player {
                id: 1,
                seat: 0,
                name: "Host".into(),
                ready: false,
            }],
        }
    }

    #[test]
    fn room_chat_retains_same_room_history_and_leaves_readiness_unchanged() {
        let (mut lobby, mut requests) = connected_lobby();
        let mut current = room(1);
        lobby.local = Some(current.host);
        lobby
            .update(CtrlOut::Room {
                room: current.clone(),
            })
            .unwrap();
        assert!(lobby.can_chat());
        lobby.chat.open = true;
        lobby.ready_sent = Some((current.id, current.revision));

        let sent = RoomChat::command("안녕하세요".into()).unwrap();
        lobby.request(sent.clone()).unwrap();
        assert_eq!(requests.try_recv().unwrap(), sent);
        assert_eq!(lobby.chat.lines().count(), 0);
        assert!(
            lobby
                .update(CtrlOut::Chat {
                    player: current.host,
                    text: "안녕하세요".into()
                })
                .unwrap()
        );
        assert!(
            !lobby
                .update(CtrlOut::Chat {
                    player: 99,
                    text: "other room".into()
                })
                .unwrap()
        );
        assert!(
            lobby
                .update(CtrlOut::Error {
                    reason: Fault::Chat
                })
                .unwrap()
        );
        assert_eq!(lobby.ready_sent, Some((current.id, current.revision)));

        current.revision += 1;
        lobby.update(CtrlOut::Room { room: current }).unwrap();
        assert_eq!(lobby.chat.lines().next(), Some(("Host", "안녕하세요")));
        lobby.back().unwrap();
        assert_eq!(requests.try_recv().unwrap(), CtrlIn::Leave);
        assert!(
            !lobby
                .update(CtrlOut::Chat {
                    player: 1,
                    text: "late".into()
                })
                .unwrap()
        );
        lobby.update(CtrlOut::Left).unwrap();
        assert_eq!(lobby.chat.lines().count(), 0);
        assert!(!lobby.chat.open);
        assert!(!lobby.can_chat());
    }

    #[test]
    fn room_size_can_be_configured_and_existing_profiles_open_two_seats() {
        let existing = r#"{"name":"Host","map":"Death.mmx"}"#;
        let larger = r#"{"name":"Host","map":"Arctic.map","slots":8}"#;
        assert_eq!(serde_json::from_str::<Config>(existing).unwrap().slots, 2);
        assert_eq!(serde_json::from_str::<Config>(larger).unwrap().slots, 8);
    }

    #[test]
    fn browser_preserves_exact_room_ids_and_wraps_selection() {
        let rooms = [room(1), room(u64::MAX)];
        assert_eq!(
            selected_room(&rooms, Some(u64::MAX)).map(|room| room.id),
            Some(u64::MAX)
        );
        assert_eq!(next_room(&rooms, Some(u64::MAX)), Some(1));
        assert_eq!(next_room(&rooms, Some(2)), Some(1));
    }

    #[test]
    fn room_return_requires_the_post_match_revision_and_own_seat() {
        let previous = room(1);
        let mut next = previous.clone();
        assert!(!room_after_round(&previous, &next, Some(1)));
        next.revision += 1;
        next.phase = RoomPhase::Playing;
        assert!(!room_after_round(&previous, &next, Some(1)));
        next.phase = RoomPhase::Lobby;
        assert!(!room_after_round(&previous, &next, Some(9)));
        assert!(room_after_round(&previous, &next, Some(1)));
        next.id = 2;
        assert!(!room_after_round(&previous, &next, Some(1)));
    }

    #[test]
    fn room_controls_follow_authoritative_seats_and_readiness() {
        let mut room = room(1);
        assert!(can_ready(&room, Some(1)));
        assert!(!can_ready(&room, Some(9)));
        room.players[0].ready = true;
        assert!(!can_start(&room, Some(1)));
        room.players.push(Player {
            id: 9,
            seat: 1,
            name: "Guest".into(),
            ready: true,
        });
        assert!(can_start(&room, Some(1)));
        assert!(!can_start(&room, Some(9)));
        room.phase = RoomPhase::Playing;
        assert!(!joinable(&room));
        assert!(!can_start(&room, Some(1)));
    }

    #[test]
    fn cancelled_preflight_cannot_submit_create_queue_or_ready() {
        let pending = room(1);
        for (intent, page, commands, for_room, acknowledgement, destination) in [
            (
                Intent::Create,
                Page::Connecting,
                (
                    CtrlIn::Create {
                        settings: pending.settings.clone(),
                    },
                    CtrlIn::Leave,
                ),
                None,
                CtrlOut::Left,
                Page::OnlineRooms,
            ),
            (
                Intent::Quick,
                Page::Connecting,
                (
                    CtrlIn::Queue {
                        settings: pending.settings.clone(),
                    },
                    CtrlIn::CancelQueue,
                ),
                None,
                CtrlOut::QueueCanceled,
                Page::Entry,
            ),
            (
                Intent::Browse,
                Page::Room,
                (
                    CtrlIn::Ready {
                        revision: pending.revision,
                        content: pending.settings.content,
                    },
                    CtrlIn::Leave,
                ),
                Some((pending.id, pending.revision)),
                CtrlOut::Left,
                Page::OnlineRooms,
            ),
        ] {
            let (mut lobby, mut requests) = connected_lobby();
            lobby.intent = intent;
            lobby.page = page;
            lobby.room = for_room.map(|_| pending.clone());
            let (tx, result) = std::sync::mpsc::channel();
            tx.send(Ok(commands.0)).unwrap();
            lobby.check = Some(Check {
                for_room,
                host_bind: None,
                result,
            });
            assert!(lobby.back().unwrap());
            assert!(matches!(lobby.page, Page::Leaving { .. }));
            assert!(lobby.controller.is_some());
            assert_eq!(requests.try_recv().unwrap(), commands.1);
            assert!(!lobby.poll_check().unwrap());
            assert!(!lobby.update(CtrlOut::Welcome { player: 1 }).unwrap());
            assert!(
                !lobby
                    .update(CtrlOut::Room {
                        room: pending.clone()
                    })
                    .unwrap()
            );
            assert!(!lobby.can_enter_match());
            assert!(requests.try_recv().is_err());
            assert!(lobby.update(acknowledgement).unwrap());
            assert_eq!(lobby.page, destination);
            assert!(lobby.controller.is_none() && lobby.room.is_none());
        }
    }

    #[test]
    fn cancelling_a_quick_match_already_started_requests_leave() {
        let (mut lobby, mut requests) = connected_lobby();
        lobby.page = Page::Room;
        lobby.intent = Intent::Quick;
        lobby.room = Some(room(1));
        assert!(lobby.can_enter_match());
        assert!(lobby.back().unwrap());
        assert_eq!(requests.try_recv().unwrap(), CtrlIn::CancelQueue);
        assert!(!lobby.can_enter_match());
        assert!(
            !lobby
                .update(CtrlOut::Error {
                    reason: Fault::Playing
                })
                .unwrap()
        );
        assert_eq!(requests.try_recv().unwrap(), CtrlIn::Leave);
        assert!(!lobby.update(CtrlOut::QueueCanceled).unwrap());
        assert!(matches!(
            lobby.page,
            Page::Leaving {
                request: LeaveRequest::Room,
                ..
            }
        ));
        assert!(lobby.update(CtrlOut::Left).unwrap());
        assert_eq!(lobby.page, Page::Entry);
        assert!(lobby.controller.is_none());
    }

    #[test]
    fn stale_join_refreshes_the_connected_browser() {
        for reason in [Fault::UnknownRoom, Fault::Full, Fault::Playing] {
            let (mut lobby, mut requests) = connected_lobby();
            lobby.page = Page::Joining;
            lobby.selected = Some(1);
            lobby.local = Some(7);
            assert!(
                lobby
                    .update(CtrlOut::Rooms {
                        rooms: vec![room(1)]
                    })
                    .unwrap()
            );
            assert_eq!(lobby.page, Page::Joining);
            assert!(lobby.update(CtrlOut::Error { reason }).unwrap());
            assert_eq!(requests.try_recv().unwrap(), CtrlIn::List);
            assert_eq!(lobby.page, Page::Browse);
            assert!(lobby.controller.is_some());
            assert_eq!(lobby.local, Some(7));
            assert!(lobby.rooms.is_empty());
            assert_eq!(lobby.error.as_deref(), Some(reason.to_string().as_str()));
            assert!(
                lobby
                    .update(CtrlOut::Rooms {
                        rooms: vec![room(2)]
                    })
                    .unwrap()
            );
            assert_eq!(lobby.selected, Some(2));
        }
    }

    #[test]
    fn changed_room_revision_discards_completed_preflight() {
        let (mut lobby, mut requests) = connected_lobby();
        let previous = room(1);
        lobby.page = Page::Room;
        let (tx, result) = std::sync::mpsc::channel();
        tx.send(Ok(CtrlIn::Ready {
            revision: previous.revision,
            content: previous.settings.content,
        }))
        .unwrap();
        lobby.check = Some(Check {
            for_room: Some((previous.id, previous.revision)),
            host_bind: None,
            result,
        });
        lobby.room = Some(previous.clone());
        let mut current = previous;
        current.revision += 1;
        assert!(lobby.update(CtrlOut::Room { room: current }).unwrap());
        assert!(!lobby.poll_check().unwrap());
        assert!(requests.try_recv().is_err());
    }
}
