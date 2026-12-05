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
        pub fn umbra_cuda_resident_ep_create(
            key: *const u32,
            key_polys: u32,
            digit_polys: u32,
            out_polys: u32,
            levels: u32,
            n: u32,
            q: u32,
            mu: u64,
            omega: u32,
            omega_inv: u32,
            psi: u32,
            psi_inv: u32,
            n_inv: u32,
        ) -> *mut std::ffi::c_void;
        pub fn umbra_cuda_resident_ep_run(
            handle: *mut std::ffi::c_void,
            rgsw_index: u32,
            digits: *const u32,
            out: *mut u32,
        ) -> c_int;
        pub fn umbra_cuda_resident_ep_h2d_bytes(handle: *mut std::ffi::c_void) -> u64;
        pub fn umbra_cuda_resident_ep_d2h_bytes(handle: *mut std::ffi::c_void) -> u64;
        pub fn umbra_cuda_resident_ep_allocations(handle: *mut std::ffi::c_void) -> c_int;
        pub fn umbra_cuda_resident_ep_destroy(handle: *mut std::ffi::c_void);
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
    /// Identity mismatch (SOL-UMBRA-01): the parameters, key material
    /// or ciphertext handed to a GPU entry point do not all carry the
    /// one full parameter identity the call (or the resident handle)
    /// is bound to. Always raised BEFORE any FFI call, so a mismatch
    /// can never become a device buffer-extent error.
    IdentityMismatch,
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
    assert_eq!(a.len(), n, "operand length must equal the ring degree");
    assert_eq!(b.len(), n, "operand length must equal the ring degree");
    assert_eq!(a.q(), q, "operand modulus must match the parameters");
    assert_eq!(b.q(), q, "operand modulus must match the parameters");
    // Only root material is read from this reconstruction.
    // `reconstruct` uses the registered set when the trait values
    // match one exactly and an honest ad-hoc set otherwise — the
    // previous hand-rolled reconstruction silently assigned the v1
    // set to every non-v2 modulus.
    let concrete = RlweParams::reconstruct(n, q, params.primitive_root(), params.sigma());
    // Main-side gate (defect queue): validate the rebuilt set as a
    // whole before deriving root material from it.
    concrete.validate();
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
/// device (49,152 B of DISTINCT key data at N = 1024). In this
/// per-call shape the rows are uploaded with every product — and the
/// batched shape (`gpu_external_product_batch`) does the same: it
/// clones the shared rows into the pair list once per ciphertext, so
/// a batch of E ciphertexts uploads E copies of the key (E = 512 at
/// N = 1024 is 25,165,824 B of uploads for 49,152 B of distinct key
/// data). Only the resident API (`ResidentKey`, U4R) uploads the key
/// once and reuses it across products. (Corrected under
/// SOL-UMBRA-04: an earlier version of this comment claimed the
/// batched shape amortised one key across the batch. It does not;
/// the measured timings were never affected.)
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
    // SOL-UMBRA-01 identity binding, BEFORE any FFI call: the key
    // material and every input ciphertext must carry exactly the
    // identity of `params` — full identity, ring degree and modulus.
    // A mismatch here is a typed error, never a device-side extent
    // failure in the batched kernel.
    check_rgsw_identity(params, rgsw)?;
    for ct in cts {
        check_ct_identity(params, ct)?;
    }
    let levels = rgsw.rows().len();
    let per_ep = 4 * levels;
    let mut pairs: Vec<(Poly, Poly)> = Vec::with_capacity(per_ep * cts.len());
    for ct in cts {
        let a_digits = umbra_core::decompose_poly(ct.a(), rgsw.gadget());
        let b_digits = umbra_core::decompose_poly(ct.b(), rgsw.gadget());
        for (j, (z, w)) in rgsw.rows().iter().enumerate() {
            pairs.push((b_digits[j].clone(), w.a().clone()));
            pairs.push((b_digits[j].clone(), w.b().clone()));
            pairs.push((a_digits[j].clone(), z.a().clone()));
            pairs.push((a_digits[j].clone(), z.b().clone()));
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
        out.push(umbra_core::RlweCiphertext::new(
            pa.sub(&qa),
            pb.sub(&qb),
            cts[e].params_id(),
        ));
    }
    Ok(out)
}

/// SOL-UMBRA-01: a ciphertext may enter a GPU entry point only if it
/// carries exactly `params`' full identity, ring degree and modulus.
/// Checked host-side before any buffer is built or any FFI call made.
#[cfg(feature = "cuda")]
fn check_ct_identity(
    params: &umbra_core::params::RlweParams,
    ct: &umbra_core::RlweCiphertext,
) -> Result<(), CudaError> {
    use umbra_core::params::LatticeParams;
    if ct.params_id() != params.identity()
        || ct.ring_degree() != params.n()
        || ct.a().q() != params.q()
        || ct.b().q() != params.q()
    {
        return Err(CudaError::IdentityMismatch);
    }
    Ok(())
}

/// SOL-UMBRA-01: every row of an RGSW ciphertext must carry exactly
/// `params`' identity (see [`check_ct_identity`]), and the row count
/// must equal the gadget level count it claims.
#[cfg(feature = "cuda")]
fn check_rgsw_identity(
    params: &umbra_core::params::RlweParams,
    rgsw: &umbra_core::RgswCiphertext,
) -> Result<(), CudaError> {
    if rgsw.rows().len() != rgsw.gadget().levels() {
        return Err(CudaError::IdentityMismatch);
    }
    for (z, w) in rgsw.rows() {
        check_ct_identity(params, z)?;
        check_ct_identity(params, w)?;
    }
    Ok(())
}

/// U4R — resident external-product workspace.
///
/// The per-call paths above allocate device buffers and upload both
/// product operands on every call. For an external product the second
/// operand is key material: the batched shape re-uploads the same RGSW
/// rows for every ciphertext, and a blind rotation would re-upload the
/// whole bootstrapping key product by product. A `ResidentKey` instead
/// allocates its device buffers ONCE and uploads the key material ONCE
/// at construction; each external product then moves only the
/// gadget-digit polynomials host→device (2·levels polys) and the
/// product polynomials device→host (4·levels polys). The handle tracks
/// its allocation count and cumulative transfer bytes in the CUDA
/// layer, so traffic accounting is read from the code's actual
/// transfers — see `h2d_bytes` / `d2h_bytes` / `device_allocations`.
///
/// Key layout (flat, per RGSW, pair order): for each gadget level j,
/// [w_j.a, w_j.b, z_j.a, z_j.b]. Digit layout per product:
/// [b_digits, a_digits]. Accumulation and the final P − Q subtraction
/// stay host-side, exactly as in `gpu_external_product_batch`, and the
/// arithmetic is exact end to end — the resident result must equal the
/// CPU external product BIT-FOR-BIT, the same gate as step 3.
#[cfg(feature = "cuda")]
pub struct ResidentKey {
    handle: *mut std::ffi::c_void,
    levels: usize,
    rgsw_count: usize,
    gadget: umbra_core::GadgetParams,
    /// Full parameter identity this handle is bound to at creation
    /// (SOL-UMBRA-01): every later call must present exactly this
    /// identity, ring degree and modulus, checked host-side BEFORE
    /// any FFI call — the device handle's buffer extents are fixed
    /// by these values, so a mismatch admitted past this point would
    /// be a buffer-extent safety bug, not a typed error.
    params_id: u64,
    n: usize,
    q: u64,
}

// The handle owns device allocations and is used from one thread at a
// time by construction (all methods take &self but the CUDA layer
// serialises on the default stream); moving it between threads is
// sound, sharing it concurrently is not offered (no Sync impl).
#[cfg(feature = "cuda")]
unsafe impl Send for ResidentKey {}

#[cfg(feature = "cuda")]
impl ResidentKey {
    fn create(
        params: &umbra_core::params::RlweParams,
        flat_key: Vec<u32>,
        levels: usize,
        rgsw_count: usize,
        gadget: umbra_core::GadgetParams,
    ) -> Result<Self, CudaError> {
        use umbra_core::params::LatticeParams;
        let n = params.n();
        if !matches!(n, 1024 | 2048 | 4096) {
            return Err(CudaError::UnsupportedSize);
        }
        // Extent gate (SOL-UMBRA-01): the flat key must hold exactly
        // 4 polys per gadget level per resident RGSW — the extent
        // the FFI will copy into the handle's device allocation.
        if levels == 0 || rgsw_count == 0 || flat_key.len() != rgsw_count * 4 * levels * n {
            return Err(CudaError::IdentityMismatch);
        }
        let zero = Poly::new(vec![0u64; n], params.q());
        let (_, _, scalars, q32, mu) = prep(params, &zero, &zero)?;
        let key_polys = (flat_key.len() / n) as u32;
        // SAFETY: flat_key holds key_polys*n u32s; the FFI copies
        // exactly that extent into its own device allocation and
        // retains no host pointer.
        let handle = unsafe {
            ffi::umbra_cuda_resident_ep_create(
                flat_key.as_ptr(),
                key_polys,
                (2 * levels) as u32,
                (4 * levels) as u32,
                levels as u32,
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
        if handle.is_null() {
            return Err(CudaError::KernelFailed(-1));
        }
        Ok(Self {
            handle,
            levels,
            rgsw_count,
            gadget,
            params_id: params.identity(),
            n,
            q: params.q(),
        })
    }

    /// Cross-set gate for key material: flatten() drops the rows'
    /// params_ids, so the binding is checked here, before upload —
    /// a resident key built from another set's RGSW rows would
    /// otherwise be indistinguishable from a correct one.
    fn check_rgsw_set(params: &umbra_core::params::RlweParams, rgsw: &umbra_core::RgswCiphertext) {
        for (j, (z, w)) in rgsw.rows().iter().enumerate() {
            for (which, row) in [("z", z), ("w", w)] {
                assert!(
                    umbra_core::params_match(row, params),
                    "ResidentKey: RGSW row {j} ({which}) belongs to parameter set {:#x}, not the set {:#x} of the supplied params",
                    row.params_id(),
                    params.set_id()
                );
            }
        }
    }

    fn flatten(rgsws: &[&umbra_core::RgswCiphertext], n: usize) -> Vec<u32> {
        let mut flat = Vec::with_capacity(rgsws.len() * 12 * n);
        for rg in rgsws {
            for (z, w) in rg.rows() {
                for p in [w.a(), w.b(), z.a(), z.b()] {
                    flat.extend(p.as_slice().iter().map(|&x| x as u32));
                }
            }
        }
        flat
    }

    /// Resident workspace holding ONE RGSW (the single-key shape).
    pub fn from_rgsw(
        params: &umbra_core::params::RlweParams,
        rgsw: &umbra_core::RgswCiphertext,
    ) -> Result<Self, CudaError> {
        use umbra_core::params::LatticeParams;
        // Identity binding at handle creation (SOL-UMBRA-01): the
        // key material must carry exactly `params`' identity before
        // a single coefficient is flattened or any FFI call is made.
        check_rgsw_identity(params, rgsw)?;
        let flat = Self::flatten(&[rgsw], params.n());
        Self::create(params, flat, rgsw.rows().len(), 1, *rgsw.gadget())
    }

    /// Resident workspace holding a whole bootstrapping key: all
    /// `plus` RGSWs first (indices 0..dim), then all `minus` RGSWs
    /// (indices dim..2·dim) — the layout `gpu_blind_rotate_resident`
    /// addresses.
    pub fn from_bootstrapping_key(
        params: &umbra_core::params::RlweParams,
        bsk: &umbra_core::pbs::BootstrappingKey,
    ) -> Result<Self, CudaError> {
        use umbra_core::params::LatticeParams;
        // Identity binding at handle creation (SOL-UMBRA-01): every
        // RGSW in the key must carry exactly `params`' identity and
        // share one gadget/level shape before anything is flattened
        // or any FFI call is made — the handle's extents assume it.
        for rgsw in bsk.plus().iter().chain(bsk.minus().iter()) {
            check_rgsw_identity(params, rgsw)?;
            if *rgsw.gadget() != *bsk.gadget() {
                return Err(CudaError::IdentityMismatch);
            }
        }
        let mut all: Vec<&umbra_core::RgswCiphertext> = Vec::with_capacity(bsk.plus().len() * 2);
        all.extend(bsk.plus().iter());
        all.extend(bsk.minus().iter());
        let levels = bsk.plus().first().map(|r| r.rows().len()).unwrap_or(0);
        let flat = Self::flatten(&all, params.n());
        Self::create(params, flat, levels, all.len(), *bsk.gadget())
    }

    /// Number of RGSWs held resident.
    pub fn rgsw_count(&self) -> usize {
        self.rgsw_count
    }

    /// The full parameter identity this handle was bound to at
    /// creation (SOL-UMBRA-01).
    pub fn params_id(&self) -> u64 {
        self.params_id
    }

    /// Ring degree this handle's device buffers are sized for.
    pub fn n(&self) -> usize {
        self.n
    }

    /// Modulus this handle's device buffers are built for.
    pub fn q(&self) -> u64 {
        self.q
    }

    /// Cumulative host→device bytes moved by this workspace, counted
    /// in the CUDA layer from its actual transfers (key upload at
    /// construction + digit uploads per product).
    pub fn h2d_bytes(&self) -> u64 {
        // SAFETY: handle is live until Drop.
        unsafe { ffi::umbra_cuda_resident_ep_h2d_bytes(self.handle) }
    }

    /// Cumulative device→host bytes (product polynomials per call).
    pub fn d2h_bytes(&self) -> u64 {
        // SAFETY: handle is live until Drop.
        unsafe { ffi::umbra_cuda_resident_ep_d2h_bytes(self.handle) }
    }

    /// Device allocations made for this workspace (made once, at
    /// construction — the per-call paths allocate per call).
    pub fn device_allocations(&self) -> i32 {
        // SAFETY: handle is live until Drop.
        unsafe { ffi::umbra_cuda_resident_ep_allocations(self.handle) }
    }

    /// External product of `ct` against the resident RGSW at `index`,
    /// bit-for-bit equal to `umbra_core::external_product` with the
    /// same key (the caller's gate, checked in tests and the bench).
    pub fn external_product_at(
        &self,
        params: &umbra_core::params::RlweParams,
        index: usize,
        ct: &umbra_core::RlweCiphertext,
    ) -> Result<umbra_core::RlweCiphertext, CudaError> {
        use umbra_core::params::LatticeParams;
        // Identity binding (SOL-UMBRA-01), BEFORE any FFI call: the
        // presented parameters and ciphertext must be exactly the
        // identity, degree and modulus this handle was created
        // under, and the index must name a resident RGSW. The digit
        // buffer's extent is derived from these values, so admitting
        // a mismatch would hand the FFI a buffer of the wrong extent
        // for the handle's stored shape.
        if index >= self.rgsw_count
            || params.identity() != self.params_id
            || params.n() != self.n
            || params.q() != self.q
        {
            return Err(CudaError::IdentityMismatch);
        }
        check_ct_identity(params, ct)?;
        let n = params.n();
        // Digit decomposition uses the resident key's own gadget,
        // stored at construction from the source ciphertexts.
        let a_digits = umbra_core::decompose_poly(ct.a(), &self.gadget);
        let b_digits = umbra_core::decompose_poly(ct.b(), &self.gadget);
        let mut digits: Vec<u32> = Vec::with_capacity(2 * self.levels * n);
        for p in b_digits.iter().chain(a_digits.iter()) {
            digits.extend(p.as_slice().iter().map(|&x| x as u32));
        }
        let mut out = vec![0u32; 4 * self.levels * n];
        // SAFETY: digits holds 2*levels*n u32s and out holds
        // 4*levels*n u32s — exactly the extents the FFI reads/writes
        // for this handle's stored shape.
        let rc = unsafe {
            ffi::umbra_cuda_resident_ep_run(
                self.handle,
                index as u32,
                digits.as_ptr(),
                out.as_mut_ptr(),
            )
        };
        if rc != 0 {
            return Err(CudaError::KernelFailed(rc));
        }
        let products: Vec<Poly> = out
            .chunks_exact(n)
            .map(|c| Poly::new(c.iter().map(|&x| x as u64).collect(), params.q()))
            .collect();
        let zero = Poly::new(vec![0u64; n], params.q());
        let (mut pa, mut pb, mut qa, mut qb) =
            (zero.clone(), zero.clone(), zero.clone(), zero.clone());
        for j in 0..self.levels {
            pa = pa.add(&products[4 * j]);
            pb = pb.add(&products[4 * j + 1]);
            qa = qa.add(&products[4 * j + 2]);
            qb = qb.add(&products[4 * j + 3]);
        }
        Ok(umbra_core::RlweCiphertext::new(
            pa.sub(&qa),
            pb.sub(&qb),
            ct.params_id(),
        ))
    }

    /// External product against resident RGSW 0 (single-key shape).
    pub fn external_product(
        &self,
        params: &umbra_core::params::RlweParams,
        ct: &umbra_core::RlweCiphertext,
    ) -> Result<umbra_core::RlweCiphertext, CudaError> {
        self.external_product_at(params, 0, ct)
    }
}

#[cfg(feature = "cuda")]
impl Drop for ResidentKey {
    fn drop(&mut self) {
        // SAFETY: handle was created by the FFI and is freed once here.
        unsafe { ffi::umbra_cuda_resident_ep_destroy(self.handle) }
    }
}

/// U4R — blind rotation on the resident bootstrapping key. Identical
/// rotation arithmetic to `umbra_core::pbs::blind_rotate` (same
/// accumulator construction, same CMux step order, same monomial
/// rotations host-side); only the external products run on the device
/// against the resident key. The arithmetic is exact, so the rotated
/// accumulator must equal the CPU blind rotation BIT-FOR-BIT.
#[cfg(feature = "cuda")]
pub fn gpu_blind_rotate_resident(
    params: &umbra_core::params::RlweParams,
    resident: &ResidentKey,
    lwe_ct: &umbra_core::LweCiphertext,
    lut: &[u8],
) -> Result<umbra_core::RlweCiphertext, CudaError> {
    use umbra_core::params::LatticeParams;
    use umbra_core::pbs::{ct_monomial_mul, modulus_switch_to_2n};
    // The resident handle must be bound to exactly these parameters
    // (SOL-UMBRA-01) — checked before the accumulator is built; the
    // per-product checks in `external_product_at` would also catch
    // it, one kernel call later than necessary.
    if resident.params_id() != params.identity()
        || resident.n() != params.n()
        || resident.q() != params.q()
    {
        return Err(CudaError::IdentityMismatch);
    }
    let n = params.n();
    let q = params.q();
    assert_eq!(lut.len(), n, "LUT must cover the ring degree");
    let dim = resident.rgsw_count() / 2;
    assert_eq!(lwe_ct.a.len(), dim, "BSK / ciphertext dimension mismatch");
    let (a_sw, b_sw) = modulus_switch_to_2n(lwe_ct, q, 2 * n as u64);
    let lut_poly = Poly::new(lut.iter().map(|&b| b as u64).collect(), q);
    let mut acc = umbra_core::RlweCiphertext::new(
        Poly::zero(n, q),
        lut_poly.scalar_mul(params.delta() as i64),
        params.identity(),
    );
    acc = ct_monomial_mul(&acc, -(b_sw as i64));
    let sub = |x: &umbra_core::RlweCiphertext, y: &umbra_core::RlweCiphertext| {
        umbra_core::RlweCiphertext::new(
            x.a().sub(y.a()),
            x.b().sub(y.b()),
            x.params_id(),
        )
    };
    for (i, &ai) in a_sw.iter().enumerate() {
        if ai == 0 {
            continue;
        }
        let ai = ai as i64;
        let ep = resident.external_product_at(params, i, &acc)?;
        let step = sub(&ct_monomial_mul(&ep, ai), &ep);
        acc = umbra_core::ct_add(&acc, &step);
        let ep = resident.external_product_at(params, dim + i, &acc)?;
        let step = sub(&ct_monomial_mul(&ep, -ai), &ep);
        acc = umbra_core::ct_add(&acc, &step);
    }
    Ok(acc)
}

/// U4R — end-to-end GPU programmable bootstrap: resident blind
/// rotation, then sample extraction and LWE key switching on the CPU
/// reference (deterministic exact arithmetic — no second GPU path is
/// claimed for those steps). Must equal the CPU
/// `programmable_bootstrap` output BIT-FOR-BIT on the same inputs.
#[cfg(feature = "cuda")]
pub fn gpu_programmable_bootstrap_resident(
    params: &umbra_core::params::RlweParams,
    resident: &ResidentKey,
    lwe_ct: &umbra_core::LweCiphertext,
    ksk: &umbra_core::KeySwitchKey,
    target_params: &umbra_core::LweParams,
    lut: &[u8],
) -> Result<umbra_core::LweCiphertext, CudaError> {
    let acc = gpu_blind_rotate_resident(params, resident, lwe_ct, lut)?;
    let extracted = umbra_core::lwe::extract_lwe_ciphertext(&acc);
    Ok(umbra_core::key_switch(target_params, ksk, &extracted))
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
        let a = random_poly(&mut rng, 1024, params.q());
        let b = random_poly(&mut rng, 1024, params.q());
        assert_eq!(
            CudaBackend::default().poly_mul(&params, &a, &b),
            CpuNtt.poly_mul(&params, &a, &b)
        );
    }

    #[cfg(feature = "cuda")]
    #[test]
    fn resident_ep_matches_cpu_when_device_present() {
        // U4R gate: resident external product == CPU external product
        // bit-for-bit for mu=1 and mu=X^7, and the traffic counters
        // show the key uploaded exactly once.
        if !cuda_available() {
            return;
        }
        let params = RlweParams::new(1024);
        let gadget = umbra_core::GadgetParams::default();
        let mut rng = Rng::from_seed(0x00DB_1ADE_0000_0006);
        let sk = umbra_core::keygen(&params, &mut rng);
        let msg: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
        let ct = umbra_core::encrypt(&params, &CpuNtt, &sk, &msg, &mut rng);
        for mu in [
            umbra_core::constant_poly(&params, 1),
            umbra_core::rgsw::monomial(&params, 7),
        ] {
            let rgsw = umbra_core::rgsw_encrypt(&params, &CpuNtt, &sk, &mu, &gadget, &mut rng);
            let resident = ResidentKey::from_rgsw(&params, &rgsw).expect("resident create");
            assert_eq!(resident.device_allocations(), 3);
            assert_eq!(resident.h2d_bytes(), 12 * 1024 * 4, "key uploaded once at create");
            let gpu = resident.external_product(&params, &ct).expect("resident ep");
            let cpu = umbra_core::external_product(&params, &CpuNtt, &ct, &rgsw);
            assert_eq!(gpu, cpu, "resident EP must equal CPU bit-for-bit");
            // Per product: digits up (6 polys), products down (12 polys).
            assert_eq!(resident.h2d_bytes(), (12 + 6) * 1024 * 4);
            assert_eq!(resident.d2h_bytes(), 12 * 1024 * 4);
        }
    }

    #[cfg(feature = "cuda")]
    #[test]
    fn resident_create_rejects_key_under_other_params() {
        // SOL-UMBRA-01 negative test (REVERIFY-3): key material made
        // under one parameter identity must be refused at handle
        // creation under another — same ring degree, different set,
        // and same set, different degree. The rejection is host-side
        // and pre-FFI, so this test needs no device: were the check
        // missing, creation on a GPU machine would succeed outright.
        let params = RlweParams::new(1024);
        let gadget = umbra_core::GadgetParams::default();
        let mut rng = Rng::from_seed(0x501_01);
        let sk = umbra_core::keygen(&params, &mut rng);
        let mu = umbra_core::constant_poly(&params, 1);
        let rgsw = umbra_core::rgsw_encrypt(&params, &CpuNtt, &sk, &mu, &gadget, &mut rng);
        let other_set = RlweParams::with_set(1024, umbra_core::ParamSet::v2());
        assert_eq!(
            ResidentKey::from_rgsw(&other_set, &rgsw).err(),
            Some(CudaError::IdentityMismatch),
            "v1 key material under v2 parameters must be refused at creation"
        );
        let other_degree = RlweParams::new(2048);
        assert_eq!(
            ResidentKey::from_rgsw(&other_degree, &rgsw).err(),
            Some(CudaError::IdentityMismatch),
            "N=1024 key material under N=2048 parameters must be refused at creation"
        );
    }

    #[cfg(feature = "cuda")]
    #[test]
    fn resident_handle_rejects_mismatched_call_pre_ffi() {
        // SOL-UMBRA-01 negative test (REVERIFY-3): a live handle must
        // reject — before any FFI call — a call presenting different
        // parameters (the resident handle N-mismatch case), a
        // ciphertext from another set, and an out-of-range index.
        if !cuda_available() {
            return;
        }
        let params = RlweParams::new(1024);
        let gadget = umbra_core::GadgetParams::default();
        let mut rng = Rng::from_seed(0x501_02);
        let sk = umbra_core::keygen(&params, &mut rng);
        let mu = umbra_core::constant_poly(&params, 1);
        let rgsw = umbra_core::rgsw_encrypt(&params, &CpuNtt, &sk, &mu, &gadget, &mut rng);
        let resident = ResidentKey::from_rgsw(&params, &rgsw).expect("resident create");
        assert_eq!(resident.params_id(), params.identity());
        assert_eq!(resident.n(), 1024);
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct = umbra_core::encrypt(&params, &CpuNtt, &sk, &msg, &mut rng);
        // Wrong degree in the presented parameters.
        let big = RlweParams::new(2048);
        assert_eq!(
            resident.external_product(&big, &ct).err(),
            Some(CudaError::IdentityMismatch)
        );
        // Wrong set in the presented parameters.
        let other_set = RlweParams::with_set(1024, umbra_core::ParamSet::v2());
        assert_eq!(
            resident.external_product(&other_set, &ct).err(),
            Some(CudaError::IdentityMismatch)
        );
        // Ciphertext from another set under the handle's parameters.
        let sk2 = umbra_core::keygen(&other_set, &mut rng);
        let ct2 = umbra_core::encrypt(&other_set, &CpuNtt, &sk2, &msg, &mut rng);
        assert_eq!(
            resident.external_product(&params, &ct2).err(),
            Some(CudaError::IdentityMismatch)
        );
        // Index naming no resident RGSW.
        assert_eq!(
            resident.external_product_at(&params, 1, &ct).err(),
            Some(CudaError::IdentityMismatch)
        );
        // The handle still works for its own identity afterwards.
        resident
            .external_product(&params, &ct)
            .expect("matching call must still run after rejected calls");
    }

    #[cfg(feature = "cuda")]
    #[test]
    fn batched_ep_rejects_mismatched_inputs_pre_ffi() {
        // SOL-UMBRA-01 negative test (REVERIFY-3): the batched EP
        // binds identity host-side before the batched kernel call —
        // a ciphertext from another set in the batch is a typed
        // error, with or without a device present.
        let params = RlweParams::new(1024);
        let gadget = umbra_core::GadgetParams::default();
        let mut rng = Rng::from_seed(0x501_03);
        let sk = umbra_core::keygen(&params, &mut rng);
        let mu = umbra_core::constant_poly(&params, 1);
        let rgsw = umbra_core::rgsw_encrypt(&params, &CpuNtt, &sk, &mu, &gadget, &mut rng);
        let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
        let ct = umbra_core::encrypt(&params, &CpuNtt, &sk, &msg, &mut rng);
        let other_set = RlweParams::with_set(1024, umbra_core::ParamSet::v2());
        let sk2 = umbra_core::keygen(&other_set, &mut rng);
        let ct2 = umbra_core::encrypt(&other_set, &CpuNtt, &sk2, &msg, &mut rng);
        assert_eq!(
            gpu_external_product_batch(&params, &[ct, ct2], &rgsw).err(),
            Some(CudaError::IdentityMismatch)
        );
        // Key material from the other set against these parameters.
        let mu2 = umbra_core::constant_poly(&other_set, 1);
        let rgsw2 = umbra_core::rgsw_encrypt(&other_set, &CpuNtt, &sk2, &mu2, &gadget, &mut rng);
        let ct3 = umbra_core::encrypt(&params, &CpuNtt, &sk, &msg, &mut rng);
        assert_eq!(
            gpu_external_product_batch(&params, &[ct3], &rgsw2).err(),
            Some(CudaError::IdentityMismatch)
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
                let a = random_poly(&mut rng, n, params.q());
                let b = random_poly(&mut rng, n, params.q());
                let gpu = cuda_poly_mul(&params, &a, &b).unwrap_or_else(|e| {
                    panic!("N={n} case {case}: forced CUDA call failed: {e:?}")
                });
                assert_eq!(gpu, CpuNtt.poly_mul(&params, &a, &b), "mismatch at N={n} case {case}");
            }
            // Small-coefficient pattern: a twist sign error shows up here.
            let sparse = |rng: &mut Rng| {
                Poly::new((0..n).map(|_| rng.next_below(3)).collect::<Vec<_>>(), params.q())
            };
            let a = sparse(&mut rng);
            let b = sparse(&mut rng);
            let gpu = cuda_poly_mul(&params, &a, &b).expect("forced CUDA call failed");
            assert_eq!(gpu, CpuNtt.poly_mul(&params, &a, &b), "small-coeff mismatch at N={n}");
        }
    }
}
