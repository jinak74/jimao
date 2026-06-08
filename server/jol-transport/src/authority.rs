use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
    time::Duration,
};

use jimao_jol_protocol::{
    Content, CtrlIn, CtrlOut, EndReason, Fault, GameIn, GameOut, MAX_CHAT_BYTES, MAX_PLAYERS,
    Match, MatchId, PlayerId, Room, RoomId, Settings, StartFailure, VERSION,
};
use tokio::{
    sync::{Notify, mpsc},
    time::Instant,
};

use crate::{Peer, ServerLimits, stream::EncodedMessage};

#[cfg(test)]
#[path = "authority_tests.rs"]
mod tests;

// 최대 인원의 입장과 준비 알림에 환영, 개시, 첫 프레임 전 취소 알림을 더한다.
pub(crate) const CONTROL_QUEUE: usize = MAX_PLAYERS as usize * 2 + 7;
pub(crate) const GAME_QUEUE: usize = 34;

pub(crate) type ControlTx = mpsc::Sender<Arc<CtrlOut>>;
pub(crate) type GameTx = mpsc::Sender<Arc<GameMessage>>;

pub(crate) enum GameMessage {
    Start {
        match_id: MatchId,
        message: EncodedMessage,
    },
    Frame(EncodedMessage),
    End(EndReason),
}

pub(crate) struct Authority {
    limits: ServerLimits,
    players: BTreeMap<PlayerId, ConnectedPlayer>,
    rooms: BTreeMap<RoomId, Room>,
    preparations: BTreeMap<RoomId, PreparingStart>,
    matches: BTreeMap<RoomId, RunningMatch>,
    clock_waker: Arc<Notify>,
    quick_rooms: BTreeSet<RoomId>,
    queue: VecDeque<QueueEntry>,
    next_player: PlayerId,
    next_room: RoomId,
    next_match: MatchId,
}

struct ConnectedPlayer {
    name: String,
    room: Option<RoomId>,
    peer: Peer,
    control: ControlTx,
    game: GameTx,
}

struct QueueEntry {
    player: PlayerId,
    settings: Settings,
}

struct PreparingStart {
    attempt: MatchId,
    revision: u64,
    content: Content,
    awaiting: BTreeSet<PlayerId>,
    deadline: Instant,
}

struct RunningMatch {
    game: Match,
    next_tick: Option<Instant>,
    loading: BTreeSet<PlayerId>,
    loading_deadline: Instant,
    last_progress: BTreeMap<PlayerId, Instant>,
}

impl Authority {
    pub(crate) fn new(limits: ServerLimits) -> Self {
        Self {
            limits,
            players: BTreeMap::new(),
            rooms: BTreeMap::new(),
            preparations: BTreeMap::new(),
            matches: BTreeMap::new(),
            clock_waker: Arc::new(Notify::new()),
            quick_rooms: BTreeSet::new(),
            queue: VecDeque::new(),
            next_player: 1,
            next_room: 1,
            next_match: 1,
        }
    }

    pub(crate) fn clock_waker(&self) -> Arc<Notify> {
        Arc::clone(&self.clock_waker)
    }

    fn has_clock_work(&self) -> bool {
        !self.preparations.is_empty() || !self.matches.is_empty()
    }

    pub(crate) fn register(
        &mut self,
        hello: CtrlIn,
        peer: Peer,
        control: ControlTx,
        game: GameTx,
    ) -> Result<PlayerId, Fault> {
        let CtrlIn::Hello { version, name } = hello else {
            return Err(Fault::UnexpectedMessage);
        };
        if version != VERSION {
            return Err(Fault::Version);
        }
        if name.trim() != name
            || name.is_empty()
            || name.len() > 64
            || name.chars().any(char::is_control)
        {
            return Err(Fault::Name);
        }
        let player = self.next_player;
        self.next_player += 1;
        self.players.insert(
            player,
            ConnectedPlayer {
                name,
                room: None,
                peer,
                control,
                game,
            },
        );
        self.control_to(player, CtrlOut::Welcome { player });
        Ok(player)
    }

    pub(crate) fn control(&mut self, player: PlayerId, message: CtrlIn) {
        if let Err(reason) = self.apply_control(player, message) {
            self.control_to(player, CtrlOut::Error { reason });
        }
    }

    fn apply_control(&mut self, player: PlayerId, message: CtrlIn) -> Result<(), Fault> {
        let session = self.players.get(&player).ok_or(Fault::NoSeat)?;
        match message {
            CtrlIn::Hello { .. } => return Err(Fault::UnexpectedMessage),
            CtrlIn::Queue { settings } => return self.queue_player(player, settings),
            CtrlIn::CancelQueue => return self.cancel_queue(player),
            CtrlIn::Create { settings } => {
                if session.room.is_some() {
                    return Err(Fault::AlreadyJoined);
                }
                if self.rooms.len() >= self.limits.rooms {
                    return Err(Fault::RoomLimit);
                }
                let id = self.next_room;
                let room = Room::new(id, player, session.name.clone(), settings)?;
                self.cancel_for_room(player);
                self.next_room += 1;
                self.rooms.insert(id, room);
                self.set_room(player, Some(id));
                self.publish_room(id);
            }
            CtrlIn::List => {
                let rooms = self
                    .rooms
                    .iter()
                    .filter(|(id, _)| !self.quick_rooms.contains(id))
                    .map(|(_, room)| room.state())
                    .collect();
                self.control_to(player, CtrlOut::Rooms { rooms });
            }
            CtrlIn::Join { room } => {
                if session.room.is_some() {
                    return Err(Fault::AlreadyJoined);
                }
                if self.quick_rooms.contains(&room) {
                    return Err(Fault::UnknownRoom);
                }
                let name = session.name.clone();
                self.rooms
                    .get_mut(&room)
                    .ok_or(Fault::UnknownRoom)?
                    .join(player, name)?;
                self.cancel_for_room(player);
                self.set_room(player, Some(room));
                self.publish_room(room);
            }
            CtrlIn::Leave => self.leave(player, EndReason::Left, true),
            CtrlIn::Configure { revision, settings } => {
                let room = session.room.ok_or(Fault::NoSeat)?;
                if self.quick_rooms.contains(&room) {
                    return Err(Fault::UnexpectedMessage);
                }
                self.rooms
                    .get_mut(&room)
                    .ok_or(Fault::UnknownRoom)?
                    .configure(player, revision, settings)?;
                self.publish_room(room);
            }
            CtrlIn::Ready { revision, content } => {
                let room = session.room.ok_or(Fault::NoSeat)?;
                let current = self.rooms.get_mut(&room).ok_or(Fault::UnknownRoom)?;
                let was_ready = current.is_ready(player);
                let result = current.ready(player, revision, content);
                if result.is_ok() || (was_ready && result == Err(Fault::ContentMismatch)) {
                    self.publish_room(room);
                }
                result?;
                if self.quick_rooms.contains(&room) {
                    let state = self.rooms[&room].state();
                    if state.players.len() == 2 && state.players.iter().all(|seat| seat.ready) {
                        self.begin_start(room, state.host, state.revision)?;
                    }
                }
            }
            CtrlIn::Start { revision } => {
                let room = session.room.ok_or(Fault::NoSeat)?;
                self.begin_start(room, player, revision)?;
            }
            CtrlIn::StartPrepared {
                room,
                revision,
                attempt,
                content,
            } => {
                if session.room == Some(room) {
                    self.start_prepared(room, player, revision, attempt, content);
                }
            }
            CtrlIn::Chat { text } => {
                let room = session.room.ok_or(Fault::NoSeat)?;
                if text.trim().is_empty()
                    || text.len() > MAX_CHAT_BYTES
                    || text.chars().any(char::is_control)
                {
                    return Err(Fault::Chat);
                }
                let room = self.rooms.get(&room).ok_or(Fault::UnknownRoom)?.state();
                let message = Arc::new(CtrlOut::Chat { player, text });
                for member in room.players {
                    self.queue_control(member.id, &message);
                }
            }
        }
        Ok(())
    }

    fn queue_player(&mut self, player: PlayerId, settings: Settings) -> Result<(), Fault> {
        if self
            .players
            .get(&player)
            .ok_or(Fault::NoSeat)?
            .room
            .is_some()
        {
            return Err(Fault::AlreadyJoined);
        }
        settings.validate()?;
        if settings.slots != 2 {
            return Err(Fault::InvalidSettings);
        }
        if let Some(existing) = self.queue.iter().find(|entry| entry.player == player)
            && quick_compatible(&existing.settings, &settings)
        {
            self.control_to(player, CtrlOut::Queued);
            return Ok(());
        }
        self.remove_queued(player);
        if self.queue.len() >= self.limits.connections {
            return Err(Fault::RoomLimit);
        }
        self.queue.push_back(QueueEntry { player, settings });
        self.control_to(player, CtrlOut::Queued);
        self.pair_queue();
        Ok(())
    }

    fn cancel_queue(&mut self, player: PlayerId) -> Result<(), Fault> {
        let session = self.players.get(&player).ok_or(Fault::NoSeat)?;
        if let Some(room) = session.room
            && self.quick_rooms.contains(&room)
        {
            if self.start_is_pending(room) {
                self.abort_start(room, StartFailure::RoomChanged, Some(player));
            } else if self.matches.contains_key(&room) {
                return Err(Fault::Playing);
            } else {
                self.release_quick_room(room, player);
            }
        }
        self.remove_queued(player);
        self.control_to(player, CtrlOut::QueueCanceled);
        self.pair_queue();
        Ok(())
    }

    fn remove_queued(&mut self, player: PlayerId) -> bool {
        let Some(index) = self.queue.iter().position(|entry| entry.player == player) else {
            return false;
        };
        self.queue.remove(index);
        true
    }

    fn cancel_for_room(&mut self, player: PlayerId) {
        if self.remove_queued(player) {
            self.control_to(player, CtrlOut::QueueCanceled);
        }
    }

    fn pair_queue(&mut self) {
        while self.rooms.len() < self.limits.rooms {
            let Some((first, second)) = self.queue.iter().enumerate().find_map(|(first, entry)| {
                self.queue
                    .iter()
                    .enumerate()
                    .skip(first + 1)
                    .find(|(_, other)| quick_compatible(&entry.settings, &other.settings))
                    .map(|(second, _)| (first, second))
            }) else {
                break;
            };

            let guest = self.queue.remove(second).expect("JOL queued guest");
            let host = self.queue.remove(first).expect("JOL queued host");
            let id = self.next_room;
            let host_name = self.players[&host.player].name.clone();
            let guest_name = self.players[&guest.player].name.clone();
            let mut room = Room::new(id, host.player, host_name, host.settings)
                .expect("validated JOL quick match settings");
            room.join(guest.player, guest_name)
                .expect("allocated JOL quick match seat");
            self.next_room += 1;
            self.rooms.insert(id, room);
            self.quick_rooms.insert(id);
            self.set_room(host.player, Some(id));
            self.set_room(guest.player, Some(id));
            self.publish_room(id);
        }
    }

    fn release_quick_room(&mut self, room: RoomId, departing: PlayerId) {
        self.quick_rooms.remove(&room);
        if let Some(room) = self.rooms.remove(&room) {
            for player in room.state().players {
                self.set_room(player.id, None);
                if player.id != departing {
                    self.control_to(player.id, CtrlOut::Left);
                }
            }
        }
    }

    fn begin_start(&mut self, room: RoomId, player: PlayerId, revision: u64) -> Result<(), Fault> {
        let was_idle = !self.has_clock_work();
        let current = self.rooms.get_mut(&room).ok_or(Fault::UnknownRoom)?;
        current.prepare_start(player, revision)?;
        let state = current.state();
        let attempt = self.next_match;
        self.next_match += 1;
        self.preparations.insert(
            room,
            PreparingStart {
                attempt,
                revision,
                content: state.settings.content,
                awaiting: state.players.iter().map(|member| member.id).collect(),
                deadline: Instant::now() + self.limits.loading_timeout,
            },
        );
        self.publish_room(room);
        let check = Arc::new(CtrlOut::PrepareStart {
            room,
            revision,
            attempt,
            settings: state.settings,
        });
        for member in state.players {
            self.queue_control(member.id, &check);
        }
        if was_idle {
            // 준비 시작이 유휴 권위에 첫 시간 제한을 등록한다.
            self.clock_waker.notify_one();
        }
        Ok(())
    }

    fn start_prepared(
        &mut self,
        room: RoomId,
        player: PlayerId,
        revision: u64,
        attempt: MatchId,
        content: Option<Content>,
    ) {
        let Some(preparation) = self.preparations.get_mut(&room) else {
            return;
        };
        if preparation.attempt != attempt
            || preparation.revision != revision
            || !preparation.awaiting.contains(&player)
        {
            return;
        }
        let failure = if Instant::now() >= preparation.deadline {
            Some(StartFailure::Timeout)
        } else if let Some(content) = content {
            (!preparation.content.matches_gameplay(&content))
                .then_some(StartFailure::ContentMismatch)
        } else {
            Some(StartFailure::Unavailable)
        };
        if let Some(failure) = failure {
            self.abort_start(room, failure, None);
            return;
        }
        preparation.awaiting.remove(&player);
        if preparation.awaiting.is_empty() {
            self.start_loading(room, revision, attempt);
        }
    }

    fn start_loading(&mut self, room: RoomId, revision: u64, attempt: MatchId) {
        let state = self.rooms[&room].state();
        let (permits, refused) = self.reserve_game(state.players.iter().map(|member| member.id));
        if !refused.is_empty() {
            self.abort_start(room, StartFailure::Unavailable, None);
            return;
        }
        let current = self.rooms.get_mut(&room).expect("JOL preparation room");
        let Ok(game) = current.start(revision, attempt) else {
            self.abort_start(room, StartFailure::RoomChanged, None);
            return;
        };
        let Ok(message) = EncodedMessage::new(&GameOut::Start {
            start: game.start().clone(),
        }) else {
            self.abort_start(room, StartFailure::Unavailable, None);
            return;
        };
        self.preparations.remove(&room);
        let message = Arc::new(GameMessage::Start {
            match_id: attempt,
            message,
        });
        let now = Instant::now();
        let loading = game.active_players().collect();
        let last_progress = game.active_players().map(|id| (id, now)).collect();
        self.matches.insert(
            room,
            RunningMatch {
                game,
                next_tick: None,
                loading,
                loading_deadline: now + self.limits.loading_timeout,
                last_progress,
            },
        );
        self.publish_room(room);
        for permit in permits {
            permit.send(Arc::clone(&message));
        }
    }

    fn start_is_pending(&self, room: RoomId) -> bool {
        self.preparations.contains_key(&room)
            || self
                .matches
                .get(&room)
                .is_some_and(|running| running.game.published() == 0)
    }

    fn abort_start(&mut self, room: RoomId, reason: StartFailure, departing: Option<PlayerId>) {
        let attempt = if let Some(preparation) = self.preparations.remove(&room) {
            preparation.attempt
        } else if let Some(running) = self.matches.remove(&room) {
            for player in running.game.active_players() {
                self.end_player(player, EndReason::StartAborted);
            }
            running.game.start().id
        } else {
            return;
        };
        let quick = self.quick_rooms.remove(&room);
        let Some(current) = self.rooms.get_mut(&room) else {
            return;
        };
        let members = current.state().players;
        if let Some(player) = departing {
            current.leave(player);
        }
        let released = quick || current.is_empty();
        if !released {
            current.finish();
        }
        if let Some(player) = departing {
            self.set_room(player, None);
        }
        if released {
            self.rooms.remove(&room);
            for member in &members {
                self.set_room(member.id, None);
            }
        } else {
            self.publish_room(room);
        }
        let notice = Arc::new(CtrlOut::StartAborted {
            room,
            attempt,
            reason,
        });
        for member in members {
            self.queue_control(member.id, &notice);
        }
        if released {
            self.pair_queue();
        }
    }

    pub(crate) fn game(&mut self, player: PlayerId, match_id: MatchId, message: GameIn) -> bool {
        let Some(room) = self.active_room(player, match_id) else {
            return false;
        };
        let now = Instant::now();
        if self.matches[&room].loading_expired(now) {
            self.abort_start(room, StartFailure::Timeout, None);
            return false;
        }
        if self.matches[&room].timed_out(player, now, self.limits.stall_timeout) {
            self.leave(player, EndReason::Timeout, true);
            return false;
        }
        match message {
            GameIn::Leave => {
                self.leave(player, EndReason::Left, true);
                return false;
            }
            GameIn::Loaded { content } => {
                return self.player_loaded(room, player, content, now);
            }
            GameIn::LoadFailed if self.start_is_pending(room) => {
                self.abort_start(room, StartFailure::Unavailable, None);
                return false;
            }
            _ => {}
        }
        let running = self.matches.get_mut(&room).expect("JOL match exists");
        let result = match message {
            _ if running.next_tick.is_none() => Err(Fault::NotReady),
            GameIn::Input { serial, commands } => {
                running.game.submit(player, serial, commands).map(|_| ())
            }
            GameIn::Progress { applied, digest } => {
                let previous = running.game.applied(player);
                let result = running.game.progress(player, applied, digest);
                if result.is_ok() && previous.is_some_and(|tick| applied > tick) {
                    running.last_progress.insert(player, now);
                }
                result
            }
            GameIn::Finished { applied, digest } => {
                let first_report = !running.game.has_finish_report();
                let result = running.game.finish_report(player, applied, digest);
                if result.is_ok() && first_report {
                    for progress in running.last_progress.values_mut() {
                        *progress = now;
                    }
                }
                result
            }
            GameIn::LoadFailed => Err(Fault::UnexpectedMessage),
            GameIn::Loaded { .. } | GameIn::Leave => unreachable!(),
        };
        if let Some(reason) = running.game.end_reason() {
            self.end_room(room, reason);
            return false;
        }
        if let Err(reason) = result {
            self.control_to(player, CtrlOut::Error { reason });
        }
        true
    }

    fn player_loaded(
        &mut self,
        room: RoomId,
        player: PlayerId,
        content: Content,
        now: Instant,
    ) -> bool {
        let running = self.matches.get_mut(&room).expect("JOL loading match");
        if !running.loading.contains(&player) {
            return true;
        }
        if !running
            .game
            .start()
            .settings
            .content
            .matches_gameplay(&content)
        {
            self.abort_start(room, StartFailure::ContentMismatch, None);
            return false;
        }
        running.loading.remove(&player);
        if running.loading.is_empty() {
            running.next_tick = Some(now + running.tick_interval());
            self.rooms
                .get_mut(&room)
                .expect("JOL loading room")
                .mark_playing();
            self.publish_room(room);
        }
        true
    }

    pub(crate) fn game_closed(&mut self, player: PlayerId, match_id: MatchId) {
        if self.active_room(player, match_id).is_some() {
            self.leave(player, EndReason::Disconnected, true);
        }
    }

    fn active_room(&self, player: PlayerId, match_id: MatchId) -> Option<RoomId> {
        let room = self.players.get(&player)?.room?;
        let game = &self.matches.get(&room)?.game;
        (game.start().id == match_id && game.applied(player).is_some()).then_some(room)
    }

    pub(crate) fn disconnect(&mut self, player: PlayerId) {
        self.leave(player, EndReason::Disconnected, false);
        self.players.remove(&player);
    }

    fn leave(&mut self, player: PlayerId, reason: EndReason, acknowledge: bool) {
        self.remove_queued(player);
        let room = self.players.get(&player).and_then(|member| member.room);
        let Some(room) = room else {
            if acknowledge {
                self.control_to(player, CtrlOut::Left);
            }
            return;
        };
        if self.start_is_pending(room) {
            self.abort_start(room, StartFailure::RoomChanged, Some(player));
            if acknowledge {
                self.control_to(player, CtrlOut::Left);
            }
            return;
        }
        if self.quick_rooms.contains(&room) && !self.matches.contains_key(&room) {
            self.release_quick_room(room, player);
            if acknowledge {
                self.control_to(player, CtrlOut::Left);
            }
            self.pair_queue();
            return;
        }
        self.set_room(player, None);
        let mut ended = None;
        if let Some(running) = self.matches.get_mut(&room)
            && running.game.withdraw(player)
        {
            running.last_progress.remove(&player);
            ended = running.game.end_reason();
            if acknowledge {
                self.end_player(player, reason);
            }
        }
        if let Some(current) = self.rooms.get_mut(&room) {
            current.leave(player);
            if current.is_empty() {
                self.rooms.remove(&room);
                self.quick_rooms.remove(&room);
                self.pair_queue();
            } else if ended.is_none() {
                self.publish_room(room);
            }
        }
        if let Some(ended) = ended {
            self.end_room(room, ended);
        }
        if acknowledge {
            self.control_to(player, CtrlOut::Left);
        }
    }

    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        let expired = self
            .preparations
            .iter()
            .filter_map(|(&room, start)| (now >= start.deadline).then_some(room))
            .collect::<Vec<_>>();
        for room in expired {
            self.abort_start(room, StartFailure::Timeout, None);
        }
        let rooms = self.matches.keys().copied().collect::<Vec<_>>();
        for room in rooms {
            self.tick_room(room, now);
        }
        self.has_clock_work()
    }

    fn tick_room(&mut self, room: RoomId, now: Instant) {
        let Some(running) = self.matches.get(&room) else {
            return;
        };
        if running.loading_expired(now) {
            self.abort_start(room, StartFailure::Timeout, None);
            return;
        }
        // 한 명이라도 적재를 끝내지 못하면 첫 프레임 전에 개시를 취소한다.
        let stalled: Vec<_> = running
            .game
            .active_players()
            .filter(|&player| running.timed_out(player, now, self.limits.stall_timeout))
            .collect();
        for player in stalled {
            self.leave(player, EndReason::Timeout, true);
        }
        let Some(running) = self.matches.get(&room) else {
            return;
        };
        if running.next_tick.is_none_or(|next| now < next) || !running.game.can_publish() {
            return;
        }
        let (permits, refused) = self.reserve_game(running.game.active_players());
        if !refused.is_empty() {
            drop(permits);
            if running.game.published() == 0 {
                self.abort_start(room, StartFailure::Unavailable, None);
            } else {
                for player in refused {
                    self.leave(player, EndReason::Timeout, true);
                }
            }
            return;
        }

        let running = self.matches.get_mut(&room).expect("JOL match exists");
        let published = running.game.published();
        for (player, last_progress) in &mut running.last_progress {
            if running.game.applied(*player) == Some(published) {
                *last_progress = now;
            }
        }
        let frame = running.game.publish().expect("JOL frame ready");
        running.next_tick = Some(now + running.tick_interval());
        // 프레임은 한 번만 인코딩하고 모든 좌석의 송신 대기열에서 공유한다.
        let Ok(encoded) = EncodedMessage::new(&GameOut::Frame { frame }) else {
            drop(permits);
            if published == 0 {
                self.abort_start(room, StartFailure::Unavailable, None);
            } else {
                self.end_room(room, EndReason::HostClosed);
            }
            return;
        };
        let message = Arc::new(GameMessage::Frame(encoded));
        for permit in permits {
            permit.send(Arc::clone(&message));
        }
    }

    fn reserve_game(
        &self,
        players: impl Iterator<Item = PlayerId>,
    ) -> (Vec<mpsc::OwnedPermit<Arc<GameMessage>>>, Vec<PlayerId>) {
        let mut permits = Vec::new();
        let mut refused = Vec::new();
        for player in players {
            // 종료 메시지에 필요한 한 자리는 프레임 전송에 사용하지 않는다.
            let permit = self
                .players
                .get(&player)
                .filter(|member| member.game.capacity() > 1)
                .and_then(|member| member.game.clone().try_reserve_owned().ok());
            if let Some(permit) = permit {
                permits.push(permit);
            } else {
                refused.push(player);
            }
        }
        (permits, refused)
    }

    fn end_room(&mut self, room: RoomId, reason: EndReason) {
        if let Some(running) = self.matches.remove(&room) {
            for player in running.game.active_players() {
                self.end_player(player, reason);
            }
        }
        if let Some(current) = self.rooms.get_mut(&room) {
            current.finish();
            self.publish_room(room);
        }
    }

    fn end_player(&self, player: PlayerId, reason: EndReason) {
        if let Some(member) = self.players.get(&player)
            && member
                .game
                .try_send(Arc::new(GameMessage::End(reason)))
                .is_err()
        {
            member.peer.close();
        }
    }

    fn set_room(&mut self, player: PlayerId, room: Option<RoomId>) {
        if let Some(member) = self.players.get_mut(&player) {
            member.room = room;
        }
    }

    fn publish_room(&self, id: RoomId) {
        if let Some(room) = self.rooms.get(&id) {
            let state = room.state();
            let players = state
                .players
                .iter()
                .map(|player| player.id)
                .collect::<Vec<_>>();
            let message = Arc::new(CtrlOut::Room { room: state });
            for player in players {
                self.queue_control(player, &message);
            }
        }
    }

    fn control_to(&self, player: PlayerId, message: CtrlOut) {
        self.queue_control(player, &Arc::new(message));
    }

    fn queue_control(&self, player: PlayerId, message: &Arc<CtrlOut>) {
        if let Some(member) = self.players.get(&player)
            && member.control.try_send(Arc::clone(message)).is_err()
        {
            member.peer.close();
        }
    }
}

impl RunningMatch {
    fn tick_interval(&self) -> Duration {
        Duration::from_millis(u64::from(self.game.start().settings.tick_ms))
    }

    fn loading_expired(&self, now: Instant) -> bool {
        self.next_tick.is_none() && now >= self.loading_deadline
    }

    fn timed_out(&self, player: PlayerId, now: Instant, timeout: Duration) -> bool {
        if self.next_tick.is_none() {
            return false;
        }
        let waiting = if self.game.has_finish_report() {
            self.game.waiting_for_finish(player)
        } else {
            self.game
                .applied(player)
                .is_some_and(|applied| applied < self.game.published())
        };
        waiting
            && self
                .last_progress
                .get(&player)
                .is_some_and(|&last| now.saturating_duration_since(last) >= timeout)
    }
}

fn quick_compatible(left: &Settings, right: &Settings) -> bool {
    left.content.matches_gameplay(&right.content)
        && left.map == right.map
        && left.tick_ms == right.tick_ms
        && left.input_delay == right.input_delay
        && left.max_lead == right.max_lead
}
