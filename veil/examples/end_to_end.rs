//! A whole proof on the clock, with two helper processes behind a link as
//! slow as a home connection.
//!
//!     end_to_end <umbra-helper> <upload Mbit/s> <round trip ms> <prover command...>
//!
//! The prover is `remote_prover`, native or WebAssembly. Each helper gets the
//! graphics card with its own number. Both links share one upload limit, as
//! two connections from one home do. Downloads are only delayed: an answer is
//! 49 bytes. The TLS runs in this process and not in the prover's.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

use ff::PrimeField;
use group::GroupEncoding;
use midnight_proofs::utils::SerdeFormat;
use umbra_veil::{
    engine::Helper,
    net::{srs_id, Remote},
    share::{Basis, Share},
    Fq, Srs,
};

/// When the shared upload will have sent everything given to it so far.
type Uplink = Arc<Mutex<Instant>>;

/// Passes bytes on when a link of this speed and delay would have delivered
/// them.
fn carry(mut from: TcpStream, mut to: TcpStream, limit: Option<(Uplink, f64)>, delay: Duration) {
    let (tx, rx) = mpsc::channel::<(Instant, Vec<u8>)>();
    std::thread::spawn(move || {
        for (due, bytes) in rx {
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            if to.write_all(&bytes).is_err() {
                return;
            }
        }
        let _ = to.shutdown(Shutdown::Write);
    });
    std::thread::spawn(move || {
        let mut buf = vec![0; 16 * 1024];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            let mut sent = Instant::now();
            if let Some((uplink, bytes_per_s)) = &limit {
                let mut busy = uplink.lock().unwrap();
                sent = sent.max(*busy) + Duration::from_secs_f64(n as f64 / bytes_per_s);
                *busy = sent;
            }
            if tx.send((sent + delay, buf[..n].to_vec())).is_err() {
                return;
            }
        }
    });
}

/// An address that reaches `helper` over the slow link.
fn slow_link(
    helper: SocketAddr,
    uplink: Uplink,
    mbit: f64,
    rtt: Duration,
) -> io::Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    std::thread::spawn(move || -> io::Result<()> {
        let (near, _) = listener.accept()?;
        let far = TcpStream::connect(helper)?;
        near.set_nodelay(true)?;
        far.set_nodelay(true)?;
        let limit = Some((uplink, mbit * 1e6 / 8.0));
        carry(near.try_clone()?, far.try_clone()?, limit, rtt / 2);
        carry(far, near, None, rtt / 2);
        Ok(())
    });
    Ok(addr)
}

struct Stop(Child);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts a helper on one card and returns its address and fingerprint.
fn start(program: &str, card: usize, srs: &str) -> io::Result<(Stop, SocketAddr, [u8; 32])> {
    let mut child = Command::new(program)
        .args(["127.0.0.1:0", srs])
        .env("CUDA_VISIBLE_DEVICES", card.to_string())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    let stop = Stop(child);
    let mut word = |i: usize| -> io::Result<String> {
        let line = lines
            .next()
            .ok_or_else(|| io::Error::other("the helper stopped"))??;
        eprintln!("helper {}: {line}", card + 1);
        Ok(line.split(' ').nth(i).unwrap_or_default().to_string())
    };
    let addr = word(2)?.parse().map_err(io::Error::other)?;
    let hex = word(1)?;
    let mut print = [0; 32];
    for (i, b) in print.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).map_err(io::Error::other)?;
    }
    Ok((stop, addr, print))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [helper, mbit, rtt, program, rest @ ..] = &args[..] else {
        return Err("usage: end_to_end <umbra-helper> <Mbit/s> <ms> <prover command...>".into());
    };
    let (mbit, rtt) = (mbit.parse()?, Duration::from_millis(rtt.parse()?));
    let mut prover = Command::new(program)
        .args(rest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut from = BufReader::new(prover.stdout.take().expect("piped"));
    let mut to = prover.stdin.take().expect("piped");

    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let mut bytes = vec![0; u32::from_le_bytes(len) as usize];
    from.read_exact(&mut bytes)?;
    let srs = Srs::read_custom(&mut &bytes[..], SerdeFormat::Processed)?;
    let path = std::env::temp_dir().join(format!("umbra-veil-{}.srs", std::process::id()));
    std::fs::write(&path, &bytes)?;

    let uplink = Arc::new(Mutex::new(Instant::now()));
    let mut running = vec![];
    let mut links = vec![];
    for card in 0..2 {
        let (stop, addr, print) = start(helper, card, path.to_str().expect("a plain path"))?;
        running.push(stop);
        let addr = slow_link(addr, uplink.clone(), mbit, rtt)?;
        let remote = Remote::connect(addr, print, srs_id(&srs))?;
        let (ask, asked) = mpsc::channel::<(Basis, usize, Share)>();
        let (answer, answers) = mpsc::channel();
        std::thread::spawn(move || {
            for (basis, n, share) in asked {
                let _ = answer.send(remote.commit(basis, n, &share));
            }
        });
        links.push((ask, answers));
    }
    std::fs::remove_file(&path)?;
    eprintln!("upload {mbit} Mbit/s shared by both helpers, round trip {rtt:?}");
    to.write_all(&[1])?;

    // A step is a request to helper 1, one to helper 2, and their answers in
    // that order.
    let mut head = [0; 6];
    while from.read_exact(&mut head).is_ok() {
        let helper = usize::from(head[0]);
        let basis = [Basis::Monomial, Basis::Lagrange][usize::from(head[1])];
        let n = u32::from_le_bytes(head[2..].try_into()?) as usize;
        let share = if helper == 0 {
            let mut seed = [0; 32];
            from.read_exact(&mut seed)?;
            Share::Seed(seed)
        } else {
            let mut bytes = vec![0; 32 * n];
            from.read_exact(&mut bytes)?;
            Share::Masked(
                bytes
                    .chunks_exact(32)
                    .map(|c| Fq::from_repr(c.try_into().expect("32 bytes")).expect("a scalar"))
                    .collect(),
            )
        };
        links[helper].0.send((basis, n, share))?;
        if helper == 1 {
            for (_, answers) in &links {
                to.write_all(answers.recv()??.to_bytes().as_ref())?;
            }
            to.flush()?;
        }
    }
    if !prover.wait()?.success() {
        return Err("the prover failed".into());
    }
    Ok(())
}
