//! Arithmetic modulo `Q`, and the transform behind the fast path.
//!
//! Two implementations of the same ring live in this crate. This one is fast
//! and lays eight polynomials side by side so that the compiler can use vector
//! instructions. The other, in `check.rs`, is the short sum a contract runs.
//! They agree because the arithmetic is exact: there is one right answer, and
//! no rounding for two machines to disagree about.

use crate::params::{N, Q};

pub const Q64: u64 = Q as u64;
const TWO_Q: u32 = 2 * Q;

pub fn add(a: u32, b: u32) -> u32 {
    let s = a + b;
    if s >= Q {
        s - Q
    } else {
        s
    }
}

pub fn sub(a: u32, b: u32) -> u32 {
    if a >= b {
        a - b
    } else {
        a + Q - b
    }
}

pub fn neg(a: u32) -> u32 {
    if a == 0 {
        0
    } else {
        Q - a
    }
}

pub fn mul(a: u32, b: u32) -> u32 {
    (a as u64 * b as u64 % Q64) as u32
}

pub fn pow(base: u32, mut exp: u64) -> u32 {
    let mut acc = 1;
    let mut base = base % Q;
    while exp > 0 {
        if exp & 1 == 1 {
            acc = mul(acc, base);
        }
        base = mul(base, base);
        exp >>= 1;
    }
    acc
}

pub fn inv(a: u32) -> u32 {
    assert!(a % Q != 0, "0 has no inverse");
    pow(a, Q64 - 2)
}

/// A signed number as a residue.
pub fn from_signed(x: i64) -> u32 {
    x.rem_euclid(Q64 as i64) as u32
}

/// The residue nearest zero: in `[-(Q-1)/2, (Q-1)/2]`.
pub fn centred(a: u32) -> i32 {
    if a > Q / 2 {
        a as i32 - Q as i32
    } else {
        a as i32
    }
}

/// `3` generates the multiplicative group, so this has order exactly `2N`.
pub fn psi() -> u32 {
    pow(3, (Q64 - 1) / (2 * N as u64))
}

/// A constant factor with its Shoup quotient, `floor(w * 2^32 / Q)`.
#[derive(Clone, Copy, Default)]
struct Factor {
    w: u32,
    quot: u32,
}

impl Factor {
    fn new(w: u32) -> Self {
        Factor {
            w,
            quot: (((w as u64) << 32) / Q64) as u32,
        }
    }

    /// `x * w mod Q`, in `[0, 2Q)`, for any `x`.
    #[inline(always)]
    fn mul(self, x: u32) -> u32 {
        let hi = ((x as u64 * self.quot as u64) >> 32) as u32;
        x.wrapping_mul(self.w).wrapping_sub(hi.wrapping_mul(Q))
    }
}

#[inline(always)]
fn trim(x: u32, m: u32) -> u32 {
    // `min` compiles to one vector instruction, a branch would not.
    x.min(x.wrapping_sub(m))
}

/// Tables for the negacyclic transform of size `N`.
pub struct Ntt {
    forward: [Factor; N],
    inverse: [Factor; N],
    scale: Factor,
    /// Where the transform puts the evaluation at `psi^(2k+1)`.
    pub place: [u16; N],
}

impl Default for Ntt {
    fn default() -> Self {
        Self::new()
    }
}

impl Ntt {
    pub fn new() -> Self {
        let bits = N.trailing_zeros();
        let rev = |i: usize| (i as u32).reverse_bits() as usize >> (32 - bits);
        let psi = psi();
        let psi_inv = inv(psi);
        let mut t = Ntt {
            forward: [Factor::default(); N],
            inverse: [Factor::default(); N],
            scale: Factor::new(inv(N as u32)),
            place: [0; N],
        };
        for i in 0..N {
            t.forward[i] = Factor::new(pow(psi, rev(i) as u64));
            t.inverse[i] = Factor::new(pow(psi_inv, rev(i) as u64));
            t.place[i] = rev(i) as u16;
        }
        t
    }

    /// `W` transforms at once. Input below `4Q`, output below `Q`.
    #[inline(always)]
    pub fn forward<const W: usize>(&self, a: &mut [[u32; W]; N]) {
        let mut half = N / 2;
        let mut groups = 1;
        while half > 0 {
            for g in 0..groups {
                let f = self.forward[groups + g];
                let (lo, hi) = a[2 * g * half..2 * (g + 1) * half].split_at_mut(half);
                for (x, y) in lo.iter_mut().zip(hi) {
                    for l in 0..W {
                        let u = trim(x[l], TWO_Q);
                        let v = f.mul(y[l]);
                        x[l] = u + v;
                        y[l] = u + TWO_Q - v;
                    }
                }
            }
            half /= 2;
            groups *= 2;
        }
        for x in a.iter_mut() {
            for v in x.iter_mut() {
                *v = trim(trim(*v, TWO_Q), Q);
            }
        }
    }

    /// The way back. Input below `2Q`, output below `Q`.
    #[inline(always)]
    pub fn inverse<const W: usize>(&self, a: &mut [[u32; W]; N]) {
        let mut half = 1;
        let mut groups = N / 2;
        while groups > 0 {
            for g in 0..groups {
                let f = self.inverse[groups + g];
                let (lo, hi) = a[2 * g * half..2 * (g + 1) * half].split_at_mut(half);
                for (x, y) in lo.iter_mut().zip(hi) {
                    for l in 0..W {
                        let u = x[l];
                        let v = y[l];
                        x[l] = trim(u + v, TWO_Q);
                        y[l] = f.mul(u + TWO_Q - v);
                    }
                }
            }
            half *= 2;
            groups /= 2;
        }
        for x in a.iter_mut() {
            for v in x.iter_mut() {
                *v = trim(self.scale.mul(*v), Q);
            }
        }
    }
}

const fn neg_q_inv() -> u32 {
    // Newton's iteration for Q^-1 mod 2^32, then negated.
    let mut x: u32 = 1;
    let mut i = 0;
    while i < 5 {
        x = x.wrapping_mul(2u32.wrapping_sub(Q.wrapping_mul(x)));
        i += 1;
    }
    x.wrapping_neg()
}

/// `a * 2^32 mod Q`: the form `reduce_sum` expects one factor in.
pub fn to_mont(a: u32) -> u32 {
    (((a as u64) << 32) % Q64) as u32
}

/// `x / 2^32 mod Q`, below `2Q`, for `x` up to `8 (Q-1)^2`.
#[inline(always)]
pub fn reduce_sum(x: u64) -> u32 {
    const TOP: u64 = Q64 << 32;
    let x = x.min(x.wrapping_sub(TOP));
    let m = (x as u32).wrapping_mul(neg_q_inv());
    ((x + m as u64 * Q64) >> 32) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbra_core::modarith;
    use umbra_core::poly::{mul_naive_negacyclic, Poly};
    use umbra_core::sampler::{ChaCha20Rng, RandomSource};

    fn random_poly(rng: &mut ChaCha20Rng) -> Vec<u32> {
        (0..N).map(|_| rng.next_below(Q64) as u32).collect()
    }

    #[test]
    fn agrees_with_umbra_core() {
        let mut rng = ChaCha20Rng::from_key([1; 32], 0);
        for _ in 0..1000 {
            let (a, b) = (rng.next_below(Q64) as u32, rng.next_below(Q64) as u32);
            let (x, y) = (a as u64, b as u64);
            assert_eq!(add(a, b) as u64, modarith::addmod(x, y, Q64));
            assert_eq!(sub(a, b) as u64, modarith::submod(x, y, Q64));
            assert_eq!(mul(a, b) as u64, modarith::mulmod(x, y, Q64));
            assert_eq!(centred(a) as i64, modarith::centred(x, Q64));
        }
        assert!(modarith::has_exact_order(psi() as u64, 2 * N as u64, Q64));
    }

    #[test]
    fn products_match_the_schoolbook() {
        let mut rng = ChaCha20Rng::from_key([2; 32], 0);
        let t = Ntt::new();
        let (p, r) = (random_poly(&mut rng), random_poly(&mut rng));
        let mut x: Box<[[u32; 2]; N]> = Box::new([[0; 2]; N]);
        for i in 0..N {
            x[i] = [p[i], r[i]];
        }
        t.forward(&mut x);
        // The documented order: evaluation at psi^(2k+1) sits at place[k].
        for k in [0usize, 1, 5, 511] {
            let at = pow(psi(), 2 * k as u64 + 1);
            let want = p.iter().rev().fold(0, |acc, &c| add(mul(acc, at), c));
            assert_eq!(x[t.place[k] as usize][0], want);
        }
        let mut y: Box<[[u32; 1]; N]> = Box::new([[0]; N]);
        for i in 0..N {
            y[i][0] = reduce_sum(x[i][0] as u64 * to_mont(x[i][1]) as u64);
        }
        t.inverse(&mut y);
        let wide = |v: &[u32]| Poly::new(v.iter().map(|&c| c as u64).collect(), Q64);
        let want = mul_naive_negacyclic(&wide(&p), &wide(&r));
        assert!((0..N).all(|i| y[i][0] as u64 == want.as_slice()[i]));
    }

    #[test]
    fn the_largest_sum_reduces() {
        let top = (Q64 - 1) * (Q64 - 1) * 8;
        let r = inv(to_mont(1));
        for x in [0, 1, Q64 << 32, (Q64 << 32) - 1, top, top - 1] {
            let got = reduce_sum(x);
            assert!(got < 2 * Q);
            assert_eq!(got % Q, mul((x % Q64) as u32, r));
        }
    }
}
