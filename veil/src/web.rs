//! The helper's door for provers in a browser.
//!
//! A web page cannot open the connections of [`crate::net`], and a helper at
//! home has no domain name to get a web certificate for. WebTransport allows a
//! page to name the certificate it expects by its SHA-256 fingerprint, which
//! is how the native client does it too. The link is TLS 1.3 with the same
//! single key exchange, X25519MLKEM768, so a browser without it cannot
//! connect. Inside are the bytes of [`wire`], on one stream.

use std::{
    future::Future,
    io::{self, Read, Write},
    net::UdpSocket,
    sync::Arc,
};

use tokio::{
    runtime::{Builder, Handle},
    sync::Semaphore,
    time::timeout,
};
use wtransport::{
    endpoint::IncomingSession, Endpoint, RecvStream, SendStream, ServerConfig, VarInt,
};

use crate::{
    engine::Engine,
    net::{Identity, MAX_CONNECTIONS, TIMEOUT},
    wire::{self, bad},
};

/// Answers browsers over the public points `srs` for as long as the process
/// lives.
pub fn serve(
    socket: UdpSocket,
    identity: &Identity,
    srs: [u8; 32],
    max_n: usize,
    engine: Arc<dyn Engine>,
) -> io::Result<()> {
    let mut tls = identity.server_config()?;
    tls.alpn_protocols = vec![b"h3".to_vec()];
    let config = ServerConfig::builder()
        .with_bind_socket(socket)
        .with_custom_tls(tls)
        .max_idle_timeout(Some(TIMEOUT))
        .map_err(io::Error::other)?
        .build();
    let runtime = Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(async {
        let endpoint = Endpoint::server(config)?;
        let free = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        loop {
            let incoming = endpoint.accept().await;
            let Ok(place) = free.clone().try_acquire_owned() else {
                incoming.refuse();
                continue;
            };
            let engine = engine.clone();
            tokio::spawn(async move {
                let _ = answer(incoming, srs, max_n, engine).await;
                drop(place);
            });
        }
    })
}

async fn answer(
    incoming: IncomingSession,
    srs: [u8; 32],
    max_n: usize,
    engine: Arc<dyn Engine>,
) -> io::Result<()> {
    let greeting = async {
        let asked = incoming.await.map_err(io::Error::other)?;
        let link = asked.accept().await.map_err(io::Error::other)?;
        let (send, recv) = link.accept_bi().await.map_err(io::Error::other)?;
        Ok::<_, io::Error>((link, send, recv))
    };
    let (link, send, recv) = timeout(TIMEOUT, greeting).await??;
    let runtime = Handle::current();
    let stream = Blocking {
        send,
        recv,
        runtime,
    };
    let served =
        tokio::task::spawn_blocking(move || wire::serve(stream, srs, max_n, &*engine)).await;
    link.close(VarInt::from_u32(0), b"");
    served.map_err(io::Error::other)?
}

/// A stream used from a thread that may wait.
struct Blocking {
    send: SendStream,
    recv: RecvStream,
    runtime: Handle,
}

fn wait<T, E: std::error::Error + Send + Sync + 'static>(
    runtime: &Handle,
    what: impl Future<Output = Result<T, E>>,
) -> io::Result<T> {
    runtime
        .block_on(async { timeout(TIMEOUT, what).await })?
        .map_err(io::Error::other)
}

impl Read for Blocking {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        Ok(wait(&self.runtime, self.recv.read(buf))?.unwrap_or(0))
    }
}

impl Write for Blocking {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match wait(&self.runtime, self.send.write(buf))? {
            0 if !buf.is_empty() => Err(bad("stream")),
            n => Ok(n),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
