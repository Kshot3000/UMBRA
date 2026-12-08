//! Programmable-bootstrapping path (U4 step 2): RGSW ciphertexts, the
//! external product, and a blind-rotation prototype that evaluates a
//! one-bit lookup end to end on the CPU reference.
//!
//! The design — gadget choice, the delta = q/4 PBS input encoding,
//! modulus switching to 2N, the ternary-secret split into two binary
//! CMux chains, the windowed lookup table, and the noise predictions
//! the tests check — is stated in `docs/evidence/u4.md` (Step 2)
//! and summarised at each definition below.
//!
//! HONEST SCOPE: this is a *prototype* of the PBS path at teaching
//! parameters. It composes — extract → blind rotate → extract →
//! key-switch → decrypt returns the looked-up bit — but it carries no
//! security claim and no production-FHE claim, and the bootstrapping
//! key at these parameters is ~100 MB of u64 vectors. A production
//! PBS (real parameter sets, modulus switching between distinct LWE /
//! ring moduli, optimised key layout) is Phase 3 / U5 work.

use crate::lwe::{
    extract_lwe_ciphertext, key_switch, key_switch_keygen, lwe_encrypt_value,
    GadgetParams, KeySwitchKey, LweCiphertext, LweParams, LweSecretKey,
};
use crate::modarith::{addmod, negmod};
use crate::params::{LatticeParams, NttBackend, ParamSet, RlweParams};
use crate::poly::Poly;
use crate::rlwe::{self, RlweCiphertext, SecretKey as RlweSecretKey};
use crate::rng::Rng;

// ---------------------------------------------------------------------------
// RGSW ciphertexts and the external product
// ---------------------------------------------------------------------------

/// RGSW ciphertexts come from `crate::rgsw` (U4 step 2a, PR #10) —
/// this module consumes them and adds the scalar-mu convenience the
/// bootstrapping key needs. (Reconciliation note: step 2 was built in
/// parallel by two sessions; the duplicate external product that
/// originally lived here was removed and the blind rotation below runs
/// on the shared `rgsw` implementation, whose phase contract —
/// phase(out) = mu * phase(input) — is identical.)
pub use crate::rgsw::{external_product, RgswCiphertext};

/// Component-wise RLWE subtraction (the blind-rotation step arithmetic
/// below works in differences of ciphertexts).
fn ct_sub(x: &RlweCiphertext, y: &RlweCiphertext) -> RlweCiphertext {
    assert_eq!(x.params_id, y.params_id, "ct_sub across parameter sets");
    RlweCiphertext {
        a: x.a.sub(&y.a),
        b: x.b.sub(&y.b),
        params_id: x.params_id,
    }
}

/// Encrypt a small signed scalar (0, +/-1, ...) as an RGSW ciphertext
/// — the bootstrapping-key case, where mu is one secret coefficient.
pub fn rgsw_encrypt_scalar<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    sk: &RlweSecretKey,
    value: i64,
    gadget: &GadgetParams,
    rng: &mut Rng,
) -> RgswCiphertext {
    let v = if value < 0 {
        params.q() - (value.unsigned_abs() % params.q())
    } else {
        (value as u64) % params.q()
    };
    crate::rgsw::rgsw_encrypt(params, backend, sk, &crate::rgsw::constant_poly(params, v), gadget, rng)
}

// ---------------------------------------------------------------------------
// Monomial multiplication (public rotation of a ciphertext)
// ---------------------------------------------------------------------------

/// Multiply a polynomial by the monomial X^exp in R_q, exp taken mod
/// 2N (X^N = −1, so X has order 2N). Exact — no noise is added.
pub fn poly_monomial_mul(p: &Poly, exp: i64) -> Poly {
    let n = p.len();
    let q = p.q();
    let mut e = exp.rem_euclid(2 * n as i64);
    let mut negate = false;
    if e >= n as i64 {
        negate = true;
        e -= n as i64;
    }
    let e = e as usize;
    let mut out = vec![0u64; n];
    for (i, &c) in p.iter().enumerate() {
        if c == 0 {
            continue;
        }
        let idx = i + e;
        if idx < n {
            let v = if negate { negmod(c, q) } else { c };
            out[idx] = addmod(out[idx], v, q);
        } else {
            // Wrapped past X^N = −1: one more sign flip.
            let v = if negate { c } else { negmod(c, q) };
            out[idx - n] = addmod(out[idx - n], v, q);
        }
    }
    Poly::new(out, q)
}

/// Multiply an RLWE ciphertext by X^exp (both components).
pub fn ct_monomial_mul(ct: &RlweCiphertext, exp: i64) -> RlweCiphertext {
    RlweCiphertext {
        a: poly_monomial_mul(&ct.a, exp),
        b: poly_monomial_mul(&ct.b, exp),
        params_id: ct.params_id,
    }
}

// ---------------------------------------------------------------------------
// Modulus switching and the PBS input encoding
// ---------------------------------------------------------------------------

/// Modulus-switch an LWE ciphertext from q to 2N by rounding:
/// x ↦ round(x·2N/q) mod 2N. After switching, the rotation exponent
/// K = b̄ − Σ ā_i·s_i (mod 2N) is an *integer* combination — the blind
/// rotation below never needs the secret, only the switched public
/// coefficients and the bootstrapping key.
pub fn modulus_switch_to_2n(ct: &LweCiphertext, q: u64, two_n: u64) -> (Vec<u64>, u64) {
    // The switch's preconditions are judged here, at the one choke point
    // both the CPU blind rotation and the CUDA PBS path flow through —
    // `LweCiphertext`'s fields are public and `q`/`two_n` arrive as raw
    // integers, so no constructor upstream can be trusted to have
    // checked them. Ungated, q = 0 or two_n = 0 died with a bare
    // arithmetic panic naming no precondition, and the rest were silent:
    // an odd two_n is not 2N for any N, so the "switched" values were
    // residues modulo the wrong number and blind rotation consumed them
    // as rotation exponents; two_n = 1 collapsed every coefficient to 0;
    // q = 1 is the zero ring; and a coefficient >= q is not a residue
    // mod q — it silently aliased to the switched value of a different
    // residue (x = q switches exactly like x = 0).
    assert!(q >= 2, "modulus switch needs a modulus q >= 2, got {q}");
    assert!(
        two_n >= 2 && two_n % 2 == 0,
        "modulus switch target must be 2N (even, >= 2), got {two_n}"
    );
    assert!(
        ct.b < q && ct.a.iter().all(|&x| x < q),
        "modulus switch input must be residues mod q ({q})"
    );
    let sw = |x: u64| -> u64 {
        ((x as u128 * two_n as u128 + (q / 2) as u128) / q as u128) as u64 % two_n
    };
    (ct.a.iter().map(|&x| sw(x)).collect(), sw(ct.b))
}

/// Encrypt a bit for the PBS path: raw value (q/4)·bit, the padding-bit
/// encoding blind rotation consumes (phase ≈ 0 → rotation ≈ 0;
/// phase ≈ q/4 → rotation ≈ N/2). The repo's general LWE encoding
/// stays delta = q/2; this is the PBS entry point only.
pub fn lwe_encrypt_pbs_bit(
    params: &LweParams,
    sk: &LweSecretKey,
    bit: u8,
    rng: &mut Rng,
) -> LweCiphertext {
    assert!(bit <= 1, "PBS input encrypts one bit, got {bit}");
    lwe_encrypt_value(params, sk, (params.q / 4) * bit as u64, rng)
}

// ---------------------------------------------------------------------------
// Bootstrapping key and blind rotation
// ---------------------------------------------------------------------------

/// Bootstrapping key for a ternary LWE secret: for each coefficient
/// s_i, RGSW(s_i⁺) and RGSW(s_i⁻) under the ring secret, where
/// s_i = s_i⁺ − s_i⁻ with both parts in {0, 1}. Splitting is what lets
/// the binary CMux below rotate in *either* direction without the
/// evaluator ever learning s_i.
#[derive(Clone, Debug)]
pub struct BootstrappingKey {
    pub(crate) plus: Vec<RgswCiphertext>,
    pub(crate) minus: Vec<RgswCiphertext>,
    pub(crate) gadget: GadgetParams,
}

impl BootstrappingKey {
    /// RGSW(s_i^+) rows, one per LWE secret coefficient.
    pub fn plus(&self) -> &[RgswCiphertext] {
        &self.plus
    }

    /// RGSW(s_i^-) rows, one per LWE secret coefficient.
    pub fn minus(&self) -> &[RgswCiphertext] {
        &self.minus
    }

    pub fn gadget(&self) -> &GadgetParams {
        &self.gadget
    }
}

pub fn bootstrapping_keygen<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    ring_sk: &RlweSecretKey,
    lwe_sk: &LweSecretKey,
    gadget: &GadgetParams,
    rng: &mut Rng,
) -> BootstrappingKey {
    let mut plus = Vec::with_capacity(lwe_sk.s.len());
    let mut minus = Vec::with_capacity(lwe_sk.s.len());
    for &si in &lwe_sk.s {
        let sp: i64 = if si > 0 { 1 } else { 0 };
        let sm: i64 = if si < 0 { 1 } else { 0 };
        plus.push(rgsw_encrypt_scalar(params, backend, ring_sk, sp, gadget, rng));
        minus.push(rgsw_encrypt_scalar(params, backend, ring_sk, sm, gadget, rng));
    }
    BootstrappingKey {
        plus,
        minus,
        gadget: *gadget,
    }
}

/// A windowed one-bit lookup table over the ring degree: f(1) on
/// [N/4, 3N/4), f(0) elsewhere. The windows (width N/2) are what absorb
/// the modulus-switch rounding walk (predicted std ≈ 6.5 positions);
/// a spike table at exactly N/2 would miss by design.
pub fn lut_from_windows(n: usize, f0: u8, f1: u8) -> Vec<u8> {
    (0..n)
        .map(|j| if (n / 4..3 * n / 4).contains(&j) { f1 } else { f0 })
        .collect()
}

/// Identity lookup: out = bit.
pub fn lut_identity(n: usize) -> Vec<u8> {
    lut_from_windows(n, 0, 1)
}

/// NOT lookup: out = 1 − bit.
pub fn lut_not(n: usize) -> Vec<u8> {
    lut_from_windows(n, 1, 0)
}

/// Blind rotation: homomorphically rotate the accumulator (a trivial
/// RLWE encryption of delta·LUT) by the input ciphertext's phase, so
/// that sample extraction afterwards reads LUT(bit). The evaluator
/// uses only the switched public coefficients and the bootstrapping
/// key — never the LWE secret.
pub fn blind_rotate<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    lwe_ct: &LweCiphertext,
    bsk: &BootstrappingKey,
    lut: &[u8],
) -> RlweCiphertext {
    let n = params.n();
    let q = params.q();
    // V1-only boundary + input identity (REVERIFY-2, SOL-UMBRA-01):
    // the LWE layer — `LweParams` and the extraction stamp — is bound
    // to the v1 set, so PBS refuses any other ring set here instead
    // of rotating under foreign parameters, and the input sample must
    // carry exactly the LWE identity of its own dimension over this
    // ring's modulus (the stamp a direct LWE encryption under
    // `LweParams::new(dim)` carries). The input dimension is the
    // BSK's secret dimension, not the ring degree — the two differ
    // (512 in, 1024 ring in the standard chain). A v2-extracted
    // sample has a plausible length and the wrong (q2) identity and
    // is refused before any rotation arithmetic — the modulus switch
    // below would otherwise read its coefficients under the wrong
    // modulus.
    assert_eq!(
        params.set_id(),
        ParamSet::v1().id(),
        "programmable bootstrapping is bound to the v1 parameter set"
    );
    assert_eq!(
        lwe_ct.params_id,
        LweParams::id_of(lwe_ct.a.len(), q, 3.2),
        "input ciphertext was not made under these parameters"
    );
    assert_eq!(lut.len(), n, "LUT must cover the ring degree");
    assert_eq!(lwe_ct.a.len(), bsk.plus.len(), "BSK / ciphertext dimension mismatch");
    assert_eq!(
        bsk.plus.len(),
        bsk.minus.len(),
        "BSK plus/minus dimension mismatch"
    );
    // Compatibility (SOL-UMBRA-01): every bootstrapping-key row must
    // have been made under exactly `params` — a BSK from another
    // parameter set is refused here, not rotated with.
    for rgsw in bsk.plus.iter().chain(bsk.minus.iter()) {
        for (z, w) in &rgsw.rows {
            assert_eq!(
                z.params_id,
                params.identity(),
                "bootstrapping key was not made under these parameters"
            );
            assert_eq!(
                w.params_id,
                params.identity(),
                "bootstrapping key was not made under these parameters"
            );
        }
    }

    // Whole-BSK shape gate at this entry point, not lazily inside the
    // rotation loop: a switched coefficient of 0 skips its entry
    // entirely, so a malformed entry at a skipped index would never
    // reach the external product at all.
    for rgsw in bsk.plus.iter().chain(bsk.minus.iter()) {
        crate::rgsw::check_rgsw_shape(rgsw, n, q);
    }
    let (a_sw, b_sw) = modulus_switch_to_2n(lwe_ct, q, 2 * n as u64);

    // Accumulator: trivial encryption of delta · LUT, pre-rotated by
    // the public b̄ term of the rotation exponent.
    let lut_poly = Poly::new(lut.iter().map(|&b| b as u64).collect(), q);
    let mut acc = RlweCiphertext {
        a: Poly::zero(n, q),
        b: lut_poly.scalar_mul(params.delta() as i64),
        params_id: params.identity(),
    };
    acc = ct_monomial_mul(&acc, -(b_sw as i64));

    for (i, &ai) in a_sw.iter().enumerate() {
        if ai == 0 {
            continue; // rotation by 0: both CMux terms are exactly zero
        }
        let ai = ai as i64;
        // Total exponent must reach −K = −b̄ + Σ ā_i·s_i (the
        // accumulator is pre-rotated by −b̄ above), so the s_i⁺ part
        // rotates by +ā_i and the s_i⁻ part by −ā_i.
        let ep = external_product(params, backend, &acc, &bsk.plus[i]);
        let step = ct_sub(&ct_monomial_mul(&ep, ai), &ep);
        acc = rlwe::ct_add(&acc, &step);
        let ep = external_product(params, backend, &acc, &bsk.minus[i]);
        let step = ct_sub(&ct_monomial_mul(&ep, -ai), &ep);
        acc = rlwe::ct_add(&acc, &step);
    }
    acc
}

/// The full programmable bootstrap: blind-rotate `lwe_ct` against
/// `lut`, extract the constant coefficient as an LWE sample at the
/// ring dimension, and key-switch it to the target dimension/secret.
/// The result decrypts with `lwe_decrypt` under the target secret at
/// the standard delta = q/2 encoding.
pub fn programmable_bootstrap<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    lwe_ct: &LweCiphertext,
    bsk: &BootstrappingKey,
    ksk: &KeySwitchKey,
    target_params: &LweParams,
    lut: &[u8],
) -> LweCiphertext {
    let acc = blind_rotate(params, backend, lwe_ct, bsk, lut);
    let extracted = extract_lwe_ciphertext(&acc);
    key_switch(target_params, ksk, &extracted)
}

/// Key material for one PBS chain, generated in one place so the
/// source secret of the key-switching key is *by construction* the
/// extracted ring secret (the same derivation `extract_lwe_sample`
/// performs): returns (bootstrapping key, key-switching key) — the
/// target secret itself stays with its owner.
pub fn pbs_keygen<B: NttBackend>(
    params: &RlweParams,
    backend: &B,
    ring_sk: &RlweSecretKey,
    lwe_sk: &LweSecretKey,
    target_params: &LweParams,
    target_sk: &LweSecretKey,
    gadget: &GadgetParams,
    rng: &mut Rng,
) -> (BootstrappingKey, KeySwitchKey) {
    // Same v1-only boundary as `blind_rotate` (REVERIFY-2,
    // SOL-UMBRA-01): never build a v1 target KSK for a foreign ring.
    assert_eq!(
        params.set_id(),
        ParamSet::v1().id(),
        "programmable bootstrapping is bound to the v1 parameter set"
    );
    let bsk = bootstrapping_keygen(params, backend, ring_sk, lwe_sk, gadget, rng);
    // Extracted secret = ring secret's coefficients, centred — exactly
    // the derivation in lwe::extract_lwe_sample.
    let q = params.q();
    let extracted_sk = LweSecretKey {
        s: ring_sk
            .s
            .iter()
            .map(|&c| crate::modarith::centred(c, q))
            .collect(),
    };
    let ksk = key_switch_keygen(&LweParams::new(params.n()), &extracted_sk, target_params, target_sk, gadget, rng);
    (bsk, ksk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lwe::{lwe_decrypt, lwe_keygen, lwe_noise_estimate};
    use crate::ntt::CpuNtt;
    use crate::poly::mul_naive_negacyclic;

    const SEED: u64 = 0x00DB_1ADE_0000_0004;

    #[test]
    #[should_panic(expected = "bootstrapping key was not made under these parameters")]
    fn blind_rotate_rejects_bsk_from_another_set() {
        // Merge-integration note (PR #33 rebase onto the defect queue):
        // the rotate params stay on the v1 set — blind_rotate's
        // v1-only boundary (SOL-UMBRA-01) would otherwise refuse the
        // call before the BSK gate is reached — and the BSK is the
        // cross-set input: made under the v2 set, it must be rejected
        // at blind_rotate's own BSK identity gate, not incidentally
        // inside the rotation loop.
        let p1 = RlweParams::new(1024);
        let p2 = RlweParams::with_set(1024, crate::ParamSet::v2());
        let backend = CpuNtt;
        let mut rng = Rng::from_seed(SEED ^ 0xC2055);
        let gadget = GadgetParams::default();
        let ring_sk2 = rlwe::keygen(&p2, &mut rng);
        // Two-entry LWE secret: a two-entry BSK keeps the test small.
        let lwe_sk = LweSecretKey { s: vec![1, 0] };
        let bsk2 = bootstrapping_keygen(&p2, &backend, &ring_sk2, &lwe_sk, &gadget, &mut rng);
        let lwe_ct = LweCiphertext {
            a: vec![7, 9],
            b: 3,
            params_id: LweParams::id_of(2, p1.q(), 3.2),
        };
        let lut = lut_identity(p1.n());
        let _ = blind_rotate(&p1, &backend, &lwe_ct, &bsk2, &lut);
    }
    #[test]

    #[should_panic(expected = "RGSW ciphertext")]
    fn blind_rotate_rejects_bsk_entry_with_missing_row_at_skipped_index() {
        // Corrupt the FIRST BSK entry (drop one gadget row), then
        // rotate a ciphertext whose first switched coefficient is 0:
        // the rotation loop skips that index entirely, so without an
        // up-front whole-BSK shape gate the malformed entry is never
        // touched and is silently accepted.
        let params = RlweParams::new(1024);
        let backend = CpuNtt;
        let gadget = GadgetParams::default();
        let mut rng = Rng::from_seed(SEED ^ 0xB51);
        let ring_sk = rlwe::keygen(&params, &mut rng);
        // Two-entry LWE secret: a two-entry BSK keeps the test small.
        let lwe_sk = LweSecretKey { s: vec![0, 1] };
        let mut bsk = bootstrapping_keygen(&params, &backend, &ring_sk, &lwe_sk, &gadget, &mut rng);
        bsk.plus[0].rows.pop();
        let lwe_ct = LweCiphertext {
            a: vec![0, 7],
            b: 3,
            params_id: LweParams::id_of(2, params.q(), 3.2),
        };
        let lut = lut_identity(params.n());
        let _ = blind_rotate(&params, &backend, &lwe_ct, &bsk, &lut);
    }

    #[test]
    fn monomial_mul_matches_naive_product() {
        let params = RlweParams::new(1024);
        let mut rng = Rng::from_seed(SEED);
        let p = Poly::new(
            (0..params.n()).map(|_| rng.uniform_mod(params.q())).collect(),
            params.q(),
        );
        for exp in [0i64, 1, 7, 511, 1023, 1024, 1500, 2047, -1, -512, -2048, 4099] {
            let mut e = exp.rem_euclid(2 * params.n() as i64);
            if e >= params.n() as i64 {
                e -= params.n() as i64;
                // X^(e+N) = −X^e: fold the sign into the monomial poly.
                let mut mono = vec![0u64; params.n()];
                mono[e as usize] = params.q() - 1;
                let mono = Poly::new(mono, params.q());
                assert_eq!(
                    poly_monomial_mul(&p, exp),
                    mul_naive_negacyclic(&p, &mono),
                    "exp {exp}"
                );
            } else {
                let mut mono = vec![0u64; params.n()];
                mono[e as usize] = 1;
                let mono = Poly::new(mono, params.q());
                assert_eq!(
                    poly_monomial_mul(&p, exp),
                    mul_naive_negacyclic(&p, &mono),
                    "exp {exp}"
                );
            }
        }
    }

    fn switch_ct(a: Vec<u64>, b: u64) -> LweCiphertext {
        LweCiphertext { a, b, params_id: 0 }
    }

    #[test]
    fn modulus_switch_rounds_exactly() {
        // round(x * 2N / q) mod 2N, halves away from the wrap: 99 at
        // q = 100, 2N = 8 rounds to 8, which is 0 mod 8.
        let (a, b) = modulus_switch_to_2n(&switch_ct(vec![0, 25, 50, 99], 50), 100, 8);
        assert_eq!(a, vec![0, 2, 4, 0]);
        assert_eq!(b, 4);
    }

    #[test]
    #[should_panic(expected = "modulus switch needs a modulus q >= 2")]
    fn modulus_switch_rejects_zero_modulus() {
        // Was a bare "attempt to divide by zero" naming no precondition.
        let _ = modulus_switch_to_2n(&switch_ct(vec![1], 1), 0, 8);
    }

    #[test]
    #[should_panic(expected = "modulus switch needs a modulus q >= 2")]
    fn modulus_switch_rejects_unit_modulus() {
        // q = 1 is the zero ring; this completed silently before the gate.
        let _ = modulus_switch_to_2n(&switch_ct(vec![0], 0), 1, 8);
    }

    #[test]
    #[should_panic(expected = "modulus switch target must be 2N")]
    fn modulus_switch_rejects_zero_target() {
        // Was a bare "remainder with a divisor of zero" panic.
        let _ = modulus_switch_to_2n(&switch_ct(vec![1], 1), 100, 0);
    }

    #[test]
    #[should_panic(expected = "modulus switch target must be 2N")]
    fn modulus_switch_rejects_odd_target() {
        // An odd target is not 2N for any N; the switch silently returned
        // residues modulo the wrong number, consumed downstream as
        // blind-rotation exponents.
        let _ = modulus_switch_to_2n(&switch_ct(vec![50, 99], 25), 100, 7);
    }

    #[test]
    #[should_panic(expected = "modulus switch target must be 2N")]
    fn modulus_switch_rejects_unit_target() {
        // two_n = 1 silently collapsed every coefficient to 0.
        let _ = modulus_switch_to_2n(&switch_ct(vec![50, 99], 25), 100, 1);
    }

    #[test]
    #[should_panic(expected = "modulus switch input must be residues mod q")]
    fn modulus_switch_rejects_coefficient_at_modulus() {
        // x = q silently aliased to the switched value of x = 0.
        let _ = modulus_switch_to_2n(&switch_ct(vec![100], 0), 100, 8);
    }

    #[test]
    #[should_panic(expected = "modulus switch input must be residues mod q")]
    fn modulus_switch_rejects_b_above_modulus() {
        let _ = modulus_switch_to_2n(&switch_ct(vec![0], 250), 100, 8);
    }

    #[test]
    fn external_product_scalar_mu() {
        // µ ∈ {0, 1, −1} as a constant polynomial: the product must
        // decrypt to µ·m (bits unchanged for ±1 at this encoding —
        // −delta ≡ delta+1 — and all-zero for 0), noise inside budget.
        let params = RlweParams::new(1024);
        let backend = CpuNtt;
        let gadget = GadgetParams::default();
        let mut rng = Rng::from_seed(SEED ^ 0xE57);
        let sk = rlwe::keygen(&params, &mut rng);
        let msg: Vec<u8> = (0..32).map(|_| rng.next_below(2) as u8).collect();
        let ct = rlwe::encrypt(&params, &backend, &sk, &msg, &mut rng);
        let budget = params.q() / 4;
        for mu in [0i64, 1, -1] {
            let rgsw = rgsw_encrypt_scalar(&params, &backend, &sk, mu, &gadget, &mut rng);
            let prod = external_product(&params, &backend, &ct, &rgsw);
            let out = rlwe::decrypt(&params, &backend, &sk, &prod);
            if mu == 0 {
                assert!(out[..32].iter().all(|&b| b == 0), "µ=0 must erase the message");
            } else {
                assert_eq!(&out[..32], &msg[..], "µ={mu} must preserve the bits");
            }
            let noise = rlwe::noise_estimate(&params, &backend, &sk, &prod, &out[..32]);
            assert!(noise < budget, "µ={mu}: product noise {noise} vs budget {budget}");
        }
    }

    #[test]
    fn external_product_monomial_mu_rotates_the_message() {
        // µ = X^3: the product's plaintext is m·X^3 — the negacyclic
        // rotation blind rotation is built from.
        let params = RlweParams::new(1024);
        let backend = CpuNtt;
        let gadget = GadgetParams::default();
        let mut rng = Rng::from_seed(SEED ^ 0x807);
        let sk = rlwe::keygen(&params, &mut rng);
        let msg: Vec<u8> = (0..32).map(|_| rng.next_below(2) as u8).collect();
        let ct = rlwe::encrypt(&params, &backend, &sk, &msg, &mut rng);
        let mut mono = vec![0u64; params.n()];
        mono[3] = 1;
        let mu = Poly::new(mono, params.q());
        let rgsw = crate::rgsw::rgsw_encrypt(&params, &backend, &sk, &mu, &gadget, &mut rng);
        let prod = external_product(&params, &backend, &ct, &rgsw);
        let out = rlwe::decrypt(&params, &backend, &sk, &prod);
        // Expected rotation of the full message polynomial by X^3.
        use crate::params::CiphertextPacker;
        let msg_poly = crate::params::BinaryPacker.pack(&params, &msg);
        let expected_poly = mul_naive_negacyclic(&msg_poly, &mu);
        let expected: Vec<u8> = expected_poly
            .iter()
            .map(|&c| if c == 0 { 0 } else { 1 })
            .collect();
        assert_eq!(&out[..32], &expected[..32]);
    }

    /// One full PBS setup (keygen is the expensive part — share it).
    struct PbsSetup {
        rlwe_params: RlweParams,
        ring_sk: RlweSecretKey,
        in_params: LweParams,
        in_sk: LweSecretKey,
        tgt_params: LweParams,
        tgt_sk: LweSecretKey,
        bsk: BootstrappingKey,
        ksk: KeySwitchKey,
        rng: Rng,
    }

    fn pbs_setup() -> PbsSetup {
        let rlwe_params = RlweParams::new(1024);
        let backend = CpuNtt;
        let gadget = GadgetParams::default();
        let mut rng = Rng::from_seed(SEED ^ 0x9B5);
        let ring_sk = rlwe::keygen(&rlwe_params, &mut rng);
        let in_params = LweParams::new(512);
        let in_sk = lwe_keygen(&in_params, &mut rng);
        let tgt_params = LweParams::new(512);
        let tgt_sk = lwe_keygen(&tgt_params, &mut rng);
        let (bsk, ksk) = pbs_keygen(
            &rlwe_params,
            &backend,
            &ring_sk,
            &in_sk,
            &tgt_params,
            &tgt_sk,
            &gadget,
            &mut rng,
        );
        PbsSetup {
            rlwe_params,
            ring_sk,
            in_params,
            in_sk,
            tgt_params,
            tgt_sk,
            bsk,
            ksk,
            rng,
        }
    }

    #[test]
    #[should_panic(expected = "v1 parameter set")]
    fn blind_rotate_rejects_v2_ring_params() {
        // REVERIFY-2 (SOL-UMBRA-01): the v1-only PBS boundary is
        // enforced at the boundary itself, before the BSK is even
        // inspected — an empty key suffices to prove the refusal
        // happens first.
        let params = RlweParams::with_set(1024, ParamSet::v2());
        let bsk = BootstrappingKey {
            plus: vec![],
            minus: vec![],
            gadget: GadgetParams::default(),
        };
        let ct = LweCiphertext {
            a: vec![0; 1024],
            b: 0,
            params_id: LweParams::id_of(1024, params.q(), 3.2),
        };
        let _ = blind_rotate(&params, &CpuNtt, &ct, &bsk, &lut_identity(1024));
    }

    #[test]
    #[should_panic(expected = "not made under these parameters")]
    fn blind_rotate_rejects_v2_extracted_input() {
        // REVERIFY-2 (SOL-UMBRA-01): a sample extracted from a v2
        // ring ciphertext has the v1 input's dimension but the q2
        // identity; with a genuine v1 BSK it must be refused before
        // the modulus switch reads its coefficients under q1.
        let setup = pbs_setup();
        let mut rng = Rng::from_seed(SEED ^ 0xBADD);
        let p2 = RlweParams::with_set(1024, ParamSet::v2());
        let sk2 = rlwe::keygen(&p2, &mut rng);
        let ct2 = rlwe::encrypt(&p2, &CpuNtt, &sk2, &[1u8; 8], &mut rng);
        let extracted = extract_lwe_ciphertext(&ct2);
        let _ = blind_rotate(
            &setup.rlwe_params,
            &CpuNtt,
            &extracted,
            &setup.bsk,
            &lut_identity(setup.rlwe_params.n()),
        );
    }

    #[test]
    fn blind_rotation_identity_and_not_end_to_end() {
        // The packet's Step 2 gate: extract → blind rotate → extract
        // (→ key-switch → decrypt) reproduces the lookup on both bits,
        // for identity and for NOT, sharing one key generation.
        let backend = CpuNtt;
        let mut st = pbs_setup();
        let _ = &st.ring_sk;
        for (lut, name, f) in [
            (lut_identity(1024), "identity", [0u8, 1u8]),
            (lut_not(1024), "NOT", [1u8, 0u8]),
        ] {
            for bit in [0u8, 1u8] {
                let ct = lwe_encrypt_pbs_bit(&st.in_params, &st.in_sk, bit, &mut st.rng);
                let out = programmable_bootstrap(
                    &st.rlwe_params,
                    &backend,
                    &ct,
                    &st.bsk,
                    &st.ksk,
                    &st.tgt_params,
                    &lut,
                );
                let expected = f[bit as usize];
                assert_eq!(
                    lwe_decrypt(&st.tgt_params, &st.tgt_sk, &out),
                    expected,
                    "{name}({bit})"
                );
                let noise = lwe_noise_estimate(&st.tgt_params, &st.tgt_sk, &out, expected);
                assert!(
                    noise < st.tgt_params.q / 4,
                    "{name}({bit}): final noise {noise} over budget"
                );
            }
        }
    }
}
