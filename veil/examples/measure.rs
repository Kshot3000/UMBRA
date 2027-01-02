//! What help saves, measured on this machine.
//!
//!     cargo run --release --example measure -- <k> <message bytes>
//!     (cd wallet && cargo run --release --example measure -- spend)
//!
//! Helpers run in this process, one after the other, and the time spent in
//! them is taken out. What is left is the time the prover's own device works;
//! a real helper adds its answer time and the upload. Also runs under WASI,
//! which is how a browser wallet would prove.

#[path = "../tests/common/mod.rs"]
mod common;

use std::{sync::Arc, time::Instant};

use rand::rngs::OsRng;
use umbra_veil::{
    engine::{Cpu, InProcess},
    scheme::Help,
    Srs,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let points = |k| Arc::new(Srs::unsafe_setup(k, OsRng));
    let (srs, k, job) = match &args[..] {
        #[cfg(feature = "wallet")]
        [spend] if spend == "spend" => {
            let srs = points(common::wallet::K);
            (
                srs.clone(),
                common::wallet::K,
                common::wallet::spend_job(srs),
            )
        }
        [k, len] => {
            let k = k.parse().expect("a number");
            let srs = points(k);
            let len = len.parse().expect("a number");
            (srs.clone(), k, common::hash_job(srs, len))
        }
        _ => panic!("usage: measure <k> <message bytes>, or spend"),
    };
    let helper = || Arc::new(InProcess(Cpu::new(srs.clone())));
    for helped in [false, true, false, true, false, true] {
        let help = if helped {
            Help::Two(helper(), helper())
        } else {
            Help::Nobody
        };
        let start = Instant::now();
        let (accepted, r) = job(help).expect("an honest proof");
        let total = start.elapsed();
        assert!(accepted);
        println!(
            "{{\"k\":{k},\"helped\":{helped},\"own_work_s\":{:.3},\"commitments\":{},\"handed_out\":{},\"upload_bytes\":{}}}",
            (total - r.waiting).as_secs_f64(),
            r.commitments,
            r.delegated,
            r.bytes_up,
        );
    }
}
