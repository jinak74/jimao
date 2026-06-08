use std::{
    collections::BTreeSet,
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

use jimao_jol_protocol::{CtrlIn, CtrlOut, GameIn, GameOut};
use tokio::{
    sync::{mpsc, oneshot},
    task::{JoinHandle, JoinSet},
    time::{self, MissedTickBehavior},
};

use crate::{
    Host, Peer, Reader, WebHost, Writer,
    authority::{Authority, CONTROL_QUEUE, GAME_QUEUE, GameMessage},
};

#[derive(Clone, Copy, Debug)]
pub struct ServerLimits {
    pub connections: usize,
    pub rooms: usize,
    pub handshake_timeout: Duration,
    pub write_timeout: Duration,
    pub loading_timeout: Duration,
    pub stall_timeout: Duration,
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            connections: 32,
            rooms: 16,
            handshake_timeout: Duration::from_secs(5),
            write_timeout: Duration::from_secs(3),
            loading_timeout: Duration::from_secs(60),
            stall_timeout: Duration::from_secs(5),
        }
    }
}

pub struct JolServer {
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl JolServer {
    pub fn spawn(host: Host, limits: ServerLimits) -> Self {
        Self::spawn_listeners(Some(host), None, limits)
    }

    pub fn spawn_with_web(native: Option<Host>, web: WebHost, limits: ServerLimits) -> Self {
        Self::spawn_listeners(native, Some(web), limits)
    }

    fn spawn_listeners(native: Option<Host>, web: Option<WebHost>, limits: ServerLimits) -> Self {
        let limits = ServerLimits {
            connections: limits.connections.clamp(1, 64),
            rooms: limits.rooms.clamp(1, 32),
            ..limits
        };
        let (stop, stop_rx) = oneshot::channel();
        let task = tokio::spawn(serve(native, web, limits, stop_rx));
        Self {
            stop: Some(stop),
            task: Some(task),
        }
    }

    pub async fn shutdown(mut self) {
        self.stop();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }

    fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

impl Drop for JolServer {
    fn drop(&mut self) {
        self.stop();
    }
}

type RoomAuthority = Arc<Mutex<Authority>>;

enum Incoming {
    Native(quinn::Incoming),
    Web(wtransport::endpoint::IncomingSession, Arc<BTreeSet<String>>),
}

impl Incoming {
    async fn accept(self) -> io::Result<Option<Peer>> {
        match self {
            Self::Native(incoming) => Peer::accept(incoming).await.map(Some),
            Self::Web(incoming, origins) => crate::web::accept(incoming, &origins).await,
        }
    }

    fn refuse(self) {
        match self {
            Self::Native(incoming) => incoming.refuse(),
            Self::Web(incoming, _) => incoming.refuse(),
        }
    }
}

async fn next_connection(native: Option<&Host>, web: Option<&WebHost>) -> Option<Incoming> {
    tokio::select! {
        incoming = async {
            if let Some(native) = native {
                native.endpoint.accept().await
            } else {
                std::future::pending().await
            }
        } => incoming.map(Incoming::Native),
        incoming = async {
            if let Some(web) = web {
                Incoming::Web(web.endpoint.accept().await, web.origins.clone())
            } else {
                std::future::pending().await
            }
        } => Some(incoming),
    }
}

async fn serve(
    native: Option<Host>,
    web: Option<WebHost>,
    limits: ServerLimits,
    mut stop: oneshot::Receiver<()>,
) {
    let authority = Authority::new(limits);
    let clock_waker = authority.clock_waker();
    let authority = Arc::new(Mutex::new(authority));
    let mut sessions = JoinSet::new();
    let mut clock = time::interval(Duration::from_millis(4));
    let mut clock_active = false;
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = &mut stop => break,
            incoming = next_connection(native.as_ref(), web.as_ref()) => {
                let Some(incoming) = incoming else {
                    break;
                };
                if sessions.len() >= limits.connections {
                    incoming.refuse();
                } else {
                    let authority = authority.clone();
                    sessions.spawn(async move {
                        let _ = serve_peer(incoming, authority, limits).await;
                    });
                }
            }
            _ = sessions.join_next(), if !sessions.is_empty() => {}
            _ = clock_waker.notified() => clock_active = true,
            _ = clock.tick(), if clock_active => {
                clock_active = authority.lock().expect("JOL authority").tick(time::Instant::now());
            }
        }
    }
    if let Some(native) = native {
        native.close();
    }
    if let Some(web) = web {
        web.close();
    }
    sessions.shutdown().await;
}

async fn serve_peer(
    incoming: Incoming,
    authority: RoomAuthority,
    limits: ServerLimits,
) -> io::Result<()> {
    let Some(peer) = time::timeout(limits.handshake_timeout, incoming.accept()).await?? else {
        return Ok(());
    };
    let (mut control_reader, mut control_writer) =
        time::timeout(limits.handshake_timeout, peer.accept_stream())
            .await??
            .split();
    let hello = time::timeout(limits.handshake_timeout, control_reader.receive::<CtrlIn>())
        .await??
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "missing JOL hello"))?;
    let (control_tx, control_rx) = mpsc::channel(CONTROL_QUEUE);
    let (game_tx, game_rx) = mpsc::channel(GAME_QUEUE);
    let registered =
        authority
            .lock()
            .expect("JOL authority")
            .register(hello, peer.clone(), control_tx, game_tx);
    let player = match registered {
        Ok(player) => player,
        Err(reason) => {
            time::timeout(
                limits.write_timeout,
                control_writer.send(&CtrlOut::Error { reason }),
            )
            .await??;
            let _ = time::timeout(limits.write_timeout, control_writer.finish()).await;
            return Ok(());
        }
    };
    let result = tokio::select! {
        result = read_control(player, &authority, &mut control_reader) => result,
        result = write_control(&mut control_writer, control_rx, limits) => result,
        result = serve_games(player, &peer, &authority, game_rx, limits) => result,
        _ = peer.closed() => Ok(()),
    };
    authority.lock().expect("JOL authority").disconnect(player);
    peer.close();
    result
}

async fn read_control(
    player: u64,
    authority: &RoomAuthority,
    reader: &mut Reader,
) -> io::Result<()> {
    while let Some(message) = reader.receive().await? {
        authority
            .lock()
            .expect("JOL authority")
            .control(player, message);
        tokio::task::yield_now().await;
    }
    Ok(())
}

async fn write_control(
    writer: &mut Writer,
    mut output: mpsc::Receiver<Arc<CtrlOut>>,
    limits: ServerLimits,
) -> io::Result<()> {
    while let Some(message) = output.recv().await {
        time::timeout(limits.write_timeout, writer.send(message.as_ref())).await??;
    }
    Ok(())
}

async fn serve_games(
    player: u64,
    peer: &Peer,
    authority: &RoomAuthority,
    mut output: mpsc::Receiver<Arc<GameMessage>>,
    limits: ServerLimits,
) -> io::Result<()> {
    while let Some(message) = output.recv().await {
        let GameMessage::Start { match_id, message } = message.as_ref() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing JOL match start",
            ));
        };
        if serve_game(
            player,
            *match_id,
            message,
            peer,
            authority,
            &mut output,
            limits,
        )
        .await
        .is_err()
        {
            authority
                .lock()
                .expect("JOL authority")
                .game_closed(player, *match_id);
            discard_game(&mut output).await?;
        }
    }
    Ok(())
}

async fn serve_game(
    player: u64,
    match_id: u64,
    start: &crate::stream::EncodedMessage,
    peer: &Peer,
    authority: &RoomAuthority,
    output: &mut mpsc::Receiver<Arc<GameMessage>>,
    limits: ServerLimits,
) -> io::Result<()> {
    let (mut reader, mut writer) = time::timeout(limits.write_timeout, peer.open_stream())
        .await??
        .split();
    time::timeout(limits.write_timeout, writer.send_encoded(start)).await??;
    let outgoing = write_game(&mut writer, output, limits);
    tokio::pin!(outgoing);
    tokio::select! {
        result = &mut outgoing => result,
        result = read_game(player, match_id, authority, &mut reader) => {
            result?;
            outgoing.await
        }
    }
}

async fn discard_game(output: &mut mpsc::Receiver<Arc<GameMessage>>) -> io::Result<()> {
    // 대전 스트림이 닫혀도 로비 연결은 끝내지 않고 해당 대전의 종료 알림까지만 비운다.
    while let Some(message) = output.recv().await {
        match message.as_ref() {
            GameMessage::Frame(_) => {}
            GameMessage::End(_) => return Ok(()),
            GameMessage::Start { .. } => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "missing JOL match end before next start",
                ));
            }
        }
    }
    Ok(())
}

async fn read_game(
    player: u64,
    match_id: u64,
    authority: &RoomAuthority,
    reader: &mut Reader,
) -> io::Result<()> {
    while let Some(message) = reader.receive::<GameIn>().await? {
        if !authority
            .lock()
            .expect("JOL authority")
            .game(player, match_id, message)
        {
            return Ok(());
        }
        tokio::task::yield_now().await;
    }
    authority
        .lock()
        .expect("JOL authority")
        .game_closed(player, match_id);
    Ok(())
}

async fn write_game(
    writer: &mut Writer,
    output: &mut mpsc::Receiver<Arc<GameMessage>>,
    limits: ServerLimits,
) -> io::Result<()> {
    while let Some(message) = output.recv().await {
        match message.as_ref() {
            GameMessage::Frame(message) => {
                time::timeout(limits.write_timeout, writer.send_encoded(message)).await??;
            }
            GameMessage::End(reason) => {
                if matches!(
                    time::timeout(
                        limits.write_timeout,
                        writer.send(&GameOut::End { reason: *reason }),
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    let _ = time::timeout(limits.write_timeout, writer.finish()).await;
                }
                break;
            }
            GameMessage::Start { .. } => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected JOL match start",
                ));
            }
        }
    }
    Ok(())
}
