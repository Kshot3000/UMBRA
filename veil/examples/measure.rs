//! What help saves, measured on this machine.
//!
//!     cargo run --release --example measure -- <k> <message bytes>
//!
//! Helpers run in this process, one after the other where there are no
//! threads, and the time spent in them is taken out. What is left is the time
//! the prover's own device works; a real helper adds its answer time and the
//! upload. Also runs under WASI, which is how a browser wallet would prove.

#[path = "../tests/common/mod.rs"]
mod common;

use std::{sync::Arc, time::Instant};

use common::Setup;
use umbra_veil::{
    engine::{Cpu, InProcess},
    scheme::Help,
};

fn main() {
    let args: Vec<usize> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("a number"))
        .collect();
    let (k, len) = (args[0] as u32, args[1]);
    let s = Setup::new(k, len);
    let message = vec![7; len];
    let helper = || Arc::new(InProcess(Cpu::new(s.srs.clone())));
    for helped in [false, true, false, true, false, true] {
        let help = if helped {
            Help::Two(helper(), helper())
        } else {
            Help::Nobody
        };
        let start = Instant::now();
        let (proof, r) = s.prove(&message, help).expect("an honest proof");
        let total = start.elapsed();
        assert!(s.stock_accepts(&message, &proof));
        println!(
            "{{\"k\":{k},\"helped\":{helped},\"own_work_s\":{:.3},\"commitments\":{},\"handed_out\":{},\"upload_bytes\":{}}}",
            (total - r.waiting).as_secs_f64(),
            r.commitments,
            r.delegated,
            r.bytes_up,
        );
    }
}
