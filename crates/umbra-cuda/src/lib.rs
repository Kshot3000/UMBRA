//! UMBRA CUDA backend — **stub layer, Phase 1**.
//!
//! There is no CUDA code in this crate yet: no kernels, no FFI, no nvcc
//! build step. This build machine has no GPU, and no GPU speedup is
//! claimed anywhere in this repository.
//!
//! What this crate *does* provide is the seam Phase 2 will fill:
//! * [`CudaBackend`] — a type that implements the same `NttBackend` trait
//!   as the CPU reference but currently reports itself unavailable and
//!   delegates to the CPU implementation, so call sites written today
//!   keep working (and keep being honest) when real kernels land.
//! * [`select_backend`] — the single place that decides CPU vs CUDA.
//!   Phase 2 rule: CUDA is selected only if a device probe succeeds at
//!   runtime, never because a flag was set.
//!
//! Phase 2 work (Hermes' hardware lane — see docs/HERMES_BRIEF.md) is to
//! replace the delegation in `CudaBackend::poly_mul` with a fused NTT
//! kernel and to benchmark it against the CPU baseline measured on the
//! same machine.

use umbra_core::{CpuNtt, LatticeParams, NttBackend, Poly};

/// Whether a usable CUDA device was found. Phase 1: always `false` —
/// there is no probe code yet, and pretending otherwise would be a lie
/// baked into the API.
pub fn cuda_available() -> bool {
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    CpuReference,
    /// Reserved for Phase 2. Never returned by `select_backend` in Phase 1.
    Cuda,
}

pub fn select_backend() -> BackendKind {
    if cuda_available() {
        BackendKind::Cuda
    } else {
        BackendKind::CpuReference
    }
}

/// Placeholder CUDA backend. Delegates everything to the CPU reference.
#[derive(Debug, Default)]
pub struct CudaBackend {
    fallback: CpuNtt,
}

impl NttBackend for CudaBackend {
    fn name(&self) -> &'static str {
        // Deliberately explicit: anything logging this name can see that
        // no GPU was involved.
        "cuda-stub-delegates-to-cpu"
    }

    fn poly_mul(&self, params: &dyn LatticeParams, a: &Poly, b: &Poly) -> Poly {
        // TODO(Phase 2, HERMES-U3): fused negacyclic NTT kernel —
        // twist, forward NTT, pointwise mul, inverse NTT, untwist —
        // ideally without leaving shared memory between stages.
        self.fallback.poly_mul(params, a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbra_core::{RlweParams, Rng};

    #[test]
    fn phase1_never_claims_cuda() {
        assert!(!cuda_available());
        assert_eq!(select_backend(), BackendKind::CpuReference);
    }

    #[test]
    fn stub_matches_cpu_backend() {
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(3);
        let a = Poly::new(
            (0..1024).map(|_| rng.uniform_mod(params.q)).collect(),
            params.q,
        );
        let b = Poly::new(
            (0..1024).map(|_| rng.uniform_mod(params.q)).collect(),
            params.q,
        );
        assert_eq!(
            CudaBackend::default().poly_mul(&params, &a, &b),
            CpuNtt.poly_mul(&params, &a, &b)
        );
    }
}
