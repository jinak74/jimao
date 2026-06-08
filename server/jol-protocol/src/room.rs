use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Command, Content, EndReason, Fault, Frame, MAX_COMMAND_BYTES_PER_SEAT, MAX_COMMANDS_PER_SEAT,
    MatchId, Player, PlayerId, RoomId, RoomPhase, RoomState, Seat, SeatInput, Settings, Start,
    Tick,
};

pub struct Room {
    id: RoomId,
    host: PlayerId,
    revision: u64,
    settings: Settings,
    players: BTreeMap<Seat, Player>,
    phase: RoomPhase,
}

impl Room {
    pub fn new(
        id: RoomId,
        host: PlayerId,
        name: String,
        settings: Settings,
    ) -> Result<Self, Fault> {
        settings.validate()?;
        validate_name(&name)?;
        let host_player = Player {
            id: host,
            seat: 0,
            name,
            ready: false,
        };
        Ok(Self {
            id,
            host,
            revision: 1,
            settings,
            players: BTreeMap::from([(0, host_player)]),
            phase: RoomPhase::Lobby,
        })
    }

    pub fn state(&self) -> RoomState {
        RoomState {
            id: self.id,
            host: self.host,
            revision: self.revision,
            settings: self.settings.clone(),
            players: self.players.values().cloned().collect(),
            phase: self.phase,
        }
    }

    pub fn contains(&self, player: PlayerId) -> bool {
        self.players.values().any(|entry| entry.id == player)
    }

    pub fn is_empty(&self) -> bool {
        self.players.is_empty()
    }

    pub fn is_ready(&self, player: PlayerId) -> bool {
        self.players
            .values()
            .any(|entry| entry.id == player && entry.ready)
    }

    pub fn join(&mut self, player: PlayerId, name: String) -> Result<(), Fault> {
        self.require_lobby()?;
        validate_name(&name)?;
        if self.contains(player) {
            return Err(Fault::AlreadyJoined);
        }
        let seat = (0..self.settings.slots)
            .find(|seat| !self.players.contains_key(seat))
            .ok_or(Fault::Full)?;
        self.players.insert(
            seat,
            Player {
                id: player,
                seat,
                name,
                ready: false,
            },
        );
        self.invalidate_ready();
        Ok(())
    }

    pub fn leave(&mut self, player: PlayerId) -> bool {
        let Some((&seat, _)) = self.players.iter().find(|(_, entry)| entry.id == player) else {
            return false;
        };
        self.players.remove(&seat);
        if player == self.host
            && let Some(first) = self.players.values().next()
        {
            self.host = first.id;
        }
        self.invalidate_ready();
        true
    }

    pub fn configure(
        &mut self,
        player: PlayerId,
        revision: u64,
        settings: Settings,
    ) -> Result<(), Fault> {
        self.require_lobby()?;
        self.require_host(player)?;
        self.require_revision(revision)?;
        settings.validate()?;
        if self.players.keys().any(|seat| *seat >= settings.slots) {
            return Err(Fault::InvalidSettings);
        }
        self.settings = settings;
        self.invalidate_ready();
        Ok(())
    }

    pub fn ready(
        &mut self,
        player: PlayerId,
        revision: u64,
        content: Content,
    ) -> Result<(), Fault> {
        self.require_lobby()?;
        self.require_revision(revision)?;
        let entry = self
            .players
            .values_mut()
            .find(|entry| entry.id == player)
            .ok_or(Fault::NoSeat)?;
        entry.ready = self.settings.content.matches_gameplay(&content);
        if entry.ready {
            Ok(())
        } else {
            Err(Fault::ContentMismatch)
        }
    }

    pub fn prepare_start(&mut self, player: PlayerId, revision: u64) -> Result<(), Fault> {
        self.require_lobby()?;
        self.require_host(player)?;
        self.require_revision(revision)?;
        if self.players.len() < 2 || self.players.values().any(|entry| !entry.ready) {
            return Err(Fault::NotReady);
        }
        self.phase = RoomPhase::Preparing;
        Ok(())
    }

    pub fn start(&mut self, revision: u64, id: MatchId) -> Result<Match, Fault> {
        self.require_revision(revision)?;
        if self.phase != RoomPhase::Preparing {
            return Err(Fault::UnexpectedMessage);
        }
        self.phase = RoomPhase::Loading;
        Ok(Match::new(Start {
            id,
            settings: self.settings.clone(),
            players: self.players.values().cloned().collect(),
        }))
    }

    pub fn mark_playing(&mut self) {
        debug_assert_eq!(self.phase, RoomPhase::Loading);
        self.phase = RoomPhase::Playing;
    }

    pub fn finish(&mut self) {
        if self.phase != RoomPhase::Lobby {
            self.phase = RoomPhase::Lobby;
            self.invalidate_ready();
        }
    }

    fn invalidate_ready(&mut self) {
        self.revision += 1;
        for player in self.players.values_mut() {
            player.ready = false;
        }
    }

    fn require_lobby(&self) -> Result<(), Fault> {
        if self.phase != RoomPhase::Lobby {
            Err(Fault::Playing)
        } else {
            Ok(())
        }
    }

    fn require_host(&self, player: PlayerId) -> Result<(), Fault> {
        if self.host == player {
            Ok(())
        } else {
            Err(Fault::HostOnly)
        }
    }

    fn require_revision(&self, revision: u64) -> Result<(), Fault> {
        if self.revision == revision {
            Ok(())
        } else {
            Err(Fault::StaleRoom)
        }
    }
}

fn validate_name(name: &str) -> Result<(), Fault> {
    if name.trim() != name
        || name.is_empty()
        || name.len() > 64
        || name.chars().any(char::is_control)
    {
        return Err(Fault::Name);
    }
    Ok(())
}

pub struct Match {
    start: Start,
    published: Tick,
    players: BTreeMap<PlayerId, ActivePlayer>,
    waiting: BTreeMap<Tick, BTreeMap<Seat, PendingSeat>>,
    departed: BTreeSet<Seat>,
    digests: BTreeMap<Tick, u64>,
    finish: Option<(Tick, u64)>,
    ended: Option<EndReason>,
}

struct ActivePlayer {
    seat: Seat,
    applied: Tick,
    serial: u32,
    finished: bool,
}

#[derive(Default)]
struct PendingSeat {
    bytes: usize,
    count: usize,
    inputs: Vec<SeatInput>,
}

impl Match {
    fn new(start: Start) -> Self {
        let players = start
            .players
            .iter()
            .map(|player| {
                (
                    player.id,
                    ActivePlayer {
                        seat: player.seat,
                        applied: 0,
                        serial: 0,
                        finished: false,
                    },
                )
            })
            .collect();
        Self {
            start,
            published: 0,
            players,
            waiting: BTreeMap::new(),
            departed: BTreeSet::new(),
            digests: BTreeMap::new(),
            finish: None,
            ended: None,
        }
    }

    pub fn start(&self) -> &Start {
        &self.start
    }

    pub fn active_players(&self) -> impl Iterator<Item = PlayerId> + '_ {
        self.players.keys().copied()
    }

    pub fn applied(&self, player: PlayerId) -> Option<Tick> {
        self.players.get(&player).map(|entry| entry.applied)
    }

    pub fn published(&self) -> Tick {
        self.published
    }

    pub fn end_reason(&self) -> Option<EndReason> {
        self.ended
    }

    pub fn submit(
        &mut self,
        player: PlayerId,
        serial: u32,
        commands: Vec<Command>,
    ) -> Result<Tick, Fault> {
        if self.ended.is_some() {
            return Err(Fault::UnexpectedMessage);
        }
        let member = self.players.get_mut(&player).ok_or(Fault::NoSeat)?;
        if serial <= member.serial || commands.is_empty() || commands.len() > MAX_COMMANDS_PER_SEAT
        {
            return Err(Fault::Input);
        }
        let target = self
            .published
            .checked_add(u32::from(self.start.settings.input_delay))
            .ok_or(Fault::InputLimit)?;
        let bytes = serde_json::to_vec(&commands)
            .map_err(|_| Fault::Input)?
            .len();
        let pending = self
            .waiting
            .entry(target)
            .or_default()
            .entry(member.seat)
            .or_default();
        if pending.count + commands.len() > MAX_COMMANDS_PER_SEAT
            || pending.bytes + bytes > MAX_COMMAND_BYTES_PER_SEAT
        {
            return Err(Fault::InputLimit);
        }
        member.serial = serial;
        pending.count += commands.len();
        pending.bytes += bytes;
        pending.inputs.push(SeatInput {
            seat: member.seat,
            serial,
            commands,
        });
        Ok(target)
    }

    pub fn progress(
        &mut self,
        player: PlayerId,
        applied: Tick,
        digest: Option<u64>,
    ) -> Result<(), Fault> {
        if self.ended.is_some() {
            return Err(Fault::UnexpectedMessage);
        }
        let member = self.players.get_mut(&player).ok_or(Fault::NoSeat)?;
        if applied < member.applied
            || applied > self.published
            || (member.finished && applied != member.applied)
        {
            return Err(Fault::Progress);
        }
        member.applied = applied;
        if let Some(digest) = digest {
            let previous = self.digests.entry(applied).or_insert(digest);
            if *previous != digest {
                self.ended = Some(EndReason::Desynchronized);
            }
        }
        let floor = self.slowest();
        self.digests.retain(|tick, _| *tick >= floor);
        Ok(())
    }

    pub fn finish_report(
        &mut self,
        player: PlayerId,
        applied: Tick,
        digest: u64,
    ) -> Result<(), Fault> {
        if self.ended.is_some() {
            return Err(Fault::UnexpectedMessage);
        }
        let member = self.players.get(&player).ok_or(Fault::NoSeat)?;
        if applied == 0 || applied < member.applied || applied > self.published {
            return Err(Fault::Progress);
        }
        if self
            .finish
            .is_some_and(|finish| finish != (applied, digest))
        {
            self.ended = Some(EndReason::Desynchronized);
            return Ok(());
        }
        self.progress(player, applied, Some(digest))?;
        if self.ended.is_some() {
            return Ok(());
        }
        self.finish = Some((applied, digest));
        self.players
            .get_mut(&player)
            .expect("JOL player reported progress")
            .finished = true;
        self.complete_if_finished();
        Ok(())
    }

    pub fn has_finish_report(&self) -> bool {
        self.finish.is_some()
    }

    pub fn waiting_for_finish(&self, player: PlayerId) -> bool {
        self.finish.is_some()
            && self
                .players
                .get(&player)
                .is_some_and(|member| !member.finished)
    }

    pub fn can_publish(&self) -> bool {
        self.ended.is_none()
            && self.finish.is_none()
            && !self.players.is_empty()
            && self.published != Tick::MAX
            && self.published - self.slowest() < u32::from(self.start.settings.max_lead)
    }

    pub fn publish(&mut self) -> Option<Frame> {
        if !self.can_publish() {
            return None;
        }
        self.published += 1;
        let inputs = self
            .waiting
            .remove(&self.published)
            .unwrap_or_default()
            .into_values()
            .flat_map(|seat| seat.inputs)
            .collect();
        Some(Frame {
            tick: self.published,
            departed: std::mem::take(&mut self.departed).into_iter().collect(),
            inputs,
        })
    }

    pub fn withdraw(&mut self, player: PlayerId) -> bool {
        let Some(player) = self.players.remove(&player) else {
            return false;
        };
        self.waiting.retain(|_, seats| {
            seats.remove(&player.seat);
            !seats.is_empty()
        });
        self.departed.insert(player.seat);
        if self.players.is_empty() {
            self.ended.get_or_insert(EndReason::Disconnected);
        } else if self.players.values().any(|member| member.finished) {
            self.complete_if_finished();
        } else {
            self.finish = None;
        }
        true
    }

    fn complete_if_finished(&mut self) {
        if self.players.values().all(|member| member.finished) {
            self.ended.get_or_insert(EndReason::Complete);
        }
    }

    fn slowest(&self) -> Tick {
        self.players
            .values()
            .map(|member| member.applied)
            .min()
            .unwrap_or(self.published)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings() -> Settings {
        Settings {
            map: "Death.mmx".into(),
            content: Content {
                simulation: [1; 32],
                map: [2; 32],
                effective_map: [3; 32],
                terrain: [13; 32],
                rules: 4,
                team_ai: [5; 32],
                extensions: [6; 32],
            },
            slots: 4,
            seed: 5,
            tick_ms: 50,
            input_delay: 2,
            max_lead: 2,
        }
    }

    fn active() -> (Room, Match) {
        let mut room = Room::new(7, 11, "Host".into(), settings()).unwrap();
        room.join(3, "Guest".into()).unwrap();
        for player in [11, 3] {
            room.ready(player, 2, settings().content).unwrap();
        }
        room.prepare_start(11, 2).unwrap();
        let active = room.start(2, 17).unwrap();
        room.mark_playing();
        (room, active)
    }

    #[test]
    fn room_accepts_relative_catalog_map_names() {
        let mut settings = settings();
        settings.map = "Maps/Standard/Two Players.map".into();
        let room = Room::new(7, 1, "Host".into(), settings.clone()).unwrap();
        assert_eq!(room.state().settings.map, settings.map);
        for invalid in [
            "",
            "/Arena.map",
            "Maps//Arena.map",
            "Maps/../Arena.map",
            "Maps\\Arena.map",
        ] {
            settings.map = invalid.into();
            assert_eq!(settings.validate(), Err(Fault::InvalidSettings));
        }
    }

    #[test]
    fn room_freezes_verified_content_and_ready_revision() {
        let mut room = Room::new(7, 1, "Host".into(), settings()).unwrap();
        room.join(2, "Guest".into()).unwrap();
        let mut other = settings().content;
        other.rules += 1;
        assert_eq!(room.ready(2, 2, other), Err(Fault::ContentMismatch));
        assert_eq!(room.ready(2, 1, settings().content), Err(Fault::StaleRoom));
        room.ready(2, 2, settings().content).unwrap();
        room.configure(1, 2, settings()).unwrap();
        assert!(matches!(room.prepare_start(1, 3), Err(Fault::NotReady)));
    }

    #[test]
    fn current_revision_content_mismatch_revokes_only_the_reporting_seat() {
        let mut room = Room::new(7, 1, "Host".into(), settings()).unwrap();
        room.join(2, "Guest".into()).unwrap();
        let content = settings().content;
        room.ready(1, 2, content).unwrap();
        room.ready(2, 2, content).unwrap();
        let mut different = content;
        different.terrain[0] ^= 1;

        assert_eq!(room.ready(2, 1, different), Err(Fault::StaleRoom));
        assert!(room.is_ready(2));
        assert_eq!(room.ready(2, 2, different), Err(Fault::ContentMismatch));
        assert!(room.is_ready(1));
        assert!(!room.is_ready(2));
        assert_eq!(room.state().revision, 2);
        assert!(matches!(room.prepare_start(1, 2), Err(Fault::NotReady)));

        room.ready(2, 2, content).unwrap();
        assert!(room.prepare_start(1, 2).is_ok());
    }

    #[test]
    fn start_phases_freeze_lobby_and_return_with_fresh_readiness() {
        let mut room = Room::new(7, 1, "Host".into(), settings()).unwrap();
        room.join(2, "Guest".into()).unwrap();
        let content = settings().content;
        for player in [1, 2] {
            room.ready(player, 2, content).unwrap();
        }
        assert!(matches!(room.start(2, 8), Err(Fault::UnexpectedMessage)));
        room.prepare_start(1, 2).unwrap();
        assert_eq!(room.state().phase, RoomPhase::Preparing);
        assert_eq!(room.join(3, "Other".into()), Err(Fault::Playing));
        assert_eq!(room.configure(1, 2, settings()), Err(Fault::Playing));
        assert_eq!(room.ready(2, 2, content), Err(Fault::Playing));
        assert!(matches!(room.start(1, 8), Err(Fault::StaleRoom)));
        let game = room.start(2, 8).unwrap();
        assert_eq!(game.start().id, 8);
        assert_eq!(room.state().phase, RoomPhase::Loading);
        room.mark_playing();
        assert_eq!(room.state().phase, RoomPhase::Playing);
        room.finish();
        assert_eq!(room.state().phase, RoomPhase::Lobby);
        assert_eq!(room.state().revision, 3);
        assert!(room.state().players.iter().all(|player| !player.ready));
    }

    #[test]
    fn orders_by_seat_and_serial_and_stops_at_bounded_lead() {
        let (_, mut active) = active();
        assert_eq!(active.submit(3, 1, vec![json!("guest")]), Ok(2));
        assert_eq!(active.submit(11, 1, vec![json!("host-first")]), Ok(2));
        assert_eq!(active.submit(11, 2, vec![json!("host-second")]), Ok(2));
        assert_eq!(
            active.submit(11, 2, vec![json!("duplicate")]),
            Err(Fault::Input)
        );
        assert!(active.publish().unwrap().inputs.is_empty());
        let frame = active.publish().unwrap();
        assert_eq!(
            frame
                .inputs
                .iter()
                .map(|input| (input.seat, input.serial))
                .collect::<Vec<_>>(),
            [(0, 1), (0, 2), (1, 1)]
        );
        assert!(active.publish().is_none());
        active.progress(11, 1, None).unwrap();
        assert!(active.publish().is_none());
        active.progress(3, 1, None).unwrap();
        assert_eq!(active.publish().unwrap().tick, 3);
    }

    #[test]
    fn retired_seat_cannot_reenter_and_its_pending_inputs_are_dropped() {
        let (mut room, mut active) = active();
        active.submit(3, 1, vec![json!("guest")]).unwrap();
        assert!(active.withdraw(3));
        assert!(room.leave(3));
        assert_eq!(room.join(3, "Guest".into()), Err(Fault::Playing));
        assert_eq!(active.publish().unwrap().departed, [1]);
        assert!(active.publish().unwrap().inputs.is_empty());
        assert_eq!(active.progress(3, 1, None), Err(Fault::NoSeat));
    }

    #[test]
    fn divergent_state_stops_publication() {
        let (_, mut active) = active();
        active.publish().unwrap();
        active.progress(11, 1, Some(3)).unwrap();
        active.progress(3, 1, Some(4)).unwrap();
        assert_eq!(active.end_reason(), Some(EndReason::Desynchronized));
        assert!(active.publish().is_none());
    }

    #[test]
    fn finish_consensus_counts_only_remaining_seats() {
        let (_, mut game) = active();
        assert_eq!(game.finish_report(11, 1, 9), Err(Fault::Progress));
        assert_eq!(game.publish().unwrap().tick, 1);
        assert_eq!(game.publish().unwrap().tick, 2);
        game.finish_report(11, 1, 9).unwrap();
        assert_eq!(game.progress(11, 2, None), Err(Fault::Progress));
        assert!(game.publish().is_none());
        assert!(game.withdraw(3));
        assert_eq!(game.end_reason(), Some(EndReason::Complete));

        let (_, mut game) = active();
        game.publish().unwrap();
        game.finish_report(11, 1, 9).unwrap();
        assert!(game.withdraw(11));
        assert_eq!(game.end_reason(), None);
        let frame = game.publish().unwrap();
        assert_eq!(frame.tick, 2);
        assert_eq!(frame.departed, [0]);
    }
}
