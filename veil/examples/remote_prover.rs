//! The prover's side of `end_to_end`, which starts it. It makes proofs alone
//! and with two helpers, and reports how long each took on the clock.
//!
//!     remote_prover <k> <message bytes> <pairs of proofs>
//!
//! It reaches its helpers over its own input and output, which even a
//! WebAssembly build has. Results go to the error stream.

#[path = "../tests/common/mod.rs"]
mod common;

use std::{
    io::{self, Read, Write},
    sync::Arc,
    time::Instant,
};

use common::Setup;
use ff::PrimeField;
use group::GroupEncoding;
use midnight_proofs::utils::SerdeFormat;
use umbra_veil::{
    engine::{Answer, Helper},
    scheme::Help,
    share::{Basis, Share},
    G1,
};

/// Helper 0 or 1, behind this process's input and output.
struct Piped(u8);

impl Helper for Piped {
    fn commit(&self, basis: Basis, n: usize, share: &Share) -> io::Result<G1> {
        self.ask(basis, n, share)()
    }

    fn ask<'a>(&'a self, basis: Basis, n: usize, share: &Share) -> Answer<'a> {
        let mut msg = vec![self.0, u8::from(basis == Basis::Lagrange)];
        msg.extend_from_slice(&(n as u32).to_le_bytes());
        match share {
            Share::Seed(seed) => msg.extend_from_slice(seed),
            Share::Masked(v) => v
                .iter()
                .for_each(|x| msg.extend_from_slice(x.to_repr().as_ref())),
        }
        let sent = send(&msg);
        Box::new(move || {
            sent?;
            let mut point = <G1 as GroupEncoding>::Repr::default();
            io::stdin().read_exact(point.as_mut())?;
            Option::from(G1::from_bytes(&point)).ok_or_else(|| io::Error::other("no answer"))
        })
    }
}

fn send(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    out.flush()
}

fn main() {
    let args: Vec<usize> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("a number"))
        .collect();
    let (k, len, pairs) = (args[0] as u32, args[1], args[2]);
    let s = Setup::new(k, len);
    let mut srs = vec![];
    s.srs
        .write_custom(&mut srs, SerdeFormat::Processed)
        .expect("memory");
    send(&(srs.len() as u32).to_le_bytes()).expect("end_to_end is listening");
    send(&srs).expect("end_to_end is listening");
    io::stdin()
        .read_exact(&mut [0])
        .expect("the helpers are ready");

    let message = vec![7; len];
    for helped in [false, true].repeat(pairs) {
        let help = if helped {
            Help::Two(Arc::new(Piped(0)), Arc::new(Piped(1)))
        } else {
            Help::Nobody
        };
        let start = Instant::now();
        let (proof, r) = s.prove(&message, help).expect("an honest proof");
        let total = start.elapsed();
        assert!(s.stock_accepts(&message, &proof));
        assert_eq!(r.fallbacks, 0, "a helper failed");
        eprintln!(
            "{{\"k\":{k},\"helped\":{helped},\"total_s\":{:.3},\"own_work_s\":{:.3},\"waiting_s\":{:.3},\"handed_out\":{},\"upload_bytes\":{}}}",
            total.as_secs_f64(),
            (total - r.waiting).as_secs_f64(),
            r.waiting.as_secs_f64(),
            r.delegated,
            r.bytes_up,
        );
    }
}
