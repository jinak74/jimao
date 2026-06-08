use std::{io, net::SocketAddr, time::Duration};

use jimao_jol_protocol::{
    Content, CtrlIn, CtrlOut, GameIn, GameOut, RoomPhase, Settings, VERSION, checked_length,
    decode_payload, encode_payload,
};
use jimao_jol_transport::{
    Host, JolServer, ServerIdentity, ServerLimits, WEBTRANSPORT_PATH, WebHost,
};
use rustls::{RootCertStore, pki_types::PrivatePkcs8KeyDer};
use serde::{Serialize, de::DeserializeOwned};
use tokio::time::timeout;
use wtransport::{
    ClientConfig, Endpoint, RecvStream, SendStream,
    endpoint::{ConnectOptions, endpoint_side},
};

const ORIGIN: &str = "https://game.example";

#[tokio::test]
async fn webtransport_and_native_clients_share_one_room_and_game() -> io::Result<()> {
    timeout(Duration::from_secs(15), play()).await?
}

async fn play() -> io::Result<()> {
    let (native, invitation) = Host::bind_lan(loopback())?;
    let (web, browser) = browser_fixture()?;
    let address = web.local_addr()?;
    let server = JolServer::spawn_with_web(Some(native), web, ServerLimits::default());

    let native_client = invitation.client(loopback())?;
    let native_peer = native_client.connect_lan(&invitation).await?;
    let mut native_control = native_peer.open_stream().await?;
    native_control.send(&hello("Alice")).await?;
    assert!(matches!(
        native_control.receive().await?,
        Some(CtrlOut::Welcome { .. })
    ));

    let web_peer = browser
        .connect(options(address, WEBTRANSPORT_PATH, Some(ORIGIN)))
        .await
        .map_err(io::Error::other)?;
    let mut web_control = open(&web_peer).await?;
    web_control.send(&hello("Bob")).await?;
    let CtrlOut::Welcome { player: web_player } = web_control.read().await? else {
        panic!("expected the browser seat identity");
    };

    let content = Content {
        simulation: [1; 32],
        map: [2; 32],
        effective_map: [3; 32],
        terrain: [13; 32],
        rules: 4,
        team_ai: [5; 32],
        extensions: [6; 32],
    };
    native_control
        .send(&CtrlIn::Create {
            settings: Settings {
                map: "example.map".into(),
                slots: 2,
                tick_ms: 30,
                input_delay: 2,
                max_lead: 2,
                content,
                seed: 42,
            },
        })
        .await?;
    let room_id = match native_control.receive().await? {
        Some(CtrlOut::Room { room }) => room.id,
        unexpected => panic!("expected created room, got {unexpected:?}"),
    };
    web_control.send(&CtrlIn::List).await?;
    assert!(
        matches!(web_control.read().await?, CtrlOut::Rooms { rooms } if rooms.iter().any(|room| room.id == room_id))
    );
    web_control.send(&CtrlIn::Join { room: room_id }).await?;
    let CtrlOut::Room { room: joined } = web_control.read().await? else {
        panic!("expected joined room");
    };
    assert_eq!(joined.players.len(), 2);
    assert_eq!(
        native_control.receive().await?,
        Some(CtrlOut::Room {
            room: joined.clone()
        })
    );

    let other_peer = native_client.connect_lan(&invitation).await?;
    let mut other_room = other_peer.open_stream().await?;
    other_room.send(&hello("Charlie")).await?;
    assert!(matches!(
        other_room.receive::<CtrlOut>().await?,
        Some(CtrlOut::Welcome { .. })
    ));
    other_room
        .send(&CtrlIn::Create {
            settings: joined.settings.clone(),
        })
        .await?;
    assert!(matches!(
        other_room.receive::<CtrlOut>().await?,
        Some(CtrlOut::Room { room }) if room.id != room_id
    ));

    let text = String::from("Ready when you are");
    web_control
        .send(&CtrlIn::Chat { text: text.clone() })
        .await?;
    let chat = CtrlOut::Chat {
        player: web_player,
        text,
    };
    assert_eq!(web_control.read::<CtrlOut>().await?, chat);
    assert_eq!(native_control.receive().await?, Some(chat));
    other_room.send(&CtrlIn::List).await?;
    assert!(matches!(
        other_room.receive::<CtrlOut>().await?,
        Some(CtrlOut::Rooms { .. })
    ));

    let ready = CtrlIn::Ready {
        revision: joined.revision,
        content,
    };
    native_control.send(&ready).await?;
    web_control.send(&ready).await?;
    let current = loop {
        let Some(CtrlOut::Room { room }) = native_control.receive().await? else {
            panic!("expected room ready");
        };
        if room.players.iter().all(|player| player.ready) {
            break room;
        }
    };
    native_control
        .send(&CtrlIn::Start {
            revision: current.revision,
        })
        .await?;
    let preparation = loop {
        match native_control.receive::<CtrlOut>().await? {
            Some(message @ CtrlOut::PrepareStart { .. }) => break message,
            Some(CtrlOut::Room { .. }) => {}
            other => panic!("expected preparation, got {other:?}"),
        }
    };
    loop {
        match web_control.read::<CtrlOut>().await? {
            message @ CtrlOut::PrepareStart { .. } => {
                assert_eq!(message, preparation);
                break;
            }
            CtrlOut::Room { .. } => {}
            other => panic!("expected browser preparation, got {other:?}"),
        }
    }
    let CtrlOut::PrepareStart {
        room,
        revision,
        attempt,
        settings,
    } = preparation
    else {
        unreachable!();
    };
    assert_eq!(room, room_id);
    assert_eq!(settings, current.settings);
    let proof = CtrlIn::StartPrepared {
        room,
        revision,
        attempt,
        content: Some(content),
    };
    native_control.send(&proof).await?;
    web_control.send(&proof).await?;
    let CtrlOut::Room {
        room: browser_loading,
    } = web_control.read().await?
    else {
        panic!("expected browser loading");
    };
    assert_eq!(browser_loading.phase, RoomPhase::Loading);
    let mut native_game = native_peer.accept_stream().await?;
    let (send, recv) = web_peer.accept_bi().await.map_err(io::Error::other)?;
    let mut web_game = BrowserStream { send, recv };
    let native_start: Option<GameOut> = native_game.receive().await?;
    assert!(matches!(native_start, Some(GameOut::Start { .. })));
    assert_eq!(native_start, Some(web_game.read::<GameOut>().await?));
    native_game.send(&GameIn::Loaded { content }).await?;
    web_game.send(&GameIn::Loaded { content }).await?;
    let native_frame: Option<GameOut> = native_game.receive().await?;
    assert!(matches!(native_frame, Some(GameOut::Frame { ref frame }) if frame.tick == 1));
    assert_eq!(native_frame, Some(web_game.read::<GameOut>().await?));

    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn webtransport_rejects_incorrect_path_and_origins() -> io::Result<()> {
    let (web, browser) = browser_fixture()?;
    let address = web.local_addr()?;
    let server = JolServer::spawn_with_web(None, web, ServerLimits::default());
    for (path, origin) in [
        ("/jol/other", Some(ORIGIN)),
        ("/jol/transport?other", Some(ORIGIN)),
        (WEBTRANSPORT_PATH, None),
        (WEBTRANSPORT_PATH, Some("https://different.example")),
    ] {
        let result = timeout(
            Duration::from_secs(8),
            browser.connect(options(address, path, origin)),
        )
        .await?;
        assert!(result.is_err(), "accepted {path} from {origin:?}");
    }

    let allowed = options(address, WEBTRANSPORT_PATH, Some(ORIGIN));
    let connection = timeout(Duration::from_secs(8), browser.connect(allowed))
        .await?
        .map_err(io::Error::other)?;
    let mut control = open(&connection).await?;
    control.send(&hello("Browser")).await?;
    assert!(matches!(control.read().await?, CtrlOut::Welcome { .. }));
    server.shutdown().await;
    Ok(())
}

fn browser_fixture() -> io::Result<(WebHost, Endpoint<endpoint_side::Client>)> {
    let rcgen::CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])
            .map_err(io::Error::other)?;
    let identity = ServerIdentity::new(
        vec![cert.der().clone()],
        PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
    );
    let web = WebHost::bind(loopback(), identity, [ORIGIN.to_owned()])?;
    let mut roots = RootCertStore::empty();
    roots.add(cert.der().clone()).map_err(io::Error::other)?;
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![wtransport::proto::WEBTRANSPORT_ALPN.to_vec()];
    let config = ClientConfig::builder()
        .with_bind_address(loopback())
        .with_custom_tls(tls)
        .build();
    Ok((web, Endpoint::client(config)?))
}

fn loopback() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

fn options(address: SocketAddr, path: &str, origin: Option<&str>) -> ConnectOptions {
    let builder = ConnectOptions::builder(format!("https://{address}{path}"));
    match origin {
        Some(origin) => builder.add_header("origin", origin).build(),
        None => builder.build(),
    }
}

fn hello(name: &str) -> CtrlIn {
    CtrlIn::Hello {
        version: VERSION,
        name: name.to_owned(),
    }
}

struct BrowserStream {
    send: SendStream,
    recv: RecvStream,
}

impl BrowserStream {
    async fn send<T: Serialize>(&mut self, value: &T) -> io::Result<()> {
        let payload = encode_payload(value).map_err(io::Error::other)?;
        let length = u32::try_from(payload.len()).map_err(io::Error::other)?;
        self.send
            .write_all(&length.to_be_bytes())
            .await
            .map_err(io::Error::other)?;
        self.send
            .write_all(&payload)
            .await
            .map_err(io::Error::other)
    }

    async fn read<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let mut header = [0; 4];
        self.recv
            .read_exact(&mut header)
            .await
            .map_err(io::Error::other)?;
        let mut payload = vec![0; checked_length(header).map_err(io::Error::other)?];
        self.recv
            .read_exact(&mut payload)
            .await
            .map_err(io::Error::other)?;
        decode_payload(&payload).map_err(io::Error::other)
    }
}

async fn open(connection: &wtransport::Connection) -> io::Result<BrowserStream> {
    let opening = connection.open_bi().await.map_err(io::Error::other)?;
    let (send, recv) = opening.await.map_err(io::Error::other)?;
    Ok(BrowserStream { send, recv })
}
