use std::{io, net::SocketAddr, sync::Arc, time::Duration};

use jimao_jol_protocol::{ALPN, MAX_MESSAGE_BYTES};
use quinn::{
    ClientConfig, Connection, Endpoint, ServerConfig, TransportConfig, VarInt,
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};

use crate::{CLOSED, Stream};

const LAN_NAME: &str = "jol.lan";

pub struct ServerIdentity {
    certificates: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
}

impl ServerIdentity {
    pub fn new(certificates: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Self {
        Self { certificates, key }
    }

    pub(crate) fn tls(self, alpn: &[u8]) -> io::Result<rustls::ServerConfig> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut crypto = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(self.certificates, self.key)
            .map_err(io::Error::other)?;
        crypto.alpn_protocols = vec![alpn.to_vec()];
        crypto.max_early_data_size = 0;
        Ok(crypto)
    }

    fn local() -> io::Result<(Self, CertificateDer<'static>)> {
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec![LAN_NAME.to_owned()])
                .map_err(io::Error::other)?;
        let certificate = cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into();
        Ok((Self::new(vec![certificate.clone()], key), certificate))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanInvitation {
    pub address: SocketAddr,
    pub certificate: CertificateDer<'static>,
}

impl LanInvitation {
    pub fn client(&self, bind: SocketAddr) -> io::Result<Client> {
        Client::bind(bind, certificate_root(self.certificate.clone())?)
    }
}

fn certificate_root(certificate: CertificateDer<'static>) -> io::Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    roots.add(certificate).map_err(io::Error::other)?;
    Ok(roots)
}

#[derive(Clone)]
pub struct Host {
    pub(crate) endpoint: Endpoint,
}

impl Host {
    pub fn bind(address: SocketAddr, identity: ServerIdentity) -> io::Result<Self> {
        let crypto = identity.tls(ALPN)?;
        let crypto = QuicServerConfig::try_from(crypto).map_err(io::Error::other)?;
        let mut config = ServerConfig::with_crypto(Arc::new(crypto));
        config.transport_config(Arc::new(transport_config()));
        Ok(Self {
            endpoint: Endpoint::server(config, address)?,
        })
    }

    pub fn bind_lan(address: SocketAddr) -> io::Result<(Self, LanInvitation)> {
        let (identity, certificate) = ServerIdentity::local()?;
        let host = Self::bind(address, identity)?;
        let address = host.local_addr()?;
        Ok((
            host,
            LanInvitation {
                address,
                certificate,
            },
        ))
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.endpoint.local_addr()
    }

    pub async fn accept(&self) -> io::Result<Option<Peer>> {
        let Some(incoming) = self.endpoint.accept().await else {
            return Ok(None);
        };
        Peer::accept(incoming).await.map(Some)
    }

    pub fn close(&self) {
        self.endpoint
            .close(VarInt::from_u32(CLOSED), b"host closed");
    }
}

#[derive(Clone)]
pub struct Client {
    endpoint: Endpoint,
}

impl Client {
    pub fn bind(address: SocketAddr, roots: RootCertStore) -> io::Result<Self> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut crypto = rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        crypto.alpn_protocols = vec![ALPN.to_vec()];
        crypto.enable_early_data = false;
        let crypto = QuicClientConfig::try_from(crypto).map_err(io::Error::other)?;
        let mut config = ClientConfig::new(Arc::new(crypto));
        config.transport_config(Arc::new(transport_config()));
        let mut endpoint = Endpoint::client(address)?;
        endpoint.set_default_client_config(config);
        Ok(Self { endpoint })
    }

    pub async fn connect(&self, address: SocketAddr, server_name: &str) -> io::Result<Peer> {
        let connection = self
            .endpoint
            .connect(address, server_name)
            .map_err(io::Error::other)?
            .await
            .map_err(io::Error::other)?;
        Ok(Peer::native(connection))
    }

    pub async fn connect_lan(&self, invitation: &LanInvitation) -> io::Result<Peer> {
        self.connect(invitation.address, LAN_NAME).await
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.endpoint.local_addr()
    }
}

#[derive(Clone)]
pub struct Peer {
    connection: PeerConnection,
}

#[derive(Clone)]
enum PeerConnection {
    Native(Connection),
    Web(wtransport::Connection),
}

impl Peer {
    fn native(connection: Connection) -> Self {
        Self {
            connection: PeerConnection::Native(connection),
        }
    }

    pub(crate) fn web(connection: wtransport::Connection) -> Self {
        Self {
            connection: PeerConnection::Web(connection),
        }
    }

    pub(crate) async fn accept(incoming: quinn::Incoming) -> io::Result<Self> {
        let connection = incoming.await.map_err(io::Error::other)?;
        Ok(Self::native(connection))
    }

    pub fn remote_addr(&self) -> SocketAddr {
        self.quic().remote_address()
    }

    pub async fn open_stream(&self) -> io::Result<Stream> {
        match &self.connection {
            PeerConnection::Native(connection) => {
                let (send, recv) = connection.open_bi().await.map_err(io::Error::other)?;
                Ok(Stream::new(send, recv))
            }
            PeerConnection::Web(connection) => {
                let opening = connection.open_bi().await.map_err(io::Error::other)?;
                let (send, recv) = opening.await.map_err(io::Error::other)?;
                Ok(Stream::web(send, recv))
            }
        }
    }

    pub async fn accept_stream(&self) -> io::Result<Stream> {
        match &self.connection {
            PeerConnection::Native(connection) => {
                let (send, recv) = connection.accept_bi().await.map_err(io::Error::other)?;
                Ok(Stream::new(send, recv))
            }
            PeerConnection::Web(connection) => {
                let (send, recv) = connection.accept_bi().await.map_err(io::Error::other)?;
                Ok(Stream::web(send, recv))
            }
        }
    }

    pub async fn closed(&self) {
        match &self.connection {
            PeerConnection::Native(connection) => {
                connection.closed().await;
            }
            PeerConnection::Web(connection) => {
                connection.closed().await;
            }
        }
    }

    pub fn close(&self) {
        match &self.connection {
            PeerConnection::Native(connection) => {
                connection.close(VarInt::from_u32(CLOSED), b"JOL session ended")
            }
            PeerConnection::Web(connection) => {
                connection.close(wtransport::VarInt::from_u32(CLOSED), b"JOL session ended")
            }
        }
    }

    fn quic(&self) -> &Connection {
        match &self.connection {
            PeerConnection::Native(connection) => connection,
            PeerConnection::Web(connection) => connection.quic_connection(),
        }
    }
}

pub(crate) fn transport_config() -> TransportConfig {
    let frame_window = u32::try_from(MAX_MESSAGE_BYTES + 4).expect("JOL message limit");
    let connection_window = 2 * frame_window;
    let mut config = TransportConfig::default();
    config
        .max_concurrent_bidi_streams(VarInt::from_u32(1))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .stream_receive_window(VarInt::from_u32(frame_window))
        .receive_window(VarInt::from_u32(connection_window))
        .send_window(u64::from(connection_window))
        .max_idle_timeout(Some(
            Duration::from_secs(30)
                .try_into()
                .expect("JOL idle timeout"),
        ))
        .keep_alive_interval(Some(Duration::from_secs(10)))
        .datagram_receive_buffer_size(None)
        .datagram_send_buffer_size(0);
    config
}
