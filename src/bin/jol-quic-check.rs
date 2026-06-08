use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use jimao_core::headless_scenario::SIM_TICK_MS;
use jimao_core::net::jol_frames::encode_order;
use jimao_core::net::jol_scenario::{JolScenario, read_content};
use jimao_core::sim::command::Command;
use jimao_jol_protocol::{
    CtrlIn, CtrlOut, EndReason, Frame, GameIn, GameOut, PlayerId, RoomPhase, RoomState, Settings,
    Start, VERSION,
};
use jimao_jol_transport::{Client, Host, JolServer, LanInvitation, Peer, ServerLimits, Stream};
use serde::Deserialize;

mod jol_state_trace;

use jol_state_trace::{Capture, compare_files};

struct Connection {
    _client: Client,
    peer: Peer,
    control: Stream,
    player: PlayerId,
}

impl Connection {
    async fn open(invitation: &LanInvitation, name: &str, bind: SocketAddr) -> Result<Self> {
        let client = invitation.client(bind)?;
        let peer = client.connect_lan(invitation).await?;
        let mut control = peer.open_stream().await?;
        control
            .send(&CtrlIn::Hello {
                version: VERSION,
                name: name.into(),
            })
            .await?;
        let Some(CtrlOut::Welcome { player }) = control.receive().await? else {
            bail!("the JOL server did not establish a session");
        };
        Ok(Self {
            _client: client,
            peer,
            control,
            player,
        })
    }

    async fn room_when(&mut self, predicate: impl Fn(&RoomState) -> bool) -> Result<RoomState> {
        loop {
            match self
                .control
                .receive::<CtrlOut>()
                .await?
                .context("JOL control closed")?
            {
                CtrlOut::Room { room } if predicate(&room) => return Ok(room),
                CtrlOut::Error { reason } => return Err(reason.into()),
                CtrlOut::StartAborted { reason, .. } => return Err(reason.into()),
                _ => {}
            }
        }
    }

    async fn begin(&mut self, retail: &Path, expected: &RoomState) -> Result<(Stream, Start)> {
        let attempt = loop {
            let message = self
                .control
                .receive::<CtrlOut>()
                .await?
                .context("JOL control closed")?;
            match message {
                CtrlOut::PrepareStart {
                    room,
                    revision,
                    attempt,
                    settings,
                } if room == expected.id
                    && revision == expected.revision
                    && settings == expected.settings =>
                {
                    let content = read_content(retail, &settings.map, settings.seed);
                    self.control
                        .send(&CtrlIn::StartPrepared {
                            room,
                            revision,
                            attempt,
                            content: content.as_ref().ok().copied(),
                        })
                        .await?;
                    ensure!(
                        settings.content.matches_gameplay(&content?),
                        "the JOL resources changed before start"
                    );
                    break attempt;
                }
                CtrlOut::StartAborted { reason, .. } => return Err(reason.into()),
                CtrlOut::Error { reason } => return Err(reason.into()),
                _ => {}
            }
        };
        self.room_when(|room| {
            room.id == expected.id
                && room.revision == expected.revision
                && room.phase == RoomPhase::Loading
        })
        .await?;
        let mut game = self.peer.accept_stream().await?;
        let Some(GameOut::Start { start }) = game.receive().await? else {
            bail!("JOL did not start on the game stream");
        };
        ensure!(
            start.id == attempt,
            "JOL game stream does not match its preparation"
        );
        Ok((game, start))
    }
}

struct Trace {
    frames: Vec<Frame>,
    digests: Vec<u64>,
    executed: usize,
}

async fn play(
    retail: &Path,
    player: PlayerId,
    mut game: Stream,
    start: &Start,
    ticks: u32,
    mut capture: Option<Capture>,
) -> Result<(Trace, Stream, Box<JolScenario>)> {
    let mut scenario = match JolScenario::load(retail, start, player) {
        Ok(scenario) => scenario,
        Err(error) => {
            let _ = game.send(&GameIn::LoadFailed).await;
            return Err(error.into());
        }
    };
    let initial_digest = scenario.world.sim().state_hash();
    if let Some(capture) = &mut capture {
        capture.record(0, initial_digest, scenario.world.sim())?;
    }
    let seat = start
        .players
        .iter()
        .find(|occupant| occupant.id == player)
        .context("local player has no assigned seat")?
        .seat;
    let owner = scenario.owner(seat).context("local seat has no house")?;
    let actor = scenario
        .world
        .sim()
        .entities()
        .values_sorted()
        .find(|entity| {
            entity.owner() == owner
                && matches!(
                    scenario.world.sim().resolve(entity.type_ref()),
                    "AMCV" | "SMCV" | "PCV" | "MTNK" | "HTNK" | "LTNK" | "HTK" | "FV" | "E1" | "E2"
                )
        })
        .context("the test map needs a starting mobile unit at every tested seat")?;
    let movement = Command::Move {
        entity_id: actor.stable_id(),
        target_rx: actor.position.rx().saturating_add(3),
        target_ry: actor.position.ry(),
    };
    let content = jimao_core::net::jol_scenario::content(&scenario.world)?;
    game.send(&GameIn::Loaded { content }).await?;
    let mut trace = Trace {
        frames: Vec::new(),
        digests: vec![initial_digest],
        executed: 0,
    };
    let step = Duration::from_millis(u64::from(start.settings.tick_ms));
    let mut earliest = tokio::time::Instant::now();
    while trace.frames.len() < ticks as usize {
        match game
            .receive::<GameOut>()
            .await?
            .context("JOL game closed")?
        {
            GameOut::Frame { frame } => {
                tokio::time::sleep_until(earliest).await;
                let tick = frame.tick;
                if tick == 1 {
                    game.send(&GameIn::Input {
                        serial: 1,
                        commands: vec![encode_order(&movement)?],
                    })
                    .await?;
                }
                let output = scenario.advance(frame.clone())?;
                trace.executed += output.tick.executed_commands;
                earliest = tokio::time::Instant::now() + step;
                let digest = scenario.world.sim().state_hash();
                if let Some(capture) = &mut capture {
                    capture.record(tick, digest, scenario.world.sim())?;
                }
                trace.frames.push(frame);
                trace.digests.push(digest);
                game.send(&GameIn::Progress {
                    applied: tick,
                    digest: Some(digest),
                })
                .await?;
            }
            GameOut::End { reason } => bail!("JOL ended before frame {ticks}: {reason:?}"),
            GameOut::Start { .. } => bail!("duplicate JOL start"),
        }
    }
    Ok((trace, game, Box::new(scenario)))
}

fn compare(expected: &[u64], actual: &[u64], label: &str) -> Result<()> {
    ensure!(
        expected.len() == actual.len(),
        "{label}: trace length differs"
    );
    if let Some((tick, (expected, actual))) = expected
        .iter()
        .zip(actual)
        .enumerate()
        .find(|(_, (expected, actual))| expected != actual)
    {
        bail!("{label}: first state difference at frame {tick}: {expected:016x} != {actual:016x}");
    }
    Ok(())
}

async fn verify_gui_peer(
    retail: &Path,
    invite: &Path,
    ticks: u32,
    capture_dir: Option<&Path>,
) -> Result<()> {
    #[derive(Deserialize)]
    struct InvitationFile {
        address: SocketAddr,
        certificate: Vec<u8>,
    }
    let file: InvitationFile = serde_json::from_slice(&std::fs::read(invite)?)?;
    let invitation = LanInvitation {
        address: file.address,
        certificate: file.certificate.into(),
    };
    let bind = if invitation.address.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    }
    .parse()?;
    let mut conn = Connection::open(&invitation, "Fixture Guest", bind).await?;
    let room_id = loop {
        conn.control.send(&CtrlIn::List).await?;
        match conn
            .control
            .receive::<CtrlOut>()
            .await?
            .context("JOL control closed")?
        {
            CtrlOut::Rooms { rooms } => {
                if let Some(room) = rooms
                    .iter()
                    .find(|room| room.phase == RoomPhase::Lobby && room.players.len() == 1)
                {
                    break room.id;
                }
                tokio::time::sleep(Duration::from_millis(75)).await;
            }
            CtrlOut::Error { reason } => return Err(reason.into()),
            _ => {}
        }
    };
    conn.control.send(&CtrlIn::Join { room: room_id }).await?;
    let room = conn.room_when(|room| room.players.len() == 2).await?;
    let content = read_content(retail, &room.settings.map, room.settings.seed)?;
    ensure!(
        room.settings.content.matches_gameplay(&content),
        "GUI host selected different local content"
    );
    conn.control
        .send(&CtrlIn::Ready {
            revision: room.revision,
            content,
        })
        .await?;
    let (game, start) = conn.begin(retail, &room).await?;
    let capture = capture_dir
        .map(|dir| Capture::open(&dir.join("guest.jsonl"), &start))
        .transpose()?;
    let (trace, mut game, _) = play(retail, conn.player, game, &start, ticks, capture).await?;
    ensure!(
        trace.executed > 0,
        "the GUI-hosted game did not receive the fixture's command"
    );
    let digest = trace.digests.last().context("the match did not advance")?;
    println!(
        "gui_hosted map={} ticks={ticks} fixture_state={digest:016x}",
        room.settings.map
    );
    game.send(&GameIn::Leave).await?;
    Ok(())
}

async fn verify(retail: &Path, map: &str, ticks: u32, capture_dir: Option<&Path>) -> Result<()> {
    let bind = "127.0.0.1:0".parse()?;
    let seed = 0x5eed_0001;
    let content = read_content(retail, map, seed)?;
    let settings = Settings {
        map: map.into(),
        content,
        slots: 2,
        seed,
        tick_ms: u16::try_from(SIM_TICK_MS)?,
        input_delay: 2,
        max_lead: 4,
    };
    let (host, invitation) = Host::bind_lan(bind)?;
    let server = JolServer::spawn(host, ServerLimits::default());
    let mut first = Connection::open(&invitation, "First", bind).await?;
    let mut second = Connection::open(&invitation, "Second", bind).await?;
    first.control.send(&CtrlIn::Create { settings }).await?;
    let room = first.room_when(|_| true).await?;
    second.control.send(&CtrlIn::Join { room: room.id }).await?;
    let joined = second.room_when(|room| room.players.len() == 2).await?;
    let revision = joined.revision;
    first
        .control
        .send(&CtrlIn::Ready { revision, content })
        .await?;
    second
        .control
        .send(&CtrlIn::Ready { revision, content })
        .await?;
    first
        .room_when(|room| {
            room.revision == revision && room.players.iter().all(|player| player.ready)
        })
        .await?;
    first.control.send(&CtrlIn::Start { revision }).await?;
    let ((first_game, start), (second_game, second_start)) =
        tokio::try_join!(first.begin(retail, &joined), second.begin(retail, &joined))?;
    ensure!(
        start == second_start,
        "the two seats received different start contracts"
    );
    let first_capture = capture_dir
        .map(|dir| Capture::open(&dir.join("first.jsonl"), &start))
        .transpose()?;
    let second_capture = capture_dir
        .map(|dir| Capture::open(&dir.join("second.jsonl"), &start))
        .transpose()?;
    let ((first_trace, mut first_game, mut survivor), (second_trace, mut second_game, _)) = tokio::try_join!(
        play(
            retail,
            first.player,
            first_game,
            &start,
            ticks,
            first_capture
        ),
        play(
            retail,
            second.player,
            second_game,
            &start,
            ticks,
            second_capture
        ),
    )?;
    if let Some(dir) = capture_dir {
        compare_files(&dir.join("first.jsonl"), &dir.join("second.jsonl"))
            .context("comparing QUIC peer state traces")?;
    }
    ensure!(
        first_trace.frames == second_trace.frames,
        "the ordered game streams diverged"
    );
    ensure!(
        first_trace.executed >= 2 && first_trace.executed == second_trace.executed,
        "the QUIC peers did not execute the same gameplay orders"
    );
    compare(&first_trace.digests, &second_trace.digests, "QUIC peers")?;

    let departed_seat = start
        .players
        .iter()
        .find(|occupant| occupant.id == second.player)
        .context("the leaving peer has no seat")?
        .seat;
    second_game.send(&GameIn::Leave).await?;
    let departure_tick = loop {
        let frame = match first_game.receive().await?.context("JOL game closed")? {
            GameOut::Frame { frame } => frame,
            event => bail!("the survivor did not receive a departure frame: {event:?}"),
        };
        let departed = frame.departed.contains(&departed_seat);
        let applied = frame.tick;
        survivor.advance(frame)?;
        let digest = survivor.world.sim().state_hash();
        if departed {
            ensure!(
                survivor.match_finished(),
                "the departure did not resolve the match"
            );
            first_game
                .send(&GameIn::Finished { applied, digest })
                .await?;
            break applied;
        }
        first_game
            .send(&GameIn::Progress {
                applied,
                digest: Some(digest),
            })
            .await?;
    };
    loop {
        match first_game
            .receive()
            .await?
            .context("JOL game closed before completion")?
        {
            GameOut::End {
                reason: EndReason::Complete,
            } => break,
            GameOut::Frame { .. } => {}
            event => bail!("unexpected event after the survivor finished: {event:?}"),
        }
    }
    let first_player = first.player;
    drop((first_game, second_game, first, second, survivor));
    server.shutdown().await;

    let mut local = JolScenario::load(retail, &start, first_player)?;
    let mut local_capture = capture_dir
        .map(|dir| Capture::open(&dir.join("offline.jsonl"), &start))
        .transpose()?;
    let initial_digest = local.world.sim().state_hash();
    if let Some(capture) = &mut local_capture {
        capture.record(0, initial_digest, local.world.sim())?;
    }
    let mut local_digests = vec![initial_digest];
    let mut seats = std::collections::BTreeSet::new();
    for frame in first_trace.frames {
        seats.extend(frame.inputs.iter().map(|input| input.seat));
        let tick = frame.tick;
        local.advance(frame)?;
        let digest = local.world.sim().state_hash();
        if let Some(capture) = &mut local_capture {
            capture.record(tick, digest, local.world.sim())?;
        }
        local_digests.push(digest);
    }
    ensure!(
        seats.len() == 2,
        "commands from both seats were not delivered"
    );
    if let Some(dir) = capture_dir {
        compare_files(&dir.join("first.jsonl"), &dir.join("offline.jsonl"))
            .context("comparing the QUIC and offline state traces")?;
    }
    compare(&first_trace.digests, &local_digests, "offline simulation")?;
    let synchronized = local.world.sim().state_hash();
    println!(
        "map={map} ticks={ticks} quic_peers=2 issuing_seats={} state={synchronized:016x} departure_tick={departure_tick} end=Complete",
        seats.len()
    );
    Ok(())
}

fn main() -> Result<()> {
    std::thread::Builder::new()
        .name("jol-quic-simulation".into())
        .stack_size(64 * 1024 * 1024)
        .spawn(run)?
        .join()
        .map_err(|_| anyhow::anyhow!("JOL simulation worker panicked"))?
}

#[tokio::main(flavor = "current_thread")]
async fn run() -> Result<()> {
    const USAGE: &str = "usage: jol-quic-check <retail-path> [map | --join <invite>] [ticks] [--trace <new-directory>] or jol-quic-check --compare-traces <first.jsonl> <second.jsonl>";
    let mut args = std::env::args_os().skip(1).peekable();
    let retail = args.next().context(USAGE)?;
    if retail == "--compare-traces" {
        let first = args.next().context(USAGE)?;
        let second = args.next().context(USAGE)?;
        ensure!(args.next().is_none(), "{USAGE}");
        let last = compare_files(Path::new(&first), Path::new(&second))?;
        println!("state traces agree from frame 0 through frame {last}");
        return Ok(());
    }
    let mut value = || args.next_if(|arg| arg != "--trace");
    let map = value().unwrap_or_else(|| "Death.mmx".into());
    let invitation = if map == "--join" {
        Some(value().context("missing JOL invitation file")?)
    } else {
        None
    };
    let ticks = value().unwrap_or_else(|| "120".into());
    let ticks: u32 = ticks.to_str().context("invalid frame count")?.parse()?;
    ensure!((12..=600).contains(&ticks), "frame count must be in 12–600");
    let capture_dir = match args.next() {
        Some(arg) if arg == "--trace" => Some(args.next().context("missing JOL trace directory")?),
        Some(_) => bail!("{USAGE}"),
        None => None,
    };
    ensure!(args.next().is_none(), "{USAGE}");
    let capture_dir = capture_dir.as_ref().map(Path::new);
    if let Some(path) = capture_dir {
        std::fs::create_dir(path)
            .with_context(|| format!("creating JOL state trace directory {}", path.display()))?;
        println!("state_trace_dir={}", path.display());
    }
    jimao_core::sim::parallel::start_worker_pool();
    tokio::time::timeout(Duration::from_secs(90), async {
        match invitation {
            Some(invitation) => {
                verify_gui_peer(
                    Path::new(&retail),
                    Path::new(&invitation),
                    ticks,
                    capture_dir,
                )
                .await
            }
            None => {
                verify(
                    Path::new(&retail),
                    map.to_str().context("invalid map name")?,
                    ticks,
                    capture_dir,
                )
                .await
            }
        }
    })
    .await
    .context("JOL fixture exceeded its deadline")?
}
