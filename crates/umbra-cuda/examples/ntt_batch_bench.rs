//! Batched-throughput probe: how many negacyclic products per second
//! does the fused kernel sustain when the grid fills the GPU — one
//! block per product across all SMs — versus the single-threaded CPU
//! reference doing them one at a time?
//!
//! Correctness gate first: a batch of distinct random products is
//! computed on device and compared bit-for-bit against CpuNtt before
//! any timing is taken; a mismatch aborts with no numbers reported.
//!
//! Run on the GPU seat:
//!   cargo run --release --features cuda --example ntt_batch_bench

use std::time::Instant;

use umbra_core::{CpuNtt, NttBackend, Poly, RlweParams, Rng};
use umbra_cuda::{cuda_available, cuda_batch_us, cuda_poly_mul_batch};

fn random_poly(rng: &mut Rng, n: usize, q: u64) -> Poly {
    Poly::new((0..n).map(|_| rng.uniform_mod(q)).collect(), q)
}

fn main() {
    let gpu = cuda_available();
    println!("cuda_available = {gpu}");
    println!("| N | batch | GPU us/product | GPU products/s | CPU products/s | throughput x |");
    println!("|---:|---:|---:|---:|---:|---:|");

    for n in [1024usize, 4096] {
        let params = RlweParams::new(n);
        let mut rng = Rng::from_seed(42);
        let a = random_poly(&mut rng, n, params.q());
        let b = random_poly(&mut rng, n, params.q());

        // CPU single-thread throughput on this product.
        for _ in 0..5 {
            std::hint::black_box(CpuNtt.poly_mul(&params, &a, &b));
        }
        let cpu_reps = 100;
        let t = Instant::now();
        for _ in 0..cpu_reps {
            std::hint::black_box(CpuNtt.poly_mul(&params, &a, &b));
        }
        let cpu_per_s = cpu_reps as f64 / t.elapsed().as_secs_f64();

        if gpu {
            // Correctness gate: 8 distinct products, bit-for-bit.
            let pairs: Vec<(Poly, Poly)> = (0..8)
                .map(|_| {
                    (
                        random_poly(&mut rng, n, params.q()),
                        random_poly(&mut rng, n, params.q()),
                    )
                })
                .collect();
            let got = cuda_poly_mul_batch(&params, &pairs).expect("batched CUDA call failed");
            for (i, ((pa, pb), g)) in pairs.iter().zip(got.iter()).enumerate() {
                let want = CpuNtt.poly_mul(&params, pa, pb);
                assert_eq!(*g, want, "batch product {i} != CPU at N={n} — refusing to time");
            }
            println!("correctness gate: batch of 8 distinct products == CPU, bit-for-bit (N={n})");
        }

        for batch in [1usize, 8, 32, 82, 128, 512] {
            if !gpu {
                println!("| {n} | {batch} | (no device) | | {cpu_per_s:.0} | |");
                continue;
            }
            let reps = if batch >= 128 { 30 } else { 100 };
            let us = cuda_batch_us(&params, &a, &b, batch, reps).expect("batch timing failed");
            let per_s = 1_000_000.0 / us;
            println!(
                "| {n} | {batch} | {us:.1} | {per_s:.0} | {cpu_per_s:.0} | {:.2}x |",
                per_s / cpu_per_s
            );
        }
    }
}
