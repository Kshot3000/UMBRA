//! Modular arithmetic over a prime field Z_q, with q < 2^31 so a product of
//! two residues fits comfortably in u128 (we use u128 anyway, which keeps
//! the code correct for any q < 2^64 and removes a whole class of overflow
//! reasoning from the reference build).
//!
//! On a GPU these operations become Barrett or Montgomery reduction inside
//! the NTT butterflies — see docs/ARCHITECTURE_CRITIQUE.md for why the CPU
//! reference deliberately does *not* do that: clarity first, speed later.

pub fn addmod(a: u64, b: u64, q: u64) -> u64 {
    // Widened to u128 like mulmod below: with q near 2^64 the plain
    // u64 sum a + b overflows (panic in debug, silent wrap in
    // release), breaking this module's stated q < 2^64 contract.
    let s = a as u128 + b as u128;
    if s >= q as u128 {
        (s - q as u128) as u64
    } else {
        s as u64
    }
}

pub fn submod(a: u64, b: u64, q: u64) -> u64 {
    if a >= b {
        a - b
    } else {
        // Same widening: a + q can overflow u64 when q is near 2^64.
        (a as u128 + q as u128 - b as u128) as u64
    }
}

pub fn mulmod(a: u64, b: u64, q: u64) -> u64 {
    ((a as u128 * b as u128) % q as u128) as u64
}

pub fn negmod(a: u64, q: u64) -> u64 {
    if a == 0 {
        0
    } else {
        q - a
    }
}

pub fn powmod(mut base: u64, mut exp: u64, q: u64) -> u64 {
    let mut acc = 1u64;
    base %= q;
    while exp > 0 {
        if exp & 1 == 1 {
            acc = mulmod(acc, base, q);
        }
        base = mulmod(base, base, q);
        exp >>= 1;
    }
    acc
}

/// Modular inverse via Fermat's little theorem (q is prime): a^(q-2).
pub fn invmod(a: u64, q: u64) -> u64 {
    assert!(a % q != 0, "0 has no inverse");
    powmod(a, q - 2, q)
}

/// Centre a residue into (-q/2, q/2] as a signed value. Noise is measured in
/// this representation: a coefficient of q-1 is really -1, not a huge error.
pub fn centred(a: u64, q: u64) -> i64 {
    let a = a % q;
    if a > q / 2 {
        // Widened to i128: for q in (2^63, 2^64) the plain i64
        // subtraction overflows (panic in debug; release only wraps to
        // the right answer by coincidence). The result always lies in
        // (-q/2, q/2], which fits i64 for any q < 2^64.
        (a as i128 - q as i128) as i64
    } else {
        a as i64
    }
}

/// Smallest primitive root of the prime q, found by factoring q-1 and
/// testing candidates. Only used at parameter-validation time (and in
/// tests), never in a hot loop.
pub fn find_primitive_root(q: u64) -> u64 {
    let phi = q - 1;
    // Factor phi by trial division (phi < 2^31 here, trivial).
    let mut factors = Vec::new();
    let mut n = phi;
    let mut p = 2u64;
    while (p as u128 * p as u128) <= n as u128 {
        if n % p == 0 {
            factors.push(p);
            while n % p == 0 {
                n /= p;
            }
        }
        p += 1;
    }
    if n > 1 {
        factors.push(n);
    }
    let mut g = 2u64;
    loop {
        if factors.iter().all(|&f| powmod(g, phi / f, q) != 1) {
            return g;
        }
        g += 1;
    }
}

/// Validate that `root` has exact multiplicative order `order` modulo q.
pub fn has_exact_order(root: u64, order: u64, q: u64) -> bool {
    if powmod(root, order, q) != 1 {
        return false;
    }
    // Check no proper divisor of `order` (order is a power of two in all
    // our uses) already gives 1.
    if order > 1 && powmod(root, order / 2, q) == 1 {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const Q: u64 = 998_244_353;

    #[test]
    fn add_sub_mul_roundtrip() {
        assert_eq!(addmod(Q - 1, 2, Q), 1);
        assert_eq!(submod(1, 2, Q), Q - 1);
        assert_eq!(mulmod(Q - 1, Q - 1, Q), 1);
        assert_eq!(mulmod(123_456, invmod(123_456, Q), Q), 1);
    }

    #[test]
    fn add_sub_near_u64_max_modulus() {
        // Regression: the module header promises correctness for any
        // q < 2^64. With a modulus near 2^64, a + b and a + q - b
        // overflow u64 (panic in debug, silent wrap in release).
        // Q_BIG itself need not be prime: add/sub only need a, b < q.
        const Q_BIG: u64 = u64::MAX - 58; // 2^64 - 59
        assert_eq!(addmod(Q_BIG - 1, Q_BIG - 1, Q_BIG), Q_BIG - 2);
        assert_eq!(addmod(Q_BIG - 1, 1, Q_BIG), 0);
        assert_eq!(submod(0, Q_BIG - 1, Q_BIG), 1);
        assert_eq!(submod(1, 2, Q_BIG), Q_BIG - 1);
        assert_eq!(submod(Q_BIG - 1, Q_BIG - 1, Q_BIG), 0);
    }

    #[test]
    fn centred_near_i64_boundary() {
        // Regression (same overflow class as add_sub_near_u64_max_modulus):
        // for q in (2^63, 2^64) and a in (q/2, 2^63), `a as i64 - q as i64`
        // overflows i64 — panic in debug builds; release wraps to the
        // correct value only by two's-complement coincidence. centred
        // needs no primality, so a composite q is a valid test input.
        const Q_BIG: u64 = (1u64 << 63) + 100;
        assert_eq!(centred(Q_BIG / 2 + 10, Q_BIG), -((Q_BIG / 2 - 10) as i64));
        assert_eq!(centred(Q_BIG - 1, Q_BIG), -1);
        assert_eq!(centred(5, Q_BIG), 5);
    }

    #[test]
    fn centred_values() {
        assert_eq!(centred(0, Q), 0);
        assert_eq!(centred(Q - 1, Q), -1);
        assert_eq!(centred(5, Q), 5);
    }

    #[test]
    fn primitive_root_of_ntt_prime() {
        // 998244353 = 119 * 2^23 + 1, and 3 is its smallest primitive root.
        let g = find_primitive_root(Q);
        assert_eq!(g, 3);
        assert!(has_exact_order(g, Q - 1, Q));
    }
}
