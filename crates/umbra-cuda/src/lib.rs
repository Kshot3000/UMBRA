//! UMBRA CUDA backend — **U3: fused negacyclic NTT kernel**.
//!
//! [`CudaBackend`] implements the same `NttBackend` trait as the CPU
//! reference. Built with the `cuda` feature, `poly_mul` runs one fused
//! kernel (twist + forward NTT + pointwise + inverse NTT + untwist, all in
//! shared memory) whose stage conventions mirror `umbra_core::ntt`
//! exactly, so results are bit-for-bit identical to the CPU reference.
//!
//! Honesty rules, unchanged from Phase 1:
//! * CUDA is used only when a runtime device probe succeeds — never
//!   because a flag was set. Without the `cuda` feature, without a
//!   device, for unsupported sizes, or on any CUDA error, the call
//!   delegates to the CPU reference and stays correct.
//! * [`CudaBackend::name`] reports which of those is true at call time,
//!   so a delegated run is never logged as a GPU run.
//!
//! Per-call behaviour (v1): inputs are copied host→device, the product is
//! computed, and the result is copied back inside the call; nothing stays
//! resident between calls. That cost is part of every measurement this
//! backend produces and is stated in the U3 evidence, not hidden.

#[cfg(feature = "cuda")]
use umbra_core::modarith::{invmod, powmod};
#[cfg(feature = "cuda")]
use umbra_core::ntt::negacyclic_twist_root;
#[cfg(feature = "cuda")]
use umbra_core::RlweParams;
use umbra_core::{CpuNtt, LatticeParams, NttBackend, Poly};

#[cfg(feature = "cuda")]
mod ffi {
    use std::os::raw::c_int;

    extern "C" {
        pub fn umbra_cuda_device_count() -> c_int;
        #[allow(clippy::too_many_arguments)]
        pub fn umbra_cuda_kernel_only_us(
            a: *const u32,
            b: *const u32,
            n: u32,
            q: u32,
            mu: u64,
            omega: u32,
            omega_inv: u32,
            psi: u32,
            psi_inv: u32,
            n_inv: u32,
            reps: c_int,
        ) -> f64;
        #[allow(clippy::too_many_arguments)]
        pub fn umbra_cuda_poly_mul(
            a: *const u32,
            b: *const u32,
            out: *mut u32,
            n: u32,
            q: u32,
            mu: u64,
            omega: u32,
            omega_inv: u32,
            psi: u32,
            psi_inv: u32,
            n_inv: u32,
        ) -> c_int;
        #[allow(clippy::too_many_arguments)]
        pub fn umbra_cuda_poly_mul_batch(
            a: *const u32,
            b: *const u32,
            out: *mut u32,
            batch: u32,
            n: u32,
            q: u32,
            mu: u64,
            omega: u32,
            omega_inv: u32,
            psi: u32,
            psi_inv: u32,
            n_inv: u32,
        ) -> c_int;
        #[allow(clippy::too_many_arguments)]
        pub fn umbra_cuda_batch_us(
            a: *const u32,
            b: *const u32,
            batch: u32,
            n: u32,
            q: u32,
            mu: u64,
            omega: u32,
            omega_inv: u32,
            psi: u32,
            psi_inv: u32,
            n_inv: u32,
            reps: c_int,
        ) -> f64;
    }
}

/// Whether a usable CUDA device was found by a real runtime probe.
/// Without the `cuda` feature there is no probe code and this is `false`.
pub fn cuda_available() -> bool {
    #[cfg(feature = "cuda")]
    {
        // SAFETY: the FFI call takes no arguments and writes nothing.
        unsafe { ffi::umbra_cuda_device_count() > 0 }
    }
    #[cfg(not(feature = "cuda"))]
    {
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    CpuReference,
    Cuda,
}

pub fn select_backend() -> BackendKind {
    if cuda_available() {
        BackendKind::Cuda
    } else {
        BackendKind::CpuReference
    }
}

/// Why a forced CUDA call did not run on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CudaError {
    /// Built without the `cuda` feature.
    FeatureOff,
    /// Probe found no device.
    NoDevice,
    /// Size outside the kernel's supported set {1024, 2048, 4096}.
    UnsupportedSize,
    /// The FFI call returned a nonzero CUDA status.
    KernelFailed(i32),
}

/// Run one negacyclic product on the device, or say exactly why not.
/// Unlike [`CudaBackend::poly_mul`] this never falls back silently — the
/// correctness gate and the benchmark use it so a broken kernel cannot
/// hide behind the CPU path.
pub fn cuda_poly_mul(params: &dyn LatticeParams, a: &Poly, b: &Poly) -> Result<Poly, CudaError> {
    let n = params.n();
    if !matches!(n, 1024 | 2048 | 4096) || a.len() != n || b.len() != n {
        return Err(CudaError::UnsupportedSize);
    }
    #[cfg(not(feature = "cuda"))]
    {
        let _ = (a, b);
        Err(CudaError::FeatureOff)
    }
    #[cfg(feature = "cuda")]
    {
        let (av, bv, scalars, q32, mu) = prep(params, a, b)?;
        let mut out = vec![0u32; n];
        // SAFETY: all three buffers have length n; the FFI writes exactly
        // n u32s to `out` and reads n from each input.
        let rc = unsafe {
            ffi::umbra_cuda_poly_mul(
                av.as_ptr(),
                bv.as_ptr(),
                out.as_mut_ptr(),
                n as u32,
                q32,
                mu,
                scalars[0],
                scalars[1],
                scalars[2],
                scalars[3],
                scalars[4],
            )
        };
        if rc != 0 {
            return Err(CudaError::KernelFailed(rc));
        }
        Ok(Poly::new(out.iter().map(|&x| x as u64).collect(), params.q()))
    }
}

/// Shared FFI preparation: device-order scalar roots (derived with
/// umbra-core's own modarith, so conventions have one source of truth)
/// and the u32 coefficient buffers.
#[cfg(feature = "cuda")]
fn prep(
    params: &dyn LatticeParams,
    a: &Poly,
    b: &Poly,
) -> Result<(Vec<u32>, Vec<u32>, [u32; 5], u32, u64), CudaError> {
    if !cuda_available() {
        return Err(CudaError::NoDevice);
    }
    let n = params.n();
    let q = params.q();
    let concrete = RlweParams {
        n,
        q,
        primitive_root: params.primitive_root(),
        sigma: params.sigma(),
        // Only root material is read from this reconstruction; the set
        // is matched to the modulus so the value stays self-consistent.
        set: if q == RlweParams::Q2 {
            umbra_core::params::ParamSet::v2()
        } else {
            umbra_core::params::ParamSet::v1()
        },
    };
    let psi = negacyclic_twist_root(&concrete);
    let omega = powmod(params.primitive_root(), (q - 1) / n as u64, q);
    let scalars = [
        omega as u32,
        invmod(omega, q) as u32,
        psi as u32,
        invmod(psi, q) as u32,
        invmod(n as u64, q) as u32,
    ];
    let to_u32 = |p: &Poly| -> Vec<u32> {
        p.as_slice()
            .iter()
            .map(|&x| {
                debug_assert!(x < q, "coefficient outside Z_q");
                x as u32
            })
            .collect()
    };
    // Barrett constant for the kernel's mulmod: floor(2^62 / q), valid
    // because q < 2^30 and every product stays below 2^60.
    let mu = ((1u128 << 62) / q as u128) as u64;
    Ok((to_u32(a), to_u32(b), scalars, q as u32, mu))
}

/// Microseconds per fused-kernel launch with buffers resident on the
/// device (allocated and filled once, kernel launched back-to-back).
/// This isolates the kernel's own cost from the per-call path
/// (allocation + transfers + sync) that [`cuda_poly_mul`] pays; the U3
/// evidence reports both figures, labelled.
pub fn cuda_kernel_only_us(
    params: &dyn LatticeParams,
    a: &Poly,
    b: &Poly,
    reps: usize,
) -> Result<f64, CudaError> {
    let n = params.n();
    if !matches!(n, 1024 | 2048 | 4096) || a.len() != n || b.len() != n {
        return Err(CudaError::UnsupportedSize);
    }
    #[cfg(not(feature = "cuda"))]
    {
        let _ = (a, b, reps);
        Err(CudaError::FeatureOff)
    }
    #[cfg(feature = "cuda")]
    {
        let (av, bv, scalars, q, mu) = prep(params, a, b)?;
        // SAFETY: both buffers have length n; the FFI reads n u32s from
        // each and writes only to its own device allocations.
        let us = unsafe {
            ffi::umbra_cuda_kernel_only_us(
                av.as_ptr(),
                bv.as_ptr(),
                n as u32,
                q,
                mu,
                scalars[0],
                scalars[1],
                scalars[2],
                scalars[3],
                scalars[4],
                reps as std::os::raw::c_int,
            )
        };
        if us < 0.0 {
            return Err(CudaError::KernelFailed(-1));
        }
        Ok(us)
    }
}

/// Batched product on device: many independent negacyclic products in
/// one call, one thread block per product. This is the coprocessor
/// shape — a PBS external product is thousands of products, and they
/// should be in flight across all SMs at once, not serialised through
/// single-product calls. Correctness is the caller's gate (compare
/// against `CpuNtt`), exactly as for [`cuda_poly_mul`].
pub fn cuda_poly_mul_batch(
    params: &dyn LatticeParams,
    pairs: &[(Poly, Poly)],
) -> Result<Vec<Poly>, CudaError> {
    let n = params.n();
    if !matches!(n, 1024 | 2048 | 4096) || pairs.is_empty() || pairs.len() > 65535 {
        return Err(CudaError::UnsupportedSize);
    }
    if pairs.iter().any(|(a, b)| a.len() != n || b.len() != n) {
        return Err(CudaError::UnsupportedSize);
    }
    #[cfg(not(feature = "cuda"))]
    {
        let _ = pairs;
        Err(CudaError::FeatureOff)
    }
    #[cfg(feature = "cuda")]
    {
        let batch = pairs.len();
        let mut av: Vec<u32> = Vec::with_capacity(batch * n);
        let mut bv: Vec<u32> = Vec::with_capacity(batch * n);
        let mut scalars = [0u32; 5];
        let mut q32 = 0u32;
        let mut mu = 0u64;
        for (i, (a, b)) in pairs.iter().enumerate() {
            let (pa, pb, sc, q, m) = prep(params, a, b)?;
            if i == 0 {
                scalars = sc;
                q32 = q;
                mu = m;
            }
            av.extend_from_slice(&pa);
            bv.extend_from_slice(&pb);
        }
        let mut out = vec![0u32; batch * n];
        // SAFETY: av/bv hold batch*n u32s each; out holds batch*n; the
        // FFI reads/writes exactly those extents.
        let rc = unsafe {
            ffi::umbra_cuda_poly_mul_batch(
                av.as_ptr(),
                bv.as_ptr(),
                out.as_mut_ptr(),
                batch as u32,
                n as u32,
                q32,
                mu,
                scalars[0],
                scalars[1],
                scalars[2],
                scalars[3],
                scalars[4],
            )
        };
        if rc != 0 {
            return Err(CudaError::KernelFailed(rc));
        }
        Ok(out
            .chunks_exact(n)
            .map(|c| Poly::new(c.iter().map(|&x| x as u64).collect(), params.q()))
            .collect())
    }
}

/// Batched kernel-only timing: one product's buffers are replicated to
/// a batch of `batch`, resident on device, batch grid launched
/// back-to-back. Returns microseconds PER PRODUCT — the throughput
/// counterpart of [`cuda_kernel_only_us`].
pub fn cuda_batch_us(
    params: &dyn LatticeParams,
    a: &Poly,
    b: &Poly,
    batch: usize,
    reps: usize,
) -> Result<f64, CudaError> {
    let n = params.n();
    if !matches!(n, 1024 | 2048 | 4096) || a.len() != n || b.len() != n || batch == 0 || batch > 65535
    {
        return Err(CudaError::UnsupportedSize);
    }
    #[cfg(not(feature = "cuda"))]
    {
        let _ = (a, b, batch, reps);
        Err(CudaError::FeatureOff)
    }
    #[cfg(feature = "cuda")]
    {
        let (av, bv, scalars, q, mu) = prep(params, a, b)?;
        let av: Vec<u32> = av.repeat(batch);
        let bv: Vec<u32> = bv.repeat(batch);
        // SAFETY: both buffers hold batch*n u32s; the FFI reads exactly
        // those extents and writes only to its own allocations.
        let us = unsafe {
            ffi::umbra_cuda_batch_us(
                av.as_ptr(),
                bv.as_ptr(),
                batch as u32,
                n as u32,
                q,
                mu,
                scalars[0],
                scalars[1],
                scalars[2],
                scalars[3],
                scalars[4],
                reps as std::os::raw::c_int,
            )
        };
        if us < 0.0 {
            return Err(CudaError::KernelFailed(-1));
        }
        Ok(us)
    }
}

/// GPU external product (U4 step 3): the full RGSW external product of
/// `umbra_core::rgsw::external_product`, computed with ONE batched
/// kernel call. The input ciphertext's two polynomials are gadget-
/// decomposed host-side (the exact integer decomposition the CPU path
/// uses); the 4*l products (l = gadget levels; each RGSW row component
/// times its digit polynomial) go to the device as a single batch;
/// accumulation and the final P - Q subtraction are host-side poly
/// adds. The arithmetic is exact modular arithmetic end to end, so
/// the result must equal the CPU external product BIT-FOR-BIT — that
/// equality is the correctness gate, checked in this crate's tests
/// and in the `ep_bench` example before any timing is believed.
///
/// Key-traffic accounting (reported by the bench): one RGSW carries
/// 2*l rows x 2 components = 12 polynomials = 12 * N * 4 bytes on
/// device (49,152 B at N = 1024). In this per-call shape the rows are
/// uploaded with every product; the batched-throughput shape
/// (`gpu_external_product_batch`) amortises one key across many
/// ciphertexts, which is the coprocessor's real workload.
#[cfg(feature = "cuda")]
pub fn gpu_external_product(
    params: &umbra_core::params::RlweParams,
    ct: &umbra_core::RlweCiphertext,
    rgsw: &umbra_core::RgswCiphertext,
) -> Result<umbra_core::RlweCiphertext, CudaError> {
    let products = gpu_external_product_batch(params, std::slice::from_ref(ct), rgsw)?;
    Ok(products.into_iter().next().unwrap())
}

/// Batched GPU external products against ONE shared RGSW (the
/// coprocessor shape: many ciphertexts, one key). All 4*l*E products
/// (E = ciphertext count) go to the device in a single batched call.
#[cfg(feature = "cuda")]
pub fn gpu_external_product_batch(
    params: &umbra_core::params::RlweParams,
    cts: &[umbra_core::RlweCiphertext],
    rgsw: &umbra_core::RgswCiphertext,
) -> Result<Vec<umbra_core::RlweCiphertext>, CudaError> {
    use umbra_core::params::LatticeParams;
    let levels = rgsw.rows.len();
    let per_ep = 4 * levels;
    let mut pairs: Vec<(Poly, Poly)> = Vec::with_capacity(per_ep * cts.len());
    for ct in cts {
        let a_digits = umbra_core::decompose_poly(&ct.a, &rgsw.gadget);
        let b_digits = umbra_core::decompose_poly(&ct.b, &rgsw.gadget);
        for (j, (z, w)) in rgsw.rows.iter().enumerate() {
            pairs.push((b_digits[j].clone(), w.a.clone()));
            pairs.push((b_digits[j].clone(), w.b.clone()));
            pairs.push((a_digits[j].clone(), z.a.clone()));
            pairs.push((a_digits[j].clone(), z.b.clone()));
        }
    }
    let products = cuda_poly_mul_batch(params, &pairs)?;
    let n = params.n();
    let zero = Poly::new(vec![0u64; n], params.q());
    let mut out = Vec::with_capacity(cts.len());
    for e in 0..cts.len() {
        let base = e * per_ep;
        let (mut pa, mut pb, mut qa, mut qb) = (zero.clone(), zero.clone(), zero.clone(), zero.clone());
        for j in 0..levels {
            pa = pa.add(&products[base + 4 * j]);
            pb = pb.add(&products[base + 4 * j + 1]);
            qa = qa.add(&products[base + 4 * j + 2]);
            qb = qb.add(&products[base + 4 * j + 3]);
        }
        out.push(umbra_core::RlweCiphertext {
            a: pa.sub(&qa),
            b: pb.sub(&qb),
            params_id: cts[e].params_id,
        });
    }
    Ok(out)
}

/// CUDA backend with an honest CPU fallback. See the module docs.
#[derive(Debug, Default)]
pub struct CudaBackend {
    fallback: CpuNtt,
}

impl NttBackend for CudaBackend {
    fn name(&self) -> &'static str {
        if cuda_available() {
            "cuda-fused-ntt"
        } else {
            "cuda-unavailable-delegates-to-cpu"
        }
    }

    fn poly_mul(&self, params: &dyn LatticeParams, a: &Poly, b: &Poly) -> Poly {
        match cuda_poly_mul(params, a, b) {
            Ok(p) => p,
            Err(_) => self.fallback.poly_mul(params, a, b),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbra_core::{RlweParams, Rng};

    fn random_poly(rng: &mut Rng, n: usize, q: u64) -> Poly {
        Poly::new((0..n).map(|_| rng.uniform_mod(q)).collect(), q)
    }

    #[test]
    fn selection_matches_probe() {
        // The Phase 1 test pinned "never claims CUDA" because no probe
        // existed. The U3 rule replaces it: selection follows the probe,
        // whichever way the probe answers on this machine.
        if cuda_available() {
            assert_eq!(select_backend(), BackendKind::Cuda);
        } else {
            assert_eq!(select_backend(), BackendKind::CpuReference);
            assert_eq!(
                CudaBackend::default().name(),
                "cuda-unavailable-delegates-to-cpu"
            );
        }
    }

    #[test]
    fn backend_matches_cpu_backend() {
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(3);
        let a = random_poly(&mut rng, 1024, params.q);
        let b = random_poly(&mut rng, 1024, params.q);
        assert_eq!(
            CudaBackend::default().poly_mul(&params, &a, &b),
            CpuNtt.poly_mul(&params, &a, &b)
        );
    }

    #[test]
    fn gpu_matches_cpu_exactly_when_device_present() {
        // The U3 correctness gate: bit-for-bit equality with the CPU
        // reference at every supported N, on the ntt.rs known-answer
        // patterns (uniform random + small coefficients). Skips cleanly
        // on machines without a device — the gate runs on the GPU seat.
        if !cuda_available() {
            return;
        }
        let mut rng = Rng::from_seed(99);
        for n in [1024usize, 2048, 4096] {
            let params = RlweParams::new(n);
            for case in 0..3 {
                let a = random_poly(&mut rng, n, params.q);
                let b = random_poly(&mut rng, n, params.q);
                let gpu = cuda_poly_mul(&params, &a, &b).unwrap_or_else(|e| {
                    panic!("N={n} case {case}: forced CUDA call failed: {e:?}")
                });
                assert_eq!(gpu, CpuNtt.poly_mul(&params, &a, &b), "mismatch at N={n} case {case}");
            }
            // Small-coefficient pattern: a twist sign error shows up here.
            let sparse = |rng: &mut Rng| {
                Poly::new((0..n).map(|_| rng.next_below(3)).collect::<Vec<_>>(), params.q)
            };
            let a = sparse(&mut rng);
            let b = sparse(&mut rng);
            let gpu = cuda_poly_mul(&params, &a, &b).expect("forced CUDA call failed");
            assert_eq!(gpu, CpuNtt.poly_mul(&params, &a, &b), "small-coeff mismatch at N={n}");
        }
    }
}
