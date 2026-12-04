//! Windows operator console: force a CUDA multiplication and compare exactly
//! with the CPU oracle. Never report a CPU fallback as a CUDA success.
use umbra_core::{CpuNtt, NttBackend, Poly, RlweParams, Rng};
use umbra_cuda::{cuda_available, cuda_poly_mul};

fn main() {
    if !cuda_available() {
        eprintln!("UMBRA_CUDA_PROBE_UNAVAILABLE: no usable CUDA runtime/device");
        std::process::exit(2);
    }
    let params = RlweParams::new(1024);
    let mut rng = Rng::from_seed(0x554d_4252_4150_5242);
    let a = Poly::new((0..params.n).map(|_| rng.uniform_mod(params.q)).collect(), params.q);
    let b = Poly::new((0..params.n).map(|_| rng.uniform_mod(params.q)).collect(), params.q);
    let reference = CpuNtt.poly_mul(&params, &a, &b);
    let device = cuda_poly_mul(&params, &a, &b).expect("forced CUDA multiplication failed");
    assert_eq!(device, reference, "CUDA probe mismatch");
    println!("UMBRA_CUDA_PROBE_OK: N=1024 forced CUDA == CPU reference bit-for-bit");
}
