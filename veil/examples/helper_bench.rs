//! How fast this machine answers as a helper, and whether it answers right.
//!
//!     cargo run --release [--features cuda] --example helper_bench -- 13 15 17

use std::{sync::Arc, time::Instant};

use ff::Field;
use rand::rngs::OsRng;
use umbra_veil::{
    engine::{Cpu, Engine},
    share::Basis,
    Fq, Srs,
};

/// Median of 9 calls after one to warm up, in milliseconds.
fn median(engine: &dyn Engine, scalars: &[Fq]) -> f64 {
    let mut t: Vec<f64> = (0..10)
        .map(|_| {
            let start = Instant::now();
            engine.msm(Basis::Lagrange, scalars).unwrap();
            start.elapsed().as_secs_f64() * 1e3
        })
        .skip(1)
        .collect();
    t.sort_by(f64::total_cmp);
    t[4]
}

fn main() {
    let sizes: Vec<u32> = std::env::args()
        .skip(1)
        .map(|k| k.parse().expect("a size k"))
        .collect();
    for k in sizes {
        let srs = Arc::new(Srs::unsafe_setup(k, OsRng));
        let cpu = Cpu::new(srs.clone());
        let scalars: Vec<Fq> = (0..1 << k).map(|_| Fq::random(OsRng)).collect();
        println!(
            "{{\"k\":{k},\"engine\":\"cpu\",\"median_ms\":{:.3}}}",
            median(&cpu, &scalars)
        );
        #[cfg(feature = "cuda")]
        {
            let gpu = umbra_veil::cuda::Cuda::new(&srs).expect("a CUDA card");
            let edge = [
                vec![Fq::ZERO; 1 << k],
                vec![Fq::ONE; 1 << k],
                scalars[..5].to_vec(),
            ];
            for v in edge.iter().chain([&scalars]) {
                for basis in [Basis::Monomial, Basis::Lagrange] {
                    assert_eq!(gpu.msm(basis, v).unwrap(), cpu.msm(basis, v).unwrap());
                }
            }
            println!(
                "{{\"k\":{k},\"engine\":\"cuda\",\"median_ms\":{:.3},\"matches_cpu\":true}}",
                median(&gpu, &scalars)
            );
        }
    }
}
