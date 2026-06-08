use std::{net::SocketAddr, sync::Arc, time::Duration};

use jimao_jol_protocol::{
    Content, CtrlIn, CtrlOut, EndReason, Frame, GameIn, GameOut, MAX_PLAYERS, MatchId, PlayerId,
    RoomId, RoomPhase, SeatInput, Settings, StartFailure, VERSION,
};
use tokio::{sync::mpsc, time::timeout};

use super::{Authority, CONTROL_QUEUE, GAME_QUEUE, GameMessage};
use crate::{Client, Host, Peer, ServerLimits};

struct Seat {
    id: PlayerId,
    peer: Peer,
    control: mpsc::Receiver<Arc<CtrlOut>>,
    game: mpsc::Receiver<Arc<GameMessage>>,
}

#[tokio::test]
async fn maximum_room_control_burst_preserves_fifo_and_bounds_slow_consumers() {
    timeout(Duration::from_secs(15), exercise_room_burst())
        .await
        .expect("local room burst test timed out");
}

async fn connected_seats(count: u8) -> (Host, Client, Authority, Vec<Seat>) {
    let loopback = SocketAddr::from(([127, 0, 0, 1], 0));
    let (host, invitation) = Host::bind_lan(loopback).unwrap();
    let client = invitation.client(loopback).unwrap();
    let mut authority = Authority::new(ServerLimits::default());
    let mut seats = Vec::new();
    for index in 0..count {
        let (peer, remote) =
            tokio::try_join!(client.connect_lan(&invitation), host.accept()).unwrap();
        let (control_tx, control) = mpsc::channel(CONTROL_QUEUE);
        let (game_tx, game) = mpsc::channel(GAME_QUEUE);
        let id = authority
            .register(
                CtrlIn::Hello {
                    version: VERSION,
                    name: format!("Seat {index}"),
                },
                remote.unwrap(),
                control_tx,
                game_tx,
            )
            .unwrap();
        seats.push(Seat {
            id,
            peer,
            control,
            game,
        });
    }
    (host, client, authority, seats)
}

fn room_settings(slots: u8) -> Settings {
    let content = Content {
        simulation: [1; 32],
        map: [2; 32],
        effective_map: [3; 32],
        terrain: [13; 32],
        rules: 4,
        team_ai: [5; 32],
        extensions: [6; 32],
    };
    Settings {
        map: "fixture.mmx".into(),
        content,
        seed: 0,
        slots,
        tick_ms: 66,
        input_delay: 2,
        max_lead: 2,
    }
}

async fn exercise_room_burst() {
    let (_host, _client, mut authority, mut seats) = connected_seats(MAX_PLAYERS).await;
    let host_id = seats[0].id;
    let settings = room_settings(MAX_PLAYERS);
    let content = settings.content;
    let room = 1;
    let revision = u64::from(MAX_PLAYERS);
    let size = usize::from(MAX_PLAYERS);
    authority.control(host_id, CtrlIn::Create { settings });
    // 송신기가 한 번도 비우지 못한 경우에도 정상 입장과 준비 알림은 순서대로 남아야 한다.
    for seat in &seats[1..] {
        authority.control(seat.id, CtrlIn::Join { room });
    }
    for seat in &seats {
        authority.control(seat.id, CtrlIn::Ready { revision, content });
    }
    let attempt = begin(&mut authority, host_id, revision);
    confirm(&mut authority, &seats, room, revision, attempt, content);

    let started = shared_delivery(&mut seats);
    let GameMessage::Start { match_id, message } = started.as_ref() else {
        panic!("expected match start ahead of the frame queue");
    };
    let GameOut::Start { start } = message.decode().unwrap() else {
        panic!("expected the match start on the wire");
    };
    assert_eq!(start.id, *match_id);
    assert_eq!(start.players.len(), size);

    let (last, loaded) = seats.split_last().expect("the room is full");
    let last = last.id;
    for seat in loaded {
        assert!(authority.game(seat.id, *match_id, GameIn::Loaded { content }));
    }
    authority.tick(tokio::time::Instant::now() + Duration::from_millis(66));
    for seat in &mut seats {
        assert!(matches!(
            seat.game.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
    }
    assert!(authority.game(last, *match_id, GameIn::Loaded { content }));
    let command = jimao_jol_protocol::Command::from("Destruct");
    assert!(authority.game(
        host_id,
        *match_id,
        GameIn::Input {
            serial: 1,
            commands: vec![command.clone()]
        },
    ));
    let first = authority.matches[&room]
        .next_tick
        .expect("all seats loaded");
    authority.tick(first);
    let initial = shared_delivery(&mut seats);
    let GameMessage::Frame(message) = initial.as_ref() else {
        panic!("expected the initial frame after loading");
    };
    assert_eq!(
        message.decode::<GameOut>().unwrap(),
        GameOut::Frame {
            frame: Frame {
                tick: 1,
                departed: vec![],
                inputs: vec![]
            }
        }
    );
    authority.tick(first + Duration::from_millis(66));
    let second = shared_delivery(&mut seats);
    let GameMessage::Frame(message) = second.as_ref() else {
        panic!("expected the frame containing the confirmed command");
    };
    assert_eq!(
        message.decode::<GameOut>().unwrap(),
        GameOut::Frame {
            frame: Frame {
                tick: 2,
                departed: vec![],
                inputs: vec![SeatInput {
                    seat: 0,
                    serial: 1,
                    commands: vec![command],
                }],
            },
        }
    );

    let host = &mut seats[0];
    assert_eq!(
        host.control.try_recv().unwrap().as_ref(),
        &CtrlOut::Welcome { player: host_id }
    );
    for count in 1..=size {
        let next = host
            .control
            .try_recv()
            .expect("queued room membership snapshot");
        assert!(matches!(next.as_ref(), CtrlOut::Room { room: state }
            if state.players.len() == count && state.revision == count as u64
            && state.players.iter().all(|member| !member.ready) && state.phase == RoomPhase::Lobby));
    }
    for count in 1..=size {
        let next = host
            .control
            .try_recv()
            .expect("queued room readiness snapshot");
        assert!(matches!(next.as_ref(), CtrlOut::Room { room: state }
            if state.players.len() == size && state.revision == revision
            && state.players.iter().filter(|member| member.ready).count() == count && state.phase == RoomPhase::Lobby));
    }
    let preparing = host.control.try_recv().expect("queued preparing snapshot");
    assert!(matches!(preparing.as_ref(), CtrlOut::Room { room: state }
        if state.players.len() == size && state.phase == RoomPhase::Preparing));
    let request = host.control.try_recv().expect("queued preparation request");
    assert!(
        matches!(request.as_ref(), CtrlOut::PrepareStart { room: target, attempt: id, .. }
        if *target == room && *id == attempt)
    );
    for phase in [RoomPhase::Loading, RoomPhase::Playing] {
        let next = host.control.try_recv().expect("queued match snapshot");
        assert!(matches!(next.as_ref(), CtrlOut::Room { room: state }
            if state.players.len() == size && state.phase == phase));
    }
    assert!(host.control.try_recv().is_err());

    for _ in 0..CONTROL_QUEUE {
        authority.control(host_id, CtrlIn::List);
    }
    assert!(
        timeout(Duration::from_millis(25), host.peer.closed())
            .await
            .is_err()
    );
    authority.control(host_id, CtrlIn::List);
    timeout(Duration::from_secs(2), host.peer.closed())
        .await
        .expect("a saturated control reader must still be disconnected");
}

#[tokio::test]
async fn previous_game_stream_events_cannot_reach_the_next_match() {
    timeout(Duration::from_secs(15), async {
        let (_host, _client, mut authority, mut seats) = connected_seats(2).await;
        let host = seats[0].id;
        let guest = seats[1].id;
        let room = 1;
        let settings = room_settings(2);
        let content = settings.content;
        authority.control(host, CtrlIn::Create { settings });
        authority.control(guest, CtrlIn::Join { room });

        let mut previous = None;
        for digest in [42, 84] {
            let revision = authority.rooms[&room].state().revision;
            for seat in &seats {
                authority.control(seat.id, CtrlIn::Ready { revision, content });
            }
            let attempt = begin(&mut authority, host, revision);
            confirm(&mut authority, &seats, room, revision, attempt, content);
            let started = shared_delivery(&mut seats);
            let GameMessage::Start { match_id, .. } = started.as_ref() else {
                panic!("expected both seats to start");
            };
            for seat in &seats {
                assert!(authority.game(seat.id, *match_id, GameIn::Loaded { content }));
            }
            for seat in &mut seats {
                let last = std::iter::from_fn(|| seat.control.try_recv().ok()).last();
                assert!(matches!(last.as_deref(), Some(CtrlOut::Room { room }) if room.phase == RoomPhase::Playing));
            }
            let first = authority.matches[&room].next_tick.unwrap();
            authority.tick(first);
            assert!(matches!(
                shared_delivery(&mut seats).as_ref(),
                GameMessage::Frame(_)
            ));

            if let Some(stale) = previous {
                assert_ne!(stale, *match_id);
                // 전송 계층에서 폐기되지 않은 이전 스트림의 메시지와 닫힘도 현재 대전에는 적용되지 않아야 한다.
                assert!(!authority.game(
                    host,
                    stale,
                    GameIn::Finished {
                        applied: 1,
                        digest: 42,
                    }
                ));
                assert!(!authority.game(
                    guest,
                    stale,
                    GameIn::Input {
                        serial: 1,
                        commands: vec!["previous match".into()],
                    }
                ));
                authority.game_closed(host, stale);
                let game = &authority.matches[&room].game;
                assert_eq!(game.applied(host), Some(0));
                assert_eq!(game.applied(guest), Some(0));
                assert!(!game.has_finish_report());
                assert!(authority.game(
                    guest,
                    *match_id,
                    GameIn::Input {
                        serial: 1,
                        commands: vec!["current match".into()],
                    }
                ));
                assert!(
                    seats
                        .iter_mut()
                        .all(|seat| seat.control.try_recv().is_err())
                );
            }

            let finished = GameIn::Finished { applied: 1, digest };
            assert!(authority.game(host, *match_id, finished.clone()));
            assert!(!authority.game(guest, *match_id, finished));
            for seat in &mut seats {
                assert!(matches!(
                    seat.game.try_recv().unwrap().as_ref(),
                    GameMessage::End(jimao_jol_protocol::EndReason::Complete)
                ));
            }
            previous = Some(*match_id);
        }
    })
    .await
    .expect("local match isolation test timed out");
}

#[tokio::test]
async fn leaving_host_is_removed_before_the_survivors_post_match_room_is_published() {
    timeout(Duration::from_secs(15), async {
        let (_host, _client, mut authority, mut seats) = connected_seats(2).await;
        let host = seats[0].id;
        let guest = seats[1].id;
        let room = 1;
        let settings = room_settings(2);
        let content = settings.content;
        authority.control(host, CtrlIn::Create { settings });
        authority.control(guest, CtrlIn::Join { room });
        let revision = authority.rooms[&room].state().revision;
        for seat in &seats {
            authority.control(seat.id, CtrlIn::Ready { revision, content });
        }
        let attempt = begin(&mut authority, host, revision);
        confirm(&mut authority, &seats, room, revision, attempt, content);
        let started = shared_delivery(&mut seats);
        let GameMessage::Start { match_id, .. } = started.as_ref() else {
            panic!("expected both seats to start");
        };
        for seat in &seats {
            assert!(authority.game(seat.id, *match_id, GameIn::Loaded { content }));
        }
        for seat in &mut seats {
            let last = std::iter::from_fn(|| seat.control.try_recv().ok()).last();
            assert!(matches!(last.as_deref(), Some(CtrlOut::Room { room }) if room.phase == RoomPhase::Playing));
        }

        let first_tick = authority.matches[&room].next_tick.unwrap();
        authority.tick(first_tick);
        let frame = shared_delivery(&mut seats);
        assert!(matches!(frame.as_ref(), GameMessage::Frame(_)));
        assert!(authority.game(
            guest,
            *match_id,
            GameIn::Finished {
                applied: 1,
                digest: 42,
            }
        ));
        authority.control(host, CtrlIn::Leave);

        let (departed, survivor) = seats.split_at_mut(1);
        let departed = &mut departed[0];
        let survivor = &mut survivor[0];
        assert!(matches!(
            departed.game.try_recv().unwrap().as_ref(),
            GameMessage::End(jimao_jol_protocol::EndReason::Left)
        ));
        assert!(matches!(
            survivor.game.try_recv().unwrap().as_ref(),
            GameMessage::End(jimao_jol_protocol::EndReason::Complete)
        ));
        assert_eq!(
            departed.control.try_recv().unwrap().as_ref(),
            &CtrlOut::Left
        );
        assert!(departed.control.try_recv().is_err());
        let lobby = survivor.control.try_recv().unwrap();
        let CtrlOut::Room { room: lobby } = lobby.as_ref() else {
            panic!("expected the surviving lobby state");
        };
        assert_eq!(lobby.id, room);
        assert_eq!(lobby.host, guest);
        assert_eq!(lobby.phase, RoomPhase::Lobby);
        assert_eq!(lobby.players.len(), 1);
        assert_eq!(lobby.players[0].id, guest);
        assert!(!lobby.players[0].ready);
        assert!(survivor.control.try_recv().is_err());
        assert!(authority.active_room(host, *match_id).is_none());
        assert!(authority.active_room(guest, *match_id).is_none());
    })
    .await
    .expect("local finish and departure test timed out");
}

fn begin(authority: &mut Authority, host: PlayerId, revision: u64) -> MatchId {
    let attempt = authority.next_match;
    authority.control(host, CtrlIn::Start { revision });
    attempt
}

fn confirm(
    authority: &mut Authority,
    seats: &[Seat],
    room: RoomId,
    revision: u64,
    attempt: MatchId,
    content: Content,
) {
    for seat in seats {
        authority.control(
            seat.id,
            CtrlIn::StartPrepared {
                room,
                revision,
                attempt,
                content: Some(content),
            },
        );
    }
}

#[tokio::test]
async fn canceled_preparation_resets_ready_and_late_reports_cannot_start_the_retry() {
    let (_host, _client, mut authority, mut seats) = connected_seats(2).await;
    let host = seats[0].id;
    let room = 1;
    let settings = room_settings(2);
    let content = settings.content;
    authority.control(host, CtrlIn::Create { settings });
    authority.control(seats[1].id, CtrlIn::Join { room });
    let revision = authority.rooms[&room].state().revision;
    for seat in &seats {
        authority.control(seat.id, CtrlIn::Ready { revision, content });
    }
    let previous = begin(&mut authority, host, revision);
    authority.control(
        host,
        CtrlIn::StartPrepared {
            room,
            revision,
            attempt: previous,
            content: Some(content),
        },
    );
    assert_eq!(authority.rooms[&room].state().phase, RoomPhase::Preparing);
    assert!(
        seats
            .iter_mut()
            .all(|seat| matches!(seat.game.try_recv(), Err(mpsc::error::TryRecvError::Empty)))
    );

    let expires = authority.preparations[&room].deadline;
    authority.tick(expires);
    let reset = authority.rooms[&room].state();
    assert_eq!(reset.phase, RoomPhase::Lobby);
    assert!(reset.revision > revision);
    assert!(reset.players.iter().all(|seat| !seat.ready));
    for seat in &mut seats {
        assert!(std::iter::from_fn(|| seat.control.try_recv().ok()).any(|message|
            matches!(message.as_ref(), CtrlOut::StartAborted { attempt, reason: StartFailure::Timeout, .. } if *attempt == previous)
        ));
        authority.control(
            seat.id,
            CtrlIn::Ready {
                revision: reset.revision,
                content,
            },
        );
    }
    let next = begin(&mut authority, host, reset.revision);
    assert_ne!(previous, next);
    authority.control(
        seats[1].id,
        CtrlIn::StartPrepared {
            room,
            revision,
            attempt: previous,
            content: Some(content),
        },
    );
    authority.control(
        host,
        CtrlIn::StartPrepared {
            room,
            revision: reset.revision,
            attempt: next,
            content: Some(content),
        },
    );
    assert!(
        seats
            .iter_mut()
            .all(|seat| matches!(seat.game.try_recv(), Err(mpsc::error::TryRecvError::Empty)))
    );
    authority.control(
        seats[1].id,
        CtrlIn::StartPrepared {
            room,
            revision: reset.revision,
            attempt: next,
            content: Some(content),
        },
    );
    let started = shared_delivery(&mut seats);
    assert!(matches!(started.as_ref(), GameMessage::Start { match_id, .. } if *match_id == next));
}

#[tokio::test]
async fn readiness_does_not_replace_a_fresh_content_proof() {
    let (_host, _client, mut authority, mut seats) = connected_seats(2).await;
    let host = seats[0].id;
    let guest = seats[1].id;
    let room = 1;
    let settings = room_settings(2);
    let content = settings.content;
    authority.control(host, CtrlIn::Create { settings });
    authority.control(guest, CtrlIn::Join { room });
    let revision = authority.rooms[&room].state().revision;
    for seat in &seats {
        authority.control(seat.id, CtrlIn::Ready { revision, content });
    }
    let attempt = begin(&mut authority, host, revision);
    confirm(
        &mut authority,
        &seats[..1],
        room,
        revision,
        attempt,
        content,
    );
    let changed = Content {
        effective_map: [7; 32],
        ..content
    };
    confirm(
        &mut authority,
        &seats[1..],
        room,
        revision,
        attempt,
        changed,
    );

    let reset = authority.rooms[&room].state();
    assert_eq!(reset.phase, RoomPhase::Lobby);
    assert!(reset.revision > revision);
    assert!(reset.players.iter().all(|seat| !seat.ready));
    assert!(authority.matches.is_empty());
    for seat in &mut seats {
        assert!(matches!(
            seat.game.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
        let notice = std::iter::from_fn(|| seat.control.try_recv().ok()).last();
        assert!(matches!(
            notice.as_deref(),
            Some(CtrlOut::StartAborted {
                room: target,
                attempt: id,
                reason: StartFailure::ContentMismatch,
            }) if *target == room && *id == attempt
        ));
    }
}

#[tokio::test]
async fn byte_distinct_map_receipts_share_a_gameplay_match() {
    let (_host, _client, mut authority, mut seats) = connected_seats(2).await;
    let host = seats[0].id;
    let guest = seats[1].id;
    let room = 1;
    let settings = room_settings(2);
    let content = settings.content;
    let localized = Content {
        map: [41; 32],
        ..content
    };
    authority.control(host, CtrlIn::Create { settings });
    authority.control(guest, CtrlIn::Join { room });
    let revision = authority.rooms[&room].state().revision;
    for (player, content) in [(host, content), (guest, localized)] {
        authority.control(player, CtrlIn::Ready { revision, content });
    }
    let attempt = begin(&mut authority, host, revision);
    confirm(
        &mut authority,
        &seats[..1],
        room,
        revision,
        attempt,
        content,
    );
    confirm(
        &mut authority,
        &seats[1..],
        room,
        revision,
        attempt,
        localized,
    );
    assert!(matches!(
        shared_delivery(&mut seats).as_ref(),
        GameMessage::Start { match_id, .. } if *match_id == attempt
    ));
    for (player, content) in [(host, content), (guest, localized)] {
        assert!(authority.game(player, attempt, GameIn::Loaded { content }));
    }
    let first = authority.matches[&room].next_tick.unwrap();
    authority.tick(first);
    assert!(matches!(
        shared_delivery(&mut seats).as_ref(),
        GameMessage::Frame(_)
    ));
}

#[tokio::test]
async fn failed_loading_aborts_every_seat_before_any_frame() {
    let (_host, _client, mut authority, mut seats) = connected_seats(3).await;
    let host = seats[0].id;
    let room = 1;
    let settings = room_settings(3);
    let content = settings.content;
    authority.control(host, CtrlIn::Create { settings });
    for seat in &seats[1..] {
        authority.control(seat.id, CtrlIn::Join { room });
    }
    let revision = authority.rooms[&room].state().revision;
    for seat in &seats {
        authority.control(seat.id, CtrlIn::Ready { revision, content });
    }
    let attempt = begin(&mut authority, host, revision);
    confirm(&mut authority, &seats, room, revision, attempt, content);
    assert!(matches!(
        shared_delivery(&mut seats).as_ref(),
        GameMessage::Start { .. }
    ));
    for seat in &seats[..2] {
        assert!(authority.game(seat.id, attempt, GameIn::Loaded { content }));
    }
    assert_eq!(authority.rooms[&room].state().phase, RoomPhase::Loading);
    assert!(!authority.game(seats[2].id, attempt, GameIn::LoadFailed));
    for seat in &mut seats {
        assert!(matches!(
            seat.game.try_recv().unwrap().as_ref(),
            GameMessage::End(EndReason::StartAborted)
        ));
        assert!(matches!(
            seat.game.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
    }
    assert_eq!(authority.rooms[&room].state().phase, RoomPhase::Lobby);
    assert!(authority.matches.is_empty());
}

fn shared_delivery(seats: &mut [Seat]) -> Arc<GameMessage> {
    let (first, rest) = seats.split_first_mut().expect("at least one seat");
    let message = first
        .game
        .try_recv()
        .expect("first seat received the message");
    for seat in rest {
        let other = seat
            .game
            .try_recv()
            .expect("every seat received the message");
        assert!(Arc::ptr_eq(&message, &other));
    }
    message
}
