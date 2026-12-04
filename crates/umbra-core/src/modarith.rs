//! Modular arithmetic over a prime field Z_q, with q < 2^31 so a product of
//! two residues fits comfortably in u128 (we use u128 anyway, which keeps
//! the code correct for any q < 2^64 and removes a whole class of overflow
//! reasoning from the reference build).
//!
//! On a GPU these operations become Barrett or Montgomery reduction inside
//! the NTT butterflies — see docs/ARCHITECTURE_CRITIQUE.md for why the CPU
//! reference deliberately does *not* do that: clarity first, speed later.
//!
//! # Preconditions, enforced here
//!
//! Every function in this module documents its preconditions, and every
//! function now *checks* them (release-active): the modulus must be at
//! least 2 everywhere; the single-reduction operations (`addmod`,
//! `submod`, `negmod`) additionally require their operands to already
//! be residues (`a, b < q`) — they subtract or add `q` at most once, so
//! a non-residue input used to produce a silently wrong, still
//! unreduced result (or, in release builds, a wrapped one). The
//! fully-reducing operations (`mulmod`, `powmod`, `centred`) accept
//! any operand because they reduce with `%` first. `invmod` verifies
//! that its result actually inverts, so a composite modulus — for
//! which Fermat's little theorem does not apply — is rejected instead
//! of silently returning a non-inverse, and `find_primitive_root`
//! requires a prime modulus, without which "primitive root" is
//! meaningless. Before these gates, each of those failures was
//! probe-verified on main: wrong sums, release-mode wraps, a returned
//! "inverse" of 2 mod 4 (there is none), and a "primitive root" of 1.

/// The modulus contract shared by every operation in this module.
fn check_modulus(q: u64) {
    assert!(q >= 2, "modulus must be at least 2, got {q}");
}

/// The residue contract of the single-reduction operations.
fn check_residue(x: u64, q: u64, name: &str) {
    assert!(x < q, "{name} = {x} is not a residue modulo {q}");
}

/// Trial-division primality, exact for every `u64`. Only used by
/// `find_primitive_root`, which already factors `q - 1` by trial
/// division, so this adds no new cost class.
fn is_prime(q: u64) -> bool {
    if q < 2 {
        return false;
    }
    let mut p = 2u64;
    while (p as u128 * p as u128) <= q as u128 {
        if q % p == 0 {
            return false;
        }
        p += 1;
    }
    true
}

pub fn addmod(a: u64, b: u64, q: u64) -> u64 {
    check_modulus(q);
    check_residue(a, q, "addmod operand a");
    check_residue(b, q, "addmod operand b");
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
    check_modulus(q);
    check_residue(a, q, "submod operand a");
    check_residue(b, q, "submod operand b");
    if a >= b {
        a - b
    } else {
        // Same widening: a + q can overflow u64 when q is near 2^64.
        (a as u128 + q as u128 - b as u128) as u64
    }
}

pub fn mulmod(a: u64, b: u64, q: u64) -> u64 {
    // Fully reducing (`% q`), so any operands are accepted; only the
    // modulus itself is gated.
    check_modulus(q);
    ((a as u128 * b as u128) % q as u128) as u64
}

pub fn negmod(a: u64, q: u64) -> u64 {
    check_modulus(q);
    check_residue(a, q, "negmod operand");
    if a == 0 {
        0
    } else {
        q - a
    }
}

pub fn powmod(mut base: u64, mut exp: u64, q: u64) -> u64 {
    // The base is reduced with `% q` below, so any base is accepted;
    // only the modulus itself is gated.
    check_modulus(q);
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
/// The result is verified to actually invert `a`: with a composite
/// modulus Fermat does not apply and the power above is in general
/// *not* an inverse (probe-verified on main: `invmod(2, 4)` returned
/// 0 and `invmod(3, 6)` returned 3, neither of which inverts), so a
/// non-inverting result is a named panic, never a silent wrong answer.
pub fn invmod(a: u64, q: u64) -> u64 {
    check_modulus(q);
    assert!(a % q != 0, "0 has no inverse");
    let inv = powmod(a, q - 2, q);
    assert!(
        mulmod(a, inv, q) == 1,
        "{a} has no inverse modulo {q}: the modulus must be prime and a coprime to it"
    );
    inv
}

/// Centre a residue into (-q/2, q/2] as a signed value. Noise is measured in
/// this representation: a coefficient of q-1 is really -1, not a huge error.
pub fn centred(a: u64, q: u64) -> i64 {
    // Reduces with `% q` first, so any operand is accepted; only the
    // modulus itself is gated.
    check_modulus(q);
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
    check_modulus(q);
    assert!(
        is_prime(q),
        "find_primitive_root requires a prime modulus, got {q}"
    );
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
    check_modulus(q);
    check_residue(root, q, "root");
    assert!(order >= 1, "order must be at least 1, got {order}");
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
    #[should_panic(expected = "modulus must be at least 2")]
    fn addmod_rejects_zero_modulus() {
        // On main this was a bare remainder-by-zero / wrap, naming nothing.
        let _ = addmod(0, 0, 0);
    }

    #[test]
    #[should_panic(expected = "modulus must be at least 2")]
    fn mulmod_rejects_unit_modulus() {
        // q = 1 silently collapsed every product to 0 on main.
        let _ = mulmod(5, 5, 1);
    }

    #[test]
    #[should_panic(expected = "is not a residue modulo")]
    fn addmod_rejects_non_residue_operand() {
        // Probe-verified on main: addmod(2Q-1, 2Q-1, Q) returned 3Q-2,
        // a silently wrong, still-unreduced "residue".
        let _ = addmod(2 * Q - 1, 2 * Q - 1, Q);
    }

    #[test]
    #[should_panic(expected = "is not a residue modulo")]
    fn submod_rejects_non_residue_operand() {
        // Probe-verified on main: bare overflow panic in debug, a
        // wrapped garbage value in release.
        let _ = submod(0, 2 * Q - 1, Q);
    }

    #[test]
    #[should_panic(expected = "is not a residue modulo")]
    fn negmod_rejects_non_residue_operand() {
        // Probe-verified on main: negmod(Q+1, Q) overflow-panicked in
        // debug and returned u64::MAX in release.
        let _ = negmod(Q + 1, Q);
    }

    #[test]
    #[should_panic(expected = "has no inverse modulo")]
    fn invmod_rejects_composite_modulus() {
        // Probe-verified on main: invmod(2, 4) returned 0 and
        // invmod(3, 6) returned 3 — neither inverts its input.
        let _ = invmod(2, 4);
    }

    #[test]
    #[should_panic(expected = "modulus must be at least 2")]
    fn invmod_rejects_unit_modulus() {
        // On main, q = 1 died with the misleading "0 has no inverse"
        // (every a reduces to 0 mod 1); the modulus is the defect.
        let _ = invmod(2, 1);
    }

    #[test]
    #[should_panic(expected = "order must be at least 1")]
    fn has_exact_order_rejects_zero_order() {
        // Probe-verified on main: order 0 returned true vacuously.
        let _ = has_exact_order(2, 0, Q);
    }

    #[test]
    #[should_panic(expected = "requires a prime modulus")]
    fn find_primitive_root_rejects_composite() {
        // Probe-verified on main: find_primitive_root(15) returned 2,
        // and find_primitive_root(1) and (4) returned 2 as well —
        // none of those moduli has a primitive root in this sense.
        let _ = find_primitive_root(15);
    }

    #[test]
    fn fully_reducing_ops_still_accept_any_operand() {
        // mulmod / powmod / centred reduce with `% q` by design; the
        // gates must not narrow that contract, only the modulus one.
        assert_eq!(mulmod(2 * Q + 3, 4, Q), 12);
        assert_eq!(powmod(2 * Q + 3, 2, Q), 9);
        assert_eq!(centred(2 * Q + 5, Q), 5);
        assert_eq!(invmod(2 * Q + 123_456, Q), invmod(123_456, Q));
    }

    #[test]
    fn primitive_root_of_ntt_prime() {
        // 998244353 = 119 * 2^23 + 1, and 3 is its smallest primitive root.
        let g = find_primitive_root(Q);
        assert_eq!(g, 3);
        assert!(has_exact_order(g, Q - 1, Q));
    }
}
