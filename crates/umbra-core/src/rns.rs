//! RNS limbs (U5 step 2): multiple ~30-bit NTT-prime limbs with CRT
//! recombination, keeping the single-limb path as the v1 special case.
//!
//! The second limb is q2 = 897581057 = 107 * 2^23 + 1, primitive root 3.
//! Its primality, the 2N | q2-1 divisibility at every supported N, and
//! the twist root's exact order are verified by tests in this module —
//! never taken on faith. CRT recombination is exact integer arithmetic
//! (Garner, u128 intermediates); a recombined product is congruent to
//! the single-limb reference product modulo each limb, which is the
//! correctness gate.
//!
//! Honest scope: this module is representation + exact multiplication.
//! Encryption over the combined modulus, and any security label for a
//! multi-limb set, belong to the estimator step (U5 step 3) — until
//! then every set stays labelled a teaching set.

use crate::modarith::invmod;
use crate::params::{LatticeParams, NttBackend, ParamSet, RlweParams};
use crate::poly::Poly;

/// A multi-limb parameter configuration: one `RlweParams` per limb.
#[derive(Clone, Debug)]
pub struct RnsParams {
    pub limbs: Vec<RlweParams>,
    /// Mixed-radix inverses: inv[j] = (prod_{i<j} q_i)^{-1} mod q_j.
    mixed_radix_invs: Vec<u64>,
    /// Content-addressed id of the configuration (hash of the limb set ids).
    pub id: u64,
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

impl RnsParams {
    pub fn new(limbs: Vec<RlweParams>) -> Self {
        assert!(!limbs.is_empty(), "RNS needs at least one limb");
        let n = limbs[0].n();
        assert!(
            limbs.iter().all(|p| p.n() == n),
            "RNS limbs must share the ring degree"
        );
        // Garner recombination is only valid over pairwise coprime
        // moduli: the mixed-radix inverse of the partial product
        // modulo q_j exists iff gcd(prod_{i<j} q_i, q_j) == 1.
        // Without this check a duplicated limb surfaces as a
        // misleading "0 has no inverse" panic inside `invmod`, and
        // distinct-but-non-coprime limbs are accepted silently and
        // recombine to wrong values.
        for i in 0..limbs.len() {
            for j in (i + 1)..limbs.len() {
                let g = gcd(limbs[i].q(), limbs[j].q());
                assert!(
                    g == 1,
                    "RNS limb moduli must be pairwise coprime: \
                     limbs {i} and {j} share factor {g}"
                );
            }
        }
        // Every limb must validate on its own terms before it is
        // trusted as part of a configuration. `RlweParams` fields are
        // public and backends rebuild instances by struct literal
        // (CpuNtt, the CUDA prep path), so a limb can arrive with its
        // modulus, root or sigma desynced from the parameter set it
        // claims to belong to. Without this gate the configuration id
        // below hashes the limb's *set* id — vouching for a set the
        // limb does not actually carry — and `rns_poly_mul` hands the
        // desynced limb straight to a backend. The coprime check runs
        // first so a duplicated/noncoprime pair is still named for
        // that defect, not for a limb's internal desync.
        for limb in &limbs {
            limb.validate();
        }
        // The combined modulus is handed out as a u64
        // (`combined_modulus`, `crt_combine`, the recombined Poly's
        // modulus). A configuration whose product overflows u64 must
        // be refused here, at construction — not left to panic at
        // first recombination, or worse, to wrap a residue into the
        // wrong ring.
        let combined: u128 = limbs.iter().map(|p| p.q() as u128).product();
        assert!(
            combined <= u64::MAX as u128,
            "RNS combined modulus does not fit u64: \
             product of limb moduli is {combined}"
        );
        let mut mixed_radix_invs = Vec::with_capacity(limbs.len());
        let mut prod: u128 = 1;
        for p in &limbs {
            let q = p.q() as u128;
            mixed_radix_invs.push(invmod((prod % q) as u64, p.q()));
            prod *= q;
        }
        let mut h: u64 = 14_695_981_039_346_656_037;
        for p in &limbs {
            for &b in &p.set_id().to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(1_099_511_628_211);
            }
        }
        Self {
            limbs,
            mixed_radix_invs,
            id: h,
        }
    }

    /// The (v1, v2) two-limb configuration at degree `n`.
    pub fn pair(n: usize) -> Self {
        Self::new(vec![
            RlweParams::new(n),
            RlweParams::with_set(n, ParamSet::v2()),
        ])
    }

    pub fn n(&self) -> usize {
        self.limbs[0].n()
    }

    /// Combined modulus Q = prod q_i. `RnsParams::new` refuses any
    /// configuration whose product does not fit u64, so the expect
    /// below is a construction invariant, not an input assumption.
    pub fn combined_modulus(&self) -> u64 {
        self.limbs.iter().fold(1u64, |acc, p| {
            acc.checked_mul(p.q()).expect("combined modulus fits u64")
        })
    }
}

/// A polynomial in RNS form: one residue polynomial per limb.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RnsPoly {
    pub limbs: Vec<Poly>,
}

impl RnsPoly {
    /// Split a polynomial into residues modulo each limb.
    pub fn from_poly(params: &RnsParams, p: &Poly) -> Self {
        let limbs = params
            .limbs
            .iter()
            .map(|lp| {
                Poly::new(
                    p.iter().map(|&c| c % lp.q()).collect(),
                    lp.q(),
                )
            })
            .collect();
        Self { limbs }
    }

    /// CRT recombination (iterative Garner, u128 intermediates) to a
    /// single polynomial modulo Q = prod q_i.
    pub fn crt_combine(&self, params: &RnsParams) -> Poly {
        assert_eq!(
            self.limbs.len(),
            params.limbs.len(),
            "RNS poly limb count must match params"
        );
        for (j, limb) in self.limbs.iter().enumerate() {
            assert_eq!(
                limb.q(),
                params.limbs[j].q(),
                "limb {j} modulus mismatch: poly is over {} but params limb is over {}",
                limb.q(),
                params.limbs[j].q()
            );
            assert_eq!(
                limb.len(),
                params.n(),
                "limb {j} length mismatch: poly has {} coefficients, ring degree is {}",
                limb.len(),
                params.n()
            );
        }
        let n = params.n();
        let q_combined = params.combined_modulus() as u128;
        let mut out = vec![0u64; n];
        for i in 0..n {
            let mut x: u128 = self.limbs[0][i] as u128;
            let mut m: u128 = params.limbs[0].q() as u128;
            for j in 1..params.limbs.len() {
                let qj = params.limbs[j].q() as u128;
                let rj = self.limbs[j][i] as u128;
                // t = ((rj - x) * inv_j) mod qj, then x += m * t, m *= qj.
                let diff = (rj + qj - (x % qj)) % qj;
                let t = (diff * params.mixed_radix_invs[j] as u128) % qj;
                x += m * t;
                m *= qj;
            }
            out[i] = (x % q_combined) as u64;
        }
        Poly::new(out, params.combined_modulus())
    }
}

/// RNS polynomial multiplication: per-limb products through any
/// backend, kept in RNS form (recombination is the caller's step, so
/// a chain of products never pays CRT until it needs to).
pub fn rns_poly_mul<B: NttBackend>(
    params: &RnsParams,
    backend: &B,
    x: &RnsPoly,
    y: &RnsPoly,
) -> RnsPoly {
    assert_eq!(x.limbs.len(), params.limbs.len());
    assert_eq!(y.limbs.len(), params.limbs.len());
    for (j, lp) in params.limbs.iter().enumerate() {
        assert_eq!(x.limbs[j].q(), lp.q(), "x limb {j} modulus mismatch");
        assert_eq!(y.limbs[j].q(), lp.q(), "y limb {j} modulus mismatch");
        assert_eq!(x.limbs[j].len(), lp.n(), "x limb {j} length mismatch");
        assert_eq!(y.limbs[j].len(), lp.n(), "y limb {j} length mismatch");
    }
    let limbs = params
        .limbs
        .iter()
        .enumerate()
        .map(|(j, lp)| backend.poly_mul(lp, &x.limbs[j], &y.limbs[j]))
        .collect();
    RnsPoly { limbs }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modarith::{has_exact_order, mulmod};
    use crate::ntt::{negacyclic_twist_root, CpuNtt};
    use crate::poly::mul_naive_negacyclic;
    use crate::rlwe::{decrypt, encrypt, keygen};
    use crate::rng::Rng;

    const SEED: u64 = 0x00DB_1ADE_0000_0006;

    /// Deterministic Miller–Rabin for 32-bit integers (bases 2, 7, 61).
    fn is_prime_32(n: u64) -> bool {
        if n < 2 {
            return false;
        }
        for p in [2u64, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37] {
            if n % p == 0 {
                return n == p;
            }
        }
        let d = n - 1;
        let s = d.trailing_zeros();
        let d = d >> s;
        for a in [2u64, 7, 61] {
            let mut x = crate::modarith::powmod(a % n, d, n);
            if x == 1 || x == n - 1 {
                continue;
            }
            let mut composite = true;
            for _ in 1..s {
                x = mulmod(x, x, n);
                if x == n - 1 {
                    composite = false;
                    break;
                }
            }
            if composite {
                return false;
            }
        }
        true
    }

    #[test]
    fn second_prime_is_real() {
        let q2 = RlweParams::Q2;
        assert!(is_prime_32(q2), "q2 must be prime");
        assert_eq!(q2, 897_581_057);
        assert_eq!(q2 - 1, 107 * (1 << 23));
        for n in [1024usize, 2048, 4096] {
            assert_eq!((q2 - 1) % (2 * n as u64), 0, "2N must divide q2-1 at N={n}");
            // Construction validates the twist root's exact order.
            let p = RlweParams::with_set(n, ParamSet::v2());
            let psi = negacyclic_twist_root(&p);
            assert!(has_exact_order(psi, 2 * n as u64, q2));
        }
        assert_ne!(ParamSet::v1().id, ParamSet::v2().id, "set ids must differ");
    }

    #[test]
    fn crt_roundtrip_is_exact() {
        let params = RnsParams::pair(1024);
        let mut rng = Rng::from_seed(SEED);
        for _ in 0..100 {
            let r1 = rng.uniform_mod(params.limbs[0].q());
            let r2 = rng.uniform_mod(params.limbs[1].q());
            // Single-coefficient residues, embedded in full-length limb
            // polynomials: combine must recover both residues exactly.
            let mut limb1 = vec![0u64; 1024];
            let mut limb2 = vec![0u64; 1024];
            limb1[0] = r1;
            limb2[0] = r2;
            let rns = RnsPoly {
                limbs: vec![
                    Poly::new(limb1, params.limbs[0].q()),
                    Poly::new(limb2, params.limbs[1].q()),
                ],
            };
            let combined = rns.crt_combine(&params);
            assert_eq!(combined[0] % params.limbs[0].q(), r1);
            assert_eq!(combined[0] % params.limbs[1].q(), r2);
        }
        // Full random-polynomial roundtrip: combine then reduce == input residues.
        let mut rng = Rng::from_seed(SEED ^ 0xC77);
        let q1 = params.limbs[0].q();
        let p = Poly::new(
            (0..1024).map(|_| rng.uniform_mod(q1)).collect(),
            q1,
        );
        let rns = RnsPoly::from_poly(&params, &p);
        let back = rns.crt_combine(&params);
        for i in 0..1024 {
            assert_eq!(back[i] % q1, p[i], "coefficient {i} mod q1");
            assert_eq!(back[i] % params.limbs[1].q(), p[i] % params.limbs[1].q(), "coefficient {i} mod q2");
        }
    }

    #[test]
    fn rns_product_matches_single_limb_references() {
        // The step-2 gate: recombined RNS product == the single-limb CPU
        // reference product modulo each limb, at every supported N, on
        // the ntt.rs known-answer patterns.
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0x9A5);
        for n in [1024usize, 2048, 4096] {
            let params = RnsParams::pair(n);
            for pattern in 0..2 {
                let (a, b) = if pattern == 0 {
                    // Uniform random.
                    (
                        Poly::new((0..n).map(|_| rng.uniform_mod(params.limbs[0].q())).collect(), params.limbs[0].q()),
                        Poly::new((0..n).map(|_| rng.uniform_mod(params.limbs[0].q())).collect(), params.limbs[0].q()),
                    )
                } else {
                    // Small coefficients.
                    (
                        Poly::new((0..n).map(|_| rng.next_below(4)).collect(), params.limbs[0].q()),
                        Poly::new((0..n).map(|_| rng.next_below(4)).collect(), params.limbs[0].q()),
                    )
                };
                let ra = RnsPoly::from_poly(&params, &a);
                let rb = RnsPoly::from_poly(&params, &b);
                let prod = rns_poly_mul(&params, &backend, &ra, &rb);
                let combined = prod.crt_combine(&params);
                for (j, lp) in params.limbs.iter().enumerate() {
                    let expected = backend.poly_mul(lp, &ra.limbs[j], &rb.limbs[j]);
                    for i in 0..n {
                        assert_eq!(
                            combined[i] % lp.q(),
                            expected[i],
                            "N={n} pattern={pattern} limb={j} coeff={i}"
                        );
                    }
                    // Cross-check against the naive negacyclic product mod q_j.
                    let naive = mul_naive_negacyclic(&ra.limbs[j], &rb.limbs[j]);
                    assert_eq!(expected, naive, "N={n} limb={j}: backend vs naive");
                }
            }
        }
    }

    /// Build an `RlweParams` with an arbitrary modulus through the
    /// public fields, bypassing `validate()` — the construction path
    /// any downstream user of the pub API can take, and the one
    /// `RnsParams::new` must defend against.
    fn unchecked_params(n: usize, q: u64) -> RlweParams {
        RlweParams {
            n,
            q,
            primitive_root: 3,
            sigma: 3.2,
            set: ParamSet::v1(),
        }
    }

    #[test]
    #[should_panic(expected = "pairwise coprime")]
    fn duplicate_limbs_are_rejected_by_name() {
        // The same prime twice: Garner has no valid mixed-radix
        // inverse for the second limb. Before the fix this surfaced
        // only as invmod's misleading "0 has no inverse" panic.
        let _ = RnsParams::new(vec![RlweParams::new(1024), RlweParams::new(1024)]);
    }

    #[test]
    #[should_panic(expected = "pairwise coprime")]
    fn noncoprime_distinct_limbs_are_rejected() {
        // Distinct moduli sharing a factor: no inverse of the partial
        // product exists modulo the second limb, so Garner would
        // silently recombine to wrong values. Before the fix,
        // construction succeeded without any complaint.
        let a = unchecked_params(1024, RlweParams::Q);
        let b = unchecked_params(1024, 2 * RlweParams::Q);
        let _ = RnsParams::new(vec![a, b]);
    }

    #[test]
    #[should_panic(expected = "modulus desynced from parameter set")]
    fn desynced_limb_is_rejected_at_construction() {
        // A struct-literal limb carrying v2's modulus over v1's set:
        // coprime with the genuine v1 limb, so the pair passes the
        // coprime gate — but the configuration id would hash v1's set
        // id for a limb that is not v1. Before the fix, construction
        // succeeded and the desync surfaced only downstream (or, for
        // a backend that does not rebuild-and-validate, never).
        let good = RlweParams::new(1024);
        let desynced = unchecked_params(1024, RlweParams::Q2);
        let _ = RnsParams::new(vec![good, desynced]);
    }

    #[test]
    #[should_panic(expected = "sigma desynced from parameter set")]
    fn limb_with_desynced_sigma_is_rejected_at_construction() {
        // Same bypass, different field: the modulus matches the set,
        // the error width does not. A single-limb configuration is
        // enough — no pair is needed to mint the poisoned id.
        let mut limb = RlweParams::new(1024);
        limb.sigma = 9.9;
        let _ = RnsParams::new(vec![limb]);
    }

    #[test]
    #[should_panic(expected = "combined modulus does not fit u64")]
    fn combined_modulus_overflow_is_rejected_at_construction() {
        // Three individually valid ~30-bit NTT limbs: each validates,
        // they are pairwise coprime and share the degree — but their
        // product is ~2^87, far beyond the u64 `combined_modulus`
        // hands out. Before the fix, construction succeeded and the
        // overflow panicked later, inside `crt_combine`.
        // Third prime: 104857601 = 25 * 2^22 + 1, primitive root 3.
        let third = RlweParams::with_set(
            1024,
            ParamSet::new(3, vec![104_857_601], 3, 3.2),
        );
        let _ = RnsParams::new(vec![
            RlweParams::new(1024),
            RlweParams::with_set(1024, ParamSet::v2()),
            third,
        ]);
    }

    #[test]
    #[should_panic(expected = "limb 1 modulus mismatch")]
    fn crt_combine_rejects_mismatched_limb_modulus() {
        // A hand-built RnsPoly whose second limb lives over the wrong
        // modulus: recombination must refuse, not mix residues.
        let params = RnsParams::pair(1024);
        let rns = RnsPoly {
            limbs: vec![
                Poly::new(vec![0u64; 1024], params.limbs[0].q()),
                Poly::new(vec![0u64; 1024], params.limbs[0].q()),
            ],
        };
        let _ = rns.crt_combine(&params);
    }

    #[test]
    fn v2_encrypt_decrypt_roundtrip() {
        // The v2 set is a working single-limb set on its own: the RLWE
        // code is generic over params, so encryption/decryption just work.
        let params = RlweParams::with_set(1024, ParamSet::v2());
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0x2B);
        let sk = keygen(&params, &mut rng);
        for _ in 0..10 {
            let msg: Vec<u8> = (0..64).map(|_| rng.next_below(2) as u8).collect();
            let ct = encrypt(&params, &backend, &sk, &msg, &mut rng);
            let out = decrypt(&params, &backend, &sk, &ct);
            assert_eq!(&out[..64], &msg[..]);
        }
    }
}
