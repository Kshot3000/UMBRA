//! Parameters and the crypto-agility traits (blueprint Phase 3, sketched
//! now so Phase 1 code is written against them from day one).
//!
//! # Modulus choice
//!
//! Phase 1 uses q = 998244353 = 119 * 2^23 + 1, primitive root 3.
//!
//! Why this prime instead of the classic RLWE teaching prime 12289?
//! * 12289 = 3 * 2^12 + 1 only supports NTT lengths up to 4096 and leaves
//!   almost no noise headroom at N = 1024 with delta = q/2 encoding once
//!   you do anything beyond a handful of additions.
//! * 998244353 supports *negacyclic* transforms for every N in
//!   {1024, 2048, 4096} (we need a primitive 2N-th root, and 2N | q-1 for
//!   N up to 2^22), is a well-known, heavily tested NTT prime, and its
//!   ~30-bit size is exactly the "one RNS limb" size discussed in
//!   docs/ARCHITECTURE_CRITIQUE.md — Phase 2/3 can treat this field as a
//!   single limb and add limbs for larger moduli without changing shape.
//!
//! Honest limits: a single ~30-bit modulus at these N is a *teaching*
//! parameter set. It is not chosen from the Lattice Estimator, carries no
//! claimed security level, and must not be used to protect real data.

use crate::poly::Poly;

/// Anything that describes a ring R_q = Z_q[X]/(X^N + 1).
pub trait LatticeParams: std::fmt::Debug {
    /// Ring degree N (a power of two).
    fn n(&self) -> usize;
    /// Prime modulus q.
    fn q(&self) -> u64;
    /// Smallest primitive root of q.
    fn primitive_root(&self) -> u64;
    /// Gaussian error standard deviation.
    fn sigma(&self) -> f64;
    /// Message encoding scale, delta = q/2 for binary messages.
    fn delta(&self) -> u64 {
        self.q() / 2
    }
}

/// The concrete Phase 1 parameter set.
#[derive(Clone, Debug, PartialEq)]
pub struct RlweParams {
    pub n: usize,
    pub q: u64,
    pub primitive_root: u64,
    pub sigma: f64,
}

impl Default for RlweParams {
    fn default() -> Self {
        Self::new(1024)
    }
}

impl RlweParams {
    pub const Q: u64 = 998_244_353;
    pub const PRIMITIVE_ROOT: u64 = 3;

    pub fn new(n: usize) -> Self {
        assert!(
            matches!(n, 1024 | 2048 | 4096),
            "Phase 1 supports N in {{1024, 2048, 4096}}, got {n}"
        );
        let p = Self {
            n,
            q: Self::Q,
            primitive_root: Self::PRIMITIVE_ROOT,
            sigma: 3.2,
        };
        p.validate();
        p
    }

    /// Fail fast if the parameters cannot support a negacyclic NTT:
    /// we need a primitive 2N-th root of unity modulo q.
    pub fn validate(&self) {
        assert!(self.n.is_power_of_two());
        assert_eq!((self.q - 1) % (2 * self.n as u64), 0, "2N must divide q-1");
        let psi = crate::ntt::negacyclic_twist_root(self);
        assert!(
            crate::modarith::has_exact_order(psi, 2 * self.n as u64, self.q),
            "twist root must have exact order 2N"
        );
    }
}

impl LatticeParams for RlweParams {
    fn n(&self) -> usize {
        self.n
    }
    fn q(&self) -> u64 {
        self.q
    }
    fn primitive_root(&self) -> u64 {
        self.primitive_root
    }
    fn sigma(&self) -> f64 {
        self.sigma
    }
}

/// A backend that can multiply polynomials in R_q. This is the seam where
/// Phase 2 plugs in CUDA: `umbra-cuda` provides another implementation of
/// this trait, and no application code above it changes.
pub trait NttBackend {
    fn name(&self) -> &'static str;
    /// Negacyclic product a * b mod (X^N + 1, q).
    fn poly_mul(&self, params: &dyn LatticeParams, a: &Poly, b: &Poly) -> Poly;
}

/// Packs a plaintext message into ring coefficients and back. Swapping the
/// packer changes the encoding (binary, ternary, byte-packed, ...) without
/// touching encryption.
pub trait CiphertextPacker {
    fn pack(&self, params: &dyn LatticeParams, message: &[u8]) -> Poly;
    fn unpack(&self, params: &dyn LatticeParams, coeffs: &Poly) -> Vec<u8>;
}

/// Default packer: one message bit per coefficient, encoded at delta = q/2
/// at encryption time (packing itself stores the raw 0/1 coefficients).
#[derive(Clone, Debug, Default)]
pub struct BinaryPacker;

impl CiphertextPacker for BinaryPacker {
    fn pack(&self, params: &dyn LatticeParams, message: &[u8]) -> Poly {
        assert!(
            message.len() <= params.n(),
            "message longer than ring degree"
        );
        let mut coeffs = vec![0u64; params.n()];
        for (i, &bit) in message.iter().enumerate() {
            assert!(bit <= 1, "BinaryPacker takes bits, got {bit}");
            coeffs[i] = bit as u64;
        }
        Poly::new(coeffs, params.q())
    }

    fn unpack(&self, params: &dyn LatticeParams, coeffs: &Poly) -> Vec<u8> {
        debug_assert_eq!(coeffs.len(), params.n());
        coeffs.iter().map(|&c| c as u8).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_supported_sizes_validate() {
        for n in [1024, 2048, 4096] {
            let p = RlweParams::new(n);
            assert_eq!(p.n(), n);
            assert_eq!(p.delta(), RlweParams::Q / 2);
        }
    }

    #[test]
    fn packer_roundtrip() {
        let p = RlweParams::new(1024);
        let msg = vec![1u8, 0, 1, 1, 0, 1];
        let packed = BinaryPacker.pack(&p, &msg);
        let out = BinaryPacker.unpack(&p, &packed);
        assert_eq!(&out[..msg.len()], &msg[..]);
    }
}
