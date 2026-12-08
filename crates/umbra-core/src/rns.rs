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
use crate::params::{NttBackend, ParamSet, RlweParams};
use crate::poly::Poly;

/// A multi-limb parameter configuration: one `RlweParams` per limb.
/// Fields are crate-private (SOL-UMBRA-01); the id is computed at
/// construction from the limb identities and the shared ring degree.
#[derive(Clone, Debug)]
pub struct RnsParams {
    pub(crate) limbs: Vec<RlweParams>,
    /// Mixed-radix inverses: inv[j] = (prod_{i<j} q_i)^{-1} mod q_j.
    mixed_radix_invs: Vec<u64>,
    /// Content-addressed id of the configuration (hash of the limb
    /// parameter identities and the ring degree).
    pub(crate) id: u64,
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
        let mut mixed_radix_invs = Vec::with_capacity(limbs.len());
        let mut prod: u128 = 1;
        for p in &limbs {
            let q = p.q() as u128;
            mixed_radix_invs.push(invmod((prod % q) as u64, p.q()));
            prod *= q;
        }
        // Identity (SOL-UMBRA-01): hash each limb's FULL parameter
        // identity (set + degree + parameters) and the shared ring
        // degree itself — two configurations that differ in any limb
        // parameter or in N have different ids.
        let mut h: u64 = 14_695_981_039_346_656_037;
        for &b in &(n as u64).to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(1_099_511_628_211);
        }
        for p in &limbs {
            for &b in &p.identity().to_le_bytes() {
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

    /// The per-limb parameter objects, in order.
    pub fn limbs(&self) -> &[RlweParams] {
        &self.limbs
    }

    /// Content-addressed id of this configuration.
    pub fn id(&self) -> u64 {
        self.id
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

    /// Combined modulus Q = prod q_i (fits u64 at two ~30-bit limbs).
    pub fn combined_modulus(&self) -> u64 {
        self.limbs.iter().fold(1u64, |acc, p| {
            acc.checked_mul(p.q()).expect("combined modulus fits u64")
        })
    }
}

/// A polynomial in RNS form: one residue polynomial per limb.
///
/// Carries the id of the [`RnsParams`] configuration it was built
/// under (SOL-UMBRA-01): limb COUNT alone does not identify a
/// configuration — two configurations can share a limb count while
/// differing in limb moduli or order — so every consumer checks the
/// carried id against its configuration, plus each limb's own degree
/// and modulus, before touching the residues.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RnsPoly {
    pub(crate) limbs: Vec<Poly>,
    pub(crate) config_id: u64,
}

impl RnsPoly {
    /// The per-limb residue polynomials, in order.
    pub fn limbs(&self) -> &[Poly] {
        &self.limbs
    }

    /// Id of the configuration this polynomial was built under.
    pub fn config_id(&self) -> u64 {
        self.config_id
    }

    /// SOL-UMBRA-01 gate shared by every consumer: the carried
    /// configuration id must be exactly `params`' id, and every limb
    /// must individually match that configuration's per-limb degree
    /// and modulus. Panics on any mismatch — an RNS polynomial read
    /// under the wrong configuration is a defect, never a value.
    fn check_against(&self, params: &RnsParams) {
        assert_eq!(
            self.config_id,
            params.id(),
            "RNS polynomial was built under a different configuration"
        );
        assert_eq!(
            self.limbs.len(),
            params.limbs.len(),
            "RNS polynomial limb count differs from its configuration"
        );
        for (j, (limb, lp)) in self.limbs.iter().zip(params.limbs.iter()).enumerate() {
            assert_eq!(
                limb.len(),
                lp.n(),
                "RNS limb {j} degree differs from its configuration"
            );
            assert_eq!(
                limb.q(),
                lp.q(),
                "RNS limb {j} modulus differs from its configuration"
            );
        }
    }
}

impl RnsPoly {
    /// Split a polynomial into residues modulo each limb.
    pub fn from_poly(params: &RnsParams, p: &Poly) -> Self {
        assert_eq!(
            p.len(),
            params.n(),
            "polynomial degree differs from the RNS configuration"
        );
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
        Self {
            limbs,
            config_id: params.id(),
        }
    }

    /// CRT recombination (iterative Garner, u128 intermediates) to a
    /// single polynomial modulo Q = prod q_i.
    pub fn crt_combine(&self, params: &RnsParams) -> Poly {
        self.check_against(params);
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
    x.check_against(params);
    y.check_against(params);
    let limbs = params
        .limbs
        .iter()
        .enumerate()
        .map(|(j, lp)| backend.poly_mul(lp, &x.limbs[j], &y.limbs[j]))
        .collect();
    RnsPoly {
        limbs,
        config_id: params.id(),
    }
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
        assert_ne!(ParamSet::v1().id(), ParamSet::v2().id(), "set ids must differ");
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
                config_id: params.id(),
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
    #[should_panic(expected = "different configuration")]
    fn crt_combine_rejects_a_foreign_configuration() {
        // SOL-UMBRA-01 (REVERIFY-3): same limb count, limbs in the
        // opposite order — a different configuration with a different
        // id. Limb count alone used to admit this silently.
        let params = RnsParams::pair(1024);
        let reversed = RnsParams::new(vec![
            RlweParams::with_set(1024, ParamSet::v2()),
            RlweParams::new(1024),
        ]);
        assert_ne!(params.id(), reversed.id());
        let p = Poly::new(vec![7u64; 1024], params.limbs[0].q());
        let rns = RnsPoly::from_poly(&params, &p);
        let _ = rns.crt_combine(&reversed);
    }

    #[test]
    #[should_panic(expected = "modulus differs")]
    fn crt_combine_rejects_a_tampered_limb_modulus() {
        // SOL-UMBRA-01 (REVERIFY-3): the configuration id matches but
        // one limb's own modulus does not — the per-limb N/q check
        // must fire, not just the id check.
        let params = RnsParams::pair(1024);
        let p = Poly::new(vec![7u64; 1024], params.limbs[0].q());
        let mut rns = RnsPoly::from_poly(&params, &p);
        rns.limbs[1] = Poly::new(vec![0u64; 1024], 65_537);
        let _ = rns.crt_combine(&params);
    }

    #[test]
    #[should_panic(expected = "different configuration")]
    fn rns_mul_rejects_a_foreign_configuration() {
        // SOL-UMBRA-01 (REVERIFY-3): the multiplication gate checks
        // both operands against the configuration, not limb counts.
        let params = RnsParams::pair(1024);
        let other = RnsParams::pair(2048);
        let p = Poly::new(vec![3u64; 1024], params.limbs[0].q());
        let x = RnsPoly::from_poly(&params, &p);
        let q = Poly::new(vec![3u64; 2048], other.limbs[0].q());
        let y = RnsPoly::from_poly(&other, &q);
        let _ = rns_poly_mul(&params, &CpuNtt, &x, &y);
    }

    #[test]
    fn rns_product_carries_the_configuration_id() {
        let params = RnsParams::pair(1024);
        let p = Poly::new(vec![3u64; 1024], params.limbs[0].q());
        let x = RnsPoly::from_poly(&params, &p);
        assert_eq!(x.config_id(), params.id());
        let prod = rns_poly_mul(&params, &CpuNtt, &x, &x);
        assert_eq!(prod.config_id(), params.id());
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
    #[should_panic(expected = "modulus differs from its configuration")]
    fn crt_combine_rejects_mismatched_limb_modulus() {
        // A hand-built RnsPoly whose second limb lives over the wrong
        // modulus: recombination must refuse, not mix residues. The
        // poly carries the configuration's own id, so the rejection
        // comes from check_against's per-limb modulus gate.
        let params = RnsParams::pair(1024);
        let rns = RnsPoly {
            config_id: params.id(),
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
