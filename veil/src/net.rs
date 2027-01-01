//! A helper on another machine.
//!
//! Someone who records the traffic to *both* helpers holds both halves, so
//! the links need encryption that lasts. They use TLS 1.3 and accept only the
//! X25519MLKEM768 key exchange, which a future quantum computer cannot undo
//! from a recording. The client knows a helper by its certificate's SHA-256
//! fingerprint; there are no certificate authorities.
//!
//! A request is `basis (1) | kind (1) | n (4, LE) | 32 or 32·n bytes`, and a
//! reply is `status (1) | compressed point (48)`. The connection starts with
//! the 32-byte id of the public points the client wants to use.

use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use ff::PrimeField;
use group::GroupEncoding;
use midnight_proofs::poly::commitment::Params;
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{aws_lc_rs, verify_tls13_signature, CryptoProvider},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    ClientConfig, ClientConnection, DigitallySignedStruct, ServerConfig, ServerConnection,
    SignatureScheme, StreamOwned,
};
use sha2::{Digest, Sha256};

use crate::{
    engine::{Answer, Engine, Helper},
    share::{Basis, Share},
    Fq, Srs, G1,
};

/// No answer for this long means the helper is gone.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Connections served at once; more are closed on arrival.
const MAX_CONNECTIONS: usize = 64;

/// The public points, named by their size and their secret's image in G2,
/// which together determine all of them.
pub fn srs_id(srs: &Srs) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"umbra-veil srs v1");
    h.update(srs.max_k().to_le_bytes());
    h.update(srs.s_g2().to_bytes().as_ref());
    h.finalize().into()
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: vec![aws_lc_rs::kx_group::X25519MLKEM768],
        ..aws_lc_rs::default_provider()
    })
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// A helper's TLS identity.
pub struct Identity {
    pub cert: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
}

impl Identity {
    pub fn generate() -> io::Result<Self> {
        let made = rcgen::generate_simple_self_signed(vec!["umbra-helper".into()])
            .map_err(io::Error::other)?;
        let key = PrivateKeyDer::try_from(made.key_pair.serialize_der()).map_err(bad)?;
        Ok(Identity {
            cert: made.cert.into(),
            key,
        })
    }

    /// What a client needs to know to trust that it reached this helper.
    pub fn fingerprint(&self) -> [u8; 32] {
        Sha256::digest(&self.cert).into()
    }
}

/// Answers requests over the public points `srs` until the listener fails.
pub fn serve(
    listener: TcpListener,
    identity: Identity,
    srs: [u8; 32],
    max_n: usize,
    engine: Arc<dyn Engine>,
) -> io::Result<()> {
    let config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(vec![identity.cert], identity.key)
        .map_err(io::Error::other)?;
    let config = Arc::new(config);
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
    let mut s = StreamOwned::new(tls, tcp);
    let mut wanted = [0u8; 32];
    s.read_exact(&mut wanted)?;
    s.write_all(&[u8::from(wanted == srs)])?;
    s.flush()?;
    if wanted != srs {
        return Ok(());
    }
    loop {
        let mut head = [0u8; 6];
        s.read_exact(&mut head)?;
        let basis = match head[0] {
            0 => Basis::Monomial,
            1 => Basis::Lagrange,
            _ => return Err(bad("basis")),
        };
        let n = u32::from_le_bytes(head[2..].try_into().expect("4 bytes")) as usize;
        if n == 0 || n > max_n {
            return Err(bad("length"));
        }
        let share = match head[1] {
            0 => {
                let mut seed = [0u8; 32];
                s.read_exact(&mut seed)?;
                Share::Seed(seed)
            }
            1 => {
                let mut bytes = vec![0u8; 32 * n];
                s.read_exact(&mut bytes)?;
                let parse = |c: &[u8]| {
                    Option::from(Fq::from_repr(c.try_into().expect("32 bytes")))
                        .ok_or_else(|| bad("scalar"))
                };
                Share::Masked(
                    bytes
                        .chunks_exact(32)
                        .map(parse)
                        .collect::<io::Result<_>>()?,
                )
            }
            _ => return Err(bad("share kind")),
        };
        match engine.msm(basis, &share.expand(n)) {
            Ok(point) => {
                let mut reply = [0u8; 49];
                reply[0] = 1;
                reply[1..].copy_from_slice(point.to_bytes().as_ref());
                s.write_all(&reply)?;
            }
            Err(_) => s.write_all(&[0u8; 49])?,
        }
        s.flush()?;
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
    let mut msg = Vec::with_capacity(6 + share.wire_len());
    msg.push(u8::from(basis == Basis::Lagrange));
    msg.push(u8::from(matches!(share, Share::Masked(_))));
    msg.extend_from_slice(&u32::try_from(n).map_err(io::Error::other)?.to_le_bytes());
    match share {
        Share::Seed(seed) => msg.extend_from_slice(seed),
        Share::Masked(v) => v
            .iter()
            .for_each(|x| msg.extend_from_slice(x.to_repr().as_ref())),
    }
    s.write_all(&msg)?;
    s.flush()
}

fn receive(s: &mut Stream) -> io::Result<G1> {
    let mut reply = [0u8; 49];
    s.read_exact(&mut reply)?;
    if reply[0] != 1 {
        return Err(bad("the helper could not compute"));
    }
    let mut point = <G1 as GroupEncoding>::Repr::default();
    point.as_mut().copy_from_slice(&reply[1..]);
    // Checks the curve and the subgroup.
    Option::from(G1::from_bytes(&point)).ok_or_else(|| bad("not a point"))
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
