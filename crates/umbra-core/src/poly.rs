//! Polynomials over Z_q, represented as coefficient vectors of length N.
//! Element `i` is the coefficient of X^i. All values are kept reduced mod q.

use crate::modarith::{addmod, negmod, submod};
use std::ops::Index;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Poly {
    coeffs: Vec<u64>,
    q: u64,
}

/// The modulus is the one value every Poly operation trusts, and the
/// constructors are the only entry points (the fields are private, and
/// the internal struct literals in the ops below inherit an already
/// gated q). Judge it here, once:
/// - q = 0 made `new` die with a bare `%`-by-zero arithmetic panic that
///   named no precondition, while `zero` constructed fine and poisoned
///   whatever ran next (addmod with q = 0 returns unreduced sums,
///   mulmod panics).
/// - q = 1 is the zero ring: `new` silently reduced EVERY coefficient
///   to 0, destroying the caller's polynomial with no error anywhere.
/// Any q >= 2 is a legitimate ring for the operations in this module —
/// primality and NTT-friendliness are the parameter layer's business
/// (RlweParams::validate), not the foundation type's.
fn check_modulus(q: u64) {
    assert!(q >= 2, "Poly modulus must be at least 2, got {q}");
}

impl Poly {
    pub fn new(coeffs: Vec<u64>, q: u64) -> Self {
        check_modulus(q);
        Self {
            coeffs: coeffs.iter().map(|c| c % q).collect(),
            q,
        }
    }
    pub fn zero(n: usize, q: u64) -> Self {
        check_modulus(q);
        Self {
            coeffs: vec![0; n],
            q,
        }
    }
    pub fn len(&self) -> usize {
        self.coeffs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.coeffs.is_empty()
    }
    pub fn q(&self) -> u64 {
        self.q
    }
    pub fn as_slice(&self) -> &[u64] {
        &self.coeffs
    }
    pub fn iter(&self) -> std::slice::Iter<'_, u64> {
        self.coeffs.iter()
    }

    fn check_compat(&self, other: &Poly) {
        assert_eq!(self.len(), other.len(), "degree mismatch");
        assert_eq!(self.q, other.q, "modulus mismatch");
    }

    pub fn add(&self, other: &Poly) -> Poly {
        self.check_compat(other);
        Poly {
            coeffs: self
                .coeffs
                .iter()
                .zip(&other.coeffs)
                .map(|(&a, &b)| addmod(a, b, self.q))
                .collect(),
            q: self.q,
        }
    }

    pub fn sub(&self, other: &Poly) -> Poly {
        self.check_compat(other);
        Poly {
            coeffs: self
                .coeffs
                .iter()
                .zip(&other.coeffs)
                .map(|(&a, &b)| submod(a, b, self.q))
                .collect(),
            q: self.q,
        }
    }

    pub fn neg(&self) -> Poly {
        Poly {
            coeffs: self.coeffs.iter().map(|&a| negmod(a, self.q)).collect(),
            q: self.q,
        }
    }

    /// Multiply every coefficient by a (possibly negative) small scalar.
    /// Noise note: this scales the error by exactly the same factor, which
    /// is why scalar multiplication is "cheap but not free" in FHE.
    pub fn scalar_mul(&self, k: i64) -> Poly {
        let q = self.q;
        // Reduce k in i128: the previous `q as i64` reinterpretation was
        // negative for q >= 2^63, so k was reduced modulo the wrong
        // number (scalar 100 became 41 at q = 2^64 - 59), and for q in
        // (2^62, 2^63) the `(k % q) + q` step could overflow i64. i128
        // holds every u64 modulus and every i64 scalar exactly, so
        // rem_euclid is the true reduction for any gated q.
        let kk = (k as i128).rem_euclid(q as i128) as u64;
        Poly {
            coeffs: self
                .coeffs
                .iter()
                .map(|&a| crate::modarith::mulmod(a, kk, q))
                .collect(),
            q,
        }
    }
}

impl Index<usize> for Poly {
    type Output = u64;
    fn index(&self, i: usize) -> &u64 {
        &self.coeffs[i]
    }
}

/// Naive O(N^2) negacyclic multiplication: ordinary convolution, then fold
/// every term with degree >= N back with a sign flip, because X^N = -1 in
/// R_q. This is the ground truth every fast method is tested against.
pub fn mul_naive_negacyclic(a: &Poly, b: &Poly) -> Poly {
    a.check_compat(b);
    let n = a.len();
    let q = a.q;
    let mut out = vec![0u64; n];
    for i in 0..n {
        if a[i] == 0 {
            continue;
        }
        for j in 0..n {
            if b[j] == 0 {
                continue;
            }
            let prod = crate::modarith::mulmod(a[i], b[j], q);
            let idx = i + j;
            if idx < n {
                out[idx] = addmod(out[idx], prod, q);
            } else {
                // X^(n + k) = X^k * X^N = -X^k
                out[idx - n] = submod(out[idx - n], prod, q);
            }
        }
    }
    Poly { coeffs: out, q }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn naive_mul_by_x_is_rotation_with_sign() {
        // X * (1 + 2X + ... ) : multiplying by X rotates coefficients and
        // negates the wrapped term. A minimal check of the X^N = -1 fold.
        let q = RlweQ::Q;
        let n = 8;
        let a = Poly::new((0..n as u64).collect(), q);
        let mut x = vec![0u64; n];
        x[1] = 1;
        let x = Poly::new(x, q);
        let got = mul_naive_negacyclic(&a, &x);
        // expected: -a_{n-1}, a_0, a_1, ..., a_{n-2}
        assert_eq!(got[0], q - (n as u64 - 1));
        for i in 1..n {
            assert_eq!(got[i], (i - 1) as u64);
        }
    }

    #[test]
    #[should_panic(expected = "modulus must be at least 2")]
    fn new_rejects_zero_modulus() {
        // Previously: bare arithmetic panic (% by zero) with no message
        // naming the actual precondition.
        let _ = Poly::new(vec![1, 2, 3], 0);
    }

    #[test]
    #[should_panic(expected = "modulus must be at least 2")]
    fn new_rejects_unit_modulus() {
        // Previously SILENT: q = 1 is the zero ring, so every coefficient
        // was reduced to 0 — the polynomial the caller built was destroyed
        // with no error anywhere.
        let _ = Poly::new(vec![1, 2, 3], 1);
    }

    #[test]
    #[should_panic(expected = "modulus must be at least 2")]
    fn zero_rejects_zero_modulus() {
        // Previously: construction succeeded and the poisoned modulus
        // surfaced (or silently didn't) in whatever operation came next —
        // addmod with q = 0 returns unreduced sums, mulmod panics.
        let _ = Poly::zero(4, 0);
    }

    #[test]
    #[should_panic(expected = "modulus must be at least 2")]
    fn zero_rejects_unit_modulus() {
        let _ = Poly::zero(4, 1);
    }

    #[test]
    fn smallest_ring_still_works() {
        // Positive control: q = 2 is a legitimate (if tiny) ring and the
        // gate must not over-reject it.
        let p = Poly::new(vec![0, 1, 2, 3], 2);
        assert_eq!(p.as_slice(), &[0, 1, 0, 1]);
        let z = Poly::zero(3, 2);
        assert_eq!(z.as_slice(), &[0, 0, 0]);
    }

    #[test]
    fn scalar_mul_is_exact_for_moduli_above_i64() {
        // Previously: scalar_mul reduced k through `q as i64`, which is
        // negative for q >= 2^63 — the reduced scalar was garbage (and
        // for q in (2^62, 2^63) the `(k % q) + q` step could overflow
        // i64). Q_BIG itself need not be prime: scalar_mul only needs
        // the ring operations, which modarith keeps correct for any
        // q < 2^64.
        const Q_BIG: u64 = u64::MAX - 58; // 2^64 - 59
        let p = Poly::new(vec![5, 7], Q_BIG);
        assert_eq!(p.scalar_mul(3).as_slice(), &[15, 21]);
        assert_eq!(p.scalar_mul(-1).as_slice(), &[Q_BIG - 5, Q_BIG - 7]);
        assert_eq!(p.scalar_mul(0).as_slice(), &[0, 0]);
        // The discriminating case: |k| >= |q as i64| (= 59 here). The old
        // reduction divided k by the *reinterpreted* modulus first, so
        // scalar_mul(100) reduced the scalar to 41 before multiplying.
        let one = Poly::new(vec![1, 2], Q_BIG);
        assert_eq!(one.scalar_mul(100).as_slice(), &[100, 200]);
    }

    #[test]
    fn scalar_mul_is_exact_below_i64_max() {
        // q in (2^62, 2^63): the old `(k % q) + q` step overflowed i64
        // for k close to q (panic in debug; in release the wrapped bits
        // happened to round-trip). k = q - 1 must reduce to itself.
        const Q_MID: u64 = (1u64 << 62) + 57;
        let one = Poly::new(vec![1], Q_MID);
        assert_eq!(
            one.scalar_mul((Q_MID - 1) as i64).as_slice(),
            &[Q_MID - 1]
        );
        assert_eq!(one.scalar_mul(-1).as_slice(), &[Q_MID - 1]);
    }

    #[test]
    fn add_sub_are_inverses() {
        let q = RlweQ::Q;
        let mut rng = Rng::from_seed(9);
        let a = Poly::new((0..1024).map(|_| rng.uniform_mod(q)).collect(), q);
        let b = Poly::new((0..1024).map(|_| rng.uniform_mod(q)).collect(), q);
        assert_eq!(a.add(&b).sub(&b), a);
    }

    // Local alias so the tests above read cleanly.
    struct RlweQ;
    impl RlweQ {
        const Q: u64 = 998_244_353;
    }
}
