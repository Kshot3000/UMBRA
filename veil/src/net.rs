//! A helper on another machine.
//!
//! Someone who records the traffic to *both* helpers holds both halves, so
//! the links need encryption that lasts. They use TLS 1.3 and accept only the
//! X25519MLKEM768 key exchange, which a future quantum computer cannot undo
//! from a recording. The client knows a helper by its certificate's SHA-256
//! fingerprint; there are no certificate authorities. The bytes inside are
//! those of [`wire`]. A browser connects through [`crate::web`] instead.

use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime},
};

use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{aws_lc_rs, verify_tls13_signature, CryptoProvider},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    ClientConfig, ClientConnection, DigitallySignedStruct, ServerConfig, ServerConnection,
    SignatureScheme, StreamOwned,
};
use sha2::{Digest, Sha256};

pub use crate::wire::srs_id;
use crate::{
    engine::{Answer, Engine, Helper},
    share::{Basis, Share},
    wire::{self, bad, TIMEOUT},
    G1,
};

/// Connections served at once; more are closed on arrival.
pub(crate) const MAX_CONNECTIONS: usize = 64;

pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: vec![aws_lc_rs::kx_group::X25519MLKEM768],
        ..aws_lc_rs::default_provider()
    })
}

/// A helper's TLS identity.
pub struct Identity {
    pub cert: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
}

impl Identity {
    /// Valid for 13 days from now: browsers accept a certificate by its
    /// fingerprint only if it lasts at most 14.
    pub fn generate() -> io::Result<Self> {
        let mut params =
            rcgen::CertificateParams::new(vec!["umbra-helper".into()]).map_err(io::Error::other)?;
        // An hour back, for clocks that are behind.
        params.not_before = (SystemTime::now() - Duration::from_secs(3600)).into();
        params.not_after = (SystemTime::now() + Duration::from_secs(13 * 86400)).into();
        let pair = rcgen::KeyPair::generate().map_err(io::Error::other)?;
        let cert = params.self_signed(&pair).map_err(io::Error::other)?;
        let key = PrivateKeyDer::try_from(pair.serialize_der()).map_err(bad)?;
        Ok(Identity {
            cert: cert.into(),
            key,
        })
    }

    pub(crate) fn server_config(&self) -> io::Result<ServerConfig> {
        ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(vec![self.cert.clone()], self.key.clone_key())
            .map_err(io::Error::other)
    }

    /// What a client needs to know to trust that it reached this helper.
    pub fn fingerprint(&self) -> [u8; 32] {
        Sha256::digest(&self.cert).into()
    }
}

/// Answers requests over the public points `srs` until the listener fails.
pub fn serve(
    listener: TcpListener,
    identity: &Identity,
    srs: [u8; 32],
    max_n: usize,
    engine: Arc<dyn Engine>,
) -> io::Result<()> {
    let config = Arc::new(identity.server_config()?);
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        // A failed accept is that client's problem.
        let Ok((tcp, _)) = listener.accept() else {
            continue;
        };
        if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (config, engine, open) = (config.clone(), engine.clone(), open.clone());
        std::thread::spawn(move || {
            let _ = answer(tcp, config, srs, max_n, &*engine);
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

fn answer(
    tcp: TcpStream,
    config: Arc<ServerConfig>,
    srs: [u8; 32],
    max_n: usize,
    engine: &dyn Engine,
) -> io::Result<()> {
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(TIMEOUT))?;
    tcp.set_write_timeout(Some(TIMEOUT))?;
    let tls = ServerConnection::new(config).map_err(io::Error::other)?;
    wire::serve(StreamOwned::new(tls, tcp), srs, max_n, engine)
}

impl wire::Line for StreamOwned<ServerConnection, TcpStream> {
    fn wait_at_most(&mut self, limit: Duration) -> io::Result<()> {
        self.sock.set_read_timeout(Some(limit))
    }
}

type Stream = StreamOwned<ClientConnection, TcpStream>;

/// A connection to a helper, for one proof at a time: it refuses a second
/// question until the first is answered.
pub struct Remote {
    stream: Mutex<Option<Stream>>,
}

impl Remote {
    pub fn connect(addr: SocketAddr, fingerprint: [u8; 32], srs: [u8; 32]) -> io::Result<Self> {
        let verifier = Arc::new(Pinned {
            fingerprint,
            provider: provider(),
        });
        let config = ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(io::Error::other)?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        let tcp = TcpStream::connect_timeout(&addr, TIMEOUT)?;
        tcp.set_nodelay(true)?;
        tcp.set_read_timeout(Some(TIMEOUT))?;
        tcp.set_write_timeout(Some(TIMEOUT))?;
        let name = ServerName::try_from("umbra-helper").expect("a valid name");
        let tls = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
        let mut s = StreamOwned::new(tls, tcp);
        s.write_all(&srs)?;
        s.flush()?;
        let mut ok = [0u8; 1];
        s.read_exact(&mut ok)?;
        if ok != [1] {
            return Err(bad("the helper has other public points"));
        }
        Ok(Remote {
            stream: Mutex::new(Some(s)),
        })
    }
}

fn send(s: &mut Stream, basis: Basis, n: usize, share: &Share) -> io::Result<()> {
    s.write_all(&wire::request(basis, n, share)?)?;
    s.flush()
}

fn receive(s: &mut Stream) -> io::Result<G1> {
    let mut reply = [0u8; wire::REPLY];
    s.read_exact(&mut reply)?;
    wire::answer(&reply)
}

impl Helper for Remote {
    fn commit(&self, basis: Basis, n: usize, share: &Share) -> io::Result<G1> {
        self.ask(basis, n, share)()
    }

    /// The first failure ends the connection, and so does dropping the answer
    /// unread: after either, replies could not be matched to requests.
    fn ask<'a>(&'a self, basis: Basis, n: usize, share: &Share) -> Answer<'a> {
        let sent = || {
            let mut slot = self
                .stream
                .try_lock()
                .map_err(|_| bad("the connection is busy"))?;
            let mut stream = slot.take().ok_or_else(|| bad("the connection is closed"))?;
            send(&mut stream, basis, n, share)?;
            Ok::<_, io::Error>((slot, stream))
        };
        let sent = sent();
        Box::new(move || {
            let (mut slot, mut stream) = sent?;
            let point = receive(&mut stream)?;
            *slot = Some(stream);
            Ok(point)
        })
    }
}

/// Accepts exactly one certificate.
#[derive(Debug)]
struct Pinned {
    fingerprint: [u8; 32],
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if <[u8; 32]>::from(Sha256::digest(cert)) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::CertificateError::ApplicationVerificationFailure.into())
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
