use std::{collections::BTreeSet, io, net::SocketAddr, sync::Arc};

use wtransport::{
    Endpoint, ServerConfig,
    endpoint::{IncomingSession, endpoint_side::Server},
};

use crate::{Peer, ServerIdentity, tls::transport_config};

pub const WEBTRANSPORT_PATH: &str = "/jol/transport";

pub struct WebHost {
    pub(crate) endpoint: Endpoint<Server>,
    pub(crate) origins: Arc<BTreeSet<String>>,
}

impl WebHost {
    pub fn bind(
        address: SocketAddr,
        identity: ServerIdentity,
        allowed_origins: impl IntoIterator<Item = String>,
    ) -> io::Result<Self> {
        let origins = allowed_origins.into_iter().collect::<BTreeSet<_>>();
        if origins.is_empty() || origins.iter().any(|origin| !valid_origin(origin)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "WebTransport requires explicit HTTPS or loopback browser origins",
            ));
        }
        let tls = identity.tls(wtransport::proto::WEBTRANSPORT_ALPN)?;
        let mut transport = transport_config();
        transport
            // HTTP/3 CONNECT와 필수 제어 스트림을 위한 자리는 따로 둔다.
            .max_concurrent_bidi_streams(quinn::VarInt::from_u32(2))
            .max_concurrent_uni_streams(quinn::VarInt::from_u32(3))
            .datagram_receive_buffer_size(Some(4096));
        let config = ServerConfig::builder()
            .with_bind_address(address)
            .with_custom_tls_and_transport(tls, transport)
            .build();
        Ok(Self {
            endpoint: Endpoint::server(config)?,
            origins: Arc::new(origins),
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.endpoint.local_addr()
    }

    pub(crate) fn close(&self) {
        self.endpoint
            .close(wtransport::VarInt::from_u32(crate::CLOSED), b"host closed");
    }
}

pub(crate) async fn accept(
    incoming: IncomingSession,
    origins: &BTreeSet<String>,
) -> io::Result<Option<Peer>> {
    let request = incoming.await.map_err(io::Error::other)?;
    if request.path() != WEBTRANSPORT_PATH {
        request.not_found().await;
        return Ok(None);
    }
    if !request
        .origin()
        .is_some_and(|origin| origins.contains(origin))
    {
        request.forbidden().await;
        return Ok(None);
    }
    Ok(Some(Peer::web(
        request.accept().await.map_err(io::Error::other)?,
    )))
}

fn valid_origin(origin: &str) -> bool {
    if let Some(authority) = origin.strip_prefix("https://") {
        return !authority.is_empty()
            && authority.len() <= 255
            && authority.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':' | b'[' | b']')
            });
    }
    let Some(authority) = origin.strip_prefix("http://") else {
        return false;
    };
    matches!(authority, "localhost" | "127.0.0.1" | "[::1]")
        || authority.rsplit_once(':').is_some_and(|(host, port)| {
            matches!(host, "localhost" | "127.0.0.1" | "[::1]")
                && !port.is_empty()
                && port.bytes().all(|byte| byte.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|port| port != 0)
        })
}
