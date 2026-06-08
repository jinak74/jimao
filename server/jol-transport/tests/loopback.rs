use std::{io, net::SocketAddr, time::Duration};

use jimao_jol_protocol::{
    Content, CtrlIn, CtrlOut, EndReason, Fault, GameIn, GameOut, MAX_COMMANDS_PER_SEAT, PlayerId,
    RoomPhase, RoomState, SeatInput, Settings, StartFailure, VERSION, decode_payload,
};
use jimao_jol_transport::{Client, Host, JolServer, LanInvitation, Peer, ServerLimits, Stream};
use tokio::time::timeout;

const DEADLINE: Duration = Duration::from_secs(15);

#[tokio::test]
async fn two_peers_share_frames_and_a_new_connection_cannot_rejoin_the_match() -> io::Result<()> {
    timeout(DEADLINE, play()).await?
}

async fn play() -> io::Result<()> {
    let (host, invitation) = Host::bind_lan(loopback())?;
    let server = JolServer::spawn(host, ServerLimits::default());
    let (_alice_client, alice_peer, mut alice, alice_id) =
        join_service(&invitation, "Alice").await?;
    let (_bob_client, bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;

    let created = start_duel(&mut alice, &mut bob).await?;
    let mut alice_game = alice_peer.accept_stream().await?;
    let mut bob_game = bob_peer.accept_stream().await?;
    let start = alice_game.receive::<GameOut>().await?.expect("Alice start");
    assert_eq!(Some(start.clone()), bob_game.receive().await?);
    assert!(matches!(start, GameOut::Start { start } if start.players[0].id == alice_id));

    alice_game
        .send(&GameIn::Loaded {
            content: duel_settings().content,
        })
        .await?;
    bob_game
        .send(&GameIn::Loaded {
            content: duel_settings().content,
        })
        .await?;

    for expected in 1..=2 {
        let frame = alice_game.receive::<GameOut>().await?.expect("Alice frame");
        assert_eq!(Some(frame.clone()), bob_game.receive().await?);
        assert!(
            matches!(frame, GameOut::Frame { frame } if frame.tick == expected && frame.inputs.is_empty())
        );
    }
    let bob_input = GameIn::Input {
        serial: 1,
        commands: vec![decode_payload(br#"{"unit":"Bob"}"#).unwrap()],
    };
    let alice_input = GameIn::Input {
        serial: 1,
        commands: vec![decode_payload(br#"{"unit":"Alice"}"#).unwrap()],
    };
    bob_game.send(&bob_input).await?;
    alice_game.send(&alice_input).await?;
    let progress = GameIn::Progress {
        applied: 2,
        digest: Some(42),
    };
    alice_game.send(&progress).await?;
    bob_game.send(&progress).await?;

    for expected in 3..=4 {
        let message = alice_game.receive::<GameOut>().await?.expect("Alice frame");
        assert_eq!(Some(message.clone()), bob_game.receive().await?);
        let GameOut::Frame { frame } = message else {
            panic!("expected frame");
        };
        assert_eq!(frame.tick, expected);
        if expected == 3 {
            assert!(frame.inputs.is_empty());
        } else {
            assert_eq!(
                frame
                    .inputs
                    .iter()
                    .map(|input| input.seat)
                    .collect::<Vec<_>>(),
                [0, 1]
            );
            assert_eq!(frame.inputs[0].commands[0]["unit"], "Alice");
            assert_eq!(frame.inputs[1].commands[0]["unit"], "Bob");
        }
    }

    bob_peer.close();
    let (_fresh_client, _fresh_peer, mut fresh, _) = join_service(&invitation, "Bob").await?;
    fresh.send(&CtrlIn::Join { room: created.id }).await?;
    assert_eq!(
        fresh.receive().await?,
        Some(CtrlOut::Error {
            reason: Fault::Playing
        })
    );
    alice_game
        .send(&GameIn::Progress {
            applied: 4,
            digest: None,
        })
        .await?;
    loop {
        let message = alice_game
            .receive::<GameOut>()
            .await?
            .expect("departure frame");
        let GameOut::Frame { frame } = message else {
            panic!("expected frame");
        };
        if !frame.departed.is_empty() {
            assert_eq!(frame.departed, [1]);
            break;
        }
        alice_game
            .send(&GameIn::Progress {
                applied: frame.tick,
                digest: None,
            })
            .await?;
    }

    alice_game.send(&GameIn::Leave).await?;
    loop {
        let message = alice_game.receive::<GameOut>().await?.expect("match end");
        if let GameOut::End { reason } = message {
            assert_eq!(reason, EndReason::Left);
            break;
        }
    }
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn cumulative_input_limit_is_reported_only_to_the_submitting_seat() -> io::Result<()> {
    timeout(DEADLINE, async {
        let (host, invitation) = Host::bind_lan(loopback())?;
        let server = JolServer::spawn(host, ServerLimits::default());
        let (_alice_client, alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
        let (_bob_client, bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
        start_duel(&mut alice, &mut bob).await?;
        let (mut alice_game, mut bob_game) = start_streams(&alice_peer, &bob_peer).await?;
        room(&mut alice, |room| room.phase == RoomPhase::Playing).await?;
        room(&mut bob, |room| room.phase == RoomPhase::Playing).await?;

        let batch_size = MAX_COMMANDS_PER_SEAT / 2 + 1;
        let first = vec![decode_payload(br#"{"unit":"first"}"#).unwrap(); batch_size];
        let rejected = vec![decode_payload(br#"{"unit":"rejected"}"#).unwrap(); batch_size];
        let next = vec![decode_payload(br#"{"unit":"next"}"#).unwrap()];
        let bob_commands = vec![decode_payload(br#"{"unit":"Bob"}"#).unwrap()];

        for tick in 1..=8 {
            let message = alice_game.receive::<GameOut>().await?;
            assert_eq!(message, bob_game.receive().await?);
            let Some(GameOut::Frame { frame }) = message else {
                panic!("expected frame {tick}");
            };
            assert_eq!(frame.tick, tick);
            assert!(frame.departed.is_empty());
            match tick {
                4 => assert_eq!(
                    frame.inputs,
                    [
                        SeatInput {
                            seat: 0,
                            serial: 1,
                            commands: first.clone(),
                        },
                        SeatInput {
                            seat: 1,
                            serial: 1,
                            commands: bob_commands.clone(),
                        },
                    ]
                ),
                6 => assert_eq!(
                    frame.inputs,
                    [SeatInput {
                        seat: 0,
                        serial: 3,
                        commands: next.clone(),
                    }]
                ),
                _ => assert!(frame.inputs.is_empty()),
            }

            // Submit at the credit limit before allowing the authority to publish another frame.
            match tick {
                2 => {
                    alice_game
                        .send(&GameIn::Input {
                            serial: 1,
                            commands: first.clone(),
                        })
                        .await?;
                    alice_game
                        .send(&GameIn::Input {
                            serial: 2,
                            commands: rejected.clone(),
                        })
                        .await?;
                    assert_eq!(
                        alice.receive().await?,
                        Some(CtrlOut::Error {
                            reason: Fault::InputLimit
                        })
                    );
                    bob.send(&CtrlIn::List).await?;
                    assert!(matches!(bob.receive().await?, Some(CtrlOut::Rooms { .. })));
                    bob_game
                        .send(&GameIn::Input {
                            serial: 1,
                            commands: bob_commands.clone(),
                        })
                        .await?;
                }
                4 => {
                    alice_game
                        .send(&GameIn::Input {
                            serial: 3,
                            commands: next.clone(),
                        })
                        .await?;
                }
                6 => {}
                _ => continue,
            }
            let progress = GameIn::Progress {
                applied: tick,
                digest: None,
            };
            alice_game.send(&progress).await?;
            bob_game.send(&progress).await?;
        }

        server.shutdown().await;
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn a_finished_room_starts_again_on_the_same_connections() -> io::Result<()> {
    timeout(DEADLINE, async {
        let (host, invitation) = Host::bind_lan(loopback())?;
        let server = JolServer::spawn(host, ServerLimits::default());
        let (_alice_client, alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
        let (_bob_client, bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
        let created = start_duel(&mut alice, &mut bob).await?;
        let mut alice_game = alice_peer.accept_stream().await?;
        let mut bob_game = bob_peer.accept_stream().await?;
        let first = alice_game.receive::<GameOut>().await?.expect("first match");
        assert_eq!(Some(first.clone()), bob_game.receive().await?);
        alice_game
            .send(&GameIn::Loaded {
                content: duel_settings().content,
            })
            .await?;
        bob_game
            .send(&GameIn::Loaded {
                content: duel_settings().content,
            })
            .await?;
        let started = room(&mut alice, |room| room.phase == RoomPhase::Playing).await?;
        let frame = first_frame(&mut alice_game).await?;
        assert_eq!(frame, first_frame(&mut bob_game).await?);
        let finished = GameIn::Finished {
            applied: frame,
            digest: 42,
        };
        alice_game.send(&finished).await?;
        bob_game.send(&finished).await?;
        assert_eq!(end_reason(&mut alice_game).await?, EndReason::Complete);
        assert_eq!(end_reason(&mut bob_game).await?, EndReason::Complete);
        let lobby = room(&mut alice, |room| {
            room.phase == RoomPhase::Lobby && room.revision > started.revision
        })
        .await?;
        assert_eq!(lobby.id, created.id);
        assert_eq!(lobby.players.len(), 2);
        assert!(lobby.players.iter().all(|player| !player.ready));
        alice
            .send(&CtrlIn::Ready {
                revision: started.revision,
                content: lobby.settings.content,
            })
            .await?;
        assert_eq!(
            alice.receive().await?,
            Some(CtrlOut::Error {
                reason: Fault::StaleRoom
            })
        );

        let ready = CtrlIn::Ready {
            revision: lobby.revision,
            content: lobby.settings.content,
        };
        alice.send(&ready).await?;
        bob.send(&ready).await?;
        room(&mut alice, |room| {
            room.players.iter().all(|player| player.ready)
        })
        .await?;
        alice
            .send(&CtrlIn::Start {
                revision: lobby.revision,
            })
            .await?;
        confirm_start(&mut alice, &mut bob, &lobby).await?;

        // 재대전이 등록된 뒤 이전 스트림에 늦은 메시지를 보낸다. 전송 계층이 이미 이 쓰기를 거절할 수 있다.
        let _ = alice_game.send(&finished).await;
        let _ = bob_game
            .send(&GameIn::Input {
                serial: 1,
                commands: vec!["previous match".into()],
            })
            .await;
        // 새 대전 스트림을 받기 전에 이전 스트림의 양방향 할당량을 반환한다.
        drop(alice_game);
        drop(bob_game);

        let mut next_alice = alice_peer.accept_stream().await?;
        let mut next_bob = bob_peer.accept_stream().await?;
        let second = next_alice
            .receive::<GameOut>()
            .await?
            .expect("second match");
        assert_eq!(Some(second.clone()), next_bob.receive().await?);
        let (GameOut::Start { start: first }, GameOut::Start { start: second }) = (first, second)
        else {
            panic!("expected match start messages");
        };
        assert_ne!(first.id, second.id);
        assert_eq!(first.players, second.players);
        next_alice
            .send(&GameIn::Loaded {
                content: second.settings.content,
            })
            .await?;
        next_bob
            .send(&GameIn::Loaded {
                content: second.settings.content,
            })
            .await?;

        // 두 좌석의 진행 보고를 보류해 두 번째 프레임에서 송신 한도를 고정한다.
        for expected in 1..=2 {
            let message = next_alice.receive::<GameOut>().await?;
            assert_eq!(message, next_bob.receive().await?);
            assert!(matches!(message, Some(GameOut::Frame { frame })
                if frame.tick == expected && frame.inputs.is_empty() && frame.departed.is_empty()));
        }

        next_bob
            .send(&GameIn::Input {
                serial: 1,
                commands: vec!["current match".into()],
            })
            .await?;
        let progress = GameIn::Progress {
            applied: 2,
            digest: Some(84),
        };
        next_alice.send(&progress).await?;
        next_bob.send(&progress).await?;
        for expected in 3..=4 {
            let message = next_alice.receive::<GameOut>().await?;
            assert_eq!(message, next_bob.receive().await?);
            let Some(GameOut::Frame { frame }) = message else {
                panic!("expected the rematch frame");
            };
            assert_eq!(frame.tick, expected);
            assert!(frame.departed.is_empty());
            if expected == 3 {
                assert!(frame.inputs.is_empty());
            } else {
                assert_eq!(
                    frame.inputs,
                    [SeatInput {
                        seat: 1,
                        serial: 1,
                        commands: vec!["current match".into()],
                    }]
                );
            }
        }
        let finished = GameIn::Finished {
            applied: 4,
            digest: 85,
        };
        next_alice.send(&finished).await?;
        next_bob.send(&finished).await?;
        assert_eq!(end_reason(&mut next_alice).await?, EndReason::Complete);
        assert_eq!(end_reason(&mut next_bob).await?, EndReason::Complete);
        server.shutdown().await;
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn a_survivor_gets_the_finished_room_without_the_departing_host() -> io::Result<()> {
    timeout(DEADLINE, async {
        let (host, invitation) = Host::bind_lan(loopback())?;
        let server = JolServer::spawn(host, ServerLimits::default());
        let (_alice_client, alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
        let (_bob_client, bob_peer, mut bob, bob_id) = join_service(&invitation, "Bob").await?;
        let created = start_duel(&mut alice, &mut bob).await?;
        let mut alice_game = alice_peer.accept_stream().await?;
        let mut bob_game = bob_peer.accept_stream().await?;
        let first = alice_game.receive::<GameOut>().await?;
        assert_eq!(first, bob_game.receive().await?);
        let Some(GameOut::Start { start: first }) = first else {
            panic!("expected first match start");
        };
        alice_game
            .send(&GameIn::Loaded {
                content: duel_settings().content,
            })
            .await?;
        bob_game
            .send(&GameIn::Loaded {
                content: duel_settings().content,
            })
            .await?;
        let started = room(&mut alice, |room| room.phase == RoomPhase::Playing).await?;
        assert_eq!(
            started,
            room(&mut bob, |room| room.phase == RoomPhase::Playing).await?
        );
        let frame = first_frame(&mut bob_game).await?;
        assert_eq!(frame, first_frame(&mut alice_game).await?);
        bob_game
            .send(&GameIn::Finished {
                applied: frame,
                digest: 42,
            })
            .await?;
        // 같은 대전 스트림에서 이전 진행 보고의 거부를 기다려 결산 처리 순서를 고정한다.
        bob_game
            .send(&GameIn::Progress {
                applied: frame - 1,
                digest: None,
            })
            .await?;
        assert_eq!(
            bob.receive().await?,
            Some(CtrlOut::Error {
                reason: Fault::Progress
            })
        );

        alice.send(&CtrlIn::Leave).await?;
        assert_eq!(end_reason(&mut alice_game).await?, EndReason::Left);
        assert_eq!(end_reason(&mut bob_game).await?, EndReason::Complete);
        assert_eq!(alice.receive().await?, Some(CtrlOut::Left));
        let Some(CtrlOut::Room { room: lobby }) = bob.receive().await? else {
            panic!("expected the survivor's post-match room");
        };
        assert_eq!(lobby.id, created.id);
        assert!(lobby.revision > started.revision);
        assert!(lobby.phase == RoomPhase::Lobby);
        assert_eq!(lobby.host, bob_id);
        assert_eq!(lobby.players.len(), 1);
        assert_eq!(lobby.players[0].id, bob_id);
        assert!(!lobby.players[0].ready);
        drop(bob_game);

        let (_carl_client, carl_peer, mut carl, carl_id) =
            join_service(&invitation, "Carl").await?;
        carl.send(&CtrlIn::Join { room: lobby.id }).await?;
        let filled = room(&mut carl, |room| room.players.len() == 2).await?;
        assert_eq!(
            filled,
            room(&mut bob, |room| room.players.len() == 2).await?
        );
        let ready = CtrlIn::Ready {
            revision: filled.revision,
            content: filled.settings.content,
        };
        carl.send(&ready).await?;
        bob.send(&ready).await?;
        room(&mut bob, |room| {
            room.players.iter().all(|member| member.ready)
        })
        .await?;
        bob.send(&CtrlIn::Start {
            revision: filled.revision,
        })
        .await?;
        confirm_start(&mut bob, &mut carl, &filled).await?;
        let mut next_bob = bob_peer.accept_stream().await?;
        let mut next_carl = carl_peer.accept_stream().await?;
        let replacement = next_bob.receive::<GameOut>().await?;
        assert_eq!(replacement, next_carl.receive().await?);
        let Some(GameOut::Start { start: replacement }) = replacement else {
            panic!("expected the next match start");
        };
        assert_ne!(first.id, replacement.id);
        assert_eq!(
            replacement
                .players
                .iter()
                .map(|member| member.id)
                .collect::<Vec<_>>(),
            [carl_id, bob_id]
        );
        next_bob
            .send(&GameIn::Loaded {
                content: replacement.settings.content,
            })
            .await?;
        next_carl
            .send(&GameIn::Loaded {
                content: replacement.settings.content,
            })
            .await?;
        assert_eq!(first_frame(&mut next_bob).await?, 1);
        assert_eq!(first_frame(&mut next_carl).await?, 1);
        server.shutdown().await;
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn stale_ready_and_start_preserve_the_configured_room() -> io::Result<()> {
    timeout(DEADLINE, async {
        let (host, invitation) = Host::bind_lan(loopback())?;
        let server = JolServer::spawn(host, ServerLimits::default());
        let (_alice_client, alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
        let (_bob_client, bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
        alice
            .send(&CtrlIn::Create {
                settings: duel_settings(),
            })
            .await?;
        let created = room(&mut alice, |room| room.players.len() == 1).await?;
        bob.send(&CtrlIn::Join { room: created.id }).await?;
        let joined = room(&mut alice, |room| room.players.len() == 2).await?;
        assert_eq!(
            joined,
            room(&mut bob, |room| room.players.len() == 2).await?
        );

        let mut settings = joined.settings.clone();
        settings.map = "next.map".into();
        settings.content.map = [7; 32];
        settings.content.effective_map = [8; 32];
        alice
            .send(&CtrlIn::Configure {
                revision: joined.revision,
                settings: settings.clone(),
            })
            .await?;
        let configured = |room: &RoomState| room.revision == joined.revision + 1;
        let current = room(&mut alice, configured).await?;
        assert_eq!(current, room(&mut bob, configured).await?);
        assert_eq!(current.settings, settings);
        let ready = CtrlIn::Ready {
            revision: current.revision,
            content: settings.content,
        };
        alice.send(&ready).await?;
        bob.send(&ready).await?;
        let both_ready = |room: &RoomState| room.players.iter().all(|player| player.ready);
        let prepared = room(&mut alice, both_ready).await?;
        assert_eq!(prepared, room(&mut bob, both_ready).await?);

        // 두 좌석이 새 설정으로 준비한 뒤 이전 설정의 준비 메시지와 시작 요청을 보낸다.
        bob.send(&CtrlIn::Ready {
            revision: joined.revision,
            content: joined.settings.content,
        })
        .await?;
        let stale = Some(CtrlOut::Error {
            reason: Fault::StaleRoom,
        });
        assert_eq!(bob.receive().await?, stale);
        alice
            .send(&CtrlIn::Start {
                revision: joined.revision,
            })
            .await?;
        assert_eq!(alice.receive().await?, stale);
        alice.send(&CtrlIn::List).await?;
        assert_eq!(
            alice.receive().await?,
            Some(CtrlOut::Rooms {
                rooms: vec![prepared]
            })
        );

        alice
            .send(&CtrlIn::Start {
                revision: current.revision,
            })
            .await?;
        confirm_start(&mut alice, &mut bob, &current).await?;
        let mut alice_game = alice_peer.accept_stream().await?;
        let mut bob_game = bob_peer.accept_stream().await?;
        let starting = alice_game.receive::<GameOut>().await?;
        assert_eq!(starting, bob_game.receive().await?);
        assert!(matches!(starting, Some(GameOut::Start { start }) if start.settings == settings));
        server.shutdown().await;
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn current_revision_content_mismatch_unreadies_and_blocks_start() -> io::Result<()> {
    timeout(DEADLINE, async {
        let (host, invitation) = Host::bind_lan(loopback())?;
        let server = JolServer::spawn(host, ServerLimits::default());
        let (_alice_client, alice_peer, mut alice, alice_id) =
            join_service(&invitation, "Alice").await?;
        let (_bob_client, _bob_peer, mut bob, bob_id) = join_service(&invitation, "Bob").await?;
        let settings = duel_settings();
        let content = settings.content;
        alice.send(&CtrlIn::Create { settings }).await?;
        let created = room(&mut alice, |room| room.players.len() == 1).await?;
        bob.send(&CtrlIn::Join { room: created.id }).await?;
        let joined = room(&mut bob, |room| room.players.len() == 2).await?;
        let revision = joined.revision;
        let ready = CtrlIn::Ready { revision, content };
        alice.send(&ready).await?;
        bob.send(&ready).await?;
        let both_ready = |room: &RoomState| room.players.iter().all(|player| player.ready);
        room(&mut alice, both_ready).await?;
        room(&mut bob, both_ready).await?;

        let mut different = content;
        different.terrain[0] ^= 1;
        bob.send(&CtrlIn::Ready {
            revision,
            content: different,
        })
        .await?;
        let Some(CtrlOut::Room { room: updated }) = alice.receive().await? else {
            panic!("host did not receive revoked readiness");
        };
        assert_eq!(updated.revision, revision);
        assert_eq!(
            updated
                .players
                .iter()
                .map(|player| (player.id, player.ready))
                .collect::<Vec<_>>(),
            [(alice_id, true), (bob_id, false)]
        );
        assert_eq!(bob.receive().await?, Some(CtrlOut::Room { room: updated }));
        assert_eq!(
            bob.receive().await?,
            Some(CtrlOut::Error {
                reason: Fault::ContentMismatch
            })
        );
        alice.send(&CtrlIn::Start { revision }).await?;
        assert_eq!(
            alice.receive().await?,
            Some(CtrlOut::Error {
                reason: Fault::NotReady
            })
        );

        bob.send(&ready).await?;
        let ready_room = room(&mut alice, both_ready).await?;
        alice.send(&CtrlIn::Start { revision }).await?;
        confirm_start(&mut alice, &mut bob, &ready_room).await?;
        let mut game = alice_peer.accept_stream().await?;
        assert!(matches!(
            game.receive::<GameOut>().await?,
            Some(GameOut::Start { .. })
        ));
        server.shutdown().await;
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn lan_client_rejects_an_untrusted_host_certificate() -> io::Result<()> {
    let (host, invitation) = Host::bind_lan(loopback())?;
    let (_unrelated_host, wrong_invitation) = Host::bind_lan(loopback())?;
    let server = JolServer::spawn(host, ServerLimits::default());
    let wrong_client = wrong_invitation.client(loopback())?;
    let result = timeout(DEADLINE, wrong_client.connect_lan(&invitation)).await?;
    assert!(result.is_err());
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn unsupported_hello_version_cannot_register_or_join_a_room() -> io::Result<()> {
    timeout(DEADLINE, async {
        let (host, invitation) = Host::bind_lan(loopback())?;
        let server = JolServer::spawn(host, ServerLimits::default());
        let (_alice_client, _alice_peer, mut alice, alice_id) =
            join_service(&invitation, "Alice").await?;
        alice
            .send(&CtrlIn::Create {
                settings: duel_settings(),
            })
            .await?;
        let created = room(&mut alice, |_| true).await?;

        let client = invitation.client(loopback())?;
        let peer = client.connect_lan(&invitation).await?;
        let mut obsolete = peer.open_stream().await?;
        obsolete
            .send(&CtrlIn::Hello {
                version: VERSION - 1,
                name: "Obsolete client".into(),
            })
            .await?;
        obsolete.send(&CtrlIn::Join { room: created.id }).await?;
        assert_eq!(
            obsolete.receive().await?,
            Some(CtrlOut::Error {
                reason: Fault::Version
            })
        );
        assert_eq!(obsolete.receive::<CtrlOut>().await?, None);

        let (_bob_client, _bob_peer, mut bob, bob_id) = join_service(&invitation, "Bob").await?;
        assert_eq!(bob_id, alice_id + 1);
        bob.send(&CtrlIn::List).await?;
        let room_id = created.id;
        assert_eq!(
            bob.receive().await?,
            Some(CtrlOut::Rooms {
                rooms: vec![created]
            })
        );
        bob.send(&CtrlIn::Join { room: room_id }).await?;
        let joined = room(&mut bob, |_| true).await?;
        assert_eq!(
            joined
                .players
                .iter()
                .map(|player| (player.id, player.seat))
                .collect::<Vec<_>>(),
            [(alice_id, 0), (bob_id, 1)]
        );
        server.shutdown().await;
        Ok(())
    })
    .await?
}

fn loopback() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

async fn join_service(
    invitation: &LanInvitation,
    name: &str,
) -> io::Result<(Client, Peer, Stream, PlayerId)> {
    let client = invitation.client(loopback())?;
    let peer = client.connect_lan(invitation).await?;
    let mut stream = peer.open_stream().await?;
    stream
        .send(&CtrlIn::Hello {
            version: VERSION,
            name: name.into(),
        })
        .await?;
    let Some(CtrlOut::Welcome { player }) = stream.receive().await? else {
        panic!("expected welcome");
    };
    Ok((client, peer, stream, player))
}

async fn room(
    stream: &mut Stream,
    predicate: impl Fn(&RoomState) -> bool,
) -> io::Result<RoomState> {
    while let Some(message) = stream.receive::<CtrlOut>().await? {
        if let CtrlOut::Room { room } = message
            && predicate(&room)
        {
            return Ok(room);
        }
    }
    panic!("expected room");
}

#[tokio::test]
async fn a_stalled_seat_hits_the_credit_limit_then_departure_is_committed() -> io::Result<()> {
    timeout(DEADLINE, stall()).await?
}

async fn stall() -> io::Result<()> {
    let (host, invitation) = Host::bind_lan(loopback())?;
    let server = JolServer::spawn(
        host,
        ServerLimits {
            stall_timeout: Duration::from_millis(600),
            ..ServerLimits::default()
        },
    );
    let (_alice_client, alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
    let (_bob_client, bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
    start_duel(&mut alice, &mut bob).await?;
    let mut alice_game = alice_peer.accept_stream().await?;
    let mut bob_game = bob_peer.accept_stream().await?;
    assert!(matches!(
        alice_game.receive().await?,
        Some(GameOut::Start { .. })
    ));
    assert!(matches!(
        bob_game.receive().await?,
        Some(GameOut::Start { .. })
    ));

    alice_game
        .send(&GameIn::Loaded {
            content: duel_settings().content,
        })
        .await?;
    bob_game
        .send(&GameIn::Loaded {
            content: duel_settings().content,
        })
        .await?;

    let healthy = async {
        for expected in 1..=2 {
            assert!(matches!(
                alice_game.receive().await?,
                Some(GameOut::Frame { frame }) if frame.tick == expected && frame.departed.is_empty()
            ));
            alice_game
                .send(&GameIn::Progress {
                    applied: expected,
                    digest: None,
                })
                .await?;
        }
        assert!(
            timeout(Duration::from_millis(80), alice_game.receive::<GameOut>())
                .await
                .is_err()
        );
        assert!(matches!(
            alice_game.receive().await?,
            Some(GameOut::Frame { frame }) if frame.tick == 3 && frame.departed == [1]
        ));
        Ok::<_, io::Error>(())
    };
    let stalled = async {
        for expected in 1..=2 {
            assert!(
                matches!(bob_game.receive().await?, Some(GameOut::Frame { frame }) if frame.tick == expected)
            );
        }
        assert_eq!(
            bob_game.receive().await?,
            Some(GameOut::End {
                reason: EndReason::Timeout
            })
        );
        Ok::<_, io::Error>(())
    };
    tokio::try_join!(healthy, stalled)?;
    server.shutdown().await;
    Ok(())
}

async fn start_duel(alice: &mut Stream, bob: &mut Stream) -> io::Result<RoomState> {
    let settings = duel_settings();
    let content = settings.content;
    alice.send(&CtrlIn::Create { settings }).await?;

    let created = room(alice, |room| room.players.len() == 1).await?;
    bob.send(&CtrlIn::Join { room: created.id }).await?;
    let joined = room(bob, |room| room.players.len() == 2).await?;
    alice
        .send(&CtrlIn::Ready {
            revision: joined.revision,
            content,
        })
        .await?;
    bob.send(&CtrlIn::Ready {
        revision: joined.revision,
        content,
    })
    .await?;
    let ready = room(alice, |room| room.players.iter().all(|player| player.ready)).await?;
    alice
        .send(&CtrlIn::Start {
            revision: ready.revision,
        })
        .await?;
    confirm_start(alice, bob, &ready).await?;
    Ok(ready)
}

async fn prepare(stream: &mut Stream, expected: &RoomState) -> io::Result<CtrlIn> {
    while let Some(message) = stream.receive::<CtrlOut>().await? {
        if let CtrlOut::PrepareStart {
            room,
            revision,
            attempt,
            settings,
        } = message
        {
            assert_eq!(room, expected.id);
            assert_eq!(revision, expected.revision);
            assert_eq!(settings, expected.settings);
            return Ok(CtrlIn::StartPrepared {
                room,
                revision,
                attempt,
                content: Some(settings.content),
            });
        }
    }
    panic!("expected start preparation");
}

async fn confirm_start(
    first: &mut Stream,
    second: &mut Stream,
    expected: &RoomState,
) -> io::Result<()> {
    let ready = prepare(first, expected).await?;
    assert_eq!(ready, prepare(second, expected).await?);
    first.send(&ready).await?;
    second.send(&ready).await?;
    let loading = |room: &RoomState| {
        room.id == expected.id
            && room.revision == expected.revision
            && room.phase == RoomPhase::Loading
    };
    assert_eq!(room(first, loading).await?, room(second, loading).await?);
    Ok(())
}

#[tokio::test]
async fn an_idle_lobby_resumes_preparation_timeouts_on_each_attempt() -> io::Result<()> {
    timeout(DEADLINE, async {
        let (host, invitation) = Host::bind_lan(loopback())?;
        let server = JolServer::spawn(
            host,
            ServerLimits {
                loading_timeout: Duration::from_millis(125),
                ..ServerLimits::default()
            },
        );
        let (_alice_client, _alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
        let (_bob_client, _bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
        let settings = duel_settings();
        alice.send(&CtrlIn::Create { settings }).await?;
        let created = room(&mut alice, |room| room.players.len() == 1).await?;
        bob.send(&CtrlIn::Join { room: created.id }).await?;
        let mut lobby = room(&mut bob, |room| room.players.len() == 2).await?;

        for attempt in 1..=2 {
            let ready = CtrlIn::Ready {
                revision: lobby.revision,
                content: lobby.settings.content,
            };
            alice.send(&ready).await?;
            bob.send(&ready).await?;
            let ready = room(&mut alice, |room| {
                room.players.iter().all(|seat| seat.ready)
            })
            .await?;
            alice
                .send(&CtrlIn::Start {
                    revision: ready.revision,
                })
                .await?;
            assert_eq!(
                prepare(&mut alice, &ready).await?,
                prepare(&mut bob, &ready).await?
            );

            let returned =
                |room: &RoomState| room.phase == RoomPhase::Lobby && room.revision > ready.revision;
            lobby = room(&mut alice, returned).await?;
            assert_eq!(lobby, room(&mut bob, returned).await?);
            assert!(lobby.players.iter().all(|seat| !seat.ready));
            let expired = Some(CtrlOut::StartAborted {
                room: lobby.id,
                attempt,
                reason: StartFailure::Timeout,
            });
            assert_eq!(alice.receive().await?, expired);
            assert_eq!(bob.receive().await?, expired);
        }
        server.shutdown().await;
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn loading_has_its_own_deadline_and_no_frames_are_published_early() -> io::Result<()> {
    timeout(DEADLINE, load()).await?
}

async fn load() -> io::Result<()> {
    let (host, invitation) = Host::bind_lan(loopback())?;
    let server = JolServer::spawn(
        host,
        ServerLimits {
            loading_timeout: Duration::from_millis(600),
            stall_timeout: Duration::from_millis(80),
            ..ServerLimits::default()
        },
    );
    let (_alice_client, alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
    let (_bob_client, bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
    start_duel(&mut alice, &mut bob).await?;
    let mut alice_game = alice_peer.accept_stream().await?;
    let mut bob_game = bob_peer.accept_stream().await?;
    assert!(matches!(
        alice_game.receive().await?,
        Some(GameOut::Start { .. })
    ));
    assert!(matches!(
        bob_game.receive().await?,
        Some(GameOut::Start { .. })
    ));
    let input = GameIn::Input {
        serial: 1,
        commands: vec![decode_payload(br#"{"unit":"loading"}"#).unwrap()],
    };
    bob_game.send(&input).await?;
    loop {
        let Some(message) = bob.receive().await? else {
            panic!("expected loading rejection");
        };
        if let CtrlOut::Error { reason } = message {
            assert_eq!(reason, Fault::NotReady);
            break;
        }
    }
    alice_game
        .send(&GameIn::Loaded {
            content: duel_settings().content,
        })
        .await?;
    alice_game.send(&input).await?;
    assert_eq!(
        alice.receive::<CtrlOut>().await?,
        Some(CtrlOut::Error {
            reason: Fault::NotReady
        })
    );
    assert!(
        timeout(Duration::from_millis(160), alice_game.receive::<GameOut>())
            .await
            .is_err()
    );
    let ended = Some(GameOut::End {
        reason: EndReason::StartAborted,
    });
    assert_eq!(alice_game.receive().await?, ended);
    assert_eq!(bob_game.receive().await?, ended);

    let returned = |room: &RoomState| room.phase == RoomPhase::Lobby;
    let retry = room(&mut alice, returned).await?;
    assert_eq!(retry, room(&mut bob, returned).await?);
    assert_eq!(retry.players.len(), 2);
    assert!(retry.players.iter().all(|seat| !seat.ready));
    drop(alice_game);
    drop(bob_game);
    let ready = CtrlIn::Ready {
        revision: retry.revision,
        content: retry.settings.content,
    };
    alice.send(&ready).await?;
    bob.send(&ready).await?;
    let ready = room(&mut alice, |room| {
        room.players.iter().all(|seat| seat.ready)
    })
    .await?;
    alice
        .send(&CtrlIn::Start {
            revision: ready.revision,
        })
        .await?;
    confirm_start(&mut alice, &mut bob, &ready).await?;
    let (mut alice_game, mut bob_game) = start_streams(&alice_peer, &bob_peer).await?;
    assert_eq!(first_frame(&mut alice_game).await?, 1);
    assert_eq!(first_frame(&mut bob_game).await?, 1);
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn quick_queue_pairs_oldest_compatible_seats_and_finishes_by_agreement() -> io::Result<()> {
    timeout(DEADLINE, quick_match()).await?
}

async fn quick_match() -> io::Result<()> {
    let (host, invitation) = Host::bind_lan(loopback())?;
    let server = JolServer::spawn(
        host,
        ServerLimits {
            rooms: 1,
            ..ServerLimits::default()
        },
    );
    let (_filler_client, _filler_peer, mut filler, _) = join_service(&invitation, "Filler").await?;
    let (_alice_client, alice_peer, mut alice, alice_id) =
        join_service(&invitation, "Alice").await?;
    let (_bob_client, _bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
    let (_carl_client, carl_peer, mut carl, carl_id) = join_service(&invitation, "Carl").await?;
    let (_dina_client, _dina_peer, mut dina, _) = join_service(&invitation, "Dina").await?;

    let first = duel_settings();
    filler
        .send(&CtrlIn::Create {
            settings: first.clone(),
        })
        .await?;
    room(&mut filler, |room| room.players.len() == 1).await?;
    queue(&mut alice, first.clone()).await?;
    queue(
        &mut bob,
        Settings {
            map: "incompatible.map".into(),
            ..first.clone()
        },
    )
    .await?;
    queue(
        &mut carl,
        Settings {
            seed: 999,
            ..first.clone()
        },
    )
    .await?;
    queue(&mut dina, first.clone()).await?;
    filler.send(&CtrlIn::Leave).await?;
    assert_eq!(filler.receive().await?, Some(CtrlOut::Left));

    let assigned = room(&mut alice, |room| room.players.len() == 2).await?;
    assert_eq!(
        assigned,
        room(&mut carl, |room| room.players.len() == 2).await?
    );
    assert_eq!(
        assigned
            .players
            .iter()
            .map(|seat| seat.id)
            .collect::<Vec<_>>(),
        [alice_id, carl_id]
    );
    assert_eq!(assigned.settings.seed, first.seed);
    assert_eq!(assigned.host, alice_id);

    bob.send(&CtrlIn::CancelQueue).await?;
    assert_eq!(bob.receive().await?, Some(CtrlOut::QueueCanceled));
    dina.send(&CtrlIn::List).await?;
    assert_eq!(
        dina.receive().await?,
        Some(CtrlOut::Rooms { rooms: Vec::new() })
    );
    alice
        .send(&CtrlIn::Queue {
            settings: first.clone(),
        })
        .await?;
    assert_eq!(
        alice.receive().await?,
        Some(CtrlOut::Error {
            reason: Fault::AlreadyJoined
        })
    );

    let ready = CtrlIn::Ready {
        revision: assigned.revision,
        content: first.content,
    };
    alice.send(&ready).await?;
    room(&mut alice, |room| room.players[0].ready).await?;
    assert!(
        timeout(Duration::from_millis(40), alice_peer.accept_stream())
            .await
            .is_err()
    );
    carl.send(&ready).await?;
    confirm_start(&mut alice, &mut carl, &assigned).await?;

    let (mut alice_game, mut carl_game) = start_streams(&alice_peer, &carl_peer).await?;
    let tick = first_frame(&mut alice_game).await?;
    assert_eq!(tick, first_frame(&mut carl_game).await?);
    let complete = GameIn::Finished {
        applied: tick,
        digest: 567,
    };
    alice_game.send(&complete).await?;
    assert!(
        timeout(Duration::from_millis(40), end_reason(&mut alice_game))
            .await
            .is_err()
    );
    carl_game.send(&complete).await?;
    assert_eq!(end_reason(&mut alice_game).await?, EndReason::Complete);
    assert_eq!(end_reason(&mut carl_game).await?, EndReason::Complete);
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn quick_assignment_releases_both_seats_on_cancel_or_disconnect() -> io::Result<()> {
    timeout(DEADLINE, cancel_or_disconnect()).await?
}

async fn cancel_or_disconnect() -> io::Result<()> {
    let (host, invitation) = Host::bind_lan(loopback())?;
    let server = JolServer::spawn(host, ServerLimits::default());
    let (_alice_client, _alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
    let (_bob_client, bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
    let (_carl_client, _carl_peer, mut carl, _) = join_service(&invitation, "Carl").await?;
    let settings = duel_settings();

    queue(&mut alice, settings.clone()).await?;
    alice.send(&CtrlIn::CancelQueue).await?;
    assert_eq!(alice.receive().await?, Some(CtrlOut::QueueCanceled));
    queue(&mut bob, settings.clone()).await?;
    queue(&mut carl, settings.clone()).await?;
    let assigned = room(&mut bob, |room| room.players.len() == 2).await?;
    assert_eq!(
        assigned,
        room(&mut carl, |room| room.players.len() == 2).await?
    );
    carl.send(&CtrlIn::CancelQueue).await?;
    assert_eq!(carl.receive().await?, Some(CtrlOut::QueueCanceled));
    assert_eq!(bob.receive().await?, Some(CtrlOut::Left));

    queue(&mut bob, settings.clone()).await?;
    queue(&mut alice, settings.clone()).await?;
    let rematched = room(&mut alice, |room| room.players.len() == 2).await?;
    assert_eq!(
        rematched,
        room(&mut bob, |room| room.players.len() == 2).await?
    );
    assert_ne!(assigned.id, rematched.id);
    bob_peer.close();
    assert_eq!(alice.receive().await?, Some(CtrlOut::Left));

    queue(&mut alice, settings.clone()).await?;
    queue(&mut carl, settings).await?;
    assert_eq!(
        room(&mut alice, |room| room.players.len() == 2).await?,
        room(&mut carl, |room| room.players.len() == 2).await?
    );
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn conflicting_finish_frame_or_digest_ends_as_desynchronized() -> io::Result<()> {
    for (tick, digest) in [(1, 61), (2, 60)] {
        timeout(DEADLINE, conflicting_finish(tick, digest)).await??;
    }
    Ok(())
}

async fn conflicting_finish(tick: u32, digest: u64) -> io::Result<()> {
    let (host, invitation) = Host::bind_lan(loopback())?;
    let server = JolServer::spawn(host, ServerLimits::default());
    let (_alice_client, alice_peer, mut alice, _) = join_service(&invitation, "Alice").await?;
    let (_bob_client, bob_peer, mut bob, _) = join_service(&invitation, "Bob").await?;
    start_duel(&mut alice, &mut bob).await?;
    let (mut alice_game, mut bob_game) = start_streams(&alice_peer, &bob_peer).await?;
    for expected in 1..=2 {
        assert_eq!(first_frame(&mut alice_game).await?, expected);
        assert_eq!(first_frame(&mut bob_game).await?, expected);
    }
    alice_game
        .send(&GameIn::Finished {
            applied: 1,
            digest: 60,
        })
        .await?;
    bob_game
        .send(&GameIn::Finished {
            applied: tick,
            digest,
        })
        .await?;
    assert_eq!(
        end_reason(&mut alice_game).await?,
        EndReason::Desynchronized
    );
    assert_eq!(end_reason(&mut bob_game).await?, EndReason::Desynchronized);
    server.shutdown().await;
    Ok(())
}

async fn queue(control: &mut Stream, settings: Settings) -> io::Result<()> {
    control.send(&CtrlIn::Queue { settings }).await?;
    assert_eq!(control.receive().await?, Some(CtrlOut::Queued));
    Ok(())
}

async fn start_streams(alice: &Peer, bob: &Peer) -> io::Result<(Stream, Stream)> {
    let mut alice = alice.accept_stream().await?;
    let mut bob = bob.accept_stream().await?;
    let start = alice.receive::<GameOut>().await?;
    assert_eq!(start, bob.receive().await?);
    let Some(GameOut::Start { start }) = start else {
        panic!("expected start");
    };
    let loaded = GameIn::Loaded {
        content: start.settings.content,
    };
    alice.send(&loaded).await?;
    bob.send(&loaded).await?;
    Ok((alice, bob))
}

async fn first_frame(stream: &mut Stream) -> io::Result<u32> {
    let Some(GameOut::Frame { frame }) = stream.receive().await? else {
        panic!("expected frame");
    };
    Ok(frame.tick)
}

async fn end_reason(stream: &mut Stream) -> io::Result<EndReason> {
    while let Some(message) = stream.receive().await? {
        if let GameOut::End { reason } = message {
            return Ok(reason);
        }
    }
    panic!("expected finished game");
}

fn duel_settings() -> Settings {
    Settings {
        map: "example.map".into(),
        slots: 2,
        tick_ms: 30,
        input_delay: 2,
        max_lead: 2,
        content: Content {
            simulation: [1; 32],
            map: [2; 32],
            effective_map: [3; 32],
            terrain: [13; 32],
            rules: 4,
            team_ai: [5; 32],
            extensions: [6; 32],
        },
        seed: 42,
    }
}
