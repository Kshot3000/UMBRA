//! U3 paired benchmark: fused CUDA negacyclic product vs the CPU
//! reference, same machine, same inputs. Correctness (bit-for-bit
//! equality) is verified before any timing is taken; a mismatch aborts
//! the run with no numbers reported.
//!
//! Run on the GPU seat:
//!   cargo run --release --features cuda --example ntt_bench
//! Without a device it prints the CPU column only and says so.

use std::time::Instant;

use umbra_core::{CpuNtt, NttBackend, Poly, RlweParams, Rng};
use umbra_cuda::{cuda_available, cuda_kernel_only_us, cuda_poly_mul, CudaBackend};

fn random_poly(rng: &mut Rng, n: usize, q: u64) -> Poly {
    Poly::new((0..n).map(|_| rng.uniform_mod(q)).collect(), q)
}

fn median_us(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    samples[samples.len() / 2]
}

fn main() {
    let gpu = cuda_available();
    println!("cuda_available = {gpu} (backend name: {})", CudaBackend::default().name());
    println!("| N | CPU mul median (us) | GPU per-call median (us) | per-call speedup | GPU kernel-only (us) | kernel-only speedup |");
    println!("|---:|---:|---:|---:|---:|---:|");

    for n in [1024usize, 2048, 4096] {
        let params = RlweParams::new(n);
        let mut rng = Rng::from_seed(42);
        let a = random_poly(&mut rng, n, params.q());
        let b = random_poly(&mut rng, n, params.q());

        // Correctness gate first — no timing counts until this passes.
        let cpu_ref = CpuNtt.poly_mul(&params, &a, &b);
        if gpu {
            let gpu_res = cuda_poly_mul(&params, &a, &b).expect("forced CUDA call failed");
            assert_eq!(gpu_res, cpu_ref, "GPU != CPU at N={n} — refusing to time");
        }

        let reps = 200;
        // Warmup.
        for _ in 0..10 {
            std::hint::black_box(CpuNtt.poly_mul(&params, &a, &b));
        }
        let mut cpu_samples = Vec::with_capacity(reps);
        for _ in 0..reps {
            let t = Instant::now();
            std::hint::black_box(CpuNtt.poly_mul(&params, &a, &b));
            cpu_samples.push(t.elapsed().as_secs_f64() * 1e6);
        }
        let cpu_med = median_us(cpu_samples);

        if gpu {
            for _ in 0..10 {
                std::hint::black_box(cuda_poly_mul(&params, &a, &b).unwrap());
            }
            let mut gpu_samples = Vec::with_capacity(reps);
            for _ in 0..reps {
                let t = Instant::now();
                std::hint::black_box(cuda_poly_mul(&params, &a, &b).unwrap());
                gpu_samples.push(t.elapsed().as_secs_f64() * 1e6);
            }
            let gpu_med = median_us(gpu_samples);
            let kernel_us = cuda_kernel_only_us(&params, &a, &b, 200).expect("kernel-only timing failed");
            println!(
                "| {n} | {cpu_med:.1} | {gpu_med:.1} | {:.2}x | {kernel_us:.1} | {:.2}x |",
                cpu_med / gpu_med,
                cpu_med / kernel_us
            );
        } else {
            println!("| {n} | {cpu_med:.1} | (no device) | - | - | - |");
        }
    }
    println!(
        "Note: GPU figures are end-to-end per call — host->device copy of both inputs, \
         kernel, device->host copy of the result, fresh device allocations per call. \
         Nothing stays resident between calls (v1)."
    );
}
