//! Polynomials over Z_q, represented as coefficient vectors of length N.
//! Element `i` is the coefficient of X^i. All values are kept reduced mod q.

use crate::modarith::{addmod, negmod, submod};
use std::ops::Index;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Poly {
    coeffs: Vec<u64>,
    q: u64,
}

impl Poly {
    pub fn new(coeffs: Vec<u64>, q: u64) -> Self {
        Self {
            coeffs: coeffs.iter().map(|c| c % q).collect(),
            q,
        }
    }
    pub fn zero(n: usize, q: u64) -> Self {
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
        let kk = ((k % q as i64) + q as i64) as u64 % q;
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
