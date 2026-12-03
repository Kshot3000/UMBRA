//! Number Theoretic Transform over Z_q.
//!
//! # Which butterflies
//!
//! * Forward: iterative **Cooley-Tukey** with bit-reversed input order.
//!   Stage length doubles each pass; twiddles are powers of the primitive
//!   N-th root omega.
//! * Inverse: iterative **Gentleman-Sande** — the mirror image: stage
//!   length halves each pass, twiddles are powers of omega^{-1}, input is
//!   in natural order and the output is bit-reversed, then scaled by N^{-1}.
//!
//! # Negacyclic convolution (the X^N + 1 twist)
//!
//! A plain length-N cyclic NTT computes products mod (X^N - 1). Our ring is
//! mod (X^N + 1). Instead of zero-padding to a length-2N cyclic NTT (also
//! correct, twice the work), we use the standard twist: let psi be a
//! primitive 2N-th root (psi^2 = omega, psi^N = -1). Scale coefficient i of
//! both inputs by psi^i, run the cyclic NTT, multiply pointwise, invert,
//! and scale coefficient i by psi^{-i}. The test suite proves this equals
//! the naive negacyclic product on random inputs, which is the only claim
//! that matters.
//!
//! # Why GPUs care
//!
//! Every butterfly is independent within a stage, and there are N/2 per
//! stage across log2(N) stages — that is the "infinite parallelism" of the
//! blueprint. The catch is memory, not math: twiddle access patterns and
//! shared-memory bank conflicts decide whether a CUDA NTT is fast. See
//! docs/ARCHITECTURE_CRITIQUE.md.

use crate::modarith::{addmod, invmod, mulmod, powmod, submod};
use crate::params::{LatticeParams, NttBackend, RlweParams};
use crate::poly::{mul_naive_negacyclic, Poly};

/// psi, a primitive 2N-th root of unity modulo q.
pub fn negacyclic_twist_root(params: &RlweParams) -> u64 {
    powmod(
        params.primitive_root,
        (params.q - 1) / (2 * params.n as u64),
        params.q,
    )
}

fn primitive_nth_root(n: usize, q: u64, primitive_root: u64) -> u64 {
    powmod(primitive_root, (q - 1) / n as u64, q)
}

fn bit_reverse(mut x: usize, bits: u32) -> usize {
    let mut r = 0usize;
    for _ in 0..bits {
        r = (r << 1) | (x & 1);
        x >>= 1;
    }
    r
}

/// In-place forward cyclic NTT (Cooley-Tukey, bit-reversed input).
pub fn ntt_forward(a: &mut [u64], params: &RlweParams) {
    let n = a.len();
    assert_eq!(n, params.n);
    let q = params.q;
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = bit_reverse(i, bits);
        if i < j {
            a.swap(i, j);
        }
    }
    let omega = primitive_nth_root(n, q, params.primitive_root);
    let mut len = 2;
    while len <= n {
        // Primitive len-th root for this stage.
        let wlen = powmod(omega, (n / len) as u64, q);
        for chunk in a.chunks_mut(len) {
            let mut w = 1u64;
            for j in 0..len / 2 {
                let u = chunk[j];
                let v = mulmod(chunk[j + len / 2], w, q);
                chunk[j] = addmod(u, v, q);
                chunk[j + len / 2] = submod(u, v, q);
                w = mulmod(w, wlen, q);
            }
        }
        len <<= 1;
    }
}

/// In-place inverse cyclic NTT (Gentleman-Sande, bit-reversed output),
/// including the N^{-1} scaling.
pub fn ntt_inverse(a: &mut [u64], params: &RlweParams) {
    let n = a.len();
    assert_eq!(n, params.n);
    let q = params.q;
    let omega = primitive_nth_root(n, q, params.primitive_root);
    let omega_inv = invmod(omega, q);
    let mut len = n;
    while len >= 2 {
        let wlen = powmod(omega_inv, (n / len) as u64, q);
        for chunk in a.chunks_mut(len) {
            let mut w = 1u64;
            for j in 0..len / 2 {
                let u = chunk[j];
                let v = chunk[j + len / 2];
                chunk[j] = addmod(u, v, q);
                chunk[j + len / 2] = mulmod(submod(u, v, q), w, q);
                w = mulmod(w, wlen, q);
            }
        }
        len >>= 1;
    }
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = bit_reverse(i, bits);
        if i < j {
            a.swap(i, j);
        }
    }
    let n_inv = invmod(n as u64, q);
    for x in a.iter_mut() {
        *x = mulmod(*x, n_inv, q);
    }
}

/// Negacyclic product via the psi-twist described in the module docs.
pub fn mul_ntt_negacyclic(params: &RlweParams, a: &Poly, b: &Poly) -> Poly {
    let n = params.n;
    let q = params.q;
    let psi = negacyclic_twist_root(params);
    let psi_inv = invmod(psi, q);

    let mut fa = vec![0u64; n];
    let mut fb = vec![0u64; n];
    let mut psi_pow = 1u64;
    for i in 0..n {
        fa[i] = mulmod(a[i], psi_pow, q);
        fb[i] = mulmod(b[i], psi_pow, q);
        psi_pow = mulmod(psi_pow, psi, q);
    }
    ntt_forward(&mut fa, params);
    ntt_forward(&mut fb, params);
    for i in 0..n {
        fa[i] = mulmod(fa[i], fb[i], q);
    }
    ntt_inverse(&mut fa, params);
    let mut psi_inv_pow = 1u64;
    for i in 0..n {
        fa[i] = mulmod(fa[i], psi_inv_pow, q);
        psi_inv_pow = mulmod(psi_inv_pow, psi_inv, q);
    }
    Poly::new(fa, q)
}

/// The CPU reference NTT backend. Phase 2's CUDA backend implements the
/// same trait; nothing above this seam should care which one is running.
#[derive(Clone, Debug, Default)]
pub struct CpuNtt;

impl NttBackend for CpuNtt {
    fn name(&self) -> &'static str {
        "cpu-reference-ntt"
    }
    fn poly_mul(&self, params: &dyn LatticeParams, a: &Poly, b: &Poly) -> Poly {
        // Rebuild the concrete params the NTT routines need from the
        // trait values. `reconstruct` uses the registered set when the
        // values match one exactly and an honest ad-hoc set otherwise,
        // so a foreign `LatticeParams` implementation over an
        // unregistered NTT prime works here instead of panicking in a
        // fixed registry (SOL-UMBRA-01).
        let concrete = RlweParams::reconstruct(
            params.n(),
            params.q(),
            params.primitive_root(),
            params.sigma(),
        );
        if a.len() < 16 {
            // Tiny inputs (unit tests): naive is faster and simpler.
            let _ = concrete;
            return mul_naive_negacyclic(a, b);
        }
        mul_ntt_negacyclic(&concrete, a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    fn random_poly(rng: &mut Rng, n: usize, q: u64) -> Poly {
        Poly::new((0..n).map(|_| rng.uniform_mod(q)).collect(), q)
    }

    #[test]
    fn twist_root_has_exact_order_2n() {
        for n in [1024, 2048, 4096] {
            let p = RlweParams::new(n);
            let psi = negacyclic_twist_root(&p);
            assert!(crate::modarith::has_exact_order(psi, 2 * n as u64, p.q));
            assert_eq!(powmod(psi, n as u64, p.q), p.q - 1, "psi^N must be -1");
        }
    }

    #[test]
    fn ntt_roundtrip_is_identity() {
        let p = RlweParams::new(1024);
        let mut rng = Rng::from_seed(1234);
        let a = random_poly(&mut rng, p.n, p.q);
        let mut v = a.as_slice().to_vec();
        ntt_forward(&mut v, &p);
        ntt_inverse(&mut v, &p);
        assert_eq!(v, a.as_slice());
    }

    #[test]
    fn ntt_mul_equals_naive_negacyclic() {
        let mut rng = Rng::from_seed(99);
        for n in [1024, 2048] {
            let p = RlweParams::new(n);
            for _case in 0..3 {
                let a = random_poly(&mut rng, n, p.q);
                let b = random_poly(&mut rng, n, p.q);
                let fast = mul_ntt_negacyclic(&p, &a, &b);
                let slow = mul_naive_negacyclic(&a, &b);
                assert_eq!(fast, slow, "mismatch at N={n}");
            }
        }
    }

    #[test]
    fn ntt_mul_small_coefficients() {
        // Sparse / small inputs exercise the same path with values where a
        // sign error in the twist shows up immediately.
        let p = RlweParams::new(1024);
        let mut rng = Rng::from_seed(5);
        let sparse =
            |rng: &mut Rng| Poly::new((0..p.n).map(|_| rng.next_below(3)).collect::<Vec<_>>(), p.q);
        let a = sparse(&mut rng);
        let b = sparse(&mut rng);
        assert_eq!(mul_ntt_negacyclic(&p, &a, &b), mul_naive_negacyclic(&a, &b));
    }
}
